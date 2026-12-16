//! Tests of `delete_bin.rs`, mounted from it as `tests`: deleting at once and recovering.
use super::*;

#[cfg(test)]
mod at_once_tests {
    use super::*;
    use falcon_decode::SrcKind;

    fn photo(name: &str) -> Shot {
        Shot { id: 0, name: name.into(), raw: None, jpg: Some(PathBuf::from(format!("{name}.JPG"))), has_raw: false, has_jpg: true, kind: SrcKind::Jpeg, cloud_placeholder: false, sniffed: None }
    }

    fn pair(name: &str) -> Shot {
        Shot { raw: Some(PathBuf::from(format!("{name}.CR3"))), has_raw: true, ..photo(name) }
    }

    /// R21: exactly a fixed disk goes at once. Every other answer asks, and so does every other kind of
    /// path, with no call made. The probe is asked about the drive's root, trailing backslash included.
    ///
    /// FALSIFIER (L28): treat type 2 (`DRIVE_REMOVABLE`) as at once: its row. Treat `Prefix::UNC` as a drive,
    /// or call the probe with no prefix: the rows that read `asked`. Drop the trailing backslash: the root.
    #[cfg(windows)]
    #[test]
    fn delete_asks_table() {
        let asked: RefCell<Vec<String>> = RefCell::new(Vec::new());
        let ask = |dir: &str, kind: u32| {
            asked.borrow_mut().clear();
            delete_asks_with(Path::new(dir), |root| {
                asked.borrow_mut().push(root.to_string());
                kind
            })
        };
        for (kind, what, asks) in [
            (0, "unknown", true),
            (1, "no root directory", true),
            (2, "removable: SD cards and ordinary sticks", true),
            (3, "fixed: internal drives, portable SSDs", false),
            (4, "remote", true),
            (5, "optical", true),
            (6, "RAM disk", true),
            (77, "an answer nobody documented", true),
        ] {
            for dir in [r"X:\shoot\day one", r"\\?\X:\shoot"] {
                assert_eq!(ask(dir, kind), asks, "{what} at {dir}");
                assert_eq!(*asked.borrow(), [r"X:\".to_string()], "{what} at {dir}: the drive's root, and only once");
            }
        }
        assert!(!ask(r"c:\lower\case", 3));
        assert_eq!(*asked.borrow(), [r"C:\".to_string()], "the path's own reading of the letter: a drive has no case");
        for dir in [r"\\nas\share\shoot", r"\\?\UNC\nas\share\shoot", r"\\.\COM1", "relative\\shoot", ""] {
            assert!(ask(dir, 3), "{dir:?} asks, even with a probe that would say fixed");
            assert!(asked.borrow().is_empty(), "{dir:?} makes no call");
        }
    }

    /// The real question, once. Your temp folder's drive answers without any file being touched, and a
    /// letter nothing is mounted on asks.
    ///
    /// FALSIFIER (L28): `drive_type_of` passes the root without its terminator, or a wrong encoding: the
    /// call fails, answers 1, and the first assertion reds.
    #[cfg(windows)]
    #[test]
    fn the_real_question_answers_for_the_drive_and_asks_on_a_letter_with_nothing_there() {
        let temp = std::env::temp_dir();
        let root = drive_root(&temp).expect("the temp folder has a drive letter");
        assert_ne!(drive_type_of(&root), 1, "{root}: the call found the drive");
        assert_eq!(delete_asks(&temp), drive_type_of(&root) != DRIVE_FIXED, "the same question");
        if let Some(letter) = ('A'..='Z').rev().find(|l| drive_type_of(&format!(r"{l}:\")) == 1) {
            assert!(delete_asks(Path::new(&format!(r"{letter}:\shoot"))), "nothing is at {letter}:");
        }
    }

    /// R21, R24, R26: the route. The drive's rule first. On a fixed disk, a cloud-only photo asks and the
    /// rest go at once, read live from the file and not from the list's flag, because a photo downloaded a
    /// minute ago goes at once. One cloud-only file makes the whole photo cloud-only, since a pair goes
    /// together. The Mac has no for-good route at all, whatever the drive or the cloud.
    ///
    /// FALSIFIER (L28): read `shot.cloud_placeholder` instead of the probe: the two "stale flag" rows. Read
    /// only the JPEG: the pair row. `HAS_FOR_GOOD_ROUTE`'s gate gone: the Mac rows. The drive's answer second:
    /// the row whose probe panics.
    #[test]
    fn a_cloud_only_photo_asks_and_one_already_downloaded_goes_at_once() {
        let (ant, bee, cat) = (photo("ANT"), pair("BEE"), photo("CAT"));
        let bee_raw_in_cloud = |f: &Path| f == Path::new("BEE.CR3");
        let route = |targets: &[&Shot]| delete_route_on(true, false, targets, bee_raw_in_cloud);
        assert_eq!(route(&[&ant]), DeleteRoute::Bin { asks: false }, "ANT is on this PC, so at once");
        assert!(!route(&[&ant]).asks());
        let only_bee = DeleteRoute::CloudOnly(vec!["BEE".to_string()]);
        assert_eq!(route(&[&bee]), only_bee, "BEE's RAW is only in the cloud, and BEE is one photo");
        assert!(only_bee.asks());
        assert_eq!(route(&[&ant, &bee, &cat]), only_bee, "a selection names only those");
        assert!(only_bee.goes_for_good(&bee) && !only_bee.goes_for_good(&ant) && !only_bee.goes_for_good(&cat));
        // The list's flag is what was true when it was read. The file is what's true now.
        let stale_downloaded = Shot { cloud_placeholder: true, ..ant.clone() };
        assert_eq!(route(&[&stale_downloaded]), DeleteRoute::Bin { asks: false }, "stale flag: it has been downloaded since");
        let stale_evicted = Shot { cloud_placeholder: false, ..bee.clone() };
        assert_eq!(route(&[&stale_evicted]), only_bee, "stale flag: it has been freed up since");
        // A drive that asks is the drive's reason, and reads no file.
        let never = |_: &Path| -> bool { panic!("no attribute read on a drive that asks anyway") };
        assert_eq!(delete_route_on(true, true, &[&ant, &bee], never), DeleteRoute::NoBin);
        assert!(DeleteRoute::NoBin.asks() && DeleteRoute::NoBin.goes_for_good(&ant) && DeleteRoute::NoBin.goes_for_good(&bee));
        // The Mac: a dialog only for a network volume, and neither ever goes for good.
        let mac_local = delete_route_on(false, false, &[&ant, &bee], never);
        assert_eq!(mac_local, DeleteRoute::Bin { asks: false });
        let mac_network = delete_route_on(false, true, &[&ant, &bee], never);
        assert_eq!(mac_network, DeleteRoute::Bin { asks: true });
        assert!(mac_network.asks() && !mac_network.goes_for_good(&bee), "it asks, and still goes to the Trash");
        assert_eq!(HAS_FOR_GOOD_ROUTE, !cfg!(target_os = "macos"));
    }

    /// R25 (owner chose B): at once when the photo on screen is in the selection, the dialog when it isn't,
    /// or when anything about it asks.
    ///
    /// FALSIFIER (L28): drop `targets.contains(&on_screen)`: the second row. Drop `!route.asks()`: the
    /// no-bin and cloud rows.
    #[test]
    fn a_selection_goes_at_once_only_with_the_photo_on_screen_in_it() {
        let (ant, bee, cat, dog) = (0, 1, 2, 3);
        let selected = [ant, bee, cat];
        let bin = DeleteRoute::Bin { asks: false };
        assert!(selection_goes_at_once(&bin, &selected, bee), "on BEE, and BEE is in it");
        assert!(!selection_goes_at_once(&bin, &selected, dog), "on DOG: three others would go and DOG would stay");
        assert!(!selection_goes_at_once(&DeleteRoute::NoBin, &selected, bee), "no bin: it says so first");
        assert!(!selection_goes_at_once(&DeleteRoute::CloudOnly(vec!["ANT".into()]), &selected, bee), "cloud-only: it says so first");
        assert!(!selection_goes_at_once(&DeleteRoute::Bin { asks: true }, &selected, bee), "a Mac's network volume keeps the dialog");
    }

    /// R27: a menu row's ellipsis. A menu reads no disk, so it has the list's flag; the press reads the file.
    ///
    /// FALSIFIER (L28): the cloud term loses `HAS_FOR_GOOD_ROUTE`: the Mac's own build reds. Either term goes:
    /// the row naming it.
    #[test]
    fn a_delete_row_promises_a_dialog_only_where_one_opens() {
        assert!(!delete_label_asks(false, false), "a fixed disk, a photo on it");
        assert!(delete_label_asks(true, false), "a card");
        assert_eq!(delete_label_asks(false, true), HAS_FOR_GOOD_ROUTE, "a cloud-only photo, where that has a dialog");
    }

    /// R6: the same answer the cull keys read. A stand-in names the photo it stands in for, so it passes.
    ///
    /// FALSIFIER (L28): `photo_not_on_stage` compares nothing, or answers `true` for "nothing shown": a row.
    #[test]
    fn a_photo_is_on_stage_when_it_is_what_shows() {
        assert!(!photo_not_on_stage(Some(4), 4));
        assert!(photo_not_on_stage(Some(3), 4), "the deleted photo's frame is still up");
        assert!(photo_not_on_stage(None, 4), "nothing is up");
    }

    /// The pair label. A photo with no format word keeps its name, because nothing false is said.
    ///
    /// FALSIFIER (L28): the label on a single file, or no space before the bracket: a row.
    #[test]
    fn a_pair_says_it_is_a_pair() {
        assert_eq!(photo_subject(&pair("IMG_1234")), "IMG_1234 [RAW+JPG]");
        assert_eq!(photo_subject(&Shot { kind: SrcKind::Heic, ..pair("IMG_2") }), "IMG_2 [RAW+HEIC]");
        assert_eq!(photo_subject(&photo("IMG_1234")), "IMG_1234");
        assert_eq!(photo_subject(&Shot { jpg: None, has_jpg: false, ..pair("IMG_3") }), "IMG_3", "RAW alone isn't a pair");
    }

    /// R22: the re-stat is what's reported, on every path. A remove that said yes while the file is still
    /// there isn't gone, and a remove that said no while the file has left is. Only a definite `NotFound`
    /// counts, through `still_present`, as for the bin. A file another program already removed doesn't stop
    /// the rest of the photo.
    ///
    /// FALSIFIER (L28): count the attempts instead of `reconcile_recycled`: the first two rows. Stop on
    /// `NotFound`: the third. Remove a file after the failure: the order row.
    #[test]
    fn the_re_stat_decides_what_went_for_good() {
        let files = [PathBuf::from("IMG_7.CR3"), PathBuf::from("IMG_7.CR3.xmp"), PathBuf::from("IMG_7.JPG")];
        let (ok, fail, gone, why) = delete_photo_for_good_with(&files, |_| Ok(()), |_| true);
        assert_eq!((ok, fail, gone.len(), why.as_str()), (0, 3, 0, ""), "it said yes, and they're all still there");
        let (ok, fail, gone, why) = delete_photo_for_good_with(&files, |_| Err(std::io::Error::other("refused")), |_| false);
        assert_eq!((ok, fail, gone.len()), (3, 0, 3), "it said no, and they've gone: another program");
        assert!(why.contains("IMG_7.CR3") && why.contains("refused"), "the log still hears it: {why}");
        let removed = RefCell::new(Vec::new());
        let (ok, fail, _, why) = delete_photo_for_good_with(&files, |p| {
            removed.borrow_mut().push(p.to_path_buf());
            if p == Path::new("IMG_7.CR3") { Err(std::io::ErrorKind::NotFound.into()) } else { Ok(()) }
        }, |_| false);
        assert_eq!((ok, fail, why.as_str()), (3, 0, ""), "already gone is what was wanted");
        assert_eq!(removed.borrow().len(), 3, "and the rest of the photo goes on");
        removed.borrow_mut().clear();
        let _ = delete_photo_for_good_with(&files, |p| {
            removed.borrow_mut().push(p.to_path_buf());
            if p == Path::new("IMG_7.CR3.xmp") { Err(std::io::Error::other("locked")) } else { Ok(()) }
        }, |p| p != Path::new("IMG_7.CR3"));
        assert_eq!(*removed.borrow(), files[..2], "it stops at the first failure, in the order given: RAW, its side file, then the JPEG");
    }

    /// What an Undo move says it brought back, by photo. A pair is one photo with its label, and half a pair
    /// moved isn't the pair. Several photos are counted, whatever their files. A file that's no photo on the
    /// list names nothing.
    ///
    /// FALSIFIER (L28): count files: the plural row. Always use the pair's label: the half row. Name the first of
    /// several: the plural row.
    #[test]
    fn an_undo_move_names_the_photos_it_brought_back() {
        let shot = |name: &str, pair: bool| Shot {
            id: 0, name: name.into(), raw: pair.then(|| PathBuf::from(format!("{name}.CR3"))), jpg: Some(PathBuf::from(format!("{name}.JPG"))),
            has_raw: pair, has_jpg: true, kind: falcon_decode::SrcKind::Jpeg, cloud_placeholder: false, sniffed: None,
        };
        let list = [shot("ANT", false), shot("BEE", true), shot("CAT", true)];
        let moved = |files: &[&str]| files.iter().map(|f| (PathBuf::from(f), PathBuf::from("Rejected").join(f))).collect::<Vec<_>>();
        assert_eq!(moved_subject(&list, &moved(&["ANT.JPG"])), "ANT");
        assert_eq!(moved_subject(&list, &moved(&["BEE.CR3", "BEE.xmp", "BEE.JPG", "BEE.JPG.xmp"])), photo_subject(&list[1]), "the pair, side files aside");
        assert_eq!(moved_subject(&list, &moved(&["BEE.CR3"])), "BEE", "half of it");
        assert_eq!(moved_subject(&list, &moved(&["ANT.JPG", "BEE.CR3", "BEE.JPG", "CAT.CR3"])), deleted_subject("", 3), "three photos, not four files");
        assert_eq!(moved_subject(&list, &moved(&["GONE.JPG"])), "");
    }

    /// R23: Empty ./Rejected on a drive with no bin: it deletes the files, leaves a folder inside alone, keeps
    /// what refuses, and says so. On generated files.
    ///
    /// FALSIFIER (L28): `empty_rejected_for_good` calls the bin: a generated file reaches the real bin, and
    /// this row can't tell, which is why the wiring row below pins the call. `rejected_files_to_empty` takes
    /// folders too: `sub` goes. Stops at the first failure: `DOG` stays. Counts attempts: the partial words.
    #[cfg(windows)]
    #[test]
    fn empty_rejected_for_good_takes_the_files_and_keeps_what_refuses() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = std::env::temp_dir().join(format!("falcon_empty_for_good_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let rejected = dir.join("Rejected");
        std::fs::create_dir_all(rejected.join("sub")).unwrap();
        for name in ["ANT.JPG", "BEE.JPG", "DOG.JPG"] {
            std::fs::write(rejected.join(name), b"generated").unwrap();
        }
        std::fs::write(rejected.join("sub").join("kept.txt"), b"generated").unwrap();
        let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(rejected.join("BEE.JPG")).unwrap();
        let (ok, fail, msg) = empty_rejected_for_good(&dir);
        assert_eq!((ok, fail, msg.as_str()), (2, 1, "Deleted 2 of 3 files from ./Rejected for good. 1 is still there."));
        assert!(rejected.join("BEE.JPG").is_file() && !rejected.join("ANT.JPG").exists() && !rejected.join("DOG.JPG").exists());
        let (ok, fail, msg) = empty_rejected_for_good(&dir);
        assert_eq!((ok, fail, msg.as_str()), (0, 1, "Couldn't empty ./Rejected — the files are still there"));
        drop(held);
        let (ok, fail, msg) = empty_rejected_for_good(&dir);
        assert_eq!((ok, fail, msg.as_str()), (1, 0, "Deleted 1 file from ./Rejected for good."));
        assert!(rejected.join("sub").join("kept.txt").is_file(), "a folder inside is left alone");
        assert_eq!(empty_rejected_for_good(&dir).2, "./Rejected is already empty.");
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(empty_rejected_for_good(&dir).2, "Nothing to empty — no ./Rejected folder.");
    }

    /// R23, R28: the Empty dialog says what the call does. The bin's words are unchanged, and true.
    ///
    /// FALSIFIER (L28): `empty_words` reads its argument the wrong way round, or a sentence changes: a row.
    #[cfg(windows)]
    #[test]
    fn the_empty_dialog_says_what_the_call_does() {
        let (title, body, confirm) = empty_words(true, 8);
        assert_eq!(title, "files in ./Rejected → gone for good");
        assert_eq!(body, "Deletes every file in ./Rejected for good. This drive has no Recycle Bin, so they can't be brought back. Photos NOT yet moved to ./Rejected are untouched.");
        assert_eq!(confirm, "Delete for good");
        assert_eq!(empty_words(true, 1).0, "file in ./Rejected → gone for good");
        let (title, body, confirm) = empty_words(false, 8);
        assert_eq!(title, "files in ./Rejected → Recycle Bin");
        assert!(body.starts_with("Sends every file currently in ./Rejected to the OS Recycle Bin"), "{body}");
        assert_eq!(confirm, "Empty to Bin");
    }

    /// R22, R24, R28: what a dialog says, for one photo and for several, by the route. The approved words are
    /// here word for word (`QUESTIONS.md`, second set, question 6). The plan's "no Recycle Bin in for-good
    /// text" can't mean the approved "This drive has no Recycle Bin", so the row reads what it's for: none
    /// promises the bin, or a way back. The bin's own dialog stays, and is true there.
    ///
    /// FALSIFIER (L28): `one_delete_words` or `bulk_delete_words` gives a route another's words: its row. A
    /// sentence changes: its row. `cloud.len() >= shots` always true or always false: the mixed row, the
    /// whole-selection row.
    #[cfg(windows)]
    #[test]
    fn the_words_say_what_the_route_does() {
        let (double, solo) = (pair("IMG_1234"), photo("IMG_1234"));
        let one = |route: &DeleteRoute, shot: &Shot, sidecars: usize| {
            let w = crate::one_delete_words(route, shot, sidecars);
            (w.title, w.body, w.confirm)
        };
        let s = |t: &str| t.to_string();
        // The card or stick dialog.
        assert_eq!(one(&DeleteRoute::NoBin, &double, 0), (s("Delete photo for good?"), s("IMG_1234 [RAW+JPG]. This drive has no Recycle Bin, so it can't be brought back."), s("Delete for good")));
        assert_eq!(one(&DeleteRoute::NoBin, &solo, 0).1, "IMG_1234. This drive has no Recycle Bin, so it can't be brought back.");
        assert_eq!(one(&DeleteRoute::NoBin, &solo, 1).1, "IMG_1234. This drive has no Recycle Bin, so it can't be brought back. (its XMP sidecar goes too)");
        // The cloud-only dialog.
        let cloud = DeleteRoute::CloudOnly(vec![s("IMG_1234")]);
        assert_eq!(one(&cloud, &solo, 0), (
            s("Delete photo from OneDrive?"),
            s("IMG_1234 is only in OneDrive. Deleting it removes it from OneDrive, and Falcon can't bring it back. OneDrive keeps it in its online recycle bin for a while."),
            s("Delete from OneDrive"),
        ));
        // The bin's, for a selection of one that isn't the photo on screen, which is true of it.
        for asks in [false, true] {
            let (title, body, confirm) = one(&DeleteRoute::Bin { asks }, &double, 0);
            assert_eq!((title.as_str(), confirm.as_str()), ("Delete photo?", "Move to Recycle Bin"));
            assert_eq!(body, "IMG_1234 — RAW + image pair, both files go to the Recycle Bin");
        }
        let many = |route: &DeleteRoute, shots, files, sidecars| {
            let w = bulk_delete_words(route, shots, files, sidecars);
            (w.title, w.body, w.confirm)
        };
        assert_eq!(many(&DeleteRoute::NoBin, 5, 9, 0), (s("Delete 5 photos for good?"), s("5 selected photos, 9 files. This drive has no Recycle Bin, so they can't be brought back."), s("Delete for good")));
        assert_eq!(many(&DeleteRoute::NoBin, 5, 9, 2).1, "5 selected photos, 9 files (2 XMP sidecars go too). This drive has no Recycle Bin, so they can't be brought back.");
        let all_cloud = DeleteRoute::CloudOnly(vec![s("A"), s("B"), s("C")]);
        assert_eq!(many(&all_cloud, 3, 3, 0), (
            s("Delete 3 photos from OneDrive?"),
            s("3 selected photos are only in OneDrive. Deleting them removes them from OneDrive, and Falcon can't bring them back. OneDrive keeps them in its online recycle bin for a while."),
            s("Delete from OneDrive"),
        ));
        // R24's mixed selection, not shown to the owner yet: for correction when clicked.
        assert_eq!(many(&DeleteRoute::CloudOnly(vec![s("A"), s("B")]), 5, 5, 0), (
            s("Delete 5 photos?"),
            s("2 of 5 selected photos are only in OneDrive. Deleting them removes them from OneDrive, and Falcon can't bring them back. OneDrive keeps them in its online recycle bin for a while. The other 3 go to the Recycle Bin."),
            s("Delete"),
        ));
        assert_eq!(many(&DeleteRoute::CloudOnly(vec![s("A")]), 2, 2, 0).1,
            "1 of 2 selected photos is only in OneDrive. Deleting it removes it from OneDrive, and Falcon can't bring it back. OneDrive keeps it in its online recycle bin for a while. The other 1 goes to the Recycle Bin.");
        let (title, body, confirm) = many(&DeleteRoute::Bin { asks: false }, 5, 9, 0);
        assert_eq!(title, "Delete 5 photos?");
        assert!(body.contains("go to the Recycle Bin") && body.contains("Recoverable from there"), "true on this route: {body}");
        assert_eq!(confirm, "Move to Recycle Bin");
        // What the person mustn't be told on a route that can't come back.
        for (route, words) in [
            ("no bin", many(&DeleteRoute::NoBin, 5, 9, 2)),
            ("no bin, one", one(&DeleteRoute::NoBin, &double, 2)),
            ("cloud", many(&all_cloud, 3, 3, 2)),
            ("cloud, one", one(&cloud, &solo, 2)),
        ] {
            let all = format!("{} {} {}", words.0, words.1, words.2);
            for false_word in ["Recoverable", "recoverable", "go to the Recycle Bin", "goes to the Recycle Bin", "Move to Recycle Bin", "Recover restores"] {
                assert!(!all.contains(false_word), "{route}: {false_word:?} in {all:?}");
            }
        }
    }
}

#[cfg(test)]
mod recover_tests {
    use super::*;

    fn item(parent: &str, name: &str, t: i64) -> trash::TrashItem {
        trash::TrashItem {
            id: std::ffi::OsString::from(format!("{parent}\\{name}")),
            name: std::ffi::OsString::from(name),
            original_parent: PathBuf::from(parent),
            time_deleted: t,
        }
    }

    #[test]
    fn same_key_clear_toggle_semantics() {
        // ON: re-pressing the current rating clears; a different key sets normally.
        assert_eq!(same_key_clear_target(3, 3, true), 0, "★3 + press 3 → clear");
        assert_eq!(same_key_clear_target(3, 3, false), 3, "OFF: press 3 at ★3 → stays 3");
        assert_eq!(same_key_clear_target(2, 3, true), 2, "★3 + press 2 → set 2 (not a re-press)");
        assert_eq!(same_key_clear_target(5, 5, true), 0, "★5 + press 5 → clear");
        // 0 never toggles (already cleared; no "0" star), and a keypress at ★0 just sets.
        assert_eq!(same_key_clear_target(0, 0, true), 0);
        assert_eq!(same_key_clear_target(3, 0, true), 3, "★0 + press 3 → set 3");
    }

    #[test]
    fn norm_win_path_case_slash_trailing() {
        assert_eq!(norm_win_path(Path::new("C:/Users/ab/A.CR3")), "c:\\users\\ab\\a.cr3");
        assert_eq!(norm_win_path(Path::new("C:\\Users\\ab\\A.CR3")), "c:\\users\\ab\\a.cr3");
        assert_eq!(norm_win_path(Path::new("C:\\Photos\\")), "c:\\photos");
    }

    // ── v0.9.18 (macOS delete-recovery): the pure per-file restore fold + toast composition ──
    // Both compile + run on the Windows CI gate (pure logic, no objc / trash deps); the Mac recover fn
    // wires them, so a regression in the restore priority or the message wording fails here.

    #[test]
    fn mac_restore_outcome_maps_two_disk_facts() {
        use MacRestoreOutcome::*;
        assert_eq!(mac_restore_outcome(true, false), Restore, "Trash present, original free → rename back");
        assert_eq!(mac_restore_outcome(false, false), TrashGone, "Trash emptied → nothing to restore");
        assert_eq!(mac_restore_outcome(false, true), TrashGone, "a missing Trash entry dominates an occupied original");
        assert_eq!(mac_restore_outcome(true, true), Occupied, "a new file occupies the original → never overwrite");
    }

    // ── v0.9.19 (audit YELLOW fix): the atomic-refuse rename's pure errno classifier ──
    // Runs on the Windows CI gate too (pure `i32` in, enum out — no FFI); the real `renamex_np` call
    // site (`atomic_restore_rename`) is macOS-only and wires this mapping to the syscall's errno.

    #[test]
    fn map_renamex_errno_classifies_the_three_cases() {
        // Darwin's real <sys/errno.h> values (see map_renamex_errno's doc) — bare literals because
        // `libc` isn't linked on this (Windows) host, only on macOS.
        const EEXIST: i32 = 17;
        const EINVAL: i32 = 22;
        const ENOTSUP: i32 = 45;
        const ENOENT: i32 = 2;
        use RenamexFailure::*;
        assert_eq!(map_renamex_errno(EEXIST), Occupied, "RENAME_EXCL fired as designed — refuse, never overwrite");
        assert_eq!(map_renamex_errno(ENOTSUP), Unsupported, "filesystem lacks RENAME_EXCL → fall back to plain rename");
        assert_eq!(map_renamex_errno(EINVAL), Unsupported, "EINVAL is the other RENAME_EXCL-unsupported errno");
        assert_eq!(map_renamex_errno(ENOENT), Other(ENOENT), "any other errno is a genuine I/O fault, carried through");
    }

    #[test]
    fn mac_recover_message_composition() {
        // Full restore → the plain success line.
        assert_eq!(mac_recover_message("HWU_1", 2, 2, 0, &[]), "Recovered HWU_1");
        // Every file's Trash entry gone (the user emptied the Trash) → the honest missing-from-bin text.
        assert_eq!(mac_recover_message("HWU_1", 2, 0, 2, &[]), crate::platform::recover_missing_text("HWU_1"));
        // A collision names the occupying file (never overwritten).
        assert_eq!(
            mac_recover_message("HWU_1", 2, 1, 0, &["HWU_1.JPG".to_string()]),
            "Recovered 1/2 file(s) for HWU_1 — a file named HWU_1.JPG already exists"
        );
        // Any other partial (one restored, one gone, no collision) → see log.
        assert_eq!(mac_recover_message("HWU_1", 2, 1, 1, &[]), "Recovered 1/2 file(s) for HWU_1 — see log");
    }

    /// R10 (CS-47): under Windows' default "Hide extensions for known file types" a bin item's display
    /// name can drop the extension. The item's own `$R` file keeps it. So the item matches the file we
    /// sent, and comes back under its whole name, whichever way the name reads. Confirmed in use on the
    /// owner's laptop, not here: these items are synthetic.
    ///
    /// FALSIFIER (L28): `match_recycled_items` reads the items as they come: the first row finds nothing.
    /// It returns the original items: the restore row. Append whenever `name` has another extension
    /// or compare the case exactly: the rows after.
    /// R14: what the bin check reports, from one listing: the files the bin lacks, whatever else is in it.
    /// An item of the same name deleted before this delete isn't this file (F-P11 rule 3). A name that has
    /// lost its extension still counts as there (R10).
    ///
    /// FALSIFIER (L28): `missing_from_bin` returns what it found (drop the `!`): every row.
    /// It reads the name alone, or drops the time filter: the older item's row.
    #[test]
    fn the_bin_check_names_only_what_the_bin_lacks() {
        let item = |id: &str, name: &str, deleted: i64| trash::TrashItem {
            id: std::ffi::OsString::from(format!("C:\\$Recycle.Bin\\S-1-5-21\\{id}")),
            name: std::ffi::OsString::from(name),
            original_parent: PathBuf::from("C:\\Shoot"),
            time_deleted: deleted,
        };
        let sent = |name: &str| PathBuf::from(format!("C:\\Shoot\\{name}"));
        let bin = [item("$R1.CR3", "ANT.CR3", 1000), item("$R2.JPG", "ANT", 1000), item("$R3.JPG", "OTHER.JPG", 1000), item("$R4.JPG", "OLD.JPG", 10)];
        assert!(missing_from_bin(&bin, &[sent("ANT.CR3"), sent("ANT.JPG")], 1000).is_empty(), "both there, one with a hidden extension");
        assert_eq!(missing_from_bin(&bin, &[sent("ANT.CR3"), sent("BEE.JPG")], 1000), [sent("BEE.JPG")], "only what it lacks");
        assert_eq!(missing_from_bin(&bin, &[sent("OLD.JPG")], 1000), [sent("OLD.JPG")], "an older delete of the same name isn't this one");
        assert_eq!(missing_from_bin(&[], &[sent("ANT.CR3")], 1000), [sent("ANT.CR3")], "an empty bin");
        assert!(missing_from_bin(&bin, &[], 1000).is_empty(), "nothing asked");
    }

    // Windows only, like the bin check it serves: the ids and paths here are Windows ones, and on the Mac
    // a backslash is part of a file name, so the same strings split into different parts there.
    #[cfg(windows)]
    #[test]
    fn a_bin_item_with_a_hidden_extension_matches_and_comes_back_whole() {
        let bin_item = |id: &str, name: &str| trash::TrashItem {
            id: std::ffi::OsString::from(format!("C:\\$Recycle.Bin\\S-1-5-21\\{id}")),
            name: std::ffi::OsString::from(name),
            original_parent: PathBuf::from("C:\\Shoot"),
            time_deleted: 1000,
        };
        let sent = |name: &str| PathBuf::from(format!("C:\\Shoot\\{name}"));
        let found = |bin: &[trash::TrashItem], name: &str| -> Vec<std::ffi::OsString> {
            match_recycled_items(bin, &[sent(name)], 999).into_iter().map(|it| it.name).collect()
        };
        // The name has lost its extension: it still matches.
        assert_eq!(found(&[bin_item("$RABC123.JPG", "IMG_1")], "IMG_1.JPG"), ["IMG_1.JPG"], "matched, and the restore's name is whole");
        let restored = match_recycled_items(&[bin_item("$RABC123.HEIC", "IMG_2")], &[sent("IMG_2.HEIC")], 999);
        assert_eq!(restored[0].original_path(), sent("IMG_2.HEIC"), "the restore goes back to the file's own path");
        // A dot in the name isn't an extension.
        assert_eq!(found(&[bin_item("$RABC124.JPG", "IMG.1")], "IMG.1.JPG"), ["IMG.1.JPG"]);
        // A whole name stays as it is, whatever the case of either.
        assert_eq!(found(&[bin_item("$RABC125.JPG", "IMG_3.jpg")], "IMG_3.jpg"), ["IMG_3.jpg"]);
        assert_eq!(found(&[bin_item("$RABC126.CR3", "IMG_4.CR3")], "IMG_4.CR3"), ["IMG_4.CR3"]);
        // A file with no extension has nothing to take.
        assert_eq!(found(&[bin_item("$RABC127", "README")], "README"), ["README"]);
        // The confirmation and the restore read one answer: two files of a pair, one with a hidden name.
        let pair = [bin_item("$RABC128.CR3", "IMG_5.CR3"), bin_item("$RABC129.JPG", "IMG_5")];
        let both = match_recycled_items(&pair, &[sent("IMG_5.CR3"), sent("IMG_5.JPG")], 999);
        assert_eq!(both.iter().map(|it| it.original_path()).collect::<Vec<_>>(), [sent("IMG_5.CR3"), sent("IMG_5.JPG")]);
        // Another folder's photo with the same hidden name is still another photo.
        let elsewhere = trash::TrashItem { original_parent: PathBuf::from("C:\\Other"), ..bin_item("$RABC130.JPG", "IMG_6") };
        assert!(found(&[elsewhere], "IMG_6.JPG").is_empty());
    }

    #[test]
    fn matcher_picks_our_deleted_files_by_path_and_time() {
        let bin = vec![
            item("C:\\Shoot", "IMG_1.CR3", 1000),
            item("C:\\Shoot", "IMG_1.JPG", 1000),
            item("C:\\Other", "IMG_1.CR3", 1000), // same name, WRONG folder → never matched
        ];
        let originals = vec![PathBuf::from("C:\\Shoot\\IMG_1.CR3"), PathBuf::from("C:\\Shoot\\IMG_1.JPG")];
        let got = match_recycled_items(&bin, &originals, 999);
        assert_eq!(got.len(), 2, "both of the shot's files, not the wrong-folder twin");
        assert!(got.iter().all(|i| i.original_parent == std::path::Path::new("C:\\Shoot")));
    }

    #[test]
    fn matcher_time_filters_and_takes_newest() {
        // An OLD trashing of the same path (before our op) must be ignored; among fresh ones the
        // NEWEST is the one we just sent.
        let bin = vec![
            item("C:\\Shoot", "IMG_1.CR3", 500),  // old delete, before op_time → excluded
            item("C:\\Shoot", "IMG_1.CR3", 2000), // our delete
            item("C:\\Shoot", "IMG_1.CR3", 2005), // an even-newer re-delete → newest wins
        ];
        let originals = vec![PathBuf::from("C:/Shoot/IMG_1.CR3")]; // forward slashes tolerated
        let got = match_recycled_items(&bin, &originals, 1000);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].time_deleted, 2005, "newest matching item wins");
    }

    #[test]
    fn matcher_empty_when_bin_purged() {
        let originals = vec![PathBuf::from("C:\\Shoot\\IMG_1.CR3")];
        assert!(match_recycled_items(&[], &originals, 1000).is_empty(), "an emptied bin recovers nothing");
    }
}
