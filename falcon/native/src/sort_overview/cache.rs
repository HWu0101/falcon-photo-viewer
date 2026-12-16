//! Cache the current list independently of the line. Installed-window replacements only
//! invalidate the bars if the live values override different marks in the records.
use super::{library_open, OverviewFeed};
use crate::{
    head_service::PhotoKey,
    identity::ShotIndex,
    review_store::ReviewStore,
    roll_model::{Cut, Node},
    roll_view::RollView,
};
use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
    rc::Rc,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Weak,
    },
};

#[derive(Clone, Default)]
pub(super) enum Order {
    #[default]
    Empty,
    Plain(Weak<ShotIndex>),
    Opened((u64, u64)),
    Roll(usize, Weak<Vec<PhotoKey>>, bool),
}

impl Order {
    /// Verify a banked release without reading marks or rebuilding bars after a click-away.
    pub(super) fn is_current(&self, frame: &crate::Frame<'_>) -> bool {
        if frame.app.get_library_mounted() {
            let roll = frame.shared.library.roll.borrow();
            return matches!(self, Self::Roll(session, order, _) if roll.session_identity() == Some(*session)
                && roll.shown_snapshot().is_some_and(|s| order.ptr_eq(&Arc::downgrade(&s.order.photos))));
        }
        if let Some(open) = super::photo_session(frame.app) {
            return matches!(self, Self::Opened(order) if *order == open.borrow().overview_order());
        }
        matches!(self, Self::Plain(index) if index.ptr_eq(&Arc::downgrade(&frame.shared.photos.review.index())))
    }

    pub(super) fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Plain(a), Self::Plain(b)) => a.ptr_eq(b),
            (Self::Opened(a), Self::Opened(b)) => a == b,
            (Self::Roll(a, x, m), Self::Roll(b, y, n)) => a == b && x.ptr_eq(y) && m == n,
            (Self::Empty, Self::Empty) => true,
            _ => false,
        }
    }
}

#[derive(Default)]
pub(super) struct Cache {
    pub(super) order: Order,
    pub(super) feed: Rc<OverviewFeed>,
    record_epoch: u64,
    folders: Vec<(Arc<AtomicU64>, u64)>,
    live_index: Weak<ShotIndex>,
    live_revision: u64,
    overrides: HashMap<PhotoKey, u8>,
}
impl Cache {
    fn records_changed(&mut self, order_changed: bool, folders: &BTreeMap<u32, Node>) -> bool {
        let epoch = crate::library_record::MARK_REVISION.load(Ordering::Acquire);
        if !order_changed && self.record_epoch == epoch {
            return false;
        }
        self.record_epoch = epoch;
        if order_changed {
            self.folders = folders
                .values()
                .map(|node| {
                    let revision = &node.record.mark_revision;
                    (revision.clone(), revision.load(Ordering::Acquire))
                })
                .collect();
            return true;
        }
        let mut changed = false;
        for (revision, last) in &mut self.folders {
            let now = revision.load(Ordering::Acquire);
            changed |= now != *last;
            *last = now;
        }
        changed
    }

    fn live_changed(&mut self, review: &ReviewStore) -> bool {
        let index = Arc::downgrade(&review.index());
        let revision = review.mark_revision.get();
        let changed = !self.live_index.ptr_eq(&index) || self.live_revision != revision;
        self.live_index = index;
        self.live_revision = revision;
        changed
    }

    pub(super) fn plain(&mut self, root: &Path, review: &ReviewStore) {
        let changed = self.live_changed(review);
        let order = Order::Plain(self.live_index.clone());
        if changed || !order.same(&self.order) {
            self.feed = Rc::new(OverviewFeed::plain(root, &review.marks()));
        }
        self.order = order;
    }

    pub(super) fn opened(&mut self, session: &library_open::OpenSession, review: &ReviewStore) {
        let order = Order::Opened(session.overview_order());
        let records = self.records_changed(!order.same(&self.order), session.overview_folders());
        if self.live_changed(review) || records {
            let overrides = session.overview_overrides(review);
            if records || overrides != self.overrides {
                self.feed = Rc::new(session.overview_feed(&overrides));
                self.overrides = overrides;
            }
        }
        self.order = order;
    }

    pub(super) fn roll(&mut self, roll: &RollView) {
        let Some(snapshot) = roll.shown_snapshot() else {
            *self = Self::default();
            return;
        };
        let order = Order::Roll(
            roll.session_identity().unwrap(),
            Arc::downgrade(&snapshot.order.photos),
            snapshot.cut != Cut::Folder || snapshot.merge_layer.0.is_some(),
        );
        if self.records_changed(!order.same(&self.order), &snapshot.folders) {
            self.feed = Rc::new(OverviewFeed::roll(&snapshot));
        }
        self.order = order;
    }
}
