//! "Sync ratings to XMP" over several folders says when it is still finding folders, and when a folder's ratings could
//! not be read (`xmp_catch_up.rs`; the brief XMPSAY; the owner, 13 December 2026, answer 2: "(a)B", and for (b) "or just
//! B"). A child module of `xmp_catch_up_tests.rs` (its rig, its wiring of the switch and its helpers). The ten seconds
//! are the rows' clock (`State::backdate`): no row sleeps. On the code before this brief the rows do not compile (no
//! clock, no sentence for the dialog), so each row names the edit that makes it fail.
use super::*;

/// The card a press gets while it still waits for folders to be found, ten seconds after the person's press (the
/// main session's first wording).
const FINDING: &str = "Still finding folders. Falcon will ask about Sync ratings to XMP once they are found.";

/// The sentence for folders whose ratings could not be read, in English (the main session's first wording).
fn unread_en(n: usize) -> String {
    if n == 1 { "1 folder's ratings could not be read and was not counted.".to_owned() } else { format!("{n} folders' ratings could not be read and were not counted.") }
}

/// The same in Chinese (the builder's first wording, `zh-CN.json`).
fn unread_zh(n: usize) -> String {
    format!("{n} 个文件夹的评分无法读取，未计入。")
}

/// The window's tick (the switch's step and the roll's frame) `n` times.
fn tick(rig: &Rig, n: usize) {
    for _ in 0..n {
        xmp_catch_up::frame(&rig.app);
        rig.frame();
    }
}

/// The question's body as drawn.
fn body() -> String {
    crate::test_rig::confirm_state().published().body.to_string()
}

/// A Library of three folders that keeps finding its folders (the third folder's listing held, the Library walking its
/// top folder again), `a` and `c` each holding a rated photo, and the switch wired over it.
fn still_finding() -> (Rig, Arc<Held>, Rc<xmp_catch_up::Parts>) {
    let tree = Real::new(&["a", "b", "c"], 3);
    let held = Arc::new(Held { real: tree.clone(), shoot: "c", closed: Default::default() });
    let lister = held.clone();
    let rig = Rig::over_with(tree, 9, move |root, w, s| RollModel::start(lister.clone(), root, app_walk_config(), w, s));
    let parts = wired(&rig, None);
    rate_on_disk(&rig, "a", &[("p000000", 3)]);
    rate_on_disk(&rig, "c", &[("p000001", 2)]);
    held.closed.store(true, Ordering::Release);
    let a = rig.tree.root.join("a");
    shown_at(&rig, &a, "the Library on one folder", |s| s.progress == Progress::Finished && s.folders.values().all(|n| n.path.starts_with(&a)));
    let root = rig.tree.root.clone();
    shown_at(&rig, &root, "the top folder still walking", |s| {
        s.progress != Progress::Finished && s.order.photos.len() == 6 && !s.folders.values().all(|n| n.path.starts_with(&a))
    });
    (rig, held, parts)
}

/// (a) A PRESS OVER THE LIBRARY WHILE A FOLDER KEEPS LISTING: no card at nine seconds; a star given meanwhile makes
/// Falcon count the same press again, and one more second (ten from the person's press) brings the card, an
/// informational notice, while the press keeps waiting; counted again once more and twenty seconds on: still the one
/// card; the folder found: the question, and still the one card.
///
/// FALSIFIER (run red, `xmpsay-red1`): `xmp_catch_up.rs`, `waited`: the recount with a new press (`again(app, parts,
/// Press::now())`: the ten seconds started again, no card at the tenth second).
#[test]
fn a_press_still_finding_folders_gets_one_card_at_ten_seconds_from_the_press_and_keeps_waiting() {
    let (rig, held, parts) = still_finding();
    press_row(&rig);
    ticks_until(&rig, "the count taken in", || !parts.state.counting());
    parts.state.backdate(Duration::from_secs(9));
    tick(&rig, 5);
    assert!(cards(&parts).is_empty(), "nine seconds: no card");
    rig.outline(rig.rank_of("a", 1));
    rig.key("2");
    xmp_catch_up::frame(&rig.app);
    assert!(parts.state.counting(), "the star: Falcon counts the press again");
    ticks_until(&rig, "the count taken in again", || !parts.state.counting());
    tick(&rig, 3);
    assert!(cards(&parts).is_empty(), "still nine seconds from the press: no card");
    parts.state.backdate(Duration::from_secs(1));
    tick(&rig, 1);
    assert_eq!(cards(&parts), vec![(FINDING.to_owned(), 0)], "ten seconds from the person's press: one informational card");
    tick(&rig, 5);
    assert!(parts.state.waiting(), "the press keeps waiting");
    assert_eq!((rig.app.get_confirm_kind(), rig.app.get_xmp_sync()), (0, false), "nothing asked, the switch off");
    rig.outline(rig.rank_of("b", 0));
    rig.key("1");
    xmp_catch_up::frame(&rig.app);
    assert!(parts.state.counting(), "counted again once more");
    ticks_until(&rig, "taken in once more", || !parts.state.counting());
    parts.state.backdate(Duration::from_secs(20));
    tick(&rig, 5);
    assert_eq!(cards(&parts).len(), 1, "the card once for the press");
    held.closed.store(false, Ordering::Release);
    ticks_until(&rig, "the question", || rig.app.get_confirm_kind() == ConfirmKind::WriteSidecars as i32);
    assert_eq!(asked().0, 4, "the folder found: every rated photo counted");
    assert_eq!(cards(&parts).len(), 1, "and no other card");
    answer(&rig, 0);
}

/// (a) ANOTHER DIALOG UP AT THE TENTH SECOND: no card until it closes, then the card; A NEW PRESS BY THE PERSON is a
/// new press, with its own ten seconds and its own card; THE PERSON AWAY AT ITS TENTH SECOND: no card, then the card
/// when they are back in the Library and the press still waits.
///
/// FALSIFIER (run red, `xmpsay-red1`): `xmp_catch_up.rs`, `finding`: the dialog's check dropped (the card under the
/// other dialog).
#[test]
fn the_card_waits_for_another_dialog_and_for_the_person_back_in_the_view() {
    let (rig, held, parts) = still_finding();
    press_row(&rig);
    ticks_until(&rig, "the count taken in", || !parts.state.counting());
    crate::test_rig::ask_confirm(&rig.app, ConfirmKind::MoveRejects);
    flush();
    parts.state.backdate(Duration::from_secs(10));
    tick(&rig, 5);
    assert!(cards(&parts).is_empty(), "another dialog up: no card");
    assert!(parts.state.waiting(), "the press waits");
    rig.app.set_confirm_kind(0);
    flush();
    ticks_until(&rig, "the card", || !cards(&parts).is_empty());
    assert_eq!(cards(&parts), vec![(FINDING.to_owned(), 0)], "the dialog closed: the card");
    assert!(parts.state.waiting(), "the press keeps waiting");
    // A new press by the person, and the person away at its tenth second.
    press_row(&rig);
    ticks_until(&rig, "the new count taken in", || !parts.state.counting());
    library(&rig.app, false);
    parts.state.backdate(Duration::from_secs(10));
    tick(&rig, 5);
    assert_eq!(cards(&parts).len(), 1, "away: no card for the new press");
    assert!(parts.state.waiting(), "the press waits while the person is away");
    library(&rig.app, true);
    ticks_until(&rig, "the card when back", || cards(&parts).len() == 2);
    assert_eq!(cards(&parts), vec![(FINDING.to_owned(), 0), (FINDING.to_owned(), 0)], "back in the view: the new press's card");
    assert!(parts.state.waiting(), "the press keeps waiting");
    held.closed.store(false, Ordering::Release);
    ticks_until(&rig, "the question", || rig.app.get_confirm_kind() == ConfirmKind::WriteSidecars as i32);
    assert_eq!(cards(&parts).len(), 2);
    answer(&rig, 0);
}

/// (a) THE FOLDERS FOUND BEFORE THE TENTH SECOND: the question, and no card, then or later.
///
/// FALSIFIER (run red, `xmpsay-red2`): `xmp_catch_up.rs`, `finding`: the ten seconds' check dropped (the card at once).
#[test]
fn folders_found_before_the_tenth_second_get_no_card() {
    let (rig, held, parts) = still_finding();
    press_row(&rig);
    ticks_until(&rig, "the count taken in", || !parts.state.counting());
    parts.state.backdate(Duration::from_secs(9));
    tick(&rig, 3);
    held.closed.store(false, Ordering::Release);
    ticks_until(&rig, "the question", || rig.app.get_confirm_kind() == ConfirmKind::WriteSidecars as i32);
    tick(&rig, 3);
    assert!(cards(&parts).is_empty(), "no card");
    answer(&rig, 0);
    tick(&rig, 3);
    assert!(cards(&parts).is_empty(), "and none later");
}

/// The folder `shoot`'s saved review data, damaged (it is there, and cannot be read).
fn damage(rig: &Rig, shoot: &str) {
    fs::write(crate::support::review_write_target(&rig.tree.root.join(shoot)), b"{ not review data").unwrap();
}

/// (b) ONE AND THREE FOLDERS WHOSE RATINGS COULD NOT BE READ, beside a folder holding a rated photo: the question's
/// body ends with the sentence, with the right number, in English and in Chinese; the agreement writes the counted
/// folder's sidecar and nothing in the folders left out (an old star there stays, an unrated photo gets no sidecar).
///
/// FALSIFIER (run red, `xmpsay-red1`): `xmp_catch_up.rs`, `plan`: the unreadable folders not counted
/// (`out.unreadable += 1;` dropped: the body as before, no sentence).
#[test]
fn folders_whose_ratings_could_not_be_read_are_named_in_the_question_and_get_no_sidecar() {
    let rig = Rig::new(&["a", "b", "c", "d"], 3);
    files(&rig, &["a", "b", "c", "d"], 3);
    let parts = wired(&rig, None);
    rate_on_disk(&rig, "a", &[("p000000", 3)]);
    damage(&rig, "b");
    let old = sidecar(&rig, "b", "p000001");
    falcon_decode::write_xmp_rating_sidecar(&old, 4).unwrap();
    let ask = |what: &str| {
        press_row(&rig);
        ticks_until(&rig, what, || rig.app.get_confirm_kind() == ConfirmKind::WriteSidecars as i32);
    };
    let zh = || crate::i18n::use_test_pack("zh-CN", "none", include_str!("../translations/zh-CN.json"));
    ask("the question, one folder unread");
    assert_eq!(asked(), (1, "rated photo → write XMP sidecar".to_owned()), "a's photo alone");
    assert!(body().starts_with("Writes an .xmp sidecar beside each rated photo"), "the body as it was, first");
    assert!(body().ends_with(&format!("untouched. {}", unread_en(1))), "then the sentence: {}", body());
    answer(&rig, 0);
    zh();
    ask("the question in Chinese, one folder unread");
    crate::i18n::use_english();
    assert!(body().starts_with("在每张已评分照片旁写入 .xmp 附属文件"), "the Chinese body first: {}", body());
    assert!(body().ends_with(&format!("。 {}", unread_zh(1))), "then the Chinese sentence: {}", body());
    answer(&rig, 0);
    damage(&rig, "c");
    damage(&rig, "d");
    ask("the question, three folders unread");
    assert!(body().ends_with(&format!("untouched. {}", unread_en(3))), "three: {}", body());
    answer(&rig, 0);
    zh();
    ask("the question in Chinese, three folders unread");
    crate::i18n::use_english();
    assert!(body().ends_with(&format!("。 {}", unread_zh(3))), "three, in Chinese: {}", body());
    answer(&rig, 1);
    assert!(rig.app.get_xmp_sync(), "Write sidecars: the switch on");
    assert_eq!(said(&sidecar(&rig, "a", "p000000")).as_deref(), Some("3"), "the counted folder's sidecar");
    assert_eq!(said(&old).as_deref(), Some("4"), "a folder left out: its old star stays");
    for shoot in ["b", "c", "d"] {
        for name in ["p000000", "p000002"] {
            assert_eq!(said(&sidecar(&rig, shoot, name)), None, "{shoot}/{name}: left out, no sidecar");
        }
    }
    assert!(cards(&parts).is_empty(), "no card beside the question");
}

/// (b) NOTHING RATED IN THE FOLDERS THAT COULD BE READ, one folder unreadable: the switch goes on with no question and
/// an informational card says the sentence; the same press while the person LEFT the Library: the "you left the view"
/// card alone, the switch off, nothing said about the folder.
///
/// FALSIFIER (run red, `xmpsay-red2`): `xmp_catch_up.rs`, `question`: the card's push dropped (sync on without a
/// word, as before).
#[test]
fn with_nothing_rated_an_unreadable_folder_is_said_beside_turning_sync_on() {
    let rig = Rig::new(&["a", "b"], 3);
    let parts = wired(&rig, None);
    damage(&rig, "b");
    press_row(&rig);
    ticks_until(&rig, "the switch on", || rig.app.get_xmp_sync());
    assert_eq!(rig.app.get_confirm_kind(), 0, "no question");
    assert_eq!(cards(&parts), vec![(unread_en(1), 0)], "one informational card with the sentence");
    press_row(&rig);
    assert!(!rig.app.get_xmp_sync(), "off again");
    press_row(&rig);
    library(&rig.app, false);
    ticks_until(&rig, "the press ended", || !parts.state.waiting());
    assert!(!rig.app.get_xmp_sync(), "left: not turned on");
    assert_eq!(cards(&parts), vec![(unread_en(1), 0), (LEFT.to_owned(), 0)], "the left card alone");
}

/// The real lister, refusing the listing of one folder (`shoot`): a folder that is not listed.
struct Refuses {
    real: Arc<Real>,
    shoot: &'static str,
}
impl Lister for Refuses {
    fn root(&self, path: &Path) -> RootFacts {
        self.real.root(path)
    }
    fn list(&self, path: &Path, markers: &[&str], cancelled: &(dyn Fn() -> bool + Sync)) -> io::Result<WalkListing> {
        if path.ends_with(self.shoot) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        self.real.list(path, markers, cancelled)
    }
}

/// (b) NOT COUNTED AS UNREADABLE: a folder with no saved review data, a folder not listed, and a folder marked
/// unreadable when it was last opened (the press waits for it; ten seconds of that wait give no card, as it is no
/// wait for folders to be found; once the folder reads, the question): the question's body is as before, with no
/// sentence.
///
/// FALSIFIERS (run red): `xmp_catch_up.rs`, `waited`: `if plan.waits()` in place of `if plan.finding` (the card for a
/// wait for review data; `xmpsay-red1`); `plan`: a folder with no saved review data counted as unreadable (`Ok(_)`
/// adds one; `xmpsay-red2`).
#[test]
fn no_saved_data_a_folder_not_listed_and_one_marked_unreadable_are_not_named() {
    let tree = Real::new(&["a", "e", "m", "n"], 3);
    let lister = Arc::new(Refuses { real: tree.clone(), shoot: "n" });
    let rig = Rig::over_with(tree, 9, move |root, w, s| RollModel::start(lister.clone(), root, app_walk_config(), w, s));
    let parts = wired(&rig, None);
    rate_on_disk(&rig, "a", &[("p000000", 3)]);
    rate_on_disk(&rig, "m", &[("p000001", 2)]);
    assert!(rig.shown().folders.values().all(|n| !n.path.ends_with("n") || n.record.state != crate::library_record::FolderState::Complete),
        "premise: the folder n is not listed");
    let m = rig.shown().folders[&ix(&rig, "m")].path.to_path_buf();
    crate::support::note_review_load(&m, crate::support::ReviewLoad::Unresolved(crate::support::ReviewUnreadable::ReadError));
    press_row(&rig);
    ticks_until(&rig, "the count taken in", || !parts.state.counting());
    parts.state.backdate(Duration::from_secs(10));
    tick(&rig, 5);
    assert!(parts.state.waiting(), "the press waits for m's review data");
    assert_eq!(rig.app.get_confirm_kind(), 0, "nothing asked yet");
    assert!(cards(&parts).is_empty(), "a wait for review data alone: no card");
    crate::support::note_review_load(&m, crate::support::ReviewLoad::Loaded);
    ticks_until(&rig, "the question", || rig.app.get_confirm_kind() == ConfirmKind::WriteSidecars as i32);
    assert_eq!(asked(), (2, "rated photos in 2 folders → write XMP sidecars".to_owned()), "a and m, m read now");
    assert!(body().ends_with("leaves these sidecars untouched."), "no sentence: {}", body());
    assert!(cards(&parts).is_empty(), "no card");
    answer(&rig, 0);
}
