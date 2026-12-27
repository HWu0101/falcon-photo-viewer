//! Async preparation and acceptance state, independent of the visual roll's lifetime.
use super::*;
use crate::identity::{ShotId, ShotIndex};
use std::collections::{HashMap,VecDeque};
use super::source::{Source,Update};
use crate::roll_model::{FolderOrder, MergeLayer, Progress, SharedOrder};

enum Change {
    Reveal { family: source::Family, photo: PhotoKey, installed: Option<(Arc<Source>, Held)> },
    PublishedOrder { snapshot: Arc<RollSnapshot>, photo: PhotoKey, installed: Option<Held>, joining: bool },
    Listing(Update, Option<(Arc<Source>, Held)>),
    Order { layer: MergeLayer, folder_order: FolderOrder, sort: Option<crate::roll_model::PhotoSort>, photo: PhotoKey, shared: Option<SharedOrder>, partner: Option<PhotoKey> },
}
use std::rc::Rc;
use std::sync::{atomic::{AtomicBool, AtomicU64, Ordering}, mpsc};

/// Start preparing the next window when fewer than this many source ranks remain at a movable
/// edge. This is an engineering prefetch margin, not a limit or a new UI setting.
pub(crate) const WINDOW_MARGIN: usize = WINDOW_TARGET / 4;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Ticket { pub(crate) session: u64, pub(crate) request: u64, pub(crate) moving: bool }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Position { pub(crate) rank: usize, pub(crate) total: usize }
pub(crate) struct ReturnPoint { pub(crate) snapshot: Arc<RollSnapshot>, pub(crate) photo: PhotoKey, pub(crate) rank: usize }
/// The folders of the photo list as a person can step through it ([`OpenSession::list_folders`]).
pub(crate) struct ListFolders {
    /// Which list it is: another opening, another order or a member's new listing gives another stamp.
    pub(crate) stamp: (u64, u64, usize),
    /// Each folder of the list with the rows of its photos in the list.
    pub(crate) folders: Vec<(Node, Vec<u32>)>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum WindowEvent {
    EndOfList,
    WriteHeld { action: super::WriteAction },
    WindowMoved { range: Range<usize>, photo: PhotoKey },
    /// Emitted for every folder transition, including within a merged run. The interface
    /// decides whether to show a notice; `place` is the entered run's root-relative names.
    FolderEntered { folder: FolderIx, path: PathBuf, entered_run: bool, place: Arc<[Arc<str>]>,
        cut: Cut, top: Arc<PathBuf> },
}
#[cfg(test)]
thread_local! {
    /// For the rows: `follow_order` returns at once, as it does while another change is queued or running.
    static BUSY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
/// For the rows: the engine busy (`follow_order` takes no list) or not.
#[cfg(test)]
pub(crate) fn test_busy(on: bool) {
    BUSY.with(|b| b.set(on));
}
pub(crate) struct ReadyWindow {
    pub(crate) ticket: Ticket,
    pub(crate) prepared: PreparedWindow,
    pub(crate) start: usize,
    pub(crate) overview: bool,
    pub(crate) overview_half: Option<i32>,
    pub(crate) reread_departed: Vec<ShotId>,
}
/// The Resume button's press (`OpenSession::resume_jump`): the photo current when it was pressed and the navigation stamp
/// then (`navigation::State::overview_navigation_stamp`).
type ResumePress = (Option<PhotoKey>, crate::navigation::NavigationStamp);
type Reader = Arc<dyn Fn(&Node) -> PreparedFolder + Send + Sync>;
struct Request { ticket: Ticket, snapshot: Arc<Source>, rank: usize, installed: Option<Held> }
/// A change carries the other half's photo of a Compare opened from two chosen photos (`OpenSession::pair`), so the list
/// it makes keeps that photo too.
enum Work { Change(Ticket,Arc<Source>,Change,Option<PhotoKey>), Prepare(Request, Option<PhotoKey>), Overview, Retire(Box<PreparedWindow>), RetireSource(Arc<Source>), Stop }
enum Reply { Ready(Ticket, PreparedWindow), Unchanged(Ticket), SameWindow(Ticket, Arc<Source>, Held),
    Updated(Ticket,Arc<Source>,HashMap<ShotId,PhotoKey>,Option<PhotoKey>) }
#[derive(Default)]
struct OverviewWork {
    // Independent of a pending list revision: that revision can still be held by Sort.
    live: AtomicU64,
    latest: std::sync::Mutex<Option<(Request, Option<PhotoKey>)>>,
    ready: std::sync::Mutex<Option<(Ticket, PreparedWindow)>>,
}
struct Worker {
    overview: Arc<OverviewWork>,
    tx: mpsc::Sender<Work>, rx: mpsc::Receiver<Reply>, live: Arc<AtomicU64>,
    #[cfg_attr(not(test), expect(dead_code, reason = "read only by the tests, which wait for the worker to end"))]
    ended: Arc<AtomicBool>,
}
impl Worker {
    fn new(read: Reader, wake: Arc<dyn Fn() + Send + Sync>) -> std::io::Result<Self> {
        let (tx, commands) = mpsc::channel();
        let (results, rx) = mpsc::channel();
        let live = Arc::new(AtomicU64::new(0));
        let ended = Arc::new(AtomicBool::new(false));
        // A pointer move replaces the waiting request. At most one wake for that slot can be queued.
        let overview = Arc::new(OverviewWork::default());
        let latest = overview.clone();
        let (current, finished) = (live.clone(), ended.clone());
        std::thread::Builder::new().name("falcon-library-open".into()).spawn(move || {
            struct Finished(Arc<AtomicBool>);
            impl Drop for Finished { fn drop(&mut self) { self.0.store(true, Ordering::Release); } }
            let _finished = Finished(finished);
            falcon_decode::walk::refuse_cloud_downloads_on_this_thread();
            while let Ok(work) = commands.recv() {
                match work {
                    Work::Overview => {
                        let Some((req, other)) = latest.latest.lock().unwrap().take() else { continue };
                        let cancelled = || latest.live.load(Ordering::Acquire) != req.ticket.request;
                        if cancelled() { continue; }
                        let Some(held) = req.snapshot.pair_range(req.rank, other) else { continue };
                        let Some(prepared) = prepare_range(req.snapshot, held, req.rank, &cancelled, |node| read(node)) else { continue };
                        let previous = {
                            let mut slot = latest.ready.lock().unwrap();
                            if cancelled() { continue; }
                            slot.replace((req.ticket, prepared))
                        };
                        drop(previous); // Release superseded windows on the worker, outside the interface's lock.
                        wake();
                    }
                    Work::Stop => break,
                    Work::Retire(window) => drop(window),
                    Work::RetireSource(source) => drop(source),
                    Work::Change(ticket, old, Change::Reveal { family, photo, installed }, partner) => {
                        let cancelled = || current.load(Ordering::Acquire) != ticket.request;
                        if cancelled() { continue; }
                        let control = falcon_decode::walk::WalkControl::on_generation(current.clone());
                        if cancelled() { continue; }
                        let source = old.grown(family, &control);
                        if Arc::ptr_eq(&source, &old) {
                            if results.send(Reply::Unchanged(ticket)).is_err() { break; }
                            wake();
                            continue;
                        }
                        let rank = source.ranks().get(&photo).copied().unwrap_or(0);
                        let Some(mut held) = source.pair_range(rank, partner) else {
                            // A member update queued ahead of the reveal may have removed the last photo.
                            if results.send(Reply::Updated(ticket, source, HashMap::new(), None)).is_err() { break; }
                            wake();
                            continue;
                        };
                        // Keep the installed photos, including a selection made while the worker
                        // ran. The moving landing carries their IDs, review state and view.
                        if let Some((previous, window)) = installed {
                            for part in super::parts(&window) {
                                for key in previous.photos().get(part).unwrap_or_default() {
                                    if let Some(&r) = source.ranks().get(key) { super::take_in(&mut held, r); }
                                }
                            }
                        }
                        let Some(prepared) = prepare_range(source, held, rank, &cancelled, |node| read(node)) else { continue };
                        if results.send(Reply::Ready(ticket, prepared)).is_err() { break; }
                        wake();
                    }
                    Work::Change(ticket, old, Change::PublishedOrder { snapshot, photo, installed, joining }, partner) => {
                        let cancelled = || current.load(Ordering::Acquire) != ticket.request;
                        if cancelled() { continue; }
                        let source = old.followed(snapshot, joining);
                        let Some(&rank) = source.ranks().get(&photo) else { continue };
                        // Compare the actual installed run (or each half's stretch, `Held`) at its new position.
                        // Navigation may have left the photo off-centre without needing a different window.
                        let unchanged = installed.and_then(|window| {
                            let mut shifted = Vec::with_capacity(2);
                            for part in super::parts(&window).into_iter().filter(|part| !part.is_empty()) {
                                let keys = old.photos().get(part)?;
                                if source.original.cut != Cut::Folder && keys.len() != WINDOW_TARGET.min(source.photos().len()) { return None; }
                                let first = *source.ranks().get(keys.first()?)?;
                                let moved = first..first + keys.len();
                                if source.photos().get(moved.clone()) != Some(keys) { return None; }
                                shifted.push(moved);
                            }
                            // Two stretches stay two, apart and in the same order.
                            let held = match &shifted[..] {
                                [one] => (one.clone(), None),
                                [low, high] if low.end < high.start => (low.start..high.end, Some(low.end..high.start)),
                                _ => return None,
                            };
                            if source.photos().len() > old.photos().len() {
                                let needed = source.rank_window(rank)?;
                                if !shifted.iter().any(|part| needed.start >= part.start && needed.end <= part.end) { return None; }
                            }
                            Some(held)
                        });
                        let reply = if let Some(held) = unchanged {
                            Reply::SameWindow(ticket, source, held)
                        } else {
                            let held = source.pair_range(rank, partner).expect("current Timeline rank");
                            let Some(ready) = prepare_range(source, held, rank, &cancelled, |node| read(node)) else { continue };
                            Reply::Ready(ticket, ready)
                        };
                        if !cancelled() {
                            if results.send(reply).is_err() { break; }
                            wake();
                        }
                    }
                    Work::Change(ticket, old, Change::Order { layer, folder_order, sort, photo, shared, partner }, _) => {
                        let cancelled = || current.load(Ordering::Acquire) != ticket.request;
                        if cancelled() { continue; }
                        let source = old.prepare_order(layer, sort, folder_order, shared.and_then(|rx| rx.recv().ok()), &cancelled);
                        if cancelled() { continue; }
                        let rank = source.ranks().get(&photo).copied().unwrap_or_else(||
                            old.ranks().get(&photo).copied().unwrap_or(0).min(source.photos().len().saturating_sub(1)));
                        let reply = if let Some(range) = source.open_range(rank, partner) {
                            let Some(ready) = prepare_range(source, range, rank, &cancelled, |node| read(node)) else { continue };
                            Reply::Ready(ticket, ready)
                        } else { Reply::Updated(ticket, source, HashMap::new(), None) };
                        if results.send(reply).is_err() { break; }
                        wake();
                    }
                    Work::Change(ticket,old,Change::Listing(update, installed_compare),partner) => {
                        let source=old.revised(&update);
                        let compared = installed_compare.as_ref().and_then(|(installed, held)| {
                            let (current, other) = (update.anchor?, update.compared_other.or(partner)?);
                            let chosen = source.compared_after_listing(installed, held, current, other)?;
                            Some(([current, other], chosen))
                        });
                        let rank = compared.and_then(|(_, chosen)| chosen[0].or(chosen[1]))
                            .and_then(|key| source.ranks().get(&key).copied()).or_else(|| source.anchor(&update, &old));
                        let installed = update.installed.as_ref().and_then(|ids| {
                            let keys = source.installed_keys(&update);
                            // The one-owner scan landed immediately. Its neighbours must still agree
                            // with this owner's positions in the retained order.
                            let ordered = source.photos().iter().filter(|key| source.folders().get(&key.folder)
                                .is_some_and(|node| node.path.as_path() == update.dir));
                            let same = (0..ids.len()).filter_map(|i| keys.get(&ids.id_at(i)?)).eq(ordered);
                            same.then_some(keys)
                        });
                        let reply=if let Some(keys) = installed {
                            let photo=rank.map(|rank|source.photos()[rank]);
                            Reply::Updated(ticket,source,keys,photo)
                        } else if let Some(rank)=rank {
                            let cancelled=|| current.load(Ordering::Acquire)!=ticket.request;
                            let other = compared.map_or(partner, |(_, chosen)| chosen[0].and(chosen[1]));
                            let Some(held)=source.pair_range(rank,other) else {continue};
                            let Some(mut prepared)=prepare_range(source,held,rank,&cancelled,|node|read(node)) else {continue};
                            if let Some((old, chosen)) = compared {
                                prepared.reread_replacements = std::array::from_fn(|i| chosen[i].filter(|&new| new != old[i]).map(|new| (old[i], new)));
                            }
                            Reply::Ready(ticket,prepared)
                        } else { Reply::Updated(ticket,source,HashMap::new(),None) };
                        if results.send(reply).is_err() {break;}
                        wake();
                    }
                    Work::Prepare(request, partner) => {
                        let cancelled = || current.load(Ordering::Acquire) != request.ticket.request;
                        if cancelled() { continue; }
                        // A moving window keeps a compared pair together (`OpenSession::pair`); an open keeps its chosen two.
                        let range = if request.ticket.moving { request.snapshot.pair_range(request.rank, partner) }
                            else { request.snapshot.open_range(request.rank, partner) };
                        let Some(range) = range else { continue };
                        let reply = if request.installed.as_ref() == Some(&range) {
                            Reply::Unchanged(request.ticket)
                        } else {
                            let Some(prepared) = prepare_range(request.snapshot, range, request.rank, &cancelled, |node| read(node)) else { continue };
                            Reply::Ready(request.ticket, prepared)
                        };
                        if !cancelled() {
                            if results.send(reply).is_err() { break; }
                            wake();
                        }
                    }
                }
            }
        })?;
        Ok(Self { tx, rx, live, ended, overview })
    }
    fn retire(&self, prepared: PreparedWindow) { let _ = self.tx.send(Work::Retire(Box::new(prepared))); }
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.live.fetch_add(1, Ordering::Release);
        let _ = self.tx.send(Work::Stop);
        // Production drops never join a reader. Tests use a completion deadline, not an indefinite join.
        #[cfg(test)] {
            let end = std::time::Instant::now() + std::time::Duration::from_secs(3);
            while !self.ended.load(Ordering::Acquire) && std::time::Instant::now() < end {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            assert!(self.ended.load(Ordering::Acquire), "opening fixture worker did not end");
        }
    }
}

/// Retains the displayed source independently of whether the Library is shown. The caller polls at
/// the normal tick and accepts through the one photo-list landing. No method runs a reader on the
/// interface thread. Ordinary scans must call `close` or reconcile the source before another move.
pub(crate) struct OpenSession {
    worker: Option<Worker>, reader: Reader, wake: Arc<dyn Fn() + Send + Sync>,
    before_open: Option<Rc<dyn Fn()>>,
    // The other photo of a Compare opened from two chosen photos, from its open until its landing (`accepted`).
    partner: Option<PhotoKey>,
    // A Compare opened from two chosen photos, from its landing (`accepted`) until it ends: the other half's photo, as
    // the photo view reports it at each tick (`compare_beside`). Every moving window keeps it beside the current photo.
    pair: Option<PhotoKey>,
    #[expect(clippy::type_complexity, reason = "the type is written out where it is used; a named alias would only move it")]
    source_revised: Option<Rc<dyn Fn(&Self)>>,
    preferred_order: Option<MergeLayer>,
    preferred_folder_order: Option<FolderOrder>,
    serial: u64, session: u64, pending: Option<Ticket>, source: Option<Arc<Source>>,
    publication_request: Option<std::sync::Weak<Vec<PhotoKey>>>,
    // Only a Show all open subscribes. Closing or replacing this engine session drops its walk.
    joining: Option<VecDeque<Arc<RollSnapshot>>>,
    reveals: VecDeque<(crate::folder_tree::Reveal, bool)>,
    // A branch enters once per photo list, including while its names are still arriving.
    revealed_branches: HashSet<PathBuf>,
    updates: VecDeque<Change>, updating: bool,
    // The installed list's ranks: from its first photo to its last, and (`gap`) those between the two halves' stretches
    // of a Compare further apart than one stretch, which it does not hold (`Held`).
    range: Option<Range<usize>>, gap: Option<Range<usize>>, keys: HashMap<ShotId, PhotoKey>,
    overview_ticket: Option<Ticket>,
    // Newest pointer destination. The ticket identifies the single window being prepared.
    // The requested photo and the other Compare photo that the overview must keep in the list.
    overview_target: Option<(PhotoKey, Option<PhotoKey>)>,
    // The target is the Resume button's (`resume_jump`), not the Sort menu's drag, until it lands or is cancelled: its
    // press, which a later move of the current photo supersedes (`check_resume`).
    overview_explicit: Option<ResumePress>,
    overview_release: Option<(PhotoKey, crate::navigation::NavigationStamp)>,
    // After a far drag landing, let the stage present this slot before replacing it again.
    overview_presenting: Option<usize>,
    displaced: Option<Ticket>,
    pub(crate) overview_dragging: bool,
    source_generation: u64,
    // Built on demand only for a seek in a non-contiguous installed window after a member scan.
    overview_ids: std::cell::OnceCell<HashMap<PhotoKey, ShotId>>,
    last_requested: Option<PhotoKey>, entered: Option<(FolderIx, u32)>, events: Vec<WindowEvent>,
    reread_departed: Vec<ShotId>,
    reread_compare: Option<(Arc<Source>, Held)>,
}
impl OpenSession {
    #[cfg(test)]
    pub(crate) fn for_counter_test() -> Self {
        Self::with_reader(Arc::new(|| {}), Arc::new(|n| PreparedFolder::from_peek(n, ReviewPeek::Absent)))
    }
    pub(crate) fn new(wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self::with_reader(wake, Arc::new(PreparedFolder::read))
    }
    pub(super) fn with_reader(wake: Arc<dyn Fn() + Send + Sync>, reader: Reader) -> Self {
        Self { worker: None, reader, wake, before_open: None, partner: None, pair: None, source_revised: None, preferred_order: None, preferred_folder_order: None, serial: 0, session: 0, pending: None, source: None, reveals: VecDeque::new(), revealed_branches: HashSet::new(), updates: VecDeque::new(), updating: false,
            publication_request: None, joining: None,
            overview_ids: Default::default(), overview_ticket: None, overview_target: None, overview_explicit: None, overview_release: None, overview_presenting: None, displaced: None, overview_dragging: false, source_generation: 0, range: None, gap: None, keys: HashMap::new(), last_requested: None, entered: None, events: Vec::new(),
            reread_departed: Vec::new(), reread_compare: None }
    }
    /// A one-folder landing precedes its worker reply; its tile facts need a rebuild at that reply.
    pub(crate) fn on_source_revised(&mut self, changed: Rc<dyn Fn(&Self)>) { self.source_revised = Some(changed); }
    pub(crate) fn before_open(&mut self, boundary: Rc<dyn Fn()>) { self.before_open = Some(boundary); }
    #[cfg(test)]
    pub(crate) fn open_at_rank(&mut self, source: Arc<RollSnapshot>, rank: usize) -> std::io::Result<bool> {
        self.open_with_partner(source, rank, None)
    }
    /// Prepare a cancellable change of list without taking the installed window away from navigation.
    /// Only the worker settings and order preferences are needed until the new window can land.
    pub(crate) fn replacement(&self) -> Self {
        let mut next = Self::with_reader(self.wake.clone(), self.reader.clone());
        next.preferred_order = self.preferred_order;
        next.preferred_folder_order = self.preferred_folder_order;
        next.session = self.session;
        next.serial = self.serial;
        next.source_generation = self.source_generation;
        next
    }

    /// The ordinary explicit-open boundary belongs to the accepted replacement, never a cancelled one.
    pub(crate) fn replace_with(&mut self, mut next: Self) {
        if let Some(boundary) = &self.before_open { boundary(); }
        next.before_open = self.before_open.take();
        next.source_revised = self.source_revised.take();
        *self = next;
    }

    /// An explicit Compare keeps its second identity through any preferred-order rebuild.
    pub(crate) fn open_with_partner(&mut self, source: Arc<RollSnapshot>, rank: usize,
        partner: Option<PhotoKey>) -> std::io::Result<bool> {
        if rank >= source.order.photos.len() { return Ok(false); }
        if let Some(boundary) = &self.before_open { boundary(); }
        self.close();
        self.partner = partner;
        if self.worker.is_none() { self.worker = Some(Worker::new(self.reader.clone(), self.wake.clone())?); }
        self.session = self.session.wrapping_add(1);
        let photo = source.order.photos[rank];
        let layer = self.preferred_order.unwrap_or(source.merge_layer);
        let folder_order = self.preferred_folder_order.unwrap_or(source.folder_order);
        let picked = layer != source.merge_layer || (source.cut == Cut::Folder && folder_order != source.folder_order);
        self.source = Some(Source::new(source));
        if picked {
            self.last_requested = Some(photo);
            self.start_change(Change::Order { layer, folder_order, sort: None, photo, shared: None, partner }, false);
        } else {
            self.request(rank, false, partner);
        }
        Ok(true)
    }
    #[cfg(test)]
    pub(crate) fn open_at_photo(&mut self, source: Arc<RollSnapshot>, photo: PhotoKey) -> std::io::Result<bool> {
        let Some(&rank) = source.order.ranks.get(&photo) else { return Ok(false) };
        self.open_at_rank(source, rank)
    }
    fn adopt_source(&mut self,source:Arc<Source>) {
        if self.source.as_ref().is_none_or(|old| !Arc::ptr_eq(old, &source)) {
            self.source_generation = self.source_generation.wrapping_add(1);
        }
        if let Some(old)=self.source.replace(source) {
            if let Some(worker)=&self.worker {let _=worker.tx.send(Work::RetireSource(old));}
        }
    }
    fn request(&mut self, rank: usize, moving: bool, partner: Option<PhotoKey>) {
        let (Some(source), Some(worker)) = (&self.source, &self.worker) else { return };
        self.serial = self.serial.wrapping_add(1);
        let ticket = Ticket { session: self.session, request: self.serial, moving };
        worker.live.store(ticket.request, Ordering::Release);
        self.last_requested = source.photos().get(rank).copied();
        self.pending = Some(ticket);
        let partner = partner.or(self.pair);
        let _ = worker.tx.send(Work::Prepare(Request {ticket, snapshot: source.clone(), rank, installed: self.held()}, partner));
    }
    /// The installed list's ranks (`Held`).
    fn held(&self) -> Option<Held> { Some((self.range.clone()?, self.gap.clone())) }
    pub(crate) fn member(&self,dir:&std::path::Path) -> Option<Node> { self.source.as_ref()?.node(dir).cloned() }
    /// THE PHOTO LIST AS A PERSON CAN STEP THROUGH IT: every folder of the whole order the list was opened from (the
    /// window installed around the current photo is only a part of it, and moves as the person steps), each with the
    /// rows of its photos in that order, in folder order. The sidecar switch's catch-up counts and writes over it
    /// (`xmp_catch_up.rs`). `None`: no list.
    pub(crate) fn list_folders(&self) -> Option<ListFolders> {
        let source = self.source.as_ref()?;
        let mut rows: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        for key in source.photos() { rows.entry(key.folder).or_default().push(key.row); }
        let folders = rows.into_iter().filter_map(|(ix, rows)| Some((source.folders().get(&ix)?.clone(), rows))).collect();
        Some(ListFolders { stamp: (self.session, self.source_generation, Arc::as_ptr(source) as usize), folders })
    }
    /// The working photo list owns the new rows of an accepted member scan.
    pub(crate) fn member_marks(&self, capacity: usize) -> Option<crate::roll_model::MarkSelection> {
        Some(crate::roll_model::MarkSelection::from_origin(self.source.as_ref()?.clone(), capacity))
    }

    pub(crate) fn edit_revised_marks(&self, ix: u32, live: &crate::library_record::FolderRecord, name: &str, marks: u8) {
        if let Some(source) = &self.source { source.edit_revised_marks(ix,live,name,marks); }
    }
    pub(super) fn reconcile(&mut self,mut update:Update) -> bool {
        let Some(source) = self.source.as_ref().filter(|s|s.node(&update.dir).is_some()) else { return false };
        if update.reread {
            // A newer successful listing of the same member replaces its earlier disappearance facts.
            self.reread_departed.retain(|id| self.keys.get(id).is_some_and(|key| {
                source.folders().get(&key.folder).is_some_and(|node| node.path.as_path() != update.dir)
            }));
            self.reread_departed.append(&mut update.departed);
            if !self.reread_departed.is_empty() && self.reread_compare.is_none() {
                self.reread_compare = self.held().map(|held| (source.clone(), held));
                self.pair = update.compared_other.or(self.pair);
            }
        }
        self.cancel_released_overview();
        self.updates.push_back(Change::Listing(update, self.reread_compare.clone()));
        if !self.updating { self.start_update(); }
        true
    }
    fn start_update(&mut self) {
        if let Some(change) = self.updates.pop_front() {
            self.start_change(change, true);
        }
    }
    fn start_change(&mut self, change: Change, moving: bool) {
        self.cancel_released_overview();
        self.serial=self.serial.wrapping_add(1);
        let ticket=Ticket {session:self.session,request:self.serial,moving};
        self.pending=Some(ticket);self.updating=true;
        let worker=self.worker.as_ref().unwrap();worker.live.store(ticket.request,Ordering::Release);
        let _=worker.tx.send(Work::Change(ticket,self.source.as_ref().unwrap().clone(),change,self.pair));
    }
    pub(crate) fn installed_session(&self) -> Option<u64> {
        (!self.keys.is_empty()).then_some(self.session)
    }

    pub(crate) fn reveal_shown(&mut self, feeder: &crate::folder_tree::Feeder, hide_helpers: bool) {
        let Some(root) = self.root().filter(|_| !self.keys.is_empty()) else { return };
        for (branch, parent) in feeder.shown_branches(&root) {
            if self.revealed_branches.insert(branch.to_owned()) {
                self.reveals.push_back((feeder.shared_reveal(branch, parent), hide_helpers));
            }
        }
    }

    fn poll_reveal(&mut self, current: Option<PhotoKey>) {
        let Some(photo) = current else { return };
        let Some((reveal, _)) = self.reveals.front() else { return };
        let Some(listed) = reveal.listed() else { return };
        let (reveal, hide_helpers) = self.reveals.pop_front().unwrap();
        let Ok(rows) = listed.rows else { return };
        if rows.len() < 2 { return; }
        let family = source::Family { branch: reveal.branch, was_holder: reveal.was_holder, rows,
            registry: FolderIx::registry(), hide_helpers };
        let installed = self.source.clone().zip(self.held());
        self.updates.push_back(Change::Reveal { family, photo, installed });
        if !self.updating { self.start_update(); }
    }

    pub(crate) fn prefer_folder_order(&mut self, order: FolderOrder) {
        self.preferred_folder_order = Some(order);
    }
    pub(crate) fn prefer_order(&mut self, layer: MergeLayer) {
        self.preferred_order = Some(layer);
    }
    pub(crate) fn order_target(&self, current: Option<ShotId>) -> Option<PhotoKey> {
        if self.pending.is_some_and(|ticket| !ticket.moving) {
            self.last_requested
        } else {
            current.and_then(|id| self.photo(id))
        }
    }
    pub(crate) fn switch_order(&mut self, layer: MergeLayer, photo: PhotoKey, shared: Option<SharedOrder>) {
        self.switch_sort(layer, None, photo, shared);
    }
    pub(crate) fn switch_sort(&mut self, layer: MergeLayer, sort: Option<crate::roll_model::PhotoSort>,
        photo: PhotoKey, shared: Option<SharedOrder>) {
        let Some(source) = &self.source else { return };
        let folder_order = self.preferred_folder_order.unwrap_or(source.folder_order);
        self.cancel_released_overview();
        let change = Change::Order { layer, folder_order, sort, photo, shared, partner: self.partner.or(self.pair) };
        if self.pending.is_some_and(|ticket| !ticket.moving) {
            // The tile still opens the photo view when its chosen order lands.
            self.start_change(change, false);
            return;
        }
        self.updates.push_back(change);
        if !self.updating { self.start_update(); }
    }
    pub(crate) fn root(&self) -> Option<Arc<PathBuf>> {
        Some(self.source.as_ref()?.original.folders.get(&0)?.path.clone())
    }
    /// The list on screen can extend above the original walk after revealing neighbours.
    pub(crate) fn scope_root(&self) -> Option<&std::path::Path> {
        Some(self.source.as_ref()?.overview_root())
    }
    /// Check the full order, not just the loaded window. A Compare seam or an
    /// outstanding change of order has no reliable pair of edges.
    pub(crate) fn folder_edges(&self) -> Option<(&std::path::Path, [bool; 2])> {
        let source = self.source.as_ref()?;
        if !self.reveals.is_empty() || self.joining() || self.pending.is_some() || self.updating
            || self.gap.is_some() || !source.original.list_final() {
            return None;
        }
        let range = self.range.as_ref()?;
        Some((source.overview_root(), [range.start == 0, range.end == source.photos().len()]))
    }
    pub(super) fn photo_sort(&self) -> Option<crate::roll_model::PhotoSort> {
        self.source.as_ref().map(|s| s.photo_sort())
    }
    pub(crate) fn timeline_origin(&self) -> bool {
        self.source.as_ref().is_some_and(|s| s.original.cut != Cut::Folder)
    }
    pub(crate) fn timeline_installed(&self) -> bool {
        !self.keys.is_empty() && self.timeline_origin()
    }

    pub(crate) fn begin_join(&mut self) {
        if self.source.as_ref().is_some_and(|s| !s.original.list_final()) {
            self.joining = Some(VecDeque::new());
        }
    }

    pub(crate) fn joining(&self) -> bool { self.joining.is_some() }

    pub(crate) fn joining_root(&self) -> Option<Arc<PathBuf>> {
        self.joining.as_ref()?;
        self.root()
    }

    /// Record publications in the order the roll displays them, even when opening, rereading a
    /// member or preparing another window. Only an accepted source can acknowledge a publication.
    pub(crate) fn observe_join(&mut self, folder: Option<&std::path::Path>, list: Option<Arc<RollSnapshot>>) {
        let Some(queue) = &mut self.joining else { return };
        let held = &self.source.as_ref().unwrap().original;
        if (!self.keys.is_empty() && !super::library_installed()) || held.folders.get(&0).map(|n| n.path.as_path()) != folder {
            self.joining = None;
            return;
        }
        let Some(list) = list else { return };
        if !held.same_walk(&list) || list.progress == crate::roll_model::Progress::Cancelled
            || list.cut != held.cut {
            self.joining = None;
            return;
        }
        // The mounted view can briefly still display an older frame of this same walk.
        let newest = queue.back().map_or(held.as_ref(), Arc::as_ref);
        if list.revision < newest.revision || (list.revision == newest.revision
            && list.review_counts.source_revision < newest.review_counts.source_revision) { return; }
        while queue.front().is_some_and(|s| held.same_publication(s)) { queue.pop_front(); }
        if queue.is_empty() && held.same_publication(&list) {
            if !self.keys.is_empty() && self.pending.is_none() && held.list_final() { self.joining = None; }
        } else if queue.back().is_none_or(|s| !s.same_publication(&list)) {
            queue.push_back(list);
        }
    }

    /// Drain in order using the photo that is on screen now, including after a member reread.
    pub(crate) fn follow_join(&mut self, photo: PhotoKey) {
        if self.pending.is_some() || !self.updates.is_empty() || self.keys.is_empty() { return; }
        let Some(next) = self.joining.as_ref().and_then(|q| q.front()).cloned() else { return };
        let source = self.source.as_ref().unwrap();
        if !next.order.ranks.contains_key(&photo) && source.original.order.ranks.contains_key(&photo) {
            // The new filter excludes this photo. Its retained list stays on screen.
            self.joining = None;
            return;
        }
        if !self.compatible_order(&next) {
            // A sort pick already changed the engine. Skip the old order while its new one arrives.
            self.joining.as_mut().unwrap().pop_front();
            return;
        }
        #[cfg(test)]
        if BUSY.with(std::cell::Cell::get) { return; }
        self.request_publication(&next, photo);
    }

    fn compatible_order(&self, snapshot: &RollSnapshot) -> bool {
        let Some(source) = self.source.as_ref() else { return false };
        if snapshot.cut == Cut::Folder {
            source.original.cut == Cut::Folder && source.layer == snapshot.merge_layer
                && source.photo_sort() == snapshot.folder_sort && source.folder_order == snapshot.folder_order
        } else {
            self.timeline_origin() && snapshot.order.timeline.as_ref().is_none_or(|index| index.sort() == source.photo_sort())
        }
    }

    /// Called before polling a moving landing. New order identities supersede in-flight
    /// date work. Member scans and explicit order picks finish through their existing queue.
    /// Show all delivers its ordered queue separately through `follow_join`.
    pub(crate) fn follow_order(&mut self, snapshot: &Arc<RollSnapshot>, photo: PhotoKey) {
        #[cfg(test)]
        if BUSY.with(std::cell::Cell::get) { return; }
        let Some(source) = self.source.as_ref() else { return };
        if self.keys.is_empty() || self.updating && self.publication_request.is_none() || !self.updates.is_empty() { return; }
        if !self.compatible_order(snapshot) { return; }
        let entries_only = snapshot.cut == Cut::Folder && !snapshot.folder_order.needs_photo_facts(snapshot.folder_sort.0);
        if entries_only && source.original.progress != Progress::Walking { return; }
        let order = &snapshot.order.photos;
        // Completion can reuse the same photo order. Adopt it once so an entry-based list stops following.
        if self.publication_request.as_ref().map_or_else(|| Arc::ptr_eq(&source.original.order.photos, order)
            && (!entries_only || source.original.progress == snapshot.progress),
            |pending| pending.ptr_eq(&Arc::downgrade(order))) { return; }
        // Folder and row numbers belong to one walk. Its root path allocation survives every
        // date publication, but even a fresh walk of the same path has a different allocation.
        if !source.original.same_walk(snapshot) { return; }
        if !snapshot.order.ranks.contains_key(&photo) && source.original.order.ranks.contains_key(&photo) { return; }
        self.request_publication(snapshot, photo);
    }

    fn request_publication(&mut self, snapshot: &Arc<RollSnapshot>, photo: PhotoKey) {
        self.publication_request = Some(Arc::downgrade(&snapshot.order.photos));
        self.last_requested = Some(photo);
        // An ordinary one-folder rescan can temporarily install only that owner's keys
        // inside a wider Library list. Only a contiguous installed run may skip landing.
        let installed = self.held().filter(|held| super::parts(held).iter().map(Range::len).sum::<usize>() == self.keys.len());
        self.start_change(Change::PublishedOrder { snapshot: snapshot.clone(), photo, installed, joining: self.joining.is_some() }, true);
    }
    pub(crate) fn counter(&self, id: Option<ShotId>) -> crate::ui::LibraryCounter {
        let Some(source) = &self.source else { return Default::default() };
        let rank = id.and_then(|id| self.photo(id)).and_then(|p| source.ranks().get(&p).copied());
        crate::counter_order::facts(source.layer, source.multiple(), rank, source.photos().len())
    }
    pub(crate) fn active(&self) -> bool { self.source.is_some() }
    /// Whether this roll supplies publications to the photo list. A fresh walk of the same path
    /// has different folder and row numbers.
    pub(crate) fn roll_subscriptions(&self, roll: &RollSnapshot) -> (bool, bool) {
        if !self.source.as_ref().is_some_and(|s| s.original.same_walk(roll)) { return (false, false); }
        // A new sort can still be arriving while Show all waits for more folders.
        (self.joining(), self.compatible_order(roll))
    }
    /// This list opened before discovery ended and has yet to adopt its final publication.
    pub(crate) fn follows_walk(&self, roll: &RollSnapshot) -> bool {
        self.source.as_ref().is_some_and(|source| source.original.progress == Progress::Walking)
            && self.roll_subscriptions(roll).1
    }
    /// The roll's list the engine holds now (the one it opened, or the newest it followed).
    pub(crate) fn held_list(&self) -> Option<Arc<RollSnapshot>> { self.source.as_ref().map(|source| source.original.clone()) }
    pub(crate) fn valid(&self, ticket: Ticket) -> bool { (self.pending == Some(ticket) || self.overview_ticket == Some(ticket)) && ticket.session == self.session }
    pub(crate) fn photo(&self, id: ShotId) -> Option<PhotoKey> { self.keys.get(&id).copied() }
    pub(crate) fn position(&self, photo: PhotoKey) -> Option<Position> {
        let source = self.source.as_ref()?;
        Some(Position {rank: *source.ranks().get(&photo)?, total: source.photos().len()})
    }
    /// The installed Library index resolves to the source order, including ranks outside this window. Without one (a
    /// folder opened outside the Library) a step past its last photo is its end.
    pub(super) fn note_forward_edge(&mut self, local: usize, installed: Option<&ShotIndex>) {
        let at_end = match installed {
            Some(index) => self.reveals.is_empty() && self.pending.is_none() && index.id_at(local)
                .and_then(|id| self.photo(id))
                .and_then(|photo| self.position(photo))
                .is_some_and(|p| p.rank + 1 == p.total),
            None => true,
        };
        if at_end {
            self.events.push(WindowEvent::EndOfList);
        }
    }
    pub(super) fn divider_name(&self, id: ShotId) -> Option<&str> {
        self.source.as_ref()?.divider_name(self.photo(id)?)
    }
    pub(crate) fn return_point(&self, photo: PhotoKey) -> Option<ReturnPoint> {
        let source = self.source.as_ref()?;
        let original = &source.original;
        let photo = if original.order.ranks.contains_key(&photo) { photo } else {
            // A later publication of the original walk may now show a revealed owner.
            if !source.ranks().contains_key(&photo) { return None; }
            let member = source.folders().get(&photo.folder)?;
            let node = original.folders.values().find(|n| n.record.folder == member.record.folder)?;
            PhotoKey { folder: node.ix, row: node.record.named_row(member.record.name(photo.row as usize))? }
        };
        Some(ReturnPoint { snapshot: original.clone(), photo, rank: *original.order.ranks.get(&photo)? })
    }
    /// Call when the actual current photo changes. A stationary view never queues another request;
    /// the worker also compares calculated ranges before reconstructing any list or reading state.
    pub(crate) fn navigate(&mut self, photo: PhotoKey) {
        if self.overview_dragging || self.overview_waiting() { return; }
        let Some(position) = self.position(photo) else { return };
        let source = self.source.as_ref().unwrap();
        let node = &source.folders()[&photo.folder];
        if self.entered.map(|(owner, _)| owner) != Some(node.record.folder) {
            let run = source.run(photo.folder);
            if let Some((_, previous)) = self.entered {
                self.events.push(WindowEvent::FolderEntered {folder: node.record.folder, path: (*node.path).clone(),
                    cut: source.notice_cut(), top: source.original.folders[&0].path.clone(),
                    entered_run: source.run(previous).map(|(ix,_)| ix) != run.map(|(ix,_)| ix),
                    place: run.map_or_else(|| Arc::from([]), |(_,place)| place.clone())});
            }
        }
        self.entered = Some((node.record.folder, photo.folder));
        if self.pending.is_some() || self.last_requested == Some(photo) { return; }
        let Some(range) = &self.range else { return };
        if let Some(other) = self.pair.and_then(|key| self.position(key)).map(|p| p.rank) {
            let span = position.rank.abs_diff(other) + 1;
            if span < WINDOW_TARGET {
                // The two halves' own stretches (`gap`) become one stretch, now that one holds the pair.
                if self.gap.is_some() {
                    self.request(position.rank, true, None);
                    return;
                }
                // Both halves stay in the stretch (`Source::pair_range`). Move it only once an end of the pair has
                // under a quarter of the room left over (and the stepped photo none), so a step near the edge does not
                // make a new list each time.
                let spare = WINDOW_TARGET - span;
                let short = |rank: usize, least: usize| (range.start > 0 && rank < range.start + least)
                    || (range.end < position.total && rank + least >= range.end);
                if short(position.rank, (spare / 4).max(1)) || short(other, spare / 4) { self.request(position.rank, true, None); }
                return;
            }
        }
        // The stepped photo's own stretch: the whole list, or its half's when each half has its own (`gap`). A new list
        // keeps the other half's stretch where it is (`Source::pair_range`).
        let part = match &self.gap {
            Some(gap) if position.rank >= gap.end => gap.end..range.end,
            Some(gap) => range.start..gap.start,
            None => range.clone(),
        };
        let near_start = part.start > 0 && position.rank < part.start.saturating_add(WINDOW_MARGIN);
        let near_end = part.end < position.total && position.rank.saturating_add(WINDOW_MARGIN) >= part.end;
        if near_start || near_end { self.request(position.rank, true, None); }
    }
    /// Read the current photo and Compare partner at acceptance. If navigation overtook the
    /// proposed window, discard it on the worker and prepare around the latest photos.
    /// Leave an automatic proposal queued while a menu/drag/operation holds ordinary passive
    /// landings. Its current-photo choice is made only when that hold ends. Explicit opens proceed.
    #[cfg(test)]
    pub(crate) fn poll_with_hold(&mut self, current: Option<PhotoKey>, held: bool) -> Option<ReadyWindow> {
        self.poll_with_holds(current, support::LandingHolds { modal_open: held, ..Default::default() })
    }
    pub(crate) fn poll_with_holds(&mut self, current: Option<PhotoKey>, holds: support::LandingHolds) -> Option<ReadyWindow> {
        self.poll_reveal(current);
        if let Some(wanted) = self.overview_ticket {
            // The overview owns only the Sort hold. Every other hold applies through release and dismissal.
            if self.overview_presenting.is_some() || (support::LandingHolds { sort_open: false, ..holds }).any() { return None; }
            let worker = self.worker.as_ref()?;
            let (ticket, prepared) = worker.overview.ready.lock().unwrap().take()?;
            if ticket == wanted {
                let rank = self.pending_overview_rank()?;
                // If possible, use this finished window to show the newest target immediately.
                let slot = |rank| super::slot_at(&prepared.range, prepared.gap.as_ref(), rank);
                let start = if let Some(start) = slot(rank) {
                    start
                } else if self.overview_dragging {
                    slot(self.position(prepared.target)?.rank)?
                } else {
                    // The final choice lies beyond this intermediate window. Skip its visible swap.
                    worker.retire(prepared);
                    self.prepare_overview(rank);
                    return None;
                };
                return Some(ReadyWindow { ticket, prepared, start, overview: true, overview_half: None, reread_departed: Vec::new() });
            }
            worker.retire(prepared);
            return None;
        }
        if holds.any() && self.pending.is_some_and(|ticket|ticket.moving) { return None; }
        loop {
            let reply = self.worker.as_ref()?.rx.try_recv().ok()?;
            // A pending member scan or order publication can have recognized the PREVIOUS window.
            // After an overview landing its source is still authoritative, but that shortcut no longer is.
            let reply = match reply {
                Reply::SameWindow(t, source, _) | Reply::Updated(t, source, _, _)
                    if self.displaced == Some(t) && self.valid(t) && !source.photos().is_empty() => {
                        let rank = current.and_then(|key| source.ranks().get(&key).copied()
                            .or_else(|| self.position(key).map(|p| p.rank.min(source.photos().len() - 1)))).unwrap_or(0);
                        self.adopt_source(source);
                        self.range = None;
                        self.gap = None;
                        self.publication_request = None;
                        self.updating = false;
                        self.request(rank, true, None);
                        continue;
                    }
                other => other,
            };
            let (ticket, prepared) = match reply {
                Reply::Unchanged(ticket) => {
                    if self.valid(ticket) {
                        self.pending = None;
                        self.updating = false;
                        self.start_update();
                    }
                    continue;
                }
                Reply::SameWindow(ticket, source, (range, gap)) => {
                    if self.valid(ticket) {
                        let counter_changed = self.range.as_ref() != Some(&range) || self.source.as_ref()
                            .is_some_and(|old| old.photos().len() != source.photos().len() || old.multiple() != source.multiple());
                        self.adopt_source(source);
                        self.range = Some(range);
                        self.gap = gap;
                        self.pending = None;
                        self.publication_request = None;
                        self.updating = false;
                        if counter_changed {
                            if let Some(changed) = &self.source_revised { changed(self); }
                        }
                        if !self.updates.is_empty() { self.start_update(); }
                        else if let Some(photo) = current { self.navigate(photo); }
                    } else if let Some(worker) = &self.worker {
                        let _ = worker.tx.send(Work::RetireSource(source));
                    }
                    continue;
                }
                Reply::Updated(ticket,source,keys,photo) => {
                    if self.valid(ticket) {
                        self.adopt_source(source);self.overview_ids.take();self.keys=keys;self.pending=None;self.updating=false;
                        if self.keys.is_empty() { self.joining = None; }
                        if let Some(changed) = &self.source_revised { changed(self); }
                        let source=self.source.as_ref().unwrap();
                        let mut ranks=self.keys.values().filter_map(|key|source.ranks().get(key)).copied();
                        self.range=ranks.next().map(|first|ranks.fold(first..first+1,|r,k|r.start.min(k)..r.end.max(k+1)));
                        self.gap=None;
                        self.last_requested=None;
                        if !self.updates.is_empty() {self.start_update();}
                        else if let Some(photo)=photo {self.navigate(photo);}
                    }
                    continue;
                }
                Reply::Ready(ticket, prepared) => (ticket, prepared),
            };
            if self.pending != Some(ticket) || ticket.session != self.session {
                self.worker.as_ref().unwrap().retire(prepared); continue;
            }
            if self.publication_request.take().is_some() || self.source.as_ref().is_some_and(|old| !Arc::ptr_eq(old, &prepared.source)) {
                // A retry must rebuild against the new source even if the window bounds match.
                self.range = None;
                self.gap = None;
            }
            self.adopt_source(prepared.source.clone());
            self.updating=false;
            if !self.updates.is_empty() {
                self.worker.as_ref().unwrap().retire(prepared);self.start_update();continue;
            }
            // A refreshed listing may remove the current photo. Its worker chooses the nearest
            // remaining rank. A still-present current photo always wins over that fallback.
            let present = |key: PhotoKey| {
                if prepared.source.ranks().contains_key(&key) { Some(key) }
                else { prepared.reread_replacements.iter().flatten().find_map(|&(old, new)| (old == key).then_some(new)) }
            };
            let selected = if ticket.moving {
                current.and_then(present).or(Some(prepared.target))
            } else { Some(prepared.target) };
            // The other half can move while the worker runs. Retry if both photos still have ranks
            // but the prepared stretches omit the latest partner. Actual removals use the ordinary fallback.
            let partner = if ticket.moving && (selected == current || !self.reread_departed.is_empty()) {
                self.pair.and_then(present)
            } else {
                None
            };
            let partner_outside = partner.and_then(|key| prepared.source.ranks().get(&key)).is_some_and(|rank| {
                    !prepared.range.contains(rank) || prepared.gap.as_ref().is_some_and(|gap| gap.contains(rank))
                });
            let Some(start) = selected.filter(|_| !partner_outside)
                .and_then(|key| prepared.keys.iter().position(|k| *k == key)) else {
                self.pending = None;
                let retry = current.and_then(present).and_then(|key| self.position(key)).map(|p|p.rank);
                self.worker.as_ref().unwrap().retire(prepared);
                if let Some(rank) = retry { self.request(rank, true, partner); }
                continue;
            };
            return Some(ReadyWindow {ticket, prepared, start, overview: false, overview_half: None, reread_departed: self.reread_departed.clone()});
        }
    }
    #[cfg(test)]
    pub(crate) fn poll(&mut self, current: Option<PhotoKey>) -> Option<ReadyWindow> {
        self.poll_with_hold(current, false)
    }

    /// The landing calls this only after list/index/context are installed together. `current` is
    /// resolved again by that landing if it can run callbacks between poll and installation.
    pub(crate) fn accepted(&mut self, ready: &ReadyWindow, index: &ShotIndex) -> bool {
        if !self.valid(ready.ticket) { return false; }
        // The two chosen photos landed: their Compare now follows its halves until it ends.
        if let Some(partner) = self.partner.take() { self.pair = Some(partner); }
        assert_eq!(index.len(), ready.prepared.keys.len());
        self.overview_ids.take();
        self.keys = ready.prepared.keys.iter().enumerate().filter_map(|(i,key)| Some((index.id_at(i)?, *key))).collect();
        self.range = Some(ready.prepared.range.clone());
        self.gap = ready.prepared.gap.clone();
        super::write_gate::set_seam(self.gap.as_ref().map(|gap| gap.start - ready.prepared.range.start));
        let photo = ready.prepared.keys[ready.start];
        self.events.push(WindowEvent::WindowMoved {range: ready.prepared.range.clone(), photo});
        if ready.overview {
            self.displaced = self.pending;
            self.last_requested = Some(photo);
            self.overview_presenting = self.overview_dragging.then_some(ready.start);
            self.overview_ticket = None;
            if let Some((_, Some(other))) = self.overview_target { self.pair = Some(other); }
            if self.overview_target.is_some_and(|(target, _)| target == photo) {
                self.overview_target = None;
                self.overview_release = None;
                self.overview_explicit = None;
            } else if let Some(rank) = self.pending_overview_rank() {
                self.prepare_overview(rank);
            }
        } else {
            self.pending = None;
            self.clear_reread_departures();
            self.navigate(photo);
        }
        true
    }
    pub(super) fn push_event(&mut self, event: WindowEvent) {
        if !self.events.contains(&event) { self.events.push(event); }
    }
    pub(crate) fn take_events(&mut self) -> Vec<WindowEvent> { std::mem::take(&mut self.events) }
    /// The photo view's Compare at each tick, before `navigate` (`library_bridge::poll_opening`): the other half's photo,
    /// `None` with Compare off. A Compare opened from two chosen photos follows its other half until Compare ends; any
    /// other Compare is not followed.
    pub(crate) fn compare_beside(&mut self, other: Option<PhotoKey>) {
        if self.pair.is_some() { self.pair = other; }
    }
    fn clear_reread_departures(&mut self) {
        self.reread_departed.clear();
        if let Some((source, _)) = self.reread_compare.take() {
            if let Some(worker) = &self.worker {
                let _ = worker.tx.send(Work::RetireSource(source));
            }
        }
    }
    pub(crate) fn close(&mut self) {
        self.partner = None;
        self.pair = None;
        self.serial = self.serial.wrapping_add(1);
        if let Some(worker) = &self.worker {
            worker.live.store(self.serial, Ordering::Release);
            if let Some(source) = self.source.take() { let _ = worker.tx.send(Work::RetireSource(source)); }
        } else { self.source = None; }
        self.publication_request = None;
        self.joining = None;
        self.cancel_overview(); self.displaced = None; self.overview_dragging = false; self.overview_ids.take();
        self.pending = None; self.range = None; self.gap = None; self.keys.clear(); self.last_requested = None;
        self.reveals.clear();
        self.revealed_branches.clear();
        self.entered = None; self.events.clear(); self.updates.clear(); self.updating=false;
        self.clear_reread_departures();
    }
}
impl Drop for OpenSession { fn drop(&mut self) { self.close(); } }

#[path = "overview.rs"]
mod overview;

#[cfg(test)]
#[path = "reveal_tests.rs"]
mod reveal_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};
    fn session() -> OpenSession {
        OpenSession::with_reader(Arc::new(||{}), Arc::new(|node|PreparedFolder::from_peek(node, ReviewPeek::Absent)))
    }
    /// The engine's acceptance of a landed list, as the landing makes it.
    fn install(session: &mut OpenSession, ready: &ReadyWindow) {
        let index = ShotIndex::first(ready.prepared.keys.len()).owned_each(ready.prepared.owners.clone());
        assert!(session.accepted(ready, &index));
    }
    /// One tick of the photo view after a step (`library_bridge::poll_opening`): the other half's photo, then the current
    /// one; a list the step asks for is waited for and installed. Whether a new list landed.
    fn tick(session: &mut OpenSession, moved: PhotoKey, other: PhotoKey) -> bool {
        session.compare_beside(Some(other));
        session.navigate(moved);
        let end = Instant::now() + Duration::from_secs(10);
        while session.pending.is_some() {
            if let Some(ready) = session.poll(Some(moved)) { install(session, &ready); return true; }
            assert!(Instant::now() < end, "the asked list never arrived");
            std::thread::sleep(Duration::from_millis(1));
        }
        false
    }
    /// A Compare of two chosen photos close together (A at `a`, B beside it), then B stepped away to `b` until each half
    /// has its own stretch.
    fn apart(session: &mut OpenSession, source: &Arc<RollSnapshot>, a: usize, b: usize) {
        let key = |rank: usize| source.order.photos[rank];
        session.open_with_partner(source.clone(), a, Some(key(a + 1))).unwrap();
        let opened = wait(session, None);
        install(session, &opened);
        for rank in a + 2..=b {
            tick(session, key(rank), key(a));
            assert!(holds(session, a) && holds(session, rank), "A at {a} and B at {rank} both held");
        }
        assert!(session.gap.is_some(), "two stretches");
    }
    /// Whether the installed list holds the photo at `rank` (inside its ranks and not between the two halves' stretches).
    fn holds(session: &OpenSession, rank: usize) -> bool {
        session.range.as_ref().is_some_and(|r| r.contains(&rank)) && !session.gap.as_ref().is_some_and(|g| g.contains(&rank))
    }
    fn wait(session: &mut OpenSession, current: Option<PhotoKey>) -> ReadyWindow {
        let end = Instant::now() + Duration::from_secs(10);
        loop { if let Some(ready) = session.poll(current) { return ready; }
            assert!(Instant::now() < end, "opening window never arrived"); std::thread::sleep(Duration::from_millis(1)); }
    }

    /// A click near the edge of a centred window would leave its second selection outside.
    #[test]
    fn comparing_two_photos_at_opposite_edges_of_one_window_prepares_both() {
        let source = super::super::tests::snapshot(vec![500; 16]);
        let (pressed, other) = (1500, 5499);
        let mut session = session();
        session.open_with_partner(source.clone(), pressed, Some(source.order.photos[other])).unwrap();
        let ready = wait(&mut session, None);
        assert_eq!(ready.prepared.keys[ready.start], source.order.photos[pressed]);
        assert!(ready.prepared.keys.contains(&source.order.photos[other]));
        assert!(ready.prepared.keys.len() < source.order.photos.len(), "the pair uses one ordinary window");
    }

    /// TWO CHOSEN PHOTOS FAR APART OPEN IN COMPARE (the owner, 3 December 2026: "why give compare a limit at all? it should
    /// be able to compare any photos"): the photo view already open on another photo, then a Compare of two photos about
    /// three stretches apart. The list that lands holds each photo's own stretch, exactly as an open of that photo alone
    /// makes it, one after the other, and none of the photos between them; the pressed photo is the one shown; the place
    /// where the second stretch starts is the installed list's seam (`library_open::seam`).
    ///
    /// FALSIFIER (run red once): `Source::open_range` without its `two_stretches` line (the pressed photo's stretch alone,
    /// as before 3 December 2026): the other photo is not in the list.
    #[test]
    fn two_chosen_photos_far_apart_open_with_each_ones_own_stretch() {
        let source = super::super::tests::snapshot(vec![500; 30]);
        let mut open = session();
        open.open_at_rank(source.clone(), 500).unwrap();
        let installed = wait(&mut open, None);
        install(&mut open, &installed);
        let (pressed, other) = (1_500, 13_000);
        open.open_with_partner(source.clone(), pressed, Some(source.order.photos[other])).unwrap();
        let ready = wait(&mut open, None);
        assert_eq!(ready.prepared.keys[ready.start], source.order.photos[pressed], "the pressed photo is shown");
        let own = |rank| rank_window(&source, rank, WINDOW_TARGET).unwrap();
        let expected: Vec<PhotoKey> = own(pressed).chain(own(other)).map(|r| source.order.photos[r]).collect();
        assert!(own(pressed).end < own(other).start, "the two stretches are apart");
        assert_eq!(ready.prepared.keys, expected, "each photo's own stretch, one after the other, nothing between");
        let index = Arc::new(ShotIndex::first(ready.prepared.keys.len()).owned_each(ready.prepared.owners.clone()));
        crate::library_open::install_context(true, Arc::new(ready.prepared.shots.clone()), index.clone());
        assert!(open.accepted(&ready, &index));
        assert_eq!(crate::library_open::seam(), Some(own(pressed).len()), "the second stretch starts after the first");
        assert_eq!(open.position(source.order.photos[other]).map(|p| p.rank), Some(other), "the counter's rank of B");
        crate::library_open::install_context(false, Arc::new(Vec::new()), Arc::new(ShotIndex::default()));
    }

    /// Two photos chosen about 3000 apart in a Library longer than one stretch, "Compare — send to A", then steps of the
    /// focused half and of the other half toward and past the stretch's margin: both halves keep their photos in every
    /// list, a new list is made only now and then (never at each step), and a step that makes none reads no folder. The
    /// photo view's tick is `library_bridge::poll_opening`'s: `compare_beside` with the other half's photo, then
    /// `navigate` with the current photo (stepping a half makes it the focused one, `comparison::compare_retarget`).
    ///
    /// FALSIFIER (run red once): `accepted` dropping the chosen pair as at cc7dba8a (`self.partner = None;` and no
    /// `self.pair`): the first step near the margin centres the stretch on the stepped photo alone, and B leaves the list.
    #[test]
    fn a_compared_pair_keeps_both_photos_as_either_half_steps() {
        let source = super::super::tests::snapshot(vec![500; 30]);
        let key = |rank: usize| source.order.photos[rank];
        let reads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = reads.clone();
        let mut session = OpenSession::with_reader(Arc::new(|| {}), Arc::new(move |node| {
            counted.fetch_add(1, Ordering::Relaxed);
            PreparedFolder::from_peek(node, ReviewPeek::Absent)
        }));
        let install = |session: &mut OpenSession, ready: &ReadyWindow| {
            let index = ShotIndex::first(ready.prepared.keys.len()).owned_each(ready.prepared.owners.clone());
            assert!(session.accepted(ready, &index));
        };
        let (mut a, mut b) = (6_000usize, 9_000usize);
        session.open_with_partner(source.clone(), a, Some(key(b))).unwrap();
        let opened = wait(&mut session, None);
        install(&mut session, &opened);
        let mut lists = 0;
        // (the half that steps, which way, how many steps): A away from B, B away from A past the list's end, A back.
        for (half, by, steps) in [(0, -1i64, 400), (1, 1, 550), (0, 1, 300)] {
            for _ in 0..steps {
                let (moved, other) = if half == 0 {
                    a = a.checked_add_signed(by as isize).unwrap(); (a, b)
                } else {
                    b = b.checked_add_signed(by as isize).unwrap(); (b, a)
                };
                let before = reads.load(Ordering::Relaxed);
                session.compare_beside(Some(key(other)));
                session.navigate(key(moved));
                let end = Instant::now() + Duration::from_secs(10);
                let mut made = false;
                while session.pending.is_some() {
                    if let Some(ready) = session.poll(Some(key(moved))) { install(&mut session, &ready); made = true; break; }
                    assert!(Instant::now() < end); std::thread::sleep(Duration::from_millis(1));
                }
                lists += usize::from(made);
                let range = session.range.clone().unwrap();
                assert!(range.contains(&a) && range.contains(&b), "A at {a} and B at {b} both stay in the list {range:?}");
                if !made { assert_eq!(reads.load(Ordering::Relaxed), before, "a step that makes no list reads nothing"); }
            }
        }
        assert!((1..=4).contains(&lists), "{lists} new lists for 1250 steps");
        // Compare off: the pair ends there, and a later Compare (from one photo) is not followed.
        session.compare_beside(None);
        session.compare_beside(Some(key(b)));
        assert_eq!(session.pair, None);
    }

    /// EACH HALF STEPS BOTH WAYS AND KEEPS THE OTHER: two photos chosen close together, B stepped away until the halves
    /// are about two stretches apart (each then in its own stretch), then A toward B and back, B toward A and back, each
    /// far past its stretch's margin. Every list holds both halves'
    /// photos and none of the photos between the two stretches (two stretches' worth at most), and a new list is made
    /// only now and then, never at each step. Every mover steps through `review_pin::next_photo` (the arrow keys and the
    /// wheel alike), so the steps here are the photo view's tick after any of them.
    ///
    /// FALSIFIER (run red once): `navigate` measuring the margin against the whole list (`let part = range.clone();`): A
    /// stepping toward B walks out of its own stretch, and the list no longer holds it.
    #[test]
    fn each_half_of_a_far_pair_steps_both_ways_and_keeps_the_other() {
        let source = super::super::tests::snapshot(vec![500; 30]);
        let key = |rank: usize| source.order.photos[rank];
        let mut session = session();
        let (mut a, mut b) = (3_000usize, 12_000usize);
        apart(&mut session, &source, a, b);
        let mut lists = 0;
        for (half, by, steps) in [(0, 1i64, 2_500), (0, -1, 2_500), (1, -1, 2_500), (1, 1, 2_500)] {
            for _ in 0..steps {
                let (moved, other) = if half == 0 {
                    a = a.checked_add_signed(by as isize).unwrap(); (a, b)
                } else {
                    b = b.checked_add_signed(by as isize).unwrap(); (b, a)
                };
                lists += usize::from(tick(&mut session, key(moved), key(other)));
                assert!(holds(&session, a) && holds(&session, b), "A at {a} and B at {b} both in {:?} without {:?}", session.range, session.gap);
                assert!(session.keys.len() <= 2 * (WINDOW_TARGET + 1_000), "{} photos held", session.keys.len());
            }
        }
        assert!((4..=16).contains(&lists), "{lists} new lists for 10000 steps");
    }

    /// A STEP NEVER CROSSES FROM ONE HALF'S STRETCH TO THE OTHER'S: with a far pair's list installed (its second stretch
    /// starting at `seam`, as `accepted` sets it: `two_chosen_photos_far_apart_open_with_each_ones_own_stretch`), a step on from the
    /// last photo of the first stretch, or back from the first photo of the second, stays where it is (as at the end of
    /// a list whose next stretch is still loading, until that half's stretch has moved), also several steps at once and
    /// in the Review panel's pinned list; steps inside a stretch are as before.
    ///
    /// FALSIFIER (run red once): `review_pin::next_photo` without its seam check (`next` returned as it is): the step
    /// from the first stretch's last photo lands on the second stretch's first, the other half's neighbour.
    #[test]
    fn a_step_never_crosses_between_the_two_halves_stretches() {
        use crate::review_pin::next_photo;
        let (len, seam) = (8_000, 4_000);
        crate::library_open::install_context(true, Arc::new(Vec::new()), Arc::new(ShotIndex::default()));
        super::super::write_gate::set_seam(Some(seam));
        assert_eq!(next_photo(len, seam - 1, 1, None).to, seam - 1, "on from the first stretch's end");
        assert_eq!(next_photo(len, seam - 3, 5, None).to, seam - 1, "several steps stop at its end");
        assert_eq!(next_photo(len, seam, -1, None).to, seam, "back from the second stretch's start");
        assert_eq!(next_photo(len, seam - 3, 1, None).to, seam - 2, "inside a stretch as before");
        assert_eq!(next_photo(len, seam + 3, -1, None).to, seam + 2, "inside the other as before");
        let pinned = [seam - 4, seam + 2];
        assert_eq!(next_photo(len, seam - 4, 1, Some(&pinned)).to, seam - 4, "the pinned list's next photo is across");
        crate::library_open::install_context(false, Arc::new(Vec::new()), Arc::new(ShotIndex::default()));
        assert_eq!(next_photo(len, seam - 1, 1, None).to, seam, "a list without two stretches steps on");
    }

    /// THE TWO HALVES STEPPED TOWARD EACH OTHER UNTIL THEY SHARE ONE STRETCH: B, stepped away from beside A until each
    /// half had its own stretch, steps back toward A. Once one stretch can hold both, the list becomes one stretch with every photo between them, as in a Compare
    /// of two photos that were close from the start; stepping on keeps it one stretch.
    ///
    /// FALSIFIER (run red once): `navigate` without its "become one stretch" request (`if self.gap.is_some() { ... }`
    /// removed): the list keeps its two stretches, and the photos between the two halves stay out of it.
    #[test]
    fn the_halves_stepped_together_share_one_stretch() {
        let source = super::super::tests::snapshot(vec![500; 30]);
        let key = |rank: usize| source.order.photos[rank];
        let mut session = session();
        let (a, mut b) = (3_000usize, 12_000usize);
        apart(&mut session, &source, a, b);
        while b > a + 1_000 {
            b -= 1;
            tick(&mut session, key(b), key(a));
            assert!(holds(&session, a) && holds(&session, b), "A at {a} and B at {b} both held");
            if b < a + WINDOW_TARGET / 2 {
                assert_eq!(session.gap, None, "one stretch once it can hold both (B at {b})");
                assert!((a..=b).all(|r| holds(&session, r)), "every photo between them");
            }
        }
    }

    /// A COMPARE OPENED FROM ONE PHOTO IS UNCHANGED: a plain open, then the photo view's own Compare with its other half
    /// far away. Stepping past the stretch's margin makes the usual stretch around the stepped photo alone: the other
    /// half is not followed, and no second stretch is made.
    ///
    /// FALSIFIER (run red once): `compare_beside` following every Compare (`self.pair = other;`): the new list holds the
    /// other half's own stretch too.
    #[test]
    fn a_compare_opened_from_one_photo_is_unchanged() {
        let source = super::super::tests::snapshot(vec![500; 30]);
        let key = |rank: usize| source.order.photos[rank];
        let mut session = session();
        session.open_at_rank(source.clone(), 6_000).unwrap();
        let opened = wait(&mut session, None);
        install(&mut session, &opened);
        let other = 13_000;
        let mut at = 6_000;
        while !tick(&mut session, key(at), key(other)) { at += 1; }
        assert_eq!(session.gap, None, "one stretch");
        assert_eq!(session.range, rank_window(&source, at, WINDOW_TARGET), "the usual stretch around the stepped photo");
        assert!(!holds(&session, other), "the other half is not followed");
    }

    #[test]
    fn end_of_list_uses_the_whole_library_order_across_windows() {
        use crate::{library_open, review_pin};
        let app = crate::test_rig::bare();
        let source = super::super::tests::snapshot(vec![2_000; 3]);
        let open = Rc::new(std::cell::RefCell::new(session()));
        library_open::bind(&open);
        assert!(library_open::open_at_rank(source.clone(), 0).unwrap());
        let install = |ready: ReadyWindow| {
            let len = ready.prepared.keys.len();
            let index = ShotIndex::first(len).owned_each(ready.prepared.owners.clone());
            assert!(open.borrow_mut().accepted(&ready, &index));
            library_open::install_context(true, Arc::new(ready.prepared.shots), Arc::new(index));
            library_open::take_events(); // clear the landing's WindowMoved event
            len
        };
        let step_at_edge = |len| {
            let from = len - 1;
            let step = review_pin::next_photo(len, from, 1, None);
            assert_eq!(step.to, from);
            review_pin::note_step(&app, step, from, false);
            library_open::take_events()
        };

        let first = wait(&mut open.borrow_mut(), None);
        let edge = *first.prepared.keys.last().unwrap();
        assert!(first.prepared.range.end < source.order.photos.len());
        let len = install(first);
        assert!(step_at_edge(len).is_empty(), "the window ends before the browsed list");
        assert_eq!(open.borrow().folder_edges().map(|(_, edges)| edges), Some([true, false]));
        open.borrow_mut().navigate(edge);
        library_open::take_events(); // navigating there crossed into a different folder
        assert!(open.borrow().pending.is_some());
        assert!(step_at_edge(len).is_empty(), "the next part is loading");
        assert!(open.borrow().folder_edges().is_none());

        let last = wait(&mut open.borrow_mut(), Some(edge));
        assert_eq!(last.prepared.range.end, source.order.photos.len());
        // The whole-folder rule may retain the first run too, even above WINDOW_TARGET.
        let still_at_start = last.prepared.range.start == 0;
        let len = install(last);
        assert_eq!(step_at_edge(len), [WindowEvent::EndOfList]);
        assert_eq!(open.borrow().folder_edges().map(|(_, edges)| edges), Some([still_at_start, true]));
        library_open::install_context(false, Arc::new(Vec::new()), Arc::new(ShotIndex::default()));
    }

    /// Falsifiers: queue a job for a facts-only publication, reconstruct an unchanged
    /// installed run, or let a Timeline publication change a Folder opener's source.
    #[test]
    fn timeline_quiet_publications_and_an_outside_swap_do_not_land_or_read() {
        let base = super::super::tests::snapshot(vec![6_000]);
        let cut = Cut::Timeline(crate::roll_model::TimelineLevel::AllPhotos);
        let original = super::super::tests::reordered(&base, base.order.photos.to_vec(), cut);
        let reads = Arc::new(AtomicU64::new(0));
        let count = reads.clone();
        let mut session = OpenSession::with_reader(Arc::new(|| {}), Arc::new(move |node| {
            count.fetch_add(1, Ordering::Relaxed);
            PreparedFolder::from_peek(node, ReviewPeek::Absent)
        }));
        session.open_at_rank(original.clone(), 500).unwrap();
        let first = wait(&mut session, None);
        let index = ShotIndex::first(first.prepared.keys.len()).owned_each(first.prepared.owners.clone());
        assert!(session.accepted(&first, &index));
        session.take_events();
        let photo = first.prepared.target;
        let serial = session.serial;
        for _ in 0..16 { session.follow_order(&original, photo); }
        assert_eq!(session.serial, serial, "same order: no worker request");
        let mut keys = original.order.photos.to_vec();
        keys.swap(5_998, 5_999);
        let outside = super::super::tests::reordered(&original, keys, cut);
        session.follow_order(&outside, photo);
        let deadline = Instant::now() + Duration::from_secs(5);
        while session.pending.is_some() {
            assert!(session.poll(Some(photo)).is_none(), "outside change landed the list");
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert_eq!(reads.load(Ordering::Relaxed), 1, "only the initial open reads a folder");
        assert!(session.take_events().is_empty());
        assert_eq!(session.position(original.order.photos[5_998]).unwrap().rank, 5_999);
        session.open_at_rank(base, 500).unwrap();
        let folder = wait(&mut session, None);
        let ids = ShotIndex::first(folder.prepared.keys.len()).owned_each(folder.prepared.owners.clone());
        assert!(session.accepted(&folder, &ids));
        let before = session.serial;
        session.follow_order(&outside, photo);
        assert_eq!(session.serial, before);
        assert_eq!(session.position(original.order.photos[5_998]).unwrap().rank, 5_998);
    }

    /// Falsifier: accept an earlier ticket after a new order arrives during a menu hold.
    /// The acceptance-time current photo can also differ from either request's anchor.
    #[test]
    fn an_outstanding_timeline_reorder_yields_to_the_newest() {
        let base = super::super::tests::snapshot(vec![24, 24]);
        let cut = Cut::Timeline(crate::roll_model::TimelineLevel::Days);
        let original = super::super::tests::reordered(&base, base.order.photos.to_vec(), cut);
        let (wake, woke) = mpsc::channel();
        let mut session = OpenSession::with_reader(Arc::new(move || { let _ = wake.send(()); }),
            Arc::new(|n| PreparedFolder::from_peek(n, ReviewPeek::Absent)));
        session.open_at_rank(original.clone(), 3).unwrap();
        woke.recv_timeout(Duration::from_secs(5)).unwrap();
        let first = wait(&mut session, None);
        let ids = ShotIndex::first(48).owned_each(first.prepared.owners.clone());
        assert!(session.accepted(&first, &ids));
        let key = original.order.photos[3];
        let mut keys = original.order.photos.to_vec();
        keys.reverse();
        let older = super::super::tests::reordered(&original, keys.clone(), cut);
        session.follow_order(&older, key);
        woke.recv_timeout(Duration::from_secs(5)).unwrap(); // ready, still held
        assert!(session.poll_with_hold(Some(key), true).is_none());
        keys.rotate_left(11);
        let newest = super::super::tests::reordered(&original, keys.clone(), cut);
        session.follow_order(&newest, key);
        let current = original.order.photos[17];
        let ready = wait(&mut session, Some(current));
        assert_eq!(ready.prepared.keys, keys);
        assert_eq!(ready.prepared.keys[ready.start], current);
        assert!(Arc::ptr_eq(&ready.prepared.snapshot, &newest));
    }
    /// Falsifier: omit navigate's request near the end. The oversized folder's next neighbour
    /// never reaches the real async preparation/acceptance path.
    #[test]
    fn an_oversized_folder_can_move_into_its_neighbour_and_return_by_photo() {
        let source = super::super::tests::snapshot(vec![5_000, 1_000]);
        let mut session = session(); session.open_at_rank(source.clone(), 100).unwrap();
        let first = wait(&mut session, None);
        assert_eq!(first.prepared.range, 0..5_000);
        let ids = ShotIndex::first(first.prepared.keys.len()).owned_each(first.prepared.owners.clone());
        assert!(session.accepted(&first, &ids));
        let edge = source.order.photos[4_999]; session.navigate(edge);
        let next = wait(&mut session, Some(edge));
        assert_eq!(next.prepared.range, 0..6_000);
        assert_eq!(next.prepared.keys[next.start], edge);
        let ids = ShotIndex::first(next.prepared.keys.len()).owned_each(next.prepared.owners.clone());
        assert!(session.accepted(&next, &ids));
        let entered = source.order.photos[5_100]; session.navigate(entered);
        let back = session.return_point(entered).unwrap();
        assert_eq!((back.photo, back.rank), (entered, 5_100));
        assert!(Arc::ptr_eq(&back.snapshot, &source));
        assert!(session.take_events().iter().any(|event| matches!(event, WindowEvent::FolderEntered {folder,..} if *folder == source.order.owners[5_100])));
        assert!(session.pending.is_none(), "the full source never rebuilds near its ends");
    }
    /// Falsifier: select prepared.target when moving. Browsing during preparation must win at
    /// acceptance; a replaced session's reply must not land after a newer explicit open.
    #[test]
    fn acceptance_tracks_navigation_and_rejects_a_replaced_session() {
        let source = super::super::tests::snapshot(vec![500; 30]);
        let mut session = session(); session.open_at_rank(source.clone(), 2_000).unwrap();
        let first = wait(&mut session, None);
        let ids = ShotIndex::first(first.prepared.keys.len()).owned_each(first.prepared.owners.clone());
        session.accepted(&first, &ids);
        let near = source.order.photos[first.prepared.range.end - 1]; session.navigate(near);
        // Reverse direction while the new window is prepared. The proposed window no longer
        // contains this current photo, so retain the installed window rather than pulling back.
        let reversed = source.order.photos[100];
        let end = Instant::now() + Duration::from_secs(10);
        while session.pending.is_some() {
            assert!(session.poll(Some(reversed)).is_none(), "a window lacking the current photo must not land");
            assert!(Instant::now() < end); std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(session.range, Some(first.prepared.range.clone()));
        session.navigate(near);
        let advanced = source.order.photos[first.prepared.range.end - 100];
        let moved = wait(&mut session, Some(advanced));
        assert_eq!(moved.prepared.keys[moved.start], advanced, "accept the current photo, not the requested one");
        session.open_at_rank(source.clone(), 12_000).unwrap();
        assert!(!session.accepted(&moved, &ids), "a replaced request cannot install");
        let latest = wait(&mut session, None);
        assert_eq!(latest.prepared.target, source.order.photos[12_000]);
        session.close();
        assert!(session.return_point(advanced).is_none());
    }

    /// Falsifier: let a moving reply land whenever it holds the current photo, even if it omits the latest partner.
    #[test]
    fn a_moving_compare_reply_keeps_the_partner_chosen_while_it_waited() {
        let base = super::super::tests::snapshot(vec![500; 24]);
        let source = super::super::tests::reordered(&base, base.order.photos.to_vec(),
            Cut::Timeline(crate::roll_model::TimelineLevel::AllPhotos));
        let key = |rank: usize| source.order.photos[rank];
        let mut session = session();
        session.open_with_partner(source.clone(), 6_000, Some(key(9_000))).unwrap();
        let first = wait(&mut session, None);
        install(&mut session, &first);

        let current = key(5_510);
        let latest_partner = key(9_400);
        assert!(first.prepared.keys.contains(&latest_partner));
        session.navigate(current);
        assert!(session.pending.is_some(), "the step requested a moving window");
        session.compare_beside(Some(latest_partner));

        let moved = wait(&mut session, Some(current));
        assert_eq!(moved.prepared.keys[moved.start], current);
        assert!(moved.prepared.keys.contains(&latest_partner), "the moving window must keep the latest partner");
        install(&mut session, &moved);
        assert!(session.keys.values().any(|&photo| photo == latest_partner));
    }

    /// Falsifier: omit poll_with_hold's early return. A completed automatic move then lands while
    /// the same menu/drag/operation hold used by ordinary passive landings is still active.
    #[test]
    fn automatic_ready_results_wait_and_choose_the_photo_after_release() {
        let source = super::super::tests::snapshot(vec![500; 20]);
        let wakes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = wakes.clone();
        let mut session = OpenSession::with_reader(Arc::new(move || { count.fetch_add(1,Ordering::Release); }),
            Arc::new(|node|PreparedFolder::from_peek(node,ReviewPeek::Absent)));
        session.open_at_rank(source.clone(),2_000).unwrap();
        let end = Instant::now()+Duration::from_secs(10);
        while wakes.load(Ordering::Acquire)<1 { assert!(Instant::now()<end);std::thread::sleep(Duration::from_millis(1)); }
        let first = session.poll_with_hold(None,true).expect("an explicit open is not a passive landing");
        let ids=ShotIndex::first(first.prepared.keys.len()).owned_each(first.prepared.owners.clone());
        session.accepted(&first,&ids);session.take_events();
        session.navigate(source.order.photos[3_900]);
        while wakes.load(Ordering::Acquire)<2 { assert!(Instant::now()<end);std::thread::sleep(Duration::from_millis(1)); }
        assert!(session.poll_with_hold(Some(source.order.photos[3_900]),true).is_none(),"a ready automatic result stays queued under the hold");
        assert!(!session.take_events().iter().any(|event|matches!(event,WindowEvent::WindowMoved {..})));
        let current=source.order.photos[3_800];
        let released=session.poll_with_hold(Some(current),false).expect("the queued result is still there");
        assert_eq!(released.prepared.keys[released.start],current,"choose the current photo on release");
    }

    #[test]
    fn overview_seek_skips_superseded_windows_and_lands_at_target_under_sort() {
        let source = super::super::tests::snapshot(vec![500; 24]);
        let mut open = session();
        open.open_at_rank(source.clone(), 0).unwrap();
        let first = wait(&mut open, None);
        let ids = ShotIndex::first(first.prepared.keys.len()).owned_each(first.prepared.owners.clone());
        open.accepted(&first, &ids);
        open.take_events();
        assert_eq!(open.overview_jump(37, &ids, None), Some(37));
        open.overview_dragging = true;
        open.navigate(source.order.photos[2010]);
        assert!(open.take_events().is_empty());
        let app = crate::test_rig::bare();
        app.set_sort_open(true);
        let hold = support::LandingHolds::from_window(&app);
        open.overview_jump(6100, &ids, None);
        open.overview_jump(11301, &ids, None);
        open.overview_dragging = false; // release before the first window lands
        let old = Some(source.order.photos[37]);
        assert!(open.poll_with_holds(old, support::LandingHolds { position_op: true, ..hold }).is_none());
        let end = Instant::now() + Duration::from_secs(5);
        let next = loop {
            if let Some(ready) = open.poll_with_holds(old, hold) { break ready; }
            assert!(Instant::now() < end, "Sort held the overview landing");
            std::thread::yield_now();
        };
        assert!(next.overview && next.ticket.moving);
        assert_eq!(next.prepared.keys[next.start], source.order.photos[11301]);
        assert_eq!(next.prepared.range, rank_window(&source, 11301, WINDOW_TARGET).unwrap());
        let index = ShotIndex::first(next.prepared.keys.len()).owned_each(next.prepared.owners.clone());
        let start = next.start;
        crate::sort_overview::landing_menu(&app, next.overview);
        open.accepted(&next, &index);
        assert!(app.get_sort_open());
        assert_eq!(open.take_events(), [WindowEvent::WindowMoved { range: next.prepared.range, photo: source.order.photos[11301] }]);
        open.overview_dragging = false;
        open.navigate(source.order.photos[11301]);
        assert!(matches!(open.take_events().as_slice(), [WindowEvent::FolderEntered { .. }]));
        let step = crate::review_pin::next_photo(index.len(), start, 1, None);
        assert_eq!(open.photo(index.id_at(step.to).unwrap()), Some(source.order.photos[11302]));
    }

    #[test]
    fn overview_review_far_drag_uses_the_ordinary_window() {
        let source = super::super::tests::snapshot(vec![550; 82]);
        let mut open = session();
        open.open_at_rank(source.clone(), 0).unwrap();
        let first = wait(&mut open, None);
        let ids = ShotIndex::first(first.prepared.keys.len());
        open.accepted(&first, &ids);
        let rank = source.order.photos.len() - 1;
        open.overview_jump(rank, &ids, None);
        let ready = wait(&mut open, Some(source.order.photos[2]));
        assert_eq!(ready.prepared.range, rank_window(&source, rank, WINDOW_TARGET).unwrap());
    }

    #[test]
    fn overview_review_steady_far_drag_shows_intermediate_photos_and_the_last() {
        let source = super::super::tests::snapshot(vec![500; 60]);
        let (wake, woke) = mpsc::channel();
        let mut open = OpenSession::with_reader(Arc::new(move || { let _ = wake.send(()); }),
            Arc::new(|node| PreparedFolder::from_peek(node, ReviewPeek::Absent)));
        open.open_at_rank(source.clone(), 0).unwrap();
        woke.recv_timeout(Duration::from_secs(10)).unwrap();
        let first = wait(&mut open, None);
        let mut ids = ShotIndex::first(first.prepared.keys.len());
        open.accepted(&first, &ids);
        open.overview_dragging = true;
        let mut shown = source.order.photos[0];
        open.overview_jump(6_000, &ids, None);
        let mut last_slot = None;
        for (in_flight, latest) in [(6_000, 13_000), (13_000, 20_000), (20_000, 27_000)] {
            woke.recv_timeout(Duration::from_secs(10)).unwrap();
            for rank in latest - 24..=latest {
                open.overview_jump(rank, &ids, None);
            }
            if let Some(slot) = last_slot {
                assert!(open.waiting_for_picture(None, true));
                assert!(open.poll(Some(shown)).is_none(), "do not evict a cold landing before its first picture");
                assert!(!open.waiting_for_picture(Some(slot), true), "a presented thumbnail is enough");
            }
            let ready = open.poll(Some(shown)).expect("a moving pointer starved a completed window");
            last_slot = Some(ready.start);
            shown = ready.prepared.keys[ready.start];
            assert_eq!(shown, source.order.photos[in_flight]);
            ids = ShotIndex::first(ready.prepared.keys.len());
            assert!(open.accepted(&ready, &ids));
        }
        open.release_overview(ids.id_at(last_slot.unwrap()), (0, Instant::now()));
        let final_window = wait(&mut open, Some(shown));
        assert_eq!(final_window.prepared.keys[final_window.start], source.order.photos[27_000]);
        assert!(open.accepted(&final_window, &ShotIndex::first(final_window.prepared.keys.len())));
        assert!(!open.overview_waiting());
    }

    #[test]
    fn overview_released_choice_survives_dismissal_but_yields_to_navigation_or_a_new_list() {
        let source = super::super::tests::snapshot(vec![500; 22]);
        let (wake, woke) = mpsc::channel();
        let mut open = OpenSession::with_reader(Arc::new(move || { let _ = wake.send(()); }),
            Arc::new(|node| PreparedFolder::from_peek(node, ReviewPeek::Absent)));
        open.open_at_rank(source.clone(), 0).unwrap();
        woke.recv_timeout(Duration::from_secs(10)).unwrap();
        let first = wait(&mut open, None);
        let index = ShotIndex::first(first.prepared.keys.len());
        open.accepted(&first, &index);
        let current = Some(source.order.photos[0]);
        let app = crate::test_rig::bare();
        let stamp = (10, Instant::now());
        let mut installed = index;
        for superseded in [true, false] {
            app.set_sort_open(true);
            open.overview_jump(9_000, &installed, None);
            open.release_overview(installed.id_at(0), stamp);
            app.set_sort_open(false);
            woke.recv_timeout(Duration::from_secs(10)).unwrap();
            let holds = support::LandingHolds::from_window(&app);
            assert!(open.poll_with_holds(current, support::LandingHolds { scrolled_lately: true, ..holds }).is_none());
            if superseded {
                assert!(!open.check_release(Some(source.order.photos[1]), (11, stamp.1)));
                assert!(open.poll_with_holds(current, holds).is_none());
                assert!(!open.overview_waiting());
                continue;
            }
            assert!(open.check_release(current, stamp));
            let ready = open.poll_with_holds(current, holds).expect("released choice lands with Sort shut");
            assert_eq!(ready.prepared.keys[ready.start], source.order.photos[9_000]);
            crate::sort_overview::landing_menu(&app, ready.overview);
            assert!(!app.get_sort_open());
            installed = ShotIndex::first(ready.prepared.keys.len());
            assert!(open.accepted(&ready, &installed));
        }
        let current = source.order.photos[9_000];
        let index = installed;
        let id = index.id_at(9_000 - open.range.as_ref().unwrap().start);
        open.overview_jump(0, &index, None);
        open.release_overview(id, stamp);
        assert!(!open.check_release(Some(current), (stamp.0, stamp.1 + Duration::from_millis(1))), "banked wheel");
        open.overview_jump(0, &index, None);
        open.release_overview(id, stamp);
        open.switch_order(MergeLayer(None), current, None);
        assert!(!open.overview_waiting());
        open.overview_jump(100, &index, None);
        open.release_overview(id, stamp);
        open.open_at_rank(source, 12).unwrap();
        assert!(!open.overview_waiting());
    }

    /// A PENDING FAR RESUME YIELDS TO A LATER JUMP (Codex review 169, 5 December 2026). The installed list is the
    /// stretch around the first of 11000 photos; the person presses Resume for photo 9000, outside it, and the window
    /// around it is prepared. Before it lands they click another photo of the list (the jump steps the navigation
    /// stamp and moves the current photo). Each tick, as `library_bridge::poll_opening` makes it (read from its source:
    /// `check_resume` with the current photo, shown Library or not, before the landing), finds the request superseded:
    /// its ticket is dropped and its explicit flag cleared, and its stretch never lands, so the clicked photo stays
    /// current and nothing of the Resume's photo is shown or downloaded. Uninterrupted, the same Resume lands, as Resume's.
    ///
    /// FALSIFIER (run `libfix-resume-red2`, 5 December 2026, red): `OpenSession::check_resume` doing nothing (no guard,
    /// as at `b43ec2d6`): "the later jump wins: nothing of the Resume lands".
    #[test]
    fn a_pending_far_resume_yields_to_a_later_jump() {
        let sources = crate::test_source::rust_sources();
        // Built, so that this row's own text (in a product file's test module) does not declare it a second time.
        let tick = crate::test_source::block(&sources, &format!("pub(crate) fn {}(", "poll_opening"));
        let asked = tick.find("opening.check_resume(key, ").expect("each tick asks whether the person moved since the press");
        let landing = tick.find("opening.navigate(key)").unwrap().min(tick.find("opening.poll_with_holds(").unwrap());
        assert!(asked < landing, "the tick asks before its window step and its landing");
        let source = super::super::tests::snapshot(vec![500; 22]);
        let (wake, woke) = mpsc::channel();
        let mut open = OpenSession::with_reader(Arc::new(move || { let _ = wake.send(()); }),
            Arc::new(|node| PreparedFolder::from_peek(node, ReviewPeek::Absent)));
        open.open_at_rank(source.clone(), 0).unwrap();
        woke.recv_timeout(Duration::from_secs(10)).unwrap();
        let first = wait(&mut open, None);
        let index = ShotIndex::first(first.prepared.keys.len());
        open.accepted(&first, &index);
        let saved = source.order.photos[9_000];
        assert!(!open.range.as_ref().unwrap().contains(&9_000), "the saved photo lies outside the installed stretch");
        let node = &source.folders[&saved.folder];
        let (folder, name) = (node.record.folder, node.record.name(saved.row as usize).to_owned());
        let (at, clicked) = (open.photo(index.id_at(0).unwrap()), open.photo(index.id_at(1).unwrap()));
        let stamp = (10, Instant::now());
        let press = (index.id_at(0), stamp);

        // Resume, its window prepared, then the click before it lands.
        assert_eq!(open.resume_jump(folder, &name, &index, press), None, "the far way");
        assert!(open.overview_waiting());
        woke.recv_timeout(Duration::from_secs(10)).expect("Resume's window is prepared");
        for _ in 0..20 {
            open.check_resume(clicked, (stamp.0 + 1, stamp.1));
            assert!(open.poll(clicked).is_none(), "the later jump wins: nothing of the Resume lands");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(!open.overview_waiting() && open.overview_target.is_none() && open.overview_explicit.is_none(),
            "the Resume's request is dropped and its explicit flag cleared");

        // Uninterrupted: it lands, as Resume's.
        assert_eq!(open.resume_jump(folder, &name, &index, press), None);
        woke.recv_timeout(Duration::from_secs(10)).expect("Resume's window is prepared again");
        open.check_resume(at, stamp);
        let mut ready = open.poll(at).expect("with no later move Resume's window lands");
        assert_eq!(ready.prepared.keys[ready.start], saved);
        let file = std::env::temp_dir().join(format!("falcon-resume-supersession-{}.jpg", std::process::id()));
        std::fs::write(&file, b"generated landing fixture").unwrap();
        let original_path = ready.prepared.shots[ready.start].jpg.replace(file.clone());
        let landing = open.far_landing(&ready);
        ready.prepared.shots[ready.start].jpg = original_path;
        std::fs::remove_file(file).unwrap();
        assert_eq!(landing, Some(true));
        assert!(open.accepted(&ready, &ShotIndex::first(ready.prepared.keys.len())));
        assert!(open.overview_explicit.is_none(), "landed: the flag is cleared");
    }

    #[test]
    fn handoff184_resume_misses_a_deleted_photo_in_a_retained_listing() {
        let mut source = super::super::tests::snapshot(vec![500; 22]);
        let saved = source.order.photos[9_000];
        let root = std::env::temp_dir().join(format!("falcon-resume-184-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let node = Arc::make_mut(&mut Arc::make_mut(&mut source).content).folders.get_mut(&saved.folder).unwrap();
        node.path = Arc::new(root.clone());
        let folder = node.record.folder;
        let name = node.record.name(saved.row as usize).to_owned();
        let path = root.join(format!("{name}.jpg"));
        std::fs::write(&path, b"generated listing fixture").unwrap();

        let mut open = session();
        open.open_at_rank(source.clone(), 0).unwrap();
        let first = wait(&mut open, None);
        let index = ShotIndex::first(first.prepared.keys.len()).owned_each(first.prepared.owners.clone());
        assert!(open.accepted(&first, &index));
        let at = open.photo(index.id_at(first.start).unwrap());
        let press = (index.id_at(first.start), (0, Instant::now()));
        // The generated file stands in for a present cloud placeholder, using the same shot flag as the Sort gate.
        assert_eq!(open.resume_jump(folder, &name, &index, press), None);
        let mut online = wait(&mut open, at);
        online.prepared.shots[online.start].cloud_placeholder = true;
        let online_landing = open.far_landing(&online);
        open.cancel_overview();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(online_landing, Some(true), "Resume accepts an existing cloud placeholder");

        assert_eq!(open.resume_jump(folder, "already_absent", &index, press), None);
        assert!(!open.overview_waiting(), "a normal miss requests no landing or notice");
        assert_eq!(open.resume_jump(folder, &name, &index, press), None);
        let mut ready = wait(&mut open, at);
        assert_eq!(ready.prepared.keys[ready.start], saved, "the stale listing still contains the saved photo");
        assert_eq!(ready.prepared.shots[ready.start].jpg.as_deref(), Some(path.as_path()));
        let deleted_landing = open.far_landing(&ready);
        ready.prepared.shots[ready.start].cloud_placeholder = true;
        let stale_cloud_landing = open.far_landing(&ready);
        std::fs::remove_dir(&root).unwrap();
        assert_eq!(deleted_landing, None, "a deleted file is the same silent miss as a missing list entry");
        assert_eq!(stale_cloud_landing, None, "a retained cloud flag cannot make a deleted file present");
    }

    #[test]
    fn overview_member_holes_and_installed_target_cancel_a_far_reply() {
        let snapshot = super::super::tests::snapshot(vec![500; 12]);
        let mut open = session();
        open.open_at_rank(snapshot.clone(), 0).unwrap();
        let first = wait(&mut open, None);
        let ids = ShotIndex::first(first.prepared.keys.len());
        open.accepted(&first, &ids);
        // The result shape of an ordinary member scan: two installed IDs, three ranks in their envelope.
        let member = ShotIndex::first(2);
        open.keys = [(member.id_at(0).unwrap(), snapshot.order.photos[20]),
            (member.id_at(1).unwrap(), snapshot.order.photos[22])].into_iter().collect();
        open.range = Some(20..23);
        assert_eq!(open.overview_jump(21, &member, None), None);
        assert!(open.overview_waiting());
        assert_eq!(open.overview_jump(22, &member, None), Some(1));
        assert!(!open.overview_waiting());
        assert!(open.poll(Some(snapshot.order.photos[22])).is_none());
    }

    /// Falsifier: omit before_open's callback. A normal scan from the older intent then publishes
    /// after a Library open. Both public Library entries share the real normal-scan epoch boundary.
    #[test]
    fn library_and_ordinary_opens_share_latest_intent_wins() {
        use crate::support;
        let source=super::super::tests::snapshot(vec![4]);
        let epoch=Arc::new(AtomicU64::new(7));
        let pending=Arc::new(std::sync::Mutex::new(None::<support::ScanDone>));
        let session=Rc::new(std::cell::RefCell::new(session()));
        super::super::bind(&session);
        let (e,p)=(epoch.clone(),pending.clone());
        let panel = Rc::new(crate::roll_panel::OpenHover::default());
        panel.wire(&mut session.borrow_mut(), Rc::new(move || {support::begin_explicit_scan(&e,&p);}));
        let normal_done=|id| {
            let prepared=super::super::prepare_with(source.clone(),0,&||false,|node|PreparedFolder::from_peek(node,ReviewPeek::Absent)).unwrap();
            let mut done=ReadyWindow {ticket:Ticket {session:0,request:0,moving:false},prepared,start:0,overview:false,overview_half:None,reread_departed:Vec::new()}.into_scan();
            done.library=None;done.id=id;done
        };
        let old=epoch.load(Ordering::Relaxed);
        assert!(super::super::open_at_rank(source.clone(),0).unwrap());
        let ready=wait(&mut session.borrow_mut(),None);
        assert!(!support::publish_latest(&epoch,&pending,old,normal_done(old)),"an older ordinary completion cannot replace Library");
        let ids=ShotIndex::first(ready.prepared.keys.len()).owned_each(ready.prepared.owners.clone());
        assert!(session.borrow_mut().accepted(&ready,&ids));
        // The ordinary explicit-open entry does these two operations in this order.
        super::super::close();
        let newest=support::begin_explicit_scan(&epoch,&pending);
        assert!(!session.borrow_mut().accepted(&ready,&ids));
        assert!(support::publish_latest(&epoch,&pending,newest,normal_done(newest)));
        assert!(super::super::open_at_photo(source.clone(),source.order.photos[1]).unwrap());
        assert!(pending.lock().unwrap().is_none(),"the second Library entry clears the ordinary pending result too");
        assert!(!support::publish_latest(&epoch,&pending,newest,normal_done(newest)));
    }

    /// Falsifier: keep the old source in Work::Update instead of calling revised. A deleted photo
    /// then returns on the next real async move, and the accepted one-folder sort is lost.
    #[test]
    fn an_editable_folder_reconciles_before_its_next_move_without_resurrecting_photos() {
        let original=super::super::tests::snapshot(vec![5_000,1_000]);
        let mut session=session();session.open_at_rank(original.clone(),2_000).unwrap();
        let first=wait(&mut session,None);
        let table=crate::folder_table::FolderTable::new();
        for folder in first.prepared.folders.values() {table.keep_beside(&folder.dir.to_string_lossy());}
        let initial=table.land_list((&[],&ShotIndex::default()),&first.prepared.shots,&first.prepared.owners);
        assert!(session.accepted(&first,&initial.index));
        let removed=first.prepared.keys[2_500];
        let current=first.prepared.keys[2_000];
        let mut edited=first.prepared.shots.clone();edited.remove(2_500);edited.reverse();
        for (i,shot) in edited.iter_mut().enumerate() {shot.id=i;}
        let owners=vec![first.prepared.owners[0];edited.len()];
        let landed=table.land_list((&first.prepared.shots,&initial.index),&edited,&owners);
        let edited=Arc::new(edited);
        let now=edited.iter().position(|shot|shot.name==first.prepared.shots[2_000].name).unwrap();
        let shared=Rc::new(std::cell::RefCell::new(session));super::super::bind(&shared);
        super::super::ordinary_landed(first.prepared.folders.values().next().unwrap().dir.clone(),
            edited.clone(),landed.index.clone(),now,first.prepared.stamps.clone(), None);
        let mut session=shared.borrow_mut();
        let end=Instant::now()+Duration::from_secs(10);
        while session.pending.is_some() {
            assert!(session.poll(Some(current)).is_none());assert!(Instant::now()<end);std::thread::sleep(Duration::from_millis(1));
        }
        assert!(!session.source.as_ref().unwrap().ranks().contains_key(&removed));
        let now=edited.iter().position(|shot|shot.name==first.prepared.shots[2_000].name).unwrap();
        assert_eq!(session.photo(landed.index.id_at(now).unwrap()),Some(current));
        assert_eq!(session.return_point(current).unwrap().rank,2_000);
        let edge=first.prepared.keys[0];session.navigate(edge);
        let moved=wait(&mut session,Some(edge));
        assert_eq!(moved.prepared.shots.len(),5_999);
        assert!(!moved.prepared.keys.contains(&removed),"the real next window cannot restore the deleted row");
        assert_eq!(moved.prepared.shots[0].name,edited[0].name,"accepted one-folder ordering survives movement");
    }

    /// Falsifier: replace the revised order with only the incoming member's keys. A passive
    /// member scan then silently narrows the actual async window to that single folder.
    #[test]
    fn a_passive_member_scan_keeps_the_other_folders_and_original_return_mapping() {
        let original=super::super::tests::snapshot(vec![500;20]);
        let mut session=session();session.open_at_rank(original.clone(),2_000).unwrap();
        let first=wait(&mut session,None);
        let ids=Arc::new(ShotIndex::first(first.prepared.shots.len()).owned_each(first.prepared.owners.clone()));
        session.accepted(&first,&ids);
        let changed=first.prepared.keys[600].folder;
        let node=&original.folders[&changed];
        let mut member=node.record.shots(&node.path);let missing=member.remove(100).name;
        let current=original.order.photos[2_100];
        let shared=Rc::new(std::cell::RefCell::new(session));super::super::bind(&shared);
        super::super::install_context(true,Arc::new(first.prepared.shots.clone()),ids.clone());
        struct Reset;
        impl Drop for Reset {fn drop(&mut self) {super::super::install_context(false,Arc::new(Vec::new()),Arc::new(ShotIndex::default()));}}
        let _reset=Reset;
        let done=support::take_out_scan(&member,&[],(*node.path).clone(),None,FolderAttrs::default(),false,None,
            support::AppliedScan {sort:(support::SortMethod::Name,false),review_load:support::ReviewLoad::Absent});
        assert!(super::super::reconcile_scan(done,ids.id_at(2_100-first.prepared.range.start),&[],None).is_err(),
            "the actual landing entry defers a member scan instead of narrowing the window");
        let mut session=shared.borrow_mut();
        let ready=wait(&mut session,Some(current));
        assert_eq!(ready.prepared.keys[ready.start],current);
        assert!(ready.prepared.owners.iter().copied().collect::<HashSet<_>>().len()>1);
        assert!(ready.prepared.shots.len()>=4_000);
        assert!(!ready.prepared.keys.iter().zip(&ready.prepared.shots).any(|(key,shot)|key.folder==changed && shot.name==missing));
        assert_eq!(session.return_point(current).unwrap().rank,2_100);
        assert!(Arc::ptr_eq(&session.return_point(current).unwrap().snapshot,&original));
    }

}
