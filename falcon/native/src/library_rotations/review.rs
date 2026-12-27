//! Apply with Auto-orient off. Count the displayed photos on a worker, then ask about
//! the setting. A positive answer checks the same inputs again before changing the
//! pending turns. Neither branch passes the answer on to an Apply worker.
use super::{count_i32, rotations, RotationPlan, Window};
use crate::{confirm_dialog, identity::{ReviewKey, ShotIndex}, library_marks, library_open,
    library_persistence, log_event, review_peek::open_local, support};
use falcon_decode::Shot;
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    io,
    path::{Path, PathBuf},
    sync::{atomic::Ordering, mpsc, Arc},
    time::SystemTime,
};

#[derive(Default)]
pub(crate) struct State {
    checking: RefCell<Option<mpsc::Receiver<Checked>>>,
    offered: RefCell<Option<Plan>>,
}

impl State {
    pub(super) fn cancel(&self) {
        self.checking.borrow_mut().take();
        self.offered.borrow_mut().take();
    }

    fn start(&self, work: impl FnOnce() -> Option<Checked> + Send + 'static) {
        self.cancel();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            if let Some(done) = work() { let _ = tx.send(done); }
        });
        *self.checking.borrow_mut() = Some(rx);
    }
}

enum Checked {
    Ask(Plan),
    Enable(Plan),
}

enum Scope {
    Folder { index: Arc<ShotIndex>, raw_mode: bool },
    Library(RotationPlan),
}

struct Reading {
    before: u8,
    finished: Option<u8>,
    raw: Option<u8>,
    display: Option<u8>,
}

/// A local original or sidecar, or a sidecar known to be absent. A new sidecar also
/// invalidates the count, even if its photo has not changed.
type Stamp = (u64, SystemTime);

struct Plan {
    scope: Scope,
    readings: HashMap<ReviewKey, Reading>,
    inputs: Vec<(PathBuf, Option<Stamp>)>,
    unchecked: usize,
    different: usize,
    unknown_partner: usize,
}

fn stamp(meta: &std::fs::Metadata) -> Option<Stamp> {
    if !meta.is_file() || falcon_decode::metadata_is_cloud_placeholder(meta) { return None; }
    Some((meta.len(), meta.modified().ok()?))
}

impl Plan {
    fn new(scope: Scope) -> Self {
        Self { scope, readings: HashMap::new(), inputs: Vec::new(),
            unchecked: 0, different: 0, unknown_partner: 0 }
    }

    fn inspect(
        &mut self, key: ReviewKey, shot: &Shot, before: u8, listed: [bool; 2], cloud: &rotations::Cloud,
    ) {
        let mut base = |raw: bool| {
            let path = if raw { shot.raw.as_deref()? } else { shot.jpg.as_deref().filter(|_| shot.has_jpg)? };
            let side = falcon_decode::sidecar_path_for(path, raw);
            if !listed[usize::from(raw)] || cloud(path) || cloud(&side) { return None; }
            let source = open_local(path).ok()?;
            let source_stamp = stamp(&source.metadata().ok()?)?;
            let (sidecar, side_stamp) = match open_local(&side) {
                Ok(file) => {
                    let observed = stamp(&file.metadata().ok()?)?;
                    (Some(file), Some(observed))
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => (None, None),
                Err(_) => return None,
            };
            let turns = falcon_decode::review_base_turns(shot, raw, source, sidecar)?;
            self.inputs.push((path.to_owned(), Some(source_stamp)));
            self.inputs.push((side, side_stamp));
            Some(turns)
        };
        let finished = base(false);
        let raw = base(true);
        // The Library and the fast preview show the finished member. RAW mode's
        // full-detail photo uses the camera file. A passenger never supplies pixels.
        let use_raw = !shot.has_jpg || (shot.has_raw && matches!(self.scope, Scope::Folder { raw_mode: true, .. }));
        let (display, partner) = if use_raw { (raw, finished) } else { (finished, raw) };
        if display.is_none() {
            self.unchecked += 1;
        } else if shot.has_jpg && shot.has_raw {
            if partner.is_none() {
                self.unknown_partner += 1;
            } else if partner != display {
                self.different += 1;
            }
        }
        self.readings.insert(key, Reading { before, finished, raw, display });
    }

    fn files_current(&self, cloud: &rotations::Cloud) -> bool {
        self.inputs.iter().all(|(path, was)| {
            if cloud(path) { return false; }
            match std::fs::symlink_metadata(path) {
                Ok(meta) => was.is_some() && stamp(&meta) == *was,
                Err(e) => was.is_none() && e.kind() == io::ErrorKind::NotFound,
            }
        })
    }

    fn current(&self, w: &Window<'_>) -> bool {
        if w.rot.auto.get() || w.busy.load(Ordering::SeqCst) || self.readings.is_empty() { return false; }
        match &self.scope {
            Scope::Library(plan) => w.app.get_library_mounted()
                && library_persistence::sessions().is_some_and(|s| plan.review_current(&s.borrow())),
            Scope::Folder { index, raw_mode } => {
                if w.app.get_library_mounted() || w.app.get_opening_photo() || *raw_mode != w.rot.raw_mode.get()
                    || !library_open::permit(library_open::WriteAction::Rotation)
                    || support::apply_rotations_waits(&w.rot.row().spelling)
                    || library_persistence::owns(Path::new(&w.rot.row().spelling))
                { return false; }
                let list = w.shots.lock().unwrap_or_else(|e| e.into_inner());
                let turns = w.rot.delta_idx.borrow();
                Arc::ptr_eq(index, list.index()) && turns.len() == self.readings.len()
                    && turns.iter().all(|(&place, &delta)| {
                        let key = w.rot.key(&list[place].name);
                        self.readings.get(&key).is_some_and(|r| r.before == delta && w.rot.delta_named(&key) == delta)
                    })
            }
        }
    }

    fn words(&self) -> confirm_dialog::RotationReview {
        let total = self.readings.len();
        let same = self.readings.values().filter(|r| r.display == Some(r.before)).count();
        let body = if self.unchecked == total {
            crate::i18n::tr("Auto-orient is off. Turn on Auto-orient to review the result. Choose Apply again to write changes.").to_owned()
        } else if total == 1 {
            tr_plural!(same,
                "Auto-orient is off. {n} photo already matches its saved orientation. Turn on Auto-orient to review the result. Choose Apply again to write changes.",
                "Auto-orient is off. {n} photos already match their saved orientation. Turn on Auto-orient to review the result. Choose Apply again to write changes.")
        } else {
            tr_plural!(same,
                "Auto-orient is off. {n} of {total} photos already matches its saved orientation. Turn on Auto-orient to review the result. Choose Apply again to write changes.",
                "Auto-orient is off. {n} of {total} photos already match their saved orientation. Turn on Auto-orient to review the result. Choose Apply again to write changes.",
                total = total)
        };
        let mut warnings = Vec::new();
        if self.unchecked > 0 {
            warnings.push(tr_plural!(self.unchecked,
                "Couldn’t check {n} photo. Its manual rotation will stay. Review it before applying.",
                "Couldn’t check {n} photos. Their manual rotations will stay. Review them before applying.").into());
        }
        if self.different > 0 {
            warnings.push(tr_plural!(self.different,
                "{n} RAW + image pair has different rotations. The other file may look different.",
                "{n} RAW + image pairs have different rotations. The other files may look different.").into());
        }
        if self.unknown_partner > 0 {
            warnings.push(tr_plural!(self.unknown_partner,
                "Couldn’t check the other file in {n} RAW + image pair. It may look different.",
                "Couldn’t check the other files in {n} RAW + image pairs. They may look different.").into());
        }
        confirm_dialog::RotationReview { photos: count_i32(total), body: body.into(), warnings }
    }

    fn enable(self, w: &Window<'_>) {
        // With Auto-orient off the manual turn IS the displayed turn. After enabling it,
        // base + remaining must equal that same turn, even across the 0/3 boundary.
        let changes: HashMap<_, _> = self.readings.iter().filter_map(|(key, r)| {
            let remaining = r.before.wrapping_sub(r.display?) & 3;
            (remaining != r.before).then(|| (key.clone(), remaining))
        }).collect();
        if let Scope::Library(plan) = &self.scope {
            let Some(saving) = library_persistence::sessions() else { return };
            if !plan.adjust_review(&mut saving.borrow_mut(), &changes) { return; }
        }
        let mut names = HashMap::<_, HashSet<String>>::new();
        for key in changes.keys() {
            names.entry(key.folder).or_default().insert(key.name.to_string());
        }
        for (folder, names) in names { library_marks::forget_turns(folder, &names); }

        let (shots, index) = w.shots.lock().unwrap_or_else(|e| e.into_inner()).snapshot();
        let mut changed_ids = HashSet::new();
        let by_name: HashMap<_, _> = self.readings.iter()
            .map(|(key, reading)| ((key.folder, key.name.as_ref()), (key, reading)))
            .collect();
        for (i, shot) in shots.iter().enumerate() {
            let Some(folder) = index.folder_at(i) else { continue };
            let Some(&(key, r)) = by_name.get(&(folder, shot.name.as_str())) else { continue };
            w.meta.orientation_written(i);
            w.rot.base.borrow_mut().remove(&i);
            w.rot.base_raw.borrow_mut().remove(&i);
            if let Some(base) = r.finished.or(r.raw.filter(|_| !shot.has_jpg)) { w.rot.note_base(i, base); }
            if let Some(base) = r.raw { w.rot.note_base_from(i, base, true); }
            let Some(&remaining) = changes.get(key) else { continue };
            match self.scope {
                Scope::Folder { .. } => w.rot.set_delta(key, i, remaining),
                Scope::Library(_) => w.rot.show_turn(i, remaining),
            }
            if let Some(id) = index.id_at(i) { changed_ids.insert(id); }
        }
        w.history.borrow_mut().forget_applied_turns(|_, id| changed_ids.contains(&id));
        {
            let mut roll = w.roll.borrow_mut();
            for (key, &remaining) in &changes {
                roll.changed_thumbnail(key.folder, &key.name, Some(remaining));
            }
        }
        // Exactly the Settings switch: preference, worker mirror and rotation-dependent
        // caches, without re-opening the list or touching the zoom, selection or marks.
        w.app.set_auto_orient(true);
        w.app.invoke_set_auto_orient(true);
        (w.touched)();
    }
}

pub(crate) fn folder(w: &Window<'_>) {
    if w.app.get_opening_photo() || w.app.get_modal_open() || w.busy.load(Ordering::SeqCst) { return; }
    w.state.counting.borrow_mut().take();
    w.state.wanted.set(None);
    w.state.asked.borrow_mut().take();
    let (shots, index) = w.shots.lock().unwrap_or_else(|e| e.into_inner()).snapshot();
    // The grid is a dock beside the stage. It does not change which source the stage uses.
    let raw_mode = w.rot.raw_mode.get();
    let turns = w.rot.delta_idx.borrow().clone();
    let folder = w.rot.row().folder;
    let cloud = w.cloud.clone();
    w.state.review.start(move || {
        let mut plan = Plan::new(Scope::Folder { index: index.clone(), raw_mode });
        for (place, delta) in turns {
            let shot = shots.get(place)?;
            if index.folder_at(place)? != folder { return None; }
            plan.inspect(ReviewKey::new(folder, &shot.name), shot, delta, [true, true], cloud.as_ref());
        }
        Some(Checked::Ask(plan))
    });
}

pub(super) fn library(w: &Window<'_>, counted: RotationPlan) {
    w.state.asked.borrow_mut().take();
    let cloud = w.cloud.clone();
    w.state.review.start(move || {
        let mut plan = Plan::new(Scope::Library(counted));
        let Scope::Library(counted) = &plan.scope else { unreachable!() };
        let photos: Vec<_> = counted.review_photos().map(|(key, shot, delta, listed)|
            (key.clone(), shot, delta, listed)).collect();
        for (key, shot, delta, listed) in photos {
            plan.inspect(key, &shot, delta, listed, cloud.as_ref());
        }
        Some(Checked::Ask(plan))
    });
}

pub(crate) fn answer(w: &Window<'_>, yes: bool) {
    let Some(plan) = w.state.review.offered.borrow_mut().take() else { return };
    if !yes || !plan.current(w) { return; }
    let cloud = w.cloud.clone();
    w.state.review.start(move || {
        if plan.files_current(cloud.as_ref()) {
            Some(Checked::Enable(plan))
        } else {
            log_event("rotation review: files changed since the question, leaving Auto-orient off");
            None
        }
    });
}

pub(super) fn step(w: &Window<'_>) {
    let state = &w.state.review;
    if w.app.get_confirm_kind() != confirm_dialog::ConfirmKind::ReviewRotations as i32 {
        state.offered.borrow_mut().take();
    }
    let result = state.checking.borrow().as_ref().map(mpsc::Receiver::try_recv);
    let Some(result) = result else { return };
    if matches!(result, Err(mpsc::TryRecvError::Empty)) { return; }
    state.checking.borrow_mut().take();
    match result {
        Ok(Checked::Ask(plan)) if plan.current(w) && !w.app.get_modal_open() => {
            w.confirm.tell_rotation_review(plan.words());
            *state.offered.borrow_mut() = Some(plan);
            confirm_dialog::ask(w.app, w.confirm, confirm_dialog::ConfirmKind::ReviewRotations);
        }
        Ok(Checked::Enable(plan)) if plan.current(w) => plan.enable(w),
        _ => {}
    }
}
