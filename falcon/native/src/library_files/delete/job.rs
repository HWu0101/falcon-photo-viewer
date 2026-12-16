use super::*;

#[derive(Clone)]
struct Receipt {
    original: PathBuf,
    locator: PathBuf,
    image: PathBuf,
    image_identity: Identity,
}
struct DeletedPart {
    ix: u32,
    files: BTreeMap<PathBuf, Receipt>,
}
pub(in crate::library_files) struct Deleted {
    root: Arc<PathBuf>,
    parts: BTreeMap<PathBuf, DeletedPart>,
    running: bool,
}
impl Deleted {
    fn in_scope(&self, live: &RollSnapshot) -> bool {
        folders_in_scope(
            live,
            &self.root,
            self.parts.iter().map(|(p, part)| (part.ix, p.as_path())),
        )
    }
}

/// The deletes the engine holds, for [`FileActions::held`].
pub(in crate::library_files) fn held(state: &Finished) -> impl Iterator<Item = Held> + '_ {
    state.deleted.iter().map(|(&stamp, record)| Held { stamp, root: record.root.clone(), ready: !record.running })
}

/// Keep each completed folder available even if the worker unwinds in a later one. An
/// in-flight record cannot be claimed twice. No state lock spans a filesystem operation.
pub(crate) struct DeleteJob {
    pub(crate) seq: u64,
    pub(crate) root: Arc<PathBuf>,
    work: Option<DeletePlan>,
    io: Arc<dyn DeleteIo>,
    finished: Arc<Mutex<Finished>>,
    cancel: Arc<AtomicBool>,
    dirs: Vec<PathBuf>,
    barrier: WriterReady,
    #[cfg(test)]
    after_group: Arc<dyn Fn(usize) + Send + Sync>,
}
impl FileActions {
    fn file_job(&self, seq: u64, root: Arc<PathBuf>, work: Option<DeletePlan>, dirs: Vec<PathBuf>) -> DeleteJob {
        DeleteJob {
            seq,
            root,
            work,
            io: self.delete_io.clone(),
            finished: self.finished.clone(),
            cancel: self.cancel.clone(),
            dirs,
            barrier: self.writer_ready.clone(),
            #[cfg(test)]
            after_group: self.after_group.clone(),
        }
    }
    /// Submit the current counted set. A plan that asks can run only after its own
    /// `after_confirmation` acknowledgment. A refusal queues no work.
    pub(crate) fn delete(&self, plan: DeletePlan) -> Result<(), SubmitError> {
        if self.busy.load(Ordering::SeqCst) {
            return Err(SubmitError::Busy);
        }
        if !plan.issuer.ptr_eq(&Arc::downgrade(&self.finished)) {
            return Err(SubmitError::OutsideScope);
        }
        check_publication(&plan.publication)?;
        if plan.confirmation == Confirmation::Required {
            return Err(SubmitError::ConfirmationRequired);
        }
        let dirs = flush_rating_folders(plan.groups.iter().filter(|g| !g.photos.is_empty()).map(|g| g.dir.clone()));
        let seq = crate::next_act_seq(&self.clock);
        if self.queue.quiet() {
            self.cancel.store(false, Ordering::SeqCst);
        }
        self.queue
            .push_library_delete(self.file_job(seq, plan.root.clone(), Some(plan), dirs));
        Ok(())
    }
    /// Offer only a Delete with outstanding receipts in scope. Files counted in
    /// `bin_without_receipt` must be restored by hand from the system bin.
    #[cfg_attr(not(test), expect(dead_code, reason = "built ahead of the Library's interface: the Library's file controls (copy, move, delete, empty Rejected) consume it (header of library_files.rs)"))]
    pub(crate) fn recover_offer(&self, live: &RollSnapshot) -> Option<u64> {
        if self.busy.load(Ordering::SeqCst) {
            return None;
        }
        let state = self.finished.lock().unwrap_or_else(|e| e.into_inner());
        state
            .deleted
            .iter()
            .rev()
            .find(|(_, record)| !record.running && record.in_scope(live))
            .map(|(&seq, _)| seq)
    }
    #[cfg_attr(not(test), expect(dead_code, reason = "the engine's rows recover over a live roll; the Library's notice recovers from the record alone (recover_held)"))]
    pub(crate) fn recover(&self, live: Arc<RollSnapshot>, seq: u64) -> Result<(), SubmitError> {
        if self.busy.load(Ordering::SeqCst) {
            return Err(SubmitError::Busy);
        }
        root(&live).ok_or(SubmitError::MissingRoot)?;
        let state = self.finished.lock().unwrap_or_else(|e| e.into_inner());
        if !state.deleted.get(&seq).is_some_and(|r| !r.running && r.in_scope(&live)) {
            return Err(SubmitError::OutsideScope);
        }
        drop(state);
        self.recover_held(seq)
    }
    /// Queue the delete recorded under `seq` back from the bin, from the record alone: its top folder and its folders
    /// are the record's, so no roll needs to be shown or walked to the end (the Library's notice,
    /// `library_file_ops.rs`). `OutsideScope`: no such record, or it is being recovered now.
    pub(crate) fn recover_held(&self, seq: u64) -> Result<(), SubmitError> {
        if self.busy.load(Ordering::SeqCst) {
            return Err(SubmitError::Busy);
        }
        let mut state = self.finished.lock().unwrap_or_else(|e| e.into_inner());
        let record = state.deleted.get_mut(&seq).filter(|r| !r.running).ok_or(SubmitError::OutsideScope)?;
        record.running = true;
        let root = record.root.clone();
        let dirs: Vec<_> = record.parts.keys().cloned().collect();
        drop(state);
        let dirs = flush_rating_folders(dirs);
        if self.queue.quiet() {
            self.cancel.store(false, Ordering::SeqCst);
        }
        self.queue
            .push_library_delete(self.file_job(seq, root, None, dirs));
        Ok(())
    }
    /// The stamps of the deletes `live` can recover now (not one being recovered), oldest first: the Library offers a
    /// notice's Recover by its own stamp (`library_file_ops::offers`).
    pub(crate) fn recover_stamps(&self, live: &RollSnapshot) -> Vec<u64> {
        let state = self.finished.lock().unwrap_or_else(|e| e.into_inner());
        state.deleted.iter().filter(|(_, record)| !record.running && record.in_scope(live)).map(|(&seq, _)| seq).collect()
    }
    pub(crate) fn take_delete_result(&self) -> Option<DeleteResult> {
        self.finished
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .delete_reports
            .pop_front()
    }
}

impl DeleteJob {
    pub(crate) fn run(mut self) {
        let mut result = DeleteResult::new(self.root.clone(), self.work.is_none());
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            // Like the photo view, give outstanding star/sidecar writes a bounded wait, then
            // proceed. A changed member or sidecar set will fail its identity check.
            result.writer_unconfirmed = !(self.barrier)(std::mem::take(&mut self.dirs));
            if let Some(plan) = self.work.take() {
                result.shown = plan.folders;
                result.excluded = plan.issues;
                for group in plan.groups {
                    self.delete_group(&group, &mut result);
                    #[cfg(test)]
                    (self.after_group)(result.folders.len() - 1);
                }
            } else {
                self.restore(&mut result);
            }
        }));
        result.interrupted |= outcome.is_err();
        let mut state = self.finished.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(record) = state.deleted.get_mut(&self.seq) {
            record.running = false;
            if record.parts.is_empty() {
                state.deleted.remove(&self.seq);
            } else {
                result.stamp = Some(self.seq);
            }
        }
        state.delete_reports.push_back(result);
    }

    fn delete_group(&self, g: &Group, result: &mut DeleteResult) {
        let r = result.folders.entry(g.dir.clone()).or_default();
        if g.photos.is_empty() {
            return;
        }
        let count = || g.photos.iter().map(|p| p.files().count()).sum::<usize>();
        if result.interrupted || self.cancel.load(Ordering::Relaxed) {
            r.cancelled = count();
            return;
        }
        if g.drive_asks != self.io.drive_asks(&g.dir) {
            r.route_changed = true;
            r.refused = count();
            return;
        }
        if !worker::local_dir(&self.root, &g.dir) {
            if matches!(fs::symlink_metadata(&g.dir), Err(e) if e.kind() == io::ErrorKind::NotFound)
            {
                r.missing = count();
            } else {
                r.refused = count();
            }
            result.reread.push(g.dir.clone());
            return;
        }
        let mut ready = Vec::new();
        let mut bin = Vec::new();
        let mut originals = HashMap::new();
        for photo in &g.photos {
            if photo.check().is_err() {
                for (path, _, _) in photo.files() {
                    if matches!(Identity::read(path), Err(DeleteIssue::Missing)) {
                        r.missing += 1;
                    } else {
                        r.refused += 1;
                    }
                }
                continue;
            }
            ready.push(photo);
            for (path, id, member) in photo.files() {
                originals.insert(path, (id, member));
                if !photo.for_good {
                    bin.push(path.to_owned());
                }
            }
        }
        let sent = Mutex::new(BTreeSet::<PathBuf>::new());
        let verify = |path: &Path| {
            !self.cancel.load(Ordering::Relaxed)
                && worker::local_dir(&self.root, &g.dir)
                && originals.get(path).is_some_and(|(id, member)| {
                    Identity::read(path) == Ok(*id)
                        && (path == member.image
                            || match Identity::read(&member.image) {
                                Ok(now) => now == member.identity,
                                Err(DeleteIssue::Missing) => {
                                    sent.lock().unwrap().contains(&member.image)
                                }
                                _ => false,
                            })
                })
        };
        if !bin.is_empty() {
            let mut record = |original: PathBuf, locator: Option<PathBuf>| {
                let Some(&(_, member)) = originals.get(original.as_path()) else {
                    return;
                };
                if support::still_present(&original) {
                    return;
                }
                sent.lock().unwrap().insert(original.clone());
                if let Some(locator) = locator {
                    self.keep(
                        &g.dir,
                        g.ix,
                        Receipt {
                            original,
                            locator,
                            image: member.image.clone(),
                            image_identity: member.identity,
                        },
                    );
                } else {
                    r.bin_without_receipt += 1;
                }
            };
            result.interrupted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                self.io.recycle_each(&bin, &verify, &mut record)
            }))
            .is_err();
        }
        for photo in ready {
            let mut stopped = result.interrupted;
            for (path, _, _) in photo.files() {
                if photo.for_good && !stopped {
                    if verify(path) && fs::remove_file(path).is_ok() {
                        sent.lock().unwrap().insert(path.to_owned());
                    } else {
                        stopped = true;
                    }
                }
                if sent.lock().unwrap().contains(path) {
                    if photo.for_good {
                        r.for_good.files += 1;
                    } else {
                        r.bin.files += 1;
                    }
                } else if result.interrupted || self.cancel.load(Ordering::Relaxed) {
                    r.cancelled += 1;
                } else if matches!(Identity::read(path), Err(DeleteIssue::Missing)) {
                    r.missing += 1;
                } else {
                    r.refused += 1;
                }
            }
            if photo
                .members
                .iter()
                .all(|m| sent.lock().unwrap().contains(&m.image))
            {
                if photo.for_good {
                    r.for_good.photos += 1;
                } else {
                    r.bin.photos += 1;
                }
                result.departed.push((photo.key, g.listing.clone()));
            }
        }
        if !sent.into_inner().unwrap().is_empty() || r.refused + r.missing > 0 {
            result.reread.push(g.dir.clone());
        }
    }
    fn keep(&self, folder: &Path, ix: u32, receipt: Receipt) {
        let mut state = self.finished.lock().unwrap_or_else(|e| e.into_inner());
        let record = state.deleted.entry(self.seq).or_insert_with(|| Deleted {
            root: self.root.clone(),
            parts: Default::default(),
            running: true,
        });
        let part = record
            .parts
            .entry(folder.to_owned())
            .or_insert_with(|| DeletedPart {
                ix,
                files: Default::default(),
            });
        part.files.insert(receipt.original.clone(), receipt);
    }

    fn restore(&self, result: &mut DeleteResult) {
        let groups: Vec<_> = {
            let state = self.finished.lock().unwrap_or_else(|e| e.into_inner());
            let record = &state.deleted[&self.seq];
            record
                .parts
                .iter()
                .map(|(dir, part)| {
                    (
                        dir.clone(),
                        part.files.values().cloned().collect::<Vec<_>>(),
                    )
                })
                .collect()
        };
        for (dir, mut files) in groups {
            let r = result.folders.entry(dir.clone()).or_default();
            // A sidecar may return after its image, including on a later retry. Never attach
            // it to a new occupant of a refused image's original place.
            files.sort_by_key(|f| f.image != f.original);
            let mut blocked_images = BTreeSet::new();
            for file in files {
                if self.cancel.load(Ordering::Relaxed) {
                    r.cancelled += 1;
                    continue;
                }
                let side = file.image != file.original;
                let may_restore = worker::local_dir(&self.root, &dir)
                    && (!side
                        || (!blocked_images.contains(&file.image)
                            && Identity::read(&file.image) == Ok(file.image_identity)));
                let status = if may_restore {
                    match fs::symlink_metadata(&file.original) {
                        Ok(_) => RestoreStatus::Occupied,
                        Err(e) if e.kind() == io::ErrorKind::NotFound => {
                            self.io.restore(&file.original, &file.locator)
                        }
                        Err(_) => RestoreStatus::Refused,
                    }
                } else {
                    RestoreStatus::Refused
                };
                match status {
                    RestoreStatus::Returned => r.returned += 1,
                    RestoreStatus::Missing => r.not_in_bin += 1,
                    RestoreStatus::Occupied => r.occupied += 1,
                    RestoreStatus::Refused => r.refused += 1,
                }
                if !side && matches!(status, RestoreStatus::Occupied | RestoreStatus::Refused) {
                    blocked_images.insert(file.original.clone());
                }
                if matches!(status, RestoreStatus::Returned | RestoreStatus::Missing) {
                    let mut state = self.finished.lock().unwrap_or_else(|e| e.into_inner());
                    let record = state.deleted.get_mut(&self.seq).unwrap();
                    let part = record.parts.get_mut(&dir).unwrap();
                    part.files.remove(&file.original);
                    if part.files.is_empty() {
                        record.parts.remove(&dir);
                    }
                }
            }
            if r.returned > 0 {
                result.reread.push(dir);
            }
        }
    }
}
