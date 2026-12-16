//! The Review panel over the Library (`roll_review.rs`; stage 5, the interface part 2): the real panel of the window
//! over the real roll, on the menu rows' rig (real generated folders, the production timer's own call each tick). A
//! child module of `roll_menu_tests.rs`. EVERY ROW RUNS THE TIMER OVER SEVERAL FRAMES AND CROSSES THE STATES A PERSON
//! CROSSES (the panel left open, the roll's selection changed under it, Photo to Library and back, a new listing under
//! it); the pointer and the keys are the real ones. Each row names the edit that makes it fail.
use super::*;
use slint::Model;

/// The timed rig with the panel's tab callback as `review_selection.rs` has it (`on_set_filter`: the part the Library reads), the
/// panel's tiles wired and `main.rs`'s printable-key handler.
fn panel_rig(shoots: &[&str], per: usize) -> Rig {
    panel_wired(timed_rig(shoots, per).0)
}
/// The panel's tab callback, its tiles' wiring and `main.rs`'s printable-key handler on a rig.
fn panel_wired(rig: Rig) -> Rig {
    let aw = rig.app.as_weak();
    rig.app.on_set_filter(move |i| { if let Some(a) = aw.upgrade() { a.set_filter_mode(i); } });
    crate::roll_view::wire_review_panel(&rig.app, &rig.view, rig.notices.clone());
    // `main.rs`'s printable-key handler: the open menu first, then the Library's arm (the marks, the Review key).
    let (aw, v, n) = (rig.app.as_weak(), rig.view.clone(), rig.notices.clone());
    rig.app.on_key_typed(move |text, repeat| {
        let Some(app) = aw.upgrade() else { return };
        let Some(&(action, _, _)) = crate::ACTIONS.iter().find(|(_, _, d)| *d == text.as_str()) else { return };
        if crate::support::key_repeat_ignored(action, repeat) { return; }
        if app.invoke_menu_action(action.into(), true) { return; }
        if app.get_library_mounted() {
            if let Some(ask) = MarkAsk::of_action(action) {
                crate::roll_view::mark_key(&app, &v, ask, &n);
            } else if action == "selpanel" {
                app.invoke_toggle_sel_panel();
            }
        }
    });
    rig
}

fn wheel(app: &ui::MainWindow, at: (f32, f32), dy: f32) {
    use i_slint_core::{input::{MouseEvent, TouchPhase}, lengths::LogicalPoint};
    mouse(app, at.0, at.1, None);
    i_slint_core::window::WindowInner::from_pub(app.window()).process_mouse_input(MouseEvent::Wheel {
        position: LogicalPoint::new(at.0, at.1), delta_x: 0.0, delta_y: dy, phase: TouchPhase::Cancelled,
    });
    flush();
}

impl Rig {
    /// The panel's real rows as the window holds them: each tile's place in the list, its photo's name, chosen, flagged.
    fn panel(&self) -> Vec<(i32, String, bool, bool)> {
        let m = self.app.get_lib_sel_rows();
        let tile = |t: ui::FilmItem| (t.idx, t.name.to_string(), t.selected, t.flag);
        (0..m.row_count()).filter_map(|r| m.row_data(r)).flat_map(|row| {
            let b = row.has_b.then(|| tile(row.b.clone()));
            std::iter::once(tile(row.a)).chain(b)
        }).collect()
    }
    /// The panel's tiles on screen (`SelTile` elements), in the window's order.
    fn tiles(&self) -> Vec<E> {
        E::find_by_element_type_name(&self.app, "SelTile").collect()
    }
    fn name(&self, rank: usize) -> String {
        let s = self.shown();
        let k = s.order.photos[rank];
        s.folders[&k.folder].record.name(k.row as usize).to_owned()
    }
    /// How many times the list was made and how many real rows were written again.
    fn review(&self) -> (usize, usize) {
        let v = self.view.borrow();
        (v.review.builds, v.review.writes())
    }
    /// The panel opened (the flag every door sets) on the Selected tab, then left open for `ticks` of the timer.
    fn panel_open(&self, ticks: usize) {
        self.app.set_sel_open(true);
        self.app.invoke_set_filter(5);
        flush();
        self.timer(ticks);
    }
    /// A rank whose tile stands clear of the panel (to the right of it), from `from` on.
    fn clear_of_panel(&self, from: usize) -> usize {
        let s = self.shown();
        (from..s.order.photos.len()).find(|&r| self.middle(r).0 > 560.0 && s.layout.tile_rect(r).is_some_and(|t| t.y < 600.0)).expect("a tile clear of the panel")
    }
}

/// THE FOUNDATION: with the panel open in the Library, the roll's selection is the panel's Selected list, in the roll's
/// order, with the chip's count; it stays as it is while the timer runs (the list is made once, no row is written
/// again); a tile chosen in the roll joins it and a group mark shows on its tiles in the next frame without a new
/// list; the photo view shows its own list and the Library's comes back as it was; a new listing (the Timeline)
/// re-orders it; clearing the selection leaves the Selected tab for the tab before it, with the reference's empty
/// state; closing lets go of the rows.
///
/// FALSIFIER (run red first): `roll_view.rs`, `update_frame`: drop the `review_frame` call (no list: the panel is empty).
#[test]
fn the_panel_over_the_library_lists_the_roll_s_selection_and_follows_it() {
    let rig = panel_rig(&["a", "b", "c"], 6);
    rig.outline(0);
    let (a, b, c) = (rig.clear_of_panel(0), rig.rank_of("b", 4), rig.rank_of("c", 1));
    for r in [c, a, b] { rig.click_with(r, true, false); }
    let mut chosen = vec![a, b, c];
    chosen.sort_unstable();
    assert_eq!(rig.chosen(), chosen);
    rig.panel_open(3);
    assert!(crate::test_rig::find(&rig.app, "MainWindow::selwrap / ReviewPanel::selpanel").first().map(crate::test_rig::rect).is_some(), "the panel is mounted in the Library");
    assert_eq!(rig.tiles().len(), 3, "three tiles are drawn");
    let want: Vec<(i32, String, bool, bool)> = chosen.iter().enumerate().map(|(i, &r)| (i as i32, rig.name(r), true, false)).collect();
    assert_eq!(rig.panel(), want, "the selection in the roll's order");
    // (Three photos of three folders: in the Folder view each folder starts a row of the panel, with a line between.)
    assert_eq!((rig.app.get_rv_count_selected(), rig.app.get_rv_row_count()), (3, 3));
    assert_eq!(rig.app.get_rv_selected_chip_label().as_str(), crate::support::selected_chip_label(3).as_str());
    let made = rig.review();
    rig.timer(8);
    assert_eq!(rig.review(), made, "left open: the list is not made again and no row is written again");
    assert_eq!(rig.tiles().len(), 3);
    // A tile chosen in the roll under the open panel.
    let d = rig.clear_of_panel(a + 1);
    rig.click_with(d, true, false);
    rig.timer(1);
    assert_eq!(rig.tiles().len(), 4, "the newly chosen photo joined the list");
    assert_eq!(rig.app.get_rv_count_selected(), 4);
    // A group mark from the roll's key shows on the tiles in the next frame, without a new list.
    let made = rig.review().0;
    rig.key("p");
    rig.timer(1);
    assert!(rig.panel().iter().all(|t| t.3), "every tile shows the flag: {:?}", rig.panel());
    assert_eq!(rig.review().0, made, "a mark writes rows, it does not make the list again");
    // The photo view: its own (empty) list; back in the Library: the Library's again.
    library(&rig.app, false);
    rig.timer(2);
    assert!(!rig.app.get_rv_lib() && rig.app.get_rv_row_count() == 0 && rig.tiles().is_empty(), "the photo view's panel shows the photo view's list");
    library(&rig.app, true);
    rig.timer(2);
    assert_eq!(rig.tiles().len(), 4, "back in the Library: its list again");
    // A new listing under the open panel: the Timeline's order.
    let before = rig.shown();
    rig.app.invoke_roll_pick_timeline(true);
    let end = Instant::now() + Duration::from_secs(60);
    while Arc::ptr_eq(&rig.shown().content, &before.content) {
        rig.timer(1);
        assert!(Instant::now() < end, "the Timeline never showed");
    }
    rig.timer(2);
    let now = rig.chosen();
    assert_eq!(rig.panel().iter().map(|t| t.1.clone()).collect::<Vec<_>>(), now.iter().map(|&r| rig.name(r)).collect::<Vec<_>>(), "the new listing's order");
    assert!(rig.review().0 > made, "a new listing makes the list again");
    // The selection ends: the Selected tab is left, the reference's empty state shows.
    rig.app.invoke_set_filter(1);
    rig.timer(1);
    rig.app.invoke_set_filter(5);
    rig.timer(1);
    rig.ctrl("d");
    rig.timer(2);
    assert_eq!(rig.app.get_filter_mode(), 1, "the tab a person came from");
    // (Picks: the four photos the group mark flagged above. Before the Library's review list was joined this tab was
    // empty and the row said so.)
    assert_eq!((rig.tiles().len(), rig.app.get_rv_count_selected(), rig.app.get_rv_count_picks()), (4, 0, 4));
    rig.app.set_sel_open(false);
    flush();
    rig.timer(1);
    assert_eq!(rig.app.get_lib_sel_rows().row_count(), 0, "closed: the rows are let go");
}

/// THE WRITER'S CONTRACT ON THE LIBRARY'S LIST (the one test set of `review_rows_tests.rs`, the brief's point 5; the
/// photo view's row is `review_rows_tests::the_writer_s_contract_holds_for_the_photo_view_s_list`): 120 photos of two
/// folders chosen (60 rows, one folder line), the panel's real frame each tick, each contract on a fresh rig: the
/// window's rows, the spacers and the list's height; a row that stays not written again; only a changed tile's row
/// written again; the list shrinking under a view at its end. This row stated the window, the spacers and the wheel
/// for the Library alone before both sources shared the writer.
///
/// FALSIFIERS (run red first): those of the photo view's row. (Dropping the Library's clamp of its held scroll,
/// `review_frame`, leaves contract 4 green: the scroller itself keeps its place inside an extent that shrinks.)
#[test]
fn the_writer_s_contract_holds_for_the_library_s_list() {
    for (name, contract) in crate::review_rows_tests::CONTRACTS {
        let rig = panel_rig(&["a", "b"], 60);
        rig.ctrl("a");
        rig.panel_open(3);
        assert_eq!((rig.app.get_rv_count_selected(), rig.app.get_rv_row_count()), (120, 60), "precondition: 120 photos chosen");
        // Unpinned: the contracts move the panel's own list by the wheel, which pinned over the Library scrolls the
        // Library (drift item 6, the owner's Q22).
        rig.app.set_sel_pin(false);
        flush();
        let grid = rig.tiles()[2].absolute_position();
        let list = LibraryList { at: (grid.x + 60.0, grid.y + 60.0), rig };
        println!("the Library's list: {name}");
        contract(&list);
        list.rig.app.set_sel_open(false);
    }
}

/// The Library's source for the writer's one test set (`review_rows_tests::ListRig`): the panel over the roll's rig.
struct LibraryList {
    rig: Rig,
    /// A point over the panel's tiles, for the wheel.
    at: (f32, f32),
}

impl crate::review_rows_tests::ListRig for LibraryList {
    fn app(&self) -> &ui::MainWindow {
        &self.rig.app
    }
    /// The roll's order in the Folder view: the chosen photos of folder `a` (ranks 0 to 59), then of `b`; the first
    /// row of the second folder stands under a line with 12 px of room each side.
    fn lay(&self) -> crate::review_rows::Lay {
        let chosen = self.rig.chosen();
        let in_a = chosen.iter().filter(|&&rank| rank < 60).count();
        let starts: Vec<usize> = if in_a > 0 && in_a < chosen.len() { vec![0, in_a] } else { vec![0] };
        crate::review_rows::Lay::new(chosen.len(), &starts, 12.0)
    }
    fn view(&self) -> (f32, f32) {
        crate::review_rows::Source::Library.view(&self.rig.app)
    }
    fn family(&self) -> crate::review_rows_tests::Family {
        let a = &self.rig.app;
        crate::review_rows_tests::Family {
            first: a.get_lib_sel_first_row() as usize, real: a.get_lib_sel_rows().row_count(), pad_top: a.get_lib_sel_pad_top(),
            pad_bot: a.get_lib_sel_pad_bot(), content_h: a.get_lib_sel_content_h(), rows: a.get_lib_sel_row_count() as usize,
        }
    }
    fn real_places(&self) -> Vec<usize> {
        self.rig.panel().iter().map(|t| t.0 as usize).collect()
    }
    fn scroll_by(&self, dy: f32) {
        wheel(&self.rig.app, self.at, dy);
        self.rig.timer(2);
    }
    fn writes(&self) -> usize {
        self.rig.review().1
    }
    /// The flag badge of the tile at that place (the tile's own callback, `review-lib-mark`): the roll's outline stays
    /// where it is (the roll's mark key would move it, and the outlined tile is part of two tiles' signatures).
    fn change(&self, place: usize) {
        self.rig.app.invoke_review_lib_mark(place as i32, "flag".into());
        flush();
        self.rig.timer(2);
    }
    fn shrink(&self) {
        let first = self.rig.clear_of_panel(0);
        let second = self.rig.clear_of_panel(first + 1);
        for rank in [first, second] {
            self.rig.click_with(rank, true, false);
        }
        self.rig.timer(2);
    }
}

/// The cost on the owner's library's shape (ignored; `--ignored --nocapture`, `B5R-MEASURE`): 45018 photos in 82
/// folders, all chosen. The list's making (once a change of the selection or the listing), a frame with the panel open
/// and nothing changed, and a frame with the panel closed.
#[test]
#[ignore]
fn measure_the_panel_on_45000_chosen_photos_in_82_folders() {
    let shoots: Vec<String> = (0..82).map(|i| format!("event{i:02}")).collect();
    let rig = Rig::over(&shoots, 549, 1280.0, 1400.0);
    let aw = rig.app.as_weak();
    rig.app.on_set_filter(move |i| { if let Some(a) = aw.upgrade() { a.set_filter_mode(i); } });
    let ms = |a: Instant| a.elapsed().as_secs_f64() * 1e3;
    let frames = |n: usize| { let t = Instant::now(); for _ in 0..n { rig.frame(); } ms(t) / n as f64 };
    let closed = frames(200);
    rig.view.borrow_mut().choose_all(&rig.app);
    let closed_chosen = frames(200);
    rig.app.set_sel_open(true);
    rig.app.invoke_set_filter(5);
    flush();
    let t = Instant::now();
    rig.frame();
    let first = ms(t);
    rig.frame();
    let open = frames(200);
    // The producer alone (the rig's frame also walks the window's whole element tree, which the open panel enlarges).
    let alone = |n: usize| { let t = Instant::now(); for _ in 0..n { rig.view.borrow_mut().review_frame(&rig.app); } ms(t) / n as f64 * 1e3 };
    let alone_open = alone(2000);
    let snapshot = rig.shown();
    let t = Instant::now();
    let ranks = rig.view.borrow().choice().unwrap().ranks(&snapshot);
    let list = ms(t);
    println!("B5R-MEASURE {} photos chosen of {}: the list alone {list:.2} ms; the frame that makes it {first:.2} ms; a frame, panel closed {closed:.4} ms (all chosen {closed_chosen:.4} ms), panel open {open:.4} ms; {} real rows of {}; builds {:?}; the producer alone, panel open and nothing changed: {alone_open:.2} microseconds a frame",
        ranks.len(), snapshot.order.photos.len(), rig.app.get_lib_sel_rows().row_count(), rig.app.get_rv_row_count(), rig.review());
}

// ── P4: the Review tile's menu over the Library ─────────────────────────────────────────────────────────────────────

impl Rig {
    /// The middle of the picture of the panel's `i`-th tile in view, with the pointer moved there (the tile says it is
    /// the hovered one: `want` is its place in the list).
    fn tile_at(&self, i: usize, want: i32) -> (f32, f32) {
        let e = &self.tiles()[i];
        let (p, s) = (e.absolute_position(), e.size());
        let at = (p.x + s.width / 2.0, p.y + s.width / 3.0);
        mouse(&self.app, at.0, at.1, None);
        assert_eq!(self.app.get_lib_sel_hover_idx(), want, "the pointer is on the panel's tile {i}");
        at
    }
}

/// P4, THE TILE'S MENU: a right press on a tile of the panel over the Library opens the Review tile's menu on that
/// tile's photo and the window's timer leaves it open; it has the row "Open in Photo View" (which opens the photo), the
/// rows the Library cannot do are dimmed, a mark row and a mark key reach the menu's photo (not the outlined one) with
/// one Undo, on three chosen the counted row marks all three as one action; a new listing under the open menu marks
/// the right photo; the menu goes when the Library is left, and the photo view's own tile menu has no such row.
///
/// FALSIFIER (run red first): `roll_menu.rs`, `wire`: drop the `on_review_lib_menu` registration (nothing opens).
#[test]
fn a_right_press_on_a_panel_tile_opens_the_review_tile_s_menu_which_stays_open_and_acts_on_its_photo() {
    let rig = panel_rig(&["a", "b"], 6);
    rig.outline(0);
    let x = rig.clear_of_panel(1);
    rig.click_with(x, true, false);
    rig.panel_open(3);
    let at = rig.tile_at(0, 0);
    right(&rig.app, at);
    assert!(rig.app.get_sel_ctx_open() && crate::photo_menu::facts(&rig.app).roll.is_some() && !rig.app.get_ctx_open(), "the Review tile's menu opened on the panel's tile");
    rig.timer(6);
    assert!(rig.app.get_sel_ctx_open(), "it stays open under the window's timer");
    assert_eq!(crate::photo_menu::facts(&rig.app).header.as_str(), rig.stem(x), "its header names the tile's photo");
    assert!(rig.row_enabled("Open in Photo View") && rig.row_enabled("Flag") && rig.row_enabled("Deselect"));
    assert!(!rig.row_enabled("Copy RAW"), "Copy RAW is dimmed over the Library");
    assert!(rig.row_enabled("View EXIF"), "View EXIF opens the photo and is done there");
    rig.press_row("Flag");
    rig.timer(1);
    assert!(!rig.app.get_sel_ctx_open(), "a row closes the menu");
    assert_eq!((rig.bits(x), rig.bits(0)), (8, 0), "the menu's photo is flagged, not the outlined one");
    assert!(rig.panel()[0].3, "its tile shows the flag in the next frame");
    // A mark key with the menu open, after the timer ran.
    right(&rig.app, rig.tile_at(0, 0));
    rig.timer(4);
    rig.key("x");
    assert_eq!((rig.bits(x), rig.bits(0)), (16, 0), "X rejected the menu's photo");
    rig.ctrl("z");
    assert_eq!(rig.bits(x), 8, "one Undo: the reject");
    // "Open in Photo View": the photo's own way into the opening engine.
    right(&rig.app, rig.tile_at(0, 0));
    rig.timer(3);
    rig.press_row("Open in Photo View");
    assert_eq!(*rig.asked.borrow(), vec![x], "the photo was opened");
    assert!(!rig.app.get_sel_ctx_open());
    // Three chosen: the counted row marks all three as ONE action.
    let (y, z) = (rig.clear_of_panel(x + 1), rig.rank_of("b", 5));
    rig.click_with(y, true, false);
    rig.click_with(z, true, false);
    rig.timer(2);
    right(&rig.app, rig.tile_at(1, 1));
    rig.timer(3);
    assert!(crate::photo_menu::facts(&rig.app).plural, "a chosen tile among three: the counted menu");
    rig.press_row(&crate::support::bulk_btn_label("Reject", "Un-reject", 3, true));
    rig.timer(1);
    assert_eq!([rig.bits(x), rig.bits(y), rig.bits(z)], [16, 16, 16], "all three rejected");
    rig.ctrl("z");
    assert_eq!([rig.bits(x), rig.bits(y), rig.bits(z)], [8, 0, 0], "one Undo takes all three back");
    // A new listing under the open menu: the row marks the same photo.
    rig.ctrl("d");
    rig.click_with(y, true, false);
    rig.timer(2);
    rig.app.invoke_set_filter(5); // the Selected tab was left when the selection ended
    rig.timer(2);
    let who = (rig.shown().folders[&rig.shown().order.photos[y].folder].path.clone(), rig.name(y));
    right(&rig.app, rig.tile_at(0, 0));
    let before = rig.shown();
    rig.app.invoke_roll_pick_timeline(true);
    let end = Instant::now() + Duration::from_secs(60);
    while Arc::ptr_eq(&rig.shown().content, &before.content) {
        rig.timer(1);
        assert!(Instant::now() < end, "the Timeline never showed");
    }
    rig.timer(3);
    let was_open = rig.app.get_sel_ctx_open();
    if was_open { rig.press_row("Flag"); }
    let (s, now) = (rig.shown(), rig.chosen()[0]);
    assert_eq!((s.folders[&s.order.photos[now].folder].path.clone(), rig.name(now)), who, "the chosen photo is still that photo");
    let flagged = (0..s.order.photos.len()).filter(|&r| rig.bits(r) & 8 != 0).count();
    assert_eq!(flagged, 1 + usize::from(was_open), "the first photo's flag and at most the menu's photo's");
    assert_eq!(rig.bits(now) & 8 != 0, was_open, "the row marked the menu's own photo, or nothing");
    // The menu goes with the Library; the photo view's own tile menu has no "Open in Photo View".
    right(&rig.app, rig.tile_at(0, 0));
    rig.timer(2);
    assert!(rig.app.get_sel_ctx_open());
    library(&rig.app, false);
    choice::surface_left(&rig.app, true); // `library_bridge.rs`'s frame step, as the view changes
    rig.timer(1);
    assert!(!rig.app.get_sel_ctx_open(), "the Library left: its tile's menu is gone");
    crate::photo_menu::set_facts(&rig.app, |m| m.roll = None); // the photo view's populate
    crate::photo_menu::show(&rig.app, true);
    flush();
    assert!(rig.menu_row("Open in Photo View").is_none() && rig.menu_row("Flag").is_some(), "the photo view's tile menu has no such row");
    rig.app.set_sel_ctx_open(false);
    library(&rig.app, true);
}

// ── P6: the panel's buttons and its XMP switch over the Library ─────────────────────────────────────────────────────

/// P6: the six buttons of the panel and its XMP sync switch are there over the Library; the buttons do nothing when
/// pressed while their switches are off (each behind its one switch; the row turns all of them off first: since the
/// briefs LTURN, LIBEXPORT and LIBFILES the six buttons' switches start on), the XMP switch acts there as in the photo
/// view (the brief ROWXMP: it has no switch of its own); in the photo view every press acts, and a switch turned on
/// lets its button act.
///
/// FALSIFIER (run red first): main_window.slint, the buttons' `enabled`: drop the `(!root.rv-lib || root.review-lib-…)`
/// terms (the presses act over the Library).
#[test]
fn the_panel_s_buttons_are_there_and_inert_over_the_library_and_its_xmp_switch_acts() {
    let rig = panel_rig(&["a", "b"], 6);
    let acts: Rc<Cell<usize>> = Rc::default();
    let n = acts.clone();
    rig.app.on_open_export(move || n.set(n.get() + 1));
    let n = acts.clone();
    rig.app.on_empty_rejected_ask(move || n.set(n.get() + 1));
    let n = acts.clone();
    rig.app.on_apply_rotations_ask(move || n.set(n.get() + 1));
    let n = acts.clone();
    rig.app.on_toggle_xmp_sync(move || n.set(n.get() + 1));
    let n = acts.clone();
    rig.app.on_library_files_ask(move |_| n.set(n.get() + 1));
    // The open folder's counts that light the buttons in the photo view.
    rig.app.set_count_out_col1(3);
    rig.app.set_count_rejects(2);
    rig.app.set_count_bin(1);
    rig.app.set_count_rotated(1);
    // The Library's own rejects (the count its Move rejected reads), and the three file buttons' switches off.
    rig.app.set_lib_count_rejects(2);
    for off in [ui::MainWindow::set_review_lib_copy, ui::MainWindow::set_review_lib_move, ui::MainWindow::set_review_lib_empty] {
        off(&rig.app, false);
    }
    rig.panel_open(3);
    let press_all = |rig: &Rig| -> usize {
        let before = acts.get();
        let mut kinds = 0;
        let buttons: Vec<E> = E::find_by_element_type_name(&rig.app, "ActionBtn").collect();
        assert_eq!(buttons.len(), 6, "the panel's six buttons are drawn");
        for b in buttons {
            rig.app.set_confirm_kind(0);
            b.mock_single_click(PointerEventButton::Left);
            flush();
            rig.timer(1);
            kinds += usize::from(rig.app.get_confirm_kind() != 0);
        }
        rig.app.set_confirm_kind(0);
        crate::test_rig::find(&rig.app, "MainWindow::selwrap / ReviewPanel::xmpta").into_iter().next().expect("the XMP switch's area").mock_single_click(PointerEventButton::Left);
        flush();
        kinds + acts.get() - before
    };
    assert_eq!(press_all(&rig), 1, "over the Library no button acts; the XMP switch does");
    rig.timer(4);
    assert_eq!(press_all(&rig), 1, "nor after the panel was left open");
    rig.app.set_review_lib_move(true);
    flush();
    assert_eq!(press_all(&rig), 2, "one switch on: its button acts, and the XMP switch");
    rig.app.set_review_lib_move(false);
    library(&rig.app, false);
    rig.timer(1);
    assert_eq!(press_all(&rig), 7, "in the photo view every one of them acts, as before");
    library(&rig.app, true);
    rig.timer(2);
    assert_eq!(press_all(&rig), 1, "back over the Library: the buttons inert again, the XMP switch acting");
}

// ── P5: the pin, Escape and Ctrl+A over the Library ─────────────────────────────────────────────────────────────────

impl Rig {
    fn arrow(&self, key: slint::platform::Key) {
        let text: slint::SharedString = key.into();
        self.key(text.as_str());
        self.timer(1);
    }
}

/// P5, THE PIN (the owner, 22 November 2026: "all arrow keys browse the review panel, mouse wheel scrolls the library";
/// "The review panel is similar to a 2-column grid"): with the panel open and its pin on, Right from an outlined photo
/// that is not on the list goes to the nearest list photo after it, Left and Right step along the list, Down and Up
/// move one row of the two-column list (Down from the last full row to the lone last tile), Home and End its ends, a
/// held key keeps stepping, the outline follows and the selection stays; the wheel over the roll scrolls the roll;
/// Enter opens the outlined photo; with the pin off the keys are the roll's. With the panel open Escape leaves the
/// selection alone and Ctrl+A keeps the panel's list. On a long list End and Home bring the tile into the panel's view.
///
/// FALSIFIER (run red first): `roll_view.rs`, `key`: drop the `review_key` call (the arrows walk the roll).
#[test]
fn pinned_the_arrows_step_through_the_panel_s_list_and_the_wheel_scrolls_the_library() {
    let rig = panel_rig(&["a", "b", "c"], 40); // a roll taller than the window, so the wheel has somewhere to go
    rig.outline(0);
    let mut list = Vec::new();
    let mut from = 2;
    while list.len() < 5 {
        let r = rig.clear_of_panel(from);
        rig.click_with(r, true, false);
        list.push(r);
        from = r + 2;
    }
    rig.panel_open(3);
    assert!(rig.app.get_sel_pin(), "the pin is on when the panel opens");
    use slint::platform::Key;
    let steps = [(Key::RightArrow, 0), (Key::RightArrow, 1), (Key::DownArrow, 3), (Key::UpArrow, 1), (Key::End, 4), (Key::Home, 0),
        (Key::LeftArrow, 0), (Key::UpArrow, 0), (Key::DownArrow, 2), (Key::DownArrow, 4), (Key::DownArrow, 4), (Key::LeftArrow, 3), (Key::DownArrow, 4)];
    for (i, (key, place)) in steps.into_iter().enumerate() {
        rig.arrow(key);
        assert_eq!((rig.current(), rig.app.get_lib_cur_idx()), (Some(list[place]), place as i32), "step {i}");
    }
    assert_eq!(rig.chosen(), list, "the selection did not change");
    assert!(rig.asked.borrow().is_empty(), "nothing opened");
    // A held key keeps stepping.
    rig.arrow(Key::Home);
    let held: slint::SharedString = Key::RightArrow.into();
    rig.app.window().dispatch_event(slint::platform::WindowEvent::KeyPressed { text: held.clone() });
    for _ in 0..2 {
        rig.app.window().dispatch_event(slint::platform::WindowEvent::KeyPressRepeated { text: held.clone() });
        flush();
        rig.timer(1);
    }
    rig.app.window().dispatch_event(slint::platform::WindowEvent::KeyReleased { text: held });
    rig.timer(1);
    assert_eq!(rig.current(), Some(list[3]), "one press and two repeats: three steps");
    // The wheel over the roll scrolls the Library, pinned or not; the outline stays.
    let (band, free) = (rig.app.get_roll_band_y(), rig.middle(rig.clear_of_panel(0)));
    wheel(&rig.app, free, -120.0);
    rig.timer(1);
    assert!(rig.app.get_roll_band_y() < band, "the wheel over the roll scrolled the roll");
    assert_eq!(rig.current(), Some(list[3]));
    wheel(&rig.app, free, 4000.0);
    rig.timer(1);
    // Escape with the panel open: the selection stays. Ctrl+A: the panel's list (the selection itself on this tab).
    rig.arrow(Key::Escape);
    assert_eq!(rig.chosen(), list, "Escape leaves the selection while the panel is open");
    rig.ctrl("a");
    rig.timer(1);
    assert_eq!(rig.chosen(), list, "Ctrl+A with the panel open takes the panel's list");
    // Enter is the roll's: it opens the outlined photo.
    rig.arrow(Key::Return);
    assert_eq!(*rig.asked.borrow(), vec![list[3]]);
    // The pin off (a real click on it): the keys are the roll's.
    crate::test_rig::find(&rig.app, "MainWindow::selwrap / ReviewPanel::selpin").into_iter().next().expect("the pin").mock_single_click(PointerEventButton::Left);
    flush();
    assert!(!rig.app.get_sel_pin());
    rig.arrow(Key::RightArrow);
    assert_eq!(rig.current(), Some(list[3] + 1), "unpinned: the roll's next photo");
    // Closed: Escape ends the selection as before.
    rig.app.set_sel_open(false);
    flush();
    rig.timer(1);
    rig.arrow(Key::Escape);
    assert!(rig.chosen().is_empty(), "with the panel closed Escape ends the selection");
}

/// P5, THE WHEEL OVER THE PINNED PANEL (drift item 6, 2 December 2026; the owner, 22 November 2026: "Q22 all arrow keys
/// browse the review panel, mouse wheel scrolls the library"). With the panel pinned over the Library, a person turns the
/// wheel over the panel's tiles, over its header and over its scroll bar: each step scrolls the Library by as much as
/// the same step over the roll, and the panel's own list stays where it is. At the Library's top a step up over the
/// panel moves neither. A click on a tile still goes to its photo (the wheel's layer takes no press), and End (the
/// pin's key) still moves the panel's list. With the pin off the wheel over the tiles scrolls the panel's list again and
/// the Library stays.
///
/// FALSIFIER (main_window.slint, the panel's host): `wheel-to-library: false` (the panel takes the wheel, as in test
/// build 25: the Library does not move; seen red at BASE).
#[test]
fn pinned_the_wheel_over_the_panel_scrolls_the_library_and_the_panel_s_list_stays() {
    let rig = panel_rig(&["a", "b", "c"], 40); // a roll taller than the window, and a list taller than the panel
    rig.outline(0);
    rig.ctrl("a");
    rig.panel_open(3);
    assert!(rig.app.get_sel_pin(), "the pin is on when the panel opens");
    let pos = |rig: &Rig| rig.view.borrow().pos(&rig.app);
    // One step over the roll, for the amount.
    let free = rig.middle(rig.clear_of_panel(0));
    let p0 = pos(&rig);
    wheel(&rig.app, free, -120.0);
    rig.timer(1);
    let step = pos(&rig) - p0;
    assert!(step > 0.0, "premise: a step over the roll scrolls it");
    let tile = rig.tiles()[2].absolute_position();
    let pin = crate::test_rig::find(&rig.app, "MainWindow::selwrap / ReviewPanel::selpin").into_iter().next().expect("the pin").absolute_position();
    let bar = E::find_by_element_type_name(&rig.app, "MiniVBar").map(|e| crate::test_rig::rect(&e)).find(|r| r.0 < 520.0).expect("the panel's scroll bar");
    let list = rig.app.get_lib_sel_vp_y();
    for (at, what) in [((tile.x + 60.0, tile.y + 60.0), "its tiles"), ((250.0, pin.y + 10.0), "its header"), ((bar.0 + bar.2 / 2.0, bar.1 + bar.3 / 2.0), "its scroll bar")] {
        let before = pos(&rig);
        wheel(&rig.app, at, -120.0);
        rig.timer(1);
        assert!((pos(&rig) - before - step).abs() < 0.5, "over {what}: the Library scrolled one step ({before} to {})", pos(&rig));
        assert_eq!(rig.app.get_lib_sel_vp_y(), list, "over {what}: the panel's list stayed");
    }
    // At the Library's top a step up over the panel moves neither.
    wheel(&rig.app, free, 40000.0);
    rig.timer(1);
    assert_eq!(pos(&rig), 0.0, "premise: the Library at its top");
    wheel(&rig.app, (tile.x + 60.0, tile.y + 60.0), 120.0);
    rig.timer(1);
    assert_eq!((pos(&rig), rig.app.get_lib_sel_vp_y()), (0.0, list), "at the top: neither moves");
    // A click on a tile goes to its photo; End moves the panel's list.
    let at = rig.tile_at(3, 3);
    click(&rig.app, at);
    rig.timer(1);
    assert_eq!(rig.current(), Some(3), "a click on a tile went to its photo");
    rig.arrow(slint::platform::Key::End);
    assert!(rig.app.get_lib_sel_vp_y() < list, "End moved the panel's list ({})", rig.app.get_lib_sel_vp_y());
    // The pin off: the wheel over the tiles is the panel's again.
    rig.arrow(slint::platform::Key::Home);
    rig.app.set_sel_pin(false);
    flush();
    let (before, list) = (pos(&rig), rig.app.get_lib_sel_vp_y());
    let tile = rig.tiles()[2].absolute_position();
    wheel(&rig.app, (tile.x + 60.0, tile.y + 60.0), -120.0);
    rig.timer(1);
    assert!(rig.app.get_lib_sel_vp_y() < list, "unpinned: the panel's list scrolled");
    assert_eq!(pos(&rig), before, "unpinned: the Library stayed");
}

/// P5, A MENU OR A DIALOG OVER THE PINNED PANEL HAS THE WHEEL (Codex review 140, finding 7). With the panel pinned over
/// the Library and the Library scrolled a little, a person right-clicks a panel tile and turns the wheel both ways over
/// the tile's menu where it lies over the panel (the menu fits, so its own list takes nothing): the Library does not
/// move, nor does the panel's list, and the menu stays open. Then, with the menu closed and a dialog open (the update
/// prompt), they turn the wheel over the panel's tiles under the dialog's dim: again neither moves. With the dialog
/// closed the same step over the same tiles scrolls the Library (the pin's rule, unchanged).
///
/// FALSIFIERS: `menu_panel.slint`, the panel's `TouchArea` without its `scroll-event` arm (the step passes the menu and
/// the panel's wheel layer gives it to the Library: "over the menu: the Library stayed" fails; seen red at BASE);
/// `modal_host.slint`, the blocker without its `scroll-event` arm ("under the dialog: the Library stayed").
#[test]
fn pinned_a_menu_or_a_dialog_over_the_panel_takes_the_wheel_and_the_library_stays() {
    let rig = panel_rig(&["a", "b", "c"], 40);
    rig.outline(0);
    rig.ctrl("a");
    rig.panel_open(3);
    assert!(rig.app.get_sel_pin(), "the pin is on when the panel opens");
    let pos = |rig: &Rig| rig.view.borrow().pos(&rig.app);
    let free = rig.middle(rig.clear_of_panel(0));
    for _ in 0..2 {
        wheel(&rig.app, free, -120.0);
        rig.timer(1);
    }
    assert!(pos(&rig) > 0.0, "premise: the Library scrolled down from its top, so it can move both ways");
    let bar = E::find_by_element_type_name(&rig.app, "MiniVBar").map(|e| crate::test_rig::rect(&e)).find(|r| r.0 < 520.0).expect("the panel's scroll bar");
    // The menu over the panel.
    let at = rig.tile_at(0, 0);
    right(&rig.app, at);
    rig.timer(1);
    assert!(rig.app.get_sel_ctx_open(), "the Review tile's menu opened");
    let m = crate::test_rig::find(&rig.app, "MainWindow::sctxmenu / MenuPanel::panel").first().map(crate::test_rig::rect).expect("the menu's panel");
    let over = (m.0 + 12.0, m.1 + m.3 / 2.0);
    assert!(over.0 < bar.0, "premise: the point on the menu lies over the panel ({over:?}, the panel's bar at {})", bar.0);
    let (before, list) = (pos(&rig), rig.app.get_lib_sel_vp_y());
    for dy in [-120.0, 120.0, -120.0] {
        wheel(&rig.app, over, dy);
        rig.timer(1);
        assert_eq!(pos(&rig), before, "over the menu: the Library stayed (step {dy})");
        assert_eq!(rig.app.get_lib_sel_vp_y(), list, "over the menu: the panel's list stayed (step {dy})");
    }
    assert!(rig.app.get_sel_ctx_open(), "the menu stays open");
    rig.app.set_sel_ctx_open(false);
    flush();
    rig.timer(1);
    // A dialog over the panel.
    let tile = rig.tiles()[2].absolute_position();
    let on_tiles = (tile.x + 60.0, tile.y + 60.0);
    rig.app.set_update_prompt_open(true);
    flush();
    for dy in [-120.0, 120.0] {
        wheel(&rig.app, on_tiles, dy);
        rig.timer(1);
        assert_eq!(pos(&rig), before, "under the dialog: the Library stayed (step {dy})");
        assert_eq!(rig.app.get_lib_sel_vp_y(), list, "under the dialog: the panel's list stayed (step {dy})");
    }
    rig.app.set_update_prompt_open(false);
    flush();
    // Nothing over the panel: the same step scrolls the Library.
    wheel(&rig.app, on_tiles, -120.0);
    rig.timer(1);
    assert!(pos(&rig) > before, "with nothing over the panel the step scrolls the Library ({before} to {})", pos(&rig));
}

/// P5 on a long list: End and Home bring the outlined photo's tile into the panel's view IN THE FRAME THAT ASKS FOR IT,
/// though that frame also replaces every real row of the window (the list's first eight rows for its last eight).
///
/// FALSIFIERS (each run red first): (1) the same (`key` without the `review_key` call: End goes to the roll's last
/// photo, which here is also the list's, but the panel does not scroll to it). (2) `main_window.slint`, `selflick`:
/// `viewport-height` back to `gridcol.preferred-height` in the Library too. While the handlers of the asking frame
/// run, the new rows and the spacer above them are not built yet, the grid's height is its two pads, and the
/// scroller's own bounds check pulls the request back to the top: the panel stays at 0 with the last rows' tiles
/// far below its view (part A met this and asked again a frame later; part C found the cause).
#[test]
fn pinned_end_and_home_bring_the_tile_into_the_panel_s_view() {
    let rig = panel_rig(&["a", "b"], 60);
    rig.ctrl("a");
    rig.panel_open(3);
    assert_eq!((rig.app.get_lib_sel_first_row(), rig.app.get_lib_sel_scroll_seq()), (0, 0), "the panel stands at its top and nothing has scrolled it yet");
    rig.arrow(slint::platform::Key::End); // the key, then ONE tick of the timer
    assert_eq!(rig.app.get_lib_cur_idx(), 119);
    assert!(rig.app.get_lib_sel_first_row() > 40, "that frame replaced every real row: the window starts at row {}", rig.app.get_lib_sel_first_row());
    assert!(rig.app.get_lib_sel_vp_y() < -5000.0 && rig.app.get_lib_sel_scroll_seq() == 1 && rig.panel().iter().any(|t| t.0 == 119),
        "the panel scrolled to the last tile in the frame that asked: at {} (asked {} as request {})",
        rig.app.get_lib_sel_vp_y(), rig.app.get_lib_sel_scroll_y(), rig.app.get_lib_sel_scroll_seq());
    let last = rig.tiles().into_iter().map(|t| t.absolute_position().y + t.size().height).fold(0.0f32, f32::max);
    let grid = crate::test_rig::find(&rig.app, "MainWindow::selwrap / ReviewPanel::selflick").first().map(crate::test_rig::rect).expect("the panel's scroller");
    assert!((last - (grid.1 + grid.3 - crate::review_rows::SEL_GRID_PAD_BOT)).abs() < 1.0, "the last row stands at the bottom of the view: {last} in {grid:?}");
    rig.timer(3);
    assert_eq!(rig.app.get_lib_sel_scroll_seq(), 1, "left alone, nothing asks again");
    rig.arrow(slint::platform::Key::Home);
    assert_eq!((rig.app.get_lib_cur_idx(), rig.app.get_lib_sel_vp_y(), rig.app.get_lib_sel_scroll_seq()), (0, 0.0, 2), "and back to the first, in one frame");
}

/// THE PANEL OVER THE LIBRARY OPENED AGAIN STANDS AT THE OUTLINED PHOTO, ALSO WHEN A TICK COMES BETWEEN THE OPEN AND
/// THE MAKING OF ITS LIST (Codex review 123, the same cause in its second place). 120 photos in two folders, all chosen,
/// the panel open on Selected at the first photo, then closed; the outline goes to the last photo; the panel opens
/// again and the timer ticks once before Slint makes the panel's list (the list's height is kept from the earlier
/// opening). Then the list is made and the timer goes on: the list stands at the outlined photo, not at its top.
///
/// FALSIFIER (roll_review.rs `review_frame`, seen red: "the list stands at the outlined photo"): the opening scroll takes
/// the kept height as the made list's (`&& live` removed from its condition): the tick asks for the place before the
/// list is made, the list's making takes that request unapplied (`scroller-made`), and the list stays at its top.
#[test]
fn the_panel_over_the_library_opened_again_with_a_tick_before_its_list_is_made_stands_at_the_outlined_photo() {
    let rig = panel_rig(&["a", "b"], 60);
    rig.ctrl("a");
    // Slint makes what is open (every `if` and `for`), as before a picture; the rig's timer alone does not.
    let made = || { crate::test_rig::frame(&rig.app); flush(); };
    rig.outline(0);
    rig.panel_open(1);
    made();
    rig.timer(2);
    assert!(rig.app.get_lib_sel_vp_h() > 0.0 && rig.app.get_lib_sel_vp_y() == 0.0 && rig.panel().len() > 4,
        "premise: open on Selected at the first photo, at the top, with a height and rows");
    rig.app.set_sel_open(false);
    flush();
    made();
    rig.timer(2);
    rig.outline(119);
    assert!(rig.app.get_lib_sel_vp_h() > 0.0, "premise: the list's height is kept from the earlier opening");
    // The key, then the timer's tick before Slint's next pass makes the panel's list.
    rig.app.set_sel_open(true);
    rig.timer(1);
    made();
    assert_eq!(rig.app.get_lib_sel_vp_y(), 0.0, "premise: the list is made anew, at its top");
    for _ in 0..4 {
        rig.timer(1);
        made();
    }
    assert_eq!(rig.app.get_lib_cur_idx(), 119, "premise: the outlined photo is the list's last");
    assert!(rig.app.get_lib_sel_vp_y() < -1000.0 && rig.panel().iter().any(|t| t.0 == 119),
        "the list stands at the outlined photo, well down, its tile among the rows (at {}, rows {:?})",
        rig.app.get_lib_sel_vp_y(), rig.panel().iter().map(|t| t.0).collect::<Vec<_>>());
}

#[test]
fn handoff184_review_opens_at_the_outlined_photo_after_its_marks_arrive() {
    use crate::roll_model::{CountState, ReviewPage};

    let rig = panel_rig(&["a", "b"], 60);
    let shown = rig.shown();
    let page = |rank: usize| {
        let photo = shown.order.photos[rank];
        let listing = &shown.folders[&photo.folder].record;
        rig.view.borrow_mut().session.as_mut().unwrap().model.review_page(ReviewPage {
            folder: photo.folder, listing: listing.listing_read, revision: shown.revision,
            rows: Some((0..60).map(|row| (row, 8)).collect()),
        });
    };
    let settle = |reviewed| {
        let end = Instant::now() + Duration::from_secs(20);
        while rig.app.get_lib_count_reviewed() != reviewed {
            rig.timer(1);
            crate::test_rig::frame(&rig.app);
            flush();
            assert!(Instant::now() < end, "the generated marks never reached Review");
            std::thread::yield_now();
        }
    };

    rig.outline(119);
    rig.app.invoke_set_filter(0);
    rig.app.set_sel_open(true);
    crate::test_rig::frame(&rig.app);
    page(0);
    settle(60);
    rig.timer(2);
    assert_eq!(rig.shown().review_counts.state, CountState::Counting);
    assert_eq!((rig.app.get_lib_cur_idx(), rig.app.get_lib_sel_vp_y()), (-1, 0.0));

    page(119);
    settle(120);
    rig.timer(2);
    assert_eq!(rig.app.get_lib_cur_idx(), 119);
    assert!(rig.app.get_lib_sel_vp_y() < -1000.0 && rig.panel().iter().any(|tile| tile.0 == 119),
        "the opening scroll brings the outlined photo into view when its marks arrive");
}

#[test]
fn handoff184_review_returns_to_the_outlined_photo_after_reopening_in_photo_view() {
    let rig = panel_rig(&["a", "b"], 60);
    let made = || { crate::test_rig::frame(&rig.app); flush(); };
    rig.ctrl("a");
    rig.outline(119);
    rig.app.set_sel_open(true);
    rig.app.invoke_set_filter(5);
    made();
    rig.timer(2);
    assert!(rig.app.get_lib_sel_vp_y() < -1000.0, "Review first opens well down its Library list");

    library(&rig.app, false);
    rig.timer(1);
    rig.app.set_sel_open(false);
    made();
    rig.timer(1);
    rig.app.set_sel_open(true);
    made();
    assert_eq!(rig.app.get_lib_sel_vp_y(), 0.0, "the reopened scroller resets the old viewport");

    library(&rig.app, true);
    made();
    rig.timer(2);
    assert_eq!(rig.app.get_lib_cur_idx(), 119, "the Library still outlines the same photo");
    assert!(rig.app.get_lib_sel_vp_y() < -1000.0 && rig.panel().iter().any(|tile| tile.0 == 119),
        "Review returns to the outlined photo in the newly made list");
}

// ── P3: clicks on a tile of the panel over the Library ──────────────────────────────────────────────────────────────

/// P3, THE CLICKS (the owner, 17 November 2026: "one click jumps to the part of library, and double click opens the
/// photo in photo mode"): one plain click on a tile of the panel takes the outline to its photo and moves the roll
/// just enough to show it (here from the roll's top to its last photo), the selection unchanged, nothing opened, the
/// panel still as it was after the timer ran; a double click opens that photo once; two slow clicks open nothing; the
/// roll's tile under the panel never takes the click.
///
/// FALSIFIER (run red first): `roll_review.rs`, `wire`: drop the four registrations (a click does nothing).
#[test]
fn one_click_on_a_panel_tile_goes_to_its_photo_in_the_roll_and_a_double_click_opens_it() {
    let rig = panel_rig(&["a", "b"], 60);
    rig.outline(0);
    rig.ctrl("a");
    rig.panel_open(3);
    // Unpinned: pinned over the Library the wheel scrolls the Library, over the panel and its jump list too (drift item 6,
    // the owner's Q22); unpinned it scrolls the panel's own list, which this row is about.
    rig.app.set_sel_pin(false);
    flush();
    let first = rig.tiles()[2].absolute_position();
    for _ in 0..80 {
        wheel(&rig.app, (first.x + 60.0, first.y + 60.0), -400.0);
        rig.timer(1);
    }
    let last = rig.tiles().len() - 1;
    let at = rig.tile_at(last, 119);
    assert_eq!(rig.view.borrow().pos(&rig.app), 0.0, "the roll is at its top");
    click(&rig.app, at);
    rig.timer(1);
    assert_eq!(rig.current(), Some(119), "the outline went to the clicked tile's photo");
    assert!(rig.view.borrow().pos(&rig.app) > 0.0, "the roll moved to show it");
    let tile = rig.middle(119);
    assert!(tile.1 > rig.app.get_content_top() && tile.1 < 1400.0 - 64.0, "its tile is in the roll's view: {tile:?}");
    assert_eq!(rig.chosen().len(), 120, "the selection is unchanged");
    assert!(rig.asked.borrow().is_empty(), "one click opens nothing, and the roll's tile under the panel did not take it");
    rig.timer(6);
    assert_eq!((rig.app.get_lib_cur_idx(), rig.panel().last().map(|t| t.0)), (119, Some(119)), "the panel stands as it was");
    // Two slow clicks on another tile: a jump each, nothing opens.
    let at = rig.tile_at(last - 3, 116);
    click(&rig.app, at);
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1500));
    rig.timer(1);
    click(&rig.app, at);
    rig.timer(1);
    assert_eq!(rig.current(), Some(116));
    assert!(rig.asked.borrow().is_empty(), "two slow clicks are two clicks");
    // A double click: the photo opens, once.
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1500));
    let at = rig.tile_at(last - 1, 118);
    click(&rig.app, at);
    click(&rig.app, at);
    rig.timer(1);
    assert_eq!(*rig.asked.borrow(), vec![118], "the double click opened the tile's photo");
    assert_eq!(rig.current(), Some(118), "its first click had gone to it");
    assert_eq!(rig.chosen().len(), 120);
}

/// P3, CHOOSING AND MARKING ON A TILE: a Ctrl click un-chooses the tile's photo (it leaves the Selected list), a Shift
/// click runs from the anchor to the clicked tile IN THE PANEL'S ORDER (the roll's photos between them are not taken);
/// a star of a tile rates that photo (the same star again clears), its corner badges flag and reject it, each one
/// Undo, and the tile shows it in the next frame.
///
/// FALSIFIER (run red first): the same (`wire` without its registrations).
#[test]
fn ctrl_and_shift_clicks_and_the_stars_and_badges_of_a_panel_tile_act_on_its_photo() {
    let rig = panel_rig(&["a", "b", "c"], 6);
    rig.outline(0);
    let mut list = Vec::new();
    let mut from = 1;
    while list.len() < 5 {
        let r = rig.clear_of_panel(from);
        rig.click_with(r, true, false);
        list.push(r);
        from = r + 2;
    }
    rig.panel_open(3);
    // A star, the same star again, the two badges: the photo of tile 0.
    let tile = rig.tiles()[0].clone();
    let (p, s) = (tile.absolute_position(), tile.size());
    let stars: Vec<E> = E::find_by_element_type_name(&rig.app, "Star").filter(|e| {
        let q = e.absolute_position();
        q.x >= p.x && q.x < p.x + s.width && q.y >= p.y && q.y < p.y + s.height
    }).collect();
    assert_eq!(stars.len(), 5, "the tile's five stars");
    stars[2].mock_single_click(PointerEventButton::Left);
    flush();
    rig.timer(1);
    assert_eq!(rig.bits(list[0]) & 7, 3, "the third star rated the tile's photo");
    assert!(rig.said.borrow().is_empty(), "silently, as the reference's tile");
    stars[2].mock_single_click(PointerEventButton::Left);
    flush();
    assert_eq!(rig.bits(list[0]) & 7, 0, "the same star clears");
    assert_eq!(rig.current(), Some(0), "the outline did not move for a star");
    rig.ctrl("z");
    assert_eq!(rig.bits(list[0]) & 7, 3, "one Undo");
    E::find_by_element_id(&rig.app, "SelTile::fbta").next().expect("the flag badge").mock_single_click(PointerEventButton::Left);
    flush();
    rig.timer(1);
    assert_eq!(rig.bits(list[0]), 3 | 8, "the flag badge flagged it");
    assert!(rig.panel()[0].3, "and the tile shows it");
    E::find_by_element_id(&rig.app, "SelTile::rbta").next().expect("the reject badge").mock_single_click(PointerEventButton::Left);
    flush();
    assert_eq!(rig.bits(list[0]), 3 | 16, "the reject badge rejected it");
    assert_eq!(rig.current(), Some(list[0]), "(the Library's Undo of one photo's mark took the outline to it, as on the roll; the badges did not move it)");
    // Shift: from the anchor (the last Ctrl-clicked photo, place 4) to tile 2, in the panel's order.
    let at = rig.tile_at(2, 2);
    hold(&rig.app, slint::platform::Key::Shift, true);
    click(&rig.app, at);
    hold(&rig.app, slint::platform::Key::Shift, false);
    flush();
    rig.timer(2);
    assert_eq!(rig.chosen(), list[2..].to_vec(), "the run is the panel's tiles 2 to 4, not the roll's photos between them");
    // Ctrl: the tile's photo leaves the selection and the list.
    let at = rig.tile_at(0, 0);
    hold(&rig.app, slint::platform::Key::Control, true);
    click(&rig.app, at);
    hold(&rig.app, slint::platform::Key::Control, false);
    flush();
    rig.timer(2);
    assert_eq!(rig.chosen(), list[3..].to_vec(), "Ctrl un-chose the tile's photo");
    assert_eq!(rig.tiles().len(), 2);
    assert!(rig.asked.borrow().is_empty(), "nothing opened");
}

// ── P1: the doors and the title bar's counts ────────────────────────────────────────────────────────────────────────

/// P1, THE DOORS AND THE COUNTS: over the Library the title bar's Picks and Rejects count the whole Library (marks in
/// two folders), the chips and the Review button open the panel there (the button and the Review key land on Selected
/// with a selection, else on Reviewed, and close it again), A/B Compare asks the opening engine for the outlined photo
/// (`roll_view_rows.rs`, wired here as `library_bridge.rs` wires it: nothing switches before that photo lands; the test
/// stops at that request, so no landing and no Compare coming on are seen here), and in the photo view the numbers are
/// the open folder's again.
///
/// FALSIFIERS (run red first): main_window.slint, `toolbar-action`: hold "review", "picks" and "rejects" in the
/// Library again (no door opens the panel); `roll_view_rows.rs`, `wire`: no `on_library_compare` (A/B Compare opens
/// nothing).
#[test]
fn the_title_bar_s_doors_open_the_panel_over_the_library_and_its_counts_are_the_whole_library_s() {
    let rig = panel_rig(&["a", "b"], 6);
    crate::roll_view::wire_view_rows(&rig.app, &rig.view);
    for (rank, key) in [(rig.rank_of("a", 1), "p"), (rig.rank_of("b", 2), "p"), (rig.rank_of("b", 4), "x")] {
        rig.outline(rank);
        rig.key(key);
    }
    let end = Instant::now() + Duration::from_secs(60);
    while (rig.app.get_rv_count_picks(), rig.app.get_rv_count_rejects()) != (2, 1) {
        rig.timer(1);
        std::thread::yield_now();
        assert!(Instant::now() < end, "the Library's counts never came: {:?}", rig.shown().review_counts);
    }
    assert_eq!((rig.app.get_count_picks(), rig.app.get_count_rejects()), (0, 0), "the photo view's own numbers are not touched");
    let bar = |action: &str| { rig.app.invoke_toolbar_action(action.into(), 0.0, 44.0); flush(); rig.timer(2); };
    bar("picks");
    assert!(rig.app.get_sel_open() && crate::test_rig::find(&rig.app, "MainWindow::selwrap / ReviewPanel::selpanel").first().map(crate::test_rig::rect).is_some(), "the Picks chip opened the panel over the Library");
    bar("picks");
    assert!(rig.app.get_sel_open(), "a chip never closes it");
    bar("review");
    assert!(!rig.app.get_sel_open(), "the Review button closes it");
    bar("review");
    assert_eq!((rig.app.get_sel_open(), rig.app.get_filter_mode()), (true, 0), "and opens it on Reviewed with nothing chosen");
    rig.key("s");
    rig.timer(1);
    assert!(!rig.app.get_sel_open(), "the Review key closes it");
    rig.click_with(rig.clear_of_panel(0), true, false);
    rig.timer(1);
    rig.key("s");
    rig.timer(2);
    assert_eq!((rig.app.get_sel_open(), rig.app.get_filter_mode(), rig.tiles().len()), (true, 5, 1), "with a selection the key lands on Selected");
    bar("rejects");
    assert!(rig.app.get_sel_open());
    let outlined = rig.current().expect("an outlined photo");
    rig.asked.borrow_mut().clear();
    bar("compare");
    assert_eq!(*rig.asked.borrow(), [outlined], "A/B Compare opens the outlined photo");
    assert!(!rig.app.get_compare() && rig.app.get_library_mounted(), "nothing switches before that photo lands");
    library(&rig.app, false);
    rig.timer(1);
    assert_eq!((rig.app.get_rv_count_picks(), rig.app.get_rv_count_rejects()), (0, 0), "the photo view: the open folder's numbers");
    library(&rig.app, true);
    rig.timer(1);
    assert_eq!((rig.app.get_rv_count_picks(), rig.app.get_rv_count_rejects()), (2, 1));
}

// ── The caption's folder (the owner's LB3) ──────────────────────────────────────────────────────────────────────────

/// LB3 (the owner, 14 November 2026: "The folder is always shown, smaller and grey"): over the Library every tile of
/// the panel carries its photo's own folder's name, drawn after the number and before the stars, a long name cut
/// inside that room. (The photo view's tiles carry none; this row does not check that side.)
///
/// FALSIFIER (run red first): `roll_review.rs`, `review_frame`: drop the `item.folder` line (no folder in the caption).
#[test]
fn over_the_library_a_panel_tile_s_caption_shows_its_folder_after_the_number() {
    let long = "A folder with a very long name that cannot fit";
    let rig = panel_rig(&["EOS R5 II", long], 6);
    rig.outline(0);
    let (a, b) = (rig.clear_of_panel(1), rig.rank_of("EOS R5 II", 3)); // the long-named folder stands first in the roll
    rig.click_with(a, true, false);
    rig.click_with(b, true, false);
    assert_eq!(rig.chosen().len(), 2, "two photos chosen, one in each folder");
    rig.panel_open(4);
    let rows = rig.app.get_lib_sel_rows();
    assert_eq!((rig.app.get_filter_mode(), rig.app.get_rv_count_selected(), rows.row_count()), (5, 2, 2), "the Selected tab holds both, each folder in its own row (the Folder view's line)");
    let (row, second) = (rows.row_data(0).expect("a row"), rows.row_data(1).expect("the second folder's row"));
    assert_eq!((row.a.folder.as_str(), second.a.folder.as_str()), (long, "EOS R5 II"));
    let label = |text: &str| E::find_by_accessible_label(&rig.app, text).next();
    let short = label("\u{b7} EOS R5 II").expect("the folder is drawn after the number");
    let tiles = rig.tiles();
    let (t, number) = (tiles[1].absolute_position(), E::find_by_accessible_label(&rig.app, second.a.number.as_str())
        .find(|e| e.absolute_position().x >= tiles[1].absolute_position().x - 0.5).expect("the second tile's number"));
    let stars = t.x + tiles[1].size().width - 90.0;
    assert!(short.absolute_position().x >= number.absolute_position().x + number.size().width, "after the number");
    assert!(short.absolute_position().x + short.size().width <= stars + 0.5, "before the stars");
    let cut = label(&format!("\u{b7} {long}")).expect("the long name's text");
    let t0 = tiles[0].absolute_position();
    assert!(cut.absolute_position().x + cut.size().width <= t0.x + tiles[0].size().width - 90.0 + 0.5, "a long name is cut before the stars");
}

// ── Part C: the tabs from the Library's review list, the line between folders, the bound rows ───────────────────────

impl Rig {
    /// The panel's real tiles as the window holds them: each photo's name, stars, flag, reject and folder.
    fn marked(&self) -> Vec<(String, i32, bool, bool, String)> {
        let m = self.app.get_lib_sel_rows();
        let tile = |t: ui::FilmItem| (t.name.to_string(), t.rating, t.flag, t.reject, t.folder.to_string());
        (0..m.row_count()).filter_map(|r| m.row_data(r)).flat_map(|row| {
            let b = row.has_b.then(|| tile(row.b.clone()));
            std::iter::once(tile(row.a)).chain(b)
        }).collect()
    }
    /// The panel's five counts: Reviewed, Picks, Rejects, Rated, Rotated.
    fn counts(&self) -> (i32, i32, i32, i32, i32) {
        let a = &self.app;
        (a.get_rv_count_reviewed(), a.get_rv_count_picks(), a.get_rv_count_rejects(), a.get_rv_count_rated(), a.get_rv_count_rotated())
    }
    /// The six star numbers' counts.
    fn stars(&self) -> Vec<i32> {
        let m = self.app.get_rv_dchip_counts();
        (0..m.row_count()).filter_map(|i| m.row_data(i)).collect()
    }
    /// A real click on the panel's `n`-th tab chip (Reviewed, Picks, Rejects, Rotated, in the panel's order), then a tick.
    fn tab(&self, n: usize, mode: i32) {
        let chips: Vec<E> = E::find_by_element_type_name(&self.app, "OptionChip").collect();
        assert_eq!(chips.len(), 4, "the panel's four tab chips are drawn");
        chips[n].mock_single_click(PointerEventButton::Left);
        flush();
        assert_eq!(self.app.get_filter_mode(), mode, "the chip {n} opened its tab");
        self.timer(1);
    }
    /// The roll's own mark key on the photo of `rank` (the outline put there), then a tick.
    fn mark(&self, rank: usize, key: &str) {
        self.outline(rank);
        self.key(key);
        self.timer(1);
    }
    /// (shoot, row) of the photos the panel's tiles show, from their folder and name.
    fn listed(&self) -> Vec<(String, String)> {
        self.marked().into_iter().map(|t| (t.4, t.0)).collect()
    }
    fn photo(&self, shoot: &str, row: u32) -> (String, String) {
        (shoot.to_owned(), format!("p{row:06}"))
    }
}

/// EVERY TAB OVER THE LIBRARY (the Library's review list): with marks made in three folders by the roll's own keys,
/// the panel opened by the Review key lands on Reviewed and shows every marked photo in the roll's order, each tile with
/// its stars, flag, reject and folder; the five counts and the six star numbers are the whole Library's; a real click
/// on each tab chip lists that tab (Rotated: the reference's empty state); a star number narrows the tab; a mark made
/// on a roll tile under the open panel joins the list in the next frame; the flag badge of a tile on Picks takes the
/// photo off Picks at the next frame (as the reference's tile leaves) and Undo brings it back; the photo view shows its
/// own list and the Library's comes back on the same tab; the Timeline lists the same photos in its order; a double
/// click on a tile of a tab opens that photo.
///
/// FALSIFIER (run red first): `roll_review.rs`, `review_frame`: the tabs' arm answering an empty list (the base: every
/// tab but Selected was empty).
#[test]
fn every_tab_lists_the_library_s_marked_photos_with_its_count_and_follows_a_mark() {
    let rig = panel_rig(&["a", "b", "c"], 6);
    let (a1, a4, b0, b2, c5) = (rig.rank_of("a", 1), rig.rank_of("a", 4), rig.rank_of("b", 0), rig.rank_of("b", 2), rig.rank_of("c", 5));
    for (rank, key) in [(a1, "p"), (b0, "p"), (c5, "p"), (a4, "x"), (b2, "3"), (b0, "5")] { rig.mark(rank, key); }
    assert_eq!((rig.bits(b0), rig.bits(b2), rig.bits(a4)), (8 | 5, 3, 16), "the marks are made");
    rig.outline(0);
    rig.key("s"); // the Review key
    rig.timer(3);
    assert!(rig.app.get_sel_open() && rig.app.get_filter_mode() == 0, "the Review key opened the panel on Reviewed");
    assert_eq!(rig.counts(), (5, 3, 1, 2, 0), "Reviewed, Picks, Rejects, Rated, Rotated over the whole Library");
    assert_eq!(rig.stars(), vec![3, 0, 0, 1, 0, 1], "the star numbers over Reviewed: three unrated, one of three, one of five");
    let p = |shoot: &str, row: u32, rating: i32, flag: bool, reject: bool| (format!("p{row:06}"), rating, flag, reject, shoot.to_owned());
    assert_eq!(rig.marked(), vec![p("a", 1, 0, true, false), p("a", 4, 0, false, true), p("b", 0, 5, true, false), p("b", 2, 3, false, false), p("c", 5, 0, true, false)],
        "Reviewed: every marked photo in the roll's order with its marks and its folder");
    let made = rig.review();
    rig.timer(6);
    assert_eq!(rig.review(), made, "left open: nothing is fetched or written again");
    // The tabs, by their chips.
    rig.tab(1, 1);
    assert_eq!(rig.listed(), vec![rig.photo("a", 1), rig.photo("b", 0), rig.photo("c", 5)], "Picks");
    assert_eq!(rig.stars(), vec![2, 0, 0, 0, 0, 1], "the star numbers over Picks");
    rig.tab(2, 2);
    assert_eq!(rig.listed(), vec![rig.photo("a", 4)], "Rejects");
    rig.tab(3, 4);
    assert!(rig.tiles().is_empty() && rig.app.get_rv_row_count() == 0, "Rotated: nothing, the reference's empty state");
    rig.app.invoke_set_filter(3);
    rig.timer(1);
    assert_eq!(rig.listed(), vec![rig.photo("b", 0), rig.photo("b", 2)], "Rated");
    // A star number narrows the tab: a real click on the 3.
    let digits: Vec<E> = crate::test_rig::find(&rig.app, "MainWindow::selwrap / ReviewPanel::dta");
    assert_eq!(digits.len(), 6, "the six star numbers");
    digits[3].mock_single_click(PointerEventButton::Left);
    flush();
    rig.timer(1);
    assert_eq!((rig.app.get_sel_rating_filter(), rig.listed()), (3, vec![rig.photo("b", 2)]), "Rated, three stars");
    digits[3].mock_single_click(PointerEventButton::Left);
    flush();
    rig.timer(1);
    assert_eq!(rig.listed().len(), 2, "the same number again clears it");
    // A mark made on a roll tile under the open panel: in the list at the next frame.
    rig.tab(1, 1);
    let c2 = rig.rank_of("c", 2);
    rig.mark(c2, "p");
    assert_eq!(rig.listed(), vec![rig.photo("a", 1), rig.photo("b", 0), rig.photo("c", 2), rig.photo("c", 5)], "the new pick joined Picks in its place");
    assert_eq!(rig.counts().1, 4);
    // The flag badge of the first tile: the photo leaves Picks at the next frame, as the reference's tile does.
    let tile = rig.tiles()[0].clone();
    let (q, s) = (tile.absolute_position(), tile.size());
    let badge = E::find_by_element_id(&rig.app, "SelTile::fbta").find(|e| {
        let at = e.absolute_position();
        at.x >= q.x && at.x < q.x + s.width && at.y >= q.y && at.y < q.y + s.height
    }).expect("the first tile's flag badge");
    badge.mock_single_click(PointerEventButton::Left);
    flush();
    rig.timer(1);
    assert_eq!(rig.bits(a1), 0, "the badge took the flag off the tile's photo");
    assert_eq!((rig.listed(), rig.counts().1, rig.app.get_rv_row_count()), (vec![rig.photo("b", 0), rig.photo("c", 2), rig.photo("c", 5)], 3, 2), "and the photo left Picks");
    rig.ctrl("z");
    rig.timer(1);
    assert_eq!(rig.listed().len(), 4, "Undo: it is back");
    // Photo to Library and back with the panel open: each view its own list, the same tab.
    library(&rig.app, false);
    rig.timer(2);
    assert!(rig.tiles().is_empty() && rig.app.get_filter_mode() == 1, "the photo view's panel shows the photo view's (empty) Picks");
    library(&rig.app, true);
    rig.timer(2);
    assert_eq!((rig.listed().len(), rig.counts()), (4, (6, 4, 1, 2, 0)), "back over the Library: its Picks again");
    // A new listing under the open panel: the Timeline, the same photos in its order.
    let before = rig.shown();
    rig.app.invoke_roll_pick_timeline(true);
    let end = Instant::now() + Duration::from_secs(60);
    while Arc::ptr_eq(&rig.shown().content, &before.content) {
        rig.timer(1);
        assert!(Instant::now() < end, "the Timeline never showed");
    }
    rig.timer(2);
    let now = rig.shown();
    let want: Vec<String> = now.review_window(crate::roll_model::ReviewFilter::Picks, None, 0..9).iter().map(|row| rig.name(row.rank)).collect();
    assert_eq!(want.len(), 4);
    assert_eq!(rig.marked().into_iter().map(|t| t.0).collect::<Vec<_>>(), want, "the Timeline's order");
    // A double click on a tile of a tab opens that photo.
    let at = rig.tile_at(1, 1);
    click(&rig.app, at);
    click(&rig.app, at);
    rig.timer(1);
    let opened = now.review_window(crate::roll_model::ReviewFilter::Picks, None, 1..2)[0].rank;
    assert_eq!((rig.current(), rig.asked.borrow().clone()), (Some(opened), vec![opened]), "the outline went to the tile's photo and it was opened once");
}

/// THE LINE BETWEEN FOLDERS (the owner, 17 November 2026: "draw a divider line between folders in folders view, and
/// just one big list in timeline"). Picks in the Folder view with three photos of folder a and two of folder c (none
/// of b): a's photos fill a row and a half, c starts a new row, and ONE rule stands between them on screen: the
/// panel's own rule, as long as the grid, 12 px under a's last tile and 12 px over c's first (ruling Q4a C); none for
/// b, none above the first folder or under the last. The pinned Up from c's row goes to a's lone tile. The Selected tab
/// draws the line too. In the Timeline there is no rule and the five tiles are one list; back in the Folder view the
/// rule is back.
///
/// FALSIFIER (run red first): `roll_review.rs`, `starts`: answer the list's first place alone in the Folder view too
/// (no folder starts a row: no rule, c's first photo beside a's last).
#[test]
fn in_the_folder_view_a_rule_stands_between_two_folders_rows_and_the_timeline_has_none() {
    let rig = panel_rig(&["a", "b", "c"], 5);
    for (shoot, row) in [("a", 0), ("a", 2), ("a", 3), ("c", 1), ("c", 4)] { rig.mark(rig.rank_of(shoot, row), "p"); }
    rig.outline(0);
    rig.app.set_sel_open(true);
    rig.app.invoke_set_filter(1);
    flush();
    rig.timer(3);
    let rules = |rig: &Rig| -> Vec<E> {
        let grid = crate::test_rig::find(&rig.app, "MainWindow::selwrap / ReviewPanel::selflick").first().map(crate::test_rig::rect).expect("the panel's scroller");
        E::find_by_element_type_name(&rig.app, "HRule").filter(|e| {
            let at = e.absolute_position();
            at.y > grid.1 && at.y < grid.1 + grid.3 && at.x >= grid.0 - 0.5 && at.x < grid.0 + grid.2
        }).collect()
    };
    let measure = |rig: &Rig| {
        let tiles = rig.tiles();
        assert_eq!(tiles.len(), 5, "five tiles");
        let top = |i: usize| tiles[i].absolute_position().y;
        let (lines, grid) = (rules(rig), crate::test_rig::find(&rig.app, "MainWindow::selwrap / ReviewPanel::selflick").first().map(crate::test_rig::rect).unwrap());
        assert_eq!(lines.len(), 1, "one rule: between a and c");
        let (line, a_last) = (&lines[0], top(2) + tiles[2].size().height);
        assert!((top(0) - top(1)).abs() < 0.01 && (top(3) - top(4)).abs() < 0.01 && top(2) > top(0) && top(3) > top(2), "a: a row and a half; c: its own row");
        assert!((tiles[2].absolute_position().x - tiles[0].absolute_position().x).abs() < 0.01 && (tiles[3].absolute_position().x - tiles[0].absolute_position().x).abs() < 0.01, "a's lone tile and c's first stand in the first column");
        assert!((line.absolute_position().y - a_last - 12.0).abs() < 0.51, "the rule 12 px under a's last tile: {}", line.absolute_position().y - a_last);
        assert!((top(3) - line.absolute_position().y - 13.0).abs() < 0.51, "c's row 12 px under the 1 px rule: {}", top(3) - line.absolute_position().y);
        assert!((line.size().width - grid.2).abs() < 0.01 && (line.absolute_position().x - grid.0).abs() < 0.01 && (line.size().height - 1.0).abs() < 0.01, "the rule is as long as the grid: {:?} in {grid:?}", line.size());
    };
    assert_eq!(rig.app.get_rv_row_count(), 3);
    measure(&rig);
    rig.timer(4);
    measure(&rig);
    // Pinned, Up from c's second tile goes to a's lone tile (the row above has one tile); Down comes back to c's row.
    rig.app.set_sel_pin(true);
    rig.outline(rig.rank_of("c", 4));
    rig.timer(1);
    assert_eq!(rig.app.get_lib_cur_idx(), 4);
    rig.arrow(slint::platform::Key::UpArrow);
    assert_eq!((rig.app.get_lib_cur_idx(), rig.current()), (2, Some(rig.rank_of("a", 3))), "Up: the row above across the line");
    rig.arrow(slint::platform::Key::DownArrow);
    assert_eq!(rig.app.get_lib_cur_idx(), 3, "Down: c's row, the same column");
    rig.app.set_sel_pin(false);
    // The Selected tab draws the line too: one photo of a and one of c chosen (Ctrl clicks on two roll tiles).
    let (x, y) = (rig.clear_of_panel(0), rig.clear_of_panel(rig.rank_of("c", 0)));
    for rank in [x, y] { rig.click_with(rank, true, false); }
    rig.app.invoke_set_filter(5);
    rig.timer(2);
    assert_eq!(rig.marked().into_iter().map(|t| t.4).collect::<Vec<_>>(), vec!["a".to_owned(), "c".to_owned()], "one chosen photo of a, one of c");
    assert_eq!((rig.tiles().len(), rig.app.get_rv_row_count(), rules(&rig).len()), (2, 2, 1), "Selected: two folders, two rows, one rule");
    rig.app.invoke_set_filter(1);
    rig.timer(1);
    // The Timeline: one list, no rule.
    let before = rig.shown();
    rig.app.invoke_roll_pick_timeline(true);
    let end = Instant::now() + Duration::from_secs(60);
    while Arc::ptr_eq(&rig.shown().content, &before.content) {
        rig.timer(1);
        assert!(Instant::now() < end, "the Timeline never showed");
    }
    rig.timer(2);
    let tiles = rig.tiles();
    assert_eq!((tiles.len(), rig.app.get_rv_row_count(), rules(&rig).len()), (5, 3, 0), "the Timeline: one list of five in three rows, no rule");
    let pitch = tiles[2].absolute_position().y - tiles[0].absolute_position().y;
    assert!((tiles[4].absolute_position().y - tiles[2].absolute_position().y - pitch).abs() < 0.01 && (pitch - crate::review_rows::SEL_ROW_PITCH).abs() < 0.01, "every row at the reference's pitch: {pitch}");
    // Back in the Folder view: the rule is back.
    let before = rig.shown();
    rig.app.invoke_roll_pick_timeline(false);
    let end = Instant::now() + Duration::from_secs(60);
    while Arc::ptr_eq(&rig.shown().content, &before.content) {
        rig.timer(1);
        assert!(Instant::now() < end, "the Folder view never came back");
    }
    rig.timer(2);
    measure(&rig);
}

/// THE BOUND ROWS ARE LET GO WITH THE ROLL (a held row keeps its walk's worker and listing alive): with the panel open
/// on Picks and its tiles held, the Library's folder changes to one of its folders; the old roll's rows are let go at
/// once (before the new roll has shown anything), the panel then lists the new roll's picks, and its tiles act on the
/// new roll's photos. Closing the panel lets go of them too.
///
/// FALSIFIER (run red first): `roll_review.rs`, `Review::release`: keep `bound` (the old roll's rows stay held).
#[test]
fn the_panel_s_bound_rows_are_let_go_when_the_roll_s_folder_changes_and_when_it_closes() {
    let rig = panel_rig(&["a", "b"], 6);
    for (shoot, row) in [("a", 1), ("a", 3), ("b", 2)] { rig.mark(rig.rank_of(shoot, row), "p"); }
    rig.app.set_sel_open(true);
    rig.app.invoke_set_filter(1);
    flush();
    rig.timer(3);
    assert_eq!((rig.tiles().len(), rig.view.borrow().review.held()), (3, 3), "three tiles, three bound rows held");
    // The Library's folder changes under the open panel (the roll's frame is given another root).
    let inner = rig.tree.root.join("a");
    let tick = |rig: &Rig| {
        crate::clipboard::close_stale_context_menus(&rig.app);
        rig.view.borrow_mut().frame(&rig.app, Some(inner.as_path()));
        flush();
    };
    crate::clipboard::close_stale_context_menus(&rig.app);
    rig.view.borrow_mut().frame(&rig.app, Some(inner.as_path()));
    assert_eq!(rig.view.borrow().review.held(), 0, "the old roll's rows are let go in the frame that ended it");
    flush();
    let end = Instant::now() + Duration::from_secs(60);
    while !rig.view.borrow().shown_snapshot().is_some_and(|s| s.order.photos.len() == 6 && s.progress == Progress::Finished) {
        tick(&rig);
        assert!(Instant::now() < end, "the new roll never showed its six photos");
        std::thread::yield_now();
    }
    tick(&rig);
    // (This rig reads no saved marks: the new roll starts unmarked.)
    assert_eq!((rig.tiles().len(), rig.counts().1, rig.view.borrow().review.held()), (0, 0, 0), "the new roll's Picks: nothing yet, nothing held");
    // A pick made in the new roll (a photo the old roll had not marked) joins the panel, and its tile acts on the new
    // roll's photo.
    rig.outline(4);
    rig.key("p");
    tick(&rig);
    assert_eq!((rig.marked().into_iter().map(|t| (t.0, t.2)).collect::<Vec<_>>(), rig.view.borrow().review.held()), (vec![("p000004".to_owned(), true)], 1), "the new roll's pick");
    rig.outline(0);
    let at = rig.tile_at(0, 0);
    click(&rig.app, at);
    click(&rig.app, at);
    tick(&rig);
    assert_eq!((rig.current(), rig.asked.borrow().clone()), (Some(4), vec![4]), "the double click went to and opened the new roll's fifth photo");
    rig.app.set_sel_open(false);
    flush();
    rig.timer(1);
    assert_eq!(rig.view.borrow().review.held(), 0, "closed: no row is held");
}

// ── Part C: the tiles' pictures ─────────────────────────────────────────────────────────────────────────────────────

/// The panel's rig over REAL generated pictures with the roll's picture service (the engine's own readers on one
/// scheduler, a real graphics device, no window): each photo is a flat-coloured JPEG of its own colour, so a tile's
/// picture says which photo it is of. A row may write a file that is no picture. A tick is the timer's check, the
/// roll's frame and the roll's drawing. A row may make a file only in the cloud ([`Pictured::with_cloud`]): the picture
/// service's cloud gate answers so for it (the real gate asks the file system, which a generated file cannot answer
/// so), as the gate answers for a file only in the cloud in the app; the cloud row is `review_jump_tests.rs`'s.
struct Pictured {
    rig: Rig,
    gpu: Gpu,
    _up: Uploader,
}

/// The colour of the photo `i` of the folder `f`.
fn colour_of(f: usize, i: usize) -> [u8; 3] {
    [40 + 90 * f as u8, 30 + 16 * i as u8, 220 - 14 * i as u8]
}

impl Pictured {
    /// `broken`: (folder, photo) whose file is written as bytes that are no picture.
    fn new(gpu: Gpu, shoots: &[&str], per: usize, broken: &[(&str, usize)]) -> Self {
        Self::with_cloud(gpu, shoots, per, broken, &[])
    }
    /// The same, and `cloud`: (folder, photo) whose file the picture service's cloud gate answers as only in the cloud
    /// (`ThumbService::new_gated`; the real gate for every other file).
    fn with_cloud(gpu: Gpu, shoots: &[&str], per: usize, broken: &[(&str, usize)], cloud: &[(&str, usize)]) -> Self {
        let up = uploader(&gpu.0);
        let gear = if cloud.is_empty() { real_gear(&up) } else {
            let only: Vec<PathBuf> = cloud.iter().map(|&(s, n)| PathBuf::from(s).join(format!("p{n:06}.jpg"))).collect();
            let gate: Arc<dyn Fn(&Path) -> bool + Send + Sync> = Arc::new(move |path: &Path| {
                only.iter().any(|tail| path.ends_with(tail)) || falcon_decode::file_is_cloud_placeholder(path)
            });
            Gear {
                stops: Some(up.stops.clone()),
                upload: up.door.clone(),
                service: Arc::new(move |_, output, colour_key| ThumbService::new_gated(DriveScheduler::new(VolumeKind::InternalSsd, 2, 2), output, colour_key, gate.clone())),
                colour: Box::new(|| (Gamut::Srgb, 0)),
                wake: Arc::new(|| {}),
            }
        };
        let names: Vec<String> = shoots.iter().map(|s| s.to_string()).collect();
        let write = |tree: &Real| {
            for (f, shoot) in tree.shoots.iter().enumerate() {
                for i in 0..tree.per {
                    let path = tree.root.join(shoot).join(format!("p{i:06}.jpg"));
                    if broken.iter().any(|&(s, n)| s == shoot && n == i) {
                        fs::write(path, b"this is not a picture").unwrap();
                        continue;
                    }
                    let (w, h) = (600u16, 400u16);
                    let rgb: Vec<u8> = vec![colour_of(f, i); usize::from(w) * usize::from(h)].concat();
                    let mut bytes = Vec::new();
                    jpeg_encoder::Encoder::new(&mut bytes, 92).encode(&rgb, w, h, jpeg_encoder::ColorType::Rgb).unwrap();
                    fs::write(path, bytes).unwrap();
                }
            }
        };
        let rig = panel_wired(timed(menu_wired(Rig::over_with(&names, per, 1280.0, 800.0, Some(gear), &write))).0);
        Self { rig, gpu, _up: up }
    }
    fn tick(&self, n: usize) {
        for _ in 0..n {
            crate::clipboard::close_stale_context_menus(&self.rig.app);
            self.rig.view.borrow_mut().frame(&self.rig.app, Some(self.rig.tree.root.as_path()));
            self.rig.view.borrow_mut().render(&self.rig.app, Some((&self.gpu.0, &self.gpu.1, &self.gpu.2)));
            flush();
        }
    }
    /// Ticks until `done` (thirty seconds at most).
    fn until(&self, what: &str, done: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(30);
        loop {
            self.tick(1);
            if done() { return; }
            assert!(Instant::now() < end, "never: {what}: {:?}", self.states());
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    /// The panel's real tiles as the window holds them.
    fn items(&self) -> Vec<ui::FilmItem> {
        let m = self.rig.app.get_lib_sel_rows();
        (0..m.row_count()).filter_map(|r| m.row_data(r)).flat_map(|row| {
            let b = row.has_b.then(|| row.b.clone());
            std::iter::once(row.a).chain(b)
        }).collect()
    }
    /// Each tile: folder, name, has a picture, the cloud mark, the broken mark.
    fn states(&self) -> Vec<(String, String, bool, bool, bool)> {
        self.items().into_iter().map(|t| (t.folder.to_string(), t.name.to_string(), t.valid, t.cloud, t.failed)).collect()
    }
    /// Every tile has its picture or its mark.
    fn settled(&self) -> bool {
        let items = self.items();
        !items.is_empty() && items.iter().all(|t| t.valid || t.cloud || t.failed)
    }
    /// A tile's picture is its own photo's: the middle pixel is the photo's colour.
    fn shows_its_photo(&self, t: &ui::FilmItem) {
        let f = self.rig.tree.shoots.iter().position(|s| s.as_str() == t.folder.as_str()).expect("the tile's folder");
        let i: usize = t.name.trim_start_matches('p').parse().expect("the photo's number");
        let pixels = t.thumb.to_rgba8().expect("the tile's picture has pixels");
        let (w, h) = (pixels.width() as usize, pixels.height() as usize);
        let at = pixels.as_slice()[(h / 2) * w + w / 2];
        let want = colour_of(f, i);
        assert!([at.r, at.g, at.b].iter().zip(want).all(|(&a, b)| a.abs_diff(b) <= 14), "{}/{}: the picture's middle is {:?} for {want:?}", t.folder, t.name, [at.r, at.g, at.b]);
        assert!(w >= 212 && h >= 141, "{}/{}: the picture covers the tile's 212 by 141: {w} by {h}", t.folder, t.name);
    }
}

/// THE TILES' PICTURES (the roll's picture service, `Picture::panel_thumbs`). With the panel opened on Selected over
/// two folders of real pictures, the service is asked at the tile's device size and every tile in the window gets ITS
/// photo's picture; the file that is no picture keeps the reference's broken mark and no picture. Left open, the service is not asked again and no row is written. A mark on
/// the chosen photos writes the rows again and every tile keeps its picture in that very frame (the same picture). The
/// wheel moves the window: the tiles that stayed keep their pictures in that frame and the new ones get theirs.
/// Closing the panel tells the service it wants none; opened again, and after the photo view and back, the pictures
/// are there again.
///
/// FALSIFIER (run red first): `roll_review.rs`, `review_frame`, the picture step: answer every tile "not there yet"
/// instead of asking the service (the base: every tile stays the well).
#[test]
fn the_panel_s_tiles_show_their_own_photos_pictures_and_keep_them() {
    let Some(gpu) = require_gpu() else { return };
    let p = Pictured::new(gpu, &["a", "b"], 12, &[("a", 3)]);
    let rig = &p.rig;
    rig.ctrl("a");
    rig.app.set_sel_open(true);
    rig.app.invoke_set_filter(5);
    flush();
    p.tick(2);
    assert_eq!(rig.app.get_rv_count_selected(), 24);
    assert_eq!(rig.view.borrow().review.asked_px(), Some([212, 141]), "the service is asked at the tile's device size");
    p.until("every tile in the window has its picture or its mark", || p.settled());
    let check = |p: &Pictured| {
        let items = p.items();
        assert!(items.len() >= 8, "the window's tiles: {}", items.len());
        for t in &items {
            match (t.folder.as_str(), t.name.as_str()) {
                ("a", "p000003") => assert!(t.failed && !t.valid && !t.cloud, "the file that is no picture: the broken mark"),
                _ => {
                    assert!(t.valid && !t.cloud && !t.failed, "{}/{} has its picture", t.folder, t.name);
                    p.shows_its_photo(t);
                }
            }
        }
        items
    };
    let first = check(&p);
    assert!(first.iter().any(|t| t.failed), "the broken file's tile is in the window");
    // Left open: nothing is asked or written again. (The roll's own first reads may still publish: each publication
    // reads the window's rows again and asks the service once more, whose answers are the pictures it holds. So first
    // until the roll is quiet: 25 ticks in a row without a question.)
    let still = Cell::new((rig.view.borrow().review.asks, 0));
    p.until("the roll's first reads are done", || {
        let asks = rig.view.borrow().review.asks;
        still.set(if asks == still.get().0 { (asks, still.get().1 + 1) } else { (asks, 0) });
        still.get().1 >= 25
    });
    check(&p);
    let quiet = { let v = rig.view.borrow(); (v.review.asks, v.review.writes()) };
    p.tick(6);
    assert_eq!({ let v = rig.view.borrow(); (v.review.asks, v.review.writes()) }, quiet, "left open: the service is not asked again and no row is written");
    // A mark on the chosen photos (the group's flag): the rows are written again, every picture stays in that frame.
    rig.key("p");
    p.tick(1);
    let marked = p.items();
    assert!(marked.iter().all(|t| t.flag), "the group mark shows on every tile");
    assert!(rig.view.borrow().review.writes() > quiet.1, "the rows were written again");
    for (was, now) in first.iter().zip(&marked) {
        assert!(was.name == now.name && was.valid == now.valid && (!now.valid || was.thumb == now.thumb), "{}/{} kept its picture through the mark", now.folder, now.name);
    }
    // Unpinned: pinned over the Library the wheel scrolls the Library, over the panel and its jump list too (drift item 6,
    // the owner's Q22); unpinned it scrolls the panel's own list, which this row is about.
    rig.app.set_sel_pin(false);
    flush();
    // The wheel moves the window: the tiles that stayed keep their pictures at once; the new ones get theirs.
    let tile = rig.tiles()[2].absolute_position();
    wheel(&rig.app, (tile.x + 60.0, tile.y + 60.0), -3.0 * crate::review_rows::SEL_ROW_PITCH);
    p.tick(1);
    let moved = p.items();
    assert_ne!(moved.last().map(|t| (t.folder.clone(), t.name.clone())), marked.last().map(|t| (t.folder.clone(), t.name.clone())), "the window moved");
    for now in &moved {
        if let Some(was) = marked.iter().find(|was| was.folder == now.folder && was.name == now.name) {
            assert!(was.valid == now.valid && (!now.valid || was.thumb == now.thumb), "{}/{} stayed in the window and kept its picture", now.folder, now.name);
        }
    }
    p.until("the new tiles' pictures", || p.settled());
    let scrolled = check(&p);
    // Closed: the service is told the panel wants none, and the rows are let go.
    let withdrawn = rig.view.borrow().review.withdrawn;
    rig.app.set_sel_open(false);
    flush();
    p.tick(2);
    assert_eq!((rig.view.borrow().review.withdrawn, rig.app.get_lib_sel_rows().row_count()), (withdrawn + 1, 0), "closed: one empty request");
    // Opened again; then the photo view and back with the panel open.
    rig.app.set_sel_open(true);
    flush();
    p.until("the pictures again after the panel opened again", || p.settled());
    check(&p);
    library(&rig.app, false);
    p.tick(3);
    library(&rig.app, true);
    p.until("the pictures again after the photo view", || p.settled());
    check(&p);
    drop(scrolled);
}

// ── Part C: the large preview under a resting pointer ───────────────────────────────────────────────────────────────

/// THE LARGE PREVIEW OVER THE LIBRARY (the reference's card, the roll's picture: `Picture::panel_hover`). The pointer
/// comes to rest on a tile of the panel: no card at once, the card after the reference's third of a second, beside the
/// panel where the reference's stands, in the photo's shape plus the rim, showing THAT tile's photo, first the tile's
/// own picture and then the larger one; it stays while the pointer rests; on the next tile it is swapped in place; it
/// goes after the pointer left for the roll; a press on the tile hides it and it stays away while the pointer rests
/// there; Escape hides it and nothing else (the panel and the selection stay); leaving the Library takes it down at
/// once; with the switch `review-lib-hover-preview` off there is none.
///
/// FALSIFIER (run red first): `roll_review.rs`, `review_frame`, the preview step: read its gate as shut (the base: no
/// card over the Library).
#[test]
fn the_large_preview_shows_under_a_resting_pointer_over_the_library_and_goes_with_it() {
    let Some(gpu) = require_gpu() else { return };
    let p = Pictured::new(gpu, &["a", "b"], 4, &[]);
    let (rig, app) = (&p.rig, &p.rig.app);
    app.set_hover_to_preview(true);
    rig.ctrl("a");
    app.set_sel_open(true);
    app.invoke_set_filter(5);
    flush();
    p.until("the tiles' pictures", || p.settled());
    let card = || E::find_by_element_type_name(app, "HoverPreview").next();
    let is = |f: usize, i: usize| {
        let Some(pixels) = app.get_sel_preview_img().to_rgba8() else { return false };
        let (w, h) = (pixels.width() as usize, pixels.height() as usize);
        let at = pixels.as_slice()[(h / 2) * w + w / 2];
        [at.r, at.g, at.b].iter().zip(colour_of(f, i)).all(|(&a, b)| a.abs_diff(b) <= 14)
    };
    // The pointer comes to rest on the first tile: nothing at once, the card after a third of a second.
    let rested = Instant::now();
    rig.tile_at(0, 0);
    p.tick(1);
    assert!(!app.get_sel_preview_shown() && card().is_none(), "no card at once");
    p.until("the card", || app.get_sel_preview_shown());
    assert!(rested.elapsed() >= Duration::from_millis(crate::support::HOVER_REST_MS), "after the reference's rest: {:?}", rested.elapsed());
    let c = card().expect("the card is drawn");
    let (at, size) = (c.absolute_position(), c.size());
    assert!((at.x - crate::support::HOVER_CARD_X).abs() <= 0.51, "beside the panel, where the reference's card stands: {}", at.x);
    assert!((size.width - app.get_sel_preview_w()).abs() < 0.01 && ((size.width - 12.0) / (size.height - 12.0) - 1.5).abs() < 0.02, "the photo's shape plus the rim: {size:?}");
    assert!(is(0, 0), "the first tile's photo");
    p.until("the larger picture", || !app.get_sel_preview_loading() && app.get_sel_preview_img().size().width >= 600);
    assert!(is(0, 0), "the larger picture is the same photo");
    // Left there: it stays.
    p.tick(6);
    assert!(app.get_sel_preview_shown() && card().is_some(), "it stays while the pointer rests");
    // To the next tile: swapped in place.
    rig.tile_at(1, 1);
    p.tick(1);
    assert!(app.get_sel_preview_shown(), "the card stays across the gap between two tiles");
    p.until("the second tile's photo", || is(0, 1));
    // The pointer leaves for the roll: gone after the linger.
    mouse(app, 900.0, 500.0, None);
    p.until("the card gone", || !app.get_sel_preview_shown());
    p.tick(1);
    assert!(card().is_none(), "no card is drawn");
    // A press hides it until the pointer moves on.
    let first = rig.tile_at(0, 0);
    p.until("the card again", || app.get_sel_preview_shown());
    click(app, first);
    p.tick(1);
    assert!(!app.get_sel_preview_shown(), "a press on the tile hides the card");
    std::thread::sleep(Duration::from_millis(450));
    p.tick(3);
    assert!(!app.get_sel_preview_shown(), "and it stays away while the pointer rests there");
    // Escape hides it and nothing else.
    rig.tile_at(1, 1);
    p.until("the card on the second tile", || app.get_sel_preview_shown());
    let escape: slint::SharedString = slint::platform::Key::Escape.into();
    rig.key(escape.as_str());
    p.tick(1);
    assert!(!app.get_sel_preview_shown() && app.get_sel_open() && rig.chosen().len() == 8, "Escape hid the card; the panel and the selection stay");
    // The photo view takes it down at once.
    rig.tile_at(0, 0);
    p.until("the card once more", || app.get_sel_preview_shown());
    library(app, false);
    p.tick(1);
    assert!(!app.get_sel_preview_shown(), "the Library left: its card goes with it");
    // The switch off: no card over the Library.
    library(app, true);
    app.set_review_lib_hover_preview(false);
    p.tick(2);
    mouse(app, 900.0, 500.0, None);
    p.tick(1);
    rig.tile_at(0, 0);
    p.tick(1);
    std::thread::sleep(Duration::from_millis(450));
    p.tick(3);
    assert!(!app.get_sel_preview_shown(), "the switch off: no card over the Library");
}

// The photo menu's rows over the Library (the clean-up's step 1.6 (a)): a child here for this file's panel rig.
#[path = "photo_menu_library_tests.rs"]
mod photo_menu_rows;

// The brief LTURN: the Library menus' Rotate rows (the photo menu on a roll tile and the Review tile's menu over the
// Library), on this file's rig.
#[path = "roll_turns_menu_tests.rs"]
mod turns_menu_rows;

// A/B Compare started from the Library (the owner, 27 November 2026): the two Compare rows of both Library menus and the
// compare their open carries to its landing, on this file's rigs.
#[path = "roll_compare_menu_tests.rs"]
mod compare_menu_rows;

// View EXIF on a Review tile's menu over the Library among several chosen photos (the brief ROWOPEN2): a child here for
// this file's panel rig.
#[path = "roll_view_rows_review_tests.rs"]
mod view_rows_review_rows;

// The owner's three picks for the Review panel (24 November 2026: 2C, 3B, 4B): a child here for this file's panel rig.
#[path = "review_picks_tests.rs"]
mod picks;

// The Library's keys and the panel's own clears on Months and Years while the panel is open (the owner, 24 November
// 2026: "All"): a child here for this file's panel rig, beside the picks whose Months steps it reuses.
#[path = "review_keys_tests.rs"]
mod keys;

// The panel's jump list over the Library (24 November 2026: the photo view's jump list with the Library as its source)
// and the cloud mark on its tiles and entries: a child here for this file's panel rig and its pictured rig.
#[path = "review_jump_tests.rs"]
mod jump;
