//! THE REVIEW PANEL'S JUMP LIST OVER THE LIBRARY (24 November 2026; `roll_review.rs`, "The jump list"): the photo
//! view's jump list (`PhotoJump`, the owner's design of 29 October 2026; its rows in `tipgeom_review_tests.rs` are the
//! reference and stay as they are) with the Library's list as its source. The owner's standing rule (19 November 2026):
//! "all elements of the same type should follow the same set of patterns"; the Library's panel (17 November 2026): "draw
//! a divider line between folders in folders view, and just one big list in timeline", so in the Folder view a folder
//! starts a new row and the rows are of unequal pitch.
//!
//! A child module of `roll_review_tests.rs` (its panel rig over real generated folders, the production timer's own call
//! each tick, the real pointer over several frames). Each row names the edit that makes it fail.
use super::*;
use crate::review_rows::{Lay, SEL_GRID_PAD_TOP, SEL_ROW_PITCH};

type Rect = (f32, f32, f32, f32);

/// The rig's list: eight folders of eleven photos, all chosen (88), in 48 rows in the Folder view (each folder six rows,
/// its last of one photo) and in 44 in one list.
const PER: usize = 11;
const PHOTOS: usize = 8 * PER;
const ROWS: usize = 8 * PER.div_ceil(2);

/// The panel open on Selected in the Folder view over the rig's list: each folder starts a row and its last row holds
/// one photo, so the rows are of unequal pitch (seven folder lines above seven rows), more rows than the tallest tier
/// the rig's window gives has entries.
fn folders_rig() -> Rig {
    let rig = panel_rig(&["a", "b", "c", "d", "e", "f", "g", "h"], PER);
    rig.ctrl("a");
    rig.panel_open(3);
    assert_eq!((rig.app.get_rv_count_selected() as usize, rig.app.get_rv_row_count() as usize), (PHOTOS, ROWS), "precondition: the chosen photos in their rows");
    rig
}

/// That list as the panel lays it (`review_rows::Lay`: each folder a run, the panel's 12 px round a folder line).
fn folders_lay() -> Lay {
    Lay::new(PHOTOS, &(0..8).map(|f| PER * f).collect::<Vec<_>>(), 12.0)
}

/// Where a row's share of the list starts: the place a jump puts at the panel's top.
fn band(lay: &Lay, r: usize) -> f32 {
    lay.tile_top(r) - SEL_GRID_PAD_TOP - if lay.line(r) { lay.extra() } else { 0.0 }
}

/// The label an entry of row `r` shows: its real places in the list of `n` photos.
fn label_of(lay: &Lay, r: usize, n: usize) -> String {
    match lay.places(r) {
        (p, 2) => format!("photos {}–{} of {n}", p + 1, p + 2),
        (p, _) => format!("photo {} of {n}", p + 1),
    }
}

/// The current entry by the scroll alone, as the photo view's rule has it over the real places: the last at the bottom,
/// else the entry whose stretch holds the row at the top (row t is entry round(t × (m − 1) / (rows − 1))'s, halves up,
/// or entry t when every row is an entry).
fn current_of(lay: &Lay, m: usize, vp: f32, view_h: f32) -> usize {
    if vp <= view_h - lay.content_h() + 0.5 {
        return m - 1;
    }
    let (t, rows) = (lay.row_at(-vp + 0.5), lay.rows());
    if rows <= m { t.min(m - 1) } else { (2 * t * (m - 1) + rows - 1) / (2 * (rows - 1)) }
}

impl Rig {
    /// The panel's scroll bar (the `MiniVBar` beside the panel's grid).
    fn panel_bar(&self) -> Rect {
        let panel = crate::test_rig::find(&self.app, "MainWindow::selwrap / ReviewPanel::selpanel").first().map(crate::test_rig::rect).expect("the panel");
        E::find_by_element_type_name(&self.app, "MiniVBar").map(|e| crate::test_rig::rect(&e))
            .find(|b| b.0 > panel.0 && b.0 < panel.0 + panel.2 + 20.0).expect("the panel's scroll bar")
    }
    /// The pointer rests 9 px left of the bar's band for 340 ms, the way a person opens the list; the timer runs.
    fn jump_open(&self) {
        let bar = self.panel_bar();
        let at = (bar.0 - 9.0, bar.1 + bar.3 / 2.0);
        mouse(&self.app, at.0, at.1, None);
        self.timer(1);
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(340));
        mouse(&self.app, at.0, at.1, None);
        self.timer(1);
        assert!(self.jump_card().is_some(), "the jump list opened beside the panel's scroll bar");
    }
    /// The pointer leaves for the roll and rests there: the list closes.
    fn jump_leave(&self) {
        mouse(&self.app, 900.0, 400.0, None);
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(200));
        mouse(&self.app, 900.0, 400.0, None);
        self.timer(1);
        assert!(self.jump_card().is_none(), "the jump list closed");
    }
    fn jump_card(&self) -> Option<Rect> {
        E::find_by_element_id(&self.app, "PhotoJump::card").next().map(|e| crate::test_rig::rect(&e))
    }
    /// The entries' rects, top to bottom.
    fn jump_entries(&self) -> Vec<Rect> {
        let mut v: Vec<Rect> = E::find_by_element_id(&self.app, "PhotoJump::entry").map(|e| crate::test_rig::rect(&e)).collect();
        v.sort_by(|a, b| a.1.total_cmp(&b.1));
        v
    }
    /// Which entry the current entry's accent plate stands on.
    fn jump_plate(&self) -> Option<usize> {
        let p = E::find_by_element_id(&self.app, "PhotoJump::plate").next()?;
        let cy = p.absolute_position().y + p.size().height / 2.0;
        self.jump_entries().iter().position(|e| cy > e.1 && cy < e.1 + e.3)
    }
    /// The words of the label beside the entry under the pointer.
    fn jump_label(&self) -> Option<String> {
        E::find_by_element_id(&self.app, "PhotoJump::poslab").next().and_then(|e| e.accessible_label()).map(|s| s.to_string())
    }
    /// The pointer on `at`, then the timer.
    fn point(&self, at: (f32, f32)) {
        mouse(&self.app, at.0, at.1, None);
        self.timer(1);
    }
}

/// The middle of each entry as the list stands unzoomed (the frame the pointer is measured against: a zoom moves what is
/// drawn, never where an entry is taken from).
fn centres(entries: &[Rect]) -> Vec<(f32, f32)> {
    entries.iter().map(|e| (e.0 + 12.0, e.1 + e.3 / 2.0)).collect()
}

/// **OVER THE LIBRARY'S FOLDER VIEW THE JUMP LIST OPENS AS IN THE PHOTO VIEW, ITS ENTRIES ARE THE PANEL'S SAMPLED ROWS
/// AND EACH NAMES ITS ROW'S REAL PHOTOS ("photo a of n" FOR A ROW OF ONE); A PRESS PUTS THE ROW'S REAL PLACE AT THE
/// PANEL'S TOP AND MOVES THE PANEL ONLY, NEVER THE ROLL; THE CURRENT ENTRY FOLLOWS THE SCROLL OVER THE REAL PLACES.**
/// Eight folders of eleven photos: every folder's last row holds one photo and a folder line's room stands above each
/// folder's first row, so an equal pitch of two photos a row puts every later row's place and number off.
///
/// FALSIFIERS (run red first): BASE (the list stays shut over the Library: `caps.jump-list` false). Then, each alone:
/// drop `jump-lines` from `jr-top` (review_panel.slint) and the press rows redden; drop `jump-singles` from `PhotoJump`'s
/// label and the label rows redden; drop `jump-from-lines` from `jr-from` and the wheel's current-entry row reddens.
#[test]
fn over_the_library_s_folder_view_the_jump_list_jumps_to_its_rows_real_places_and_names_their_real_photos() {
    let rig = folders_rig();
    let lay = folders_lay();
    rig.jump_open();
    let e0 = rig.jump_entries();
    let (m, at) = (e0.len(), centres(&e0));
    assert!((12..ROWS).contains(&m), "precondition: the rows are sampled for the panel's tier ({m} entries)");
    let picks = crate::support::jump_rows(ROWS, m);
    assert_eq!(rig.jump_plate(), Some(0), "at the top: the first entry");
    // Each entry names its row's real photos.
    let mut ones = 0;
    for (i, &r) in picks.iter().enumerate() {
        rig.point(at[i]);
        let want = label_of(&lay, r, PHOTOS);
        ones += usize::from(want.starts_with("photo "));
        assert_eq!(rig.jump_label().as_deref(), Some(want.as_str()), "entry {i}, row {r}: its real photos");
    }
    assert!(ones >= 2, "precondition: rows of one photo among the entries");
    // A press puts the row's real place at the panel's top (a row near the end stops at the bottom); the roll stays.
    let (view_h, roll) = (rig.app.get_lib_sel_vp_h(), rig.app.get_roll_band_y());
    let travel = lay.content_h() - view_h;
    for i in [m / 2, m / 2 + 1, 2] {
        let r = picks[i];
        assert!((band(&lay, r) - r as f32 * SEL_ROW_PITCH).abs() > 10.0 || r < 12, "precondition: row {r}'s place is off an equal pitch");
        click(&rig.app, at[i]);
        rig.point(at[i]);
        let want = -band(&lay, r).min(travel);
        assert!((rig.app.get_lib_sel_vp_y() - want).abs() < 0.5, "entry {i}: row {r} at its real place ({} vs {want})", rig.app.get_lib_sel_vp_y());
        assert_eq!(rig.jump_plate(), Some(i), "the plate on the entry the jump went to");
    }
    assert_eq!(rig.app.get_roll_band_y(), roll, "a press scrolls the panel, never the roll");
    // Unpinned: pinned over the Library the wheel scrolls the Library, over the panel and its jump list too (drift item 6,
    // the owner's Q22); unpinned it scrolls the panel's own list, which this row is about.
    rig.app.set_sel_pin(false);
    flush();
    // The wheel over the list, 40 px a notch from the top to the bottom: at each notch the plate is the entry whose
    // stretch holds the row at the top, over the real places.
    click(&rig.app, at[0]);
    rig.point(at[0]);
    let mut off_equal = 0;
    for notch in 0.. {
        mouse(&rig.app, at[0].0, at[0].1, None);
        wheel(&rig.app, at[0], -40.0);
        rig.timer(1);
        let vp = rig.app.get_lib_sel_vp_y();
        let want = current_of(&lay, m, vp, view_h);
        assert_eq!(rig.jump_plate(), Some(want), "notch {notch}: the scroll at {vp}");
        // What an equal pitch would have called it (the rows' count over the list's height).
        let t = (((-vp + 0.5) / (lay.content_h() / ROWS as f32)).floor().max(0.0) as usize).min(ROWS - 1);
        off_equal += usize::from(vp > view_h - lay.content_h() + 0.5 && (2 * t * (m - 1) + ROWS - 1) / (2 * (ROWS - 1)) != want);
        if vp <= -travel + 0.01 { break; }
        assert!(notch < 400, "the wheel never reached the bottom");
    }
    assert!(off_equal > 0, "precondition: some notch's current entry differs from an equal pitch's");
    assert_eq!(rig.jump_plate(), Some(m - 1), "at the bottom: the last entry");
    assert_eq!(rig.app.get_roll_band_y(), roll, "the wheel over the list scrolls the panel, never the roll");
}

/// **IN THE TIMELINE (ONE LIST OF EQUAL ROWS) THE JUMP LIST'S PLACES AND NUMBERS ARE THE EQUAL PITCH'S: A PRESS PUTS ROW r
/// AT r × PITCH AND ITS LABEL NAMES PHOTOS 2r + 1 AND 2r + 2; THE PLATE FOLLOWS THE SCROLL.**
///
/// FALSIFIER (run red first): BASE (the list stays shut over the Library).
#[test]
fn in_the_timeline_the_jump_list_over_the_library_has_the_equal_pitch_s_places_and_numbers() {
    let rig = folders_rig();
    let before = rig.shown();
    rig.app.invoke_roll_pick_timeline(true);
    let end = Instant::now() + Duration::from_secs(60);
    while Arc::ptr_eq(&rig.shown().content, &before.content) {
        rig.timer(1);
        assert!(Instant::now() < end, "the Timeline never showed");
    }
    rig.timer(2);
    assert_eq!(rig.app.get_rv_row_count() as usize, PHOTOS / 2, "precondition: the Timeline, one list of equal rows");
    let lay = Lay::one_run(PHOTOS);
    rig.jump_open();
    let e0 = rig.jump_entries();
    let (m, at) = (e0.len(), centres(&e0));
    let picks = crate::support::jump_rows(PHOTOS / 2, m);
    let (view_h, roll) = (rig.app.get_lib_sel_vp_h(), rig.app.get_roll_band_y());
    for i in [1, m / 2, m - 2] {
        let r = picks[i];
        rig.point(at[i]);
        assert_eq!(rig.jump_label(), Some(format!("photos {}–{} of {PHOTOS}", 2 * r + 1, 2 * r + 2)), "entry {i}, row {r}");
        click(&rig.app, at[i]);
        rig.point(at[i]);
        let want = -(r as f32 * SEL_ROW_PITCH).min(lay.content_h() - view_h);
        assert!((rig.app.get_lib_sel_vp_y() - want).abs() < 0.5, "entry {i}: row {r} at r × pitch ({} vs {want})", rig.app.get_lib_sel_vp_y());
        assert_eq!(rig.jump_plate(), Some(i));
    }
    // Unpinned: pinned over the Library the wheel scrolls the Library, over the panel and its jump list too (drift item 6,
    // the owner's Q22); unpinned it scrolls the panel's own list, which this row is about.
    rig.app.set_sel_pin(false);
    flush();
    for _ in 0..6 { wheel(&rig.app, at[0], 120.0); }
    rig.point(at[0]);
    let vp = rig.app.get_lib_sel_vp_y();
    assert_eq!(rig.jump_plate(), Some(current_of(&lay, m, vp, view_h)), "after the wheel: the entry whose stretch holds the top row ({vp})");
    assert_eq!(rig.app.get_roll_band_y(), roll, "the roll stays");
}

/// **EACH VIEW KEEPS ITS OWN JUMP LIST: WITH THE LIBRARY'S LIST OPEN THE PHOTO VIEW'S LIST IS SHUT (ITS PRODUCER, WHICH
/// KEEPS RUNNING BEHIND THE LIBRARY, ASKS NOTHING FOR ITS ENTRIES) AND ITS ROWS AND FOCUS ARE NOT TOUCHED; THE LIBRARY'S
/// LARGE PREVIEW IS OFF WHILE ITS OWN LIST IS OPEN; AFTER THE PHOTO VIEW AND BACK THE LIBRARY'S LIST HOLDS THE SAME
/// ENTRIES.**
///
/// FALSIFIER (run red first): BASE (the list stays shut over the Library). Then: write `jump-opened` into
/// `review-jump-open` in both views (the host's mount) and the shut row reddens.
#[test]
fn each_view_keeps_its_own_jump_list() {
    use slint::Model;
    let rig = folders_rig();
    rig.app.set_hover_to_preview(true);
    rig.timer(1);
    assert!(rig.app.get_lib_hover_preview_live(), "precondition: the Library's large preview is live");
    // The photo view's list as its producer left it.
    rig.app.set_review_jump_rows(slint::ModelRc::new(slint::VecModel::from(vec![0, 3, 7])));
    rig.app.set_review_jump_focus(2);
    let photo_rows = |rig: &Rig| rig.app.get_review_jump_rows().iter().collect::<Vec<i32>>();
    rig.jump_open();
    assert!(!rig.app.get_review_jump_open(), "the Library's list open: the photo view's list is shut");
    assert!(!rig.app.get_lib_hover_preview_live(), "the Library's large preview is off while its list is open");
    let at = centres(&rig.jump_entries());
    rig.point(at[3]);
    let label = rig.jump_label().expect("entry 3's label");
    click(&rig.app, at[5]);
    rig.point(at[5]);
    assert!(!rig.app.get_review_jump_open(), "still shut after a press");
    assert_eq!((photo_rows(&rig), rig.app.get_review_jump_focus()), (vec![0, 3, 7], 2), "the photo view's rows and focus are its own");
    rig.jump_leave();
    assert!(rig.app.get_lib_hover_preview_live(), "closed: the Library's large preview is back");
    // The photo view and back.
    library(&rig.app, false);
    rig.timer(2);
    assert!(!rig.app.get_rv_lib() && !rig.app.get_review_jump_open(), "the photo view: its own list, shut");
    assert_eq!((photo_rows(&rig), rig.app.get_review_jump_focus()), (vec![0, 3, 7], 2), "the photo view's rows and focus as they were");
    library(&rig.app, true);
    rig.timer(2);
    rig.jump_open();
    rig.point(centres(&rig.jump_entries())[3]);
    assert_eq!(rig.jump_label(), Some(label), "back in the Library: entry 3 is the same row");
    assert!(!rig.app.get_review_jump_open(), "and the photo view's list is shut");
}

/// **ON MONTHS THE JUMP LIST WORKS AS ON DAYS: IT OPENS AND A PRESS MOVES THE PANEL ONLY.**
///
/// FALSIFIER (run red first): BASE (the list stays shut over the Library).
#[test]
fn on_months_the_jump_list_opens_and_moves_the_panel_only() {
    let rig = folders_rig();
    super::picks::months(&rig);
    assert_eq!(rig.app.get_rv_row_count() as usize, PHOTOS / 2, "precondition: Months, the Selected tab in one list");
    rig.jump_open();
    let e0 = rig.jump_entries();
    let (m, at) = (e0.len(), centres(&e0));
    let picks = crate::support::jump_rows(PHOTOS / 2, m);
    let (view_h, roll, current) = (rig.app.get_lib_sel_vp_h(), rig.app.get_roll_band_y(), rig.current());
    let i = m / 2;
    click(&rig.app, at[i]);
    rig.point(at[i]);
    let want = -(picks[i] as f32 * SEL_ROW_PITCH).min(Lay::one_run(PHOTOS).content_h() - view_h);
    assert!((rig.app.get_lib_sel_vp_y() - want).abs() < 0.5, "the panel at the entry's row ({} vs {want})", rig.app.get_lib_sel_vp_y());
    assert_eq!((rig.app.get_roll_band_y(), rig.current()), (roll, current), "the roll and its outline stay");
}

/// **A PHOTO ONLY IN THE CLOUD SHOWS THE CLOUD MARK ON ITS PANEL TILE AND ON ITS JUMP LIST ENTRY, AND NO READ OF IT
/// STARTS**: the picture service's cloud gate answers so for its file, which is written as bytes that are no picture
/// (a read would leave the broken-picture mark on it); every other tile gets its own photo's picture.
///
/// FALSIFIERS (run red first): BASE (the list stays shut over the Library: no entry). Then, alone: in `roll_review.rs`
/// `tile_sig` drop `state == PicState::Cloud ||` and the tile's row reddens (and the entry's).
#[test]
fn a_photo_only_in_the_cloud_shows_the_cloud_mark_on_its_tile_and_its_entry_and_is_not_read() {
    let Some(gpu) = require_gpu() else { return };
    let p = Pictured::with_cloud(gpu, &["a", "b"], 6, &[("a", 2)], &[("a", 2)]);
    let rig = &p.rig;
    rig.ctrl("a");
    rig.app.set_sel_open(true);
    rig.app.invoke_set_filter(5);
    flush();
    p.until("every tile in the window has its picture or its mark", || p.settled());
    for t in p.items() {
        if (t.folder.as_str(), t.name.as_str()) == ("a", "p000002") {
            assert!(t.cloud && !t.valid && !t.failed, "the photo only in the cloud: the cloud mark, no picture, never read");
        } else {
            assert!(t.valid && !t.cloud && !t.failed, "{}/{} has its picture", t.folder, t.name);
        }
    }
    p.tick(10);
    assert!(p.items().iter().any(|t| t.name.as_str() == "p000002" && t.folder.as_str() == "a" && t.cloud && !t.failed), "still never read");
    // Its entry: row 1 of a's three rows holds a/p000002 first (the jump set's own answer, in the frame after the opening).
    rig.jump_open();
    p.tick(1);
    let entries = rig.jump_entries();
    assert!(entries.len() >= 6, "precondition: every row an entry");
    let row1 = entries[1];
    assert!(
        E::find_by_element_type_name(&rig.app, "CloudGlyph").any(|g| {
            let c = (g.absolute_position().x + g.size().width / 2.0, g.absolute_position().y + g.size().height / 2.0);
            c.0 > row1.0 && c.0 < row1.0 + row1.2 && c.1 > row1.1 && c.1 < row1.1 + row1.3
        }),
        "the cloud mark on its entry"
    );
}

/// The entries' tiles as the window holds them, each entry's one or two.
fn entry_items(rig: &Rig) -> Vec<Vec<ui::FilmItem>> {
    use slint::Model;
    let m = rig.app.get_lib_jump_tiles();
    (0..m.row_count()).filter_map(|r| m.row_data(r)).map(|row| {
        let mut v = vec![row.a.clone()];
        if row.has_b { v.push(row.b.clone()); }
        v
    }).collect()
}

/// Every entry's photo has its own picture: the middle pixel is its photo's colour (`Pictured`'s photos are flat).
fn entries_show_their_photos(p: &Pictured) -> bool {
    entry_items(&p.rig).iter().flatten().all(|t| {
        let Some(f) = p.rig.tree.shoots.iter().position(|s| s.as_str() == t.folder.as_str()) else { return false };
        let Ok(i) = t.name.trim_start_matches('p').parse::<usize>() else { return false };
        let Some(pixels) = t.thumb.to_rgba8().filter(|_| t.valid) else { return false };
        let (w, h) = (pixels.width() as usize, pixels.height() as usize);
        let at = pixels.as_slice()[(h / 2) * w + w / 2];
        [at.r, at.g, at.b].iter().zip(colour_of(f, i)).all(|(&a, b)| a.abs_diff(b) <= 14)
    })
}

/// **THE ENTRIES' PICTURES: ASKED ONLY WHILE THE LIST IS OPEN, AT AN ENTRY'S LARGEST DRAWN SIZE (ITS FULL ZOOM), FROM THE
/// CURRENT ENTRY OUTWARD (THE ENTRY UNDER THE POINTER, ONCE THERE IS ONE: THE SAME FOCUS); EACH ENTRY SHOWS ITS OWN
/// PHOTOS; CLOSED, NOTHING NEW IS ASKED AND THEY STAY, SO A REOPENED LIST SHOWS THEM AT ONCE; LEAVING THE LIBRARY ASKS
/// NOTHING; IMMERSIVE AND A CLOSED PANEL WITHDRAW THEM** (the owner, testing rc.2: "Thumbnails near the pointer first",
/// "Keep list thumbnails between opens"). (The roll has read every photo here, so the kept pixels answer every entry in
/// the first question: the order is read from that question, which starts at the current entry after a scroll.)
///
/// FALSIFIER (run red first): `roll_review.rs`, `review_frame`, the entries' pictures: never ask (`if open` to
/// `if false`): the open list asks nothing and its entries stay wells.
#[test]
fn the_jump_list_s_pictures_are_asked_while_it_is_open_nearest_the_pointer_first_and_kept_between_opens() {
    let Some(gpu) = require_gpu() else { return };
    // Three folders of fourteen (the most `colour_of` colours): 21 rows, most of them far below the window.
    let p = Pictured::new(gpu, &["a", "b", "c"], 14, &[]);
    let rig = &p.rig;
    rig.ctrl("a");
    rig.app.set_sel_open(true);
    rig.app.invoke_set_filter(5);
    flush();
    p.until("the window's tiles", || p.settled());
    p.tick(3);
    let asks = || rig.view.borrow().review.jump_asks();
    let order = || { let v = rig.view.borrow(); let (o, px) = v.review.jump_order(); (o.to_vec(), px) };
    assert_eq!(asks(), (0, 0), "the list closed: its pictures are asked for nothing");
    // Unpinned: pinned over the Library the wheel scrolls the Library, over the panel and its jump list too (drift item 6,
    // the owner's Q22); unpinned it scrolls the panel's own list, which this row is about.
    rig.app.set_sel_pin(false);
    flush();
    // The panel scrolled a way down (the wheel over its tiles), then the list opened by the pointer beside the bar: asked
    // at once, from the current entry outward.
    let tile = rig.tiles()[0].absolute_position();
    wheel(&rig.app, (tile.x + 60.0, tile.y + 60.0), -1500.0);
    p.tick(1);
    let (vp, view_h) = (rig.app.get_lib_sel_vp_y(), rig.app.get_lib_sel_vp_h());
    assert_eq!(asks(), (0, 0), "the list still closed: nothing asked");
    rig.jump_open();
    let (first, px) = order();
    assert!(asks().0 >= 1, "open: the jump set is asked");
    let th = (rig.app.get_lib_jump_pitch() - 6.0) * 1.8;
    assert_eq!(px, Some([(th * 1.5).round() as u32, th.round() as u32]), "at an entry's full zoom, in device pixels");
    // The entries are the 21 rows sampled for the tier; the list's places are the ranks (all chosen, in the roll's
    // order, every folder an even count: row r holds places 2r and 2r + 1).
    let at = centres(&rig.jump_entries());
    let picks = crate::support::jump_rows(21, at.len());
    assert_eq!(entry_items(rig).len(), at.len(), "precondition: an entry's tiles for each entry");
    assert!(at.len() > 9, "precondition: ten entries at least");
    let photos = |k: usize| [2 * picks[k], 2 * picks[k] + 1];
    let current = current_of(&Lay::new(42, &[0, 14, 28], 12.0), at.len(), vp, view_h);
    assert!(current > 0, "precondition: the scroll made another entry the current one");
    assert_eq!(&first[..2], &photos(current)[..], "from the current entry ({current}) outward: {first:?}");
    // The pointer on entry 9: the entry the photos are asked for from is the one under it (the producer's focus).
    rig.point(at[9]);
    assert_eq!(rig.app.get_lib_jump_focus(), 9, "the entry under the pointer is where the next question starts");
    p.until("every entry shows its own photos", || entries_show_their_photos(&p));
    // Closed: the queued reads are withdrawn once, nothing new is asked, the pictures stay.
    rig.jump_leave();
    p.tick(1);
    let closed = asks();
    p.tick(6);
    assert_eq!(asks(), closed, "closed: nothing is asked");
    assert!(entries_show_their_photos(&p), "closed: the entries keep their pictures");
    // Reopened: there at once.
    rig.jump_open();
    assert!(entries_show_their_photos(&p), "reopened: the pictures at once");
    // The photo view and back: nothing is asked meanwhile.
    rig.jump_leave();
    p.tick(1);
    let left = asks();
    library(&rig.app, false);
    p.tick(4);
    assert_eq!(asks(), left, "the photo view: the Library's list asks nothing");
    library(&rig.app, true);
    p.until("the window's tiles again", || p.settled());
    // Immersive withdraws them; so does closing the panel.
    rig.jump_open();
    p.tick(1);
    let withdrawn = asks().1;
    rig.app.set_immersive(true);
    flush();
    p.tick(2);
    assert_eq!(asks().1, withdrawn + 1, "immersive: one empty request");
    rig.app.set_immersive(false);
    flush();
    p.until("the window's tiles after immersive", || p.settled());
    rig.jump_open();
    p.tick(1);
    rig.app.set_sel_open(false);
    flush();
    p.tick(2);
    assert_eq!(asks().1, withdrawn + 2, "the panel closed: one empty request");
}

/// The roll's own bar opens to the left. A long folder has many stops, and a
/// press or drag changes only the scroll position, never Review or the outline.
#[test]
fn roll_jump_opens_left_of_the_bar_and_preserves_the_photo_and_choice() {
    const NAME: &str = "a long folder heading that needs an ellipsis in a small preview";
    let rig = panel_rig(&[NAME], 300);
    rig.ctrl("a");
    let before = (rig.current(), rig.chosen());
    let app = &rig.app;
    let bar = crate::test_rig::rect(&E::find_by_element_id(app, "RollStage::rollbar").next().unwrap());
    let near = (bar.0 - 9.0, bar.1 + bar.3 / 2.0);
    rig.point(near);
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(160));
    rig.point(near);
    assert!(rig.jump_card().is_none());
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(180));
    rig.point(near);
    rig.timer(2);
    let card = rig.jump_card().expect("jump list for the Library scroll bar");
    assert!(card.0 + card.2 < bar.0);
    rig.point((bar.0 + 4., near.1));
    let points = centres(&rig.jump_entries());
    assert_eq!(E::find_by_element_id(app, "PhotoJump::jumpword").count(), points.len());
    assert!((12..=64).contains(&points.len()));
    assert_eq!(rig.jump_plate(), Some(0));
    let middle = points.len() / 2;
    rig.point(points[middle]);
    assert_eq!(rig.jump_label().as_deref(), Some(NAME));
    let words = E::find_by_element_id(app, "PhotoJump::jumpword").next().unwrap();
    let full = E::find_by_element_id(app, "PhotoJump::poslab").next().unwrap();
    assert!(words.size().width < full.size().width && full.absolute_position().x >= 0.0);
    click(app, points[middle]);
    rig.timer(2);
    assert_eq!(rig.jump_plate(), Some(middle));
    assert!((0.4..0.6).contains(&app.get_roll_bar_frac()));
    mouse(app, points[middle].0, points[middle].1, Some(true));
    let last = *points.last().unwrap();
    rig.point(last);
    mouse(app, last.0, last.1, Some(false));
    rig.timer(2);
    assert_eq!(app.get_roll_bar_frac(), 1.0);
    click(app, points[0]);
    rig.timer(2);
    assert_eq!(app.get_roll_bar_frac(), 0.0);
    wheel(app, points[middle], -80.0);
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(300));
    rig.timer(2);
    assert!(app.get_roll_bar_frac() > 0.0);
    assert_eq!((rig.current(), rig.chosen()), before);
    assert!(!app.get_lib_jump_open());
    mouse(app, bar.0 + 4., bar.1 + bar.3 * 0.3, Some(true));
    rig.point((bar.0 + 4., bar.1 + bar.3 * 0.7));
    mouse(app, bar.0 + 4., bar.1 + bar.3 * 0.7, Some(false));
    assert!(app.get_roll_bar_frac() > 0.6, "the list never takes the bar's drag");
    rig.jump_leave();
    app.set_roll_bar_on_edge(true);
    let edge = (bar.0 + 8., near.1);
    rig.point(edge);
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(340));
    rig.point(edge);
    rig.timer(2);
    assert!(rig.jump_card().is_some());
    app.set_update_prompt_open(true);
    rig.timer(2);
    assert!(!app.get_roll_jump_open() && rig.jump_card().is_none());
    assert_eq!(app.get_roll_jump_tiles().row_count(), 0);
}

/// On a narrow window the left preview sits inside Review's rectangle.
/// A list mounted inside RollStage loses the click to the panel on top.
#[test]
fn roll_jump_previews_receive_clicks_over_pinned_review() {
    use slint::ComponentHandle;
    let rig = panel_rig(&["Harbour"], 300);
    rig.ctrl("a");
    rig.panel_open(3);
    let app = &rig.app;
    app.window().set_size(slint::LogicalSize::new(640., 780.));
    rig.timer(5);
    let bar = crate::test_rig::rect(&E::find_by_element_id(app, "RollStage::rollbar").next().unwrap());
    let near = (bar.0 + 3., bar.1 + bar.3 / 2.);
    rig.point(near);
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(300));
    rig.point(near);
    rig.timer(2);
    let entries = rig.jump_entries();
    assert!(entries.len() >= 12, "entries: {entries:?}");
    let target = entries.len()/2;
    let (x, y, _, h) = entries[target];
    let hit = (x + 10., y + h / 2.);
    assert!(hit.0 < 490., "the left-hand preview is over the panel: {hit:?}");
    let old = app.get_lib_sel_vp_y();
    rig.point(hit);
    click(app, hit);
    rig.timer(2);
    assert_eq!(rig.jump_plate(), Some(target));
    assert_eq!(app.get_lib_sel_vp_y(), old);
}
