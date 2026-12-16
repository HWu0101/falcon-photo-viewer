//! Rows for the Library's groups as categories and their expansion into folders (the owner, 27 November 2026), on the
//! worker's model over made-up trees (`Core`, no disk). The window's side (the hint's click, the place kept, the
//! tooltip, the floating heading) is `roll_groups_tests.rs`. Each row names the edit that makes it fail.
use super::*;
use crate::library_record::FileFacts;
use falcon_decode::{Shot, SrcKind};
use std::{num::NonZeroU8, path::Path, time::{Instant, UNIX_EPOCH}};

fn layer(depth: Option<u8>) -> MergeLayer { MergeLayer(depth.map(|d| NonZeroU8::new(d).unwrap())) }
fn shot(path: &Path, row: usize) -> Shot {
    Shot { id: row, name: format!("p{row:05}"), has_raw: false, has_jpg: true, raw: None,
        jpg: Some(path.join(format!("p{row:05}.jpg"))), kind: SrcKind::Jpeg, cloud_placeholder: false, sniffed: None }
}
/// A folder `ix` under `parent` at `path` with `count` photos dated `date(row)` (seconds), its number of children and
/// its tags.
fn node(ix: u32, parent: Option<u32>, path: &str, count: usize, children: usize, tags: Tags, date: impl Fn(usize) -> i64) -> Node {
    let shots: Vec<_> = (0..count).map(|r| shot(Path::new(path), r)).collect();
    let mut record = FolderRecord::from_shots(FolderIx::of(path), tags, &shots, |_| Some(FileFacts {
        len: 1, modified: Some(UNIX_EPOCH + Duration::from_secs(1_700_000_000)), cloud: false, hidden_system: false,
    }));
    for row in 0..count { record.set_date(row, DateSlot::Known(date(row))); }
    Node { ix, parent, path: Arc::new(path.into()), children, record: Arc::new(record), number_plan: Arc::default(), fallback: Arc::from([]),
        month_fallback: Arc::new(HashMap::new()), dates_at_listing: true, placement_ready: true }
}
fn picks() -> Tags { Tags::PICKS.with(Tags::FALCON_OWN) }
fn export() -> Tags { Tags::EXPORT.with(Tags::FALCON_OWN) }

/// R / S (a shoot): its own photos and day1, two Picks folders (S/Picks and S/day2/Picks) with an export inside one,
/// the shoot's own export, and Rejected. Dates interleave across folders, so a combined group mixes its folders.
fn shoot(c: &mut Core) {
    let t = |base: i64| move |row: usize| base + 10 * row as i64;
    for n in [
        node(0, None, "R", 0, 1, Tags::NONE, t(0)),
        node(1, Some(0), "R/S", 2, 5, Tags::NONE, t(1)),
        node(2, Some(1), "R/S/day1", 3, 0, Tags::NONE, t(2)),
        node(3, Some(1), "R/S/day2", 2, 1, Tags::NONE, t(3)),
        node(4, Some(3), "R/S/day2/Picks", 1, 0, picks(), t(4)),
        node(5, Some(1), "R/S/Picks", 2, 1, picks(), t(5)),
        node(6, Some(5), "R/S/Picks/export", 2, 0, export(), t(6)),
        node(7, Some(1), "R/S/export", 3, 0, export(), t(7)),
        node(8, Some(1), "R/S/Rejected", 4, 0, Tags::REJECTED.with(Tags::FALCON_OWN), t(8)),
    ] { c.install(n); }
}
fn core(depth: Option<u8>) -> Core {
    let mut c = Core::new(960.0, CellSize::MEDIUM);
    c.merge_layer = layer(depth);
    shoot(&mut c);
    c.apply(Command::Progress(Progress::Finished));
    c
}
/// Each slice: its heading's words and its folders' paths.
fn groups(s: &RollSnapshot) -> Vec<(String, Vec<String>)> {
    s.order.slices.iter().map(|slice| (crate::roll_headings::name_words(slice), slice.parts.iter().map(|p| p.path.to_string()).collect())).collect()
}
fn strings(list: &[&str]) -> Vec<String> { list.iter().map(|s| (*s).to_owned()).collect() }

/// A shoot's groups are its own photos, ONE Picks group (every Picks folder in it) and ONE Exports group (its own
/// exports and those inside Picks), in that order; Rejected stays out. At the default layer and with the whole tree
/// merged alike; with every folder apart, each Picks folder heads its own pair (its copies, then its exports).
///
/// FALSIFIER: in `Core::runs` leave a Picks folder out of its merged run again (it heads a run of its own: two Picks
/// groups and two Exports groups); or in `Core::category` give an export folder inside Picks to Picks.
#[test]
fn groups_a_shoot_has_its_own_photos_one_picks_group_and_one_exports_group() {
    let g = |list: &[(&str, &[&str])]| list.iter().map(|(n, p)| ((*n).to_owned(), strings(p))).collect::<Vec<_>>();
    let s = core(Some(2)).build();
    assert_eq!(groups(&s), g(&[
        ("S", &["/", "/ day1", "/ day2"]),
        ("Picks", &["/ day2 / Picks", "/ Picks"]),
        ("Exports", &["/ export", "/ Picks / export"]),
    ]));
    assert_eq!(s.order.photos.len(), 15, "Rejected stays out");
    assert!(s.order.slices.iter().all(|x| x.holder.as_deref() == Some("S")), "the shoot holds its three groups");
    // The whole tree merged: the same three groups, of the Library's folder.
    let s = core(Some(1)).build();
    assert_eq!(groups(&s), g(&[
        ("R", &["/ S", "/ S / day1", "/ S / day2"]),
        ("Picks", &["/ S / day2 / Picks", "/ S / Picks"]),
        ("Exports", &["/ S / export", "/ S / Picks / export"]),
    ]));
    // Every folder apart: each Picks folder heads its own pair, held by the folder above it.
    let s = core(None).build();
    assert_eq!(groups(&s), g(&[
        ("S", &["/"]), ("day1", &["/"]), ("day2", &["/"]),
        ("Picks", &["/ Picks"]),
        ("Exports", &["/ export"]),
        ("Picks", &["/ Picks"]), ("Exports", &["/ Picks / export"]),
    ]));
    assert_eq!(s.order.slices.iter().map(|x| x.holder.as_deref().unwrap_or("")).collect::<Vec<_>>(), ["S", "day1", "day2", "day2", "S", "S", "S"]);
}

fn expand(c: &mut Core, list: &[(&str, Category)]) -> RollSnapshot {
    let mut e = Expanded::default();
    for (path, category) in list { e.toggle(Path::new(path), *category); }
    assert!(c.apply(Command::Expanded(Arc::new(e))), "a new set builds");
    c.build()
}

/// Expanding a group cuts it into its heading (no tiles, the group's total) and one slice per folder in its parts'
/// order, each folder's photos in the order the combined group had them; every other slice keeps its range; the photo
/// index and the folder index agree with the new order; nothing is sorted again. Combining gives back the combined
/// order itself (the same photos).
///
/// FALSIFIER: in `Core::shown_order` keep the combined photos for an expanded group (its folders' slices hold other
/// folders' photos); or sort each folder's photos again (`PHOTO_SORT_KEYS` grows); or skip `ranks.insert` (a photo's
/// rank is its combined place); or give the heading slice the group's range (the layout's ranges overlap).
#[test]
fn groups_expanding_cuts_the_group_into_its_folders_without_sorting_and_combining_gives_it_back() {
    let mut c = core(Some(2));
    c.folder_sort = (crate::support::SortMethod::Taken, false);
    c.order_dirty = true;
    let combined = c.build();
    let exports = combined.order.slices.iter().position(|s| s.category == Category::Exports).unwrap();
    let range = combined.order.slices[exports].ranks.clone();
    assert_eq!(combined.order.photos[range.clone()].iter().map(|k| k.folder).collect::<Vec<_>>(), [6, 7, 6, 7, 7],
        "premise: by date, the two export folders' photos are mixed");
    let sorted = super::tests_merge_layer::PHOTO_SORT_KEYS.with(|n| n.get());
    let open = expand(&mut c, &[("R/S", Category::Exports)]);
    assert_eq!(super::tests_merge_layer::PHOTO_SORT_KEYS.with(|n| n.get()), sorted, "nothing is sorted again");
    let shapes: Vec<_> = open.order.slices.iter().map(|s| (crate::roll_headings::name_words(s), s.shape, s.ranks.clone())).collect();
    let at = range.start;
    assert_eq!(shapes[exports..], [
        ("Exports".to_owned(), Shape::Open { photos: 5 }, at..at),
        ("/ export".to_owned(), Shape::Folder { group: exports, part: 0 }, at..at + 3),
        ("/ Picks / export".to_owned(), Shape::Folder { group: exports, part: 1 }, at + 3..at + 5),
    ]);
    for (i, s) in combined.order.slices[..exports].iter().enumerate() {
        assert_eq!((&open.order.slices[i].ranks, open.order.slices[i].shape), (&s.ranks, Shape::Combined), "the other groups keep their ranges");
    }
    // Each folder's photos in the combined group's order (a stable split).
    for part in &open.order.slices[exports + 1..] {
        let folder = part.folders[0];
        let want: Vec<_> = combined.order.photos[range.clone()].iter().filter(|k| k.folder == folder).copied().collect();
        assert_eq!(open.order.photos[part.ranks.clone()], want[..]);
        assert!(open.order.photos[part.ranks.clone()].iter().all(|k| open.order.folder_slices[&k.folder] == open.order.slices.iter().position(|s| std::ptr::eq(s, part)).unwrap()));
    }
    for (rank, key) in open.order.photos.iter().enumerate() { assert_eq!(open.order.ranks[key], rank, "the photo index follows the cut"); }
    let mut sorted_photos = open.order.photos.to_vec();
    sorted_photos.sort_by_key(|k| (k.folder, k.row));
    let mut all = combined.order.photos.to_vec();
    all.sort_by_key(|k| (k.folder, k.row));
    assert_eq!(sorted_photos, all, "the same photos");
    let CutLayout::Cells(layout) = &open.layout else { panic!("Folder cells") };
    assert_eq!(layout.heading_rect(exports + 1).unwrap().y - layout.heading_rect(exports).unwrap().y, 19.0,
        "the group's heading alone, then its first folder's heading, its text (5 px down its line) 8 px under the group's name (16 high) (the model names the folders to the layout)");
    assert_eq!(layout.heading_rect(exports + 2).unwrap().y - layout.tile_rect(at + 2).map(|r| r.y + r.h).unwrap(), 3.0,
        "the next folder's heading: its text (5 px down its line) 8 px under the tiles above");
    // Combined again: the combined order itself.
    let back = expand(&mut c, &[]);
    assert!(Arc::ptr_eq(&back.order.photos, &c.cached_order.as_ref().unwrap().photos), "the combined photos themselves");
    assert_eq!(back.order.photos, combined.order.photos);
    assert!(back.order.slices.iter().all(|s| s.shape == Shape::Combined));
}

/// Every group can be expanded, the shoot's own as well as Picks and Exports; a group of one folder cannot (nothing to
/// cut). The expanded heading keeps the hint and the total; a folder's heading has its own count and its dates.
///
/// FALSIFIER: in `Core::shown_order` open a group of one folder (`parts.len() > 0`); or take the open set by the
/// group's folder alone, without its category (the shoot's own group opens its Exports too).
#[test]
fn groups_each_category_expands_on_its_own_and_a_group_of_one_folder_does_not() {
    let mut c = core(Some(2));
    let s = expand(&mut c, &[("R/S", Category::Own)]);
    let words: Vec<_> = s.order.slices.iter().map(|x| (crate::roll_headings::name_words(x), crate::roll_headings::hint_words(x), x.ranks.len())).collect();
    let w = |n: &str, h: &str, k: usize| (n.to_owned(), h.to_owned(), k);
    assert_eq!(words, [w("S", "3 folders", 0), w("(this folder)", "", 2), w("/ day1", "", 3), w("/ day2", "", 2), w("Picks", "2 folders", 3), w("Exports", "2 folders", 5)]);
    assert_eq!(s.order.slices[0].shape, Shape::Open { photos: 7 });
    let day1 = &s.order.slices[2];
    assert_eq!(day1.date_span, Some((2, 22)), "a folder's heading: its own dates");
    assert_eq!(s.order.slices[0].date_span, Some((1, 22)), "the group's heading: the group's dates");
    // One folder: nothing to cut.
    let mut c = core(None);
    let before = c.build();
    let s = expand(&mut c, &[("R/S/day1", Category::Own), ("R/S/Picks", Category::Picks)]);
    assert_eq!(s.order.slices.len(), before.order.slices.len());
    assert!(s.order.slices.iter().all(|x| x.shape == Shape::Combined));
}

/// A date that arrives in an expanded roll moves no photo and cuts nothing again (the cut is kept while the combined
/// order is the same), and the folder's heading shows the new date.
///
/// FALSIFIER: in `Core::shown_order` drop the `ShownCache` test (the cut is made again for every date: `SHOWN_CUTS`
/// grows, and the review index is rebuilt); or, in `build_folder`'s update of a kept order, leave the parts' spans
/// as they were.
#[test]
fn groups_a_date_arriving_in_an_expanded_roll_keeps_the_cut() {
    let mut c = core(Some(2));
    let s = expand(&mut c, &[("R/S", Category::Exports)]);
    let cuts = super::folder::SHOWN_CUTS.with(|n| n.get());
    let at = s.order.slices.iter().position(|x| crate::roll_headings::name_words(x) == "/ export").unwrap();
    let export = s.order.slices[at].folders[0];
    c.apply(Command::Dates(vec![(PhotoKey { folder: export, row: 0 }, DateSlot::Known(5), 147)]));
    let later = c.build();
    assert_eq!(super::folder::SHOWN_CUTS.with(|n| n.get()), cuts, "no new cut");
    assert!(Arc::ptr_eq(&later.order.photos, &s.order.photos), "the same photos, in the same order");
    assert_eq!(later.order.slices[at].date_span, Some((5, 27)), "the folder's heading has the new date");
}

/// The photo view's list (a retained order on the opening worker) is cut with the roll's expanded groups, so the photo
/// view steps through the photos in the order the Library shows them; its runs stay the groups (the dividers as
/// combined).
///
/// FALSIFIER: in `retained_order` leave `core.expanded` empty (the photo view steps in the combined order).
#[test]
fn groups_the_photo_views_list_has_the_order_the_library_shows() {
    let mut c = core(Some(2));
    let s = expand(&mut c, &[("R/S", Category::Exports), ("R/S", Category::Own)]);
    let retained = |expanded: &Arc<Expanded>| retained_order(&s.folders, |key| s.order.ranks.contains_key(&key),
        s.merge_layer, s.folder_sort, s.folder_order,
        RetainedFolderOrder { snapshot: &s, expanded, adoptions: None, previous: None });
    let kept = retained(&s.expanded);
    assert_eq!(kept.photos, s.order.photos);
    let plain = retained(&Arc::default());
    assert_ne!(plain.photos, s.order.photos, "premise: the expanded order differs from the combined one");
}

/// The person opens out a group of three folders (Trip: a, b, c; newest photos 100, 300, 200) and sets Folders by
/// latest photo, descending: the folders stand b, c, a, each with its own photos, also when the order is built again;
/// they set Folders by name again: a, b, c (the owner, 3 December 2026: "always follow my folders' order, like the rest
/// of the Library").
///
/// FALSIFIER: in `build_folder`'s siblings-only step drop `reorder_parts` (after the pick the folders stay a, b, c).
#[test]
fn groups_an_opened_group_follows_the_folders_order_and_changes_with_it() {
    let mut c = Core::new(960.0, CellSize::MEDIUM);
    c.merge_layer = layer(Some(2));
    let at = |base: i64| move |row: usize| base - 10 * row as i64;
    for n in [
        node(0, None, "R", 0, 1, Tags::NONE, at(0)),
        node(1, Some(0), "R/Trip", 0, 3, Tags::NONE, at(0)),
        node(2, Some(1), "R/Trip/a", 2, 0, Tags::NONE, at(100)),
        node(3, Some(1), "R/Trip/b", 2, 0, Tags::NONE, at(300)),
        node(4, Some(1), "R/Trip/c", 2, 0, Tags::NONE, at(200)),
    ] { c.install(n); }
    c.apply(Command::Progress(Progress::Finished));
    // Each folder heading of the opened group, with whether its tiles are all its own photos.
    let folders = |s: &RollSnapshot| s.order.slices.iter().filter(|x| matches!(x.shape, Shape::Folder { .. }))
        .map(|x| (crate::roll_headings::name_words(x), s.order.photos[x.ranks.clone()].iter().all(|k| x.folders == [k.folder])))
        .collect::<Vec<_>>();
    let w = |list: &[&str]| list.iter().map(|n| ((*n).to_owned(), true)).collect::<Vec<_>>();
    let s = expand(&mut c, &[("R/Trip", Category::Own)]);
    assert_eq!(folders(&s), w(&["/ a", "/ b", "/ c"]), "by name: A to Z");
    assert!(c.apply(Command::FolderOrder(FolderOrder { method: FolderOrderMethod::Latest, descending: true })));
    assert_eq!(folders(&c.build()), w(&["/ b", "/ c", "/ a"]), "by latest photo, newest first");
    c.order_dirty = true;
    assert_eq!(folders(&c.build()), w(&["/ b", "/ c", "/ a"]), "the order built again keeps them there");
    assert!(c.apply(Command::FolderOrder(FolderOrder::default())));
    assert_eq!(folders(&c.build()), w(&["/ a", "/ b", "/ c"]), "by name again: A to Z");
}

/// MEASUREMENT (the brief: "a group of thousands of photos must expand without a visible stall (measure it)"): on the
/// worker, the build after the expand command for a group of 20000 photos in 40 folders in a roll of 100000 photos, and
/// the build after a date arrives in the expanded roll. Run explicitly with --ignored --nocapture.
#[test]
#[ignore = "a measurement, printed"]
fn groups_expand_a_20000_photo_group_in_a_100000_photo_roll_timing() {
    let mut c = Core::new(1600.0, CellSize::MEDIUM);
    let mut nodes = vec![node(0, None, "R", 0, 41, Tags::NONE, |_| 0)];
    // The big shoot: 40 folders of 500 photos with interleaved dates.
    nodes.push(node(1, Some(0), "R/big", 0, 40, Tags::NONE, |_| 0));
    for f in 0..40u32 {
        nodes.push(node(2 + f, Some(1), &format!("R/big/d{f:02}"), 500, 0, Tags::NONE, move |row| (row * 40) as i64 + i64::from(f)));
    }
    // Forty more shoots of 2000 photos.
    nodes[0].children = 41;
    for f in 0..40u32 {
        nodes.push(node(100 + f, Some(0), &format!("R/s{f:02}"), 2000, 0, Tags::NONE, move |row| row as i64));
    }
    for n in nodes { c.install(n); }
    c.apply(Command::Progress(Progress::Finished));
    c.folder_sort = (crate::support::SortMethod::Taken, false);
    c.order_dirty = true;
    let first = c.build();
    assert_eq!(first.order.photos.len(), 100_000);
    let mut samples = Vec::new();
    for round in 0..5 {
        let start = Instant::now();
        let open = expand(&mut c, &[("R/big", Category::Own)]);
        let expand_ms = start.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(open.order.slices.iter().filter(|s| matches!(s.shape, Shape::Folder { .. })).count(), 40);
        let start = Instant::now();
        c.apply(Command::Dates(vec![(PhotoKey { folder: 2, row: 0 }, DateSlot::Known(0), 147)]));
        let _ = c.build();
        let date_ms = start.elapsed().as_secs_f64() * 1000.0;
        let start = Instant::now();
        let _ = expand(&mut c, &[]);
        let combine_ms = start.elapsed().as_secs_f64() * 1000.0;
        println!("GROUPS timing round={round} expand_ms={expand_ms:.2} date_in_expanded_ms={date_ms:.2} combine_ms={combine_ms:.2}");
        samples.push((expand_ms, date_ms, combine_ms));
    }
    samples.sort_by(|a, b| a.0.total_cmp(&b.0));
    println!("GROUPS timing median expand_ms={:.2}", samples[2].0);
}
