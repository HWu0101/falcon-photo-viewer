//! THE PHOTO MENU'S ROWS OVER THE LIBRARY (the clean-up's step 1.6 (a)): the Library's two sources (a roll tile's photo
//! menu, a Review tile's menu over the Library) compared with `photo_menu::view` exactly as the open folder's are
//! (`photo_menu_tests.rs`, whose engine this uses), on the roll's rig: real generated folders, the real right press,
//! the production timer. A child module of `roll_review_tests.rs` (the panel's rig is its own; the roll's is its
//! parents'), so the BASE copy of the Library's populate below can read the roll's own state as BASE's did.

use super::*;
use crate::photo_menu::{self, tests as pm, Source};

/// The panel's rig with the photo menu's door and callback wired as the app wires them, and the window's keys.
fn menus_rig() -> Rig {
    let rig = panel_rig(&["a", "b"], 6);
    photo_menu::wire(&rig.app);
    pm::keys_as_the_app(&rig.app);
    rig.until(12);
    rig.outline(0);
    rig
}

impl Rig {
    /// Closes both menus and lets go of the selection, with nothing to undo, no capture, nothing opening.
    fn calm(&self) {
        self.app.set_ctx_open(false);
        self.app.set_sel_ctx_open(false);
        self.app.set_opening_photo(false);
        self.app.set_capture_armed(false);
        self.app.set_about_open(false);
        flush();
        if !self.chosen().is_empty() {
            self.ctrl("d");
        }
        self.timer(1);
    }
    /// A right press on the roll's tile of `rank` (the real site: `roll-tile-menu`, then the window opens the menu).
    fn roll_menu_on(&self, rank: usize) {
        self.app.set_ctx_open(false);
        self.app.set_sel_ctx_open(false);
        flush();
        right(&self.app, self.middle(rank));
    }
    /// A right press on the Review panel's first tile over the Library (the real site: `review-lib-menu`).
    fn panel_menu_on(&self) {
        self.app.set_ctx_open(false);
        self.app.set_sel_ctx_open(false);
        self.panel_open(3);
        let at = self.tile_at(0, 0);
        right(&self.app, at);
    }
}

/// THE EQUIVALENCE ROWS, the Library's sources: each state opened through its real site, compared, and every live term
/// flipped with the menu open (`photo_menu_tests::flip_every_live_term`).
///
/// FALSIFIER (run red first, `cl16a-red2`): `LIBRARY_REVIEW_TILE.select_all_needs_rows: false` (photo_menu.rs): "the panel,
/// lib-sel-row-count flipped with the menu open" differs at Select all.
#[test]
fn both_menus_draw_the_rows_rust_says_in_every_state_over_the_library() {
    let rig = menus_rig();
    let mut faults = Vec::new();
    let mut plural_seen = 0;
    for (name, open, review) in library_cases(&rig) {
        rig.calm();
        open(&rig);
        if (rig.app.get_ctx_open(), rig.app.get_sel_ctx_open()) != (!review, review) || photo_menu::opened(&rig.app).is_none_or(|(_, f)| f.roll.is_none()) {
            faults.push(format!("{name}: the site did not open its menu over the Library"));
            continue;
        }
        plural_seen += usize::from(photo_menu::facts(&rig.app).plural);
        pm::compare(&rig.app, name, &mut faults);
        pm::flip_every_live_term(&rig.app, name, &mut faults);
    }
    assert!(plural_seen >= 3, "the table opens counted menus ({plural_seen})");
    assert!(faults.is_empty(), "{} difference(s):\n{}", faults.len(), faults.join("\n"));
}

/// One state of the Library's menus: its name, how it opens the menu, and whether that is the Review tile's menu.
type Case<'a> = (&'a str, Box<dyn Fn(&Rig) + 'a>, bool);

/// The Library's table: the states of step (a) that change a row, each opened through its real site.
fn library_cases(rig: &Rig) -> Vec<Case<'static>> {
    let (a1, a2, a4, b1, b3) = (rig.rank_of("a", 1), rig.rank_of("a", 2), rig.rank_of("a", 4), rig.rank_of("b", 1), rig.rank_of("b", 3));
    let x = rig.clear_of_panel(1);
    vec![
        ("a roll tile, nothing chosen", Box::new(move |r: &Rig| r.roll_menu_on(a2)), false),
        ("a roll tile chosen alone", Box::new(move |r: &Rig| { r.click_with(a2, true, false); r.roll_menu_on(a2) }), false),
        ("a roll tile among three chosen in one folder", Box::new(move |r: &Rig| {
            for k in [a1, a2, a4] { r.click_with(k, true, false); }
            r.roll_menu_on(a2)
        }), false),
        ("a roll tile among three chosen in two folders", Box::new(move |r: &Rig| {
            for k in [a1, a2, b1] { r.click_with(k, true, false); }
            r.roll_menu_on(b1)
        }), false),
        ("a roll tile not chosen, two others are", Box::new(move |r: &Rig| {
            for k in [a1, a4] { r.click_with(k, true, false); }
            r.roll_menu_on(b3)
        }), false),
        ("a flagged and rated roll tile", Box::new(move |r: &Rig| {
            r.mark(b3, "p");
            r.mark(b3, "4");
            r.roll_menu_on(b3)
        }), false),
        ("a rejected roll tile", Box::new(move |r: &Rig| { r.mark(a4, "x"); r.roll_menu_on(a4) }), false),
        ("a roll tile while a photo opens", Box::new(move |r: &Rig| { r.app.set_opening_photo(true); r.roll_menu_on(a2) }), false),
        ("a roll tile, capture armed", Box::new(move |r: &Rig| { r.app.set_capture_armed(true); r.roll_menu_on(a2) }), false),
        ("the panel, one tile chosen", Box::new(move |r: &Rig| { r.click_with(x, true, false); r.panel_menu_on() }), true),
        ("the panel, three chosen", Box::new(move |r: &Rig| {
            let (y, z) = (r.clear_of_panel(x + 1), r.rank_of("b", 5));
            for k in [x, y, z] { r.click_with(k, true, false); }
            r.panel_menu_on()
        }), true),
    ]
}

/// THE LIBRARY'S POPULATE AT BASE (`572a6593`, `roll_menu.rs` `RollView::menu_for`), its statements as they were (the
/// comments left out, `copy_prefs` written in; what it returned to the roll is not the window's and is left out). The
/// reference the door's rows compare with; it changes only if BASE does.
fn base_menu_for(v: &mut RollView, app: &pm::BaseWindow<'_>, snapshot: &Arc<RollSnapshot>, key: crate::head_service::PhotoKey) -> Option<()> {
    let copy_prefs = |app: &ui::MainWindow| -> Vec<(u8, bool)> {
        let m = app.get_copy_pref_model();
        (0..m.row_count()).filter_map(|i| m.row_data(i)).map(|r| (r.mode as u8, r.enabled)).collect()
    };
    use crate::support;
    let rank = *snapshot.order.ranks.get(&key)?;
    let photo = snapshot.file_photos().nth(rank)?;
    let node = photo.node();
    let record = &node.record;
    let shot = record.shot(&node.path, key.row as usize);
    let photo = photo.for_mark();
    let choosing = !app.get_modal_open() && !app.get_opening_photo();
    let s = v.session.as_mut()?;
    s.choice.sync(snapshot);
    let n = s.choice.len();
    let armed = n > 0;
    let tile_selected = s.choice.contains(snapshot, key);
    let group = armed.then(|| snapshot.chosen_marks(&s.choice));
    let (mv, rv) = choice::group_values(&photo);
    let (mark, rating) = (mv.first().copied().unwrap_or(0), rv.first().copied().unwrap_or(0));
    app.set_ctx_rating(rating);
    app.set_ctx_flag(mark & crate::MARK_FLAG != 0);
    app.set_ctx_reject(mark & crate::MARK_REJECT != 0);
    let prefs = copy_prefs(app);
    let f = support::ctx_populate_fields(Some(&shot), &prefs);
    app.set_ctx_has_finished(f.has_finished);
    app.set_ctx_has_raw(f.has_raw);
    app.set_ctx_copy_fmt_label(f.copy_fmt_label.as_str().into());
    app.set_ctx_rank_mode(f.rank_mode);
    app.set_ctx_clear_sel_label(support::clear_selection_label(n).into());
    let keys = group.as_ref().map_or(&[][..], |g| g.keys());
    let all: Vec<usize> = (0..keys.len()).collect();
    let (gm, gr) = group.as_ref().map_or_else(Default::default, choice::group_values);
    app.set_ctx_bulk_flag_label(support::bulk_btn_label("Flag", "Unflag", n, support::bulk_mark_sets(&all, &gm, crate::MARK_FLAG)).into());
    app.set_ctx_bulk_reject_label(support::bulk_btn_label("Reject", "Un-reject", n, support::bulk_mark_sets(&all, &gm, crate::MARK_REJECT)).into());
    app.set_ctx_bulk_unmark_label(support::bulk_unmark_label(n).into());
    let shots: Vec<crate::Shot> = group.as_ref().map_or_else(Vec::new, |g| g.photos()
        .map(|p| p.node().record.shot(&p.node().path, p.key().row as usize)).collect());
    let picked: Vec<&crate::Shot> = shots.iter().collect();
    let rows = support::bulk_copy_rows(&picked);
    app.set_ctx_bulk_copy_fin_label(rows.fin_label.as_str().into());
    app.set_ctx_bulk_copy_raw_label(rows.raw_label.as_str().into());
    app.set_ctx_bulk_copy_both_label(rows.both_label.as_str().into());
    app.set_ctx_bulk_copy_fin_on(rows.fin_on);
    app.set_ctx_bulk_copy_raw_on(rows.raw_on);
    app.set_ctx_bulk_copy_both_on(rows.both_on);
    app.set_ctx_bulk_delete_label(support::bulk_delete_label(n, true).into());
    app.set_delete_asks(true);
    app.set_ctx_bulk_rot_cw_label(support::bulk_rotate_label(n, true).into());
    app.set_ctx_bulk_rot_ccw_label(support::bulk_rotate_label(n, false).into());
    app.set_ctx_reveal_label(support::reveal_label(n).into());
    app.set_ctx_sel_new_label(support::select_new_edited_label(support::ManifestState::Ok).into());
    app.set_ctx_tile_selected(tile_selected);
    let bulk_scoped = armed && tile_selected;
    app.set_ctx_header(support::ctx_menu_header(n, bulk_scoped, &shot.name).into());
    let plural = bulk_scoped && n > 1;
    app.set_ctx_plural(plural);
    app.set_ctx_rate_label(support::ctx_rate_label(plural, n).into());
    if plural {
        let agg = support::ranked_copy_mode(&prefs, picked.iter().any(|s| s.jpg.is_some()),
            picked.iter().any(|s| s.has_raw && s.raw.is_some()));
        app.set_ctx_rank_mode(agg.map_or(-1, i32::from));
    }
    app.set_ctx_roll_armed(armed);
    app.set_ctx_roll_count(n as i32);
    app.set_ctx_roll_uniform(support::uniform_rating(&all, &gr).unwrap_or(-1));
    app.set_ctx_roll_choose(choosing);
    app.set_ctx_roll(true);
    Some(())
}

/// THE DOOR'S ROWS, the Library: for a roll tile in each state, BASE's populate and today's (the real right press:
/// `roll-tile-menu`, `menu_for`, the door) run on the same roll and window, from every fact marked twice; today's writes
/// BASE's value to each of the 32 facts BASE wrote (BASE's 33rd and 34th, `ctx-roll-one-folder` and `ctx-has-manifest`,
/// served only the dimming of the counted Reveal and of "Select new / edited", which the owner ended on 7 December 2026:
/// the Library leaves the export record unstated) and states the three BASE left from the last open (`ctx-idx` -1,
/// `ctx-target` -1, which no row the Library offers reads; `ctx-rotate-blocked` false, as the Rotate rows read it for a
/// photo nobody has proven an animated GIF); `photo-menu-rev` steps once.
/// Then the source each of the Library's two sites hands the door, and the row model it refills (`model_faults` of
/// `photo_menu_tests.rs`: the rows the menu shows; a roll tile among three chosen runs the counted arm).
///
/// FALSIFIER (run red first, `cl16a-red2`): in `RollView::menu_for`, `has_manifest: Some(true)` ("ctx-has-manifest: BASE
/// left it, the door true").
#[test]
fn the_librarys_populate_writes_through_the_door_what_it_wrote_at_base() {
    let rig = menus_rig();
    let mut faults = Vec::new();
    let (a1, a2, b1, b3) = (rig.rank_of("a", 1), rig.rank_of("a", 2), rig.rank_of("b", 1), rig.rank_of("b", 3));
    let left = ["ctx-idx", "ctx-target", "ctx-rotate-blocked"];
    let stated = [("ctx-idx", "-1".to_string()), ("ctx-target", "-1".to_string()), ("ctx-rotate-blocked", "false".to_string())];
    type Case<'a> = (&'a str, usize, Box<dyn Fn(&Rig) + 'a>);
    let cases: Vec<Case> = vec![
        ("nothing chosen", a2, Box::new(|_: &Rig| {})),
        ("chosen alone", a2, Box::new(move |r: &Rig| r.click_with(a2, true, false))),
        ("among three, two folders", b1, Box::new(move |r: &Rig| for k in [a1, a2, b1] { r.click_with(k, true, false) })),
        ("not chosen, two others are", b3, Box::new(move |r: &Rig| for k in [a1, a2] { r.click_with(k, true, false) })),
        ("flagged and rated", b3, Box::new(move |r: &Rig| { r.mark(b3, "p"); r.mark(b3, "2") })),
        ("while a photo opens", a2, Box::new(|r: &Rig| r.app.set_opening_photo(true))),
    ];
    for (name, rank, set) in cases {
        rig.calm();
        set(&rig);
        for on in [false, true] {
            rig.app.set_ctx_open(false);
            let base_window = pm::BaseWindow::new(&rig.app);
            pm::mark_every_fact(&base_window, on);
            let marked = base_window.facts();
            let (snapshot, key) = (rig.shown(), rig.shown().order.photos[rank]);
            base_menu_for(&mut rig.view.borrow_mut(), &base_window, &snapshot, key).expect("BASE's populate found the photo");
            let base = base_window.facts();
            let rev = rig.app.get_photo_menu_rev();
            rig.roll_menu_on(rank);
            let head = pm::door_facts(&rig.app, &marked);
            pm::same_writes(&format!("{name} (marks {on})"), &marked, &base, &head, &left, &stated, &mut faults);
            if rig.app.get_photo_menu_rev() != rev.wrapping_add(1) {
                faults.push(format!("{name}: the door did not step photo-menu-rev once"));
            }
        }
    }
    // The source each of the Library's two sites hands the door, and the row model it refills.
    let a4 = rig.rank_of("a", 4);
    let mut counted = 0;
    for (name, review, want, chosen) in [
        ("a roll tile", false, Source::LibraryTile, &[][..]),
        ("a roll tile among three chosen", false, Source::LibraryTile, &[a1, a2, a4]),
        ("a Review tile over the Library", true, Source::LibraryReviewTile, &[]),
    ] {
        rig.calm();
        for k in chosen { rig.click_with(*k, true, false); }
        if review { rig.panel_menu_on() } else { rig.roll_menu_on(a2) }
        match photo_menu::opened(&rig.app) {
            Some((source, facts)) if source == want && facts.roll.is_some() => counted += usize::from(facts.plural),
            other => faults.push(format!("{name}: the door recorded {:?}, not {want:?}", other.map(|o| o.0))),
        }
        pm::model_faults(&rig.app, name, want, &mut faults);
    }
    assert_eq!(counted, 1, "the counted open is counted");
    assert!(faults.is_empty(), "{} difference(s):\n{}", faults.len(), faults.join("\n"));
}

// The rows' clicks and the menu's commands over the Library, recorded (the clean-up's step 1.6 (b)): a child here for the
// roll's rig.
#[path = "photo_menu_act_library_tests.rs"]
mod act_rows;
// The one photo menu over the Library (the clean-up's step 1.6 (c)): a child here for the roll's rig.
#[path = "photo_menu_component_library_tests.rs"]
mod component_rows;
