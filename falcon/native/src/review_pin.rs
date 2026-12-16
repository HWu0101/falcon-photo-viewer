//! The Review panel's pin (step A5 of the new look, 16 November 2026).
//!
//! The owner's idea (11 November): "I wonder if there can be like a button to pin the panel so if it
//! is pinned or focused the arrow keys (maybe the wheel too?) goes through photos in that list not the
//! full folder, and if unpinned/unlocked it behaves like today". What it means, in their words
//! (14 November): "the pin is to make the mouse wheel and arrow keys browse photos in the panel only".
//! And when the panel opens (11 November): "an overlay naturally have this metaphor of it is on the
//! top layer, and the thing on the top is what gets controlled, thus pinned by default when opening
//! the panel". This pin's meaning comes from those words only, never from another pin in the app.
//!
//! THE RULE. While the Review panel is open, its pin is on and its open list is not empty, "next"
//! and "previous" mean that list, wherever a person steps: the arrows (tapped and held), the wheel
//! over the photo, Home and End, A/B Compare's stepping, where a delete or Move rejected lands, and
//! what is prepared ahead. Otherwise everything is the folder's, as before this step.
//!
//! WHERE THINGS LIVE.
//! - [`next_photo`] is the ONE answer to "what is next". Every mover of the rule reads it, and so do
//!   the folder's own steps: with no pinned list it is "one place on, kept inside the folder", the
//!   arithmetic each mover used to spell out by itself.
//! - The pinned list is the Review panel's own order (`support::displayed_order`, the function the
//!   tiles are built from), kept here for the interface thread and worked out again only when one of
//!   the counters that can change it has moved (a mark, a star or a turn; the selection; the tab or
//!   the star number; the folder's list). A step costs a few number compares and a binary search,
//!   whatever the folder's size.
//! - [`order`] is how a reader with the window in hand gets it; [`current`] gives the last answer to
//!   a reader without the window (preparing ahead, a landing). The steps in `render_prefetch.rs` and
//!   `render_upload.rs` and the pure landing in `photo_open.rs` read it here and pass it to the
//!   verdict-taking helpers in `landing_navigation.rs` (`land_by_photo_by`, `halves_after_by`);
//!   preparing ahead reads it here too.
//! - PREPARING AHEAD follows the same list through [`Lane`]: the photos in the order a person steps
//!   through them. With nothing pinned a place on the lane IS the photo's place in the folder, so
//!   every window, distance and eviction is what it was; pinned, they are counted along the list.
//!   The decode workers, on their own threads, get the list through [`far_job`] and [`pinned_far`],
//!   under the folder counter it was built for.

use crate::*;
use std::sync::Arc;

/// Where a step goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Next {
    /// The place asked for, as `photo_open::hold_boundary` reads it. Browsing the folder it may be one
    /// past either end, so a folder that is still being listed can hold the step at its edge; in a
    /// pinned list it is always `to`.
    pub(crate) requested: i64,
    /// The photo the step lands on.
    pub(crate) to: usize,
    /// Pinned, and the list has no photo that way: the step does nothing, as at the folder's ends.
    pub(crate) refused: bool,
    /// A forward step started on the last real photo in the installed, unpinned list.
    /// The mover checks whether more photos are coming before reporting its end.
    pub(crate) past_last: bool,
}

/// **THE ONE ANSWER TO "WHAT IS NEXT".** `steps` places on from the photo on screen (negative: back),
/// in a folder of `len` photos. `pinned` is the Review panel's open list in the folder's order while
/// the pin is in effect, `None` otherwise.
///
/// - Browsing the folder: `on_screen + steps`, kept inside the folder. No wrap.
/// - In a pinned list: the list's photo that many places on. A photo on screen that is not in the
///   list (the panel opened on an unmarked photo; a mark took it out of the list) counts from where
///   it sits in the folder's order: one step on is the nearest list photo after it, one step back the
///   nearest before it. At the list's end the step does nothing. An empty list is the folder.
///
/// A Compare of two chosen photos further apart than one stretch holds each half's own stretch, one after the other
/// (`library_open::seam`: the first place of the second). A step never crosses from one to the other: it stops at its
/// stretch's end, as at the end of a list whose next stretch is still loading, until that half's stretch has moved.
///
/// Every mover calls this; none adds or subtracts one by itself
/// (`no_mover_steps_by_itself` reads the source).
pub(crate) fn next_photo(len: usize, on_screen: usize, steps: i64, pinned: Option<&[usize]>) -> Next {
    let next = next_in(len, on_screen, steps, pinned);
    match crate::library_open::seam() {
        Some(seam) if (on_screen < seam) != (next.to < seam) => {
            let to = if pinned.is_some_and(|l| !l.is_empty()) { on_screen } else if on_screen < seam { seam - 1 } else { seam };
            Next { requested: to as i64, to, refused: to == on_screen, past_last: false }
        }
        _ => next,
    }
}

fn next_in(len: usize, on_screen: usize, steps: i64, pinned: Option<&[usize]>) -> Next {
    let last = len.saturating_sub(1);
    let Some(list) = pinned.filter(|l| !l.is_empty()) else {
        let requested = on_screen as i64 + steps;
        return Next {
            requested, to: requested.clamp(0, last as i64) as usize, refused: false,
            past_last: len != 0 && on_screen == last && steps > 0,
        };
    };
    let to = if steps > 0 {
        // The list's photos after the one on screen start here.
        let after = list.partition_point(|&i| i <= on_screen);
        if after == list.len() { on_screen } else { list[(after + steps as usize - 1).min(list.len() - 1)] }
    } else if steps < 0 {
        // The list's photos before the one on screen end here.
        let before = list.partition_point(|&i| i < on_screen);
        if before == 0 { on_screen } else { list[before.saturating_sub(steps.unsigned_abs() as usize)] }
    } else {
        on_screen
    }
    .min(last);
    Next { requested: to as i64, to, refused: steps != 0 && to == on_screen, past_last: false }
}

/// Home and End while pinned: the list's first photo (`dir < 0`) or its last. With no pinned list,
/// `folder` (the folder's own first or last, as the key worked it out).
pub(crate) fn end_photo(dir: i32, folder: usize, pinned: Option<&[usize]>) -> usize {
    match pinned.filter(|l| !l.is_empty()) {
        Some(list) if dir < 0 => list[0],
        Some(list) => list[list.len() - 1],
        None => folder,
    }
}

/// **WHERE A KEY THAT NAMES A PLACE PUTS A COMPARE HALF**: Home, End (with the pin or without) and the grid's Up and
/// Down, for the half that moves from `from` to `to`. When the list holds the two halves' own stretches
/// (`library_open::seam`), it stays inside its own (`library_open::shown_span`, what the filmstrip and the grid show of
/// it): past its end it stops on its last photo, before its start on its first, as a step does (`next_photo`), and the
/// stretch moves on around it from there. Along the pinned list (Home and End while pinned) it stops on the list's last
/// (first) photo in its stretch, or stays where it is when its stretch has none. Inside its stretch, in a list of one
/// stretch, and for a place outside the list (a folder still listing holds those at its edge): `to`, as before.
pub(crate) fn key_place(len: usize, from: usize, to: usize, pinned: Option<&[usize]>) -> usize {
    let own = crate::library_open::shown_span(from, len);
    if to >= len || own.contains(&to) || own.is_empty() {
        return to;
    }
    match pinned.filter(|l| !l.is_empty()) {
        Some(list) => {
            let inside = &list[list.partition_point(|&i| i < own.start)..list.partition_point(|&i| i < own.end)];
            if to < own.start { inside.first() } else { inside.last() }.copied().unwrap_or(from)
        }
        None => to.clamp(own.start, own.end - 1),
    }
}

/// The two keys that name a place in the photo view answer from Rust: `pin-end` (Home and End while the Review panel
/// is pinned: the list's first or last photo, or the folder's own, the second argument, when the list is empty) and
/// `key-place` (Home and End unpinned, with the place the key worked out, and the grid's Up and Down, with the rows
/// they step). In a far Compare the half that moves is decided first (`comparison::key_half`): a grid row steps from
/// THAT half's place, and every place is kept in its stretch ([`key_place`]). When that half does not move and is not
/// the focused one, the answer is the focused half's place, so the jump moves nothing (the focus stays). With one
/// stretch, or outside Compare, the place the key worked out from `current`, as before. The jump is `sel-jump`'s.
pub(crate) fn wire_key_places(app: &MainWindow, comparison: &crate::comparison::State, len: Arc<AtomicUsize>) {
    let (compare, a, b) = (comparison.compare.clone(), comparison.cmp_a_idx.clone(), comparison.cmp_b_idx.clone());
    let place = Rc::new(move |app: &MainWindow, to: usize, rows: i64, pinned: Option<&[usize]>| {
        let len = len.load(Ordering::Relaxed);
        let Some((half, from)) = crate::comparison::key_half(app, compare.get(), a.get(), b.get()).filter(|_| len > 0)
        else {
            return to;
        };
        let to = if rows == 0 { to } else { (from as i64 + rows).clamp(0, len as i64 - 1) as usize };
        let to = key_place(len, from, to, pinned);
        let focus = app.get_cmp_focus();
        if to == from && half != focus { if focus == 1 { b.get() } else { a.get() } } else { to }
    });
    let (weak, end_place) = (app.as_weak(), place.clone());
    app.on_pin_end(move |dir, folder| {
        let Some(app) = weak.upgrade() else { return folder };
        let order = order(&app);
        let to = end_place(&app, end_photo(dir, folder.max(0) as usize, order.list()), 0, order.list());
        if order.list().is_some() {
            note_jump(to); // the panel brings its tile into view once the jump has landed
        }
        to as i32
    });
    let weak = app.as_weak();
    app.on_key_place(move |to, rows| match weak.upgrade() {
        Some(app) if to >= 0 => place(&app, to as usize, rows as i64, None) as i32,
        _ => to,
    });
}

/// How many steps of [`next_photo`] lead from `from` to `to`: the folder's places between them, or
/// in a pinned list its photos passed on the way. A/B Compare uses it to move the half that is free
/// by as many steps as the arrows moved `current`.
pub(crate) fn steps_between(from: usize, to: usize, pinned: Option<&[usize]>) -> i64 {
    let Some(list) = pinned.filter(|l| !l.is_empty()) else { return to as i64 - from as i64 };
    if to >= from {
        (list.partition_point(|&i| i <= to) - list.partition_point(|&i| i <= from)) as i64
    } else {
        -((list.partition_point(|&i| i < from) - list.partition_point(|&i| i < to)) as i64)
    }
}

/// The place of the photo on screen in the list, counted from 1, and the list's size. `None` for
/// the place when the photo is not in the list.
pub(crate) fn place(on_screen: usize, list: &[usize]) -> (Option<usize>, usize) {
    (list.binary_search(&on_screen).ok().map(|at| at + 1), list.len())
}

/// How far `i` is from the photo on screen `c`, in steps of [`next_photo`], signed (after: positive).
/// `None`: a pinned list is in effect and `i` is not on it, so no number of steps reaches it.
pub(crate) fn places(c: usize, i: usize, pinned: Option<&[usize]>) -> Option<i64> {
    let Some(list) = pinned.filter(|l| !l.is_empty()) else { return Some(i as i64 - c as i64) };
    if i == c {
        return Some(0);
    }
    list.binary_search(&i).ok()?;
    Some(steps_between(c, i, pinned))
}

/// Further than any photo a step can reach: a photo that is not on the pinned list.
pub(crate) const FAR: usize = usize::MAX / 4;

/// The pinned list as one reader took it: `None` while nothing is pinned (the panel closed, the pin
/// off, or the open list empty).
#[derive(Clone, Default)]
pub(crate) struct Order(Option<Arc<[usize]>>);

impl Order {
    pub(crate) fn list(&self) -> Option<&[usize]> {
        self.0.as_deref()
    }
    #[cfg(test)]
    pub(crate) fn of(list: &[usize]) -> Order {
        Order((!list.is_empty()).then(|| Arc::from(list)))
    }
    /// How many steps photo `i` is from the photo on screen `c` (after it: positive), or `None` when
    /// no step reaches it. With nothing pinned: its places from `c` in the folder.
    pub(crate) fn steps(&self, c: usize, i: usize) -> Option<i64> {
        places(c, i, self.list())
    }
    /// [`Order::steps`] without its direction. A photo no step reaches is further than any that one
    /// does ([`FAR`]), and among such photos the one further off in the folder is the further.
    pub(crate) fn distance(&self, c: usize, i: usize) -> usize {
        self.steps(c, i).map_or(FAR.saturating_add(i.abs_diff(c)), |d| d.unsigned_abs() as usize)
    }
    /// The lane through the photo on screen `c`, in a folder of `len` photos.
    pub(crate) fn lane(&self, c: usize, len: usize) -> Lane<'_> {
        match self.list() {
            None => Lane { list: None, c, here: c, len, member: true },
            Some(list) => {
                let here = list.partition_point(|&i| i < c);
                let member = list.get(here) == Some(&c);
                Lane { list: Some(list), c, here, len: list.len() + usize::from(!member), member }
            }
        }
    }
}

/// **THE LANE: the photos in the order a person steps through them**, which is what preparing ahead
/// keeps ready on both sides of the photo on screen. With nothing pinned the lane is the folder: a
/// place on it is a photo's index, and code written against it does exactly what it did with the index.
/// With the Review panel's pin on, the lane is the pinned list with the photo on screen standing where
/// it falls in the folder's order (in the list or between two of its photos), so "40 ahead, 10 behind"
/// is forty list photos on and ten back, however far apart they are in the folder.
pub(crate) struct Lane<'a> {
    list: Option<&'a [usize]>,
    c: usize,
    here: usize,
    len: usize,
    member: bool,
}

impl Lane<'_> {
    /// The place of the photo on screen.
    pub(crate) fn here(&self) -> usize {
        self.here
    }
    /// How many places the lane has.
    pub(crate) fn len(&self) -> usize {
        self.len
    }
    /// The photo at a place (`place < len`).
    pub(crate) fn photo(&self, place: usize) -> usize {
        match self.list {
            None => place,
            Some(_) if place == self.here => self.c,
            Some(list) if place < self.here || self.member => list[place.min(list.len() - 1)],
            Some(list) => list[(place - 1).min(list.len() - 1)],
        }
    }
    /// The place of a photo, or `None` when it is not on the lane.
    pub(crate) fn place(&self, photo: usize) -> Option<usize> {
        let Some(list) = self.list else { return Some(photo) };
        if photo == self.c {
            return Some(self.here);
        }
        let at = list.binary_search(&photo).ok()?;
        Some(if self.member || at < self.here { at } else { at + 1 })
    }
}

/// What the open list is built from: the same handles the tick gives `review_selection::step_selection` for the
/// tiles, so the two cannot be about different states.
pub(crate) struct Sources {
    pub(crate) len: Arc<AtomicUsize>,
    pub(crate) generation: Arc<AtomicU64>,
    pub(crate) ratings: Rc<dyn crate::review_store::Values<i32>>,
    pub(crate) marks: Rc<dyn crate::review_store::Values<u8>>,
    pub(crate) rot: Rc<RotState>,
    pub(crate) select: Rc<RefCell<support::SelectSet>>,
    pub(crate) filter_mode: Rc<Cell<i32>>,
    pub(crate) sel_gen: Rc<Cell<u64>>,
    pub(crate) select_gen: Rc<Cell<u64>>,
}

/// Everything that can change the open list, as counters: marks, stars and turns (`sel_gen`), the tab
/// and the star number, the folder's list (`generation` and its length), the selection. The tiles'
/// own rebuild compares the same ones (`review_selection::step_selection`, `content`).
type Key = (u64, i32, u64, u64, usize);

#[derive(Default)]
struct State {
    sources: RefCell<Option<Sources>>,
    key: Cell<Option<Key>>,
    /// The open list for `key`, in the folder's order.
    list: RefCell<Arc<[usize]>>,
    /// The last answer of [`order`].
    live: RefCell<Option<Arc<[usize]>>>,
    /// The folder counter the workers' copy stands under, while there is one.
    shared_gen: Cell<Option<u64>>,
    /// How many times the list was worked out (the cost rows read it).
    builds: Cell<u64>,
    /// A pinned step was refused at the list's end since the tick last asked.
    refused: Cell<bool>,
    /// A pinned step or landing moved the photo since the tick last asked.
    moved: Cell<bool>,
    /// Home or End asked for this photo of the pinned list since the tick last asked. The jump itself
    /// is `sel-jump`'s, which may still refuse it, so it counts as moved only once that photo is on screen.
    jumped: Cell<Option<usize>>,
}

thread_local! {
    static STATE: State = State::default();
}

/// The list the decode workers measure distances along, under the folder counter it was built for. A
/// worker uses it only for a job of that same folder counter. One entry while the app runs (there is
/// one window); tests on several threads each keep their own, under counters of their own.
static SHARED: std::sync::Mutex<Vec<(u64, Arc<[usize]>)>> = std::sync::Mutex::new(Vec::new());

fn share(was: Option<u64>, now: Option<(u64, Arc<[usize]>)>) {
    let mut slots = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    slots.retain(|(g, _)| Some(*g) != was && now.as_ref().is_none_or(|(n, _)| g != n));
    slots.extend(now);
}

/// Called once at start-up (and by tests): where the open list comes from.
pub(crate) fn install(sources: Sources) {
    STATE.with(|s| {
        *s.sources.borrow_mut() = Some(sources);
        s.key.set(None);
    });
}

/// The pinned list, for a reader with the window in hand: `None` unless the panel is open with its
/// pin on (`sel-open`, `sel-pin`) and its list is not empty. In full screen the panel is hidden and
/// still open, so the pin carries in. Works the list out again only when a counter moved.
pub(crate) fn order(app: &MainWindow) -> Order {
    STATE.with(|s| {
        let live = if app.get_sel_open() && app.get_sel_pin() { s.fresh(app) } else { None };
        s.answer(live.clone());
        Order(live)
    })
}

/// The last answer of [`order`], for a reader without the window. The tick asks [`order`] at its
/// start, and so does every key and wheel handler before it steps.
pub(crate) fn current() -> Order {
    STATE.with(|s| Order(s.live.borrow().clone()))
}

impl State {
    fn fresh(&self, app: &MainWindow) -> Option<Arc<[usize]>> {
        let sources = self.sources.borrow();
        let src = sources.as_ref()?;
        let len = src.len.load(Ordering::Relaxed);
        let filt = src.filter_mode.get();
        let ratingf = app.get_sel_rating_filter().clamp(-1, 5);
        let key: Key = (
            src.sel_gen.get(),
            filt + (ratingf + 2) * 16,
            src.generation.load(Ordering::Relaxed),
            src.select_gen.get(),
            len,
        );
        if self.key.get() != Some(key) {
            // A handler that still holds one of these for writing keeps the list it had: the counter it
            // bumps afterwards brings the next reader here again.
            let (Ok(rv), Ok(mv), Ok(sel)) = (src.ratings.try_read(), src.marks.try_read(), src.select.try_borrow()) else {
                return self.nonempty();
            };
            let list = support::displayed_order(len, filt, ratingf, &rv, &mv, &|i| src.rot.delta_of(i) != 0, &|i| sel.contains(i));
            *self.list.borrow_mut() = Arc::from(list);
            self.key.set(Some(key));
            self.builds.set(self.builds.get() + 1);
        }
        self.nonempty()
    }

    fn nonempty(&self) -> Option<Arc<[usize]>> {
        let list = self.list.borrow();
        (!list.is_empty()).then(|| list.clone())
    }

    /// Keeps the answer for [`current`], and hands the workers the list when it is another one.
    fn answer(&self, live: Option<Arc<[usize]>>) {
        let mut was = self.live.borrow_mut();
        let same = match (was.as_ref(), live.as_ref()) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        };
        if !same {
            let gen = self.sources.borrow().as_ref().map_or(0, |src| src.generation.load(Ordering::Relaxed));
            share(self.shared_gen.replace(live.as_ref().map(|_| gen)), live.clone().map(|l| (gen, l)));
            *was = live;
        }
    }
}

/// Only the mover reports a step. Preparing photos ahead also calls `next_photo`. An unpinned step past the last photo
/// asks for the end-of-folder notice, in a Library list and in a folder opened outside the Library alike (the owner,
/// 30 November 2026, pick "3b": the same notice at its last photo; the arrows stay inside that folder).
pub(crate) fn note_step(app: &MainWindow, next: Next, from: usize, pinned: bool) {
    if !pinned {
        library_open::note_list_step(app, next);
        return;
    }
    STATE.with(|s| {
        if next.refused {
            s.refused.set(true);
        } else if next.to != from {
            s.moved.set(true);
        }
    });
}

/// A pinned landing put another list photo on screen (`apply_scan`).
pub(crate) fn note_landed() {
    STATE.with(|s| s.moved.set(true));
}

/// Home or End, pinned, asked for list photo `to` (`pin-end`).
pub(crate) fn note_jump(to: usize) {
    STATE.with(|s| s.jumped.set(Some(to)));
}

/// Is the photo a landing put on screen another one than the photo that was there?
pub(crate) fn another_photo(was: Option<&Shot>, now: Option<&Shot>) -> bool {
    match (was, now) {
        (Some(a), Some(b)) => a.jpg != b.jpg || a.raw != b.raw,
        _ => false,
    }
}

/// Asked once a tick: was a pinned step refused at the list's end since the last tick?
pub(crate) fn take_refused() -> bool {
    STATE.with(|s| s.refused.replace(false))
}

/// Asked once a tick, with the photo on screen `c`: did a pinned step, landing or Home/End put it there
/// since the last tick?
pub(crate) fn take_moved(c: usize) -> bool {
    STATE.with(|s| {
        let jumped = s.jumped.take() == Some(c);
        s.moved.replace(false) || jumped
    })
}

/// The open list's own name, as its tab says it: the full-screen line's text starts with it.
fn list_name(filter_mode: i32) -> &'static str {
    match filter_mode {
        1 => i18n::tr("Picks"),
        2 => i18n::tr("Rejects"),
        3 => i18n::tr("Rated"),
        4 => i18n::tr("Rotated"),
        5 => i18n::tr("Selected"),
        _ => i18n::tr("Reviewed"),
    }
}

/// The full-screen line's text for a pinned list: the list's name, the place of the photo on screen in
/// it and the list's size ("Picks 2 / 28"), or an en dash for the place when the photo is not in the
/// list ("Picks – / 28").
pub(crate) fn line_text(filter_mode: i32, on_screen: usize, list: &[usize]) -> String {
    let (at, count) = place(on_screen, list);
    let place = at.map_or_else(|| "\u{2013}".to_string(), |p| p.to_string());
    tr_format!("{list} {place} / {count}", list = list_name(filter_mode), place = place, count = count)
}

/// Fix 2 of the new look's review (RULINGS-NEWLOOK): **the widest text the open tab can show for a list of
/// `count`**, as the line's room for it (`fs-list-wide`): the count written in both places with each digit in turn
/// (one of them is the font's widest), and the dash form, one a line. The line measures the widest line, so the
/// marks keep one place while the tab and the list's size stay what they are, whatever the place.
pub(crate) fn line_wide(filter_mode: i32, count: usize) -> String {
    let n = count.to_string().len();
    let mut lines: Vec<String> = ('0'..='9')
        .map(|d| {
            let digits = d.to_string().repeat(n);
            tr_format!("{list} {place} / {count}", list = list_name(filter_mode), place = digits.clone(), count = digits)
        })
        .collect();
    lines.push(tr_format!("{list} {place} / {count}", list = list_name(filter_mode), place = "\u{2013}", count = count));
    lines.join("\n")
}

/// What the tick remembers of the pin between ticks.
#[derive(Default)]
pub(crate) struct Shown {
    /// Was the window in full screen at the last tick?
    immersive: Cell<bool>,
    /// What the line's text was last made from: the tab, the place, the size.
    text: Cell<Option<(i32, Option<usize>, usize)>>,
}

/// Once a tick, after the browsing steps: **what the full-screen line says about the pin**.
/// - Its text (`fs-list-text`), only while a pinned list carries into full screen; empty otherwise.
///   Made again only when the tab, the place or the size changes.
/// - The line shows itself for its usual linger (`chip_left`, the line's own countdown) on entering
///   full screen with a pinned list, and when a step was refused at the list's end, so a person can
///   see why the arrow did nothing. Only where the line exists (`fs-line-on`); a look of the app
///   without the line shows nothing for it.
pub(crate) fn step_line_with_reveal(app: &MainWindow, c: usize, filter_mode: i32, arm_cull_reveal: impl FnOnce(), shown: &Shown) {
    let order = order(app);
    let immersive = app.get_immersive();
    let was_immersive = shown.immersive.replace(immersive);
    let entered = immersive && !was_immersive;
    let refused = take_refused();
    let key = order.list().filter(|_| immersive).map(|list| {
        let (at, count) = place(c, list);
        (filter_mode, at, count)
    });
    if shown.text.replace(key) != key {
        let (text, wide) = match (key, order.list()) {
            (Some((_, _, count)), Some(list)) => (line_text(filter_mode, c, list), line_wide(filter_mode, count)),
            _ => (String::new(), String::new()),
        };
        app.set_fs_list_text(text.into());
        // Fix 2: the room's forms change only with the tab and the size; an unchanged value marks nothing dirty.
        if app.get_fs_list_wide() != wide.as_str() {
            app.set_fs_list_wide(wide.into());
        }
    }
    if key.is_some() && app.get_fs_line_on() && (entered || refused) {
        arm_cull_reveal();
    }
}

// SHIM until the standalone pin rigs supply their reveal callback.
#[cfg(test)]
pub(crate) fn step_line(app: &MainWindow, c: usize, filter_mode: i32, chip_left: &Cell<i32>, shown: &Shown) {
    step_line_with_reveal(app, c, filter_mode, || chip_left.set(crate::operation_notices::reveal_arm(app)), shown);
}

/// Just before `review_selection::step_selection`: a pinned landing put another list photo on screen, and the
/// panel is to bring its tile into view by the smallest scroll ([`step_follow`]), so the landing's
/// recentre on that photo (`review_selection::step_selection`, a new folder counter with the panel open) stands down
/// for this folder counter, the way a held landing's does (`review_selection::sel_hold_start`).
pub(crate) fn before_tiles(app: &MainWindow, moved: bool, gen_now: u64, last_sel_view: &Cell<(bool, u64)>) {
    let (was_open, was_gen) = last_sel_view.get();
    if moved && was_open && was_gen != gen_now && app.get_sel_open() && !app.get_immersive() && order(app).list().is_some() {
        last_sel_view.set((true, gen_now));
    }
}

/// Just after `review_selection::step_selection` has made the panel's list again: **the panel keeps the stepped-to
/// tile in view**. When a pinned step, landing or Home/End moved the photo (`moved`, [`take_moved`]), the
/// panel scrolls just enough to show its tile, and not at all when the tile is in view. It never
/// scrolls otherwise: the earlier ruling stands (a panel that scrolled itself while being read was the
/// complaint). `lay`: where the list's rows stand (`review_rows::Lay`, from the frame's memory). Written the way the
/// panel's recentre writes a scroll: the value, the nonce and the memo that tells the tick the scroll is its own.
pub(crate) fn step_follow(app: &MainWindow, c: usize, moved: bool, lay: &crate::review_rows::Lay, sel_vp_prog: &Cell<Option<support::PanelMemo>>) {
    if !moved || !app.get_sel_open() || app.get_immersive() {
        return;
    }
    let order = order(app);
    let Some((Some(at), _)) = order.list().map(|list| place(c, list)) else { return };
    // The tiles are the list in order, two a row.
    if at > lay.len() {
        return;
    }
    let row = lay.row_of(at - 1).0;
    if let Some(vp_y) = lay.reveal(row, app.get_sel_vp_y(), app.get_sel_vp_h()) {
        crate::review_rows::Source::Folder.scroll_to(app, vp_y);
        sel_vp_prog.set(Some(support::PanelMemo::new(vp_y)));
    }
}

/// **`FALCON_DEBUG_REVIEW=<ms>:<tab>[:unpinned][:fs=<ms>]`**: the no-click switch for the pin's window
/// check, in the family of the other `FALCON_DEBUG_*` switches (`docs/testing/README.md`, "Running the
/// app without clicking"). `<ms>` after start the Review panel opens through the Review button's own
/// path and goes to `<tab>` through the tab's own callback: `reviewed`, `picks`, `rejects`, `rated`,
/// `rotated` or `selected`. The pin is on, as on every open; `:unpinned` then turns it off, as a click
/// on it does. `:fs=<ms>` enters full screen that long after start through the real toggle (give a time
/// after the panel's), so the full-screen line's list text can be captured. Stepping comes from the
/// existing `FALCON_DEBUG_STEP`, whose steps start 6 s after start and ask the same "what is next".
/// Unset or malformed: inert.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DebugReview {
    pub(crate) at_ms: u64,
    pub(crate) tab: i32,
    pub(crate) unpinned: bool,
    pub(crate) fullscreen_ms: Option<u64>,
}

pub(crate) fn parse_debug_review(v: &str) -> Option<DebugReview> {
    let ms = |t: &str| t.trim().parse::<u64>().ok().filter(|ms| *ms <= 600_000);
    let mut parts = v.split(':');
    let at_ms = ms(parts.next()?)?;
    let tab = match parts.next()?.trim().to_ascii_lowercase().as_str() {
        "reviewed" => 0,
        "picks" => 1,
        "rejects" => 2,
        "rated" => 3,
        "rotated" => 4,
        "selected" => 5,
        _ => return None,
    };
    let mut out = DebugReview { at_ms, tab, unpinned: false, fullscreen_ms: None };
    for part in parts {
        match part.trim() {
            "unpinned" if !out.unpinned => out.unpinned = true,
            p if out.fullscreen_ms.is_none() && p.starts_with("fs=") => out.fullscreen_ms = Some(ms(&p[3..])?),
            _ => return None,
        }
    }
    Some(out)
}

/// What `FALCON_DEBUG_REVIEW` does when its time comes. Already open: the panel stays (the button would
/// close it) and only the tab and the pin are set.
pub(crate) fn debug_review_open(a: &MainWindow, d: DebugReview) {
    if !a.get_sel_open() {
        a.invoke_toolbar_action("review".into(), 0.0, 0.0);
    }
    a.invoke_set_filter(d.tab);
    if d.unpinned {
        // The review's window check, W5: the open's own "the pin is on every time the panel opens" (`changed sel-open`)
        // runs after this call returns, so the pin is turned off once the open has settled, as a person's click on it
        // comes later too; what a click on the pin writes.
        a.set_sel_pin(false);
        let aw = a.as_weak();
        slint::Timer::single_shot(DEBUG_UNPIN_AFTER, move || {
            if let Some(a) = aw.upgrade() {
                a.set_sel_pin(false);
                log_event(&format!("dbg: FALCON_DEBUG_REVIEW the pin turned off: pin {}", if a.get_sel_pin() { "on" } else { "off" }));
            }
        });
    }
    log_event(&format!(
        "dbg: FALCON_DEBUG_REVIEW the Review panel is open: {} tab {} pin {}",
        a.get_sel_open(),
        a.get_filter_mode(),
        if a.get_sel_pin() { "on" } else { "off" },
    ));
}

/// W5: how long after the debug switch opens the panel it turns the pin off (`:unpinned`): well after the open's change
/// handler has run (the next frame), and long before the first debug step (6 s after start).
pub(crate) const DEBUG_UNPIN_AFTER: Duration = Duration::from_millis(250);

/// Reads `FALCON_DEBUG_REVIEW` once at start and arms its timers.
pub(crate) fn debug_wire(app: &MainWindow) {
    let Some(d) = std::env::var("FALCON_DEBUG_REVIEW").ok().as_deref().and_then(parse_debug_review) else { return };
    let aw = app.as_weak();
    slint::Timer::single_shot(Duration::from_millis(d.at_ms), move || {
        if let Some(a) = aw.upgrade() {
            debug_review_open(&a, d);
        }
    });
    if let Some(fs) = d.fullscreen_ms {
        let aw = app.as_weak();
        slint::Timer::single_shot(Duration::from_millis(fs), move || {
            if let Some(a) = aw.upgrade().filter(|a| !a.get_immersive()) {
                log_event("dbg: FALCON_DEBUG_REVIEW entering full screen (the real toggle)");
                a.invoke_toggle_fullscreen();
            }
        });
    }
}

fn shared(gen: u64) -> Option<Arc<[usize]>> {
    let slots = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    slots.iter().find(|(g, _)| *g == gen).map(|(_, l)| l.clone())
}

/// **THE FAR-JOB RULE WHILE PINNED** (the browsing-size workers, on their own threads). `by_folder` is
/// `support::fast_job_stale`'s answer, which stands while nothing is pinned for the job's folder counter
/// `gen`. Pinned, a job for a photo ON THE LIST is far when it is more than `support::DROP_DIST` steps
/// from the photo on screen ALONG THE LIST: measured in the folder, the list's next photo, 300 places
/// away, was dropped by the worker that took it. A photo that is not on the list keeps the folder's
/// answer: the tick asks for none of those ahead while pinned, only for a photo on screen (the photo
/// itself, an A/B Compare half, a jump's target), which must not be dropped for being off the list. The
/// hovered tile's one ask is never far, as before.
pub(crate) fn far_job(by_folder: bool, idx: usize, cur: usize, hover_ask: i64, gen: u64) -> bool {
    match shared(gen) {
        None => by_folder,
        Some(list) => match places(cur, idx, Some(&list)) {
            Some(steps) => idx as i64 != hover_ask && steps.abs() > support::DROP_DIST,
            None => by_folder,
        },
    }
}

/// For the full-resolution worker: `None` while nothing is pinned for the job's folder counter (its
/// own distance test stands); pinned, whether the photo is more than `reach` steps from the photo on
/// screen along the list, or not on it.
pub(crate) fn pinned_far(idx: usize, cur: usize, reach: usize, gen: u64) -> Option<bool> {
    shared(gen).map(|list| places(cur, idx, Some(&list)).is_none_or(|d| d.unsigned_abs() as usize > reach))
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    /// A pinned list set by hand for this test's thread, taken away when the guard goes.
    pub(crate) struct Pinned;

    impl Drop for Pinned {
        fn drop(&mut self) {
            STATE.with(|s| {
                share(s.shared_gen.take(), None);
                *s.live.borrow_mut() = None;
            });
        }
    }

    /// [`current`] answers `list` until the guard goes. `gen` tags the workers' copy: give each test
    /// a folder counter of its own, so two tests running at once cannot read each other's list.
    pub(crate) fn pin(list: &[usize], gen: u64) -> Pinned {
        STATE.with(|s| {
            let live: Option<Arc<[usize]>> = (!list.is_empty()).then(|| Arc::from(list));
            share(s.shared_gen.replace(live.as_ref().map(|_| gen)), live.clone().map(|l| (gen, l)));
            *s.live.borrow_mut() = live;
        });
        Pinned
    }

    pub(crate) fn builds() -> u64 {
        STATE.with(|s| s.builds.get())
    }

    /// Takes this thread's sources and list away again (a test's folder going).
    pub(crate) fn uninstall() {
        STATE.with(|s| {
            share(s.shared_gen.take(), None);
            *s.live.borrow_mut() = None;
            *s.sources.borrow_mut() = None;
            s.key.set(None);
            *s.list.borrow_mut() = Arc::from([]);
            s.refused.set(false);
            s.moved.set(false);
            s.jumped.set(None);
        });
    }
}
