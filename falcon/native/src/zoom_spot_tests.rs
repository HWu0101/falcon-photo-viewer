use super::{boot, click, drag, hover, key};
use crate::{inspection, tick, ui::MainWindow, DetailTier, FastTier, Film, RoiZoom, RotState, Shot};
use slint::ComponentHandle;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{atomic::AtomicU64, Arc};
use std::time::Instant;

const SOURCE: (u32, u32) = (2400, 1600);

// Two independent generated frames. Additional positions reuse them so a long browse costs
// the same memory as a two-photo browse.
struct ZoomSpotRig {
    app: MainWindow,
    shots: Vec<Shot>,
    frames: [slint::Image; 2],
    current: Rc<RefCell<usize>>,
    view: crate::view::ViewReset,
    roi: Rc<RoiZoom>,
    rot: Rc<RotState>,
    meta: Rc<crate::meta::PerShotMeta>,
    detail: DetailTier,
    fast: FastTier,
    film: Film,
    shown_dims: Rc<RefCell<(u32, u32)>>,
    standin: Cell<bool>,
    present_count: Cell<u64>,
    ratings: RefCell<Vec<i32>>,
    marks: RefCell<Vec<u8>>,
    last_motion: RefCell<Instant>,
    epoch: AtomicU64,
    landing: RefCell<Option<String>>,
}

fn generated_frame(w: u32, h: u32, index: usize) -> slint::Image {
    let mut pixels = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(w, h);
    // A distinguishable value in each frame, including the thumbnail.
    pixels.make_mut_slice()[0].r = index as u8 + 1;
    slint::Image::from_rgb8(pixels)
}

impl ZoomSpotRig {
    fn new(count: usize, scale: f32) -> Self {
        let app = boot();
        app.window().dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: scale });
        app.window().set_size(slint::LogicalSize::new(1200., 800.));
        app.set_welcome_open(false);
        app.set_empty_state(false);
        app.set_grid_open(false);
        app.set_film_visible(false);
        app.set_raw_open(false);
        app.set_info_open(false);
        app.set_zoom_always_sharp(false);
        let rig = Self {
            app,
            shots: super::numbered_photos(count),
            frames: [generated_frame(SOURCE.0, SOURCE.1, 0), generated_frame(SOURCE.0, SOURCE.1, 1)],
            current: Rc::new(RefCell::new(0)),
            view: crate::view::ViewReset::for_test(),
            roi: Rc::new(RoiZoom::new()),
            rot: Rc::new(RotState::new(true)),
            meta: Rc::new(crate::meta::PerShotMeta::new(count)),
            detail: DetailTier::new(),
            fast: FastTier::new(),
            film: Film::new(),
            shown_dims: Rc::new(RefCell::new((0, 0))),
            standin: Cell::new(false),
            present_count: Cell::new(0),
            ratings: RefCell::new(vec![0; count]),
            marks: RefCell::new(vec![0; count]),
            last_motion: RefCell::new(Instant::now()),
            epoch: AtomicU64::new(0),
            landing: RefCell::new(None),
        };
        for i in 0..count {
            rig.roi.src.borrow_mut().insert(i, SOURCE);
        }
        let (sender, _) = std::sync::mpsc::channel();
        inspection::wire(&rig.app, &Rc::default(), &Rc::new(Cell::new(Instant::now())), &rig.shown_dims,
            &rig.roi, &rig.meta, &sender, &Arc::new(AtomicU64::new(1)), &rig.current, &rig.rot);
        let current = rig.current.clone();
        rig.app.on_navigate(move |dir| {
            let next = crate::review_pin::next_photo(count, *current.borrow(), i64::from(dir), None);
            *current.borrow_mut() = next.to;
        });
        rig.detail(0);
        rig.go(0);
        rig.show();
        rig
    }

    fn detail(&self, index: usize) {
        self.detail.cache.borrow_mut().insert(index, (self.frames[index % 2].clone(), SOURCE.0, SOURCE.1));
    }

    fn thumb(&self, index: usize, w: u32, h: u32) {
        let bake = crate::support::cm_bake_key(self.app.get_output_gamut());
        self.film.thumbs.borrow_mut().insert(index, (generated_frame(w, h, index), bake));
    }

    fn go(&self, index: usize) {
        *self.current.borrow_mut() = index;
        self.bookkeeping();
    }

    fn bookkeeping(&self) {
        crate::navigation::step_bookkeeping(&self.app, Instant::now(), &self.current, &self.view.last_seen, &self.last_motion,
            &self.roi.region, &self.roi.tiles, &self.shots, &self.ratings, &self.marks, &self.view.compare, &self.view.pan_carry);
    }

    fn show(&self) {
        crate::render_display::step_display(&self.app, &crate::camera_view::CameraViews::default(), *self.current.borrow(), 1, &self.shots, &self.view.scrubbing,
            &self.detail.cache, &self.fast.cache, &self.view.shown, &self.shown_dims, &self.standin,
            &self.present_count, &self.film.thumbs, &self.fast.failed, &self.detail.failed, (false, false), &self.meta.cloud_tagged,
            &self.view.pan_carry, false, &self.rot, &self.epoch, &self.landing,
            |idx, shot| self.roi.browse_aspect(idx, shot, &self.rot, self.app.get_raw_mode(), &self.film, (&self.detail.cache, 8192)));
    }

    fn click_and_drag(&self) {
        let app = &self.app;
        hover(app, 690., 430.);
        click(app, 690., 430., i_slint_core::items::PointerEventButton::Left);
        assert!((app.get_img_w() * app.window().scale_factor() - SOURCE.0 as f32).abs() < 0.01,
            "the photo click reached one source pixel per device pixel");
        let before = (app.get_pan_x(), app.get_pan_y());
        drag(app, &[(690., 430.), (721.25, 407.5)]);
        assert!((app.get_pan_x() - before.0 - 31.25).abs() < 0.01);
        assert!((app.get_pan_y() - before.1 + 22.5).abs() < 0.01);
    }

    // Stage-local screen point deliberately away from the centre, where a change of scale can
    // be invisible. Convert its position in the drawn photo rectangle back to source pixels.
    fn spot(&self) -> (f32, f32) {
        let a = &self.app;
        ((1085. - a.get_img_x()) * SOURCE.0 as f32 / a.get_img_w(),
         (321. - a.get_img_y()) * SOURCE.1 as f32 / a.get_img_h())
    }
}

/// Falsifier: use the next photo's first preview dimensions as its source geometry.
#[test]
fn zoom_spot_click_drag_and_arrow_keep_the_pixel_from_the_first_present() {
    let rig = ZoomSpotRig::new(2, 1.);
    rig.click_and_drag();
    let zoom = rig.app.get_zoom();
    let before = rig.spot();
    rig.thumb(1, 256, 171); // the normal rounded thumbnail of a 3:2 source
    key(&rig.app, slint::platform::Key::RightArrow);
    assert_eq!(*rig.current.borrow(), 1, "the arrow selected the next photo");
    rig.bookkeeping();
    rig.show();
    assert!(rig.standin.get() && !rig.app.get_photo_ready());
    let preview = rig.spot();
    rig.detail(1);
    rig.show();
    assert!(rig.app.get_photo_ready() && !rig.standin.get());
    let full = rig.spot();
    for (what, after) in [("first preview", preview), ("full pixels", full)] {
        assert!((before.0 - after.0).abs() < 0.01 && (before.1 - after.1).abs() < 0.01,
            "{what}: the source pixel at the fixed screen point moved from {before:?} to {after:?}");
    }
    assert_eq!(rig.app.get_zoom(), zoom);
}

/// Cost of carrying a settled zoom through a hot, fully cached detail-rate step. The
/// production counter counts distinct photos placed on the stage. Time only the
/// bookkeeping/display pair on navigation, and the same pair with the index held still.
#[test]
fn zoom_spot_cached_step_cost() {
    use std::time::Instant;
    const STEPS: usize = 2_000;
    let rig = ZoomSpotRig::new(2, 1.0);
    rig.detail(1);
    rig.click_and_drag();
    for i in 0..200 {
        rig.go((i + 1) % 2);
        rig.show();
    }
    let before = rig.present_count.get();
    let start = Instant::now();
    for i in 0..STEPS {
        rig.go((i + 1) % 2);
        rig.show();
    }
    let step_ns = start.elapsed().as_nanos() / STEPS as u128;
    let presented = rig.present_count.get() - before;
    let start = Instant::now();
    for _ in 0..STEPS {
        rig.go(0);
        rig.show();
    }
    let idle_ns = start.elapsed().as_nanos() / STEPS as u128;
    let idle_presented = rig.present_count.get() - before - presented;
    assert_eq!(presented, STEPS as u64);
    assert_eq!(idle_presented, 0);
    eprintln!("ZOOM_COST steps={STEPS} step_ns={step_ns} presents={presented} idle_ns={idle_ns} idle_presents={idle_presented}");
}


impl ZoomSpotRig {

    // A fixed window point inverted through the renderer's own texture fit. This detects
    // letterboxing inside a correctly positioned Image as well as a moved Image rectangle.
    fn drawn_spot(&self, id: &str, window_point: (f32, f32)) -> (f32, f32) {
        use i_slint_core::{graphics::{fit, IntRect}, item_rendering::RenderImage, items::{ClippedImage, ImageItem}, lengths::ScaleFactor};
        let node = crate::glass_wire_tests::items_with_id(&self.app, id).pop().expect("mounted photo");
        let origin = node.map_to_window(node.geometry().origin);
        let sf = ScaleFactor::new(self.app.window().scale_factor());
        let at = |item: std::pin::Pin<&dyn RenderImage>| {
            let tex = item.source().size();
            let bounds = IntRect::from_size((tex.width as i32, tex.height as i32).into());
            let clip = item.source_clip().and_then(|r| r.intersection(&bounds)).unwrap_or(bounds);
            let fit = fit(item.image_fit(), item.target_size() * sf, clip, sf, item.alignment(), item.tiling());
            let x = ((window_point.0 - origin.x) * sf.get() - fit.offset.x) / fit.source_to_target_x + fit.clip_rect.min_x() as f32;
            let y = ((window_point.1 - origin.y) * sf.get() - fit.offset.y) / fit.source_to_target_y + fit.clip_rect.min_y() as f32;
            (x * SOURCE.0 as f32 / tex.width as f32, y * SOURCE.1 as f32 / tex.height as f32)
        };
        if let Some(image) = node.downcast::<ImageItem>() {
            at(image.as_pin_ref())
        } else {
            at(node.downcast::<ClippedImage>().expect("a photo image").as_pin_ref())
        }
    }
}

fn same_spot(before: (f32, f32), after: (f32, f32), phase: &str) {
    assert!((before.0 - after.0).abs() < 0.01 && (before.1 - after.1).abs() < 0.01,
        "{phase}: the source pixel under the same screen point moved from {before:?} to {after:?}");
}

impl ZoomSpotRig {
    fn fast_preview(&self, i: usize, w: u32, h: u32) {
        self.fast.cache.borrow_mut().insert(i, tick::FastEntry {
            rendition: Default::default(),
            img: generated_frame(w, h, i), w, h, blur: Arc::from([0u8; 4]), bw: 1, bh: 1, dim: w.max(h),
            turns: self.rot.effective_from(i, false),
        });
    }
}

// Falsifier: calculating zoomed presentation geometry from a cached preview, or retaining
// its integer rounding when full pixels arrive. Ignore the odd source turn and the grid
// click places the landscape preview in portrait geometry. Each row checks the actual texture fit.
#[test]
fn zoom_spot_filmstrip_and_grid_clicks_keep_the_dragged_pixel() {
    use i_slint_core::items::PointerEventButton::Left;
    for (grid, glass, scale) in [(false, false, 1.), (true, true, 1.5)] {
        let rig = ZoomSpotRig::new(2, scale);
        let app = &rig.app;
        app.set_glass_on(glass);
        let items = slint::ModelRc::new(slint::VecModel::from((0..2).map(|idx| crate::ui::FilmItem {
            idx, badge: "JPG".into(), ..Default::default()
        }).collect::<Vec<_>>()));
        let cur = rig.current.clone();
        let target = if grid {
            // The second file is stored portrait; its oriented pixels have precisely the
            // first file's 2400×1600 canvas. Cache entries already carry that applied turn.
            rig.roi.src.borrow_mut().insert(1, (SOURCE.1, SOURCE.0));
            rig.rot.note_base_from(1, 1, false);
            app.set_grid_cols(2);
            app.set_grid_win_y(8.);
            app.set_grid_items(items);
            app.set_grid_open(true);
            app.on_grid_photo_clicked(move |i| *cur.borrow_mut() = i as usize);
            "GridThumb::content"
        } else {
            app.set_film(items);
            app.set_film_offset_px(0.);
            app.set_film_visible(true);
            let weak = app.as_weak();
            app.on_film_clicked(move |x, y| {
                if let crate::support::FilmHit::Thumb(i) = crate::support::film_cell_at(x, y, weak.unwrap().get_film_offset_px()) {
                    *cur.borrow_mut() = i as usize;
                }
            });
            "FilmThumb::content"
        };
        rig.click_and_drag();
        let spot = || rig.drawn_spot("MainWindow::stagephoto", (1055., 329.));
        let before = spot();
        let tiles = super::divider_tiles(app, target);
        let (x, y, w, h) = tiles[1];
        click(app, x + w / 2., y + h / 2., Left);
        assert_eq!(*rig.current.borrow(), 1, "the selected tile chose photo two");
        rig.bookkeeping();
        rig.fast_preview(1, 1024, 683);
        rig.show();
        same_spot(before, spot(), "first cached preview");
        rig.detail(1);
        rig.show();
        same_spot(before, spot(), "the full photo replacing the preview");
    }
}

// Falsifier: round the position or adopt each new preview's aspect as the next step's basis.
// Inspect EVERY first preview and its replacement; compensating errors on the return cannot pass.
#[test]
fn zoom_spot_twenty_steps_with_cold_headers_keep_both_looks_and_scales_in_place() {
    for (glass, scale, sharp) in [
        (false, 1., false), (false, 1., true), (false, 1.5, false), (false, 1.5, true),
        (true, 1., false), (true, 1., true), (true, 1.5, false), (true, 1.5, true),
    ] {
        let rig = ZoomSpotRig::new(11, scale);
        let app = &rig.app;
        app.set_glass_on(glass);
        app.set_zoom_always_sharp(sharp);
        rig.click_and_drag();
        let before = rig.drawn_spot("MainWindow::stagephoto", (1055., 329.));
        let zoom = app.get_zoom();
        for i in (1..=10).chain((0..10).rev()) {
            rig.detail.cache.borrow_mut().remove(&i);
            rig.roi.src.borrow_mut().remove(&i);
            // The embedded preview accepts up to 2% aspect variation after padding removal;
            // 256×173 from a 3:2 source remains inside that limit. Other entries are ordinary downsizes.
            rig.thumb(i, 256, if i % 2 == 0 { 171 } else { 173 });
            rig.go(i);
            rig.show();
            if sharp {
                assert!(!app.get_photo_ready() && !rig.standin.get(), "holds the outgoing full pixels");
            } else {
                assert!(rig.standin.get(), "the new photo's thumbnail is on screen");
            }
            same_spot(before, rig.drawn_spot("MainWindow::stagephoto", (1055., 329.)), "preview or sharp hold");
            rig.detail(i);
            rig.show();
            assert!(app.get_photo_ready());
            same_spot(before, rig.drawn_spot("MainWindow::stagephoto", (1055., 329.)), "full");
            assert_eq!(app.get_zoom(), zoom);
        }
        assert_eq!(*rig.current.borrow(), 0);
    }
}

// Falsifier: consume the last photo's transfer after a wheel/held advance that happens
// between bookkeeping and display. A following idle tick cannot repair the first image.
#[test]
fn zoom_spot_wheel_and_held_steps_after_bookkeeping_place_the_first_frame() {
    for held in [false, true] {
        let rig = ZoomSpotRig::new(3, 1.);
        let app = &rig.app;
        if held {
            // The centre 1:1 command and the Focus control use this same inspection callback.
            app.invoke_photo_clicked(app.get_stage_w() / 2., app.get_stage_h() / 2.);
        } else {
            app.set_wheel_nav(false);
            super::wheel(app, 685., 420., 60.);
        }
        assert!(app.get_zoom() > 1.);
        // The macOS pinch adapter dispatches these same anchored notches.
        let (steps, _) = crate::pinch_zoom_steps(0., 0.09, 0.04, 32);
        for _ in 0..steps { app.invoke_zoom_at(615., 302., 1.); }
        let before = rig.drawn_spot("MainWindow::stagephoto", (1055., 329.));
        let zoom = app.get_zoom();
        rig.bookkeeping();
        let now = Instant::now();
        let advance = RefCell::new(now - std::time::Duration::from_millis(40));
        let fps = Cell::new(0.);
        let pace = RefCell::default();
        let kind = Cell::default();
        let limits = crate::support::EfficiencyLimits::RELEASED;
        app.set_scrub_fps(30.);
        app.set_scrub_wait_cache(false);
        if held {
            *rig.view.scrubbing.borrow_mut() = true;
            crate::navigation::step_scrub_advance(app, now, 3, 1, &RefCell::new(1), &rig.view.scrubbing,
                &RefCell::new(now), &advance, &rig.last_motion, &rig.current, &rig.shots,
                &rig.film.thumbs, &rig.fast.cache, &rig.film.failed, &rig.fast.failed, &rig.film.cloud_skipped,
                &rig.detail.cache, &rig.detail.failed, &fps, &pace, &kind, None, limits);
        } else {
            let bank = Rc::new(Cell::new(0));
            let deltas = bank.clone();
            app.on_navigate_step(move |dir| deltas.set(deltas.get() + dir));
            app.set_wheel_nav(true);
            super::wheel(app, 685., 420., -60.);
            assert_eq!(bank.get(), 1);
            let toast = super::quiet_wheel_toast();
            crate::navigation::step_wheel_advance(app, now, 3, &bank, &RefCell::new(now), &advance, &rig.last_motion,
                &rig.current, &rig.shots, &rig.detail.cache, &rig.detail.failed, &fps, &pace, 1,
                &rig.film.thumbs, &rig.fast.cache, &rig.film.failed, &rig.fast.failed, &rig.film.cloud_skipped,
                &kind, 0, limits, crate::navigation::WheelToast { counts_unread: &toast.0, left: &toast.1, at: &toast.2 });
        }
        assert_eq!(*rig.current.borrow(), 1);
        rig.thumb(1, 256, 171);
        rig.show();
        assert!(rig.standin.get());
        same_spot(before, rig.drawn_spot("MainWindow::stagephoto", (1055., 329.)), "late advance");
        *rig.view.scrubbing.borrow_mut() = false;
        rig.bookkeeping();
        rig.detail(1);
        rig.show();
        same_spot(before, rig.drawn_spot("MainWindow::stagephoto", (1055., 329.)), "after bookkeeping catches up");
        assert_eq!(app.get_zoom(), zoom);
        app.invoke_pan_reset();
        rig.detail(2);
        rig.go(2);
        rig.show();
        assert_eq!((app.get_zoom(), app.get_pan_x(), app.get_pan_y()), (1., 0., 0.));
    }
}

// Falsifier: using the fast texture's aspect for either half before its full pixels arrive,
// resetting the linked drag when the free half changes, or changing a pinned half's target.
#[test]
fn zoom_spot_compare_keeps_the_pixel_in_the_moving_and_pinned_halves() {
    for focus in [0, 1] {
        for pin_focused in [false, true] {
            let rig = ZoomSpotRig::new(5, 1.);
            let app = &rig.app;
            app.set_compare(true);
            rig.view.compare.set(true);
            app.set_cmp_focus(focus);
            app.set_pin_a(pin_focused && focus == 0);
            app.set_pin_b(pin_focused && focus == 1);
            let (a, b) = (Cell::new(0), Cell::new(2));
            let (fa, fb) = (Cell::default(), Cell::default());
            let feed = || {
                crate::comparison::step_compare_feed(app, &crate::camera_view::CameraViews::default(), 5, 1, &rig.shots, &rig.view.compare, &a, &b, &rig.detail.cache, &rig.fast.cache,
                    &rig.detail.failed, &rig.fast.failed, &rig.ratings, &rig.marks, &fa, &fb,
                    |idx, shot| rig.roi.browse_aspect(idx, shot, &rig.rot, app.get_raw_mode(), &rig.film, (&rig.detail.cache, 8192)));
                crate::comparison::step_compare_pan_reclamp(app, &rig.view.compare);
            };
            rig.detail(2);
            feed();
            app.set_zoom(3.);
            let press = if focus == 0 { 350. } else { 840. };
            drag(app, &[(press, 375.), (press + 35.25, 356.5)]);
            assert!(app.get_cmp_pan_fx().abs() > 0.01 && app.get_cmp_pan_fy().abs() > 0.01);
            let spots = || [rig.drawn_spot("MainWindow::cmpaphoto", (389., 321.)),
                            rig.drawn_spot("MainWindow::cmpbphoto", (975., 321.))];
            let before = spots();
            *rig.current.borrow_mut() = if focus == 0 { 1 } else { 3 };
            let refused = crate::comparison::step_compare_retarget(app, &rig.current, &rig.view.compare, &a, &b,
                &Cell::new(crate::comparison::NavKind::Relative), 5);
            assert!(!refused);
            let moved = if (focus == 0) != pin_focused { 1 } else { 3 };
            assert_eq!((a.get(), b.get()), if moved == 1 { (1, 2) } else { (0, 3) });
            rig.fast_preview(moved, 1024, 683);
            feed();
            for (old, now) in before.into_iter().zip(spots()) { same_spot(old, now, "compare first preview"); }
            rig.detail(moved);
            feed();
            for (old, now) in before.into_iter().zip(spots()) { same_spot(old, now, "compare full pixels"); }
            assert_eq!(app.get_zoom(), 3.);
        }
    }
}

// Falsifier: make a preview change the absolute zoom or the viewing position on a
// centre-anchored Focus click without a subsequent drag. Double-click at fit uses the two
// ordinary releases on the single photo, ending at fit; that state must also survive browsing.
#[test]
fn zoom_spot_focus_control_and_two_clean_clicks_preserve_their_zoom() {
    use i_slint_core::items::PointerEventButton::Left;
    let rig = ZoomSpotRig::new(2, 1.);
    let app = &rig.app;
    app.set_raw_open(true);
    app.set_raw_min(false);
    hover(app, 600., 400.);
    let badge = if app.get_lpill_mounted() { "MainWindow::lpzoom" } else { "MainWindow::fbadge" };
    rig.measure();
    let b = super::one(app, badge);
    let (pos, size) = (b.absolute_position(), b.size());
    click(app, pos.x + size.width - 12., pos.y + size.height / 2., Left);
    let (x, y, w, h) = crate::test_rig::by_id(app, "ZoomControls::stops");
    click(app, x + w / 2., y + h / 2., Left);
    assert_eq!(app.get_zoom_mode(), 4);
    click(app, pos.x + b.size().width - 12., pos.y + size.height / 2., Left);
    assert!(!app.get_zoom_panel_open());
    assert!((app.get_img_w() - SOURCE.0 as f32).abs() < 0.01);
    let before = rig.drawn_spot("MainWindow::stagephoto", (1055., 329.));
    rig.thumb(1, 256, 173);
    rig.go(1);
    rig.show();
    same_spot(before, rig.drawn_spot("MainWindow::stagephoto", (1055., 329.)), "focus click and a camera preview");
    rig.detail(1);
    rig.show();
    same_spot(before, rig.drawn_spot("MainWindow::stagephoto", (1055., 329.)), "focus click and full pixels");
    app.invoke_pan_reset();
    click(app, 690., 430., Left);
    assert!(app.get_zoom() > 1.);
    click(app, 690., 430., Left);
    assert_eq!(app.get_zoom(), 1.);
    rig.go(0);
    rig.show();
    assert_eq!((app.get_zoom(), app.get_pan_x(), app.get_pan_y()), (1., 0., 0.));
}

// Falsifier: replace the geometry the person actually zoomed into with a more accurate
// aspect on the first browse whose header is known. The starting fast frame was already
// actionable at fit, before any source dimensions had arrived.
#[test]
fn zoom_spot_starting_on_a_cold_fast_frame_keeps_its_place_when_the_next_header_is_known() {
    for compare in [false, true] {
        let rig = ZoomSpotRig::new(3, 1.);
        let app = &rig.app;
        rig.detail.cache.borrow_mut().remove(&0);
        rig.roi.src.borrow_mut().remove(&0);
        *rig.view.shown.borrow_mut() = None;
        rig.fast_preview(0, 2000, 1333);
        app.set_compare(compare);
        rig.view.compare.set(compare);
        let a = Cell::new(0);
        let b = Cell::new(2);
        let (fa, fb) = (Cell::default(), Cell::default());
        rig.detail(2);
        let show = || {
            if compare {
                crate::comparison::step_compare_feed(app, &crate::camera_view::CameraViews::default(), 3, 1, &rig.shots, &rig.view.compare, &a, &b, &rig.detail.cache,
                    &rig.fast.cache, &rig.detail.failed, &rig.fast.failed, &rig.ratings, &rig.marks, &fa, &fb,
                    |idx, shot| rig.roi.browse_aspect(idx, shot, &rig.rot, app.get_raw_mode(), &rig.film, (&rig.detail.cache, 8192)));
            } else {
                rig.show();
            }
        };
        show();
        let (image, probe) = if compare {
            app.set_zoom(3.);
            drag(app, &[(350., 375.), (385.25, 356.5)]);
            ("MainWindow::cmpaphoto", (489., 320.))
        } else {
            assert!(app.get_photo_ready());
            click(app, 690., 430., i_slint_core::items::PointerEventButton::Left);
            drag(app, &[(690., 430.), (721.25, 407.5)]);
            ("MainWindow::stagephoto", (1055., 329.))
        };
        let before = rig.drawn_spot(image, probe);
        let zoom = app.get_zoom();
        assert!(zoom > 1.);
        a.set(1);
        rig.go(1);
        rig.detail(1);
        show();
        same_spot(before, rig.drawn_spot(image, probe), "known source after a cold starting frame");
        assert_eq!(app.get_zoom(), zoom);
    }
}

// Both sources round to the same 512 by 341 preview, although the second is two
// native pixels wider. A texture-only match must yield to their oriented headers.
#[test]
fn zoom_spot_mixed_shapes_that_share_a_rounded_preview_use_their_own_geometry() {
    let other = (2402, 1600);
    // The incoming photo has a quarter turn, so its stored dimensions are portrait.
    let stored = (other.1, other.0);
    for compare in [false, true] {
        for delayed in [false, true] {
            let rig = ZoomSpotRig::new(3, 1.);
            let app = &rig.app;
            rig.detail.cache.borrow_mut().remove(&0);
            rig.roi.src.borrow_mut().remove(&0);
            rig.roi.src.borrow_mut().remove(&1);
            *rig.view.shown.borrow_mut() = None;
            rig.fast_preview(0, 512, 341);
            app.set_compare(compare);
            rig.view.compare.set(compare);
            let (a, b) = (Cell::new(0), Cell::new(2));
            let (fa, fb) = (Cell::default(), Cell::default());
            let show = || {
                if compare {
                    crate::comparison::step_compare_feed(app, &crate::camera_view::CameraViews::default(), 3, 1, &rig.shots, &rig.view.compare, &a, &b,
                        &rig.detail.cache, &rig.fast.cache, &rig.detail.failed, &rig.fast.failed,
                        &rig.ratings, &rig.marks, &fa, &fb,
                        |idx, shot| rig.roi.browse_aspect(idx, shot, &rig.rot, app.get_raw_mode(), &rig.film, (&rig.detail.cache, 8192)));
                } else { rig.show(); }
            };
            let shape = || if compare { app.get_cmp_display_aspect_a() } else { app.get_view_aspect() };
            show();
            app.set_zoom(3.);
            let original = shape();
            assert_eq!(original, 512. / 341.);
            // Its header arrived after the person established the visible rectangle.
            rig.roi.src.borrow_mut().insert(0, SOURCE);
            rig.rot.note_base(1, 1);
            if !delayed { rig.roi.src.borrow_mut().insert(1, stored); }
            rig.fast_preview(1, 512, 341);
            a.set(1);
            rig.go(1);
            show();
            let destination = other.0 as f32 / other.1 as f32;
            assert_eq!(shape(), if delayed { original } else { destination });
            // The other path receives no header at all. Its uncapped detail is itself the source.
            rig.detail.cache.borrow_mut().insert(1, (generated_frame(other.0, other.1, 1), other.0, other.1));
            show();
            assert_eq!(shape(), destination);
        }
    }
}

// In RAW mode the thumbnail and fast texture can be from the paired finished image.
// Its crop cannot establish the shape of the RAW that will replace it.
#[test]
fn zoom_spot_finished_preview_cannot_resize_a_zoomed_raw_browse() {
    let mut rig = ZoomSpotRig::new(2, 1.);
    for shot in &mut rig.shots { shot.has_raw = true; }
    rig.app.set_raw_mode(true);
    rig.rot.set_raw_mode(true);
    rig.click_and_drag();
    let at = || rig.drawn_spot("MainWindow::stagephoto", (1055., 329.));
    let before = at();
    rig.thumb(1, 256, 192);
    rig.go(1);
    rig.show();
    same_spot(before, at(), "finished thumbnail over equal RAWs");
    rig.fast_preview(1, 1024, 768);
    rig.show();
    same_spot(before, at(), "finished fast preview over equal RAWs");
    rig.detail(1);
    rig.show();
    same_spot(before, at(), "developed RAW");
}

impl ZoomSpotRig {
    fn measure(&self) {
        let c = *self.current.borrow();
        crate::navigation::step_zoom_pct(&self.app, c, &self.roi, &self.shown_dims,
            &self.rot, self.shots[c].has_jpg, self.app.get_detail_live(), 8192,
            self.app.get_raw_mode() && self.shots[c].has_raw);
        inspection::reflow(&self.app, &self.roi, c, &self.rot);
    }
}

#[test]
fn single_zoom_paired_raw_reflows_from_preview_to_uncapped_crop_and_back_to_jpeg() {
    for (crop, turns) in [((9504, 6336), 0), ((5461, 8192), 1)] {
        let mut rig = ZoomSpotRig::new(1, 1.5);
        rig.shots[0].has_raw = true;
        rig.bookkeeping();
        let app = &rig.app;
        let raw = std::sync::atomic::AtomicBool::new(false);
        let switch = |on| assert!(crate::view::accept_raw_mode(app, on, &raw, &rig.rot, &rig.epoch));
        rig.rot.note_base(0, 0);
        rig.rot.note_base_from(0, turns, true);
        rig.measure();
        switch(true);
        app.set_detail_live(false);
        *rig.shown_dims.borrow_mut() = (1200, 800);
        rig.measure();
        assert_eq!(app.get_zoom_fit_pct(), 0.);
        assert!(!app.get_zoom_full_res());
        app.invoke_photo_clicked(615., 302.);
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send((0, 0, Some(tick::PictureSize::Developed((300, 200))))).unwrap();
        tick::drain_dims(&rx, 1, &rig.roi);
        assert!(rig.roi.raw_src.borrow().is_empty());
        tx.send((0, 1, Some(tick::PictureSize::Developed(crop)))).unwrap();
        tick::drain_dims(&rx, 1, &rig.roi);
        rig.measure();
        let width = crop.0.max(crop.1) as f32;
        let pixels = || app.get_img_w() * app.window().scale_factor();
        assert!((pixels() - width).abs() < 0.01);
        assert!(!app.get_zoom_full_res(), "still showing a quick frame");
        *rig.shown_dims.borrow_mut() = (8192, 5461);
        app.set_detail_live(true);
        app.window().set_size(slint::LogicalSize::new(920., 700.));
        rig.measure();
        assert_eq!(app.get_zoom_pct(), 100);
        assert!((pixels() - width).abs() < 0.01);
        assert_eq!(app.get_zoom_full_res(), width == 8192.);
        switch(false);
        app.invoke_choose_zoom(4, 50);
        assert!((pixels() - SOURCE.0 as f32 / 2.).abs() < 0.01, "JPEG input before the next tick");
        rig.measure();
        assert!((pixels() - SOURCE.0 as f32 / 2.).abs() < 0.01);
        switch(true);
        app.invoke_choose_zoom(4, 50);
        assert!((pixels() - width / 2.).abs() < 0.01, "RAW input before the next tick");
    }
}

#[test]
fn single_zoom_fits_follow_the_stage_and_absolute_sizes_follow_source_pixels() {
    let rig = ZoomSpotRig::new(2, 1.5);
    let app = &rig.app;
    rig.measure();
    for (mode, w, h) in [(1, 820., 780.), (2, 1200., 650.), (3, 820., 780.)] {
        app.invoke_choose_zoom(mode, 0);
        app.window().set_size(slint::LogicalSize::new(w, h));
        rig.measure();
        let dx = app.get_img_w() - app.get_stage_w();
        let dy = app.get_img_h() - app.get_stage_h();
        assert!(match mode {
            1 => dx.abs() < 0.01,
            2 => dy.abs() < 0.01,
            _ => dx >= -0.01 && dy >= -0.01 && dx.min(dy).abs() < 0.01,
        });
        assert_eq!(app.get_zoom_mode(), mode);
    }
    for pct in [1, 17, 89, 100, 137, 1600] {
        app.invoke_choose_zoom(4, pct);
        app.window().set_size(slint::LogicalSize::new(900. + pct as f32 / 4., 720.));
        rig.measure();
        assert!((app.get_img_w() * 1.5 - SOURCE.0 as f32 * pct as f32 / 100.).abs() < 0.01);
        assert_eq!(app.get_zoom_pct(), pct);
        assert!(!app.get_at_fit());
        if pct == 1 || pct == 1600 {
            let old = app.get_zoom();
            app.invoke_zoom_at(300., 250., if pct == 1 { -1. } else { 1. });
            assert_eq!(app.get_zoom(), old, "an outward notch at the limit does nothing");
        }
    }
    app.invoke_choose_zoom(4, 13);
    rig.roi.src.borrow_mut().insert(1, (4800, 3200));
    rig.detail(1);
    rig.go(1);
    rig.show();
    rig.measure();
    assert!((app.get_img_w() * 1.5 - 624.).abs() < 0.01);
    app.invoke_pan_reset();
    assert!(app.get_at_fit());
    assert_eq!((app.get_zoom(), app.get_pan_x(), app.get_pan_y()), (1., 0., 0.));
}

#[test]
fn single_zoom_click_restores_its_anchor_when_the_header_arrives_and_can_shrink_a_small_photo() {
    let rig = ZoomSpotRig::new(1, 1.);
    let app = &rig.app;
    rig.roi.src.borrow_mut().clear();
    app.set_detail_live(false);
    rig.measure();
    let point = (615., 302.);
    let stage = super::one(app, "MainWindow::stage").absolute_position();
    let window_point = (point.0 + stage.x, point.1 + stage.y);
    let before = rig.drawn_spot("MainWindow::stagephoto", window_point);
    app.invoke_photo_clicked(point.0, point.1);
    rig.roi.src.borrow_mut().insert(0, (6000, 4000));
    rig.measure();
    assert!((app.get_img_w() - 6000.).abs() < 0.01);
    same_spot(before, rig.drawn_spot("MainWindow::stagephoto", window_point), "late header");
    app.invoke_photo_clicked(point.0, point.1);
    rig.roi.src.borrow_mut().insert(0, (300, 200));
    rig.measure();
    app.invoke_photo_clicked(point.0, point.1);
    assert!((app.get_img_w() - 300.).abs() < 0.01);
    assert_eq!((app.get_pan_x(), app.get_pan_y()), (0., 0.));
    app.invoke_photo_clicked(point.0, point.1);
    assert!(app.get_at_fit());
    app.invoke_zoom_at(point.0, point.1, -1.);
    assert!(app.get_zoom() < 1.);
    app.invoke_choose_zoom(0, 0);
    assert!(app.get_at_fit());
    app.set_compare(true);
    app.invoke_choose_zoom(4, 150);
    assert_eq!(app.get_zoom(), 1.);
}

#[test]
fn single_zoom_keeps_the_centre_across_shapes_late_headers_and_resize() {
    let rig = ZoomSpotRig::new(3, 1.);
    let app = &rig.app;
    rig.measure();
    app.invoke_choose_zoom(4, 100);
    app.invoke_pan_start();
    app.invoke_pan_move(180., -96.);
    let pan = || (app.get_pan_x(), app.get_pan_y());
    let initial = pan();
    // The portrait preview at the old relative zoom is too narrow to pan.
    // Even its stand-in must not destroy the offset we need at 100%.
    rig.roi.src.borrow_mut().remove(&1);
    rig.rot.note_base(1, 1);
    rig.thumb(1, 170, 255);
    app.set_detail_live(false);
    rig.go(1);
    rig.show();
    rig.measure();
    rig.fast_preview(1, 600, 900);
    rig.show();
    rig.measure();
    assert_eq!(app.get_zoom_fit_pct(), 0.);
    rig.roi.src.borrow_mut().insert(1, (6000, 4000));
    rig.measure();
    assert!((app.get_img_w() - 4000.).abs() < 0.01);
    same_spot((initial.0 * 4000. / 2400., initial.1 * 6000. / 1600.), pan(), "landscape to portrait");
    let portrait = pan();
    app.window().set_size(slint::LogicalSize::new(875., 725.));
    rig.measure();
    same_spot(portrait, pan(), "resize at 100%");
    // The same shape with half as many pixels per side.
    rig.roi.src.borrow_mut().insert(2, (2000, 3000));
    rig.fast_preview(2, 600, 900);
    rig.go(2);
    rig.show();
    rig.measure();
    same_spot((portrait.0 / 2., portrait.1 / 2.), pan(), "two portrait sizes");
}

#[test]
fn single_zoom_steps_while_waiting_and_the_latest_drag_wins() {
    let rig = ZoomSpotRig::new(2, 1.);
    let app = &rig.app;
    rig.measure();
    app.invoke_choose_zoom(4, 100);
    rig.roi.src.borrow_mut().remove(&1);
    app.set_detail_live(false);
    rig.fast_preview(1, 900, 600);
    rig.go(1);
    rig.show();
    rig.measure();
    let old = app.get_zoom();
    app.invoke_zoom_at(540., 370., 1.);
    assert!((app.get_zoom() - old * 1.1).abs() < 0.00001);
    assert!((app.get_zoom_request_pct() - 110.).abs() < 0.001);
    app.invoke_pan_start();
    app.invoke_pan_move(-100., 75.);
    let centre = (app.get_pan_x() / app.get_img_w(), app.get_pan_y() / app.get_img_h());
    // The thumbnail carries the original header. Its own pixels say nothing
    // about source resolution, and the header cannot measure a RAW sibling.
    rig.film.thumb_sources.borrow_mut().insert(1, Arc::new(crate::shared_thumb::Photo {
        pixels: slint::SharedPixelBuffer::new(255, 170), gamut: crate::Gamut::Srgb,
        route: falcon_decode::DecodeRoute::Cpu, orientation: None, source_dims: Some((4800, 3200)),
    }));
    let mut pair = rig.shots[1].clone();
    pair.has_raw = true;
    crate::navigation::remember_finished_header(&rig.roi, &rig.film, 1, &pair, true);
    assert!(!rig.roi.src.borrow().contains_key(&1));
    crate::navigation::remember_finished_header(&rig.roi, &rig.film, 1, &pair, false);
    rig.measure();
    assert!((app.get_img_w() - 5280.).abs() < 0.01);
    same_spot((centre.0 * 5280., centre.1 * 3520.), (app.get_pan_x(), app.get_pan_y()), "last drag");
    let after_measurement = (app.get_pan_x(), app.get_pan_y());
    app.invoke_pan_move(-104., 80.);
    same_spot((after_measurement.0 - 4., after_measurement.1 + 5.),
        (app.get_pan_x(), app.get_pan_y()), "continuing the same drag");
}
