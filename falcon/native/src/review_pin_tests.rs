//! A5 (16 November 2026): the rows for the Review panel's pin (`review_pin.rs`). Headless: Slint's
//! testing backend, no real window, no GPU; generated photo lists only. Each test's comment names the
//! edit that makes it fail.
//!
//! The rule under test, in the owner's words (14 November): "the pin is to make the mouse wheel and
//! arrow keys browse photos in the panel only". The option they picked: "Pinned: the wheel and arrow
//! keys go to the next or previous photo among the photos the Review panel lists (its open tab, e.g.
//! only the picks), and the big view shows each one. Unpinned: they browse the whole folder as today."

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, AtomicUsize};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use i_slint_backend_testing::ElementHandle as E;
use slint::ComponentHandle;

use crate::test_rig::{boot, flush, frame, rect};
use crate::review_pin::{self as pin, next_photo, Next};
use crate::support::{self, MARK_FLAG, MARK_REJECT};
use crate::{ui, Shot};

/// A folder of `len` generated photos with the Review panel's own state, wired to the pin the way
/// `main.rs` wires it (`review_pin::install`), on a headless window.
pub(crate) struct Folder {
    pub(crate) app: ui::MainWindow,
    pub(crate) len: Arc<AtomicUsize>,
    pub(crate) generation: Arc<AtomicU64>,
    pub(crate) ratings: Rc<RefCell<Vec<i32>>>,
    pub(crate) marks: Rc<RefCell<Vec<u8>>>,
    pub(crate) select: Rc<RefCell<support::SelectSet>>,
    pub(crate) filter_mode: Rc<Cell<i32>>,
    pub(crate) sel_gen: Rc<Cell<u64>>,
    pub(crate) select_gen: Rc<Cell<u64>>,
}

impl Folder {
    /// `gen` is the folder counter: every test takes one of its own (the decode workers' copy of the
    /// list stands under it).
    pub(crate) fn new(len: usize, gen: u64) -> Folder {
        let f = Folder {
            app: boot(1400.0, 900.0),
            len: Arc::new(AtomicUsize::new(len)),
            generation: Arc::new(AtomicU64::new(gen)),
            ratings: Rc::new(RefCell::new(vec![0; len])),
            marks: Rc::new(RefCell::new(vec![0; len])),
            select: Rc::new(RefCell::new(support::SelectSet::default())),
            filter_mode: Rc::new(Cell::new(0)),
            sel_gen: Rc::new(Cell::new(0)),
            select_gen: Rc::new(Cell::new(0)),
        };
        pin::install(pin::Sources {
            len: f.len.clone(),
            generation: f.generation.clone(),
            ratings: f.ratings.clone(),
            marks: f.marks.clone(),
            rot: Rc::new(crate::RotState::new(true)),
            select: f.select.clone(),
            filter_mode: f.filter_mode.clone(),
            sel_gen: f.sel_gen.clone(),
            select_gen: f.select_gen.clone(),
        });
        f
    }

    fn edited(&self) {
        self.sel_gen.set(self.sel_gen.get() + 1);
    }
    /// Flag (a pick), reject or clear photo `i`, as the keys do: one mark at a time, and the counter.
    pub(crate) fn mark(&self, i: usize, mark: u8) {
        self.marks.borrow_mut()[i] = mark;
        self.edited();
    }
    pub(crate) fn picks(&self, at: &[usize]) {
        for &i in at {
            self.marks.borrow_mut()[i] = MARK_FLAG;
        }
        self.edited();
    }
    pub(crate) fn rejects(&self, at: &[usize]) {
        for &i in at {
            self.marks.borrow_mut()[i] = MARK_REJECT;
        }
        self.edited();
    }
    /// The panel's tab, as `set-filter` writes it (the Rust cell, the window's property, the counter).
    pub(crate) fn tab(&self, mode: i32) {
        self.filter_mode.set(mode);
        self.app.set_filter_mode(mode);
        self.edited();
    }
    /// Open or close the panel, and let its change handler run (the pin is on again).
    pub(crate) fn panel(&self, open: bool) {
        self.app.set_sel_open(open);
        flush();
    }
    pub(crate) fn list(&self) -> Option<Vec<usize>> {
        pin::order(&self.app).list().map(<[usize]>::to_vec)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        pin::testing::uninstall();
    }
}

fn photo(i: usize) -> Shot {
    Shot {
        id: i,
        name: format!("P{i:05}"),
        has_raw: false,
        has_jpg: true,
        raw: None,
        jpg: Some(PathBuf::from(format!("C:/generated/P{i:05}.jpg"))),
        kind: crate::SrcKind::Jpeg,
        cloud_placeholder: false,
        sniffed: None,
    }
}

fn photos(n: usize) -> Vec<Shot> {
    (0..n).map(photo).collect()
}

// ── 1. The one answer ─────────────────────────────────────────────────────────────────────────────

/// **THE ONE ANSWER: WITH NO PINNED LIST IT IS THE FOLDER'S STEP AS EVERY MOVER SPELLED IT (ONE PLACE
/// ON, KEPT INSIDE THE FOLDER, THE PLACE ASKED FOR MAY BE ONE PAST AN END); WITH A LIST IT IS THE
/// LIST'S NEXT PHOTO; A PHOTO NOT IN THE LIST GOES TO THE NEAREST LIST PHOTO THAT WAY; AT THE LIST'S END
/// THE STEP DOES NOTHING (NO WRAP); AN EMPTY LIST IS THE FOLDER.**
///
/// FALSIFIER, RUN: in `next_photo`, `i <= on_screen` to `i < on_screen` (a list photo steps onto
/// itself: the first list row answers 2, not 5).
#[test]
fn next_is_the_folders_step_with_no_list_and_the_lists_with_one() {
    let step = |c: usize, n: i64, list: Option<&[usize]>| next_photo(10, c, n, list);
    // The folder: exactly the old arithmetic.
    for c in 0..10usize {
        for n in [-4i64, -1, 1, 4] {
            let want = (c as i64 + n).clamp(0, 9) as usize;
            assert_eq!(step(c, n, None), Next { requested: c as i64 + n, to: want, refused: false, past_last: c == 9 && n > 0 }, "the folder, from {c} by {n}");
        }
    }
    assert_eq!(next_photo(0, 0, 1, None).to, 0, "an empty folder has nowhere to go");
    // A list: its next and previous photo.
    let list: &[usize] = &[2, 5, 7];
    assert_eq!(step(2, 1, Some(list)).to, 5);
    assert_eq!(step(5, 1, Some(list)), Next { requested: 7, to: 7, refused: false, past_last: false }, "5 → 7, and the place asked for is the photo itself");
    assert_eq!(step(7, -1, Some(list)).to, 5);
    assert_eq!(step(5, -1, Some(list)).to, 2);
    // The list's ends: nothing, no wrap, and the step says it was refused.
    assert_eq!(step(7, 1, Some(list)), Next { requested: 7, to: 7, refused: true, past_last: false }, "the list's end");
    assert_eq!(step(2, -1, Some(list)), Next { requested: 2, to: 2, refused: true, past_last: false }, "the list's start");
    // A photo that is not in the list: the nearest list photo after it, or before it.
    assert_eq!(step(3, 1, Some(list)).to, 5, "3 → 5");
    assert_eq!(step(3, -1, Some(list)).to, 2, "3 → 2");
    assert_eq!(step(0, 1, Some(list)).to, 2, "before the whole list: its first");
    assert_eq!(step(9, -1, Some(list)).to, 7, "after the whole list: its last");
    assert_eq!(step(0, -1, Some(list)), Next { requested: 0, to: 0, refused: true, past_last: false }, "nothing before it");
    assert_eq!(step(9, 1, Some(list)), Next { requested: 9, to: 9, refused: true, past_last: false }, "nothing after it");
    // Several steps at once (a held key pays out up to four a tick): that many list photos, stopping at the end.
    assert_eq!(step(2, 2, Some(list)).to, 7);
    assert_eq!(step(2, 4, Some(list)), Next { requested: 7, to: 7, refused: false, past_last: false }, "past the end stops on the last");
    assert_eq!(step(6, -2, Some(list)).to, 2);
    // An empty list is the folder.
    assert_eq!(step(3, 1, Some(&[])), step(3, 1, None));
    // Home and End.
    assert_eq!((pin::end_photo(-1, 0, Some(list)), pin::end_photo(1, 9, Some(list))), (2, 7), "the list's first and last");
    assert_eq!((pin::end_photo(-1, 0, None), pin::end_photo(1, 9, None)), (0, 9), "the folder's own with no list");
    assert_eq!(pin::end_photo(1, 9, Some(&[])), 9, "…and with an empty one");
    // The place for the full-screen line, and the steps between two photos (A/B Compare's count).
    assert_eq!(pin::place(5, list), (Some(2), 3));
    assert_eq!(pin::place(4, list), (None, 3));
    for (from, to, steps) in [(2, 7, 2), (7, 2, -2), (3, 7, 2), (6, 2, -2), (5, 5, 0), (0, 7, 3), (9, 5, -2)] {
        assert_eq!(pin::steps_between(from, to, Some(list)), steps, "the list's photos passed from {from} to {to}");
        assert_eq!(step(from, steps, Some(list)).to, to, "…and that many steps lead there");
    }
    assert_eq!((pin::steps_between(4, 8, None), pin::steps_between(8, 4, None)), (4, -4), "the folder's places");
}

// ── 2. When the pin is in effect ──────────────────────────────────────────────────────────────────

/// **THE PIN IS IN EFFECT ONLY WHILE THE PANEL IS OPEN, ITS PIN IS ON AND ITS OPEN LIST IS NOT EMPTY.
/// IT IS ON EVERY TIME THE PANEL OPENS; A CLICK TURNS IT OFF UNTIL THE PANEL CLOSES; THE NEXT STEP
/// FOLLOWS A NEW TAB; THE LIST IS THE ONE THE TILES SHOW.**
///
/// FALSIFIER, RUN: drop `root.sel-pin = true;` from `changed sel-open` in `main_window.slint` (after a
/// click on the pin and a close, the pin is still off: the reopened panel would stay unpinned).
#[test]
fn the_pin_is_in_effect_only_with_the_panel_open_pinned_and_a_list() {
    let f = Folder::new(12, 0xA5_0001);
    f.picks(&[1, 4, 9]);
    f.rejects(&[3, 6]);
    assert!(f.app.get_sel_pin(), "the pin's own state is on at the start");
    assert_eq!(f.list(), None, "the panel is closed: the folder");
    f.panel(true);
    assert_eq!(f.list(), Some(vec![1, 3, 4, 6, 9]), "open, pinned by default: the Reviewed list");
    // The open tab, as the tiles are built: the same function, asked with the same state.
    f.tab(1);
    assert_eq!(f.list(), Some(vec![1, 4, 9]), "Picks");
    f.tab(2);
    assert_eq!(f.list(), Some(vec![3, 6]), "Rejects: the next step follows the new tab");
    // A click on the pin: off, and the folder is back with the panel still open.
    f.app.set_sel_pin(false);
    assert_eq!(f.list(), None, "unpinned: the folder");
    assert!(f.app.get_sel_open());
    // Closing gives the folder back, and the reopened panel is pinned again.
    f.panel(false);
    assert_eq!(f.list(), None);
    assert!(f.app.get_sel_pin(), "the pin is on again once the panel has closed");
    f.panel(true);
    assert_eq!(f.list(), Some(vec![3, 6]), "reopened: pinned again");
    // A mark changes the list at once (the same counter the tiles rebuild on).
    f.mark(3, 0);
    assert_eq!(f.list(), Some(vec![6]));
    // An empty list: the folder.
    f.mark(6, 0);
    assert_eq!(f.list(), None, "an empty list browses the folder");
    // The star number narrows the list as it narrows the tiles.
    f.tab(0);
    f.ratings.borrow_mut()[4] = 3;
    f.edited();
    f.app.set_sel_rating_filter(3);
    assert_eq!(f.list(), Some(vec![4]), "Reviewed with the 3-star number");
    f.app.set_sel_rating_filter(-1);
    // The selection's own tab follows the selection's counter.
    f.select.borrow_mut().toggle(7);
    f.select_gen.set(f.select_gen.get() + 1);
    f.tab(5);
    assert_eq!(f.list(), Some(vec![7]));
    // In full screen the panel is hidden and still open: the pin carries in.
    f.tab(1);
    f.app.set_immersive(true);
    flush();
    assert_eq!(f.list(), Some(vec![1, 4, 9]), "the pin carries into full screen");
    f.app.set_sel_pin(false);
    assert_eq!(f.list(), None, "…and so does the pin being off");
}

/// **THE LIST IS WORKED OUT WHEN IT CAN CHANGE, NEVER PER STEP; AND IT IS THE TILES' OWN ORDER.**
///
/// FALSIFIER, RUN: `self.key.set(None)` just before `self.nonempty()` at the end of `State::fresh`
/// (`review_pin.rs`): the list is worked out on every ask, and the count row fails.
#[test]
fn the_list_is_worked_out_only_when_a_counter_moves() {
    let f = Folder::new(2_000, 0xA5_0002);
    f.picks(&(0..2_000).step_by(5).collect::<Vec<_>>());
    f.tab(1);
    f.panel(true);
    let before = pin::testing::builds();
    let list = f.list().unwrap();
    assert_eq!(pin::testing::builds(), before + 1, "worked out once for this state");
    let mut c = 0usize;
    for _ in 0..300 {
        let order = pin::order(&f.app);
        c = next_photo(2_000, c, 1, order.list()).to;
    }
    assert_eq!(c, list[300], "three hundred steps along the list");
    assert_eq!(pin::testing::builds(), before + 1, "…and not once more: a step does not work the list out");
    // The tiles' order for the same state is the list (the panel's own function, asked the same way).
    let tiles = support::displayed_order(2_000, 1, -1, &f.ratings.borrow(), &f.marks.borrow(), &|_| false, &|_| false);
    assert_eq!(list, tiles, "the pinned list is what the tiles show");
    f.mark(5, 0);
    assert_eq!(f.list().unwrap().len(), list.len() - 1);
    assert_eq!(pin::testing::builds(), before + 2, "a mark: once more");
}

// ── 3. The movers ─────────────────────────────────────────────────────────────────────────────────

struct Browse {
    shots: Vec<Shot>,
    thumbs: RefCell<crate::tick::ThumbCache>,
    tfail: Mutex<HashSet<(u64, usize)>>,
    ffail: Mutex<HashSet<(u64, usize)>>,
    detail: RefCell<crate::tick::DetailCache>,
    dfail: RefCell<HashSet<usize>>,
    dfps: Cell<f32>,
    dpace: RefCell<support::DetailPace>,
    fastc: RefCell<crate::tick::FastCache>,
    nkind: Cell<crate::comparison::NavKind>,
}

impl Browse {
    fn new(app: &ui::MainWindow, len: usize) -> Browse {
        app.set_scrub_fps(30.0);
        app.set_zoom(1.0);
        app.set_zoom_always_sharp(false);
        app.set_scrub_wait_cache(false);
        Browse {
            shots: photos(len),
            thumbs: RefCell::new(Default::default()),
            tfail: Mutex::new(HashSet::new()),
            ffail: Mutex::new(HashSet::new()),
            detail: RefCell::new(Default::default()),
            dfail: RefCell::new(HashSet::new()),
            dfps: Cell::new(0.0),
            dpace: RefCell::new(Default::default()),
            fastc: RefCell::new(Default::default()),
            nkind: Cell::new(crate::comparison::NavKind::Absolute),
        }
    }

    /// One tick of a held arrow with `credit_ms` of time since its last step, from photo `from`.
    fn held(&self, app: &ui::MainWindow, dir: i32, from: usize, credit_ms: u64) -> usize {
        let now = Instant::now();
        let cur = RefCell::new(from);
        self.held_at(app, dir, &cur, now, &RefCell::new(now - Duration::from_millis(credit_ms)));
        let to = *cur.borrow();
        to
    }

    fn held_at(&self, app: &ui::MainWindow, dir: i32, cur: &RefCell<usize>, now: Instant, last_adv: &RefCell<Instant>) {
        self.held_with(app, dir, cur, now, last_adv, None);
    }

    /// [`Browse::held_at`] with Compare's halves, as the tick hands them to the scrub (`frame_scrub`).
    fn held_with(&self, app: &ui::MainWindow, dir: i32, cur: &RefCell<usize>, now: Instant, last_adv: &RefCell<Instant>,
        halves: Option<&crate::comparison::State>) {
        let (held, scrubbing, last_key, last_motion) = (RefCell::new(dir), RefCell::new(true), RefCell::new(now), RefCell::new(now));
        crate::navigation::step_scrub_advance(
            app, now, self.shots.len(), 0, &held, &scrubbing, &last_key, last_adv, &last_motion, cur, &self.shots,
            &self.thumbs, &self.fastc, &self.tfail, &self.ffail, &Default::default(), &self.detail, &self.dfail, &self.dfps,
            &self.dpace, &self.nkind, halves, support::EfficiencyLimits::RELEASED,
        );
    }

    /// One tick of the wheel over the photo with `notches` banked.
    fn wheel(&self, app: &ui::MainWindow, notches: i32, from: usize) -> usize {
        let now = Instant::now();
        let accum = Cell::new(notches);
        let (wheel_at, wheel_adv, last_motion) = (RefCell::new(now), RefCell::new(now - Duration::from_millis(40)), RefCell::new(now));
        let cur = RefCell::new(from);
        let quiet = (Cell::new(false), Cell::new(0), Cell::new(None));
        crate::navigation::step_wheel_advance(
            app, now, self.shots.len(), &accum, &wheel_at, &wheel_adv, &last_motion, &cur, &self.shots, &self.detail,
            &self.dfail, &self.dfps, &self.dpace, 0, &self.thumbs, &self.fastc, &self.tfail, &self.ffail, &Default::default(),
            &self.nkind, 0, support::EfficiencyLimits::RELEASED,
            crate::navigation::WheelToast { counts_unread: &quiet.0, left: &quiet.1, at: &quiet.2 },
        );
        let to = *cur.borrow();
        to
    }

    /// One tick of A/B Compare's wheel, one notch `dir`, with the halves on `a` and `b`.
    fn compare_wheel(&self, app: &ui::MainWindow, dir: i32, (a, b): (usize, usize)) -> (usize, usize) {
        let now = Instant::now();
        let (compare, accum) = (Cell::new(true), Cell::new(dir));
        let (wheel_at, wheel_adv, last_motion) = (RefCell::new(now), RefCell::new(now - Duration::from_millis(100)), RefCell::new(now));
        let (a_idx, b_idx, cur, follow) = (Cell::new(a), Cell::new(b), RefCell::new(a), Cell::new(false));
        crate::comparison::step_compare_browse_advance_for_test(
            app, now, self.shots.len(), 0, &compare, &accum, &wheel_at, &wheel_adv, &last_motion, &a_idx, &b_idx, &cur,
            &follow, &self.nkind, &self.shots, &self.thumbs, &self.fastc, &self.tfail, &self.ffail, &Default::default(),
            support::EfficiencyLimits::RELEASED, None,
        );
        (a_idx.get(), b_idx.get())
    }
}

/// **A HELD ARROW TAKES THE LIST'S NEXT WHILE PINNED, AND THE FOLDER'S NEXT UNPINNED AND WITH THE PANEL
/// CLOSED.** The tick's real step (`step_scrub_advance`).
///
/// FALSIFIER, RUN: hand `next_photo` `None` in `step_scrub_advance` (`navigation.rs`): the pinned rows step
/// the folder.
#[test]
fn a_held_arrow_follows_the_pin() {
    let f = Folder::new(40, 0xA5_0003);
    f.picks(&[4, 9, 21, 30]);
    f.tab(1);
    let b = Browse::new(&f.app, 40);
    assert_eq!(b.held(&f.app, 1, 4, 40), 5, "closed: a held arrow steps the folder");
    assert_eq!(b.held(&f.app, -1, 4, 40), 3);
    f.panel(true);
    assert_eq!(b.held(&f.app, 1, 4, 40), 9, "pinned: the list's next");
    assert_eq!(b.held(&f.app, -1, 21, 40), 9, "…and its previous");
    assert_eq!(b.held(&f.app, 1, 4, 140), 30, "four steps' worth of time: four list photos, stopping on the last");
    assert_eq!(b.held(&f.app, 1, 30, 40), 30, "the list's end: nothing");
    assert_eq!(b.held(&f.app, 1, 10, 40), 21, "from a photo that is not in the list: the nearest after it");
    assert_eq!(b.held(&f.app, -1, 10, 40), 9, "…or before it");
    f.app.set_sel_pin(false);
    assert_eq!(b.held(&f.app, 1, 4, 40), 5, "unpinned: the folder");
}

/// **THE WHEEL OVER THE PHOTO TAKES THE LIST'S NEXT WHILE PINNED, AND THE FOLDER'S NEXT UNPINNED AND
/// WITH THE PANEL CLOSED.** The tick's real step (`step_wheel_advance`).
///
/// FALSIFIER, RUN: hand `next_photo` `None` in `step_wheel_advance` (`navigation.rs`).
#[test]
fn the_wheel_over_the_photo_follows_the_pin() {
    let f = Folder::new(40, 0xA5_000D);
    f.picks(&[4, 9, 21, 30]);
    f.tab(1);
    let b = Browse::new(&f.app, 40);
    assert_eq!(b.wheel(&f.app, 1, 4), 5, "closed: the wheel steps the folder");
    assert_eq!(b.wheel(&f.app, -1, 4), 3);
    f.panel(true);
    assert_eq!(b.wheel(&f.app, 1, 9), 21, "pinned: the wheel takes the list's next");
    assert_eq!(b.wheel(&f.app, -1, 9), 4);
    assert_eq!(b.wheel(&f.app, -1, 4), 4, "the list's start: nothing");
    assert_eq!(b.wheel(&f.app, 1, 10), 21, "from a photo that is not in the list");
    f.app.set_sel_pin(false);
    assert_eq!(b.wheel(&f.app, 1, 4), 5, "unpinned: the folder");
}

/// Falsifier: clamp each free half on its own and the pair shrinks on the extra notch.
#[test]
fn compare_wheel_stops_both_free_halves_at_either_end_and_reverses() {
    let f = Folder::new(40, 0xA5_0041);
    f.picks(&[4, 9, 21, 30]);
    f.tab(1);
    let b = Browse::new(&f.app, 40);
    f.app.set_compare(true);
    f.app.set_pin_a(false);
    f.app.set_pin_b(false);
    for (panel, start, end) in [(false, (0, 38), (1, 39)), (true, (4, 21), (9, 30))] {
        f.panel(panel);
        let wheel = |dir, pair| b.compare_wheel(&f.app, dir, pair);
        let last = wheel(1, start);
        assert_eq!(last, end);
        assert_eq!(wheel(1, last), end, "B at the end holds A too");
        let first = wheel(-1, last);
        assert_eq!(first, start);
        assert_eq!(wheel(-1, first), start, "A at the start holds B too");
        assert_eq!(wheel(1, first), end);
        assert_eq!(wheel(1, (start.0, start.0)), (end.0, end.0), "same-photo comparison stays possible");
    }
}

/// **A/B COMPARE'S WHEEL: EVERY HALF THAT MOVES TAKES ITS OWN NEXT LIST PHOTO WHILE PINNED, THE
/// FOLDER'S OTHERWISE.** The tick's real step (`step_compare_browse_advance`).
///
/// FALSIFIER, RUN: hand `next_photo` `None` in `step_compare_browse_advance` (`comparison.rs`).
#[test]
fn compares_wheel_follows_the_pin() {
    let f = Folder::new(40, 0xA5_000E);
    f.picks(&[4, 9, 21, 30]);
    f.tab(1);
    let b = Browse::new(&f.app, 40);
    f.panel(true);
    f.app.set_compare(true);
    f.app.set_cmp_focus(0);
    f.app.set_pin_a(false);
    f.app.set_pin_b(false);
    assert_eq!(b.compare_wheel(&f.app, 1, (4, 9)), (9, 21), "neither half held: both take the list's next");
    assert_eq!(b.compare_wheel(&f.app, -1, (9, 30)), (4, 21));
    f.app.set_pin_a(true);
    assert_eq!(b.compare_wheel(&f.app, 1, (4, 9)), (4, 21), "A held: only B moves, along the list");
    assert_eq!(b.compare_wheel(&f.app, 1, (4, 30)), (4, 30), "the list's end: nothing");
    f.app.set_sel_pin(false);
    assert_eq!(b.compare_wheel(&f.app, 1, (4, 9)), (4, 10), "unpinned: the folder's next");
    f.panel(false);
    assert_eq!(b.compare_wheel(&f.app, 1, (4, 9)), (4, 10), "closed: the folder's next");
}

/// **FIX 3 OF THE REVIEW OF THE NEW LOOK: A/B COMPARE'S WHEEL, PINNED, BRINGS THE STEPPED-TO TILE INTO VIEW.** The
/// tick's real step (`step_compare_browse_advance`) says what the half that moved and has the focus did, as the
/// other pinned movers do: the panel's follow (`take_moved` for the photo `current` now holds) scrolls to its tile;
/// a step refused at the list's end is said too; unpinned, and with the panel closed, nothing is said, as before.
///
/// FALSIFIER, RUN: drop the `review_pin::note_step(` line from `step_compare_browse_advance` (`comparison.rs`): the
/// panel never hears of the step, and the tile walks out of view.
#[test]
fn compares_wheel_brings_the_stepped_to_tile_into_view() {
    let f = Folder::new(40, 0xA5_0310);
    f.picks(&[4, 9, 21, 30]);
    f.tab(1);
    let b = Browse::new(&f.app, 40);
    f.panel(true);
    f.app.set_compare(true);
    f.app.set_cmp_focus(0);
    f.app.set_pin_a(false);
    f.app.set_pin_b(false);
    let _ = (pin::take_moved(usize::MAX), pin::take_refused());
    assert_eq!(b.compare_wheel(&f.app, 1, (4, 9)), (9, 21));
    assert!(pin::take_moved(9), "neither half held: the focused half A's step (4 to 9) is said");
    f.app.set_pin_a(true);
    assert_eq!(b.compare_wheel(&f.app, 1, (4, 9)), (4, 21));
    assert_eq!(f.app.get_cmp_focus(), 1, "premise: the lone free half takes the focus");
    assert!(pin::take_moved(21), "A held: the half that moved, B (9 to 21), is said");
    // The list's end: refused, and said.
    assert_eq!(b.compare_wheel(&f.app, 1, (4, 30)), (4, 30));
    assert!(pin::take_refused(), "a step refused at the list's end is said");
    // Unpinned, and the panel closed: nothing, as before.
    f.app.set_sel_pin(false);
    assert_eq!(b.compare_wheel(&f.app, 1, (4, 9)), (4, 10));
    assert!(!pin::take_moved(10), "unpinned: the folder's step, nothing said");
    f.panel(false);
    assert_eq!(b.compare_wheel(&f.app, 1, (4, 9)), (4, 10));
    assert!(!pin::take_moved(10), "closed: nothing said");
    // The panel's follow reads it (a folder of its own: the pinned list is worked out per interface thread from the
    // last folder made). Forty picks, twenty rows, a 400 px view at the top; B steps to the 21st pick.
    let g = Folder::new(200, 0xA5_0311);
    let picks: Vec<usize> = (0..40).map(|i| i * 5).collect();
    g.picks(&picks);
    g.tab(1);
    let gb = Browse::new(&g.app, 200);
    g.panel(true);
    g.app.set_compare(true);
    g.app.set_pin_a(true);
    g.app.set_pin_b(false);
    g.app.set_sel_vp_h(400.0);
    g.app.set_sel_vp_y(0.0);
    let seq = g.app.get_sel_scroll_seq();
    assert_eq!(gb.compare_wheel(&g.app, 1, (0, 95)), (0, 100));
    pin::step_follow(&g.app, 100, pin::take_moved(100), &crate::review_rows::Lay::one_run(40), &Cell::new(None));
    assert_eq!(g.app.get_sel_scroll_seq(), seq + 1, "the panel scrolled to the stepped-to tile (row 10, out of view)");
}

/// **IN A/B COMPARE THE ARROWS MOVE THE HALF THAT IS FREE ALONG THE LIST FROM WHERE IT IS**, as the
/// folder's rule moves it by places (`comparison::compare_retarget`, the R5 rule).
///
/// FALSIFIER, RUN: drop the pinned arm from `step_compare_retarget`'s `Retarget::Step` (the free half
/// lands 5 folder places on, on photo 26, which is not in the list).
#[test]
fn in_compare_the_arrows_move_the_free_half_along_the_list() {
    let f = Folder::new(40, 0xA5_0004);
    f.picks(&[4, 9, 21, 30]);
    f.tab(1);
    f.panel(true);
    let app = &f.app;
    app.set_compare(true);
    app.set_cmp_focus(0);
    app.set_pin_a(true); // A is held and has the focus: the arrows move B, the free half
    app.set_pin_b(false);
    let retarget = |cur: usize, a: usize, b: usize| {
        let (current, compare, a_idx, b_idx) = (RefCell::new(cur), Cell::new(true), Cell::new(a), Cell::new(b));
        let nav_kind = Cell::new(crate::comparison::NavKind::Relative);
        app.set_cmp_focus(0);
        let refused = crate::comparison::step_compare_retarget(app, &current, &compare, &a_idx, &b_idx, &nav_kind, 40);
        let now = *current.borrow();
        (refused, a_idx.get(), b_idx.get(), now)
    };
    // Right on the focused half A (photo 4) put `current` on the list's next photo, 9: one list step.
    // B is on 21 and moves one list step from there, to 30.
    assert_eq!(retarget(9, 4, 21), (false, 4, 30, 30), "the free half takes ITS next list photo");
    // Left: `current` went from 21 back to 9; B, on 30, goes back one list photo, to 21.
    assert_eq!(retarget(9, 21, 30), (false, 21, 21, 21));
    // A held key paid out two list steps in one tick (4 → 21): B moves two.
    assert_eq!(retarget(21, 4, 4), (false, 4, 21, 21));
    // Unpinned: the folder's places, as before.
    app.set_sel_pin(false);
    assert_eq!(retarget(5, 4, 21), (false, 4, 22, 22), "unpinned: one folder place");
}

/// **HOME AND END GO TO THE LIST'S FIRST AND LAST WHILE PINNED, AND TO THE FOLDER'S OTHERWISE; THE KEY
/// STILL STEPS THROUGH `sel-jump`.** Real key presses on the window.
///
/// FALSIFIER, RUN: in `main_window.slint` make the `kb-last` arm call `root.sel-jump(root.count-all - 1)`
/// again (End goes to the folder's last while pinned).
#[test]
fn home_and_end_follow_the_pin() {
    use slint::platform::{Key, WindowEvent};
    let f = Folder::new(20, 0xA5_0005);
    f.picks(&[3, 8, 15]);
    f.tab(1);
    let app = &f.app;
    app.set_count_all(20);
    app.set_cur_idx(8);
    let jumped = Rc::new(Cell::new(-1));
    let j = jumped.clone();
    app.on_sel_jump(move |i| j.set(i));
    let asked = Rc::new(Cell::new(0));
    let (a, weak) = (asked.clone(), app.as_weak());
    app.on_pin_end(move |dir, folder| {
        a.set(a.get() + 1);
        let app = weak.upgrade().unwrap();
        pin::end_photo(dir, folder as usize, pin::order(&app).list()) as i32
    });
    let press = |k: Key| {
        let text: slint::SharedString = k.into();
        app.window().dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        app.window().dispatch_event(WindowEvent::KeyReleased { text });
        flush();
        jumped.replace(-1)
    };
    assert_eq!((press(Key::Home), press(Key::End)), (0, 19), "the panel closed: the folder's first and last");
    assert_eq!(asked.get(), 0, "…worked out by the key itself, as before");
    f.panel(true);
    assert_eq!((press(Key::Home), press(Key::End)), (3, 15), "pinned: the list's first and last");
    app.set_sel_pin(false);
    assert_eq!((press(Key::Home), press(Key::End)), (0, 19), "unpinned: the folder's");
    app.set_sel_pin(true);
    f.tab(2); // Rejects: empty
    assert_eq!((press(Key::Home), press(Key::End)), (0, 19), "an empty list: the folder's");
}

/// A far Compare's list (`library_open::seam`): the first half's stretch, places 0 to `seam - 1`, then the second's,
/// installed on this thread as `OpenSession::accepted` installs it, and taken off at the end, a failed row included.
struct FarList;
impl FarList {
    fn install(seam: Option<usize>) -> FarList {
        crate::library_open::install_context(true, Arc::new(Vec::new()), Arc::new(crate::identity::ShotIndex::default()));
        crate::library_open::set_seam(seam);
        FarList
    }
}
impl Drop for FarList {
    fn drop(&mut self) {
        crate::library_open::install_context(false, Arc::new(Vec::new()), Arc::new(crate::identity::ShotIndex::default()));
    }
}

/// **IN A COMPARE OF TWO FAR-APART PHOTOS, HOME, END AND THE GRID'S UP AND DOWN STOP AT THE END OF WHAT IS LOADED
/// AROUND THE HALF THAT MOVES** (the owner, 3 December 2026: "Those keys then stop at the end of what is loaded around
/// that half"). Real key presses on the window, with the app's own wiring (`review_pin::wire_key_places`). A list of
/// 40: A's stretch 0 to 19, B's 20 to 39.
/// - The earlier half focused, End: it stands on 19, the last photo of its own stretch, not on 39 beside B. Home on
///   the later half: 20, not 0. The grid's Down on the earlier half's last row: 19; Up on the later half's first: 20.
/// - The focused half held and the other free: the free half is the one that moves, so Home moves B to 20.
/// - The Review panel pinned: End goes to the list's last photo in the half's stretch; with no list photo there the
///   half stays.
/// - One stretch, and the same list with Compare off: the keys go where they went before.
///
/// FALSIFIER (run red once, `cmpkeys-red`): `review_pin::key_place` returns `to` at once: End on the earlier half
/// lands on 39, Home on the later on 0.
#[test]
fn in_a_far_compare_home_end_and_the_grid_rows_stop_at_the_end_of_the_moving_halfs_stretch() {
    use slint::platform::{Key, WindowEvent};
    let f = Folder::new(40, 0xC0_0001);
    let app = &f.app;
    app.set_count_all(40);
    app.set_grid_cols(3);
    let comparison = crate::comparison::State::new();
    pin::wire_key_places(app, &comparison, f.len.clone());
    let jumped = Rc::new(Cell::new(-1));
    let j = jumped.clone();
    app.on_sel_jump(move |i| j.set(i));
    // Compare on, A on `a` and B on `b`, `focus` the focused half (`current` is it), `held` the pins (A, B).
    let compare = |a: usize, b: usize, focus: i32, held: (bool, bool)| {
        comparison.compare.set(true);
        app.set_compare(true);
        comparison.cmp_a_idx.set(a);
        comparison.cmp_b_idx.set(b);
        app.set_cmp_focus(focus);
        app.set_cur_idx((if focus == 1 { b } else { a }) as i32);
        app.set_pin_a(held.0);
        app.set_pin_b(held.1);
    };
    let press = |k: Key| {
        let text: slint::SharedString = k.into();
        app.window().dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        app.window().dispatch_event(WindowEvent::KeyReleased { text });
        flush();
        jumped.replace(-1)
    };
    let far = FarList::install(Some(20));
    compare(5, 25, 0, (false, false));
    assert_eq!(press(Key::End), 19, "End on the earlier half: the last photo of its own stretch");
    assert_eq!(press(Key::Home), 0, "Home on it: its first, as before");
    compare(5, 25, 1, (false, false));
    assert_eq!(press(Key::Home), 20, "Home on the later half: the first photo of its own stretch");
    assert_eq!(press(Key::End), 39, "End on it: its last, as before");
    app.set_grid_open(true);
    compare(18, 25, 0, (false, false));
    assert_eq!(press(Key::DownArrow), 19, "the grid's Down from the earlier half's last row stops on its last photo");
    compare(5, 21, 1, (false, false));
    assert_eq!(press(Key::UpArrow), 20, "the grid's Up from the later half's first row stops on its first photo");
    compare(5, 25, 1, (false, false));
    assert_eq!(press(Key::DownArrow), 28, "a grid row inside the stretch, as before");
    app.set_grid_open(false);
    compare(5, 25, 0, (true, false));
    assert_eq!(press(Key::Home), 20, "A held and focused: Home moves B, the free half, to the first of B's stretch");
    assert_eq!(press(Key::End), 39, "…and End to its last");
    compare(5, 25, 0, (true, true));
    assert_eq!(press(Key::End), 39, "both held: nothing moves (the tick refuses), so the key's place is left as it is");
    // The Review panel pinned: Home and End along the list, inside the half's stretch.
    f.picks(&[3, 12, 27, 33]);
    f.tab(1);
    f.panel(true);
    compare(5, 25, 0, (false, false));
    assert_eq!(press(Key::End), 12, "pinned, End on the earlier half: the list's last photo in its stretch");
    compare(5, 30, 1, (false, false));
    assert_eq!(press(Key::Home), 27, "pinned, Home on the later half: the list's first photo in its stretch");
    f.mark(27, 0);
    f.mark(33, 0);
    assert_eq!(press(Key::Home), 30, "no list photo in its stretch: the half stays");
    f.panel(false);
    // Compare off with the two stretches still installed, then a list of one stretch: as before.
    comparison.compare.set(false);
    app.set_compare(false);
    app.set_cur_idx(5);
    assert_eq!(press(Key::End), 39, "Compare off: the list's last");
    drop(far);
    let _one = FarList::install(None);
    compare(5, 25, 0, (false, false));
    assert_eq!(press(Key::End), 39, "one stretch: End on the earlier half goes to the list's last");
    compare(5, 25, 1, (false, false));
    assert_eq!(press(Key::Home), 0, "and Home on the later to its first");
}

/// **IN A COMPARE OF TWO FAR-APART PHOTOS, THE ARROWS STEP THE FREE HALF ONLY TO THE END OF ITS OWN STRETCH WHILE
/// THE OTHER IS HELD**, where it waits until its stretch has moved, as a step does (`review_pin::next_photo`). The
/// arrows moved `current` (the held, focused half) and `step_compare_retarget` moves the free half as many places.
/// A list of 40: A's stretch 0 to 19, B's 20 to 39.
///
/// FALSIFIER (run red once, `cmpkeys-red`): `compare_retarget`'s Relative arm sets `free + delta`, clamped to the
/// list, as before: B on 20 steps back to 19, into A's stretch.
#[test]
fn in_a_far_compare_the_free_half_steps_to_the_end_of_its_stretch_and_waits() {
    let f = Folder::new(40, 0xC0_0002);
    let app = &f.app;
    app.set_compare(true);
    // The arrows put `current` on `cur`; A is held on `a` with the focus (B with it when `focus` is 1).
    let step = |cur: usize, a: usize, b: usize, focus: i32| {
        let (current, compare, a_idx, b_idx) = (RefCell::new(cur), Cell::new(true), Cell::new(a), Cell::new(b));
        let nav_kind = Cell::new(crate::comparison::NavKind::Relative);
        app.set_cmp_focus(focus);
        app.set_pin_a(focus == 0);
        app.set_pin_b(focus == 1);
        let refused = crate::comparison::step_compare_retarget(app, &current, &compare, &a_idx, &b_idx, &nav_kind, 40);
        let now = *current.borrow();
        (refused, a_idx.get(), b_idx.get(), now)
    };
    let far = FarList::install(Some(20));
    assert_eq!(step(4, 5, 20, 0), (false, 5, 20, 20), "Left: B, on its stretch's first photo, stays");
    assert_eq!(step(1, 5, 22, 0), (false, 5, 20, 20), "a held key's four places: B stops on its first");
    assert_eq!(step(6, 5, 25, 0), (false, 5, 26, 26), "inside its stretch, as before");
    assert_eq!(step(26, 19, 25, 1), (false, 19, 25, 19), "B held: Right leaves A on its stretch's last photo");
    // Pinned to the Review panel's list, the free half steps along the list and stops the same way.
    f.picks(&[2, 5, 18, 21, 30]);
    f.tab(1);
    f.panel(true);
    assert_eq!(step(2, 5, 21, 0), (false, 5, 21, 21), "pinned: B's previous list photo is across, so B stays");
    f.panel(false);
    drop(far);
    let _one = FarList::install(None);
    assert_eq!(step(4, 5, 20, 0), (false, 5, 19, 19), "one stretch: B steps back to 19, as before");
}

/// A far Compare on a headless window with the app's own key wiring (`review_pin::wire_key_places`), for the rows
/// where one half is held: a list of 40, A's stretch 0 to 19, B's 20 to 39.
struct FarKeys {
    f: Folder,
    comparison: crate::comparison::State,
    jumped: Rc<Cell<i32>>,
    _far: FarList,
}
impl FarKeys {
    fn new(gen: u64, seam: Option<usize>) -> FarKeys {
        let f = Folder::new(40, gen);
        f.app.set_count_all(40);
        f.app.set_grid_cols(3);
        let comparison = crate::comparison::State::new();
        pin::wire_key_places(&f.app, &comparison, f.len.clone());
        let jumped = Rc::new(Cell::new(-1));
        let j = jumped.clone();
        f.app.on_sel_jump(move |i| j.set(i));
        let far = FarList::install(seam);
        FarKeys { f, comparison, jumped, _far: far }
    }
    /// Compare on, A on `a` and B on `b`, `focus` the focused half (`current` is it), `held` the pins (A, B).
    fn compare(&self, a: usize, b: usize, focus: i32, held: (bool, bool)) {
        let app = &self.f.app;
        self.comparison.compare.set(true);
        app.set_compare(true);
        self.comparison.cmp_a_idx.set(a);
        self.comparison.cmp_b_idx.set(b);
        app.set_cmp_focus(focus);
        app.set_cur_idx((if focus == 1 { b } else { a }) as i32);
        app.set_pin_a(held.0);
        app.set_pin_b(held.1);
    }
    /// A real key press on the window; the place it asked `sel-jump` for.
    fn press(&self, k: slint::platform::Key) -> i32 {
        use slint::platform::WindowEvent;
        let text: slint::SharedString = k.into();
        self.f.app.window().dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        self.f.app.window().dispatch_event(WindowEvent::KeyReleased { text });
        flush();
        self.jumped.replace(-1)
    }
    /// The focused half's photo, which `current` names while nothing is pending.
    fn focused(&self) -> usize {
        if self.f.app.get_cmp_focus() == 1 { self.comparison.cmp_b_idx.get() } else { self.comparison.cmp_a_idx.get() }
    }
    /// An arrow tapped once, as `on_navigate` takes it (`far_half`, `next_photo` from that place, `write_step` with
    /// the relative tag). Returns `current` as the handler leaves it, before any tick.
    fn tap(&self, dir: i64) -> RefCell<usize> {
        let app = &self.f.app;
        let current = RefCell::new(self.focused());
        let far = self.comparison.far_half(app);
        let from = far.map_or(*current.borrow(), |(_, at)| at);
        let next = next_photo(40, from, dir, pin::order(app).list());
        self.comparison.write_step(app, far, from, next.to, &mut current.borrow_mut());
        current
    }
    /// The tick's retarget (`step_compare_retarget`) on what a key left, tagged as the key tagged it.
    fn retarget(&self, current: &RefCell<usize>, kind: crate::comparison::NavKind) {
        let refused = crate::comparison::step_compare_retarget(&self.f.app, current, &self.comparison.compare,
            &self.comparison.cmp_a_idx, &self.comparison.cmp_b_idx, &Cell::new(kind), 40);
        assert!(!refused);
    }
    /// An arrow tapped once, then the tick's retarget: (A, B, current, focus) after it.
    fn arrow(&self, dir: i64) -> (usize, usize, usize, i32) {
        let current = self.tap(dir);
        self.retarget(&current, crate::comparison::NavKind::Relative);
        let now = *current.borrow();
        (self.comparison.cmp_a_idx.get(), self.comparison.cmp_b_idx.get(), now, self.f.app.get_cmp_focus())
    }
}

/// **A HELD HALF NEVER DECIDES WHERE THE FREE HALF'S GRID ROWS GO** (Codex review 142, finding 3): A held and focused
/// on 5, B free on 25. The grid's Down moves B one row down from ITS place, to 28 (not to the row below A, 8, which
/// kept to B's stretch was 20); Up to 22. B on its stretch's last row stays, and the jump is the focused half's own
/// place, so nothing moves.
///
/// FALSIFIER (run red once, `cmpkeys2-red`): `wire_key_places`'s `place` takes the place the key worked out from
/// `current` for a grid row too (`rows` ignored): Down lands on 20.
#[test]
fn in_a_far_compare_the_free_halfs_grid_rows_step_from_its_own_place() {
    use slint::platform::Key;
    let k = FarKeys::new(0xC0_0003, Some(20));
    k.f.app.set_grid_open(true);
    k.compare(5, 25, 0, (true, false));
    assert_eq!(k.press(Key::DownArrow), 28, "Down: one row below B, the free half");
    assert_eq!(k.press(Key::UpArrow), 22, "Up: one row above B");
    k.compare(5, 38, 0, (true, false));
    assert_eq!(k.press(Key::DownArrow), 39, "a row below B's last row stops on its stretch's last photo");
    k.compare(5, 39, 0, (true, false));
    assert_eq!(k.press(Key::DownArrow), 5, "B already on its last: the focused half's own place, nothing moves");
    k.compare(5, 25, 1, (false, true));
    assert_eq!(k.press(Key::UpArrow), 2, "B held and focused: Up moves A, from A's place");
    k.compare(5, 25, 0, (false, false));
    assert_eq!(k.press(Key::DownArrow), 8, "neither held: the focused half's row, as before");
    k.f.app.set_grid_open(false);
}

/// **HOME AND END MOVE THE FREE HALF EVEN WHEN THE HELD, FOCUSED HALF STANDS AT THE LIST'S END** (Codex review 142,
/// finding 3): A held and focused on 0, the list's first photo, B free on 25: Home moves B to 20, its stretch's first.
/// B held and focused on 39, the list's last, A free on 5: End moves A to 19. With the Review panel pinned the same.
/// One stretch: as before (Home with A held on 0 moves nothing).
///
/// FALSIFIER (run red once, `cmpkeys2-red`): `wire_key_places`'s `place` answers the key's place unchanged when it
/// is the focused half's (the old "no move" before the free half was looked at): Home stays on 0.
#[test]
fn in_a_far_compare_home_and_end_move_the_free_half_beside_a_held_one_at_the_lists_end() {
    use slint::platform::Key;
    let k = FarKeys::new(0xC0_0004, Some(20));
    k.compare(0, 25, 0, (true, false));
    assert_eq!(k.press(Key::Home), 20, "Home: B, the free half, to its stretch's first");
    k.compare(5, 39, 1, (false, true));
    assert_eq!(k.press(Key::End), 19, "End: A, the free half, to its stretch's last");
    k.f.picks(&[3, 12, 27, 33]);
    k.f.tab(1);
    k.f.panel(true);
    k.compare(5, 39, 1, (false, true));
    assert_eq!(k.press(Key::End), 12, "pinned: A to the list's last photo in its stretch");
    k.compare(5, 30, 0, (true, false));
    assert_eq!(k.press(Key::Home), 27, "pinned: B to the list's first in its stretch");
    k.f.panel(false);
    drop(k);
    let one = FarKeys::new(0xC0_0005, None);
    one.compare(0, 25, 0, (true, false));
    assert_eq!(one.press(Key::Home), 0, "one stretch: Home asks for the focused half's place, as before");
}

/// **THE ARROWS MOVE THE FREE HALF FROM ITS OWN PLACE EVEN WHEN THE HELD, FOCUSED HALF HAS NO STEP** (Codex review
/// 142, finding 3): A held and focused on 19, the last photo of its stretch, B free on 25: Right moves B to 26 and the
/// focus to B; Left with A held on 0 moves B to 24. B on its stretch's first stays at Left, the focus too. With the
/// Review panel pinned, B steps along the list. One stretch: a relative step from A, as before.
///
/// FALSIFIER (run red once, `cmpkeys2-red`, then against the step's `arrow_from`, since replaced by
/// `State::far_half` and `State::write_step`): the step starts from `current` always: A has no step, so B stays on 25.
#[test]
fn in_a_far_compare_the_arrows_move_the_free_half_beside_a_held_one_with_no_step() {
    let k = FarKeys::new(0xC0_0006, Some(20));
    k.compare(19, 25, 0, (true, false));
    assert_eq!(k.arrow(1), (19, 26, 26, 1), "Right: B steps on, and takes the focus");
    k.compare(0, 25, 0, (true, false));
    assert_eq!(k.arrow(-1), (0, 24, 24, 1), "Left with A on the list's first: B steps back");
    k.compare(5, 20, 0, (true, false));
    assert_eq!(k.arrow(-1), (5, 20, 5, 0), "B on its stretch's first: nothing moves, the focus stays on A");
    k.f.picks(&[2, 5, 18, 21, 30]);
    k.f.tab(1);
    k.f.panel(true);
    k.compare(18, 21, 0, (true, false));
    assert_eq!(k.arrow(1), (18, 30, 30, 1), "pinned: B to its next list photo");
    k.f.panel(false);
    drop(k);
    let one = FarKeys::new(0xC0_0007, None);
    one.compare(19, 25, 0, (true, false));
    assert_eq!(one.arrow(1), (19, 26, 26, 1), "one stretch: A's relative step moves B by as much, as before");
    one.compare(39, 25, 0, (true, false));
    assert_eq!(one.arrow(1), (39, 25, 39, 0), "one stretch, A on the list's last: nothing moves, as before");
}

/// **N SEARCHES ONLY THE STRETCH OF THE HALF IT MOVES, FROM THAT HALF'S PLACE** (Codex review 142, finding 2; the
/// owner, message 785, about the keys): A focused and free on 5, unrated 3 and 30: N finds 3 (round within A's
/// stretch), not 30 beside B. With no unrated photo in A's stretch it finds nothing, so nothing is unpinned or moved.
/// A held, B free on 25: from B, 30. Both held: the half N would free (B) is searched; none there, nothing. One
/// stretch: from `current` over the whole list, as before.
///
/// FALSIFIER (run red once, `cmpkeys2-red`): `next_unrated_from` searches from `current` over the whole list: 30.
#[test]
fn in_a_far_compare_n_searches_only_the_stretch_of_the_half_it_moves() {
    let k = FarKeys::new(0xC0_0008, Some(20));
    let app = &k.f.app;
    let n = |unrated: &[usize], a: usize, b: usize, focus: i32, held: (bool, bool)| {
        k.compare(a, b, focus, held);
        let current = if focus == 1 { b } else { a };
        crate::comparison::next_unrated_from(app, true, a, b, current, 40, |i| unrated.contains(&i))
    };
    assert_eq!(n(&[3, 30], 5, 25, 0, (false, false)), Some(3), "A: round within its own stretch");
    assert_eq!(n(&[30], 5, 25, 0, (false, false)), None, "none in A's stretch: nothing");
    assert_eq!(n(&[3, 22, 30], 5, 25, 0, (true, false)), Some(30), "A held: from B, the free half");
    assert_eq!(n(&[3, 30], 5, 25, 0, (true, true)), Some(30), "both held: B, the half N frees");
    assert_eq!(n(&[3], 5, 25, 0, (true, true)), None, "both held, none in B's stretch: nothing is freed");
    drop(k);
    let one = FarKeys::new(0xC0_0009, None);
    one.compare(5, 25, 0, (false, false));
    let found = crate::comparison::next_unrated_from(&one.f.app, true, 5, 25, 5, 40, |i| [3, 30].contains(&i));
    assert_eq!(found, Some(30), "one stretch: the next after the focused half over the whole list, as before");
}

/// **AN ARROW TAP IN A FAR COMPARE MAKES ITS MOVE WHOLE, SO THE LIBRARY OPENING NEVER LOSES THE HELD PHOTO** (Codex
/// review 143, finding 1): A held and focused on 19, B free on 25, Right. Right after the key, before any tick, B is
/// on 26, B has the focus and `current` names 26, so the pair the Library opening's poll reads
/// (`library_bridge::poll_opening`: `current`, and `comparison::State::partner`) is (26, 19): the held photo is the
/// partner it keeps. Before, `current` named 26 while the focus stayed on A, so the poll saw (26, 25), B's new and
/// old photos, and could ask for one stretch without 19. The tick's retarget then changes nothing. One stretch: the
/// key writes `current` alone and the tick moves B, as always.
///
/// FALSIFIER (run red once, `cmpkeys3-red`): `State::write_step` writes `current` alone in a far Compare too: the
/// poll's pair is (26, 25).
#[test]
fn in_a_far_compare_an_arrow_tap_moves_the_free_half_whole_and_the_library_keeps_the_held_photo() {
    let k = FarKeys::new(0xC0_000A, Some(20));
    let app = &k.f.app;
    k.compare(19, 25, 0, (true, false));
    let current = k.tap(1);
    assert_eq!((*current.borrow(), k.comparison.partner(app)), (26, Some(19)), "the poll's pair: B's new photo, A's held one");
    assert_eq!((k.comparison.cmp_a_idx.get(), k.comparison.cmp_b_idx.get(), app.get_cmp_focus()), (19, 26, 1));
    k.retarget(&current, crate::comparison::NavKind::Relative);
    assert_eq!((k.comparison.cmp_a_idx.get(), k.comparison.cmp_b_idx.get(), *current.borrow(), app.get_cmp_focus()),
        (19, 26, 26, 1), "the tick's retarget finds the move made");
    drop(k);
    let one = FarKeys::new(0xC0_000B, None);
    one.compare(19, 25, 0, (true, false));
    let current = one.tap(1);
    assert_eq!((*current.borrow(), one.comparison.cmp_b_idx.get(), one.f.app.get_cmp_focus()), (20, 25, 0),
        "one stretch: the key writes `current` alone, as before");
}

/// **A KEY THAT JUMPS IN A FAR COMPARE (END, HOME, THE GRID'S ROWS, N) MAKES ITS MOVE WHOLE TOO** (Codex review 143,
/// finding 1): the jump (`prime_jump`) puts the half that moves on its place, gives it the focus and puts `current` on
/// it at once (`comparison::commit_jump`). A held and focused on 5, B free on 25: End asks for 39, and right after the
/// key B is on 39 with the focus, `current` 39, so the poll's pair is (39, 5). The key place of "nothing moves" (the
/// focused half's own photo) moves nothing. One stretch: `current` alone, as before.
///
/// FALSIFIER (run red once, `cmpkeys3-red`): `commit_jump` answers `false` always: the poll's pair is (39, 25).
#[test]
fn in_a_far_compare_a_jumping_key_moves_the_free_half_whole_and_the_library_keeps_the_held_photo() {
    use slint::platform::Key;
    let k = FarKeys::new(0xC0_000C, Some(20));
    let app = &k.f.app;
    // `sel-jump`'s write of `current`, as `prime_jump` makes it.
    let current = Rc::new(RefCell::new(5usize));
    let (c, weak) = (current.clone(), app.as_weak());
    let (cmp, a, b) = (k.comparison.compare.clone(), k.comparison.cmp_a_idx.clone(), k.comparison.cmp_b_idx.clone());
    app.on_sel_jump(move |idx| {
        let app = weak.upgrade().unwrap();
        let mut c = c.borrow_mut();
        if !crate::comparison::commit_jump(&app, &cmp, &a, &b, idx as usize, &mut c) {
            *c = idx as usize;
        }
    });
    k.compare(5, 25, 0, (true, false));
    k.press(Key::End);
    assert_eq!((*current.borrow(), k.comparison.partner(app)), (39, Some(5)), "the poll's pair: B's new photo, A's held one");
    assert_eq!((k.comparison.cmp_b_idx.get(), app.get_cmp_focus()), (39, 1));
    k.compare(5, 39, 0, (true, false));
    *current.borrow_mut() = 5;
    k.press(Key::End);
    assert_eq!((*current.borrow(), k.comparison.cmp_b_idx.get(), app.get_cmp_focus()), (5, 39, 0),
        "B already on its last: nothing moves, the focus stays");
}

/// **A HELD ARROW IN A FAR COMPARE NEVER MOVES THE FOCUS WHEN THE FREE HALF CANNOT MOVE** (Codex review 143, finding
/// 2): A held and focused on 10 with room to its left, B free on 20, the first photo of its stretch. Left held over
/// three ticks (the scrub, `step_scrub_advance`, then the tick's retarget): both photos and the focus stay, and
/// `current` names A. With room, B steps left from its own place and takes the focus, A stays. One stretch: as before
/// (A's steps move B by as much).
///
/// FALSIFIER (run red once, `cmpkeys3-red`): the scrub's `far` is `None` always (steps from `current`): A's steps
/// move nothing on screen, but the retarget gives B the focus and `current` 20.
#[test]
fn in_a_far_compare_a_held_arrow_never_moves_the_focus_when_the_free_half_cannot_move() {
    let k = FarKeys::new(0xC0_000D, Some(20));
    let app = &k.f.app;
    let b = Browse::new(app, 40);
    let hold = |ticks: usize| {
        let current = RefCell::new(k.focused());
        for _ in 0..ticks {
            let now = Instant::now();
            b.held_with(app, -1, &current, now, &RefCell::new(now - Duration::from_millis(500)), Some(&k.comparison));
            k.retarget(&current, b.nkind.get());
        }
        let now = *current.borrow();
        (k.comparison.cmp_a_idx.get(), k.comparison.cmp_b_idx.get(), now, app.get_cmp_focus())
    };
    k.compare(10, 20, 0, (true, false));
    assert_eq!(hold(3), (10, 20, 10, 0), "B on its stretch's first: nothing moves, the focus stays on A");
    k.compare(10, 30, 0, (true, false));
    let (a_now, b_now, cur_now, focus) = hold(1);
    assert!(a_now == 10 && (20..30).contains(&b_now) && cur_now == b_now && focus == 1, "with room B steps left: {:?}",
        (a_now, b_now, cur_now, focus));
    drop(b);
    drop(k);
    let one = FarKeys::new(0xC0_000E, None);
    let b = Browse::new(&one.f.app, 40);
    one.compare(10, 30, 0, (true, false));
    let current = RefCell::new(10usize);
    let now = Instant::now();
    b.held_with(&one.f.app, -1, &current, now, &RefCell::new(now - Duration::from_millis(500)), Some(&one.comparison));
    assert!(*current.borrow() < 10, "one stretch: the held key steps `current` from A, as before");
    one.retarget(&current, b.nkind.get());
    assert!(one.comparison.cmp_b_idx.get() < 30 && one.comparison.cmp_a_idx.get() == 10 && one.f.app.get_cmp_focus() == 1,
        "…and the tick's retarget moves B by as much");
}

/// **A HELD ARROW THAT CANNOT MOVE THE FREE HALF STILL NOTES THE STEP, AS A TAP DOES** (Codex review 144): with the
/// Review panel pinned on the rejects 5, 25 and 30, A held and focused on 5, B free on 30 (the list's last, in the later
/// stretch). Right held: nothing moves and the focus stays, and the step is noted as refused at the list's end (the
/// line that says why the arrow did nothing). The same note carries `past_last` unpinned, which raises the
/// end-of-folder notice.
///
/// FALSIFIER: the scrub's no-move `break` without its `note_step` (no refusal is noted).
#[test]
fn in_a_far_compare_a_held_arrow_that_cannot_move_still_notes_the_step() {
    let k = FarKeys::new(0xC0_000F, Some(20));
    let app = &k.f.app;
    k.f.rejects(&[5, 25, 30]);
    k.f.tab(2);
    k.f.panel(true);
    assert_eq!(k.f.list(), Some(vec![5, 25, 30]), "the pinned list");
    let b = Browse::new(app, 40);
    k.compare(5, 30, 0, (true, false));
    let _ = pin::take_refused();
    let current = RefCell::new(k.focused());
    let now = Instant::now();
    b.held_with(app, 1, &current, now, &RefCell::new(now - Duration::from_millis(500)), Some(&k.comparison));
    k.retarget(&current, b.nkind.get());
    assert_eq!(
        (k.comparison.cmp_a_idx.get(), k.comparison.cmp_b_idx.get(), *current.borrow(), app.get_cmp_focus()),
        (5, 30, 5, 0),
        "B on the list's last: nothing moves, the focus stays on A"
    );
    assert!(pin::take_refused(), "the step is noted as refused at the list's end, as a tap's is");
}

/// **NO AUTO-ADVANCE: A MARK THAT TAKES THE PHOTO ON SCREEN OUT OF THE LIST LEAVES IT ON SCREEN.** The
/// photo stays through a whole tick's worth of the pin's steps; only the next step moves, to the nearest
/// list photo.
///
/// What keeps this true is structural: no function of the pin takes the photo on screen to write, and
/// the only writers are the movers `no_mover_steps_by_itself` names, each on a person's own step.
///
/// FALSIFIER, RUN: leave `src.sel_gen.get()` out of the pin's key (`State::fresh`, a constant 0 in its
/// place): the list still holds the un-rejected photo, and the first row fails.
#[test]
fn a_mark_that_takes_the_photo_out_of_the_list_leaves_it_on_screen() {
    let f = Folder::new(30, 0xA5_0006);
    f.rejects(&[5, 12, 20]);
    f.tab(2);
    f.panel(true);
    let b = Browse::new(&f.app, 30);
    let cur = RefCell::new(12usize);
    assert_eq!(f.list(), Some(vec![5, 12, 20]), "the photo on screen is in the list");
    // Un-reject the photo on screen: it leaves the list.
    f.mark(12, 0);
    assert_eq!(f.list(), Some(vec![5, 20]), "…and after the mark it is not");
    // A tick with no key held and no notch banked, then the pin's own steps: the photo has not moved.
    let now = Instant::now();
    let (held, scrubbing, at) = (RefCell::new(0), RefCell::new(false), RefCell::new(now));
    crate::navigation::step_scrub_advance(
        &f.app, now, 30, 0, &held, &scrubbing, &at, &at, &at, &cur, &b.shots, &b.thumbs, &b.fastc, &b.tfail, &b.ffail,
        &Default::default(), &b.detail, &b.dfail, &b.dfps, &b.dpace, &b.nkind, None, support::EfficiencyLimits::RELEASED,
    );
    let shown = pin::Shown::default();
    let memo = Cell::new(None);
    let at = *cur.borrow();
    pin::step_follow(&f.app, at, pin::take_moved(at), &crate::review_rows::Lay::one_run(2), &memo);
    pin::step_line(&f.app, *cur.borrow(), 2, &Cell::new(0), &shown);
    assert_eq!(*cur.borrow(), 12, "the photo stays on screen");
    // The next step goes to the nearest list photo after it, or before it.
    assert_eq!(b.held(&f.app, 1, 12, 40), 20);
    assert_eq!(b.held(&f.app, -1, 12, 40), 5);
}

// ── 4. Landings ───────────────────────────────────────────────────────────────────────────────────

fn without(list: &[Shot], gone: &[usize]) -> Vec<Shot> {
    list.iter().filter(|s| !gone.contains(&s.id)).cloned().collect()
}

/// **WHERE A DELETE OR MOVE REJECTED LANDS, PINNED: STAY IF THE PHOTO ON SCREEN STAYED; ELSE THE FIRST
/// LIST PHOTO AFTER IT THAT STAYED; ELSE THE NEAREST LIST PHOTO BEFORE IT; IF NO LIST PHOTO STAYED, THE
/// FOLDER'S RULE. UNPINNED: THE FOLDER'S RULE, AS BEFORE.** Del, a selection delete and Move rejected.
///
/// FALSIFIER, RUN: make `StayedWalk::pinned_from` (`landing_navigation.rs`) answer `self.from(at, not)` alone:
/// the first pinned row lands on the folder's next photo, 3.
#[test]
fn a_pinned_landing_takes_the_lists_next_photo_that_stayed() {
    let old = photos(12);
    let land = |anchor: usize, gone: &[usize], list: Option<&[usize]>| {
        let new = without(&old, gone);
        new[support::land_by_photo_in(&old, anchor, &new, &[], list)].id
    };
    let rejects: &[usize] = &[2, 5, 6, 9];
    // Del on the photo on screen, a reject, on the Rejects list.
    assert_eq!(land(5, &[5], None), 6, "unpinned: the next photo in the folder (which happens to be a reject)");
    assert_eq!(land(2, &[2], None), 3, "unpinned: the folder's next, not a reject");
    assert_eq!(land(2, &[2], Some(rejects)), 5, "pinned: the next reject");
    assert_eq!(land(6, &[6], Some(rejects)), 9);
    assert_eq!(land(9, &[9], Some(rejects)), 6, "the list's last one deleted: the nearest list photo before it");
    // The photo on screen stayed (another tile's photo was deleted): stay, pinned or not.
    assert_eq!(land(5, &[2], Some(rejects)), 5);
    assert_eq!(land(4, &[5], Some(rejects)), 4, "a photo that is not in the list stays too");
    // A photo on screen that is NOT in the list and is deleted: the nearest list photo after it.
    assert_eq!(land(3, &[3], Some(rejects)), 5);
    assert_eq!(land(10, &[10], Some(rejects)), 9, "none after it: the nearest before");
    // A selection delete: several photos leave at once, the photo on screen among them.
    assert_eq!(land(5, &[5, 6], Some(rejects)), 9, "pinned: the first list photo after it that stayed");
    assert_eq!(land(5, &[5, 6], None), 7, "unpinned: the folder's");
    assert_eq!(land(6, &[5, 6, 9], Some(rejects)), 2, "nothing after it stayed: the nearest before");
    // Move rejected on the Rejects list: every list photo leaves, the list is now empty: the folder's rule.
    assert_eq!(land(5, rejects, Some(rejects)), 7, "the list is empty: the folder's next that stayed");
    assert_eq!(land(5, rejects, None), 7);
    // Move rejected on the Reviewed list (picks 1 and 8 with the rejects): the next reviewed photo that stayed.
    let reviewed: &[usize] = &[1, 2, 5, 6, 8, 9];
    assert_eq!(land(5, rejects, Some(reviewed)), 8, "pinned on Reviewed: the next list photo that stayed");
    assert_eq!(land(9, rejects, Some(reviewed)), 8, "…or the nearest before");
    // A named photo (a Recover the person has not moved away from) still wins.
    let new = without(&old, &[5]);
    let named = [new[0].jpg.clone().unwrap()];
    assert_eq!(new[support::land_by_photo_in(&old, 5, &new, &named, Some(rejects))].id, 0, "a named photo wins, as before");
}

/// **THE LANDING READS THE PINNED LIST AT ACCEPTANCE, THROUGH `settle_landing` (the test wrapper
/// `settle_by_photo` supplies the ordering and verdict); AND A HALF OF
/// A/B COMPARE THAT LOST ITS PHOTO TAKES THE LIST'S NEXT.**
///
/// FALSIFIER: use `None` for `pinned` in `settle_landing` (`photo_open.rs`): the pinned rows land
/// on the folder's next.
#[test]
fn the_real_landing_reads_the_pinned_list() {
    let old = photos(12);
    let applied = support::AppliedScan { sort: (crate::SortMethod::Name, false), review_load: support::ReviewLoad::Loaded };
    // A take-out renumbers `Shot.id`, so the photos are told apart by their names here.
    let number = |s: &Shot| s.name[1..].parse::<usize>().unwrap();
    let settle = |anchor: usize, gone: usize, compare: Option<support::ComparePair>| {
        let mut done = support::take_out_scan(&old, &[(gone, old[gone].clone())], PathBuf::from("generated"), None, crate::FolderAttrs::default(), true, None, applied);
        let landing = crate::photo_open::settle_by_photo(&mut done, &old, anchor, 0, compare);
        (number(&done.shots[done.start]), landing, done.shots.iter().map(number).collect::<Vec<_>>())
    };
    assert_eq!(settle(2, 2, None).0, 3, "nothing pinned: the folder's next");
    {
        let _pinned = pin::testing::pin(&[2, 5, 6, 9], 0xA5_0007);
        assert_eq!(settle(2, 2, None).0, 5, "pinned: the list's next");
        assert_eq!(settle(9, 9, None).0, 6, "…or its nearest before");
        // A/B Compare, A on 2 (focused) and B on 9: Del on A. A takes the list's next, 5.
        let pair = support::ComparePair { a: 2, b: 9, focus: 0 };
        let (on, landing, ids) = settle(2, 2, Some(pair));
        let crate::photo_open::CompareLanding::Stays(a, b) = landing else { panic!("Compare stays: {landing:?}") };
        assert_eq!((ids[a], ids[b], on), (5, 9, 5), "the emptied half takes the list's next, and the person is on it");
    }
    assert_eq!(settle(2, 2, None).0, 3, "the guard gone: the folder's again");
    // Unpinned Compare, for the difference: the half takes the folder's next.
    let (_, landing, ids) = settle(2, 2, Some(support::ComparePair { a: 2, b: 9, focus: 0 }));
    let crate::photo_open::CompareLanding::Stays(a, _) = landing else { panic!() };
    assert_eq!(ids[a], 3);
}

// ── 5. What a person sees ─────────────────────────────────────────────────────────────────────────

/// **THE FULL-SCREEN LINE'S TEXT: THE LIST'S OWN NAME, THE PLACE OF THE PHOTO ON SCREEN IN IT AND THE
/// LIST'S SIZE; AN EN DASH FOR THE PLACE WHEN THE PHOTO IS NOT IN THE LIST. ONLY WHILE A PINNED LIST
/// CARRIES INTO FULL SCREEN.**
///
/// FALSIFIER, RUN: answer `i18n::tr("Picks")` for every tab in `list_name` (`review_pin.rs`).
#[test]
fn the_full_screen_line_names_the_list_the_place_and_the_size() {
    let list: Vec<usize> = (0..28).map(|i| i * 3).collect();
    for (mode, name) in [(0, "Reviewed"), (1, "Picks"), (2, "Rejects"), (3, "Rated"), (4, "Rotated"), (5, "Selected")] {
        assert_eq!(pin::line_text(mode, 3, &list), format!("{name} 2 / 28"), "in the list");
        assert_eq!(pin::line_text(mode, 4, &list), format!("{name} \u{2013} / 28"), "not in the list");
    }
    assert_eq!(pin::line_text(1, 81, &list), "Picks 28 / 28");

    let f = Folder::new(90, 0xA5_0008);
    f.picks(&list);
    f.tab(1);
    f.panel(true);
    let (shown, chip) = (pin::Shown::default(), Cell::new(0));
    pin::step_line(&f.app, 3, 1, &chip, &shown);
    assert_eq!(f.app.get_fs_list_text(), "", "in the window the line does not exist: no text");
    f.app.set_glass_on(true);
    f.app.set_immersive(true);
    flush();
    pin::step_line(&f.app, 3, 1, &chip, &shown);
    assert_eq!(f.app.get_fs_list_text(), "Picks 2 / 28");
    pin::step_line(&f.app, 6, 1, &chip, &shown);
    assert_eq!(f.app.get_fs_list_text(), "Picks 3 / 28", "a step: the place moves");
    pin::step_line(&f.app, 7, 1, &chip, &shown);
    assert_eq!(f.app.get_fs_list_text(), "Picks \u{2013} / 28", "a photo that is not in the list");
    f.mark(6, 0);
    pin::step_line(&f.app, 9, 1, &chip, &shown);
    assert_eq!(f.app.get_fs_list_text(), "Picks 3 / 27", "an unflagged photo: the size and the places follow");
    f.app.set_sel_pin(false);
    pin::step_line(&f.app, 9, 1, &chip, &shown);
    assert_eq!(f.app.get_fs_list_text(), "", "unpinned: no text");
}

/// **THE LINE SHOWS ITSELF FOR ITS USUAL LINGER ON ENTERING FULL SCREEN WITH A PINNED LIST; NOT ON
/// ENTERING WITH NOTHING PINNED, AND ONLY ONCE.**
///
/// FALSIFIER, RUN: drop `entered ||` from `step_line_with_reveal` (`review_pin.rs`).
#[test]
fn the_line_shows_itself_on_entering_full_screen_with_a_pinned_list() {
    let f = Folder::new(40, 0xA5_0009);
    f.picks(&[4, 9, 21]);
    f.tab(1);
    let app = &f.app;
    app.set_glass_on(true);
    let (shown, chip) = (pin::Shown::default(), Cell::new(0));
    let linger = |app: &ui::MainWindow| crate::operation_notices::reveal_arm(app);
    // Entering full screen with nothing pinned (the panel closed): the line stays at rest, as before.
    pin::step_line(app, 9, 1, &chip, &shown);
    app.set_immersive(true);
    flush();
    pin::step_line(app, 9, 1, &chip, &shown);
    assert_eq!(chip.get(), 0, "nothing pinned: entering full screen shows nothing");
    app.set_immersive(false);
    flush();
    pin::step_line(app, 9, 1, &chip, &shown);
    // With a pinned list: it shows for its usual linger, once.
    f.panel(true);
    pin::step_line(app, 9, 1, &chip, &shown);
    assert_eq!(chip.get(), 0, "in the window: nothing");
    app.set_immersive(true);
    flush();
    pin::step_line(app, 9, 1, &chip, &shown);
    assert_eq!(chip.get(), linger(app), "entering full screen with a pinned list: the line's own linger");
    chip.set(0);
    pin::step_line(app, 9, 1, &chip, &shown);
    assert_eq!(chip.get(), 0, "once, on the entering tick");
}

/// **THE LINE SHOWS ITSELF WHEN A STEP IS REFUSED AT THE LIST'S END, SO A PERSON CAN SEE WHY THE ARROW
/// DID NOTHING; A STEP THAT MOVED SHOWS NOTHING, AND ONLY A PINNED REFUSAL REVEALS THIS LINE.**
///
/// FALSIFIER, RUN: drop `|| refused` from `step_line_with_reveal` (`review_pin.rs`).
#[test]
fn the_line_shows_itself_when_a_step_is_refused_at_the_lists_end() {
    let f = Folder::new(40, 0xA5_000F);
    f.picks(&[4, 9, 21]);
    f.tab(1);
    f.panel(true);
    let b = Browse::new(&f.app, 40);
    let app = &f.app;
    app.set_glass_on(true);
    app.set_immersive(true);
    flush();
    let (shown, chip) = (pin::Shown::default(), Cell::new(0));
    let linger = |app: &ui::MainWindow| crate::operation_notices::reveal_arm(app);
    pin::step_line(app, 9, 1, &chip, &shown);
    chip.set(0); // the entering tick's own showing
    // A step along the list: the line stays at rest.
    assert_eq!(b.held(app, 1, 9, 40), 21);
    pin::step_line(app, 21, 1, &chip, &shown);
    assert_eq!(chip.get(), 0, "a step that moved shows nothing");
    // A step refused at the list's end: the line shows, so the person sees why the arrow did nothing.
    assert_eq!(b.held(app, 1, 21, 40), 21);
    pin::step_line(app, 21, 1, &chip, &shown);
    assert_eq!(chip.get(), linger(app), "refused at the list's end: the line's linger");
    chip.set(0);
    assert_eq!(b.wheel(app, -1, 4), 4);
    pin::step_line(app, 4, 1, &chip, &shown);
    assert_eq!(chip.get(), linger(app), "the wheel at the list's start too");
    chip.set(0);
    // The actual held-arrow path in a folder opened outside the Library: the end notice is asked for (pick "3b").
    let session = Rc::new(RefCell::new(crate::library_open::OpenSession::for_counter_test()));
    crate::library_open::bind(&session);
    app.set_sel_pin(false);
    assert_eq!(b.held(app, 1, 39, 40), 39);
    pin::step_line(app, 39, 1, &chip, &shown);
    assert_eq!(chip.get(), 0, "an unpinned list end does not raise the Review line");
    assert_eq!(crate::library_open::take_events(), [crate::library_open::WindowEvent::EndOfList], "a plain folder reaches the list end");
}

/// Exercise the same event queue and scope argument as the input handlers, with a generated list.
fn plain_folder_end_events(
    from: usize, direction: i64, pending_after: bool, pin: Option<&[usize]>,
) -> Vec<crate::library_open::WindowEvent> {
    let shots = photos(3);
    let app = crate::test_rig::bare();
    let session = Rc::new(RefCell::new(crate::library_open::OpenSession::for_counter_test()));
    crate::library_open::bind(&session);
    app.set_opening_photo(true);
    app.set_opening_after(pending_after);
    app.set_opening_before(true); // an unfinished start does not hold the end
    let step = next_photo(shots.len(), from, direction, pin);
    crate::library_open::note_list_step(&app, step);
    crate::library_open::take_events()
}

#[test]
fn end_of_list_in_a_plain_folder() {
    assert_eq!(plain_folder_end_events(2, 1, false, None), [crate::library_open::WindowEvent::EndOfList]);
}

#[test]
fn end_of_list_waits_for_the_forward_folder_listing() {
    assert!(plain_folder_end_events(2, 1, true, None).is_empty());
}

#[test]
fn end_of_list_ignores_a_backward_step_at_the_start() {
    assert!(plain_folder_end_events(0, -1, false, None).is_empty());
}

#[test]
fn end_of_list_is_separate_from_a_pinned_refusal() {
    let list = &[0, 2];
    assert!(next_photo(3, 2, 1, Some(list)).refused);
    assert!(plain_folder_end_events(2, 1, false, Some(list)).is_empty());
}

fn one(app: &ui::MainWindow, id: &str) -> E {
    let mut found = crate::test_rig::find(app, id).into_iter();
    let e = found.next().unwrap_or_else(|| panic!("{id} is not mounted"));
    assert!(found.next().is_none(), "{id} is unique");
    e
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.51
}

/// **THE TEXT'S PLACE ON THE LINE: 14 PX AFTER THE THREE DOTS, ENDING WHERE THE DOTS' LAST DOT STANDS
/// WITHOUT IT; THE MARKS, THE VALUES AND THE NAME STAND THAT MUCH FURTHER LEFT; THE LINE'S OWN PIN
/// STAYS. WITH NO TEXT EVERY PLACE IS THE ONE IT WAS.** In the line's text style. Since the review's fix 2
/// "that much" is the room for the widest text the tab can show (14 px or more after the dots).
///
/// FALSIFIER, RUN: in `main_window.slint` take `- fsline.shift` off `fsdots`' `x` (the dots stay where
/// they were, under the text).
#[test]
fn the_list_text_sits_14_px_after_the_dots_and_moves_the_marks_left() {
    let (w, h) = (1440.0, 900.0);
    let app = boot(w, h);
    app.set_empty_state(false);
    app.set_rating(3);
    app.set_flagged(true);
    app.set_cur_in_selection(true);
    app.set_info_name("P00017".into());
    app.set_glass_on(true);
    app.set_immersive(true);
    app.set_glass_line_pin(true); // the line is up, so every part is drawn
    flush();
    frame(&app);
    let place = |id: &str| rect(&one(&app, id));
    let ids = ["MainWindow::fsflag", "MainWindow::fsrej", "MainWindow::fsstars", "MainWindow::fsdots", "MainWindow::fscheck", "MainWindow::fsnamebox"];
    let before: Vec<_> = ids.iter().map(|id| place(id)).collect();
    let pin_before = place("MainWindow::fspin");
    let right = w - 10.0; // `fs-right`
    assert!(near(before[3].0, right - 61.0), "the dots at their place with no text: {:?}", before[3]);
    let geo_before = app.get_fs_check_geo();
    assert!(near(geo_before.x, right - 244.0), "no text: no room taken, CHECK at its place: {geo_before:?}");

    app.set_fs_list_text("Picks 2 / 28".into());
    app.set_fs_list_wide(pin::line_wide(1, 28).into()); // the review's fix 2: the room is the widest form's
    flush();
    frame(&app);
    let text = place("MainWindow::fslist");
    assert!(text.2 > 40.0 && text.2 < 110.0, "the text is drawn at its own width: {text:?}");
    // It ends where the dots' last dot stood: the dots' ink ran from 7 to 21 px in their 28 px button.
    assert!(near(text.0 + text.2, right - 40.0), "the text ends where the dots ended: {text:?}");
    // The review's fix 2: the room is the widest form the tab can show and 14 px, on an even number of screen pixels
    // (at 100 % here: rounded up to the even pixel).
    let wide = place("MainWindow::fslistwide").2;
    let shift = ((wide + 14.0) / 2.0 - 0.001).ceil() * 2.0;
    assert!(shift >= text.2 + 14.0, "the room holds the text shown and 14 px: {shift} for {text:?}");
    let after: Vec<_> = ids.iter().map(|id| place(id)).collect();
    for (id, (was, now)) in ids.iter().zip(before.iter().zip(&after)) {
        assert!(near(was.0 - now.0, shift) && near(was.1, now.1), "{id} stands the room further left: {was:?} → {now:?}");
    }
    // At least 14 px from the dots' last dot (the button's left + 21) to the text: the room less the text's width.
    let gap = text.0 - (after[3].0 + 21.0);
    assert!(gap >= 14.0 - 0.01 && near(gap, shift - text.2), "14 px or more after the three dots: dots {:?}, text {text:?}", after[3]);
    assert_eq!(place("MainWindow::fspin"), pin_before, "the line's own pin stays where it is");
    assert!(text.0 + text.2 <= pin_before.0 + 6.0, "the text ends before the pin's drawing");
    let geo = app.get_fs_check_geo();
    assert!(near(geo_before.x - geo.x, shift), "CHECK's geometry (Rust's ink reads it) moved with the marks");
    // No text again: every place is back.
    app.set_fs_list_text("".into());
    app.set_fs_list_wide("".into());
    flush();
    frame(&app);
    let back: Vec<_> = ids.iter().map(|id| place(id)).collect();
    assert_eq!(back, before, "with no text the line is the one it was");
}

/// **FIX 2 OF THE REVIEW OF THE NEW LOOK: THE FULL-SCREEN LINE KEEPS ITS MARKS STILL.** With a pinned list of 28 in
/// full screen, the flag, the reject, the stars, the dots, CHECK and the name stand at ONE place for the 9th photo, the
/// 10th and one not in the list, with the line up and at rest (hidden); that room holds every form the tab can show
/// (the count in both places with each digit, and the dash) and 14 px; it is an even number of screen pixels at 100,
/// 125, 150, 175 and 200 %, so the flag, on whole pixels with no list, stays on whole pixels; with no pinned list the
/// line's places are the ones it had. Through the tick's own step (`step_line_with_reveal`, by its test shim
/// `step_line`).
///
/// FALSIFIER, RUN: take the room from the text shown (`fslist.preferred-width + 14px` for `shift` in
/// `main_window.slint`): the marks move between the 9th and the 10th.
#[test]
fn the_full_screen_line_keeps_its_marks_still_while_the_place_changes() {
    let list: Vec<usize> = (0..28).map(|i| i * 3).collect();
    let ids = ["MainWindow::fsflag", "MainWindow::fsrej", "MainWindow::fsstars", "MainWindow::fsdots", "MainWindow::fsnamebox"];
    for (k, scale) in [1.0f32, 1.25, 1.5, 1.75, 2.0].into_iter().enumerate() {
        let f = Folder::new(90, 0xA5_0301 + k as u64);
        f.picks(&list);
        f.tab(1);
        f.panel(true);
        let app = &f.app;
        app.window().dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: scale });
        app.global::<ui::Theme>().set_device_scale(scale);
        app.set_empty_state(false);
        app.set_rating(3);
        app.set_flagged(true);
        app.set_cur_in_selection(true);
        app.set_info_name("P00017".into());
        app.set_glass_on(true);
        app.set_immersive(true);
        app.set_glass_line_pin(true); // the line up
        flush();
        frame(app);
        let places = || -> (Vec<(f32, f32, f32, f32)>, f32) { (ids.iter().map(|id| rect(&one(app, id))).collect(), app.get_fs_check_geo().x) };
        let none = places();
        let (shown, chip) = (pin::Shown::default(), Cell::new(0));
        let mut seen = Vec::new();
        for (c, want) in [(24, "Picks 9 / 28"), (27, "Picks 10 / 28"), (25, "Picks \u{2013} / 28")] {
            pin::step_line(app, c, 1, &chip, &shown);
            assert_eq!(app.get_fs_list_text(), want, "at {scale}");
            flush();
            frame(app);
            seen.push((want, places()));
            // Every form fits the room: the text and 14 px.
            let text = rect(&one(app, "MainWindow::fslist")).2;
            let room = none.0[0].0 - seen.last().unwrap().1 .0[0].0;
            assert!(room >= text + 14.0 - 0.01, "at {scale}: {want} ({text} px) fits the room {room}");
        }
        // At rest (the line hidden), the place changing: the lit marks still do not move.
        app.set_glass_line_pin(false);
        flush();
        frame(app);
        pin::step_line(app, 24, 1, &chip, &shown);
        flush();
        frame(app);
        seen.push(("at rest", places()));
        for (what, p) in &seen[1..] {
            assert_eq!(p, &seen[0].1, "at {scale}: the marks stand where they stood for {} ({what})", seen[0].0);
        }
        let shift = none.0[0].0 - seen[0].1 .0[0].0;
        let dev = shift * scale;
        assert!((dev - dev.round()).abs() < 1e-3 && dev.round() as i64 % 2 == 0, "at {scale}: the room is an even number of screen pixels ({dev})");
        let flag = seen[0].1 .0[0].0 * scale;
        let flag_none = none.0[0].0 * scale;
        assert!((flag_none - flag_none.round()).abs() > 1e-3 || (flag - flag.round()).abs() < 1e-3, "at {scale}: the flag on whole pixels ({flag})");
        // No pinned list: the line's places are the ones it had.
        app.set_sel_pin(false);
        pin::step_line(app, 24, 1, &chip, &shown);
        flush();
        frame(app);
        assert_eq!(app.get_fs_list_wide(), "", "at {scale}: no room asked for");
        assert_eq!(places(), none, "at {scale}: with no pinned list the line is the one it was");
    }
    // The forms: the count written in both places with each digit, and the dash, one a line, in the tab's words.
    let wide = pin::line_wide(1, 28);
    assert_eq!(wide.lines().count(), 11);
    assert!(wide.lines().any(|l| l == "Picks 88 / 88") && wide.lines().any(|l| l == "Picks 11 / 11") && wide.lines().any(|l| l == "Picks \u{2013} / 28"));
    assert!(pin::line_wide(2, 7).lines().all(|l| l.starts_with("Rejects ")));
}

/// **THE PIN BUTTON: IN THE PANEL'S HEADER BESIDE ITS ×, THE ×'S SIZE, ITS DRAWING EXACTLY CENTRED; A
/// CLICK TURNS THE PIN OFF AND ON; ITS TIP IS THE OWNER'S WORDS.**
///
/// FALSIFIER, RUN: place `selpin`'s `PinGlyph` at `x: 5px` (`main_window.slint`): it is a pixel off
/// centre. And: drop the `Tip.text == root.sel-pin-tip` line from `changed sel-open`: the tip stays on
/// screen after the panel has closed.
#[test]
fn the_pin_button_sits_beside_the_x_and_a_click_turns_it_off_and_on() {
    use i_slint_core::input::MouseEvent;
    use i_slint_core::items::PointerEventButton;
    use i_slint_core::lengths::LogicalPoint;
    let app = boot(1400.0, 900.0);
    app.set_empty_state(false);
    app.set_sel_open(true);
    flush();
    frame(&app);
    let button = rect(&one(&app, "MainWindow::selwrap / ReviewPanel::selpin"));
    let close = E::find_by_element_id(&app, "PanelHeader::phclose")
        .map(|e| rect(&e))
        .find(|c| near(c.1, button.1) && c.0 > button.0 && c.0 < button.0 + 60.0)
        .expect("the Review panel's × beside the pin");
    assert_eq!((button.2, button.3), (close.2, close.3), "the ×'s own size");
    assert!(near(button.1, close.1), "on the header's row: {button:?} {close:?}");
    assert!(button.0 + button.2 <= close.0 + 0.01 && close.0 - (button.0 + button.2) < 12.0, "beside the ×, on its left: {button:?} {close:?}");
    let glyph = E::find_by_element_type_name(&app, "PinGlyph")
        .map(|e| rect(&e))
        .find(|g| g.0 >= button.0 && g.0 + g.2 <= button.0 + button.2 && g.1 >= button.1 && g.1 + g.3 <= button.1 + button.3)
        .expect("the pin's drawing inside its button");
    assert_eq!((glyph.2, glyph.3), (16.0, 16.0), "the 16 px pin");
    assert!(near(glyph.0 - button.0, (button.2 - 16.0) / 2.0) && near(glyph.1 - button.1, (button.3 - 16.0) / 2.0), "exactly centred: {glyph:?} in {button:?}");
    assert!((button.2 - 16.0) % 2.0 == 0.0, "an even gap on both sides: whole pixels");
    let click = |x: f32, y: f32| {
        let window = i_slint_core::window::WindowInner::from_pub(app.window());
        let (position, button) = (LogicalPoint::new(x, y), PointerEventButton::Left);
        window.process_mouse_input(MouseEvent::Pressed { position, button, click_count: 1, touch_finger_id: 0 });
        window.process_mouse_input(MouseEvent::Released { position, button, click_count: 1, touch_finger_id: 0 });
        flush();
    };
    assert!(app.get_sel_pin(), "on when the panel opens");
    click(button.0 + button.2 / 2.0, button.1 + button.3 / 2.0);
    assert!(!app.get_sel_pin(), "a click turns it off");
    assert!(app.get_sel_open(), "…without closing the panel");
    click(button.0 + button.2 / 2.0, button.1 + button.3 / 2.0);
    assert!(app.get_sel_pin(), "and on again");
    // Off, then the panel closed and reopened: on again.
    click(button.0 + button.2 / 2.0, button.1 + button.3 / 2.0);
    app.set_sel_open(false);
    flush();
    app.set_sel_open(true);
    flush();
    assert!(app.get_sel_pin(), "the reopened panel is pinned");
    // Its tip is the owner's words, and it goes with the panel: a button unmounted under the pointer
    // never reports its hover going, so the panel's close clears it (ledger L22).
    let hover = |x: f32, y: f32| {
        i_slint_core::window::WindowInner::from_pub(app.window())
            .process_mouse_input(MouseEvent::Moved { position: LogicalPoint::new(x, y), touch_finger_id: 0 });
        flush();
    };
    let tip = || app.global::<ui::Tip>().get_text().to_string();
    frame(&app);
    let button = rect(&one(&app, "MainWindow::selwrap / ReviewPanel::selpin"));
    hover(900.0, 500.0); // off the panel first, so the pointer arrives on the button
    hover(button.0 + button.2 / 2.0, button.1 + button.3 / 2.0);
    assert_eq!(tip(), "Step through panel photos", "the tip is the owner's words");
    app.set_sel_open(false);
    flush();
    assert_eq!(tip(), "", "the panel closed under the pointer: the tip goes with it");
}

/// **THE PANEL KEEPS THE STEPPED-TO TILE IN VIEW: WHEN A PINNED STEP OR LANDING MOVED THE PHOTO IT
/// SCROLLS JUST ENOUGH TO SHOW ITS TILE; A TILE IN VIEW MOVES NOTHING; IT NEVER SCROLLS OTHERWISE.**
///
/// FALSIFIER, RUN: in `step_follow` (`review_pin.rs`) scroll to `Some(lay.recenter(row, app.get_sel_vp_h()))` (the
/// panel's opening rule: the row in the middle) in place of `lay.reveal`: a step to a tile in view scrolls. (The
/// arithmetic alone is the writer's row `the_scroll_that_just_shows_a_row_moves_no_further_than_needed`,
/// `review_rows_tests.rs`.)
#[test]
fn the_panel_scrolls_just_enough_to_show_the_stepped_to_tile() {
    use crate::review_rows::SEL_ROW_PITCH;
    let view = 400.0f32;

    // The step. Forty picks (twenty rows), the panel's view 400 px tall at the top.
    let f = Folder::new(200, 0xA5_000A);
    let picks: Vec<usize> = (0..40).map(|i| i * 5).collect();
    f.picks(&picks);
    f.tab(1);
    f.panel(true);
    let app = &f.app;
    app.set_sel_vp_h(view);
    app.set_sel_vp_y(0.0);
    let memo = Cell::new(None);
    let seq = |app: &ui::MainWindow| app.get_sel_scroll_seq();
    let start = seq(app);
    let follow = |c: usize, moved: bool| pin::step_follow(app, c, moved, &crate::review_rows::Lay::one_run(40), &memo);
    follow(picks[0], false);
    assert_eq!(seq(app), start, "nothing moved: nothing scrolls");
    // A pinned step to the next tiles of the first two rows: in view, nothing.
    for &c in &picks[1..4] {
        follow(c, true);
    }
    assert_eq!(seq(app), start, "a step to a tile in view scrolls nothing");
    // A step onto the third row (cut by the view's bottom): just enough.
    follow(picks[4], true);
    assert_eq!(seq(app), start + 1, "the stepped-to tile was out of view: one scroll");
    assert!((app.get_sel_scroll_y() + (3.0 * SEL_ROW_PITCH - view)).abs() < 0.01, "just enough: {}", app.get_sel_scroll_y());
    assert!(memo.take().is_some(), "and the tick is told the scroll is its own");
    app.set_sel_vp_y(app.get_sel_scroll_y()); // the Flickable took it
    // The same tile again (a landing that put the next photo in the same place): in view now, nothing.
    follow(picks[4], true);
    assert_eq!(seq(app), start + 1, "a tile in view scrolls nothing");
    // The photo changed some other way (a click on the filmstrip, a jump): the panel keeps still.
    follow(picks[30], false);
    assert_eq!(seq(app), start + 1, "another mover: the panel never scrolls by itself");
    // A pinned step back up to the first row from there.
    app.set_sel_vp_y(-(15.0 * SEL_ROW_PITCH));
    follow(picks[1], true);
    assert_eq!(seq(app), start + 2);
    assert!(app.get_sel_scroll_y().abs() < 0.01, "from above: the row's top at the view's top");
    // Unpinned, in full screen (the panel is not there) and onto a photo that is not in the list: nothing.
    app.set_sel_pin(false);
    follow(picks[39], true);
    app.set_sel_pin(true);
    app.set_immersive(true);
    follow(picks[38], true);
    app.set_immersive(false);
    follow(picks[38] + 1, true);
    assert_eq!(seq(app), start + 2, "unpinned, hidden or not in the list: nothing");
    // The movers raise the flag themselves: a held arrow that moved along the list, and only then.
    let b = Browse::new(app, 200);
    let _ = pin::take_moved(0);
    assert_eq!(b.held(app, 1, 5, 40), 10);
    assert!(pin::take_moved(10), "a pinned step that moved says so");
    assert!(!pin::take_moved(10), "…once");
    assert_eq!(b.held(app, 1, 195, 40), 195);
    assert!(!pin::take_moved(195), "a refused step does not");
    // Home and End ask for a list photo; they count once that photo is the one on screen (the jump is
    // `sel-jump`'s, which may refuse it).
    pin::note_jump(195);
    assert!(!pin::take_moved(60), "End was asked, the jump did not happen: nothing");
    pin::note_jump(195);
    assert!(pin::take_moved(195), "End landed on the list's last photo");
    // A pinned landing on another photo counts whatever its place (the next photo often slides into the
    // deleted one's place).
    pin::note_landed();
    assert!(pin::take_moved(195), "a pinned landing says so");
    app.set_sel_pin(false);
    assert_eq!(b.held(app, 1, 5, 40), 6);
    assert!(!pin::take_moved(6), "an unpinned step does not");
}

// ── 6. The cost ───────────────────────────────────────────────────────────────────────────────────

/// **A STEP'S OWN WORK DOES NOT GROW WITH THE FOLDER: AT 100,000 PHOTOS WITH A LIST OF 20,000 THE LIST
/// IS WORKED OUT ONCE, AND A STEP THROUGH THE LIST COSTS WHAT A STEP THROUGH THE FOLDER COSTS (A FEW
/// COMPARES AND A BINARY SEARCH).** Prints the measured numbers (`--nocapture`).
///
/// FALSIFIER, RUN: `self.key.set(None)` just before `self.nonempty()` at the end of `State::fresh`
/// (`review_pin.rs`): the list is worked out on every ask and the count row fails (a step then costs
/// the whole list, milliseconds).
#[test]
fn a_step_costs_the_same_at_a_hundred_thousand_photos() {
    let (len, steps) = (100_000usize, 20_000usize);
    let f = Folder::new(len, 0xA5_000B);
    f.picks(&(0..len).step_by(5).collect::<Vec<_>>());
    f.tab(1);
    // The folder's steps, with the panel closed.
    let walk = |start: usize| {
        let t = Instant::now();
        let mut c = start;
        for _ in 0..steps - 1 {
            let order = pin::order(&f.app);
            c = next_photo(len, c, 1, order.list()).to;
        }
        (c, t.elapsed())
    };
    let (end, folder) = walk(0);
    assert_eq!(end, steps - 1);
    f.panel(true);
    let t = Instant::now();
    let built = pin::testing::builds();
    assert_eq!(f.list().unwrap().len(), 20_000);
    let first = t.elapsed();
    let (end, pinned) = walk(0);
    assert_eq!(end, (steps - 1) * 5, "every step landed on the list's next photo");
    assert_eq!(pin::testing::builds(), built + 1, "the list was worked out once for 19,999 steps");
    let per = |d: Duration| d.as_secs_f64() * 1e9 / (steps - 1) as f64;
    println!(
        "A5 cost: {len} photos, a list of 20000: working the list out once {:.2} ms; a step through the folder {:.0} ns, through the pinned list {:.0} ns",
        first.as_secs_f64() * 1e3, per(folder), per(pinned),
    );
    // Generous bounds (an unoptimised test build on a busy PC): a step is far under a tick's 16 ms
    // either way, and nowhere near the list's own cost.
    assert!(per(pinned) < 50_000.0, "a pinned step is bounded: {:.0} ns", per(pinned));
    assert!(pinned < first * (steps as u32 / 20), "…and is not the list being worked out again each time");
}

/// **A HELD ARROW PAYS OUT THE SAME NUMBER OF STEPS A SECOND THROUGH A LIST AS THROUGH THE FOLDER**,
/// through the tick's own payout (`step_scrub_advance`) on a made-up clock: two seconds of 60 ticks a
/// second at the default 30 photos a second.
///
/// FALSIFIER, RUN: in `step_scrub_advance` (`navigation.rs`) add
/// `if order.list().is_some() { *la += interval; }` beside `*la += interval;`: the list pays out half
/// as many steps.
#[test]
fn a_held_arrow_pays_out_as_fast_through_a_list_as_through_the_folder() {
    let len = 100_000usize;
    let f = Folder::new(len, 0xA5_000C);
    f.picks(&(0..len).step_by(5).collect::<Vec<_>>());
    f.tab(1);
    let b = Browse::new(&f.app, 0); // no photo list: the step reads it only for a wait that is off here
    let payout = |app: &ui::MainWindow| {
        let t0 = Instant::now();
        let cur = RefCell::new(0usize);
        let last_adv = RefCell::new(t0);
        let mut steps = 0usize;
        for tick in 1..=120u64 {
            let now = t0 + Duration::from_micros(tick * 16_667);
            let was = *cur.borrow();
            let (held, scrubbing, last_key, last_motion) = (RefCell::new(1), RefCell::new(true), RefCell::new(now), RefCell::new(now));
            crate::navigation::step_scrub_advance(
                app, now, len, 0, &held, &scrubbing, &last_key, &last_adv, &last_motion, &cur, &b.shots, &b.thumbs,
                &b.fastc, &b.tfail, &b.ffail, &Default::default(), &b.detail, &b.dfail, &b.dfps, &b.dpace, &b.nkind,
                None, support::EfficiencyLimits::RELEASED,
            );
            let now_at = *cur.borrow();
            if now_at != was {
                steps += (now_at - was) / if pin::current().list().is_some() { 5 } else { 1 };
            }
        }
        steps
    };
    let folder = payout(&f.app);
    f.panel(true);
    let list = payout(&f.app);
    println!("A5 cost: a held arrow over 2 s at 30 photos a second: {folder} steps through the folder, {list} through the pinned list");
    assert_eq!(list, folder, "the same number of steps");
    assert!((58..=62).contains(&folder), "about 60 steps in two seconds: {folder}");
}

// ── 7. Preparing ahead ────────────────────────────────────────────────────────────────────────────

/// **THE LANE IS THE FOLDER WITH NOTHING PINNED (A PLACE IS THE PHOTO'S INDEX) AND THE PINNED LIST WITH
/// THE PIN ON, WITH THE PHOTO ON SCREEN STANDING WHERE IT FALLS IN THE FOLDER'S ORDER.**
///
/// FALSIFIER, RUN: in `Lane::place` (`review_pin.rs`) answer `at` for every list photo (drop the
/// `at + 1` for a photo after a photo on screen that is not in the list): the "between two" rows fail.
#[test]
fn the_lane_is_the_folder_with_nothing_pinned_and_the_list_with_the_pin_on() {
    // Nothing pinned: the folder.
    let folder = pin::Order::default();
    let lane = folder.lane(7, 40);
    assert_eq!((lane.here(), lane.len()), (7, 40));
    for i in [0usize, 6, 7, 8, 39] {
        assert_eq!((lane.photo(i), lane.place(i)), (i, Some(i)), "a place is the photo's index");
    }
    assert_eq!((folder.steps(7, 12), folder.steps(7, 2), folder.distance(7, 2)), (Some(5), Some(-5), 5));
    // Pinned, the photo on screen in the list.
    let order = pin::Order::of(&[3, 10, 11, 25, 39]);
    let lane = order.lane(11, 40);
    assert_eq!((lane.here(), lane.len()), (2, 5));
    assert_eq!((0..5).map(|at| lane.photo(at)).collect::<Vec<_>>(), [3, 10, 11, 25, 39]);
    assert_eq!((lane.place(3), lane.place(11), lane.place(25), lane.place(39), lane.place(12)), (Some(0), Some(2), Some(3), Some(4), None));
    assert_eq!((order.steps(11, 39), order.steps(11, 3), order.steps(11, 11), order.steps(11, 12)), (Some(2), Some(-2), Some(0), None));
    assert!(order.distance(11, 12) >= pin::FAR && order.distance(11, 30) > order.distance(11, 12), "a photo no step reaches is far, the further one further");
    // Pinned, the photo on screen between two list photos: it takes a place of its own.
    let lane = order.lane(12, 40);
    assert_eq!((lane.here(), lane.len()), (3, 6));
    assert_eq!((0..6).map(|at| lane.photo(at)).collect::<Vec<_>>(), [3, 10, 11, 12, 25, 39], "between two");
    assert_eq!((lane.place(11), lane.place(12), lane.place(25), lane.place(39), lane.place(13)), (Some(2), Some(3), Some(4), Some(5), None), "between two");
    assert_eq!((order.steps(12, 25), order.steps(12, 11), order.steps(12, 39)), (Some(1), Some(-1), Some(2)));
    // Before the whole list, and on its last photo.
    let lane = order.lane(0, 40);
    assert_eq!((lane.here(), lane.len(), lane.photo(0), lane.photo(1), lane.place(3)), (0, 6, 0, 3, Some(1)));
    let lane = order.lane(39, 40);
    assert_eq!((lane.here(), lane.len(), lane.photo(4)), (4, 5, 39));
    // Every place leads back to itself.
    for c in [0usize, 3, 4, 11, 12, 30, 39] {
        let lane = order.lane(c, 40);
        for at in 0..lane.len() {
            assert_eq!(lane.place(lane.photo(at)), Some(at), "photo on screen {c}, place {at}");
        }
    }
}

/// The browsing-size tier's step with its handles, as the tick hands them over (Turbo's limits, no
/// hold, no throttle; the RAM keep-alive off, so every ask goes to the decode pool's queue).
struct Ahead {
    fast: crate::FastTier,
    cur_atomic: AtomicUsize,
    drain_buf: RefCell<std::collections::VecDeque<crate::Decoded>>,
    budget: Cell<u64>,
    ahead: Cell<usize>,
    behind: Cell<usize>,
    eff_win: Cell<(usize, usize)>,
    pf_win: Cell<(usize, usize)>,
    meter_win: Cell<(usize, usize)>,
    l2: RefCell<crate::L2Store>,
    gamut: std::sync::atomic::AtomicU32,
    sup: std::sync::atomic::AtomicBool,
    tx: std::sync::mpsc::SyncSender<crate::UploadJob>,
    _rx: std::sync::mpsc::Receiver<crate::UploadJob>, // kept open: the step's upload channel
    hits: Cell<u32>,
    rot: crate::RotState,
    c_serves: Cell<bool>,
    cap_eff: Cell<usize>,
    compare: Cell<bool>,
    cmp_a: Cell<usize>,
    cmp_b: Cell<usize>,
    cloud: support::CloudNotes,
}

impl Ahead {
    fn new() -> Ahead {
        let (tx, _rx) = std::sync::mpsc::sync_channel::<crate::UploadJob>(64);
        Ahead {
            fast: crate::FastTier::new(),
            cur_atomic: AtomicUsize::new(0),
            drain_buf: RefCell::new(Default::default()),
            budget: Cell::new(150 * 22_000_000),
            ahead: Cell::new(105),
            behind: Cell::new(35),
            eff_win: Cell::new((0, 0)),
            pf_win: Cell::new((0, 0)),
            meter_win: Cell::new((0, 0)),
            l2: RefCell::new(crate::L2Store::new(0, 32_000_000_000)),
            gamut: std::sync::atomic::AtomicU32::new(crate::Gamut::Srgb.to_i32() as u32),
            sup: std::sync::atomic::AtomicBool::new(false),
            tx,
            _rx,
            hits: Cell::new(0),
            rot: crate::RotState::new(true),
            c_serves: Cell::new(false),
            cap_eff: Cell::new(0),
            compare: Cell::new(false),
            cmp_a: Cell::new(0),
            cmp_b: Cell::new(0),
            cloud: Mutex::new(HashSet::new()),
        }
    }

    /// One tick of the real step on photo `c`: what it queued for the decode pool, in order.
    fn asks(&self, c: usize, shots: &[Shot]) -> Vec<usize> {
        self.c_serves.set(false);
        crate::render_prefetch::step_prefetch_fast(
            c, shots.len(), shots, &self.cur_atomic, &self.drain_buf, &self.fast, &self.compare, &self.cmp_a, &self.cmp_b,
            &self.budget, &self.ahead, &self.behind, &self.eff_win, &self.pf_win, &self.meter_win,
            support::FastCostView::inert(), usize::MAX, &self.cap_eff, false, None, 0.67,
            &crate::navigation::PreviewPriority::default(), 1, &self.l2, false, 2048,
            &self.gamut, &self.sup, &self.tx, &self.hits, false, false, false, &self.c_serves, &self.rot, false, 0,
            support::mode_limits(support::MODE_PERFORMANCE, support::CustomLimits::BALANCED_COPY, None, 18, 30.0, None, None, None),
            &self.cloud,
        );
        let queue = self.fast.pump.0.lock().unwrap();
        queue.queue.iter().copied().collect()
    }
}

/// **PREPARING AHEAD AT BROWSING SIZE ASKS FOR THE LIST'S NEIGHBOURS WHILE PINNED** (the pinned list's
/// photos round the photo on screen, nearest first on each side of the list, however far apart in the folder),
/// **AND FOR THE FOLDER'S NEIGHBOURS WITH NOTHING PINNED, AS BEFORE.** The tick's real step.
///
/// FALSIFIER, RUN: in `step_prefetch_fast` (`render_prefetch.rs`) take the lane from
/// `crate::review_pin::Order::default()` in place of `order`: the pinned rows ask for the folder's
/// neighbours.
#[test]
fn preparing_ahead_at_browsing_size_asks_for_the_lists_neighbours() {
    let shots = photos(6_000);
    let list: Vec<usize> = (0..240).map(|i| i * 25).collect(); // every 25th photo
    let rig = Ahead::new();
    // The cache bar paces the two sides. Each side starts with its own nearest photos.
    let folder = rig.asks(3_000, &shots);
    let (pa, pb) = rig.eff_win.get();
    assert!((40..=110).contains(&pa) && (10..=110).contains(&pb), "the kept window: {pa} ahead, {pb} behind");
    let mut want: Vec<usize> = (3_000 - pb..=3_000 + pa).collect();
    assert_eq!({ let mut got = folder.clone(); got.sort(); got }, want, "nothing pinned: the folder's places round the photo");
    assert_eq!(folder[0], 3_000);
    assert!(folder.iter().copied().filter(|&i| i < 3_000).take(2).eq([2_999, 2_998]));
    assert!(folder.iter().copied().filter(|&i| i > 3_000).take(2).eq([3_001, 3_002]));
    assert_eq!(rig.meter_win.get(), (pa, pb), "the meter counts that window");
    // Pinned on the list, the photo on screen in it (its 121st photo): the LIST's photos round it.
    {
        let _pinned = pin::testing::pin(&list, 0xA5_0101);
        let pinned = rig.asks(3_000, &shots);
        want = list[120 - pb..=120 + pa].to_vec();
        assert_eq!({ let mut got = pinned.clone(); got.sort(); got }, want, "pinned: {pb} list photos back to {pa} on, nothing else");
        assert_eq!(pinned[0], 3_000);
        assert!(pinned.iter().copied().filter(|&i| i < 3_000).take(2).eq([2_975, 2_950]));
        assert!(pinned.iter().copied().filter(|&i| i > 3_000).take(2).eq([3_025, 3_050]));
        assert!(pinned.contains(&(3_000 + 25 * pa)), "the far end of the window is {} folder places away, and asked for", 25 * pa);
        assert_eq!(rig.eff_win.get(), (pa, pb), "the same size of window, counted in list photos");
        assert_eq!(rig.meter_win.get(), (pa, pb));
        // A photo on screen that is not in the list: itself, then the list's photos on both sides.
        let off = rig.asks(3_010, &shots);
        assert_eq!(off[0], 3_010);
        assert!(off.iter().copied().filter(|&i| i < 3_010).take(2).eq([3_000, 2_975]));
        assert!(off.iter().copied().filter(|&i| i > 3_010).take(2).eq([3_025, 3_050]));
        assert!(off.iter().all(|i| *i == 3_010 || i % 25 == 0), "nothing but the photo on screen and list photos");
        // On the list's last photo the window stops with the list.
        let end = rig.asks(5_975, &shots);
        assert_eq!(end.len(), pb + 1, "the list's last photo: nothing ahead");
        assert_eq!(rig.meter_win.get(), (0, pb), "…and the meter counts none ahead");
    }
    assert_eq!(rig.asks(3_000, &shots), folder, "the pin gone: the folder's window again");
}

fn ready_frame() -> crate::tick::FastEntry {
    crate::tick::FastEntry {
        rendition: Default::default(),
        img: slint::Image::from_rgba8(slint::SharedPixelBuffer::new(1, 1)),
        w: 1,
        h: 1,
        blur: Arc::from(vec![0u8; 4].into_boxed_slice()),
        bw: 1,
        bh: 1,
        dim: 1,
        turns: 0,
    }
}

/// **WHAT IS KEPT READY IS KEPT ALONG THE LANE.** When the browsing-size cache is over its limit,
/// pinned, the list's photos round the photo on screen stay and everything else goes first (a photo
/// that is not on the list, then the list's photos outside the window), so a frame decoded for the
/// list's next photo is not thrown out for being far off in the folder. With nothing pinned the
/// folder's window is kept, as before.
///
/// FALSIFIER, RUN: in `evict_fast_window_aware` (`render_upload.rs`) take the steps from
/// `crate::review_pin::Order::default()` in place of `order`: pinned, the folder's neighbours are kept
/// and the list's are thrown out.
#[test]
fn the_cache_keeps_the_lists_neighbours_while_pinned() {
    let list: Vec<usize> = (0..120).map(|i| i * 25).collect();
    let held = [1_300, 1_450, 1_475, 1_499, 1_500, 1_501, 1_502, 1_525, 1_550, 1_575, 1_600, 1_900];
    let cache = || {
        let mut cache = crate::tick::FastCache::default();
        for i in held {
            cache.insert(i, ready_frame());
        }
        cache
    };
    let kept = |cache: &crate::tick::FastCache| {
        let mut kept: Vec<usize> = cache.keys().collect();
        kept.sort();
        kept
    };
    let protected = |i: usize| i == 1_500;
    // A window of 4 ahead and 2 behind, room for 7 frames.
    let mut folder = cache();
    crate::render_upload::evict_at_arrival(&mut folder, 1_500, (4, 2), u64::MAX, 7, &protected, false);
    assert_eq!(kept(&folder), [1_475, 1_499, 1_500, 1_501, 1_502, 1_525, 1_550], "nothing pinned: nearest in the folder, as before");
    let _pinned = pin::testing::pin(&list, 0xA5_0102);
    let mut pinned = cache();
    crate::render_upload::evict_at_arrival(&mut pinned, 1_500, (4, 2), u64::MAX, 7, &protected, false);
    assert_eq!(kept(&pinned), [1_450, 1_475, 1_500, 1_525, 1_550, 1_575, 1_600], "pinned: the list's 2 behind and 4 ahead, and the photo on screen");
    // Room for 9: the two list photos outside the window stay before any photo that is not on the list.
    let mut roomy = cache();
    crate::render_upload::evict_at_arrival(&mut roomy, 1_500, (4, 2), u64::MAX, 9, &protected, false);
    assert_eq!(kept(&roomy), [1_300, 1_450, 1_475, 1_500, 1_525, 1_550, 1_575, 1_600, 1_900], "a photo that is not on the list goes first");
}

/// **THE FAR-JOB RULE MEASURES ALONG THE LIST WHILE PINNED: IT KEEPS THE LIST'S NEXT PHOTO HOWEVER FAR
/// OFF IT IS IN THE FOLDER, AND DROPS A PHOTO THAT IS NOT ON THE LIST.** The pure rule, then the decode
/// pool's real job body (`run_fast_job`) on a real generated JPEG.
///
/// FALSIFIER, RUN: in `run_fast_job_with` (`main.rs`) drop the `review_pin::far_job` line after the
/// pre-decode `support::fast_job_stale`: the worker drops the list's next photo, 500 places away.
#[test]
fn the_far_job_rule_keeps_the_lists_next_photo() {
    let gen = 0xA5_0103u64;
    // "Another folder counter": one no test pins (`gen + 1` was `0xA5_0104`, the counter
    // `preparing_ahead_at_full_resolution_asks_for_the_lists_neighbours` pins, so this test read that
    // test's list whenever the two ran at once).
    let other = 0xA5_01F0u64;
    let list: Vec<usize> = (0..400).map(|i| i * 300).collect(); // 300 folder places apart
    let far = |idx: usize, cur: usize, hover: i64, g: u64| pin::far_job(support::fast_job_stale(idx, cur, hover), idx, cur, hover, g);
    assert!(far(3_300, 3_000, -1, gen), "nothing pinned: 300 places off is far, as before");
    assert!(!far(3_050, 3_000, -1, gen), "…and 50 is near");
    {
        let _pinned = pin::testing::pin(&list, gen);
        assert!(!far(3_300, 3_000, -1, gen), "pinned: the list's next photo is one step away");
        assert!(!far(3_000 + 110 * 300, 3_000, -1, gen), "110 list steps: the edge is near");
        assert!(far(3_000 + 111 * 300, 3_000, -1, gen), "111 list steps: far");
        assert!(!far(3_050, 3_000, -1, gen), "a photo that is not on the list keeps the folder's answer: near (a Compare half, a jump's target)");
        assert!(far(3_250, 3_000, -1, gen), "…and far");
        assert!(!far(3_250, 3_000, 3_250, gen) && !far(36_300, 3_000, 36_300, gen), "the hovered tile's one ask is never far, on the list or not");
        assert!(!far(3_010, 3_010, -1, gen), "the photo on screen is never far, in the list or not");
        assert!(far(3_300, 3_000, -1, other), "a job of another folder counter keeps the folder's answer");
        assert_eq!(pin::pinned_far(3_300, 3_000, 3, gen), Some(false), "the full-resolution worker: one step is within reach");
        assert_eq!(pin::pinned_far(4_200, 3_000, 3, gen), Some(true), "four list steps: out of a reach of three");
        assert_eq!(pin::pinned_far(3_001, 3_000, 3, gen), Some(true), "not on the list");
        assert_eq!(pin::pinned_far(3_300, 3_000, 3, other), None, "another folder counter: the worker's own test stands");
    }
    assert!(far(3_300, 3_000, -1, gen), "the pin gone: the folder's answer again");
    assert_eq!(pin::pinned_far(3_300, 3_000, 3, gen), None);

    // The real worker, on a real generated JPEG: photo 0 of the folder, with the photo on screen 500 places on.
    let dir = std::env::temp_dir().join(format!("falcon_pin_fastjob_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (w, h) = (64u32, 48u32);
    let rgb: Vec<u8> = (0..(w * h * 3) as usize).map(|i| ((i * 37) & 0xff) as u8).collect();
    std::fs::write(dir.join("generated.jpg"), falcon_decode::encode_jpeg_rgb(&rgb, w, h, 90).expect("encode")).expect("write");
    let shots = falcon_decode::scan_folder(&dir).expect("scan");
    assert_eq!(shots.len(), 1);
    let (tx, rx) = std::sync::mpsc::sync_channel::<crate::Decoded>(4);
    let (derive_tx, _derive_rx) = std::sync::mpsc::sync_channel::<support::DeriveJob>(1);
    let pump = Arc::new((
        Mutex::new(support::Pump {
            claims: Default::default(), list: Default::default(), retired: Vec::new(), times: None,
            queue: Default::default(),
            inflight: HashSet::new(),
            costly_q: HashSet::new(),
            costly_inflight: HashSet::new(),
            deferred: Default::default(), local_only_q: HashSet::new(),
        }),
        std::sync::Condvar::new(),
    ));
    let ctx = crate::FastWorkerCtx {
            camera: None,
        pump: pump.clone(),
        cur_atomic: Arc::new(AtomicUsize::new(500)),
        hover_ask: Arc::new(std::sync::atomic::AtomicI64::new(-1)),
        tx,
        shots: Arc::new(Mutex::new(crate::identity::LiveList::unlanded(Arc::new(shots)))),
        generation: Arc::new(AtomicU64::new(gen)),
        scrub_dim_atomic: Arc::new(std::sync::atomic::AtomicU32::new(2048)),
        fast_super: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        async_blur: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        frost_thumb: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        frost_map: Arc::new(Mutex::new(HashMap::new())),
        frost_misses: Arc::new(AtomicUsize::new(0)),
        fast_decodes: Arc::new(AtomicUsize::new(0)),
        fast_memory: Default::default(), fast_failed: Arc::new(Mutex::new(HashSet::new())),
        orient_cache: Arc::new(Mutex::new(crate::OrientCache::new())),
        detail_dim: Arc::new(std::sync::atomic::AtomicU32::new(2560)),
        adapt_max: 2880,
        raw_mode: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        det_epoch: Arc::new(AtomicU64::new(0)),
        derive_tx,
        cloud_skipped: Arc::new(Mutex::new(HashSet::new())),
    };
    let job = |cur: usize| {
        ctx.cur_atomic.store(cur, std::sync::atomic::Ordering::Relaxed);
        pump.0.lock().unwrap().inflight.insert(0);
        let sent = crate::run_fast_job(&ctx, 0, 1, false);
        (sent, rx.try_recv().ok().map(|d| d.id))
    };
    assert_eq!(job(500), (false, None), "nothing pinned: 500 places off, the worker drops the job, as before");
    assert_eq!(job(5), (true, Some(0)), "nothing pinned: 5 places off, decoded, as before");
    {
        let _pinned = pin::testing::pin(&[0, 500, 900], gen);
        assert_eq!(job(500), (true, Some(0)), "pinned: photo 0 is the list's photo before the one on screen, 500 places off: decoded");
    }
    {
        let _pinned = pin::testing::pin(&[5, 9, 500], gen);
        assert_eq!(job(5), (true, Some(0)), "pinned on a list photo 0 is not on: the folder's answer, near, decoded (a Compare half)");
        assert_eq!(job(500), (false, None), "…and far, dropped");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The full-resolution tier's two steps with their handles, on a settled stop (long past the settle,
/// no key held), as the tick hands them over.
struct Sharp {
    detail: crate::DetailTier,
    det_sent: RefCell<HashSet<usize>>,
    det_busy: std::sync::atomic::AtomicBool,
    scrubbing: RefCell<bool>,
    dragging: Cell<bool>,
    last_motion: RefCell<Instant>,
    nav_dir: Cell<i32>,
    compare: Cell<bool>,
    cmp_a: Cell<usize>,
    cmp_b: Cell<usize>,
    det_last_nav: Cell<(usize, Instant, bool)>,
    det_nav_rate: Cell<f32>,
    l2: RefCell<crate::L2Store>,
    hits: Cell<u32>,
    gamut: std::sync::atomic::AtomicU32,
    det_epoch: AtomicU64,
    last_publish: Cell<Option<Instant>>,
    det_awaited: std::sync::atomic::AtomicI64,
    rot: crate::RotState,
    req_tx: std::sync::mpsc::Sender<crate::photo_flight::SharpRequest>,
    req_rx: std::sync::mpsc::Receiver<crate::photo_flight::SharpRequest>,
    up_tx: std::sync::mpsc::SyncSender<crate::UploadJob>,
    up_rx: std::sync::mpsc::Receiver<crate::UploadJob>,
    shots: Vec<Shot>,
    cloud: support::CloudNotes,
}

impl Sharp {
    fn new(len: usize, c: usize) -> Sharp {
        let (req_tx, req_rx) = std::sync::mpsc::channel();
        let (up_tx, up_rx) = std::sync::mpsc::sync_channel::<crate::UploadJob>(8);
        let quiet = Instant::now() - Duration::from_millis(4 * crate::SETTLE_MS);
        Sharp {
            detail: crate::DetailTier::new(),
            det_sent: RefCell::new(HashSet::new()),
            det_busy: std::sync::atomic::AtomicBool::new(false),
            scrubbing: RefCell::new(false),
            dragging: Cell::new(false),
            last_motion: RefCell::new(quiet),
            nav_dir: Cell::new(1),
            compare: Cell::new(false),
            cmp_a: Cell::new(0),
            cmp_b: Cell::new(0),
            det_last_nav: Cell::new((c, quiet, false)),
            det_nav_rate: Cell::new(0.0),
            l2: RefCell::new(crate::L2Store::new(0, 32_000_000_000)),
            hits: Cell::new(0),
            gamut: std::sync::atomic::AtomicU32::new(crate::Gamut::Srgb.to_i32() as u32),
            det_epoch: AtomicU64::new(9),
            last_publish: Cell::new(None),
            det_awaited: std::sync::atomic::AtomicI64::new(-1),
            rot: crate::RotState::new(true),
            req_tx,
            req_rx,
            up_tx,
            up_rx,
            shots: photos(len),
            cloud: Mutex::new(HashSet::new()),
        }
    }

    /// Ticks of the real ask step on photo `c`, each ask fed straight back as a ready frame (the step
    /// asks for one photo a tick): the photos asked for, in order.
    fn asks(&self, c: usize, ahead: usize, behind: usize, ticks: usize) -> Vec<usize> {
        self.asks_capped(c, ahead, behind, usize::MAX, ticks)
    }

    fn asks_capped(&self, c: usize, ahead: usize, behind: usize, cap: usize, ticks: usize) -> Vec<usize> {
        let mut asked = Vec::new();
        for _ in 0..ticks {
            crate::render_prefetch::step_prefetch_detail(
                c, self.shots.len(), Instant::now(), ahead, behind, cap, false, false, &self.scrubbing, &self.dragging,
                &self.last_motion, &self.det_busy, &self.nav_dir, &self.detail, &self.compare, &self.cmp_a, &self.cmp_b,
                &self.det_sent, &self.req_tx, false, &self.det_last_nav, false, &self.det_nav_rate, 1, 2560, false, &self.l2,
                &self.hits, &self.gamut, &self.det_epoch, &self.up_tx, &self.rot, support::PublishGate::Full,
                &self.last_publish, &self.det_awaited, &self.shots, false, &self.cloud,
            );
            for request in self.req_rx.try_iter() {
                let id = request.place;
                asked.push(id);
                self.detail.cache.borrow_mut().insert(id, (slint::Image::default(), 1, 1));
            }
            self.det_sent.borrow_mut().clear();
            self.det_busy.store(false, std::sync::atomic::Ordering::Relaxed);
        }
        asked
    }

    /// One tick of the real upload step with a decoded frame of photo `id` waiting, the photo on screen
    /// `c`, a reach of 3: was the frame handed on to the upload thread?
    fn hands_on(&self, c: usize, id: usize) -> bool {
        let (det_tx, det_rx) = std::sync::mpsc::channel::<support::Detail>();
        det_tx
            .send(support::Detail {
                ticket: Default::default(),
                id, gen: 1, epoch: self.det_epoch.load(std::sync::atomic::Ordering::Relaxed), rgba: vec![0u8; 16], w: 2, h: 2,
                ms: 1, gpu: false, skipped: None, yuv: None, base: 0,
            })
            .unwrap();
        drop(det_tx);
        let parked: RefCell<Option<support::Detail>> = RefCell::new(None);
        self.detail.uploading.set(None);
        crate::render_upload::step_upload_detail(
            c, self.shots.len(), 1, 3, &det_rx, &self.det_epoch, true, &self.detail, &self.compare, &self.cmp_a, &self.cmp_b,
            &self.det_sent, &self.up_tx, &self.rot, support::PublishGate::Full, &self.last_publish, &parked, false,
            self.det_awaited.load(std::sync::atomic::Ordering::Relaxed), Instant::now(),
        );
        self.up_rx.try_iter().count() == 1
    }
}

/// **PREPARING AHEAD AT FULL RESOLUTION ASKS FOR THE LIST'S NEIGHBOURS IN THE DIRECTION OF TRAVEL WHILE
/// PINNED** (the photo on screen first, then the photos the next steps land on, then the ones behind),
/// **AND FOR THE FOLDER'S WITH NOTHING PINNED. A FRAME DECODED FOR A LIST NEIGHBOUR FAR OFF IN THE FOLDER
/// IS KEPT; ONE FOR A PHOTO THAT IS NOT ON THE LIST IS DROPPED.** The tick's two real steps.
///
/// Using the folder's order in `SharpWindow` would make the pinned rows ask for the folder's neighbours.
#[test]
fn preparing_ahead_at_full_resolution_asks_for_the_lists_neighbours() {
    let list: Vec<usize> = (0..40).map(|i| i * 50).collect(); // every 50th photo of 2,000
    // Nothing pinned: the photo on screen, three ahead (the way of travel: forward), one behind.
    assert_eq!(Sharp::new(2_000, 500).asks(500, 3, 1, 8), [500, 501, 502, 503, 499], "nothing pinned: the folder's neighbours");
    {
        let _pinned = pin::testing::pin(&list, 0xA5_0104);
        assert_eq!(Sharp::new(2_000, 500).asks(500, 3, 1, 8), [500, 550, 600, 650, 450], "pinned: the list's next three and its previous one");
        // Travelling backward: the three before it first.
        let back = Sharp::new(2_000, 500);
        back.nav_dir.set(-1);
        assert_eq!(back.asks(500, 3, 1, 8), [500, 450, 400, 350, 550], "the way of travel decides which side leads");
        // A photo on screen that is not in the list: the nearest list photos.
        assert_eq!(Sharp::new(2_000, 510).asks(510, 2, 1, 8), [510, 550, 600, 500]);
        // The list's end: nothing further to ask for.
        assert_eq!(Sharp::new(2_000, 1_950).asks(1_950, 3, 1, 8), [1_950, 1_900]);
        // The upload step keeps a list neighbour's frame and drops one for a photo that is not on the list.
        let rig = Sharp::new(2_000, 500);
        assert!(rig.hands_on(500, 550), "the list's next photo, 50 places off: handed on");
        assert!(rig.hands_on(500, 650), "three list steps: within the reach of 3");
        assert!(!rig.hands_on(500, 700), "four list steps: out of reach, dropped");
        assert!(!rig.hands_on(500, 501), "a photo that is not on the list: dropped, however near in the folder");
    }
    let rig = Sharp::new(2_000, 500);
    assert!(rig.hands_on(500, 503) && !rig.hands_on(500, 550), "nothing pinned: the folder's reach of 3, as before");
}

/// After a step back the long sharp window lies before the photo. Drive the
/// request, arrival-order eviction and meter at one slot until no work remains.
#[test]
fn the_sharp_bar_fills_at_rest_after_a_backward_step() {
    let app = boot(1400.0, 900.0);
    let c = 327;
    let rig = Sharp::new(3_339, c);
    rig.nav_dir.set(-1);
    let last = crate::browse_limits::MeterLast::default();
    let fast = crate::FastTier::new();
    let win = Cell::new((95, 47));
    let window = crate::render_prefetch::SharpWindow::new(c, rig.shots.len(), rig.nav_dir.get(), 16, 2, 18);
    let read = |window: &crate::render_prefetch::SharpWindow| {
        let m = crate::browse_limits::step_cache_meter(
            &app, c, rig.shots.len(), Some(window), &fast, &rig.detail.cache, &win, &win,
            "", &last, &rig.shots, &rig.cloud, 1, false, &crate::RotState::new(true),
        ).unwrap();
        (m.before, m.after)
    };
    let land = |i| {
        rig.detail.cache.borrow_mut().insert(i, (slint::Image::default(), 8192, 5464));
        let mut order = rig.detail.order.borrow_mut();
        order.push_back(i);
        crate::render_upload::evict_detail_lru(
            &rig.detail.cache, &mut order, 19, 19 * 8192 * 5464 * 4, &|id| id == c, Some(&window),
        );
    };
    for i in [328, 330, 331, 329, c, 326, 325] {
        land(i);
    }
    let mut readings = vec![read(&window)];
    let mut requests = Vec::new();
    for _ in 0..32 {
        for i in rig.asks_capped(c, 16, 2, 18, 1) {
            requests.push(i);
            land(i);
        }
        let reading = read(&window);
        if readings.last() != Some(&reading) {
            readings.push(reading);
        }
    }
    assert_eq!(readings.last(), Some(&((16, 16), (2, 2))), "at the same slot: {readings:?}");
    assert_eq!(requests, (311..=324).rev().collect::<Vec<_>>(), "each missing neighbour once");
    let expected: Vec<_> = (2..=16).map(|ready| ((ready, 16), (2, 2))).collect();
    assert_eq!(readings, expected, "each arrival fills one place and keeps the other side ready");
    assert_eq!(app.get_cache_meter_tip(), "Sharp: behind 16/16, ahead 2/2");
    // Same proportions, new exact counts. The tooltip must follow even though the bar looks identical.
    let smaller = crate::render_prefetch::SharpWindow::new(c, rig.shots.len(), -1, 8, 1, 9);
    assert_eq!(read(&smaller), ((8, 8), (1, 1)));
    assert_eq!(app.get_cache_meter_tip(), "Sharp: behind 8/8, ahead 1/1");
}

/// **THE CACHE METER COUNTS ALONG THE LANE**: pinned, with the list's neighbours ready, it reads full,
/// where counting the folder's neighbours would read empty.
///
/// FALSIFIER, RUN: in `step_cache_meter` (`browse_limits.rs`) take the lane from
/// `crate::review_pin::Order::default()`: pinned, the meter counts the folder's neighbours and reads 0.
#[test]
fn the_cache_meter_counts_the_lists_neighbours_while_pinned() {
    let app = boot(1400.0, 900.0);
    let shots = photos(2_000);
    let list: Vec<usize> = (0..40).map(|i| i * 50).collect();
    let fast = crate::FastTier::new();
    for i in [350, 400, 450, 500, 550, 600, 650, 700] {
        fast.cache.borrow_mut().insert(i, ready_frame());
    }
    let detail: RefCell<crate::tick::DetailCache> = RefCell::new(Default::default());
    let (eff_win, meter_win) = (Cell::new((4usize, 3usize)), Cell::new((4usize, 3usize)));
    let notes: support::CloudNotes = Mutex::new(HashSet::new());
    let read = |app: &ui::MainWindow| {
        let last = crate::browse_limits::MeterLast::default();
        crate::browse_limits::step_cache_meter(app, 500, 2_000, None, &fast, &detail, &eff_win, &meter_win, "", &last, &shots, &notes, 1, false, &crate::RotState::new(true));
        app.get_cache_meter_tip().to_string()
    };
    assert_eq!(read(&app), "Cache: behind 0/3, ahead 0/4", "nothing pinned: the folder's neighbours are not ready");
    let _pinned = pin::testing::pin(&list, 0xA5_0105);
    assert_eq!(read(&app), "Cache: behind 3/3, ahead 4/4", "pinned: the list's neighbours are");
}

/// **AN A/B COMPARE HALF ON SCREEN THAT IS NOT IN THE PINNED LIST IS STILL PREPARED AT BROWSING SIZE.**
/// Compare opens on the photo on screen and the folder's next photo, which is often not in the list;
/// with nothing pinned that half lies inside the window, so pinned it is asked for too, right behind the
/// photo itself. A half far off in the folder is not (the full-resolution tier's, as with nothing
/// pinned).
///
/// FALSIFIER, RUN: drop `.chain(off_lane)` from `step_prefetch_fast` (`render_prefetch.rs`): the half is not asked
/// for.
#[test]
fn a_compare_half_that_is_not_in_the_list_is_still_prepared() {
    let shots = photos(6_000);
    let list: Vec<usize> = (0..240).map(|i| i * 25).collect();
    let rig = Ahead::new();
    let _pinned = pin::testing::pin(&list, 0xA5_0107);
    let pinned = rig.asks(3_000, &shots);
    rig.compare.set(true);
    rig.cmp_a.set(3_000);
    rig.cmp_b.set(3_001);
    let compare = rig.asks(3_000, &shots);
    assert_eq!(&compare[..2], [3_000, 3_001], "both displayed halves come first");
    assert_eq!(&compare[2..], &pinned[1..], "the list photos follow at the cache bar's pace");
    rig.cmp_b.set(5_990);
    assert_eq!(rig.asks(3_000, &shots), pinned, "a half far off in the folder is not");
    rig.cmp_b.set(3_025);
    assert_eq!(rig.asks(3_000, &shots), pinned, "a half that is in the list is in the window already");
}
