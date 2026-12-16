//! The pointer supplies facts for a later overlay. These rows use generated listings and no picture worker.
use super::*;
use std::cell::RefCell;
use super::open::{in_window, mouse, shown, wired};

/// Whether the tooltip shows, as its host on the glass registry reports it (no size while hidden).
fn tip_shown(app: &ui::MainWindow) -> bool {
    tip_report(app).w > 0.0
}

/// Where the tooltip is drawn, as its host on the glass registry reports it (window logical px).
fn tip_report(app: &ui::MainWindow) -> ui::GlassRect {
    crate::glass_registry::report(app, crate::glass_registry::GlassId::Tip).rect
}

fn setup() -> (ui::MainWindow, Rc<RefCell<RollView>>, Arc<Tree>) {
    let app = boot(1280.0, 800.0);
    let tree = Tree::new(vec!["Event".into()], 200, None);
    let (view, _) = wired(&app, &tree, 1);
    library(&app, true);
    until(&app, &mut view.borrow_mut(), 200, true);
    (app, view, tree)
}
fn point(app: &ui::MainWindow, view: &Rc<RefCell<RollView>>, rank: usize) {
    let t = shown(view).layout.tile_rect(rank).unwrap();
    let (x, y) = in_window(app, view, t.x + 3.0, t.y + 3.0);
    mouse(app, x, y, None);
}

/// Distance and first rank of the next row in this responsive layout.
fn next_row(view: &Rc<RefCell<RollView>>) -> (f32, usize) {
    let snapshot = shown(view);
    let first = snapshot.layout.tile_rect(0).unwrap();
    let next = snapshot.layout.rows_in(first.y..first.y + 1.0)[0].ranks.end;
    ((snapshot.layout.tile_rect(next).unwrap().y - first.y) as f32, next)
}

/// Falsifier: remove the rollpointer hover publication, or omit window-origin / pixel rounding in the cell.
#[test]
fn roll_hover_a_tile_supplies_its_cell_format_names_and_path() {
    let (app, view, _) = setup();
    point(&app, &view, 0);
    assert!(app.get_roll_hover_on());
    let tile = shown(&view).layout.tile_rect(0).unwrap();
    let origin = rect(&app, "MainWindow::rollstage").unwrap();
    assert_eq!((app.get_roll_hover_x(), app.get_roll_hover_y(), app.get_roll_hover_w(), app.get_roll_hover_h()),
        (origin.0 + tile.x.round() as f32, origin.1 + (tile.y + TOP_PAD).round() as f32, tile.w as f32, tile.h as f32));
    assert_eq!(app.get_roll_hover_format(), "JPG");
    assert_eq!(app.get_roll_hover_name(), "p000000.jpg");
    assert_eq!(app.get_roll_hover_short_name(), "000000");
    assert_eq!(app.get_roll_hover_path(), "Event");
}

/// Falsifier: retain has-hover after leave, ignore the overlay's pointer ownership, or treat a heading as a tile.
#[test]
fn roll_hover_headings_bottom_bar_scroll_bar_panels_and_outside_supply_none() {
    let (app, view, _) = setup();
    point(&app, &view, 0);
    assert!(app.get_roll_hover_on());
    let heading = shown(&view).layout.heading_rect(0).unwrap();
    let h = in_window(&app, &view, heading.x + 3.0, heading.y + 3.0);
    mouse(&app, h.0, h.1, None);
    assert!(!app.get_roll_hover_on(), "a heading");
    for id in ["RollStage::bottombar", "RollStage::rollbar"] {
        point(&app, &view, 0);
        let r = rect(&app, id).expect("a control over the roll");
        mouse(&app, r.0 + r.2 / 2.0, r.1 + r.3 / 2.0, None);
        assert!(!app.get_roll_hover_on(), "{id}");
    }
    point(&app, &view, 0);
    let (pitch, next) = next_row(&view);
    for menu in [false, true] {
        if menu { crate::photo_menu::show(&app, false); } else { app.set_settings_open(true); }
        flush();
        assert!(!app.get_roll_hover_on(), "a menu or panel takes the pointer without a mouse move");
        app.set_roll_band_y(-pitch);
        view.borrow_mut().frame(&app, Some(Path::new("R")));
        flush();
        assert!(!app.get_roll_hover_on(), "a changed roll stays unhovered behind the popup");
        if menu { app.set_ctx_open(false); } else { app.set_settings_open(false); }
        flush();
        assert!(app.get_roll_hover_on(), "the pointer stays in place when the popup closes");
        assert_eq!(app.get_roll_hover_name(), format!("p{next:06}.jpg"), "the facts follow the changed roll");
        app.set_roll_band_y(0.0);
        view.borrow_mut().frame(&app, Some(Path::new("R")));
        flush();
    }
    point(&app, &view, 0);
    mouse(&app, 1.0, 1.0, None);
    assert!(!app.get_roll_hover_on(), "outside the roll");
    point(&app, &view, 0);
    library(&app, false);
    assert!(!app.get_roll_hover_on(), "a destroyed pointer area clears its owner property");
}

/// Falsifier: refresh on mouse movement alone, dropping the band-y or new-snapshot refresh.
#[test]
fn roll_hover_the_facts_follow_the_roll_under_a_resting_pointer() {
    let (app, view, _) = setup();
    point(&app, &view, 0);
    assert!(app.get_roll_hover_on());
    let (pitch, next) = next_row(&view);
    app.set_roll_band_y(-pitch);
    flush();
    view.borrow_mut().frame(&app, Some(Path::new("R")));
    flush();
    assert_eq!(app.get_roll_hover_name(), format!("p{next:06}.jpg"));
    assert_eq!(app.get_roll_hover_path(), "Event");
}

/// Falsifier: make strings before the photo-identity comparison, or drop the last words when hover ends.
#[test]
fn roll_hover_the_same_photo_reuses_its_strings_and_idle_frames_do_no_hover_work() {
    let (app, view, tree) = setup();
    point(&app, &view, 0);
    assert!(app.get_roll_hover_on());
    let before = crate::library_record::SHOT_BUILDS.with(Cell::get);
    let lists = tree.lists.load(Ordering::SeqCst);
    for _ in 0..10 {
        mouse(&app, 1.0, 1.0, None);
        point(&app, &view, 0);
        view.borrow_mut().frame(&app, Some(Path::new("R")));
        flush();
    }
    assert_eq!(crate::library_record::SHOT_BUILDS.with(Cell::get), before, "same photo needs no new Shot or strings");
    assert_eq!(tree.lists.load(Ordering::SeqCst), lists, "hover never lists a folder");
    let counts = (view.borrow().hover.lookups, view.borrow().hover.words);
    for _ in 0..25 {
        view.borrow_mut().frame(&app, Some(Path::new("R")));
        flush();
    }
    assert_eq!((view.borrow().hover.lookups, view.borrow().hover.words), counts, "still ticks do no hover lookup or word work");
}

/// Falsifier: gate hover on a thumbnail's residency or a live Picture.
#[test]
fn roll_hover_a_tile_without_a_picture_is_hovered() {
    let (app, view, _) = setup();
    assert!(view.borrow().picture().is_none());
    point(&app, &view, 4);
    assert!(app.get_roll_hover_on());
    assert_eq!(app.get_roll_hover_name(), "p000004.jpg");
}

struct Details;
impl Lister for Details {
    fn root(&self, _: &Path) -> RootFacts { RootFacts::default() }
    fn list(&self, path: &Path, _: &[&str], _: &(dyn Fn() -> bool + Sync)) -> io::Result<WalkListing> {
        let leaf = path.file_name().unwrap().to_string_lossy();
        let next = match leaf.as_ref() { "R" => Some("Event"), "Event" => Some("Camera"), "Camera" => Some("100"), _ => None };
        let names: &[&str] = if leaf == "Event" { &["10001_v1_2048", "10002_v1_2048"] } else if leaf == "100" { &["deep"] } else { &[] };
        Ok(WalkListing {
            scan: FolderScan { shots: names.iter().enumerate().map(|(id, name)| Shot {
                id, name: (*name).into(), has_raw: leaf == "Event", has_jpg: true,
                raw: (leaf == "Event").then(|| path.join(format!("{name}.CR3"))),
                jpg: Some(path.join(format!("{name}.jpg"))), kind: SrcKind::Jpeg, cloud_placeholder: false, sniffed: None,
            }).collect(), appledouble: 0, metadata: BTreeMap::new(), enumerate_ms: 0, headers_ms: 0, finish_ms: 0,
                header_reads: 0, readers: 1, changed_sources: HashSet::new() },
            subdirs: next.into_iter().map(|name| SubDir { name: name.into(), link: false, attrs: 0, st_flags: 0, dev: None }).collect(),
            markers: vec![false],
        })
    }
}

/// Falsifier: use only the photo folder name, use absolute paths, omit the slice name, or use an empty number plan.
#[test]
fn roll_hover_path_words_start_at_the_slice_and_the_short_name_uses_the_grids_plan() {
    let app = boot(1280.0, 800.0);
    let view = Rc::new(RefCell::new(RollView::with(&app,
        Box::new(|root, width, size| RollModel::start(Arc::new(Details), root, app_walk_config(), width, size)), None)));
    crate::roll_open::wire(&app, &view, Box::new(|_, _| Ok(true)));
    library(&app, true);
    until(&app, &mut view.borrow_mut(), 3, true);
    let snapshot = shown(&view);
    for (rank, photo) in snapshot.order.photos.iter().enumerate() {
        point(&app, &view, rank);
        assert!(app.get_roll_hover_on());
        let node = &snapshot.folders[&photo.folder];
        if node.path.ends_with("Event") {
            assert_eq!(app.get_roll_hover_path(), "Event");
            assert_eq!(app.get_roll_hover_format(), "R+J");
            assert_eq!(app.get_roll_hover_short_name(), if photo.row == 0 { "10001" } else { "10002" });
        } else {
            assert_eq!(app.get_roll_hover_path(), "Event\\Camera\\100");
        }
    }
}

/// Falsifier: accept a nonzero touch-finger-id as a hovering mouse.
#[test]
fn roll_hover_touch_supplies_no_hover_facts() {
    use i_slint_core::{input::MouseEvent, items::PointerEventButton, lengths::LogicalPoint};
    let (app, view, _) = setup();
    point(&app, &view, 0);
    assert!(app.get_roll_hover_on());
    let t = shown(&view).layout.tile_rect(1).unwrap();
    let (x, y) = in_window(&app, &view, t.x + 3.0, t.y + 3.0);
    let window = i_slint_core::window::WindowInner::from_pub(app.window());
    for event in [
        MouseEvent::Moved { position: LogicalPoint::new(x, y), touch_finger_id: 1 },
        MouseEvent::Pressed { position: LogicalPoint::new(x, y), button: PointerEventButton::Left, click_count: 1, touch_finger_id: 1 },
        MouseEvent::Released { position: LogicalPoint::new(x, y), button: PointerEventButton::Left, click_count: 1, touch_finger_id: 1 },
    ] {
        window.process_mouse_input(event);
        flush();
        assert!(!app.get_roll_hover_on(), "touch does not hover");
    }
    point(&app, &view, 1);
    assert!(app.get_roll_hover_on(), "the mouse works after touch");
}

/// Falsifier: omit the floating heading's actual rectangle from hover eligibility.
#[test]
fn roll_hover_the_floating_heading_masks_the_tile_below_it_and_gives_it_back_when_it_goes() {
    let (app, view, _) = setup();
    let tile = shown(&view).layout.tile_rect(0).unwrap();
    app.set_roll_float(ui::RollFloat { name: "Event".into(), detail: "200 photos".into(),
        x: tile.x.round() as i32, y: (tile.y + TOP_PAD + f64::from(app.get_under_top())).round() as i32,
        w: 500 });
    app.set_roll_float_on(true);
    flush();
    point(&app, &view, 0);
    assert!(!app.get_roll_hover_on());
    app.set_roll_float_on(false);
    flush();
    assert!(app.get_roll_hover_on(), "the stationary pointer sees the tile when the heading goes");
}

/// Falsifier: publish unrounded layout cells rather than the pass's rounded cell at the current scale.
#[test]
fn roll_hover_the_cell_equals_the_pass_at_each_scale_and_after_a_new_layout() {
    for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
        let (app, view, _) = setup();
        app.window().dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: scale });
        app.window().set_size(slint::LogicalSize::new(1280.0, 800.0));
        app.set_roll_band_y(-0.25);
        flush();
        view.borrow_mut().frame(&app, Some(Path::new("R")));
        point(&app, &view, 7);
        let stage = rect(&app, "MainWindow::rollstage").unwrap();
        let old = shown(&view).layout.tile_rect(7).unwrap();
        let at = (old.x + 3.0, old.y + TOP_PAD - view.borrow().pos(&app) + 3.0);
        app.set_roll_tile_w(123.0);
        wait_cell(&app, &mut view.borrow_mut(), 123.0, 81.0);
        flush();
        let snapshot = shown(&view);
        let pos = view.borrow().pos(&app);
        let rank = snapshot.layout.tile_at(at.0, pos - TOP_PAD + at.1).unwrap();
        assert!(app.get_roll_hover_on());
        assert_eq!(app.get_roll_hover_name(), format!("p{rank:06}.jpg"));
        let reach = f64::from(app.get_under_top());
        let cell = crate::roll_picture::snapped_cell(snapshot.layout.tile_rect(rank).unwrap(), pos - TOP_PAD - reach, f64::from(scale));
        let expected = (stage.0 + cell[0] / scale, stage.1 + cell[1] / scale - reach as f32, cell[2] / scale, cell[3] / scale);
        let actual = (app.get_roll_hover_x(), app.get_roll_hover_y(), app.get_roll_hover_w(), app.get_roll_hover_h());
        for (actual, expected) in [actual.0, actual.1, actual.2, actual.3].into_iter().zip([expected.0, expected.1, expected.2, expected.3]) {
            assert!((actual - expected).abs() < 0.0001, "the pass's own logical cell at {scale}: {actual} vs {expected}");
        }
    }
}

/// Falsifier: suppress the tile facts when its order has date headings, or keep the previous Folder path.
#[test]
fn roll_hover_timeline_supplies_literal_tile_facts_with_no_invented_path() {
    use crate::roll_model::{Cut, TimelineLevel};
    let (app, view, _) = setup();
    point(&app, &view, 0);
    assert!(app.get_roll_hover_on());
    let cut = Cut::Timeline(TimelineLevel::AllPhotos);
    RollView::wire_timeline(&app, &view);
    app.invoke_roll_pick_timeline(true);
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        view.borrow_mut().frame(&app, Some(Path::new("R")));
        flush();
        if shown(&view).cut == cut { break; }
        assert!(Instant::now() < end, "the Timeline snapshot arrives");
        std::thread::yield_now();
    }
    assert!(app.get_roll_hover_on(), "a Timeline tile still supplies its facts");
    assert_eq!(app.get_roll_hover_format(), "JPG");
    assert!(!app.get_roll_hover_name().is_empty());
    assert!(!app.get_roll_hover_short_name().is_empty());
    assert_eq!(app.get_roll_hover_path(), "", "a date heading supplies no invented folder path");
}

// ── B3 (18 November 2026): THE HOVERED TILE IS DRAWN (roll.slint's hover layer; the path in the app's tooltip). ──────
// The rows read the window's own elements: the frame (`hoverframe`), the two badges (`hoverformat`, `hovername`) and
// the lift (`hovershade`), and the tooltip's box as its host on the glass registry reports it (`tip_report`, `tip_shown`).

/// An element's place and size in the window, and its drawn opacity.
fn drawn(app: &ui::MainWindow, id: &str) -> ((f32, f32, f32, f32), f32) {
    let e = E::find_by_element_id(app, id).next().unwrap_or_else(|| panic!("{id} is in the window"));
    let (p, s) = (e.absolute_position(), e.size());
    ((p.x, p.y, s.width, s.height), e.computed_opacity())
}
/// The words a badge shows (its one `Text`).
fn badge_text(app: &ui::MainWindow, id: &str) -> String {
    let e = E::find_by_element_id(app, id).next().unwrap_or_else(|| panic!("{id} is in the window"));
    let text = e.query_descendants().match_type_name("Text").find_first().expect("the badge's text");
    text.accessible_label().expect("a Text's words").to_string()
}
fn cell(app: &ui::MainWindow) -> (f32, f32, f32, f32) {
    (app.get_roll_hover_x(), app.get_roll_hover_y(), app.get_roll_hover_w(), app.get_roll_hover_h())
}
fn settle(ms: u64) {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(ms));
    flush();
}
/// A folder path too long to stand on a tile at the usual size beside its file name: shown under the tile instead.
const LONG: &str = "A folder of photos from a long trip";
fn near4(a: (f32, f32, f32, f32), b: (f32, f32, f32, f32)) -> bool {
    [(a.0, b.0), (a.1, b.1), (a.2, b.2), (a.3, b.3)].iter().all(|(x, y)| (x - y).abs() < 0.01)
}

/// Falsifier: nothing drawn for the hover (no `hoverframe` / badges), or the name badge placed from the cell's left.
#[test]
fn roll_hover_draws_the_frame_and_the_format_and_name_badges_on_the_cell() {
    let (app, view, _) = setup();
    point(&app, &view, 1); // (not the current photo, the first: the frame is not drawn there, the row below)
    settle(200);
    let c = cell(&app);
    let (frame, o) = drawn(&app, "RollStage::hoverframe");
    assert!(near4(frame, c), "the frame is the cell: {frame:?} vs {c:?}");
    assert_eq!(o, 1.0, "the frame shows");
    let (format, o) = drawn(&app, "RollStage::hoverformat");
    assert!((format.0 - (c.0 + 4.0)).abs() < 0.01 && (format.1 - (c.1 + 4.0)).abs() < 0.01, "format at (x + 4, y + 4): {format:?}");
    assert_eq!((format.3, o), (16.0, 1.0));
    assert_eq!(badge_text(&app, "RollStage::hoverformat"), "JPG");
    let (name, o) = drawn(&app, "RollStage::hovername");
    assert!((name.0 + name.2 - (c.0 + c.2 - 4.0)).abs() < 0.01, "the name's right edge 4 px in: {name:?} in {c:?}");
    assert!((name.1 + name.3 - (c.1 + c.3 - 4.0)).abs() < 0.01, "the name's bottom 4 px up: {name:?} in {c:?}");
    assert_eq!(o, 1.0);
    assert_eq!(badge_text(&app, "RollStage::hovername"), "p000001.jpg", "the full name while it fits");
    // Tile to tile: the overlay is at the new tile at once (no slide).
    point(&app, &view, 2);
    flush();
    let (frame, _) = drawn(&app, "RollStage::hoverframe");
    assert!(near4(frame, cell(&app)), "at the next tile at once: {frame:?}");
}

/// THE WHITE FRAME IS NOT DRAWN ON THE CURRENT PHOTO (19 November 2026; brief `BRIEF-B3-kind-fixes.md` item 3). The kind
/// is a tile of the grid; the reference is `GridThumb`'s hover-lift frame (grid.slint: opacity 0 while the tile is the
/// current one, "identity states suppress it"), so the pass's blue line stays the keyboard's cue under the pointer.
/// The pointer on the current photo (the roll's first at the start): no frame, the two badges drawn; on another tile
/// the frame. With the pointer resting, a key that moves the current photo onto the hovered tile takes the frame away at
/// once, one that moves it off brings it back at once; leaving the current photo, no frame comes up while the overlay
/// fades out.
///
/// FALSIFIERS: (roll_hover.rs, `hover_current`) `let on = false;` (the frame on the current photo; run red); drop the
/// `hover_current` call from `RollView::key` (roll_view.rs: the frame stays as it was when a key moves the current
/// photo); (roll.slint) `opacity: hovercell.lift;` on `hoverframe`.
#[test]
fn roll_hover_no_white_frame_on_the_current_photo() {
    let (app, view, _) = setup();
    let frame = |app: &ui::MainWindow| drawn(app, "RollStage::hoverframe").1;
    let key = |k: crate::roll_keys::Key| {
        view.borrow_mut().key(&app, k);
        flush();
    };
    point(&app, &view, 0); // the current photo at the start
    settle(200);
    assert!(app.get_roll_hover_on() && app.get_roll_hover_current(), "the pointer on the current photo");
    assert_eq!(frame(&app), 0.0, "no white frame on the current photo");
    for id in ["RollStage::hoverformat", "RollStage::hovername"] {
        assert_eq!(drawn(&app, id).1, 1.0, "{id} stays");
    }
    point(&app, &view, 1);
    flush();
    assert_eq!(frame(&app), 1.0, "the frame on another tile");
    key(crate::roll_keys::Key::Right);
    assert_eq!(frame(&app), 0.0, "the current photo moved onto the hovered tile: no frame, at once");
    key(crate::roll_keys::Key::Right);
    assert_eq!(frame(&app), 1.0, "moved off it: the frame again, at once");
    key(crate::roll_keys::Key::Left);
    assert_eq!(frame(&app), 0.0);
    mouse(&app, 1.0, 1.0, None);
    flush();
    assert!(!app.get_roll_hover_on());
    settle(40);
    assert_eq!(frame(&app), 0.0, "leaving the current photo, no frame comes up while the overlay fades");
}

/// Falsifier: the name badge always shows the full name.
#[test]
fn roll_hover_a_name_too_wide_for_the_cell_shows_the_short_name() {
    let (app, view, _) = setup();
    point(&app, &view, 0);
    settle(200);
    app.set_roll_hover_name("a_long_file_name_from_a_camera_0000000000.jpg".into());
    flush();
    assert_eq!(badge_text(&app, "RollStage::hovername"), "000000", "the short name when the full one is wider than w - 8");
    let ((_, _, w, _), _) = drawn(&app, "RollStage::hovername");
    assert!(w <= app.get_roll_hover_w() - 8.0);
}

/// Falsifier: the overlay kept after the hover ends (its opacities not tied to `roll-hover-on`), or the roll's tooltip
/// text not cleared. The path is on the tile here (it fits: `roll_tip_place_tests.rs`); a path under the tile in the
/// tooltip, then the hover ending, clears it.
#[test]
fn roll_hover_off_leaves_no_frame_badges_or_path_tooltip() {
    let (app, view, _) = setup();
    point(&app, &view, 0);
    settle(200);
    assert_eq!(drawn(&app, "RollStage::hoverpath").1, 1.0, "the path on the tile");
    app.set_roll_hover_path(LONG.into());
    flush();
    assert_eq!(app.global::<ui::Tip>().get_text(), LONG, "a path too long for the tile: under it, in the tooltip");
    mouse(&app, 1.0, 1.0, None);
    flush();
    assert!(!app.get_roll_hover_on());
    settle(400);
    for id in ["RollStage::hoverframe", "RollStage::hoverformat", "RollStage::hovername", "RollStage::hoverpath"] {
        assert_eq!(drawn(&app, id).1, 0.0, "{id} is gone");
    }
    assert_eq!(app.global::<ui::Tip>().get_text(), "", "the roll's tooltip text is gone");
    assert!(!tip_shown(&app));
}

/// Falsifier: `SlotShade` with its inside pieces: "a piece of the lift inside the cell".
#[test]
fn roll_hover_the_lift_draws_nothing_inside_the_cell() {
    let (app, view, _) = setup();
    point(&app, &view, 0);
    settle(200);
    let c = cell(&app);
    let shade = E::find_by_element_id(&app, "RollStage::hovershade").next().expect("the lift");
    let (p, s) = (shade.absolute_position(), shade.size());
    assert!(near4((p.x, p.y, s.width, s.height), c), "the lift is placed on the cell");
    // SlotShade's pieces are clipping rectangles, each holding one shadow caster the size of the cell (cut by its
    // piece, so a caster draws only inside its piece). Every piece that reaches into the cell is a shadow inside it;
    // the casters themselves are the cell's own rectangle and are told apart by that.
    // (Slint makes more than one item of a clipping or shadow-casting rectangle, so the items are not counted one to one.)
    let mut outside = 0;
    for e in shade.query_descendants().find_all() {
        let (p, s) = (e.absolute_position(), e.size());
        let r = (p.x, p.y, s.width, s.height);
        if near4(r, c) { continue; }
        let overlap_w = (r.0 + r.2).min(c.0 + c.2) - r.0.max(c.0);
        let overlap_h = (r.1 + r.3).min(c.1 + c.3) - r.1.max(c.1);
        assert!(overlap_w <= 0.01 || overlap_h <= 0.01, "a piece of the lift inside the cell: {r:?} in {c:?}");
        if r.2 > 0.01 && r.3 > 0.01 { outside += 1; }
    }
    assert!(outside >= 4, "the four bands round the cell are there: {outside}");
    // In the new glass the lift is ONE shadow outside the cell's rounded edge (`SlotShade.to-curve`: it reaches the round
    // corner, where the bands' square clips left none): no band is left, and nothing of it lies inside the cell. Its
    // pixels are the pictures lane's (`stage_look_hover.rs`).
    app.set_glass_on(true);
    flush();
    settle(200);
    let shade = E::find_by_element_id(&app, "RollStage::hovershade").next().expect("the lift");
    let bands = shade.query_descendants().find_all().into_iter().filter(|e| {
        let (p, s) = (e.absolute_position(), e.size());
        !near4((p.x, p.y, s.width, s.height), c) && s.width > 0.01 && s.height > 0.01
    }).count();
    assert_eq!(bands, 0, "the new glass has no band: the one shadow round the cell's curve");
    app.set_glass_on(false);
    flush();
}

/// Falsifier: the tooltip centred on `Tip.cx` (the centred place), the 600 ms delay kept, the roll clearing the tooltip
/// without the ownership test, or an empty path shown. A path too long for the tile (`LONG`): where the path fits it is
/// drawn on the tile instead (`roll_tip_place_tests.rs`).
#[test]
fn roll_hover_the_path_under_the_tile_is_the_tooltip_at_once() {
    let (app, view, _) = setup();
    point(&app, &view, 0);
    app.set_roll_hover_path(LONG.into());
    flush();
    let c = cell(&app);
    let tip = app.global::<ui::Tip>();
    assert_eq!(tip.get_text(), LONG);
    assert!(tip_shown(&app), "shown with the hover, no delay");
    let g = tip_report(&app);
    assert!((g.x - (c.0 + 14.0)).abs() < 0.01, "its left edge at x + 14: {} vs {}", g.x, c.0 + 14.0);
    assert!((g.y - (c.1 + c.3 + 3.0)).abs() < 0.01, "its top at y + h + 3: {} vs {}", g.y, c.1 + c.3 + 3.0);
    // An empty path: no tooltip.
    app.set_roll_hover_path("".into());
    flush();
    assert_eq!(tip.get_text(), "");
    assert!(!tip_shown(&app));
    app.set_roll_hover_path(LONG.into());
    flush();
    assert_eq!(tip.get_text(), LONG);
    // Another owner takes the tooltip; the roll's hover ending does not clear it, and it is drawn its own way.
    tip.set_text("Another control".into());
    tip.set_cx(600.0);
    tip.set_cy(300.0);
    flush();
    mouse(&app, 1.0, 1.0, None);
    flush();
    assert!(!app.get_roll_hover_on());
    assert_eq!(tip.get_text(), "Another control", "the roll never clears another control's tooltip");
    settle(700);
    let g = tip_report(&app);
    assert!((g.x - (600.0 - g.w / 2.0)).abs() < 0.01, "the other tooltip is centred again: {}", g.x);
    assert!((g.y - 300.0).abs() < 0.01, "and its top at its own cy, under its control: {}", g.y);
}

/// Falsifier: the new switch on by default (another control's tooltip left-anchored, or shown with no delay).
#[test]
fn roll_hover_another_controls_tooltip_stands_where_it_stood() {
    let (app, _view, _) = setup();
    let tip = app.global::<ui::Tip>();
    tip.set_text("Settings".into());
    tip.set_cx(600.0);
    tip.set_cy(300.0);
    flush();
    assert!(!tip_shown(&app), "still waiting out the delay");
    settle(300);
    assert!(!tip_shown(&app), "still waiting out the delay");
    settle(500);
    assert!(tip_shown(&app), "shown after the delay");
    let g = tip_report(&app);
    assert!((g.x - (600.0 - g.w / 2.0)).abs() < 0.01, "centred on cx: {}", g.x);
    assert!((g.y - 300.0).abs() < 0.01, "its top at cy: {}", g.y);
}

/// Falsifier: a `TouchArea` in the hover layer mounted over the pointer layer (it takes the press).
#[test]
fn roll_hover_a_press_on_the_hovered_tile_still_reaches_the_pointer_layer() {
    let app = boot(1280.0, 800.0);
    let tree = Tree::new(vec!["Event".into()], 200, None);
    let (view, asked) = wired(&app, &tree, 1);
    library(&app, true);
    until(&app, &mut view.borrow_mut(), 200, true);
    point(&app, &view, 2);
    settle(200);
    assert!(app.get_roll_hover_on());
    assert_eq!(drawn(&app, "RollStage::hoverframe").1, 1.0, "the overlay is drawn over the tile");
    let t = shown(&view).layout.tile_rect(2).unwrap();
    let (x, y) = in_window(&app, &view, t.x + 3.0, t.y + 3.0);
    mouse(&app, x, y, Some(true));
    mouse(&app, x, y, Some(false));
    flush();
    assert_eq!(asked.borrow().len(), 1, "the click reached the roll's pointer layer");
    assert_eq!(asked.borrow()[0].1, 2);
}

/// Falsifiers: index a card as a photo, reuse the previous tile's words, compare
/// photo identity inside a card, or leave the card flag set over empty space.
#[test]
fn b43_card_hover_uses_group_membership_and_clears_tile_words() {
    let (app, view, _) = setup();
    point(&app, &view, 0);
    assert!(!app.get_roll_hover_name().is_empty());
    RollView::wire_timeline(&app, &view);
    app.invoke_roll_pick_timeline(true);
    app.invoke_roll_pick_level(2);
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        view.borrow_mut().frame(&app, Some(Path::new("R")));
        if shown(&view).cards() { break; }
        assert!(Instant::now() < end);
        std::thread::yield_now();
    }
    let snap = shown(&view);
    let group = &snap.card_groups().unwrap().groups[0];
    let current = snap.order.photos[group.ranks.end - 1];
    assert_ne!(Some(current), snap.photo_for_item(0));
    view.borrow_mut().session.as_mut().unwrap().current = Current::Photo(current);
    point(&app, &view, 0);
    assert!(app.get_roll_hover_on() && app.get_roll_hover_card() && app.get_roll_hover_current());
    let card = snap.layout.tile_rect(0).unwrap();
    assert_eq!((app.get_roll_hover_w(), app.get_roll_hover_h()), (card.w as f32, card.h as f32));
    assert!([app.get_roll_hover_format(), app.get_roll_hover_name(), app.get_roll_hover_short_name(),
        app.get_roll_hover_path()].iter().all(|word| word.is_empty()));
    mouse(&app, 1., 1., None);
    assert!(!app.get_roll_hover_on() && !app.get_roll_hover_card());
}

// ── B4 step 7b (19 November 2026): THE POINTER ON A CARD of Months or Years is drawn (roll.slint's hover layer). The
// rows hand the window a card's facts as `roll_hover.rs` does (its rows above prove those facts) and read the drawing.

/// The pointer on a card: the window's facts as `roll_hover.rs` sets them on a card hit (the card's rectangle in window
/// px, empty words), with the cards in view as `roll_headings::show_cards` hands them over.
fn on_card(app: &ui::MainWindow, year: bool, current: bool) -> (f32, f32, f32, f32) {
    let (w, h) = if year { (784.0, 396.0) } else { (388.0, 258.0) };
    let card = ui::RollCard { x: 208.0, y: 90.0, w, h, name: if year { "2026" } else { "September" }.into(), detail: "412 photos".into(), year };
    app.set_roll_cards(slint::ModelRc::new(slint::VecModel::from(vec![card])));
    let origin = rect(app, "MainWindow::rollstage").unwrap();
    let c = (origin.0 + 208.0, origin.1 + 90.0 - app.get_under_top(), w, h);
    app.set_roll_hover_x(c.0);
    app.set_roll_hover_y(c.1);
    app.set_roll_hover_w(c.2);
    app.set_roll_hover_h(c.3);
    app.set_roll_hover_format("".into());
    app.set_roll_hover_name("".into());
    app.set_roll_hover_short_name("".into());
    app.set_roll_hover_path("".into());
    app.set_roll_hover_current(current);
    app.set_roll_hover_card(true);
    app.set_roll_hover_on(true);
    flush();
    c
}
fn off_card(app: &ui::MainWindow) {
    app.set_roll_hover_card(false);
    app.set_roll_hover_on(false);
    flush();
}

/// The pointer on a card, in Months and in Years: the grid's frame and lift on the card's rectangle, at once; no badge
/// box and no path tooltip (the card's words are empty); on the card that holds the current photo no frame, the lift
/// stays; leaving the card the frame fades out and no badge comes up while it does. The corners' tokens hold 4, 6 and
/// 8 px (a tile, a month card, a year card; the rig draws no corner, the pictures lane shows it).
///
/// FALSIFIERS: (roll.slint) `opacity: hovercell.lift;` on `hoverformat` or `hovername` (an empty badge's box on a card);
/// `opacity: hovercell.lift;` on `hoverframe` (the frame on the current card).
#[test]
fn roll_hover_a_card_has_the_frame_and_lift_with_its_corner_and_no_badges_or_tooltip() {
    let app = boot(1280.0, 1000.0);
    library(&app, true);
    for year in [false, true] {
        let c = on_card(&app, year, false);
        settle(200);
        let (frame, o) = drawn(&app, "RollStage::hoverframe");
        assert!(near4(frame, c), "the frame is the card's rectangle: {frame:?} vs {c:?}");
        assert_eq!(o, 1.0, "the frame shows at once");
        let (shade, _) = drawn(&app, "RollStage::hovershade");
        assert!(near4(shade, c), "the lift is placed on the card");
        for id in ["RollStage::hoverformat", "RollStage::hovername", "RollStage::hoverpath"] {
            assert_eq!(drawn(&app, id).1, 0.0, "{id}: no badge box on a card");
        }
        assert_eq!(app.global::<ui::Tip>().get_text(), "", "no path tooltip on a card");
        assert!(!tip_shown(&app));
        off_card(&app);
        settle(40);
        let (_, o) = drawn(&app, "RollStage::hoverframe");
        assert!(o > 0.0 && o < 1.0, "the frame fades out: {o}");
        for id in ["RollStage::hoverformat", "RollStage::hovername", "RollStage::hoverpath"] {
            assert_eq!(drawn(&app, id).1, 0.0, "{id}: no badge comes up while the frame fades");
        }
        settle(400);
        on_card(&app, year, true);
        settle(200);
        assert_eq!(drawn(&app, "RollStage::hoverframe").1, 0.0, "no frame on the card that holds the current photo");
        off_card(&app);
        settle(400);
    }
    let th = app.global::<ui::Theme>();
    assert_eq!((th.get_radius_xs(), th.get_radius_sm(), th.get_radius_ctrl()), (4.0, 6.0, 8.0));
}
