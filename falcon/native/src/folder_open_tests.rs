//! Regression contracts for the shared argv/drop scan path and metadata-backed sort.
use super::*;

#[test]
fn latest_explicit_open_cancels_both_queued_and_running_old_results() {
    let request = AtomicU64::new(0);
    let pending = Mutex::new(None::<&str>);
    let b = support::begin_explicit_scan(&request, &pending);
    *pending.lock().unwrap() = Some("B");
    let a = support::begin_explicit_scan(&request, &pending);
    assert!(
        pending.lock().unwrap().is_none(),
        "reopen A must retire B even if B already finished"
    );
    // Exercise the actual worker publication helper, including reverse completion.
    for (id, name) in [(b, "B"), (a, "A"), (b, "late B")] {
        assert_eq!(
            support::publish_latest(&request, &pending, id, name),
            id == a
        );
    }
    assert_eq!(*pending.lock().unwrap(), Some("A"));
    // Internal post-op reloads do not call begin_explicit_scan and leave a pending
    // different-folder request eligible. This distinction was the F2 regression.
    assert_eq!(request.load(Ordering::Relaxed), a);
}

#[test]
fn explicit_target_resolution_rejects_missing_files_and_keeps_exact_filename() {
    let dir = std::env::temp_dir().join(format!(
        "falcon-open-target-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("photo.name.PNG");
    std::fs::write(&path, []).unwrap();
    assert_eq!(
        support::resolve_existing_target(&dir).unwrap(),
        (dir.clone(), None)
    );
    assert_eq!(
        support::resolve_existing_target(&path).unwrap(),
        (dir.clone(), Some("photo.name.PNG".into()))
    );
    std::fs::remove_file(&path).unwrap();
    assert_eq!(
        support::resolve_existing_target(&path).unwrap_err().kind(),
        std::io::ErrorKind::NotFound
    );
    std::fs::remove_dir(&dir).unwrap();
}

#[test]
fn scan_metadata_sorts_without_reopening_disappeared_files() {
    let dir = std::env::temp_dir().join(format!(
        "falcon-sort-snapshot-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&dir).unwrap();
    struct Cleanup(PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(dir.clone());
    for (name, size) in [("a.png", 32), ("b.png", 96), ("c.png", 64)] {
        let mut bytes = vec![0; size];
        bytes[..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
        std::fs::write(dir.join(name), bytes).unwrap();
    }
    let scan = falcon_decode::scan_folder_with_metadata(&dir).unwrap();
    assert_eq!(scan.shots.len(), 3);
    for name in ["a.png", "b.png", "c.png"] {
        std::fs::remove_file(dir.join(name)).unwrap();
    }
    let mut shots = scan.shots;
    support::sort_scanned_shots(
        &mut shots,
        SortMethod::Size,
        true,
        &BTreeMap::new(),
        &scan.metadata,
    );
    assert_eq!(
        shots.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
        vec!["b", "c", "a"]
    );
    assert!(shots.iter().enumerate().all(|(i, s)| s.id == i));
    support::sort_scanned_shots(
        &mut shots,
        SortMethod::Name,
        false,
        &BTreeMap::new(),
        &scan.metadata,
    );
    assert_eq!(
        shots.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
        vec!["a", "b", "c"]
    );
}

/// Falsifier (1.1.0-rc.1, issue #11 batch O1): keep a relative command-line path, so its parent
/// is `""` and the folder read fails, or `cur_dir` stays relative. Bin tests run in `falcon/native`.
#[test]
fn a_relative_command_line_target_is_made_absolute() {
    assert_eq!(
        support::resolve_existing_target(Path::new("Cargo.toml")).unwrap(),
        (std::env::current_dir().unwrap(), Some("Cargo.toml".into()))
    );
    assert!(support::resolve_existing_target(Path::new(".")).unwrap().0.is_absolute());
}

/// R1 alias (1 November safety round): a generated temp folder holding `shown`, removed on drop.
/// Links are removed first, and only the link itself, never its target.
pub(crate) struct AliasFolder {
    pub(crate) root: PathBuf,
    links: Vec<PathBuf>,
}
impl Drop for AliasFolder {
    fn drop(&mut self) {
        for link in &self.links {
            let _ = std::fs::remove_dir(link).or_else(|_| std::fs::remove_file(link));
        }
        let _ = std::fs::remove_dir_all(&self.root);
    }
}
fn alias_folder(tag: &str) -> AliasFolder {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let root = std::env::temp_dir().join(format!("falcon-alias-{tag}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(root.join("shown")).unwrap();
    std::fs::create_dir(root.join("other")).unwrap();
    AliasFolder { root, links: Vec::new() }
}
#[cfg(windows)]
pub(crate) fn cloud_fixture() -> AliasFolder {
    use windows::{core::HSTRING, Win32::Storage::FileSystem::{SetFileAttributesW, FILE_ATTRIBUTE_OFFLINE}};
    let scratch = alias_folder("cloud");
    let folder = scratch.root.join("shown");
    let photo = folder.join("online.jpg");
    std::fs::write(&photo, []).unwrap();
    for path in [&photo, &folder] {
        // SAFETY: generated file or directory, with a path valid for this call.
        unsafe { SetFileAttributesW(&HSTRING::from(path.as_os_str()), FILE_ATTRIBUTE_OFFLINE) }.unwrap();
    }
    scratch
}

#[cfg(windows)]
#[test]
fn a_remembered_cloud_folder_at_launch_does_not_request_names() {
    let scratch = cloud_fixture();
    let folder = scratch.root.join("shown");
    let settings = Settings { last_dir: folder.display().to_string(), ..Default::default() };
    let memory = FolderMemory::new(&settings, "", 0);
    assert!(memory.open_folder.borrow().is_none());
    let begin: Rc<dyn Fn(PathBuf)> = Rc::new(|path| { let _ = cloud_listing(open_platform(), &path, || false); });
    open_at_launch(None, &begin);
    assert_eq!(falcon_decode::walk::guard_entries_under(&scratch.root), 0);
}

/// A second spelling of `dir`: a junction on Windows (no admin rights needed), a symbolic link on Unix.
fn link_to(folder: &mut AliasFolder, dir: &Path) -> PathBuf {
    let link = folder.root.join("link");
    #[cfg(windows)]
    {
        let made = std::process::Command::new("cmd").arg("/C").arg("mklink").arg("/J").arg(&link).arg(dir)
            .stdout(std::process::Stdio::null()).status().unwrap();
        assert!(made.success(), "mklink /J {}", link.display());
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(dir, &link).unwrap();
    folder.links.push(link.clone());
    link
}

/// R1 alias (1 November safety round): the physical identity follows the folder, not its spelling.
/// FALSIFIER: an identity that reads the spelling (or the link itself), so a trailing separator, a
/// junction or link, or (Windows) a case variant looks like another folder.
#[test]
fn two_spellings_of_one_folder_share_one_physical_identity() {
    let mut folder = alias_folder("identity");
    let shown = folder.root.join("shown");
    std::fs::write(shown.join("a.png"), []).unwrap();
    let id = support::folder_identity(&shown);
    assert!(id.is_some(), "a local folder has an identity");
    let link = link_to(&mut folder, &shown);
    let upper = PathBuf::from(shown.display().to_string().to_uppercase()); // NTFS ignores case
    let spellings = [PathBuf::from(format!("{}{}", shown.display(), std::path::MAIN_SEPARATOR)), link.clone()]
        .into_iter().chain(cfg!(windows).then_some(upper)).collect::<Vec<_>>();
    for spelling in &spellings {
        assert_eq!(support::folder_identity(spelling), id, "{}", spelling.display());
    }
    // The open worker's route for a file: the identity of its resolved folder.
    let (dir, sel) = support::resolve_existing_target(&link.join("a.png")).unwrap();
    assert_eq!((support::folder_identity(&dir), sel.as_deref()), (id, Some("a.png")));
    assert_ne!(support::folder_identity(&folder.root.join("other")), id, "a different folder");
    assert_eq!(support::folder_identity(&folder.root.join("missing")), None);
}

/// R1 alias (1 November safety round): `apply_scan` records each landing; the worker's question.
/// FALSIFIER: a landing without an identity (the synchronous rescan) forgets the folder, or one
/// elsewhere keeps the old folder; an unknown identity matches.
#[test]
fn the_shown_folder_identity_follows_each_landing() {
    let folder = alias_folder("record");
    let (a, b) = (folder.root.join("shown"), folder.root.join("other"));
    let (sa, sb) = (a.display().to_string(), b.display().to_string());
    let (ia, ib) = (support::folder_identity(&a), support::folder_identity(&b));
    let mut shown = support::ShownFolder::default();
    assert_eq!(shown.alias_of(ia, support::folder_identity), None, "nothing has landed");
    shown.record(&sa, ia);
    assert_eq!(shown.alias_of(ia, support::folder_identity), Some(sa.clone()));
    shown.record(&sa, None);
    assert_eq!(shown.alias_of(ia, support::folder_identity), Some(sa.clone()), "a same-folder rescan keeps it");
    assert_eq!(shown.alias_of(ib, support::folder_identity), None, "another folder");
    assert_eq!(shown.alias_of(None, support::folder_identity), None, "an unknown identity matches nothing");
    shown.record(&sb, None);
    assert_eq!(shown.alias_of(ia, support::folder_identity), None, "a landing elsewhere forgets A");
    shown.record(&sb, ib);
    assert_eq!(shown.alias_of(ib, support::folder_identity), Some(sb));
}

/// R1 alias (1 November safety round): an explicit open of the folder on screen under another
/// spelling rescans it AS SHOWN, through the real pieces: the open worker (resolve, identity, alias),
/// `begin_resolved`'s test and the folder and file it hands the rescan (`reopen_scan`, R3), then the
/// scan domain's same-folder test that `apply_scan` asks (so the live edits are carried).
/// FALSIFIER: hand the rescan the requested spelling (the 1.1.0 `reload(path, None)`), ignore the
/// worker's alias answer, drop the `Path` fallback, or skip the probe of the on-screen spelling.
#[test]
fn an_open_of_the_shown_folder_by_another_spelling_rescans_it_as_shown() {
    let mut folder = alias_folder("route");
    let shown_dir = folder.root.join("shown");
    std::fs::write(shown_dir.join("a.png"), []).unwrap();
    let shown = shown_dir.display().to_string();
    let mut on_screen = support::ShownFolder::default();
    on_screen.record(&shown, support::folder_identity(&shown_dir)); // apply_scan's tail
    let scanned = support::LastScannedDir::at_boot(&shown, true);
    let route = |request: &Path, has_photos: bool| {
        let (dir, sel) = support::resolve_existing_target(request).unwrap();
        let alias = on_screen.alias_of(support::folder_identity(&dir), support::folder_identity);
        support::reopen_on_screen(has_photos, &shown, &dir, alias.as_deref(), sel.as_deref())
    };
    let trailing = format!("{shown}{}", std::path::MAIN_SEPARATOR);
    let link = link_to(&mut folder, &shown_dir);
    let requests = [
        (shown_dir.clone(), None),
        (PathBuf::from(&trailing), None),
        (link.clone(), None),
        (link.join("a.png"), Some("a.png")),
    ];
    let upper = (PathBuf::from(shown.to_uppercase()), None); // Windows only: NTFS ignores case
    for (request, sel) in requests.into_iter().chain(cfg!(windows).then_some(upper)) {
        let (dir, rescan_sel) = route(&request, true).unwrap_or_else(|| panic!("{} is the folder on screen", request.display()));
        assert!(!scanned.opens_new_folder(&dir.display().to_string()), "{}: rescanned as {}", request.display(), dir.display());
        assert_eq!(rescan_sel.as_deref(), sel, "{}", request.display());
    }
    // The `Path` fallback alone (no identity): a trailing separator is the same `Path` but another
    // string, and it too rescans as shown.
    assert!(Path::new(&trailing) == shown_dir && trailing != shown);
    assert_eq!(support::reopen_on_screen(true, &shown, Path::new(&trailing), None, None), Some((shown_dir.clone(), None)));
    // A plain launch seeds `cur_dir` without loading it: the first open stays a fresh (resume) open.
    assert_eq!(route(&shown_dir, false), None);
    assert_eq!(route(&link, false), None);
    assert_eq!(route(&folder.root.join("other"), true), None, "a different folder");
    // A rename keeps the identity, but the on-screen spelling no longer names the folder: the new
    // name opens as a different folder; the old spelling is never rescanned (that would read its parent).
    std::fs::remove_dir(&link).or_else(|_| std::fs::remove_file(&link)).unwrap();
    folder.links.clear();
    let renamed = folder.root.join("renamed");
    std::fs::rename(&shown_dir, &renamed).unwrap();
    assert_eq!(route(&renamed, true), None);
}

/// R3 (1 November safety round): an explicit reopen of the folder on screen (a drop, either picker,
/// the Mac's Open Recent or a Finder open) scans on a worker. With its reader held, the interface
/// (this thread) still runs: a rating and a rotation changed meanwhile survive acceptance, in the
/// Rating order the synchronous rescan would give, landing on the requested photo. A folder that
/// can't be read lands nothing, so the list on screen stays.
/// FALSIFIER: no Rating re-sort or requested landing at acceptance (`settle_reopen`), the reopen
/// sorts by the file's sort instead of the live one, or its landing isn't accepted as id 0.
#[test]
fn a_reopen_scans_off_the_interface_thread_and_keeps_edits_made_meanwhile() {
    let folder = alias_folder("reopen");
    let dir = folder.root.join("shown");
    for name in ["A.png", "B.png", "C.png"] {
        std::fs::write(dir.join(name), []).unwrap();
    }
    // The review file as last written: A 5★, B 4★, C 1★, sorted by name.
    std::fs::write(dir.join(support::SELECTION_FILE),
        r#"{"photos":{"A":{"rating":5},"B":{"rating":4},"C":{"rating":1}},"sort":"name.asc"}"#).unwrap();
    // On screen, newer than the file: Rating, highest first (a sort pick), and A lowered to 2★.
    let shown = dir.display().to_string();
    let names = |shots: &[Shot]| shots.iter().map(|s| s.name.clone()).collect::<Vec<_>>();
    let star = |rating| Sel { rating, ..Sel::default() };
    let live_map = BTreeMap::from([("A".to_string(), star(2)), ("B".to_string(), star(4)), ("C".to_string(), star(1))]);
    let mut old = falcon_decode::scan_folder_with_metadata(&dir).unwrap().shots;
    sort_scanned_shots(&mut old, SortMethod::Rating, true, &live_map, &BTreeMap::new());
    assert_eq!(names(&old), ["B", "A", "C"]);
    let (mut ratings, marks) = apply_selection(&live_map, &old);
    let rot = RotState::new(true);
    rot.load_rotations(&BTreeMap::new(), &old);
    // Drop A.png: begin_resolved's route, then the worker with its reader held.
    let (rescan_dir, sel) = support::reopen_on_screen(true, &shown, &dir, None, Some("A.png")).expect("the folder on screen");
    let id = 7;
    let mut pending = support::PendingReopen::default();
    pending.start(id, sel.clone());
    let live_sort = Some(support::encode_sort_spec(SortMethod::Rating, true));
    let (entered_tx, entered_rx) = channel();
    let (release_tx, release_rx) = channel::<()>();
    let worker = std::thread::spawn(move || {
        let warn = Mutex::new(None);
        support::reopen_scan(id, rescan_dir, sel, live_sort, &[], 10, None, false, &warn, |dir: &Path| {
            entered_tx.send(()).unwrap();
            release_rx.recv().unwrap();
            falcon_decode::scan_folder_with_metadata(dir)
        })
    });
    entered_rx.recv().unwrap(); // the reader has started and is held
    // The interface still runs: C rated 5★, B turned a quarter clockwise.
    let at = |name: &str| old.iter().position(|s| s.name == name).unwrap();
    ratings[at("C")] = 5;
    rot.rotate("B", at("B"), 1);
    assert!(!worker.is_finished(), "the scan is still waiting on its reader");
    release_tx.send(()).unwrap();
    let mut done = worker.join().unwrap().expect("the folder reads");
    // What the worker read: the file's stars, sorted by the LIVE sort, landing on A.
    assert_eq!(done.sort, (SortMethod::Rating, true), "the live sort, not the file's name sort");
    assert_eq!((names(&done.shots), done.start, done.id), (vec!["A".to_string(), "B".into(), "C".into()], 0, id));
    // Acceptance, as `apply_scan` runs it: a same-folder landing that is this reopen's own.
    assert!(!support::LastScannedDir::at_boot(&shown, true).opens_new_folder(&done.dir.display().to_string()));
    assert_eq!(pending.take_landing(id + 1), None, "another request's landing");
    let requested = pending.take_landing(id).expect("the reopen's own landing");
    support::carry_live_review_on_rescan(&mut done, &old, &ratings, &marks, &BTreeMap::new(), rot.rotations_snapshot());
    photo_open::settle_reopen(&mut done, &requested);
    assert_eq!(names(&done.shots), ["C", "B", "A"], "sorted by the live stars");
    assert_eq!(done.ratings, [5, 4, 2]);
    assert_eq!(done.rotations, BTreeMap::from([("B".to_string(), 1)]));
    assert_eq!(done.shots[done.start].name, "A", "lands on the requested photo");
    assert_eq!(done.id, 0, "accepted as the synchronous rescan it replaces");
    assert_eq!(pending.take_landing(id), None, "taken once");
    // The order the synchronous rescan gives: the scan's own order sorted by the live map.
    let mut sync = falcon_decode::scan_folder_with_metadata(&dir).unwrap().shots;
    sort_scanned_shots(&mut sync, SortMethod::Rating, true, &selection_map(&old, &ratings, &marks), &BTreeMap::new());
    assert_eq!(names(&done.shots), names(&sync));
    // A folder that can't be read lands nothing: the list on screen stays.
    let warn = Mutex::new(None);
    let unread = support::reopen_scan(8, dir.clone(), None, None, &[], 10, None, false, &warn, |_: &Path| Err(std::io::Error::other("offline")));
    assert!(unread.is_err());
}

/// R3 (1 November safety round): the rescan after a file operation or a sort pick reads the folder
/// after that change, so a reopen still scanning (an older listing) is retired, even if its result
/// is already waiting. A pending open of another folder is left alone.
/// FALSIFIER: `order_again` never retires the reopen, or retires whatever request is pending.
#[test]
fn a_file_operation_rescan_retires_a_reopen_still_scanning() {
    let request = AtomicU64::new(0);
    let slot = Mutex::new(None::<&str>);
    let mut reopen = support::PendingReopen::default();
    let id = support::begin_explicit_scan(&request, &slot);
    reopen.start(id, Some("A.png".into()));
    assert!(support::publish_latest(&request, &slot, id, "older listing"));
    // `order_again`'s first step:
    assert!(reopen.superseded_by_rescan(request.load(Ordering::Relaxed)));
    support::begin_explicit_scan(&request, &slot);
    assert!(slot.lock().unwrap().is_none(), "the older listing never lands");
    assert!(!support::publish_latest(&request, &slot, id, "late"), "nor a late one");
    assert_eq!(reopen.take_landing(id), None);
    // A newer open of another folder is pending: it stays, and the reopen record is forgotten.
    let id = support::begin_explicit_scan(&request, &slot);
    reopen.start(id, None);
    let other = support::begin_explicit_scan(&request, &slot);
    assert!(!reopen.superseded_by_rescan(request.load(Ordering::Relaxed)));
    assert!(support::publish_latest(&request, &slot, other, "B"));
    assert_eq!(reopen.take_landing(id), None);
    assert!(!support::PendingReopen::default().superseded_by_rescan(request.load(Ordering::Relaxed)), "nothing pending");
}

fn opened(name: &str, jpg: Option<&str>, raw: Option<&str>) -> Shot {
    Shot {
        id: 0,
        name: name.into(),
        has_raw: raw.is_some(),
        has_jpg: jpg.is_some(),
        raw: raw.map(|f| PathBuf::from(format!("C:/photos/{f}"))),
        jpg: jpg.map(|f| PathBuf::from(format!("C:/photos/{f}"))),
        kind: SrcKind::Jpeg,
        cloud_placeholder: false,
        sniffed: None,
    }
}

/// Falsifier (1.1.0-rc.1, issue #11 batch O2): match an explicitly opened file by the shot NAME
/// or a bare stem (a `.jfif` beside `photo.jpg`, or `photo.jpg` landing on `photo.jpg.png`), let a
/// case-folded match beat the exact one, accept an ambiguous case-folded match, count a pair's two
/// files as two shots, fold case where the file system doesn't, or show the notice for a match, a
/// folder open or an unreadable folder.
#[test]
fn an_explicit_open_matches_actual_files_and_names_an_unlisted_one() {
    let folds = cfg!(any(windows, target_os = "macos"));
    let pick = |shots: &[Shot], f: &str| support::select_match(shots, &Some(f.to_string()));
    // An unsupported sibling never borrows the listed photo's review identity.
    let listed = vec![opened("photo", Some("photo.jpg"), None)];
    assert_eq!(pick(&listed, "photo.jfif"), None);
    assert_eq!(support::unlisted_target(false, &Some("photo.jfif".into()), None), Some("photo.jfif".into()));
    // `photo.jpg.png`'s split-shot name is `photo.jpg`: never evidence for the file `photo.jpg`.
    let dotted = vec![opened("photo.jpg", Some("photo.jpg.png"), None), opened("photo", Some("photo.JPG"), None)];
    assert_eq!(pick(&dotted, "photo.jpg"), folds.then_some(1), "the case-folded actual file, never the PNG");
    // The exact filename wins over a case-folded candidate.
    let both = vec![opened("a", Some("IMG_0040.jpg"), None), opened("b", Some("IMG_0040.JPG"), None)];
    assert_eq!(pick(&both, "IMG_0040.JPG"), Some(1));
    assert_eq!(pick(&both, "img_0040.Jpg"), None, "two case-folded shots are ambiguous");
    // A RAW+JPG pair is one shot, matched through either file; both files folding is still one shot.
    let pair = vec![opened("HWU_1", Some("HWU_1.JPG"), Some("HWU_1.CR3")), opened("HWU_2", Some("HWU_2.JPG"), Some("HWU_2.CR3"))];
    assert_eq!(pick(&pair, "HWU_2.CR3"), Some(1));
    assert_eq!(pick(&pair, "hwu_2.cr3"), folds.then_some(1));
    let folded_pair = vec![opened("x", Some("X.JPG"), Some("x.Jpg"))];
    assert_eq!(pick(&folded_pair, "x.jpg"), folds.then_some(0));
    assert_eq!(pair[1].name, "HWU_2", "review identity is untouched");
    // The plan's platform split, and the old landing fallbacks.
    let shots = vec![opened("IMG_0039", Some("IMG_0039.JPG"), None), opened("IMG_0040", Some("IMG_0040.JPG"), None)];
    assert_eq!(pick(&shots, "IMG_0040.JPG"), Some(1));
    #[cfg(any(windows, target_os = "macos"))]
    assert_eq!(pick(&shots, "img_0040.jpg"), Some(1));
    #[cfg(not(any(windows, target_os = "macos")))]
    assert_eq!(pick(&shots, "img_0040.jpg"), None);
    assert_eq!(support::select_start(&shots, &Some("stranger.jpg".into())), 0);
    assert_eq!(support::select_start(&shots, &None), 0);
    // The notice: only an unmatched explicit file in a folder that was read.
    let sel = Some("stranger.jpg".to_string());
    assert_eq!(support::unlisted_target(true, &sel, None), None, "an unreadable folder shows its own empty state");
    assert_eq!(support::unlisted_target(false, &sel, Some(0)), None);
    assert_eq!(support::unlisted_target(false, &None, None), None, "a folder open names no file");
    assert_eq!(support::unlisted_target(false, &sel, None), sel);
}

/// Falsifier (1.1.0-rc.1, issue #11 batch M5): show the permission hint off the Mac, for an
/// ordinary read error, or with other wording than the owner's (27 October).
#[test]
fn a_denied_folder_gets_the_mac_permission_hint() {
    assert_eq!(
        support::folder_denied_notice(true, true),
        Some("Falcon couldn't read this folder because access was denied. Check the folder's permissions and System Settings → Privacy & Security → Files and Folders, then try again.")
    );
    assert_eq!(support::folder_denied_notice(true, false), None);
    assert_eq!(support::folder_denied_notice(false, true), None);
    assert_eq!(support::folder_denied_notice(false, false), None);
}

/// Falsifier (1.1.0-rc.1, issue #11 batch M5): a refused listing reports another kind, so the
/// worker can't tell the Mac's permission hint apart. Skips by behaviour where the mode is ignored.
#[cfg(unix)]
#[test]
fn a_refused_folder_listing_reports_permission_denied() {
    use std::os::unix::fs::PermissionsExt;
    struct Restore(PathBuf);
    impl Drop for Restore {
        fn drop(&mut self) {
            let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o700));
            let _ = std::fs::remove_dir(&self.0);
        }
    }
    let d = std::env::temp_dir().join(format!(
        "falcon-denied-{}-{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
    ));
    std::fs::create_dir(&d).unwrap();
    let _restore = Restore(d.clone());
    std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o300)).unwrap();
    if std::fs::read_dir(&d).is_ok() {
        eprintln!("skip: this user can list a mode-0300 folder (root or CAP_DAC_OVERRIDE)");
        return;
    }
    assert_eq!(
        falcon_decode::FolderCatalogue::read(&d, || false).err().map(|e| e.kind()),
        Some(std::io::ErrorKind::PermissionDenied)
    );
}

/// Open-time check (2 November): the label corrects itself when the photo is looked at.
mod open_time_check_tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    const PNG: &[u8] = include_bytes!("../../crates/falcon-decode/tests/fixtures/mismatch/png_named_jpg.jpg");
    const AVIF: &[u8] = b"\0\0\0\x18ftypavif\0\0\0\0mif1miaf";

    fn scratch(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("falcon_ot_tick_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// **The photo on screen takes what its bytes said, and nothing moves.**
    ///
    /// FALSIFIER (L28): the step writes `kind` only (`has_jpg` or `sniffed` stay stale), skips the
    /// `thumb_gen` bump, or calls `make_mut` when nothing changed (the Arc is no longer pointer-equal).
    #[test]
    fn the_photo_on_screen_takes_what_its_bytes_said_and_nothing_moves() {
        let dir = scratch("onscreen");
        std::fs::write(dir.join("a.jpg"), PNG).unwrap();
        std::fs::write(dir.join("liar.JPG"), PNG).unwrap();
        std::fs::write(dir.join("raw_mate.CR3"), b"a RAW nobody reads in this row").unwrap();
        std::fs::write(dir.join("raw_mate.jpg"), AVIF).unwrap();
        std::fs::write(dir.join("z.jpg"), PNG).unwrap();
        let shots = falcon_decode::scan_folder(&dir).unwrap();
        let idx = |n: &str| shots.iter().position(|s| s.name == n).unwrap();
        let (liar, mate, a) = (idx("liar"), idx("raw_mate"), idx("a"));
        assert_eq!((shots[liar].kind, shots[liar].sniffed), (SrcKind::Jpeg, None), "the scan's name state");
        assert!(shots[mate].has_jpg, "the scan's name state");
        let owner = Mutex::new(crate::identity::LiveList::unlanded(shots.clone()));
        let thumb_gen = Cell::new(7u64);

        // A reader opens the photo on screen, and the next tick's step takes the answer.
        let _ = falcon_decode::shot_by_bytes(&shots[liar]);
        assert!(step_checked_kind(liar, &owner, &thumb_gen));
        let live = owner.lock().unwrap().clone();
        assert_eq!((live[liar].kind, live[liar].has_jpg, live[liar].sniffed), (SrcKind::Png, true, Some(SrcKind::Png)));
        assert_eq!(thumb_gen.get(), 8, "the tiles rebuild");
        for (now, was) in live.iter().zip(shots.iter()) {
            assert_eq!(
                (now.id, &now.name, &now.raw, &now.jpg, now.cloud_placeholder),
                (was.id, &was.name, &was.raw, &was.jpg, was.cloud_placeholder),
                "nothing moves or is renamed"
            );
        }

        // Nothing more to take: no second clone, no second rebuild.
        let held = live.clone();
        assert!(!step_checked_kind(liar, &owner, &thumb_gen));
        assert!(Arc::ptr_eq(&held, &owner.lock().unwrap()), "no copy of the list when nothing changed");
        assert_eq!(thumb_gen.get(), 8);
        assert!(!step_checked_kind(a, &owner, &thumb_gen), "a photo nobody has read stays as it is");
        assert!(!step_checked_kind(9_999, &owner, &thumb_gen), "an empty or shorter list is not a panic");

        // A RAW whose same-name file is an AVIF named .jpg: the RAW becomes the picture.
        let _ = falcon_decode::shot_by_bytes(&shots[mate]);
        assert!(step_checked_kind(mate, &owner, &thumb_gen));
        let live = owner.lock().unwrap().clone();
        assert_eq!(
            (live[mate].kind, live[mate].has_jpg, live[mate].sniffed),
            (SrcKind::Jpeg, false, Some(SrcKind::Unsupported)),
            "a passenger: the file stays on the shot, the RAW is the picture"
        );
        assert!(live[mate].jpg.is_some(), "still visible and deletable");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **Every new list carries what readers learned**, on both sides of the comparison, so promotion
    /// keeps its frames, zoom and undo and no rescan puts the name's format back.
    ///
    /// FALSIFIER (L28): drop the `make_mut` pass in `correct_list_from` (`same_photo` fails for the
    /// misnamed photo). The order inside `apply_scan` is pinned by `folder_open_tests`.
    #[test]
    fn every_new_list_carries_what_readers_learned() {
        let dir = scratch("newlist");
        std::fs::write(dir.join("a.jpg"), PNG).unwrap();
        std::fs::write(dir.join("liar.JPG"), PNG).unwrap();
        std::fs::write(dir.join("z.png"), PNG).unwrap();
        let live = falcon_decode::scan_folder(&dir).unwrap();
        let mut incoming = falcon_decode::scan_folder(&dir).unwrap();
        let liar = live.iter().position(|s| s.name == "liar").unwrap();
        let _ = falcon_decode::shot_by_bytes(&live[liar]);
        // The live list has already been corrected on screen; a rescan comes back with the name.
        let owner = Mutex::new(crate::identity::LiveList::unlanded(live));
        assert!(step_checked_kind(liar, &owner, &Cell::new(0)));
        let corrected = owner.lock().unwrap().clone();
        assert!(!crate::photo_open::same_photo(&corrected[liar], &incoming[liar]), "the shape the overlay exists for");

        let learned = falcon_decode::BytesLearned::snapshot().expect("this row just learned a file");
        correct_list_from(&learned, &owner);
        for s in incoming.iter_mut() {
            if let Some(fixed) = learned.corrected(s) {
                *s = fixed;
            }
        }
        let live = owner.lock().unwrap().clone();
        for (a, b) in live.iter().zip(incoming.iter()) {
            assert!(crate::photo_open::same_photo(a, b), "{} is the same photo on both lists", a.name);
        }
        assert_eq!(incoming[liar].kind, SrcKind::Png, "and the rescan did not put the name back");

        // A live list that hasn't been corrected yet (a neighbour learned from a thumbnail) takes it too.
        let fresh = falcon_decode::scan_folder(&dir).unwrap();
        let held = Arc::new(fresh);
        let owner = Mutex::new(crate::identity::LiveList::unlanded(held.clone()));
        correct_list_from(&learned, &owner);
        assert_eq!(owner.lock().unwrap()[liar].kind, SrcKind::Png);
        assert_eq!(held[liar].kind, SrcKind::Jpeg, "copy-on-write: a worker's snapshot keeps its list");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// BACK AND FORWARD THROUGH THE WINDOW'S OWN WIRING (`wire_front`, the window's `nav-back` and `nav-forward`, the
/// tick's look `front_nav::look_at_window`), a person's way through three places and back: a front page of "2026", scrolled,
/// a card into "event" (its photos), the Library button; arrow-key steps between photos on the way. Then Back, Back
/// (the front page put back at its scroll place, the restore of the front page's own Back arrow, now the control's),
/// Forward; and a new step from the middle drops Forward.
///
/// FALSIFIERS (each seen red once): `front_nav::FrontNav::see` making a step of a changed photo (the arrow keys would
/// make places: Back would go to the photo before); `wire_nav`'s arm for the place under the Library removed (Back from
/// the Library would open the folder again instead of the switch's Photo half); `see` without its `truncate` (Forward would stay
/// after a new step from the middle).
#[test]
fn back_and_forward_walk_a_chain_of_three_places_and_the_arrow_keys_keep_it() {
    use front_nav::{look_at_window, photo_side, place_now};
    let app = crate::test_rig::boot_photo(1000., 700.);
    let memory = FolderMemory::new(&Settings::default(), "", 0);
    let year = std::env::temp_dir().join("2026");
    let event = year.join("event");
    let shot = |n: &str| event.join(n);
    let next = Rc::new(RefCell::new(None));
    wire_front(&app, &memory, {
        let next = next.clone();
        Rc::new(move |path, trip| *next.borrow_mut() = Some((path, trip)))
    });
    // The window as the tick sees it: the open folder, the Library's folder, the photo shown.
    let look = |open: &Path, photo: Option<&Path>| {
        let library = Some(open);
        look_at_window(&app, &memory.front, false, place_now(&app, Some(open), library, false, photo), photo_side(&app, Some(open), library, false, photo));
    };
    let land = |dir: &Path, front_page: bool, id: u64, trip: Option<front_nav::Trip>| {
        memory.front.borrow_mut().resolved(id, trip.unwrap_or_default());
        memory.front.borrow_mut().land(id, front_page);
        memory.land(dir, !front_page, front_page, None);
        publish_landing(&app, dir, front_page);
        app.set_empty_state(front_page);
    };
    land(&year, true, 1, None);
    app.set_front_scroll_y(-41.75);
    look(&year, None);
    assert!(!app.get_nav_back_on() && !app.get_nav_forward_on(), "nothing came before: both halves dimmed");
    // A card: the page's folder is a place already, with its scroll.
    app.invoke_front_enter(event.to_string_lossy().as_ref().into(), 41.75);
    let (target, trip) = next.take().unwrap();
    assert_eq!(target, event);
    land(&event, false, 2, trip);
    look(&event, Some(&shot("1.jpg")));
    assert!(app.get_nav_back_on() && !app.get_nav_forward_on());
    assert_eq!(app.get_nav_back_label(), "2026");
    // Arrow keys: the same place, its photo kept.
    look(&event, Some(&shot("2.jpg")));
    look(&event, Some(&shot("3.jpg")));
    // The Library button: the third place.
    app.invoke_toolbar_action("library".into(), 0., 0.);
    look(&event, Some(&shot("3.jpg")));
    assert_eq!(app.get_nav_back_label(), "event");
    // Back: the switch's Photo half (nothing opens), at the photo left.
    app.invoke_nav_back();
    assert!(next.borrow().is_none() && !app.get_library_mounted(), "the photo view of the same folder: the switch's Photo half");
    look(&event, Some(&shot("3.jpg")));
    assert!(app.get_nav_back_on() && app.get_nav_forward_on());
    assert_eq!((app.get_nav_back_label().as_str(), app.get_nav_forward_label().as_str()), ("2026", "event"));
    // Back: the front page, put back at its scroll place.
    app.invoke_nav_back();
    let (target, trip) = next.take().unwrap();
    assert_eq!(target, year);
    land(&year, true, 3, trip);
    assert_eq!(memory.front.borrow_mut().take_restored_scroll(), Some(41.75));
    look(&year, None);
    assert!(!app.get_nav_back_on() && app.get_nav_forward_on(), "at the oldest place: Back dimmed, Forward on");
    // Forward: the photo left.
    app.invoke_nav_forward();
    let (target, trip) = next.take().unwrap();
    assert_eq!(target, shot("3.jpg"), "Forward opens the photo the person left");
    land(&event, false, 4, trip);
    assert_eq!(memory.front.borrow_mut().take_restored_scroll(), None);
    look(&event, Some(&shot("3.jpg")));
    assert!(app.get_nav_forward_on(), "the Library is still ahead");
    // A new step from the middle: another folder, and Forward is gone.
    let other = year.join("other");
    land(&other, false, 5, None);
    look(&other, Some(&other.join("1.jpg")));
    assert!(app.get_nav_back_on() && !app.get_nav_forward_on(), "Forward dims after a new step from the middle");
    assert_eq!(app.get_nav_back_label(), "event");
}

/// A child photo, Show all in photo view on its parent, then the child again. The same
/// photo stands for three different visits. Only the combined list's landing restores its step.
#[test]
fn back_and_forward_walk_combined_photo_history_in_the_same_child_folder() {
    use front_nav::{look_at_window, place_now};
    let app = crate::test_rig::boot_photo(1000., 700.);
    let memory = FolderMemory::new(&Settings::default(), "", 0);
    let older = Path::new("older");
    let parent = Path::new("year");
    let child = parent.join("event");
    let shot = child.join("1.jpg");
    let next = Rc::new(RefCell::new(None));
    wire_front(&app, &memory, {
        let next = next.clone();
        let front = memory.front.clone();
        Rc::new(move |path, trip| {
            front.borrow_mut().supersede();
            *next.borrow_mut() = Some((path, trip.unwrap()));
        })
    });
    let look = |folder: &Path, combined: bool, photo: &Path| {
        let place = place_now(&app, Some(folder), Some(parent), combined, Some(photo));
        look_at_window(&app, &memory.front, false, place.clone(), place);
    };
    let visit = |combined| look(&child, combined, &shot);
    look(older, false, &older.join("0.jpg"));
    visit(false);
    visit(true);
    visit(false);
    assert_eq!(app.get_nav_back_label(), "year");

    let combined = |to: &Path| {
        let target = memory.front.borrow_mut().history.go(false).unwrap();
        assert_eq!((target.folder.as_path(), target.photo.as_deref()), (parent, Some(to)));
        let (landed, _) = front_nav::State::defer_combined(&memory.front, parent, false);
        visit(false);
        assert!(!app.get_nav_forward_on(), "the old list stays until the replacement lands");
        landed();
        look(&child, true, to);
    };
    let reopen = |id, forward, from: &Path, to: &Path| {
        let labels = || (app.get_nav_back_label(), app.get_nav_forward_label());
        let before = labels();
        if forward { app.invoke_nav_forward(); } else { app.invoke_nav_back(); }
        let (target, trip) = next.take().unwrap();
        assert_eq!(target, to);
        memory.front.borrow_mut().resolved(id, trip);
        memory.front.borrow_mut().land(0, false); // an unrelated reread
        // Reopening the ordinary folder leaves the combined list visible while the worker reads it.
        look(&child, true, from);
        assert_eq!(labels(), before, "a tick before the landing cannot move history");
        memory.front.borrow_mut().land(id, false);
        look(&child, false, to);
    };
    combined(&shot);
    assert!(app.get_nav_forward_on(), "Back reached the combined visit");
    assert_eq!(app.get_nav_back_label(), "event");
    // Step to another photo in this visit. Both neighbours must still remember the original.
    let other = child.join("2.jpg");
    look(&child, true, &other);
    reopen(2, true, &other, &shot);
    assert!(!app.get_nav_forward_on(), "Forward reached the newest visit");
    combined(&other);
    reopen(4, false, &other, &shot);
    assert_eq!(app.get_nav_back_label(), "older");
    app.invoke_nav_back();
    assert_eq!(next.take().unwrap().0, older.join("0.jpg"));
}

/// BACK TO THE LIBRARY ON A FOLDER ABOVE THE PHOTO SHOWN STANDS AT THAT PHOTO (the owner's rule of 17 November 2026: a
/// photo on screen is the person's place). The Library on "2026", then the photo view of "event" (inside it) at a photo;
/// Back goes through "Show in library view" of "2026" as its title bar menu does it (`row-menu-library`, whose own rows,
/// `roll_open_above_tests.rs`, prove the Library then stands at the photo shown), and opens nothing. From a front page
/// (no photo shown) Back to that Library opens "2026" and shows its Library from the top, as a card's "Show all in
/// library" does (the chain keeps no place inside a Library).
///
/// FALSIFIER (folder_opening.rs `wire_nav`): drop the `!same && holds_photo` arm: Back opens "2026" (the Library from
/// its top).
#[test]
fn back_to_the_library_on_a_folder_above_the_photo_shown_stands_at_that_photo() {
    use front_nav::{look_at_window, photo_side, place_now};
    let app = crate::test_rig::boot_photo(1000., 700.);
    let memory = FolderMemory::new(&Settings::default(), "", 0);
    let year = std::env::temp_dir().join("2026");
    let event = year.join("event");
    let opened: Rc<RefCell<Vec<PathBuf>>> = Rc::default();
    wire_front(&app, &memory, {
        let o = opened.clone();
        Rc::new(move |path, _| o.borrow_mut().push(path))
    });
    let shown_in_library: Rc<RefCell<Vec<String>>> = Rc::default();
    app.on_row_menu_library({
        let s = shown_in_library.clone();
        move |path| s.borrow_mut().push(path.to_string())
    });
    let look = |open: &Path, library: &Path, photo: Option<&Path>| {
        look_at_window(&app, &memory.front, false, place_now(&app, Some(open), Some(library), false, photo), photo_side(&app, Some(open), Some(library), false, photo));
    };
    for front_page in [false, true] {
        memory.front.borrow_mut().clear();
        opened.borrow_mut().clear();
        shown_in_library.borrow_mut().clear();
        // The Library on "2026" while "event" is the open folder.
        memory.land(&event, !front_page, front_page, None);
        publish_landing(&app, &event, front_page);
        app.set_empty_state(front_page);
        if !app.get_library_mounted() { app.invoke_toolbar_action("library".into(), 0., 0.); }
        look(&event, &year, None);
        // The photo view of "event" (or its front page): a new place.
        app.invoke_toolbar_action("photo-view".into(), 0., 0.);
        assert!(!app.get_library_mounted());
        look(&event, &event, (!front_page).then(|| event.join("3.jpg")).as_deref());
        assert_eq!(app.get_nav_back_label(), "2026");
        app.invoke_nav_back();
        if front_page {
            assert_eq!(*opened.borrow(), vec![year.clone()], "from a front page: \"2026\" opened, its Library from the top");
            assert!(shown_in_library.borrow().is_empty());
        } else {
            assert!(opened.borrow().is_empty(), "a photo shown: nothing opened ({:?})", opened.borrow());
            assert_eq!(*shown_in_library.borrow(), vec![year.to_string_lossy().into_owned()], "a photo shown: \"Show in library view\" of \"2026\"");
        }
    }
}

/// BACK RETURNS THE PLACE AS IT WAS, NEVER WHAT LIES UNDER THE LIBRARY (Codex review 138, finding 1). A photo of "event"
/// ("1.jpg"), the Library on "event", another photo of the same folder opened from the Library ("5.jpg"); Back (the
/// Library), Back: "1.jpg" is opened (the history's own open, the Library still shown while it is on its way) and the
/// photo view shown once it has landed; the chain keeps "1.jpg". And a front page under the Library at another scroll
/// place than the one Back goes to: the switch's Photo half, the page put back at the place's scroll.
///
/// FALSIFIER (folder_opening.rs `wire_nav`): the photo side's arm as it was, `View::Front | View::Photo if same &&
/// mounted` showing the photo view (Back shows "5.jpg", which lies under the Library, and the chain's place takes it;
/// the front page keeps its scroll).
#[test]
fn back_returns_the_photo_first_seen_and_the_front_pages_scroll_not_what_lies_under_the_library() {
    use front_nav::{look_at_window, photo_side, place_now, Next, Place};
    let app = crate::test_rig::boot_photo(1000., 700.);
    let memory = FolderMemory::new(&Settings::default(), "", 0);
    let year = std::env::temp_dir().join("2026");
    let event = year.join("event");
    let shot = |n: &str| event.join(n);
    let next = Rc::new(RefCell::new(None));
    wire_front(&app, &memory, {
        let next = next.clone();
        Rc::new(move |path, trip| *next.borrow_mut() = Some((path, trip)))
    });
    let look = |open: &Path, photo: Option<&Path>| {
        look_at_window(&app, &memory.front, false, place_now(&app, Some(open), Some(open), false, photo), photo_side(&app, Some(open), Some(open), false, photo))
    };
    let land = |dir: &Path, front_page: bool, id: u64, trip: Option<front_nav::Trip>| {
        memory.front.borrow_mut().resolved(id, trip.unwrap_or_default());
        memory.front.borrow_mut().land(id, front_page);
        memory.land(dir, !front_page, front_page, None);
        publish_landing(&app, dir, front_page);
        app.set_empty_state(front_page);
    };
    land(&event, false, 1, None);
    look(&event, Some(&shot("1.jpg")));
    app.invoke_toolbar_action("library".into(), 0., 0.);
    look(&event, Some(&shot("1.jpg")));
    // A photo of the same folder opened from the Library: the photo view at "5.jpg", a new place.
    app.invoke_toolbar_action("photo-view".into(), 0., 0.);
    look(&event, Some(&shot("5.jpg")));
    app.invoke_nav_back();
    assert!(next.borrow().is_none() && app.get_library_mounted(), "Back: the Library");
    look(&event, Some(&shot("5.jpg")));
    app.invoke_nav_back();
    let (target, trip) = next.take().expect("Back opens the photo first seen");
    assert_eq!(target, shot("1.jpg"), "Back opens the photo first seen, not the one under the Library");
    assert!(app.get_library_mounted(), "the Library stays shown while the open is on its way");
    land(&event, false, 2, trip);
    assert_eq!(look(&event, Some(&shot("5.jpg"))), Some(Next::PhotoView), "landed: the photo view is shown");
    app.invoke_toolbar_action("photo-view".into(), 0., 0.);
    look(&event, Some(&shot("1.jpg")));
    let here = memory.front.borrow().history.here().cloned();
    assert_eq!(here, Some(Place::photo(&event, Some(&shot("1.jpg")))), "the chain keeps the photo first seen");
    assert!(!app.get_nav_back_on() && app.get_nav_forward_on());
    // A front page under the Library at another scroll place than the one Back goes to.
    memory.front.borrow_mut().clear();
    land(&year, true, 3, None);
    app.set_front_scroll_y(-41.75);
    look(&year, None);
    app.invoke_toolbar_action("library".into(), 0., 0.);
    look(&year, None);
    app.invoke_toolbar_action("photo-view".into(), 0., 0.);
    look(&year, None);
    app.set_front_scroll_y(-300.0);
    look(&year, None);
    app.invoke_toolbar_action("library".into(), 0., 0.);
    look(&year, None);
    app.invoke_nav_back();
    look(&year, None);
    app.invoke_nav_back();
    look(&year, None);
    let _ = memory.front.borrow_mut().take_restored_scroll();
    app.invoke_nav_back();
    assert!(next.borrow().is_none() && !app.get_library_mounted(), "the page under the Library is the place: the switch's Photo half");
    assert_eq!(memory.front.borrow_mut().take_restored_scroll(), Some(41.75), "the page is put back at the place's scroll");
}

/// BACK TO A PLACE WHOSE FOLDER IS GONE OPENS IT, AND THE NEXT BACK GOES ON (the owner, 3 December 2026, message 780:
/// "Back opens that place, shows that the folder is gone, and you press Back again"). Real folders: the front page of
/// "2026", a card into "Event 03" (a folder of folders: its own front page), then the photos of "Other". "Event 03" is
/// deleted. Back: "Event 03" is opened all the same (the open worker's own target, `front_nav::open_target`), its
/// listing fails (the open then shows the empty view "Couldn't read this folder"), and the place stays in the chain
/// with Back and Forward both lit. Back: the front page of "2026", at its scroll place. Forward: "Event 03" opened
/// again. Outside history, a missing file or folder still fails to open.
///
/// FALSIFIER (front_nav.rs `open_target`): `resolve_existing_target` alone, without the gone place's fallback (Back
/// finds no target: the open is dropped and nothing shows).
#[test]
fn back_to_a_place_whose_folder_is_gone_opens_it_and_the_next_back_goes_on() {
    use front_nav::{look_at_window, open_target, photo_side, place_now, Place, Trip};
    let app = crate::test_rig::boot_photo(1000., 700.);
    let memory = FolderMemory::new(&Settings::default(), "", 0);
    let base = std::env::temp_dir().join(format!("falcon-fix140a2-{}", std::process::id()));
    let year = base.join("2026");
    let event = year.join("Event 03");
    let other = year.join("Other");
    for dir in [&event.join("a"), &other] { std::fs::create_dir_all(dir).unwrap(); }
    let next = Rc::new(RefCell::new(None));
    wire_front(&app, &memory, {
        let next = next.clone();
        Rc::new(move |path, trip| *next.borrow_mut() = Some((path, trip)))
    });
    let look = |open: &Path, photo: Option<&Path>| {
        look_at_window(&app, &memory.front, false, place_now(&app, Some(open), Some(open), false, photo), photo_side(&app, Some(open), Some(open), false, photo));
    };
    let land = |dir: &Path, front_page: bool, id: u64, trip: Option<Trip>| {
        memory.front.borrow_mut().resolved(id, trip.unwrap_or_default());
        memory.front.borrow_mut().land(id, front_page);
        memory.land(dir, !front_page, front_page, None);
        publish_landing(&app, dir, front_page);
        app.set_empty_state(true);
    };
    // The open's listing, on a thread of its own as the open's scan worker runs it.
    let listing_fails = |dir: PathBuf| std::thread::spawn(move || falcon_decode::FolderCatalogue::read(&dir, || false).is_err()).join().unwrap();
    land(&year, true, 1, None);
    app.set_front_scroll_y(-41.75);
    look(&year, None);
    app.invoke_front_enter(event.to_string_lossy().as_ref().into(), 41.75);
    let (target, trip) = next.take().unwrap();
    land(&target, true, 2, trip);
    look(&event, None);
    land(&other, false, 3, None);
    look(&other, Some(&other.join("1.jpg")));
    // "Event 03" is deleted while the person is in "Other".
    std::fs::remove_dir_all(&event).unwrap();
    // Back: "Event 03" opened all the same.
    app.invoke_nav_back();
    let (target, mut trip) = next.take().expect("Back opens the gone place");
    assert_eq!(target, event);
    let resolved = open_target(&target, trip.as_mut());
    assert_eq!(resolved.as_ref().ok(), Some(&(std::path::absolute(&event).unwrap(), None)), "Back opens the gone folder all the same: {resolved:?}");
    assert!(listing_fails(event.clone()), "its listing fails: the open shows the view of a folder that cannot be read");
    land(&event, false, 4, trip);
    look(&event, None);
    assert_eq!(memory.front.borrow().history.here(), Some(&Place::photo(&event, None)), "the place stays in the chain");
    assert!(app.get_nav_back_on() && app.get_nav_forward_on(), "Back and Forward both lit");
    assert_eq!(app.get_nav_back_label(), "2026", "the next Back goes on to the place before it");
    // Back: the front page of "2026", at its scroll place.
    app.invoke_nav_back();
    let (target, trip) = next.take().expect("Back opens \"2026\"");
    assert_eq!(target, year);
    land(&year, true, 5, trip);
    assert_eq!(memory.front.borrow_mut().take_restored_scroll(), Some(41.75));
    look(&year, None);
    assert!(!app.get_nav_back_on() && app.get_nav_forward_on());
    // Forward: "Event 03" opened again.
    app.invoke_nav_forward();
    let (target, mut trip) = next.take().expect("Forward opens the gone place");
    assert_eq!(target, event);
    assert!(open_target(&target, trip.as_mut()).is_ok(), "Forward opens the gone folder all the same");
    assert!(open_target(&other.join("9.jpg"), None).is_err(), "a direct open never substitutes the parent folder");
    assert!(open_target(&event, None).is_err(), "an ordinary open of the gone folder is as before");
    std::fs::remove_dir_all(&base).unwrap();
}

/// BACK TO A LIBRARY PLACE WHOSE FOLDER IS GONE OPENS IT, AND THE NEXT BACK GOES ON (Codex review 141, finding 3; the
/// owner's message 780: "Back opens that place, shows that the folder is gone, and you press Back again"). Real
/// folders: the front page of "2026"; its card's "Show all in library" on "Event 03"; "Show in library view" of "Other"
/// in the title bar's menu. "Event 03" is deleted. Back: the Library way opens "Event 03" with its place's trip, so
/// the open worker's own target (`front_nav::open_target`) is that folder all the same; its listing fails (the
/// Library on it stays empty, as on a drive that is not there), and the chain stands on that place with Back and
/// Forward both lit. Back again: "2026". Forward: "Event 03" opened again the same way. An ordinary "Show in library
/// view" afterwards carries no trip (the press's trip never lingers).
///
/// FALSIFIER (folder_opening.rs `wire_front`'s `onto`): the open without its trip (`open(target, None)`): Back finds no
/// target, nothing opens, and every press tries the same place again.
#[test]
fn back_to_a_library_place_whose_folder_is_gone_opens_it_and_the_next_back_goes_on() {
    use front_nav::{look_at_window, open_target, photo_side, place_now, Place, Trip};
    let app = crate::test_rig::boot_photo(1000., 700.);
    let memory = FolderMemory::new(&Settings::default(), "", 0);
    let base = std::env::temp_dir().join(format!("falcon-fix140a3-{}", std::process::id()));
    let year = base.join("2026");
    let event = year.join("Event 03");
    let other = year.join("Other");
    for dir in [&event, &other] { std::fs::create_dir_all(dir).unwrap(); }
    let next = Rc::new(RefCell::new(None));
    wire_front(&app, &memory, {
        let next = next.clone();
        Rc::new(move |path, trip| *next.borrow_mut() = Some((path, trip)))
    });
    let look = |open: &Path| {
        look_at_window(&app, &memory.front, false, place_now(&app, Some(open), Some(open), false, None), photo_side(&app, Some(open), Some(open), false, None));
    };
    let land = |dir: &Path, front_page: bool, id: u64, trip: Option<Trip>| {
        memory.front.borrow_mut().resolved(id, trip.unwrap_or_default());
        memory.front.borrow_mut().land(id, front_page);
        memory.land(dir, !front_page, front_page, None);
        publish_landing(&app, dir, front_page);
        app.set_empty_state(true);
    };
    let here = || memory.front.borrow().history.here().cloned();
    let listing_fails = |dir: PathBuf| std::thread::spawn(move || falcon_decode::FolderCatalogue::read(&dir, || false).is_err()).join().unwrap();
    land(&year, true, 1, None);
    look(&year);
    // A card's "Show all in library": the Library on "Event 03".
    app.invoke_front_library(event.to_string_lossy().as_ref().into());
    let (target, trip) = next.take().expect("the card opens \"Event 03\"");
    assert!(target == event && trip.is_none(), "an ordinary Library open carries no trip");
    land(&event, false, 2, None);
    assert!(app.get_library_mounted());
    look(&event);
    assert_eq!(here(), Some(Place::library(&event, false, 0)));
    // "Show in library view" of "Other" in the title bar's menu: the Library on "Other".
    app.invoke_row_menu_library(other.to_string_lossy().as_ref().into());
    let (target, _) = next.take().expect("the menu opens \"Other\"");
    assert_eq!(target, other);
    land(&other, false, 3, None);
    look(&other);
    assert_eq!(here(), Some(Place::library(&other, false, 0)));
    // "Event 03" is deleted while the person is in "Other".
    std::fs::remove_dir_all(&event).unwrap();
    // Back: "Event 03" opened all the same, in the Library.
    app.invoke_nav_back();
    let (target, mut trip) = next.take().expect("Back opens the gone Library place");
    assert_eq!(target, event);
    assert!(trip.as_ref().is_some_and(|t| t.folder.as_deref() == Some(event.as_path()) && !t.photo_view),
        "the Library way carries its place's trip, never the photo view after it");
    let resolved = open_target(&target, trip.as_mut());
    assert_eq!(resolved.as_ref().ok(), Some(&(std::path::absolute(&event).unwrap(), None)), "Back opens the gone folder all the same: {resolved:?}");
    assert!(listing_fails(event.clone()), "its listing fails: the Library on it stays empty");
    land(&event, false, 4, trip);
    assert!(app.get_library_mounted(), "the Library stays shown");
    look(&event);
    assert_eq!(here(), Some(Place::library(&event, false, 0)), "the chain stands on the gone place");
    assert!(app.get_nav_back_on() && app.get_nav_forward_on(), "Back and Forward both lit");
    assert_eq!(app.get_nav_back_label(), "2026", "the next Back goes on to the place before it");
    // Back again: "2026".
    app.invoke_nav_back();
    let (target, trip) = next.take().expect("Back opens \"2026\"");
    assert_eq!(target, year);
    land(&year, true, 5, trip);
    app.invoke_toolbar_action("photo-view".into(), 0., 0.);
    look(&year);
    assert_eq!(here().map(|p| p.view), Some(front_nav::View::Front));
    assert!(!app.get_nav_back_on() && app.get_nav_forward_on());
    // Forward: "Event 03" opened again the same way.
    app.invoke_nav_forward();
    let (target, mut trip) = next.take().expect("Forward opens the gone Library place");
    assert_eq!(target, event);
    assert!(open_target(&target, trip.as_mut()).is_ok(), "Forward opens the gone folder all the same");
    // The press's trip never lingers: an ordinary "Show in library view" carries none.
    app.invoke_row_menu_library(other.to_string_lossy().as_ref().into());
    assert!(next.take().is_some_and(|(_, trip)| trip.is_none()), "an ordinary open after it carries no trip");
    std::fs::remove_dir_all(&base).unwrap();
}
