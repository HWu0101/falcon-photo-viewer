//! A/B Compare, its wheel and pin state, and the two halves' frame publication.
//! `wire` installs the callbacks and `frame` runs the seven original compare positions.
//!
//! Readable by others: `compare`, the half indices/records, `nav_kind`, the wheel accumulator,
//! and the pin pulse and hint are shared with startup, open, marks, navigation and rendering.
//! `Shared::mirror_compare_for_detail` publishes `compare_atomic` for workers. `Shared::compare_navigation_allowed`
//! and `Shared::refuse_compare_navigation` give the strip and navigation the existing pin gate.
//! Folder opening captures `State::scan_reset_command` during setup.
//! Navigation submits an existing intent through Shared, or captures its action during setup.
//! Navigation also reads `NavKind`, `ShowShot` and `show_shot` (and reports steps through the
//! `NavigationKindWriter` trait), the stage's display step reads `HalfFrame`, the landing, marks and
//! photo opening read `compare_cull_target`, and marks read `compare_cull_blocked`.
use crate::folder_grid::feed_visible_thumb;
use crate::navigation::{effective_scrub_fps, frame_carries_source, scrub_wait_ready};

use std::cell::OnceCell;

use crate::*;

type NavAllowed = dyn Fn() -> bool;
type RefuseNav = dyn Fn();

pub(crate) struct State {
    pub(crate) compare: Rc<Cell<bool>>,
    pub(crate) cmp_a_idx: Rc<Cell<usize>>,
    pub(crate) cmp_b_idx: Rc<Cell<usize>>,
    pub(crate) cmp_half_a: Rc<Cell<HalfFrame>>,
    pub(crate) cmp_half_b: Rc<Cell<HalfFrame>>,
    pub(crate) nav_kind: Rc<Cell<NavKind>>,
    pub(crate) cmp_wheel_accum: Rc<Cell<i32>>,
    cmp_wheel_at: Rc<RefCell<Instant>>,
    cmp_wheel_adv: Rc<RefCell<Instant>>,
    pub(crate) cmp_pin_pulse: Rc<Cell<i32>>,
    pub(crate) cmp_bothpin_hint: Rc<Cell<i32>>,
    cmp_pin_toast_at: Rc<RefCell<Option<Instant>>>,
    pub(crate) compare_atomic: Arc<AtomicBool>,
    gates: OnceCell<Gates>,
    local: Local,
}

struct Gates {
    nav_allowed: Rc<NavAllowed>,
    refuse_nav: Rc<RefuseNav>,
}

struct Local {
    cmp_bothpin_was: Rc<Cell<bool>>,
}

impl State {
    pub(crate) fn scan_reset_command(&self) -> impl Fn() + 'static {
        let cmp_half_a = self.cmp_half_a.clone();
        let cmp_half_b = self.cmp_half_b.clone();
        let cmp_wheel_accum = self.cmp_wheel_accum.clone();
        let nav_kind = self.nav_kind.clone();
        move || {
            cmp_half_a.set(HalfFrame::default());
            cmp_half_b.set(HalfFrame::default());
            cmp_wheel_accum.set(0); // banked compare-wheel notches are per-folder
            nav_kind.set(NavKind::Absolute);
        }
    }

    pub(crate) fn navigation_kind_command(&self) -> impl Fn(NavKind) + 'static {
        let nav_kind = self.nav_kind.clone();
        move |kind| write_navigation_kind(&nav_kind, kind)
    }

    pub(crate) fn new() -> Self {
        // A|B compare mode (A = current, B = the next shot, fed from the fast cache each tick).
        let compare = Rc::new(Cell::new(false));
        // Compare: A and B are INDEPENDENT indices, each feeding its own half-image + badges + aspect.
        // `current` mirrors the ACTIVE half (cmp-focus) so rating/flag/EXIF target it; the tick writes
        // current back to the active half's index, so navigating moves the active half. The 1:1 zoom is
        // sized from each half's SOURCE dims (roi_src probe), so no displayed-dims cache is needed.
        let cmp_a_idx = Rc::new(Cell::new(0usize));
        let cmp_b_idx = Rc::new(Cell::new(0usize));
        // v0.8.125 (C1 / design-sweep O1): what each compare half is ACTUALLY showing (`HalfFrame`).
        // Written by step_compare_feed; read by the CULL GATE below and by the compare zoom readout,
        // so "are these pixels this shot's?" is answered once, from the record the pixels were drawn
        // from — not from a UI property that lags the truth by up to a tick.
        let cmp_half_a = Rc::new(Cell::new(HalfFrame::default()));
        let cmp_half_b = Rc::new(Cell::new(HalfFrame::default()));
        // v0.8.126 (R5 / audit N13+N21): WHAT KIND of move the last `current` write was. Every
        // navigation invoker tags it; `step_compare_retarget` consumes it and resets to `Absolute`, so
        // a future invoker that forgets to tag degrades to the choke-point behaviour. See `NavKind`.
        let nav_kind = Rc::new(Cell::new(NavKind::Absolute));
        // v0.8.126 (R6b / audit N9+N15): the COMPARE wheel's banked notches + its clocks, the same
        // three cells the single view's wheel has had since the phantom-scroll fix. `on_compare_browse`
        // only accumulates now; `step_compare_browse_advance` applies them, gated and paced.
        let cmp_wheel_accum = Rc::new(Cell::new(0i32));
        let cmp_wheel_at = Rc::new(RefCell::new(Instant::now()));
        let cmp_wheel_adv = Rc::new(RefCell::new(Instant::now()));
        // v0.8.126 (judge-first d / audit N25): the both-pinned refusal's VISUALLY-ANCHORED half. The
        // toast lands in the top-right corner, 400+ px from the two pin dots it is about, and a repeat
        // press inside the 1.5 s rate limit produced nothing at all - so the conclusion available to a
        // photographer was "the arrow keys are broken in compare". This frame counter pulses BOTH pin
        // labels' borders, which is where the eyes already are.
        let cmp_pin_pulse = Rc::new(Cell::new(0i32));
        // v0.8.126 (judge-first e / audit N26): the bothpin caption is a LINGER, not a permanent
        // fixture. Bothpin is the drag-to-compare entry's default, so an instructional sentence sat
        // over the two photographs indefinitely in the mode whose purpose is looking at them. It shows
        // on entry into the state and again on every refusal - the two moments it explains something.
        let cmp_bothpin_hint = Rc::new(Cell::new(0i32));
        let cmp_bothpin_was = Rc::new(Cell::new(false));
        // v0.8.125 (C4 / design-sweep Y40): the rate-limit clock for the both-halves-pinned navigation
        // refusal — the cull gate's idiom, so a held arrow key cannot spray the same sentence.
        let cmp_pin_toast_at: Rc<RefCell<Option<Instant>>> = Rc::new(RefCell::new(None));
        // G2: compare-mode mirror for the detail worker's jump-away abandon (compare halves sit at
        // arbitrary distances from `current`, so the distance rule must be suspended there). Stored
        // by the tick each frame; read-only in the worker.
        let compare_atomic = Arc::new(AtomicBool::new(false));

        Self {
            compare, cmp_a_idx, cmp_b_idx, cmp_half_a, cmp_half_b, nav_kind, cmp_wheel_accum,
            cmp_wheel_at, cmp_wheel_adv, cmp_pin_pulse, cmp_bothpin_hint, cmp_pin_toast_at,
            compare_atomic, gates: OnceCell::new(),
            local: Local { cmp_bothpin_was },
        }
    }

    pub(crate) fn bind_navigation(
        &self, app: &MainWindow, toast_counts_unread: &Rc<Cell<bool>>, toast_left: &Rc<Cell<i32>>,
    ) -> (Rc<NavAllowed>, Rc<RefuseNav>) {
        let compare = &self.compare;
        let cmp_pin_toast_at = &self.cmp_pin_toast_at;
        let cmp_pin_pulse = &self.cmp_pin_pulse;
        let cmp_bothpin_hint = &self.cmp_bothpin_hint;

        // ── v0.8.126 (R4 + judge-first l / audit N3+N11+N16+N25): MAY NAVIGATION MOVE ANYTHING? ──
        //
        // C4 made the pin a hold by letting every navigation write `current` and undoing it at the top
        // of the next tick. Two things follow from that shape and both are defects. (1) The OS auto-
        // repeat re-enters `on_navigate` ~30 times a second and its tap branch is ITSELF a `current`
        // writer, so the revert and the re-write fought for as long as the key was held: the filmstrip
        // and grid highlights and the fast-prefetch centre oscillated by one cell every frame while the
        // app was telling the user nothing could move. (2) `prime_jump` has already fired its three
        // side effects — `nav_dir`, the `cur_atomic` store and a FRONT-PUSHED costly decode (~1 s on
        // the HEIC lane) — before the tick can refuse, so repeat-clicking a filmstrip against two pins
        // burned the decode pool on frames nobody would ever see.
        //
        // So the question is asked BEFORE the write, by the invokers that can ask it. The tick's helper
        // stays as the belt for anything that still slips through (the dev hooks, a future invoker).
        // Non-navigation `current` movers — cull undo/redo, next-unrated — deliberately do NOT consult
        // this: they are "show me the result" actions and get their own treatment (see `on_undo`).
        let nav_allowed: Rc<dyn Fn() -> bool> = {
            let compare = compare.clone();
            let awz = app.as_weak();
            Rc::new(move || {
                if !compare.get() {
                    return true;
                }
                awz.upgrade().is_none_or(|a| {
                    unpinned_target(a.get_pin_a(), a.get_pin_b()) != PinTarget::NoneFree
                })
            })
        };
        // THE refusal. Transient, rate-limited, never a logged NotifEntry (v0.8.121 F8) — plus the
        // visually-anchored half N25 asked for: the toast card is window-rooted at the top RIGHT while
        // the pins, the caption and both photographs are at the top centre and on the stage, so the
        // explanation appeared outside the field of attention. The border pulse fires on EVERY press;
        // only the sentence is rate-limited.
        let refuse_nav: Rc<dyn Fn()> = {
            let awz = app.as_weak();
            let tcu = toast_counts_unread.clone();
            let tleft = toast_left.clone();
            let at = cmp_pin_toast_at.clone();
            let pulse = cmp_pin_pulse.clone();
            let hint = cmp_bothpin_hint.clone();
            Rc::new(move || {
                pulse.set(CMP_PIN_PULSE_FRAMES);
                hint.set(CMP_BOTHPIN_HINT_FRAMES); // re-show the sentence that explains this state
                let now = Instant::now();
                let recent = at.borrow().is_some_and(|t| {
                    now.duration_since(t) < Duration::from_millis(support::REFUSAL_TOAST_GAP_MS)
                });
                if !recent {
                    *at.borrow_mut() = Some(now);
                    log_event("compare navigation refused: both halves pinned");
                    if let Some(a) = awz.upgrade() {
                        show_transient_toast(
                            &a,
                            &tcu,
                            &tleft,
                            i18n::tr("Both halves are pinned — unpin one to move it."),
                            10_000,
                        );
                    }
                }
            })
        };

        assert!(self.gates.set(Gates {
            nav_allowed: nav_allowed.clone(),
            refuse_nav: refuse_nav.clone(),
        }).is_ok());
        (nav_allowed, refuse_nav)
    }
}

fn write_navigation_kind(cell: &Cell<NavKind>, kind: NavKind) {
    cell.set(kind);
}

/// Report a relative navigation request and whether it actually moved a photo.
pub(crate) trait NavigationKindWriter {
    fn relative_step(&self, direction: i64, moved: bool, source: &str);
}

impl NavigationKindWriter for Shared {
    fn relative_step(&self, direction: i64, moved: bool, source: &str) {
        write_navigation_kind(&self.comparison.nav_kind, NavKind::Relative);
        if moved {
            let source = if self.comparison.compare.get() { "Compare" } else { source };
            self.navigation.preview_priority.note_step(direction, source, self.photo_bar_behind_target());
        }
    }
}

#[cfg(test)]
impl NavigationKindWriter for Cell<NavKind> {
    fn relative_step(&self, _direction: i64, _moved: bool, _source: &str) {
        write_navigation_kind(self, NavKind::Relative);
    }
}

impl Shared {
    pub(crate) fn mirror_compare_for_detail(&self) {
        self.comparison.compare_atomic.store(self.comparison.compare.get(), Ordering::Relaxed);
    }

    fn note_compare_jump(&self, reason: &str) {
        write_navigation_kind(&self.comparison.nav_kind, NavKind::Absolute);
        self.navigation.preview_priority.resume_bar_pace(reason);
    }

    pub(crate) fn compare_navigation_allowed(&self) -> bool {
        (self.comparison.gates.get().unwrap().nav_allowed)()
    }

    pub(crate) fn refuse_compare_navigation(&self) {
        (self.comparison.gates.get().unwrap().refuse_nav)();
    }
}

pub(crate) fn wire(app: &MainWindow, shared: &Shared) {

    {
        let toggle_compare = shared.clone();
        let awz = app.as_weak();
        let photo_gate = app.as_weak();
        app.on_toggle_compare(move || {
            let compare_tc = &toggle_compare.comparison.compare;
            let len_tc = &toggle_compare.photos.len;
            let cur_tc = &toggle_compare.photos.current;
            let cmp_a_tc = &toggle_compare.comparison.cmp_a_idx;
            let cmp_b_tc = &toggle_compare.comparison.cmp_b_idx;
            let ff_tc = || toggle_compare.follow_filmstrip();
            let nav_tc = || toggle_compare.note_navigation();
            if photo_gate.upgrade().is_some_and(|a| a.get_opening_photo()) { return; }
            // Compare needs a neighbour; ignore (and force off) with fewer than 2 shots.
            let len = len_tc.load(Ordering::Relaxed);
            if len < 2 {
                compare_tc.set(false);
                if let Some(a) = awz.upgrade() {
                    a.set_compare(false);
                }
                return;
            }
            let on = !compare_tc.get();
            compare_tc.set(on);
            if on {
                // A = the shot we entered on; B = the next (or previous at the end). current → A.
                let c = *cur_tc.borrow();
                cmp_a_tc.set(c);
                cmp_b_tc.set(if c + 1 < len { c + 1 } else { c.saturating_sub(1) });
            } else {
                // v0.8.126 (judge-first g / the gatecore question): leaving compare returns to the
                // FOCUSED half, not always to A. C4 made B the half navigation moves and
                // auto-focuses, so browsing twenty shots in compare and pressing `c` teleported the
                // photographer back to the shot he entered on — the judgement target is the half
                // wearing the accent border, and that is where the single view should resume.
                let foc_b = awz.upgrade().is_some_and(|a| a.get_cmp_focus() == 1);
                let back = if foc_b { cmp_b_tc.get() } else { cmp_a_tc.get() };
                *cur_tc.borrow_mut() = back.min(len - 1);
                toggle_compare.note_compare_jump("view switch"); // an exit names its destination
                nav_tc();
                ff_tc();
            }
            if let Some(a) = awz.upgrade() {
                a.set_compare(on);
                if on {
                    a.set_cmp_focus(0); // A active on entry
                    a.set_pin_a(true); // A pinned, B free, wheel browses → default flips B
                    a.set_pin_b(false);
                    a.set_cmp_wheel(0); // Browse
                }
                a.set_zoom(1.0); // enter/leave compare at fit
                a.set_pan_x(0.0);
                a.set_pan_y(0.0);
                a.set_cmp_pan_fx(0.0);
                a.set_cmp_pan_fy(0.0);
            }
        });
    }
    // Zoom BOTH compare halves to true 1:1 (one source pixel ≈ one screen pixel), sized to the ACTIVE
    // half's native pixels — the GUI "1:1" button + click-on-active. Mirrors the single-view focus math.
    {
        let compare_one_to_one = shared.clone();
        // v0.8.121 (Round-B fix F8 = audit A12): the refusal is TRANSIENT — audible, never logged
        // and never counted (see show_transient_toast), the rule this file states for every other
        // refusal. As a persisted NotifEntry each repeated click minted an identical permanent row
        // and one unread on the bell, so "something went wrong" and "you pressed a key that does not
        // apply here" became the same signal.
        let oto_toast_at: RefCell<Option<Instant>> = RefCell::new(None); // rate limit, the cull-gate idiom
        let awz = app.as_weak();
        app.on_compare_one_to_one(move || {
            let input = Instant::now();
            let compare_oto = &compare_one_to_one.comparison.compare;
            let aidx_oto = &compare_one_to_one.comparison.cmp_a_idx;
            let bidx_oto = &compare_one_to_one.comparison.cmp_b_idx;
            let roi_oto = &compare_one_to_one.render.cells.roi; // v0.8.31 (§64): roi_src source-dim memo via RoiZoom
            let shots_oto = &compare_one_to_one.photos.shots;
            let rot_oto = &compare_one_to_one.photos.rot; // v0.8.0: roi_src/source dims are UNORIENTED — swap w/h for odd turns
            let tcu_oto = &compare_one_to_one.notices.toast_counts_unread;
            let toast_left_oto = &compare_one_to_one.notices.toast_left;
            if !compare_oto.get() {
                return;
            }
            if let Some(a) = awz.upgrade() {
                roi_oto.clear_click();
                let sw = a.get_stage_w();
                let sh = a.get_stage_h();
                let active_b = a.get_cmp_focus() == 1;
                // Each half fits in its OWN aspect → size 1:1 from the ACTIVE half's box + source.
                let registered = if active_b { a.get_cmp_zoom_aspect_b() } else { a.get_cmp_zoom_aspect_a() };
                let aspect = if registered > 0.0 { registered }
                    else if active_b { a.get_cmp_aspect_b() } else { a.get_cmp_aspect_a() };
                let hw = ((sw - 2.0) / 2.0).max(1.0); // one compare half (2 px centre gap)
                let wb = (hw / sh.max(1.0)) < aspect;
                let bw = if wb { hw } else { sh * aspect }; // fit width in the half box
                // 1:1 = one SOURCE pixel ≈ one screen pixel — use the source long-side (cached header
                // probe / on-demand probe), NOT the displayed texture (detail_cap/ROI caps it below
                // source), so "1:1" on a > detail_cap image truly hits source res. Keyed by the active
                // half's index, so no stale-dims guard is needed (source dims are per-index, not per-tex).
                let idx = if active_b { bidx_oto.get() } else { aidx_oto.get() };
                // v0.8.0: `roi_src` + `source_dimensions` are UNORIENTED file-header dims, but `bw`
                // derives from the ORIENTED per-half aspect — for an odd-turns shot the displayed
                // WIDTH maps to the source HEIGHT, so pick the ORIENTED source width (mirrors the
                // single-view focus math + `step_zoom_pct`). The insert keeps the raw (unoriented) `d`.
                let eff = rot_oto.effective(idx);
                let native_w = {
                    let cached = roi_oto
                        .src
                        .borrow()
                        .get(&idx)
                        .map(|&(w, h)| if eff & 1 == 1 { h } else { w })
                        .filter(|&w| w > 0);
                    cached
                        .or_else(|| {
                            let d = shots_oto.lock().unwrap_or_else(|e| e.into_inner()).get(idx).and_then(source_dimensions);
                            if let Some(d) = d {
                                window_render::record_source_dims(roi_oto, idx, d);
                            }
                            d.map(|(w, h)| if eff & 1 == 1 { h } else { w })
                        })
                        .unwrap_or(0) as f32
                };
                let sf = a.window().scale_factor();
                if bw > 0.0 && sf > 0.0 && native_w > 0.0 {
                    let z = (native_w / (bw * sf)).clamp(1.0, MAX_ZOOM);
                    let changed = z != a.get_zoom();
                    if changed { crate::zoom_trace::input(&a, idx, false, input); }
                    a.set_zoom(z);
                    a.set_pan_x(0.0);
                    a.set_pan_y(0.0);
                    a.set_cmp_pan_fx(0.0); // 1:1 recentres both halves (#7)
                    a.set_cmp_pan_fy(0.0);
                    if changed {
                        roi_oto.remember_click(&a, input, compare_one_to_one.folder_opening.generation().load(Ordering::Relaxed),
                            [aidx_oto.get(), bidx_oto.get()], rot_oto);
                    }
                } else if native_w <= 0.0 {
                    // v0.8.119 (design-sweep O33): the RAW-only case. `source_dimensions` reads
                    // `shot.jpg`, which is None for a RAW-only shot, so `native_w` is 0 and this
                    // whole body was skipped — the compare bar's "1:1" chip, the marquee control of
                    // the surface built for focus checks, did NOTHING with no feedback at all, on
                    // every machine. This is the app's own audible-refusal rule (the F2 delete
                    // refusal and the cull gate's "Still loading — press again"), rate-limited the
                    // same way so a repeated click can't spam the events centre.
                    // Deliberately an ANNOTATED refusal rather than a disabled chip: the only
                    // tick-side predicate available without file I/O is "are the dims cached yet",
                    // which would grey the button on ordinary JPEG pairs before the prefetch lands.
                    // The chip's LIT state and its 1.5x toggle threshold stay untouched — that is
                    // the Round C compare-1:1 predicate, not this round's minimal-honesty fix.
                    //
                    // v0.8.121 (Round-B fix F3c = audit Y12): the sentence STATES ONLY WHAT THIS
                    // STATE PROVES. `native_w == 0` collapses two different facts — a RAW-only shot
                    // (source_dimensions reads `shot.jpg`, which is None there) and a finished file
                    // whose header could not be read right now (mid-copy, a sharing violation, a
                    // dehydrated OneDrive placeholder, an unsupported source kind). The old copy —
                    // and its log line — asserted the first over a photo that is not a RAW and does
                    // have a finished file. Two arms, two sentences, the Y67 shape.
                    let now = Instant::now();
                    let recent = oto_toast_at.borrow().is_some_and(|t| {
                        now.duration_since(t) < Duration::from_millis(support::REFUSAL_TOAST_GAP_MS)
                    });
                    if !recent {
                        *oto_toast_at.borrow_mut() = Some(now);
                        let raw_only = shots_oto
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .get(idx)
                            // v1.0.0-rc TAIL 3 (verifier Y7): `!has_jpg` — a passenger shot IS
                            // RAW-only as far as the picture goes, so it deserves the RAW-only
                            // sentence and not "header unreadable", which describes a file nobody
                            // tried to read. Same one-term fix as R2, on the log line R2's own
                            // decision produces.
                            .is_some_and(|s| !s.has_jpg);
                        log_event(if raw_only {
                            "compare 1:1 refused: source dimensions unavailable (RAW-only shot)"
                        } else {
                            "compare 1:1 refused: source dimensions unavailable (header unreadable)"
                        });
                        show_transient_toast(
                            &a,
                            tcu_oto,
                            toast_left_oto,
                            if raw_only {
                                i18n::tr("1:1 needs this photo's true size — this RAW has no finished file to measure, so only its embedded preview is on screen.")
                            } else {
                                i18n::tr("1:1 needs this photo's true size, which isn't known yet.")
                            },
                            10_000,
                        );
                    }
                }
            }
        });
    }
    // Wheel browse: advance the UNPINNED half(s) by ±1. none pinned → both move; one pinned → the
    // other. Focus follows the lone unpinned half so rating/EXIF track what you're flipping;
    // `current` mirrors the focused half's new index.
    //
    // v0.8.126 (R6b / audit N9+N15+N27+N39): this handler is a TRIVIAL ACCUMULATOR now — the exact
    // shape `on_navigate_step` has had since the phantom-scroll fix. The pin predicate, the
    // per-half readiness gate and the drift-free pacing all live in
    // `comparison::step_compare_browse_advance`. Two reasons, and the second is the load-bearing one:
    // C7's "one setting, both gestures" was false the moment you entered compare, because this
    // path never consulted `scrub_wait_ready`; and an early-return gate HERE would have EATEN the
    // notch, since an event callback with no accumulator cannot bank a refusal. Banking is the
    // whole difference between "wait for the frame" and "that spin did nothing".
    {
        let compare_browse = shared.clone();
        app.on_compare_browse(move |dir| {
            let compare_ca = &compare_browse.comparison.compare;
            let accum_ca = &compare_browse.comparison.cmp_wheel_accum;
            let at_ca = &compare_browse.comparison.cmp_wheel_at;
            if !compare_ca.get() {
                return;
            }
            if dir == 0 {
                return; // v0.8.127: 0 = not a navigation — see `on_navigate_step`'s twin
            }
            let d = if dir >= 0 { 1 } else { -1 };
            accum_ca.set((accum_ca.get() + d).clamp(-WHEEL_ACCUM_MAX, WHEEL_ACCUM_MAX));
            *at_ca.borrow_mut() = Instant::now();
        });
    }
    // Toggle the pin on a compare half (0 A / 1 B). The wheel browses only unpinned halves; both
    // pinned ⇒ the wheel zooms (handled by `wheel-eff` in the UI).
    {
        let compare_toggle_pin = shared.clone();
        let awz = app.as_weak();
        app.on_compare_toggle_pin(move |half| {
            let compare_tp = &compare_toggle_pin.comparison.compare;
            if !compare_tp.get() {
                return;
            }
            if let Some(a) = awz.upgrade() {
                if half == 1 {
                    a.set_pin_b(!a.get_pin_b());
                } else {
                    a.set_pin_a(!a.get_pin_a());
                }
            }
        });
    }
    // Make a half active (the rating/flag target). current jumps to that half's index so the EXIF
    // panel, rating stars, and cull shortcuts all act on it; the tick keeps active-idx == current.
    {
        let compare_set_active = shared.clone();
        let awz = app.as_weak();
        app.on_compare_set_active(move |half| {
            let compare_sa = &compare_set_active.comparison.compare;
            let cmp_a_sa = &compare_set_active.comparison.cmp_a_idx;
            let cmp_b_sa = &compare_set_active.comparison.cmp_b_idx;
            let cur_sa = &compare_set_active.photos.current;
            let len_sa = &compare_set_active.photos.len;
            let ff_sa = || compare_set_active.follow_filmstrip();
            let nav_sa = || compare_set_active.note_navigation();
            if !compare_sa.get() {
                return;
            }
            let len = len_sa.load(Ordering::Relaxed);
            if len == 0 {
                return;
            }
            if let Some(a) = awz.upgrade() {
                a.set_cmp_focus(half);
            }
            let idx = if half == 1 { cmp_b_sa.get() } else { cmp_a_sa.get() };
            compare_set_active.note_compare_jump("jump"); // the focus swap names the half's own index
            nav_sa();
            *cur_sa.borrow_mut() = idx.min(len - 1);
            ff_sa();
        });
    }
    // Selection → compare: send a shot to half A (0) or B (1) and enter compare. Driven by the
    // Selection panel's right-click menu + drag-to-zone. Keeps the OTHER half valid and distinct;
    // pins the assigned half so an explicit pick isn't lost to a later wheel-browse.
    {
        let sel_to_compare = shared.clone();
        let awz = app.as_weak();
        let photo_gate = app.as_weak();
        app.on_sel_to_compare(move |idx, half| {
            let compare_sc = &sel_to_compare.comparison.compare;
            let len_sc = &sel_to_compare.photos.len;
            let cmp_a_sc = &sel_to_compare.comparison.cmp_a_idx;
            let cmp_b_sc = &sel_to_compare.comparison.cmp_b_idx;
            let cur_sc = &sel_to_compare.photos.current;
            let ff_sc = || sel_to_compare.follow_filmstrip();
            let nav_sc = || sel_to_compare.note_navigation();
            if photo_gate.upgrade().is_some_and(|a| a.get_opening_photo()) { return; }
            // v0.8.34 (C2 belt-and-suspenders): a stale menu index can't reassign compare while a modal is
            // open (the drag paths never fire under a modal, so this only blocks the swap-stale bug case).
            if let Some(a) = awz.upgrade() {
                if a.get_modal_open() {
                    return;
                }
            }
            let len = len_sc.load(Ordering::Relaxed);
            if len < 2 {
                return;
            }
            let idx = (idx.max(0) as usize).min(len - 1);
            let was_on = compare_sc.get();
            // Fix round 2 (`CS-66`, the owner's choice: "a, the next photo"): with Compare closed the
            // other half is the next photo, never a position an earlier Compare left behind.
            let (a, b) = support::compare_halves_after_send(was_on, half, idx, len, (cmp_a_sc.get(), cmp_b_sc.get()));
            cmp_a_sc.set(a);
            cmp_b_sc.set(b);
            compare_sc.set(true);
            sel_to_compare.note_compare_jump("jump"); // a drop or menu pick names its shot
            nav_sc();
            *cur_sc.borrow_mut() = idx; // current mirrors the assigned (now-focused) half
            ff_sc();
            if let Some(a) = awz.upgrade() {
                a.set_compare(true);
                a.set_cmp_focus(half);
                if half == 0 {
                    a.set_pin_a(true);
                } else {
                    a.set_pin_b(true);
                }
                if !was_on {
                    // fresh entry: both halves are deliberately chosen → pin both (wheel zooms), fit view
                    a.set_pin_a(true);
                    a.set_pin_b(true);
                    a.set_cmp_wheel(1);
                    a.set_zoom(1.0);
                    a.set_pan_x(0.0);
                    a.set_pan_y(0.0);
                    a.set_cmp_pan_fx(0.0);
                    a.set_cmp_pan_fy(0.0);
                }
                a.set_cmp_a_idx(cmp_a_sc.get() as i32);
                a.set_cmp_b_idx(cmp_b_sc.get() as i32);
            }
        });
    }
}

pub(crate) enum Step<'a> {
    RetargetBefore { len: usize },
    Browse {
        now: Instant, len: usize, gen_now: u64, shots_now: &'a [Shot], limits: support::EfficiencyLimits,
    },
    RetargetAfter { len: usize },
    Reclamp,
    Feed { view: window_state::View<'a>, detail_t: &'a DetailTier, detail_cap_t: &'a Cell<u32> },
    Zoom {
        view: window_state::View<'a>, detail_t: &'a DetailTier, detail_cap_t: &'a Cell<u32>,
        dims_req_tx_t: &'a Sender<(usize, u64)>,
    },
    Linger,
}

pub(crate) fn frame(frame: &Frame<'_>, step: Step<'_>) {
    match step {
        Step::RetargetBefore { len } => retarget_before(frame, len),
        Step::Browse { now, len, gen_now, shots_now, limits } =>
            browse(frame, now, len, gen_now, shots_now, limits),
        Step::RetargetAfter { len } => retarget_after(frame, len),
        Step::Reclamp => reclamp(frame),
        Step::Feed { view, detail_t, detail_cap_t } => feed(frame, view, detail_t, detail_cap_t),
        Step::Zoom { view, detail_t, detail_cap_t, dims_req_tx_t } =>
            zoom(frame, view, detail_t, detail_cap_t, dims_req_tx_t),
        Step::Linger => linger(frame),
    }
}

fn retarget_before(frame: &Frame<'_>, len: usize) {
    let app = frame.app;
    let cur_t = &frame.shared.photos.current;
    let compare_t = &frame.shared.comparison.compare;
    let cmp_a_idx_t = &frame.shared.comparison.cmp_a_idx;
    let cmp_b_idx_t = &frame.shared.comparison.cmp_b_idx;
    let nav_kind_t = &frame.shared.comparison.nav_kind;
    let refuse_nav_t = &frame.shared.comparison.gates.get().unwrap().refuse_nav; // v0.8.126 (R4): ONE refusal body, three call sites

    // 1-cmp) v0.8.125 (C4 / design-sweep Y40): THE `current` → compare-half assignment. It runs
    // HERE, ahead of every other step, because every navigation invoker in the app moves
    // exactly one thing — `current` — and a pinned half must be honoured before anything at
    // all reads it.
    //
    // v0.8.126 (R4 / audit N3+N16+N32): the "no step below ever sees the wrong index" claim was
    // FALSE, and the doc that made it was the finding. `step_scrub_advance` and
    // `step_wheel_advance` write `current` further down the same tick, and the re-read at step
    // 4c feeds display, filmstrip, prefetch and the cull chrome from there — so with both
    // halves pinned a held arrow reverted and re-advanced once per tick for as long as it was
    // held, chattering the highlights and rebuilding ~30 filmstrip rows a frame while the app
    // said nothing could move. The helper is therefore invoked AGAIN after those two steps
    // (it is idempotent), and `on_navigate` refuses at the source so the fight never starts.
    if step_compare_retarget(
        app, cur_t, compare_t, cmp_a_idx_t, cmp_b_idx_t, nav_kind_t, len,
    ) {
        // v0.8.126 (R4): ONE refusal body, shared with `on_navigate` and the two jump
        // invokers — transient, rate-limited, plus the pin-label pulse that puts the answer
        // where the eyes are. This call site is the BELT now: the invokers that can ask
        // beforehand do, so reaching here means something wrote `current` without asking
        // (a dev hook, or an invoker that does not exist yet).
        refuse_nav_t();
    }
}

fn browse(frame: &Frame<'_>, now: Instant, len: usize, gen_now: u64, shots_now: &[Shot], limits: support::EfficiencyLimits) {
    let app = frame.app;
    let cur_t = &frame.shared.photos.current;
    let compare_t = &frame.shared.comparison.compare;
    let cmp_a_idx_t = &frame.shared.comparison.cmp_a_idx;
    let cmp_b_idx_t = &frame.shared.comparison.cmp_b_idx;
    let nav_kind_t = &frame.shared.comparison.nav_kind;
    let cmp_wacc_t = &frame.shared.comparison.cmp_wheel_accum;
    let cmp_wat_t = &frame.shared.comparison.cmp_wheel_at;
    let cmp_wadv_t = &frame.shared.comparison.cmp_wheel_adv;
    let lm_t = &frame.shared.navigation.last_motion;
    let film_t = &frame.shared.thumbnails.film;
    let fast_t = &frame.shared.thumbnails.fast;
    let rot_t = &frame.shared.photos.rot;
    let thumb_req_t = &frame.shared.thumbnails.request;

    // 1-cmpw) v0.8.126 (R6b): apply the compare wheel's BANKED notches — gated by the same
    // `scrub_wait_ready` predicate the held keys use, paced on the same clock, and holding
    // rather than eating a notch whose target has nothing to show. See the step's doc for why
    // an early return in `on_compare_browse` would have been worse than no gate at all.
    let direction = step_compare_browse_advance(
        app, now, len, gen_now, compare_t, cmp_wacc_t, cmp_wat_t, cmp_wadv_t, lm_t,
        cmp_a_idx_t, cmp_b_idx_t, cur_t, || frame.shared.follow_filmstrip(), nav_kind_t, shots_now,
        &film_t.thumbs, &fast_t.cache, &film_t.failed, &fast_t.failed, &film_t.cloud_skipped,
        // v0.8.195 (consumer 4): the browse-rate ceiling, same term as the other two.
        // v0.8.196 (WAVE 2): …and the ceiling is derived, so all three take the whole value.
        limits,
        // A held step asks for a blank free half's next thumbnail (grid review R1).
        Some(ThumbAsk { tx: thumb_req_t, film: film_t, rot: rot_t }),
    );
    if let Some(direction) = direction {
        frame.shared.navigation.preview_priority.note_step(
            direction, "Compare", frame.shared.photo_bar_behind_target(),
        );
    }
}

fn retarget_after(frame: &Frame<'_>, len: usize) {
    let app = frame.app;
    let cur_t = &frame.shared.photos.current;
    let compare_t = &frame.shared.comparison.compare;
    let cmp_a_idx_t = &frame.shared.comparison.cmp_a_idx;
    let cmp_b_idx_t = &frame.shared.comparison.cmp_b_idx;
    let nav_kind_t = &frame.shared.comparison.nav_kind;

    // 4c) v0.8.126 (R4 / audit N3+N16+N32): THE ORDERING FIX. `step_compare_retarget`'s doc
    // claims a refused move is put back "before any other step has seen it" — but the two
    // advance steps above are themselves `current` writers that run BELOW it, and the re-read
    // on the very next line feeds display, filmstrip, prefetch and the cull chrome for the rest
    // of the tick. So the helper runs again here. It is idempotent (`cur == focused_idx` reads
    // Idle) and its verdict is DISCARDED: the refusal was already sounded at the top of the
    // tick, or refused at the source by `on_navigate`, and one event deserves one notice.
    let _ = step_compare_retarget(
        app, cur_t, compare_t, cmp_a_idx_t, cmp_b_idx_t, nav_kind_t, len,
    );
}

fn reclamp(frame: &Frame<'_>) {
    let app = frame.app;
    let compare_t = &frame.shared.comparison.compare;

    // 6c-bis) compare: re-clamp pan to the active-half max-pan every tick (see fn doc above).
    step_compare_pan_reclamp(app, compare_t);
}

fn feed(frame: &Frame<'_>, view: window_state::View<'_>, detail_t: &DetailTier, detail_cap_t: &Cell<u32>) {
    let app = frame.app;
    let len = view.len;
    let gen_now = view.generation;
    let shots_now = view.shots;
    let compare_t = &frame.shared.comparison.compare;
    let cmp_a_idx_t = &frame.shared.comparison.cmp_a_idx;
    let cmp_b_idx_t = &frame.shared.comparison.cmp_b_idx;
    let fast_t = &frame.shared.thumbnails.fast;
    let film_t = &frame.shared.thumbnails.film;
    let rot_t = &frame.shared.photos.rot;
    let roi_t = &frame.shared.render.cells.roi;
    let cmp_half_a_t = &frame.shared.comparison.cmp_half_a; // v0.8.125 (C1): what each half is showing
    let cmp_half_b_t = &frame.shared.comparison.cmp_half_b;
    let review_t = &*frame.shared.photos.review;

    // 8d) compare mode: feed BOTH halves from their independent indices (see fn doc above).
    step_compare_feed(
        app, &fast_t.camera, len, gen_now, shots_now, compare_t, cmp_a_idx_t, cmp_b_idx_t, &detail_t.cache,
        &fast_t.cache,
        // v1.0.0-rc (round X2 / F3): the two failure latches — a half whose producers have both
        // given up stops saying "Loading…". See `half_says_loading`.
        &detail_t.failed, &fast_t.failed,
        review_t, review_t,
        // v0.8.125 (C1): each half records WHICH shot its pixels belong to — the record the
        // cull gate and the zoom readout both read.
        cmp_half_a_t, cmp_half_b_t,
        |idx, shot| roi_t.browse_aspect(idx, shot, rot_t, app.get_raw_mode(), film_t, (&detail_t.cache, detail_cap_t.get())),
    );
}

fn zoom(frame: &Frame<'_>, view: window_state::View<'_>, detail_t: &DetailTier, detail_cap_t: &Cell<u32>, dims_req_tx_t: &Sender<(usize, u64)>) {
    let app = frame.app;
    let len = view.len;
    let gen_now = view.generation;
    let shots_now = view.shots;
    let compare_t = &frame.shared.comparison.compare;
    let cmp_a_idx_t = &frame.shared.comparison.cmp_a_idx;
    let cmp_b_idx_t = &frame.shared.comparison.cmp_b_idx;
    let rot_t = &frame.shared.photos.rot;
    let roi_t = &frame.shared.render.cells.roi;
    let cmp_half_a_t = &frame.shared.comparison.cmp_half_a;
    let cmp_half_b_t = &frame.shared.comparison.cmp_half_b;
    let meta_t = &frame.shared.photos.meta;

    // 8d-bis) v0.8.125 (C2): compare's zoom truth for the FOCUSED half (see fn doc above).
    step_compare_zoom(
        app, len, gen_now, shots_now, compare_t, cmp_a_idx_t, cmp_b_idx_t, cmp_half_a_t,
        cmp_half_b_t, &roi_t.src, &meta_t.dims_requested, dims_req_tx_t, rot_t,
        detail_cap_t.get(), &detail_t.cache, &detail_t.failed, &roi_t.raw_src,
    );
}

fn linger(frame: &Frame<'_>) {
    let app = frame.app;
    let compare_t = &frame.shared.comparison.compare;
    let cmp_bothpin_was_t = &frame.shared.comparison.local.cmp_bothpin_was;
    let cmp_pin_pulse_t = &frame.shared.comparison.cmp_pin_pulse; // v0.8.126 (N25): the anchored refusal signal
    let cmp_bothpin_hint_t = &frame.shared.comparison.cmp_bothpin_hint; // v0.8.126 (N26): the caption's linger

    // v0.8.126 (judge-first d+e / audit N25+N26): the two compare LINGERS. The pin-label pulse
    // answers a refusal where the eyes already are (the toast card is 400+ px away, in the
    // corner); the bothpin caption is shown on ENTRY into the state and re-shown on every
    // refusal, instead of being parked over the two photographs for as long as the state lasts.
    {
        let bp = compare_t.get() && app.get_pin_a() && app.get_pin_b();
        if bp && !cmp_bothpin_was_t.get() {
            cmp_bothpin_hint_t.set(CMP_BOTHPIN_HINT_FRAMES);
        }
        cmp_bothpin_was_t.set(bp);
        let pulse = (cmp_pin_pulse_t.get() - 1).max(0);
        cmp_pin_pulse_t.set(pulse);
        let hint = (cmp_bothpin_hint_t.get() - 1).max(0);
        cmp_bothpin_hint_t.set(hint);
        if app.get_cmp_pin_pulse() != (pulse > 0) {
            app.set_cmp_pin_pulse(pulse > 0);
        }
        if app.get_cmp_bothpin_hint() != (bp && hint > 0) {
            app.set_cmp_bothpin_hint(bp && hint > 0);
        }
    }
}

/// 4c) v0.8.126 (R6b / audit N9+N15+N27+N39): the COMPARE wheel's banked, gated, paced applier.
///
/// C7's whole claim was "one setting, both gestures". It held only outside compare: the compare
/// stage routes its wheel to `compare-browse`, a handler that advanced the unpinned half(s)
/// IMMEDIATELY, consulted no wait predicate, and banked nothing - so with the switch on, held
/// arrows paced to the thumb tier while the wheel over the same photographs flew across blank
/// halves, under a Settings caption asserting the opposite. The owner's original report,
/// reproduced inside the mode this same round rewrote.
///
/// The naive fix - an early return in that handler - would have been WORSE than the ungated browse
/// it replaced: the handler is an event callback with no accumulator, so a refused notch is a
/// DROPPED notch. Spin over a cold stretch and nothing ever moves, with no residual applied when
/// the frames land. So compare gets the single view's own shape instead: `on_compare_browse` is now
/// a trivial accumulator (like `on_navigate_step`) and this step applies the banked notches
/// drift-free at the scrub rate, HOLDING - never eating - them while a target has nothing to show.
///
/// ALL-OR-NONE, deliberately: with neither half pinned a browse moves BOTH in lockstep, and a
/// per-half gate would let A step while B stalled - which is C1's "a half wearing another shot's
/// name" seam, re-cut one round after it was closed. If either target is blank, neither moves.
///
/// A held step ASKS for each blank free target's thumbnail (`ask`, see [`ask_target_thumbnail`]):
/// the filmstrip, blur feeder and preview prefetch follow the focused half only, and the grid's
/// request for the other half's next photo may have been retired after a scroll, so otherwise
/// nothing would ever fill it. `None` = do not ask (rows that test the gate alone).
/// Returns the direction of the last step that moved a half.
pub(crate) fn step_compare_browse_advance(
    app: &MainWindow,
    now: Instant,
    len: usize,
    gen_now: u64,
    compare: &Cell<bool>,
    accum: &Cell<i32>,
    wheel_at: &RefCell<Instant>,
    wheel_advance: &RefCell<Instant>,
    last_motion: &RefCell<Instant>,
    cmp_a_idx: &Cell<usize>,
    cmp_b_idx: &Cell<usize>,
    current: &RefCell<usize>,
    follow_filmstrip: impl Fn(),
    nav_kind: &Cell<NavKind>,
    shots: &[Shot],
    thumbs: &RefCell<ThumbCache>,
    fast_cache: &RefCell<FastCache>,
    thumb_failed: &Mutex<HashSet<(u64, usize)>>,
    fast_failed: &Mutex<HashSet<(u64, usize)>>,
    thumb_cloud: &support::CloudNotes, // the cloud-only round: the wait's never-hang escape
    // v0.8.195: the browse-rate ceiling — see the single-view siblings. v0.8.196: derived.
    efficiency: support::EfficiencyLimits,
    ask: Option<ThumbAsk<'_>>,
) -> Option<i64> {
    if accum.get() == 0 {
        return None;
    }
    if !compare.get() || len == 0 {
        accum.set(0); // left compare (or the folder emptied) - the banked notches are meaningless
        return None;
    }
    // the wheel went quiet -> drop the residual (the phantom-scroll rule, from the sibling above)
    if now.duration_since(*wheel_at.borrow()) > Duration::from_millis(HOLD_TIMEOUT_MS) {
        accum.set(0);
        return None;
    }
    let (pa, pb) = (app.get_pin_a(), app.get_pin_b());
    let target = unpinned_target(pa, pb);
    if target == PinTarget::NoneFree {
        accum.set(0); // both pinned -> the wheel zooms instead; nothing to bank for
        return None;
    }
    *last_motion.borrow_mut() = now;
    let interval =
        Duration::from_millis((1000.0f32 / effective_scrub_fps(app, 0.0, efficiency)).max(8.0) as u64);
    let mut wa = wheel_advance.borrow_mut();
    // v0.8.127 (F1): the third copy of the same clamp, in the wheel's PRE-loop shape — max(250 ms,
    // interval), and standing down entirely once that is no longer strictly longer than one step (the
    // reasoning is at the `step_wheel_advance` sibling). Compare passes 0.0 for the measured rate, so
    // its cap is the user's own fps floored at 1.0; the 1–4 fps band reaches the same freeze from the
    // setting rather than from a measured lane. Unchanged below 250 ms.
    let resync = Duration::from_millis(250).max(interval);
    if resync > interval && now.duration_since(*wa) >= resync {
        *wa = now; // resync after an idle gap longer than one step (no post-pause burst)
    }
    let wait_cache = app.get_scrub_wait_cache();
    let mut steps = 0;
    let mut direction = None;
    // A5: each half that moves takes its own next photo, the pinned list's while the pin is in effect.
    let order = crate::review_pin::order(app);
    while accum.get() != 0 && now.duration_since(*wa) >= interval && steps < 4 {
        let d = if accum.get() > 0 { 1i64 } else { -1 };
        let adv = |i: usize| crate::review_pin::next_photo(len, i, d, order.list());
        let (from_a, from_b) = (cmp_a_idx.get(), cmp_b_idx.get());
        let (step_a, step_b) = (adv(from_a), adv(from_b));
        let (na, nb) = (step_a.to, step_b.to);
        if wait_cache {
            let a_ok = pa
                || scrub_wait_ready(
                    na, cmp_a_idx.get(), gen_now, shots, thumbs, fast_cache, thumb_failed,
                    fast_failed, thumb_cloud,
                );
            let b_ok = pb
                || scrub_wait_ready(
                    nb, cmp_b_idx.get(), gen_now, shots, thumbs, fast_cache, thumb_failed,
                    fast_failed, thumb_cloud,
                );
            if !(a_ok && b_ok) {
                if let Some(ask) = &ask {
                    if !a_ok {
                        ask_target_thumbnail(ask, gen_now, na);
                    }
                    if !b_ok {
                        ask_target_thumbnail(ask, gen_now, nb);
                    }
                }
                *wa = now; // HOLD - the notch stays banked and applies when the frame lands
                break;
            }
        }
        if !pa {
            cmp_a_idx.set(na);
        }
        if !pb {
            cmp_b_idx.set(nb);
        }
        if (!pa && na != from_a) || (!pb && nb != from_b) {
            direction = Some(d);
        }
        // focus the lone unpinned half (else keep the current focus); `current` mirrors it, which
        // is what keeps the R1 cull target, the filmstrip centre and the prefetch aim in agreement.
        let nf = match target {
            PinTarget::Only(h) => h,
            _ => app.get_cmp_focus(),
        };
        if app.get_cmp_focus() != nf {
            app.set_cmp_focus(nf);
        }
        *current.borrow_mut() = if nf == 1 { cmp_b_idx.get() } else { cmp_a_idx.get() };
        // Fix 3 of the new look's review (RULINGS-NEWLOOK, finding 3): the half that moved and has the focus (the photo
        // the panel follows, `current`) says what its step did, as every other pinned mover does, so the panel brings
        // its tile into view (and a step refused at the list's end shows the full-screen line, where there is one).
        let (moved, from) = if nf == 1 { (step_b, from_b) } else { (step_a, from_a) };
        crate::review_pin::note_step(app, moved, from, order.list().is_some());
        // The wheel has already assigned the halves. Leave the retarget helper in its default
        // mode because `current` now mirrors the focused half (retarget reads Idle).
        nav_kind.set(NavKind::Absolute);
        follow_filmstrip();
        accum.set(accum.get() - d as i32);
        *wa += interval;
        steps += 1;
    }
    direction
}

/// 6c-bis) compare: re-clamp pan to the ACTIVE-half (A) max-pan every tick. Pan is kept across browse
/// (locked focus through a burst), but wheel-browsing to a DIFFERENT-aspect shot changes that half's
/// max-pan; re-clamping corrects an out-of-bounds carry-over within one frame (no-op for same-aspect).
pub(crate) fn step_compare_pan_reclamp(app: &MainWindow, compare: &Cell<bool>) {
    if compare.get() {
        // The compare pan is now a FRACTION (−1..1) applied to each half's OWN max pan (#7), so it is
        // ZOOM-INVARIANT and needs no per-zoom reclamp (the old pixel pan did — a zoom-out shrank the max
        // and stranded it out of range). Just clamp defensively in case a path sets it out of range.
        let (fx, fy) = (app.get_cmp_pan_fx(), app.get_cmp_pan_fy());
        let (cfx, cfy) = (fx.clamp(-1.0, 1.0), fy.clamp(-1.0, 1.0));
        if cfx != fx {
            app.set_cmp_pan_fx(cfx);
        }
        if cfy != fy {
            app.set_cmp_pan_fy(cfy);
        }
    }
}

/// v0.8.125 (C4 / design-sweep Y40): the pin is a HOLD. Pure, so the whole truth table is a test.
///
/// v0.8.126 (R5 / audit N13+N21): ...and the pin now shares a MOVEMENT RULE with the wheel, not
/// only a pin predicate. v0.8.125 treated every move as an absolute assignment, so with A pinned
/// and focused, one arrow press threw the free half from wherever it had been browsed to onto
/// `a_idx +/- 1` - pin A on the keeper at #5, wheel B out to #300, reach for the arrow keys out of
/// habit and B lands on #6 with the comparison destroyed and nothing said. The wheel had always
/// stepped the free half from its own index. Now so does a RELATIVE key move.
///
/// Scope, deliberately narrow (the skeptic's rider): only `Only(h)` where `h != focus` was ever
/// defective. With NEITHER pinned, and with the focused half being the free one, `cur` already IS
/// `focused_idx +/- delta`, so assigning it steps that half from its own position - correct as
/// written, and re-routing those arms would change behaviour beyond the bug.
///
/// The delta is EXACT, not inferred: after every run of this helper `current` equals the moved
/// half's index (the `Step` arm reconciles it, `Assign` gets it for free), and both
/// `compare_set_active` and `on_compare_browse` re-sync it too - so `cur - focused_idx` is
/// literally what the invoker just applied. `kind` supplies only the SEMANTIC an index cannot carry.
pub(crate) fn compare_retarget(
    pin_a: bool,
    pin_b: bool,
    focus: i32,
    cur: usize,
    a_idx: usize,
    b_idx: usize,
    kind: NavKind,
    len: usize,
) -> Retarget {
    let focused_idx = if focus == 1 { b_idx } else { a_idx };
    if cur == focused_idx {
        return Retarget::Idle; // no navigation happened
    }
    match unpinned_target(pin_a, pin_b) {
        PinTarget::NoneFree => Retarget::Refuse,
        PinTarget::Both => Retarget::Assign(focus),
        // the focused half IS the free one: `cur` is already its own index +/- the delta.
        PinTarget::Only(h) if h == focus => Retarget::Assign(h),
        PinTarget::Only(h) => match kind {
            NavKind::Absolute => Retarget::Assign(h),
            NavKind::Relative => {
                // The free half steps by the step rule (`review_pin::next_photo`): kept inside the list and, in a
                // far Compare, inside its own stretch, where it waits until that stretch has moved.
                let free = if h == 1 { b_idx } else { a_idx };
                let delta = cur as i64 - focused_idx as i64;
                Retarget::Step(h, crate::review_pin::next_photo(len, free, delta, None).to)
            }
        },
    }
}

/// **WHICH HALF A KEY MOVES, DECIDED FIRST**, in a Compare of two far-apart photos (the list holds each half's own
/// stretch, `library_open::seam`): the focused half when it is free, else the free one, and where it stands. Every key
/// (the arrows, Home and End, the grid's Up and Down, N) then works its target out from THAT half's place and keeps
/// it in THAT half's stretch, so a held half never decides where the free half goes. With both halves held a key
/// moves no half (N frees the half it moves itself), and `None`. `None` too outside Compare and with one stretch:
/// the keys then work from `current` (the focused half) as they always have, and [`compare_retarget`] moves the
/// half it names.
pub(crate) fn key_half(app: &MainWindow, compare: bool, a_idx: usize, b_idx: usize) -> Option<(i32, usize)> {
    if !compare || crate::library_open::seam().is_none() {
        return None;
    }
    let half = browse_half(app)?;
    Some((half, if half == 1 { b_idx } else { a_idx }))
}

/// The arrow keys' choice of half, also used by a Sort overview jump over the whole list.
fn browse_half(app: &MainWindow) -> Option<i32> {
    match unpinned_target(app.get_pin_a(), app.get_pin_b()) {
        PinTarget::Both => Some(app.get_cmp_focus()),
        PinTarget::Only(h) => Some(h),
        PinTarget::NoneFree => None,
    }
}

/// N's search, "the next un-rated keeper" after the photo of the half it moves (`keeper(i)`: no stars and not
/// rejected), wrapping round. In a far Compare the half is decided first and only its own stretch is searched
/// (`library_open::shown_span`), from its own place: the focused half when it is free, the free one beside a held,
/// focused half ([`key_half`]), and with both held the half that is not focused, the one N frees to show the photo
/// (`on_next_unrated`); with none there, N finds nothing and changes nothing. With one stretch, or outside
/// Compare, from `current` over the whole list, as always.
pub(crate) fn next_unrated_from(
    app: &MainWindow, compare: bool, a_idx: usize, b_idx: usize, current: usize, len: usize, keeper: impl Fn(usize) -> bool,
) -> Option<usize> {
    let held_other = || {
        let other = if app.get_cmp_focus() == 1 { a_idx } else { b_idx };
        (compare && crate::library_open::seam().is_some() && unpinned_target(app.get_pin_a(), app.get_pin_b()) == PinTarget::NoneFree)
            .then_some(other)
    };
    let (from, span) = match key_half(app, compare, a_idx, b_idx).map(|(_, at)| at).or_else(held_other) {
        Some(at) => (at, crate::library_open::shown_span(at, len)),
        None => (current, 0..len),
    };
    let n = span.len();
    (1..=n).map(|step| span.start + (from - span.start + step) % n).find(|&i| keeper(i))
}

/// **A FAR COMPARE'S MOVE IS MADE WHOLE, WHERE THE KEY IS HANDLED**: the half that moves is put on `to`, given the
/// focus, and `current` is put on it, in one step. So no reader of the Compare state ever sees `current` naming one
/// half's photo while the focus names the other's. The Library opening's poll (`library_bridge::poll_opening`, which
/// takes `current` as the focused half's photo and the other half's as its partner) runs before the tick's retarget,
/// and a free half's new photo seen as "current" beside its own old photo as "partner" let it ask for a stretch
/// without the held photo (Codex review 143). The tick's retarget then reads Idle. With one stretch the keys write
/// `current` alone and the tick's retarget moves the half, as always.
pub(crate) fn commit_move(app: &MainWindow, a_idx: &Cell<usize>, b_idx: &Cell<usize>, half: i32, to: usize, current: &mut usize) {
    if half == 1 { b_idx.set(to) } else { a_idx.set(to) }
    if app.get_cmp_focus() != half {
        app.set_cmp_focus(half);
    }
    *current = to;
}

/// The half that would take a named destination, whether its move is committed here or by the tick.
pub(crate) fn absolute_jump_half(app: &MainWindow, a_idx: usize, b_idx: usize, to: usize) -> Option<i32> {
    match compare_retarget(app.get_pin_a(), app.get_pin_b(), app.get_cmp_focus(), to, a_idx, b_idx, NavKind::Absolute, 0) {
        Retarget::Assign(half) => Some(half),
        _ => None,
    }
}

/// A jump of `current` to `to` (`prime_jump`: Home, End, the grid's rows, N, a click), in a far Compare: what the
/// tick's retarget would do with a named destination ([`compare_retarget`]) is done at once ([`commit_move`]), and
/// `true`. `false` when it moves no half there (outside a far Compare; `to` is the focused half's photo; both held):
/// the caller writes `current` and the tick decides, as always.
pub(crate) fn commit_jump(app: &MainWindow, compare: &Cell<bool>, a_idx: &Cell<usize>, b_idx: &Cell<usize>, to: usize, current: &mut usize) -> bool {
    if !compare.get() || crate::library_open::seam().is_none() {
        return false;
    }
    if let Some(half) = absolute_jump_half(app, a_idx.get(), b_idx.get(), to) {
        commit_move(app, a_idx, b_idx, half, to, current);
        true
    } else {
        false
    }
}

impl State {
    pub(crate) fn overview_half(&self, app: &MainWindow) -> Option<i32> {
        if self.compare.get() { browse_half(app) } else { None }
    }

    pub(crate) fn half_index(&self, half: i32) -> usize {
        if half == 1 { self.cmp_b_idx.get() } else { self.cmp_a_idx.get() }
    }

    /// In a far Compare, the half an arrow moves and its place ([`key_half`]): the arrows (`on_navigate`, the held
    /// key's `step_scrub_advance`) step from that place, so the held half never decides where the free half goes, nor
    /// stops it when it has no step of its own. `None` otherwise: they step from `current`, as always.
    pub(crate) fn far_half(&self, app: &MainWindow) -> Option<(i32, usize)> {
        key_half(app, self.compare.get(), self.cmp_a_idx.get(), self.cmp_b_idx.get())
    }
    /// An arrow's step from `from` to `to`, written: in a far Compare ([`State::far_half`]) made whole at once
    /// ([`commit_move`]) when the half's photo changes, and nothing at all when it does not (the photos and the focus
    /// stay); otherwise `current` is written and the tick's retarget moves the half, as always. `true` when it moved.
    pub(crate) fn write_step(&self, app: &MainWindow, far: Option<(i32, usize)>, from: usize, to: usize, current: &mut usize) -> bool {
        match far {
            Some((half, _)) if to != from => commit_move(app, &self.cmp_a_idx, &self.cmp_b_idx, half, to, current),
            Some(_) => return false,
            None => *current = to,
        }
        to != from
    }
    /// The other half's photo, as a reader that takes `current` as the focused half's photo pairs it
    /// (`library_bridge::poll_opening` tells the Library opening it): `None` outside Compare.
    pub(crate) fn partner(&self, app: &MainWindow) -> Option<usize> {
        self.compare.get().then(|| if app.get_cmp_focus() == 1 { self.cmp_a_idx.get() } else { self.cmp_b_idx.get() })
    }
}

/// 1-cmp) v0.8.125 (C4 / design-sweep Y40): **THE** `current` -> half assignment (ledger L26/L27).
///
/// Y40's fix asks for one helper every retarget path goes through. In this app that is not a list
/// of call sites to patch: every one of the named invokers - the arrow keys, a filmstrip click,
/// Home/End, grid Up/Down, a Selection-tile jump, `sel_jump`, next-unrated, a cull undo/redo -
/// moves exactly one thing, `current`. So the helper sits where `current` BECOMES a half index,
/// and no invoker can bypass it, including invokers that do not exist yet. That is the whole point
/// of L27.
///
/// It runs at the TOP of the tick, before `step_bookkeeping` derives `c`, so a refused move is put
/// back before any other step (display, filmstrip, prefetch, the cull chrome) has seen it - there
/// is no one-frame flash of the wrong shot.
///
/// Returns `true` when the move was REFUSED (both halves held) so the caller can sound the app's
/// audible-refusal grammar; the sentence lives beside the other transient refusals in main.rs.
pub(crate) fn step_compare_retarget(
    app: &MainWindow,
    current: &RefCell<usize>,
    compare: &Cell<bool>,
    cmp_a_idx: &Cell<usize>,
    cmp_b_idx: &Cell<usize>,
    nav_kind: &Cell<NavKind>,
    len: usize,
) -> bool {
    if !compare.get() || len == 0 {
        return false;
    }
    let (a, b) = (cmp_a_idx.get(), cmp_b_idx.get());
    let focus = app.get_cmp_focus();
    let cur = *current.borrow();
    // v0.8.126 (R5): CONSUME the tag. Resetting to `Absolute` here is what makes a future invoker
    // that forgets to tag degrade to the choke-point behaviour instead of to a wrong relative step.
    let kind = nav_kind.replace(NavKind::Absolute);
    match compare_retarget(app.get_pin_a(), app.get_pin_b(), focus, cur, a, b, kind, len) {
        Retarget::Idle => false,
        Retarget::Assign(h) => {
            if h == 1 {
                cmp_b_idx.set(cur);
            } else {
                cmp_a_idx.set(cur);
            }
            if h != focus {
                app.set_cmp_focus(h); // auto-focus the half that moved: rating/EXIF track it
            }
            false
        }
        Retarget::Step(h, to) => {
            // A5: the arrows moved `current` along the pinned list, so the half that is free moves as
            // many of the LIST's photos from where it is (`compare_retarget` counted folder places).
            let order = crate::review_pin::order(app);
            let to = match order.list() {
                Some(list) => {
                    let (focused, free) = if focus == 1 { (b, a) } else { (a, b) };
                    let steps = crate::review_pin::steps_between(focused, cur, Some(list));
                    crate::review_pin::next_photo(len, free, steps, Some(list)).to
                }
                None => to,
            };
            if h == 1 {
                cmp_b_idx.set(to);
            } else {
                cmp_a_idx.set(to);
            }
            if h != focus {
                app.set_cmp_focus(h);
            }
            // RECONCILE: `current` follows the half that moved, so the cull target, the filmstrip
            // centre and the prefetch aim all agree with the pixels (R1's invariant, kept).
            *current.borrow_mut() = to;
            false
        }
        Retarget::Refuse => {
            *current.borrow_mut() = if focus == 1 { b } else { a };
            true
        }
    }
}

/// 8d) compare mode: feed BOTH halves from their independent indices. Prefers each half's full-res
/// DETAIL texture, falling back to the fast cache; sets each half's aspect/name/rating/flags.
///
/// v0.8.125 (C4): the `current` -> half sync is GONE from here. It lives in
/// `step_compare_retarget`, THE one assignment helper, which runs at the top of the tick so a
/// pinned half is honoured before anything reads `c`. This step now only PRESENTS.
///
/// v0.8.125 (C1 / design-sweep O1): ...and it presents honestly. The miss path used to be an
/// else-less arm - no frame => keep the previous shot's texture AND its aspect, while the name /
/// rating / flag block wrote the NEW shot's values every tick. Each half now records what it is
/// showing (`HalfFrame`), the miss path clears the pixels and raises `cmp-loading-*` (the UI mounts
/// the G1 scrim + a small "Loading..." pill INSIDE that half, never at stage centre), and the cull
/// gate reads the same record - so a rating can no longer land on a photo the photographer is not
/// looking at.
///
/// v0.8.126 (R2 / audit N1+N14): the record is STAMPED with the folder generation here, at the two
/// arms that actually present pixels. `gen_now` had to be threaded in for that - the sibling
/// `step_compare_zoom` one call below already took it.
///
/// v0.8.126 (R1): and this step also publishes the FOCUSED half's rating / flag / reject into the
/// app-wide cull chrome. That is not cosmetic: the Slint cull keys compute their new state from
/// those very properties (`set-flag(!root.flagged)`), and `step_bookkeeping` derives them from
/// `current`, which is the single view's cursor. Deriving the toggle's INPUT from one shot and
/// writing its OUTPUT to another is the same defect as N12 wearing different clothes. It also
/// closes the V8 stale-chrome hazard: an undo that cannot move a half leaves `sync_cull_ui`
/// showing the undone shot's values, and this republish corrects them on the very next tick.
pub(crate) fn step_compare_feed(
    app: &MainWindow,
    camera: &crate::camera_view::CameraViews,
    len: usize,
    gen_now: u64,
    shots: &[Shot],
    compare: &Cell<bool>,
    cmp_a_idx: &Cell<usize>,
    cmp_b_idx: &Cell<usize>,
    detail: &RefCell<DetailCache>,
    cache: &RefCell<FastCache>,
    // v1.0.0-rc (FIX 2026-09-07, round X2 / F3): the two tiers' failure latches, read for ONE thing
    // — a half whose producers have BOTH given up must not keep saying "Loading…". Each is read in
    // the shape its own tier keeps it: the detail tier's folder-scoped bare index (cleared by
    // `on_folder_swap` and `clear_developed`), and the fast tier's `(gen, idx)` pair. See
    // `half_says_loading`.
    det_failed: &RefCell<HashSet<usize>>,
    fast_failed: &Mutex<HashSet<(u64, usize)>>,
    ratings: &dyn crate::review_store::Values<i32>,
    marks: &dyn crate::review_store::Values<u8>,
    half_a: &Cell<HalfFrame>,
    half_b: &Cell<HalfFrame>,
    source_aspect: impl Fn(usize, &Shot) -> Option<f32>,
) {
    if !compare.get() || len == 0 {
        return;
    }
    // v1.0.0-rc (round X2 / F3): ONE lock of the worker-contended latch per call, answering for both
    // halves — the step already takes two `RefCell` borrows per half and this is the only lock it
    // takes at all. `det_failed` is UI-thread-only and borrowed per read.
    let failed_for = |idx: usize| -> bool {
        det_failed.borrow().contains(&idx)
            || fast_failed.lock().unwrap_or_else(|e| e.into_inner()).contains(&(gen_now, idx))
    };
    // mirror both half indices to the UI so the Selection-panel tiles show their A/B badge
    app.set_cmp_a_idx(cmp_a_idx.get() as i32);
    app.set_cmp_b_idx(cmp_b_idx.get() as i32);
    // The DETAIL tier is preferred and the flag rides along: the compare zoom readout may only
    // claim a percentage over a frame that IS the whole source, and the fast proxy never is.
    let feed = |idx: usize| {
        if let Some((img, w, h)) = detail.borrow().get(&idx) {
            return Some((img.clone(), *w, *h, true, None));
        }
        let cache = cache.borrow();
        let fast = cache.get(&idx);
        let finished = shots.get(idx).is_some_and(|shot| {
            shot.has_jpg && !(shot.has_raw && app.get_raw_mode())
        });
        let at_fit = app.get_zoom() <= 1.0;
        let stored = finished.then(|| camera.stage(idx, &cache)).flatten().map(|(img, final_picture)| {
            let size = img.size();
            (img, size.width, size.height, false, Some(at_fit && final_picture))
        });
        fast.filter(|entry| entry.rendition.source().is_none())
            .map(|entry| (entry.img.clone(), entry.w, entry.h, false, None))
            .or(stored)
    };
    // Each half keeps its own viewing geometry through a soft-to-sharp replacement.
    // The texture can be replaced for colour alone without any geometry change.
    let outgoing_shape = |old: HalfFrame| {
        let shot = (old.gen == gen_now && old.w > 0).then(|| shots.get(old.idx as usize)).flatten();
        shot.filter(|shot| old.raw_mode == (app.get_raw_mode() && shot.has_raw))
            .and_then(|shot| source_aspect(old.idx as usize, shot)).map(PhotoShape::source).unwrap_or(old.shape)
    };
    let geometry = |half: &Cell<HalfFrame>, idx: usize, w, h, detail, camera, registered: fn(&MainWindow) -> f32| {
        let old = half.get();
        let shot = shots.get(idx);
        let raw_mode = app.get_raw_mode() && shot.is_some_and(|shot| shot.has_raw);
        let mut frame = HalfFrame { gen: gen_now, idx: idx as i64, w, h, detail, raw_mode, camera, ..old };
        if old == frame { return None; }
        let fit = w as f32 / h.max(1) as f32;
        let previous = registered(app);
        let source = shot.and_then(|shot| source_aspect(idx, shot));
        let same_shot = (old.gen, old.idx) == (frame.gen, frame.idx);
        let transposed = (old.w > old.h && w < h) || (old.w < old.h && w > h);
        let changed_source = same_shot && (frame.raw_mode != old.raw_mode || transposed);
        let sample = if frame.raw_mode && !detail { PhotoSample::FinishedPreviewOfRaw }
            else if frame.camera.is_some() { PhotoSample::Thumbnail } else { PhotoSample::Resized };
        let incoming = PhotoShape::from_frame((w, h), sample, source);
        let (zoom, shape) = if app.get_zoom() <= 1.0 || previous <= 0.0 || changed_source {
            (incoming.aspect, incoming)
        } else if source == Some(previous) {
            (previous, incoming)
        } else {
            let evidence = if same_shot { old.shape } else { outgoing_shape(old) };
            evidence.place(previous, incoming)
        };
        frame.shape = shape;
        half.set(frame);
        Some((fit, zoom))
    };
    let rv = ratings.read();
    let mv = marks.read();

    let aidx = cmp_a_idx.get().min(len - 1);
    let a_unsup = shots.get(aidx).is_some_and(|s| s.is_unsupported());
    let a_frame = if a_unsup { None } else { feed(aidx) };
    let a_act =
        half_present(a_unsup, a_frame.is_some(), half_a.get().gen, half_a.get().idx, aidx, gen_now);
    app.set_cmp_unsupported_a(a_unsup);
    match a_act {
        HalfPresent::Unsupported => {
            if half_a.get().idx != aidx as i64 || half_a.get().gen != gen_now {
                app.set_photo_a(slint::Image::default());
                half_a.set(HalfFrame { gen: gen_now, idx: aidx as i64, shape: outgoing_shape(half_a.get()), ..HalfFrame::default() });
            }
        }
        HalfPresent::Frame => {
            let (img, w, h, det, camera) = a_frame.expect("the Frame arm implies a frame");
            app.set_photo_a(img);
            if let Some((fit, zoom)) = geometry(half_a, aidx, w, h, det, camera, MainWindow::get_cmp_zoom_aspect_a) {
                app.set_cmp_aspect_a(fit);
                app.set_cmp_zoom_aspect_a(zoom);
            }
        }
        HalfPresent::Hold => {}
        HalfPresent::Clear => {
            // the ASPECT is deliberately NOT reset - the empty box keeps the shape it had, so the
            // split does not lurch before the replacement frame lands.
            if half_a.get().idx != -1 {
                app.set_photo_a(slint::Image::default());
                half_a.set(HalfFrame { shape: outgoing_shape(half_a.get()), ..HalfFrame::default() });
            }
        }
    }
    let a_failed = failed_for(aidx);
    let a_load = half_says_loading(a_act, a_failed) || (!a_unsup && !a_failed && half_a.get().camera == Some(false));
    if app.get_cmp_loading_a() != a_load {
        app.set_cmp_loading_a(a_load);
    }
    if let Some(s) = shots.get(aidx) {
        app.set_name_a(s.name.as_str().into());
    }
    let amk = mv.get(aidx).copied().unwrap_or(0);
    app.set_rating_a(rv.get(aidx).copied().unwrap_or(0));
    app.set_flagged_a(amk & MARK_FLAG != 0);
    app.set_rejected_a(amk & MARK_REJECT != 0);

    let bidx = cmp_b_idx.get().min(len - 1);
    let b_unsup = shots.get(bidx).is_some_and(|s| s.is_unsupported());
    let b_frame = if b_unsup { None } else { feed(bidx) };
    let b_act =
        half_present(b_unsup, b_frame.is_some(), half_b.get().gen, half_b.get().idx, bidx, gen_now);
    app.set_cmp_unsupported_b(b_unsup);
    match b_act {
        HalfPresent::Unsupported => {
            if half_b.get().idx != bidx as i64 || half_b.get().gen != gen_now {
                app.set_photo_b(slint::Image::default());
                half_b.set(HalfFrame { gen: gen_now, idx: bidx as i64, shape: outgoing_shape(half_b.get()), ..HalfFrame::default() });
            }
        }
        HalfPresent::Frame => {
            let (img, w, h, det, camera) = b_frame.expect("the Frame arm implies a frame");
            app.set_photo_b(img);
            if let Some((fit, zoom)) = geometry(half_b, bidx, w, h, det, camera, MainWindow::get_cmp_zoom_aspect_b) {
                app.set_cmp_aspect_b(fit);
                app.set_cmp_zoom_aspect_b(zoom);
            }
        }
        HalfPresent::Hold => {}
        HalfPresent::Clear => {
            if half_b.get().idx != -1 {
                app.set_photo_b(slint::Image::default());
                half_b.set(HalfFrame { shape: outgoing_shape(half_b.get()), ..HalfFrame::default() });
            }
        }
    }
    let b_failed = failed_for(bidx);
    let b_load = half_says_loading(b_act, b_failed) || (!b_unsup && !b_failed && half_b.get().camera == Some(false));
    if app.get_cmp_loading_b() != b_load {
        app.set_cmp_loading_b(b_load);
    }
    if let Some(s) = shots.get(bidx) {
        app.set_name_b(s.name.as_str().into());
    }
    let bmk = mv.get(bidx).copied().unwrap_or(0);
    app.set_rating_b(rv.get(bidx).copied().unwrap_or(0));
    app.set_flagged_b(bmk & MARK_FLAG != 0);
    app.set_rejected_b(bmk & MARK_REJECT != 0);

    // ── v0.8.158 (B1c, OWNER RULING Q24): ARE BOTH HALVES THE SAME PHOTOGRAPH? ──────────────────
    // `aidx`/`bidx` are the RESOLVED, clamped shot indices this function has just fed both halves
    // from — the shot's identity in this folder, not its name (L42: two files may share a display
    // name and are still two photographs; one photograph reached through both halves is one index
    // twice). Wheel-browse is allowed to land here, so this is a warning and never a refusal.
    app.set_cmp_same_shot(support::compare_same_shot(aidx, bidx));
    // ── v0.8.158 (B1b, OWNER RULING Q16): the compare bar's RAW toggle reads THESE, not the
    // single view's `cur-has-raw`. `raw_mode` is one global switch that re-develops whatever is on
    // screen, so it is meaningful whenever EITHER half has a RAW. Name the actual shared format,
    // Images for mixed sources, or Preview for two RAW-only halves (including passengers).
    sync_compare_source_labels(app, shots.get(aidx), shots.get(bidx));

    // v0.8.126 (R1): THE CULL CHROME FOLLOWS THE FOCUSED HALF. `rating` / `flagged` / `rejected`
    // are the app-wide cull properties: the header stars read them, `same_key_clear_target` reads
    // them, and - the part that made this a correctness fix rather than a display one - the Slint
    // key arms compute the toggle's NEW state from them (`set-flag(!root.flagged)`). Left derived
    // from `current` they described the single view's cursor, so in compare a flag key could invert
    // the wrong photograph's state onto the right one. Same record, same tick, one truth.
    let fidx = compare_cull_target(app.get_cmp_focus(), aidx, bidx);
    sync_cull_ui(
        app,
        rv.get(fidx).copied().unwrap_or(0),
        mv.get(fidx).copied().unwrap_or(0),
    );
}

/// 8d-bis) v0.8.125 (C2 / design-sweep O3 + Y73): compare's ZOOM TRUTH.
///
/// Compare shipped with no zoom readout at all and a "1:1" chip whose lit state was the literal
/// `zoom > 1.5` - so three Ctrl+wheel notches on a 45 MP file lit a chip claiming pixel level at
/// about 3 % of it, on the surface built FOR the focus check, with no percentage anywhere to
/// contradict it. The fix is not a better threshold: it is the measurement the single view already
/// publishes, computed for the FOCUSED half - the half the accent border marks as the judgement
/// target, and the one `on_compare_one_to_one` sizes 1:1 to, so the readout and the control that
/// produces 100 % can never disagree.
///
/// The percentage is measured against the SOURCE long side from the header probe, never the
/// presented texture, with one bounded exception spelled out below.
/// v0.8.126 (R3 / audit N2+N23): the readout claims NOTHING while the focused half is not showing
/// its own shot. `valid` had only the `src_w.is_some()` disjunct, and the fit box is built from
/// `cmp-aspect-*` - a property C1 deliberately holds stale so the split does not lurch. So during
/// the loading window the badge asserted a percentage computed from the PREVIOUS shot's box against
/// the NEW shot's source width: a ~40 % overstatement on an orientation flip, on the surface whose
/// entire purpose is the focus check. The identity term the sibling `live` already carried, plus
/// the folder generation (R2) and a real texture (the Unsupported arm writes no aspect), is what
/// makes "-" appear for exactly as long as the pill is up.
///
/// v0.8.126 (R7 / audit N10): the DISPLAYED percentage is clamped. The arithmetic below is
/// unbounded by design - a 200 px source at MAX_ZOOM on a 2x display is genuinely five digits - and
/// the badge is a fixed-width chip flanked by two filename labels, so an unbounded number is a
/// layout hazard, not a truth. The zoom itself is untouched; only the number the chip prints is
/// bounded, and the bound IS the chip's measured widest state.
///
/// v0.8.126 (N6/N37): ...and the compare host now gets the `failed` input its single-view sibling
/// always had, so the badge's "Not sharp" state is reachable here instead of an eternal "Loading...".
pub(crate) fn step_compare_zoom(
    app: &MainWindow,
    len: usize,
    gen_now: u64,
    shots: &[Shot], // v0.8.126 (N5): `jpg.is_some()` = the true size is KNOWABLE, so do not dim
    compare: &Cell<bool>,
    cmp_a_idx: &Cell<usize>,
    cmp_b_idx: &Cell<usize>,
    half_a: &Cell<HalfFrame>,
    half_b: &Cell<HalfFrame>,
    roi_src: &RefCell<crate::roi::SourceDims>,
    dims_requested: &RefCell<HashSet<usize>>,
    dims_req_tx: &Sender<(usize, u64)>,
    rot: &RotState, // v0.8.0: header dims are UNORIENTED - the 1:1 ratio lives in display space
    detail_cap: u32,
    detail: &RefCell<DetailCache>, // v0.8.126 (N6): the per-half latched-failure signal
    det_failed: &RefCell<HashSet<usize>>,
    raw_src: &RefCell<HashMap<usize, (u32, u32)>>, // lane Z: a RAW-only half's developed size
) {
    if !compare.get() || len == 0 {
        return;
    }
    let focus_b = app.get_cmp_focus() == 1;
    let idx = if focus_b { cmp_b_idx.get() } else { cmp_a_idx.get() }.min(len - 1);
    let hf = if focus_b { half_b.get() } else { half_a.get() };
    let aspect = if focus_b { app.get_cmp_display_aspect_b() } else { app.get_cmp_display_aspect_a() };
    // The focused half's FIT box - the identical arithmetic `on_compare_one_to_one` runs.
    let hw = ((app.get_stage_w() - 2.0) / 2.0).max(1.0); // one half (2 px centre gap)
    let sh = app.get_stage_h().max(1.0);
    let bw = if (hw / sh) < aspect { hw } else { sh * aspect };
    let sf = app.window().scale_factor();
    let eff = rot.effective(idx);
    let src_w = roi_src
        .borrow()
        .get(&idx)
        .map(|&(w, h)| if eff & 1 == 1 { h as f32 } else { w as f32 })
        .filter(|&w| w > 0.0);
    // Ask for the dims we do not have (deduped, off-thread - NEVER a header read on the tick).
    // `step_roi_compare` also asks, but only while Adaptive Hi-Res is ON; the readout's honesty and
    // the control's availability must not ride on an unrelated performance setting, so this asks too.
    if src_w.is_none() && dims_requested.borrow_mut().insert(idx) {
        let _ = dims_req_tx.send((idx, gen_now));
    }
    // v0.8.125 (C2, the folded-in F3a rider): the presented frame may stand in for the source dims
    // ONLY when it demonstrably IS the whole source - this half's OWN frame, from the DETAIL tier,
    // decoded UNDER the cap. At or above the cap the decode may be a capped rendition of something
    // larger and the percentage then reads HIGH against it; the sibling rule is stated verbatim in
    // `on_photo_clicked` ("exact for sources <= detail_cap, a slight undershoot beyond"). That
    // residual was RECORDED as a rider in v0.8.122's M10 note against `step_zoom_pct`, which now
    // carries the identical term - one rule, both surfaces.
    let shown_long = hf.w.max(hf.h);
    // v0.8.126 (R3): THE identity term - this half's OWN pixels, from THIS folder, a real texture.
    // Every claim below rides on it, because the fit box `bw` above is derived from an aspect that
    // is deliberately stale while a half loads.
    let own = hf.gen == gen_now && hf.idx == idx as i64 && hf.w > 0;
    let frame_is_source =
        own && hf.detail && shown_long > 0 && detail_cap > 0 && shown_long < detail_cap;
    // ── Lane Z (glass trial, 13 November 2026): A RAW-ONLY HALF, THE SINGLE VIEW'S FIX ────────────
    // A half whose picture is its RAW (RAW-only, or a passenger) has no header dims, so this bar
    // printed "—" while its frame was capped or still loading and otherwise measured the frame
    // itself, which in Preview mode is the RAW's ~1600 px embedded preview: a wrong number, and
    // "Focus 1:1" over an upscaled preview. The RAW's developed size (`raw_src`, the same probe and
    // memo as `step_zoom_pct`) is now the divisor, and the 1:1 claim needs the frame to carry it
    // (`frame_carries_source`). A half with a finished file reads neither, so a pair is unchanged.
    // `src_w` (the header) still alone decides `known` below: the 1:1 ACTION reads the header only,
    // and the control's availability mirrors the action, not the readout.
    let raw_only = shots.get(idx).is_some_and(|s| !s.has_jpg);
    let raw_dev = raw_only
        .then(|| raw_src.borrow().get(&idx).copied())
        .flatten()
        .filter(|&(w, h)| w > 0 && h > 0);
    let measure_w = src_w.or(raw_dev.map(|(w, h)| if eff & 1 == 1 { h as f32 } else { w as f32 }));
    // R1 (Codex's review, 13 November 2026), as in `step_zoom_pct`: with the developed size known, this
    // half's own detail frame carrying it is the proof (a RAW developing to exactly `detail_cap` px earns
    // 1:1), not the under-the-cap term; a frame capped from a larger RAW still fails against its size.
    let full_res = !raw_only
        || raw_dev.is_some_and(|(w, h)| {
            own && hf.detail && shown_long > 0 && frame_carries_source(shown_long, w.max(h))
        });
    let valid = (measure_w.is_some() && own) || frame_is_source;
    let nw = measure_w.unwrap_or(hf.w as f32); // the presented texture's width is already oriented
    let pct = if nw > 0.0 && bw > 0.0 {
        // v0.8.126 (R7): honest arithmetic, BOUNDED display. See the fn doc.
        ((bw * app.get_zoom() * sf / nw * 100.0).round() as i32).clamp(0, ZOOM_PCT_DISPLAY_MAX)
    } else {
        100
    };
    // The control's AVAILABILITY mirrors `on_compare_one_to_one`'s own guard (ledger L21): that
    // handler refuses when the source width is unknown, so the control renders unavailable in
    // exactly that state - and stays CLICKABLE, because its refusal names which of the two causes
    // applies (a RAW-only shot vs. a header that could not be read). A greyed-out inert control
    // could not say either.
    //
    // v0.8.126 (N5): ...and it mirrors the WHOLE guard, not half of it. The handler has a second
    // chance this step lacks - a SYNCHRONOUS `source_dimensions` read of `shot.jpg` - so a shot
    // with a finished file is knowable even before the probe lands, and dimming the badge on
    // ordinary JPEG pairs for the probe window said "this cannot act here" about a control that
    // can. That is the very state O33 refused to create. The dim state now means what it says: a
    // RAW-only shot, or a probe that has already come back with nothing.
    // v1.0.0-rc TAIL 3 (verifier O1): `has_jpg` — the comment two lines up says this state means
    // "a RAW-only shot, or a probe that has already come back with nothing", and a passenger is the
    // first of those.
    let known = src_w.is_some() || shots.get(idx).is_some_and(|s| s.has_jpg);
    // The badge only claims SHARP over this half's own full-res frame - the single view's N25 rule.
    let live = own && hf.detail;
    // v0.8.126 (N6/N37): the LATCHED full-res failure for this half - the same predicate the single
    // view publishes into `detail-failed` (which is `&& !compare`, so it can never speak here).
    // Without it the compact badge's `stalled` input is permanently false and a half whose full-res
    // decode has given up reads amber "Loading..." for ever, promising a frame that is not coming,
    // on a surface that has no retry card to contradict it.
    let failed = det_failed.borrow().contains(&idx) && !detail.borrow().contains_key(&idx);
    if app.get_cmp_zoom_pct() != pct {
        app.set_cmp_zoom_pct(pct);
    }
    if app.get_cmp_zoom_pct_valid() != valid {
        app.set_cmp_zoom_pct_valid(valid);
    }
    if app.get_cmp_zoom_full_res() != full_res {
        app.set_cmp_zoom_full_res(full_res);
    }
    if app.get_cmp_one_to_one_known() != known {
        app.set_cmp_one_to_one_known(known);
    }
    if app.get_cmp_detail_live() != live {
        app.set_cmp_detail_live(live);
    }
    if app.get_cmp_detail_failed() != failed {
        app.set_cmp_detail_failed(failed);
    }
    // v1.0.0-rc (queue item 30, §1.E — owner ruling 2.3c): …and the compact chip's quiet word at
    // Fit, through the SAME pure predicate the single view publishes with, on the terms this site
    // actually has. Two of the five are constants here, and a constant that is wrong would be a
    // lie, so both are stated:
    //   * `scrubbing` is FALSE because compare has no scrub — its halves are browsed a notch at a
    //     time by `step_compare_browse_advance`, which is not the fast-tier gesture the single
    //     view's term describes;
    //   * `gif_active` is FALSE because the playback lane stands down in compare (`step_gif_advance`
    //     takes `compare` and yields to the static first frame), so no half can be playing one.
    // `live` stands in for "cached": the honest question on this surface is whether THIS HALF'S own
    // full-res frame is what is on screen, which is exactly what the badge's `detail-live` reads.
    // v1.0.0-rc TAIL 2 (verifier Y1, 2026-09-06) — WHAT THIS SITE'S APPROXIMATIONS ACTUALLY DO, the
    // THIRD version of this sentence and the first that cites a row. Version 1 said the site "errs
    // toward the MISS"; every approximation here pushes the other way, toward SAYING "Loading…".
    // Version 2 called both constants FACTS of compare; only one is:
    //   * `gif_active: false` IS a fact — `step_gif_advance` returns false whenever `compare`
    //     (`!p.animated || compare`), so no half can be playing a GIF;
    //   * `scrubbing: false` is a NARROWING, like `live` below. Compare DOES scrub: the arrow keys
    //     are not compare-gated (`nav_allowed` permits one free half), a held arrow's auto-repeat
    //     arm sets `scrubbing` (`on_navigate`), `step_scrub_advance` has no compare term, and
    //     `step_compare_retarget`'s `Step` arm moves the free half — the row
    //     `the_compare_retarget_step_is_wired_to_the_real_invokers` drives exactly that with
    //     `scrubbing = true` in compare. So while a held key scrubs a half whose detail has not
    //     landed, this chip reads "Loading…" where the single view reads "Fit" (mid-scrub the
    //     fast tier is its answer): an ASYMMETRY between the two hosts, recorded on the sheet, and
    //     honest in both — a frame is genuinely owed here. (A §2 small fix threads the real term.)
    // `live` narrows too, transiently (the cache can hold the frame a tick before the half presents
    // it) and toward the say. The chip cannot read "Loading…" over a frame that will never sharpen:
    // the two never-sharpens exits are TERMS (`unsupported`, `failed`) and a half rides the same
    // detail tier as the single view. If compare ever gains GIF playback, the first constant becomes
    // the L15 shape and must be RE-DERIVED, not kept.
    let pending = support::detail_pending(
        false,
        false,
        shots.get(idx).is_some_and(|s| s.is_unsupported()),
        live,
        failed,
    );
    if app.get_cmp_detail_pending() != pending {
        app.set_cmp_detail_pending(pending);
    }
}

// SHIM until the Compare browse rigs pass their filmstrip follow action.
#[cfg(test)]
pub(crate) fn step_compare_browse_advance_for_test(
    app: &MainWindow,
    now: Instant,
    len: usize,
    gen_now: u64,
    compare: &Cell<bool>,
    accum: &Cell<i32>,
    wheel_at: &RefCell<Instant>,
    wheel_advance: &RefCell<Instant>,
    last_motion: &RefCell<Instant>,
    cmp_a_idx: &Cell<usize>,
    cmp_b_idx: &Cell<usize>,
    current: &RefCell<usize>,
    film_follow: &Cell<bool>,
    nav_kind: &Cell<NavKind>,
    shots: &[Shot],
    thumbs: &RefCell<ThumbCache>,
    fast_cache: &RefCell<FastCache>,
    thumb_failed: &Mutex<HashSet<(u64, usize)>>,
    fast_failed: &Mutex<HashSet<(u64, usize)>>,
    thumb_cloud: &support::CloudNotes, // the cloud-only round: the wait's never-hang escape
    efficiency: support::EfficiencyLimits,
    ask: Option<ThumbAsk<'_>>,
) {
    crate::comparison::step_compare_browse_advance(
        app, now, len, gen_now, compare, accum, wheel_at, wheel_advance,
        last_motion, cmp_a_idx, cmp_b_idx, current, || film_follow.set(true), nav_kind, shots,
        thumbs, fast_cache, thumb_failed, fast_failed, thumb_cloud, efficiency, ask,
    );
}

/// Where a navigation target asks for a missing thumbnail.
pub(crate) struct ThumbAsk<'a> {
    pub(crate) tx: &'a Sender<support::ThumbReq>,
    pub(crate) film: &'a Film,
    pub(crate) rot: &'a RotState,
}

/// Ask for `idx`'s thumbnail through the ordinary visible-tile path: pending dedup (a queued
/// blur-feeder job is promoted, never duplicated), the strip's admission limit, and the start-up
/// hold. A decode that fails latches `film.failed`, which `scrub_wait_ready` reads as ready, so a
/// held step can never wait on a file that will not decode. The cloud-only round: a file the worker
/// finds only in the cloud is noted instead, which `scrub_wait_ready` also reads as ready, so this
/// is never asked twice by a held Compare step.
///
/// FALSIFIER: return at the top and `a_compare_browse_survives_two_steps_after_a_grid_scroll`
/// stays held on its second step.
pub(crate) fn ask_target_thumbnail(ask: &ThumbAsk<'_>, gen_now: u64, idx: usize) {
    if ask.film.defer_requests.get() {
        return;
    }
    let mut tp = ask.film.pending.borrow_mut();
    feed_visible_thumb(ask.tx, &mut tp, idx, gen_now, ask.rot.delta_of(idx), THUMB_PENDING_MAX);
}

/// Compare's one switch describes both resolved halves, never the single-view cursor.
pub(crate) fn sync_compare_source_labels(app: &MainWindow, a: Option<&Shot>, b: Option<&Shot>) {
    let a_raw = a.is_some_and(|s| s.has_raw);
    let b_raw = b.is_some_and(|s| s.has_raw);
    let a_fin = a.is_some_and(|s| s.has_jpg);
    let b_fin = b.is_some_and(|s| s.has_jpg);
    let raw_only = a_raw && b_raw && !a_fin && !b_fin;
    let af = a.filter(|s| s.has_jpg).and_then(Shot::finished_format);
    let bf = b.filter(|s| s.has_jpg).and_then(Shot::finished_format);
    let label = if raw_only {
        i18n::tr("Preview")
    } else if af.is_some() && af == bf {
        af.as_deref().unwrap()
    } else {
        i18n::tr("Images")
    };
    if app.get_cmp_has_raw() != (a_raw || b_raw) {
        app.set_cmp_has_raw(a_raw || b_raw);
    }
    if app.get_cmp_raw_only() != raw_only {
        app.set_cmp_raw_only(raw_only);
    }
    if app.get_cmp_finished_format().as_str() != label {
        app.set_cmp_finished_format(label.into());
    }
}

/// v0.8.125 (C4 / design-sweep Y40): WHICH half navigation may move, given the two pins.
///
/// ONE predicate, two callers. The WHEEL browse (`on_compare_browse`) has honoured the pin since
/// the v0.8.27 gesture contract; every other retarget path walked straight through it, and that
/// disagreement IS Y40 - the dot stays filled, the border stays accent, and the held half moves
/// anyway. Rather than teach the pin a second time, both paths now read this.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PinTarget {
    /// Neither half is held: a wheel browse moves BOTH in lockstep, a retarget takes the focused one.
    Both,
    /// Exactly one half is free (0 = A, 1 = B) - the only thing navigation is allowed to move.
    Only(i32),
    /// Both halves are held. Navigation has nothing to move, and says so.
    NoneFree,
}

pub(crate) fn unpinned_target(pin_a: bool, pin_b: bool) -> PinTarget {
    match (pin_a, pin_b) {
        (false, false) => PinTarget::Both,
        (true, false) => PinTarget::Only(1),
        (false, true) => PinTarget::Only(0),
        (true, true) => PinTarget::NoneFree,
    }
}

/// v0.8.126 (R5 / audit N13+N21): WHAT KIND of `current` move this was.
///
/// The choke point sees only a bare `usize`, so it structurally cannot tell a relative step from an
/// absolute jump - a held arrow legitimately presents a delta of up to FOUR (the scrub loop's
/// `steps < 4` bound), while a filmstrip click on the adjacent cell, Home/End at index 1, a grid
/// row step and next-unrated landing next door all present a delta of ONE. Any delta heuristic is
/// therefore provably wrong in both directions. So the INVOKERS tag their write, and the helper
/// reads the tag.
///
/// `Absolute` is the DEFAULT, and the helper resets to it after every consumption: an invoker that
/// forgets to tag degrades to v0.8.125's choke-point behaviour rather than to a silently wrong step.
/// That is what keeps L27's "no invoker can bypass it" true under the tag channel.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum NavKind {
    /// The invoker NAMED a destination: a filmstrip click, Home/End, a grid row, a Selection tile,
    /// `sel_jump`, next-unrated, a cull undo/redo. The safe default.
    #[default]
    Absolute,
    /// The invoker asked for a step from wherever you were. The free half then moves by the same
    /// signed delta from its own position. The Compare wheel applies that movement directly to
    /// the halves it browses.
    Relative,
}

/// v0.8.125 (C4): what ONE `current` -> half assignment should do.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Retarget {
    /// `current` already IS the focused half's shot - the steady state. Nothing was asked for, so
    /// nothing happens. This arm is also what keeps compare ENTRY from collapsing the two halves
    /// onto one shot: on entry `current` == the focused half's index by construction (both the `c`
    /// toggle and the Selection drag/menu set them together), so a PINNED focused half is never
    /// "retargeted" onto the shot it is already showing, and the free half keeps the distinct
    /// index it was given. That is the skeptic's A==B collapse, closed by the idle test itself.
    Idle,
    /// Assign `current` to this half - and FOCUS it, so navigation never goes dead on a held half.
    Assign(i32),
    /// v0.8.126 (R5): a RELATIVE step landed on a half that is NOT the focused one. Move that half
    /// from ITS OWN index by the same signed delta the invoker applied to `current` (payload = the
    /// resolved, clamped destination), focus it, and reconcile `current` onto it. Without the
    /// reconcile `current` would sit on a shot displayed in neither half - which is precisely the
    /// N12 [RED] shape, so the reconcile is not optional polish.
    Step(i32, usize),
    /// Both halves are held: refuse, and put `current` back where it was.
    Refuse,
}



/// v0.8.125 (C1 / design-sweep O1): what a compare half is ACTUALLY showing right now.
///
/// O1's bug is that nothing recorded this. `step_compare_feed` wrote a half's pixels only when a
/// frame existed, and wrote its NAME, RATING and FLAGS unconditionally - so a miss left shot 40's
/// pixels (and shot 40's aspect) under "IMG_0047", with 47's rating digit and flag glyph beside
/// them, nothing dimmed and nothing saying "Loading...". Recording which shot the pixels belong to
/// is what makes the labels and the pixels unable to disagree - and it is the same record the cull
/// gate and the zoom readout need, so there is ONE truth here rather than three.
///
/// v0.8.126 (R2 / audit N1+N14): ...and the record is (gen, idx)-keyed, like every other per-folder
/// latch in this app (`thumb_failed`, `fast_failed`, `roi.failed`). A bare index is not an identity:
/// a folder swap re-keys every index, so folder A's #41 pixels satisfied `shown_idx == want` for
/// folder B's #41 - the `Hold` arm held them, no scrim or pill mounted, and the cull gate certified
/// them as rateable. That is O1's exact misfire reconstructed across the swap boundary by the very
/// record introduced to close it. The generation makes the identity total.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct HalfFrame {
    /// The FOLDER generation those pixels were decoded under. `u64::MAX` = never presented, so a
    /// default record can never collide with a live generation.
    pub(crate) gen: u64,
    /// The shot whose pixels are presented - `-1` = none (cleared; there is nothing to judge).
    pub(crate) idx: i64,
    /// The presented texture's ORIENTED dims (0 for the unsupported placeholder).
    pub(crate) w: u32,
    pub(crate) h: u32,
    /// The frame came from the full-res DETAIL tier, not the upscaled fast proxy.
    pub(crate) detail: bool,
    /// The stored camera picture, and whether it finishes this half's fit.
    pub(crate) camera: Option<bool>,
    /// The source or sampled shape behind the visible zoom rectangle.
    pub(crate) shape: PhotoShape,
    /// The source selected when the zoom rectangle was established.
    pub(crate) raw_mode: bool,
}

impl Default for HalfFrame {
    fn default() -> Self {
        Self { gen: u64::MAX, idx: -1, w: 0, h: 0, detail: false, camera: None, shape: PhotoShape::default(), raw_mode: false }
    }
}

/// v0.8.125 (C1): what to do with one half this tick.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum HalfPresent {
    /// Recognised but undecodable: clear the pixels, show the broken-image glyph. The glyph DOES
    /// describe this shot, so rating or rejecting it stays legitimate - the single view's own rule.
    Unsupported,
    /// Present the wanted photo. Its texture sizes Fit and its zoom rectangle places the detail.
    Frame,
    /// No new frame, but the pixels on screen are ALREADY this shot's (its frame was evicted after
    /// it was presented). Hold them - they are the right photograph.
    Hold,
    /// No frame, and the pixels belong to a DIFFERENT shot: clear them, HOLD the aspect (the box
    /// must not lurch before the replacement lands) and say so. This is the arm O1 found missing.
    Clear,
}

/// v0.8.125 (C1): the per-half present decision. Pure - the whole matrix is a test.
///
/// v0.8.126 (R2): the `Hold` arm asks the FULL identity - the same folder generation AND the same
/// index. An index alone is not an identity across a swap (see [`HalfFrame`]).
pub(crate) fn half_present(
    unsupported: bool,
    has_frame: bool,
    shown_gen: u64,
    shown_idx: i64,
    want: usize,
    gen_now: u64,
) -> HalfPresent {
    if unsupported {
        HalfPresent::Unsupported
    } else if has_frame {
        HalfPresent::Frame
    } else if shown_gen == gen_now && shown_idx == want as i64 {
        HalfPresent::Hold
    } else {
        HalfPresent::Clear
    }
}

/// v0.8.126 (R8 [VD] / audit N17): where a NON-navigation "show me this shot" action lands.
///
/// Cull undo/redo and next-unrated are not navigation. They mutate first and then jump so the
/// change is visible, and in compare with both halves pinned C4's choke point refused that jump and
/// explained it with a sentence about pins - so the undo APPLIED, nothing on screen changed, and
/// the only feedback was a red herring. Worse, the toast is rate-limited: a photographer who reads
/// "refused", sees no change and presses Ctrl+Z again within 1.5 s walked a second, unrelated edit
/// off the stack in total silence. Bothpin is not an exotic state either - it is the DEFAULT of the
/// drag-two-shots-into-compare entry.
///
/// The skeptics converged on this shape rather than the architect's original unpin-everything
/// ruling: an undo's intent is rating restoration, not reconfiguring the comparison, so silently
/// breaking a deliberately-built pair is a bigger surprise than the refusal it replaces. Two arms
/// come before any of that, and they are why the `Held` arm is rare: if the shot is already the
/// FOCUSED half there is nothing to do at all, and if it is the OTHER half a focus move shows it
/// with no pin broken.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ShowShot {
    /// Not in compare, or a half is free: the ordinary primed-jump path shows it.
    Jump,
    /// It IS the focused half's shot - already on screen, in the half the user is judging.
    Shown,
    /// It is the OTHER half's shot: move FOCUS there (0 = A, 1 = B). No pin is broken.
    Focus(i32),
    /// Both halves are held and neither is showing it. The caller decides what its own verb owes
    /// the user here - undo/redo keep the pair and say so by name; next-unrated, which IS a
    /// go-to-a-shot intent, frees the non-focused half and announces that.
    Held,
}

/// v0.8.126 (R8 [VD]): pure, so every arm is a table row.
pub(crate) fn show_shot(
    compare: bool,
    pin_a: bool,
    pin_b: bool,
    focus: i32,
    idx: usize,
    a_idx: usize,
    b_idx: usize,
) -> ShowShot {
    if !compare {
        return ShowShot::Jump;
    }
    let focused_idx = if focus == 1 { b_idx } else { a_idx };
    if idx == focused_idx {
        return ShowShot::Shown;
    }
    let other = if focus == 1 { 0 } else { 1 };
    let other_idx = if other == 1 { b_idx } else { a_idx };
    if idx == other_idx {
        return ShowShot::Focus(other);
    }
    if unpinned_target(pin_a, pin_b) == PinTarget::NoneFree {
        ShowShot::Held
    } else {
        ShowShot::Jump
    }
}

/// v0.8.126 (R1 / audit N12 [RED]): **THE** compare cull identity - WHICH shot a cull key edits.
///
/// v0.8.125 shipped a gate that asked the FOCUSED HALF whether its pixels had caught up, and
/// mutators that then wrote `*current.borrow()`. Those were the same index only because
/// `step_compare_feed` re-synced `current` onto the focused half every tick; C4 moved that sync to
/// the TOP of the tick, above two more `current` writers (`step_scrub_advance`,
/// `step_wheel_advance`) and above every event handler that fires BETWEEN ticks. So a rating, a
/// flag or a MARK_REJECT could land on a shot displayed in NEITHER half and named in NEITHER pin
/// label - certified safe by the round's own new gate.
///
/// The fix is not a second conjunct on the gate: it is to stop having two answers. In compare the
/// cull target IS the focused half's index, full stop, and `current` goes back to being the single
/// view's cursor. Note what this signature does NOT take: `current`. That absence is the proof the
/// invariant is gone rather than re-asserted.
pub(crate) fn compare_cull_target(focus: i32, a_idx: usize, b_idx: usize) -> usize {
    if focus == 1 {
        b_idx
    } else {
        a_idx
    }
}

/// v0.8.126 (R1): may a cull key land on the focused compare half right now? False only when that
/// half's pixels ARE the shot its labels name, under the CURRENT folder generation (R2).
pub(crate) fn compare_cull_blocked(
    focus: i32,
    a_idx: usize,
    b_idx: usize,
    half_a: HalfFrame,
    half_b: HalfFrame,
    gen_now: u64,
) -> bool {
    let want = compare_cull_target(focus, a_idx, b_idx);
    let hf = if focus == 1 { half_b } else { half_a };
    hf.gen != gen_now || hf.idx != want as i64 || hf.camera == Some(false)
}

/// v0.8.125 (C1): may this half's LABELS (name, rating digit, flag glyph) be believed - and may a
/// cull key land on it? True exactly when the pixels describe the shot the labels name.
pub(crate) fn half_ready(p: HalfPresent) -> bool {
    !matches!(p, HalfPresent::Clear)
}

/// v1.0.0-rc (FIX 2026-09-07, round X2 / F3) — **MAY THIS COMPARE HALF SAY "Loading…"?**
///
/// THE BUG THIS CLOSES (audit finder B's B3): `cmp_loading_b` was `!half_ready(b_act)` — "is a frame
/// PRESENT", which is not "is one COMING". A far half whose full-res decode Err'd once latches in
/// `detail.failed`, and `step_prefetch_detail`'s `find` skips that latch for ever; the FAST tier
/// never asks for it either, because that tier's want set is the `lo..=hi` range around `c` and its
/// `displayed()` term is an exemption from a hold, never an addition (the drain's own note says so).
/// So a half the user pinned and browsed away from had NO producer left, nothing was in flight, and
/// the pill said "Loading…" for the life of the compare: **bound ∞**, with a log that says nothing.
///
/// A failed half shows what it has and says NO word — round 31's H9 (nothing beats a wrong
/// picture), and round 30's rule for loading words: a word that can be true while nothing is in
/// flight is a lie. Whether a failed compare half deserves a word of its OWN is the owner's
/// question (sheet 3.1), default none.
///
/// It is a FUNCTION rather than an `&&` written into each half's line for the reason the 09-06
/// ledger gives as its own instance: an inline predicate cannot be reached by a row, so it ships
/// unpinned. This one is reached by `the_loading_word_needs_something_in_flight`, and the wiring
/// by `a_failed_compare_half_does_not_say_loading`.
///
/// FALSIFIER (L28), RUN: drop the `&& !failed` term and the pure row reddens at `a half whose only
/// producer has given up is not loading`, while the rig row reads `THE FIX: a half with no producer
/// left shows what it has and says nothing`.
#[must_use]
pub(crate) fn half_says_loading(p: HalfPresent, failed: bool) -> bool {
    !half_ready(p) && !failed
}


/// v0.8.126 (R7 / audit N10): the widest number the compact focus badge may print. The zoom maths
/// is unbounded (small source + MAX_ZOOM + a 2x display reaches five and six digits); the CHIP is a
/// fixed width flanked by two filename labels, so the printed number is bounded to four digits and
/// the chip is then sized from that measured widest state. Four digits is not a fudge: 9999 % is
/// past any focus check anyone performs, and the zoom factor itself is unchanged.
pub(crate) const ZOOM_PCT_DISPLAY_MAX: i32 = 9999;

#[cfg(test)]
#[path = "comparison_tests.rs"]
mod tests;
