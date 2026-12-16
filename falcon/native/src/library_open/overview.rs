//! Sort-menu access to the retained order and its opening worker.
use super::*;

impl OpenSession {
    pub(crate) fn overview_order(&self) -> (u64, u64) {
        (self.session, self.source_generation)
    }

    pub(crate) fn overview_folders(&self) -> &BTreeMap<u32, Node> {
        self.source.as_ref().unwrap().folders()
    }

    pub(crate) fn overview_overrides(
        &self,
        review: &crate::review_store::ReviewStore,
    ) -> HashMap<PhotoKey, u8> {
        let records = self.overview_folders();
        let live = review.marks();
        let index = review.index();
        (0..index.len())
            .filter_map(|i| {
                let key = self.photo(index.id_at(i)?)?;
                let mark = live[i];
                (mark != records.get(&key.folder)?.record.marks(key.row as usize) >> 3)
                    .then_some((key, mark))
            })
            .collect()
    }

    pub(crate) fn overview_feed(
        &self,
        installed: &HashMap<PhotoKey, u8>,
    ) -> crate::sort_overview::OverviewFeed {
        let source = self.source.as_ref().unwrap();
        crate::sort_overview::OverviewFeed::library(
            source.overview_root(),
            source.original.cut,
            source.layer,
            source.photos(),
            source.folders(),
            |key| installed.get(&key).copied(),
        )
    }

    pub(crate) fn overview_waiting(&self) -> bool {
        self.overview_ticket.is_some()
    }

    pub(crate) fn pending_overview_rank(&self) -> Option<usize> {
        self.position(self.overview_target?.0).map(|p| p.rank)
    }

    pub(crate) fn release_overview(
        &mut self,
        current: Option<ShotId>,
        navigation: crate::navigation::NavigationStamp,
    ) {
        self.overview_dragging = false;
        self.overview_presenting = None;
        self.overview_release = current.and_then(|id| Some((self.photo(id)?, navigation)));
    }

    pub(crate) fn overview_released(&self) -> bool {
        self.overview_release.is_some()
    }

    /// The photo identity also catches navigation that changes the view without stepping its counter.
    pub(crate) fn check_release(
        &mut self,
        current: Option<PhotoKey>,
        navigation: crate::navigation::NavigationStamp,
    ) -> bool {
        if self
            .overview_release
            .is_some_and(|(photo, stamp)| current == Some(photo) && navigation == stamp)
        {
            return true;
        }
        self.cancel_overview();
        false
    }

    /// The renderer records the slot for a fast frame, thumbnail stand-in or terminal failure.
    /// A new press or release can replace a cold landing immediately.
    pub(crate) fn waiting_for_picture(
        &mut self,
        shown: Option<usize>,
        stage_visible: bool,
    ) -> bool {
        if self.overview_dragging
            && stage_visible
            && self.overview_presenting.is_some()
            && self.overview_presenting != shown
        {
            return true;
        }
        self.overview_presenting = None;
        false
    }

    pub(crate) fn cancel_released_overview(&mut self) {
        if self.overview_release.is_some() {
            self.cancel_overview();
        }
    }

    pub(crate) fn cancel_overview(&mut self) {
        if self.overview_ticket.take().is_some() {
            let worker = self.worker.as_ref().unwrap();
            worker.overview.live.store(0, Ordering::Release);
            if let Some((_, window)) = worker.overview.ready.lock().unwrap().take() {
                worker.retire(window);
            }
        }
        self.overview_presenting = None;
        self.overview_target = None;
        self.overview_release = None;
        self.overview_explicit = None;
    }

    /// RESUME YIELDS TO A LATER MOVE (Codex review 169, 5 December 2026): the person moving the current photo after
    /// Resume's press (a click, a key, the wheel, a jump, another Resume within the list: each steps the navigation
    /// stamp, and a move that does not still changes the current photo) supersedes the Resume still being prepared. Its
    /// ticket is dropped and nothing of it lands, so nothing of it downloads either. Each tick, before the landing
    /// (`library_bridge::poll_opening`), with the current photo shown Library or not. Opening another folder or list
    /// closes the session, which drops it too.
    pub(crate) fn check_resume(&mut self, current: Option<PhotoKey>, navigation: crate::navigation::NavigationStamp) {
        if self.overview_explicit.is_some_and(|press| press != (current, navigation)) {
            self.cancel_overview();
        }
    }

    /// Resolve by photo identity even when an immediate one-folder rescan left holes in the installed range.
    /// An installed or cloud-only target supersedes any far preparation immediately.
    pub(crate) fn overview_jump(&mut self, rank: usize, index: &ShotIndex, other: Option<ShotId>) -> Option<usize> {
        self.far_jump(rank, index, None, other)
    }

    /// RESUME OVER THE WHOLE LIST (FINDINGS-165 1, 5 December 2026): the Resume button's photo when the installed list
    /// does not hold it (a Timeline list keeps a stretch of `WINDOW_TARGET` ranks; a year can hold tens of thousands of
    /// photos). The photo is found by its folder (`folder`, the folder its offer was made in) and its exact name in the
    /// Library's whole order, and the list is brought to it the far way the Sort menu's overview uses: a window
    /// prepared around it lands with it current (`folder_opening.rs`, the overview landing). The installed place when
    /// the list holds it after all (`None`: it is on its way, or the order holds no such photo and nothing happens).
    /// The press is an explicit action on that one photo, so a photo whose file is only in the cloud is not refused
    /// (its own view may download that one file, as Resume within the list does); preparing the stretch around it
    /// downloads nothing. `press`: the photo current at the press and the navigation stamp then; a later move of the
    /// current photo supersedes the request ([`Self::check_resume`]).
    pub(crate) fn resume_jump(&mut self, folder: crate::identity::FolderIx, name: &str, index: &ShotIndex,
        press: (Option<ShotId>, crate::navigation::NavigationStamp)) -> Option<usize> {
        let source = self.source.as_ref()?;
        let node = source.folders().values().find(|node| node.record.folder == folder)?;
        let key = PhotoKey { folder: node.ix, row: node.record.named_row(name)? };
        let rank = *source.ranks().get(&key)?;
        let at = press.0.and_then(|id| self.photo(id));
        self.far_jump(rank, index, Some((at, press.1)), None)
    }

    /// The landing of a far window (`ReadyWindow::overview`), asked by `folder_opening.rs` before it lands one:
    /// `None`, it does not land (the Sort menu's drag never stops on a photo whose file is only in the cloud);
    /// `Some(resumed)`, it lands, and `resumed` says it is Resume's ([`Self::resume_jump`]), whose landing brings the
    /// shown Library to the photo (`roll_stand::jumped`).
    pub(crate) fn far_landing(&self, ready: &ReadyWindow) -> Option<bool> {
        let shot = &ready.prepared.shots[ready.start];
        if self.overview_explicit.is_some() {
            // Check at the landing: the saved file can already be gone while the retained order still holds it.
            support::resume_target_exists(shot).then_some(true)
        } else {
            crate::sort_overview::local_photo(shot).then_some(false)
        }
    }

    /// A pin or focus change can choose a different stationary photo while the worker is preparing the jump.
    /// Retire a window that cannot keep it, and prepare around the newest destination and stationary photo.
    pub(crate) fn keep_overview_partner(&mut self, mut ready: ReadyWindow, half: i32, other: Option<ShotId>) -> Option<ReadyWindow> {
        let other = other.and_then(|id| self.photo(id));
        let other_rank = other.and_then(|key| ready.prepared.source.ranks().get(&key).copied());
        let Some(other_rank) = other_rank else {
            self.worker.as_ref()?.retire(ready.prepared);
            self.cancel_overview();
            return None;
        };
        self.overview_target.as_mut()?.1 = other;
        if super::super::slot_at(&ready.prepared.range, ready.prepared.gap.as_ref(), other_rank).is_none() {
            self.worker.as_ref()?.retire(ready.prepared);
            self.prepare_overview(self.pending_overview_rank()?);
            return None;
        }
        ready.overview_half = Some(half);
        Some(ready)
    }

    /// The overview's far jump; `explicit`: Resume's, with its press ([`Self::resume_jump`]).
    fn far_jump(&mut self, rank: usize, index: &ShotIndex, explicit: Option<ResumePress>, other: Option<ShotId>) -> Option<usize> {
        // Passive edge preparation for the old position can retire. A list revision, in contrast,
        // keeps its independent ticket and all of its original landing holds.
        if !self.updating && self.pending.is_some_and(|t| t.moving) {
            self.worker.as_ref()?.live.store(0, Ordering::Release);
            self.pending = None;
            self.last_requested = None;
        }
        let source = self.source.as_ref()?;
        let key = *source.photos().get(rank)?;
        if self.keys.is_empty() {
            return None;
        }
        let gap = self.gap.as_ref();
        let local = if let Some(range) = self.range.as_ref().filter(|r| r.len() - gap.map_or(0, Range::len) == self.keys.len())
        {
            super::super::slot_at(range, gap, rank)
                .filter(|&i| index.id_at(i).and_then(|id| self.photo(id)) == Some(key))
        } else {
            self.overview_ids
                .get_or_init(|| self.keys.iter().map(|(&id, &key)| (key, id)).collect())
                .get(&key)
                .and_then(|&id| index.position_of(id))
        };
        if local.is_some() {
            self.cancel_overview();
            return local;
        }
        let target = (key, other.and_then(|id| self.photo(id)));
        if self.overview_target == Some(target) {
            // A repeated Resume keeps the request, from its newest press.
            if explicit.is_some() { self.overview_explicit = explicit; }
            return None;
        }
        if explicit.is_none() && source.folders()[&key.folder]
            .record
            .overview_cloud(key.row as usize)
        {
            self.cancel_overview();
            return None;
        }
        self.overview_target = Some(target);
        self.overview_explicit = explicit;
        if !self.overview_waiting() {
            self.prepare_overview(rank);
        }
        None
    }

    pub(super) fn prepare_overview(&mut self, rank: usize) {
        let source = self
            .source
            .as_ref()
            .expect("overview has an installed order");
        self.serial = self.serial.wrapping_add(1);
        let ticket = Ticket {
            session: self.session,
            request: self.serial,
            moving: true,
        };
        let worker = self
            .worker
            .as_ref()
            .expect("overview has an opening worker");
        worker
            .overview
            .live
            .store(ticket.request, Ordering::Release);
        self.overview_ticket = Some(ticket);
        let request = Request {
            ticket,
            snapshot: source.clone(),
            rank,
            installed: None,
        };
        if worker
            .overview
            .latest
            .lock()
            .unwrap()
            .replace((request, self.overview_target.and_then(|(_, other)| other)))
            .is_none()
        {
            let _ = worker.tx.send(Work::Overview);
        }
    }
}
