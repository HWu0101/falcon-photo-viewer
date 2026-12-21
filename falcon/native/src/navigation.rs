//! Photo navigation and the current photo's view bookkeeping.
//! Readable by others: Folder opening uses the existing view and serial.
//! Filmstrip uses the same jump and input clock. Compare shares the motion
//! clock and serial, and transfers uses the existing show_or_say command.
//! Frame control uses the navigation counter and the debug scrub and tap commands.
//! Compare reads `effective_scrub_fps`, `scrub_wait_ready` and `frame_carries_source`,
//! the stage's display step reads `zoom_sharp_active`, the fast prefetch (`fast_prefetch.rs`)
//! reads `DETAIL_FPS_MAX_GAP_S`, and folder opening calls `end_gestures_on_folder_change`.
use crate::comparison::{NavKind, NavigationKindWriter, ShowShot, show_shot};

use crate::*;
use std::cell::OnceCell;

pub(crate) type NavigationStamp = (u64, Instant);

type PrimeJump = dyn Fn(usize);
type PrimeClick = dyn Fn(usize, usize);
type ShowOrSay = dyn Fn(usize, &str);

pub(crate) struct State {
    pub(crate) last_seen: Rc<RefCell<usize>>,
    pub(crate) held_dir: Rc<RefCell<i32>>,
    pub(crate) scrubbing: Rc<RefCell<bool>>,
    pub(crate) last_key: Rc<RefCell<Instant>>,
    pub(crate) last_advance: Rc<RefCell<Instant>>,
    pub(crate) last_motion: Rc<RefCell<Instant>>,
    pub(crate) last_input: Rc<Cell<Instant>>,
    pub(crate) wheel_accum: Rc<Cell<i32>>,
    pub(crate) wheel_at: Rc<RefCell<Instant>>,
    pub(crate) wheel_advance: Rc<RefCell<Instant>>,
    pub(crate) nav_dir: Rc<Cell<i32>>,
    pub(crate) preview_priority: Rc<PreviewPriority>,
    pub(crate) pan_at_press: Rc<RefCell<(f32, f32)>>,
    pub(crate) pan_carry: Rc<Cell<Option<PanCarry>>>,
    pub(crate) nav_count: Rc<Cell<u64>>,
    view: OnceCell<Rc<view::ViewReset>>,
    prime_jump: OnceCell<Rc<PrimeJump>>,
    prime_click: OnceCell<Rc<PrimeClick>>,
    show_or_say: OnceCell<Rc<ShowOrSay>>,
    local: Local,
}

#[derive(Default)]
struct Local {
    wheel_toast_at: Cell<Option<Instant>>,
}

/// A backward step or a click within the cache bar's behind half gives previews behind priority
/// until that side is ready.
#[derive(Default)]
pub(crate) struct PreviewPriority(Cell<bool>);

impl PreviewPriority {
    pub(crate) fn note_step(&self, direction: i64, source: &str, behind_target: usize) {
        if direction < 0 {
            self.prioritize_behind(source, behind_target);
        } else {
            self.resume_bar_pace("step forward");
        }
    }

    pub(crate) fn note_photo_click(&self, from: usize, to: usize, behind_target: usize) {
        // Count the same Review list or folder positions as the cache bar.
        if review_pin::current().steps(from, to)
            .is_some_and(|steps| steps < 0 && steps.unsigned_abs() <= behind_target as u64)
        {
            self.prioritize_behind("click", behind_target);
        } else {
            self.resume_bar_pace("jump");
        }
    }

    fn prioritize_behind(&self, source: &str, behind_target: usize) {
        if !self.0.replace(true) && support::diagnostic_logging_enabled() {
            log_event(&format!("Photo preparation: behind first started ({source}, behind target {behind_target})"));
        }
    }

    pub(crate) fn resume_bar_pace(&self, reason: &str) {
        if self.0.replace(false) && support::diagnostic_logging_enabled() {
            log_event(&format!("Photo preparation: behind first ended ({reason})"));
        }
    }

    pub(crate) fn behind_first(&self) -> bool {
        self.0.get()
    }
}

impl Shared {
    pub(crate) fn prime_photo_click(&self, app: &MainWindow, to: usize) {
        if app.get_library_view() {
            (self.navigation.prime_jump())(to);
        } else {
            (self.navigation.prime_click.get().unwrap())(to, self.photo_bar_behind_target());
        }
    }
}

pub(crate) struct FeedbackInputs<'a> {
    pub(crate) current: &'a Rc<RefCell<usize>>,
    pub(crate) comparison: &'a comparison::State,
    pub(crate) filmstrip: &'a filmstrip::State,
    pub(crate) shots: &'a Arc<Mutex<identity::LiveList>>,
    pub(crate) toast_counts_unread: &'a Rc<Cell<bool>>,
    pub(crate) toast_left: &'a Rc<Cell<i32>>,
    pub(crate) notif_pending: &'a Rc<RefCell<Vec<NotifEntry>>>,
    pub(crate) folder_memory: &'a folder_opening::FolderMemory,
}

impl State {
    /// The next step can stage its already-decoded pixels while its display clock is running.
    /// This target is private to upload. Only an actual miss authorises an explicit file read.
    pub(crate) fn detail_upload_target(&self, app: &MainWindow, now: Instant, c: usize, len: usize,
        live_browse: bool, awaited: i64) -> i64 {
        if !live_browse || len == 0 || !zoom_sharp_active(app) {
            return awaited;
        }
        let live = |at: Instant| now.saturating_duration_since(at) <= Duration::from_millis(HOLD_TIMEOUT_MS);
        let dir = if *self.scrubbing.borrow() && *self.held_dir.borrow() != 0 && live(*self.last_key.borrow()) {
            *self.held_dir.borrow()
        } else if self.wheel_accum.get() != 0 && live(*self.wheel_at.borrow()) {
            self.wheel_accum.get().signum()
        } else {
            return awaited;
        };
        let order = crate::review_pin::order(app);
        let next = crate::review_pin::next_photo(len, c, i64::from(dir), order.list()).to;
        if next == c { awaited } else { next as i64 }
    }

    pub(crate) fn overview_navigation_stamp(&self) -> NavigationStamp {
        (self.nav_count.get(), *self.wheel_at.borrow())
    }

    pub(crate) fn new(
        last_key_at: Instant, last_advance_at: Instant, boot_seed: Instant,
        wheel_at_seed: Instant, wheel_advance_at: Instant,
    ) -> Self {
        let last_seen = Rc::new(RefCell::new(usize::MAX));
        let held_dir = Rc::new(RefCell::new(0i32));
        let scrubbing = Rc::new(RefCell::new(false));
        let last_key = Rc::new(RefCell::new(last_key_at));
        let last_advance = Rc::new(RefCell::new(last_advance_at));
        let last_motion = Rc::new(RefCell::new(boot_seed));
        let last_input = Rc::new(Cell::new(boot_seed));
        let wheel_accum = Rc::new(Cell::new(0i32));
        let wheel_at = Rc::new(RefCell::new(wheel_at_seed));
        let wheel_advance = Rc::new(RefCell::new(wheel_advance_at));
        let nav_dir = Rc::new(Cell::new(1i32));
        let pan_at_press = Rc::new(RefCell::new((0f32, 0f32)));
        let pan_carry: Rc<Cell<Option<PanCarry>>> = Rc::new(Cell::new(None));
        let nav_count = Rc::new(Cell::new(0u64));
        Self {
            last_seen, held_dir, scrubbing, last_key, last_advance, last_motion, last_input,
            wheel_accum, wheel_at, wheel_advance, nav_dir, pan_at_press, pan_carry, nav_count,
            preview_priority: Rc::default(),
            view: OnceCell::new(), prime_jump: OnceCell::new(), prime_click: OnceCell::new(),
            show_or_say: OnceCell::new(),
            local: Local::default(),
        }
    }

    pub(crate) fn attach_view(&self, view: Rc<view::ViewReset>) {
        assert!(self.view.set(view).is_ok());
    }

    pub(crate) fn view(&self) -> &Rc<view::ViewReset> {
        self.view.get().unwrap()
    }

    pub(crate) fn prime_jump(&self) -> &Rc<PrimeJump> {
        self.prime_jump.get().unwrap()
    }

    pub(crate) fn show_or_say(&self) -> &Rc<ShowOrSay> {
        self.show_or_say.get().unwrap()
    }

    pub(crate) fn attach_prime_jump(
        &self, app: &MainWindow, current: &Rc<RefCell<usize>>, cur_atomic: &Arc<AtomicUsize>,
        fast: &Rc<FastTier>, shots: &Arc<Mutex<identity::LiveList>>, comparison: &comparison::State,
    ) {
        let nav_dir = &self.nav_dir;
        let nav_count = &self.nav_count;
        // G3 jump priming — shared by every DISCONTINUOUS `current` jump (filmstrip click, Selection
        // jump, next-unrated, cull undo/redo). Prime the destination immediately. The cache bar
        // sets the queue's pace unless a photo click qualifies for behind-first preparation.
        //  1. `nav_dir` = the jump's direction, which the detail window and RAM trim use;
        //  2. `cur_atomic` stored NOW — the pool's DROP_DIST staleness check reads it, so without this
        //     a >110-cell jump's own decode was dropped as "stale" until the next tick re-stored it;
        //  3. the target's fast proxy FRONT-PUSHED into the pump — starts this instant (not next tick)
        //     and bypasses a backpressure-cleared queue after a mid-scrub jump.
        let prime_jump: Rc<dyn Fn(usize, Option<usize>)> = {
            let nav_dir = nav_dir.clone();
            let preview_priority = self.preview_priority.clone();
            let cur = current.clone();
            let cur_atomic = cur_atomic.clone();
            let fast = fast.clone(); // v0.8.26 (§64): fast cache + pump via FastTier
            let shots_pj = shots.clone(); // v0.8.114: the jump target's cost lane, for the queue mark
            let nk_pj = comparison.navigation_kind_command();
            let nav_pj = nav_count.clone();
            let aw_pj = app.as_weak();
            let (cmp_pj, a_pj, b_pj) = (comparison.compare.clone(), comparison.cmp_a_idx.clone(), comparison.cmp_b_idx.clone());
            Rc::new(move |idx: usize, click_target| {
                let app_pj = aw_pj.upgrade();
                if let Some(a) = &app_pj { a.set_opening_wait_dir(0); }
                let prev = *cur.borrow();
                let direction = if idx >= prev { 1 } else { -1 };
                // v0.8.126 (R5): this body IS the discontinuous-jump path — its own doc lists the
                // invokers — so every write through it names a destination.
                nk_pj(NavKind::Absolute);
                if let Some(behind_target) = click_target {
                    let from = if cmp_pj.get() {
                        app_pj.as_ref()
                            .and_then(|app| comparison::absolute_jump_half(app, a_pj.get(), b_pj.get(), idx))
                            .map_or(idx, |half| if half == 1 { b_pj.get() } else { a_pj.get() })
                    } else {
                        prev
                    };
                    preview_priority.note_photo_click(from, idx, behind_target);
                } else {
                    preview_priority.resume_bar_pace("jump");
                }
                support::note_navigation(&nav_pj);
                {
                    // In a far Compare the half that moves, the focus and `current` change together, here
                    // (`comparison::commit_jump`); otherwise the tick's retarget moves the half, as always.
                    let mut c = cur.borrow_mut();
                    if !app_pj.as_ref().is_some_and(|a| comparison::commit_jump(a, &cmp_pj, &a_pj, &b_pj, idx, &mut c)) {
                        *c = idx;
                    }
                }
                if idx != prev {
                    nav_dir.set(direction);
                }
                cur_atomic.store(idx, Ordering::Relaxed);
                if !fast.cache.borrow().contains_key(&idx) {
                    // v0.8.114 (THE RED): this front-push is the tick's ONLY co-writer of the queue, and
                    // it must mark the same way the tick does — on the LANE alone. Without the mark the
                    // jump target's decode never enters `costly_inflight`, so it is invisible to the cap
                    // for its whole multi-second life and the next tick grants a full capful on top of
                    // it. The push itself stays unrationed: it IS the frame the user just asked for.
                    // Read from the LANE PRIOR (`costly_by_prior`), never the live class — no
                    // measurement may lift the cap.
                    let capped = support::fast_cost_view().costly_by_prior(
                        shots_pj
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .get(idx)
                            .map_or(SrcKind::Jpeg, |s| s.kind),
                    );
                    // v0.8.123 (I5b): the push is `support::pump_push_front` now — the FRONT-only
                    // guard here let a target already sitting mid-queue enqueue TWICE, and the second
                    // decode ran with no cost mark (see that fn for the accounting hole and the
                    // falsifiers). One body, beside `pump_pop`, for the same reason that one exists.
                    let (m, cv) = &*fast.pump;
                    let mut p = m.lock().unwrap_or_else(|e| e.into_inner());
                    // The cloud-only round: the jump target is the photo now on screen, so it may download.
                    if !fast.awaiting_upload(idx, p.list.0) && support::pump_push_front(&mut p, idx, capped, false) {
                        fast.camera.schedule(idx, false);
                        cv.notify_one();
                    }
                }
            })
        };
        let jump = prime_jump.clone();
        assert!(self.prime_jump.set(Rc::new(move |idx| jump(idx, None))).is_ok());
        assert!(self.prime_click.set(Rc::new(move |idx, target| prime_jump(idx, Some(target)))).is_ok());
    }

    pub(crate) fn attach_show_or_say(&self, app: &MainWindow, inputs: FeedbackInputs<'_>) {
        let FeedbackInputs { current, comparison, filmstrip, shots, toast_counts_unread,
            toast_left, notif_pending, folder_memory } = inputs;
        let scanned_dir = &folder_memory.scanned_dir;
        let compare = &comparison.compare;
        let cmp_a_idx = &comparison.cmp_a_idx;
        let cmp_b_idx = &comparison.cmp_b_idx;
        let prime_jump = self.prime_jump();
        let nav_count = &self.nav_count;
        // v0.8.126 (R8 [VD] / audit N17): SHOW THE RESULT — or say honestly why it is not shown.
        //
        // The body every non-navigation "jump so the change is visible" action runs: cull undo/redo and
        // rotation undo/redo. It is deliberately NOT `nav_allowed` + `refuse_nav`: those actions did
        // not ask to navigate, and answering "Both halves are pinned — unpin one to move it" to a
        // Ctrl+Z is a red herring about a mutation that DID happen. See `comparison::show_shot` for the four
        // arms and the reasoning the two skeptics converged on.
        #[expect(clippy::type_complexity, reason = "the type is written out where it is used; a named alias would only move it")]
        let show_or_say: Rc<dyn Fn(usize, &str)> = {
            let pj = prime_jump.clone();
            let preview_priority = self.preview_priority.clone();
            let cur = current.clone();
            let compare = compare.clone();
            let a_idx = cmp_a_idx.clone();
            let b_idx = cmp_b_idx.clone();
            let ff = filmstrip.follow_command();
            let shots_so = shots.clone();
            let tcu = toast_counts_unread.clone();
            let tleft = toast_left.clone();
            // v0.8.184 (W1): the Held branch's sentence needs a CHANNEL choice, not just a raiser.
            let np_sos = notif_pending.clone();
            let sd_sos = scanned_dir.clone();
            let nav_sos = nav_count.clone();
            let awz = app.as_weak();
            Rc::new(move |idx: usize, what: &str| {
                let Some(a) = awz.upgrade() else { return };
                let act = show_shot(
                    compare.get(),
                    a.get_pin_a(),
                    a.get_pin_b(),
                    a.get_cmp_focus(),
                    idx,
                    a_idx.get(),
                    b_idx.get(),
                );
                match act {
                    ShowShot::Shown => {} // it is the half being judged — already on screen
                    ShowShot::Focus(h) => {
                        // the OTHER half is already showing it: move the accent border, break no pin.
                        preview_priority.resume_bar_pace("jump");
                        a.set_cmp_focus(h);
                        support::note_navigation(&nav_sos);
                        *cur.borrow_mut() = idx;
                        ff();
                    }
                    ShowShot::Jump => {
                        pj(idx); // primed jump (G3) — the free half takes it at the top of the tick
                        ff();
                    }
                    ShowShot::Held => {
                        // Both halves are deliberately held and neither shows this shot. The edit is
                        // done and correct; the pair the photographer built is worth more than the
                        // peek. Name the shot, so the sentence is about what actually happened — and
                        // do NOT prime the jump, which would burn a costly decode on a frame that is
                        // not going to be shown (audit N11).
                        let name = shots_so
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .get(idx)
                            .map(|sh| sh.name.clone())
                            .unwrap_or_default();
                        log_event(&format!("{what} on {name} — not shown (both compare halves pinned)"));
                        // v0.8.184 (W1): this sentence is the ONLY feedback the Held case produces —
                        // by construction, since the whole point of the branch is that nothing moves on
                        // screen. Behind an open events panel it was invisible.
                        say_edit_result(
                            &a,
                            &tcu,
                            &tleft,
                            &np_sos,
                            &sd_sos.borrow(),
                            &support::not_shown_while_pinned(what, &name), // language packs (round 2): whole messages
                            10_000,
                            // v0.8.186 (U3), DECLARED LIMITATION: no stamp. `show_or_say` is the shared
                            // VISIBILITY nudge — a dozen callers, most of them plain edits with no act
                            // to name — and its sentence is about what the stage is showing, not about
                            // what can be reversed. Threading a stamp through every caller to rim a
                            // compare-Held nudge would buy one rim for a signature change across the
                            // app. The undo side of that act is still covered: with no row carrying its
                            // stamp, the PINNED last-action row describes it (U4).
                            None,
                        );
                    }
                }
            })
        };
        assert!(self.show_or_say.set(show_or_say).is_ok());
    }
}

pub(crate) struct InputStamp<'a>(&'a Shared);

impl InputStamp<'_> {
    pub(crate) fn set(&self, now: Instant) {
        self.0.navigation.last_input.set(now);
        crate::thumb_width::gesture(now);
    }
}

impl Shared {
    pub(crate) fn note_navigation(&self) {
        support::note_navigation(&self.navigation.nav_count);
    }

    pub(crate) fn start_debug_scrub(&self, dir: i32, now: Instant) {
        *self.navigation.held_dir.borrow_mut() = dir;
        *self.navigation.scrubbing.borrow_mut() = true;
        *self.navigation.last_key.borrow_mut() = now;
    }

    pub(crate) fn stop_debug_scrub(&self) {
        *self.navigation.held_dir.borrow_mut() = 0;
        *self.navigation.scrubbing.borrow_mut() = false;
    }

    pub(crate) fn land_debug_step(&self, to: usize, dir: i32, now: Instant) {
        let moved = self.photos.current.replace(to) != to;
        self.relative_step(i64::from(dir), moved, "key"); // Reproduce an arrow tap.
        self.navigation.nav_dir.set(dir);
        self.stop_debug_scrub();
        *self.navigation.last_key.borrow_mut() = now;
    }

    pub(crate) fn navigation_input_stamp(&self) -> InputStamp<'_> {
        InputStamp(self)
    }
}

pub(crate) fn wire(app: &MainWindow, shared: &Shared) {
    let preview_priority = shared.navigation.preview_priority.clone();
    app.on_photo_preview_pace_reset(move || preview_priority.resume_bar_pace("view switch"));

    // ── navigation (tap = 1 step; hold = scrub once the OS auto-repeat confirms) ──
    let navigate_shared = shared.clone();
    let aw_nav = app.as_weak();
    app.on_navigate(move |dir| {
        let hd = &navigate_shared.navigation.held_dir;
        let lk = &navigate_shared.navigation.last_key;
        let sc = &navigate_shared.navigation.scrubbing;
        let cur = &navigate_shared.photos.current;
        let len_n = &navigate_shared.photos.len;
        let nd = &navigate_shared.navigation.nav_dir;
        let ff_nav = || navigate_shared.follow_filmstrip();
        let la_nav = &navigate_shared.navigation.last_advance;
        let nav_ok_n = || navigate_shared.compare_navigation_allowed();
        let refuse_n = || navigate_shared.refuse_compare_navigation();
        let nav_n = &navigate_shared.navigation.nav_count;
        // v0.8.126 (R4): ONE event, decided here. Refusing at the source also DISARMS the gesture
        // by construction — `held_dir` and `scrubbing` are never set, so the scrub engine has
        // nothing to re-advance against the tick's revert.
        if !nav_ok_n() {
            refuse_n();
            return;
        }
        // A5: the one answer to "what is next" (the folder's next photo, or the pinned list's).
        let Some(a) = aw_nav.upgrade() else { return };
        let order = review_pin::order(&a);
        // In a far Compare the half that moves is decided first and steps from its own place (`far_half`).
        let far = navigate_shared.comparison.far_half(&a);
        let from = far.map_or(*cur.borrow(), |(_, at)| at);
        let next = review_pin::next_photo(len_n.load(Ordering::Relaxed), from, dir as i64, order.list());
        let was_waiting = a.get_opening_wait_dir() != 0;
        if photo_open::hold_boundary(&a, next.requested, len_n.load(Ordering::Relaxed)) {
            // Keep real key ownership until release/timeout, even while motion is paused.
            *hd.borrow_mut() = dir; *sc.borrow_mut() = false;
            *lk.borrow_mut() = Instant::now();
            return;
        }
        if was_waiting { *hd.borrow_mut() = 0; } // reverse key is one immediate step
        ff_nav(); // photo navigation → the filmstrip follows/centres the current shot
        // v0.8.126 (R5): the arrows are a RELATIVE gesture. The tag is what lets the compare
        // retarget helper step the free half from ITS OWN index instead of teleporting it beside
        // the pinned one — the wheel's semantic, which is the one C4 meant to unify with. In a far
        // Compare the step is made whole below (`write_step`), so the tick's retarget reads Idle.
        let mut held = hd.borrow_mut();
        if *held == 0 {
            let mut c = cur.borrow_mut();
            review_pin::note_step(&a, next, from, order.list().is_some());
            let moved = navigate_shared.comparison.write_step(&a, far, from, next.to, &mut c);
            navigate_shared.relative_step(i64::from(dir), moved, "key");
            support::note_navigation(nav_n); // a held key's later steps are the tick's, counted there
            *held = dir;
            *sc.borrow_mut() = false;
            nd.set(if dir >= 0 { 1 } else { -1 });
        } else {
            navigate_shared.relative_step(i64::from(dir), false, "key");
            // N10: stamp the advance clock when the scrub ARMS (first OS auto-repeat). A stale
            // `last_advance` from the previous scrub otherwise banks up to 4 intervals of credit
            // and the entry burst-jumps ~4 frames before settling to the set rate. Steady-rate
            // behaviour (already armed) is untouched.
            if !*sc.borrow() {
                *la_nav.borrow_mut() = Instant::now();
            }
            *sc.borrow_mut() = true;
        }
        *lk.borrow_mut() = Instant::now();
    });
    let nav_released_shared = shared.clone();
    app.on_nav_released(move || {
        let hd = &nav_released_shared.navigation.held_dir;
        let sc = &nav_released_shared.navigation.scrubbing;
        *hd.borrow_mut() = 0;
        *sc.borrow_mut() = false;
    });
    let navigate_step_shared = shared.clone();
    // Wheel scrub: a TRIVIAL handler — accumulate a CAPPED pending step count + stamp the time.
    // No `current` mutation here (that fed the heavy tick chain — detail prefetch, present — per
    // event; a burst of buffered notches then drove `current` forward long after the wheel
    // physically stopped: the phantom scroll). The tick (step_wheel_advance) applies the pending
    // steps drift-free at the scrub rate and drops them once the wheel goes stale, so winit can
    // drain a whole event burst here in microseconds and the residual is bounded to a few frames.
    let aw_step = app.as_weak();
    app.on_navigate_step(move |dir| {
        let nd = &navigate_step_shared.navigation.nav_dir;
        let ff_step = || navigate_step_shared.follow_filmstrip();
        let wacc = &navigate_step_shared.navigation.wheel_accum;
        let wat = &navigate_step_shared.navigation.wheel_at;
        let held_step = &navigate_step_shared.navigation.held_dir;
        // v0.8.127 (the tilt-wheel round): 0 means "this event navigated nothing" — the sentinel
        // `wheel-nav-dir` returns for a scroll with neither axis set. The fold below has no neutral
        // arm, so an unmapped 0 banked a step FORWARD, which is the shape of the original defect one
        // layer down. Every receiver of a mapped direction carries this belt.
        if dir == 0 {
            return;
        }
        let d = if dir >= 0 { 1 } else { -1 };
        if let Some(a) = aw_step.upgrade().filter(|_| !(*held_step.borrow() != 0 && support::HELD_KEY_OWNS_NAV)) {
            if a.get_opening_wait_dir().signum() == d { return; }
            if a.get_opening_wait_dir().signum() == -d { a.set_opening_wait_dir(0); wacc.set(0); }
        }
        nd.set(d);
        ff_step(); // photo-wheel navigation → filmstrip follows the current shot
        wacc.set((wacc.get() + d).clamp(-WHEEL_ACCUM_MAX, WHEEL_ACCUM_MAX));
        *wat.borrow_mut() = Instant::now();
    });

    {
        let weak = app.as_weak();
        let grid_boundary_step_shared = shared.clone();
        app.on_grid_boundary_step(move |direction| {
            let current = &grid_boundary_step_shared.photos.current;
            let len = &grid_boundary_step_shared.photos.len;
            let jump = grid_boundary_step_shared.navigation.prime_jump();
            let follow = || grid_boundary_step_shared.follow_filmstrip();
            let nav_ok = || grid_boundary_step_shared.compare_navigation_allowed();
            let refuse = || grid_boundary_step_shared.refuse_compare_navigation();
            let wheel = &grid_boundary_step_shared.navigation.wheel_accum;
            let held = &grid_boundary_step_shared.navigation.held_dir;
            let scrub = &grid_boundary_step_shared.navigation.scrubbing;
            let Some(a) = weak.upgrade() else { return };
            if a.get_browse_keys_blocked() { return; } // queue entry 6: only the grid's arrow keys call this
            if !nav_ok() { refuse(); return; }
            let position = *current.borrow();
            if let Some(next) = photo_open::grid_row_navigation(&a, position, len.load(Ordering::Relaxed), direction) {
                jump(next);
            } else if a.get_opening_wait_dir() != 0 {
                // A queued row replaces earlier motion; stale wheel/hold work must not move its anchor.
                wheel.set(0); *held.borrow_mut() = 0; *scrub.borrow_mut() = false;
            }
            follow();
        });
    }
    {
        let sel_jump_shared = shared.clone();
        let awz_sj = app.as_weak();
        // R6: the Resume offer's button. The order can change on its own after the offer was made
        // (`support::TakenPass`), so the photo's name goes with the offer and its position is worked out
        // here. If the photo has gone, nothing happens.
        let resume_jump_shared = shared.clone();
        let awz_rj = app.as_weak();
        app.on_resume_jump(move |name| {
            let shots_rj = &resume_jump_shared.photos.shots;
            let folders_here = &resume_jump_shared.photos.folders; // the open folder's row says which folder these photos are in
            let Some(a) = awz_rj.upgrade() else { return };
            // Queue entry 6: `sel_jump` below now steps with Settings or the browse-speed panel open,
            // for the browsing keys. This button keeps waiting for them, as the clicks do.
            if a.get_inspection_blocked() { return; }
            let folder = folders_here.row().folder;
            let (live, ids) = shots_rj.lock().unwrap_or_else(|e| e.into_inner()).snapshot();
            if let Some(idx) = support::resume_index_in(&live, &identity::ListFolders::One(folder), &identity::ReviewKey::new(folder, name.as_str())) {
                if support::resume_target_exists(&live[idx]) {
                    a.invoke_sel_jump(idx as i32);
                }
                return;
            }
            // FINDINGS-165 1 (5 December 2026): a list the Library opened holds a stretch of its order (a Timeline's
            // 4000 photos of a year's tens of thousands), so the photo can lie outside it. It is found in the Library's
            // whole order by its folder and name and the list is brought to it (`library_open::resume_far`); its
            // landing makes it current and brings the shown Library to it. The shared jump entry's own gates first.
            // The press goes with the request (the photo current now, the navigation stamp now): any later move of the
            // current photo by the person supersedes it (`OpenSession::check_resume`).
            if !library_open::library_installed() || a.get_browse_blocked() { return; }
            if !resume_jump_shared.compare_navigation_allowed() {
                resume_jump_shared.refuse_compare_navigation();
                return;
            }
            let press = (ids.id_at(*resume_jump_shared.photos.current.borrow()), resume_jump_shared.navigation.overview_navigation_stamp());
            if let Some(idx) = library_open::resume_far(folder, name.as_str(), &ids, press)
                .filter(|&idx| live.get(idx).is_some_and(support::resume_target_exists))
            {
                a.invoke_sel_jump(idx as i32);
            }
        });
        // A5: Home and End while the Review panel's pin is on (`pin-end`), and the keys that name a place
        // (`key-place`): in a far Compare each stops at the end of its half's own stretch. The jump itself is
        // `sel_jump`'s, as before.
        review_pin::wire_key_places(app, &sel_jump_shared.comparison, sel_jump_shared.photos.len.clone());
        let jump_to = Rc::new(move |idx, photo_click| {
            let pj_sj = sel_jump_shared.navigation.prime_jump();
            let len_sj = &sel_jump_shared.photos.len;
            let ff_sj = || sel_jump_shared.follow_filmstrip();
            let nav_ok_sj = || sel_jump_shared.compare_navigation_allowed();
            let refuse_sj = || sel_jump_shared.refuse_compare_navigation();
            // v0.8.34 (C2 belt-and-suspenders): a stale menu index can't jump the viewer while a modal is open.
            // Queue entry 6: Settings and the browse-speed panel aren't among them (`browse-blocked`), so
            // Home, End and the grid's arrows step with either open. Every click that reaches here waits
            // for those two at its own gate (`neighbour-browse-allowed`, the Resume button).
            if let Some(a) = awz_sj.upgrade() {
                if a.get_browse_blocked() {
                    return;
                }
            }
            let len = len_sj.load(Ordering::Relaxed) as i32;
            if let Some(a) = awz_sj.upgrade() {
                if photo_open::pending_direction(idx as i64, len as usize, photo_open::pending_edges(&a)) != 0 {
                    if !nav_ok_sj() { refuse_sj(); return; }
                    pj_sj(if idx < 0 { 0 } else { len as usize - 1 });
                    photo_open::hold_boundary(&a, idx as i64, len as usize);
                    ff_sj();
                    return;
                }
            }
            if idx >= 0 && idx < len {
                // v0.8.126 (judge-first l / audit N11): the shared jump entry for Home/End, the
                // grid rows, the Selection tiles and the Resume action — all NAVIGATION, so all
                // subject to the pin. Asked here so `prime_jump`'s three side effects never fire
                // for a move the tick is about to refuse.
                if !nav_ok_sj() {
                    refuse_sj();
                    return;
                }
                let app = awz_sj.upgrade();
                if let (true, Some(a)) = (photo_click, app.as_ref()) {
                    sel_jump_shared.prime_photo_click(a, idx as usize);
                } else {
                    pj_sj(idx as usize); // primed jump (G3)
                }
                ff_sj(); // recentre the filmstrip on the jumped-to shot
                // The Library shown (the Resume button there): its roll and its outline go to the photo too.
                if let Some(a) = app {
                    crate::roll_stand::jumped(&a);
                }
            }
        });
        let sel_jump = jump_to.clone();
        app.on_sel_jump(move |idx| sel_jump(idx, false));
        app.on_grid_photo_clicked(move |idx| jump_to(idx, true));
    }
    {
        let next_unrated_shared = shared.clone();
        let awz_nu = app.as_weak();
        let photo_gate = app.as_weak();
        app.on_next_unrated(move || {
            let cur_nu = &next_unrated_shared.photos.current;
            let sos_nu = next_unrated_shared.navigation.show_or_say(); // v0.8.126 (R8 [VD])
            let cmp_nu = &next_unrated_shared.comparison.compare;
            let a_nu = &next_unrated_shared.comparison.cmp_a_idx;
            let b_nu = &next_unrated_shared.comparison.cmp_b_idx;
            let tcu_nu = &next_unrated_shared.notices.toast_counts_unread;
            let tleft_nu = &next_unrated_shared.notices.toast_left;
            let len_nu = &next_unrated_shared.photos.len;
            let rev_nu = &next_unrated_shared.photos.review;
            if photo_gate.upgrade().is_some_and(|a| a.get_opening_photo()) { return; }
            let len = len_nu.load(Ordering::Relaxed);
            if len == 0 {
                return;
            }
            // "next un-rated KEEPER": skip both rated AND already-rejected frames so a
            // flag-then-star pass doesn't re-serve frames the user already triaged.
            // In a far Compare only the stretch of the half N moves is searched, from its place, before any unpin
            // or jump (`comparison::next_unrated_from`).
            let target = awz_nu.upgrade().and_then(|a| {
                let rv = rev_nu.ratings();
                let mv = rev_nu.marks();
                let c = *cur_nu.borrow();
                comparison::next_unrated_from(&a, cmp_nu.get(), a_nu.get(), b_nu.get(), c, len, |i| {
                    rv.get(i).copied().unwrap_or(0) == 0 && mv.get(i).copied().unwrap_or(0) & MARK_REJECT == 0
                })
            });
            if let Some(i) = target {
                // v0.8.126 (R8 [VD] / audit N17): next-unrated is the one of the three
                // non-navigation movers that IS a go-to-a-shot intent — the photographer asked to
                // be taken somewhere — so it is the one where freeing a half is defensible (both
                // skeptics land there). The cheaper arms come first: already focused, or already
                // the other half. Only when neither half shows it and both are held does it unpin
                // the NON-focused one, and unlike C3's Browse click there is no on-screen context
                // for that, so it announces itself rather than mutating the pair in silence.
                let held = awz_nu.upgrade().is_some_and(|a| {
                    show_shot(
                        cmp_nu.get(),
                        a.get_pin_a(),
                        a.get_pin_b(),
                        a.get_cmp_focus(),
                        i,
                        a_nu.get(),
                        b_nu.get(),
                    ) == ShowShot::Held
                });
                if held {
                    if let Some(a) = awz_nu.upgrade() {
                        let free_b = a.get_cmp_focus() == 0; // free the half he is NOT judging
                        if free_b {
                            a.set_pin_b(false);
                        } else {
                            a.set_pin_a(false);
                        }
                        log_event(&format!(
                            "next unrated: unpinned {} to show it",
                            if free_b { "B" } else { "A" }
                        ));
                        show_transient_toast(
                            &a,
                            tcu_nu,
                            tleft_nu,
                            if free_b {
                                i18n::tr("Unpinned B to show the next unrated photo")
                            } else {
                                i18n::tr("Unpinned A to show the next unrated photo")
                            },
                            10_000,
                        );
                    }
                }
                sos_nu(i, "Next unrated found"); // the four arms; `Held` cannot fire after the unpin
            }
        });
    }

}

pub(crate) struct BrowseInputs<'a> {
    pub(crate) now: Instant,
    pub(crate) len: usize,
    pub(crate) gen_now: u64,
    pub(crate) shots_now: &'a [Shot],
    pub(crate) detail_t: &'a DetailTier,
    pub(crate) detail_fps_t: crate::browse_limits::DetailRate<'a>,
    pub(crate) detail_pace_t: crate::browse_limits::DetailProbe<'a>,
    pub(crate) limits: support::EfficiencyLimits,
}

pub(crate) fn frame_bookkeeping(frame: &Frame<'_>, now: Instant, roi_t: &RoiZoom, shots_now: &[Shot]) -> usize {
    let app = frame.app;
    let nav = &frame.shared.navigation;
    let cur_t = &frame.shared.photos.current;
    let seen_t = &nav.last_seen;
    let lm_t = &nav.last_motion;
    let review_t = &*frame.shared.photos.review;
    let compare_t = &frame.shared.comparison.compare;
    let pan_carry_t = &nav.pan_carry;

    step_bookkeeping(
        app, now, cur_t, seen_t, lm_t, &roi_t.region, &roi_t.tiles, shots_now,
        review_t, review_t, compare_t, pan_carry_t,
    )
}

pub(crate) fn frame_scrub(frame: &Frame<'_>, inputs: BrowseInputs<'_>) -> Option<usize> {
    let BrowseInputs { now, len, gen_now, shots_now, detail_t, detail_fps_t, detail_pace_t, limits } = inputs;
    let app = frame.app;
    let nav = &frame.shared.navigation;
    let cur_t = &frame.shared.photos.current;
    let hd_t = &nav.held_dir;
    let scr_t = &nav.scrubbing;
    let lk_t = &nav.last_key;
    let la_t = &nav.last_advance;
    let lm_t = &nav.last_motion;
    let film_t = &frame.shared.thumbnails.film;
    let fast_t = &frame.shared.thumbnails.fast;

    step_scrub_advance(
        app, now, len, gen_now, hd_t, scr_t, lk_t, la_t, lm_t, cur_t,
        shots_now, &film_t.thumbs, &fast_t.cache, &film_t.failed, &fast_t.failed, &film_t.cloud_skipped,
        &detail_t.cache, &detail_t.failed, &detail_fps_t, &detail_pace_t, frame.shared, Some(&frame.shared.comparison),
        limits, // v0.8.195 (consumer 4); v0.8.196: the derived ceiling
    )
}

pub(crate) fn frame_wheel(frame: &Frame<'_>, inputs: BrowseInputs<'_>) -> Option<usize> {
    let BrowseInputs { now, len, gen_now, shots_now, detail_t, detail_fps_t, detail_pace_t, limits } = inputs;
    let app = frame.app;
    let nav = &frame.shared.navigation;
    let cur_t = &frame.shared.photos.current;
    let wacc_t = &nav.wheel_accum;
    let wat_t = &nav.wheel_at;
    let wadv_t = &nav.wheel_advance;
    let lm_t = &nav.last_motion;
    let hd_t = &nav.held_dir;
    let film_t = &frame.shared.thumbnails.film;
    let fast_t = &frame.shared.thumbnails.fast;
    let toast_counts_unread_t = &frame.shared.notices.toast_counts_unread;
    let toast_left_t = &frame.shared.notices.toast_left;
    let wheel_toast_at_t = &nav.local.wheel_toast_at;

    let wheel_block = step_wheel_advance(
        app, now, len, wacc_t, wat_t, wadv_t, lm_t, cur_t,
        shots_now, &detail_t.cache, &detail_t.failed, &detail_fps_t, &detail_pace_t,
        // v0.8.125 (C7): the same opt-in wait gate the held-key path runs — one setting, one
        // predicate, both gestures. v0.8.126 (R6b/R6d): three gestures, and the bar is thumb
        // OR a cached fast frame.
        gen_now, &film_t.thumbs, &fast_t.cache, &film_t.failed, &fast_t.failed, &film_t.cloud_skipped, frame.shared,
        // v0.9.8 (Mac issue 3) → v1.0 MERGE (F1-4): a held arrow key OWNS navigation. On a MacBook
        // trackpad, wheel-nav turns resting-finger/inertial scroll events (which a Windows mouse
        // never emits) into pending notches that fight the held-key scrub over `current` — the
        // tester's "hold fails to repeat-browse when wheel-nav is ON" report. The branch zeroed
        // `wheel_accum` HERE, behind the decision's back; the direction rides INTO the decision
        // now, so the drop is a ladder row and a sole dropped notch is logged like every other.
        *hd_t.borrow(),
        limits, // v0.8.195 (consumer 4); v0.8.196: the derived ceiling
        // v1.0.0-rc (item 30, §1.D / owner ruling 2.3b): …and the handles it needs to SAY that
        // a notch was dropped. The same card, kind, linger and 1.5 s rate as the cull key's
        // refusal — the toast the owner pointed at — with the gesture's own verb.
        WheelToast {
            counts_unread: toast_counts_unread_t,
            left: toast_left_t,
            at: wheel_toast_at_t,
        },
    );
    wheel_block
}

pub(crate) fn frame_zoom(
    frame: &Frame<'_>, c: usize, roi_t: &RoiZoom, dims_t: &RefCell<(u32, u32)>,
    shots_now: &[Shot], detail_cap_t: &Cell<u32>, raw_t: &AtomicBool,
) {
    let app = frame.app;
    let rot_t = &frame.shared.photos.rot;

    step_zoom_pct(
        app, c, &roi_t.src, dims_t, rot_t,
        // v1.0.0-rc TAIL 3 (verifier R2): `has_jpg`, not `jpg.is_some()` — this argument is
        // the "may the presented texture stand in for the source?" fact, and for a passenger
        // the presented texture is the RAW's ~1600 px EMBEDDED PREVIEW. Feeding `true` here
        // re-opened the v0.8.119 O33 defect for exactly the shot whose comment says it must
        // claim nothing: `source_dimensions` correctly answers `None`, the chip fell back to
        // the texture, and "Focus 1:1" lit over a preview that is nowhere near 1:1.
        shots_now.get(c).is_some_and(|s| s.has_jpg),
        // v0.8.125 (C2, the v0.8.122 M10 rider): is the DETAIL tier what is on screen, and did
        // its decode come in UNDER the cap? Only then is the presented frame the whole source,
        // and only then may it stand in for the header probe's dims.
        app.get_detail_live(),
        detail_cap_t.get(),
        // v0.8.187 (Y2): is the picture on the stage a RAW DEVELOP? Then the header memo below
        // the badge describes the JPG sibling, not the photograph being measured.
        raw_t.load(Ordering::Relaxed) && shots_now.get(c).is_some_and(|s| s.raw.is_some()),
        // Lane Z (glass trial): a RAW-only shot's developed size, read from its metadata.
        &roi_t.raw_src,
    );
}

/// 4) steady-rate scrub advance while a key is held. Advances `current` on a DRIFT-FREE clock
///    (accumulate `la += interval`) so the realised rate matches the set fps; caps catch-up to a
///    few steps/tick and resyncs after a stall so a hitch can't burst-jump the whole backlog.
///    G5 (opt-in `scrub-wait-cache`): before each step, if the NEXT shot has nothing to show at all,
///    HOLD. v0.8.125 (C7): "nothing to show" is the THUMBNAIL tier and the SAME predicate the wheel
///    path runs (`scrub_wait_ready`) — it used to be the fast tier here and nothing at all on the
///    wheel, which is the mismatch the owner reported. §43 (forced when zoomed + always-sharp): a
///    different HOLD on the DETAIL tier (`detail_ready`) so the sharp browse never outruns full-res
///    decode. Banked credit is dropped while holding so the refill never burst-jumps.
pub(crate) fn step_scrub_advance(
    app: &MainWindow,
    now: Instant,
    len: usize,
    gen_now: u64, // F4: fast_failed is (gen, idx)-keyed
    held_dir: &RefCell<i32>,
    scrubbing: &RefCell<bool>,
    last_key: &RefCell<Instant>,
    last_advance: &RefCell<Instant>,
    last_motion: &RefCell<Instant>,
    current: &RefCell<usize>,
    shots: &[Shot],
    // v0.8.125 (C7): the wait gate's tier is the THUMBNAIL now — the fast-tier cache / drain /
    // uploading handles this step used to carry are retired from it (see `scrub_wait_ready`).
    thumbs: &RefCell<ThumbCache>,
    fast_cache: &RefCell<FastCache>, // v0.8.126 (R6d): thumb OR a cached fast frame
    thumb_failed: &Mutex<HashSet<(u64, usize)>>,
    fast_failed: &Mutex<HashSet<(u64, usize)>>, // F4: (gen, idx)-keyed like thumb_failed
    thumb_cloud: &support::CloudNotes, // the cloud-only round: the wait's never-hang escape
    detail: &RefCell<DetailCache>,
    det_failed: &RefCell<HashSet<usize>>,
    detail_fps: &impl crate::browse_limits::MeasuredRate, // §43: measured sustained full-res landing rate (caps the always-sharp browse)
    // v0.8.124 (R4): the §43 pace probe — what makes a landing's window lane truth instead of the
    // pacer's own interval echoing back. See `support::DetailPace`.
    detail_pace: &impl crate::browse_limits::PaceEvents,
    // v0.8.126 (R5): a held arrow is a RELATIVE move. The tag is what lets the compare retarget
    // helper step the free half from its own position instead of teleporting it beside the pin.
    nav_kind: &impl crate::comparison::NavigationKindWriter,
    // A far Compare's halves (`comparison::State::far_half`): each step starts from the half the arrows move and is
    // made whole at once (`write_step`); a step that cannot move it publishes nothing. `None` in rows without Compare.
    halves: Option<&crate::comparison::State>,
    // v0.8.195 (EFFICIENCY MODE, consumer 4): the posture bit, evaluated ONCE per tick at the call
    // site and threaded here rather than re-derived — all three browse-rate sites must read one
    // answer or the held key and the wheel would pace differently in the same second.
    // v0.8.196 (WAVE 2): the answer is the whole `EfficiencyLimits`, whose ceiling is derived.
    efficiency: support::EfficiencyLimits,
    // v1.0.0-rc (FIX 2026-09-07, round X2 / F1): RETURNS the index §43's advance gate is BLOCKED on
    // this tick, or `None`. It is not stored here: `window_render.rs` composes this answer with the wheel's
    // through `support::detail_awaited_mirror` and writes the mirror ONCE, so the record has one
    // writer and is re-written on every tick — including every tick on which nothing is blocked,
    // which is what stops it latching (L43).
) -> Option<usize> {
    if *held_dir.borrow() != 0 {
        *last_motion.borrow_mut() = now;
        crate::thumb_width::gesture(now);
    }
    let mut blocked: Option<usize> = None;
    let mut held = held_dir.borrow_mut();
    if *held != 0 {
        if now.duration_since(*last_key.borrow()) > Duration::from_millis(HOLD_TIMEOUT_MS) {
            *held = 0;
            *scrubbing.borrow_mut() = false;
        } else if *scrubbing.borrow() {
            // v0.8.127 (F3): the effective cap is KEPT, not just its reciprocal — the pacing log
            // reports the number the browse is being held to, and the interval it produced.
            let eff_fps = effective_scrub_fps(app, detail_fps.get(), efficiency);
            let interval = Duration::from_millis((1000.0f32 / eff_fps).max(8.0) as u64);
            let dir = *held as i64;
            let wait_cache = app.get_scrub_wait_cache();
            // §43: forced detail-tier backpressure when browsing zoomed with always-sharp on.
            let zoom_sharp =
                zoom_sharp_active(app);
            if zoom_sharp {
                // v0.8.127 (F3): §43 is pacing this browse — say so. Rate-gated inside `note_pace`
                // (once per folder + on a >20% move of the cap), so this is a lifecycle line even
                // though the call sits on the 60 Hz path.
                detail_pace.borrow_mut().note_pace(eff_fps, interval.as_millis() as u64, false);
            }
            let mut la = last_advance.borrow_mut();
            let mut cc = current.borrow_mut();
            let mut steps = 0;
            // A5: a held arrow walks the pinned list while the Review panel's pin is in effect.
            let order = crate::review_pin::order(app);
            while now.duration_since(*la) >= interval && steps < 4 {
                // In a far Compare the half the arrows move is decided before each step, and the step starts from
                // its place; with one stretch, from `current`, as always.
                let far = halves.and_then(|h| h.far_half(app));
                let from = far.map_or(*cc, |(_, at)| at);
                let ask = crate::review_pin::next_photo(len, from, dir, order.list());
                if photo_open::hold_boundary(app, ask.requested, len) {
                    *scrubbing.borrow_mut() = false; *la = now;
                    break;
                }
                let next = ask.to;
                if far.is_some() && next == from {
                    // That half cannot move: nothing changes, the focus included. The step is still noted, as a
                    // tap's is: past the folder's last photo it raises the end-of-folder notice, and at a pinned
                    // list's end it says why nothing moved (Codex review 144).
                    crate::review_pin::note_step(app, ask, from, order.list().is_some());
                    break;
                }
                // HOLD the advance when the NEXT shot's tier isn't ready. zoom-sharp gates on the
                // DETAIL tier (never outrun full-res); the opt-in wait_cache gates on the FAST tier.
                // "Ready" always counts shots the pipeline will NEVER produce — an unsupported format
                // or a shot whose decode already failed — so the scrub can't HANG forever at the shot
                // before the first such image (it shows its placeholder, exactly as un-gated does).
                //
                // v0.8.126 (R6c / audit N18): the two gates AND, they do not SHADOW. This was an
                // if/else-if, so with always-sharp active C7's arm was never evaluated at all - and
                // `detail_ready` reads READY on a LATCHED detail failure, which says nothing about
                // the thumb tier. Zoomed + always-sharp + a failed full-res + a cold thumb therefore
                // stepped onto a shot with nothing at any tier, the exact case the setting forbids.
                // The sharp bar stays the stricter one wherever both are live; C7's floor is never
                // lost. (The wheel loop below carried the same shadowing, spelled out as an explicit
                // `&& !zoom_sharp`, and is fixed in the same shape.)
                let sharp_block = zoom_sharp && !detail_ready(next, from, shots, detail, det_failed);
                // THE shared wait predicate - the wheel loop and the compare-browse applier run the
                // identical call, so the setting cannot mean different things on different gestures.
                let wait_block = wait_cache
                    && !scrub_wait_ready(
                        next, from, gen_now, shots, thumbs, fast_cache, thumb_failed, fast_failed,
                        thumb_cloud,
                    );
                if sharp_block || wait_block {
                    // v0.8.124 (R4): the advance is WAITING on the decode. That single fact is what
                    // separates a lane measurement from a pacer echo, so it is recorded rather than
                    // inferred from how long the gap happened to be.
                    // v0.8.126 (R6c): on the SHARP term only - a thumb-tier hold says nothing
                    // about the full-res lane, and recording one would make the R4 instrument
                    // report a lane stall that never happened.
                    if sharp_block {
                        // v1.0.0-rc (round X2 / F1): …and THIS is the frame the browse is waiting
                        // for. Reported to the caller, which mirrors it for the detail tier's four
                        // holds — before this the one frame the advance was stopped on was the one
                        // frame every one of them called speculation.
                        blocked = Some(next);
                        let mut dp = detail_pace.borrow_mut();
                        dp.note_hold();
                        // v0.8.127 (F3): the FIRST §43 hold in a folder is the moment the cap starts
                        // costing the user a frame, so it is logged even when the number has not moved.
                        dp.note_pace(eff_fps, interval.as_millis() as u64, true);
                    }
                    // One sharp step is due. Check it next tick even when the clock is slow.
                    // The separate preview wait still restarts its interval.
                    *la = if sharp_block && !wait_block { now - interval } else { now };
                    break;
                }
                // v0.8.124 (R4): §43 folds this step's PRODUCTION interval (see
                // `support::detail_fps_fold`). A shot with no full-res of its own — unsupported,
                // failed, or the folder edge — re-arms the clock and yields no sample: it never
                // asked the lane for anything, so its window says nothing about the lane.
                let mut resumed = false;
                if zoom_sharp {
                    let measurable = next != from && detail.borrow().contains_key(&next);
                    let (held, sample) = detail_pace.borrow_mut().on_step(next, now);
                    resumed = held;
                    if let (true, Some(s)) = (measurable, sample) {
                        if let Some(ema) = support::detail_fps_fold(detail_fps.get(), s) {
                            detail_fps.set(ema);
                        }
                    }
                }
                crate::review_pin::note_step(app, ask, from, order.list().is_some());
                nav_kind.relative_step(dir, next != from, "key");
                match (far, halves) {
                    (Some(_), Some(h)) => {
                        h.write_step(app, far, from, next, &mut cc);
                    }
                    _ => *cc = next,
                }
                *la = if resumed { now } else { *la + interval };
                steps += 1;
            }
            // N10 (scrub-entry burst) is DEFERRED to the Phase-C scrub pass: a resync-BEFORE-the-loop
            // attempt froze all advance at ≤4 fps (interval ≥ 250 ms makes the 250 ms resync pre-empt every
            // tick — audit-caught). The right fix is to stamp `last_advance = now` when scrubbing ARMS in
            // on_navigate (entry starts fresh) rather than a fixed-threshold resync; it touches the hot path
            // and needs hardware feel-testing, so it rides with Phase-C.
            //
            // v0.8.127 (F1, the owner's zoomed-browse FREEZE) — A RESYNC MAY NEVER BE SHORTER THAN THE
            // INTERVAL IT PACES. The line this replaces called the post-loop form "the original,
            // correct-at-all-fps form"; it is not, and that sentence is what let the defect survive the
            // audit that wrote it. Post-loop only moves the collision one interval outward: at an
            // interval above 250 ms the loop cannot take its step (the credit is still short of one
            // interval), the resync then fires on the SAME tick and hands that credit straight back, and
            // the browse is frozen for as long as the cap stays there. A measured 48 MP HEIC lane parks
            // it exactly there — 0.937 fps is a 1067 ms interval — and the browse simply stopped moving.
            //
            // The resync exists to drop credit banked across an IDLE GAP, so its threshold is "longer
            // than one step": max(250 ms, interval). Byte-identical at every interval below 250 ms, i.e.
            // at every rate at or above 4 fps — which is every rate this resync was ever measured at.
            //
            // POST-loop is also why this site needs nothing more than the constant, while the two
            // PRE-loop siblings (`step_wheel_advance`, `step_compare_browse_advance`) need a second
            // term: the loop above has already spent the credit by the time we get here, so a gap of
            // one interval cannot still be sitting in front of a step that was due.
            let resync = Duration::from_millis(250).max(interval);
            if blocked.is_none() && now.duration_since(*la) >= resync {
                *la = now;
            }
        }
    }
    blocked
}

/// 4b) wheel-scrub advance (phantom-scroll fix). `on_navigate_step` only ACCUMULATES a capped
/// pending step count (`wheel_accum`) + stamps `wheel_at` — a trivial handler, so a burst of
/// buffered wheel events drains from winit in microseconds instead of each event advancing
/// `current` behind a heavy tick. Here we apply the pending steps drift-free at the scrub rate,
/// and — the key part — if the wheel has been STALE longer than the hold timeout, we DISCARD the
/// residual instead of gliding it out (the wheel stopped → stop now). Continuous spinning keeps
/// `wheel_at` fresh so it tracks smoothly; the ±WHEEL_ACCUM_MAX cap bounds any residual to a few
/// frames even if the stale-discard somehow misses.
///
/// v0.8.125 (C7): this path now honours the opt-in `scrub-wait-cache` gate too — see
/// `scrub_wait_ready`. Before, the setting governed the arrow keys and said nothing about the
/// wheel, so the same switch produced two browse behaviours over the same photos.
///
/// v0.8.175 (the owner's ZOOMED-WHEEL STICK): the per-notch verdict is `wheel_step_decision` now —
/// read its doc for the mechanism, the ruling and the invariant. Two things changed HERE: the
/// staleness rule pays out the one step it owes before dropping the excess (it used to discard the
/// whole bank), and the paced-credit test is an INPUT to the verdict rather than the loop's own
/// gate, so a slow cap can no longer let the 140 ms deadline arrive ahead of an owed step.
/// v1.0.0-rc (queue item 30, §1.D — owner ruling 2.3b): the three cells [`step_wheel_advance`]
/// needs in order to SPEAK, bundled.
///
/// Bundled rather than passed loose because the step already carried 21 parameters behind a
/// `too_many_arguments` allow (rustc's own count at `b519037`: "this function takes 21 arguments"),
/// and three more would have been three more reasons to keep it.
/// BORROWED, not owned: `left` IS the countdown's own cell and `counts_unread` IS the bell's — a
/// private copy would have given the wheel's toast a linger nothing spends and a × that discounts
/// the wrong badge.
pub(crate) struct WheelToast<'a> {
    /// `show_transient_toast`'s "is the visible toast a counted event" cell (v0.8.120 Y43).
    pub(crate) counts_unread: &'a Cell<bool>,
    /// The shared linger the tick's countdown spends.
    pub(crate) left: &'a Cell<i32>,
    /// When this route last spoke — the WHOLE state of the 1.5 s limiter, and the caller's, so a
    /// rig row can place the previous raise at an exact distance and the rate is measured against
    /// the step's own `now` rather than against a second clock.
    pub(crate) at: &'a Cell<Option<Instant>>,
}

pub(crate) fn step_wheel_advance(
    app: &MainWindow,
    now: Instant,
    len: usize,
    wheel_accum: &Cell<i32>,
    wheel_at: &RefCell<Instant>,
    wheel_advance: &RefCell<Instant>,
    last_motion: &RefCell<Instant>,
    current: &RefCell<usize>,
    shots: &[Shot],
    detail: &RefCell<DetailCache>,
    det_failed: &RefCell<HashSet<usize>>,
    detail_fps: &impl crate::browse_limits::MeasuredRate,
    detail_pace: &impl crate::browse_limits::PaceEvents, // v0.8.124 (R4): same probe as the held-key path
    // v0.8.125 (C7): …and the same OPT-IN wait gate as the held-key path. One setting, one
    // predicate, both gestures — the asymmetry was the owner-reported defect.
    gen_now: u64,
    thumbs: &RefCell<ThumbCache>,
    fast_cache: &RefCell<FastCache>, // v0.8.126 (R6d)
    thumb_failed: &Mutex<HashSet<(u64, usize)>>,
    fast_failed: &Mutex<HashSet<(u64, usize)>>,
    thumb_cloud: &support::CloudNotes, // the cloud-only round: the wait's never-hang escape
    nav_kind: &impl crate::comparison::NavigationKindWriter, // v0.8.126 (R5): the wheel steps from where you are, too
    // v1.0 MERGE (F1-4): the live held-nav direction. The mac branch zeroed `wheel_accum` above this
    // call instead; the precedence is a ROW in `wheel_step_decision` now, so a sole notch the hold
    // discards is named by `wheel_notch_dropped_line` like every other surviving drop.
    held_dir: i32,
    // v0.8.195: the browse-rate ceiling — see the held-key sibling. v0.8.196: derived, not fixed.
    efficiency: support::EfficiencyLimits,
    // v1.0.0-rc (queue item 30, §1.D): what this step needs to say a refused notch out loud. It
    // is raised HERE and not at the `main.rs` call site so a rig row that drives the step can read
    // it back off the app — a raise one level up would be a site no row reaches (L28).
    toast: WheelToast<'_>,
    // v1.0.0-rc (FIX 2026-09-07, round X2 / F1): the wheel's half of the awaited answer — see the
    // held-key sibling `step_scrub_advance`. One writer, in `window_render.rs`, over both replies.
) -> Option<usize> {
    // v1.0 MERGE TAIL [A-R2, the rate half]: re-arm the held-route log latch on release, ABOVE the
    // early return — a hold that ends while the bank happens to be empty must still re-arm, or the
    // next hold would be silent. `support::note_wheel_hold` is a store and nothing else.
    support::note_wheel_hold(held_dir != 0 && support::HELD_KEY_OWNS_NAV);
    // R4 (1 November safety round): an empty folder has no photo to step to, so a notch banked here
    // is spent, not kept — kept, it paid out into whichever folder landed next.
    if len == 0 {
        wheel_accum.set(0);
    }
    if wheel_accum.get() == 0 {
        return None;
    }
    let mut blocked: Option<usize> = None;
    // Wheel went quiet → the physical wheel stopped, so the residual must not keep gliding the
    // strip forward (the phantom scroll). A live spin re-stamps wheel_at every notch, so `stale` is
    // only ever the END of one.
    //
    // v0.8.175: this used to DISCARD the bank and return, which is half of the owner's stuck wheel
    // (see `wheel_step_decision` for the whole mechanism). It is now the moment the bank PAYS OUT
    // the one step it owes and drops the rest: the phantom-scroll promise was about the EXCESS —
    // a burst of buffered notches gliding out long after the wheel stopped — and it never needed
    // the sole pending step to be thrown away with them.
    let stale = now.duration_since(*wheel_at.borrow()) > Duration::from_millis(HOLD_TIMEOUT_MS);
    if !stale {
        // wheel counts as motion for the upload governor. A STALE payout deliberately does not
        // stamp it: that gesture is over, and the escape-hatch step exists to get the full-res
        // decode moving, not to re-arm the clock that defers it.
        //
        // v0.8.181 (pre-merge review) — WHAT THAT ACTUALLY BUYS, corrected. This comment used to
        // claim the skip saved "one window" (one SETTLE_MS). It saves ONE TICK. The payout below
        // changes `current`, and `step_bookkeeping` — which runs at the TOP of the next tick, ahead
        // of this step — stamps `last_motion` on any `current != last_seen`. So the motion clock is
        // re-armed ~16 ms later whatever this line does; what the skip removes is that one tick of
        // head start, not a settle window. The skip is still right (a tick is a tick, and stamping
        // for a gesture that has ended is a lie about the gesture), but it is not the lever the old
        // sentence promised, and a future reader tuning SETTLE_MS should not think it is.
        *last_motion.borrow_mut() = now;
        crate::thumb_width::gesture(now);
    }
    // v0.8.127 (F3): the cap itself, kept for the pacing log — see the held-key sibling.
    let eff_fps = effective_scrub_fps(app, detail_fps.get(), efficiency);
    let interval = Duration::from_millis((1000.0f32 / eff_fps).max(8.0) as u64);
    // §43: same detail-tier backpressure as the held-key path — a fast wheel-spin while zoomed +
    // always-sharp must not outrun full-res decode (the pending notches stay banked, capped at
    // WHEEL_ACCUM_MAX, and apply as the sharp frames land).
    let zoom_sharp = zoom_sharp_active(app);
    let wait_cache = app.get_scrub_wait_cache(); // v0.8.125 (C7)
    if zoom_sharp && !stale {
        detail_pace.borrow_mut().note_pace(eff_fps, interval.as_millis() as u64, false); // F3
    }
    let mut wa = wheel_advance.borrow_mut();
    // v0.8.127 (F1): max(250 ms, interval) — the reasoning is spelled out at the held-key sibling in
    // `step_scrub_advance`. This is the PRE-loop shape that doc warns about, and it is the harsher of
    // the two: a pre-loop resync at an interval of 250 ms or more zeroes the credit BEFORE the loop
    // tests it, so the wheel could not take a single step at or below 4 fps. The owner's zoomed
    // always-sharp spin sat at 0.937 fps and did not move at all.
    //
    // AND THE CONSTANT ALONE IS NOT ENOUGH HERE, which the executability row caught: at a slow cap
    // `resync` EQUALS `interval`, so the clamp fires on the very tick the credit first reaches one
    // step — before the loop below can spend it — and hands it straight back, every time, forever.
    // A pre-loop clamp is therefore only meaningful while it is STRICTLY longer than one step; when
    // it is not, the gap it would drop IS the step this loop exists to take, so it stands down. Below
    // a 250 ms interval (4 fps and up — every rate this clamp was ever measured at) `resync` is the
    // unchanged 250 ms and the guard is always true, so that band is byte-identical.
    let resync = Duration::from_millis(250).max(interval);
    if !stale && resync > interval && now.duration_since(*wa) >= resync {
        *wa = now; // resync after an idle gap longer than one step (no post-pause burst)
    }
    let mut cc = current.borrow_mut();
    let mut steps = 0;
    // A5: the wheel over the photo walks the pinned list while the Review panel's pin is in effect.
    let order = crate::review_pin::order(app);
    while wheel_accum.get() != 0 && steps < 4 {
        // v0.8.174's loop condition, hoisted into the decision's own input: a stale wheel is paid
        // out regardless of the pace (there is no spin left for the pace to smooth), so the credit
        // can no longer be the thing that lets the staleness deadline reach an owed step first.
        let credit = now.duration_since(*wa) >= interval;
        if !credit && !stale {
            break;
        }
        let d = if wheel_accum.get() > 0 { 1i64 } else { -1 }; // recompute (a reversed spin flips sign)
        let ask = crate::review_pin::next_photo(len, *cc, d, order.list());
        if !(held_dir != 0 && support::HELD_KEY_OWNS_NAV)
            && photo_open::hold_boundary(app, ask.requested, len) {
            wheel_accum.set(0); *wa = now;
            break;
        }
        let next = ask.to;
        // v0.8.126 (R6c / audit N18): AND, not shadow - the mirror of the held-key loop above,
        // where the same composition is spelled out. The two answers go to `wheel_step_decision`
        // as separate terms now (v0.8.175) because only ONE of them has an escape hatch.
        let next_ready = detail_ready(next, *cc, shots, detail, det_failed);
        let wait_ready = !wait_cache
            || scrub_wait_ready(
                next, *cc, gen_now, shots, thumbs, fast_cache, thumb_failed, fast_failed, thumb_cloud,
            );
        let pending = wheel_accum.get().unsigned_abs();
        // v1.0 MERGE TAIL [A-R1]: the platform scope, ANDed here rather than cfg'd inside the
        // pure decision. See `support::HELD_KEY_OWNS_NAV`.
        let held = held_dir != 0 && support::HELD_KEY_OWNS_NAV;
        let decision =
            wheel_step_decision(held, zoom_sharp, next_ready, wait_ready, pending, stale, credit);
        match decision {
            WheelStep::Bank => {
                // A BLOCK — the credit was there and the decision refused (with no credit and a
                // live wheel the loop already broke above). The notch stays banked and applies as
                // the frames land; this is v0.8.174's hold, and on a live spin it is still the
                // right answer, because the spin's OTHER notches are what pace to the sharp rate.
                if zoom_sharp && !next_ready {
                    // v1.0.0-rc (round X2 / F1): the wheel's blocked frame, reported like the held
                    // key's. `next_ready` IS `detail_ready(next, ..)`, so the two gestures name the
                    // same fact through the same predicate.
                    blocked = Some(next);
                    let mut dp = detail_pace.borrow_mut();
                    dp.note_hold(); // v0.8.124 (R4): the lane is the constraint
                    dp.note_pace(eff_fps, interval.as_millis() as u64, true); // v0.8.127 (F3)
                }
                *wa = if zoom_sharp && !next_ready && wait_ready { now - interval } else { now };
                break;
            }
            WheelStep::DropExcess(why) => {
                // U15 (v0.8.175): the line the invariant says should not exist. TWO routes reach it
                // (v1.0 merge tail, A-R2): C7's opt-in thumb bar, which the escape hatch may not
                // open, and a held nav key on a platform where the key owns navigation. §43 can
                // reach neither. The line NAMES the route rather than asserting a cause, and when
                // what it discards is the SOLE pending step it is named at all.
                //
                // THE RATE, per route. The wait bar's drop is the end of a wheel gesture, so it is
                // per-event and rare. The HELD route's is not: on a trackpad the bank refills
                // between ticks, so `pending == 1` most ticks for as long as the arrow is down —
                // per-event there would be thousands of rows in the log the tester sends back. Once
                // per hold, re-armed on release by `note_wheel_hold` above.
                let say = match why {
                    support::WheelDrop::Held => support::wheel_hold_first_drop(),
                    support::WheelDrop::WaitBar => pending == 1,
                };
                if say {
                    log_event(&support::wheel_notch_dropped_line(next, why));
                }
                // ── v1.0.0-rc (queue item 30, §1.D — OWNER RULING 2.3b): …AND THE WAIT-BAR ROUTE
                // SAYS IT ON SCREEN TOO. The log line above has been honest since v0.8.175 and the
                // screen said nothing: with "Never browse onto a blank photo" ON, one notch onto a
                // photo with nothing to show simply did not happen, and the wheel felt broken. The
                // owner ruled "the same brief toast the other refusal shows", and the refusal he
                // means is `cull_gate`'s — so this is the same card, kind, 10 s linger and
                // `REFUSAL_TOAST_GAP_MS` rate, with the gesture's own verb in the sentence.
                //
                // THE ROUTE MATTERS. Only `WaitBar` speaks: the `Held` route is macOS's held-key
                // precedence, a different refusal under a different ruling (sheet 3.1c), and it
                // fires on most ticks of a hold — a toast there would strobe. It keeps its
                // once-per-hold log line and nothing else.
                //
                // The rate is measured against THIS STEP'S `now`, not `Instant::now()`: one clock
                // per decision, and a rig row can then place the previous raise at an exact
                // distance instead of sleeping (L29).
                if say && why == support::WheelDrop::WaitBar {
                    let recent = toast.at.get().is_some_and(|t| {
                        now.duration_since(t) < Duration::from_millis(support::REFUSAL_TOAST_GAP_MS)
                    });
                    if !recent {
                        toast.at.set(Some(now));
                        crate::show_transient_toast(
                            app,
                            toast.counts_unread,
                            toast.left,
                            i18n::tr(support::WHEEL_WAIT_TOAST),
                            10_000, // the cull gate's own linger, passed the same way it passes it
                        );
                    }
                }
                wheel_accum.set(0);
                break;
            }
            WheelStep::AdvanceSharp | WheelStep::AdvanceProxy => {
                if decision == WheelStep::AdvanceProxy {
                    // U15 (v0.8.175): the escape hatch fired — one line per event, and by
                    // construction the events are rare (a live spin banks instead of escaping).
                    // The detail request that makes this sharpen in place is the standing one:
                    // `step_prefetch_detail` runs later in this same tick, reads the `current` we
                    // are about to write, and pushes it FIRST on its want list (`detail_c_dispatch`
                    // answers `Now` whenever §43 is armed — it bypasses both the scrub gate and the
                    // settle). No second request mechanism is needed, and adding one would put two
                    // asks in flight for one frame.
                    log_event(&support::wheel_escape_line(next));
                }
                let mut resumed = false;
                if zoom_sharp {
                    // v0.8.124 (R4): identical to the held-key path — one probe, one fold, two
                    // gestures. An escape-hatch step is not `measurable` (its frame is not cached
                    // by definition), so it folds nothing into the cap and only re-arms the window
                    // — which is exactly right: the pipeline is being asked for that frame now.
                    let measurable = next != *cc && detail.borrow().contains_key(&next);
                    let (held, sample) = detail_pace.borrow_mut().on_step(next, now);
                    resumed = held;
                    if let (true, Some(s)) = (measurable, sample) {
                        if let Some(ema) = support::detail_fps_fold(detail_fps.get(), s) {
                            detail_fps.set(ema);
                        }
                    }
                }
                crate::review_pin::note_step(app, ask, *cc, order.list().is_some());
                nav_kind.relative_step(d, next != *cc, "wheel");
                *cc = next;
                wheel_accum.set(wheel_accum.get() - d as i32);
                if stale {
                    // THE WHEEL STOPPED: one step was owed, it has just been paid, and everything
                    // still banked behind it IS the excess the phantom-scroll rule exists to drop.
                    // The clock restarts from the payout — there is no spin left to stay in phase
                    // with, and leaving `*wa` an interval in the future would delay the next one.
                    wheel_accum.set(0);
                    *wa = now;
                    break;
                }
                *wa = if resumed { now } else { *wa + interval };
                steps += 1;
            }
        }
    }
    blocked
}

/// 1) current-change bookkeeping (nav by key/wheel/click/benchmark all land here). Returns the current
///    shot index `c`; on a NEW shot, records the motion time and drops the previous shot's hi-res overlay.
///    G1: the header (name / path / cull badges) + the zoom reset sync HERE — at the moment `current`
///    changes — not when the first frame presents, so the chrome leads honestly while the pixels are
///    explicitly in the "Loading…" state (previously both waited for the decode, so everything wore the
///    PREVIOUS shot's identity during a cold landing).
pub(crate) fn step_bookkeeping(
    app: &MainWindow,
    now: Instant,
    current: &RefCell<usize>,
    last_seen: &RefCell<usize>,
    last_motion: &RefCell<Instant>,
    roi_region: &RefCell<Option<RegionState>>,
    roi_tiles: &RefCell<Vec<RoiTile>>,
    shots: &[Shot],
    ratings: &dyn crate::review_store::Values<i32>,
    marks: &dyn crate::review_store::Values<u8>,
    compare: &Cell<bool>,
    pan_carry: &Cell<Option<PanCarry>>,
) -> usize {
    let c = *current.borrow();
    sync_current_source_labels(app, shots.get(c));
    let last = *last_seen.borrow();
    if c != last {
        *last_seen.borrow_mut() = c;
        *last_motion.borrow_mut() = now;
        // a new shot: drop the previous shot's hi-res region overlay + tile cache.
        window_render::drop_previous_zoom(app, roi_region, roi_tiles);
        // G1 header sync — identity + cull chrome track `current` immediately (moved out of
        // step_display's first-frame branch; aspect + fps stay presentation-tied there).
        if let Some(shot) = shots.get(c) {
            app.set_info_name(shot.name.as_str().into());
            // H6 (v0.7.2): the title-bar CULLING HUD — drive + nearest-2-layers folder, position in
            // the folder, and the live pick/reject tallies (the counts read the props the
            // review_selection::step_selection memo keeps fresh; nav doesn't change them, so stale-free).
            // v0.7.5: append the CURRENT shot's file name so the HUD path names the actual photo,
            // not just its folder. `primary` = the same jpg-else-raw file the dir is derived from.
            let primary = shot.jpg.as_ref().or(shot.raw.as_ref());
            let dir = primary.and_then(|p| p.parent());
            let fname = primary.and_then(|p| p.file_name());
            // v0.8.116 (D-A, owner ruling): all THREE tiers, composed together by
            // `support::hud_path_tiers` (which keeps the v0.8.60 platform-separator join verbatim in its
            // `full` arm). The UI picks between them by measuring; Rust never guesses at a width.
            match (dir, fname) {
                (Some(d), Some(f)) => {
                    let (full, mid, folder) =
                        crate::support::hud_path_tiers(d, &f.to_string_lossy());
                    app.set_path_text(full.as_str().into());
                    app.set_path_mid(mid.as_str().into());
                    app.set_path_dir(folder.as_str().into());
                    // The title bar's row of folders (ways A and B): the same photo's names.
                    crate::title_row::set_crumbs(app, &crate::title_row::crumbs(d, Some(&f.to_string_lossy())));
                }
                _ => {
                    // No path to name: clear all three together, or a stale middle tier from the
                    // previous shot could be chosen for this one.
                    app.set_path_text("".into());
                    app.set_path_mid("".into());
                    app.set_path_dir("".into());
                    crate::title_row::set_crumbs(app, &[]);
                }
            }
            app.set_ordinary_hud_pos(slint::format!("{}/{}", c + 1, shots.len()));
            if app.get_library_list() {
                crate::counter_order::publish_list(app, crate::library_open::installed_id(c));
            }
            sync_cull_ui(
                app,
                ratings.read().get(c).copied().unwrap_or(0),
                marks.read().get(c).copied().unwrap_or(0),
            );
            // Ordinary navigation takes the live pan at the actual presentation boundary.
            // A kept rescan has already cleared the shown identity, so retain that view here.
            if !compare.get() {
                if app.get_zoom() > 1.0 {
                    if last == usize::MAX {
                        pan_carry.set(Some(PanCarry::capture(app)));
                    }
                } else {
                    app.set_zoom(1.0);
                    app.set_pan_x(0.0);
                    app.set_pan_y(0.0);
                    pan_carry.set(None);
                }
            }
        }
    }
    c
}

pub(crate) fn step_zoom_pct(
    app: &MainWindow,
    c: usize,
    roi_src: &RefCell<crate::roi::SourceDims>,
    shown_dims: &RefCell<(u32, u32)>,
    rot: &RotState, // v0.8.0: the source dims are unoriented — the 1:1 ratio lives in display space
    // v0.8.121 (Round-B fix F3a = audit A3/A13): does THIS shot have a finished (JPG/HEIC/PNG/…)
    // file? That is the whole discriminator O33 was reaching for: the presented frame is derived
    // from it, so `shown_dims` describes the real photo. A RAW-ONLY shot's presented frame is the
    // embedded ~1600px preview, which is what the false "Focus 1:1" was measuring.
    has_finished: bool,
    // v0.8.125 (C2, closing the v0.8.122 M10 rider): is the DETAIL tier what is on screen, and what
    // did it ask for? Together they decide whether the presented frame may speak for the source.
    detail_live: bool,
    detail_cap: u32,
    // ── v0.8.187 (Y2): IS THE PRESENTED PICTURE A RAW DEVELOP? ───────────────────────────────────
    // `roi_src` is a header probe of `shot.jpg` — the FINISHED file — and this badge's whole claim
    // is "100 % = true 1:1", i.e. one screen pixel per pixel OF THE PICTURE ON THE STAGE. In RAW
    // mode the picture on the stage is `develop_raw_rgba`'s output, whose dimensions are the
    // sensor's and are NOT the JPG sibling's: cameras crop the finished JPG differently from the
    // full CFA area, so a RAW+JPG pair divides by a number that belongs to a different image
    // (~sub-1 % on the pairs measured, but a claim of exactness stated against the wrong picture).
    // True whenever the develop path owns the frame: RAW mode AND this shot has a RAW file.
    raw_presented: bool,
    // Lane Z (glass trial): the RAW's DEVELOPED size memo (`RoiZoom::raw_src`, unoriented), filled
    // only for a shot whose picture is its RAW. See the lane Z note in the body.
    raw_src: &RefCell<HashMap<usize, (u32, u32)>>,
) {
    // v0.8.0: `roi_src` keeps the file's UNORIENTED header dims, but `base_w`/zoom are display-
    // space (oriented) — for an odd-turns shot the displayed WIDTH maps to the source HEIGHT, so
    // pick the ORIENTED source width or the 100% badge would misreport by the aspect ratio.
    // (The shown_dims fallback is already oriented: it is the presented texture's size.)
    let eff = rot.effective(c);
    let src_w = roi_src
        .borrow()
        .get(&c)
        .map(|&(w, h)| if eff & 1 == 1 { h as f32 } else { w as f32 })
        .filter(|&w| w > 0.0);
    // v0.8.119 (design-sweep O33): `valid` requires the TRUE source width, full stop. The old
    // `|| app.get_photo_ready()` arm let the readout fall back to the PRESENTED TEXTURE's width —
    // and on a RAW-only shot `source_dimensions` returns None by construction (it reads `shot.jpg`,
    // which is None there), so the fallback measured the RAW's ~1600px embedded preview and called
    // it native. One Ctrl+wheel notch then lit the badge solid-accent "Focus 1:1 110 %" over a
    // proxy of a 6000px frame: a photographer judging sharpness on a preview believes he is at
    // pixel level. The chip has a claim-nothing state for exactly this ("—", the same token the
    // colour chip uses while its probe is out), and `sharp` requires `zoom-pct-valid`, so this one
    // term also stops `sharp` engaging on a proxy — the second half of the finding, for free.
    // (A RAW-only shot's TRUE dims need rawler metadata in `roi_src`; that is backlog, reported.
    // Lane Z, 13 November 2026: built, in a memo of its own (`raw_src`), see the lane Z note below.)
    //
    // v0.8.121 (Round-B fix F3a = audit A3/A13): "full stop" was too broad. `src_w` comes from
    // `roi_src` alone, so the tightened predicate also blanked the readout for every shot whose
    // header probe had not landed yet — permanently in the Adaptive-Hi-Res-OFF configuration
    // (fixed at its source above), and for the settle window on EVERY first visit in the default
    // one. The narrow arm is back: when the shot HAS a finished file and the stage is holding that
    // shot's OWN frame (`photo-ready` — provably false for a stand-in, an unsupported file and a
    // failed decode), the percentage describes THIS photo rather than some other one's.
    //
    // v0.8.122 (M10, correcting this comment only — no wiring changed): the fallback is NOT the
    // file's frame. `shown_dims` is the size of the PRESENTED TEXTURE, which is exact only for a
    // source at or below `detail_cap` and while the detail tier is what is on screen; a fast-tier
    // scrub frame or a detail-capped decode is smaller, so the percentage reads high against it.
    // The sibling code path states this plainly (inspection.rs's `on_photo_clicked`: "exact for sources
    // <= detail_cap, a slight undershoot beyond — corrected as soon as the dims land"), and this
    // arm inherits exactly that behaviour. It is therefore a BOUNDED honesty improvement over O33's
    // blanket blank — the readout describes the right photo, at a percentage that converges on the
    // truth as soon as the header probe lands — not a claim of exactness. The residual (a wrong
    // zoom NUMBER during the settle window under Adaptive Hi-Res ON; never the accent 1:1 badge,
    // which additionally requires detail-live) is a RECORDED RIDER for Round C's zoom-truth work,
    // where O3/Y73 touch this same code. Claim-nothing still stands for the case O33 was about —
    // RAW-only, and any shot whose frame isn't up yet.
    //
    // v0.8.125 (C2 — the recorded rider, CLOSED). The fallback now has to prove the presented
    // frame IS the whole source before it speaks for it: the DETAIL tier must be what is on screen
    // (`detail_live` — a fast-tier scrub proxy is not the picture, it is a sketch of it), and its
    // long side must be UNDER the decode cap. Under the cap, the decode was not truncated, so
    // `shown_dims` is the source's own size and the percentage is exact. AT or above the cap the
    // frame may be a capped rendition of something larger and the reading runs HIGH — which is the
    // residual v0.8.122 documented and deferred to this round. That case now shows "—" until the
    // header probe lands, the claim-nothing token the chip already owns. In the DEFAULT config the
    // probe lands within a tick or two, and for every source at or below the cap (the overwhelming
    // majority — the cap is thousands of pixels) the F3a settle-window bridge is untouched.
    let shown_long = {
        let d = shown_dims.borrow();
        d.0.max(d.1)
    };
    let frame_is_source = detail_live && shown_long > 0 && detail_cap > 0 && shown_long < detail_cap;
    // ── v0.8.187 (Y2): IN RAW MODE THE PRESENTED FRAME OUTRANKS THE HEADER MEMO ──────────────────
    // `frame_is_source` is already the proof this needs and the reason it can be trusted: the DETAIL
    // tier is what is on screen and its decode came in UNDER the cap, so the frame was not
    // truncated and `shown_dims` IS the developed source's own size. Under those conditions the
    // presented width is the RAW develop's width — the picture the percentage is about — while
    // `roi_src` is a probe of a different file's header. So in RAW mode the order of preference
    // inverts; in JPG mode nothing here moves (`src_w` stays exactly `hdr_w`), which is what keeps
    // every existing row of `the_focus_readout_claims_nothing_without_true_source_dimensions`
    // byte-identical.
    //
    // THE RESIDUAL, STATED: when the develop is CAPPED (a >detail_cap RAW, i.e. `frame_is_source`
    // false) there is no true source width in the app at all — rawler metadata dims are the
    // documented follow-up — so the fallback is the JPG sibling's header, the same sub-1 % proxy
    // shipped before this fix, and for a RAW-ONLY shot it is still `None` (claim nothing, O33).
    // This narrows the wrong-number window; it does not close it.
    let presented_w = (raw_presented && frame_is_source && app.get_photo_ready())
        .then(|| shown_dims.borrow().0 as f32)
        .filter(|&w| w > 0.0);
    let src_w = presented_w.or(src_w);
    // ── Lane Z (glass trial, 13 November 2026): A RAW-ONLY SHOT'S TRUE SIZE — THE O33 BACKLOG ──────
    // The owner met it: on a photo with only a RAW the chip read "Zoomed —". The size O33 was waiting
    // for now exists: `raw_src` holds the RAW's DEVELOPED size, read from its metadata by the dims
    // worker (`falcon_decode::raw_picture_dimensions`, proven equal to the viewer develop's output).
    // It is the divisor for a shot whose picture is its RAW (`!has_finished`: RAW-only, and a
    // passenger), in Preview mode and in RAW mode, after the presented develop (Y2: equal to it
    // whenever that applies) — so the NUMBER is true. A shot with a finished file never reads it, so a
    // RAW + JPG pair is byte-identical (the Y2 residual for a capped pair develop stays as stated
    // above: a pair's RAW is never probed, because Preview mode on a pair must not read the RAW).
    let raw_dev = (!has_finished)
        .then(|| raw_src.borrow().get(&c).copied())
        .flatten()
        .filter(|&(w, h)| w > 0 && h > 0);
    let src_w = src_w.or(raw_dev.map(|(w, h)| if eff & 1 == 1 { h as f32 } else { w as f32 }));
    let valid = zoom_pct_valid(src_w.is_some(), has_finished, app.get_photo_ready(), frame_is_source);
    // …BUT THE 1:1 CLAIM IS NOT THE NUMBER'S (O33's other half). In Preview mode the frame on a
    // RAW-only shot is the RAW's embedded preview, often ~1600 px: the percentage against the true
    // size is right, yet "Focus 1:1" (and `sharp`) would call an upscaled preview pixel-level. So the
    // badge learns whether the frame on screen CARRIES the photograph's resolution: always for a shot
    // with a finished file (unchanged), and for a RAW-only shot only while its own uncapped detail
    // frame is as large as the developed size (`frame_carries_source`; a full-size embedded preview
    // passes, the ~1600 px one does not, an uncapped RAW develop does by construction). Otherwise the
    // badge keeps the word it already has for a zoom between Fit and 1:1, "Zoomed", beside the number.
    //
    // R1 (Codex's review of the glass trial, 13 November 2026): with the developed size KNOWN the frame
    // is measured against it directly, so the under-the-cap proof in `frame_is_source` is not needed
    // there: a RAW developing to exactly `detail_cap` px, shown in its own uncapped detail frame of that
    // size, is 1:1 (it read "Zoomed 100%"). A frame capped at the limit from a LARGER RAW still fails
    // `frame_carries_source` against the larger size. The readiness and identity terms stay (the photo
    // ready, the detail tier on screen, a real frame); with the size UNKNOWN the strict inference stays.
    let full_res = has_finished
        || (app.get_photo_ready()
            && match raw_dev {
                Some((w, h)) => detail_live && shown_long > 0 && frame_carries_source(shown_long, w.max(h)),
                None => frame_is_source && raw_presented,
            });
    let nw = src_w.unwrap_or_else(|| shown_dims.borrow().0 as f32);
    let base_w = app.get_base_w();
    let pct = if nw > 0.0 && base_w > 0.0 {
        (base_w * app.get_zoom() * app.window().scale_factor() / nw * 100.0).round() as i32
    } else {
        100
    };
    if app.get_zoom_pct() != pct {
        app.set_zoom_pct(pct);
    }
    if app.get_zoom_pct_valid() != valid {
        app.set_zoom_pct_valid(valid);
    }
    if app.get_zoom_full_res() != full_res {
        app.set_zoom_full_res(full_res);
    }
}

/// v0.8.123 (I4): the widest interval that still counts as a BROWSE RATE rather than a non-browse,
/// for §43's sustained-rate EWMA.
///
/// v0.8.124 (R4): it bounds the PRODUCTION interval now — from the §43 step that first asked the
/// pipeline for a frame to that frame's landing ([`crate::support::DetailPace`]) — not the gap
/// between two publishes. The number is unchanged and so is its justification: 3.0 s is ~25% above
/// the 48 MP HEIC lane's measured SLOW TAIL (~2.4 s beside an active prefetch; its p50 is ~0.9 s,
/// i.e. ~1.1 shots/s), so that lane is admitted with margin. What stays out is what was never a
/// browse: a folder open, a first drag-in, an idle dwell mid-hold — tens of seconds, not tens of
/// percent, above this line. The old 0.5 s was a JPEG-lane number and rejected every landing this
/// mode was actually pacing. [`crate::support::DETAIL_FPS_MIN`] is this constant's reciprocal and is
/// what the CONSUMER accepts, so producer and consumer cannot drift apart again (R5). See
/// [`crate::support::detail_fps_fold`] for why an upper guard has to exist at all.
pub(crate) const DETAIL_FPS_MAX_GAP_S: f32 = 3.0;

/// Zoom threshold above which the always-sharp browse path engages (just past 1.0×).
const ZOOM_SHARP_EPS: f32 = 1.001;

/// True when zoomed-browse "Always sharp" is active: the toggle is on, we're actually zoomed in, and
/// not in compare (which has its own detail path). The three rate-pacing sites (effective_scrub_fps /
/// step_scrub_advance / step_wheel_advance) and the display-hold site (step_display) MUST agree — if
/// they diverge, pacing and hold desync (stutter or a fast-proxy blur flash). Single source of truth.
///
/// v0.8.123 (I3, OWNER-RULED 2026-07-28) — THE POLICY IS ALREADY A CONTROL, AND ITS DEFAULT IS
/// ALREADY THE WHEEL GRAMMAR. The owner's ruling on the arrow-hold stall was "same as mouse wheel,
/// but make the always-sharp idea toggleable in settings", and that toggle exists: the browse-speed
/// popup's "When zoomed" segmented control (Speed | Always sharp, `zoom-always-sharp`, persisted,
/// DEFAULT Speed). Speed IS the wheel grammar — zoomed browsing keeps full speed and detail
/// sharpens after each landing, because this predicate answers false and every §43 site falls
/// through to its ordinary path. "Always sharp" is the opt-in hold, and it is what the owner had on
/// (his settings.json carries `zoom_always_sharp: true`), which is what paced his zoomed arrow-hold
/// at one shot per multi-second HEVC decode.
///
/// So v0.8.123 changes NOTHING here: no new toggle, no format-aware relaxation, no change to the
/// hold or to the Speed path. What it does change is the mode's own HONESTY — its caption is built
/// from a JPEG benchmark figure and said nothing about lanes that cannot reach it (see
/// `support::zoom_sharp_slow_note`) — and the rate cap's ability to LEARN a slow lane at all (I4,
/// `DETAIL_FPS_MAX_GAP_S`: the EWMA rejected every HEIC landing as a stall, so this mode's cap could
/// only ever fall back to a benched JPEG rate or the 10 fps floor). The UNZOOMED key-hold is a
/// different defect with a different fix and no preference attached (I2).
pub(crate) fn zoom_sharp_active(app: &MainWindow) -> bool {
    app.get_zoom_always_sharp() && app.get_zoom() > ZOOM_SHARP_EPS && !app.get_compare()
}

/// §43: the effective held/wheel browse rate. Zoomed in the single view with "Always sharp" ON,
/// the scrub clock is CAPPED to the benchmarked full-res decode rate (~10 fps default when
/// unbenched) so continuous browsing never outruns the sharp tier — each landing's full-res is
/// already decoded (or lands within the interval; step_display holds the last sharp frame for
/// the residual gap instead of flashing the fast proxy). Unzoomed — or in Speed mode — the
/// user's scrub fps applies untouched; compare has its own detail-fed paths.
///
/// v0.8.195 (EFFICIENCY MODE, consumer 4) — **AND THE BATTERY CEILING, WHICH IS ONE MORE `min()`.**
/// This is the round's ONE feel-visible arm, and it is flagged for the owner's own ruling: engaged,
/// the browse steps at most the mode's ceiling ([`support::EfficiencyLimits::ceiling_fps`]) times a second, which directly
/// bounds decode + upload + present throughput rather than trimming around it. It composes with the
/// zoom-sharp cap above rather than replacing it — both are `min()` terms on the same number, so
/// whichever is lower wins and a user who has already chosen a slower rate is untouched either way.
/// Fully reversible: no state, re-read on every call, and `FALCON_EFFICIENCY=0` takes it out with
/// the rest of the posture.
pub(crate) fn effective_scrub_fps(
    app: &MainWindow,
    sustained_fps: f32,
    // v0.8.196 (WAVE 2, §A): the whole derived posture, not a bool — the ceiling is
    // `limits.ceiling_fps` now, and it is a live number rather than a constant. ONE argument for the
    // same reason `efficiency` was one: all three browse-rate sites must read one answer, and a
    // bool-plus-a-float pair is two things a later edit can pair up wrongly.
    limits: support::EfficiencyLimits,
) -> f32 {
    let fps = support::efficiency_scrub_cap(app.get_scrub_fps().max(1.0), limits);
    if zoom_sharp_active(app) {
        // Cap to the MEASURED sustained full-res LANDING rate (decode + GPU YUV-convert + the
        // 179 MB texture upload, single-flight) when we have one. Fall back to the BENCHED full-res
        // rate — which is now min(decode, upload-staging) (B4), closer than the old decode-only
        // number that over-reported (the user saw ~14 benched but the pipeline sustained ~10, so a
        // 14 fps browse emptied the pre-decoded bank and stalled) — then a floor, before any browse
        // has been measured. Capping to the real rate keeps the bank full as a shock-absorber
        // instead of sprinting it dry.
        //
        // v0.8.124 (R5): the sentinel is "have we measured anything at all", and it is expressed as
        // the producer's own floor ([`crate::support::DETAIL_FPS_MIN`] = 1/DETAIL_FPS_MAX_GAP_S).
        // v0.8.123 left a bare `> 1.0` here, a JPEG-era number from when the 0.5 s window could not
        // emit anything slower than 2 fps: with I4's 3.0 s window the fold can hold 0.333 fps, and
        // the whole 48 MP HEIC lane it was widened FOR settles under 1.0 (0.25·0.417 + 0.75·1.111 =
        // 0.94). Every one of those measured rates was thrown away by the only consumer that reads
        // them, back to a benched JPEG figure or the 10 fps floor — the exact fallback I4 exists to
        // stop. Unmeasured is 0.0, which is below the floor, so the fallback still fires for it.
        // The benched figure is any benchmark result's, from the current folder or from generated
        // test images, on Windows and on a Mac alike: the rate the "Always sharp" caption quotes.
        let cap = if sustained_fps >= support::DETAIL_FPS_MIN {
            sustained_fps
        } else {
            let b = app.get_bench_fullres_fps();
            if b > 0 { b as f32 } else { 10.0 }
        };
        fps.min(cap)
    } else {
        fps
    }
}

/// §43 zoom always-sharp BACKPRESSURE: is shot `next`'s SHARP (detail) tier ready to SHOW right now —
/// i.e. already CACHED (a decoded+uploaded GPU texture), or one we'll never sharpen (undecodable /
/// failed / the folder edge)? A zoomed always-sharp browse gates each advance on this so `current`
/// can never race ahead of the sharp tier. CACHED-ONLY is deliberate: an earlier cut also counted
/// "in flight / queued" frames, but those aren't yet DISPLAYABLE — advancing onto one made
/// step_display show the "Loading" pill over a held frame (the user's "frequently show loading" /
/// near-0 fps report). Gating on cached only means every landing shows a real sharp frame; when
/// production can't keep up the browse simply HOLDS the current sharp frame steady (no blur, no
/// loading) and steps forward as each new frame lands — paced to the true decode+upload rate.
///
/// v1.0.0-rc (FIX 2026-09-07, round X2 / F1) — **AND A FALSE ANSWER HERE MAKES `next` EXPLICIT
/// WORK.** "Paced to the true decode+upload rate" was the promise and it was not kept: the only
/// filler of `detail.cache` is the full-res tier's publish — its two SITES, the decoded one in
/// `step_upload_detail` and the RAM serve in `step_prefetch_detail`, reaching one insert in
/// `step_upload_drain`'s `UploadDone::Detail` arm — `next` is neither `c` nor a compare half at
/// either of them, and `support::full_res_publish_held` therefore paced the very frame this gate is
/// stopped on by 250 ms per landing. Both callers now REPORT the index they blocked on;
/// `support::detail_awaited_mirror` composes the pair into the one mirror the tier's four holds
/// read through `support::detail_frame_explicit`. Nothing here changed — this predicate is still
/// the gate — but its false answer is no longer invisible to the machinery that has to satisfy it.
pub(crate) fn detail_ready(
    next: usize,
    cur: usize,
    shots: &[Shot],
    detail: &RefCell<DetailCache>,
    det_failed: &RefCell<HashSet<usize>>,
) -> bool {
    next == cur // folder edge — nothing to wait for
        || detail.borrow().contains_key(&next) // a displayable, cached sharp frame
        || shots.get(next).is_none_or(|s| s.is_unsupported()) // never sharpens → don't hang on it
        || det_failed.borrow().contains(&next)
}

/// v0.8.125 (C7 — owner report against v0.8.124): the OPT-IN "Scrub waits for loaded photos"
/// (`scrub-wait-cache`) bar, for BOTH browse gestures.
///
/// The owner's report names two defects in one sentence: "the problem is not with the toggle, but
/// the arrow key and mouse behavior mismatch — either on or off mouse wheel ignores full res load
/// and scrubs fast on blurry previews, but arrow key is affected by the toggle."
///
/// (1) THE ASYMMETRY. The gate only ever existed on the held-key advance. The WHEEL — the app's
/// other primary browse gesture, over the same photos, with the same switch on — never consulted
/// it at all. One setting, one sentence of copy, two behaviours: the defect the owner actually hit.
///
/// (2) THE WRONG BAR. It waited on the FAST tier. That bar was calibrated on JPEG, where a fast
/// frame lands at ~10–14 f/s and the wait is imperceptible — which is what made the setting
/// pleasant. On HEIC the fast tier IS the expensive decode (~1 s for 48 MP), so the same bar paced
/// a held arrow key at roughly one shot per SECOND. v0.8.123 (I2) compounds it: during a hold the
/// per-shot costly decodes are suppressed, so the only frames this gate could ever wait on came
/// from the capped speculative prefetch — the gate was waiting on production it had itself told
/// the pipeline not to do.
///
/// So: ONE predicate, read by the held-key loop AND the wheel loop, and the bar is the THUMBNAIL —
/// the tier the S1 lane fills at folder open, and the cheap one on every format. The setting now
/// means exactly what its label says on both gestures: browsing never advances onto a photo with
/// NOTHING to show, and never paces itself to a full decode.
///
/// NEVER-HANG ESCAPES (unchanged, and the reason this cannot deadlock): the folder edge, a
/// recognised-but-undecodable source, and a shot whose THUMB or whose FAST frame has already
/// failed all read ready — each of those shows its placeholder, exactly as the un-gated browse does.
/// 2026-10-28 (the cloud-only round, owner answer 7): …and a shot whose thumbnail file was found
/// only in the cloud (`thumb_cloud`, the workers' notes): it will never get a thumbnail, so the
/// browse steps onto it and the stage shows Loading while that one photo downloads, as viewing does.
///
/// The §43 always-sharp gate (`detail_ready`) is a SEPARATE machine on a different tier for a
/// different promise, and is deliberately untouched.
///
/// v0.8.126 (R6d, the architect's pre-ruled widening): the bar is thumb OR a CACHED FAST frame - a
/// permissive OR, because the promise is "never land on a blank photo" and a fast frame is not
/// blank. It matters wherever a fast proxy lands before the S1 thumb lane reaches that index (a
/// jump into a cold region, a revisit after a thumb eviction): the browse was holding at a shot
/// whose replacement was already on the GPU. A SHOWABLE frame never blocks.
pub(crate) fn scrub_wait_ready(
    next: usize,
    cur: usize,
    gen_now: u64, // both failure latches are (gen, idx)-keyed
    shots: &[Shot],
    thumbs: &RefCell<ThumbCache>,
    fast_cache: &RefCell<FastCache>, // v0.8.126 (R6d): a showable frame never blocks
    thumb_failed: &Mutex<HashSet<(u64, usize)>>,
    fast_failed: &Mutex<HashSet<(u64, usize)>>,
    thumb_cloud: &support::CloudNotes,
) -> bool {
    // Cheap checks first; the worker-contended locks only on a genuine miss.
    next == cur // folder edge — nothing to wait for
        || thumbs.borrow().contains_key(&next)
        || fast_cache.borrow().contains_key(&next)
        || shots.get(next).is_none_or(|s| s.is_unsupported())
        || thumb_failed.lock().unwrap_or_else(|e| e.into_inner()).contains(&(gen_now, next))
        || fast_failed.lock().unwrap_or_else(|e| e.into_inner()).contains(&(gen_now, next))
        || shots.get(next).is_some_and(|s| {
            let n = thumb_cloud.lock().unwrap_or_else(|e| e.into_inner());
            support::cloud_noted(&n, gen_now, next, s, support::ReadTier::Thumb)
        })
}

#[cfg(test)]
pub(crate) fn grid_test_scrub_wait_ready(
    next: usize, cur: usize, gen_now: u64, shots: &[Shot],
    thumbs: &RefCell<ThumbCache>, fast_cache: &RefCell<FastCache>,
    thumb_failed: &Mutex<HashSet<(u64, usize)>>, fast_failed: &Mutex<HashSet<(u64, usize)>>,
    thumb_cloud: &support::CloudNotes,
) -> bool {
    scrub_wait_ready(next, cur, gen_now, shots, thumbs, fast_cache, thumb_failed, fast_failed, thumb_cloud)
}


/// v0.8.175 (THE ZOOMED-WHEEL STICK — owner report 08-08, confirmed against v0.8.174) — WHAT ONE
/// WHEEL NOTCH IS ALLOWED TO BECOME. The per-tick decision, lifted out of `step_wheel_advance`
/// whole, so the case that ate the owner's notches is a ROW instead of a shape.
///
/// THE DEFECT, exactly. The wheel BANKS notches (`wheel_accum`) and applies them drift-free at the
/// paced rate. Two rules that are each right on their own composed into a silent eat whenever the
/// browse was zoomed with "When zoomed: always sharp" on:
///   1. §43's `sharp_block` refuses a step onto a shot whose full-res is not CACHED — and the
///      refusal also drops the banked CREDIT (`*wa = now`), so no catch-up burst follows a landing;
///   2. the phantom-scroll rule at the head of the step DISCARDS the whole bank once the wheel has
///      been quiet for `HOLD_TIMEOUT_MS` (140 ms).
///      A single notch onto an uncached neighbour therefore banked, blocked, had its credit zeroed, and
///      was thrown away 140 ms later — with nothing in the log, because this path logged nothing at all.
///      Every notch evaporated: THE WHEEL STUCK. The arrow keys kept working (`on_navigate`'s
///      single-press arm writes `current` unconditionally and sharpens after the landing) and zooming
///      OUT unstuck it (`zoom_sharp_active` goes false) — the owner's three discriminators, all three
///      explained by this one composition.
///
/// …AND ITS SECOND FACE, which needs no block at all: below ~7 fps the paced interval is LONGER
/// than those 140 ms, so a lone notch from stillness reached the staleness deadline before its own
/// credit came due and was dropped EVEN WHEN THE NEXT FRAME WAS CACHED. Both faces are the same
/// missing rule — a bank may drop excess, never the step it owes.
///
/// THE OWNER'S RULING (08-08, option (b) REFINED): THE PROXY ADVANCE IS THE ESCAPE HATCH, NEVER THE
/// NORM. A notch whose next frame IS ready advances SHARP exactly as v0.8.174 did — the majority
/// case, because the detail prefetcher keeps the neighbours hot, and "in most cases it should be
/// truly always sharp" is his acceptance bar. ONLY a notch that would otherwise be EATEN takes the
/// proxy: it advances now — the single arrow press's own behaviour — and sharpens in place when the
/// detail lands. A multi-notch spin still paces to the sharp rate.
///
/// THE INVARIANT: while zoomed, NO wheel notch is ever silently eaten. Every notch either advances
/// sharp, advances with the proxy, or merges into a paced spin whose end may drop only EXCESS
/// banked steps — never the sole pending one.
///
/// THE DROPS THAT SURVIVE, and why neither is this defect (v1.0 merge tail, A-R2: there are TWO
/// now — this paragraph said "the one drop" and the merge had already added the second):
/// a held nav key on a platform where the key owns navigation (`support::HELD_KEY_OWNS_NAV`), and
/// C7's opt-in "Scrub waits for loaded
/// photos" bar (`scrub_wait_ready`, the THUMBNAIL tier) refuses on every gesture, and the escape
/// hatch may not open it — that setting's promise is "never land on a photo with NOTHING to show",
/// and a proxy advance there lands on exactly that. So that gate still drops a stale bank, and when
/// what it dropped was a SOLE step the caller SAYS SO ([`support::wheel_notch_dropped_line`]). It
/// is a different machine with its own never-hang escapes (folder edge, unsupported source, both
/// failure latches), and it is not what the owner reported.
///
/// A `stale` call is the LAST call of a spin: the caller applies at most the one step returned here
/// and then clears the bank — which is what "drop only the excess" means at the site.
///
/// FALSIFIER (L28): make the `stale` arm return `DropExcess` and the v0.8.174 eat is back — both
/// stuck rows in `mod scrub_wait_tests` red at once, and so does the step-level row in
/// `tipgeom_tests::keys_compare`. Delete the `pending == 1` term and every blocked spin advances on proxies,
/// which is the norm the ruling forbids (the spin row reds). Delete the `!next_ready` term and the
/// mode stops being always-sharp at all (the sharp row reds). Let the `!wait_ready` arm fall
/// through to the escape hatch and C7's own promise breaks (its row reds). Delete the `held` row
/// (v1.0 merge, F1-4) and the mac trackpad's momentum tail fights a held arrow over `current`
/// again — the held rows of `scrub_wait_tests` red, in the SAME table, which is the point of folding
/// it in here rather than zeroing the bank upstream.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum WheelStep {
    /// Take no step this tick and KEEP the bank: the paced clock is not due yet, or a live
    /// multi-notch spin is pacing to the sharp rate, or C7's thumb bar refuses.
    Bank,
    /// Advance one notch onto a frame that is already sharp. v0.8.174's behaviour, unchanged, and
    /// the case the prefetcher makes the common one.
    AdvanceSharp,
    /// THE ESCAPE HATCH: advance one notch whose next frame is NOT ready, showing what a single
    /// arrow press shows, and sharpening in place when the detail lands.
    AdvanceProxy,
    /// The bank cannot pay out at all and the caller drops the residual. The §43 eat is
    /// UNREPRESENTABLE from here — that is the point of the type.
    ///
    /// v1.0 MERGE TAIL [A-R2]: it CARRIES ITS ROUTE now. The merge gave this variant a second
    /// producer (the held row) and left one hard-coded sentence downstream naming the first, so a
    /// held-key drop wrote a line blaming a setting the user may not have on — the L30 class. The
    /// cause is data, out of the one place that knows it.
    DropExcess(support::WheelDrop),
}

pub(crate) fn wheel_step_decision(
    held: bool,       // a nav key is DOWN: held-key navigation owns `current` this tick (F1-4)
    zoom_sharp: bool, // §43 armed: zoomed + always-sharp, single view
    next_ready: bool, // the DETAIL tier's answer for the shot this notch steps onto (`detail_ready`)
    wait_ready: bool, // C7's opt-in bar: `!scrub_wait_cache || scrub_wait_ready(…)`
    pending: u32,     // |wheel_accum| — notches banked and not yet applied
    stale: bool,      // the wheel has been quiet longer than HOLD_TIMEOUT_MS: the spin is over
    credit: bool,     // one paced interval has elapsed on the drift-free clock
) -> WheelStep {
    if pending == 0 {
        return WheelStep::Bank; // nothing owed
    }
    if held {
        // ── v1.0 MERGE (F1-4): THE HELD KEY OWNS NAVIGATION, AND IT SAYS SO. ──────────────
        //
        // The mac branch's v0.9.8 fix (tester issue 3) zeroed `wheel_accum` in the TICK, one line
        // above `step_wheel_advance`, so the notch never reached this function at all: no ladder row,
        // no `wheel_notch_dropped_line`, and the v0.8.175 invariant above ("while zoomed, NO wheel
        // notch is ever silently eaten") was false on that platform without anything saying so. The
        // rule itself is right and is kept verbatim in effect — it is only moved inside the decision,
        // where the drop is REPRESENTED (`DropExcess`) and the caller's existing U15 arm names a sole
        // dropped notch in the log.
        //
        // WHY THE RULE EXISTS (v0.9.8, macOS): both nav SOURCES mutate `current` every tick with no
        // mutual exclusion — `step_scrub_advance` (held key) then `step_wheel_advance` (wheel). A
        // MacBook TRACKPAD with wheel-nav ON turns resting-finger micro-scrolls and the
        // inertial-momentum tail into live notches WHILE the arrow is held, and the wheel path —
        // running second and recomputing direction from the momentum sign — dragged `current`
        // against the held key: the browse stalled and oscillated.
        //
        // AND WHAT THE TWO PLATFORMS DO, said ONCE and correctly (v1.0 merge micro-tail, D-V3 — the
        // paragraph that stood here asserted the opposite as input physics): a held arrow plus a
        // wheel notch is REACHABLE on Windows and the notch is APPLIED there, exactly as trunk
        // `c1ff8f8` applied it; on macOS the held key owns navigation and the notch is eaten. The
        // difference is `support::HELD_KEY_OWNS_NAV` at the call site and nothing else.
        //
        // THE ROW IS PLATFORM-FREE AND THE SCOPE LIVES AT THE CALL SITE
        // (`support::HELD_KEY_OWNS_NAV`), which is the v1.0 merge TAIL's correction to itself. The
        // merge's first cut made the row unconditional and argued it was unreachable on Windows "by
        // input physics"; that was FALSE — `on_navigate_step` banks on any non-zero scroll delta with
        // no held-key term, so a held arrow plus one mouse notch reaches it, and trunk applied that
        // notch. Keeping the fn pure and the scope one caller up gets both: `scrub_wait_tests` drives
        // BOTH values of `held`, no `cfg!()` appears in any expression here, and Windows is
        // byte-identical to trunk because the call site's `&&` is a compile-time false there.
        return WheelStep::DropExcess(support::WheelDrop::Held);
    }
    if !wait_ready {
        // The one gate the escape hatch may not open (see the doc above).
        return if stale {
            WheelStep::DropExcess(support::WheelDrop::WaitBar)
        } else {
            WheelStep::Bank
        };
    }
    let sharp_miss = zoom_sharp && !next_ready;
    if stale {
        // The spin is over and exactly ONE step is owed. It is paid whether or not the pace says so:
        // a pace exists to smooth a spin, and there is no spin left to smooth. This is the arm that
        // closes BOTH faces of the eat — the blocked notch and the notch whose interval was simply
        // longer than the 140 ms staleness deadline.
        return if sharp_miss { WheelStep::AdvanceProxy } else { WheelStep::AdvanceSharp };
    }
    if !credit {
        return WheelStep::Bank; // the drift-free clock owns this tick
    }
    if sharp_miss {
        // AT THE NOTCH, not after the timeout: a SOLE pending notch is the stuck-risk case, so it
        // takes the escape hatch now and feels like the keypress it is. A live spin (more than one
        // notch banked) keeps pacing to the sharp rate exactly as v0.8.174 did — this single term
        // is the whole of the ruling's "escape hatch, never the norm".
        return if pending == 1 { WheelStep::AdvanceProxy } else { WheelStep::Bank };
    }
    WheelStep::AdvanceSharp
}


/// R4 (1 November safety round): the browse gestures a folder CHANGE ends. `apply_scan` calls it on
/// an actual change only (`!scan_same_folder`), ahead of this tick's `step_wheel_advance`, so a
/// notch banked in the folder being left can no longer move the new one off its landing photo. A
/// same-folder landing (the photo-first promotion, a re-sort, a post-op rescan) keeps all three.
/// - `held_dir` → 0: a key still down simply restarts, as a tap, on its next OS repeat (no
///   fresh-press latch; not in scope). `scrubbing` is `ViewReset::reset_for_swap`'s.
/// - `wheel_accum` → 0: the banked notches.
/// - `wheel_advance` → `now`: the wheel's pace credit, as the `Bank` arm drops it, so the new
///   folder's first notches do not burst on the old spin's credit. The held key's `last_advance`
///   needs no reset: it is re-stamped whenever a scrub arms (N10), and `wheel_at` by every notch.
pub(crate) fn end_gestures_on_folder_change(
    now: Instant,
    held_dir: &RefCell<i32>,
    wheel_accum: &Cell<i32>,
    wheel_advance: &RefCell<Instant>,
) {
    *held_dir.borrow_mut() = 0;
    wheel_accum.set(0);
    *wheel_advance.borrow_mut() = now;
}

/// Source captions use the already classified Shot. No disk reads or reclassification here.
/// Refresh independently of the numeric cursor: hydration can change kind/has_jpg in place.
pub(crate) fn sync_current_source_labels(app: &MainWindow, shot: Option<&Shot>) {
    let raw = shot.is_some_and(|s| s.has_raw);
    let finished = shot.is_some_and(|s| s.has_jpg);
    let format = shot.and_then(Shot::finished_format);
    let label = if finished { format.as_deref().unwrap_or_else(|| i18n::tr("Image")) } else { i18n::tr("Image") };
    if app.get_cur_has_raw() != raw {
        app.set_cur_has_raw(raw);
    }
    if app.get_cur_has_finished() != finished {
        app.set_cur_has_finished(finished);
    }
    if app.get_cur_finished_format().as_str() != label {
        app.set_cur_finished_format(label.into());
    }
}

/// 8c) zoom vs SOURCE pixels for the focus-check badge (100% = true 1:1). Measured against the source
/// long-side (cached header probe), not the displayed texture (ROI/detail_cap caps that below source).
/// G1: the `shown_dims` fallback is only honest while the stage holds the CURRENT shot's real frame
/// (`photo-ready`) — otherwise the % would describe the previous shot / a 256px thumb stand-in, so the
/// badge shows "—" (zoom-pct-valid=false) until c's own dims are known.
/// v1.0.0-rc TAIL 3 (verifier R2): MAY THE ZOOM CHIP SPEAK FOR THIS SHOT? — extracted as a pure
/// function so a row can drive it, which is the whole reason R2 could ship.
///
/// The chip prints a percentage against the SOURCE's width. `src_known` is the honest answer from
/// the header probe; when it is missing the chip may still speak, but only if the frame on screen
/// IS the source (`frame_is_source`, and the photo actually ready) and the shot HAS a finished
/// picture whose header simply has not arrived yet — which is what `has_finished` means and why
/// v0.8.119 (O33) made a RAW-only shot claim NOTHING rather than measure its ~1600 px embedded
/// preview as if it were the photograph.
///
/// A PASSENGER IS A RAW-ONLY SHOT HERE. The caller feeds `shot.has_jpg`, not `shot.jpg.is_some()`:
/// with a passenger the probe correctly returns `None` and the presented texture is the RAW's
/// preview, so `true` here lit "Focus 1:1" over a frame nowhere near 1:1 — O33 re-opened for
/// exactly the shot its own comment says must claim nothing.
pub(crate) fn zoom_pct_valid(
    src_known: bool,
    has_finished: bool,
    photo_ready: bool,
    frame_is_source: bool,
) -> bool {
    src_known || (has_finished && photo_ready && frame_is_source)
}


/// Lane Z (glass trial, 13 November 2026): DOES THE FRAME ON SCREEN CARRY THE PHOTOGRAPH'S OWN
/// RESOLUTION? Long sides, so orientation cannot matter. The slack is `ROI_EPS` (0.4 %), the
/// tolerance within which the tile path already counts a frame as covering what it was asked for: an
/// embedded preview a few pixels short of the developed crop (a camera framing its JPEG preview a
/// little inside the RAW's default crop) still carries the photograph; a ~1600 px preview of a 6000 px
/// RAW does not.
pub(crate) fn frame_carries_source(shown_long: u32, src_long: u32) -> bool {
    shown_long > 0 && src_long > 0 && shown_long as f32 >= src_long as f32 * (1.0 - crate::ROI_EPS)
}

#[cfg(test)]
#[path = "navigation_tests.rs"]
mod tests;
