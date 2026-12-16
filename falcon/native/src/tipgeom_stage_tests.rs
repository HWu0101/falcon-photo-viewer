// The tipgeom rig's rows for one surface. The photo on the stage: opening and landings, deletes from the stage, coming
// back to the app, the zoom chip and focus readout, GIF frames. A child of `tipgeom_tests.rs`, which holds `boot()`,
// the fixtures and the helpers more than one surface shares. The one import is `use super::*;`: an explicit `use
// crate::test_rig::...` would swap the parent's `click`, `frame` and `wheel` for test_rig's different functions of the
// same names.
use super::*;

#[test]
fn photo_first_modes_and_promotion_keep_the_view_and_undo_identity() {
    use crate::*;
    let app = boot();
    app.set_welcome_open(false);
    app.set_opening_photo(true);
    // Queue entry 6 (changed on purpose): there is no View only any more, so a folder still loading
    // holds no star, flag, reject or turn; real dialogs still do.
    assert!(!app.get_modal_open(), "a folder still loading permits photo inputs");
    app.set_settings_open(true);
    assert!(app.get_modal_open(), "a loading folder cannot bypass real dialogs");
    app.set_settings_open(false);
    let shot = Shot { id: 0, name: "B".into(), raw: None, jpg: Some(PathBuf::from("B.png")),
        kind: SrcKind::Png, has_raw: false, has_jpg: true, cloud_placeholder: false, sniffed: None };
    let mut neighbor = shot.clone();
    neighbor.name = "A".into(); neighbor.jpg = Some(PathBuf::from("A.png"));
    let old = vec![shot.clone()];
    let mut done = ScanDone { ahead: Default::default(), review_origin: Default::default(), changed_sources: HashSet::new(), stamps: None, partial: true, pending_edges: (true, true), source_order: Vec::new(), id: 1, dir: PathBuf::from("folder"),
        shots: vec![neighbor, shot], ratings: vec![0, 5], marks: vec![0, MARK_FLAG], start: 0,
        land: None, land_by_photo: None, extra: BTreeMap::new(), rotations: BTreeMap::new(), attrs: FolderAttrs::default(),
        had_file: true, from_ledger: false, identity: None, manifest: None, sort: (SortMethod::Name, false), front_page: false, scan_err: false, scan_denied: false, unlisted_target: None, review_load: crate::support::ReviewLoad::Loaded, taken_pass: None, delete_asks: None , reread_moves: None, member_listing: None, library: None };
    let fast = FastTier::new(); let detail = DetailTier::new(); let rot = RotState::new(true);
    let film = Film::new(); let roi = RoiZoom::new();
    let meta=crate::meta::PerShotMeta::new(2);
    let mut gen=1;meta.on_folder_swap(gen,old.len(),&old);
    let undo = RefCell::new(UndoRedo::default());
    // The ids of the list on screen, as each landing leaves them; the step is for B, its one photo.
    let mut ids = crate::identity::test_ids(old.len());
    support::push_undo(&undo, 42, ids.id_at(0).expect("B"), 2, 0);
    let mut pixels = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(1, 1);
    pixels.make_mut_bytes().copy_from_slice(&[7, 19, 33, 255]);
    let img = slint::Image::from_rgba8(pixels);
    fast.cache.borrow_mut().insert(0, tick::FastEntry { rendition: Default::default(), img: img.clone(), w: 1, h: 1,
        blur: Arc::from([7, 19, 33, 255]), bw: 1, bh: 1, dim: 2048, turns: 1 });
    detail.cache.borrow_mut().insert(0, (img.clone(), 1, 1));
    film.thumbs.borrow_mut().insert(0, (img.clone(), 0));
    meta.shot_gamut.borrow_mut().insert(0,Gamut::Custom);
    meta.file_gamuts.note_at(gen,0,Gamut::DisplayP3);
    film.frost.lock().unwrap().insert_at(0,(Arc::from([7u8,19,33,255]),1,1,Gamut::DisplayP3));
    roi.src.borrow_mut().insert(0, (8192, 5464));
    roi.tiles.borrow_mut().push(RoiTile { format: Default::default(), timing: None, id: ids.id_at(0).expect("B"), u0: 0., v0: 0., u1: 1., v1: 1.,
        src_long: 8192, img: img.clone(), bytes: 4, turns: 1 });
    rot.base.borrow_mut().insert(0, 1);
    app.set_zoom(2.5); app.set_pan_x(0.2); app.set_pan_y(-0.3);
    let stamped = |shots: &[Shot]| -> support::ListingStamps {
        shots.iter().flat_map(|s| s.jpg.iter().chain(&s.raw)).map(|p| (p.clone(), (4, std::time::UNIX_EPOCH))).collect()
    };
    done.ahead.provisional = Some(stamped(&done.shots));
    let carry = photo_open::Promotion::take(&app, &mut done, (&old, 0), &mut ids, (&fast, &detail, &film, &roi), &rot, &undo, (&meta,gen), Some(&stamped(&old))).unwrap();
    assert_eq!(done.start, 1);
    fast.on_folder_swap(); detail.on_folder_swap(); film.on_folder_swap(); rot.clear_indexed(); roi.on_folder_swap();
    app.set_zoom(1.0); app.set_pan_x(0.0); app.set_pan_y(0.0);
    gen+=1;meta.on_folder_swap(gen,done.shots.len(),&done.shots);
    carry.restore(&app, &fast, &detail, &film, &rot, &undo, &roi, (&meta,gen), None);
    assert_eq!(meta.shot_gamut.borrow().get(&1),Some(&Gamut::Custom));
    assert_eq!(meta.file_gamuts.get_at(gen,1),Some(Gamut::DisplayP3));
    assert_eq!(film.frost.lock().unwrap().get_at(1).unwrap().3,Gamut::DisplayP3);
    assert_eq!(fast.cache.borrow()[&1].img, img);
    assert_eq!(detail.cache.borrow()[&1].0, img);
    assert_eq!(detail.order.borrow().places(), [1]);
    assert_eq!(rot.base.borrow()[&1], 1);
    assert_eq!(roi.src.borrow()[&1], (8192, 5464));
    assert_eq!(ids.position_of(roi.kept_tiles.borrow()[0].id), Some(1), "B's tile is B's still, at B's new place");
    assert_eq!(roi.kept_tiles.borrow()[0].img, img);
    assert_eq!((app.get_zoom(), app.get_pan_x(), app.get_pan_y()), (2.5, 0.2, -0.3));
    assert!(matches!(undo.borrow().undo[0].entry, UndoEntry::Cull { id, rating: 2, .. } if ids.position_of(id) == Some(1)), "the step's id finds B at its new place");
    film.thumbs.borrow_mut().insert(0, (img.clone(), 0));
    let partial = done.shots.clone();
    let mut next = partial[0].clone(); next.name = "Z".into(); next.jpg = Some(PathBuf::from("Z.png"));
    done.shots.insert(0, next); done.ratings.insert(0, 0); done.marks.insert(0, 0); done.partial = false;
    done.ahead.provisional = None;
    done.stamps = Some(stamped(&done.shots));
    let carry = photo_open::Promotion::take(&app, &mut done, (&partial, 1), &mut ids, (&fast, &detail, &film, &roi), &rot, &undo, (&meta,gen), Some(&stamped(&partial))).unwrap();
    fast.on_folder_swap(); detail.on_folder_swap(); film.on_folder_swap(); rot.clear_indexed(); roi.on_folder_swap();
    gen+=1;meta.on_folder_swap(gen,done.shots.len(),&done.shots);
    carry.restore(&app, &fast, &detail, &film, &rot, &undo, &roi, (&meta,gen), None);
    assert_eq!(done.start, 2);
    assert_eq!(film.thumbs.borrow()[&2].0, img);
    assert_eq!(film.thumbs.borrow()[&1].0, img, "unchanged neighbor survives promotion too");
    assert_eq!(meta.shot_gamut.borrow().get(&2),Some(&Gamut::Custom));
    assert_eq!(meta.file_gamuts.get_at(gen,2),Some(Gamut::DisplayP3));
    assert_eq!(film.frost.lock().unwrap().get_at(2).unwrap().3,Gamut::DisplayP3);
    assert_eq!(fast.cache.borrow()[&2].img, img);
    assert!(matches!(undo.borrow().undo[0].entry, UndoEntry::Cull { id, .. } if ids.position_of(id) == Some(2)));
    let previous = done.shots.clone();
    done.changed_sources.insert(previous[1].jpg.clone().unwrap());
    let carry = photo_open::Promotion::take(&app, &mut done, (&previous, 2), &mut ids, (&fast, &detail, &film, &roi), &rot, &undo, (&meta,gen), Some(&stamped(&previous))).unwrap();
    film.on_folder_swap();
    gen+=1;meta.on_folder_swap(gen,done.shots.len(),&done.shots);
    carry.restore(&app, &fast, &detail, &film, &rot, &undo, &roi, (&meta,gen), None);
    assert!(!film.thumbs.borrow().contains_key(&1), "changed neighbor source cannot keep stale pixels");
    assert_eq!(film.thumbs.borrow()[&2].0, img);
    done.id = 0;
    assert!(photo_open::Promotion::take(&app, &mut done, (&old, 0), &mut crate::identity::test_ids(old.len()), (&fast, &detail, &film, &roi), &rot, &undo, (&meta,gen), None).is_none(),
        "a new same-folder file open must land its requested file, not the earlier preview");
}

/// Queue entry 6 (owner, 2 November 2026: "why wait at all a star rating writes to the json by default
/// so it does not require the photos to load at all, same for the other review actions", then "always
/// allow and remove the setting"). A star, a flag, a reject and a turn made while the folder is still
/// loading land on the photo on screen, are in what the next save writes (with every review record of
/// the photos not listed yet), and are still on the same photos, by file, when the whole list lands,
/// including DOG, a RAW listed alone in the batch that the whole list shows as a RAW+JPEG pair. The
/// whole list was read from the review file as it was before the edits, as the folder's own scan reads
/// it. Twice, with other photos and other values, the second time on DOG itself.
///
/// The pieces are the ones `apply_scan` and the tick run, in their order: the batch's landing
/// (`apply_selection`, `selection_leftover`, `RotState::on_folder_swap`), each edit as its handler makes
/// it (the index on screen, `push_undo`, `RotState::rotate`), the tick's save (`selection_map`, then
/// `merge_selection_extra`, `rotations_snapshot`), and the whole list's landing
/// (`carry_live_review_on_rescan`, `photo_open::Promotion::take` and `restore`). The handlers themselves
/// are closures in `main`; `review_actions_never_wait_for_the_folder_and_folder_actions_still_do` pins
/// that none of them waits for the folder, and this window's `modal-open` is what the keys read.
///
/// FALSIFIER (L28): put the opening term back into `modal-open-base`; the carry keeps the disk's
/// ratings (`(scan.ratings, scan.marks)` left alone); the save leaves out `merge_selection_extra`; the
/// carry keys by position instead of name; `Promotion::take` lands by index.
#[test]
fn stars_flags_rejects_and_turns_made_while_a_folder_loads_stay_on_their_photos() {
    use crate::*;
    let app = boot();
    app.set_welcome_open(false);
    app.set_opening_photo(true);
    app.set_photo_ready(true);
    assert!(!app.get_modal_open(), "premise: the keys' gate is open while the folder loads");
    let png = |name: &str| Shot { id: 0, name: name.into(), raw: None, jpg: Some(PathBuf::from(format!("{name}.png"))),
        kind: SrcKind::Png, has_raw: false, has_jpg: true, cloud_placeholder: false, sniffed: None };
    let pair = |name: &str| Shot { raw: Some(PathBuf::from(format!("{name}.CR3"))), has_raw: true, ..png(name) };
    let raw_alone = |name: &str| Shot { jpg: None, has_jpg: false, ..pair(name) };
    let scan = |shots: Vec<Shot>, journal: &BTreeMap<String, Sel>, rotations: &BTreeMap<String, u8>, partial: bool, start: usize| {
        let (ratings, marks) = support::apply_selection(journal, &shots);
        let extra = support::selection_leftover(journal.clone(), &shots);
        ScanDone { ahead: Default::default(), review_origin: Default::default(), changed_sources: HashSet::new(), stamps: None, partial, pending_edges: (partial, partial), source_order: Vec::new(),
            id: 1, dir: PathBuf::from("folder"), shots, ratings, marks, start, land: partial.then_some(start), land_by_photo: None,
            extra, rotations: rotations.clone(), attrs: FolderAttrs::default(), had_file: true, from_ledger: false, identity: None,
            manifest: None, sort: (SortMethod::Name, false), front_page: false, scan_err: false, scan_denied: false, unlisted_target: None,
            review_load: crate::support::ReviewLoad::Loaded, taken_pass: None, delete_asks: None , reread_moves: None, member_listing: None, library: None }
    };
    let at = |shots: &[Shot], name: &str| shots.iter().position(|s| s.name == name).unwrap_or_else(|| panic!("{name} is listed"));
    // (opened, star (photo, stars), flag, reject, turn, the photo on screen when the whole list lands)
    for (opened, (starred, stars), flagged, rejected, turned, on_at_landing) in
        [("CAT", ("CAT", 3), "BEE", "DOG", "CAT", "CAT"), ("BEE", ("DOG", 5), "CAT", "BEE", "DOG", "DOG")]
    {
        // The review file before the folder opened: photos outside the batch have records too.
        let journal = BTreeMap::from([
            ("ANT".to_string(), Sel { rating: 2, ..Sel::default() }),
            ("ZEBRA".to_string(), Sel { rating: 4, flag: true, ..Sel::default() }),
        ]);
        let disk_rotations = BTreeMap::from([("EEL".to_string(), 2u8)]);
        // The nearby batch lands: three photos, DOG's JPEG not in it.
        let batch = scan(vec![png("BEE"), png("CAT"), raw_alone("DOG")], &journal, &disk_rotations, true, 0);
        let rot = RotState::new(true);
        assert!(rot.on_folder_swap(&batch.rotations, &batch.shots).is_none());
        let shots = batch.shots.clone();
        let (mut ratings, mut marks, extra) = (batch.ratings.clone(), batch.marks.clone(), batch.extra.clone());
        let undo = RefCell::new(UndoRedo::default());
        // The ids of the batch's list, as its landing gave them: each step names its photo by them.
        let mut ids = crate::identity::test_ids(shots.len());
        let id_of = { let ids = ids.clone(); move |place: usize| ids.id_at(place).expect("an id for every photo of the batch") };
        let mut current = at(&shots, opened);
        let mut seq = 0;
        let mut edit = |on: &str, current: &mut usize, what: &dyn Fn(&mut i32, &mut u8)| {
            // The person browses to the photo (arrows work while the folder loads), and the key acts
            // on the photo on screen, as `cull_target` gives it.
            *current = at(&shots, on);
            let c = *current;
            seq += 1;
            support::push_undo(&undo, seq, id_of(c), ratings[c], marks[c]);
            what(&mut ratings[c], &mut marks[c]);
        };
        edit(starred, &mut current, &|r, _| *r = stars);
        edit(flagged, &mut current, &|_, m| *m = MARK_FLAG);
        edit(rejected, &mut current, &|_, m| *m = MARK_REJECT);
        current = at(&shots, turned);
        let (was, now) = rot.rotate(turned, current, 1);
        undo.borrow_mut().undo.push(Act { seq: 9, entry: UndoEntry::Rot { name: turned.into(), id: id_of(current), delta: was } });
        assert_eq!(now, 1);
        // Each landed on the photo it names, on screen, in the batch.
        assert_eq!(ratings[at(&shots, starred)], stars, "{starred}: the star is on it");
        assert_eq!(marks[at(&shots, flagged)], MARK_FLAG, "{flagged}: flagged");
        assert_eq!(marks[at(&shots, rejected)], MARK_REJECT, "{rejected}: rejected");
        // What the tick's next save writes: the edits and every record of the photos not listed yet.
        let mut saved = support::selection_map(&shots, &ratings, &marks);
        support::merge_selection_extra(&mut saved, &extra);
        assert_eq!(i32::from(saved[starred].rating), stars, "{starred}: saved");
        assert!(saved[flagged].flag && saved[rejected].reject, "{flagged}, {rejected}: saved");
        assert_eq!((saved["ANT"].rating, saved["ZEBRA"].rating, saved["ZEBRA"].flag), (2, 4, true), "the records of photos not listed yet stay");
        assert_eq!(rot.rotations_snapshot(), BTreeMap::from([(turned.to_string(), 1), ("EEL".to_string(), 2)]), "{turned}: the turn is saved");
        // The whole list lands, read from the file as it was before the edits.
        current = at(&shots, on_at_landing);
        let mut full = scan(vec![png("ANT"), png("BEE"), png("CAT"), pair("DOG"), png("EEL"), png("ZEBRA")],
            &journal, &disk_rotations, false, at(&[png("ANT"), png("BEE"), png("CAT")], "CAT"));
        support::carry_live_review_on_rescan(&mut full, &shots, &ratings, &marks, &extra, rot.rotations_snapshot());
        let fast = FastTier::new(); let detail = DetailTier::new(); let film = Film::new(); let roi = RoiZoom::new();
        let meta = crate::meta::PerShotMeta::new(2);
        meta.on_folder_swap(1, shots.len(), &shots);
        let promotion = photo_open::Promotion::take(&app, &mut full, (&shots, current), &mut ids, (&fast, &detail, &film, &roi), &rot, &undo, (&meta, 1), None);
        assert!(rot.on_folder_swap(&full.rotations, &full.shots).is_none());
        let names: Vec<&str> = full.shots.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["ANT", "BEE", "CAT", "DOG", "EEL", "ZEBRA"]);
        let by_file = |name: &str| {
            let i = at(&full.shots, name);
            (full.ratings[i], full.marks[i], rot.delta_of(i))
        };
        assert_eq!(by_file(starred).0, stars, "{starred}: still starred");
        assert_eq!(by_file(flagged).1, MARK_FLAG, "{flagged}: still flagged");
        assert_eq!(by_file(rejected).1, MARK_REJECT, "{rejected}: still rejected");
        assert_eq!(by_file(turned).2, 1, "{turned}: still turned");
        let dog = &full.shots[at(&full.shots, "DOG")];
        assert!(dog.raw.is_some() && dog.jpg.is_some(), "premise: DOG is a RAW+JPEG pair in the whole list");
        assert_eq!((by_file("ANT").0, by_file("ZEBRA").0, by_file("ZEBRA").1, by_file("EEL").2), (2, 4, MARK_FLAG, 2),
            "the photos the batch didn't list keep theirs");
        let mut written = support::selection_map(&full.shots, &full.ratings, &full.marks);
        support::merge_selection_extra(&mut written, &full.extra);
        assert_eq!(written, saved, "the next save writes the same records");
        match promotion {
            // The photo on screen is the same file in the whole list: the person stays on it, and the
            // undo steps of the photos that are the same files follow them.
            Some(carry) if carry.follows_view() => {
                carry.restore(&app, &fast, &detail, &film, &rot, &undo, &roi, (&meta, 2), None);
                assert_eq!(full.shots[full.start].name, on_at_landing, "the person stays on {on_at_landing}");
                // Each step's photo, where its id finds it in the whole list.
                let steps: Vec<usize> = undo.borrow().undo.iter().map(|a| match &a.entry {
                    UndoEntry::Cull { id, .. } | UndoEntry::Rot { id, .. } => ids.position_of(*id).expect("a kept step's photo is in the list"), _ => usize::MAX }).collect();
                for step in steps {
                    assert_ne!(full.shots[step].name, "DOG", "a step of DOG, now another file, drops (stars stay)");
                    assert!([starred, flagged, rejected, turned].contains(&full.shots[step].name.as_str()), "each step names its photo");
                }
            }
            // DOG on screen as a RAW alone is not the same file as the pair: what it was given stays on
            // it by name (above); `Promotion` lands nothing (the scan's start stands).
            _ => assert_eq!(on_at_landing, "DOG", "only DOG on screen changes file"),
        }
    }
}

/// Keeping prepared work (2 November): the heart of the round. Real tier stores with a distinct
/// picture and distinct facts for each photo, driven through take, the swap's real resets and restore
/// the way `apply_scan` does: a Delete, then a re-sort, then a file another program saved. Nothing may
/// land under another photo's number, and a saved file loses its pixels but keeps its undo step. The
/// landing, zoom and pan can't be written: `take` gets the landing by value, and neither end gets
/// the window (the Promotion row above needs both).
///
/// FALSIFIER (L28): omit any one store from `PreparedWork` or `RescanCarry`; rekey by position;
/// rekey pixels with `identity` instead of `unchanged`; build `order` from anything but the landing.
#[test]
fn a_rescan_carries_prepared_work_by_file_and_leaves_landing_and_zoom_alone() {
    use crate::*;
    use std::time::{Duration, UNIX_EPOCH};
    let shot = |name: &str| Shot { id: 0, name: name.into(), raw: Some(PathBuf::from(format!("{name}.dng"))), jpg: Some(PathBuf::from(format!("{name}.png"))),
        kind: SrcKind::Png, has_raw: true, has_jpg: true, cloud_placeholder: false, sniffed: None };
    let (a, b, c) = (shot("A"), shot("B"), shot("C"));
    let frame = |v: u8| {
        let mut pixels = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(1, 1);
        pixels.make_mut_bytes().copy_from_slice(&[v, v, v, 255]);
        slint::Image::from_rgba8(pixels)
    };
    // Photo numbers 0, 1, 2 are A, B, C.
    let image = [frame(10), frame(20), frame(30)];
    let value = |p: usize| 10 * (p as u8 + 1);
    let gamut = |p: usize| [Gamut::DisplayP3, Gamut::AdobeRgb, Gamut::Rec2020][p];
    let (fast, detail, film, roi) = (FastTier::new(), DetailTier::new(), Film::new(), RoiZoom::new());
    let rot = RotState::new(true);
    let meta = crate::meta::PerShotMeta::new(3);
    let l2 = RefCell::new(L2Store::new(1 << 30, 16 << 30));
    let undo = RefCell::new(UndoRedo::default());
    let mut gen = 1;
    meta.on_folder_swap(gen, 3, &[a.clone(), b.clone(), c.clone()]);
    for (p, picture) in image.iter().enumerate() {
        let v = value(p);
        fast.cache.borrow_mut().insert(p, tick::FastEntry { rendition: Default::default(), img: picture.clone(), w: 1, h: 1,
            blur: Arc::from([v; 4]), bw: 1, bh: 1, dim: 2048, turns: v });
        detail.cache.borrow_mut().insert(p, (picture.clone(), 1, 1));
        detail.order.borrow_mut().push_back(p);
        film.thumbs.borrow_mut().insert(p, (picture.clone(), u64::from(v)));
        film.frost.lock().unwrap().insert_at(p, (Arc::from([v; 4]), 1, 1, gamut(p)));
        film.mipless.borrow_mut().insert(p);
        roi.src.borrow_mut().insert(p, (u32::from(v), u32::from(v)));
        meta.shot_gamut.borrow_mut().insert(p, gamut(p));
        meta.file_gamuts.note_at(gen, p, gamut(p));
        rot.base.borrow_mut().insert(p, v);
        rot.base_raw.borrow_mut().insert(p, v + 1);
        l2.borrow_mut().insert(p, L2Entry { rendition: Default::default(), rgba: Arc::from([v; 4]), w: 1, h: 1, blur: Arc::from([]), bw: 0, bh: 0,
            dim: 2048, gamut: gamut(p), master: false, epoch: 0 }, p, &|_| false);
    }
    // The ids of the list on screen (A, B, C at first), as each landing leaves them: the ids the
    // stores above were filled by, place by place.
    let ids = RefCell::new(crate::identity::test_live(3));
    let first_id = |place: usize| ids.borrow().id_at(place).expect("an id for each of the three");
    undo.borrow_mut().undo.push(Act { seq: 1, entry: UndoEntry::Cull { id: first_id(1), rating: 2, mark: 0 } });
    undo.borrow_mut().undo.push(Act { seq: 2, entry: UndoEntry::Cull { id: first_id(2), rating: 3, mark: 0 } });
    undo.borrow_mut().redo.push(Act { seq: 3, entry: UndoEntry::Rot { name: "A".into(), id: first_id(0), delta: 1 } });
    // Index `i` holds exactly photo `p`'s pictures and facts, in every store.
    let holds = |i: usize, p: usize, gen: u64| {
        let v = value(p);
        let what = format!("index {i} holds photo {p}");
        let entry = |c: &tick::FastCache| { let e = &c[&i]; (e.img.clone(), e.turns, e.blur[0]) };
        assert_eq!(entry(&fast.cache.borrow()), (image[p].clone(), v, v), "{what}: fast preview");
        assert_eq!(detail.cache.borrow()[&i].0, image[p], "{what}: sharp frame");
        assert_eq!(film.thumbs.borrow()[&i], (image[p].clone(), u64::from(v)), "{what}: thumbnail");
        { let f = film.frost.lock().unwrap(); assert_eq!((f.get_at(i).unwrap().0[0], f.get_at(i).unwrap().3), (v, gamut(p)), "{what}: blur image"); }
        assert!(film.mipless.borrow().contains(&i), "{what}: the trimmed-mip note");
        assert_eq!(roi.src.borrow()[&i], (u32::from(v), u32::from(v)), "{what}: source size");
        assert_eq!(meta.shot_gamut.borrow().get(&i), Some(&gamut(p)), "{what}: frame gamut");
        assert_eq!(meta.file_gamuts.get_at(gen, i), Some(gamut(p)), "{what}: file gamut");
        assert_eq!(rot.base.borrow()[&i], v, "{what}: rotation base");
        assert_eq!(rot.base_raw.borrow()[&i], v + 1, "{what}: RAW rotation base");
        let store = l2.borrow();
        let ram = store.get(i, 0).unwrap_or_else(|| panic!("{what}: RAM frame"));
        assert_eq!((ram.rgba[0], ram.gamut), (v, gamut(p)), "{what}: RAM frame");
    };
    // Every store holds `n` photos, so nothing is left behind or left over.
    let counts = |n: usize, gen: u64| {
        assert_eq!(fast.cache.borrow().len(), n, "fast previews");
        assert_eq!(detail.cache.borrow().len(), n, "sharp frames");
        assert_eq!(detail.order.borrow().len(), n, "sharp frames' order");
        assert_eq!(film.thumbs.borrow().len(), n, "thumbnails");
        assert_eq!(film.frost.lock().unwrap().len(), n, "blur images");
        assert_eq!(film.mipless.borrow().len(), n, "trimmed-mip notes");
        assert_eq!(roi.src.borrow().len(), n, "source sizes");
        assert_eq!(meta.shot_gamut.borrow().len(), n, "frame gamuts");
        assert_eq!(meta.file_gamuts.snapshot(gen).len(), n, "file gamuts");
        assert_eq!(rot.base.borrow().len(), n, "rotation bases");
        assert_eq!(rot.base_raw.borrow().len(), n, "RAW rotation bases");
        assert_eq!(l2.borrow().len(), n, "RAM frames");
        assert_eq!(l2.borrow().bytes(), 4 * n, "the RAM total follows");
    };
    let swap = |old: &[Shot], new: &[Shot], listings: (&support::ListingStamps, &support::ListingStamps), start: usize, gen: &mut u64| {
        let carry = photo_open::RescanCarry::take((old, new), &mut ids.borrow_mut(), listings, start, (&fast, &detail, &film, &roi), &l2, &rot, &undo, (&meta, *gen));
        *gen += 1;
        meta.on_folder_swap(*gen, new.len(), new);
        crate::drop_developed_caches(&fast.cache, &detail, &roi, &l2);
        fast.on_folder_swap(); detail.on_folder_swap(); roi.on_folder_swap(); film.on_folder_swap(); rot.clear_indexed();
        *undo.borrow_mut() = UndoRedo::default();
        carry.restore((&fast, &detail, &film, &roi), &l2, &rot, &undo, (&meta, *gen));
    };
    let t0 = UNIX_EPOCH + Duration::from_secs(1_000);
    let stamps = |names: &[&Shot]| -> support::ListingStamps {
        names.iter().flat_map(|s| s.jpg.iter().chain(&s.raw)).map(|p| (p.clone(), (4u64, t0))).collect()
    };
    // Where a step's photo stands in the list on screen now, by the step's own id.
    let place = |id: crate::identity::ShotId| ids.borrow().position_of(id).expect("a kept step's photo is in the list");
    let culled = |undo: &RefCell<UndoRedo>| -> Vec<(usize, i32)> {
        undo.borrow().undo.iter().filter_map(|act| match act.entry {
            UndoEntry::Cull { id, rating, .. } => Some((place(id), rating)),
            _ => None,
        }).collect()
    };

    // A Delete of B, landing on the photo that took its place.
    let all = stamps(&[&a, &b, &c]);
    let kept = stamps(&[&a, &c]);
    swap(&[a.clone(), b.clone(), c.clone()], &[a.clone(), c.clone()], (&all, &kept), 1, &mut gen);
    holds(0, 0, gen);
    holds(1, 2, gen);
    counts(2, gen);
    assert_eq!(detail.order.borrow().places(), [0, 1], "farthest from the landing first");
    assert_eq!(culled(&undo), [(1, 3)], "C's star follows C, and B's undo step left with it");
    assert_eq!(undo.borrow().undo[0].seq, 2, "the stamp stays");
    assert!(matches!(&undo.borrow().redo[0].entry, UndoEntry::Rot { name, id, .. } if name == "A" && place(*id) == 0));

    // A sort change: the same files in a new order, landing on the first.
    swap(&[a.clone(), c.clone()], &[c.clone(), a.clone()], (&kept, &kept), 0, &mut gen);
    holds(0, 2, gen);
    holds(1, 0, gen);
    counts(2, gen);
    assert_eq!(detail.order.borrow().places(), [1, 0], "farthest from the landing first");
    assert_eq!(culled(&undo), [(0, 3)]);
    assert!(matches!(&undo.borrow().redo[0].entry, UndoEntry::Rot { name, id, .. } if name == "A" && place(*id) == 1));

    // Another program saved C: only C loads again, and C keeps its undo step.
    let mut saved = kept.clone();
    for path in c.jpg.iter().chain(&c.raw) { saved.insert(path.clone(), (4, t0 + Duration::from_secs(60))); }
    swap(&[c.clone(), a.clone()], &[c.clone(), a.clone()], (&kept, &saved), 0, &mut gen);
    holds(1, 0, gen);
    counts(1, gen);
    assert!(!fast.cache.borrow().contains_key(&0) && !detail.cache.borrow().contains_key(&0), "C's old pixels are gone");
    assert_eq!(culled(&undo), [(0, 3)], "C's undo step stays and still points at C");
}

/// Date taken sort (R4): a landing that arrives on its own waits for anything it would close, read
/// from the real window, each term in turn. Export running holds nothing, because it can run for
/// minutes and its results don't depend on the order, and the zoom tile overlay holds nothing, because
/// a kept view brings it back.
///
/// FALSIFIER (L28): delete any one term from `LandingHolds::any` or `from_window`; add `sel-busy` or
/// `region-active` back; drop the time from `scrolled_lately`; or land while `pass_landing_due` holds.
#[test]
fn a_landing_waits_for_anything_it_would_close() {
    use crate::support::{pass_landing_due, scrolled_lately, LandingHolds, PassDue, LANDING_SCROLL_SETTLE};
    let app = boot();
    let holds = |app: &ui::MainWindow| LandingHolds::from_window(app).any();
    assert!(!holds(&app), "nothing open");
    type WindowTerm = (&'static str, fn(&ui::MainWindow, bool));
    let window_terms: [WindowTerm; 6] = [
        ("a confirm dialog", |a, on| if on { ask_confirm(a, ConfirmKind::CopyPicks) } else { a.set_confirm_kind(0) }),
        ("Settings", |a, on| a.set_settings_open(on)),
        ("the photo menu", |a, on| crate::photo_menu::set_open(a, false, on)),
        ("the tile menu", |a, on| crate::photo_menu::set_open(a, true, on)),
        ("the sort menu", |a, on| a.set_sort_open(on)),
        ("Scanning…", |a, on| a.set_scanning(on)),
    ];
    for (what, set) in window_terms {
        set(&app, true);
        assert!(holds(&app), "{what} holds a landing");
        set(&app, false);
        assert!(!holds(&app), "{what} closed");
    }
    app.set_opening_photo(true);
    assert!(holds(&app), "a photo-first open still scanning");
    app.set_opening_photo(false);
    // The ones that must not hold: Export or Copy picks running, and a zoom tile on screen.
    app.set_export_running(true);
    app.set_sel_busy(true);
    assert!(!holds(&app), "Export running holds nothing");
    app.set_export_running(false);
    app.set_sel_busy(false);
    app.set_region_active(true);
    assert!(!holds(&app), "a zoom tile overlay holds nothing");
    app.set_region_active(false);
    // The app's own terms.
    let clear = LandingHolds::default();
    assert!(!clear.any());
    for (what, held) in [
        ("Move rejected, Undo move or Empty running", LandingHolds { position_op: true, ..clear }),
        ("a file operation's reread wanted or running", LandingHolds { reload_pending: true, ..clear }),
        ("Apply rotations", LandingHolds { applying_rotations: true, ..clear }),
        ("a filmstrip drag", LandingHolds { film_dragging: true, ..clear }),
        ("a filmstrip scrub", LandingHolds { scrubbing: true, ..clear }),
        ("a free scroll just now", LandingHolds { scrolled_lately: true, ..clear }),
        ("a reopen scanning", LandingHolds { reopen_pending: true, ..clear }),
    ] {
        assert!(held.any(), "{what} holds a landing");
    }
    // A reopen holds while it scans, and not forever: one that can't read its folder lands nothing.
    let mut reopen = crate::support::PendingReopen::default();
    let at = std::time::Instant::now();
    assert!(!reopen.holds_landing(at), "no reopen");
    reopen.start(7, None);
    assert!(reopen.holds_landing(at));
    assert!(!reopen.holds_landing(at + std::time::Duration::from_secs(60)), "a reopen that never landed");
    assert_eq!(reopen.take_landing(7), Some(None));
    assert!(!reopen.holds_landing(at), "landed");
    // A scroll holds for a moment, never for as long as the strip stays scrolled.
    let soon = Some(LANDING_SCROLL_SETTLE - std::time::Duration::from_millis(1));
    assert!(scrolled_lately(false, false, soon), "the strip, just scrolled");
    assert!(!scrolled_lately(false, false, Some(LANDING_SCROLL_SETTLE)), "the strip, left scrolled");
    assert!(!scrolled_lately(false, false, None), "never scrolled");
    assert!(scrolled_lately(true, true, soon), "the grid, just scrolled");
    assert!(!scrolled_lately(true, false, soon), "the strip followed a navigation since");
    // The decision. A pick has no landing before the read ends.
    assert_eq!(pass_landing_due(false, false, false), PassDue::Reading);
    assert_eq!(pass_landing_due(false, false, true), PassDue::Reading);
    assert_eq!(pass_landing_due(true, false, true), PassDue::Hold);
    assert_eq!(pass_landing_due(true, false, false), PassDue::Land);
}

/// R8: the reading card holds its longest English sentence, doesn't cover the Compare bar's row or the
/// Loading pill, stands clear of the Review panel at a normal width, and gives way to Export's card and to
/// any dialog. It takes no presses (nothing in it catches a click meant for the photo); the rig does not
/// check that.
///
/// FALSIFIER (L28): move it back to Export's `y: 60px`, drop the Review panel's term from its `x`, or
/// mount it while Export's card or a dialog shows.
#[test]
fn the_reading_card_fits_and_keeps_out_of_the_way() {
    use i_slint_backend_testing::ElementHandle as E;
    let app = boot();
    let count_cards = |app: &ui::MainWindow| E::find_by_element_id(app, "MainWindow::datesreading").count();
    assert_eq!(count_cards(&app), 0, "nothing mounted when nothing is reading");
    app.set_dates_reading_show(true);
    app.set_dates_reading_frac(0.25);
    app.set_dates_reading_text(crate::support::date_card_text(999_999, 999_999).into());
    hover(&app, 4.0, 700.0); // layout pass, off the card
    let el = |id: &str| E::find_by_element_id(&app, id).next().unwrap_or_else(|| panic!("{id} is mounted"));
    let (card, text) = (el("MainWindow::datesreading"), el("MainWindow::datesreadingtext"));
    let padded = text.absolute_position().x + text.size().width;
    assert!(padded <= card.absolute_position().x + card.size().width, "the sentence fits at six digits: {padded}");
    assert_eq!(card.size().width, 300.0, "the Export card's width");
    // Below the Compare bar's row (stage y 8, height 34) and the Loading pill (stage y 14, height 26).
    let top = app.get_content_top();
    assert!(card.absolute_position().y >= top + 46.0, "clear of the bar and the pill: {}", card.absolute_position().y);
    // Centred on the stage, and right of the Review panel (503 px wide) when it is open.
    let centre = card.absolute_position().x + card.size().width / 2.0;
    assert!((centre - (app.get_stage_x() + app.get_stage_w() / 2.0)).abs() < 1.0, "centred on the stage");
    app.set_sel_open(true);
    hover(&app, 4.0, 700.0);
    let left = el("MainWindow::datesreading").absolute_position().x;
    assert!(left >= 503.0, "right of the Review panel at this width: {left}");
    app.set_sel_open(false);
    // It gives way to Export's card and to any dialog.
    app.set_export_running(true);
    assert_eq!(count_cards(&app), 0, "Export's card has the spot");
    app.set_export_running(false);
    ask_confirm(&app, ConfirmKind::CopyPicks);
    assert_eq!(count_cards(&app), 0, "a dialog is open");
    app.set_confirm_kind(0);
    assert_eq!(count_cards(&app), 1);
}

/// The view rule's two forms: the landing is the photo on screen, or Compare keeps both its photos, and
/// the tiles stay too, followed by identity, never by position. The landing is another photo, and only
/// the zoom and the spot stay. A file saved elsewhere keeps the zoom and loses only its own tiles. Only
/// a Compare with fewer than two photos left and an emptied folder still reset.
///
/// FALSIFIER (L28): remove the second form's early return (or make it `None`), let `Closes` go on as if it
/// stayed, read `Stays` as no Compare, or drop the `self.emptied` line or the `unchanged` lookup in
/// `RescanCarry::keep_view`.
#[test]
fn keep_view_has_two_forms_and_resets_only_where_it_must() {
    use crate::*;
    use std::time::{Duration, UNIX_EPOCH};
    let shot = |name: &str| Shot { id: 0, name: name.into(), raw: None, jpg: Some(PathBuf::from(format!("{name}.png"))),
        kind: SrcKind::Png, has_raw: false, has_jpg: true, cloud_placeholder: false, sniffed: None };
    let (a, b, c) = (shot("A"), shot("B"), shot("C"));
    let (fast, detail, film, roi) = (FastTier::new(), DetailTier::new(), Film::new(), RoiZoom::new());
    let rot = RotState::new(true);
    let meta = crate::meta::PerShotMeta::new(3);
    let l2 = RefCell::new(L2Store::new(1 << 30, 16 << 30));
    let undo = RefCell::new(UndoRedo::default());
    let t0 = UNIX_EPOCH + Duration::from_secs(1_000);
    let stamps = |names: &[&Shot]| -> support::ListingStamps {
        names.iter().map(|s| (s.jpg.clone().unwrap(), (4u64, t0))).collect()
    };
    // A tile of the photo at place `id` of the list on screen.
    let tile = |id: usize| RoiTile { format: Default::default(), timing: None, id: crate::identity::live_id(id).expect("a photo at this place"), u0: 0.0, v0: 0.0, u1: 1.0, v1: 1.0, src_long: 8192, img: slint::Image::default(), bytes: 4, turns: 0 };
    // A landing's carry, and the tiles of the three photos that were on screen when it was taken (A, B
    // and C, made before it, as `roi.tiles` is): a tile is its photo's, whatever the landing does.
    let carry = |old: &[Shot], new: &[Shot], listings: (&support::ListingStamps, &support::ListingStamps), start: usize| {
        let tiles = [tile(0), tile(1), tile(2)];
        (photo_open::RescanCarry::take((old, new), &mut crate::identity::test_live(old.len()), listings, start, (&fast, &detail, &film, &roi), &l2, &rot, &undo, (&meta, 1)), tiles)
    };
    // Where each kept tile's photo stands in the list that landed.
    let tile_ids = |kept: photo_open::KeptView| {
        let held = RoiZoom::new();
        kept.restore_tiles_for_test(&held);
        let ids: Vec<usize> = held.kept_tiles.borrow().iter().map(|t| crate::identity::live_position(t.id).expect("a kept tile's photo is in the list")).collect();
        ids
    };
    let all = stamps(&[&a, &b, &c]);
    let (old, resorted) = ([a.clone(), b.clone(), c.clone()], [c.clone(), b.clone(), a.clone()]);

    // A sort change on C's list: B stays B, at its new position, in Compare with A.
    let (sorted, tiles) = carry(&old, &resorted, (&all, &all), 1);
    let pair = |a: usize, b: usize| Some(support::ComparePair { a, b, focus: 0 });
    let kept = sorted.keep_view(2.0, (3.0, 4.0), 1, photo_open::compare_landing(&old, &resorted, pair(0, 1), &[]), &tiles).expect("the same photos");
    assert_eq!(kept.view_for_test(), (2.0, (3.0, 4.0), Some((2, 1))), "zoom, pan, and Compare's two photos by identity");
    assert_eq!(tile_ids(kept), [2, 1, 0], "every tile follows its file");

    // The second form: the photo on screen isn't the landing photo.
    let off = photo_open::CompareLanding::Off;
    let other = sorted.keep_view(2.0, (3.0, 4.0), 0, off, &tiles).expect("A now sits at 2, the landing is 1");
    assert_eq!(other.view_for_test(), (2.0, (3.0, 4.0), None), "the zoom and the spot");
    assert!(tile_ids(other).is_empty(), "and no tiles");
    // The second form: the photo on screen left.
    let (gone, tiles) = carry(&old, &[a.clone(), c.clone()], (&all, &stamps(&[&a, &c])), 1);
    let next = gone.keep_view(2.0, (3.0, 4.0), 1, off, &tiles).expect("B left: C at the same zoom and spot");
    assert_eq!(next.view_for_test(), (2.0, (3.0, 4.0), None));
    assert!(tile_ids(next).is_empty(), "no tile of A, B or C rides along");
    // R5: a Compare photo left, though the photo on screen stayed. Compare keeps its view, and the half
    // that stayed keeps its tile, by the photo it shows now.
    let (after_b, a_c) = (photo_open::compare_landing(&old, &[a.clone(), c.clone()], pair(1, 2), &[]), [a.clone(), c.clone()]);
    let kept = gone.keep_view(2.0, (0.0, 0.0), 2, after_b, &tiles[1..]).expect("B was in the pair: A takes its half, as C is in the other");
    assert_eq!(kept.view_for_test(), (2.0, (0.0, 0.0), Some((0, 1))));
    assert_eq!(a_c[1].name, "C");
    assert_eq!(tile_ids(kept), [1], "C's tile, and B's has gone");
    // Reset: fewer than two photos, so Compare closes on the survivor, at fit.
    let (one_left, _) = carry(&old, std::slice::from_ref(&a), (&all, &stamps(&[&a])), 0);
    let closes = photo_open::compare_landing(&old, std::slice::from_ref(&a), pair(0, 1), &[]);
    assert_eq!(closes, photo_open::CompareLanding::Closes);
    assert!(one_left.keep_view(2.0, (0.0, 0.0), 0, closes, &[]).is_none(), "one photo left");
    // Reset: nothing left to keep a view on.
    let (emptied, _) = carry(&old, &[], (&all, &stamps(&[])), 0);
    assert!(emptied.keep_view(2.0, (3.0, 4.0), 1, off, &[]).is_none(), "the empty state is at fit");

    // A file another program saved keeps the zoom, and only its own tiles go.
    let mut saved = all.clone();
    saved.insert(c.jpg.clone().unwrap(), (4, t0 + Duration::from_secs(60)));
    let (changed, tiles) = carry(&old, &resorted, (&all, &saved), 1);
    let kept = changed.keep_view(2.0, (0.0, 0.0), 1, off, &tiles).expect("B itself didn't change");
    assert_eq!(tile_ids(kept), [2, 1], "C's tile is gone with its pixels");
    // Two landings can share a tick. A kept tile is its photo's, by id, through both.
    roi.kept_tiles.borrow_mut().push(tile(0));
    roi.on_folder_swap();
    assert!(roi.kept_tiles.borrow().is_empty(), "the swap drops them");
}

/// Decision 8, "Delete while zoomed moves to the next photo at the same zoom and spot, as the arrow keys
/// do" ("Yes to both"). Culling repeats, so three presses (L53), naming photos (L52). No tile of the
/// photos that left or of the next one rides along: the arrow's path gets them. At fit stays at fit.
///
/// FALSIFIER (L28): make the second form of `RescanCarry::keep_view` return `None`: the zoom goes back to
/// fit on the first press. Remove its early return: BEE's tile is carried. Restore the view before
/// `reset_transient_ui` in the rig's order, or gate it in `apply_scan`: `kept_tiles_return_after_the_clear`.
#[test]
fn view_zoomed_delete_keeps_zoom_three_times() {
    let app = boot();
    let rig = LandingRig::new(0);
    let mut list = landing_photos(&["ANT", "BEE", "CAT", "DOG"]);
    app.set_img_aspect(1.5);
    app.set_zoom(4.0);
    let spot = (60.0, -30.0);
    app.set_pan_x(spot.0);
    app.set_pan_y(spot.1);
    for (deleted, next) in [("ANT", "BEE"), ("BEE", "CAT"), ("CAT", "DOG")] {
        let on = *rig.current.borrow();
        assert_eq!(list[on].name, deleted);
        let new = without(&list, &[deleted]);
        let start = crate::support::land_by_photo(&list, on, &new, &[]);
        rig.land(&app, &list, &new, start, &[landing_tile(on), landing_tile(on + 1)]);
        assert!(rig.roi.kept_tiles.borrow().is_empty(), "{deleted}: no tiles carried");
        let c = rig.bookkeeping(&app, &new);
        assert_eq!(new[c].name, next, "the next photo");
        assert_eq!(app.get_zoom(), 4.0, "{next} shows at the same zoom");
        assert!(rig.roi.tiles.borrow().is_empty(), "{next} asks for its own tiles");
        // `step_display`'s half of the arrow's path, at the first present.
        let carry = rig.view.pan_carry.get().expect("the arrow's own carry");
        let (iw, ih) = (app.get_img_w(), app.get_img_h());
        let (mut x, mut y) = crate::support::carry_pan(carry, 1.5, iw, ih);
        crate::support::clamp_pan(&mut x, &mut y, iw, ih, app.get_stage_w(), app.get_stage_h());
        assert_eq!((x, y), spot, "{next} shows at the same spot");
        app.set_pan_x(x);
        app.set_pan_y(y);
        rig.view.pan_carry.set(None);
        list = new;
    }
    // At fit: DOG deleted from a list of EEL and DOG, the zoom never comes from anywhere.
    let list = landing_photos(&["DOG", "EEL"]);
    *rig.current.borrow_mut() = 0;
    app.set_zoom(1.0);
    app.set_pan_x(0.0);
    app.set_pan_y(0.0);
    let new = without(&list, &["DOG"]);
    rig.land(&app, &list, &new, 0, &[]);
    rig.bookkeeping(&app, &new);
    assert_eq!((app.get_zoom(), app.get_pan_x(), app.get_pan_y()), (1.0, 0.0, 0.0), "at fit stays at fit");
    assert!(rig.view.pan_carry.get().is_none());
    // The last photo: the empty state is at fit, as today.
    app.set_zoom(4.0);
    rig.land(&app, &new, &[], 0, &[]);
    assert_eq!(app.get_zoom(), 1.0, "an emptied folder returns to fit");
}



/// R5: the real key reaches the handler in Compare, as X does, and `delete-key` decides from there.
///
/// FALSIFIER (L28): add `&& !root.compare` to the key's arm.
#[test]
fn del_reaches_its_handler_in_compare() {
    use slint::platform::Key;
    use std::cell::Cell;
    use std::rc::Rc;
    let app = boot();
    let dels = Rc::new(Cell::new(0));
    {
        let dels = dels.clone();
        app.on_delete_key(move || dels.set(dels.get() + 1));
    }
    app.set_compare(true);
    key(&app, Key::Delete);
    assert_eq!(dels.get(), 1, "Del, in Compare");
    key(&app, Key::Backspace);
    assert_eq!(dels.get(), 2, "and its twin");
}

#[test]
fn camera_consumer_stage_replaces_the_thumbnail_before_the_browsing_frame() {
    use crate::camera_view::{CameraViews, Rendition};
    use crate::render_display::step_display;
    use crate::tick::{DetailCache, FastCache, FastEntry, ThumbCache};
    use std::{cell::{Cell, RefCell}, collections::HashSet, sync::{Arc, Mutex, atomic::AtomicU64}};

    let app = boot();
    let camera = CameraViews::default();
    camera.configure_for_test([Some(0), None], [720, 480], 2048, true, false, false);
    let shots = numbered_photos(1);
    let (scrubbing, shown, shown_dims) = (RefCell::new(false), RefCell::new(None), RefCell::new((0, 0)));
    let (standin, count) = (Cell::new(false), Cell::new(0));
    let (detail, fast) = (RefCell::new(DetailCache::new()), RefCell::new(FastCache::new()));
    let thumbs = RefCell::new(ThumbCache::new());
    let (fast_failed, detail_failed) = (Mutex::new(HashSet::new()), RefCell::new(HashSet::new()));
    let (cloud, pan_carry) = (RefCell::new(HashSet::new()), Cell::new(None));
    let rot = crate::RotState::new(false);
    let epoch = AtomicU64::new(0);
    let landing = RefCell::new(None);
    let show = || step_display(&app, &camera, 0, 1, &shots, &scrubbing, &detail, &fast, &shown, &shown_dims,
        &standin, &count, &thumbs, &fast_failed, &detail_failed, (false, false), &cloud, &pan_carry, false, &rot, &epoch,
        &landing, |_, _| Some(1.5));

    let make_frame = |value, rendition| {
        let mut pixels = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(360, 240);
        pixels.make_mut_bytes().fill(value);
        let img = slint::Image::from_rgba8(pixels);
        FastEntry { img, w: 360, h: 240, blur: Arc::from([0; 4]), bw: 1, bh: 1, dim: 2048, turns: 0, rendition }
    };
    let thumb = slint::Image::from_rgba8(slint::SharedPixelBuffer::new(256, 171));
    thumbs.borrow_mut().insert(0, (thumb.clone(), crate::support::cm_bake_key(app.get_output_gamut())));
    show();
    assert!(app.get_photo() == thumb && !app.get_photo_ready());

    let stored_kind = Rendition::Camera { source: (6000, 4000) };
    let stored = make_frame(36, stored_kind);
    let stored_image = stored.img.clone();
    fast.borrow_mut().insert(0, stored);
    show();
    assert!(app.get_photo() == stored_image, "camera pixels replace the thumbnail on the same landing");
    assert!(!app.get_photo_ready() && app.get_cur_loading(), "the camera picture is still a stopgap");

    let browsing = make_frame(127, Rendition::Main);
    let browsing_image = browsing.img.clone();
    fast.borrow_mut().insert(0, browsing);
    show();
    assert!(app.get_photo() == browsing_image, "the browsing frame replaces a same-sized stopgap");
    assert!(app.get_photo_ready() && !app.get_cur_loading());

    camera.configure_for_test([Some(0), None], [360, 240], 2048, true, false, false);
    let final_camera = make_frame(36, stored_kind);
    let final_image = final_camera.img.clone();
    fast.borrow_mut().insert(0, final_camera);
    show();
    assert!(app.get_photo() == final_image && app.get_photo_ready(), "the final browsing picture supplies the fit");
    let main = slint::Image::from_rgba8(slint::SharedPixelBuffer::new(720, 480));
    detail.borrow_mut().insert(0, (main.clone(), 720, 480));
    show();
    assert!(app.get_photo() == main && app.get_photo_ready(), "full detail replaces the final browsing picture at fit");
    app.set_zoom(2.0);
    show();
    assert!(app.get_photo() == main && app.get_photo_ready(), "zoom uses the ordinary main picture");

    app.set_zoom(1.0);
    detail.borrow_mut().remove(&0);
    camera.configure_for_test([Some(0), None], [720, 480], 2048, true, true, false);
    show();
    assert!(app.get_photo() == final_image && app.get_photo_ready(), "ultrafast fit can stretch the camera picture");
    camera.configure_for_test([Some(0), None], [720, 0], 2048, true, true, true);
    show();
    assert!(app.get_photo() == final_image && app.get_cur_loading(), "rest leaves the camera picture visible until sharpening");
    let sharper = make_frame(240, Rendition::Sharper);
    let sharper_image = sharper.img.clone();
    fast.borrow_mut().insert(0, sharper);
    show();
    assert!(app.get_photo() == sharper_image && app.get_photo_ready(), "the rested Sharper preview wins at fit");
    detail.borrow_mut().insert(0, (main.clone(), 720, 480));
    show();
    assert!(app.get_photo() == main && app.get_photo_ready(), "full detail replaces Sharper at fit");

    fast.borrow_mut().insert(0, make_frame(36, stored_kind));
    detail.borrow_mut().remove(&0);
    show();
    assert!(app.get_cur_loading());
    detail.borrow_mut().insert(0, (main.clone(), 720, 480));
    show();
    assert!(app.get_photo() == main && !app.get_cur_loading(), "detail can arrive while Sharper is still owed");
    fast.borrow_mut().insert(0, make_frame(240, Rendition::Sharper));
    show();
    assert!(app.get_photo() == main && app.get_photo_ready(), "late Sharper does not replace full detail");
}

/// R6's landing half (owner chose A): zoomed with "When zoomed: Always sharp", the landing after a delete
/// shows the preview at once, on the real display step, and sharpens in place. An arrow still holds, also an
/// arrow back to that photo. The previous frame stays dim-free while an arrow holds, and a landing with
/// no preview yet shows the dim, as Speed mode does, because it isn't a hold.
///
/// FALSIFIER (L28): `hold_sharp` ignores `on_landing`: the first row holds the deleted photo's frame. The
/// drain doesn't name the photo: `the_handler_stashes_and_the_tick_takes_it_out`. `on_preview_landing`
/// never forgets: the arrow back shows the preview. `note_preview_landing` writes nothing: the Ctrl+Z row.
/// It writes when the photo stayed: the row after it. The reread's Land arm doesn't ask:
/// `a_returned_photos_landing_is_wired`.
#[test]
fn a_deletes_landing_shows_the_preview_and_an_arrow_still_holds() {
    use crate::render_display::step_display;
    use crate::tick::{DetailCache, FastCache, FastEntry};
    use std::cell::{Cell, RefCell};
    use std::collections::HashSet;
    use std::sync::atomic::AtomicU64;
    use std::sync::Mutex;
    let app = boot();
    app.set_zoom_always_sharp(true);
    app.set_zoom(4.0);
    let list = numbered_photos(5);
    let img = || slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(4, 3));
    let frame = |w| FastEntry { rendition: Default::default(), img: img(), w, h: 3, blur: std::sync::Arc::from(vec![0u8; 4]), bw: 1, bh: 1, dim: 2048, turns: 0 };
    let cache: RefCell<FastCache> = RefCell::new((0..5).map(|i| (i, frame(4))).collect());
    let detail: RefCell<DetailCache> = RefCell::new(DetailCache::new());
    let (scrubbing, shown, shown_dims) = (RefCell::new(false), RefCell::new(None), RefCell::new((0u32, 0u32)));
    let (shown_standin, photo_count) = (Cell::new(false), Cell::new(0u64));
    let thumbs = RefCell::new(crate::tick::ThumbCache::new());
    let (fast_failed, det_failed) = (Mutex::new(HashSet::new()), RefCell::new(HashSet::new()));
    let (cloud, pan_carry) = (RefCell::new(HashSet::new()), Cell::new(None));
    let rot = crate::RotState::new(false);
    let epoch = AtomicU64::new(0);
    let landing = RefCell::new(None::<String>);
    let show = |c: usize| {
        step_display(&app, &crate::camera_view::CameraViews::default(), c, 1, &list, &scrubbing, &detail, &cache, &shown, &shown_dims, &shown_standin, &photo_count,
            &thumbs, &fast_failed, &det_failed, (false, false), &cloud, &pan_carry, false, &rot, &epoch, &landing, |_, _| None);
        (*shown.borrow()).map(|(i, full, _): crate::support::ShownRec| (i, full))
    };
    // Three deletes in a row: each next photo shows its preview at once, and is ready to work on.
    for c in [1, 2, 3] {
        *landing.borrow_mut() = Some(list[c].name.clone());
        assert_eq!(show(c), Some((c, false)), "{}: the preview, at once", list[c].name);
        assert!(app.get_photo_ready(), "{}: its own frame is up", list[c].name);
    }
    // It sharpens in place when the detail lands.
    detail.borrow_mut().insert(3, (img(), 8, 6));
    assert_eq!(show(3), Some((3, true)), "sharp, on the same photo");
    detail.borrow_mut().clear();
    // An arrow to a photo not yet sharp holds, as it always has: the previous frame stays, undimmed.
    assert_eq!(show(4), Some((3, true)), "held");
    assert!(!app.get_photo_ready() && !app.get_stage_stale(), "not its frame, and the hold doesn't dim");
    assert_eq!(*landing.borrow(), None, "leaving it forgets it");
    // And so does an arrow back to the photo the delete landed on.
    assert_eq!(show(3), Some((3, true)), "the record is still the sharp one, until something presents");
    *shown.borrow_mut() = None;
    assert_eq!(show(3), None, "an arrow back holds too");
    // R45 (owner chose A): Ctrl+Z zoomed. The photo that came back shows its preview at once and sharpens in
    // place, through the same write, and an arrow from there holds. It's Ctrl+Z x3: each shows.
    for (was, c) in [(4, 3), (3, 2), (2, 1)] {
        crate::operation_notices::note_preview_landing(&landing, Some(list[was].name.clone()), Some(list[c].name.clone()));
        assert_eq!(show(c), Some((c, false)), "{}: the preview, at once", list[c].name);
    }
    assert_eq!(show(0), Some((1, false)), "an arrow holds");
    // It stayed on the photo it was on: nothing to show at once, so a hold stays a hold.
    crate::operation_notices::note_preview_landing(&landing, Some(list[0].name.clone()), Some(list[0].name.clone()));
    assert_eq!(*landing.borrow(), None, "the same photo writes nothing");
    assert_eq!(show(0), Some((1, false)), "and it still holds");
    *shown.borrow_mut() = None;
    // A landing with neither a preview nor a thumbnail yet: no hold, so the stage says it's loading.
    cache.borrow_mut().clear();
    *landing.borrow_mut() = Some(list[2].name.clone());
    assert_eq!(show(2), None, "nothing to show yet");
    assert!(app.get_stage_stale(), "and it dims, as Speed mode does");
    // At fit, and in Speed mode, nothing holds, whatever the slot says.
    *cache.borrow_mut() = (0..5).map(|i| (i, frame(4))).collect();
    *landing.borrow_mut() = None;
    app.set_zoom_always_sharp(false);
    assert_eq!(show(4), Some((4, false)), "Speed mode shows the preview on an arrow too");
    app.set_zoom_always_sharp(true);
    app.set_zoom(1.0);
    assert_eq!(show(1), Some((1, false)), "at fit, so does Always sharp");
}

/// R6, on the real `step_display`: "a second Del could delete a photo you never saw". After a delete's
/// landing, while the stage still shows the photo that left, a Del is refused. Once the preview is up it
/// goes. A stand-in passes, because the person can see what it is. Three deletes in a row, naming each photo.
///
/// FALSIFIER (L28): `photo_not_on_stage` answers `false`: the first of each. It reads `current` from the
/// wrong side, or refuses a stand-in: its row. The handlers' calls of the gate: `photo_open`'s
/// `every_route_goes_at_once_or_asks_by_one_rule`.
#[test]
fn second_del_is_refused_until_the_photo_is_shown() {
    use crate::support::photo_not_on_stage;
    use crate::render_display::step_display;
    use crate::tick::{DetailCache, FastCache, FastEntry};
    use std::cell::{Cell, RefCell};
    use std::collections::HashSet;
    use std::sync::atomic::AtomicU64;
    use std::sync::Mutex;
    let app = boot();
    let list = numbered_photos(5);
    let img = || slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(4, 3));
    let frame = || FastEntry { rendition: Default::default(), img: img(), w: 4, h: 3, blur: std::sync::Arc::from(vec![0u8; 4]), bw: 1, bh: 1, dim: 2048, turns: 0 };
    let cache: RefCell<FastCache> = RefCell::new([(0, frame())].into_iter().collect());
    let detail: RefCell<DetailCache> = RefCell::new(DetailCache::new());
    let (scrubbing, shown, shown_dims) = (RefCell::new(false), RefCell::new(None), RefCell::new((0u32, 0u32)));
    let (shown_standin, photo_count) = (Cell::new(false), Cell::new(0u64));
    let thumbs = RefCell::new(crate::tick::ThumbCache::new());
    let (fast_failed, det_failed) = (Mutex::new(HashSet::new()), RefCell::new(HashSet::new()));
    let (cloud, pan_carry) = (RefCell::new(HashSet::new()), Cell::new(None));
    let rot = crate::RotState::new(false);
    let epoch = AtomicU64::new(0);
    let landing = RefCell::new(None::<String>);
    // The tick's display step, then what a Del would ask of what it left on stage.
    let refused = |c: usize| {
        step_display(&app, &crate::camera_view::CameraViews::default(), c, 1, &list, &scrubbing, &detail, &cache, &shown, &shown_dims, &shown_standin, &photo_count,
            &thumbs, &fast_failed, &det_failed, (false, false), &cloud, &pan_carry, false, &rot, &epoch, &landing, |_, _| None);
        photo_not_on_stage((*shown.borrow()).map(|(i, _, _): crate::support::ShownRec| i), c)
    };
    assert!(!refused(0), "{} is on stage", list[0].name);
    for c in [1, 2, 3] {
        // The delete lands on the next photo, which hasn't decoded and has no thumbnail.
        *landing.borrow_mut() = Some(list[c].name.clone());
        assert!(refused(c), "{}: the photo that left is still up, so a second Del is refused", list[c].name);
        assert!(refused(c), "{}: and again, for as long as that's so", list[c].name);
        // Its preview arrives.
        cache.borrow_mut().insert(c, frame());
        assert!(!refused(c), "{}: now it can be seen, and it can go", list[c].name);
    }
    // A stand-in: only its thumbnail so far. It isn't the real frame, and it passes.
    *landing.borrow_mut() = Some(list[4].name.clone());
    assert!(refused(4), "{}: nothing of it yet", list[4].name);
    thumbs.borrow_mut().insert(4, (img(), crate::support::cm_bake_key(app.get_output_gamut())));
    assert!(!refused(4), "{}: its stand-in is up, and the person can see what it is", list[4].name);
    assert!(shown_standin.get() && !app.get_photo_ready(), "a stand-in, and not its frame");
}

/// R19: Del does nothing while the bell panel is open, the same as the arrows. The real key, through the
/// real scope. A context menu's own row still answers to it: that's `delete-key`'s first question.
///
/// FALSIFIER (L28): drop `!root.notif-open` from the key's arm: the panel row.
#[test]
fn del_is_refused_with_the_bell_panel_open() {
    use slint::platform::Key;
    use std::cell::Cell;
    use std::rc::Rc;
    let app = boot();
    let (dels, arrows) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    {
        let dels = dels.clone();
        app.on_delete_key(move || dels.set(dels.get() + 1));
    }
    {
        let arrows = arrows.clone();
        app.on_navigate(move |_| arrows.set(arrows.get() + 1));
    }
    key(&app, Key::Delete);
    assert_eq!(dels.get(), 1, "the panel closed: Del presses");
    key(&app, Key::RightArrow);
    let arrowed = arrows.get();
    assert!(arrowed > 0, "and an arrow steps");
    app.set_notif_open(true);
    for _ in 0..3 {
        key(&app, Key::Delete);
        key(&app, Key::Backspace);
        key(&app, Key::RightArrow);
    }
    assert_eq!(dels.get(), 1, "the panel open: Del and Backspace do nothing");
    assert_eq!(arrows.get(), arrowed, "the same as the arrows");
    app.set_notif_open(false);
    key(&app, Key::Delete);
    assert_eq!(dels.get(), 2, "closed again, it presses");
    crate::photo_menu::show(&app, false);
    key(&app, Key::Delete);
    assert_eq!(dels.get(), 3, "an open context menu is another matter: it has a Delete row of its own");
}

/// R18: a held key is one press. A press can delete with no dialog now, so a key held a moment too long
/// mustn't walk through the folder. Twice, and on both of the key's names.
///
/// FALSIFIER (L28): drop `!e.repeat` from the key's arm: 4, not 1.
#[test]
fn held_del_is_one_delete() {
    use slint::platform::{Key, WindowEvent};
    use std::cell::Cell;
    use std::rc::Rc;
    let app = boot();
    let dels = Rc::new(Cell::new(0));
    {
        let dels = dels.clone();
        app.on_delete_key(move || dels.set(dels.get() + 1));
    }
    let mut pressed = 0;
    for name in [Key::Delete, Key::Backspace, Key::Delete] {
        let text: slint::SharedString = name.into();
        app.window().dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        for _ in 0..3 {
            app.window().dispatch_event(WindowEvent::KeyPressRepeated { text: text.clone() });
        }
        app.window().dispatch_event(WindowEvent::KeyReleased { text });
        pressed += 1;
        assert_eq!(dels.get(), pressed, "a press and three repeats are one press");
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// v0.8.56 (audit RED + YELLOW 3): the animated-GIF colour-management bake + the
// baked store's install/staleness predicate.
// ─────────────────────────────────────────────────────────────────────────────

/// The worker-side bake applies falcon-color's sRGB→output transform to EVERY frame (and is an exact
/// no-op on an sRGB output). DisplayP3 is analytic — no process-global profile state — so this runs in
/// parallel with the custom-profile rig test safely; the Custom-LUT parity line lives inside that test.
#[test]
fn anim_frames_bake_through_output_transform() {
    use falcon_color::Gamut;
    let px = |rgba: &[u8], i: usize| [rgba[i * 4], rgba[i * 4 + 1], rgba[i * 4 + 2]];
    let mk = || {
        vec![
            falcon_decode::AnimFrame { rgba: vec![0x3f, 0x8c, 0xff, 255], delay_ms: 100 },
            falcon_decode::AnimFrame { rgba: vec![0xe5, 0x48, 0x4d, 255], delay_ms: 20 },
        ]
    };
    // sRGB output: byte-exact no-op (the common case costs nothing).
    let mut frames = mk();
    crate::render_display::bake_anim_frames(&mut frames, Gamut::Srgb);
    assert_eq!(px(&frames[0].rgba, 0), [0x3f, 0x8c, 0xff], "sRGB bake is a no-op");
    assert_eq!(px(&frames[1].rgba, 0), [0xe5, 0x48, 0x4d], "sRGB bake is a no-op");
    // Display P3 output: EVERY frame maps through the same transform_rgb8 maths as the theme tokens.
    let mut frames = mk();
    crate::render_display::bake_anim_frames(&mut frames, Gamut::DisplayP3);
    let want0 = falcon_color::transform_rgb8([0x3f, 0x8c, 0xff], Gamut::Srgb, Gamut::DisplayP3);
    let want1 = falcon_color::transform_rgb8([0xe5, 0x48, 0x4d], Gamut::Srgb, Gamut::DisplayP3);
    assert_ne!(want0, [0x3f, 0x8c, 0xff], "P3 must move the saturated accent");
    assert_eq!(px(&frames[0].rgba, 0), want0, "frame 0 baked through the output transform");
    assert_eq!(px(&frames[1].rgba, 0), want1, "frame 1 baked through the output transform");
    assert_eq!((frames[0].rgba[3], frames[1].rgba[3]), (255, 255), "alpha untouched");
}

/// The pure install/staleness predicate shared by the drain-install check and the per-tick teardown:
/// (shot, folder-gen, baked-gamut, custom-profile-gen) must ALL match the live context. Pins the
/// YELLOW-3 fix (gen in the key → a folder swap with a GIF at the same index mismatches immediately)
/// and the RED's invalidation arms (gamut switch always; profile gen only when the gamut is Custom).
#[test]
fn anim_store_current_pins_gen_gamut_profile() {
    use crate::render_display::anim_store_current;
    // all-match → current (non-Custom gamut ignores prof_gen).
    assert!(anim_store_current(3, 7, 1, 0, 3, 7, 1, 9), "match (P3; prof_gen ignored)");
    // shot navigation → stale.
    assert!(!anim_store_current(3, 7, 1, 0, 4, 7, 1, 0), "other shot → stale");
    // YELLOW 3: same index, NEW folder generation → stale (re-request fires immediately).
    assert!(!anim_store_current(3, 7, 1, 0, 3, 8, 1, 0), "same idx, new gen → stale");
    // RED: baked for another output gamut → stale.
    assert!(!anim_store_current(3, 7, 1, 0, 3, 7, 4, 0), "gamut switch → stale");
    // RED (F3 discipline): Custom output — a profile reload (gen moved) → stale…
    assert!(!anim_store_current(3, 7, 4, 5, 3, 7, 4, 6), "Custom profile reload → stale");
    // …and the matching profile gen is current.
    assert!(anim_store_current(3, 7, 4, 6, 3, 7, 4, 6), "Custom, same profile gen → current");
}

/// The resume offer's model of `apply_scan`'s final stage, for the rows below: the photo the offer
/// names, by its index in `shots`, or `None` (main.rs: the offer is made when the remembered photo is
/// in the list and `idx != start`). The rule `the_resume_rows_model_matches_the_landing` holds the facts it follows.
fn resume_offer_at(shots: &[crate::Shot], remembered: Option<String>, start: usize) -> Option<usize> {
    remembered.and_then(|lv| shots.iter().position(|s| s.name == lv)).filter(|&idx| idx != start)
}

/// 17 November 2026 (the owner: "1. yes"): OPENING A PHOTO BY ITS FILE OFFERS TO RESUME, as opening the
/// folder does. The scan shows the opened photo first, alone, as a partial stage (`land: Some(0)`,
/// `opening-photo` on). The tick used to record it there as the person's place, so the final stage's
/// offer compared the opened photo with itself and never asked. The tick now waits for the final
/// stage; the final stage offers the position saved BEFORE this open, and the first settled tick after
/// it records the opened photo. Both routes: a folder with a review file (`folder_attrs.resume_shot`)
/// and one without (the settings' list).
///
/// FALSIFIER (L28): drop `app.get_opening_photo()` from `folder_opening::step_resume_record`'s gate and the
/// "the partial stage records nothing" assert reddens on both routes (and the offer with it).
#[test]
fn opening_a_photo_file_offers_the_position_saved_before_the_open() {
    use std::cell::{Cell, RefCell};
    let app = boot();
    assert!(crate::support::eff_resume_cap(app.get_resume_cap_custom(), app.get_resume_cap_tier()) > 0,
        "precondition: resume memory is on by default");
    let shots = sel_rig_shots(6, "RES");
    let (saved, opened) = (shots[4].name.clone(), shots[1].name.clone());
    for with_file in [true, false] {
        let dir = if with_file { "C:/rig/resume-open-file" } else { "C:/rig/resume-open-settings" };
        // What this open read: the review file's attr, or the settings' list.
        let file_attrs = crate::support::FolderAttrs { resume_shot: with_file.then(|| saved.clone()), ..Default::default() };
        let attrs = RefCell::new(file_attrs.clone()); // the partial stage: a fresh folder takes the file's attrs
        let lru = RefCell::new(if with_file { Vec::new() } else { vec![(dir.to_string(), saved.clone())] });
        let remembered = |attrs: &RefCell<crate::support::FolderAttrs>, lru: &RefCell<Vec<(String, String)>>| {
            if with_file { attrs.borrow().resume_shot.clone() } else { crate::support::lru_get(&lru.borrow(), dir) }
        };
        let last = Cell::new(usize::MAX);
        // The partial stage: the opened photo alone at index 0; the tick runs, settled.
        app.set_opening_photo(true);
        let partial = vec![shots[1].clone()];
        crate::folder_opening::step_resume_record(&app, 0, true, false, &last, dir, &partial, with_file, &attrs, &lru);
        assert_eq!((remembered(&attrs, &lru), last.get()), (Some(saved.clone()), usize::MAX),
            "{dir}: the partial stage records nothing, and leaves `last_lv_idx` for the first settled tick after it");
        // The final stage lands on the opened photo (index 1): a same-folder landing, live attrs over the file's.
        let at_final = if with_file {
            attrs.borrow().resume_shot.clone().or(file_attrs.resume_shot.clone())
        } else {
            crate::support::lru_get(&lru.borrow(), dir)
        };
        assert_eq!(resume_offer_at(&shots, at_final, 1), Some(4), "{dir}: opening {opened} offers {saved}");
        app.set_opening_photo(false);
        // The first settled tick after the final stage records the opened photo.
        crate::folder_opening::step_resume_record(&app, 1, true, false, &last, dir, &shots, with_file, &attrs, &lru);
        assert_eq!((remembered(&attrs, &lru), last.get()), (Some(opened.clone()), 1),
            "{dir}: after the final stage the tick records the opened photo");
        assert_eq!(lru.borrow().is_empty(), with_file, "{dir}: a review-file folder takes no settings slot");
    }
}

/// 17 November 2026, what stays: opening the photo the person was last on offers nothing (the offer is
/// asked only when the remembered photo is another one), and "Resume position memory" at 0 records
/// nothing in the tick on either route (the settings' list is cleared, the review file's attr is left
/// as it is).
///
/// FALSIFIER (L28): in `folder_opening::record_resume_position`, write the attr without asking the cap and the
/// "cap 0" attr assert reddens; drop the `idx != start` model and the first assert reddens.
#[test]
fn opening_the_photo_the_person_was_on_offers_nothing() {
    use std::cell::{Cell, RefCell};
    let app = boot();
    let shots = sel_rig_shots(6, "RES");
    let saved = shots[1].name.clone();
    assert_eq!(resume_offer_at(&shots, Some(saved.clone()), 1), None, "the opened photo IS the saved one: no offer");
    // The setting at 0 (Off).
    app.set_resume_cap_tier(0);
    app.set_resume_cap_custom(0);
    let dir = "C:/rig/resume-off";
    let attrs = RefCell::new(crate::support::FolderAttrs { resume_shot: Some(saved.clone()), ..Default::default() });
    let lru = RefCell::new(vec![(dir.to_string(), saved.clone())]);
    let last = Cell::new(usize::MAX);
    for with_file in [true, false] {
        crate::folder_opening::step_resume_record(&app, 3, true, false, &last, dir, &shots, with_file, &attrs, &lru);
        last.set(usize::MAX);
    }
    assert_eq!(attrs.borrow().resume_shot.as_deref(), Some(saved.as_str()), "cap 0: the review file's attr is untouched");
    assert!(lru.borrow().is_empty(), "cap 0: the settings' list records nothing and is cleared");
}

/// 17 November 2026 (the owner: "2. fix"): CLOSING NOTES THE PHOTO THE PERSON IS ON. The tick records
/// the place only once it has run with the view at rest, and the quit gets no further tick, so a close
/// right after arriving on a photo saved the photo before it. The shutdown's SaveSettings step now
/// records the current photo through the same function as the timer (`folder_opening::record_resume_position`), before
/// the settings snapshot and before FlushSelection. This row drives that function with no tick in
/// between, on both routes: a folder with a review file (without the capture, B1's
/// final review flush skips the file as unchanged; with it, the file names the photo) and one without
/// (the settings' list names it); and with the setting at 0, the close records nothing.
///
/// FALSIFIER (L28): in `folder_opening::record_resume_position`, drop the attr write or the `lru_upsert` and the
/// matching route's assert reddens.
#[test]
fn closing_notes_the_photo_the_person_is_on_before_the_last_saves() {
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    let app = boot();
    let shots = sel_rig_shots(6, "RES");
    let (saved, arrived) = (shots[4].name.clone(), shots[2].name.clone());
    // ── A folder with a review file: the place rides its attrs into the final review flush.
    let dir = "C:/rig/resume-quit-file";
    let map = BTreeMap::from([(shots[0].name.clone(), crate::support::Sel { rating: 4, ..Default::default() })]);
    let rotations = BTreeMap::new();
    let attrs = RefCell::new(crate::support::FolderAttrs { resume_shot: Some(saved.clone()), ..Default::default() });
    let lru = RefCell::new(Vec::new());
    let baseline = RefCell::new(crate::support::Baseline::from(crate::support::selection_dirty_json(&map, &rotations, &attrs.borrow())));
    let written = RefCell::new(None::<Vec<u8>>);
    let flush = || crate::support::final_review_flush(std::path::Path::new(dir), &map, &rotations, &attrs.borrow(),
        &baseline, |_, bytes| { *written.borrow_mut() = Some(bytes); Ok(()) });
    // The person arrives on `arrived`; the window closes before any tick records it.
    assert_eq!(flush(), Ok(false), "precondition: without the capture, the close writes nothing");
    crate::folder_opening::record_resume_position(&app, dir, &arrived, true, &attrs, &lru);
    assert_eq!(flush(), Ok(true), "with the capture, the final review flush writes the place");
    let file: crate::support::SelectionFile =
        serde_json::from_slice(written.borrow().as_deref().expect("the bytes the flush enqueued")).expect("a review file");
    assert_eq!(file.resume_shot.as_deref(), Some(arrived.as_str()), "the review file names the photo the person was on");
    assert!(lru.borrow().is_empty(), "a review-file folder keeps its place in the file, not the settings' list");
    // ── A folder without one: the settings' list.
    let dir = "C:/rig/resume-quit-settings";
    let attrs = RefCell::new(crate::support::FolderAttrs::default());
    let lru = RefCell::new(vec![(dir.to_string(), saved.clone())]);
    crate::folder_opening::record_resume_position(&app, dir, &arrived, false, &attrs, &lru);
    assert_eq!(crate::support::lru_get(&lru.borrow(), dir), Some(arrived.clone()), "the settings' list names the photo");
    assert_eq!(attrs.borrow().resume_shot, None, "a plain folder's attrs stay untouched");
    // ── "Resume position memory" at 0: the close records nothing, on either route.
    app.set_resume_cap_tier(0);
    app.set_resume_cap_custom(0);
    let attrs = RefCell::new(crate::support::FolderAttrs { resume_shot: Some(saved.clone()), ..Default::default() });
    let lru = RefCell::new(Vec::new());
    for with_file in [true, false] {
        crate::folder_opening::record_resume_position(&app, dir, &arrived, with_file, &attrs, &lru);
    }
    assert_eq!((attrs.borrow().resume_shot.clone(), lru.borrow().len()), (Some(saved), 0), "cap 0: nothing recorded");
}

/// v0.8.96-audit (C3): the 1:1 focus badge has THREE claims, not two. Its amber state used to read
/// "Loading…" whether a full-res decode was in flight OR had already LATCHED A FAILURE — and in the
/// failure case the amber "⚠ Full-res unavailable — tap to retry" card is on screen at the same
/// time, so the app said "any moment now" and "not coming" in one frame. The failed state now reads
/// "Not sharp" and the two surfaces agree.
///
/// The badge's text is rig-readable because a `Text`'s default `accessible-label` IS its text
/// (builtins.slint), and the label element is named `fbtext` for the finder. v0.8.125 (C2): that
/// Text now lives in the shared `FocusBadge` component, so its qualified id moved with it; the two
/// hosts are mutually exclusive by mount gate (`if !compare` / `if compare`), so the finder still
/// resolves exactly one.
///
/// FALSIFIER (L28): drop the `fbadge.stalled ?` arm from the badge's text (or drop
/// `root.detail-failed` from `stalled`) and step (3) reads "Loading…" again, beside a retry card
/// this test proves is mounted in the very same frame. Widen `stalled` past `softzoom` and step (1)
/// fails — a Fit-sized view would start calling itself not sharp.
#[test]
fn focus_badge_never_promises_a_frame_that_failed() {
    let app = boot();
    let word = |a: &ui::MainWindow| -> String {
        i_slint_backend_testing::ElementHandle::find_by_element_id(a, "FocusBadge::fbtext")
            .next()
            .expect("focus badge not mounted — compare on, immersive, or the RAW panel minimised?")
            .accessible_label()
            .expect("a Text's default accessible-label is its text")
            .to_string()
    };
    let retry_card = |a: &ui::MainWindow| -> usize {
        i_slint_backend_testing::ElementHandle::find_by_element_id(a, "MainWindow::dftext").count()
    };
    app.set_zoom_pct_valid(true);

    // (0) v1.0.0-rc (queue item 30, §1.E / §2 R5 — owner ruling 2.3c): FIT, WITH THE SHARP FRAME
    //     STILL COMING. The badge read a flat "Fit" over a quarter-scale proxy and said nothing
    //     about the decode in flight — H1, the visibility-of-status gap. It now reads a QUIET
    //     "Loading…" and returns to "Fit" when the frame lands. Amber is untouched: `softzoom`
    //     keeps its `zoom > 1.0` term, so the warn colour still cannot appear at Fit, and
    //     `fitloading` appears in no colour ternary (no source rule pins this).
    app.set_zoom(1.0);
    app.set_zoom_pct(42);
    app.set_detail_live(false);
    app.set_detail_failed(false);
    app.set_detail_pending(true);
    hover(&app, 600.0, 300.0);
    assert_eq!(word(&app), "Loading…", "a sharper frame IS owed, so the badge says so — quietly");
    app.set_detail_pending(false);
    hover(&app, 600.0, 300.0);
    assert_eq!(
        word(&app),
        "Fit",
        "…and the word is the PENDING signal's, not `!detail-live`: a playing GIF and an \
         unsupported placeholder also lack a detail frame and are not loading anything"
    );

    // (1) Fit — under 100% the badge makes no sharpness claim at all, in any decode state.
    app.set_zoom(1.0);
    app.set_zoom_pct(42);
    app.set_detail_live(false);
    app.set_detail_failed(true);
    app.set_detail_pending(false); // item 30: a LATCHED failure is not a wait — the publisher's
                                   // own `!failed` term says so (R6), and this row states both
                                   // inputs so the "Fit" below is unambiguous about which decided.
    hover(&app, 600.0, 300.0); // layout pass (the retry card is mount-gated on detail-failed)
    assert_eq!(word(&app), "Fit", "below 100% the badge is a zoom readout, not a verdict");

    // (2) 1:1 over the soft proxy with a decode still possible — the honest wait.
    app.set_zoom(2.0);
    app.set_zoom_pct(100);
    app.set_detail_failed(false);
    hover(&app, 600.0, 300.0);
    assert_eq!(word(&app), "Loading…", "a pending full-res decode is the ONE thing that promises");
    assert_eq!(retry_card(&app), 0, "…and no retry card contradicts it");

    // (3) THE FIX: the same view once the detail decode has latched a failure. Rust raises
    //     detail-failed only when the detail cache lacks this shot, so detail-live stays false and
    //     the badge is still amber — it just stops promising, and the retry card is RIGHT THERE.
    app.set_detail_failed(true);
    hover(&app, 600.0, 300.0);
    assert_eq!(retry_card(&app), 1, "the tap-to-retry card is co-rendered in this state");
    assert_eq!(
        word(&app),
        "Not sharp",
        "a latched failure must not read as a wait — the badge and the retry card are two claims \
         about ONE frame and they have to agree"
    );

    // (4) The full-res frame lands: the only state allowed to claim sharpness.
    app.set_detail_failed(false);
    app.set_detail_live(true);
    hover(&app, 600.0, 300.0);
    assert_eq!(word(&app), "Focus 1:1", "the detail IS what is shown — the one earned claim");

    // (5) item 30, §1.E: back at Fit with the frame in hand — no word, and the ZOOMED wait is
    //     unchanged, which is what keeps the one colour rule the eye has learned (grey at Fit,
    //     amber zoomed in).
    app.set_zoom(1.0);
    app.set_zoom_pct(42);
    app.set_detail_pending(false);
    hover(&app, 600.0, 300.0);
    assert_eq!(word(&app), "Fit", "the sharp frame is here — there is nothing to wait for");
    app.set_zoom(2.0);
    app.set_zoom_pct(100);
    app.set_detail_live(false);
    app.set_detail_pending(true);
    hover(&app, 600.0, 300.0);
    assert_eq!(
        word(&app),
        "Loading…",
        "the pre-existing amber arm is byte-identical — `softzoom` decides it and `fitloading` \
         is not in that expression"
    );
    app.set_detail_pending(false);
    app.set_zoom(1.0);
}

/// v0.8.119 (design-sweep Y69): the zoom chip's "Fit" used to be the DEFAULT arm, so it covered the
/// whole 1.0 < zoom < 1:1 band — on a 24 MP frame in a ~1900px stage, every wheel notch from 1x to
/// ~3x. The one status readout for the view state asserted the frame was fitted while it panned.
///
/// FALSIFIER (L28): drop the `root.zoom > 1.0 ? "Zoomed" :` arm and the middle band reads "Fit"
/// again. Widen it to `>= 1.0` and the true fit state stops saying "Fit".
#[test]
fn the_zoom_chip_stops_calling_a_zoomed_frame_fitted() {
    let app = boot();
    let word = |a: &ui::MainWindow| -> String {
        i_slint_backend_testing::ElementHandle::find_by_element_id(a, "FocusBadge::fbtext")
            .next()
            .expect("focus badge not mounted")
            .accessible_label()
            .expect("a Text's default accessible-label is its text")
            .to_string()
    };
    app.set_zoom_pct_valid(true);
    app.set_detail_live(false);
    app.set_detail_failed(false);

    app.set_zoom(1.0);
    app.set_zoom_pct(32); // fit on a 6000px frame in a ~1900px stage
    hover(&app, 600.0, 300.0);
    assert_eq!(word(&app), "Fit", "zoom == 1.0 IS fit");

    app.set_zoom(2.0);
    app.set_zoom_pct(63); // two wheel notches: clearly larger than the stage, still under 1:1
    hover(&app, 600.0, 300.0);
    assert_eq!(word(&app), "Zoomed", "above fit and below 1:1 is its own state, not 'Fit'");

    // the 1:1 arms are untouched — the amber wait and the earned sharp claim still win.
    app.set_zoom_pct(100);
    hover(&app, 600.0, 300.0);
    assert_eq!(word(&app), "Loading…");
    app.set_detail_live(true);
    hover(&app, 600.0, 300.0);
    assert_eq!(word(&app), "Focus 1:1");
}

/// v0.8.119 (design-sweep O33): the focus badge stops measuring a proxy. `step_zoom_pct` fell back
/// to the PRESENTED TEXTURE's width when the true source dims were unknown — and on a RAW-only shot
/// they are unknown by construction (`source_dimensions` reads `shot.jpg`, which is None there), so
/// the badge measured the RAW's ~1600px embedded preview against a 6000px frame and one Ctrl+wheel
/// notch lit a solid-accent "Focus 1:1 110 %" over it.
///
/// v0.8.121 (Round-B fix F3a = audit A3/A13) narrowed it back: `src_w.is_some()` alone also blanked
/// the readout for every shot whose header probe had not landed — permanently across the whole
/// Adaptive-Hi-Res-OFF configuration, and for the settle window on every first visit in the default
/// one. The honest arm is "this shot HAS a finished file and the stage is holding its own real
/// frame", in which case `shown_dims` IS that file's frame.
///
/// v0.8.125 (C2 — the RECORDED RIDER, closed) tightens that arm one notch further. v0.8.122's M10
/// note spelled out what was left: `shown_dims` is the PRESENTED TEXTURE, which is the whole source
/// only while the DETAIL tier is on screen AND its decode came in under the cap. A fast-tier scrub
/// frame, or a decode truncated AT the cap, is smaller than the file — so the percentage read HIGH
/// against it during the settle window. Those two terms are now in the predicate, so the fallback
/// only ever speaks for a frame that provably IS the photograph.
///
/// FALSIFIER (L28): restore the unconditional `|| app.get_photo_ready()` to `valid` and the RAW-only
/// block below fails — the readout claims a percentage (and, at >= 100, sharpness) about a preview.
/// Drop the whole `|| (has_finished && photo_ready)` arm and the JPG-source block fails — the
/// pixel-peeper's own configuration loses its focus readout entirely. Drop the `detail_live` term
/// and the fast-proxy row fails; drop the `shown_long < detail_cap` term and the capped-decode row
/// fails — both of those are the v0.8.122 residual, and both claim a number over a frame that is
/// not the whole picture.
#[test]
fn the_focus_readout_claims_nothing_without_true_source_dimensions() {
    use std::cell::RefCell;
    let app = boot();
    let roi_src: RefCell<crate::roi::SourceDims> = RefCell::new(crate::roi::SourceDims::new());
    let shown: RefCell<(u32, u32)> = RefCell::new((1600, 1067)); // the embedded preview on stage
    let rot = crate::RotState::new(true);
    app.set_zoom(1.0);
    app.set_photo_ready(true); // a photo IS up — that was the old, wrong licence to claim a %

    // v0.8.125 (C2): the fallback arm's two new terms — the DETAIL tier is what is shown, and its
    // decode came in UNDER the cap. Both true here, so this block measures the same thing it did.
    let cap = 8192u32;
    crate::navigation::step_zoom_pct(&app, 7, &roi_src, &shown, &rot, false, true, cap, false, &Default::default());
    assert!(
        !app.get_zoom_pct_valid(),
        "no source dims on a RAW-ONLY shot ⇒ the claim-nothing state, whatever is on the stage"
    );

    // v0.8.121 (F3a): the SAME unknown on a shot that HAS a finished file is NOT a proxy — the
    // frame on the stage is that file's own. This is the arm the pixel-peeker's Adaptive-Hi-Res-OFF
    // configuration lives in, where the header probe used to be gated off entirely.
    crate::navigation::step_zoom_pct(&app, 7, &roi_src, &shown, &rot, true, true, cap, false, &Default::default());
    assert!(
        app.get_zoom_pct_valid(),
        "a finished file + its own frame on the stage is an honest measurement, not a proxy"
    );
    // …but only while that frame is really up: mid-landing it describes the PREVIOUS shot.
    app.set_photo_ready(false);
    crate::navigation::step_zoom_pct(&app, 7, &roi_src, &shown, &rot, true, true, cap, false, &Default::default());
    assert!(!app.get_zoom_pct_valid(), "no frame of THIS shot ⇒ still claim-nothing");
    app.set_photo_ready(true);

    // v0.8.125 (C2): the same finished file while the FAST PROXY is what is on screen. The frame is
    // a sketch of the photograph, not the photograph, so no percentage is claimed for it.
    crate::navigation::step_zoom_pct(&app, 7, &roi_src, &shown, &rot, true, false, cap, false, &Default::default());
    assert!(
        !app.get_zoom_pct_valid(),
        "a fast-tier proxy cannot stand in for the source dims — the v0.8.122 residual"
    );
    // …and a DETAIL decode that came in AT the cap may be a capped rendition of something larger,
    // so it cannot either. (Under the cap, the decode was not truncated — the row above.)
    shown.replace((cap, cap * 2 / 3));
    crate::navigation::step_zoom_pct(&app, 7, &roi_src, &shown, &rot, true, true, cap, false, &Default::default());
    assert!(!app.get_zoom_pct_valid(), "a frame AT the decode cap proves nothing about the source");
    shown.replace((1600, 1067));

    // the true dims land (the off-thread probe, or a JPG sibling) → the readout is earned, and it
    // measures against the SOURCE width, not the presented texture's.
    roi_src.borrow_mut().insert(7, (6000, 4000));
    crate::navigation::step_zoom_pct(&app, 7, &roi_src, &shown, &rot, false, false, cap, false, &Default::default());
    assert!(app.get_zoom_pct_valid(), "with real source dims the percentage is a real measurement");
    let pct_from_source = app.get_zoom_pct();
    // …and it is NOT the number the 1600px proxy would have produced. (base-w is whatever this
    // headless stage resolves to; both readings share it, so the shown-dims swap is the
    // discriminator: with the fix the reading cannot move, without it it would.)
    shown.replace((6000, 4000));
    crate::navigation::step_zoom_pct(&app, 7, &roi_src, &shown, &rot, false, false, cap, false, &Default::default());
    assert_eq!(
        app.get_zoom_pct(),
        pct_from_source,
        "the reading comes from the SOURCE dims — changing what is on the stage cannot move it"
    );
}

/// ── v0.8.187 (Y2) — **THE 1:1 BADGE DIVIDES BY THE PICTURE ON THE STAGE.** ───────────────────────
///
/// `roi_src` is a header probe of `shot.jpg`. In RAW mode the stage holds `develop_raw_rgba`'s
/// output, whose dimensions are the sensor's and are NOT the finished JPG's — cameras crop the
/// in-camera JPG differently from the full CFA area — so the badge that promises "100 % = true 1:1"
/// was dividing by a number belonging to a different image.
///
/// The rows below drive a RAW+JPG pair whose JPG header says 6000 px and whose develop is 6024 px.
///
/// RED-FIRST / FALSIFIER (L28): delete the `presented_w.or(src_w)` line in `step_zoom_pct` and row
/// (2) reddens at 100 % — the badge claims exact 1:1 while measuring the sibling JPG. Pass
/// `raw_presented: false` and the same row reddens, which is the term's own proof.
#[test]
fn the_zoom_badge_measures_the_presented_raw_develop_not_the_jpg_header() {
    use std::cell::RefCell;
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1200.0, 800.0));
    let rot = crate::support::RotState::new(false);
    let roi_src: RefCell<crate::roi::SourceDims> = RefCell::new(crate::roi::SourceDims::new());
    roi_src.borrow_mut().insert(7, (6000, 4000)); // the finished JPG's header
    let shown = RefCell::new((6024u32, 4024u32)); // the RAW develop actually on the stage
    let cap = 8192u32;
    app.set_photo_ready(true);
    hover(&app, 600.0, 300.0); // solve the layout so `base-w` (an OUT property) is real
    let sf = app.window().scale_factor();
    let base_w = app.get_base_w();
    assert!(base_w > 0.0, "the rig must have a laid-out stage for this row to measure anything");
    // The two divisors differ by 0.4 %, which is the real magnitude of the defect - so the reading
    // is taken at a ZOOM where 0.4 % is more than a rounding step, exactly as a photographer
    // judging sharpness at pixel level would be.
    let zoom = 10.0 * 6024.0 / (base_w * sf);
    app.set_zoom(zoom);
    let pct = |nw: f32| (base_w * zoom * sf / nw * 100.0).round() as i32;
    assert_ne!(pct(6024.0), pct(6000.0), "the two divisors must be distinguishable at this zoom");

    // (1) JPG MODE — unchanged: the header memo is the source, and the presented frame does not
    //     outrank it. 6024 displayed against a 6000 px source reads over 100 %.
    crate::navigation::step_zoom_pct(&app, 7, &roi_src, &shown, &rot, true, true, cap, false, &Default::default());
    assert!(app.get_zoom_pct_valid());
    assert_eq!(
        app.get_zoom_pct(),
        pct(6000.0),
        "the JPG-mode reading is byte-identical to the shipped one — the header memo"
    );

    // (2) RAW MODE — the stage holds the develop, so the develop's OWN width is the divisor.
    crate::navigation::step_zoom_pct(&app, 7, &roi_src, &shown, &rot, true, true, cap, true, &Default::default());
    assert!(app.get_zoom_pct_valid());
    assert_eq!(
        app.get_zoom_pct(),
        pct(6024.0),
        "in RAW mode 1:1 against the DEVELOP is 100 % — dividing by the JPG sibling's 6000 px makes \
         the badge claim exactness about a different photograph"
    );

    // (3) …and the preference only applies while the frame PROVES it is the whole source. A capped
    //     develop (shown_long >= detail_cap) falls back to the header proxy, which is the honest
    //     residual this fix narrows rather than closes.
    *shown.borrow_mut() = (9000, 6000);
    crate::navigation::step_zoom_pct(&app, 7, &roi_src, &shown, &rot, true, true, cap, true, &Default::default());
    assert!(app.get_zoom_pct_valid(), "the header memo still answers when the frame cannot");
    assert_eq!(app.get_zoom_pct(), pct(6000.0), "...and it is the header's number, honestly the proxy");
}

/// The words every mounted zoom badge is showing (the panel's, the left pill's, the fullscreen
/// line's: whichever this rig mounts), read through the element finder like
/// `the_zoom_chip_stops_calling_a_zoomed_frame_fitted` does.
fn zoom_badge_words(app: &ui::MainWindow) -> Vec<String> {
    i_slint_backend_testing::ElementHandle::find_by_element_id(app, "FocusBadge::fbtext")
        .filter_map(|e| e.accessible_label().map(|s| s.to_string()))
        .collect()
}

/// ── Lane Z (glass trial, 13 November 2026) — **A RAW-ONLY PHOTO SHOWS ITS TRUE ZOOM RATIO.** ─────
///
/// The owner met it: on a photo with only a RAW the zoom button read "Zoomed —". The header probe
/// reads the finished file, a RAW-only shot has none, and O33 (rightly) refused to measure the RAW's
/// ~1600 px embedded preview as if it were the photograph. The RAW's DEVELOPED size now comes from
/// its metadata (`raw_src`, filled by the dims worker; its equality with the develop is proven in
/// falcon-decode over the test kits), so the number is true in Preview mode and in RAW mode — while
/// "Focus 1:1" still lights only over a frame that carries the photograph's resolution.
///
/// The RAW develops to 6024 px wide; the zoom is set to exactly 1:1 against it, so a true reading is
/// 100 % and any other divisor is visibly different.
///
/// L28 — REDDENED BY: dropping `.or(raw_dev…)` from `step_zoom_pct` (row 1 reads the dash again);
/// `let full_res = true` (row 1's word becomes "Focus 1:1" over the ~1600 px preview); dropping
/// `&& root.full-res` from FocusBadge's `sharp` (the same row, through the badge alone).
#[test]
fn a_raw_only_shot_shows_its_true_zoom_ratio_and_claims_1_1_only_over_a_full_size_frame() {
    use std::cell::RefCell;
    use std::collections::HashMap;
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1200.0, 800.0));
    let rot = crate::support::RotState::new(false);
    let roi_src: RefCell<crate::roi::SourceDims> = RefCell::new(crate::roi::SourceDims::new()); // no finished file
    let raw_src: RefCell<HashMap<usize, (u32, u32)>> = RefCell::new(HashMap::new());
    let shown = RefCell::new((1600u32, 1067u32)); // the RAW's embedded preview on the stage
    let cap = 8192u32;
    app.set_photo_ready(true);
    app.set_detail_live(true);
    app.set_detail_failed(false);
    hover(&app, 600.0, 300.0); // solve the layout so `base-w` (an OUT property) is real
    let sf = app.window().scale_factor();
    let base_w = app.get_base_w();
    assert!(base_w > 0.0, "the rig must have a laid-out stage for this row to measure anything");
    let zoom = 6024.0 / (base_w * sf); // exactly 1:1 against the developed width
    assert!(zoom > 1.0, "the photograph is larger than the stage, so this is a zoomed view");
    app.set_zoom(zoom);
    let pct = |nw: f32| (base_w * zoom * sf / nw * 100.0).round() as i32;
    assert_eq!(pct(6024.0), 100);
    assert_ne!(pct(1600.0), 100, "the preview's width must be a distinguishable divisor");
    let words = |a: &ui::MainWindow| {
        hover(a, 600.0, 300.0);
        let w = zoom_badge_words(a);
        assert!(!w.is_empty(), "a zoom badge must be mounted for the word rows to mean anything");
        w
    };
    // A passenger feeds the same `has_jpg` (false) as a RAW-only shot: the row below is both cases.
    let passenger = falcon_decode::Shot {
        id: 7,
        name: "IMG_1".into(),
        has_raw: true,
        has_jpg: false,
        raw: Some(std::path::PathBuf::from("C:/f/IMG_1.CR3")),
        jpg: Some(std::path::PathBuf::from("C:/f/IMG_1.jpg")),
        kind: falcon_decode::SrcKind::Jpeg,
        cloud_placeholder: false,
        sniffed: Some(falcon_decode::SrcKind::Unsupported),
    };
    let has_finished = passenger.has_jpg;

    // (0) Before the probe lands the chip claims nothing: the state the owner met, now a tick long.
    crate::navigation::step_zoom_pct(&app, 7, &roi_src, &shown, &rot, has_finished, true, cap, false, &raw_src);
    assert!(!app.get_zoom_pct_valid(), "no size yet: the claim-nothing state (O33)");

    // (1) PREVIEW MODE, a ~1600 px embedded preview: the TRUE number, and the word "Zoomed".
    raw_src.borrow_mut().insert(7, (6024, 4024));
    crate::navigation::step_zoom_pct(&app, 7, &roi_src, &shown, &rot, has_finished, true, cap, false, &raw_src);
    assert!(app.get_zoom_pct_valid(), "the developed size is known: a number, not a dash");
    assert_eq!(app.get_zoom_pct(), 100, "measured against the photograph, not the 1600 px preview");
    assert!(!app.get_zoom_full_res(), "an upscaled preview does not carry the photograph's resolution");
    assert!(
        words(&app).iter().all(|w| w == "Zoomed"),
        "no \"Focus 1:1\" (and no \"Loading…\") over a preview: {:?}",
        words(&app)
    );

    // (2) PREVIEW MODE, a full-size embedded preview a few pixels inside the crop: it carries it.
    *shown.borrow_mut() = (6000, 4000);
    crate::navigation::step_zoom_pct(&app, 7, &roi_src, &shown, &rot, has_finished, true, cap, false, &raw_src);
    assert_eq!(app.get_zoom_pct(), 100, "the number never depends on the frame");
    assert!(app.get_zoom_full_res(), "a full-size preview is the photograph's resolution");
    assert!(words(&app).iter().all(|w| w == "Focus 1:1"), "{:?}", words(&app));

    // (3) RAW MODE, an uncapped develop on the stage (Y2's presented width, equal to the probe).
    *shown.borrow_mut() = (6024, 4024);
    crate::navigation::step_zoom_pct(&app, 7, &roi_src, &shown, &rot, has_finished, true, cap, true, &raw_src);
    assert_eq!(app.get_zoom_pct(), 100);
    assert!(app.get_zoom_full_res());

    // (3b) R1: a RAW whose developed long side IS the decode limit, in its own uncapped frame of that
    //      size, is 1:1 (it read "Zoomed 100%": the old proof demanded a frame UNDER the cap)...
    raw_src.borrow_mut().insert(7, (cap, cap * 2 / 3));
    *shown.borrow_mut() = (cap, cap * 2 / 3);
    app.set_zoom(cap as f32 / (base_w * sf)); // exactly 1:1 against this RAW's developed width
    crate::navigation::step_zoom_pct(&app, 7, &roi_src, &shown, &rot, has_finished, true, cap, true, &raw_src);
    assert_eq!(app.get_zoom_pct(), 100);
    assert!(app.get_zoom_full_res(), "a frame carrying the RAW's own size at the limit is 1:1");
    assert!(words(&app).iter().all(|w| w == "Focus 1:1"), "{:?}", words(&app));
    // ...in Preview mode too (a full-size embedded preview of that size)...
    crate::navigation::step_zoom_pct(&app, 7, &roi_src, &shown, &rot, has_finished, true, cap, false, &raw_src);
    assert!(app.get_zoom_full_res());
    // ...but only while the DETAIL tier is on screen and the photo is ready (the readiness terms kept).
    crate::navigation::step_zoom_pct(&app, 7, &roi_src, &shown, &rot, has_finished, false, cap, true, &raw_src);
    assert!(!app.get_zoom_full_res(), "a fast-tier frame never earns 1:1");
    app.set_photo_ready(false);
    crate::navigation::step_zoom_pct(&app, 7, &roi_src, &shown, &rot, has_finished, true, cap, true, &raw_src);
    assert!(!app.get_zoom_full_res(), "a photo that is not ready never earns 1:1");
    app.set_photo_ready(true);
    app.set_zoom(zoom);

    // (4) RAW MODE, a develop CAPPED below a larger RAW: the true number (it was "—"), "Zoomed".
    raw_src.borrow_mut().insert(7, (9504, 6336));
    *shown.borrow_mut() = (cap, cap * 2 / 3);
    crate::navigation::step_zoom_pct(&app, 7, &roi_src, &shown, &rot, has_finished, true, cap, true, &raw_src);
    assert!(app.get_zoom_pct_valid());
    assert_eq!(app.get_zoom_pct(), pct(9504.0), "the developed size, not the capped frame's");
    assert!(!app.get_zoom_full_res(), "a capped develop is not 1:1 with the photograph");
    assert!(words(&app).iter().all(|w| w == "Zoomed"), "{:?}", words(&app));

    // (5) A RAW + JPG PAIR IS UNCHANGED: it never reads the RAW memo (here deliberately filled with a
    //     different size), its header is the divisor and the badge's claims are exactly as before.
    roi_src.borrow_mut().insert(7, (6000, 4000));
    *shown.borrow_mut() = (6000, 4000);
    crate::navigation::step_zoom_pct(&app, 7, &roi_src, &shown, &rot, true, true, cap, false, &raw_src);
    assert_eq!(app.get_zoom_pct(), pct(6000.0), "a pair is measured by its finished file");
    assert!(app.get_zoom_full_res(), "a shot with a finished file is never held back from 1:1");
}

/// v0.8.195 FIX TAIL (skeptic A, O3 — CONFIRMED) — **`step_adaptive_res`'S FIRST TEST ROW: A GROW
/// KEEPS THE STALE FRAMES, STILL MARKS THEM, AND THE LOG NAMES THE HOLD.**
///
/// The step has never had a rig row of any kind, before or after this round, and the round's close
/// claimed its new `(held — efficiency)` literal was "rig-asserted" when `grep` found the string in
/// no test at all. Consumer 5's observability half was therefore both unfalsified and unobserved,
/// and it is the ONLY surface that distinguishes "the posture is holding the sweep" from "the cache
/// happened to be warm" — the exact confusion its own comment says it exists to prevent.
///
/// The three claims: a same-tier GROW does not clear the caches (only a tier flip does); the kept
/// entries still READ stale against the new want, which is what makes the hold reversible with no
/// machinery; and the line's suffix names the hold rather than the ordinary sweep.
///
/// FALSIFIER (L28): clear the cache on a grow (drop the `if tier_flip` guard) and block 2 reddens;
/// suppress the MARK under the posture and block 3 reddens; give the held grow the ordinary grow's
/// sentence and block 4 reddens.
/// v0.8.196 (EFFICIENCY WAVE 2, §A) — **THE SUBSAMPLE BIAS GOES IN AND COMES BACK THROUGH THE
/// TIER-FLIP PATH, AND THE FLIP CLEARS THE CACHES IT IS SUPPOSED TO.**
///
/// The owner's laptop was decoding 2176 px SUPERSAMPLED frames at 447–1733 ms each on battery. The
/// bias halves that frame; the thing that has to be true for it to be reversible is that it rides
/// the SAME path a hand-flipped Fast View seg rides — `want_super` changes, `step_adaptive_res` sees
/// a tier flip, both caches clear, and the user's own setting is never written. This row drives the
/// real step through both edges on a Supersample install.
///
/// WHY THE CLEAR IS RIGHT AND NOT A COST TO AVOID: a tier flip really is a different decoded
/// resolution at the same dim bucket, and the entries carry no tier tag (that is v0.7.7 §57's whole
/// finding — the `sup` stamp exists so in-flight frames from the old tier are REJECTED at the
/// drain). Keeping them would display frames from the other tier; this is not a posture decision, it
/// is the pre-existing invariant, and the row asserts it holds on both edges.
///
/// v0.8.196 FIX TAIL (skeptic B, R6 — CONFIRMED): …AND NEITHER EDGE CLEARS A CACHE. The round
/// routed both through the unconditional `if tier_flip { clear }`, which drops the VRAM proxies and
/// the RAM L2 together — including the frame on the stage — at every engage and every release, on a
/// predicate that flaps every 2 s. Engage is a SHRINK (B3: keep, the frames are a superset), release
/// is a GROW (keep, mark stale, re-decode through the ordinary path). The USER's own flip still
/// clears, which is what keeps v0.7.7 §57 true, and this row drives all four.
///
/// RED-FIRST — RUN. With `efficiency_quality_super` returning `user_super` this reads
/// `the posture must flip a Supersample install to Subsample: left: true / right: false`; with
/// `cleared` fed `tier_flip` (i.e. the round's unconditional clear restored) it reads
/// `the ENGAGE edge is a shrink: every frame is kept (B3): left: 0 / right: 4`.
///
/// FALSIFIER (L28): write `app.set_quality_super(0)` inside the bias (i.e. change the SETTING rather
/// than bias the tier) and the release block reddens — the user's Supersample would never return;
/// drop the `mark_stale_tier` / `dim = 0` marks and the release block's stale-upgrade asserts redden
/// with a user stuck on Subsample quality after the posture has let go.
#[test]
fn a_posture_tier_flip_never_clears_a_cache_and_hands_the_users_tier_back() {
    use std::cell::{Cell, RefCell};
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    let app = boot();
    app.set_quality_super(1); // the owner's own install, and the field log's `(supersample)` line

    let cache: RefCell<crate::tick::FastCache> = RefCell::new(crate::tick::FastCache::new());
    let entry = || crate::tick::FastEntry {
        rendition: Default::default(),
        img: slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(1, 1)),
        w: 1, h: 1,
        blur: std::sync::Arc::from(vec![0u8; 4].into_boxed_slice()),
        bw: 1, bh: 1, dim: 2048, turns: 0,
    };
    for i in 0..4usize {
        cache.borrow_mut().insert(i, entry());
    }
    let l2 = RefCell::new(crate::l2::L2Store::new(2 * 1024 * 1024 * 1024, 32_000_000_000));
    // …and real RAM residents, because `mark_stale_tier` is half the claim this row makes.
    let l2_entry = || crate::l2::L2Entry {
        rendition: Default::default(),
        rgba: std::sync::Arc::from(vec![0u8; 64].into_boxed_slice()),
        w: 4, h: 4,
        blur: std::sync::Arc::from(vec![0u8; 64].into_boxed_slice()),
        bw: 4, bh: 4, dim: 2048, gamut: falcon_color::Gamut::Srgb,
        master: false, epoch: 0,
    };
    for i in 0..4usize {
        l2.borrow_mut().insert(i, l2_entry(), 0, &|_| false);
    }
    let bk = RefCell::new(crate::tick::BackdropKey::default());
    let dim_atomic = AtomicU32::new(2048);
    let sup_atomic = AtomicBool::new(true); // the live tier: Supersample
    let want_cell = Cell::new(2048u32);
    let want_super = Cell::new(true);
    let t0 = std::time::Instant::now();
    let since = RefCell::new(t0);
    // v0.8.196 fix tail: `bias` (the debounced sampling term) and `eff` (the live posture bit) are
    // separate arguments now, and `user_super_applied` is what tells a POSTURE flip from a USER one.
    let user_super_applied = Cell::new(true);
    let step = |now: std::time::Instant, eff: bool| {
        crate::browse_limits::step_adaptive_res(
            &app, now, true, 8192, &want_cell, &want_super, &since, &dim_atomic, &sup_atomic,
            &cache, &l2, &bk, &user_super_applied, eff, eff,
        );
    };

    // ── ENGAGE. Two calls, exactly as the real tick makes them: the first registers the new want
    //    and stamps the 250 ms debounce, and only a later tick applies it.
    step(t0, true);
    assert!(sup_atomic.load(Ordering::Relaxed), "the debounce holds the first tick");
    step(t0 + std::time::Duration::from_millis(400), true);
    assert!(
        !sup_atomic.load(Ordering::Relaxed),
        "the posture must flip a Supersample install to Subsample"
    );
    assert_eq!(app.get_quality_super(), 1, "…without ever writing the user's own setting");
    // ── v0.8.196 FIX TAIL (skeptic B, R6 — CONFIRMED): **THE ENGAGE EDGE COSTS NOTHING.** ──────
    // The round cleared the fast VRAM cache AND the RAM L2 on every posture edge, the frame on the
    // stage included — a soft or blank stage plus a cold strip at every unplug and every replug, on
    // a predicate that flaps. Supersample → Subsample is a SHRINK by the code's own B3 rule (the
    // cached frames are a strict quality superset and the GPU downsamples them for free), so it
    // keeps everything and re-decodes nothing.
    assert_eq!(cache.borrow().len(), 4, "the ENGAGE edge is a shrink: every frame is kept (B3)");
    assert_eq!(l2.borrow().len(), 4, "…and so is every RAM resident");
    for i in 0..4usize {
        assert_eq!(
            crate::render_prefetch::fast_want_class(cache.borrow().get(&i), 2048, 0),
            None,
            "…and each one still SATISFIES the want, so nothing is even re-asked for"
        );
    }

    // ── RELEASE. Subsample → Supersample is a GROW: the frames are a quality SUBSET, so they stay
    //    on stage as stand-ins and are marked for re-decode through the ordinary wanted path, exactly
    //    as a window grow's are. Still no clear, and nothing on screen is dropped.
    step(t0 + std::time::Duration::from_millis(500), false);
    step(t0 + std::time::Duration::from_millis(900), false);
    assert!(
        sup_atomic.load(Ordering::Relaxed),
        "released, the user's own Fast View setting is what the tier follows again"
    );
    assert_eq!(cache.borrow().len(), 4, "the RELEASE edge keeps its frames too — nothing flashes");
    assert_eq!(l2.borrow().len(), 4, "…and the RAM residents keep their bytes");
    for i in 0..4usize {
        assert_eq!(
            crate::render_prefetch::fast_want_class(cache.borrow().get(&i), 2048, 0),
            Some(true),
            "…but each now reads STALE-UPGRADE, so the ordinary path re-decodes it in place"
        );
    }
    assert!(
        l2.borrow().get(0, 2048).is_none(),
        "…and the RAM tier refuses to serve a wrong-tier resident (mark_stale_tier)"
    );

    // ── AND A SUBSAMPLE INSTALL SEES NOTHING AT ALL — no flip, no mark, on either edge.
    app.set_quality_super(0);
    step(t0 + std::time::Duration::from_millis(1_000), false);
    step(t0 + std::time::Duration::from_millis(1_400), false);
    cache.borrow_mut().clear();
    for i in 0..4usize {
        cache.borrow_mut().insert(i, entry());
    }
    step(t0 + std::time::Duration::from_millis(1_500), true);
    step(t0 + std::time::Duration::from_millis(1_900), true);
    assert!(!sup_atomic.load(Ordering::Relaxed), "already Subsample: the bias is a no-op");
    assert_eq!(cache.borrow().len(), 4, "…so nothing is cleared and no frame is re-decoded");
    for i in 0..4usize {
        assert_eq!(
            crate::render_prefetch::fast_want_class(cache.borrow().get(&i), 2048, 0),
            None,
            "…and nothing is even marked"
        );
    }

    // ── THE USER'S OWN FLIP STILL CLEARS, which is what keeps v0.7.7 §57 true. Both caches, both
    //    directions, exactly as before this wave.
    app.set_quality_super(1);
    step(t0 + std::time::Duration::from_millis(2_000), false);
    step(t0 + std::time::Duration::from_millis(2_400), false);
    assert!(sup_atomic.load(Ordering::Relaxed), "premise: his own flip landed");
    assert!(cache.borrow().is_empty(), "a USER tier flip clears the fast cache — it always has");
    assert_eq!(l2.borrow().len(), 0, "…and the RAM L2 with it (v0.7.7 §57)");

    // ── v0.8.196 TAIL 2 (verifier DEVIATION 3a-i): …AND STILL DOES AFTER HE MOVES THE SEG WHILE
    //    THE POSTURE IS HOLDING IT. This is the state item 9 exists to create: the Fast View note
    //    tells him the posture is using Subsample, he goes to that very Seg, and while the bias
    //    masks it `want_super` is false for either of his values — so the apply block cannot see
    //    his change, and the applied bit went stale. His NEXT genuine flip then read as the
    //    POSTURE's and took the grow path instead of the clear the ruling promises.
    //
    // RED-FIRST — RUN. With the `if bias { user_super_applied.set(user_super) }` re-sync removed
    // this reads `his own Supersample flip clears, even after he moved the Seg under the posture:
    // left: 4 / right: 0`.
    for i in 0..4usize {
        cache.borrow_mut().insert(i, entry());
    }
    for i in 0..4usize {
        l2.borrow_mut().insert(i, l2_entry(), 0, &|_| false);
    }
    // ENGAGE, then he picks Subsample under the mask (nothing can flip — the tier is already there).
    step(t0 + std::time::Duration::from_millis(3_000), true);
    step(t0 + std::time::Duration::from_millis(3_400), true);
    app.set_quality_super(0);
    step(t0 + std::time::Duration::from_millis(3_500), true);
    step(t0 + std::time::Duration::from_millis(3_900), true);
    assert!(!sup_atomic.load(Ordering::Relaxed), "the tier is Subsample throughout the mask");
    // RELEASE onto his new choice: still Subsample, so still no flip and still nothing to clear.
    step(t0 + std::time::Duration::from_millis(4_000), false);
    step(t0 + std::time::Duration::from_millis(4_400), false);
    assert!(!sup_atomic.load(Ordering::Relaxed), "released onto his own Subsample: no flip");
    assert_eq!(cache.borrow().len(), 4, "…and nothing was cleared on the way through");
    // NOW his own flip, released, on a posture that has let go of the tier entirely.
    app.set_quality_super(1);
    step(t0 + std::time::Duration::from_millis(4_500), false);
    step(t0 + std::time::Duration::from_millis(4_900), false);
    assert!(sup_atomic.load(Ordering::Relaxed), "premise: the flip landed");
    assert_eq!(
        cache.borrow().len(),
        0,
        "his own Supersample flip clears, even after he moved the Seg under the posture"
    );
    assert_eq!(l2.borrow().len(), 0, "…both tiers, exactly as v0.7.7 §57 requires");
}

#[test]
fn a_grow_under_the_posture_keeps_its_stale_frames_and_the_log_names_the_hold() {
    use std::cell::{Cell, RefCell};
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    let app = boot();
    app.set_quality_super(0);

    let cache: RefCell<crate::tick::FastCache> = RefCell::new(crate::tick::FastCache::new());
    let entry = |dim: u32| crate::tick::FastEntry {
        rendition: Default::default(),
        img: slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(1, 1)),
        w: 1, h: 1,
        blur: std::sync::Arc::from(vec![0u8; 4].into_boxed_slice()),
        bw: 1, bh: 1, dim, turns: 0,
    };
    for i in 0..4usize {
        cache.borrow_mut().insert(i, entry(2048));
    }
    let l2 = RefCell::new(crate::l2::L2Store::new(0, 32_000_000_000));
    let bk = RefCell::new(crate::tick::BackdropKey::default());
    let dim_atomic = AtomicU32::new(2048);
    let sup_atomic = AtomicBool::new(false);
    let want_cell = Cell::new(2048u32);
    let want_super = Cell::new(false);
    let t0 = std::time::Instant::now();
    let since = RefCell::new(t0);

    // ── (1) A GROW, produced the way the app produces one: the WINDOW gets bigger and the stage
    //        follows it. (`stage-w` / `stage-h` are `out` properties — Slint keeps their setters
    //        private, which is right: the layout owns them, and a test that wrote them would be
    //        driving a number the real app cannot.)
    //
    //        TWO CALLS, exactly as the real tick makes them: the first REGISTERS the new want and
    //        stamps the debounce clock, and only a later tick past the 250 ms window applies it.
    //        That is the maximize case in miniature.
    app.window().set_size(slint::LogicalSize::new(4000.0, 1200.0));
    let user_super_applied = Cell::new(false); // this row's fixture is a Subsample install
    crate::browse_limits::step_adaptive_res(
        &app, t0, true, 8192, &want_cell, &want_super, &since, &dim_atomic, &sup_atomic,
        &cache, &l2, &bk, &user_super_applied,
        true, true,
    );
    assert_eq!(
        dim_atomic.load(Ordering::Relaxed),
        2048,
        "the 250 ms debounce holds the first tick — a resize is not applied mid-drag"
    );
    let now = t0 + std::time::Duration::from_millis(400);
    crate::browse_limits::step_adaptive_res(
        &app, now, true, 8192, &want_cell, &want_super, &since, &dim_atomic, &sup_atomic,
        &cache, &l2, &bk, &user_super_applied,
        true, true, // the posture is ENGAGED (bias + observability)
    );
    let grown = dim_atomic.load(Ordering::Relaxed);
    assert!(grown > 2048, "premise: the fixture really produced a GROW ({grown} px)");

    // ── (2) THE CACHE SURVIVES IT. Only a supersample TIER FLIP clears; a grow keeps both tiers
    //        so the stale entries carry on displaying, image-fit upscaled and slightly soft.
    assert_eq!(cache.borrow().len(), 4, "a same-tier grow must not clear the fast cache");

    // ── (3) …AND THEY STILL READ STALE. This is the half that makes the hold reversible with no
    //        machinery at all: the MARK is untouched, so releasing re-sharpens through the ordinary
    //        want path (see `the_efficiency_posture_holds_the_grow_re_decode_and_still_marks_it_stale`).
    for i in 0..4usize {
        assert_eq!(
            crate::render_prefetch::fast_want_class(cache.borrow().get(&i), grown, 0),
            Some(true),
            "index {i} must still read STALE-UPGRADE against the grown want — the posture holds the \
             ask, never the mark"
        );
    }

    // ── (4) AND THE LINE NAMES THE HOLD, which is the only way a measurement pass can tell a
    //        withheld sweep from a warm cache.
    let held = crate::support::adaptive_res_suffix(false, true, true);
    let free = crate::support::adaptive_res_suffix(false, true, false);
    assert!(held.contains("held") && held.contains("Eco"), "{held}");
    assert_ne!(held, free, "a withheld sweep and a running one may not share a sentence");
}


#[test]
fn scan_abort_restores_live_photo_and_empty_folder_hud() {
    let app = boot();
    let mut memory = crate::support::ScanHudMemory::default();
    app.set_path_text("A/first.jpg".into());
    app.set_path_mid("A/first.jpg".into());
    app.set_path_dir("A".into());
    memory.remember(&app);
    app.set_scanning(true);
    app.set_path_text("Scanning B…".into());
    app.set_path_mid("".into());
    app.set_path_dir("".into());
    // C supersedes B but its resolution fails. A moved to another photo in the
    // meantime, so restoring the captured first.jpg would itself be stale.
    memory.remember(&app);
    let shot = falcon_decode::Shot {
        id: 1, name: "second".into(), has_raw: false, has_jpg: true,
        raw: None, jpg: Some(std::path::PathBuf::from("A/second.jpg")),
        kind: falcon_decode::SrcKind::Jpeg, cloud_placeholder: false, sniffed: None,
    };
    memory.restore(&app, Some(&shot));
    assert!(!app.get_scanning());
    assert!(app.get_path_text().contains("second.jpg"));
    assert!(app.get_path_mid().contains("second.jpg"));
    assert_eq!(app.get_path_dir().as_str(), crate::support::hud_dir(std::path::Path::new("A")));

    app.set_path_text("empty A".into());
    app.set_path_mid("".into());
    app.set_path_dir("".into());
    memory.remember(&app);
    app.set_scanning(true);
    app.set_path_text("Scanning B…".into());
    memory.remember(&app);
    memory.restore(&app, None);
    assert!(!app.get_scanning());
    assert_eq!(app.get_path_text().as_str(), "empty A", "an empty folder has no live shot to reconstruct");
    assert_eq!((app.get_path_mid().as_str(), app.get_path_dir().as_str()), ("", ""));

    memory.restore(&app, None);
    assert_eq!(app.get_path_text().as_str(), "empty A", "failure before any scan HUD change preserves the live label");

    memory.remember(&app);
    app.set_scanning(true);
    app.set_path_text("Scanning B…".into());
    // A completed scan installs B and closes its scanning state. Its retained
    // snapshot is obsolete even if B is empty and there is no current photo.
    app.set_scanning(false);
    app.set_path_text("empty B".into());
    memory.restore(&app, None);
    assert_eq!(app.get_path_text().as_str(), "empty B", "a later invalid target cannot restore an old successful scan's snapshot");
}

/// Restoring modal-open-fs to modal-open(-base) blocks the ready-batch F11 event.
#[test]
fn opening_ready_photo_allows_fullscreen_without_unlocking_edits() {
    use slint::platform::{Key, WindowEvent as W};
    use std::{cell::Cell, rc::Rc};
    for native in [false, true] {
        let app = boot();
        app.set_native_window_controls(native);
        app.set_welcome_open(false);
        app.set_opening_photo(true);
        let calls = Rc::new(Cell::new(0));
        let c = calls.clone();
        app.on_toggle_fullscreen(move || c.set(c.get() + 1));
        let press = || {
            app.window().dispatch_event(W::KeyPressed { text: Key::F11.into() });
            app.window().dispatch_event(W::KeyReleased { text: Key::F11.into() });
        };
        assert!(app.get_modal_open_fs(), "keep the guard before the first photo is ready");
        press();
        assert_eq!(calls.get(), 0);
        app.set_photo_ready(true);
        app.set_empty_state(false);
        for boundary in [false, true] {
            app.set_opening_wait_dir(if boundary { 1 } else { 0 });
            // Queue entry 6 (changed on purpose): edits no longer wait for the folder, only for an
            // unfinished edge the person has asked past.
            assert_eq!(app.get_modal_open(), boundary, "edits wait only at an unfinished edge");
            assert!(!app.get_modal_open_fs(), "fullscreen needs no complete folder");
            press();
        }
        assert_eq!(calls.get(), 2, "F11 reaches its real callback during discovery and edge waits");
        app.set_settings_open(true);
        assert!(app.get_modal_open_fs());
        press();
        app.set_settings_open(false);
        ask_confirm(&app, ConfirmKind::Delete);
        assert!(app.get_modal_open_fs());
        press();
        assert_eq!(calls.get(), 2, "real dialogs still own input");
        app.set_confirm_kind(0);
        app.set_welcome_open(true);
        assert_eq!(app.get_modal_open_fs(), !native, "keep the existing Mac welcome exception");
    }
}

/// Drive the real inspection callbacks at Fit, then look for the request on the real ROI
/// worker channel at specific tick times. The source is larger than the capped base.
fn sharp_zoom_input_first_request(
    dims_at_click: bool,
    since_photo_move_ms: u64,
    input: impl FnOnce(&ui::MainWindow, f32, f32),
) -> Option<u64> {
    use crate::*;
    let app = boot();
    app.set_welcome_open(false);
    app.set_empty_state(false);
    app.set_grid_open(false);
    app.set_film_visible(false);
    app.set_raw_open(false);
    app.set_info_open(false);
    app.set_photo_ready(true);
    app.set_roi_hi_res(true);
    app.set_img_aspect(1.5);
    app.set_zoom(1.0);
    let roi = Rc::new(RoiZoom::new());
    let source_size = (8192, 5464);
    if dims_at_click { roi.src.borrow_mut().insert(0, source_size); }
    let rot = Rc::new(RotState::new(true));
    let meta = Rc::new(meta::PerShotMeta::new(1));
    let (dims_tx, dims_rx) = std::sync::mpsc::channel();
    inspection::wire(
        &app, &Default::default(), &Rc::new(Cell::new(Instant::now())),
        &Rc::new(RefCell::new((2048, 1366))), &roi, &meta, &dims_tx,
        &Arc::new(AtomicU64::new(1)), &Rc::new(RefCell::new(0)), &rot,
    );
    input(&app, app.get_stage_w() / 2.0, app.get_stage_h() / 2.0);
    assert!(app.get_zoom() > 1.0, "the input was accepted");
    if !dims_at_click {
        assert_eq!(dims_rx.try_recv().ok(), Some((0, 1)), "the click asked for its missing dimensions");
        roi.src.borrow_mut().insert(0, source_size);
    }
    let (request_tx, request_rx) = std::sync::mpsc::channel();
    let start = Instant::now();
    let last_motion = RefCell::new(start - Duration::from_millis(since_photo_move_ms));
    let settle = RefCell::new(start);
    let last_view = Cell::new((1.0, 0.0, 0.0));
    let busy = AtomicBool::new(false);
    for offset in [0, 69, 70, 149, 150] {
        roi::step_roi_single(
            &app, 0, 1, start + Duration::from_millis(offset), 1, &RefCell::new(false),
            &Cell::new(false), &last_view, &settle, &last_motion, 600, &roi, &meta.dims_requested,
            &dims_tx, &busy, &request_tx, &Cell::new(256), &Cell::new(2048), 128 << 20,
            &Cell::new(1.0), false, &Default::default(), &rot, &[],
        );
        if let Ok(request) = request_rx.try_recv() {
            assert_eq!(request.crops.len(), 1);
            assert_eq!(request.crops[0].key.destination(), Some((1, 0)));
            assert!(!request.rects.is_empty());
            return Some(offset);
        }
    }
    None
}

#[test]
fn sharp_zoom_input_known_click_starts_on_the_first_tick() {
    assert_eq!(sharp_zoom_input_first_request(true, 5000, |a, x, y| a.invoke_photo_clicked(x, y)), Some(0));
}

#[test]
fn sharp_zoom_input_wheel_pan_and_provisional_click_keep_the_view_wait() {
    assert_eq!(sharp_zoom_input_first_request(true, 5000, |a, x, y| a.invoke_zoom_at(x, y, 1.0)), Some(70));
    assert_eq!(sharp_zoom_input_first_request(true, 5000, |a, x, y| {
        a.invoke_photo_clicked(x, y);
        a.invoke_pan_start();
        a.invoke_pan_move(75.0, 50.0);
    }), Some(70));
    assert_eq!(sharp_zoom_input_first_request(false, 5000, |a, x, y| a.invoke_photo_clicked(x, y)), Some(70));
}

#[test]
fn sharp_zoom_input_click_keeps_the_photo_change_wait() {
    assert_eq!(sharp_zoom_input_first_request(true, 0, |a, x, y| a.invoke_photo_clicked(x, y)), Some(150));
}

#[test]
fn opening_photo_accepts_inspection_before_collection_ready() {
    use crate::*;
    let app = boot();
    app.set_welcome_open(false); app.set_empty_state(false);
    app.set_grid_open(false); app.set_film_visible(false);
    app.set_raw_open(false); app.set_info_open(false);
    app.set_opening_photo(true); app.set_photo_ready(true);
    app.set_img_aspect(1.5);
    let roi = Rc::new(RoiZoom::new());
    roi.src.borrow_mut().insert(0, (8192, 5464));
    let meta = Rc::new(meta::PerShotMeta::new(1));
    let (tx, _rx) = std::sync::mpsc::channel();
    let input = Rc::new(Cell::new(Instant::now() - Duration::from_secs(5)));
    inspection::wire(&app, &Rc::new(RefCell::new((0.,0.))), &input,
        &Rc::new(RefCell::new((1600,1067))), &roi, &meta, &tx,
        &Arc::new(AtomicU64::new(1)), &Rc::new(RefCell::new(0)), &Rc::new(RotState::new(true)));
    hover(&app, 600., 400.);
    let stage = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "MainWindow::stage").next().unwrap();
    let pos = stage.absolute_position(); let size = stage.size();
    // Queue entry 6 (changed on purpose): one opening mode now, so the same pass twice.
    for _pass in 0..2 {
        assert!(!app.get_modal_open(), "a folder still loading holds no edit");
        app.set_zoom(1.);
        // A real stage pointer click, wired to production handlers, before scan completion.
        click(&app, pos.x + size.width/2., pos.y + size.height/2., i_slint_core::items::PointerEventButton::Left);
        assert!(app.get_zoom() > 4., "45MP source zooms immediately while its folder loads");
        assert!(input.get().elapsed() < Duration::from_secs(1), "click inspection suppresses speculation");
        app.invoke_pan_start(); app.invoke_pan_move(20., 15.);
        assert!(app.get_pan_x() > 0.);
        app.invoke_pan_reset(); assert_eq!(app.get_zoom(), 1.);
        app.invoke_zoom_at(300.,200.,1.); assert!(app.get_zoom()>1.);
        app.invoke_pan_reset();
    }
    app.set_photo_ready(false);
    app.invoke_photo_clicked(300.,200.); app.invoke_zoom_at(300.,200.,1.);
    assert_eq!(app.get_zoom(),1.,"stale/thumbnail stand-ins remain protected");
    app.set_photo_ready(true); app.set_settings_open(true);
    app.invoke_photo_clicked(300.,200.); app.invoke_zoom_at(300.,200.,1.);
    assert_eq!(app.get_zoom(),1.,"real dialogs still own input");
    app.set_settings_open(false); app.set_welcome_open(true);
    app.invoke_photo_clicked(300.,200.); app.invoke_zoom_at(300.,200.,1.); app.invoke_pan_reset();
    assert_eq!(app.get_zoom(),1.,"the welcome guide still owns input");
    app.set_welcome_open(false);
    assert!(!app.get_inspection_blocked());
    // An open menu's dismiss overlay covers the stage, and the wheel and zoom badge read
    // `photo-popup-open`. The zoom commands themselves (the Fit key, the Mac menu rows, a pinch)
    // keep working under a menu, as in 1.0.5.
    app.set_ctx_x(0.); app.set_ctx_y(0.); crate::photo_menu::show(&app, false);
    assert!(app.get_photo_popup_open(), "the photo's pointer surfaces yield to an open menu");
    app.invoke_photo_clicked(300.,200.);
    assert!(app.get_zoom() > 1., "an open menu does not disable the zoom commands");
    app.invoke_pan_reset();
    assert_eq!(app.get_zoom(),1.,"Fit works under an open menu");
    app.set_ctx_open(false);
}

/// Removing the overlay wait term, restoring grid-arrow clamping or hiding pending
/// tiles reproduces the silent temporary end and makes this regression fail.
#[test]
fn batch_boundary_loading_is_visible_and_placeholder_clicks_are_not_photo_actions() {
    use crate::photo_open;
    use i_slint_backend_testing::ElementHandle as E;
    use i_slint_core::items::PointerEventButton;
    use slint::platform::Key;
    use std::{cell::RefCell, rc::Rc};
    let app = boot_titlebar();
    app.set_motion_ui(false); app.set_empty_state(false);
    app.set_opening_photo(true); app.set_photo_ready(true);
    app.set_opening_before(true); app.set_opening_after(true);
    app.set_count_all(21); app.set_cur_idx(20); app.set_grid_open(true);
    app.set_grid_cols(2); app.set_grid_virtual_h(300.); app.set_grid_win_y(8.);
    let pending = photo_open::pending_tile(21, 21, (true, true));
    app.set_grid_items(slint::ModelRc::new(slint::VecModel::from(vec![pending])));
    let calls = Rc::new(RefCell::new(Vec::new()));
    let seen = calls.clone(); app.on_sel_jump(move |i| seen.borrow_mut().push(i));
    let rows = Rc::new(std::cell::Cell::new(0)); let seen = rows.clone();
    app.on_grid_boundary_step(move |direction| seen.set(direction));
    let edits = Rc::new(std::cell::Cell::new(0));
    let e = edits.clone(); app.on_sel_toggle_flag(move |_,_| e.set(e.get()+1));
    let e = edits.clone(); app.on_ctx_populate(move |_, _, _| e.set(e.get()+1));
    hover(&app, 700., 400.);
    assert!(!app.get_opening_boundary_wait());
    assert!(E::find_by_element_id(&app,"MainWindow::folder-scan-overlay").next().is_none());
    key(&app, Key::DownArrow);
    assert_eq!(rows.get(), 1, "grid arrows retain row intent separately from photo clicks");
    assert!(calls.borrow().is_empty(), "a row wait must not jump to the batch edge");
    let tile = E::find_by_element_id(&app,"GridThumb::jta").next().unwrap();
    tile.mock_single_click(PointerEventButton::Left);
    tile.mock_single_click(PointerEventButton::Right);
    assert_eq!(*calls.borrow(), vec![21], "placeholder has a navigation target, no photo identity");
    assert_eq!(edits.get(),0);
    assert!(!app.get_ctx_open());
    assert!(photo_open::hold_boundary(&app,21,21));
    assert!(photo_open::hold_boundary(&app,25,21));
    assert_eq!(app.get_opening_wait_dir(),1,"repeats retain one direction, not a step count");
    hover(&app,700.,400.);
    assert!(app.get_opening_boundary_wait());
    assert!(E::find_by_element_id(&app,"MainWindow::folder-scan-overlay").next().is_some());
    assert!(app.get_photo_ready(),"loading feedback must not delay scan promotion");
    assert!(!photo_open::hold_boundary(&app,19,21));
    assert!(!app.get_opening_boundary_wait(),"browsing back cancels the wait");
    app.set_opening_photo(false);
    assert!(!photo_open::hold_boundary(&app,21,21));
}

#[test]
fn batch_boundary_grid_keys_keep_the_original_photo_and_row_width() {
    use crate::photo_open;
    use slint::platform::Key;
    let app = boot();
    app.set_opening_photo(true); app.set_photo_ready(true); app.set_grid_open(true);
    app.set_opening_before(true); app.set_opening_after(true);
    app.set_count_all(21); app.set_cur_idx(18); app.set_grid_cols(4);
    let weak = app.as_weak();
    app.on_grid_boundary_step(move |direction| {
        let a = weak.upgrade().unwrap();
        assert_eq!(photo_open::grid_row_navigation(&a, a.get_cur_idx() as usize,
            a.get_count_all() as usize, direction), None);
    });
    app.on_sel_jump(|_| panic!("unfinished grid row must keep the original photo, not jump to its edge"));
    key(&app, Key::DownArrow);
    assert_eq!(app.get_cur_idx(),18);
    assert_eq!(app.get_opening_wait_dir(),4);
    app.set_grid_cols(2); key(&app,Key::DownArrow);
    assert_eq!(app.get_opening_wait_dir(),4,"a smaller row fitting in the batch must not cancel the wait");
    app.set_grid_cols(5); key(&app,Key::DownArrow);
    assert_eq!(app.get_opening_wait_dir(),4,"repeat/resizing keeps the originally requested row");
    // The current photo has moved from batch index 18 to full-folder index 38.
    assert_eq!(photo_open::promoted_navigation(38,100,app.get_opening_wait_dir(),false,(false,false)),(42,0));
    app.set_grid_cols(4);
    assert_eq!(photo_open::grid_row_navigation(&app,18,21,-1),Some(14));
    assert_eq!(app.get_opening_wait_dir(),0,"reverse movement cancels the pending Down");
    app.set_cur_idx(2); key(&app,Key::UpArrow);
    assert_eq!(app.get_cur_idx(),2); assert_eq!(app.get_opening_wait_dir(),-4);
    assert_eq!(photo_open::promoted_navigation(38,100,-4,false,(false,false)),(34,0));
}

// Falsifier: publish source facts only when current != last_seen, or guess from the filename.
#[test]
fn release_ui_source_format_refreshes_without_navigation() {
    use falcon_decode::{Shot, SrcKind};
    use std::{
        cell::{Cell, RefCell},
        time::Instant,
    };
    let app = boot();
    app.set_motion_ui(false);
    app.set_empty_state(false);
    app.set_raw_open(true);
    let mut shot = Shot {
        id: 0,
        name: "same".into(),
        has_raw: true,
        has_jpg: true,
        raw: Some("same.RAF".into()),
        jpg: Some("same.JPG".into()),
        kind: SrcKind::Png,
        sniffed: Some(SrcKind::Png),
        cloud_placeholder: false,
    };
    let update = |shots: &[Shot]| {
        crate::navigation::step_bookkeeping(
            &app,
            Instant::now(),
            &RefCell::new(0),
            &RefCell::new(0),
            &RefCell::new(Instant::now()),
            &RefCell::new(None),
            &RefCell::new(Vec::new()),
            shots,
            &RefCell::new(vec![0]),
            &RefCell::new(vec![0]),
            &Cell::new(false),
            &Cell::new(None),
        );
        hover(&app, 700., 400.);
    };
    let visible = |text| {
        i_slint_backend_testing::ElementHandle::find_by_accessible_label(&app, text)
            .next()
            .is_some()
    };
    update(&[shot.clone()]);
    assert_eq!(app.get_cur_finished_format().as_str(), "PNG");
    assert!(visible("PNG"));
    shot.kind = SrcKind::Heic;
    shot.sniffed = Some(SrcKind::Heic);
    update(&[shot.clone()]);
    assert_eq!(app.get_cur_finished_format().as_str(), "HEIC");
    assert!(visible("HEIC"));
    assert_eq!(
        crate::support::ctx_populate_fields(Some(&shot), &[]).copy_fmt_label,
        "Copy HEIC"
    );
    shot.kind = SrcKind::Jpeg;
    shot.has_jpg = false;
    shot.jpg = Some("undecodable.AVIF".into());
    update(&[shot]);
    assert!(!app.get_cur_has_finished());
    assert!(visible("Preview"));
    update(&[]);
    assert!(!app.get_cur_has_raw());
    assert_eq!(app.get_cur_finished_format().as_str(), "Image");
}


// ── Delete round: the refresh on coming back (11 November 2026) ────────────────────────────────────────────

/// The refresh on coming back, on a real folder of generated files, end to end but for the window's activation:
/// the tick's own ask (`file_queue::ask_on_return`, fed "away" then "in front" as `falcon_is_active` reads them),
/// the real reread (`file_queue::Reread`), the real listing on its own thread (`file_queue::spawn_listing`, the
/// app's `reopen_scan` with id 0 and the folder's live sort), its acceptance against the real stamps with the
/// real holds read from the window (`support::LandingHolds::from_window`), the landing settled by photo
/// (`photo_open::settle_by_photo`, as `apply_scan` settles it), and the landing itself through commit 11's
/// `SlideRig` (prepared work, view and scroll kept by `RescanCarry`, the slide and the blue edge), one frame
/// after. The tick's order: the ask, the folder guard, the acceptance, the listing's start.
struct ReturnRig {
    row: std::rc::Rc<crate::folder_table::FolderRow>,
    store: crate::review_store::ReviewStore,
    rot: crate::RotState,
    slide: SlideRig,
    dir: std::path::PathBuf,
    reread: std::cell::RefCell<crate::file_queue::Reread>,
    /// The tick's last known answer to "is Falcon in front?".
    front: std::cell::Cell<Option<bool>>,
    /// `listing_stamps`, as the last landing left them.
    stamps: std::cell::RefCell<Option<crate::support::ListingStamps>>,
    /// The folder generation as the listing's thread reads it, to stop reading when it's out of date.
    gen: std::sync::Arc<std::sync::atomic::AtomicU64>,
    queue: crate::file_queue::FileQueue,
    /// The folder's live sort, which a listing sorts by (`folder_attrs.sort`).
    sort: std::cell::RefCell<Option<String>>,
    applying: std::cell::Cell<bool>,
}

impl Drop for ReturnRig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// HWU_0001.jpg and on, as a camera names them.
fn return_files(n: usize) -> Vec<String> {
    (1..=n).map(|i| format!("HWU_{i:04}.jpg")).collect()
}

impl ReturnRig {
    /// A new folder holding `files` (generated bytes, never a photo), listed as its open lists it, with the person
    /// on `on`, Falcon in front.
    fn new(tag: &str, files: &[String], on: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("falcon_return_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for f in files {
            std::fs::write(dir.join(f), [1u8; 16]).unwrap();
        }
        let input = crate::file_queue::ListingInput { review_on_return: None, library: None, live: Default::default(), live_sort: None, sort_lru: Vec::new(), sort_cap: 0, inline_dates: false };
        let mut opened = crate::file_queue::run_listing(&dir, input, falcon_decode::scan_folder_with_metadata).result.expect("the folder lists");
        let stamps = opened.stamps.take();
        let table = std::rc::Rc::new(crate::folder_table::FolderTable::new());
        let row = table.land_open(dir.to_str().unwrap(), false);
        let listing = row.land_list((&[], &Default::default()), &opened.shots);
        let store = crate::review_store::ReviewStore::new(table.clone());
        store.install(listing.index, opened.ratings, opened.marks);
        row.photo_review.borrow_mut().opened(Default::default(), opened.review_origin.stamp(), false);
        let rig = Self {
            row, store, rot: crate::RotState::in_table(false, table),
            slide: SlideRig::new(opened.shots, on, false, true),
            dir,
            reread: Default::default(),
            front: std::cell::Cell::new(Some(true)),
            stamps: std::cell::RefCell::new(stamps),
            gen: Default::default(),
            queue: crate::file_queue::FileQueue::new(),
            sort: Default::default(),
            applying: std::cell::Cell::new(false),
        };
        rig.slide.settle();
        rig
    }

    fn app(&self) -> &ui::MainWindow {
        &self.slide.app
    }

    /// Another program writes `file` in the folder: a new file, or one saved over with a new size.
    fn write(&self, file: &str, size: usize) {
        std::fs::write(self.dir.join(file), vec![2u8; size]).unwrap();
    }

    fn remove(&self, file: &str) {
        std::fs::remove_file(self.dir.join(file)).unwrap();
    }

    fn on_screen(&self) -> String {
        self.dir.display().to_string()
    }

    /// The person goes to another program: the tick reads "not in front".
    fn away(&self) {
        assert!(!crate::file_queue::ask_on_return(&self.front, Some(false), &self.on_screen(), &self.reread), "leaving asks nothing");
    }

    /// …and comes back: "in front". `true`: it asked.
    fn back(&self) -> bool {
        crate::file_queue::ask_on_return(&self.front, Some(true), &self.on_screen(), &self.reread)
    }

    fn input(&self) -> crate::file_queue::ListingInput {
        crate::file_queue::ListingInput {
            review_on_return: None, library: None,
            live: std::sync::Arc::new(self.slide.list.borrow().clone()),
            live_sort: self.sort.borrow().clone(),
            sort_lru: Vec::new(),
            sort_cap: 10, // sort memory on, the default, so the live sort counts
            inline_dates: false,
        }
    }

    /// One tick of the reread, in the tick's order, and what the acceptance did.
    fn tick(&self) -> &'static str {
        let on_screen = self.on_screen();
        if self.reread.borrow_mut().forget_unless(|d| d.display().to_string() == on_screen) {
            return "forgot";
        }
        let held = || crate::support::LandingHolds { applying_rotations: self.applying.get(), ..crate::support::LandingHolds::from_window(self.app()) }.any();
        let accepted = {
            let stamps = self.stamps.borrow();
            self.reread.borrow_mut().accept(self.slide.land.folder_gen.get(), self.queue.pushes(), stamps.as_ref(), false, held)
        };
        let said = match accepted {
            crate::file_queue::Acceptance::Nothing => "nothing",
            crate::file_queue::Acceptance::Discarded => "discarded",
            crate::file_queue::Acceptance::Failed => "failed",
            crate::file_queue::Acceptance::Review(change, _) => {
                if change.land(&self.row, &self.slide.list.borrow(), &self.store, &self.rot) {
                    *self.slide.ratings.borrow_mut() = self.store.ratings().to_vec();
                    *self.slide.marks.borrow_mut() = self.store.marks().to_vec();
                    self.slide.sel_gen.set(self.slide.sel_gen.get() + 1);
                    self.slide.frame(None);
                    "review"
                } else {
                    "confirmed review bytes"
                }
            }
            crate::file_queue::Acceptance::Unchanged(_) => "unchanged",
            crate::file_queue::Acceptance::Land(done, _) => {
                self.land(*done);
                "landed"
            }
        };
        let generation = self.slide.land.folder_gen.get();
        if self.reread.borrow().due(std::time::Instant::now(), self.queue.quiet(), false) {
            let ticket = self.reread.borrow_mut().start(generation, self.queue.pushes());
            if let Some(ticket) = ticket {
                self.gen.store(generation, std::sync::atomic::Ordering::Relaxed);
                let mut input = self.input();
                if ticket.returning { input.review_on_return = Some(crate::review_return::ReturnCheck::for_row(&self.row, &ticket.dir)); }
                crate::file_queue::spawn_listing(ticket, input, self.gen.clone(), self.queue.clone());
            }
        }
        said
    }

    /// Carry live marks by name and settle by the photo on screen, as `apply_scan` does.
    fn land(&self, mut done: crate::support::ScanDone) {
        let on_screen = self.slide.list.borrow().clone();
        crate::support::carry_live_review_on_rescan(&mut done, &on_screen, &self.store.ratings(),
            &self.store.marks(), &self.row.leftovers.borrow(), self.rot.rotations_snapshot());
        done.land_by_photo = Some(crate::support::Named::default());
        let compare = self.slide.land.pair(self.app());
        let landing = crate::photo_open::settle_by_photo(&mut done, &on_screen, *self.slide.land.current.borrow(), 0, compare);
        let listed_ids = self.row.land_list((&on_screen, &self.store.index()), &done.shots);
        self.row.had_file.set(done.had_file);
        self.row.review_load.set(done.review_load);
        self.store.install(listed_ids.index, done.ratings, done.marks);
        *self.slide.ratings.borrow_mut() = self.store.ratings().to_vec();
        *self.slide.marks.borrow_mut() = self.store.marks().to_vec();
        let listed = done.stamps.take().expect("a listing has stamps");
        let previous = self.stamps.replace(Some(listed.clone())).expect("the list on screen has stamps");
        self.slide.land_listing(done.shots, done.start, landing, (&previous, &listed));
    }

    /// Ticks until the reread has nothing left to do, and what each acceptance that did something did.
    fn settle(&self) -> Vec<&'static str> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let mut said = Vec::new();
        loop {
            let did = self.tick();
            if did != "nothing" {
                said.push(did);
            }
            if !self.reread.borrow().wanted_or_running() {
                self.slide.settle();
                return said;
            }
            assert!(std::time::Instant::now() < deadline, "the listing should arrive: {said:?}");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    /// Ticks until the listing has arrived and waits for a hold, landing nothing.
    fn until_held(&self) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            assert_eq!(self.tick(), "nothing", "it waits");
            if !self.reread.borrow().working() && self.reread.borrow().wanted_or_running() {
                return;
            }
            assert!(std::time::Instant::now() < deadline, "the listing should arrive");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    /// A sort pick of name order, `desc` or not, as the app makes it (`order_again`): the list on screen ordered
    /// from memory, with no listing, and landed by photo.
    fn sort_pick(&self, desc: bool) {
        let sort = (crate::support::SortMethod::Name, desc);
        *self.sort.borrow_mut() = Some(crate::support::encode_sort_spec(sort.0, sort.1));
        let stamps = self.stamps.borrow().clone().expect("the list on screen has stamps");
        let input = crate::resort::ResortInput {
            dir: self.dir.clone(), live: std::sync::Arc::new(self.slide.list.borrow().clone()), ratings: self.store.ratings().to_vec(),
            stamps: stamps.clone(), written: Default::default(), sort, gen: self.slide.land.folder_gen.get(), on_its_own: false,
        };
        let ordered = crate::resort::order(&input, std::time::Instant::now());
        let attrs = self.row.attrs.borrow().clone();
        self.land(crate::support::order_scan(self.dir.clone(), ordered, sort, Some(stamps), attrs, self.row.had_file.get(), None, self.row.review_load.get()));
    }

    fn names(&self) -> Vec<String> {
        self.slide.list.borrow().iter().map(|s| s.name.clone()).collect()
    }

    fn place(&self, photo: &str) -> usize {
        self.slide.list.borrow().iter().position(|s| s.name == photo).unwrap_or_else(|| panic!("{photo} is listed"))
    }

    /// The photo on screen.
    fn on(&self) -> String {
        self.slide.list.borrow()[*self.slide.land.current.borrow()].name.clone()
    }

    fn view(&self) -> (f32, f32, f32) {
        (self.app().get_zoom(), self.app().get_pan_x(), self.app().get_pan_y())
    }

    /// Nothing glows: no edge is lit, and nothing waits to be.
    fn no_edge(&self) -> bool {
        let app = self.app();
        self.slide.land.film.edge.borrow().photos().is_empty()
            && [app.get_blue_edge_left(), app.get_blue_edge_right(), app.get_blue_edge_top(), app.get_blue_edge_bottom()] == [-1; 4]
    }

    /// Photo `name`'s row on the strip.
    fn strip_row(&self, name: &str) -> ui::FilmItem {
        SlideRig::slot(&self.slide.strip, name).unwrap_or_else(|| panic!("{name} is on the strip")).1
    }
}

impl ReturnRig {
    fn return_after(&self, away: impl FnOnce()) -> Vec<&'static str> {
        self.away();
        away();
        assert!(self.back());
        self.settle()
    }

    fn outside_pick(&self) -> Vec<u8> {
        let bytes = br#"{"photos":{"HWU_0001":{"flag":true}}}"#.to_vec();
        std::fs::write(self.dir.join(crate::support::SELECTION_FILE), &bytes).unwrap();
        bytes
    }

    fn local_pick(&self) {
        self.store.edit(self.store.id_at(1).unwrap(), &|mut r| { r.mark = crate::MARK_FLAG; r }).unwrap();
    }

    fn save_marks(&self, enqueue: impl FnOnce(&std::path::Path, Vec<u8>) -> std::io::Result<()>) -> crate::support::RowSaved {
        let shots = self.slide.list.borrow();
        let index = self.store.index();
        let view = crate::support::RowView { row: &self.row, shots: &shots, folders: index.folders(),
            ratings: &self.store.ratings(), marks: &self.store.marks(), xmp_sync: false };
        crate::support::save_row(crate::support::SaveReason::Leaving, &view, enqueue)
    }
}

#[test]
fn reread_review_outside_pick_keeps_the_photo_zoom_and_compare() {
    let rig = ReturnRig::new("review-outside", &return_files(2), "HWU_0002");
    rig.app().set_zoom(3.0);
    rig.slide.land.view.compare.set(true);
    rig.slide.land.halves.1.set(1);
    let pair = rig.slide.land.pair(rig.app());
    let generation = rig.slide.land.folder_gen.get();
    assert_eq!(rig.return_after(|| { rig.outside_pick(); }), ["review"]);
    assert!(rig.strip_row("HWU_0001").flag);
    assert_eq!(rig.on(), "HWU_0002");
    assert_eq!(rig.app().get_zoom(), 3.0);
    assert_eq!(rig.slide.land.pair(rig.app()), pair);
    assert_eq!(rig.slide.land.folder_gen.get(), generation);
    assert_eq!(rig.save_marks(crate::support::enqueue_review_data), crate::support::RowSaved::Unchanged);
}

#[test]
fn reread_review_keeps_a_local_pick_and_leaves_the_outside_file_alone() {
    let rig = ReturnRig::new("review-local", &return_files(2), "HWU_0002");
    rig.local_pick();
    rig.store.edit(rig.store.id_at(0).unwrap(), &|mut r| { r.rating = 4; r }).unwrap();
    rig.row.rotations.set("HWU_0002", 1);
    rig.row.attrs.borrow_mut().sort = Some("name.desc".into());
    let outside = br#"{"photos":{"HWU_0001":{"flag":true},"HWU_0002":{"rating":3,"reject":true},"moved":{"rating":2}},
        "rotations":{"HWU_0001":2,"HWU_0002":3},"sort":"size.asc","resume_shot":"HWU_0001"}"#;
    let file = rig.dir.join(crate::support::SELECTION_FILE);
    assert_eq!(rig.return_after(|| std::fs::write(&file, outside).unwrap()), ["review"]);
    assert_eq!(&*rig.store.marks(), &[crate::MARK_FLAG; 2]);
    assert_eq!(&*rig.store.ratings(), &[4, 3]);
    assert_eq!(rig.row.leftovers.borrow()["moved"].rating, 2);
    assert_eq!((rig.rot.delta_of(0), rig.rot.delta_of(1)), (2, 1));
    assert_eq!(rig.row.attrs.borrow().sort.as_deref(), Some("name.desc"));
    assert_eq!(rig.row.attrs.borrow().resume_shot.as_deref(), Some("HWU_0001"));
    assert_eq!(std::fs::read(&file).unwrap(), outside);
}

#[test]
fn reread_review_next_ordinary_save_writes_both_picks() {
    let rig = ReturnRig::new("review-save", &return_files(2), "HWU_0002");
    rig.local_pick();
    rig.return_after(|| { rig.outside_pick(); });
    assert_eq!(rig.save_marks(crate::support::enqueue_review_data), crate::support::RowSaved::Written);
    let bytes = std::fs::read(rig.dir.join(crate::support::SELECTION_FILE)).unwrap();
    let saved = crate::support::parse_selection(&bytes).unwrap();
    assert!(saved.photos.get("HWU_0001").is_some_and(|s| s.flag));
    assert!(saved.photos.get("HWU_0002").is_some_and(|s| s.flag));
}

#[test]
fn reread_review_own_save_lands_nothing() {
    let rig = ReturnRig::new("review-own", &return_files(2), "HWU_0002");
    let writer = crate::support::TestWriter::new();
    rig.local_pick();
    assert_eq!(rig.save_marks(|dir, bytes| writer.enqueue(dir, bytes)), crate::support::RowSaved::Written);
    assert_eq!(rig.return_after(|| ()), ["unchanged"], "own write still queued");
    writer.run(0);
    assert_eq!(rig.return_after(|| ()), ["unchanged"], "own write reached disk");
    assert_eq!(&*rig.store.marks(), &[0, crate::MARK_FLAG]);
}

#[test]
fn reread_review_missing_file_keeps_marks_until_it_returns() {
    let rig = ReturnRig::new("review-missing", &return_files(2), "HWU_0002");
    assert_eq!(rig.return_after(|| { rig.outside_pick(); }), ["review"]);
    let file = rig.dir.join(crate::support::SELECTION_FILE);
    let held = rig.dir.join("replacement-in-progress");
    let baseline = rig.row.baseline.borrow().clone();

    assert_eq!(rig.return_after(|| std::fs::rename(&file, &held).unwrap()), ["unchanged"]);
    assert!(rig.strip_row("HWU_0001").flag);
    assert_eq!(*rig.row.baseline.borrow(), baseline);
    // The very same file returns, with its original stamp. It needs no new review landing.
    assert_eq!(rig.return_after(|| std::fs::rename(&held, &file).unwrap()), ["unchanged"]);

    assert_eq!(rig.return_after(|| std::fs::remove_file(&file).unwrap()), ["unchanged"]);
    rig.local_pick();
    assert_eq!(rig.save_marks(crate::support::enqueue_review_data), crate::support::RowSaved::Written);
    let saved = crate::support::parse_selection(&std::fs::read(&file).unwrap()).unwrap();
    assert!(saved.photos["HWU_0001"].flag && saved.photos["HWU_0002"].flag);

    let restored = br#"{"photos":{"HWU_0001":{"rating":4},"HWU_0002":{"flag":true}}}"#;
    assert_eq!(rig.return_after(|| std::fs::write(&file, restored).unwrap()), ["review"]);
    assert_eq!(&*rig.store.ratings(), &[4, 0]);
    assert_eq!(&*rig.store.marks(), &[0, crate::MARK_FLAG]);
}

#[test]
fn reread_review_damaged_file_still_lands_an_added_photo() {
    let rig = ReturnRig::new("review-damaged-list", &return_files(2), "HWU_0002");
    assert_eq!(rig.return_after(|| { rig.outside_pick(); }), ["review"]);
    let file = rig.dir.join(crate::support::SELECTION_FILE);
    assert_eq!(rig.return_after(|| {
        rig.reread.borrow_mut().want(rig.dir.clone(), true);
        std::fs::write(&file, b"{").unwrap();
        rig.write("HWU_0000.jpg", 16);
    }), ["landed"]);
    assert!(!rig.strip_row("HWU_0000").flag);
    assert!(rig.strip_row("HWU_0001").flag);
    assert!(rig.row.had_file.get());
    assert_eq!(rig.row.review_load.get(), crate::support::ReviewLoad::Loaded);
    assert_eq!(std::fs::read(file).unwrap(), b"{");
}

#[test]
fn reread_review_half_written_file_waits_for_the_next_return() {
    let rig = ReturnRig::new("review-retry", &return_files(2), "HWU_0002");
    rig.local_pick();
    let file = rig.dir.join(crate::support::SELECTION_FILE);
    for incomplete in [b"{".as_slice(), b""] {
        assert_eq!(rig.return_after(|| std::fs::write(&file, incomplete).unwrap()), ["unchanged"]);
        assert_eq!(std::fs::read(&file).unwrap(), incomplete);
        assert_eq!(&*rig.store.marks(), &[0, crate::MARK_FLAG]);
    }
    assert_eq!(rig.return_after(|| { rig.outside_pick(); }), ["review"]);
    assert_eq!(&*rig.store.marks(), &[crate::MARK_FLAG; 2]);
}

/// The owner, 2 November 2026: "it should try to diff the folder and refresh if changes happen as usually I would
/// save a photo next to the original", and of zoom and Compare: "Yes keep don't reset". What a person expects
/// ("My files"): "My new photo is there beside the original ... I'm still on the photo I was on, still zoomed or
/// in Compare". On HWU_0005, zoomed, another program saves HWU_0005-Edit while the person is away; at the return
/// it is listed beside the original, the person is still on HWU_0005 at the same zoom and spot, the new photo
/// fades in where it lands and HWU_0006 slides a cell over (commit 11), and nothing glows (R46). Again with a
/// second edit. Then in Compare on HWU_0005 and HWU_0006: Compare stays on the same two photos, zoomed.
///
/// FALSIFIER (L28): the ask asks nothing (REFRESH-6): no listing. `RescanCarry::keep_view` has no first form
/// (REFRESH-21): the zoom. Every arrival lights the edge (REFRESH-18) passes this row on purpose: the new photos
/// land in view and are seen at once; `coming_back_points_no_blue_edge_at_what_another_program_saved` catches it.
#[test]
fn coming_back_shows_a_photo_saved_beside_yours_and_keeps_your_view() {
    let rig = ReturnRig::new("beside", &return_files(9), "HWU_0005");
    let app = rig.app();
    app.set_img_aspect(1.5);
    app.set_zoom(3.0);
    app.set_pan_x(40.0);
    app.set_pan_y(-20.0);
    for edit in ["HWU_0005-Edit", "HWU_0005-Edit-2"] {
        rig.away();
        rig.write(&format!("{edit}.jpg"), 16);
        assert!(rig.back(), "{edit}: coming back asks");
        // One frame of the landing: what the strip shows as it lands.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let mut said = Vec::new();
        while said.is_empty() {
            let did = rig.tick();
            if did != "nothing" {
                said.push(did);
            }
            assert!(std::time::Instant::now() < deadline, "{edit}: the listing should arrive");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert_eq!(said, ["landed"], "{edit}: one listing, one landing");
        assert_eq!(rig.on(), "HWU_0005", "{edit}: still on your photo");
        let (at, new) = (rig.place("HWU_0005"), rig.place(edit));
        assert!(at < new && new < rig.place("HWU_0006"), "{edit}: beside the original: {:?}", rig.names());
        assert_eq!(rig.view(), (3.0, 40.0, -20.0), "{edit}: at the same zoom and spot");
        assert!(rig.strip_row(edit).arriving && app.get_tile_slide_k() > 0.0, "{edit}: it fades in where it lands");
        assert_eq!(rig.strip_row("HWU_0006").slide_x, -128.0, "{edit}: the photo after it slides a cell over");
        assert_eq!(rig.strip_row("HWU_0005").slide_x, 0.0, "{edit}: yours holds");
        rig.slide.settle();
        assert!(rig.no_edge(), "{edit}: nothing glows");
        assert!(!rig.reread.borrow().wanted_or_running(), "{edit}: nothing more to list");
    }

    // Compare on HWU_0005 and HWU_0006, zoomed.
    let (a, b) = (rig.place("HWU_0005"), rig.place("HWU_0006"));
    rig.slide.land.view.compare.set(true);
    app.set_compare(true);
    rig.slide.land.halves.0.set(a);
    rig.slide.land.halves.1.set(b);
    app.set_cmp_focus(0);
    app.set_zoom(2.0);
    for edit in ["HWU_0006-Edit", "HWU_0004-Edit"] {
        rig.away();
        rig.write(&format!("{edit}.jpg"), 16);
        assert!(rig.back());
        assert_eq!(rig.settle(), ["landed"], "{edit}");
        let names = rig.names();
        let halves = (names[rig.slide.land.halves.0.get()].as_str(), names[rig.slide.land.halves.1.get()].as_str());
        assert!(app.get_compare() && rig.slide.land.view.compare.get(), "{edit}: Compare stays");
        assert_eq!(halves, ("HWU_0005", "HWU_0006"), "{edit}: on the same two photos");
        assert_eq!((rig.on(), app.get_zoom()), ("HWU_0005".to_string(), 2.0), "{edit}: and zoomed");
        assert!(names.iter().any(|n| n == edit), "{edit}: listed");
        assert!(rig.no_edge());
    }
}

/// What a person expects ("My files"): "an overwritten one shows its new picture". Another program saves over
/// HWU_0005, the photo on screen, while the person is away. At the return it is still HWU_0005, at the same
/// zoom and spot, its own prepared work and zoom tiles go so it reloads alone, and every other photo keeps
/// what was prepared, by photo. No tile moves and nothing fades: the photo kept its place and its identity.
/// Then a neighbour, HWU_0006, saved over: HWU_0005 keeps its new work and its tile, and only HWU_0006 reloads.
///
/// FALSIFIER (L28): `unchanged_map` ignores the stamps: the saved-over photo keeps its old pixels. `keep_view`
/// keeps tiles by `identity`, not `unchanged`: the saved-over photo's old tile rides along. `keep_view` has no
/// first form: the zoom.
#[test]
fn coming_back_after_a_save_over_reloads_that_photo_alone_and_keeps_the_zoom() {
    use slint::Model;
    let rig = ReturnRig::new("over", &return_files(9), "HWU_0005");
    let app = rig.app();
    app.set_img_aspect(1.5);
    app.set_zoom(2.5);
    app.set_pan_x(-30.0);
    app.set_pan_y(10.0);
    let land = &rig.slide.land;
    // Each photo's prepared work, marked by its number, by place in the list on screen.
    let prepare = |rig: &ReturnRig| {
        let names = rig.names();
        let mut src = land.roi.src.borrow_mut();
        for (i, name) in names.iter().enumerate() {
            if !src.contains_key(&i) {
                src.insert(i, (name[4..].parse::<u32>().unwrap(), 1));
            }
        }
    };
    let prepared = |rig: &ReturnRig| -> Vec<String> {
        let names = rig.names();
        let src = land.roi.src.borrow();
        let mut kept: Vec<String> = src.iter().map(|(i, &(n, _))| {
            assert_eq!(names[i][4..].parse::<u32>().unwrap(), n, "{}: its own work, by photo", names[i]);
            names[i].clone()
        }).collect();
        kept.sort();
        kept
    };
    prepare(&rig);
    for (saved, keeps_tile) in [("HWU_0005", "HWU_0006"), ("HWU_0006", "HWU_0005")] {
        let c = rig.place("HWU_0005");
        land.roi.kept_tiles.borrow_mut().clear();
        *land.roi.tiles.borrow_mut() = vec![landing_tile(c), landing_tile(c + 1)];
        rig.away();
        rig.write(&format!("{saved}.jpg"), 32);
        assert!(rig.back());
        assert_eq!(rig.settle(), ["landed"], "{saved}");
        assert_eq!(rig.on(), "HWU_0005", "{saved}: still on it");
        assert_eq!(rig.view(), (2.5, -30.0, 10.0), "{saved}: at the same zoom and spot");
        let others: Vec<String> = rig.names().into_iter().filter(|n| n != saved).collect();
        assert_eq!(prepared(&rig), others, "{saved}: reloads alone, and the rest keep what was prepared");
        let tiles: Vec<usize> = land.roi.kept_tiles.borrow().iter().filter_map(|t| crate::identity::live_position(t.id)).collect();
        assert_eq!(tiles, [rig.place(keeps_tile)], "{saved}: its zoom tile goes, the other stays");
        assert!(rig.slide.strip.iter().all(|t| !t.arriving), "{saved}: nothing fades in");
        assert_eq!(app.get_tile_slide_k(), 0.0, "{saved}: and nothing slides");
        assert!(rig.no_edge());
        prepare(&rig); // its new picture is prepared again
    }
}

/// Another program removes HWU_0005, the photo on screen, while the person is away: at the return they are on
/// the next photo that stayed, HWU_0006, at the same zoom and spot, as a Delete lands. Again from HWU_0006.
///
/// FALSIFIER (L28): `keep_view`'s second form resets: the zoom.
#[test]
fn coming_back_to_a_photo_another_program_removed_lands_on_the_next() {
    let rig = ReturnRig::new("removed", &return_files(9), "HWU_0005");
    let app = rig.app();
    app.set_img_aspect(1.5);
    app.set_zoom(2.0);
    app.set_pan_x(25.0);
    app.set_pan_y(-15.0);
    for (removed, next) in [("HWU_0005", "HWU_0006"), ("HWU_0006", "HWU_0007")] {
        assert_eq!(rig.on(), removed, "premise");
        rig.away();
        rig.remove(&format!("{removed}.jpg"));
        assert!(rig.back());
        assert_eq!(rig.settle(), ["landed"], "{removed}");
        assert!(!rig.names().iter().any(|n| n == removed), "{removed}: it has gone");
        assert_eq!(rig.on(), next, "{removed}: on the next photo that stayed");
        assert_eq!(rig.view(), (2.0, 25.0, -15.0), "{removed}: at the same zoom and spot");
        assert!(rig.no_edge());
    }
}

/// What a person expects: "If nothing changed, nothing moves." Away and back with nothing saved: the listing
/// finds the folder as it is, nothing lands (no new generation, no rebuilt strip, no slide), and a menu and the
/// bell's panel left open stay open. Twice. Then something saved while a menu is open: it waits for the menu,
/// closing nothing, and lands when the menu closes, with the bell's panel still open.
///
/// FALSIFIER (L28): `accept` lands an unchanged listing: the generation moves and the menu closes. It ignores
/// the holds: it lands with the menu open.
#[test]
fn coming_back_with_nothing_changed_moves_nothing() {
    use slint::Model;
    let rig = ReturnRig::new("same", &return_files(7), "HWU_0004");
    let app = rig.app();
    app.set_img_aspect(1.5);
    app.set_zoom(2.0);
    app.set_notif_open(true);
    crate::photo_menu::show(app, false);
    let strip = |rig: &ReturnRig| rig.slide.strip.iter().map(|t| (t.name.to_string(), t.slide_x, t.arriving)).collect::<Vec<_>>();
    for _ in 0..2 {
        let (gen, rows) = (rig.slide.land.folder_gen.get(), strip(&rig));
        rig.away();
        assert!(rig.back());
        assert_eq!(rig.settle(), ["unchanged"]);
        assert_eq!(rig.slide.land.folder_gen.get(), gen, "no landing");
        assert_eq!(strip(&rig), rows, "the strip as it was");
        assert!(app.get_ctx_open() && app.get_notif_open(), "the menu and the bell's panel stay open");
        assert_eq!((app.get_zoom(), app.get_tile_slide_k()), (2.0, 0.0));
        assert!(rig.no_edge());
    }
    let gen = rig.slide.land.folder_gen.get();
    rig.away();
    rig.write("HWU_0004-Edit.jpg", 16);
    assert!(rig.back());
    rig.until_held();
    for _ in 0..3 {
        assert_eq!(rig.tick(), "nothing", "the menu is open");
    }
    assert!(app.get_ctx_open() && rig.slide.land.folder_gen.get() == gen, "and stays open, with nothing landed");
    app.set_ctx_open(false);
    assert_eq!(rig.settle(), ["landed"]);
    assert!(rig.names().iter().any(|n| n == "HWU_0004-Edit") && rig.on() == "HWU_0004");
    assert!(app.get_notif_open(), "a landing leaves the bell's panel open");
}

/// A RAW that gains a JPEG of the same name while the person is away (a photo developed in another program and
/// exported beside it) becomes one photo, a pair, and stays the photo on screen, at the same zoom. Twice.
///
/// FALSIFIER (L28): `land_by_photo` follows exact identity only (no file in common): the person lands on the next
/// photo.
#[test]
fn a_raw_that_gains_a_jpeg_while_away_becomes_a_pair_and_stays_on_screen() {
    let files: Vec<String> = ["HWU_0004.jpg", "HWU_0005.CR3", "HWU_0006.jpg", "HWU_0007.CR3", "HWU_0008.jpg"].map(String::from).to_vec();
    let rig = ReturnRig::new("pair", &files, "HWU_0005");
    let app = rig.app();
    app.set_img_aspect(1.5);
    app.set_zoom(2.0);
    for raw in ["HWU_0005", "HWU_0007"] {
        if rig.on() != raw {
            // An arrow to the next RAW, and the strip's glide to it.
            let to = rig.place(raw);
            *rig.slide.land.current.borrow_mut() = to;
            rig.slide.land.view.film_target.set(to as f32);
            rig.slide.frame(None);
            rig.slide.settle();
        }
        let before = rig.names();
        {
            let list = rig.slide.list.borrow();
            let shot = &list[rig.place(raw)];
            assert!(shot.raw.is_some() && shot.jpg.is_none(), "premise: {raw} is a RAW alone");
        }
        rig.away();
        rig.write(&format!("{raw}.jpg"), 16);
        assert!(rig.back());
        assert_eq!(rig.settle(), ["landed"], "{raw}");
        assert_eq!(rig.names(), before, "{raw}: still one photo");
        assert_eq!(rig.on(), raw, "{raw}: and on screen");
        let list = rig.slide.list.borrow();
        let shot = &list[rig.place(raw)];
        assert!(shot.raw.is_some() && shot.jpg.is_some(), "{raw}: a pair now");
        assert_eq!(app.get_zoom(), 2.0, "{raw}: at the same zoom");
    }
}

/// A sort pick and the return together. In the same tick: the return asks, the pick lands first (ordered from
/// the list on screen, which doesn't have the file another program saved), and the return's listing starts after
/// it, in the new order, and lands that file. The other way round: the return's listing has arrived and waits for
/// the sort menu, another file is saved meanwhile, the pick lands, and the waiting listing, read in the old order
/// before that file, is out of date: it lists again and lands both files. Either way one order, the one picked,
/// with every photo, and the person on their photo.
///
/// FALSIFIER (L28): `accept` ignores the generation: the old order lands back, without the last file. The tick
/// starts the listing before the pick in the same tick: its order is the old one (not built: the listing's start
/// is after the pick, `the_reread_runs_off_the_interface_thread`).
#[test]
fn coming_back_and_a_sort_pick_land_once_in_the_order_picked() {
    let rig = ReturnRig::new("sort", &return_files(6), "HWU_0003");
    let app = rig.app();
    let descending = |names: Vec<String>| {
        let mut sorted = names.clone();
        sorted.sort();
        sorted.reverse();
        names == sorted
    };
    rig.away();
    rig.write("HWU_0003-Edit.jpg", 16);
    assert!(rig.back());
    rig.sort_pick(true);
    assert_eq!(rig.settle(), ["landed"], "the pick read no folder: the return's listing finds the file");
    assert!(descending(rig.names()) && rig.names().iter().any(|n| n == "HWU_0003-Edit"), "{:?}", rig.names());
    assert_eq!(rig.on(), "HWU_0003");

    rig.away();
    rig.write("HWU_0004-Edit.jpg", 16);
    assert!(rig.back());
    app.set_sort_open(true);
    rig.until_held();
    rig.write("HWU_0005-Edit.jpg", 16);
    app.set_sort_open(false);
    rig.sort_pick(false);
    assert_eq!(rig.settle(), ["discarded", "landed"], "older than the pick, then listed again with both files");
    let names = rig.names();
    let mut ascending = names.clone();
    ascending.sort();
    assert_eq!(names, ascending, "the order picked");
    assert!(["HWU_0003-Edit", "HWU_0004-Edit", "HWU_0005-Edit"].iter().all(|n| names.iter().any(|m| m == n)), "{names:?}");
    assert_eq!(rig.on(), "HWU_0003");
}
