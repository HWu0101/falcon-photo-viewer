//! The owner's three picks for the Review panel (24 November 2026, message 448: "decisions: 1. stay as is; 2C; 3B only for
//! multiple folders; 4B; 5 as built now"):
//!
//! - **2C**: the pointer resting on a tile's folder name puts the folder's full name in the app's tooltip (`Tip`), and
//!   the tooltip goes when the pointer leaves, when the panel scrolls the tile away and when the tile leaves the list.
//! - **3B**: the photo view's panel shows each tile's folder after its number over a list of photos of several folders,
//!   and the number alone over a list of one folder (an `Owners::Each` list whose photos are all one folder's too).
//! - **4B**: on Months and Years a tile of the panel does everything it does on Days: Ctrl and Shift clicks choose in
//!   the roll's selection, and its menu's counted rows act (Clear selection with its Restore, a group mark). The roll's
//!   own keys on Months still change nothing (with the panel closed; the existing row
//!   `roll_choice_tests::months_and_years_choose_nothing_and_keep_the_selection` pins the same for the roll's keys).
//!
//! A child module of `roll_review_tests.rs` (its panel rig over real generated folders). Each row names the edit that
//! makes it fail.
use super::*;

/// The roll shows Months (the Timeline at its month level), with the timer run until its cards are shown.
pub(super) fn months(rig: &Rig) {
    rig.app.invoke_roll_pick_timeline(true);
    rig.app.invoke_roll_pick_level(2);
    let end = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while !rig.view.borrow().shown_snapshot().is_some_and(|s| s.cards()) {
        rig.frame();
        assert!(std::time::Instant::now() < end, "Months never showed");
    }
    rig.timer(2);
}

impl Rig {
    /// The chosen photos as (folder, name), in the shown snapshot's order.
    pub(super) fn chosen_named(&self) -> Vec<(String, String)> {
        let s = self.shown();
        self.chosen().into_iter().map(|r| {
            let k = s.order.photos[r];
            let node = &s.folders[&k.folder];
            (node.path.file_name().expect("a folder's name").to_string_lossy().into_owned(), node.record.name(k.row as usize).to_owned())
        }).collect()
    }
    /// The rank of a listed photo (folder, name `p000001`) in the shown snapshot.
    pub(super) fn rank_named(&self, (shoot, name): &(String, String)) -> usize {
        self.rank_of(shoot, name.trim_start_matches('p').parse().expect("a generated photo's row"))
    }
    /// A click with Ctrl and/or Shift held on the picture of the panel's `i`-th tile.
    pub(super) fn panel_click_with(&self, i: usize, ctrl: bool, shift: bool) {
        let at = self.tile_at(i, i as i32);
        if ctrl { hold(&self.app, slint::platform::Key::Control, true); }
        if shift { hold(&self.app, slint::platform::Key::Shift, true); }
        click(&self.app, at);
        if shift { hold(&self.app, slint::platform::Key::Shift, false); }
        if ctrl { hold(&self.app, slint::platform::Key::Control, false); }
        flush();
        self.timer(2);
    }
}

pub(super) fn sorted(mut v: Vec<(String, String)>) -> Vec<(String, String)> {
    v.sort();
    v
}

/// 2C, THE FOLDER'S FULL NAME IN THE TOOLTIP: over the Library, the pointer resting on a tile's folder name (cut at its
/// end there) puts the name alone (no dot) in the app's tooltip, centred under the caption with its top on the caption's
/// lower edge, at the usual delay (`Tip.left` off); on the picture of the same tile the tooltip goes; back on the name it
/// comes back, and a wheel there that scrolls the tile out of the panel's window takes it down; a name in view after
/// the scroll shows its own.
///
/// FALSIFIER (run red first): BASE (no tooltip at all).
#[test]
fn the_pointer_resting_on_a_tile_s_folder_name_shows_its_full_name_in_the_tooltip_until_it_leaves() {
    let long = "A folder with a very long name that cannot fit";
    let rig = panel_rig(&["EOS R5 II", long], 24);
    rig.view.borrow_mut().choose_all(&rig.app);
    rig.panel_open(4);
    // Unpinned: the row's wheel moves the panel's own list, which pinned over the Library scrolls the Library (drift
    // item 6, the owner's Q22).
    rig.app.set_sel_pin(false);
    flush();
    let tip = rig.app.global::<ui::Tip>();
    // A folder's caption whose middle is inside the panel's grid as drawn (the window's margin rows are clipped away),
    // with the folder's name.
    let shown = |e: &E| {
        let (p, s) = (e.absolute_position(), e.size());
        let (y, h) = (rig.app.get_review_grid_y(), rig.app.get_review_grid_h());
        p.y + s.height / 2.0 > y && p.y + s.height / 2.0 < y + h
    };
    let caption_of = |name: &'static str| E::find_by_accessible_label(&rig.app, &format!("\u{b7} {name}")).find(|e| shown(e)).map(|e| (e, name));
    let caption = |_: usize| caption_of(long).expect("a long name's caption in view").0;
    let rest_on = |e: &E| {
        let (p, s) = (e.absolute_position(), e.size());
        mouse(&rig.app, p.x + s.width / 2.0, p.y + s.height / 2.0, None);
        flush();
    };
    let first = caption(0);
    rest_on(&first);
    assert_eq!(tip.get_text().as_str(), long, "the full name, without the dot");
    let tile = rig.tiles().into_iter().find(|t| {
        let (p, s) = (t.absolute_position(), t.size());
        let c = first.absolute_position();
        c.x >= p.x && c.x < p.x + s.width && c.y >= p.y && c.y < p.y + s.height
    }).expect("the caption's tile");
    let (tp, ts, cp, cs) = (tile.absolute_position(), tile.size(), first.absolute_position(), first.size());
    assert!((tip.get_cx() - (tp.x + ts.width / 2.0)).abs() <= 1.0, "centred under the caption: cx {} for the tile {tp:?} {ts:?}", tip.get_cx());
    assert!((tip.get_cy() - (cp.y + cs.height)).abs() <= 0.5, "its top on the caption's lower edge: cy {} for {cp:?} {cs:?}", tip.get_cy());
    assert!(!tip.get_left() && !tip.get_above(), "centred and below, at the usual delay");
    // The pointer leaves for the tile's picture.
    let (p, s) = (tile.absolute_position(), tile.size());
    mouse(&rig.app, p.x + s.width / 2.0, p.y + s.width / 3.0, None);
    flush();
    assert_eq!((tip.get_text().as_str(), tip.get_cy()), ("", 0.0), "the pointer left: the tooltip went and its place was handed back");
    // Back on the name; a wheel there scrolls the tile out of the panel's window.
    rest_on(&caption(0));
    assert_eq!(tip.get_text().as_str(), long);
    let (p, s) = (caption(0).absolute_position(), caption(0).size());
    let k = rig.tiles().iter().position(|t| {
        let (q, z) = (t.absolute_position(), t.size());
        p.x >= q.x && p.x < q.x + z.width && p.y >= q.y && p.y < q.y + z.height
    }).expect("the caption's tile");
    let held = rig.panel()[k].0; // the tiles on screen are the model's, in its order
    wheel(&rig.app, (p.x + s.width / 2.0, p.y + s.height / 2.0), -4000.0);
    rig.timer(3);
    assert!(!rig.panel().iter().any(|t| t.0 == held), "the tile left the panel's window");
    assert_eq!((tip.get_text().as_str(), tip.get_cy()), ("", 0.0), "the scroll took the tooltip down");
    // On a name again: the short one or the long one, whichever the scroll left in view.
    let (e, name) = caption_of(long).or_else(|| caption_of("EOS R5 II")).expect("a caption in view");
    rest_on(&e);
    assert_eq!(tip.get_text().as_str(), name, "a name in view shows its tooltip");
}

/// 2C, THE TOOLTIP GOES WITH A TILE TAKEN OUT UNDER THE POINTER: over the Library, the Selected tab with six photos (three
/// rows, all in view, no scroll); the pointer rests on the last tile's folder name; two other photos leave the selection,
/// so the list has two rows and the last tile's row leaves the model with the pointer still on it (a tile taken out
/// never says its hover ended): the tooltip goes and hands its place back.
///
/// FALSIFIER (run red first): `roll_review.rs`: drop the `keep_caption_tip` call (the tooltip stays over nothing).
#[test]
fn a_tile_taken_out_of_the_list_under_the_pointer_takes_its_folder_tooltip_with_it() {
    let rig = panel_rig(&["a", "b"], 6);
    let s = rig.shown();
    {
        let mut v = rig.view.borrow_mut();
        let session = v.session.as_mut().expect("a roll");
        for r in 0..6 { session.choice.toggle(&s, s.order.photos[r]); }
    }
    rig.panel_open(4);
    assert_eq!(rig.panel().len(), 6, "six tiles in the panel");
    let last = rig.tiles()[5].clone();
    let (p, z) = (last.absolute_position(), last.size());
    let inside = |e: &E| {
        let q = e.absolute_position();
        q.x >= p.x && q.x < p.x + z.width && q.y >= p.y && q.y < p.y + z.height
    };
    let (caption, name) = ["a", "b"].into_iter()
        .find_map(|f| E::find_by_accessible_label(&rig.app, &format!("\u{b7} {f}")).find(|e| inside(e)).map(|e| (e, f)))
        .expect("the last tile's folder name");
    let (q, w) = (caption.absolute_position(), caption.size());
    mouse(&rig.app, q.x + w.width / 2.0, q.y + w.height / 2.0, None);
    flush();
    let tip = rig.app.global::<ui::Tip>();
    assert_eq!(tip.get_text().as_str(), name, "the pointer rests on the last tile's folder name");
    {
        let mut v = rig.view.borrow_mut();
        let session = v.session.as_mut().expect("a roll");
        for r in 0..2 { session.choice.toggle(&s, s.order.photos[r]); }
    }
    rig.timer(3);
    assert_eq!(rig.panel().len(), 4, "the last row left the panel");
    assert_eq!((tip.get_text().as_str(), tip.get_cy()), ("", 0.0), "the tile left under the pointer: the tooltip went with it");
}

/// 3B, THE FOLDER IN THE PHOTO VIEW'S PANEL ONLY OVER A LIST OF SEVERAL FOLDERS: the photo view's panel over a list of
/// two folders' photos shows each tile's own folder's name (its path's last part, as the Library's panel writes it);
/// over a list of one folder it shows none, and over a list that says each photo's folder but whose photos are all one
/// folder's, none either.
///
/// FALSIFIER (run red first): BASE (never a folder).
#[test]
fn the_photo_view_s_panel_shows_each_tile_s_folder_only_over_a_list_of_several_folders() {
    use crate::identity::{FolderIx, LiveList, ShotIndex};
    use crate::review_selection::{test_step_selection as step_selection, SelCache};
    use std::cell::{Cell, RefCell};
    use std::collections::HashSet;
    const N: usize = 6;
    let app = crate::test_rig::boot(1280.0, 800.0);
    app.set_sel_open(true);
    app.set_sel_rating_filter(-1);
    app.set_sel_vp_h(400.0);
    app.set_sel_vp_y(0.0);
    let model = Rc::new(slint::VecModel::<ui::SelTileRow>::default());
    app.set_sel_rows(model.clone().into());
    let shots: Vec<crate::Shot> = (0..N).map(|i| crate::Shot {
        id: i,
        name: format!("GEN_{i:04}"),
        has_raw: false,
        has_jpg: true,
        raw: None,
        jpg: Some(std::path::PathBuf::from(format!("C:/gen/GEN_{i:04}.jpg"))),
        kind: crate::SrcKind::Jpeg,
        cloud_placeholder: false,
        sniffed: None,
    }).collect();
    let plan = crate::support::plan_from_shots(&shots);
    let fast = RefCell::new(crate::tick::FastCache::new());
    let film = crate::Film::new();
    let thumb_gen = Cell::new(0u64);
    let (thumb_req, _rx) = std::sync::mpsc::channel::<crate::support::ThumbReq>();
    let ratings = RefCell::new(vec![1i32; N]); // every photo rated: the Reviewed tab holds all six
    let marks = RefCell::new(vec![0u8; N]);
    let filter_mode = Cell::new(0i32);
    let sel_gen = Cell::new(7u64);
    let select = RefCell::new(crate::support::SelectSet::default());
    let select_gen = Cell::new(0u64);
    let rot = crate::RotState::new(false);
    let cloud: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
    let fast_gen = Cell::new(0u64);
    let key = Cell::new(crate::background_memory::SEL_KEY_UNBUILT);
    let count = Cell::new((u64::MAX, u64::MAX, u64::MAX, u64::MAX));
    let out = Cell::new((u64::MAX, u64::MAX, u64::MAX, i32::MIN, i32::MIN, i32::MIN, i32::MIN));
    let rated = Cell::new((0i32, 0u64));
    let log = Cell::new((i32::MIN, i32::MIN, usize::MAX, usize::MAX, usize::MAX, i32::MIN, u64::MAX));
    let view = Cell::new((false, u64::MAX));
    let prog: Cell<Option<crate::support::PanelMemo>> = Cell::new(None);
    let memo = RefCell::new(SelCache::default());
    let (harbour, market) = (FolderIx::of("C:/gen/Harbour walk"), FolderIx::of("C:/gen/Night market"));
    let lists: [(&str, ShotIndex, [&str; N]); 4] = [
        ("a list of two folders", ShotIndex::first(N).owned_each(vec![harbour, harbour, harbour, market, market, market]),
            ["Harbour walk", "Harbour walk", "Harbour walk", "Night market", "Night market", "Night market"]),
        ("a list of one folder", ShotIndex::first(N).owned_by(harbour), [""; N]),
        ("a list of each photo's folder, all one folder's", ShotIndex::first(N).owned_each(vec![market; N]), [""; N]),
        ("a list of two folders again", ShotIndex::first(N).owned_each(vec![market, harbour, market, harbour, market, harbour]),
            ["Night market", "Harbour walk", "Night market", "Harbour walk", "Night market", "Harbour walk"]),
    ];
    for (gen, (what, index, want)) in lists.into_iter().enumerate() {
        let _live = LiveList::new(Arc::new(shots.clone()), Arc::new(index)); // the list lands with its ids
        step_selection(
            &app, 0, N, gen as u64 + 1, &shots, &plan, &ratings, &marks, &filter_mode, &sel_gen, &select,
            &select_gen, &fast, &fast_gen, &film, &thumb_gen, &thumb_req, &key,
            &count, &out, &rated, &log, &view,
            &prog, &model, &rot, &cloud, &memo, &|_: &std::path::Path, _: &HashSet<std::ffi::OsString>| crate::support::CopyCountListing::default(),
        );
        let folders: Vec<String> = (0..model.row_count()).filter_map(|r| model.row_data(r)).flat_map(|row| {
            let b = row.has_b.then(|| row.b.folder.to_string());
            std::iter::once(row.a.folder.to_string()).chain(b)
        }).collect();
        assert_eq!(folders, want.map(String::from).to_vec(), "{what}");
    }
}

/// 4B, ON MONTHS A PANEL TILE DOES EVERYTHING: with the roll on Months (cards) and the panel on Picks, a Ctrl click on a
/// tile chooses its photo and a Shift click runs from it to another tile in the PANEL's order; the tile's menu on a
/// chosen tile has the counted rows: Clear selection ends the selection with the reference's sentence and the Restore
/// pill, and Restore brings the three back with its sentence (never "That selection belonged to another folder"); the
/// counted Reject rejects all three. With the panel closed the roll's own Ctrl+D and mark key still change nothing.
///
/// FALSIFIER (run red first): BASE (the panel tile's gestures are refused on cards).
#[test]
fn on_months_a_panel_tile_chooses_and_its_menu_s_counted_rows_act_on_the_roll_s_selection() {
    let rig = panel_rig(&["a", "b"], 6);
    let picks = [rig.photo("a", 1), rig.photo("a", 3), rig.photo("b", 0), rig.photo("b", 4)];
    for p in &picks { rig.mark(rig.rank_named(p), "p"); }
    months(&rig);
    rig.app.set_sel_open(true);
    rig.app.invoke_set_filter(1);
    flush();
    rig.timer(3);
    let listed = rig.listed();
    assert_eq!(sorted(listed.clone()), sorted(picks.to_vec()), "the panel on Picks lists the four flagged photos over Months");
    // Ctrl, then Shift (the run in the panel's order).
    rig.panel_click_with(0, true, false);
    assert_eq!(rig.chosen_named(), vec![listed[0].clone()], "a Ctrl click on a panel tile chose its photo on Months");
    rig.panel_click_with(2, false, true);
    assert_eq!(sorted(rig.chosen_named()), sorted(listed[..3].to_vec()), "a Shift click ran from tile 0 to tile 2 in the panel's order");
    // The menu's counted rows: Clear selection, its Restore.
    right(&rig.app, rig.tile_at(1, 1));
    rig.timer(3);
    assert!(rig.app.get_sel_ctx_open() && crate::photo_menu::facts(&rig.app).plural, "the counted menu on a chosen tile");
    rig.press_row(&crate::support::clear_selection_label(3));
    rig.timer(1);
    assert!(rig.chosen().is_empty(), "Clear selection ended the selection on Months");
    assert_eq!(rig.last_said(), crate::support::selection_cleared_toast(3));
    assert!(rig.app.get_toast_restore(), "with the Restore pill");
    assert!(choice::restore_pill(&rig.app, &rig.view), "the pill was the roll's");
    assert_eq!(rig.last_said(), crate::support::selection_restored_toast(3, 3), "Restore brought the three back");
    assert_eq!(sorted(rig.chosen_named()), sorted(listed[..3].to_vec()));
    // A group mark: the counted Reject.
    rig.timer(2);
    right(&rig.app, rig.tile_at(1, 1));
    rig.timer(3);
    rig.press_row(&crate::support::bulk_btn_label("Reject", "Un-reject", 3, true));
    rig.timer(1);
    let three: Vec<usize> = listed[..3].iter().map(|p| rig.rank_named(p)).collect();
    assert!(three.iter().all(|&r| rig.bits(r) & 16 != 0), "the counted Reject rejected all three on Months");
    // The roll's own keys with the panel closed: nothing.
    rig.app.set_sel_open(false);
    flush();
    rig.timer(2);
    let before: Vec<u8> = (0..rig.shown().order.photos.len()).map(|r| rig.bits(r)).collect();
    rig.ctrl("d");
    rig.key("p");
    assert_eq!(rig.chosen().len(), 3, "the roll's Ctrl+D changed nothing on Months");
    assert_eq!((0..rig.shown().order.photos.len()).map(|r| rig.bits(r)).collect::<Vec<_>>(), before, "nor its mark key");
}
