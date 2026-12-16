//! A FACT THAT CHANGES NOTHING WRITES NOTHING (lag12, 2 December 2026; the owner's report, finding 2: the title bar's
//! folder menu "builds all its rows at once, and again on every open"). A child of `row_menu.rs` (its `State`). A later
//! opening of the same folder's menu is answered from what the folder facts service keeps, so every answer repeats
//! what the row already shows: before this, each one wrote the row again with a new picture of the same pixels and a
//! new marks list (87 rows written over about 35 ticks for 29 rows, each picture uploaded and its rounded clip drawn
//! again). The menu's whole flow through the real service is guarded in `row_menu_lag12_tests.rs`.

use std::sync::Arc;

use super::*;
use crate::folder_facts::Counts;

fn writes() -> usize {
    MENU_ROW_WRITES.with(|w| w.get())
}

fn pixels(seed: u8) -> slint::SharedPixelBuffer<slint::Rgba8Pixel> {
    let mut px = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(4, 3);
    for (i, p) in px.make_mut_slice().iter_mut().enumerate() {
        *p = slint::Rgba8Pixel { r: seed, g: i as u8, b: 200, a: 255 };
    }
    px
}

/// THE SAME COUNT, MARKS AND PICTURE AGAIN WRITE NOTHING, AND THE ROW KEEPS ITS OWN PICTURE; A CHANGED ONE IS WRITTEN.
/// One folder's row in the window: its count, its marks and its picture arrive (three writes); then the same three
/// again, the picture in a buffer of its own with the same pixels (no write, and the row's picture is still the first
/// one, so nothing is uploaded again); then another count, other marks and other pixels (three writes, shown).
///
/// FALSIFIER (row_menu.rs, seen red): `State::update` writes every fact (its `shows_same` check dropped).
#[test]
fn a_repeated_fact_writes_nothing_and_a_changed_one_is_written() {
    let app = crate::test_rig::boot_photo(1000.0, 700.0);
    let folder = Folder { name: "day".into(), path: PathBuf::from("day"), own: Own::Ordinary, readable: true, cloud: false };
    let mut state = State::default();
    state.names(&app, std::slice::from_ref(&folder));
    let counts = |photos| Fact::Counts {
        folder: folder.path.clone(),
        counts: Counts { photos, online_only: 0, with_raw: 0, finished_only: photos, folders: 0, own_folders: 0, children: [].into() },
    };
    let marks = |at: f32| Fact::Marks {
        folder: folder.path.clone(),
        marks: crate::folder_facts::Marks { positions: Arc::from([Mark { at, reject: false }, Mark { at: 0.9, reject: true }]), picks: 1, rejects: 1 },
    };
    let cover = |seed| Fact::Cover { folder: folder.path.clone(), slot: 0, result: Cover::Picture(pixels(seed)) };
    let row = |state: &State| state.rows.row_data(0).expect("the folder's row");

    let w = writes();
    state.apply(&app, counts(12));
    state.apply(&app, marks(0.25));
    state.apply(&app, cover(7));
    assert_eq!(writes() - w, 3, "the count, the marks and the picture arrive: three writes");
    let first = row(&state);
    assert!(first.counted && first.thumb_valid && first.marks.row_count() == 2, "the row shows them");

    let w = writes();
    state.apply(&app, counts(12));
    state.apply(&app, marks(0.25));
    state.apply(&app, cover(7));
    assert_eq!(writes() - w, 0, "the same three again (a later opening's answers): nothing written");
    let kept = row(&state);
    assert!(kept.thumb == first.thumb, "the row keeps its own picture (the same buffer: nothing uploaded again)");
    assert!(kept.marks == first.marks, "the row keeps its own marks list");

    let w = writes();
    state.apply(&app, counts(13));
    state.apply(&app, marks(0.5));
    state.apply(&app, cover(9));
    assert_eq!(writes() - w, 3, "another count, other marks and other pixels: each written");
    let now = row(&state);
    assert_eq!(now.photos, 13, "the new count shows");
    assert_eq!(now.marks.row_data(0).map(|m| m.at), Some(0.5), "the new marks show");
    assert_eq!(now.thumb.to_rgba8().map(|p| p.as_bytes()[0]), Some(9), "the new picture shows");
}

/// A FOLDER WITH NO PICTURE: THE SAME ANSWERS AGAIN WRITE NOTHING. Its count, its empty marks and "no photo" arrive
/// (written as they come); the same again write nothing (Slint calls two empty pictures different, so the row's facts
/// are compared beside one shared picture). The same for a folder whose first photo is online-only.
///
/// FALSIFIER (row_menu.rs, seen red): `shows_same` compares the rows' other facts with each row's own picture
/// (`FolderLine { marks: a.marks.clone(), thumb: a.thumb.clone(), ..b.clone() } == *a`).
#[test]
fn a_folder_with_no_picture_is_not_written_again() {
    let app = crate::test_rig::boot_photo(1000.0, 700.0);
    let folder = |name: &str| Folder { name: name.into(), path: PathBuf::from(name), own: Own::Ordinary, readable: true, cloud: false };
    let (empty, cloud) = (folder("empty"), folder("cloud"));
    let mut state = State::default();
    state.names(&app, &[empty.clone(), cloud.clone()]);
    let answers = |f: &Folder, cover: Cover| {
        vec![
            Fact::Counts {
                folder: f.path.clone(),
                counts: Counts { photos: 0, online_only: 0, with_raw: 0, finished_only: 0, folders: 0, own_folders: 0, children: [].into() },
            },
            Fact::Marks { folder: f.path.clone(), marks: crate::folder_facts::Marks::default() },
            Fact::Cover { folder: f.path.clone(), slot: 0, result: cover },
        ]
    };
    let all = || answers(&empty, Cover::NoPhoto).into_iter().chain(answers(&cloud, Cover::CloudOnly));
    for fact in all() {
        state.apply(&app, fact);
    }
    let w = writes();
    for fact in all() {
        state.apply(&app, fact);
    }
    assert_eq!(writes() - w, 0, "the same answers again for rows with no picture: nothing written");
    assert!(state.rows.row_data(1).is_some_and(|l| l.cloud && !l.thumb_valid), "the online-only folder shows its cloud");
}
