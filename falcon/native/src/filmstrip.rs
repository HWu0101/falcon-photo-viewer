//! Filmstrip scroll, drag and follow-current, the visible rows and their rebuild key.
//! `wire` registers the strip interactions and `frame` publishes the sampled view.
//!
//! WHO MOVES WHAT. The tick (`step_filmstrip`) decides: the glide's target, its mode (following the current
//! photo, a free scroll, a drag), the ends it stops at, and the window of tiles the model holds. It leaves that as a
//! [`Chase`]. The strip's place on screen is worked out once per picture ([`before_picture`], from the window's
//! "before rendering" hook): the same curve, read at the picture's own time, so a 120 or 144 Hz screen shows a new
//! place in every picture and not the tick's 62.5 a second. The tick never moves the strip: when it moves the window
//! of tiles, it re-expresses the place the strip is drawn at against the window's new first cell, so every photo
//! stays where it is drawn until the next picture. The rows belong to their photos (`tile_rows.rs`).
//!
//! Readable by others: `film_pos`, `film_base`, `film_dragging`, `film_follow`, `film_target`,
//! `last_film_key` and `film_model` share their cells with startup, folder swaps, thumbnail
//! scheduling and tile slides. Folder landing reads `free_scroll_at`.
//! `Shared::stamp_free_scroll` records a grid scroll in the same clock.
//! Compare calls `Shared::follow_filmstrip` or captures the same follow action before Shared is built.
use crate::folder_grid::{failed_thumbs_in, feed_visible_thumb, lookup_thumb, make_film_item};

use std::cell::OnceCell;

use crate::*;

pub(crate) struct State {
    pub(crate) film_pos: Rc<Cell<f32>>,
    pub(crate) film_base: Rc<Cell<i64>>,
    pub(crate) film_dragging: Rc<Cell<bool>>,
    film_drag_pos0: Rc<Cell<f32>>,
    pub(crate) film_follow: Rc<Cell<bool>>,
    pub(crate) free_scroll_at: Rc<Cell<Option<Instant>>>,
    pub(crate) film_target: Rc<Cell<f32>>,
    film_clamp: Rc<Cell<(f32, f32)>>,
    pub(crate) last_film_key: Rc<RefCell<FilmKey>>,
    pub(crate) film_model: Rc<slint::VecModel<FilmItem>>,
    local: Local,
}



#[derive(Default)]
struct Local {
    last_tick: OnceCell<Cell<Instant>>,
}

impl State {
    pub(crate) fn follow_command(&self) -> impl Fn() + 'static {
        let film_follow = self.film_follow.clone();
        move || resume_follow(&film_follow)
    }

    pub(crate) fn new(start0: usize) -> Self {
        // Filmstrip scroll state. `film_pos` is the animated fractional position at the strip
        // centre; `film_base` is the virtualized model's first ABSOLUTE index. The strip only
        // auto-centres on the current shot while `film_follow` is true (photo navigation);
        // wheel/drag OVER the strip set it false and free-scroll toward `film_target` instead,
        // WITHOUT changing the photo (click a thumb to select). Dragging drives film_pos directly.
        let film_pos = Rc::new(Cell::new(start0 as f32));
        let film_base = Rc::new(Cell::new(0i64));
        let film_dragging = Rc::new(Cell::new(false));
        let film_drag_pos0 = Rc::new(Cell::new(0f32));
        let film_follow = Rc::new(Cell::new(true));
        // Date taken sort: the last free scroll of the filmstrip or the grid (`support::scrolled_lately`).
        let free_scroll_at = Rc::new(Cell::new(None::<Instant>));
        let film_target = Rc::new(Cell::new(start0 as f32));
        // v0.8.179 (W4 wave-2 tail 2): the strip's legal position range, published each tick by
        // `step_filmstrip` from its own `clamp_pos` and read by the strip's three input handlers, which
        // must know whether a gesture can move the strip at all before they stamp the input clock. Seeded
        // WIDE OPEN so an event that arrives before the first strip tick still stamps — the conservative
        // direction (a stamp too many costs a park; a stamp too few costs the gesture its protection).
        let film_clamp = Rc::new(Cell::new((0.0f32, f32::MAX)));
        // v0.8.129 (W1-1): + a seventh slot, `select_gen` — the filmstrip repaints on a Ctrl+click.
        // The folder-swap reset literal (on this trunk, `ViewReset::reset_for_swap`) widens in LOCKSTEP
        // — a shorter tuple there would not compile, which is the point of keeping them the same shape.
        let last_film_key = Rc::new(RefCell::new((
            i64::MIN,
            u64::MAX, // v0.8.187 (Y1): the fast tier's ARRIVAL generation, not its length
            usize::MAX,
            usize::MAX,
            u64::MAX,
            u64::MAX,
            u64::MAX,
        )));
        let film_model = Rc::new(slint::VecModel::<FilmItem>::default());
        Self {
            film_pos, film_base, film_dragging, film_drag_pos0, film_follow, free_scroll_at,
            film_target, film_clamp, last_film_key, film_model,
            local: Local::default(),
        }
    }

}

fn resume_follow(film_follow: &Cell<bool>) {
    film_follow.set(true);
}

/// THE STRIP IS LET GO AFTER A DRAG: it rests where the last movement put it. The tick copies a drag's place into
/// the free scroll's target only when it runs, so a last movement and the release between two ticks would leave the
/// target at the place before that movement, and the strip, already drawn under the pointer, would glide back to it.
/// Here the place of the last movement, kept within the ends as the tick keeps it, becomes the target, and the
/// glide the pictures read ([`Chase`]) stands at it, so a picture before the next tick draws that place too. A press
/// that never moved the strip (a click) changes nothing.
pub(crate) fn end_drag(film: &Film, film_pos: &Cell<f32>, film_target: &Cell<f32>, film_dragging: &Cell<bool>, film_clamp: &Cell<(f32, f32)>) {
    if !film_dragging.replace(false) {
        return;
    }
    let (lo, hi) = film_clamp.get();
    let place = film_pos.get().max(lo).min(hi);
    film_pos.set(place);
    film_target.set(place);
    if let Some(chase) = film.strip_chase.get() {
        film.strip_chase.set(Some(Chase { pos: place, to: place, follow: false, ..chase }));
    }
}

impl Shared {
    pub(crate) fn follow_filmstrip(&self) {
        resume_follow(&self.filmstrip.film_follow);
    }

    pub(crate) fn stamp_free_scroll(&self, now: Instant) {
        self.filmstrip.free_scroll_at.set(Some(now));
    }
}

pub(crate) fn wire(app: &MainWindow, shared: &Shared) {
    // Click a thumb → SELECT it (map the click x back through the row offset + model base).
    // The strip is NOT re-centred (film_follow stays false), so the picked thumb stays put.
    // G3: the jump is PRIMED (nav_dir + immediate cur_atomic + front-pushed proxy decode).
    let film_clicked = shared.clone();
    let awz_fc = app.as_weak();
    app.on_film_clicked(move |mx, my| {
        let pj_fc = film_clicked.navigation.prime_jump();
        let len_fc = &film_clicked.photos.len;
        let fbase_fc = &film_clicked.filmstrip.film_base;
        let ff_fc = &film_clicked.filmstrip.film_follow;
        let nav_ok_fc = || film_clicked.compare_navigation_allowed();
        let refuse_fc = || film_clicked.refuse_compare_navigation();
        if let Some(a) = awz_fc.upgrade() {
            if a.get_photo_popup_open() { return; }
            // v0.8.135 (W2c, owner-ruled): THE GAPS ARE EMPTY SPACE, and the strip already draws
            // them that way. `floor((mx - off) / 128)` answered with the thumb to the LEFT of an
            // 8px gap, so a click in the visible space between two photographs navigated to one of
            // them while the hover site — which has always tested `frac < 120/128` — showed no lift
            // there at all. One geometry now answers both (`support::film_cell_at`; the Slint side
            // reads the same fraction through `film-thumb-frac`), and a gap click clears the
            // selection like every other genuine empty space in the app. The BELOW-THUMBS band (the
            // strip floor under the 11..91px thumb row) is the same answer for the same reason [VD].
            let hit = support::film_cell_at(mx, my, a.get_film_offset_px());
            let support::FilmHit::Thumb(k) = hit else {
                if !a.get_compare() && !a.get_immersive() && !a.get_modal_open() {
                    a.invoke_clear_selection();
                }
                return;
            };
            let idx = fbase_fc.get() + k;
            let len = len_fc.load(Ordering::Relaxed) as i64;
            if photo_open::pending_direction(idx, len as usize, photo_open::pending_edges(&a)) != 0 {
                if !nav_ok_fc() { refuse_fc(); return; }
                pj_fc(if idx < 0 { 0 } else { len as usize - 1 });
                photo_open::hold_boundary(&a, idx, len as usize);
                return;
            }
            // A Compare whose halves each have their own stretch shows only the stretch of the half on screen
            // (`library_open::shown_span`): a cell beyond it is empty space, as past the strip's ends.
            let shown = crate::library_open::shown_span(*film_clicked.photos.current.borrow(), len.max(0) as usize);
            if idx >= 0 && idx < len && shown.contains(&(idx as usize)) {
                // v0.8.126 (judge-first l / audit N11): ask BEFORE priming. `prime_jump` aims
                // `nav_dir`, stores `cur_atomic` and FRONT-PUSHES a costly decode (~1 s on the
                // HEIC lane); the tick's refusal reverts only `current`, so repeat-clicking a
                // filmstrip against two pins burned the pool on frames nobody would ever see.
                if !nav_ok_fc() {
                    refuse_fc();
                    return;
                }
                ff_fc.set(false);
                film_clicked.prime_photo_click(&a, idx as usize);
            } else if !a.get_compare() && !a.get_immersive() && !a.get_modal_open() {
                // v0.8.129 (W1-5): a click PAST THE ENDS of the strip. Every 128px cell inside the
                // folder's range maps to a photo, so this is the filmstrip's ONLY genuine empty
                // space — and it was a silent no-op. It clears the selection now, through the one
                // shared body (which owns the fallback and the recovery offer). On a folder that
                // fills the strip there is no such space at all: Esc and the menus are the reliable
                // paths, and the tester doc says so.
                a.invoke_clear_selection();
            }
        }
    });
    // v0.8.38 (G7): the sort menu's "Scroll to current" re-engages the strip's follow-current — the
    // tick then lerps film_pos back onto the current shot (re-centring the strip after a manual
    // scroll). v0.8.52 (owner fix 2): it ALSO recenters the folder-grid dock — poking the shared
    // recenter cell back to was-open=false makes the next grid tick recenter exactly like a fresh
    // open (a no-op while the dock is closed; step_folder_grid re-arms the cell either way).
    let film_recenter = shared.clone();
    app.on_film_recenter(move || {
        let ff_rc = &film_recenter.filmstrip.film_follow;
        let recenter_grid_fc = || film_recenter.recenter_grid();
        ff_rc.set(true);
        recenter_grid_fc();
    });
    // Wheel OVER the strip → smoothly scroll the strip itself (no photo change, no centring).
    // ── v0.8.179 (W4 wave-2 tail): THE FILM STRIP STAMPS THE INPUT CLOCK ────────────────────────
    // Skeptic A, O-2: the strip's direct-manipulation gestures changed `current` only incidentally,
    // so they stamped NEITHER clock and got zero park protection. They are the same class as the
    // stage pan and the panel scroll: the hand is on the app, moving pixels under the cursor, while
    // the speculative burst competes for the renderer's queue. Same one-line shape as `on_pan_move`.
    //
    // v0.8.179 (wave-2 tail 2, verifier O-3): there are THREE of them, not two — the wave-2 tail's
    // enumeration missed `on_film_seek`, the mini scrollbar's press-drag (wired `moved => pressed`
    // in main_window.slint), which is as direct a manipulation as the other two. All three stamp.
    //
    // PARKING COSTS THE STRIP NOTHING: it draws THUMBS, and the thumb pipeline is untouched by every
    // hold in this round.
    //
    // WHAT RELEASES THE POSTURE AFTERWARDS (v0.8.179 wave-2 tail 2, verifier Y-1 note): the browse
    // that follows. The wave-2 tail claimed "if the drag's follow machinery moves `current`, the
    // motion clock restamps" — THAT PATH DOES NOT EXIST. `on_film_drag_move` sets
    // `film_follow = false` and never touches `current`; scrolling the strip is deliberately not a
    // navigation. The release comes from the NEXT deliberate nav — a click on a strip thumb
    // (`film-clicked` → `prime_jump`), an arrow key, a stage wheel — each of which stamps the motion
    // clock and takes the posture back on the following tick, or from the 3 s tail if the user just
    // stops.
    let film_scroll = shared.clone();
    app.on_film_scroll(move |dir| {
        let ff_fs = &film_scroll.filmstrip.film_follow;
        let ftgt_fs = &film_scroll.filmstrip.film_target;
        let li_fs = film_scroll.navigation_input_stamp();
        let fsa_fs = &film_scroll.filmstrip.free_scroll_at;
        let fclamp_fs = &film_scroll.filmstrip.film_clamp;
        if dir == 0 {
            return; // v0.8.127: an inert wheel event must not un-follow the strip either
        }
        // v0.8.179 (wave-2 tail 2, verifier Y-1): …and neither must a notch against a strip that is
        // already hard against an end, which is the same no-op class the zoom fix removed one tail
        // ago. The tick clamps `film_target` on its next pass, so the strip would not move — but the
        // stamp had already armed the posture for a gesture the app was about to discard. Both the
        // stamp AND the write are skipped, so an end-stop notch is exactly the no-op it looks like.
        let Some(next) = support::film_scroll_target(
            ftgt_fs.get(),
            ftgt_fs.get() + dir as f32 * 2.0, // ~2 thumbs/notch; tick lerps + clamps
            fclamp_fs.get(),
        ) else {
            return;
        };
        li_fs.set(Instant::now());
        fsa_fs.set(Some(Instant::now()));
        ff_fs.set(false);
        ftgt_fs.set(next);
    });
    // Drag the strip → scroll it 1:1 with the cursor (no photo change; click to select).
    let film_drag_start = shared.clone();
    app.on_film_drag_start(move || {
        let fp0_ds = &film_drag_start.filmstrip.film_drag_pos0;
        let fpos_ds = &film_drag_start.filmstrip.film_pos;
        let fdrag_ds = &film_drag_start.filmstrip.film_dragging;
        // From where the strip is drawn: a strip grabbed mid-glide is a picture or two ahead of the tick's place.
        fp0_ds.set(film_drag_start.thumbnails.film.strip_drawn.get().unwrap_or(fpos_ds.get()));
        fdrag_ds.set(false); // start clean — the real drag arms on the first `moved` (belt-and-suspenders)
    });
    // v0.8.179 (W4 wave-2 tail): the strip drag stamps the input clock — see `on_film_scroll` above.
    //
    // DELIBERATELY UNGUARDED, unlike the wheel and the seek (v0.8.179 wave-2 tail 2): this gesture
    // carries a PRESS. `film_dragging` is true from `film-drag-start` to `film-drag-end`, so the hand
    // is demonstrably on the app for its whole duration whether or not the strip has run out of
    // room to move — which is precisely the press state the wheel and the scrollbar handler do not
    // have, and the reason they need the geometric test instead. A drag against the end is still a
    // drag.
    let film_drag_move = shared.clone();
    let film_drag_window = app.as_weak();
    app.on_film_drag_move(move |dx| {
        let fpos_dm = &film_drag_move.filmstrip.film_pos;
        let fp0_dm = &film_drag_move.filmstrip.film_drag_pos0;
        let fdrag_dm = &film_drag_move.filmstrip.film_dragging;
        let ff_dm = &film_drag_move.filmstrip.film_follow;
        let li_dm = film_drag_move.navigation_input_stamp();
        let fsa_dm = &film_drag_move.filmstrip.free_scroll_at;
        li_dm.set(Instant::now());
        fsa_dm.set(Some(Instant::now()));
        fdrag_dm.set(true);
        ff_dm.set(false);
        fpos_dm.set(fp0_dm.get() - dx / 128.0); // unclamped; the tick clamps to the ends
        // The next picture draws the strip under the pointer (`before_picture` reads the place just set).
        if let Some(app) = film_drag_window.upgrade() {
            app.window().request_redraw();
        }
    });
    let film_drag_end = shared.clone();
    app.on_film_drag_end(move || {
        let strip = &film_drag_end.filmstrip;
        end_drag(&film_drag_end.thumbnails.film, &strip.film_pos, &strip.film_target, &strip.film_dragging, &strip.film_clamp);
    });
    // v0.8.27: classify a strip press's drag vector (dx, dy from the press point) ONCE past the
    // ~10px slop — the pure, unit-tested film_drag_classify behind a Slint bridge. The strip's
    // TouchArea stores the answer for the whole press (sticky — its call site documents that
    // contract). Reads film-cone-deg LIVE per call, so the DEVELOPER slider tunes the drag feel
    // with no restart: mostly-horizontal → the native scrub; within ±cone of straight UP → the
    // shared Selection compare-drag; downward/ambiguous → horizontal, always.
    let awz_cl = app.as_weak();
    app.on_film_classify(move |dx, dy| {
        let cone = awz_cl.upgrade().map(|a| a.get_film_cone_deg()).unwrap_or(20);
        film_drag_classify(dx, dy, FILM_DRAG_SLOP, cone as f32).as_i32()
    });
    // Scrollbar under the strip → free-scroll toward the chosen fraction of the folder (the tick's
    // film_target lerp gives the smooth glide; follow turns back on with the next deliberate nav).
    // v0.8.179 (W4 wave-2 tail 2, verifier O-3): the THIRD strip gesture, missed by the tail's
    // enumeration. A scrollbar press-drag is 1:1 direct manipulation of the strip, so it stamps the
    // input clock like the other two — guarded by the same no-op test as the wheel, because a
    // scrollbar dragged past either end (or jiggled inside the thumb's own dead zone) reports a
    // fraction that lands exactly where the strip already is.
    let film_seek = shared.clone();
    app.on_film_seek(move |frac| {
        let ff_sk = &film_seek.filmstrip.film_follow;
        let ftgt_sk = &film_seek.filmstrip.film_target;
        let li_sk = film_seek.navigation_input_stamp();
        let fsa_sk = &film_seek.filmstrip.free_scroll_at;
        let fclamp_sk = &film_seek.filmstrip.film_clamp;
        // Seek and draw use the same legal travel, including the room for end controls.
        let (start, end) = fclamp_sk.get();
        if end > start && end != f32::MAX {
            let Some(next) = support::film_scroll_target(
                ftgt_sk.get(),
                start + frac.clamp(0.0, 1.0) * (end - start),
                fclamp_sk.get(),
            ) else {
                return;
            };
            li_sk.set(Instant::now());
            fsa_sk.set(Some(Instant::now()));
            ff_sk.set(false);
            ftgt_sk.set(next);
        }
    });

    {
        // v0.8.27: typed filmstrip compare-cone (the DEVELOPER CustomSeg's Custom slot). Parse-
        // rejecting like the other custom setters (garbage/blank leaves the value untouched); a
        // trailing ° from re-typing the shown value is tolerated. Clamps 5..45 — a degenerate cone
        // would be untriggerable (0) or swallow the horizontal scrub (>45). LIVE: the classifier
        // reads film-cone-deg per gesture; persistence rides the ~1 s periodic save (build_settings).
        let awz = app.as_weak();
        app.on_set_film_cone_custom(move |t| {
            if let (Ok(v), Some(a)) = (t.trim().trim_end_matches('°').trim().parse::<f32>(), awz.upgrade()) {
                if v.is_finite() {
                    a.set_film_cone_deg((v.round() as i32).clamp(5, 45));
                }
            }
        });
    }
}

pub(crate) fn seed_frame_clock(shared: &Shared, now: Instant) {
    assert!(shared.filmstrip.local.last_tick.set(Cell::new(now)).is_ok());
}

pub(crate) fn frame(frame: &Frame<'_>, view: window_state::View<'_>, now: Instant, limits: support::EfficiencyLimits) -> bool {
    let app = frame.app;
    let c = view.current;
    let len = view.len;
    let gen_now = view.generation;
    let shots_now = view.shots;
    let folders_t = &frame.shared.photos.folders;
    let fast_t = &frame.shared.thumbnails.fast;
    let film_t = &frame.shared.thumbnails.film;
    let thumb_gen_t = &frame.shared.thumbnails.thumb_gen;
    let thumb_req_t = &frame.shared.thumbnails.request;
    let fast_gen_t = &frame.shared.thumbnails.fast_gen;
    let review_t = &*frame.shared.photos.review;
    let sel_gen_t = &frame.shared.review_selection.sel_gen;
    let select_t = &frame.shared.review_selection.select_set; // the tile feed reads the selection
    let select_gen_t = &frame.shared.review_selection.select_gen; // and its own invalidation slot, in each of the three tile surfaces' keys
    let strip = &frame.shared.filmstrip;
    let film_last_tick = strip.local.last_tick.get().unwrap();
    let film_pos_t = &strip.film_pos;
    let film_base_t = &strip.film_base;
    let film_dragging_t = &strip.film_dragging;
    let film_follow_t = &strip.film_follow;
    let film_target_t = &strip.film_target;
    let film_clamp_t = &strip.film_clamp; // v0.8.179 (wave-2 tail 2): published by step_filmstrip
    let fk_t = &strip.last_film_key;
    let film_model = &strip.film_model;
    let rot_t = &frame.shared.photos.rot;

    // 8-film) filmstrip window (smooth virtualized scroll; see fn doc above).
    // v0.8.142 (POSTURE T1): the strip's position is sampled either side of the step, because
    // "is the glide still running" has to be MEASURED — the step's own end-clamp means a
    // predicted answer is wrong at both ends of every folder (see `support::film_glided`).
    let film_pos_before = film_pos_t.get();
    step_filmstrip(
        app, c, len, now, film_last_tick, gen_now, shots_now, &folders_t.row().tile_plan.borrow(), &fast_t.cache, film_t, // v0.8.32 (§64): &Film
        thumb_gen_t, thumb_req_t, fast_gen_t, review_t, review_t, sel_gen_t, select_t, select_gen_t,
        film_pos_t, film_base_t, film_dragging_t, film_follow_t, film_target_t,
        // v0.8.179 (W4 wave-2 tail 2): the clamp bounds, out — the strip's input handlers ask
        // `support::film_scroll_target` with them so an end-stop gesture stamps nothing.
        film_clamp_t, fk_t,
        film_model, rot_t, limits.thumbs,
    );
    support::film_glided(film_pos_before, film_pos_t.get())
}

/// The strip's cell pitch, a 120 px tile and its 8 px gap, and the first cell's centre within the row.
const PITCH: f32 = 128.0;
const CELL0: f32 = 60.0;

/// THE GLIDE AS THE TICK LEFT IT, for the pictures drawn until the next tick.
///
/// The tick's step moves `film_pos` a part of the way to its target, `1 - 0.65^(60 dt)` of what is left, `dt` being
/// the time since the tick before. That is one curve: from a place `pos` at a time `at`, the strip is at
/// `pos + (to - pos) * (1 - 0.65^(60 (t - at)))` at any later time `t`, and the next tick's own step lands on that
/// same curve at its own time. So a picture asks the curve for its own time ([`Chase::place`]) and the strip is
/// drawn there: the curve, where it ends and what is drawn at rest are the tick's, and only how often the curve is
/// looked at changes (once a picture, not once a tick).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Chase {
    /// The tick's time and the place it left the strip at (`film_pos`).
    at: Instant,
    pos: f32,
    /// Where the glide goes: the current photo while the strip follows it, the free target (already kept within the
    /// ends) otherwise, and `pos` itself for a drag, which the pointer moves.
    to: f32,
    /// Following the current photo: every place is kept within the ends, as the tick's step keeps it.
    follow: bool,
    /// The ends, as the tick's step published them (`film_clamp`).
    ends: (f32, f32),
    /// The strip's width in app px and the window's scale, for the row's offset.
    w: f32,
    sf: f32,
    /// The model's cells each side of the middle, how many it holds, and the cells of half the strip's width.
    half: i64,
    count: usize,
    vis_half: f32,
    /// The list the tick saw, for a picture that has to move the window of tiles itself.
    c: usize,
    len: usize,
    generation: u64,
    scope: support::ThumbScope,
}

impl Chase {
    fn within(&self, p: f32) -> f32 {
        p.clamp(self.ends.0, self.ends.1)
    }

    /// The strip's place in a picture drawn at `now`. At the tick's own time it is the tick's place, to the bit.
    pub(crate) fn place(&self, now: Instant) -> f32 {
        let dt = now.saturating_duration_since(self.at).as_secs_f32().min(0.25);
        let p = self.pos + (self.to - self.pos) * (1.0 - 0.65f32.powf(dt * 60.0));
        if self.follow { self.within(p) } else { p }
    }

    /// Whether the glide still has a way to go: the tick's next step would move the strip.
    pub(crate) fn live(&self) -> bool {
        (if self.follow { self.within(self.to) } else { self.to }) != self.pos
    }

    /// The row's `x` (`film-offset-px`) that draws the place `pos` at the strip's middle, the model's first cell
    /// being `base`. On a whole real pixel (the corner audit's finding 5, 22 November 2026): half the strip's width
    /// put the row half a real pixel off across in a window of odd real width, every thumbnail's sides soft. The
    /// tiles' 128 px pitch is whole real pixels at every scale offered, so each tile stands on whole pixels; the row
    /// moves by less than one.
    fn offset(&self, pos: f32, base: i64) -> f32 {
        ((self.w / 2.0 - ((pos - base as f32) * PITCH + CELL0)) * self.sf).round() / self.sf
    }

    /// The thumb reaches each end even though the strip cannot centre the end photos.
    fn frac(&self, pos: f32) -> f32 {
        let (start, end) = self.ends;
        if end > start { ((pos - start) / (end - start)).clamp(0., 1.) } else { 0. }
    }
}

/// ONCE PER PICTURE, before it is drawn (`window_render.rs`, the "before rendering" hook; a rig calls it after its
/// tick): the strip is put where its glide is at `now`. Writes the row's offset and the scrollbar's thumb; whether
/// the glide still runs, for which the caller asks for the next picture. A drag draws the place the pointer has
/// just set. `rows`: asked to move the window of tiles to a first cell when the place has run two cells or more
/// past the window the tick left (a far glide covers up to 19% of its way between a tick and the picture after it;
/// the window has two spare cells each side, and one cell of difference always fits: `half` is at least the cells of
/// half the strip's width and two more). The window and the offset change together, here as in the tick's step: a
/// click and the hover read both.
pub(crate) fn before_picture(
    app: &MainWindow,
    film: &Film,
    film_pos: &Cell<f32>,
    film_dragging: &Cell<bool>,
    film_base: &Cell<i64>,
    now: Instant,
    rows: impl FnOnce(&Chase, i64, f32),
) -> bool {
    let Some(chase) = film.strip_chase.get() else { return false };
    let dragging = film_dragging.get();
    let pos = if dragging { chase.within(film_pos.get()) } else { chase.place(now) };
    let wanted = pos.round() as i64 - chase.half;
    if (wanted - film_base.get()).abs() >= 2 {
        rows(&chase, wanted, pos);
    }
    app.set_film_offset_px(chase.offset(pos, film_base.get()));
    app.set_film_frac(chase.frac(pos));
    film.strip_drawn.set(Some(pos));
    !dragging && chase.live()
}

impl Shared {
    /// The window's own call of [`before_picture`], with the rows made from what the window holds. A list the
    /// tick has not seen yet (a landing since) is left to the tick's step, which takes the window there.
    pub(crate) fn strip_before_picture(&self, app: &MainWindow, now: Instant) -> bool {
        let strip = &self.filmstrip;
        let film = &*self.thumbnails.film;
        before_picture(app, film, &strip.film_pos, &strip.film_dragging, &strip.film_base, now, |chase, base, pos| {
            let (shots, generation) = {
                let live = self.photos.shots.lock().unwrap_or_else(|e| e.into_inner());
                ((*live).clone(), self.folder_opening.generation().load(Ordering::Relaxed))
            };
            let review = &*self.photos.review;
            let row = self.photos.folders.row();
            // A picture is not drawn from inside a step that holds one of these, but nothing here may ever panic.
            let (Ok(plan), Ok(_), Ok(_), Ok(_), Ok(_), Ok(_)) = (
                row.tile_plan.try_borrow(),
                film.thumbs.try_borrow(),
                film.pending.try_borrow_mut(),
                film.slide.try_borrow(),
                self.thumbnails.fast.cache.try_borrow(),
                strip.last_film_key.try_borrow_mut(),
            ) else {
                return;
            };
            if generation != chase.generation || shots.len() != chase.len
                || self.review_selection.select_set.try_borrow().is_err()
                || crate::review_store::Values::<i32>::try_read(review).is_err()
                || crate::review_store::Values::<u8>::try_read(review).is_err()
            {
                return;
            }
            picture_rows(
                app, chase, base, pos, shots.as_slice(), &plan, &self.thumbnails.fast.cache, film,
                &self.thumbnails.thumb_gen, &self.thumbnails.request, &self.thumbnails.fast_gen, review, review,
                &self.review_selection.sel_gen, &self.review_selection.select_set, &self.review_selection.select_gen,
                &strip.film_base, &strip.last_film_key, &strip.film_model, &self.photos.rot,
            );
        })
    }
}

/// The window of tiles moved for a picture, to the first cell `base`, the strip's middle being at `pos`
/// ([`before_picture`]'s `rows`): the tick's own rows, of the list and the mode's thumbnails the tick last saw
/// (`chase`), from the same stores its step reads.
pub(crate) fn picture_rows(
    app: &MainWindow,
    chase: &Chase,
    base: i64,
    pos: f32,
    shots: &[Shot],
    plan: &falcon_decode::TileNumberPlan,
    cache: &RefCell<FastCache>,
    film: &Film,
    thumb_gen: &Cell<u64>,
    thumb_req: &Sender<support::ThumbReq>,
    fast_gen: &Cell<u64>,
    ratings: &dyn crate::review_store::Values<i32>,
    marks: &dyn crate::review_store::Values<u8>,
    sel_gen: &Cell<u64>,
    select: &RefCell<support::SelectSet>,
    select_gen: &Cell<u64>,
    film_base: &Cell<i64>,
    last_film_key: &RefCell<FilmKey>,
    film_model: &slint::VecModel<FilmItem>,
    rot: &RotState,
) {
    Rows {
        app, c: chase.c, len: chase.len, gen_now: chase.generation, shots, plan, cache, film, thumb_gen, thumb_req,
        fast_gen, ratings, marks, sel_gen, select, select_gen, film_base, last_film_key, film_model, rot,
        scope: chase.scope,
    }
    .sync(base, chase.count, pos, chase.vis_half);
}

/// 8-film) filmstrip window: SMOOTH virtualized scroll. `film_pos` is the fractional position at the
/// strip centre; the model is a window [base, base+count) positioned by a pixel offset. Follows the
/// current shot while `film_follow`, else free-scrolls to `film_target`. Rebuilt only when the key changes.
/// v1.0 MERGE: the filmstrip rebuild SIGNATURE, named. Seven slots, in this order:
/// `(film_base, fast_gen, current, count, sel_gen, thumb_gen, select_gen)` — the memo
/// `step_filmstrip` compares to decide whether the strip's model needs rebuilding at all.
///
/// It gets a name for two reasons and both are the merge's. It is spelled in FOUR places now
/// (the strip state's initializer, this step's parameter, `view::ViewReset`'s bundle field and that
/// bundle's swap sentinel), the mac branch's copy of it went STALE against trunk's v0.8.187 (Y1)
/// re-typing of slot 1 from `cache.len()` to the fast tier's arrival counter, and a seven-slot
/// tuple inside an `Rc<RefCell<…>>` is over clippy's `type_complexity` threshold anyway. One alias:
/// the next slot is one edit, and a mismatch is still the compile error the bundle's doc promises.
pub(crate) type FilmKey = (i64, u64, usize, usize, u64, u64, u64);

/// Build only the bounded tile model, including its facts and continuation cells.
/// `shown`: the places the strip shows (`library_open::shown_span`); a cell of the list outside them is empty.
pub(crate) fn filmstrip_items(
    base: i64,
    count: usize,
    len: usize,
    shown: std::ops::Range<usize>,
    edges: (bool, bool),
    mut make: impl FnMut(usize) -> FilmItem,
) -> Vec<FilmItem> {
    let mut items: Vec<_> = (0..count).map(|slot| {
        let idx = base + slot as i64;
        if idx < 0 || idx >= len as i64 {
            return if idx == -1 || idx == len as i64 { photo_open::pending_tile(idx, len, edges) }
                else { FilmItem::default() };
        }
        if !shown.contains(&(idx as usize)) { return FilmItem::default(); }
        make(idx as usize)
    }).collect();

    let (low, high) = (shown.start as i64, shown.end as i64);
    let first = base.clamp(low, high) as usize;
    let end = (base + count as i64).clamp(low, high) as usize;
    crate::library_open::film_dividers(first..end, |idx, name| {
        let item = &mut items[(idx as i64 - base) as usize];
        item.divider_before = true;
        item.divider_name = name.into();
    });
    items
}

pub(crate) fn step_filmstrip(
    app: &MainWindow,
    c: usize,
    len: usize,
    now: Instant,
    film_last_tick: &Cell<Instant>,
    gen_now: u64,
    shots: &[Shot],
    plan: &falcon_decode::TileNumberPlan, // v0.8.85: the folder-aware number-chip plan → make_film_item
    cache: &RefCell<FastCache>,
    // v0.8.32 (§64): the film/thumbnail-tier subsystem — the strip reads `film.thumbs` (fill/show),
    // `film.pending` (dedup), and `film.failed` (the (gen,idx) skip). Was three separate &-params
    // (thumb_cache, thumb_pending, thumb_failed). `thumb_gen`/`thumb_req` stay individual (out of Film).
    film: &Film,
    thumb_gen: &Cell<u64>,
    thumb_req: &Sender<support::ThumbReq>, // v0.8.0: (idx, gen, manual delta, explicit) — worker composes
    // v0.8.187 (Y1): the fast tier's monotonic ARRIVAL generation (the `thumb_gen` twin). The
    // tile feed serves a cached FAST frame as its stopgap, so a landing changes what this surface
    // should show; a length key could not see one once the cache was full. See `step_upload_drain`.
    fast_gen: &Cell<u64>,
    ratings: &dyn crate::review_store::Values<i32>,
    marks: &dyn crate::review_store::Values<u8>,
    sel_gen: &Cell<u64>,
    // v0.8.129 (W1-1): the transient selection + ITS OWN generation counter. `select_gen` widens
    // this rebuild key so a Ctrl+click repaints the strip — and it is deliberately NOT `sel_gen`,
    // which arms the persistence flush (a measured 5-10 ms O(shots) rebuild+compare per bump): a
    // click-sweep down a 12k-shot folder would hitch on every notch.
    select: &RefCell<support::SelectSet>,
    select_gen: &Cell<u64>,
    film_pos: &Cell<f32>,
    film_base: &Cell<i64>,
    film_dragging: &Cell<bool>,
    film_follow: &Cell<bool>,
    film_target: &Cell<f32>,
    // v0.8.179 (W4 wave-2 tail 2, verifier Y-1): the `(lo, hi)` this step's own `clamp_pos` applies,
    // published for the strip's INPUT handlers. They have to answer "would this gesture move the
    // strip at all?" before they stamp the input clock, and the only honest way to answer it is with
    // the bounds the tick is about to clamp with — not a second copy of the geometry.
    film_clamp: &Cell<(f32, f32)>,
    last_film_key: &RefCell<FilmKey>, // v0.8.187 (Y1): slot 1 is `fast_gen` now, not `cache.len()`
    film_model: &slint::VecModel<FilmItem>,
    rot: &RotState, // v0.8.0: the delta each thumb request carries
    // 2026-10-27 (round 2b): the mode's thumbnails. "Visible only" asks for the cells on screen; the
    // model keeps its two extra cells each side, so a glide never shows a missing cell.
    scope: support::ThumbScope,
) {
    let pitch = PITCH; // 120 px cell + 8 px spacing
    // v0.8.120 (design-sweep O16): the STRIP's width, not the stage's. The filmstrip is not inside
    // the [grid dock | stage] row — it is a full-width sibling below it (fsinner, x=0, width 100%) —
    // so every quantity derived here was short by the dock's width: the current thumb centred at
    // stage_w/2 (196px left of the strip's middle on a 1920px window with the default 392px dock,
    // growing with the splitter), the virtualized window ended ~72px short of the right edge, and
    // both seek-bar fractions were computed against a viewport narrower than the one on screen.
    // `strip-w` is WINDOW width (the owner-ruled centring basis, and what the strip's own
    // documented contract — "the current thumb sits at the strip's centre" — plus the
    // window-centred bottom edge pill already assume).
    let w = app.get_strip_w();
    let vis_half = w / (2.0 * pitch); // half the viewport, in cells
    // Leave one more cell at an end with a loading tile or a sibling button.
    let edges = photo_open::display_edges(app);
    // What the strip shows: the whole list, or the stretch of the Compare half on screen (`library_open::shown_span`),
    // whose ends are the strip's ends.
    let shown = crate::library_open::shown_span(c, len);
    let (first, end) = (shown.start as f32, shown.end as f32);
    let lo = first + vis_half - 1.0 - u8::from(edges.0) as f32;
    let hi = end - vis_half + u8::from(edges.1) as f32;
    // A short strip remains centred whenever possible; shift it only enough to fit a lone end control.
    let fixed = (first + (end - first - 1.0).max(0.0) / 2.0).clamp(hi.min(lo), lo);
    let clamp_pos = |p: f32| -> f32 {
        if lo <= hi { p.clamp(lo, hi) } else { fixed }
    };
    // v0.8.179 (wave-2 tail 2): …published as a PAIR, including the degenerate branch — a folder that
    // fits the strip whole has one legal position, so its pair is `(f, f)` and every scroll gesture
    // over it is correctly a no-op. `support::film_scroll_target` clamps with exactly this.
    film_clamp.set(if lo <= hi { (lo, hi) } else { (fixed, fixed) });
    // Frame-rate-INDEPENDENT chase (v0.3.56): the old fixed 0.35/tick alpha assumed 60 Hz ticks —
    // any slow tick (a decode/upload burst) literally halved the glide speed and added visible
    // jitter (the "strip isn't snappy" report). Same designed feel at 60 Hz (0.35), but a long
    // tick now covers proportionally more of the remaining distance instead of falling behind.
    let dt = now.duration_since(film_last_tick.get()).as_secs_f32().min(0.25);
    film_last_tick.set(now);
    let alpha = 1.0 - 0.65f32.powf(dt * 60.0);
    // `to`, `follow`: the glide this step took a part of, for the pictures until the next tick (`Chase`).
    let (pos, to, follow) = if film_dragging.get() {
        let p = clamp_pos(film_pos.get());
        film_pos.set(p);
        film_target.set(p); // keep the free target synced so it stays put after the drag
        (p, p, false)
    } else if film_follow.get() {
        let p = film_pos.get();
        let d = c as f32 - p;
        let np = clamp_pos(if d.abs() < 0.02 || d.abs() > 40.0 { c as f32 } else { p + d * alpha });
        film_pos.set(np);
        film_target.set(np); // sync so a later wheel/drag starts from here
        (np, c as f32, true)
    } else {
        let ft = clamp_pos(film_target.get());
        film_target.set(ft);
        let p = film_pos.get();
        let d = ft - p;
        let np = if d.abs() < 0.02 { ft } else { p + d * alpha };
        film_pos.set(np);
        (np, ft, false)
    };
    let half = ((vis_half).ceil() as i64 + 2).max(2); // model cells each side of centre
    let count = (half * 2 + 1) as usize;
    let base = pos.round() as i64 - half; // model's first ABS index (may be negative near the start)
    let chase = Chase {
        at: now, pos, to, follow, ends: film_clamp.get(), w, sf: app.window().scale_factor(), half, count, vis_half,
        c, len, generation: gen_now, scope,
    };
    film.strip_chase.set(Some(chase));
    // THE TICK NEVER MOVES THE STRIP: a picture does (`before_picture`). The place the strip is drawn at stays; when
    // the window of tiles moves under it (below), the row's offset is given again for the window's new first cell,
    // so every photo stays where it is drawn, and a click or the hover between this tick and the next picture reads
    // an offset and a first cell that belong together. The first step of all has nothing drawn: it stands the strip
    // at its own place.
    let drawn = film.strip_drawn.get();
    if drawn.is_none() || film_base.get() != base {
        app.set_film_offset_px(chase.offset(drawn.unwrap_or(pos), base));
    }
    if drawn.is_none() {
        film.strip_drawn.set(Some(pos));
    }
    film_base.set(base);
    if app.get_film_base() != base as i32 { app.set_film_base(base as i32); }
    if picture_owed(app, film, pos, base) {
        app.window().request_redraw();
    }
    // Bottom scrollbar feed: thumb position = the fraction of the strip's travel (each picture's place,
    // `before_picture`; here for a strip nothing draws), thumb width = the visible fraction (bar hides itself when
    // the whole folder fits, vis-frac ≥ 1).
    if drawn.is_none() {
        app.set_film_frac(chase.frac(pos));
    }
    // A folder that would otherwise fit can scroll when the end controls are present.
    let controls = usize::from(app.get_previous_folder()) + usize::from(app.get_next_folder());
    let slots = shown.len() + controls + usize::from(controls > 0);
    app.set_film_vis_frac(if slots > 0 { ((2.0 * vis_half) / slots as f32).min(1.0) } else { 1.0 });
    // Delete round (R42): a landing's slide, placed from the place this step has just settled on, which a
    // plain update has too. Once per landing; the rows below take it at this and every later rebuild.
    // A Compare half's stretch alone: a landing there moves its tiles without a slide.
    let slots = if shown.len() == len { base..base + count as i64 } else { base..base };
    film.slide.borrow_mut().place_strip(pos, slots, len, vis_half);
    Rows {
        app, c, len, gen_now, shots, plan, cache, film, thumb_gen, thumb_req, fast_gen, ratings, marks, sel_gen, select,
        select_gen, film_base, last_film_key, film_model, rot, scope,
    }
    .sync(base, count, pos, vis_half);
}

/// Whether the tick has to ask for a picture of the strip, which stands at `pos` with the model's first cell `base`:
/// while the glide runs; while the strip is not drawn at this place (a drag, a glide's last step); and while the
/// row's offset is not the one this strip's width and scale give for the place drawn (the window was resized: a
/// folder that fits the strip, which has no scrollbar to redraw it, is centred on the new width in the next picture).
pub(crate) fn picture_owed(app: &MainWindow, film: &Film, pos: f32, base: i64) -> bool {
    let Some(chase) = film.strip_chase.get() else { return false };
    let drawn = film.strip_drawn.get();
    chase.live() || drawn != Some(pos) || app.get_film_offset_px() != chase.offset(drawn.unwrap_or(pos), base)
}

/// What the strip's rows are made from: the list, what a tile reads, and the model with its key. The tick's step
/// and a picture that has to move the window (`Shared::strip_before_picture`) make the rows the same way.
struct Rows<'a> {
    app: &'a MainWindow,
    c: usize,
    len: usize,
    gen_now: u64,
    shots: &'a [Shot],
    plan: &'a falcon_decode::TileNumberPlan,
    cache: &'a RefCell<FastCache>,
    film: &'a Film,
    thumb_gen: &'a Cell<u64>,
    thumb_req: &'a Sender<support::ThumbReq>,
    fast_gen: &'a Cell<u64>,
    ratings: &'a dyn crate::review_store::Values<i32>,
    marks: &'a dyn crate::review_store::Values<u8>,
    sel_gen: &'a Cell<u64>,
    select: &'a RefCell<support::SelectSet>,
    select_gen: &'a Cell<u64>,
    film_base: &'a Cell<i64>,
    last_film_key: &'a RefCell<FilmKey>,
    film_model: &'a slint::VecModel<FilmItem>,
    rot: &'a RotState,
    scope: support::ThumbScope,
}

impl Rows<'_> {
    /// The model holds the cells `[base, base + count)` as they show now, the strip's middle being at `pos`.
    /// Nothing is done while the key stands: the first cell, the current photo, the count and the five arrival
    /// and edit generations.
    fn sync(&self, base: i64, count: usize, pos: f32, vis_half: f32) {
        let Rows {
            app, c, len, gen_now, shots, plan, cache, film, thumb_gen, thumb_req, fast_gen, ratings, marks, sel_gen,
            select, select_gen, film_base, last_film_key, film_model, rot, scope,
        } = *self;
        let thumb_cache = &film.thumbs;
        let thumb_pending = &film.pending;
        let thumb_failed: &Mutex<HashSet<(u64, usize)>> = &film.failed;
        let edges = photo_open::pending_edges(app);
        let shown = crate::library_open::shown_span(c, len);
        // v0.8.187 (Y1): the fast tier's monotonic ARRIVAL generation, replacing `cache.borrow().len()`.
        // F1 made exactly this correction for the THUMB cache and left its sentence one store short: the
        // fast cache pins at its byte budget / `FAST_CACHE_MAX` too, and from that moment every insert
        // is paired with an eviction, so a length key stopped firing for new fast frames — the stopgap
        // art `lookup_thumb` serves while a thumbnail is still out. Same fix, same reason, one tier over.
        let fgen = fast_gen.get();
        let sgv = sel_gen.get();
        // F1: watch the monotonic thumbnail ARRIVAL generation, not the thumb_cache SIZE — the cache pins
        // at THUMB_CACHE_MAX on a big folder (insert+evict), so a size key stopped firing for new thumbs.
        let tgen = thumb_gen.get();
        let selgv = select_gen.get(); // v0.8.129 (W1-1): the selection's own key slot
        let key = (base, fgen, c, count, sgv, tgen, selgv);
        if *last_film_key.borrow() != key {
            // The model's first cell as it stands: the key's. Its "build again" mark (`i64::MIN`: a landing gave
            // another list, `ViewReset::reset_for_swap`; the Library's source was revised) says the rows are no
            // longer this list's cells, so a row that would take another photo gets a new tile (`tile_rows.rs`).
            let was = Some(last_film_key.replace(key).0).filter(|&cell| cell != i64::MIN);
            film_base.set(base);
            if app.get_film_base() != base as i32 { app.set_film_base(base as i32); }
            let sel = select.borrow();
            let cache = cache.borrow();
            let tc = thumb_cache.borrow();
            // v0.8.105 (W2/W4): the LIVE bake destination — a tile baked for another one is shown as it
            // is and re-requested, never blanked.
            let cm_now = support::cm_bake_key(app.get_output_gamut());
            let rv = ratings.read();
            let mv = marks.read();
            let mut need_thumb: Vec<usize> = Vec::new();
            // v0.8.120 (design-sweep Y48): the failure latch for THIS window, one short lock. Taken
            // (and dropped) BEFORE the map so it cannot overlap the request loop's own lock below.
            let failed_now = failed_thumbs_in(
                thumb_failed,
                gen_now,
                (0..count).filter_map(|slot| usize::try_from(base + slot as i64).ok().filter(|i| shown.contains(i))),
            );
            // 2026-10-28 (the cloud-only round): …and the thumbnail files found only in the cloud, the
            // same window and one short lock: drawn as the cloud mark, and never asked for again.
            let cloud_now = support::cloud_noted_in(
                &film.cloud_skipped,
                gen_now,
                shots,
                support::ReadTier::Thumb,
                (0..count).filter_map(|slot| usize::try_from(base + slot as i64).ok().filter(|i| shown.contains(i))),
            );
            let slide = film.slide.borrow();
            let items = filmstrip_items(base, count, len, shown.clone(), edges, |idx| {
                let shot = &shots[idx];
                let (thumb, valid) = lookup_thumb(&tc, &cache, idx, &mut need_thumb, cm_now);
                let mk = mv.get(idx).copied().unwrap_or(0);
                let mut item = make_film_item(shot, idx, c, thumb, valid, rv.get(idx).copied().unwrap_or(0), mk, rot.delta_of(idx), plan, failed_now.contains(&idx), sel.contains(idx), cloud_now.contains(&idx));
                (item.slide_x, item.arriving) = slide.strip_tile(idx); // R42: by photo, at every rebuild
                item
            });
            drop(slide);
            drop(cache);
            drop(tc);
            drop(sel);
            // A tile belongs to its photo (`tile_rows.rs`): the window moves by its ends, the tiles that stay keep
            // their elements, pictures and layers, and one is written only when what it shows changed. Never a
            // `set_vec`: that is a full MODEL RESET (destroys + recreates every cell subtree).
            crate::tile_rows::move_window(crate::tile_rows::List::Strip, film_model, was, base, items);
            // G6: queue centre-out — the eye lands mid-strip first, so the visible middle fills
            // before the edges (FIFO order was left-to-right, so a right-of-centre current shot's
            // neighbourhood filled LAST on a cold scroll).
            need_thumb.sort_by_key(|&i| (i as f32 - pos).abs() as i64);
            // "Visible only" (round 2b): the cells on screen and the one each side that can come on screen
            // before this model is rebuilt — its key moves with round(pos), so `pos` moves up to a cell
            // between rebuilds (review C-03).
            if scope == support::ThumbScope::VisibleOnly {
                need_thumb.retain(|&i| (i as f32 - pos).abs() <= vis_half + 1.5);
            }
            let mut tp = thumb_pending.borrow_mut();
            let limit = film.sources.visible_limit(&tp, gen_now, THUMB_PENDING_MAX);
            let tfail = thumb_failed.lock().unwrap_or_else(|e| e.into_inner());
            for idx in need_thumb {
                if !tfail.contains(&(gen_now, idx)) && !cloud_now.contains(&idx) && !film.defer_requests.get() {
                    feed_visible_thumb(thumb_req, &mut tp, idx, gen_now, rot.delta_of(idx), limit);
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "filmstrip_tests.rs"]
mod tests;
