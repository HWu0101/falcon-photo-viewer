use super::checkpoint::Checkpoint;
use super::*;
use std::time::Instant;

const FINISH_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    /// Agreement covers only the cloud files listed in the selected groups of this plan.
    Apply {
        download_counted: bool,
    },
    Discard,
}

#[derive(Default)]
pub(crate) struct RotationResult {
    /// Discard has no source write. Apply supplies a new display base when known.
    /// A container whose rotation the decoder may already have consumed needs a fresh decode.
    /// On Apply, pass the result to `rebase_photo_view` before the next photo-view action or draw.
    pub(crate) completed: Vec<(ReviewKey, Option<u8>)>,
    pub(crate) changed: Vec<ReviewKey>,
    pub(crate) failed: Vec<ReviewKey>,
    /// A hardware or concurrent-file error also prevented rollback. Inspect both sides before retry.
    pub(crate) needs_inspection: Vec<ReviewKey>,
    pub(crate) skipped_cloud: Vec<(ReviewKey, usize)>,
    pub(crate) issues: BTreeMap<PathBuf, FolderIssue>,
    pub(crate) save_failures: HashSet<PathBuf>,
    pub(crate) cancelled: bool,
    /// Quit reached its deadline before receiving the worker's final event.
    pub(crate) worker_timed_out: bool,
    pub(crate) writer_confirmed: bool,
}

enum Event {
    Done(ReviewKey, u8, Option<u8>),
    Changed(ReviewKey),
    Failed(ReviewKey),
    Inspect(ReviewKey),
    Cloud(ReviewKey, usize),
    Waiting(PathBuf),
    End(bool),
}

pub(crate) struct RotationJob {
    saving: Rc<RefCell<LibrarySaving>>,
    receiver: mpsc::Receiver<Event>,
    cancel: Arc<AtomicBool>,
    action: Action,
    result: Option<RotationResult>,
    touched: HashSet<FolderIx>,
}

impl RotationPlan {
    pub(crate) fn run(
        self,
        saving: &Rc<RefCell<LibrarySaving>>,
        action: Action,
        cancel: Arc<AtomicBool>,
    ) -> Result<RotationJob, SubmitError> {
        self.start(
            saving,
            action,
            cancel,
            Arc::new(falcon_decode::file_is_cloud_placeholder),
            |_| {},
        )
    }

    pub(in crate::library_saving) fn start(
        mut self,
        saving: &Rc<RefCell<LibrarySaving>>,
        action: Action,
        cancel: Arc<AtomicBool>,
        cloud: Arc<Cloud>,
        after: impl Fn(&ReviewKey) + Send + 'static,
    ) -> Result<RotationJob, SubmitError> {
        current(&self.publication)?;
        let mut manager = saving.borrow_mut();
        if manager.rotation_running {
            return Err(SubmitError::Busy);
        }
        let mut result = RotationResult {
            issues: self.issues,
            ..Default::default()
        };
        self.groups.retain_mut(|group| {
            let node = &group.node;
            if support::review_data_unresolved(&node.path) {
                result
                    .issues
                    .insert((*node.path).clone(), FolderIssue::Waiting);
                return false;
            }
            let live = match manager.acquire(node).and_then(|live| {
                live.session.refresh_library(&live.shots, &live.store)?;
                Ok(live)
            }) {
                Ok(live) => live,
                Err(why) => {
                    result
                        .issues
                        .insert((*node.path).clone(), FolderIssue::Unreadable(why));
                    return false;
                }
            };
            group.photos.retain(|p| {
                let current = live.session.turn(&p.key.name) == p.plan.delta;
                if !current {
                    result.changed.push(p.key.clone());
                }
                current
            });
            !group.photos.is_empty()
        });
        let held = self.groups.iter().map(|g| g.node.record.folder).collect();
        let (tx, receiver) = mpsc::channel();
        let recovery = manager.rotation_recovery.clone();
        let writes = manager.jpeg_writes.clone();
        let stop = cancel.clone();
        std::thread::Builder::new()
            .name("library-rotation-run".into())
            .spawn(move || {
                'groups: for group in self.groups {
                    for mut photo in group.photos {
                        if stop.load(Ordering::Acquire) {
                            break 'groups;
                        }
                        if support::review_data_unresolved(&group.node.path) {
                            let _ = tx.send(Event::Waiting((*group.node.path).clone()));
                            break;
                        }
                        let event = match action {
                            Action::Discard => {
                                Event::Done(photo.key.clone(), photo.plan.delta, None)
                            }
                            Action::Apply { download_counted } => write(
                                &mut photo,
                                &group.cloud,
                                download_counted,
                                cloud.as_ref(),
                                recovery.as_deref(),
                                &group.node.path,
                                &writes,
                            ),
                        };
                        let done = matches!(event, Event::Done(..));
                        if tx.send(event).is_err() {
                            return;
                        }
                        if done {
                            after(&photo.key);
                        }
                    }
                }
                let _ = tx.send(Event::End(stop.load(Ordering::Acquire)));
            })
            .map_err(|_| SubmitError::WorkerUnavailable)?;
        manager.rotation_folders = held;
        manager.rotation_running = true;
        drop(manager);
        Ok(RotationJob {
            saving: saving.clone(),
            receiver,
            cancel,
            action,
            result: Some(result),
            touched: HashSet::new(),
        })
    }
}

fn write(
    photo: &mut Photo,
    agreed: &HashSet<PathBuf>,
    download_counted: bool,
    cloud: &Cloud,
    recovery: Option<&Path>,
    dir: &Path,
    writes: &JpegWrites,
) -> Event {
    if photo.stamps.is_empty() || photo.stamps.iter().any(|(p, was)| stamp(p) != Some(*was)) {
        return Event::Changed(photo.key.clone());
    }
    let (online, mut side) = reads(&photo.plan, cloud);
    let freed = online
        .iter()
        .filter(|p| !download_counted || !agreed.contains(*p))
        .count();
    if freed > 0 {
        return Event::Cloud(photo.key.clone(), freed);
    }
    // If the newly authorised sidecar contains no orientation, its original may now be
    // needed. Both were considered above before any permitted recall.
    if photo.plan.finished_is_jpeg {
        let path = photo.plan.finished.as_ref().expect("JPEG side");
        if side.is_none() && online.contains(&falcon_decode::sidecar_path_for(path, false)) {
            side = falcon_decode::sidecar_orientation(path, false);
        }
        let handle = if download_counted && agreed.contains(path) {
            File::open(path)
        } else {
            open_local(path)
        };
        let base = handle.ok().and_then(|file| {
            falcon_decode::preview_jpeg_rotation(path, file, side, photo.plan.delta).ok()
        });
        let Some((base, _)) = base else {
            return Event::Failed(photo.key.clone());
        };
        photo.plan.base_turns = base;
    }
    let Ok(hold) = Checkpoint::new(recovery, dir, &photo.key.name) else {
        return Event::Failed(photo.key.clone());
    };
    if let Err(e) = hold.arm() {
        return if e.kind() == io::ErrorKind::AlreadyExists {
            Event::Inspect(photo.key.clone())
        } else {
            Event::Failed(photo.key.clone())
        };
    }
    // The locator and the local checkpoint may have taken time. Probe again directly
    // before the worker opens the real inputs, including sidecars.
    let (now, _) = reads(&photo.plan, cloud);
    let freed = now
        .iter()
        .filter(|p| !download_counted || !agreed.contains(*p))
        .count();
    if freed > 0 {
        return if hold.retire().is_ok() {
            Event::Cloud(photo.key.clone(), freed)
        } else {
            Event::Inspect(photo.key.clone())
        };
    }
    match falcon_decode::apply_library_rotation(&photo.plan) {
        Ok(report) => {
            writes.remember(&photo.plan, &report);
            let known = photo.plan.finished.is_none() || photo.plan.finished_is_jpeg;
            Event::Done(
                photo.key.clone(),
                photo.plan.delta,
                known.then_some(report.new_base_turns),
            )
        }
        Err(falcon_decode::PairFailure::Unwritten) => {
            if hold.retire().is_ok() {
                Event::Failed(photo.key.clone())
            } else {
                Event::Inspect(photo.key.clone())
            }
        }
        Err(falcon_decode::PairFailure::NeedsInspection) => Event::Inspect(photo.key.clone()),
    }
}

impl RotationJob {
    /// Drain at a tick before publishing the next roll, or during quit with `cancel_and_finish`.
    /// The final drain hands the installed one-folder view back and returns the result once.
    /// Process completed writes even when a graceful quit cancelled the remainder.
    pub(crate) fn poll(&mut self) -> Option<RotationResult> {
        self.drain(None)
    }

    pub(crate) fn cancel_and_finish(mut self) -> Option<RotationResult> {
        self.cancel_and_drain()
    }

    fn cancel_and_drain(&mut self) -> Option<RotationResult> {
        let deadline = Instant::now() + FINISH_TIMEOUT;
        self.cancel.store(true, Ordering::Release);
        self.drain(Some(deadline))
    }

    fn drain(&mut self, deadline: Option<Instant>) -> Option<RotationResult> {
        let result = self.result.as_mut()?;
        let mut manager = self.saving.borrow_mut();
        let mut changed: HashMap<FolderIx, HashSet<String>> = HashMap::new();
        let final_drain = loop {
            let event = if let Some(deadline) = deadline {
                let remaining = deadline.saturating_duration_since(Instant::now());
                let received = if remaining.is_zero() {
                    Err(mpsc::RecvTimeoutError::Timeout)
                } else {
                    self.receiver.recv_timeout(remaining)
                };
                if matches!(received, Err(mpsc::RecvTimeoutError::Timeout)) {
                    result.worker_timed_out = true;
                }
                received.ok()
            } else {
                match self.receiver.try_recv() {
                    Ok(event) => Some(event),
                    Err(mpsc::TryRecvError::Empty) => break false,
                    Err(mpsc::TryRecvError::Disconnected) => None,
                }
            };
            match event {
                Some(Event::Done(key, delta, base)) => {
                    let live = &manager.live[&key.folder];
                    let remaining = live.session.turn(&key.name).wrapping_sub(delta) & 3;
                    live.session.set_turn(&key.name, remaining);
                    changed
                        .entry(key.folder)
                        .or_default()
                        .insert(key.name.to_string());
                    result.completed.push((key, base));
                }
                Some(Event::Changed(key)) => result.changed.push(key),
                Some(Event::Failed(key)) => result.failed.push(key),
                Some(Event::Inspect(key)) => {
                    result.needs_inspection.push(key);
                }
                Some(Event::Cloud(key, n)) => result.skipped_cloud.push((key, n)),
                Some(Event::Waiting(dir)) => {
                    result.issues.insert(dir, FolderIssue::Waiting);
                }
                Some(Event::End(cancelled)) => {
                    result.cancelled = cancelled;
                    break true;
                }
                None => {
                    result.cancelled = true;
                    break true;
                }
            }
        };
        if !changed.is_empty() {
            manager.bump();
        }
        for (folder, names) in changed {
            crate::library_marks::forget_turns(folder, &names);
            self.touched.insert(folder);
            manager.dirty.insert(folder);
            let reason = if self.action == Action::Discard {
                SaveReason::Leaving
            } else {
                SaveReason::ApplyFinished
            };
            if !manager.flush(folder, reason, &support::enqueue_library_review) {
                result
                    .save_failures
                    .insert((*manager.live[&folder].dir).clone());
            }
        }
        if !final_drain {
            return None;
        }
        let dirs: Vec<_> = self
            .touched
            .iter()
            .map(|ix| (*manager.live[ix].dir).clone())
            .collect();
        // Quit gives the writer what remains of the worker's budget.
        let writer_wait = deadline.map_or(FINISH_TIMEOUT, |deadline| {
            deadline.saturating_duration_since(Instant::now())
        });
        result.writer_confirmed = crate::ui_thread::allowed("a finished Library rotation waits on the interface thread until its review files are on disk", 8,
            || support::writer_confirmed_for(dirs.clone(), writer_wait));
        for dir in dirs {
            if support::review_final_status(&dir) == Some(ReviewSaveStatus::Failed) {
                result.save_failures.insert(dir);
            }
        }
        for (key, _) in &result.completed {
            let dir = manager.live[&key.folder].dir.as_path();
            if result.writer_confirmed && !result.save_failures.contains(dir) {
                if Checkpoint::new(manager.rotation_recovery.as_deref(), dir, &key.name)
                    .and_then(|hold| hold.retire())
                    .is_err()
                {
                    result.needs_inspection.push(key.clone());
                }
            } else {
                let delta = manager.live[&key.folder].session.turn(&key.name);
                manager
                    .rotation_releases
                    .borrow_mut()
                    .entry(dir.to_owned())
                    .or_default()
                    .insert(key.name.to_string(), delta);
            }
        }
        let released = std::mem::take(&mut manager.rotation_folders);
        manager.rotation_running = false;
        drop(manager);
        crate::library_persistence::return_released_photo(&self.saving, &released);
        self.result.take()
    }
}

impl Drop for RotationJob {
    fn drop(&mut self) {
        if self.result.is_some() {
            self.cancel_and_drain();
        }
    }
}
