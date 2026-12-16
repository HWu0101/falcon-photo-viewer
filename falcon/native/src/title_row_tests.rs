//! The title bar's row of folders (title_row.rs): its names, and which names show when it does not fit.
use super::*;

/// FALSIFIER: drop the `RootDir` arm's update of the drive's path in `crumbs` (the drive's path is then "D:", a
/// drive-relative place on Windows, not its root).
#[cfg(windows)]
#[test]
fn crumbs_run_from_the_drive_to_the_file_each_with_its_own_path() {
    let c = crumbs(Path::new(r"D:\Pictures\Coast walk"), Some("IMG_1017.JPG"));
    let got: Vec<(&str, &str, bool)> = c.iter().map(|c| (c.text.as_str(), c.path.as_str(), c.file)).collect();
    assert_eq!(
        got,
        vec![
            ("D:", r"D:\", false),
            ("Pictures", r"D:\Pictures", false),
            ("Coast walk", r"D:\Pictures\Coast walk", false),
            ("IMG_1017.JPG", r"D:\Pictures\Coast walk\IMG_1017.JPG", true),
        ]
    );
}

/// The row's three numbers as `TbRow` has them (structs.slint).
const G: Gaps = Gaps { name_after: 4.0, arrow: 16.0, next: 5.0 };

/// THE ROW'S WIDTH: after every folder's name its 4 px, the arrow's 16 px part and, where another name follows, the
/// 5 px before it (25 px from one name's end to the next name); nothing after the file's name; a "…" is followed as a
/// folder is.
///
/// FALSIFIERS (`width_of`, each seen red): drop `if k + 1 < n` (the last folder counts room before a name that is not
/// there); `if name.is_none() || name != file` → `if true` (the file's name counts an arrow it does not have).
#[test]
fn every_folder_keeps_its_arrows_room_and_the_file_has_none() {
    let w = [40.0, 50.0, 60.0];
    let all = [Item::Name(0), Item::Name(1), Item::Name(2)];
    // The Library's row: three folders, the last one's arrow at the row's end.
    assert_eq!(width_of(&all, &w, None, G, 9.0), ROW_ENDS + 150.0 + 2.0 * 25.0 + 20.0);
    // The photo view's row: two folders and the file's name.
    assert_eq!(width_of(&all, &w, Some(2), G, 9.0), ROW_ENDS + 150.0 + 2.0 * 25.0);
    // A "…" first: its 9 px, then what follows a folder.
    assert_eq!(width_of(&[Item::Ell, Item::Name(1), Item::Name(2)], &w, Some(2), G, 9.0), ROW_ENDS + 9.0 + 110.0 + 2.0 * 25.0);
}

/// EVERY FOLDER OF THE ROW HAS ITS ARROW, whatever it holds (the owner, 2 December 2026: the folder being viewed always
/// has its own arrow, "yes"; and every folder in the row has its arrow, "group 2 fix all"): in the photo view on
/// "Coast walk" each of its three folders; in the Library on "Pictures", where the row runs on to "Coast walk" (the
/// folder of the photo the Library stands at, below the Library's own, with no name after it) its last folder too, as
/// the open folder's in the photo view; with no folder open, every folder still; never the file's name or a "…".
///
/// FALSIFIER (`item_model`): `arrow: !list[i].file` → `arrow: !list[i].file && list.get(i + 1).is_some_and(|n|
/// !n.file)` (only a folder with a folder after it: the open folder and the Library's last folder wait, as before
/// 2 December) → "the photo view on \"Coast walk\"".
#[test]
fn every_folder_of_the_row_has_its_arrow() {
    let c = |t: &str, p: &str, f: bool| Crumb { text: t.into(), path: p.into(), file: f };
    let photo = [c("D:", r"D:\", false), c("Pictures", r"D:\Pictures", false), c("Coast walk", r"D:\Pictures\Coast walk", false), c("IMG_1017.JPG", r"D:\Pictures\Coast walk\IMG_1017.JPG", true)];
    let arrows = |row: &[Item], list: &[Crumb], active: Option<usize>| item_model(row, list, active, &[]).iter().map(|i| i.arrow).collect::<Vec<_>>();
    let names = |n: usize| (0..n).map(Item::Name).collect::<Vec<_>>();
    assert_eq!(arrows(&names(4), &photo, Some(2)), [true, true, true, false], "the photo view on \"Coast walk\": its three folders, not the file's name");
    assert_eq!(arrows(&names(3), &photo[..3], Some(1)), [true, true, true], "the Library on \"Pictures\": \"Coast walk\" below it too");
    assert_eq!(arrows(&names(3), &photo[..3], None), [true, true, true], "no folder open");
    assert_eq!(arrows(&[Item::Ell, Item::Name(2), Item::Name(3)], &photo, Some(2)), [false, true, false], "a \"…\" has none");
}

/// FALSIFIER: in `items`, let the names after the active folder leave before the older ones (or let the active folder
/// or the last name leave); drop `+ SLACK` from `fits`: the whole row is kept with no room to spare.
#[test]
fn the_older_names_leave_first_then_those_after_the_active_folder() {
    // D:  Photos  Shoots  Harbour(active)  EOS  100CANON
    let w = [14.0, 40.0, 40.0, 100.0, 50.0, 60.0];
    let ell = 10.0;
    let a = Some(3);
    let all: Vec<Item> = (0..6).map(Item::Name).collect();
    let full = width_of(&all, &w, None, G, ell);
    assert_eq!(items(6, &w, a, None, G, ell, full + SLACK), all);
    // A little less room (the 4 px to spare missing): the drive leaves, a "…" stands first.
    let r = items(6, &w, a, None, G, ell, full + SLACK - 1.0);
    assert_eq!(r[0], Item::Ell);
    assert!(!r.contains(&Item::Name(0)) && r.contains(&Item::Name(1)));
    // Much less: every older name has gone before any name after the active folder.
    let r = items(6, &w, a, None, G, ell, 340.0);
    assert_eq!(r, vec![Item::Ell, Item::Name(3), Item::Name(4), Item::Name(5)]);
    // Least: the active folder and the last name, a "…" before and between.
    let r = items(6, &w, a, None, G, ell, 10.0);
    assert_eq!(r, vec![Item::Ell, Item::Name(3), Item::Ell, Item::Name(5)]);
}

/// THE LENGTH LIMIT OF A FOLDER'S NAME (the owner, 22 November 2026: "give folder name a length limit characters beyond
/// the limit turns ..."): at most `NAME_LIMIT` characters as a person counts them, then "…"; a name at the limit is
/// whole; a letter with combining marks is one character, an emoji with joiners one full-width character (two), a
/// full-width (CJK) character two; cutting a cut name changes nothing.
///
/// FALSIFIERS: count `chars()` (the combining marks and the joined emoji count several); make `count_of`
/// always 1 (a CJK name keeps 24 full-width characters, twice as wide); cut at the limit instead of beyond it.
#[test]
fn a_folder_s_name_is_cut_at_its_limit_as_a_person_counts() {
    assert_eq!(NAME_LIMIT, 24);
    let at = "abcdefghijklmnopqrstuvwx"; // 24
    assert_eq!(limit_name(at), at, "exactly at the limit: whole");
    assert_eq!(limit_name("abcdefghijklmnopqrstuvwxy"), format!("{at}…"), "one over: cut with the ellipsis");
    assert_eq!(limit_name("Coast walk"), "Coast walk");
    // 24 letters each with a combining acute (48 chars): whole; 25: cut after the 24th whole letter.
    let e = "e\u{301}";
    assert_eq!(limit_name(&e.repeat(24)), e.repeat(24), "combining marks belong to their letter");
    assert_eq!(limit_name(&e.repeat(25)), format!("{}…", e.repeat(24)));
    // Full-width: 12 count 24 (whole); 13 are cut to 12.
    let k = "写";
    assert_eq!(limit_name(&k.repeat(12)), k.repeat(12), "twelve full-width characters are the limit");
    assert_eq!(limit_name(&k.repeat(13)), format!("{}…", k.repeat(12)));
    // A full-width character that would pass the limit leaves with the rest: 23 letters + 写 → 23 letters + "…".
    let a23 = &at[..23];
    assert_eq!(limit_name(&format!("{a23}写")), format!("{a23}…"));
    // An emoji with joiners (family: man, woman, girl) is one full-width character.
    let fam = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
    assert_eq!(limit_name(&fam.repeat(12)), fam.repeat(12), "twelve joined emoji are the limit");
    assert_eq!(limit_name(&fam.repeat(13)), format!("{}…", fam.repeat(12)));
    // Cutting again changes nothing.
    let cut = limit_name("A very long folder name that goes on and on");
    assert_eq!(limit_name(&cut), cut);
}

#[test]
fn a_file_name_keeps_its_last_extension_inside_the_limit() {
    let stem = format!("edit.{}", "a".repeat(FILE_NAME_LIMIT - 9));
    let at = format!("{stem}.JpG");
    assert_eq!(limit_file_name(&at), at);
    let cut = limit_file_name(&format!("{stem}x.JpG"));
    assert_eq!(cut, format!("{stem}….JpG"));
    assert_eq!(limit_file_name(&cut), cut);
}

#[test]
fn the_file_name_limit_counts_whole_letters_and_double_width_characters() {
    let stem = "e\u{301}".repeat(FILE_NAME_LIMIT - 6);
    assert_eq!(limit_file_name(&format!("{stem}写.jpg")), format!("{stem}写.jpg"));
    assert_eq!(limit_file_name(&format!("{stem}写a.jpg")), format!("{stem}写….jpg"));
    let cut = limit_file_name(&format!("{stem}a写.jpg"));
    assert_eq!(cut, format!("{stem}a….jpg"));
    assert_eq!(limit_file_name(&cut), cut);
}

#[test]
fn a_file_without_a_short_extension_keeps_only_the_beginning() {
    let long = "a".repeat(FILE_NAME_LIMIT + 1);
    for name in [long.clone(), format!(".{long}"), format!("{long}."), format!("{long}.ab cd"),
        format!("{}.abcdef", &long[..FILE_NAME_LIMIT - 3])] {
        let cut = limit_file_name(&name);
        assert_eq!(cut, format!("{}…", &name[..FILE_NAME_LIMIT]));
        assert_eq!(limit_file_name(&cut), cut);
    }
}

/// THE NARROWEST BARS (Codex's review D3): when even the active folder and the last name do not fit, they share the room
/// left for names, each at least an equal share (a name within its share keeps its own width), so the last name always
/// keeps drawable room and the active folder is shown at its share; a row that fits has no caps.
///
/// FALSIFIERS: return no caps from `caps` (the active folder keeps its whole width and the file gets none); give the
/// whole room to the active folder.
#[test]
fn at_the_narrowest_bar_the_active_folder_and_the_file_share_the_room() {
    let ell = 10.0;
    // … › Active(150) › … › File(80)
    let w = [14.0, 40.0, 150.0, 30.0, 80.0];
    let row = [Item::Ell, Item::Name(2), Item::Ell, Item::Name(4)];
    let total = width_of(&row, &w, Some(4), G, ell);
    assert!(caps(&row, &w, Some(4), G, ell, total + SLACK).iter().all(|c| *c == 0.0), "a row that fits: no caps");
    // 100 px short: room for names = 230 - 100 = 130; equal shares 65 each, both wider: both capped at 65.
    let c = caps(&row, &w, Some(4), G, ell, total + SLACK - 100.0);
    assert_eq!((c[0], c[1], c[2], c[3]), (0.0, 65.0, 0.0, 65.0));
    // 50 px short: room 180; the file (80) is within its share (90) and keeps its width; the active folder gets 100.
    let c = caps(&row, &w, Some(4), G, ell, total + SLACK - 50.0);
    assert_eq!((c[1], c[3]), (100.0, 0.0));
    // The capped row now fits.
    let capped: Vec<f32> = w.iter().enumerate().map(|(i, &x)| if i == 2 { 100.0 } else { x }).collect();
    assert!(width_of(&row, &capped, Some(4), G, ell) + SLACK <= total + SLACK - 50.0 + 0.01);
}

/// THE FILE NAME'S PATTERN: every ASCII digit as the given digit, everything else as it is; a name without a digit has
/// none (its own width is its room).
///
/// FALSIFIER: `c.is_ascii_alphanumeric()` in `template`: the letters turn into the digit too.
#[test]
fn a_file_name_s_pattern_replaces_its_digits() {
    assert_eq!(template("IMG_1017.JPG", '8'), "IMG_8888.JPG");
    assert_eq!(template("IMG_1017.JPG", '0'), "IMG_0000.JPG");
    assert_eq!(template("2026-10-24 r5m2 (3).CR3", '8'), "8888-88-88 r8m8 (8).CR8");
    assert_eq!(template("harbour.jpg", '8'), "");
    assert_eq!(template("写真１.jpg", '8'), "", "a full-width digit is not an ASCII digit: the name is its own pattern");
}
