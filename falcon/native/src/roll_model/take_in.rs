//! The walk's intake after discovery. One coordinator owns folder numbers for both phases.

use super::*;
use crate::{
    read_scheduler::SessionDrive,
    support::{date_cache_capture::Capture, date_cache_read::Reader},
};
use falcon_decode::walk::ListedParent;
#[cfg(test)]
use std::sync::atomic::{AtomicBool, Ordering};
use std::{
    borrow::Cow,
    cell::RefCell,
    path::{Component, Path},
    time::Instant,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TakeIn {
    /// The walk will handle these paths after discovery; new folders publish like late arrivals.
    Taking,
    /// The caller needs a fresh walk; this call queued no work.
    Restart,
}

pub(super) enum Request {
    Exports(ExportRequest),
    Check,
    AddPending(arrivals::NewMarks),
    ReturnAndAdd(arrivals::NewMarks),
    #[cfg(test)]
    Barrier(mpsc::Sender<()>),
}

pub(super) struct ExportRequest {
    // Watcher requests already in the queue still see the reservation until stage finishes.
    _outputs: Vec<arrivals::OwnOutputs>,
    paths: Vec<PathBuf>,
    queued_at: Instant,
    done: mpsc::Sender<bool>,
}

pub(super) struct RequestPort {
    pub(super) events: arrivals::Events,
    replies: RefCell<Vec<mpsc::Receiver<bool>>>,
    #[cfg(test)]
    pub(super) initial_queued: Arc<AtomicBool>,
}

pub(super) struct WalkService {
    control: WalkControl,
    arrivals: mpsc::Sender<Arrival>,
    requests: mpsc::Receiver<Request>,
    changes: Arc<arrivals::Shared>,
    #[cfg(test)]
    initial_queued: Arc<AtomicBool>,
}

impl WalkService {
    pub(super) fn connect(
        control: WalkControl,
        arrivals: mpsc::Sender<Arrival>,
    ) -> (RequestPort, Self) {
        let (tx, requests) = mpsc::channel();
        let changes = Arc::new(arrivals::Shared::default());
        #[cfg(test)]
        let initial_queued = Arc::new(AtomicBool::new(false));
        (
            RequestPort {
                events: arrivals::Events::new(tx, changes.clone()),
                replies: RefCell::default(),
                #[cfg(test)]
                initial_queued: initial_queued.clone(),
            },
            Self {
                control,
                arrivals,
                requests,
                changes,
                #[cfg(test)]
                initial_queued,
            },
        )
    }

    pub(super) fn run<L: Lister>(
        self,
        lister: Arc<L>,
        root: PathBuf,
        config: WalkConfig,
        drive: Option<SessionDrive>,
    ) {
        let capture = drive.as_ref().and_then(SessionDrive::capture).cloned();
        let mut walk_control = self.control.clone();
        let mut cache = drive.map(|d| {
            let scheduler = d.scheduler();
            walk_control.share_listing_slots(scheduler.listing_slots());
            Reader::new(scheduler)
        });
        if let Some(cache) = &mut cache {
            cache.ancestors(&root, &|| self.control.cancelled());
        }
        if let Some(capture) = &capture {
            capture.above(
                cache
                    .as_ref()
                    .and_then(|r| r.above.as_ref())
                    .map(|f| f.dir.clone()),
            );
        }
        walk::refuse_cloud_downloads_on_this_thread();
        let mut feed = Feed {
            observed: arrivals::Inventory::default(),
            service: &self,
            cache,
            capture,
            held: HashMap::new(),
            names: HashSet::new(),
            next_ix: 0,
        };
        let mut receive = |r| feed.receive(r, false);
        let end = walk::walk(
            lister.clone(),
            &root,
            &config,
            &walk_control,
            &mut receive,
            &|_| {},
        );
        let end = finish(lister.clone(), end, &config, &walk_control, &mut receive);
        drop(walk_control);
        // Newly created folders have no remembered dates. Release the initial reader's inventory.
        feed.cache = None;
        if let Some(capture) = &feed.capture {
            capture.walk_ended();
        }
        let progress = match end {
            WalkEnd::Finished => Progress::Finished,
            WalkEnd::StoppedNotAnswering { .. } => Progress::StoppedNotAnswering,
            _ => Progress::Cancelled,
        };
        let sent = send_arrival(&self.arrivals, Arrival::Progress(progress), &self.control);
        #[cfg(test)]
        self.initial_queued.store(sent, Ordering::Release);
        if !sent || progress != Progress::Finished {
            // Dropping the request channel also disconnects replies for queued requests.
            return;
        }
        while let Ok(request) = self.requests.recv() {
            if self.control.cancelled() {
                break;
            }
            let request = match request {
                Request::Exports(request) => request,
                Request::Check => {
                    let dirty = self.changes.take();
                    feed.observed
                        .check(dirty, &root, &feed.held, &lister, &config, &self.control);
                    self.changes.publish(feed.observed.count());
                    continue;
                }
                Request::ReturnAndAdd(marks) => {
                    feed.observed.check(
                        arrivals::Dirty::on_return(),
                        &root,
                        &feed.held,
                        &lister,
                        &config,
                        &self.control,
                    );
                    feed.add_pending(&lister, &config, &root, &marks);
                    self.changes.publish(feed.observed.count());
                    continue;
                }
                Request::AddPending(marks) => {
                    feed.add_pending(&lister, &config, &root, &marks);
                    self.changes.publish(feed.observed.count());
                    continue;
                }
                #[cfg(test)]
                Request::Barrier(done) => {
                    let _ = done.send(());
                    continue;
                }
            };
            let staged = feed.stage(request.paths, request.queued_at, &lister, &config);
            let success = staged.is_some() && !self.control.cancelled();
            if let Some(folders) = staged.filter(|_| success) {
                for (result, adopted) in folders {
                    feed.receive(result, adopted);
                }
            }
            if !success {
                // A refusal ends the service. Close the request port before telling the caller
                // to restart, so another call cannot queue onto a walk that has already refused.
                drop(self.requests);
                let _ = request.done.send(false);
                return;
            }
            self.changes.publish(feed.observed.count());
            let _ = request.done.send(true);
        }
    }
}

pub(super) fn finish<L: Lister>(
    lister: Arc<L>,
    mut end: WalkEnd,
    config: &WalkConfig,
    control: &WalkControl,
    mut receive: impl FnMut(FolderResult),
) -> WalkEnd {
    while let WalkEnd::MoreToLookThrough { rest, .. } = end {
        if control.cancelled() {
            return WalkEnd::Cancelled;
        }
        end = walk::walk_on(lister.clone(), rest, config, control, &mut receive, &|_| {});
    }
    end
}

struct Feed<'a> {
    observed: arrivals::Inventory,
    service: &'a WalkService,
    cache: Option<Reader>,
    capture: Option<Capture>,
    /// All delivered paths, including paths that cannot be used as parents.
    held: HashMap<PathBuf, Option<ListedParent>>,
    names: HashSet<PathBuf>,
    next_ix: usize,
}

impl Feed<'_> {
    fn receive(&mut self, result: FolderResult, adopted: bool) {
        let control = &self.service.control;
        if control.cancelled() {
            return;
        }
        self.observed.installed(&result);
        self.next_ix = self.next_ix.max(result.ix + 1);
        self.held
            .insert(result.path.clone(), result.listed_parent());
        self.names.insert(leaf_key(&result.path).into_owned());
        let (mut prepared, paths) =
            Prepared::from_walk(result, self.cache.is_some() || self.capture.is_some());
        if prepared.record.state == FolderState::Complete {
            if let Some(cache) = &mut self.cache {
                cache.folder_paths(&prepared.path, &mut prepared.record, &paths, &|| {
                    control.cancelled()
                });
            }
        }
        if let Some(capture) = &self.capture {
            let own = self
                .cache
                .as_ref()
                .and_then(|r| r.files.get(prepared.path.as_path()))
                .is_some_and(Option::is_some);
            if adopted {
                capture.adopted(
                    prepared.ix,
                    prepared.parent.expect("a new subtree has a parent"),
                    prepared.path.as_ref().clone(),
                    prepared.children,
                    &prepared.record,
                    paths,
                );
            } else {
                capture.folder_paths(
                    prepared.ix,
                    prepared.parent,
                    prepared.path.as_ref().clone(),
                    prepared.children,
                    &prepared.record,
                    own,
                    paths,
                );
            }
        }
        let arrival = if adopted {
            Arrival::Adopted(prepared)
        } else {
            Arrival::Folder(prepared)
        };
        let _ = send_arrival(&self.service.arrivals, arrival, control);
    }

    fn needs_fresh_walk(&mut self, marks: &arrivals::NewMarks) -> bool {
        if self.observed.restarting { return true; }
        if !self.observed.stale() { return false; }
        if self.observed.has_pending_changes() {
            self.observed.mark_before_restart(marks, &self.service.control);
            self.service.changes.restart.store(true, std::sync::atomic::Ordering::Release);
        }
        true
    }

    /// Reuse the walk's coordinator and publication stream. Existing folders extend stable row
    /// numbers; a new subtree takes its real folder numbers only when accepted.
    fn add_pending<L: Lister>(
        &mut self,
        lister: &Arc<L>,
        config: &WalkConfig,
        root: &Path,
        marks: &arrivals::NewMarks,
    ) {
        let control = &self.service.control;
        if self.needs_fresh_walk(marks) { return; }
        let mut subtrees = std::collections::BTreeSet::new();
        let mut listed = Vec::new();
        for dir in self.observed.pending() {
            if control.cancelled() {
                return;
            }
            if let Err(error) = arrivals::safe_stamp(lister.as_ref(), root, &dir) {
                if error.kind() == std::io::ErrorKind::NotFound {
                    self.observed.missing(dir, &self.held);
                }
                continue;
            }
            if !self.held.contains_key(&dir) {
                if let Some(top) = dir.ancestors().find(|p| {
                    p.parent()
                        .is_some_and(|parent| self.held.contains_key(parent))
                }) {
                    subtrees.insert(top.to_owned());
                }
                continue;
            }
            let Some(Some(parent)) = self.held.get(&dir) else {
                continue;
            };
            let Ok(listing) = lister.list(&dir, &[], &|| control.cancelled()) else {
                continue;
            };
            if arrivals::OwnOutputs::writing(&dir) { continue; }
            let accepted = self.observed.prepare_members(&dir, &listing.scan);
            listed.push((dir, parent.index() as u32, listing.scan, accepted));
        }
        if self.needs_fresh_walk(marks) { return; }
        for (dir, ix, scan, accepted) in listed {
            if arrivals::OwnOutputs::writing(&dir) { continue; }
            let accepted = Arc::new(accepted);
            if let Some(split) = self.observed.accepted(&dir, accepted.clone(), &scan, marks, control) {
                let arrival = Arrival::Members(arrivals::Members {
                    ix,
                    scan,
                    accepted,
                    split,
                    capture: self.capture.clone(),
                });
                send_arrival(&self.service.arrivals, arrival, control);
            }
        }
        for top in subtrees {
            if arrivals::OwnOutputs::writing(&top) { continue; }
            if let Some(folders) = self.stage(vec![top], Instant::now(), lister, config) {
                for (mut result, adopted) in folders {
                    let path = result.path.clone();
                    if arrivals::OwnOutputs::writing(&path) { continue; }
                    let mut later = arrivals::Pending::new();
                    if let walk::FolderState::Complete(folder) = &mut result.state {
                        let wanted = self.observed.names(&path);
                        let shots = std::mem::take(&mut folder.scan.shots);
                        folder.scan.shots = shots.into_iter().filter(|s| {
                            let Some(name) = arrivals::leaf(s) else {
                                return false;
                            };
                            if wanted.is_some_and(|set| set.contains_key(name)) {
                                return true;
                            }
                            later.insert(name.to_owned(), arrivals::shot_signatures(&folder.scan, s));
                            false
                        }).collect();
                        marks.include(
                            &path,
                            Arc::new(
                                folder
                                    .scan
                                    .shots
                                    .iter()
                                    .filter_map(arrivals::leaf)
                                    .map(|p| p.to_owned())
                                    .collect(),
                            ),
                            control,
                        );
                    }
                    self.receive(result, adopted);
                    self.observed.left_pending(&path, later);
                }
            }
        }
    }

    /// Validate the whole request before changing the roll or its cache evidence.
    fn stage<L: Lister>(
        &self,
        paths: Vec<PathBuf>,
        queued_at: Instant,
        lister: &Arc<L>,
        config: &WalkConfig,
    ) -> Option<Vec<(FolderResult, bool)>> {
        let mut new = Vec::new();
        for path in paths {
            if let Some(listed) = self.held.get(&path) {
                // Discovery or an earlier request may have listed this folder before the job
                // finished writing. Only a later listing covers the whole job.
                if !listed.is_some_and(|folder| folder.listed_after(queued_at)) {
                    return None;
                }
                continue;
            }
            if self.names.contains(leaf_key(&path).as_ref()) {
                return None;
            }
            let parent = (*self.held.get(path.parent()?)?)?;
            new.push((path, parent));
        }
        let mut next_ix = self.next_ix;
        let mut staged = Vec::new();
        let control = &self.service.control;
        for (path, parent) in new {
            let ix = next_ix;
            let first = staged.len();
            let mut receive = |result: FolderResult| {
                next_ix = next_ix.max(result.ix + 1);
                let adopted = result.ix == ix;
                staged.push((result, adopted));
            };
            let end = walk::walk_new(
                lister.clone(),
                &path,
                parent,
                ix,
                config,
                control,
                &mut receive,
            )?;
            if !matches!(
                finish(lister.clone(), end, config, control, &mut receive),
                WalkEnd::Finished
            ) {
                return None;
            }
            staged.get(first)?.0.listed_parent()?;
        }
        Some(staged)
    }
}

/// Job paths use the listed parent's spelling, then a Falcon folder name. An earlier export may
/// have a different spelling of that leaf on a case-insensitive volume.
pub(super) fn leaf_key(path: &Path) -> Cow<'_, Path> {
    match path.file_name() {
        Some(name) if name.as_encoded_bytes().iter().any(u8::is_ascii_uppercase) => {
            Cow::Owned(path.with_file_name(name.to_ascii_lowercase()))
        }
        _ => Cow::Borrowed(path),
    }
}

impl RollModel {
    /// Queue paths using the displayed session; the interface performs no filesystem work here.
    pub(crate) fn take_in(&self, shown: &RollSnapshot, folders: &[PathBuf]) -> TakeIn {
        let queued_at = Instant::now();
        let Some(port) = &self.take_ins else {
            return TakeIn::Restart;
        };
        let Some(root) = shown.folders.get(&0) else {
            return TakeIn::Restart;
        };
        if folders.is_empty()
            || self.control.cancelled()
            || !matches!(shown.progress, Progress::Walking | Progress::Finished)
            || !self
                .current
                .as_ref()
                .and_then(|s| s.folders.get(&0))
                .is_some_and(|live| Arc::ptr_eq(&root.path, &live.path))
        {
            return TakeIn::Restart;
        }
        let mut paths = Vec::new();
        let mut wanted = HashMap::new();
        for path in folders {
            let Ok(relative) = path.strip_prefix(&*root.path) else {
                return TakeIn::Restart;
            };
            if !path.is_absolute()
                || relative.as_os_str().is_empty()
                || !relative
                    .components()
                    .all(|part| matches!(part, Component::Normal(_)))
            {
                return TakeIn::Restart;
            }
            match wanted.entry(leaf_key(path)) {
                std::collections::hash_map::Entry::Vacant(entry) => {
                    entry.insert(path);
                    paths.push(path.clone());
                }
                std::collections::hash_map::Entry::Occupied(entry) if *entry.get() == path => {}
                _ => return TakeIn::Restart,
            }
        }
        let mut held = HashMap::with_capacity(shown.folders.len());
        for node in shown.folders.values() {
            if wanted.contains_key(leaf_key(&node.path).as_ref()) {
                return TakeIn::Restart;
            }
            held.insert(node.path.as_path(), node.record.state);
        }
        for path in &paths {
            match path.parent().and_then(|parent| held.get(parent)) {
                Some(FolderState::Complete) => {}
                None if shown.progress == Progress::Walking => {}
                _ => return TakeIn::Restart,
            }
        }
        let (done, reply) = mpsc::channel();
        if port
            .events
            .tx
            .send(Request::Exports(ExportRequest {
                _outputs: arrivals::OwnOutputs::keep_for(&paths),
                paths,
                queued_at,
                done,
            }))
            .is_err()
        {
            return TakeIn::Restart;
        }
        port.replies.borrow_mut().push(reply);
        TakeIn::Taking
    }

    pub(crate) fn new_photo_events(&self) -> Option<&arrivals::Events> {
        self.take_ins.as_ref().map(|port| &port.events)
    }

    pub(crate) fn window_returned(&self) {
        let Some(events) = self.new_photo_events() else {
            return;
        };
        if arrivals::NEW_PHOTO_POLICY.when(true) == arrivals::When::Add {
            let _ = events
                .tx
                .send(Request::ReturnAndAdd(self.new_marks.clone()));
        } else {
            events.verify();
        }
    }

    pub(crate) fn pending_photos(&self) -> usize {
        self.new_photo_events().map_or(0, |events| events.count())
    }

    pub(crate) fn add_pending_photos(&self) -> bool {
        self.new_photo_events()
            .is_some_and(|events| events.add(self.new_marks.clone()))
    }

    #[cfg(test)]
    pub(crate) fn arrivals_barrier(&self) {
        let (tx, rx) = mpsc::channel();
        self.new_photo_events()
            .unwrap()
            .tx
            .send(Request::Barrier(tx))
            .unwrap();
        rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
    }

    /// Poll for a queued request the walk could not complete. Successful take-ins
    /// reach the view through the ordinary snapshot publication after `install_ready`.
    pub(crate) fn take_in_needs_restart(&mut self) -> bool {
        let Some(port) = &mut self.take_ins else {
            return false;
        };
        let mut restart = port.events.take_restart();
        port.replies
            .get_mut()
            .retain(|reply| match reply.try_recv() {
                Err(mpsc::TryRecvError::Empty) => true,
                result => {
                    restart |= result != Ok(true);
                    false
                }
            });
        restart
    }
}
