//! THE FILMSTRIP'S AND THE GRID DOCK'S TILES: a tile belongs to its photo (`tile_rows.rs`), and the strip's place and
//! the tile slide's clock are worked out once per picture (`filmstrip::before_picture`,
//! `delete_recover::picture_tile_slide`), never in a tick's step.
//!
//! The rows listen to what each list's model is told (a row changed, added or removed, or a reset), which is what
//! Slint acts on: a changed row re-runs its tile's bindings and restarts its fades, an added row makes an element and
//! hands its picture over, a row that is told nothing keeps its element, its picture and its layers.
use std::cell::{Cell, RefCell};
use std::pin::Pin;
use std::rc::Rc;
use std::time::{Duration, Instant};

use i_slint_core::model::{ModelChangeListener, ModelChangeListenerContainer};
use slint::Model;

use crate::ui;

fn shots(n: usize) -> Vec<falcon_decode::Shot> {
    (0..n)
        .map(|i| falcon_decode::Shot {
            id: i,
            name: format!("IMG_{i:04}.JPG"),
            has_raw: false,
            has_jpg: true,
            raw: None,
            jpg: None,
            kind: falcon_decode::SrcKind::Jpeg,
            cloud_placeholder: false,
            sniffed: None,
        })
        .collect()
}

fn picture(i: usize) -> slint::Image {
    let mut buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(2, 2);
    buf.make_mut_bytes().copy_from_slice(&[(i % 251) as u8; 16]);
    slint::Image::from_rgba8(buf)
}

/// What a model was told. A changed row is kept as the photo it holds at that moment (its `idx`): a later removal
/// gives the row another place.
struct Told {
    model: Rc<slint::VecModel<ui::FilmItem>>,
    changed: RefCell<Vec<i32>>,
    added: Cell<usize>,
    removed: Cell<usize>,
    resets: Cell<usize>,
}

impl ModelChangeListener for Told {
    fn row_changed(self: Pin<&Self>, row: usize) {
        self.changed.borrow_mut().push(self.model.row_data(row).map_or(i32::MIN, |t| t.idx));
    }
    fn row_added(self: Pin<&Self>, _index: usize, count: usize) {
        self.added.set(self.added.get() + count);
    }
    fn row_removed(self: Pin<&Self>, _index: usize, count: usize) {
        self.removed.set(self.removed.get() + count);
    }
    fn reset(self: Pin<&Self>) {
        self.resets.set(self.resets.get() + 1);
    }
}

type Listener = Pin<Box<ModelChangeListenerContainer<Told>>>;

fn listen(model: &Rc<slint::VecModel<ui::FilmItem>>) -> Listener {
    let told = Box::pin(ModelChangeListenerContainer::new(Told {
        model: model.clone(),
        changed: RefCell::new(Vec::new()),
        added: Cell::new(0),
        removed: Cell::new(0),
        resets: Cell::new(0),
    }));
    model.model_tracker().attach_peer(told.as_ref().model_peer());
    told
}

/// (the photos of the rows changed, rows added, removed, resets) since the last call.
fn take(told: &Listener) -> (Vec<i32>, usize, usize, usize) {
    let t = told.as_ref().get();
    (t.changed.take(), t.added.take(), t.removed.take(), t.resets.take())
}

type GridKey = (i64, usize, usize, u64, u64, u64, u64, u64, (i64, i64));

struct Lists {
    app: ui::MainWindow,
    shots: Vec<falcon_decode::Shot>,
    plan: falcon_decode::TileNumberPlan,
    film: crate::film::Film,
    tx: std::sync::mpsc::Sender<crate::support::ThumbReq>,
    _rx: std::sync::mpsc::Receiver<crate::support::ThumbReq>,
    cache: RefCell<crate::tick::FastCache>,
    ratings: RefCell<Vec<i32>>,
    marks: RefCell<Vec<u8>>,
    rot: crate::support::RotState,
    strip: Rc<slint::VecModel<ui::FilmItem>>,
    grid: Rc<slint::VecModel<ui::FilmItem>>,
    now: Cell<Instant>,
    last_tick: Cell<Instant>,
    c: Cell<usize>,
    pos: Cell<f32>,
    base: Cell<i64>,
    dragging: Cell<bool>,
    follow: Cell<bool>,
    target: Cell<f32>,
    clamp: Cell<(f32, f32)>,
    key: RefCell<crate::filmstrip::FilmKey>,
    thumb_gen: Cell<u64>,
    fast_gen: Cell<u64>,
    sel_gen: Cell<u64>,
    select: RefCell<crate::support::SelectSet>,
    select_gen: Cell<u64>,
    grid_key: Cell<GridKey>,
    grid_view: Cell<(bool, u64)>,
    grid_c: Cell<usize>,
    grid_prog: Cell<Option<crate::support::PanelMemo>>,
}

impl Lists {
    /// A folder of `n` photos on photo `c`, every thumbnail in memory, in a window of `w` x `h` app px.
    fn new(w: f32, h: f32, n: usize, c: usize) -> Lists {
        let app = crate::test_rig::boot_photo(w, h);
        let shots = shots(n);
        let stems: Vec<&str> = shots.iter().map(|s| s.name.as_str()).collect();
        let plan = falcon_decode::tile_number_plan(&stems);
        let film = crate::film::Film::new();
        for i in 0..n {
            film.thumbs.borrow_mut().insert(i, (picture(i), crate::support::cm_bake_key(app.get_output_gamut())));
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let now = Instant::now();
        let lists = Lists {
            app,
            shots,
            plan,
            film,
            tx,
            _rx: rx,
            cache: RefCell::new(Default::default()),
            ratings: RefCell::new(vec![0; n]),
            marks: RefCell::new(vec![0; n]),
            rot: crate::support::RotState::new(false),
            strip: Rc::new(slint::VecModel::default()),
            grid: Rc::new(slint::VecModel::default()),
            now: Cell::new(now),
            last_tick: Cell::new(now),
            c: Cell::new(c),
            pos: Cell::new(c as f32),
            base: Cell::new(0),
            dragging: Cell::new(false),
            follow: Cell::new(true),
            target: Cell::new(c as f32),
            clamp: Cell::new((0.0, f32::MAX)),
            key: RefCell::new((i64::MIN, u64::MAX, usize::MAX, usize::MAX, u64::MAX, u64::MAX, u64::MAX)),
            thumb_gen: Cell::new(0),
            fast_gen: Cell::new(0),
            sel_gen: Cell::new(0),
            select: RefCell::new(Default::default()),
            select_gen: Cell::new(0),
            grid_key: Cell::new(crate::background_memory::GRID_KEY_UNBUILT),
            grid_view: Cell::new((false, u64::MAX)),
            grid_c: Cell::new(usize::MAX),
            grid_prog: Cell::new(None),
        };
        lists.app.set_film(slint::ModelRc::from(lists.strip.clone()));
        lists.app.set_grid_items(slint::ModelRc::from(lists.grid.clone()));
        lists.app.set_count_all(n as i32);
        lists.app.set_cur_idx(c as i32);
        lists
    }

    /// The strip's tick step at `now`.
    fn strip_tick_at(&self, now: Instant) {
        self.now.set(now);
        crate::filmstrip::step_filmstrip(
            &self.app, self.c.get(), self.shots.len(), now, &self.last_tick, 0, &self.shots, &self.plan, &self.cache, &self.film,
            &self.thumb_gen, &self.tx, &self.fast_gen, &self.ratings, &self.marks, &self.sel_gen, &self.select, &self.select_gen,
            &self.pos, &self.base, &self.dragging, &self.follow, &self.target, &self.clamp, &self.key, &self.strip, &self.rot,
            crate::support::ThumbScope::Nearby,
        );
    }

    /// The strip's share of a picture drawn at `now`, as the window gives it: with the rows a far glide needs.
    fn strip_picture_at(&self, now: Instant) -> bool {
        crate::filmstrip::before_picture(&self.app, &self.film, &self.pos, &self.dragging, &self.base, now, |chase, base, pos| {
            crate::filmstrip::picture_rows(
                &self.app, chase, base, pos, &self.shots, &self.plan, &self.cache, &self.film, &self.thumb_gen, &self.tx,
                &self.fast_gen, &self.ratings, &self.marks, &self.sel_gen, &self.select, &self.select_gen, &self.base,
                &self.key, &self.strip, &self.rot,
            );
        })
    }

    /// A tick 16 ms after the last, and the picture drawn right after it.
    fn strip_frame(&self) {
        self.strip_tick_at(self.now.get() + Duration::from_millis(16));
        self.strip_picture_at(self.now.get());
    }

    fn grid_tick(&self) {
        self.grid_tick_on(0, &self.shots);
    }

    /// The grid's tick step on the list `shots` of generation `gen` (another generation: a landing, as a delete, a
    /// recover or a re-sort gives it).
    fn grid_tick_on(&self, gen: u64, shots: &[falcon_decode::Shot]) {
        crate::folder_grid::step_folder_grid(
            &self.app, self.c.get(), shots.len(), gen, shots, &self.plan, &self.cache, &self.film, &self.thumb_gen, &self.tx,
            &self.fast_gen, &self.ratings, &self.marks, &self.sel_gen, &self.select, &self.select_gen, &self.grid_key,
            &self.grid_view, &self.grid_c, &self.grid_prog, &self.grid, &self.rot, crate::support::ThumbScope::Nearby,
        );
    }

    /// Where photo `i` is drawn across the strip, in app px: the row's offset and its cell in the model.
    fn strip_x(&self, i: i64) -> f32 {
        self.app.get_film_offset_px() + (i - self.base.get()) as f32 * 128.0
    }

    /// The photos the strip's model holds, by row.
    fn strip_photos(&self) -> Vec<i32> {
        self.strip.iter().map(|t| t.idx).collect()
    }

    /// A strip on photo 200 of 400 with a rejected photo each side and a chosen one, settled and drawn.
    fn strip_with_marks(w: f32, h: f32) -> Lists {
        let l = Lists::new(w, h, 400, 200);
        l.marks.borrow_mut()[205] = crate::support::MARK_REJECT;
        l.marks.borrow_mut()[196] = crate::support::MARK_REJECT;
        l.select.borrow_mut().toggle(198);
        l.select_gen.set(1);
        l.strip_frame();
        l.strip_frame();
        crate::test_rig::frame(&l.app);
        l
    }

    /// A grid dock open on the same folder, settled and drawn.
    fn grid_with_marks(w: f32, h: f32) -> Lists {
        let g = Lists::new(w, h, 400, 200);
        g.marks.borrow_mut()[205] = crate::support::MARK_REJECT;
        g.marks.borrow_mut()[196] = crate::support::MARK_REJECT;
        g.select.borrow_mut().toggle(198);
        g.select_gen.set(1);
        g.app.set_grid_open(true);
        crate::test_rig::hover(&g.app, w * 0.6, h * 0.4);
        if g.app.get_grid_vp_h() <= 0.0 {
            g.app.set_grid_vp_h(h - 44.0 - 102.0);
        }
        g.grid_tick();
        g.grid_tick();
        crate::test_rig::frame(&g.app);
        g
    }
}

/// The owner's window: 4K at 150 % is 2560 x 1368 app px.
const OWNER: (f32, f32) = (2560.0, 1368.0);

/// ONE FILMSTRIP STEP WRITES AT MOST THE ENTERING AND THE LEAVING TILE AND RESTARTS NO FRAME ANIMATION.
///
/// An arrow step to the next photo, to its end: the window of tiles moves on by one cell once, so one row is added
/// and one removed, and the only rows written are the two whose own state changed: the photo that was current and
/// the photo that is. The rejected photos and the chosen one in view are told nothing: their frames, rims and shadows
/// have nothing to fade again, and their pictures stay with their elements. Every photo that stayed has the element it
/// had: the model holds the same photos in the same order, less the one that left.
///
/// FALSIFIER (each seen red): in `tile_rows::move_window` write every staying row (drop `if old != item`): 26 rows
/// change. In `Rows::sync` give `move_window` a far first cell for a known `was` (`was.map(|_| i64::MAX)`): every
/// tile is written in place, none added or removed.
#[test]
fn one_filmstrip_step_writes_only_the_entering_and_the_leaving_tile() {
    let l = Lists::strip_with_marks(1600.0, 900.0);
    let told = listen(&l.strip);
    for step in 0..3 {
        let before = l.strip_photos();
        let (was, now) = (l.c.get() as i32, l.c.get() as i32 + 1);
        l.c.set(now as usize);
        let mut ticks = 0;
        while l.pos.get() != now as f32 {
            l.strip_frame();
            ticks += 1;
            assert!(ticks < 60, "step {step}: the glide ends");
        }
        let (changed, added, removed, resets) = take(&told);
        let after = l.strip_photos();
        assert_eq!((added, removed, resets), (1, 1, 0), "step {step}: one tile enters, one leaves, and the model is never reset");
        assert_eq!(after[..after.len() - 1], before[1..], "step {step}: every photo that stayed is in the row after the same photos");
        assert_eq!(after.len(), before.len());
        // The rows written, by their photo: the two whose `current` changed, each once.
        let mut written = changed;
        written.sort();
        assert_eq!(written, [was, now], "step {step}: only the photo that was current and the photo that is are written");
        for marked in [196, 198, 205] {
            assert!(!written.contains(&marked), "step {step}: photo {marked}'s frame is told nothing");
        }
    }
}

/// A GRID ROW CROSSING WRITES AT MOST THE ENTERING AND LEAVING ROWS.
///
/// The dock scrolled on by one row of tiles, in eleven small steps: at the one step that crosses a row as many tiles
/// are added as it has columns and as many removed, and no tile that stayed is written; the ten steps within a row
/// tell the model nothing.
///
/// FALSIFIER (seen red): in `step_folder_grid` give `move_window` a far first cell for a known `was`
/// (`was.map(|_| i64::MAX)`): every tile is written in place, none added.
#[test]
fn a_grid_row_crossing_writes_only_the_entering_and_the_leaving_rows() {
    let g = Lists::grid_with_marks(1600.0, 900.0);
    let cols = g.app.get_grid_cols() as usize;
    assert!(cols >= 2 && g.grid.row_count() > 4 * cols, "premise: a grid of {cols} columns, {} tiles", g.grid.row_count());
    let told = listen(&g.grid);
    for step in 0..3 {
        let before: Vec<i32> = g.grid.iter().map(|t| t.idx).collect();
        let mut crossings = 0;
        for _ in 0..11 {
            g.app.set_grid_vp_y(g.app.get_grid_vp_y() - 8.0);
            g.grid_tick();
            let (changed, added, removed, resets) = take(&told);
            assert!(changed.is_empty() && resets == 0, "crossing {step}: no tile that stayed is written: {changed:?}, {resets} resets");
            assert!((added, removed) == (0, 0) || (added, removed) == (cols, cols), "crossing {step}: a whole row of tiles or nothing: {added} in, {removed} out");
            crossings += usize::from(added > 0);
        }
        let after: Vec<i32> = g.grid.iter().map(|t| t.idx).collect();
        assert_eq!(crossings, 1, "crossing {step}: 88 px on is one row");
        assert_eq!(after[..after.len() - cols], before[cols..], "crossing {step}: the tiles that stayed, in their order");
    }
}

/// The tick's own places of a glide from `from` to `to` (a free scroll: no end in the way), a tick every 16 ms, the
/// first one 16 ms after the tick before it: the step `filmstrip::step_filmstrip` takes, written out again.
fn tick_places(from: f64, to: f64, ticks: usize) -> Vec<f64> {
    let mut places = Vec::new();
    let mut p = from;
    for _ in 0..ticks {
        let d = to - p;
        p = if d.abs() < 0.02 { to } else { p + d * (1.0 - 0.65f64.powf(0.016 * 60.0)) };
        places.push(p);
    }
    places
}

/// THE STRIP'S DRAWN POSITION FOLLOWS THE CURVE AT ANY PICTURE RATE (60, 120, 144).
///
/// A wheel notch (two tiles on) and a far free scroll (thirty tiles on, which outruns the window of tiles between a
/// tick and the picture after it), ticks every 16 ms, pictures at each rate. Every picture draws photo 200 where the
/// tick's curve is at that picture's own time, to the real pixel the row stands on; while the curve moves a pixel or
/// more between two pictures, no picture repeats the place of the one before; and at every picture each cell on
/// screen is in the model. At rest the strip stands exactly where the tick's last step put it.
///
/// FALSIFIER (seen red): in `filmstrip::before_picture` draw the tick's place (`chase.pos` for `chase.place(now)`):
/// at 120 and 144 pictures repeat a place. Or skip the picture's `rows(...)`: the far glide draws cells the model
/// does not hold.
#[test]
fn the_strips_drawn_position_follows_the_curve_at_any_picture_rate() {
    for (rate, far) in [(60u64, 2.0f32), (120, 2.0), (144, 2.0), (120, 30.0), (144, 30.0), (60, 30.0)] {
        let l = Lists::new(1600.0, 900.0, 400, 200);
        l.strip_frame();
        l.strip_frame();
        crate::test_rig::frame(&l.app);
        let vis_half = l.app.get_strip_w() / 256.0;
        let home = l.strip_x(200);
        let t0 = l.now.get() + Duration::from_millis(16);
        l.follow.set(false);
        l.target.set(200.0 + far);
        let places = tick_places(200.0, 200.0 + f64::from(far), 80);
        let (mut tick, mut tick_at, mut picture_at) = (0usize, 0u64, 0u64);
        let (mut last_x, mut last_curve) = (f32::NAN, f64::NAN);
        let (mut pictures, mut repeats) = (0, 0);
        // The times in microseconds since the notch's tick; a tick due at the same moment as a picture runs first.
        while tick < 60 {
            if tick_at <= picture_at {
                l.strip_tick_at(t0 + Duration::from_micros(tick_at));
                assert!((f64::from(l.pos.get()) - places[tick]).abs() < 1e-3, "{rate}/{far}: premise, tick {tick} is at {} for {}", l.pos.get(), places[tick]);
                tick += 1;
                tick_at += 16_000;
                continue;
            }
            l.strip_picture_at(t0 + Duration::from_micros(picture_at));
            crate::test_rig::frame(&l.app);
            // The curve at this picture's time: from the last tick's place, toward the target.
            let since = (picture_at - (tick_at - 16_000)) as f64 / 1e6;
            let from = places[tick - 1];
            let curve = from + (200.0 + f64::from(far) - from) * (1.0 - 0.65f64.powf(since * 60.0));
            let x = l.strip_x(200);
            let drawn = f64::from(home - x) / 128.0 + 200.0;
            assert!((drawn - curve).abs() * 128.0 <= 0.52, "{rate}/{far}: picture at {picture_at} us draws {drawn}, the curve is at {curve}");
            pictures += 1;
            if (curve - last_curve).abs() * 128.0 >= 1.5 && x == last_x {
                repeats += 1;
            }
            (last_x, last_curve) = (x, curve);
            // Every cell on screen is in the model.
            let (first, end) = (l.base.get(), l.base.get() + l.strip.row_count() as i64);
            // A tile is 120 px of its 128 px cell: 0.469 of a cell each side of its centre.
            let (lo, hi) = ((drawn as f32 - vis_half - 0.469).floor() as i64 + 1, (drawn as f32 + vis_half + 0.469).ceil() as i64 - 1);
            assert!(first <= lo && hi < end, "{rate}/{far}: at {picture_at} us the cells {lo}..={hi} are on screen and the model holds {first}..{end}");
            assert_eq!(i64::from(l.strip.row_data(0).unwrap().idx), first, "{rate}/{far}: the model's first row is its first cell");
            picture_at += 1_000_000 / rate;
        }
        assert!(pictures as u64 >= rate * 9 / 10, "{rate}/{far}: {pictures} pictures in 0.96 s");
        assert_eq!(repeats, 0, "{rate}/{far}: a picture repeated the place before it while the curve moved a pixel or more");
        assert_eq!(l.pos.get(), 200.0 + far, "{rate}/{far}: the glide ended on its target");
        assert_eq!(l.strip_x(200), home - far * 128.0, "{rate}/{far}: at rest, exactly where the tick's last step stands");
        assert!(!l.strip_picture_at(l.now.get() + Duration::from_millis(8)), "{rate}/{far}: at rest no further picture is asked for");
    }
}

/// A TICK STEP NEVER WRITES THE STRIP'S DRAWN OFFSET OR THE SLIDE'S K.
///
/// Through a far glide, with pictures only every third tick: across every tick's step each photo is drawn where it was
/// (the tick moves the window of tiles under the strip and gives the row's offset again for the window's new first
/// cell, so the strip does not move; on a tick that moves no window the offset is the very same number), and only a
/// picture moves it. And through a tile slide: the two clocks the window holds change in a picture, never in the
/// tick's step, which is what moves the clock on.
///
/// FALSIFIER (seen red): in `step_filmstrip` write the tick's own place (`chase.offset(pos, base)`, always): the strip
/// moves on a tick. In `step_tile_slide` write the clock (`app.set_tile_slide_k`): it changes on a tick.
#[test]
fn a_tick_step_never_writes_the_strips_drawn_offset_or_the_slides_clock() {
    let l = Lists::new(1600.0, 900.0, 400, 200);
    l.strip_frame();
    l.strip_frame();
    crate::test_rig::frame(&l.app);
    l.follow.set(false);
    l.target.set(212.0);
    let (mut moved_windows, mut moved_by_pictures) = (0, 0);
    for tick in 0..40 {
        let (x, offset, base) = (l.strip_x(200), l.app.get_film_offset_px(), l.base.get());
        l.strip_tick_at(l.now.get() + Duration::from_millis(16));
        assert!((l.strip_x(200) - x).abs() < 0.01, "tick {tick}: the strip moved in a tick's step: photo 200 from {x} to {}", l.strip_x(200));
        if l.base.get() == base {
            assert_eq!(l.app.get_film_offset_px(), offset, "tick {tick}: no window moved, and the offset was written");
        } else {
            moved_windows += 1;
        }
        if tick % 3 == 0 {
            l.strip_picture_at(l.now.get() + Duration::from_millis(5));
            moved_by_pictures += usize::from(l.strip_x(200) != x);
        }
    }
    assert!(moved_windows >= 3 && moved_by_pictures >= 4, "premise: the window moved under the strip ({moved_windows}) and pictures moved the strip ({moved_by_pictures})");
    l.strip_picture_at(l.now.get());
    assert_eq!(l.pos.get(), 212.0, "premise: the glide ended");

    // ── The slide: photo 201 left, the photos after it slide one cell over. ──
    l.app.set_motion_ui(true);
    let n = l.shots.len();
    let identity: Vec<Option<usize>> = (0..n).map(|i| match i.cmp(&201) { std::cmp::Ordering::Less => Some(i), std::cmp::Ordering::Equal => None, _ => Some(i - 1) }).collect();
    let from = crate::tile_slide::SlideFrom::read(&identity, n - 1, Some(l.pos.get()), None, &l.film.slide.borrow());
    l.film.slide.borrow_mut().landed(Some(from));
    l.thumb_gen.set(l.thumb_gen.get() + 1); // the landing's rows are made again
    let watch = crate::tile_slide::Watch { current: l.c.get(), follow: false, target: l.target.get(), cols: 3, strip_w: l.app.get_strip_w(), input: l.now.get() };
    let mut seen = Vec::new();
    for tick in 0..30 {
        let now = l.now.get() + Duration::from_millis(16);
        let k = (l.app.get_tile_slide_k(), l.app.get_tile_fade_k());
        l.strip_tick_at(now);
        let live = crate::delete_recover::step_tile_slide(&l.app, &l.film, now, false, watch);
        assert_eq!((l.app.get_tile_slide_k(), l.app.get_tile_fade_k()), k, "tick {tick}: the slide's clock was written in a tick's step");
        crate::delete_recover::picture_tile_slide(&l.app, &l.film, now + Duration::from_millis(5));
        seen.push(l.app.get_tile_slide_k());
        if !live {
            break;
        }
    }
    assert!(seen.len() > 8 && seen[0] > 0.5 && seen[0] < 1.0, "premise: a slide ran, its first picture 5 ms after its start: {seen:?}");
    assert!(seen.windows(2).all(|w| w[1] < w[0] || w[1] == 0.0), "each picture has a later clock: {seen:?}");
    assert_eq!(*seen.last().unwrap(), 0.0, "and the last write is exactly 0: {seen:?}");
}

/// The mover itself: every way a window can move, against a plain rebuild of the wanted rows.
///
/// FALSIFIER (seen red): insert an entering row at the model's end always (`model.push`): a window that moves back
/// holds its cells out of order. Compare rows with `old != item` alone: every tile without a picture is written at
/// every move (8 of them at the first case).
#[test]
fn a_window_moved_by_its_ends_holds_the_wanted_cells_in_order() {
    let item = |cell: i64, mark: bool| ui::FilmItem { idx: cell as i32, selected: mark, ..Default::default() };
    let rows = |first: i64, n: usize, mark: bool| -> Vec<ui::FilmItem> { (0..n as i64).map(|k| item(first + k, mark)).collect() };
    let cells = |m: &slint::VecModel<ui::FilmItem>| -> Vec<i32> { m.iter().map(|t| t.idx).collect() };
    let wanted = |first: i64, n: usize| -> Vec<i32> { (0..n as i64).map(|k| (first + k) as i32).collect() };
    // (the first cell before, rows before, the first cell wanted, rows wanted) → (entered, left, written)
    for (was, n0, first, n1, expect) in [
        (10, 9, 11, 9, (1, 1, 0)),  // on by one
        (10, 9, 9, 9, (1, 1, 0)),   // back by one
        (10, 9, 13, 9, (3, 3, 0)),  // on by three
        (10, 9, 10, 11, (2, 0, 0)), // two more rows at the end (a wider window)
        (10, 9, 9, 11, (2, 0, 0)),  // one more at each end
        (10, 9, 11, 7, (0, 2, 0)),  // one fewer at each end
        (10, 9, 40, 9, (0, 0, 9)),  // a far jump: no cell shared, every row takes its new cell in place
        (10, 9, 19, 9, (0, 0, 9)),  // the window just past the old one: none shared
        (10, 9, 18, 9, (8, 8, 0)),  // one cell shared
        (10, 0, 5, 9, (9, 0, 0)),   // the first build
    ] {
        let model = Rc::new(slint::VecModel::from(rows(was, n0, false)));
        let told = listen(&model);
        let moved = crate::tile_rows::move_window(crate::tile_rows::List::Strip, &model, Some(was), first, rows(first, n1, false));
        assert_eq!(cells(&model), wanted(first, n1), "{was}+{n0} to {first}+{n1}");
        assert_eq!((moved.entered, moved.left, moved.written), expect, "{was}+{n0} to {first}+{n1}");
        let (changed, added, removed, resets) = take(&told);
        assert_eq!((added, removed, changed.len(), resets), (expect.0, expect.1, expect.2, 0), "{was}+{n0} to {first}+{n1}: what the model was told");
    }
    // A row that stays and shows something else is written, and only it.
    let model = slint::VecModel::from(rows(10, 9, false));
    let mut marked = rows(11, 9, false);
    marked[3] = item(14, true);
    let moved = crate::tile_rows::move_window(crate::tile_rows::List::Strip, &model, Some(10), 11, marked);
    assert_eq!((moved.entered, moved.left, moved.written, moved.changed), (1, 1, 1, 1));
    assert!(model.row_data(3).unwrap().selected);
    // A tile with no picture yet is the same tile at the next rebuild: Slint holds that no picture differs from no
    // picture, and the mover does not (`same_tile`). Every row of this test is such a tile.
    assert!(ui::FilmItem::default() != ui::FilmItem::default(), "premise: Slint's own comparison of two tiles without a picture");
    // A first cell nobody knows (another list after a landing, another column count), the rows matched place for
    // place. The same rows, built again: nothing is told.
    let model = slint::VecModel::from(rows(10, 9, false));
    let moved = crate::tile_rows::move_window(crate::tile_rows::List::Strip, &model, None, 10, rows(10, 9, false));
    assert_eq!((moved.entered, moved.left, moved.written, moved.remade), (0, 0, 0, 0), "the same rows, built again: nothing is written");
    // A row that names the photo it named keeps its tile and is written where its state changed; a row that names
    // another photo gets a new tile in its place, never the old one; a longer window grows at its end.
    let named = |cell: i64, name: &str, mark: bool| ui::FilmItem { idx: cell as i32, name: name.into(), selected: mark, ..Default::default() };
    let model = Rc::new(slint::VecModel::from(vec![named(10, "a", false), named(11, "b", true), named(12, "c", true)]));
    let told = listen(&model);
    let wanted = vec![named(10, "a", true), named(11, "x", false), named(12, "c", true), named(13, "d", false)];
    let moved = crate::tile_rows::move_window(crate::tile_rows::List::Strip, &model, None, 10, wanted.clone());
    assert_eq!((moved.entered, moved.left, moved.written, moved.remade, moved.changed), (1, 0, 1, 1, 2));
    assert_eq!(model.iter().map(|t| t.name.to_string()).collect::<Vec<_>>(), ["a", "x", "c", "d"]);
    assert_eq!(take(&told), (vec![10], 2, 1, 0), "one row written (a), one removed and added (b gave way to x), one added (d)");
    // The same wanted rows with the first cell known: "x" is the photo of that cell with another state, written in place.
    let model = Rc::new(slint::VecModel::from(vec![named(10, "a", false), named(11, "b", true), named(12, "c", true)]));
    let told = listen(&model);
    let moved = crate::tile_rows::move_window(crate::tile_rows::List::Strip, &model, Some(10), 10, wanted);
    assert_eq!((moved.entered, moved.left, moved.written, moved.remade), (1, 0, 2, 0));
    assert_eq!(take(&told), (vec![10, 11], 1, 0, 0));
}

/// A TILE IS NEVER HANDED TO ANOTHER PHOTO WHEN THE GRID'S COLUMN COUNT CHANGES: no frame fades on a photo whose own
/// state did not change.
///
/// The grid dock on photo 100 of 400 at three columns, with two chosen photos in view. The dock is made two columns
/// wide: its scroll stays, so other photos come into view, two of them chosen. In the very first picture the frames
/// in view are those two photos' own, as they are at rest (a selection rim is translucent, which the reading calls
/// part-way; the current photo's blue frame is whole), and no other tile carries one: a tile written with another
/// photo's row would still show the frame of the photo it held, fading out, and the chosen photos' rims would fade in
/// from nothing. No row was written in place and the model was not reset. Back at three columns, the same.
///
/// FALSIFIER (each seen red): in `tile_rows::move_window` write the row in place whatever it names (drop
/// `was.is_none() && old.name != item.name`): 42 tiles are written with another photo's row. In `step_folder_grid`
/// give `was` without the column test (`was_key.6 == gen_now` alone): the same 42.
#[test]
fn a_change_of_the_grids_columns_hands_no_tile_to_another_photo() {
    use blue_frame_ways_tests::{framed, pass, Frame};
    let g = Lists::new(OWNER.0, OWNER.1, 400, 100);
    g.app.set_stage_under_on(true);
    for chosen in [97, 98, 60, 70] {
        g.select.borrow_mut().toggle(chosen);
    }
    g.select_gen.set(1);
    g.app.set_grid_preferred_w(3.0 * 128.0 + 8.0);
    g.app.set_grid_open(true);
    crate::test_rig::hover(&g.app, OWNER.0 * 0.6, OWNER.1 * 0.4);
    if g.app.get_grid_vp_h() <= 0.0 {
        g.app.set_grid_vp_h(OWNER.1 - 44.0 - 102.0);
    }
    g.grid_tick();
    g.grid_tick();
    crate::test_rig::frame(&g.app);
    pass(400);
    let three = [(97, Frame::Part), (98, Frame::Part), (100, Frame::Full)];
    let two = [(60, Frame::Part), (70, Frame::Part)];
    assert_eq!(g.app.get_grid_cols(), 3, "premise: three columns");
    assert_eq!(framed(&g.app, "GridThumb", &g.grid), three, "premise: at rest, the chosen photos in view and the current one");
    let told = listen(&g.grid);
    for (cols, expect) in [(2, &two[..]), (3, &three[..])] {
        g.app.set_grid_preferred_w(cols as f32 * 128.0 + 8.0);
        g.grid_tick();
        assert_eq!(g.app.get_grid_cols(), cols, "premise: the dock has {cols} columns");
        let (changed, added, removed, resets) = take(&told);
        assert!(changed.is_empty() && resets == 0, "{cols} columns: no tile was written with another photo's row: {changed:?}, {resets} resets");
        assert!(added > 20 && removed > 20, "{cols} columns: the tiles were made again: {added} in, {removed} out");
        assert_eq!(framed(&g.app, "GridThumb", &g.grid), expect, "{cols} columns: the first picture, every frame on its own photo as at rest");
        pass(16);
        g.grid_tick();
        assert_eq!(framed(&g.app, "GridThumb", &g.grid), expect, "{cols} columns: and nothing fades after it");
        pass(400);
    }
}

/// The grid tile under the point `at` (app px): its photo, and how strongly its corner toggles show (the reject
/// toggle's computed opacity: 1 while the tile is hovered, 0 for an unmarked tile that is not).
pub(crate) fn hover_under(app: &ui::MainWindow, model: &slint::VecModel<ui::FilmItem>, at: (f32, f32)) -> (i32, f32) {
    use i_slint_backend_testing::ElementHandle as E;
    crate::test_rig::frame(app);
    let photo_of: std::collections::HashMap<String, i32> = model.iter().map(|t| (t.number.to_string(), t.idx)).collect();
    let under: Vec<E> = E::find_by_element_type_name(app, "GridThumb")
        .filter(|tile| {
            let (x, y, w, h) = crate::test_rig::rect(tile);
            at.0 > x && at.0 < x + w && at.1 > y && at.1 < y + h
        })
        .collect();
    assert_eq!(under.len(), 1, "one grid tile under the pointer");
    let tile = &under[0];
    let photo = tile
        .query_descendants()
        .match_type_name("Text")
        .find_all()
        .iter()
        .find_map(|t| t.accessible_label().and_then(|l| photo_of.get(l.as_str()).copied()))
        .expect("the tile under the pointer shows its number");
    let toggle = tile.query_descendants().match_type_name("ArchiveGlyph").find_first().expect("the tile's reject toggle");
    (photo, toggle.computed_opacity())
}

/// The grid's tiles that show their hover look (their reject toggle fully shown on an unrejected photo), by photo.
pub(crate) fn hovered_tiles(app: &ui::MainWindow, model: &slint::VecModel<ui::FilmItem>) -> Vec<i32> {
    use i_slint_backend_testing::ElementHandle as E;
    crate::test_rig::frame(app);
    let photo_of: std::collections::HashMap<String, (i32, bool)> =
        model.iter().map(|t| (t.number.to_string(), (t.idx, t.reject))).collect();
    let mut found: Vec<i32> = E::find_by_element_type_name(app, "GridThumb")
        .filter_map(|tile| {
            let (photo, reject) = tile
                .query_descendants()
                .match_type_name("Text")
                .find_all()
                .iter()
                .find_map(|t| t.accessible_label().and_then(|l| photo_of.get(l.as_str()).copied()))?;
            let toggle = tile.query_descendants().match_type_name("ArchiveGlyph").find_first()?;
            (!reject && toggle.computed_opacity() == 1.0).then_some(photo)
        })
        .collect();
    found.sort();
    found
}

/// The pointer comes to rest at `at` (app px), as the window's event hook notes it: Slint is told, and so is
/// `tile_rows`.
pub(crate) fn rest_pointer(app: &ui::MainWindow, at: (f32, f32)) {
    crate::test_rig::hover(app, at.0, at.1);
    note_pointer_only(app, at);
}

/// The window's event hook notes the pointer at `at` (app px), and Slint is not told (it had its event before the
/// items under it changed).
fn note_pointer_only(app: &ui::MainWindow, at: (f32, f32)) {
    let scale = f64::from(slint::ComponentHandle::window(app).scale_factor());
    crate::tile_rows::note_pointer(Some((f64::from(at.0) * scale, f64::from(at.1) * scale)));
}

/// A grid dock of three columns open at 2560 x 1368 on photo 100 of 400, on the glass side, settled and drawn.
fn grid_of_three() -> Lists {
    let g = Lists::new(OWNER.0, OWNER.1, 400, 100);
    g.app.set_stage_under_on(true);
    g.app.set_grid_preferred_w(3.0 * 128.0 + 8.0);
    g.app.set_grid_open(true);
    if g.app.get_grid_vp_h() <= 0.0 {
        g.app.set_grid_vp_h(OWNER.1 - 44.0 - 102.0);
    }
    g.grid_tick();
    g.grid_tick();
    crate::test_rig::frame(&g.app);
    blue_frame_ways_tests::pass(400);
    g
}

/// The middle of photo `photo`'s grid tile, in app px.
pub(crate) fn tile_middle(app: &ui::MainWindow, model: &slint::VecModel<ui::FilmItem>, photo: i32) -> (f32, f32) {
    use i_slint_backend_testing::ElementHandle as E;
    crate::test_rig::frame(app);
    let number = model.iter().find(|t| t.idx == photo).expect("the photo is in the grid's window").number.to_string();
    let tile = E::find_by_element_type_name(app, "GridThumb")
        .find(|tile| {
            let labels = tile.query_descendants().match_type_name("Text").find_all();
            labels.iter().any(|t| t.accessible_label().as_deref() == Some(number.as_str()))
        })
        .expect("the photo's tile is in view");
    let (x, y, w, h) = crate::test_rig::rect(&tile);
    (x + w / 2.0, y + h / 2.0)
}

/// AFTER A DELETE THE GRID'S TILE UNDER A RESTING POINTER SHOWS ITS HOVER LOOK IN ITS FIRST PICTURE, and no frame
/// comes from another photo.
///
/// The pointer rests on a grid tile, which shows its corner toggles (the hover look). The first photo of the folder is
/// deleted: the landing gives every place in the window another photo, so each tile is made new (`tile_rows.rs`, "A
/// TILE IS NEVER HANDED TO ANOTHER PHOTO"), none written in place. In the first picture after it the tile now under
/// the still pointer shows its corner toggles, as the tile written in place kept them before `tile_rows.rs`; and the
/// current photo's blue frame is the only frame, whole (none fades in or out from the photo a place held).
///
/// FALSIFIER (seen red): in `folder_grid::step_folder_grid` drop the call to `tile_rows::hover_new_tiles`: the tile
/// under the pointer shows no toggles (0) until the mouse moves.
#[test]
fn after_a_delete_the_grids_tile_under_a_resting_pointer_shows_its_hover_look_in_the_first_picture() {
    use blue_frame_ways_tests::{framed, Frame};
    let g = grid_of_three();
    // The pointer comes to rest on photo 103's tile, as the window's event hook notes it.
    let at = tile_middle(&g.app, &g.grid, 103);
    rest_pointer(&g.app, at);
    assert_eq!(hover_under(&g.app, &g.grid, at), (103, 1.0), "premise: the tile under the pointer shows its hover look");
    let told = listen(&g.grid);
    // The first photo deleted: the landing's list, another generation, the current photo one place earlier.
    let shots: Vec<falcon_decode::Shot> = g.shots[1..].to_vec();
    g.c.set(99);
    g.app.set_cur_idx(99);
    g.grid_tick_on(1, &shots);
    let (changed, added, _, resets) = take(&told);
    assert!(changed.is_empty() && resets == 0 && added > 20, "premise: every tile was made new: {changed:?} written, {added} made, {resets} resets");
    let (photo, shown) = hover_under(&g.app, &g.grid, at);
    assert_eq!(shown, 1.0, "the first picture after the delete: photo {photo}'s tile under the still pointer shows its hover look");
    assert_eq!(framed(&g.app, "GridThumb", &g.grid), [(99, Frame::Full)], "the first picture: no frame from the photo a place held");
    crate::tile_rows::note_pointer(None);
}

/// AFTER A DELETE THE RESTING POINTER IS HANDED TO SLINT AGAIN ONLY WHILE IT RESTS ON THE GRID.
///
/// Slint asks again what lies under the place it is handed, across the whole window. So with the pointer resting on
/// the photo beside the dock (where a notice's Recover pill may just have gone away), a landing that makes grid tiles
/// new hands nothing to Slint, and nothing there takes a hover look or a tooltip the still pointer did not give it.
/// With the pointer resting on a grid tile it is handed over once (the row above shows what that tile shows).
///
/// FALSIFIER (seen red): in `tile_rows::hover_new_tiles` drop the area test: the pointer on the photo is handed over
/// too (1 for 0).
#[test]
fn after_a_delete_the_resting_pointer_is_handed_to_slint_again_only_on_the_grid() {
    let g = grid_of_three();
    let (left, top, w, h) = crate::folder_grid::grid_dock_area(&g.app).expect("premise: the dock is on screen");
    let tile = tile_middle(&g.app, &g.grid, 103);
    assert!(tile.0 > left && tile.0 < left + w && tile.1 > top && tile.1 < top + h, "premise: the dock's area {:?} holds its tiles: {tile:?}", (left, top, w, h));
    for (what, at, gen, handed) in [("on the photo beside the dock", (left + w + 300.0, top + h / 2.0), 1, 0), ("on a grid tile", tile, 2, 1)] {
        note_pointer_only(&g.app, at);
        let before = crate::tile_rows::resent();
        let shots: Vec<falcon_decode::Shot> = g.shots[gen as usize..].to_vec();
        g.c.set(100 - gen as usize);
        g.app.set_cur_idx(g.c.get() as i32);
        g.grid_tick_on(gen, &shots);
        assert_eq!(crate::tile_rows::resent() - before, handed, "a delete with the pointer resting {what}: handed to Slint {handed} times");
    }
    crate::tile_rows::note_pointer(None);
}

/// AFTER A LANDING THE FILMSTRIP'S TILES ARE NOT HANDED TO OTHER PHOTOS; A FAR JUMP IN THE SAME LIST STILL WRITES THEM
/// IN PLACE.
///
/// A landing (the key's "build again" mark, as `ViewReset::reset_for_swap` and the Library's revised source leave it)
/// that put the strip on photos a hundred further on: every tile is made again, none is written with another photo's
/// row. Then Home, End or the scrollbar, a far jump in the SAME list: the tiles are written in place, as before
/// `tile_rows.rs`, the cheap way (`tile_rows.rs`, "A TILE IS NEVER HANDED TO ANOTHER PHOTO").
///
/// FALSIFIER (each seen red): in `Rows::sync` pass the key's cell as it is (`Some(i64::MIN)`, without the filter):
/// the landing writes all 19 tiles in place. In `tile_rows::move_window`, the one of the row above: the same.
#[test]
fn a_landing_hands_no_filmstrip_tile_to_another_photo_and_a_far_jump_writes_in_place() {
    let l = Lists::strip_with_marks(1600.0, 900.0);
    let told = listen(&l.strip);
    let rows = l.strip.row_count();
    l.key.borrow_mut().0 = i64::MIN;
    l.c.set(300);
    l.pos.set(300.0);
    l.target.set(300.0);
    l.strip_frame();
    assert_eq!(l.strip_photos()[rows / 2], 300, "premise: the strip stands on photo 300");
    assert_eq!(take(&told), (vec![], rows, rows, 0), "a landing: every tile is made again, none is written with another photo");
    l.c.set(100);
    l.strip_frame();
    assert_eq!(l.strip_photos()[rows / 2], 100, "premise: Home-like, the strip snapped to photo 100");
    let (changed, added, removed, resets) = take(&told);
    assert_eq!((changed.len(), added, removed, resets), (rows, 0, 0, 0), "a far jump in the same list: the tiles are written in place");
}

/// A STRIP LET GO AFTER A DRAG RESTS WHERE THE LAST MOVEMENT PUT IT, whether or not a tick saw that movement.
///
/// A drag the tick samples, then one more movement and the release before the next tick, with a picture after each
/// (a 120 Hz screen draws between two ticks): the picture after the release and every picture and tick after it
/// have the strip where the last movement drew it. Then a whole drag between two ticks, and a press let go without
/// a movement (a click), which leaves a waiting scroll's target alone.
///
/// FALSIFIER (each seen red): in `filmstrip::end_drag` leave the target and the place as they are: the strip glides
/// back towards the place of the last tick (203.99 at the first frame after the release, for 204.5). Leave the
/// [`filmstrip::Chase`] as the tick left it: the picture after the release draws the tick's place (203.0).
#[test]
fn a_strip_let_go_rests_where_the_last_movement_put_it() {
    let l = Lists::new(1600.0, 900.0, 400, 200);
    l.strip_frame();
    l.strip_frame();
    crate::test_rig::frame(&l.app);
    // `film-drag-move`'s writes, the pointer having brought the strip's middle to `place`.
    let drag_to = |place: f32| {
        l.dragging.set(true);
        l.follow.set(false);
        l.pos.set(place);
    };
    let let_go = || crate::filmstrip::end_drag(&l.film, &l.pos, &l.target, &l.dragging, &l.clamp);
    let drawn = || (l.film.strip_drawn.get().unwrap(), l.strip_x(200));
    let ms = Duration::from_millis;
    for (what, sampled, last) in [("a last movement the tick did not see", Some(203.0), 204.5), ("a whole drag between two ticks", None, 206.25)] {
        if let Some(place) = sampled {
            drag_to(place);
            l.strip_frame();
            assert_eq!((drawn().0, l.target.get()), (place, place), "{what}: premise, the tick saw the drag at {place}");
        }
        let tick = l.now.get();
        drag_to(last);
        l.strip_picture_at(tick + ms(4));
        let under_pointer = drawn();
        assert_eq!(under_pointer.0, last, "{what}: premise, the last movement is drawn under the pointer");
        let_go();
        assert!(!l.dragging.get());
        l.strip_picture_at(tick + ms(8));
        assert_eq!(drawn(), under_pointer, "{what}: the picture after the release");
        for frame in 0..30 {
            l.strip_frame();
            assert_eq!(drawn(), under_pointer, "{what}: frame {frame} after the release, the strip moved");
        }
        assert_eq!((l.pos.get(), l.target.get()), (last, last), "{what}: it rests there");
    }
    // A press let go without a movement: nothing was dragged, a scroll's target that waits stays.
    l.target.set(210.0);
    let_go();
    assert_eq!((l.pos.get(), l.target.get()), (206.25, 210.0), "a click moves nothing");
}

/// AFTER A WINDOW RESIZE THE TICK ASKS FOR A PICTURE OF THE STRIP, so a folder that fits the strip (no scrollbar, no
/// glide: nothing else draws it) is centred on the new width.
///
/// Five photos, the window made 100 px wider (the strip holds as many tiles as before). The resize's own picture
/// came before the tick saw the new width, so the row still stands for the old one. The tick then owes a picture
/// ([`filmstrip::picture_owed`]), that picture centres the middle photo, and nothing more is owed.
///
/// FALSIFIER (seen red): drop the offset's comparison from `picture_owed`: nothing is owed after the resize.
#[test]
fn after_a_resize_the_tick_asks_for_a_picture_of_a_strip_that_fits() {
    use slint::ComponentHandle;
    let l = Lists::new(1600.0, 900.0, 5, 2);
    l.strip_frame();
    l.strip_frame();
    crate::test_rig::frame(&l.app);
    let owed = || crate::filmstrip::picture_owed(&l.app, &l.film, l.pos.get(), l.base.get());
    let middle = || l.strip_x(2) + 60.0;
    assert!(!owed() && (middle() - 800.0).abs() <= 0.5, "premise: at rest, photo 2 in the middle of 1600: {}", middle());
    let rows = l.strip.row_count();
    l.app.window().set_size(slint::LogicalSize::new(1700.0, 900.0));
    crate::test_rig::frame(&l.app);
    assert_eq!(l.app.get_strip_w(), 1700.0, "premise: the strip is 1700 wide");
    l.strip_picture_at(l.now.get());
    assert!((middle() - 800.0).abs() <= 0.5, "premise: the resize's own picture still has the old width's place");
    l.strip_tick_at(l.now.get() + Duration::from_millis(16));
    assert_eq!(l.strip.row_count(), rows, "premise: the strip holds as many tiles as before");
    assert!(owed(), "the tick owes a picture: the strip is drawn for the old width");
    l.strip_picture_at(l.now.get());
    assert!((middle() - 850.0).abs() <= 0.5, "that picture centres photo 2 on 1700: {}", middle());
    assert!(!owed(), "and nothing more is owed");
}

/// The running total of the recorder's count `name` (`late_frames::count!`).
fn count(name: &'static str) -> u64 {
    crate::late_frames::counter(name).load(std::sync::atomic::Ordering::Relaxed)
}

/// The counts the recorder for late pictures reads go up by what a move did: the tiles that stayed and changed, and the pictures
/// handed to Slint (a row that entered with a picture, a row that stayed and got another).
#[test]
fn the_counters_count_changed_tiles_and_pictures_handed_over() {
    let shown = |cell: i64, pic: usize| ui::FilmItem { idx: cell as i32, valid: true, thumb: picture(pic), ..Default::default() };
    let model = slint::VecModel::from((0..5).map(|k| shown(k, k as usize)).collect::<Vec<_>>());
    let kept: Vec<ui::FilmItem> = model.iter().collect();
    // On by one: one row enters with a picture; of the four that stay, one is chosen now and one has a new picture.
    let mut wanted: Vec<ui::FilmItem> = kept[1..].to_vec();
    wanted[0].selected = true;
    wanted[2] = shown(3, 77);
    wanted.push(shown(5, 5));
    let moved = crate::tile_rows::move_window(crate::tile_rows::List::Grid, &model, Some(0), 1, wanted);
    assert_eq!(moved, crate::tile_rows::Moved { entered: 1, left: 1, written: 2, remade: 0, changed: 2, pictures: 2 });
    // The recorder's counts only go up, and other tests move tiles too: at least this move's share is in them.
    assert!(count("grid_tiles") >= 2 && count("grid_pictures") >= 2);
}

/// The model's own work for one shift of `step` tiles, three ways, with Slint's instantiation after each (a debug
/// build, no renderer): every row written (a tile is a place), the leaving rows removed and the entering ones added (a
/// tile is its photo, in the list's order), and only the entering rows written into the leaving ones' places (ring
/// slots). Warmed first, then each way three times in turn, so no way is the one that pays for a cold start.
fn three_ways(list: &str, l: &Lists, model: impl Fn(&Lists) -> Rc<slint::VecModel<ui::FilmItem>>, step: usize) {
    let model = model(l);
    let rows: Vec<ui::FilmItem> = model.iter().collect();
    let n = rows.len();
    let every = |i: usize| {
        for slot in 0..n {
            model.set_row_data(slot, rows[(slot + (i + 1) * step) % n].clone());
        }
    };
    let ends = |i: usize| {
        for k in 0..step {
            model.remove(0);
            model.push(rows[(i * step + k) % n].clone());
        }
    };
    let ring = |i: usize| {
        for k in 0..step {
            model.set_row_data((i * step + k) % n, rows[(i * 7 + 3 + k) % n].clone());
        }
    };
    let ways: [(&str, &dyn Fn(usize)); 3] = [("every row written", &every), ("rows removed and added at the ends", &ends), ("ring slots", &ring)];
    let run = |way: &dyn Fn(usize), shifts: usize| -> f64 {
        model.set_vec(rows.clone());
        crate::test_rig::frame(&l.app);
        let t = Instant::now();
        for i in 0..shifts {
            way(i);
            crate::test_rig::frame(&l.app);
        }
        t.elapsed().as_micros() as f64 / shifts as f64
    };
    for (_, way) in ways {
        run(way, 100);
    }
    for round in 0..3 {
        for (what, way) in ways {
            println!("LAG2 {list} model shift of {step}, round {round}, {what}: {:.1} us", run(way, 200));
        }
    }
}

/// A measurement, not a row: the figures of the report, printed. Run alone (`--ignored --test-threads=1`).
#[test]
#[ignore = "a measurement: prints the LAG2 figures"]
fn measure_the_lists() {
    // ── The strip: one arrow step, with a rejected photo each side and a chosen one in view. ──
    let l = Lists::strip_with_marks(OWNER.0, OWNER.1);
    println!("LAG2 strip: {} tiles in the model at {} app px", l.strip.row_count(), l.app.get_strip_w());
    let told = listen(&l.strip);
    for step in 0..3 {
        let (tiles0, pictures0) = (count("strip_tiles"), count("strip_pictures"));
        l.c.set(l.c.get() + 1);
        let mut ticks = 0;
        while l.pos.get() != l.c.get() as f32 {
            l.strip_frame();
            ticks += 1;
        }
        let (changed, added, removed, resets) = take(&told);
        println!(
            "LAG2 strip arrow step {step}: ticks {ticks}, tiles written {} (rows changed {}, added {added}), removed {removed}, resets {resets}, tiles whose picture or framed state changed {}, pictures handed to Slint {}",
            changed.len() + added, changed.len(),
            count("strip_tiles") - tiles0, count("strip_pictures") - pictures0,
        );
    }
    // The interface work of one shift, the whole step with Slint's instantiation (a debug build, no renderer): as
    // built, and with every row written as before (the key's "build again" mark makes the step write each row in place).
    for (what, every_row) in [("as built (one removed, one added, two written)", false), ("every row written, as before", true), ("as built, again", false)] {
        let t = Instant::now();
        for i in 0..200 {
            // A hundred tiles on and a hundred back, within the folder.
            l.c.set(if i < 100 { l.c.get() + 1 } else { l.c.get() - 1 });
            l.pos.set(l.c.get() as f32);
            if every_row {
                l.key.borrow_mut().0 = i64::MIN;
            }
            l.strip_frame();
            crate::test_rig::frame(&l.app);
        }
        println!("LAG2 strip shift, the whole step, {what}: {:.1} us a shift", t.elapsed().as_micros() as f64 / 200.0);
    }

    three_ways("strip", &Lists::strip_with_marks(OWNER.0, OWNER.1), |l| l.strip.clone(), 1);

    // ── The grid: one row crossing. ──
    let g = Lists::grid_with_marks(OWNER.0, OWNER.1);
    three_ways("grid", &Lists::grid_with_marks(OWNER.0, OWNER.1), |l| l.grid.clone(), g.app.get_grid_cols() as usize);
    println!("LAG2 grid: {} tiles in the model, {} columns, view {} app px high", g.grid.row_count(), g.app.get_grid_cols(), g.app.get_grid_vp_h());
    let told = listen(&g.grid);
    for step in 0..3 {
        let (tiles0, pictures0) = (count("grid_tiles"), count("grid_pictures"));
        g.app.set_grid_vp_y(g.app.get_grid_vp_y() - 88.0);
        g.grid_tick();
        let (changed, added, removed, resets) = take(&told);
        println!(
            "LAG2 grid row crossing {step}: tiles written {} (rows changed {}, added {added}), removed {removed}, resets {resets}, tiles whose picture or framed state changed {}, pictures handed to Slint {}",
            changed.len() + added, changed.len(),
            count("grid_tiles") - tiles0, count("grid_pictures") - pictures0,
        );
    }
    for (what, every_row) in [("as built (one row of tiles removed, one added)", false), ("every tile written, as before", true), ("as built, again", false)] {
        let t = Instant::now();
        for i in 0..40 {
            // Twenty rows on and twenty back, within the folder.
            g.app.set_grid_vp_y(g.app.get_grid_vp_y() + if i < 20 { -88.0 } else { 88.0 });
            if every_row {
                g.grid_key.set(crate::background_memory::GRID_KEY_UNBUILT);
            }
            g.grid_tick();
            crate::test_rig::frame(&g.app);
        }
        println!("LAG2 grid shift, the whole step, {what}: {:.1} us a shift", t.elapsed().as_micros() as f64 / 40.0);
    }

    // ── One wheel glide on the strip (a notch: two tiles), ticks every 16 ms, pictures at three rates. ──
    for rate in [60u64, 120, 144] {
        let l = Lists::new(OWNER.0, OWNER.1, 400, 200);
        l.strip_frame();
        l.strip_frame();
        let home = l.strip_x(200);
        let t0 = l.now.get() + Duration::from_millis(16);
        l.follow.set(false);
        l.target.set(l.target.get() + 2.0);
        let (mut tick_at, mut picture_at) = (0u64, 0u64);
        let (mut drawn, mut pictures, mut still, mut still_while_moving) = (Vec::new(), 0, 0, 0);
        let (mut last, mut last_place) = (f32::NAN, f32::NAN);
        // The times in microseconds since the notch; a tick due at the same moment as a picture runs first.
        while l.pos.get() != l.target.get() || tick_at <= 16_000 {
            if tick_at <= picture_at {
                l.strip_tick_at(t0 + Duration::from_micros(tick_at));
                tick_at += 16_000;
            } else {
                l.strip_picture_at(t0 + Duration::from_micros(picture_at));
                let at = home - l.strip_x(200);
                // The place before it is put on a whole real pixel, in app px.
                let place = l.film.strip_drawn.get().unwrap_or(f32::NAN) * 128.0;
                pictures += 1;
                still += usize::from(at == last);
                still_while_moving += usize::from(at == last && (place - last_place).abs() >= 1.0);
                (last, last_place) = (at, place);
                drawn.push((picture_at as f32 / 1000.0, at));
                picture_at += 1_000_000 / rate;
            }
        }
        println!("LAG2 glide at {rate} pictures a second: {pictures} pictures, {still} with the place of the one before, {still_while_moving} of those while the curve moved a pixel or more");
        println!("LAG2 glide at {rate}: (ms, px) {:?}", drawn.iter().map(|(t, p)| format!("{t:.1}:{p:.1}")).collect::<Vec<_>>());
    }
}

/// The current photo's blue frame, two ways (Settings, DEVELOPER): on this file's lists.
#[path = "blue_frame_ways_tests.rs"]
mod blue_frame_ways_tests;
