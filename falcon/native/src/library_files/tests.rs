use super::*;
#[cfg(windows)]
#[path = "rating_action_tests.rs"]
mod rating_action_tests;
#[path = "move_panic_tests.rs"]
mod move_panic_tests;
#[path = "delete_tests.rs"]
mod delete_tests;
use crate::{
    library_record::{FileFacts, FolderRecord},
    roll_model::Node,
};
use falcon_decode::{dir_class::Tags, Shot, SrcKind};
use std::{fs, sync::atomic::AtomicU64, time::Instant};

struct Tree {
    dir: PathBuf,
    snapshot: Arc<RollSnapshot>,
    publications: crate::roll_model::FixturePublications,
    keys: Vec<PhotoKey>,
}
fn generated_bmp(id: u8, large: bool) -> Vec<u8> {
    let side = if large { 256u32 } else { 4 };
    let size = 54 + 3 * side * side;
    let mut bytes = vec![id; size as usize];
    bytes[..54].fill(0);
    bytes[..2].copy_from_slice(b"BM");
    for (offset, value) in [
        (2, size),
        (10, 54),
        (14, 40),
        (18, side),
        (22, side),
        (34, size - 54),
    ] {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    bytes[26] = 1;
    bytes[28] = 24;
    bytes
}
impl Tree {
    fn new(parent: &Path, counts: &[usize], pair: bool, large: bool) -> Self {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = parent.join(format!(
            "falcon-files-{}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        let mut snapshot = crate::library_open::tests::snapshot(vec![1]);
        let snap = Arc::make_mut(&mut snapshot);
        snap.folders.clear();
        snap.included_folders.clear();
        let mut keys = Vec::new();
        for (ix, &count) in counts.iter().enumerate() {
            let folder = ix as u32;
            let path = if ix == 0 {
                dir.clone()
            } else {
                dir.join(format!("{ix:03}"))
            };
            if ix != 0 {
                fs::create_dir(&path).unwrap();
            }
            let mut shots = Vec::new();
            for row in 0..count {
                let name = format!("{row:05}");
                let jpg = path.join(&name).with_extension("bmp");
                fs::write(&jpg, generated_bmp(ix as u8, large)).unwrap();
                let raw = pair.then(|| path.join(&name).with_extension("dng"));
                if let Some(raw) = &raw {
                    fs::write(raw, [ix as u8, 17]).unwrap();
                    fs::write(falcon_decode::sidecar_path_for(raw, true), [ix as u8, 18]).unwrap();
                    fs::write(falcon_decode::sidecar_path_for(&jpg, false), [ix as u8, 19])
                        .unwrap();
                }
                shots.push(Shot {
                    id: row,
                    name,
                    raw,
                    jpg: Some(jpg),
                    has_raw: pair,
                    has_jpg: true,
                    kind: SrcKind::Bmp,
                    cloud_placeholder: false,
                    sniffed: None,
                });
                keys.push(PhotoKey {
                    folder,
                    row: row as u32,
                });
            }
            let mut node = Node::saving_fixture(folder, path, &shots);
            node.parent = (ix != 0).then_some(0);
            node.record = Arc::new(FolderRecord::from_shots(
                node.record.folder,
                Tags::NONE,
                &shots,
                |p| fs::metadata(p).ok().map(|m| FileFacts::of(&m)),
            ));
            snap.included_folders.insert(folder);
            snap.folders.insert(folder, node);
        }
        snap.order.ranks = Arc::new(keys.iter().enumerate().map(|(i, &key)| (key, i)).collect());
        snap.order.photos = Arc::new(keys.clone());
        Self {
            dir,
            snapshot,
            publications: Default::default(),
            keys,
        }
    }
    fn small(counts: &[usize], pair: bool) -> Self {
        Self::new(&std::env::temp_dir(), counts, pair, false)
    }
    fn folder(&self, ix: u32) -> &Path {
        &self.snapshot.folders[&ix].path
    }
    fn selection(&self, keys: &[PhotoKey]) -> FileSelection {
        let photos = keys.iter().map(|key| {
            self.snapshot.file_photos().nth(self.snapshot.order.ranks[key]).unwrap()
        });
        self.publications.select(&self.snapshot, photos)
    }
    fn copy(
        &self,
        a: &FileActions,
        keys: Vec<PhotoKey>,
        d: PicksDestination,
        c: CopyContent,
    ) -> FileResult {
        a.copy_picks(self.selection(&keys), d, c).unwrap();
        wait(a)
    }
    fn moved(&self, a: &FileActions) -> FileResult {
        a.move_rejected(self.selection(&self.keys))
            .unwrap();
        wait(a)
    }
}
impl Drop for Tree {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.dir).unwrap();
    }
}
pub(super) fn fresh() -> FileActions {
    FileActions {
        empty_probes: Default::default(),
        retire_photo_moves: Rc::new(|_, _| {}),
        queue: FileQueue::new(),
        delete_io: Arc::new(delete::Disk),
        writer_ready: Arc::new(|dirs| support::writer_confirmed_for(dirs, Duration::from_secs(10))),
        busy: Default::default(),
        cancel: Default::default(),
        clock: Default::default(),
        export_progress: Default::default(),
        finished: Default::default(),
        after_group: Arc::new(|_| {}),
        after_moved_file: Arc::new(|| {}),
    }
}
fn wait(a: &FileActions) -> FileResult {
    let deadline = Instant::now() + Duration::from_secs(90);
    while a.busy.load(Ordering::SeqCst) || !a.queue.quiet() {
        assert!(Instant::now() < deadline, "worker timed out");
        std::thread::sleep(Duration::from_millis(1));
    }
    a.take_result().expect("one completion")
}
fn sum(r: &FileResult, field: impl Fn(&FolderResult) -> usize) -> usize {
    r.folders.values().map(field).sum()
}

/// COPY PICKS' PROGRESS CARD, THE LIBRARY'S RUN (the owner, 6 December 2026: "when doing copy picks there's no progress
/// bar like export, add it"): at the press the card's progress runs, as Copy picks, at 0 of the 3 photos; the worker
/// counts each photo (seen after each folder: 1, 2, 3); the run's end ends the card as Export's ends (`running` false
/// before the busy flag falls), every photo counted. Into each folder's own Picks the same. A Move shows no card.
///
/// FALSIFIER (run red): `library_files.rs`, `start`: the `begin_copy` and its `RunGuard` dropped ("the card at the
/// press").
#[test]
fn copy_picks_counts_its_photos_on_the_progress_card_and_ends_it() {
    let t = Tree::small(&[0, 1, 1, 1], false);
    let mut a = fresh();
    let progress = a.export_progress.clone();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (p, s) = (progress.clone(), seen.clone());
    a.after_group = Arc::new(move |_| s.lock().unwrap().push(p.done.load(Ordering::SeqCst)));
    a.copy_picks(t.selection(&t.keys), PicksDestination::Root, CopyContent::Both).unwrap();
    assert!(progress.running.load(Ordering::SeqCst) && progress.copying.load(Ordering::SeqCst), "the card at the press, as Copy picks");
    assert_eq!(progress.total.load(Ordering::SeqCst), 3, "of the 3 photos");
    let r = wait(&a);
    assert_eq!(sum(&r, |r| r.completed), 3);
    assert_eq!(*seen.lock().unwrap(), [1, 2, 3], "the count moves photo by photo");
    assert!(!progress.running.load(Ordering::SeqCst), "the run's end ends the card");
    assert_eq!(progress.done.load(Ordering::SeqCst), 3, "every photo counted");
    let each = Tree::small(&[0, 2, 1], false);
    a.copy_picks(each.selection(&each.keys), PicksDestination::EachFolder, CopyContent::Both).unwrap();
    assert_eq!(progress.total.load(Ordering::SeqCst), 3);
    wait(&a);
    assert!(!progress.running.load(Ordering::SeqCst) && progress.done.load(Ordering::SeqCst) == 3, "each folder's own: counted and ended");
    let moving = Tree::small(&[0, 1], false);
    a.move_rejected(moving.selection(&moving.keys)).unwrap();
    assert!(!progress.running.load(Ordering::SeqCst), "a Move shows no card");
    wait(&a);
}

/// COPY PICKS' CARD NAMES THE FILE IN HAND, THE LIBRARY'S RUN (the owner, 6 December 2026: "when doing copy picks there's
/// no progress bar like export, add it"): as Export's card names the file it works on, the copy names each file as it
/// copies it, both files of a RAW and JPG pair in turn (the names as the card was given them,
/// `ExportProgress::names_given`); after each folder, mid-run, the card holds the name of the file just in hand; once
/// the copy has ended it holds no name.
///
/// FALSIFIER (run red at d9efb7ca): `worker.rs`, `group_files` gives the card no name.
#[test]
fn copy_picks_names_each_file_on_the_card_as_it_copies_it() {
    let t = Tree::small(&[0, 1, 1], true);
    let mut a = fresh();
    let progress = a.export_progress.clone();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (p, s) = (progress.clone(), seen.clone());
    a.after_group = Arc::new(move |_| s.lock().unwrap().push(p.status().filename));
    let r = t.copy(&a, t.keys.clone(), PicksDestination::Root, CopyContent::Both);
    assert_eq!(sum(&r, |r| r.completed), 4, "two pairs, four files");
    assert_eq!(
        *progress.names_given.lock().unwrap(),
        ["00000.bmp", "00000.dng", "00000.bmp", "00000.dng"],
        "each file named as it is copied, each pair's two in turn"
    );
    assert_eq!(*seen.lock().unwrap(), ["00000.dng", "00000.dng"], "mid-run, the card holds the file in hand");
    assert_eq!(progress.status().filename, "", "no name once the copy has ended");
}

/// COPY PICKS' CARD NEVER NAMES A FINISHED FILE WHILE ANOTHER IS BEING COPIED (main session, 6 December 2026, from the
/// owner's "when doing copy picks there's no progress bar like export, add it"): into each folder's own Picks, folders
/// copy at the same time. Held in a fixed order by `ExportProgress::file_in_hand`, which runs before a file's copy is
/// done: folder 1's `00002.bmp` is held there, its copy not yet done; folder 2's `00000.bmp` goes on only then, and
/// folder 2's `00001.bmp` starts and ends after it; with folder 2 done and `00002.bmp` still held, the line names
/// `00002.bmp`.
///
/// FALSIFIERS (run red): at 69140858, the line keeps naming `00001.bmp`, a finished file; with `begin_file` below
/// `transfer_one` in `group_files` (no file named while its bytes are copied), the same.
#[test]
fn copy_picks_card_names_a_file_still_being_copied_when_another_folder_s_file_ends() {
    use std::sync::mpsc;
    let t = Tree::small(&[0, 3, 2], false);
    let mut a = fresh();
    let progress = a.export_progress.clone();
    let (in_hand_tx, in_hand_rx) = mpsc::channel::<()>();
    let (done_tx, done_rx) = mpsc::channel::<()>();
    let (in_hand_tx, in_hand_rx, done_rx) = (Mutex::new(in_hand_tx), Mutex::new(in_hand_rx), Mutex::new(done_rx));
    let seen = Arc::new(Mutex::new(None::<String>));
    let (p, s) = (progress.clone(), seen.clone());
    let held = Duration::from_secs(30);
    assert!(progress
        .file_in_hand
        .set(Box::new(move |name| match name {
            "00002.bmp" => {
                in_hand_tx.lock().unwrap().send(()).unwrap();
                done_rx.lock().unwrap().recv_timeout(held).expect("folder 2 ends");
                *s.lock().unwrap() = Some(p.status().filename);
            }
            "00000.bmp" => in_hand_rx.lock().unwrap().recv_timeout(held).expect("00002.bmp in hand"),
            _ => {}
        }))
        .is_ok());
    let done_tx = Mutex::new(done_tx);
    a.after_group = Arc::new(move |i| {
        if i == 1 {
            done_tx.lock().unwrap().send(()).unwrap();
        }
    });
    let r = t.copy(&a, vec![t.keys[2], t.keys[3], t.keys[4]], PicksDestination::EachFolder, CopyContent::Both);
    assert_eq!(sum(&r, |r| r.completed), 3);
    assert_eq!(
        seen.lock().unwrap().as_deref(),
        Some("00002.bmp"),
        "with 00001.bmp finished and 00002.bmp still in hand, the line names 00002.bmp"
    );
}

#[test]
fn one_selected_owner_is_copied_and_empty_groups_create_nothing() {
    let t = Tree::small(&[0, 1, 1], false);
    let r = t.copy(
        &fresh(),
        vec![t.keys[1], t.keys[1]],
        PicksDestination::EachFolder,
        CopyContent::Both,
    );
    assert_eq!(sum(&r, |r| r.completed), 1);
    assert!(!t.folder(1).join("Picks").exists());
    assert_eq!(
        fs::read(t.folder(2).join("Picks/00000.bmp")).unwrap(),
        generated_bmp(2, false)
    );
}

#[test]
fn common_root_keeps_both_pairs_and_sidecars_and_knows_its_repeat() {
    let t = Tree::small(&[1, 1, 1], true);
    let a = fresh();
    let dest = t.dir.join("Picks");
    fs::create_dir(&dest).unwrap();
    fs::write(dest.join("00000 (002).dng"), [99, 1]).unwrap();
    let run = t.copy(
        &a,
        t.keys.clone(),
        PicksDestination::Root,
        CopyContent::Both,
    );
    assert_eq!(
        (sum(&run, |r| r.completed), sum(&run, |r| r.side_completed)),
        (6, 6)
    );
    for (ix, suffix) in ["", " (001)", " (002) 2"].into_iter().enumerate() {
        let stem = format!("00000{suffix}");
        assert_eq!(
            fs::read(dest.join(format!("{stem}.bmp"))).unwrap(),
            generated_bmp(ix as u8, false)
        );
        for (extension, tag) in [("dng", 17), ("xmp", 18), ("bmp.xmp", 19)] {
            assert_eq!(
                fs::read(dest.join(format!("{stem}.{extension}"))).unwrap(),
                [ix as u8, tag]
            );
        }
    }
    assert_eq!(fs::read(dest.join("00000 (002).dng")).unwrap(), [99, 1]);
    let m = support::read_export_manifest(&dest).unwrap();
    assert_eq!((m.sources.len(), m.files.len()), (6, 6));
    let again = t.copy(
        &a,
        t.keys.iter().rev().copied().collect(),
        PicksDestination::Root,
        CopyContent::Both,
    );
    assert_eq!(
        (
            sum(&again, |r| r.completed),
            sum(&again, |r| r.already_there)
        ),
        (0, 6)
    );
    assert!(support::write_export_manifest(&dest, &[]));
    assert_eq!(
        support::read_export_manifest(&dest).unwrap().sources,
        m.sources
    );
    // The roll can include its own output folder. Its existing photo is already in place.
    let mut listing = (*t.snapshot).clone();
    let mut node = listing.folders[&1].clone();
    let shots = falcon_decode::scan_folder(&dest).unwrap();
    node.path = Arc::new(dest.clone());
    node.record = Arc::new(FolderRecord::from_shots(
        crate::identity::FolderIx::of(dest.to_str().unwrap()),
        Tags::NONE,
        &shots,
        |p| fs::metadata(p).ok().map(|m| FileFacts::of(&m)),
    ));
    listing.folders.insert(1, node);
    let listing = Arc::new(listing);
    let chosen = listing.file_photos().filter(|p| p.key() == (PhotoKey { folder: 1, row: 0 }));
    let before = fs::read_dir(&dest).unwrap().count();
    a.copy_picks(
        t.publications.select(&listing, chosen),
        PicksDestination::Root,
        CopyContent::JpgOnly,
    )
    .unwrap();
    let receipt = wait(&a);
    assert_eq!(
        (
            sum(&receipt, |r| r.completed),
            sum(&receipt, |r| r.already_there)
        ),
        (0, 1)
    );
    assert_eq!(fs::read_dir(&dest).unwrap().count(), before);
}

#[test]
fn a_shared_pair_keeps_its_suffix_across_separate_content_choices() {
    let t = Tree::small(&[0, 1, 1], true);
    let a = fresh();
    t.copy(
        &a,
        vec![t.keys[0]],
        PicksDestination::Root,
        CopyContent::RawOnly,
    );
    let r = t.copy(
        &a,
        vec![t.keys[1]],
        PicksDestination::Root,
        CopyContent::JpgOnly,
    );
    assert_eq!(sum(&r, |r| r.completed), 1);
    let dest = t.dir.join("Picks");
    assert!(dest.join("00000 (002).bmp").exists());
    fs::write(dest.join("00000 (002).dng"), [99, 1]).unwrap();
    let r = t.copy(
        &a,
        vec![t.keys[1]],
        PicksDestination::Root,
        CopyContent::Both,
    );
    assert_eq!(
        (
            sum(&r, |r| r.completed),
            sum(&r, |r| r.already_there),
            sum(&r, |r| r.refused)
        ),
        (0, 1, 1)
    );
    assert_eq!(fs::read(dest.join("00000 (002).dng")).unwrap(), [99, 1]);
}

#[test]
fn a_refused_middle_group_leaves_both_neighbours_complete() {
    let t = Tree::small(&[0, 1, 1, 1], false);
    fs::write(t.folder(2).join("Picks"), b"occupied").unwrap();
    let r = t.copy(
        &fresh(),
        t.keys.clone(),
        PicksDestination::EachFolder,
        CopyContent::Both,
    );
    assert_eq!(
        (
            r.folders[t.folder(1)].completed,
            r.folders[t.folder(2)].refused,
            r.folders[t.folder(3)].completed
        ),
        (1, 1, 1)
    );
    assert_eq!(fs::read(t.folder(2).join("Picks")).unwrap(), b"occupied");
}

#[test]
fn move_and_one_undo_restores_every_owner_and_its_review_marks() {
    let t = Tree::small(&[0, 1, 1, 1], true);
    for ix in 1..=3 {
        fs::write(
            t.folder(ix).join(support::SELECTION_FILE),
            format!(r#"{{"photos":{{"00000":{{"rating":{ix},"reject":true}}}}}}"#),
        )
        .unwrap();
    }
    use crate::{
        folder_table::FolderTable, identity::ShotIndex, review_session::FolderSession,
        review_store::ReviewStore,
    };
    let table = Rc::new(FolderTable::new());
    let sessions: BTreeMap<_, _> = (1..=3)
        .map(|ix| {
            let node = &t.snapshot.folders[&ix];
            let shots = node.record.shots(&node.path);
            let store = ReviewStore::new(table.clone());
            store.install(
                Arc::new(ShotIndex::first(shots.len()).owned_by(node.record.folder)),
                vec![0; shots.len()],
                vec![0; shots.len()],
            );
            let session = FolderSession::begin_library(&table, &node.path, &shots, &store).unwrap();
            (
                (*node.path).clone(),
                (node.record.folder, shots, session, store),
            )
        })
        .collect();
    let a = fresh();
    let first = t.moved(&a);
    for dir in first.rereads_for(&t.snapshot) {
        let (owner, old, session, store) = &sessions[dir];
        let listing = falcon_decode::scan_folder(dir).unwrap();
        assert!(listing.is_empty());
        session.relist_library(
            old,
            &listing,
            Arc::new(ShotIndex::first(0).owned_by(*owner)),
            store,
        );
        assert!(store.at(0).is_none());
    }
    assert_eq!(
        (
            sum(&first, |r| r.completed),
            sum(&first, |r| r.side_completed),
            first.rereads_for(&t.snapshot).len()
        ),
        (6, 6, 3)
    );
    let seq = first.stamp.unwrap();
    assert_eq!(a.offer(&t.snapshot), Some(seq));
    let mut other = (*t.snapshot).clone();
    other.included_folders.remove(&2);
    assert_eq!(a.offer(&other), None);
    assert_eq!(
        a.undo_move(Arc::new(other), seq),
        Err(SubmitError::OutsideScope)
    );
    let mut reopened = (*t.snapshot).clone();
    let root = reopened.folders.get_mut(&0).unwrap();
    root.path = Arc::new((*root.path).clone());
    assert!(first.rereads_for(&reopened).is_empty());
    assert_eq!(a.offer(&reopened), Some(seq));
    a.undo_move(Arc::new(reopened), seq).unwrap();
    let restored = wait(&a);
    assert_eq!(
        (
            sum(&restored, |r| r.completed),
            sum(&restored, |r| r.side_completed),
            restored.reread.len()
        ),
        (6, 6, 3)
    );
    assert_eq!(a.offer(&t.snapshot), None);
    for dir in &restored.reread {
        let (owner, _, session, store) = &sessions[dir];
        let listing = falcon_decode::scan_folder(dir).unwrap();
        assert_eq!(listing.len(), 1);
        session.relist_library(
            &[],
            &listing,
            Arc::new(ShotIndex::first(1).owned_by(*owner)),
            store,
        );
        assert_eq!(
            store.rating_at(0),
            dir.file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .parse::<i32>()
                .unwrap()
        );
        assert_eq!(store.marks_at(0), support::MARK_REJECT);
    }
    for ix in 1..=3 {
        assert_eq!(
            fs::read(t.folder(ix).join("00000.bmp")).unwrap(),
            generated_bmp(ix as u8, false)
        );
        assert_eq!(
            fs::read_dir(t.folder(ix).join("Rejected")).unwrap().count(),
            0
        );
        for (extension, tag) in [("dng", 17), ("xmp", 18), ("bmp.xmp", 19)] {
            assert_eq!(
                fs::read(t.folder(ix).join(format!("00000.{extension}"))).unwrap(),
                [ix as u8, tag]
            );
        }
        let crate::review_peek::ReviewPeek::Known { snapshot, .. } =
            crate::review_peek::review_peek(t.folder(ix))
        else {
            panic!("review remained readable")
        };
        assert!(snapshot.photos["00000"].reject);
        assert_eq!(snapshot.photos["00000"].rating, ix as u8);
    }
}

#[test]
fn interrupted_move_records_only_its_completed_folder() {
    let t = Tree::small(&[0, 1, 1, 1], true);
    let mut a = fresh();
    let stop = a.cancel.clone();
    a.after_group = Arc::new(move |group| {
        if group == 0 {
            stop.store(true, Ordering::SeqCst)
        }
    });
    let r = t.moved(&a);
    assert_eq!(
        (
            sum(&r, |r| r.completed),
            sum(&r, |r| r.cancelled),
            sum(&r, |r| r.pairs.len())
        ),
        (2, 4, 4)
    );
    assert!(!t.folder(2).join("Rejected").exists());
    a.undo_move(t.snapshot.clone(), r.stamp.unwrap()).unwrap();
    let back = wait(&a);
    assert_eq!((sum(&back, |r| r.completed), back.reread.len()), (2, 1));
}

#[test]
fn occupied_restore_retains_only_the_refused_photo_and_its_sidecar_for_retry() {
    let t = Tree::small(&[0, 1, 1], true);
    let a = fresh();
    let seq = t.moved(&a).stamp.unwrap();
    let blocked = t.folder(1).join("00000.bmp");
    fs::write(&blocked, b"new occupant").unwrap();
    a.undo_move(t.snapshot.clone(), seq).unwrap();
    let back = wait(&a);
    assert_eq!(
        (
            sum(&back, |r| r.completed),
            sum(&back, |r| r.refused),
            sum(&back, |r| r.side_refused)
        ),
        (3, 1, 1)
    );
    assert_eq!(fs::read(&blocked).unwrap(), b"new occupant");
    assert_eq!(a.offer(&t.snapshot), Some(seq));
    fs::rename(&blocked, t.folder(1).join("saved-occupant")).unwrap();
    a.undo_move(t.snapshot.clone(), seq).unwrap();
    let back = wait(&a);
    assert_eq!(
        (
            sum(&back, |r| r.completed),
            sum(&back, |r| r.side_completed),
            back.reread.len()
        ),
        (1, 1, 1)
    );
}

#[test]
fn quit_keeps_moved_files_and_restart_has_no_undo_record() {
    const ROOT: &str = "FALCON_FILES51_RESTART_FIXTURE";
    if let Some(dir) = std::env::var_os(ROOT) {
        let dir = PathBuf::from(dir);
        assert_eq!(dir.parent(), Some(std::env::temp_dir().as_path()));
        assert!(dir
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("falcon-files-"));
        let mut snapshot = crate::library_open::tests::snapshot(vec![0, 0]);
        let live = Arc::make_mut(&mut snapshot);
        for ix in 0..=2 {
            let node = live.folders.get_mut(&ix).unwrap();
            let path = if ix == 0 {
                dir.clone()
            } else {
                dir.join(format!("{ix:03}"))
            };
            let shots = falcon_decode::scan_folder(&path).unwrap();
            assert!(shots.is_empty());
            let mut replacement = Node::saving_fixture(ix, path.clone(), &shots);
            replacement.parent = (ix != 0).then_some(0);
            *node = replacement;
            if ix != 0 {
                let moved = path.join("Rejected");
                assert_eq!(
                    fs::read(moved.join("00000.bmp")).unwrap(),
                    generated_bmp(ix as u8, false)
                );
                for (ext, tag) in [("dng", 17), ("xmp", 18), ("bmp.xmp", 19)] {
                    assert_eq!(
                        fs::read(moved.join(format!("00000.{ext}"))).unwrap(),
                        [ix as u8, tag]
                    );
                }
                assert_eq!(fs::read_dir(&moved).unwrap().count(), 4);
            }
        }
        let _window = install(
            FileQueue::new(),
            Default::default(),
            Default::default(),
            Default::default(),
            Default::default(),
            Rc::new(|_, _| {}),
        );
        assert_eq!(actions().unwrap().offer(&snapshot), None);
        return;
    }
    let t = Tree::small(&[0, 1, 1], true);
    let a = fresh();
    let r = t.moved(&a);
    assert!(r.stamp.is_some());
    drop(a);
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "library_files::tests::quit_keeps_moved_files_and_restart_has_no_undo_record",
        ])
        .env(ROOT, &t.dir)
        .output()
        .unwrap();
    assert!(
        child.status.success(),
        "fresh process verifies both moved pairs and no Undo offer"
    );
    assert!(
        String::from_utf8_lossy(&child.stdout).contains("1 passed"),
        "the child must execute the restart row"
    );
}

#[test]
fn replacement_missing_source_and_foreign_manifest_are_refused_untouched() {
    let t = Tree::small(&[0, 1, 1, 1], false);
    fs::write(t.folder(1).join("00000.bmp"), b"replacement").unwrap();
    fs::rename(t.folder(2), t.dir.join("relocated")).unwrap();
    let dest = t.folder(3).join("Picks");
    fs::create_dir(&dest).unwrap();
    fs::write(dest.join(support::EXPORT_MANIFEST_FILE), b"{}").unwrap();
    let r = t.copy(
        &fresh(),
        t.keys.clone(),
        PicksDestination::EachFolder,
        CopyContent::Both,
    );
    assert_eq!((sum(&r, |r| r.refused), sum(&r, |r| r.completed)), (3, 0));
    assert!(!t.folder(2).exists());
    assert_eq!(
        fs::read(dest.join(support::EXPORT_MANIFEST_FILE)).unwrap(),
        b"{}"
    );
}

// Falsifier: check each file separately in group_files and the first two photos split.
#[test]
fn move_skips_pairs_with_either_partner_listed_cloud_and_undo_returns_only_the_local_pair() {
    let mut t = Tree::small(&[0, 3], true);
    let node = Arc::make_mut(&mut t.snapshot).folders.get_mut(&1).unwrap();
    let shots = node.record.shots(&node.path);
    node.record = Arc::new(FolderRecord::from_shots(
        node.record.folder,
        Tags::NONE,
        &shots,
        |p| {
            let mut facts = FileFacts::of(&fs::metadata(p).unwrap());
            facts.cloud = p.ends_with("00000.dng") || p.ends_with("00001.bmp");
            Some(facts)
        },
    ));
    let a = fresh();
    let moved = t.moved(&a);
    let dir = t.folder(1);
    let r = &moved.folders[dir];
    assert_eq!((r.completed, r.side_completed, r.cloud), (2, 2, 2));
    assert_eq!((r.skipped, r.refused), (2, 0));
    assert_eq!(r.pairs.len(), 4);
    for ext in ["bmp", "dng", "xmp", "bmp.xmp"] {
        for row in 0..3 {
            let file = format!("{row:05}.{ext}");
            assert_eq!(dir.join(&file).exists(), row < 2, "{file}");
            assert_eq!(dir.join("Rejected").join(&file).exists(), row == 2, "{file}");
        }
    }
    a.undo_move(t.snapshot.clone(), moved.stamp.unwrap()).unwrap();
    let restored = wait(&a);
    let r = &restored.folders[dir];
    assert_eq!((r.completed, r.side_completed, r.refused, r.side_refused), (2, 2, 0, 0));
    assert_eq!(a.offer(&t.snapshot), None);
    for ext in ["bmp", "dng", "xmp", "bmp.xmp"] {
        assert!(dir.join(format!("00002.{ext}")).exists());
    }
}

#[cfg(windows)]
fn mark_offline(path: &Path) {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetFileAttributesW(path: *const u16, attributes: u32) -> i32;
    }
    let wide: Vec<_> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    assert_ne!(
        unsafe { SetFileAttributesW(wide.as_ptr(), falcon_decode::FILE_ATTRIBUTE_OFFLINE) },
        0
    );
}

// Falsifier: trust just the listing for the pair and the local image moves before
// transfer_one sees that the RAW is now offline. No read access to the RAW is needed.
#[cfg(windows)]
#[test]
fn move_skips_pair_when_raw_goes_offline_after_listing() {
    use std::os::windows::fs::OpenOptionsExt;
    let t = Tree::small(&[0, 1], true);
    let dir = t.folder(1);
    let raw = dir.join("00000.dng");
    mark_offline(&raw);
    let _held = fs::OpenOptions::new().read(true).share_mode(0).open(&raw).unwrap();
    let a = fresh();
    let moved = t.moved(&a);
    let r = &moved.folders[dir];
    assert_eq!((r.completed, r.side_completed, r.cloud), (0, 0, 1));
    assert_eq!((r.skipped, r.refused), (1, 0));
    assert!(r.pairs.is_empty() && moved.rereads_for(&t.snapshot).is_empty());
    assert!(moved.stamp.is_none() && a.offer(&t.snapshot).is_none());
    for ext in ["bmp", "dng", "xmp", "bmp.xmp"] {
        assert!(dir.join(format!("00000.{ext}")).exists());
    }
}

#[cfg(windows)]
#[test]
fn cloud_residency_changed_after_listing_skips_the_file_and_cloud_sidecar() {
    let t = Tree::small(&[0, 1], true);
    for name in ["00000.dng", "00000.bmp.xmp"] {
        mark_offline(&t.folder(1).join(name));
    }
    let r = t.copy(
        &fresh(),
        t.keys.clone(),
        PicksDestination::EachFolder,
        CopyContent::Both,
    );
    assert_eq!(
        (
            sum(&r, |r| r.completed),
            sum(&r, |r| r.cloud),
            sum(&r, |r| r.side_cloud)
        ),
        (1, 1, 1)
    );
}

#[test]
fn grouped_undo_waits_behind_the_existing_queue_and_blocks_a_bulk_copy() {
    let t = Tree::small(&[0, 1], false);
    let mut a = fresh();
    let seq = t.moved(&a).stamp.unwrap();
    let (started, ready) = std::sync::mpsc::channel();
    let (release, gate) = std::sync::mpsc::channel();
    let gate = Mutex::new(gate);
    a.queue = FileQueue::with_runner(Box::new(move |_| {
        started.send(()).unwrap();
        gate.lock().unwrap().recv().unwrap();
        crate::file_queue::FileDone::Crashed {
            seq: 1,
            dir: String::new(),
        }
    }));
    a.queue.push(
        crate::file_queue::FileJob::UndoMove {
            tracking: Default::default(),
            seq: 1,
            dir: String::new(),
            pairs: Vec::new(),
            subject: String::new(),
        },
        None,
    );
    ready.recv_timeout(Duration::from_secs(5)).unwrap();
    a.undo_move(t.snapshot.clone(), seq).unwrap();
    assert_eq!(
        a.copy_picks(
            t.selection(&t.keys),
            PicksDestination::Root,
            CopyContent::Both
        ),
        Err(SubmitError::Busy)
    );
    assert!(!t.folder(1).join("00000.bmp").exists());
    release.send(()).unwrap();
    assert_eq!(sum(&wait(&a), |r| r.completed), 1);
}

#[test]
fn a_blocked_pair_partner_records_only_the_photo_and_sidecar_that_travelled() {
    let t = Tree::small(&[0, 1], true);
    let a = fresh();
    let dest = t.folder(1).join("Rejected");
    fs::create_dir(&dest).unwrap();
    fs::write(dest.join("00000.dng"), b"occupied").unwrap();
    let r = t.moved(&a);
    assert_eq!(
        (
            sum(&r, |r| r.completed),
            sum(&r, |r| r.refused),
            sum(&r, |r| r.pairs.len())
        ),
        (1, 1, 2)
    );
    assert!(t.folder(1).join("00000.xmp").exists());
    a.undo_move(t.snapshot.clone(), r.stamp.unwrap()).unwrap();
    let r = wait(&a);
    assert_eq!(
        (sum(&r, |r| r.completed), sum(&r, |r| r.side_completed)),
        (1, 1)
    );
    assert_eq!(fs::read(dest.join("00000.dng")).unwrap(), b"occupied");
}

#[test]
fn queued_sidecar_lands_before_transfer_and_a_timed_out_barrier_refuses() {
    let t = Tree::small(&[0, 1], false);
    let a_side = t.folder(1).join("00000.bmp.xmp");
    let mut a = fresh();
    let (tx, rx) = std::sync::mpsc::channel();
    let (started, at_sink) = std::sync::mpsc::channel();
    let (release, gate) = std::sync::mpsc::channel();
    let writer = std::thread::spawn(move || {
        support::writer_loop(
            rx,
            |_, _| Ok(()),
            move |p, rating| {
                started.send(()).unwrap();
                gate.recv().unwrap();
                fs::write(p, [rating])
            },
            |_, _, _| panic!("generated sidecar write failed"),
            Path::to_owned,
            |_, _, _| {},
        )
    });
    tx.send(support::WriteMsg::XmpRating {
        sidecar: a_side,
        rating: 4,
    })
    .unwrap();
    at_sink.recv_timeout(Duration::from_secs(10)).unwrap();
    let short = tx.clone();
    a.writer_ready =
        Arc::new(move |_| support::confirm_writer_channel(&short, Duration::from_millis(5)));
    let refused = t.moved(&a);
    assert!(refused.barrier_refused);
    assert!(!t.folder(1).join("Rejected").exists());
    let (waiting, entered) = std::sync::mpsc::channel();
    a.writer_ready = Arc::new(move |_| {
        waiting.send(()).unwrap();
        support::confirm_writer_channel(&tx, Duration::from_secs(10))
    });
    a.move_rejected(t.selection(&t.keys)).unwrap();
    entered.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(!t.folder(1).join("Rejected").exists());
    release.send(()).unwrap();
    let r = wait(&a);
    assert_eq!(
        (sum(&r, |r| r.completed), sum(&r, |r| r.side_completed)),
        (1, 1)
    );
    assert_eq!(
        fs::read(t.folder(1).join("Rejected/00000.bmp.xmp")).unwrap(),
        [4]
    );
    drop(a);
    writer.join().unwrap();
}

#[test]
fn a_manifest_that_appears_before_commit_keeps_its_bytes_and_copy_receipts() {
    let t = Tree::small(&[0, 1], false);
    let mut a = fresh();
    let path = t.dir.join("Picks").join(support::EXPORT_MANIFEST_FILE);
    let raced = path.clone();
    a.after_group = Arc::new(move |_| fs::write(&raced, b"foreign content").unwrap());
    let r = t.copy(
        &a,
        t.keys.clone(),
        PicksDestination::Root,
        CopyContent::Both,
    );
    assert!(r.folders[t.folder(1)].manifest_failed);
    assert_eq!(fs::read(&path).unwrap(), b"foreign content");
    assert_eq!(sum(&r, |r| r.pairs.len()), 1);
    assert_eq!(
        fs::read(&r.folders[t.folder(1)].pairs[0].1).unwrap(),
        generated_bmp(1, false)
    );
}

#[test]
fn both_destination_choices_share_the_root_photos_copy_identity() {
    let t = Tree::small(&[1, 1], false);
    let a = fresh();
    let each = t.copy(
        &a,
        vec![t.keys[0]],
        PicksDestination::EachFolder,
        CopyContent::Both,
    );
    assert_eq!(sum(&each, |r| r.completed), 1);
    let common = t.copy(
        &a,
        t.keys.clone(),
        PicksDestination::Root,
        CopyContent::Both,
    );
    assert_eq!(
        (
            sum(&common, |r| r.completed),
            sum(&common, |r| r.already_there)
        ),
        (1, 1)
    );
    let other = Tree::small(&[1, 1], false);
    other.copy(
        &a,
        vec![other.keys[1]],
        PicksDestination::Root,
        CopyContent::Both,
    );
    let each = other.copy(
        &a,
        vec![other.keys[0]],
        PicksDestination::EachFolder,
        CopyContent::Both,
    );
    assert_eq!(
        (
            sum(&each, |r| r.completed),
            sum(&each, |r| r.already_there),
            sum(&each, |r| r.refused)
        ),
        (0, 0, 1)
    );
    assert_eq!(
        fs::read(other.dir.join("Picks/00000.bmp")).unwrap(),
        generated_bmp(1, false)
    );
}

#[test]
fn unrelated_finished_only_and_raw_only_photos_remain_two_photos_in_shared_picks() {
    let mut t = Tree::small(&[0, 1, 1], true);
    for (ix, drop_raw) in [(1, true), (2, false)] {
        let node = Arc::make_mut(&mut t.snapshot).folders.get_mut(&ix).unwrap();
        let mut shots = node.record.shots(&node.path);
        let shot = &mut shots[0];
        let removed = if drop_raw {
            shot.has_raw = false;
            shot.raw.take().unwrap()
        } else {
            shot.has_jpg = false;
            shot.jpg.take().unwrap()
        };
        fs::remove_file(falcon_decode::sidecar_path_for(&removed, drop_raw)).unwrap();
        fs::remove_file(removed).unwrap();
        node.record = Arc::new(FolderRecord::from_shots(
            node.record.folder,
            Tags::NONE,
            &shots,
            |p| fs::metadata(p).ok().map(|m| FileFacts::of(&m)),
        ));
    }
    let a = fresh();
    let r = t.copy(
        &a,
        t.keys.clone(),
        PicksDestination::Root,
        CopyContent::Both,
    );
    assert_eq!(sum(&r, |r| r.completed), 2);
    assert_eq!(
        falcon_decode::scan_folder(&t.dir.join("Picks"))
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        fs::read(t.dir.join("Picks/00000 (002).dng")).unwrap(),
        [2, 17]
    );
    assert_eq!(
        fs::read(t.dir.join("Picks/00000 (002).xmp")).unwrap(),
        [2, 18]
    );
    // The earlier occupant can also be a foreign photo that no Falcon manifest has recorded.
    let preexisting = Tree::small(&[0, 1], false);
    let dest = preexisting.dir.join("Picks");
    fs::create_dir(&dest).unwrap();
    fs::write(dest.join("00000.dng"), b"unrelated raw").unwrap();
    let r = preexisting.copy(
        &a,
        preexisting.keys.clone(),
        PicksDestination::Root,
        CopyContent::Both,
    );
    assert_eq!(sum(&r, |r| r.completed), 1);
    assert_eq!(
        fs::read(dest.join("00000 (001).bmp")).unwrap(),
        generated_bmp(1, false)
    );
    assert_eq!(fs::read(dest.join("00000.dng")).unwrap(), b"unrelated raw");
}

#[test]
fn a_lone_refused_sidecar_will_only_rejoin_the_photo_that_returned() {
    let t = Tree::small(&[0, 1], true);
    let a = fresh();
    let seq = t.moved(&a).stamp.unwrap();
    let dest = t.folder(1);
    let side = dest.join("00000.bmp.xmp");
    let photo = dest.join("00000.bmp");
    fs::write(&side, b"new occupant").unwrap();
    a.undo_move(t.snapshot.clone(), seq).unwrap();
    let first = wait(&a);
    assert_eq!(
        (
            sum(&first, |r| r.completed),
            sum(&first, |r| r.side_refused)
        ),
        (2, 1)
    );
    fs::rename(&side, dest.join("kept-sidecar")).unwrap();
    fs::rename(&photo, dest.join("kept-photo")).unwrap();
    for replaced in [false, true] {
        if replaced {
            fs::write(&photo, b"new photo").unwrap();
        }
        a.undo_move(t.snapshot.clone(), seq).unwrap();
        let again = wait(&a);
        assert_eq!(
            (
                sum(&again, |r| r.side_completed),
                sum(&again, |r| r.side_refused)
            ),
            (0, 1)
        );
        assert!(!side.exists());
    }
}
