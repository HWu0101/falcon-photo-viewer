//! Forward the saving manager's pending quarter-turn changes before its next save. The
//! ordinary photo-view journal remains local. An arriving folder can share the manager's
//! unsaved differences with the model worker without enumerating names on a frame.
use crate::identity::FolderIx;
use std::{
    cell::{Cell, Ref, RefCell, RefMut},
    collections::HashMap,
    ops::{Deref, DerefMut},
    sync::{Arc, Weak},
};

type Map = HashMap<String, u8>;
pub(crate) type Sink = dyn Fn(FolderIx, String, u8) + Send + Sync;
thread_local! { static SINK: RefCell<Option<Weak<Sink>>> = const { RefCell::new(None) }; }

pub(crate) fn listen(send: impl Fn(FolderIx, String, u8) + Send + Sync + 'static) -> Arc<Sink> {
    let sink: Arc<Sink> = Arc::new(send);
    SINK.with(|s| *s.borrow_mut() = Some(Arc::downgrade(&sink)));
    sink
}

/// A restart transfers the current differences to the worker by moving the table. The next
/// turn writes to a fresh table, even while a busy worker still holds the previous one.
pub(crate) struct TurnChanges {
    entries: Map,
    earlier: Option<Arc<TurnChanges>>,
}
impl TurnChanges {
    pub(super) fn latest(&self) -> HashMap<&String, u8> {
        let mut latest = HashMap::new();
        let mut batch = Some(self);
        while let Some(part) = batch {
            for (name, &value) in &part.entries {
                latest.entry(name).or_insert(value);
            }
            batch = part.earlier.as_deref();
        }
        latest
    }
}

#[derive(Default)]
pub(crate) struct TurnJournal {
    values: RefCell<Map>,
    managed: Cell<Option<FolderIx>>,
    changes: RefCell<Map>,
    shared: RefCell<Option<Arc<TurnChanges>>>,
}
impl TurnJournal {
    /// The shared durable write for both the ordinary photo view and the Library's folder session.
    pub(crate) fn set(&self, name: &str, turns: u8) {
        let turns = turns & 3;
        if turns == 0 {
            self.borrow_mut().remove(name);
        } else {
            self.borrow_mut().insert(name.to_owned(), turns);
        }
    }
    pub(crate) fn borrow(&self) -> Ref<'_, Map> {
        self.values.borrow()
    }
    pub(crate) fn borrow_mut(&self) -> TurnWrite<'_> {
        TurnWrite {
            journal: self,
            values: self.values.borrow_mut(),
            before_replace: None,
        }
    }
    pub(crate) fn manage(&self, folder: FolderIx) {
        self.managed.set(Some(folder));
    }
    pub(crate) fn changes(&self) -> Option<Arc<TurnChanges>> {
        let entries = self.changes.take();
        let mut shared = self.shared.borrow_mut();
        if !entries.is_empty() {
            *shared = Some(Arc::new(TurnChanges {
                entries,
                earlier: shared.take(),
            }));
        }
        shared.clone()
    }
    pub(crate) fn submitted(&self) {
        self.changes.borrow_mut().clear();
        self.shared.borrow_mut().take();
    }
    /// A session's disk/ledger read already includes its local patches; it is not a new turn.
    pub(crate) fn install(&self, values: Map) {
        *self.values.borrow_mut() = values;
    }
    fn publish(&self, name: &str, turns: u8) {
        if let Some(folder) = self.managed.get() {
            self.changes.borrow_mut().insert(name.to_owned(), turns);
            SINK.with(|s| {
                if let Some(sink) = s.borrow().as_ref().and_then(Weak::upgrade) {
                    sink(folder, name.to_owned(), turns);
                }
            });
        }
    }
}

pub(crate) struct TurnWrite<'a> {
    journal: &'a TurnJournal,
    values: RefMut<'a, Map>,
    before_replace: Option<Map>,
}
impl TurnWrite<'_> {
    pub(crate) fn insert(&mut self, name: String, value: u8) -> Option<u8> {
        let old = self.values.get(&name).copied();
        if old.unwrap_or(0) & 3 != value & 3 {
            self.journal.publish(&name, value & 3);
        }
        self.values.insert(name, value)
    }
    pub(crate) fn remove(&mut self, name: &str) -> Option<u8> {
        let old = self.values.remove(name);
        if old.is_some_and(|v| v & 3 != 0) {
            self.journal.publish(name, 0);
        }
        old
    }
    pub(crate) fn clear(&mut self) {
        if self.journal.managed.get().is_some() {
            for (name, value) in self.values.iter() {
                if value & 3 != 0 {
                    self.journal.publish(name, 0);
                }
            }
        }
        self.values.clear();
    }
}
impl Deref for TurnWrite<'_> {
    type Target = Map;
    fn deref(&self) -> &Map {
        &self.values
    }
}
impl DerefMut for TurnWrite<'_> {
    fn deref_mut(&mut self) -> &mut Map {
        // A wholesale edit has to consider the names it removes as well as those it adds.
        if self.journal.managed.get().is_some() && self.before_replace.is_none() {
            self.before_replace = Some(self.values.clone());
        }
        &mut self.values
    }
}
impl Drop for TurnWrite<'_> {
    fn drop(&mut self) {
        if let Some(before) = self.before_replace.take() {
            for (name, &value) in self.values.iter() {
                if before.get(name).copied().unwrap_or(0) & 3 != value & 3 {
                    self.journal.publish(name, value & 3);
                }
            }
            for name in before.keys() {
                if !self.values.contains_key(name) {
                    self.journal.publish(name, 0);
                }
            }
        }
    }
}
