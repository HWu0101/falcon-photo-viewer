//! COPY AND "SELECT NEW / EDITED" ON THE PHOTOS OF THE LIBRARY (the owner, 7 December 2026: "Copy copies the chosen
//! photos, or the outlined photo when none is chosen, as it copies the photo in the photo view"; "\"Select new / edited\"
//! chooses those photos in the Library"): `roll_menu.rs` (`copy_key`, `RollRows::copy`, `RollRows::select_new`),
//! `roll_select_new.rs`, `roll_menubar.rs` (the Mac's Copy row), `clipboard::copy_by_rank`. A child module of
//! `roll_menu_tests.rs` (its rig: real generated folders, the real right press and key ladder, the real menus). The
//! clipboard is the system's: a test build hands each copy's file list to `clipboard::COPIED` in its place. The Mac's
//! menu bar row is pressed as its pump presses it (the open menu first, then `menu_bar_command`). Each row names the
//! edit that makes it fail.
use super::*;
use crate::{
    frame_control::{route_native_context_command as route, NativeRoute},
    menubar_model::{self as mm, MenuSnapshot},
    roll_view::{menu_bar_command, menu_bar_target, select_new_answer_waits, select_new_awaited},
};

/// The file lists handed to the clipboard since the last read.
fn copied() -> Vec<Vec<PathBuf>> {
    crate::clipboard::COPIED.with(|c| c.borrow_mut().drain(..).collect())
}

/// The copy keys' order as Settings has it at first (`support::default_copy_prefs`: both, the image, the RAW; all ticked).
fn default_prefs(app: &ui::MainWindow) {
    let rows: Vec<ui::CopyPrefRow> = crate::support::default_copy_prefs().iter()
        .map(|p| ui::CopyPrefRow { mode: i32::from(p.mode), label: Default::default(), enabled: p.enabled }).collect();
    app.set_copy_pref_model(slint::ModelRc::new(slint::VecModel::from(rows)));
}

/// The rig with RAW + JPG pairs (the RAW `name.ARW`), the photos named in `cloud` only in the cloud (their files are
/// never made), the copy order at its default and the photo view's copy key counted.
fn copy_rig(shoots: &[&str], per: usize, cloud: &[&str]) -> (Rig, Rc<Cell<u32>>) {
    let shoots: Vec<String> = shoots.iter().map(|s| s.to_string()).collect();
    let cloud: Vec<String> = cloud.iter().map(|s| s.to_string()).collect();
    let rig = super::menu_wired(Rig::over_with(&shoots, per, 1280.0, 1400.0, None, &|t: &Real| {
        let mut kinds = t.kinds.lock().unwrap();
        kinds.pairs = true;
        kinds.cloud = cloud.clone();
    }));
    default_prefs(&rig.app);
    let photo_view_copies = Rc::new(Cell::new(0));
    let c = photo_view_copies.clone();
    rig.app.on_copy_shortcut(move || c.set(c.get() + 1));
    let _ = copied();
    (rig, photo_view_copies)
}

/// The JPG and the RAW of the photo at `rank`.
fn files(rig: &Rig, rank: usize) -> [PathBuf; 2] {
    let s = rig.shown();
    let key = s.order.photos[rank];
    let node = &s.folders[&key.folder];
    let shot = node.record.shot(&node.path, key.row as usize);
    [shot.jpg.expect("a JPG"), shot.raw.expect("a RAW")]
}

fn shot(rig: &Rig, rank: usize) -> crate::Shot {
    let s = rig.shown();
    let key = s.order.photos[rank];
    let node = &s.folders[&key.folder];
    node.record.shot(&node.path, key.row as usize)
}

/// What the copy last told the person (the events' newest entry).
fn told(rig: &Rig) -> String {
    rig.notices.borrow().last().map(|n| n.text.to_string()).unwrap_or_default()
}

/// The Mac's menu bar as its tick reads it while the Library is shown.
fn bar(rig: &Rig) -> MenuSnapshot {
    MenuSnapshot { library: menu_bar_target(&rig.app, &rig.view), has_photo: true, ..Default::default() }
}

/// Presses the bar's Copy row as the macOS pump does: an open menu first (the command carries the serial of the menu
/// open when it was queued), then the Library's arm.
fn press_bar_copy(rig: &Rig) {
    let serial = SERIAL.with(|s| s.get());
    let queued = (rig.app.get_ctx_open() || rig.app.get_sel_ctx_open()).then_some(serial);
    if route(&rig.app, mm::TAG_COPY, queued, serial) == NativeRoute::Ordinary {
        let command = mm::library_route(mm::TAG_COPY, Some(&bar(rig)));
        assert!(menu_bar_command(&rig.app, &rig.view, &rig.notices, command, false), "the Library's own arm");
    }
    flush();
}

/// CHOSEN PHOTOS IN TWO FOLDERS: Ctrl+C (the real key ladder) and the Mac's Copy row copy every chosen photo's files, of
/// both folders, in ONE list in the roll's order, by the person's order of copies (both files first), and say the photo
/// view's counted sentence; the photo view's copy key (whose subject is the photo parked behind the Library) is never
/// reached. The bar's row is lit and keeps the photo view's words.
///
/// FALSIFIER (run red): main_window.slint, the Library's Ctrl+C arm removed (nothing is copied: the key is dropped).
#[test]
fn ctrl_c_and_the_bar_copy_the_chosen_photos_of_two_folders() {
    let (rig, photo_view_copies) = copy_rig(&["a", "b"], 4, &[]);
    let picks = [rig.rank_of("b", 1), rig.rank_of("a", 0), rig.rank_of("a", 2)];
    for &p in &picks { rig.click_with(p, true, false); }
    let mut ranks = picks.to_vec();
    ranks.sort_unstable();
    let want: Vec<PathBuf> = ranks.iter().flat_map(|&r| files(&rig, r)).collect();
    assert!(want.iter().any(|p| p.starts_with(rig.tree.root.join("a"))) && want.iter().any(|p| p.starts_with(rig.tree.root.join("b"))));
    rig.ctrl("c");
    assert_eq!(copied(), vec![want.clone()], "Ctrl+C: both files of each chosen photo, in the roll's order, in one copy");
    assert_eq!(told(&rig), "3 photos copied to clipboard (6 files)", "the photo view's counted words");
    assert_eq!(photo_view_copies.get(), 0, "the photo view's copy key (the parked photo's) is never reached");
    let s = bar(&rig);
    assert!(mm::enabled_for(mm::TAG_COPY, &s), "the bar's Copy row is lit");
    let title = mm::top_menus(&s).into_iter().flat_map(|(_, items)| items).find(|i| i.tag == mm::TAG_COPY).map(|i| i.title);
    assert_eq!(title.as_deref(), Some(crate::i18n::tr("Copy")), "its words are the photo view's");
    press_bar_copy(&rig);
    assert_eq!(copied(), vec![want], "the bar's row copies what the key copies");
    assert_eq!(photo_view_copies.get(), 0);
}

/// ONLY AN OUTLINED PHOTO: Ctrl+C and the bar's row copy its files with the photo view's single words, naming it. Out of
/// view it is copied at once, by the first press, and the roll does not move (the owner, 13 December 2026: "for Ctrl+C,
/// copy at once (option B)"); the bar's row is lit then.
///
/// FALSIFIERS (run red): `roll_menu.rs`, `copy_key`: `view.group_target(..)` alone, without the outlined photo (nothing
/// copied); `view.key_target(app)` in place of `view.outlined_target(app)` (the first press out of view copies nothing
/// and moves the roll).
#[test]
fn ctrl_c_and_the_bar_copy_the_outlined_photo_at_once_also_out_of_view() {
    let (rig, photo_view_copies) = copy_rig(&["a", "b"], 40, &[]);
    let r = rig.rank_of("a", 1);
    rig.outline(r);
    rig.ctrl("c");
    assert_eq!(copied(), vec![files(&rig, r).to_vec()]);
    assert_eq!(told(&rig), crate::clipboard::copy_result_text(&shot(&rig, r), 2, 2), "the photo view's single words");
    assert_eq!(told(&rig), "p000001 RAW + JPG copied to clipboard");
    press_bar_copy(&rig);
    assert_eq!(copied(), vec![files(&rig, r).to_vec()], "the bar's row");
    // Out of view: copied at once, and the roll stays where it is.
    let far = rig.rank_of("b", 39);
    rig.outline(far);
    let band = rig.app.get_roll_band_y();
    assert!(mm::enabled_for(mm::TAG_COPY, &bar(&rig)), "lit for a photo out of view");
    rig.ctrl("c");
    rig.frame();
    assert_eq!(copied(), vec![files(&rig, far).to_vec()], "the first press copies it");
    assert_eq!(rig.app.get_roll_band_y(), band, "the roll did not move");
    press_bar_copy(&rig);
    assert_eq!(copied(), vec![files(&rig, far).to_vec()], "the bar's row too");
    assert_eq!(photo_view_copies.get(), 0);
}

/// CTRL+SHIFT+C IN THE LIBRARY does what it did before Copy worked there: nothing (Copy's keys in the Library are Ctrl+C
/// and Command+C; Ctrl+Shift+C stays an alias of the photo view's Ctrl+C only). Nothing is copied, the photo view's copy
/// key is not reached, and an open tile menu stays open; Ctrl+C then copies.
///
/// FALSIFIER (run red): main_window.slint, the Library's Ctrl+C arm without its `!e.modifiers.shift` term (the shifted
/// chord copies the outlined photo).
#[test]
fn ctrl_shift_c_copies_nothing_in_the_library() {
    let (rig, photo_view_copies) = copy_rig(&["a"], 4, &[]);
    let r = rig.rank_of("a", 1);
    rig.outline(r);
    let ctrl_shift_c = || {
        hold(&rig.app, slint::platform::Key::Control, true);
        hold(&rig.app, slint::platform::Key::Shift, true);
        rig.key("C");
        hold(&rig.app, slint::platform::Key::Shift, false);
        hold(&rig.app, slint::platform::Key::Control, false);
        flush();
    };
    ctrl_shift_c();
    rig.frame();
    assert!(copied().is_empty(), "Ctrl+Shift+C: nothing copied");
    assert_eq!(photo_view_copies.get(), 0, "and the photo view's copy key is not reached");
    rig.menu_on(r);
    assert!(rig.app.get_ctx_open());
    ctrl_shift_c();
    assert!(copied().is_empty(), "Ctrl+Shift+C with a tile's menu open: nothing copied");
    assert!(rig.app.get_ctx_open(), "and the menu stays open");
    rig.app.set_ctx_open(false);
    flush();
    rig.ctrl("c");
    assert_eq!(copied(), vec![files(&rig, r).to_vec()], "Ctrl+C copies");
    assert_eq!(photo_view_copies.get(), 0);
}

/// THE THREE COPY ROWS OF THE MENU ON A ROLL TILE: on a right-clicked photo that is NOT among the chosen ones each row
/// copies that photo's own kind of file (the image, the RAW, both) with the photo view's single words, never the chosen
/// photos'; on a chosen photo in a selection across two folders each counted row copies the chosen photos' files of its
/// kind, with the photo view's counted words. With a menu open, Ctrl+C and the bar's Copy row press the row that wears
/// the copy key, on the menu's photo; the bar's row is lit by that row.
///
/// FALSIFIER (run red): `photo_menu.rs`, `act`: the Library's Copy rows doing nothing (`{}`): nothing copied.
#[test]
fn each_copy_row_of_the_menu_copies_its_kind_of_the_menu_s_photos() {
    let (rig, _) = copy_rig(&["a", "b"], 4, &[]);
    for (shoot, row) in [("a", 0), ("a", 2)] { rig.click_with(rig.rank_of(shoot, row), true, false); }
    let x = rig.rank_of("b", 1);
    let [jpg, raw] = files(&rig, x);
    let rows = |rig: &Rig| {
        let f = crate::photo_menu::facts(&rig.app);
        if f.plural {
            [f.bulk_copy_fin_label.to_string(), f.bulk_copy_raw_label.to_string(), f.bulk_copy_both_label.to_string()]
        } else {
            [f.copy_fmt_label.to_string(), "Copy RAW".to_string(), "Copy both".to_string()]
        }
    };
    rig.menu_on(x);
    assert!(!crate::photo_menu::facts(&rig.app).plural, "the right-clicked photo is not chosen: the menu is single");
    let words = rows(&rig);
    for (kind, (want, label)) in [vec![jpg.clone()], vec![raw.clone()], vec![jpg.clone(), raw.clone()]].into_iter().zip(words.iter()).enumerate() {
        rig.menu_on(x);
        assert!(rig.row_enabled(label), "{label} is lit");
        rig.press_row(label);
        assert_eq!(copied(), vec![want], "{label}: the right-clicked photo's own files, not the chosen photos'");
        assert_eq!(told(&rig), crate::clipboard::copy_result_text(&shot(&rig, x), kind as i32, 1), "{label}: the photo view's words");
        assert!(!rig.app.get_ctx_open(), "{label}: the menu closed");
    }
    // Ctrl+C and the bar's row with the menu open: the row wearing the key (both files first), on the menu's photo.
    rig.menu_on(x);
    rig.ctrl("c");
    assert_eq!(copied(), vec![vec![jpg.clone(), raw.clone()]], "Ctrl+C with the menu open: the menu's photo");
    rig.menu_on(x);
    assert!(mm::enabled_for(mm::TAG_COPY, &bar(&rig)), "the bar's row is lit by the menu's row");
    press_bar_copy(&rig);
    assert_eq!(copied(), vec![vec![jpg, raw]], "the bar's row with the menu open: the menu's photo");
    // The counted rows over two folders.
    rig.click_with(x, true, false);
    let chosen = [rig.rank_of("a", 0), rig.rank_of("a", 2), x];
    let mut ranks = chosen.to_vec();
    ranks.sort_unstable();
    rig.menu_on(x);
    assert!(crate::photo_menu::facts(&rig.app).plural, "the counted menu");
    let words = rows(&rig);
    let picks: Vec<crate::Shot> = ranks.iter().map(|&r| shot(&rig, r)).collect();
    let picked: Vec<&crate::Shot> = picks.iter().collect();
    for (kind, label) in words.iter().enumerate() {
        rig.menu_on(x);
        assert!(rig.row_enabled(label), "{label} is lit");
        rig.press_row(label);
        let want: Vec<PathBuf> = ranks.iter().flat_map(|&r| {
            let [j, w] = files(&rig, r);
            match kind { 0 => vec![j], 1 => vec![w], _ => vec![j, w] }
        }).collect();
        assert_eq!(copied(), vec![want], "{label}: the chosen photos' files of its kind, both folders");
        let set = crate::support::bulk_copy_paths(&picked, kind as i32);
        assert_eq!(told(&rig), crate::clipboard::bulk_copy_toast(&picked, &set, kind as i32), "{label}: the photo view's counted words");
    }
}

/// A PHOTO ONLY IN THE CLOUD: Copy hands its paths to the clipboard as it does every photo's, and reads nothing of it
/// (its files are not even on this disk), as the photo view's copy does: nothing is downloaded, nothing is asked.
///
/// FALSIFIER (run red): `clipboard.rs`, `do_copy_kind`: leave out a shot whose `cloud_placeholder` is set (nothing
/// copied).
#[test]
fn copy_of_a_photo_only_in_the_cloud_hands_its_paths_and_reads_nothing() {
    let (rig, _) = copy_rig(&["a"], 4, &["p000002"]);
    let r = rig.rank_of("a", 2);
    assert!(shot(&rig, r).cloud_placeholder, "the photo is only in the cloud");
    let want = files(&rig, r);
    assert!(want.iter().all(|p| !p.exists()), "its files are not on this disk");
    rig.outline(r);
    rig.ctrl("c");
    assert_eq!(copied(), vec![want.to_vec()], "its paths, as any photo's");
    assert_eq!(told(&rig), "p000002 RAW + JPG copied to clipboard");
    assert_eq!(rig.app.get_confirm_kind(), 0, "nothing asked");
}

/// NOTHING TO COPY: with a dialog up Ctrl+C and the bar's row do nothing (the photo view's key and row wait for it too);
/// on the cards of Months with the Review panel closed the keys have no photo (they act on no card), so the bar's row is
/// dark and nothing is copied.
///
/// FALSIFIER (run red): `roll_menubar.rs`, `key_acts`: Copy's bit set before the "nothing to act on" return (lit with a
/// dialog up and with no photo).
#[test]
fn copy_is_dark_and_inert_with_a_dialog_or_no_photo() {
    let (rig, _) = copy_rig(&["a"], 4, &[]);
    rig.outline(0);
    crate::test_rig::ask_confirm(&rig.app, crate::confirm_dialog::ConfirmKind::EmptyRejected);
    flush();
    assert!(!mm::enabled_for(mm::TAG_COPY, &bar(&rig)), "a dialog: dark");
    rig.ctrl("c");
    press_bar_copy(&rig);
    assert!(copied().is_empty(), "a dialog: nothing copied");
    rig.app.set_confirm_kind(0);
    flush();
    assert!(mm::enabled_for(mm::TAG_COPY, &bar(&rig)), "the dialog gone: lit");
    rig.ctrl("c");
    assert_eq!(copied().len(), 1, "and the key copies again");
    // Months: cards, no photo for the keys.
    rig.app.set_roll_timeline(true);
    rig.app.set_roll_timeline_level(2);
    rig.app.invoke_roll_pick_level(2);
    let end = Instant::now() + Duration::from_secs(60);
    while !rig.view.borrow().shown_snapshot().is_some_and(|s| s.cards()) {
        rig.frame();
        assert!(Instant::now() < end, "Months never showed");
    }
    rig.frame();
    assert!(!mm::enabled_for(mm::TAG_COPY, &bar(&rig)), "no photo: dark");
    rig.ctrl("c");
    press_bar_copy(&rig);
    assert!(copied().is_empty(), "no photo: nothing copied");
}

// ── "SELECT NEW / EDITED" ─────────────────────────────────────────────────────────────────────────────────────────────

/// One folder's record of what Falcon exported: every photo of `per` as its file is now, except `new` (not recorded:
/// New) and `edited` (recorded one byte longer: Edited by size). The photos' JPGs are made first.
fn record(dir: &Path, per: usize, new: &[usize], edited: &[usize]) {
    let mut files = std::collections::BTreeMap::new();
    for i in 0..per {
        let path = dir.join(format!("p{i:06}.jpg"));
        std::fs::write(&path, [0u8; 16]).unwrap();
        if new.contains(&i) { continue; }
        let mut rec = crate::support::stat_rec(&path).expect("its stat");
        if edited.contains(&i) { rec.size += 1; }
        files.insert(format!("p{i:06}.jpg"), rec);
    }
    assert!(crate::support::save_export_manifest(dir, files, Default::default()));
}

/// The rig over `shoots` of `per` photos each, `prepare` making their files and records first; the photo view's own
/// "Select new / edited" counted (it must never be what the Library's row calls).
fn select_rig(shoots: &[&str], per: usize, prepare: &dyn Fn(&Path)) -> (Rig, Rc<Cell<u32>>) {
    let shoots: Vec<String> = shoots.iter().map(|s| s.to_string()).collect();
    let rig = super::menu_wired(Rig::over_with(&shoots, per, 1280.0, 1400.0, None, &|t: &Real| prepare(&t.root)));
    let photo_view_rows = Rc::new(Cell::new(0));
    let c = photo_view_rows.clone();
    rig.app.on_select_new_edited(move || c.set(c.get() + 1));
    (rig, photo_view_rows)
}

/// A press of the row on the menu of the tile at `rank`. While the records are read nothing changes on screen: the choice
/// and the words are as before the press.
fn press_select_new(rig: &Rig, rank: usize) {
    rig.menu_on(rank);
    let words = crate::support::select_new_edited_label(crate::support::ManifestState::Ok);
    assert!(rig.row_enabled(&words), "the row is lit over the Library");
    let (chosen, said) = (rig.chosen(), rig.said.borrow().len());
    rig.press_row(&words);
    assert!(!rig.app.get_ctx_open(), "the menu closed");
    assert!(select_new_awaited(), "the records are read off the window's thread");
    assert_eq!((rig.chosen(), rig.said.borrow().len()), (chosen, said), "nothing changes before the answer");
}

/// The window's timer until the press's answer has arrived and is used, dropped or waits.
fn until_answered(rig: &Rig) {
    let end = Instant::now() + Duration::from_secs(60);
    while select_new_awaited() && !select_new_answer_waits() {
        rig.frame();
        assert!(Instant::now() < end, "the answer never came");
        std::thread::yield_now();
    }
    rig.frame();
}

/// A press of the row on the menu of the tile at `rank`, then the window's timer until its answer is taken.
fn select_new_on(rig: &Rig, rank: usize) {
    press_select_new(rig, rank);
    until_answered(rig);
    assert!(!select_new_awaited(), "the answer was taken");
}

/// THREE FOLDERS, TWO WITH A RECORD, the two below the window's view (their tiles never laid in view): the press reads
/// the whole file scope and chooses exactly the new and edited photos of the two, with the photo view's words; a folder
/// with no record adds nothing; the photo view's own row is not called. Then in the Library's full view, the same.
///
/// FALSIFIER (run red): `roll_select_new.rs`, `judge`: the `Edited` arm left out (the edited photo is not chosen).
#[test]
fn select_new_over_three_folders_chooses_the_new_and_edited_photos_of_those_with_a_record() {
    let (rig, photo_view_rows) = select_rig(&["a", "b", "c"], 150, &|root| {
        for s in ["a", "b", "c"] { std::fs::create_dir_all(root.join(s)).unwrap(); }
        record(&root.join("b"), 150, &[3], &[5]);
        record(&root.join("c"), 150, &[10, 11], &[]);
    });
    let below = rig.shown().layout.tile_rect(rig.rank_of("b", 0)).unwrap().y;
    assert!(below > f64::from(rig.app.get_roll_view_h()), "the recorded folders lie below the view");
    select_new_on(&rig, rig.rank_of("a", 0));
    let want = vec![rig.rank_of("b", 3), rig.rank_of("b", 5), rig.rank_of("c", 10), rig.rank_of("c", 11)];
    assert_eq!(rig.chosen(), want, "the new and edited photos of b and c, nothing of a");
    assert_eq!(rig.last_said(), "Selected 3 new + 1 edited (by size/date)");
    assert_eq!(photo_view_rows.get(), 0, "the photo view's row is not called");
    // The Library's full view.
    rig.ctrl("d");
    assert!(rig.chosen().is_empty());
    rig.app.set_immersive(true);
    flush();
    rig.frame();
    select_new_on(&rig, rig.rank_of("a", 1));
    assert_eq!(rig.chosen(), want, "the same in the full view");
    rig.app.set_immersive(false);
}

/// NO RECORD: with one folder shown, the photo view's own words; with several, "these folders"; the choice is kept.
///
/// FALSIFIER (run red): `roll_select_new.rs`, `select_new_landed`: the one folder's words whatever the count.
#[test]
fn select_new_with_no_record_says_so_for_one_folder_and_for_several() {
    let (rig, _) = select_rig(&["a"], 4, &|_| {});
    rig.click_with(rig.rank_of("a", 1), true, false);
    select_new_on(&rig, rig.rank_of("a", 0));
    assert_eq!(rig.last_said(), "Falcon didn't export this folder — nothing to compare against");
    assert_eq!(rig.chosen(), vec![rig.rank_of("a", 1)], "the choice is kept");
    drop(rig);
    let (rig, _) = select_rig(&["a", "b"], 4, &|_| {});
    select_new_on(&rig, rig.rank_of("b", 0));
    assert_eq!(rig.last_said(), "Falcon didn't export these folders — nothing to compare against");
    assert!(rig.chosen().is_empty());
}

/// RECORDS AND NOTHING NEW OR EDITED: the photo view's words, and the choice of three photos is kept as it was, with no
/// Restore offered (an answer of none is not a clear, and nothing was dropped).
///
/// FALSIFIER (run red): `roll_select_new.rs`: the `keys.is_empty()` arm removed (the empty answer goes on to
/// `choose_these`, which counts the three chosen photos as dropped and offers Restore for them).
#[test]
fn select_new_with_records_and_nothing_new_keeps_the_choice_and_says_so() {
    let (rig, _) = select_rig(&["a", "b"], 4, &|root| {
        for s in ["a", "b"] { std::fs::create_dir_all(root.join(s)).unwrap(); record(&root.join(s), 4, &[], &[]); }
    });
    let before = vec![rig.rank_of("b", 0), rig.rank_of("b", 1), rig.rank_of("b", 2)];
    for &r in &before { rig.click_with(r, true, false); }
    select_new_on(&rig, rig.rank_of("a", 0));
    assert_eq!(rig.last_said(), "Nothing new or edited in this folder");
    assert_eq!(rig.chosen(), before, "the three chosen photos stay chosen");
    assert!(!rig.app.get_toast_restore(), "no Restore: nothing was dropped");
}

/// PHOTOS ALREADY CHOSEN: the press replaces them, as the photo view's row replaces its selection, and since three or
/// more were dropped its words come with the Restore pill, which brings the earlier choice back.
///
/// FALSIFIER (run red): `roll_choice.rs`, `choose_these`: no Restore capture (`RESTORE` not set: the pill is not offered).
#[test]
fn select_new_replaces_photos_already_chosen_and_offers_them_back() {
    let (rig, _) = select_rig(&["a", "b"], 6, &|root| {
        for s in ["a", "b"] { std::fs::create_dir_all(root.join(s)).unwrap(); }
        record(&root.join("a"), 6, &[4], &[]);
    });
    let before = [rig.rank_of("b", 0), rig.rank_of("b", 1), rig.rank_of("b", 2), rig.rank_of("a", 0)];
    for &r in &before { rig.click_with(r, true, false); }
    select_new_on(&rig, rig.rank_of("a", 1));
    assert_eq!(rig.chosen(), vec![rig.rank_of("a", 4)], "replaced by the new photo");
    assert_eq!(rig.last_said(), "Selected 1 new");
    assert!(rig.app.get_toast_restore(), "the Restore pill is offered");
    assert!(choice::restore_pill(&rig.app, &rig.view), "the pill is the roll's");
    let mut want = before.to_vec();
    want.sort_unstable();
    assert_eq!(rig.chosen(), want, "Restore brings the earlier choice back");
}

// ── THE ANSWER ACTS AT ONCE, AND IS NEVER DROPPED WITHOUT A WORD (the owner, 13 December 2026: "11A for now") ─────────

/// The bell's list as the window's tick folds it: the roll's list-only sentences (`choice::set_note`, as
/// `library_bridge.rs` wires it, `operation_notices::note_in_list`) go into `pending`, and [`Bell::fold`] runs the real
/// fold (`operation_notices::step_notifs`). The cards the roll raises share its countdown cells.
struct Bell {
    pending: Rc<RefCell<Vec<crate::tick::NotifEntry>>>,
    log: RefCell<std::collections::VecDeque<crate::tick::NotifEntry>>,
    unread: Cell<i32>,
    counts_unread: Rc<Cell<bool>>,
    left: Rc<Cell<i32>>,
    prev: Cell<Option<Instant>>,
}
impl Bell {
    /// One tick's fold of the pending entries into the list (and the card's countdown).
    fn fold(&self, app: &ui::MainWindow) {
        crate::operation_notices::step_notifs(
            app, Instant::now(), &RefCell::new(String::new()), &RefCell::new(String::new()),
            &std::sync::Mutex::<Option<crate::support::OpResult>>::new(None), &self.pending, &self.log, &self.unread,
            &self.left, &Cell::new(0), &slint::VecModel::<crate::ui::NotifRow>::default(),
            &std::sync::atomic::AtomicBool::new(false), &RefCell::new(String::new()), &self.counts_unread, &self.prev,
            &RefCell::new(crate::support::FileHistory::default()), &|| None,
        );
        flush();
    }
    /// The list's sentences, newest first.
    fn list(&self) -> Vec<String> {
        self.log.borrow().iter().map(|e| e.text.clone()).collect()
    }
}

/// The roll's voice as `library_bridge.rs` wires it, through the real card raisers (`show_transient_toast`,
/// `show_ask_toast`), so the card on screen is the real one, and the real way into the bell's list only; each sentence
/// said on a card is recorded in `said` too.
fn real_voice(rig: &Rig) -> Bell {
    let bell = Bell {
        pending: Rc::default(), log: RefCell::default(), unread: Cell::new(0), counts_unread: Rc::default(),
        left: Rc::default(), prev: Cell::new(None),
    };
    let (tcu, tleft) = (bell.counts_unread.clone(), bell.left.clone());
    let (s1, s2, c1, l1) = (rig.said.clone(), rig.said.clone(), tcu.clone(), tleft.clone());
    choice::set_voice(choice::Voice {
        say: Box::new(move |a, t, ms| { crate::show_transient_toast(a, &c1, &l1, t, ms); s1.borrow_mut().push(t.to_owned()) }),
        ask: Box::new(move |a, t| { crate::show_ask_toast(a, &tcu, &tleft, t); s2.borrow_mut().push(t.to_owned()) }),
    });
    let pending = bell.pending.clone();
    choice::set_note(Box::new(move |_, t| crate::operation_notices::note_in_list(&pending, t)));
    bell
}

/// Two folders, a with a record in which its photo 4 is new, the real card raisers and the bell's list.
fn late_rig() -> (Rig, Bell) {
    let (rig, _) = select_rig(&["a", "b"], 6, &|root| {
        for s in ["a", "b"] { std::fs::create_dir_all(root.join(s)).unwrap(); }
        record(&root.join("a"), 6, &[4], &[]);
    });
    let bell = real_voice(&rig);
    (rig, bell)
}

/// The words of an answer not applied because the person changed the selection (the main session's first words).
const CHANGED: &str = "Select new / edited was not applied: you changed the selection.";
/// The words of an answer not applied because the Library was left or shows other photos (the same).
const OTHER: &str = "Select new / edited was not applied: the Library shows other photos now.";

/// THE CHOICE CHANGED AFTER THE PRESS: the answer is not applied, the newer choice stays, and its card says why.
///
/// FALSIFIER (run red): `roll_select_new.rs`, `select_new_fate`: the comparison of the person's changes left out (the
/// answer replaces the newer choice). Before 13 December 2026 this row pinned a drop without a word.
#[test]
fn select_new_s_answer_is_not_applied_over_a_choice_made_after_the_press_and_says_so() {
    let (rig, _bell) = late_rig();
    rig.click_with(rig.rank_of("b", 0), true, false);
    press_select_new(&rig, rig.rank_of("a", 1));
    rig.click_with(rig.rank_of("b", 1), true, false);
    until_answered(&rig);
    assert!(!select_new_awaited(), "ended, not waiting");
    assert_eq!(rig.chosen(), vec![rig.rank_of("b", 0), rig.rank_of("b", 1)], "the newer choice stays");
    assert_eq!(rig.last_said(), CHANGED, "its card says why");
    assert_eq!(rig.app.get_toast_text().as_str(), CHANGED);
}

/// A QUESTION CARD, one that showed at the press and one raised after it (the Library's rating question for three chosen
/// photos): the answer is applied at once, the question still shows, unchanged and still armed, its [Yes] still rates
/// the three photos it asked about (not the photo the answer chose), the answer's words are in the bell's list and no
/// second card showed.
///
/// FALSIFIER (run red): `roll_select_new.rs`, `select_new_landed`: `quiet` false whatever is on screen (the answer's words
/// take the question's place). Before 13 December 2026 this row pinned a drop for the later question and a wait for the
/// earlier one.
#[test]
fn select_new_s_answer_is_applied_under_a_question_card_which_stays_and_still_acts() {
    let (rig, bell) = late_rig();
    let three = vec![rig.rank_of("b", 0), rig.rank_of("b", 1), rig.rank_of("b", 2)];
    // The question that showed at the press rates 3 stars, the one raised after it 4.
    for (before, stars) in [(true, 3u8), (false, 4u8)] {
        let question = crate::support::bulk_rate_ask(3, i32::from(stars));
        rig.ctrl("d");
        for &r in &three { rig.click_with(r, true, false); }
        if before { rig.key(&stars.to_string()); }
        press_select_new(&rig, rig.rank_of("a", 1));
        if !before { rig.key(&stars.to_string()); }
        assert_eq!(rig.app.get_toast_text().as_str(), question, "the rating question is asked ({before})");
        let (said, listed) = (rig.said.borrow().len(), bell.list().len());
        until_answered(&rig);
        assert!(!select_new_awaited(), "applied at once ({before})");
        assert_eq!(rig.chosen(), vec![rig.rank_of("a", 4)], "the new photo is chosen ({before})");
        bell.fold(&rig.app);
        assert_eq!(rig.app.get_toast_text().as_str(), question, "the question still shows, its words unchanged ({before})");
        assert!(rig.app.get_toast_show() && rig.app.get_toast_bulk_ask(), "and it can still be answered ({before})");
        assert_eq!(rig.said.borrow().len(), said, "no second card ({before})");
        assert_eq!(bell.list().len(), listed + 1, "one entry in the list ({before})");
        assert_eq!(bell.list()[0], "Selected 1 new", "the answer's words, in the list ({before})");
        let ask = crate::support::take_bulk_ask().expect("the question's capture");
        choice::ask_yes(&rig.app, &rig.view, &ask, &rig.notices);
        assert!(three.iter().all(|&r| rig.bits(r) & 7 == stars), "[Yes] rated the three it asked about ({before})");
        assert_eq!(rig.bits(rig.rank_of("a", 4)) & 7, 0, "not the photo the answer chose ({before})");
    }
}

/// A DIALOG UP when the answer arrives: the answer waits, its words too; when the dialog has closed it is used.
///
/// FALSIFIER (run red): `roll_select_new.rs`, `select_new_fate`: a dialog not waited for (the answer is used at once,
/// `choose_these` finds the dialog up, and the answer is lost).
#[test]
fn select_new_s_answer_waits_for_a_dialog_and_is_used_after_it() {
    let (rig, _bell) = late_rig();
    press_select_new(&rig, rig.rank_of("a", 1));
    crate::test_rig::ask_confirm(&rig.app, crate::confirm_dialog::ConfirmKind::EmptyRejected);
    flush();
    let said = rig.said.borrow().len();
    until_answered(&rig);
    rig.frames(3);
    assert!(select_new_answer_waits(), "the answer waits while the dialog is up");
    assert!(rig.chosen().is_empty());
    assert_eq!(rig.said.borrow().len(), said, "nothing is said under the dialog");
    rig.app.set_confirm_kind(0);
    flush();
    rig.frame();
    assert!(!select_new_awaited());
    assert_eq!(rig.chosen(), vec![rig.rank_of("a", 4)], "the dialog closed: the new photo is chosen");
    assert_eq!(rig.last_said(), "Selected 1 new");
}

/// A PLAIN MESSAGE on screen when the answer arrives (one raised after the press): the answer is applied, the message
/// stays, and the answer's words are in the bell's list only.
///
/// FALSIFIER (run red): `roll_select_new.rs`, `select_new_landed`: `quiet` false whatever is on screen (the answer's words
/// take the message's place). Before 13 December 2026 this row pinned that replacement.
#[test]
fn select_new_s_answer_leaves_a_plain_message_on_screen_and_goes_into_the_list() {
    let (rig, bell) = late_rig();
    press_select_new(&rig, rig.rank_of("a", 1));
    crate::show_transient_toast(&rig.app, &bell.counts_unread, &bell.left, "A plain message", 5_000);
    until_answered(&rig);
    assert!(!select_new_awaited());
    assert_eq!(rig.chosen(), vec![rig.rank_of("a", 4)], "the new photo is chosen");
    bell.fold(&rig.app);
    assert_eq!(rig.app.get_toast_text().as_str(), "A plain message", "the message stays");
    assert!(rig.app.get_toast_show());
    assert_eq!(bell.list(), vec!["Selected 1 new".to_owned()], "the answer's words, in the list only");
    assert_eq!(bell.unread.get(), 1, "the bell counts it");
}

/// THE LIBRARY LEFT after the press: the answer is not applied, and its card says so, when it arrives while the photo view
/// is shown and when the Library is shown again before it arrives; nothing is chosen.
///
/// FALSIFIER (run red): `roll_choice.rs`, `surface_left`: the `select_new::left()` call left out (the answer is applied
/// once the Library is shown again). Before 13 December 2026 this row pinned a drop without a word.
#[test]
fn select_new_s_answer_is_not_applied_when_the_library_was_left_and_says_so() {
    let (rig, _bell) = late_rig();
    // Left, and the answer arrives while the photo view is shown.
    press_select_new(&rig, rig.rank_of("a", 1));
    library(&rig.app, false);
    until_answered(&rig);
    assert!(!select_new_awaited(), "ended while the photo view is shown");
    assert_eq!(rig.last_said(), OTHER, "its card says why");
    library(&rig.app, true);
    rig.frames(2);
    assert!(rig.chosen().is_empty(), "nothing chosen");
    rig.app.set_toast_show(false);
    rig.said.borrow_mut().clear();
    // Left and shown again (the window's tick tells the surfaces, `library_bridge::frame_mount`) before it arrives.
    press_select_new(&rig, rig.rank_of("a", 1));
    library(&rig.app, false);
    choice::surface_left(&rig.app, true);
    library(&rig.app, true);
    choice::surface_left(&rig.app, false);
    until_answered(&rig);
    assert!(!select_new_awaited(), "ended: the Library was left after the press");
    assert!(rig.chosen().is_empty(), "nothing chosen");
    assert_eq!(rig.last_said(), OTHER, "its card says why");
}

// The rows of 13 December 2026 that are new (the add-then-remove Ctrl-click, a click taken as an open, a Restore card, a
// notice with a button, a dialog over a notice, another arrangement, Falcon's own keeping in step), on this rig.
#[path = "roll_select_new_late_tests.rs"]
mod late;

/// THE PHOTO VIEW'S ROW IS UNCHANGED: over the open folder it is lit only with the folder's record and never in Compare or
/// immersive, and its press calls the photo view's own handler; over the Library it is lit in each of those states and
/// never calls that handler.
///
/// FALSIFIER (run red): `photo_menu_core.rs`, `view`: the Select new row lit for every source (`true`).
#[test]
fn the_photo_view_s_select_new_row_is_unchanged() {
    use crate::photo_menu::{self as pm, Row, Source};
    let app = crate::test_rig::boot(1200.0, 800.0);
    let called = Rc::new(Cell::new(0));
    let c = called.clone();
    app.on_select_new_edited(move || c.set(c.get() + 1));
    let lit = |app: &ui::MainWindow, source: Source, has: Option<bool>, roll: bool| {
        let mut f = pm::MenuFacts::at_rest(app);
        f.has_manifest = has;
        f.roll = roll.then(pm::RollFacts::at_rest);
        pm::view(Row::SelectNew, source, &f, &app.get_menu_live()).enabled
    };
    for (compare, immersive) in [(false, false), (true, false), (false, true)] {
        app.set_compare(compare);
        app.set_immersive(immersive);
        flush();
        let open = !compare && !immersive;
        assert_eq!(lit(&app, Source::PhotoView, Some(true), false), open, "the open folder with a record: {compare} {immersive}");
        assert!(!lit(&app, Source::PhotoView, Some(false), false), "the open folder without a record: dimmed");
        assert!(lit(&app, Source::LibraryTile, None, true), "over the Library: lit");
        assert!(lit(&app, Source::LibraryReviewTile, None, true), "the Review tile's menu over the Library: lit");
    }
    app.set_compare(false);
    app.set_immersive(false);
    pm::set_facts(&app, |f| f.has_manifest = Some(true));
    app.set_ctx_open(true);
    flush();
    assert_eq!(pm::perform(&app, Row::SelectNew, 0, pm::Via::Click), pm::Performed::Done { close: false });
    assert_eq!(called.get(), 1, "the photo view's row calls its own handler");
}

/// MEASURE (by hand: `--ignored`; the main session's question "how long for a Library of many folders"): the reading
/// alone (`judge`, the worker's work, called here directly on the test's thread) of one press
/// over the owner's library's shape, 82 folders of 551 photos (45182), EVERY
/// folder with a record, so that every photo's file is looked up, and none new or edited. Local files made in the temp
/// folder, so the system has their facts at hand, as after the Library's own walk has listed them. It leaves out the
/// worker's start and the answer's way back to the window, the choosing on the window's thread that follows,
/// a disk not read lately, a cloud drive and many matches. A folder
/// without a record costs, in the normal case, the few ordinary file-system calls of `library_open::export_record`
/// instead (the folder's and the record's cloud checks, the record's size and its read that finds none; the system can often
/// answer them from memory, and a folder or record only in the cloud stops at its check), and none for its photos.
#[test]
#[ignore = "a measurement, run by hand"]
fn measure_select_new_over_82_folders_of_45000_photos() {
    let root = std::env::temp_dir().join(format!("falcon-selnew-measure-{}", std::process::id()));
    let mut folders = Vec::new();
    for f in 0..82u32 {
        let dir = root.join(format!("f{f:02}"));
        std::fs::create_dir_all(&dir).unwrap();
        record(&dir, 551, &[], &[]);
        let shots: Vec<crate::Shot> = (0..551).map(|i| {
            let name = format!("p{i:06}");
            crate::Shot { id: i, jpg: Some(dir.join(format!("{name}.jpg"))), has_raw: false, has_jpg: true, raw: None,
                kind: falcon_decode::SrcKind::Jpeg, cloud_placeholder: false, sniffed: None, name }
        }).collect();
        let node = crate::roll_model::Node::saving_fixture(f, dir, &shots);
        folders.push((node.record.folder, node.path.clone(), node.record.clone()));
    }
    let t = Instant::now();
    let judged = crate::roll_view::select_new_judge(&folders);
    let took = t.elapsed();
    eprintln!("select new / edited: 82 folders, 45182 photos, every folder with a record: {} ms", took.as_millis());
    assert_eq!((judged.records, judged.photos.len()), (82, 0));
    let _ = std::fs::remove_dir_all(&root);
}
