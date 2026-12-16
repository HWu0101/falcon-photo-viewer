//! The "Sync ratings to XMP" switch over the Library and over several folders (`xmp_catch_up.rs`; the briefs ROWXMP and
//! ROWXMP2; the owner, 7 December 2026: "if the user wants to sync, it syncs, what's all that graying out for"). A child
//! module of `roll_marks_tests.rs` (its generated folders and rig: the real roll walking real folders in the temp
//! folder, every folder holding photos of the same names, and the real manager). The switch's two callbacks are wired
//! by the app's own `xmp_catch_up::wire` over the rig's pieces; the Review panel's switch is clicked where it is drawn,
//! the Mac's row is lit and pressed through `menu_bar_target` and `menu_bar_command` (the macOS pump's calls), the
//! dialog is answered through its one dispatcher. Each row names the edit that makes it fail.
use super::*;
use crate::{
    confirm_dialog::{self, ConfirmKind, Via},
    library_saving::LibraryMark,
    menubar_model::{self as mm, MenuSnapshot},
    roll_view::{menu_bar_command, menu_bar_target},
    support::WriteMsg,
    xmp_catch_up,
};
use i_slint_core::items::PointerEventButton;
use std::collections::HashMap;

/// The folder `shoot`'s saved review data: these photos with these stars, written behind the roll's back (no tile has
/// read them).
fn rate_on_disk(rig: &Rig, shoot: &str, stars: &[(&str, u8)]) {
    let photos: serde_json::Map<String, serde_json::Value> =
        stars.iter().map(|&(name, n)| (name.to_owned(), serde_json::json!({ "rating": n }))).collect();
    let review = serde_json::json!({ "photos": photos });
    fs::write(crate::support::review_write_target(&rig.tree.root.join(shoot)), serde_json::to_vec(&review).unwrap()).unwrap();
}

/// The photo files the roll lists (`pNNNNNN.jpg`, empty), made on disk in these folders: a sidecar is written only
/// beside a file that is there.
fn files(rig: &Rig, shoots: &[&str], per: usize) {
    for shoot in shoots {
        for i in 0..per { fs::write(rig.tree.root.join(shoot).join(format!("p{i:06}.jpg")), []).unwrap(); }
    }
}

/// The sidecar of the photo `name` of the folder `shoot` (its finished file, `name.jpg.xmp`).
fn sidecar(rig: &Rig, shoot: &str, name: &str) -> PathBuf {
    falcon_decode::sidecar_path_for(&rig.tree.root.join(shoot).join(format!("{name}.jpg")), false)
}

/// What a sidecar says (`None`: no sidecar), once the writer has written what was queued.
fn said(path: &Path) -> Option<String> {
    crate::support::writer_barrier(Duration::from_secs(10));
    falcon_decode::sidecar_rating(path)
}

/// The switch wired by the app's own `wire` over the roll and a photo view: `photo`'s list of several folders, or an
/// empty photo view (no photo parked behind the Library).
fn wired(rig: &Rig, photo: Option<&Photo>) -> Rc<xmp_catch_up::Parts> {
    let (shots, review, folders) = match photo {
        Some(p) => (p.list.clone(), p.store.clone(), p.table.clone()),
        None => {
            let table = Rc::new(crate::folder_table::FolderTable::new());
            table.land_open("X:/elsewhere", false);
            let store = Rc::new(crate::review_store::ReviewStore::new(table.clone()));
            store.install(Arc::new(crate::identity::ShotIndex::first(0)), Vec::new(), Vec::new());
            let list = crate::identity::LiveList::new(Arc::new(Vec::new()), Arc::new(crate::identity::ShotIndex::first(0)));
            (Arc::new(Mutex::new(list)), store, table)
        }
    };
    rig.app.set_xmp_sync(false);
    xmp_catch_up::wire(&rig.app, xmp_catch_up::Parts {
        state: Default::default(), confirm: crate::test_rig::confirm_state(), roll: rig.view.clone(), shots, review, folders,
        notices: Rc::default(),
    })
}

/// The window's tick (the roll's frame and the switch's step) until `done`, at most twenty seconds.
fn ticks_until(rig: &Rig, what: &str, done: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        xmp_catch_up::frame(&rig.app);
        rig.frame();
        if done() { return; }
        assert!(Instant::now() < end, "never: {what}");
        std::thread::yield_now();
    }
}

/// Ticks until the press's count has been taken in: the question is up or the switch is on.
fn until_answered(rig: &Rig) {
    ticks_until(rig, "the question or the switch on", || {
        rig.app.get_confirm_kind() == ConfirmKind::WriteSidecars as i32 || rig.app.get_xmp_sync()
    });
}

/// The question as drawn: its count and its title.
fn asked() -> (i32, String) {
    let spec = crate::test_rig::confirm_state().published().clone();
    (spec.count, spec.title.to_string())
}

/// The Mac's bar as the tick builds it with the Library shown and NO photo in the photo view.
fn bar(rig: &Rig) -> MenuSnapshot {
    MenuSnapshot { library: Some(menu_bar_target(&rig.app, &rig.view).expect("the Library is shown")), ..Default::default() }
}

/// Presses the Mac's row as the pump does while the Library is shown.
fn press_row(rig: &Rig) {
    let command = mm::library_route(mm::TAG_XMP, Some(&bar(rig)));
    assert!(menu_bar_command(&rig.app, &rig.view, &rig.notices, command, false), "the Library's arm takes the row");
    flush();
}

/// Clicks the Review panel's switch where it is drawn over the Library.
fn click_switch(rig: &Rig) {
    rig.app.set_sel_open(true);
    flush();
    rig.frame();
    crate::test_rig::find(&rig.app, "MainWindow::selwrap / ReviewPanel::xmpta").into_iter().next()
        .expect("the panel's XMP switch over the Library").mock_single_click(PointerEventButton::Left);
    flush();
}

/// The dialog's button `n` (0 Cancel, 1 Write sidecars), through its one dispatcher.
fn answer(rig: &Rig, n: usize) {
    confirm_dialog::answer(&rig.app, &crate::test_rig::confirm_state(), Via::Button(n));
    flush();
}

/// The opening engine bound as `main.rs` binds it, holding the roll's whole order opened at the photo of `rank` (the
/// photo list a person can step through from there).
fn opened_at(rig: &Rig, rank: usize) -> Rc<RefCell<crate::library_open::OpenSession>> {
    let open = Rc::new(RefCell::new(crate::library_open::OpenSession::new(Arc::new(|| {}))));
    crate::library_open::bind(&open);
    assert!(open.borrow_mut().open_at_rank(rig.shown(), rank).unwrap(), "the list opened");
    open
}

/// The roll's index of the folder `shoot`.
fn ix(rig: &Rig, shoot: &str) -> u32 {
    *rig.shown().folders.iter().find(|(_, n)| n.path.ends_with(shoot)).expect("the folder").0
}

/// OFF TO ON OVER A LIBRARY OF THREE FOLDERS, two holding rated photos and every folder the same names (the briefs'
/// ROWXMP 3.2 and ROWXMP2 item 4): the Mac's row is lit with no photo in the photo view and its press counts every
/// folder of the Library off the window's thread, from their saved review data (the tiles show none of it; the third
/// folder's tiles are not in view); the question counts the rated photos and names the two folders; Cancel leaves the
/// switch off and writes nothing; the Review panel's switch, clicked where it is drawn over the Library, asks again
/// through the same callback; the agreement writes each rated photo's sidecar in its own folder and creates nothing
/// else, then switches on; the third folder, which holds no rated photo and which the question does not count, is not
/// written to: its old star stays.
///
/// FALSIFIERS (run red, one build): `xmp_catch_up.rs`, `plan`: the saved review data never read (nothing is asked);
/// `confirm_dialog_core.rs`, kind 7's title: its folders' arm only from 99 folders (the old title over two) (both
/// ROWXMP's).
#[test]
fn over_the_library_the_switch_counts_every_folder_and_writes_only_the_folders_it_counts() {
    let rig = Rig::new(&["a", "b", "c"], 120);
    files(&rig, &["a", "b", "c"], 3);
    let _parts = wired(&rig, None);
    rate_on_disk(&rig, "a", &[("p000000", 3), ("p000001", 0)]);
    rate_on_disk(&rig, "b", &[("p000000", 5)]);
    let old = sidecar(&rig, "c", "p000001");
    falcon_decode::write_xmp_rating_sidecar(&old, 4).unwrap();
    assert_eq!(rig.bits(rig.rank_of("a", 0)), 0, "the tile shows no star: the count cannot come from it");
    assert!(mm::enabled_for(mm::TAG_XMP, &bar(&rig)), "the row is lit with the Library shown and no photo behind it");
    press_row(&rig);
    ticks_until(&rig, "the question", || rig.app.get_confirm_kind() == ConfirmKind::WriteSidecars as i32);
    assert_eq!(asked(), (2, "rated photos in 2 folders → write XMP sidecars".to_owned()));
    let spec = crate::test_rig::confirm_state().published().clone();
    assert!(spec.body.as_str().starts_with("Writes an .xmp sidecar beside each rated photo"), "the body as it was");
    assert!(!rig.app.get_xmp_sync(), "nothing switched before the answer");
    answer(&rig, 0);
    assert_eq!((rig.app.get_confirm_kind(), rig.app.get_xmp_sync()), (0, false), "Cancel: closed, the switch off");
    assert_eq!((said(&sidecar(&rig, "a", "p000000")), said(&sidecar(&rig, "b", "p000000"))), (None, None), "Cancel wrote nothing");
    assert_eq!(said(&old).as_deref(), Some("4"), "Cancel left the old star");
    // The Review panel's switch over the Library: the same callback, the same question.
    click_switch(&rig);
    ticks_until(&rig, "the question again", || rig.app.get_confirm_kind() == ConfirmKind::WriteSidecars as i32);
    answer(&rig, 1);
    assert_eq!((rig.app.get_confirm_kind(), rig.app.get_xmp_sync()), (0, true), "Write sidecars: closed, the switch on");
    assert_eq!(said(&sidecar(&rig, "a", "p000000")).as_deref(), Some("3"), "a's rated photo, in a");
    assert_eq!(said(&sidecar(&rig, "b", "p000000")).as_deref(), Some("5"), "b's photo of the same name, in b");
    assert_eq!(said(&old).as_deref(), Some("4"), "c holds no rated photo: not written to, its old star stays");
    for (shoot, name) in [("a", "p000001"), ("a", "p000002"), ("b", "p000001"), ("b", "p000002"), ("c", "p000000"), ("c", "p000002")] {
        assert_eq!(said(&sidecar(&rig, shoot, name)), None, "{shoot}/{name}: unrated, no sidecar created");
    }
}

/// THE STARS COUNTED ARE IN FOLDERS WHOSE TILES WERE NEVER LOADED: the only rated photo is the last of the third
/// folder, far below the view (its tile never drawn, its badge never read), and the question counts it, with the one
/// folder's own title (the existing one: only one folder of several holds rated photos).
///
/// FALSIFIER (run red): `xmp_catch_up.rs`, `asker`: the Library's folders cut to its first (`included.truncate(1)`,
/// the folder whose tiles are in view: nothing rated, the switch goes on with no question).
#[test]
fn a_rated_photo_in_a_folder_out_of_view_is_counted_and_one_folder_keeps_the_existing_title() {
    let rig = Rig::new(&["a", "b", "c"], 120);
    let _parts = wired(&rig, None);
    rate_on_disk(&rig, "c", &[("p000119", 2)]);
    let rank = rig.rank_of("c", 119);
    assert!(rig.shown().layout.tile_rect(rank).is_some_and(|t| t.y > rig.app.get_roll_band_y() as f64 + 4_000.0),
        "the photo's tile lies far below the view");
    press_row(&rig);
    ticks_until(&rig, "the question", || rig.app.get_confirm_kind() == ConfirmKind::WriteSidecars as i32);
    assert_eq!(asked(), (1, "rated photo → write XMP sidecar".to_owned()));
    answer(&rig, 0);
}

/// NO RATED PHOTO: the row's press switches on with no question; ON TO OFF with the Library shown: at once, no
/// question; A DIALOG UP: the row is dark and its press does nothing.
///
/// FALSIFIER (run red): `roll_menubar.rs`, `menu_bar_command`: the Xmp arm's `row_acts` gate dropped (the press acts
/// under a dialog).
#[test]
fn with_nothing_rated_the_row_switches_on_at_once_off_at_once_and_waits_for_a_dialog() {
    let rig = Rig::new(&["a", "b"], 3);
    let _parts = wired(&rig, None);
    press_row(&rig);
    ticks_until(&rig, "the switch on", || rig.app.get_xmp_sync());
    assert_eq!(rig.app.get_confirm_kind(), 0, "nothing asked");
    crate::test_rig::ask_confirm(&rig.app, ConfirmKind::MoveRejects);
    flush();
    assert!(!mm::enabled_for(mm::TAG_XMP, &bar(&rig)), "a dialog up: the row is dark");
    press_row(&rig);
    assert!(rig.app.get_xmp_sync(), "and its press did nothing");
    rig.app.set_confirm_kind(0);
    flush();
    assert!(mm::enabled_for(mm::TAG_XMP, &bar(&rig)), "the dialog gone: lit again");
    press_row(&rig);
    assert!(!rig.app.get_xmp_sync(), "on to off at once");
    assert_eq!(rig.app.get_confirm_kind(), 0, "with no question");
}

/// ROWXMP2 ITEM 1: WHILE THE PHOTO VIEW OPENS A FOLDER BEHIND THE LIBRARY, the Mac's row is lit (no dialog is up), its
/// press asks the question, "Write sidecars" writes and switches on, and the Review panel's switch switches off; in the
/// photo view the switch still waits for its folder.
///
/// FALSIFIER (run red, `rowxmp2-red`): `xmp_catch_up.rs`, `row_acts`: `&& !app.get_opening_photo()` added (the row
/// dark while the photo view opens a folder).
#[test]
fn over_the_library_the_row_and_the_switch_do_not_wait_for_the_photo_view_opening_a_folder() {
    let rig = Rig::new(&["a", "b"], 3);
    files(&rig, &["a"], 3);
    let _parts = wired(&rig, None);
    rate_on_disk(&rig, "a", &[("p000000", 3)]);
    rig.app.set_opening_photo(true);
    flush();
    assert!(mm::enabled_for(mm::TAG_XMP, &bar(&rig)), "the row is lit while the photo view opens a folder");
    press_row(&rig);
    ticks_until(&rig, "the question", || rig.app.get_confirm_kind() == ConfirmKind::WriteSidecars as i32);
    answer(&rig, 1);
    assert_eq!((rig.app.get_confirm_kind(), rig.app.get_xmp_sync()), (0, true), "Write sidecars: closed, the switch on");
    assert_eq!(said(&sidecar(&rig, "a", "p000000")).as_deref(), Some("3"));
    click_switch(&rig);
    assert!(!rig.app.get_xmp_sync(), "the panel's switch: on to off");
    library(&rig.app, false);
    rig.app.invoke_toggle_xmp_sync();
    flush();
    assert_eq!((rig.app.get_xmp_sync(), rig.app.get_confirm_kind()), (false, 0), "the photo view waits for its folder");
    rig.app.set_opening_photo(false);
}

/// ROWXMP2 ITEM 2: A STAR GIVEN AFTER THE PRESS, BEFORE ITS COUNT IS TAKEN IN: the count is not used; it is counted
/// again on what is shown now, and the question counts the new star and names its folder too.
///
/// FALSIFIER (run red, `rowxmp2-red`): `xmp_catch_up.rs`, `arrived`: `|| marks() != counted.marks` dropped (the old
/// count asked: one photo, the one folder's title).
#[test]
fn a_star_given_while_the_count_runs_is_counted_again() {
    let rig = Rig::new(&["a", "b", "c"], 3);
    let _parts = wired(&rig, None);
    rate_on_disk(&rig, "a", &[("p000000", 3)]);
    press_row(&rig);
    rig.outline(rig.rank_of("c", 1));
    rig.key("2");
    assert_eq!(rig.bits(rig.rank_of("c", 1)) & 7, 2, "the star given in the Library");
    until_answered(&rig);
    assert_eq!(asked(), (2, "rated photos in 2 folders → write XMP sidecars".to_owned()), "the new star counted, its folder named");
    answer(&rig, 0);
}

/// ROWXMP2 ITEM 2: THE LIBRARY'S FOLDER CHANGED BEFORE THE COUNT IS TAKEN IN (the Library now shows one folder of the
/// three): counted again on what is shown now; the question names that folder's photos alone, and the agreement writes
/// there alone.
///
/// FALSIFIER (run red, `rowxmp2-red`): `xmp_catch_up.rs`, `arrived`: the publication's check `false` (the old count
/// asked: two folders).
#[test]
fn a_count_for_another_folder_of_the_library_is_counted_again_on_what_is_shown() {
    let rig = Rig::new(&["a", "b", "c"], 3);
    files(&rig, &["a", "b"], 3);
    let _parts = wired(&rig, None);
    rate_on_disk(&rig, "a", &[("p000000", 3)]);
    rate_on_disk(&rig, "b", &[("p000000", 5)]);
    press_row(&rig);
    let b = rig.tree.root.join("b");
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        rig.view.borrow_mut().frame(&rig.app, Some(b.as_path()));
        flush();
        if rig.view.borrow().shown_snapshot().is_some_and(|s| {
            s.progress == Progress::Finished && s.order.photos.len() == 3 && s.folders.values().all(|n| n.path.starts_with(&b))
        }) { break; }
        assert!(Instant::now() < end, "never: the Library on the one folder");
        std::thread::yield_now();
    }
    let end = Instant::now() + Duration::from_secs(20);
    while rig.app.get_confirm_kind() != ConfirmKind::WriteSidecars as i32 && !rig.app.get_xmp_sync() {
        xmp_catch_up::frame(&rig.app);
        rig.view.borrow_mut().frame(&rig.app, Some(b.as_path()));
        flush();
        assert!(Instant::now() < end, "never: the question");
        std::thread::yield_now();
    }
    assert_eq!(asked(), (1, "rated photo → write XMP sidecar".to_owned()), "the shown folder's photo alone");
    answer(&rig, 1);
    assert_eq!(said(&sidecar(&rig, "b", "p000000")).as_deref(), Some("5"));
    assert_eq!(said(&sidecar(&rig, "a", "p000000")), None, "the folder no longer shown is not written to");
}

/// The card a press gets when the person has left the view it was made in (the brief XMPSTAY, 4.1; the main session's
/// first wording).
const LEFT: &str = "Sync ratings to XMP was not turned on: you left the view where you turned it on.";

/// The notices the switch raised: each one's words and kind (0: informational).
fn cards(parts: &xmp_catch_up::Parts) -> Vec<(String, i32)> {
    parts.notices.borrow().iter().map(|n| (n.text.clone(), n.kind)).collect()
}

/// XMPSTAY 4.1 (ANSWER 6 A), REWORKED FROM ROWXMP2 ITEM 2 (the count was dropped without a word): THE PERSON LEFT THE
/// LIBRARY AND IS NOT BACK WHEN FALCON WOULD ASK: one informational card says sync was not turned on; nothing is asked
/// or written and the switch stays off; nothing more when the Library is shown again. The same with NOTHING rated:
/// the card, and the switch stays off (Falcon does not turn sync on for a view the person left).
///
/// FALSIFIER (run red, `xmpstay-red`): `xmp_catch_up.rs`, `left`: the card's push dropped (the press ends without a
/// word, as before).
#[test]
fn a_press_over_the_library_left_when_falcon_would_ask_gives_the_card_once() {
    let rig = Rig::new(&["a", "b"], 3);
    files(&rig, &["a"], 3);
    let parts = wired(&rig, None);
    rate_on_disk(&rig, "a", &[("p000000", 3)]);
    press_row(&rig);
    library(&rig.app, false);
    ticks_until(&rig, "the press ended", || !parts.state.waiting());
    assert_eq!((rig.app.get_confirm_kind(), rig.app.get_xmp_sync()), (0, false), "nothing asked, the switch off");
    assert_eq!(cards(&parts), vec![(LEFT.to_owned(), 0)], "one informational card");
    library(&rig.app, true);
    for _ in 0..5 { xmp_catch_up::frame(&rig.app); rig.frame(); }
    assert_eq!((rig.app.get_confirm_kind(), rig.app.get_xmp_sync()), (0, false), "and nothing when the Library is back");
    assert_eq!(cards(&parts).len(), 1, "the card once");
    assert_eq!(said(&sidecar(&rig, "a", "p000000")), None, "nothing written");
    // Nothing rated: the card again, and the switch stays off.
    rate_on_disk(&rig, "a", &[("p000000", 0)]);
    press_row(&rig);
    library(&rig.app, false);
    ticks_until(&rig, "the second press ended", || !parts.state.waiting());
    assert!(!rig.app.get_xmp_sync(), "nothing rated: the switch stays off");
    assert_eq!(cards(&parts), vec![(LEFT.to_owned(), 0), (LEFT.to_owned(), 0)], "its own card");
}

/// XMPSTAY 4.1: LEFT AND BACK BY THE TIME FALCON WOULD ASK: the count is taken in while the person is away and another
/// dialog is up (so Falcon would not ask yet); the person returns to the Library, the dialog closes: the question, and
/// no card.
///
/// FALSIFIER (run red, `xmpstay-red`): `xmp_catch_up.rs`, `left`: a dialog up ends the press (`return` in place of
/// keeping it: nothing asked on return).
#[test]
fn a_press_over_the_library_left_and_back_by_the_time_falcon_would_ask_is_asked() {
    let rig = Rig::new(&["a", "b"], 3);
    let parts = wired(&rig, None);
    rate_on_disk(&rig, "a", &[("p000000", 3)]);
    press_row(&rig);
    crate::test_rig::ask_confirm(&rig.app, ConfirmKind::MoveRejects);
    flush();
    library(&rig.app, false);
    ticks_until(&rig, "the count taken in", || !parts.state.counting());
    for _ in 0..5 { xmp_catch_up::frame(&rig.app); rig.frame(); }
    assert!(parts.state.waiting(), "the press waits");
    assert_eq!((rig.app.get_confirm_kind(), rig.app.get_xmp_sync()), (ConfirmKind::MoveRejects as i32, false));
    library(&rig.app, true);
    rig.app.set_confirm_kind(0);
    flush();
    ticks_until(&rig, "the question", || rig.app.get_confirm_kind() == ConfirmKind::WriteSidecars as i32);
    assert_eq!(asked(), (1, "rated photo → write XMP sidecar".to_owned()));
    assert!(cards(&parts).is_empty(), "no card");
    answer(&rig, 0);
}

/// XMPSTAY 4.1: THE COUNT ARRIVES WHILE ANOTHER DIALOG IS UP: that dialog stays and the press waits; once the dialog
/// closes, the question.
///
/// FALSIFIER (run red, `xmpstay-red`): `xmp_catch_up.rs`, `waited`: in the view, a dialog up or folders not all found
/// end the press (`return` in place of keeping it, as before).
#[test]
fn a_count_taken_in_while_another_dialog_is_up_is_asked_once_it_closes() {
    let rig = Rig::new(&["a", "b"], 3);
    let parts = wired(&rig, None);
    rate_on_disk(&rig, "a", &[("p000000", 3)]);
    press_row(&rig);
    crate::test_rig::ask_confirm(&rig.app, ConfirmKind::MoveRejects);
    flush();
    ticks_until(&rig, "the count taken in", || !parts.state.counting());
    for _ in 0..5 { xmp_catch_up::frame(&rig.app); rig.frame(); }
    assert!(parts.state.waiting(), "the press waits");
    assert_eq!((rig.app.get_confirm_kind(), rig.app.get_xmp_sync()), (ConfirmKind::MoveRejects as i32, false), "the other dialog stays");
    rig.app.set_confirm_kind(0);
    flush();
    ticks_until(&rig, "the question", || rig.app.get_confirm_kind() == ConfirmKind::WriteSidecars as i32);
    assert_eq!(asked(), (1, "rated photo → write XMP sidecar".to_owned()));
    assert!(cards(&parts).is_empty(), "no card");
    answer(&rig, 0);
}

/// A lister over the real folders whose listing of one folder (`shoot`) waits while `closed` holds: the Library still
/// finds its folders.
struct Held {
    real: Arc<Real>,
    shoot: &'static str,
    closed: std::sync::atomic::AtomicBool,
}
impl Lister for Held {
    fn root(&self, path: &Path) -> RootFacts {
        self.real.root(path)
    }
    fn list(&self, path: &Path, markers: &[&str], cancelled: &(dyn Fn() -> bool + Sync)) -> io::Result<WalkListing> {
        if path.ends_with(self.shoot) {
            while self.closed.load(Ordering::Acquire) {
                if cancelled() { return Err(io::ErrorKind::Interrupted.into()); }
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        self.real.list(path, markers, cancelled)
    }
}

/// The roll shown at `path` and framed there until `done` holds of its shown snapshot.
fn shown_at(rig: &Rig, path: &Path, what: &str, done: impl Fn(&RollSnapshot) -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        rig.view.borrow_mut().frame(&rig.app, Some(path));
        flush();
        if rig.view.borrow().shown_snapshot().is_some_and(|s| done(&s)) { return; }
        assert!(Instant::now() < end, "never: {what}");
        std::thread::yield_now();
    }
}

/// XMPSTAY 4.1: A PRESS WHILE THE LIBRARY STILL FINDS ITS FOLDERS (the third folder's listing held): the count is
/// taken in, nothing is asked and the press waits; once the folder is found, the question counts every folder's
/// rated photos, the third's too.
///
/// FALSIFIER (run red, `xmpstay-red`): `xmp_catch_up.rs`, `waited`: in the view, a dialog up or folders not all found
/// end the press (`return` in place of keeping it, as before).
#[test]
fn a_press_while_the_library_still_finds_its_folders_is_asked_once_they_are_found() {
    let tree = Real::new(&["a", "b", "c"], 3);
    let held = Arc::new(Held { real: tree.clone(), shoot: "c", closed: Default::default() });
    let lister = held.clone();
    let rig = Rig::over_with(tree, 9, move |root, w, s| RollModel::start(lister.clone(), root, app_walk_config(), w, s));
    let parts = wired(&rig, None);
    rate_on_disk(&rig, "a", &[("p000000", 3)]);
    rate_on_disk(&rig, "c", &[("p000001", 2)]);
    // The Library walks its top folder again with the third folder's listing held: one folder first, then the top.
    held.closed.store(true, Ordering::Release);
    let a = rig.tree.root.join("a");
    shown_at(&rig, &a, "the Library on one folder", |s| s.progress == Progress::Finished && s.folders.values().all(|n| n.path.starts_with(&a)));
    let root = rig.tree.root.clone();
    shown_at(&rig, &root, "the top folder still walking", |s| {
        s.progress != Progress::Finished && s.order.photos.len() == 6 && !s.folders.values().all(|n| n.path.starts_with(&a))
    });
    press_row(&rig);
    ticks_until(&rig, "the count taken in", || !parts.state.counting());
    for _ in 0..5 { xmp_catch_up::frame(&rig.app); rig.frame(); }
    assert!(parts.state.waiting(), "the press waits for the folders");
    assert_eq!((rig.app.get_confirm_kind(), rig.app.get_xmp_sync()), (0, false), "nothing asked yet");
    held.closed.store(false, Ordering::Release);
    ticks_until(&rig, "the question", || rig.app.get_confirm_kind() == ConfirmKind::WriteSidecars as i32);
    assert_eq!(asked(), (2, "rated photos in 2 folders → write XMP sidecars".to_owned()), "the third folder's star counted");
    assert!(cards(&parts).is_empty(), "no card");
    answer(&rig, 0);
}

/// REVIEW 281, D6: A PRESS OVER THE LIBRARY BEFORE ITS FIRST LISTING IS SHOWN (another Library just entered, its
/// folder's listing held): the press waits and nothing is asked; once the listing is shown the question counts it.
///
/// FALSIFIER: `xmp_catch_up.rs`, `again`: the arm `Asker::Nothing if app.get_library_mounted()` removed (the press
/// forgotten without a word: never waiting, never asked).
#[test]
fn a_press_before_the_librarys_first_listing_is_shown_waits_for_it_and_is_asked() {
    let tree = Real::new(&["a", "b"], 3);
    let held = Arc::new(Held { real: tree.clone(), shoot: "a", closed: Default::default() });
    let lister = held.clone();
    let rig = Rig::over_with(tree, 6, move |root, w, s| RollModel::start(lister.clone(), root, app_walk_config(), w, s));
    let parts = wired(&rig, None);
    rate_on_disk(&rig, "a", &[("p000000", 3)]);
    // The Library of the folder `a` is entered and its listing is held: nothing of it is shown yet.
    held.closed.store(true, Ordering::Release);
    let a = rig.tree.root.join("a");
    let frames = |n: usize| {
        for _ in 0..n {
            xmp_catch_up::frame(&rig.app);
            rig.view.borrow_mut().frame(&rig.app, Some(&a));
            flush();
        }
    };
    frames(3);
    assert!(rig.view.borrow().shown_snapshot().is_none(), "the row's ground: no listing of this Library shown yet");
    press_row(&rig);
    frames(5);
    assert!(parts.state.waiting(), "the press waits for the first listing");
    assert_eq!((rig.app.get_confirm_kind(), rig.app.get_xmp_sync()), (0, false), "nothing asked yet");
    held.closed.store(false, Ordering::Release);
    let end = Instant::now() + Duration::from_secs(20);
    while rig.app.get_confirm_kind() != ConfirmKind::WriteSidecars as i32 {
        frames(1);
        assert!(Instant::now() < end, "never: the question");
        std::thread::yield_now();
    }
    assert_eq!(asked().0, 1, "the folder's one rated photo");
    assert!(cards(&parts).is_empty(), "no card");
    answer(&rig, 0);
}

/// Restoring the old zero-rating branch adds a second sink and completion call and overwrites the other star.
#[test]
fn folder_writes_only_reports_and_writes_rated_photos() {
    let rig = Rig::new(&["a"], 2);
    files(&rig, &["a"], 2);
    let _parts = wired(&rig, None);
    rate_on_disk(&rig, "a", &[("p000000", 5)]);
    let rated = sidecar(&rig, "a", "p000000");
    let other = sidecar(&rig, "a", "p000001");
    falcon_decode::write_xmp_rating_sidecar(&other, 3).unwrap();
    let before = fs::read(&other).unwrap();

    press_row(&rig);
    until_answered(&rig);
    let (tx, rx) = std::sync::mpsc::channel();
    xmp_catch_up::TEST_WRITER.with(|w| *w.borrow_mut() = Some(tx));
    answer(&rig, 1);
    xmp_catch_up::TEST_WRITER.with(|w| w.borrow_mut().take());
    let WriteMsg::XmpCatchUp(writes) = rx.try_recv().unwrap() else { panic!("expected a folder catch-up") };
    let mut calls = Vec::new();
    let mut completed = Vec::new();
    writes.write(&mut |path, stars| {
        calls.push((path.to_owned(), stars));
        falcon_decode::write_xmp_rating_sidecar(path, stars).map(|_| ()).map_err(|e| io::Error::other(e.to_string()))
    }, &mut |path, result| {
        result.unwrap();
        completed.push(path.to_owned());
    });
    assert_eq!(calls, [(rated.clone(), 5)]);
    assert_eq!(completed, [rated]);
    assert_eq!(fs::read(&other).unwrap(), before);
}

/// ROWXMP2 ITEM 2, THROUGH THE WRITER THREAD (the writer's own loop, `support::writer_loop`, on a thread of the test's,
/// fed by the agreement's messages): a star changed while the question is up is written as it is then; a photo whose
/// file was removed meanwhile gets no sidecar; the other folder's star comes from its saved review data, read by the
/// writer.
///
/// FALSIFIERS (run red, `rowxmp2-red`): `xmp_catch_up.rs`, `run`: the stars held in memory not handed on (`stars:
/// None`: the saved "3" written); `FolderWrites::write`: the file's check dropped (the removed photo's sidecar made).
#[test]
fn the_agreement_writes_each_photo_as_it_is_then_on_the_writer_thread() {
    let rig = Rig::new(&["a", "b"], 3);
    files(&rig, &["a", "b"], 3);
    let _parts = wired(&rig, None);
    rate_on_disk(&rig, "a", &[("p000000", 3), ("p000001", 2)]);
    rate_on_disk(&rig, "b", &[("p000000", 5)]);
    let (tx, rx) = std::sync::mpsc::channel();
    xmp_catch_up::TEST_WRITER.with(|w| *w.borrow_mut() = Some(tx.clone()));
    let writes: Arc<Mutex<Vec<std::thread::ThreadId>>> = Arc::default();
    let w = writes.clone();
    let writer = std::thread::spawn(move || crate::support::writer_loop(rx, crate::support::write_atomic,
        move |p, n| {
            w.lock().unwrap().push(std::thread::current().id());
            falcon_decode::write_xmp_rating_sidecar(p, n).map(|_| ()).map_err(|e| io::Error::other(e.to_string()))
        },
        |_, _, _| panic!("a write failed"), crate::support::review_write_target, |_, _, _| {}));
    press_row(&rig);
    ticks_until(&rig, "the question", || rig.app.get_confirm_kind() == ConfirmKind::WriteSidecars as i32);
    assert_eq!(asked(), (3, "rated photos in 2 folders → write XMP sidecars".to_owned()));
    let s = rig.shown();
    let tile = s.file_photos().find(|p| p.key() == PhotoKey { folder: ix(&rig, "a"), row: 0 }).unwrap();
    rig._saving.borrow_mut().mark_one(tile, LibraryMark::Rating(1)).unwrap();
    fs::remove_file(rig.tree.root.join("a").join("p000001.jpg")).unwrap();
    answer(&rig, 1);
    assert!(rig.app.get_xmp_sync());
    let (ack, done) = std::sync::mpsc::channel();
    tx.send(WriteMsg::Barrier(ack)).unwrap();
    done.recv_timeout(Duration::from_secs(30)).expect("the writer wrote what was queued");
    xmp_catch_up::TEST_WRITER.with(|w| w.borrow_mut().take());
    drop(tx);
    writer.join().unwrap();
    assert_eq!(falcon_decode::sidecar_rating(&sidecar(&rig, "a", "p000000")).as_deref(), Some("1"), "the star as it was at the agreement");
    assert_eq!(falcon_decode::sidecar_rating(&sidecar(&rig, "a", "p000001")), None, "the removed photo: no sidecar");
    assert_eq!(falcon_decode::sidecar_rating(&sidecar(&rig, "b", "p000000")).as_deref(), Some("5"), "b's, from its saved data");
    let writes = writes.lock().unwrap();
    assert_eq!(writes.len(), 2, "two sidecars written");
    assert!(writes.iter().all(|&t| t != std::thread::current().id()), "on the writer's thread");
}

/// ROWXMP2 ITEM 3, AN EDITING SESSION: the session open for the folder holds a listing without a rated photo the
/// Library lists (a listing that moved before the session relisted; the photo's stars wait in the session's entries of
/// photos outside its listing): the photo is counted as rated, and its sidecar keeps its star.
///
/// FALSIFIER (run red, `rowxmp2-red`): `library_saving.rs`, `ratings_held`: the stars of the session's listing alone
/// (nothing rated: the switch goes on and nothing is written).
#[test]
fn a_rated_photo_outside_the_sessions_listing_is_counted_as_rated() {
    let rig = Rig::new(&["a"], 3);
    files(&rig, &["a"], 3);
    let _parts = wired(&rig, None);
    rate_on_disk(&rig, "a", &[("p000002", 4)]);
    let star = sidecar(&rig, "a", "p000002");
    falcon_decode::write_xmp_rating_sidecar(&star, 4).unwrap();
    let node = rig.shown().folders[&ix(&rig, "a")].clone();
    let short: Vec<Shot> = (0..2).map(|r| node.record.shot(&node.path, r)).collect();
    let fixture = crate::roll_model::Node::saving_fixture(node.ix, node.path.as_ref().clone(), &short);
    assert_eq!(fixture.record.folder, node.record.folder, "the same folder");
    let older = crate::roll_model::RollSnapshot::mark_fixture(std::collections::BTreeMap::from([(node.ix, fixture)]));
    rig._saving.borrow_mut().mark_one(older.file_photos().next().unwrap(), LibraryMark::Flag(true)).unwrap();
    press_row(&rig);
    until_answered(&rig);
    assert_eq!(asked(), (1, "rated photo → write XMP sidecar".to_owned()), "counted as rated");
    answer(&rig, 1);
    assert_eq!(said(&star).as_deref(), Some("4"), "its star kept");
}

/// ROWXMP2 ITEM 3, THE PHOTO VIEW'S OWN FOLDER BEHIND THE LIBRARY: its list holds two of the folder's three photos;
/// the third's stars wait in the folder's row (its entries of photos outside the list): the photo is counted as rated,
/// and its sidecar keeps its star.
///
/// FALSIFIER (run red, `rowxmp2-red`): `xmp_catch_up.rs`, `stars_in_memory`: the row's entries not merged (nothing
/// rated: the switch goes on and nothing is written).
#[test]
fn a_rated_photo_outside_the_photo_views_list_is_counted_as_rated() {
    let rig = Rig::new(&["a"], 3);
    files(&rig, &["a"], 3);
    let node = rig.shown().folders[&ix(&rig, "a")].clone();
    let table = Rc::new(crate::folder_table::FolderTable::new());
    let row = table.land_open(&node.path.to_string_lossy(), false);
    row.leftovers.borrow_mut().insert("p000002".into(), crate::support::Sel { rating: 4, ..Default::default() });
    let shots = Arc::new((0..2).map(|r| node.record.shot(&node.path, r)).collect::<Vec<_>>());
    let index = Arc::new(crate::identity::ShotIndex::first(2).owned_by(row.folder));
    let store = Rc::new(crate::review_store::ReviewStore::new(table.clone()));
    store.install(index.clone(), vec![0, 0], vec![0, 0]);
    let list = Arc::new(Mutex::new(crate::identity::LiveList::new(shots, index)));
    rig.app.set_xmp_sync(false);
    let _parts = xmp_catch_up::wire(&rig.app, xmp_catch_up::Parts {
        state: Default::default(), confirm: crate::test_rig::confirm_state(), roll: rig.view.clone(), shots: list,
        review: store, folders: table, notices: Rc::default(),
    });
    let star = sidecar(&rig, "a", "p000002");
    falcon_decode::write_xmp_rating_sidecar(&star, 4).unwrap();
    press_row(&rig);
    until_answered(&rig);
    assert_eq!(asked(), (1, "rated photo → write XMP sidecar".to_owned()), "counted as rated");
    answer(&rig, 1);
    assert_eq!(said(&star).as_deref(), Some("4"), "its star kept");
    assert_eq!(row.xmp_journal.borrow().get("p000002").copied(), Some(4), "its record reseeded with it");
}

/// THE PHOTO VIEW ON A LIST OF SEVERAL FOLDERS (a photo opened from the Library; the brief ROWXMP's 3.3 and 3.5): the
/// write door no longer holds the switch; its press asks the question over the list's folders; the agreement writes
/// each folder's sidecars and reseeds each folder's own record of what was synced with its own stars (the same name,
/// two values); with the switch on, a star given in the photo view reaches that photo's sidecar through the Library's
/// manager.
///
/// FALSIFIER (run red): `xmp_catch_up.rs`, `asker`: `Asker::Folder` for the photo view whatever its list (the one
/// folder's path: its store holds no stars and its catch-up is held for the list, so nothing is asked).
#[test]
fn the_photo_view_on_several_folders_asks_over_them_and_a_later_star_reaches_its_sidecar() {
    let rig = Rig::new(&["a", "b"], 3);
    files(&rig, &["a", "b"], 3);
    rate_on_disk(&rig, "a", &[("p000000", 3)]);
    rate_on_disk(&rig, "b", &[("p000000", 5)]);
    let _open = opened_at(&rig, 0);
    let photo = Photo::over(&rig);
    library(&rig.app, false);
    let _parts = wired(&rig, Some(&photo));
    assert!(crate::library_open::permit(crate::library_open::WriteAction::Xmp), "the door does not hold the switch");
    rig.app.invoke_toggle_xmp_sync();
    ticks_until(&rig, "the question", || rig.app.get_confirm_kind() == ConfirmKind::WriteSidecars as i32);
    assert_eq!(asked(), (2, "rated photos in 2 folders → write XMP sidecars".to_owned()));
    answer(&rig, 1);
    assert!(rig.app.get_xmp_sync());
    assert_eq!(said(&sidecar(&rig, "a", "p000000")).as_deref(), Some("3"));
    assert_eq!(said(&sidecar(&rig, "b", "p000000")).as_deref(), Some("5"));
    let record = |row: &crate::folder_table::FolderRow| row.xmp_journal.borrow().get("p000000").copied();
    assert_eq!((record(&photo.rows[0]), record(&photo.rows[1])), (Some(3), Some(5)), "each folder's own record");
    // With the switch on, a star in the photo view: through the manager, its rating pass, its sidecar.
    let (tx, rx) = std::sync::mpsc::channel();
    let journal = rig.tree.root.join("journal");
    let aw = rig.app.as_weak();
    photo._saving.borrow_mut().sync_ratings(
        move || aw.upgrade().is_some_and(|a| a.get_xmp_sync()),
        move |dir, bytes, changes| crate::support::submit_rated_via(Some(&tx), journal.clone(), dir, bytes, changes),
    );
    let pos = photo.position("b", "p000001");
    let notices = RefCell::new(Vec::new());
    assert!(crate::roll_view::photo_view_rate(&rig.app, &photo.list, &photo.store, pos, 2, true, &notices));
    crate::library_persistence::flush_ratings(&[rig.tree.root.join("b")]);
    let messages: Vec<WriteMsg> = rx.try_iter().collect();
    assert!(!messages.is_empty(), "the star's rating pass was submitted");
    let (wtx, wrx) = std::sync::mpsc::channel();
    for m in messages { wtx.send(m).unwrap(); }
    drop(wtx);
    crate::support::writer_loop(wrx, crate::support::write_atomic,
        |p, n| falcon_decode::write_xmp_rating_sidecar(p, n).map(|_| ()).map_err(|e| io::Error::other(e.to_string())),
        |_, _, _| panic!("a write failed"), crate::support::review_write_target, |_, _, _| {});
    assert_eq!(falcon_decode::sidecar_rating(&sidecar(&rig, "b", "p000001")).as_deref(), Some("2"), "the new star's sidecar");
}

/// ROWXMP2 ITEM 5: THE PHOTO VIEW'S LIST LEADS THROUGH MORE FOLDERS THAN ITS INSTALLED PART: the list was opened from
/// the Library's whole order of three folders, and only the first folder is installed around the current photo; the
/// press counts every folder of the list as the person can step through it, and the agreement writes in each.
///
/// FALSIFIER (run red, `rowxmp2-red`): `xmp_catch_up.rs`, `asker`: the one-folder route whenever the installed list
/// has one folder (`if !library_open::marks_through_library() { return Asker::Folder; }`: nothing rated there, the
/// switch goes on with no question).
#[test]
fn the_photo_view_counts_every_folder_its_list_leads_through_not_only_the_installed_part() {
    let rig = Rig::new(&["a", "b", "c"], 3);
    files(&rig, &["b", "c"], 3);
    rate_on_disk(&rig, "b", &[("p000000", 5)]);
    rate_on_disk(&rig, "c", &[("p000001", 2)]);
    let _open = opened_at(&rig, rig.rank_of("a", 0));
    let photo = Photo::of(&rig, |p| p.ends_with("a"), true);
    assert!(!crate::library_open::marks_through_library(), "one folder installed");
    library(&rig.app, false);
    let _parts = wired(&rig, Some(&photo));
    rig.app.invoke_toggle_xmp_sync();
    until_answered(&rig);
    assert_eq!(asked(), (2, "rated photos in 2 folders → write XMP sidecars".to_owned()), "b and c, beyond the installed part");
    answer(&rig, 1);
    assert_eq!(said(&sidecar(&rig, "b", "p000000")).as_deref(), Some("5"));
    assert_eq!(said(&sidecar(&rig, "c", "p000001")).as_deref(), Some("2"));
}

/// XMPSTAY 4.1: A PRESS IN THE PHOTO VIEW ON A LIST FROM THE LIBRARY, AND ANOTHER LIST OPENED BEFORE FALCON WOULD ASK
/// (the same opening engine opens the Library's order again at another photo): one card; nothing is asked about the
/// new list, nothing is written, the switch stays off.
///
/// FALSIFIER (run red, `xmpstay-red`): `xmp_catch_up.rs`, `here`: any list of the photo view taken as the one the
/// press was made on (`is_some()` for the opening's check: counted again on the new list and asked, as before).
#[test]
fn a_press_on_a_list_from_the_library_with_another_list_opened_by_then_gives_the_card() {
    let rig = Rig::new(&["a", "b"], 3);
    files(&rig, &["a", "b"], 3);
    rate_on_disk(&rig, "a", &[("p000000", 3)]);
    rate_on_disk(&rig, "b", &[("p000000", 5)]);
    let open = opened_at(&rig, 0);
    let photo = Photo::over(&rig);
    library(&rig.app, false);
    let parts = wired(&rig, Some(&photo));
    rig.app.invoke_toggle_xmp_sync();
    assert!(open.borrow_mut().open_at_rank(rig.shown(), rig.rank_of("b", 1)).unwrap(), "another list opened");
    ticks_until(&rig, "the press ended", || !parts.state.waiting());
    assert_eq!((rig.app.get_confirm_kind(), rig.app.get_xmp_sync()), (0, false), "nothing asked about the new list, the switch off");
    assert_eq!(cards(&parts), vec![(LEFT.to_owned(), 0)], "one card");
    assert_eq!((said(&sidecar(&rig, "a", "p000000")), said(&sidecar(&rig, "b", "p000000"))), (None, None), "nothing written");
}

/// ONE FOLDER, EXACTLY AS BEFORE: the photo view on one folder asks at once, with the window's `count-rated` and the
/// existing title, and its agreement writes the folder's sidecars and reseeds its record through `xmp_backfill`.
///
/// FALSIFIER (run red): `xmp_catch_up.rs`, `wire`: the agreement's one-folder arm dropped (`None => {}`: nothing
/// written, the switch stays off).
#[test]
fn the_photo_view_on_one_folder_asks_and_writes_as_before() {
    let rig = Rig::new(&["a"], 2);
    library(&rig.app, false);
    let node = rig.shown().folders.values().find(|n| n.path.ends_with("a")).unwrap().clone();
    let table = Rc::new(crate::folder_table::FolderTable::new());
    let row = table.land_open(&node.path.to_string_lossy(), false);
    let shots = Arc::new(node.record.shots(&node.path));
    let index = Arc::new(crate::identity::ShotIndex::first(shots.len()));
    let store = Rc::new(crate::review_store::ReviewStore::new(table.clone()));
    store.install(index.clone(), vec![3, 0], vec![0, 0]);
    let list = Arc::new(Mutex::new(crate::identity::LiveList::new(shots, index)));
    rig.app.set_xmp_sync(false);
    let _parts = xmp_catch_up::wire(&rig.app, xmp_catch_up::Parts {
        state: Default::default(), confirm: crate::test_rig::confirm_state(), roll: rig.view.clone(), shots: list,
        review: store, folders: table, notices: Rc::default(),
    });
    rig.app.set_count_rated(1);
    rig.app.invoke_toggle_xmp_sync();
    assert_eq!(rig.app.get_confirm_kind(), ConfirmKind::WriteSidecars as i32, "asked at once, as before");
    assert_eq!(asked(), (1, "rated photo → write XMP sidecar".to_owned()));
    answer(&rig, 1);
    assert!(rig.app.get_xmp_sync());
    assert_eq!(said(&sidecar(&rig, "a", "p000000")).as_deref(), Some("3"));
    assert_eq!(said(&sidecar(&rig, "a", "p000001")), None);
    assert_eq!(row.xmp_journal.borrow().get("p000000").copied(), Some(3), "its record reseeded");
}

/// XMPSTAY 4.2 (ANSWER 7 B): THE PHOTO VIEW ON ONE WHOLE FOLDER WITH NOTHING RATED, one photo's sidecar holding an old
/// star: the switch goes on with no question and the sidecar's bytes stay as they were; a star given afterwards
/// reaches its own sidecar through the open folder's save (`support::sync_xmp_ratings` over the folder's record, as
/// `RowView::sync_xmp` calls it), and the photo whose star did not change is still not written.
///
/// FALSIFIER: omit `reseed_xmp_journal` in `folder_on` and the next save writes the unchanged zero too.
#[test]
fn the_one_folder_with_nothing_rated_turns_on_writes_nothing_and_a_later_star_reaches_its_sidecar() {
    let rig = Rig::new(&["a"], 2);
    files(&rig, &["a"], 2);
    library(&rig.app, false);
    let node = rig.shown().folders.values().find(|n| n.path.ends_with("a")).unwrap().clone();
    let table = Rc::new(crate::folder_table::FolderTable::new());
    let row = table.land_open(&node.path.to_string_lossy(), false);
    let shots = Arc::new(node.record.shots(&node.path));
    let index = Arc::new(crate::identity::ShotIndex::first(shots.len()));
    let store = Rc::new(crate::review_store::ReviewStore::new(table.clone()));
    store.install(index.clone(), vec![0, 0], vec![0, 0]);
    let list = Arc::new(Mutex::new(crate::identity::LiveList::new(shots.clone(), index.clone())));
    rig.app.set_xmp_sync(false);
    let _parts = xmp_catch_up::wire(&rig.app, xmp_catch_up::Parts {
        state: Default::default(), confirm: crate::test_rig::confirm_state(), roll: rig.view.clone(), shots: list,
        review: store.clone(), folders: table, notices: Rc::default(),
    });
    let old = sidecar(&rig, "a", "p000000");
    falcon_decode::write_xmp_rating_sidecar(&old, 4).unwrap();
    let bytes = fs::read(&old).unwrap();
    rig.app.set_count_rated(0);
    rig.app.invoke_toggle_xmp_sync();
    assert_eq!((rig.app.get_xmp_sync(), rig.app.get_confirm_kind()), (true, 0), "on, with no question");
    crate::support::writer_barrier(Duration::from_secs(10));
    assert_eq!(fs::read(&old).unwrap(), bytes, "the old star's sidecar: its bytes as they were");
    assert_eq!(said(&sidecar(&rig, "a", "p000001")), None, "no sidecar made");
    store.edit(index.id_at(1).unwrap(), &|was| crate::review_store::Review { rating: 2, ..was }).expect("the star given");
    crate::support::sync_xmp_ratings(rig.app.get_xmp_sync(), &shots, &store.ratings(), &row.xmp_journal);
    assert_eq!(said(&sidecar(&rig, "a", "p000001")).as_deref(), Some("2"), "the star given afterwards reaches its sidecar");
    assert_eq!(fs::read(&old).unwrap(), bytes, "the photo whose star did not change: not written");
}

/// ONE FOLDER'S CATCH-UP LEAVES ANOTHER FOLDER'S RECORD INTACT: the catch-up of folder a reseeds a's record with a's
/// names alone; b's record, holding the same name with another value, is untouched.
///
/// FALSIFIER (run red): `xmp_catch_up.rs`, `reseed`: the open folder's record reseeded whatever the folder
/// (`Some(folders.row())` for `folders.row_of(folder.folder)`: one record for every folder's names, as one journal
/// over several folders would be).
#[test]
fn one_folder_s_catch_up_leaves_another_folder_s_record_intact() {
    let rig = Rig::new(&["a", "b"], 2);
    let s = rig.shown();
    let node = |shoot: &str| s.folders.values().find(|n| n.path.ends_with(shoot)).unwrap().clone();
    let (a, b) = (node("a"), node("b"));
    let table = crate::folder_table::FolderTable::new();
    let row_b = table.land_open(&b.path.to_string_lossy(), false);
    let row_a = table.keep_beside(&a.path.to_string_lossy());
    row_b.xmp_journal.borrow_mut().insert("p000000".into(), 4);
    let held = HashMap::from([(a.record.folder, HashMap::from([("p000000".to_owned(), 2u8)]))]);
    let plan = xmp_catch_up::plan(&[xmp_catch_up::Scope { node: a, rows: None }], true, held);
    assert_eq!((plan.folders.len(), plan.rated(), plan.rated_folders(), plan.waits()), (1, 1, 1, false));
    xmp_catch_up::reseed(&table, &plan.folders[0], None);
    let journal = |row: &crate::folder_table::FolderRow| row.xmp_journal.borrow().clone();
    assert_eq!(journal(&row_a), HashMap::from([("p000000".to_owned(), 2), ("p000001".to_owned(), 0)]));
    assert_eq!(journal(&row_b), HashMap::from([("p000000".to_owned(), 4)]), "b's record untouched");
}

#[path = "xmp_say_tests.rs"]
mod say_rows; // the brief XMPSAY: the card while folders are still found, and the folders whose ratings could not be read
