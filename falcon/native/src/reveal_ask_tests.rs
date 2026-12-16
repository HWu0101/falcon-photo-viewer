//! The photo view's counted Reveal ("Reveal 3 in Explorer", `reveal-selected`) over photos of several folders asks
//! first, as the Library's Reveal does (the owner, 13 December 2026: "B. Ask first, as the Library does."); photos of
//! one folder are revealed at once. The window is the app's own (`test_rig::boot`, its confirm dialog wired), the press
//! is the app's own callback as `clipboard::wire` registers it (`wire_reveal_selected`), over a photo list and a
//! selection of the test's; the file manager is the test build's record (`clipboard::REVEALED`). The photos have no
//! files: nothing is read or downloaded.

use super::*;
use crate::test_rig;
use std::path::PathBuf;

/// A photo list of five JPGs: 0 and 1 in the folder `a`, 2, 3 and 4 in the folder `b` (relative paths: the same on
/// Windows and on a Mac).
fn list() -> Vec<PathBuf> {
    ["a/p0.jpg", "a/p1.jpg", "b/p2.jpg", "b/p3.jpg", "b/p4.jpg"]
        .iter()
        .map(|s| PathBuf::from("revealask-generated").join(s))
        .collect()
}

struct Rig {
    app: MainWindow,
    select_set: Rc<RefCell<support::SelectSet>>,
}

impl Rig {
    fn new() -> Rig {
        let app = test_rig::boot(1200.0, 800.0);
        let shots: Vec<Shot> = list()
            .into_iter()
            .enumerate()
            .map(|(id, jpg)| Shot {
                id,
                name: format!("p{id}"),
                has_raw: false,
                has_jpg: true,
                raw: None,
                jpg: Some(jpg),
                kind: falcon_decode::SrcKind::Jpeg,
                cloud_placeholder: false,
                sniffed: None,
            })
            .collect();
        let n = shots.len();
        let live = crate::identity::LiveList::new(Arc::new(shots), Arc::new(crate::identity::ShotIndex::first(n)));
        let select_set = Rc::new(RefCell::new(support::SelectSet::default()));
        wire_reveal(&app);
        wire_reveal_selected(&app, Arc::new(Mutex::new(live)), select_set.clone());
        Rig { app, select_set }
    }

    fn choose(&self, picks: &[usize]) {
        let mut set = self.select_set.borrow_mut();
        *set = support::SelectSet::default();
        for &i in picks {
            set.toggle(i);
        }
    }

    fn take(&self) -> Vec<Vec<PathBuf>> {
        REVEALED.with(|r| r.borrow_mut().drain(..).collect())
    }

    fn answer(&self, via: i32) {
        self.app.invoke_confirm_answer(via);
        test_rig::flush();
    }
}

/// PHOTOS OF TWO FOLDERS: the press brings up the Library's question (kind 10, the same title, count and second line)
/// and asks the file manager nothing; Cancel reveals nothing; Reveal (Enter) shows each folder with its photos
/// selected, in the list's order.
///
/// RED on the code before this job: the press asked the file manager at once, once for each folder, with no question
/// (`reveal_select_many`); falsifier: `clipboard.rs`, `wire_reveal_selected`, `reveal_photos(&a, paths)` replaced by a
/// loop of `reveal_in_its_folder` over `reveal_groups(&paths)`.
#[test]
fn the_photo_view_s_counted_reveal_asks_first_over_photos_of_two_folders() {
    let rig = Rig::new();
    let p = list();
    let _ = rig.take();
    rig.choose(&[3, 0, 2]);
    rig.app.invoke_reveal_selected();
    test_rig::flush();
    assert_eq!(rig.app.get_confirm_kind(), crate::confirm_dialog::ConfirmKind::RevealFolders as i32, "asked first");
    assert!(rig.take().is_empty(), "nothing asked of the file manager before the answer");
    let told = test_rig::confirm_state().told().reveal_question;
    let words = reveal_words(2, i18n::tr(crate::platform::PLATFORM.file_manager));
    assert_eq!((told.photos, told.title.to_string(), told.body.to_string()), (3, words.0, words.1), "3 photos in 2 folders");
    rig.answer(rig.app.global::<ui::ConfirmVia>().get_escape());
    assert_eq!((rig.take(), rig.app.get_confirm_kind()), (Vec::<Vec<PathBuf>>::new(), 0), "Cancel: nothing");
    rig.app.invoke_reveal_selected();
    test_rig::flush();
    assert_eq!(rig.app.get_confirm_kind(), crate::confirm_dialog::ConfirmKind::RevealFolders as i32, "asked again");
    rig.answer(rig.app.global::<ui::ConfirmVia>().get_enter());
    assert_eq!(
        (rig.take(), rig.app.get_confirm_kind()),
        (vec![vec![p[0].clone()], vec![p[2].clone(), p[3].clone()]], 0),
        "Reveal: each folder with its photos, in the list's order"
    );
}

/// PHOTOS OF ONE FOLDER: revealed at once, with no question.
#[test]
fn the_photo_view_s_counted_reveal_over_photos_of_one_folder_reveals_at_once() {
    let rig = Rig::new();
    let p = list();
    let _ = rig.take();
    rig.choose(&[4, 2]);
    rig.app.invoke_reveal_selected();
    test_rig::flush();
    assert_eq!((rig.take(), rig.app.get_confirm_kind()), (vec![vec![p[2].clone(), p[4].clone()]], 0), "at once, no question");
}
