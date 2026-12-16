//! Tests of `file_transfer.rs`, mounted from it as `tests`: copy, move and export on disk, and the export run.
use super::*;

// ───────────────────── v0.8.36 durable-writer + data-safety tests ─────────────────────
#[cfg(test)]
mod writer_tests {
    use super::*;

    // `write_atomic` round-trips content durably, overwrites in place, and leaves NO `.falcontmp` junk
    // after a successful write; rapid repeat calls never collide on a temp name (pid+counter uniqueness).
    // ══ v0.8.130 (W2-T): THE OUTPUT-COLUMN MATRIX, THE BULK PREDICATES, THE MANIFEST ═════════

    /// W2-3 (addendum A-6): THE RESCAN SEAM, which this round VERIFIED rather than built. A bulk
    /// delete drives the same post-op rescan every move op uses, and that rescan must NOT throw the
    /// user out of the view they were culling in: a SAME-folder scan keeps the filter mode (mode 5
    /// included) and the digit filter, and the selection remap prunes ONLY the names that left.
    ///
    /// FALSIFIER (L28): make `reset_folder_filters_on_scan` reset unconditionally (drop the
    /// `same_folder` gate) and the first block reddens — the Selected category and the digit chip
    /// would both be gone the instant a delete landed, which is the v0.8.123 defect it was written
    /// to close. Make `restore_keys` clear on a same-folder rescan and the second block reddens.
    #[test]
    fn a_bulk_delete_rescan_keeps_the_view_and_prunes_only_what_left() {
        // (1) the FILTER half: same folder keeps, a different folder resets. `reset_folder_filters_on_scan`
        // returns the same-folder verdict the selection remap is keyed on, so one answer drives both.
        let mut scanned = LastScannedDir::default();
        scanned.record("C:/shoot/A", true);
        assert!(!scanned.opens_new_folder("C:/shoot/A"), "a post-delete rescan of the SAME folder");
        assert!(scanned.opens_new_folder("C:/shoot/B"), "…and a genuine open is a different answer");

        // (2) the SELECTION half: four shots selected, the middle two deleted, the list re-scanned.
        // v0.8.131 (F-P10): the fixtures carry real FILES now — the key is what a delete acts on.
        let jpg = |n: &str| Some(PathBuf::from(format!("C:/shoot/{n}.JPG")));
        let before = [
            shot(0, "IMG_1", jpg("IMG_1"), None),
            shot(1, "IMG_2", jpg("IMG_2"), None),
            shot(2, "IMG_3", jpg("IMG_3"), None),
            shot(3, "IMG_4", jpg("IMG_4"), None),
        ];
        let mut set = SelectSet::default();
        set.select_all(&[0, 1, 2, 3]);
        let carried = set.keys(&before);
        assert_eq!(carried.len(), 4);
        // IMG_2 and IMG_3 were recycled; the rescan re-indexes what is left.
        let after = [shot(0, "IMG_1", jpg("IMG_1"), None), shot(1, "IMG_4", jpg("IMG_4"), None)];
        let kept = set.restore_keys(&carried, &after);
        assert_eq!(kept, 2, "only the DELETED photos are pruned — the survivors stay selected");
        assert!(set.contains(0) && set.contains(1), "…and they follow the photographs to their NEW indices");
        assert_eq!(set.indices_sorted(), vec![0, 1]);
        // A folder swap carries nothing, which is what empties the set (owner ruling Q3).
        assert_eq!(set.restore_keys(&[], &after), 0);
        assert!(set.is_empty());
    }

    /// A minimal `Shot` for the export/manifest rows below (this module has no fixture of its own).
    fn shot(id: usize, name: &str, jpg: Option<PathBuf>, raw: Option<PathBuf>) -> Shot {
        Shot {
            id,
            name: name.to_string(),
            has_raw: raw.is_some(),
            has_jpg: jpg.is_some(),
            // v1.0.0-rc: DERIVED, never typed — this module sorts BY the badge, and the badge now
            // names the kind (see `fixture_kind_from_path`).
            kind: jpg
                .as_ref()
                .and_then(|p| p.to_str())
                .map_or(SrcKind::Jpeg, super::fixture_kind_from_path),
            raw,
            jpg,
            cloud_placeholder: false,
            sniffed: None,
        }
    }

    /// v0.8.132 (J16 (g)): ONE predicate for the web run's progress DENOMINATOR and its loop GATE.
    /// They were the same expression written out twice, which is how a retarget can desync a bar
    /// from the walk it measures.
    ///
    /// FALSIFIER (L28): change `!= 0` to `== 0` and every row reddens; drop the `& want` mask and
    /// the reject rows redden (a run launched for one bit would walk the other).
    #[test]
    fn the_web_export_walks_exactly_what_it_counts() {
        let marks = [0u8, MARK_FLAG, MARK_REJECT, MARK_FLAG | MARK_REJECT];
        assert!(!web_export_targets(&marks, MARK_FLAG, 0), "an unmarked shot is nobody's target");
        assert!(web_export_targets(&marks, MARK_FLAG, 1));
        assert!(!web_export_targets(&marks, MARK_FLAG, 2), "a reject is not a flag");
        assert!(web_export_targets(&marks, MARK_REJECT, 2));
        assert!(web_export_targets(&marks, MARK_FLAG, 3), "…and a shot carrying both answers to either");
        assert!(!web_export_targets(&marks, MARK_FLAG, 99), "past the end of the vector is not a target");
        // the synthesized EXPLICIT set — an index-parallel vec of 1s with want = 1, which is how
        // the adapting column hands an arbitrary set to a mark-driven walker.
        let explicit = [1u8, 0, 1, 0];
        assert!(web_export_targets(&explicit, 1, 0) && !web_export_targets(&explicit, 1, 1));
        // the denominator and the walk, over the same inputs, by construction
        let counted = (0..marks.len()).filter(|&i| web_export_targets(&marks, MARK_FLAG, i)).count();
        let walked = marks.iter().enumerate().filter(|(i, _)| web_export_targets(&marks, MARK_FLAG, *i)).count();
        assert_eq!(counted, walked, "the progress denominator IS the loop gate");
    }

    /// v0.8.143 (D2): A DEAD RUN'S PLACEHOLDER IS NOT "ALREADY THERE".
    ///
    /// A zero-byte `./export/<stem>.jpg` is what a run that died between its claim and its rename leaves
    /// behind. The arm that finds one has always logged NEEDS ATTENTION and recorded
    /// `ManifestOutcome::Attention` — and then counted the file as `skipped`, so the one sentence the
    /// user actually reads folded it into "· N existed": the destination is fine, nothing to do. The
    /// copy path has counted this separately since v0.8.128; this is the same count on the web path.
    ///
    /// TWO SHOTS, DIFFERENTIAL: one with a real deliverable already in ./export (a true skip) and one
    /// with the empty placeholder. If the counters were still shared the toast would say "2 already
    /// there" and carry no attention clause at all — which is the shipped bug, and is exactly what
    /// this row's asserts refuse.
    ///
    /// FALSIFIER: change the arm's `attention += 1` back to `skipped += 1` and the attention row
    /// reddens AND the "· 1 already there" row reddens with a 2 in it.
    #[test]
    fn a_stranded_web_placeholder_gets_its_own_toast_clause() {
        use std::fs;
        let base = std::env::temp_dir().join(format!("falcon_web_attn_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("export")).unwrap();
        // The sources need no valid pixels: both arms below decide on the DESTINATION and `continue`
        // before any decode is attempted.
        fs::write(base.join("IMG_0001.jpg"), b"src").unwrap();
        fs::write(base.join("IMG_0002.jpg"), b"src").unwrap();
        fs::write(base.join("export").join("IMG_0001.jpg"), b"").unwrap(); // the dead run's placeholder
        fs::write(base.join("export").join("IMG_0002.jpg"), b"a real deliverable").unwrap();

        let shots = falcon_decode::scan_folder(&base).expect("scan the fixture");
        assert_eq!(shots.len(), 2, "two flagged sources");
        let marks = vec![MARK_FLAG; shots.len()];
        let progress = ExportProgress::default();
        let (msg, err) = export_web_run(
            &base, &shots, &marks, 0, MARK_FLAG, 1600, 82, None, false, &HashMap::new(),
            None, falcon_decode::WebFormat::Jpeg, false, WebCollide::NotAsked, &progress, // v0.8.187 (W1): no suffix, no question asked
        );

        assert!(!err, "nothing FAILED — this is not an error state: {msg}");
        assert!(
            msg.contains(" · 1 need attention (see log)"),
            "the stranded placeholder gets the copy path's own clause: {msg}"
        );
        assert!(msg.contains(" · 1 already there"), "…and exactly ONE file was really there: {msg}");
        assert!(!msg.contains("2 already there"), "the two must not fold into one count: {msg}");
        assert!(!msg.contains("existed"), "the two paths speak one dialect now: {msg}");

        let _ = fs::remove_dir_all(&base);
    }

    /// ── v0.8.187 (W1, owner design D24) — **THE SUFFIX AND THE COLLISION CHOICE, END TO END.** ──
    ///
    /// The M1 finding: the ./export skip is filename-existence only, and the filename carried nothing
    /// about how the file was rendered — so a re-export after a preset change kept the OLD files and
    /// reported "N already there", with no in-app recovery. The owner's answer is two moves, and this
    /// row drives both against real files.
    ///
    /// (1) THE SUFFIX gives the second rendering its own name, so there is no collision to resolve.
    /// (2) THE PRE-SCAN counts what would collide, BEFORE any render — which is what makes the
    ///     modal's "N of M" honest.
    /// (3) SKIP is the shipped contract, and now says so ("your choice") because it was chosen.
    /// (4) OVERWRITE really replaces the bytes on disk, and reports itself apart from the written
    ///     count. The file is replaced through `.part` + rename, so the destination is never torn.
    ///
    /// The sources here are not decodable images, which is deliberate for (2) and (3): both arms
    /// decide on the DESTINATION and `continue` before any decode. Row (4) needs real pixels, so it
    /// uses a JPEG this crate encodes for itself.
    ///
    /// FALSIFIER (L28): drop the `suffix` term from `web_deliverable_name` and row (1) reddens (the
    /// scan finds a collision that the suffix exists to prevent); drop the `_ if overwrite => {}`
    /// arm from the run's existence match and row (4) reddens with the ORIGINAL bytes still on disk;
    /// make `web_done_collision_clause` ignore its `choice` and row (3) reddens on the wording.
    #[test]
    fn the_web_export_suffix_and_the_collision_choice() {
        use std::fs;
        let base = std::env::temp_dir().join(format!("falcon_web_w1_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("export")).unwrap();
        fs::write(base.join("IMG_0001.jpg"), b"src").unwrap();
        fs::write(base.join("IMG_0002.jpg"), b"src").unwrap();
        // Two deliverables already in ./export under the PLAIN names.
        fs::write(base.join("export").join("IMG_0001.jpg"), b"old deliverable one").unwrap();
        fs::write(base.join("export").join("IMG_0002.jpg"), b"old deliverable two").unwrap();

        let shots = falcon_decode::scan_folder(&base).expect("scan the fixture");
        assert_eq!(shots.len(), 2);
        let marks = vec![MARK_FLAG; shots.len()];

        // (2) THE PRE-SCAN, with no suffix: both names are taken.
        assert_eq!(
            web_collision_scan(&base, &shots, &marks, MARK_FLAG, None, falcon_decode::WebFormat::Jpeg, false),
            (2, 2),
            "the scan counts what would collide, and its denominator is the files the run would WRITE"
        );
        // (1) THE SUFFIX: the same run under a named preset wants two names nobody has taken, so
        //     there is nothing to ask about — the whole point of the toggle.
        assert_eq!(
            web_collision_scan(&base, &shots, &marks, MARK_FLAG, Some("Instagram"), falcon_decode::WebFormat::Jpeg, false),
            (0, 2),
            "a suffixed run collides with nothing: two renderings of one photograph are now NAMEABLE"
        );
        // …and an illegal preset name cannot escape the folder: the scan asks about the same
        // sanitized name the run will write.
        assert_eq!(web_collision_scan(&base, &shots, &marks, MARK_FLAG, Some("Studio/Web"), falcon_decode::WebFormat::Jpeg, false), (0, 2));

        // (3) SKIP: byte-identical behaviour to the shipped contract, and the sentence reports that
        //     it was a CHOICE rather than a property of the folder.
        let progress = ExportProgress::default();
        let (msg, err) = export_web_run(
            &base, &shots, &marks, 0, MARK_FLAG, 1600, 82, None, false, &HashMap::new(),
            None, falcon_decode::WebFormat::Jpeg, false, WebCollide::Skip, &progress,
        );
        assert!(!err, "a skip run is not an error: {msg}");
        assert!(msg.contains(" · 2 skipped (your choice)"), "the toast reports the choice: {msg}");
        assert!(!msg.contains("already there"), "…in place of the folder-fact wording: {msg}");
        assert_eq!(
            fs::read(base.join("export").join("IMG_0001.jpg")).unwrap(),
            b"old deliverable one",
            "SKIP leaves the existing file untouched, byte for byte"
        );
        // The un-asked run says the shipped words, because nothing was chosen.
        let (msg2, _) = export_web_run(
            &base, &shots, &marks, 0, MARK_FLAG, 1600, 82, None, false, &HashMap::new(),
            None, falcon_decode::WebFormat::Jpeg, false, WebCollide::NotAsked, &progress,
        );
        assert!(msg2.contains(" · 2 already there"), "un-asked keeps the shipped wording: {msg2}");

        // (4) OVERWRITE, with pixels this time — the run must actually re-render and replace.
        let real = falcon_decode::encode_jpeg_rgb(&[200u8; 8 * 8 * 3], 8, 8, 90).expect("encode a source");
        fs::write(base.join("IMG_0001.jpg"), &real).unwrap();
        fs::write(base.join("IMG_0002.jpg"), &real).unwrap();
        let shots = falcon_decode::scan_folder(&base).expect("re-scan");
        let (msg3, err3) = export_web_run(
            &base, &shots, &marks, 0, MARK_FLAG, 1600, 82, None, false, &HashMap::new(),
            None, falcon_decode::WebFormat::Jpeg, false, WebCollide::Overwrite, &progress,
        );
        assert!(!err3, "the overwrite run must not fail: {msg3}");
        assert!(
            msg3.contains(" · including 2 replaced (your choice)"),
            "…and it reports itself as a SUBSET of the head count (X11): {msg3}"
        );
        let after = fs::read(base.join("export").join("IMG_0001.jpg")).unwrap();
        assert_ne!(after, b"old deliverable one", "OVERWRITE really replaced the bytes");
        assert!(after.starts_with(&[0xFF, 0xD8]), "…with a JPEG, not a truncated write: {}", after.len());
        // No `.part` survives a successful run — the rename consumed it.
        let leftovers: Vec<_> = fs::read_dir(base.join("export"))
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".part"))
            .collect();
        assert!(leftovers.is_empty(), "the atomic replace leaves no temp behind");

        let _ = fs::remove_dir_all(&base);
    }

    /// A failed re-export must leave the old output AND its original provenance intact. The
    /// edited row must keep its older record, never adopt the edited bytes as a fresh export.
    /// Drive the real worker entry and manifest writer, including the absent/untracked cases.
    #[test]
    fn failed_web_reexport_preserves_surviving_output_provenance() {
        use std::fs;
        let base = std::env::temp_dir().join(format!("falcon_web_failed_reexport_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let out = base.join("export");
        fs::create_dir_all(&out).unwrap();
        for name in ["UNCHANGED.jpg", "EDITED.jpg", "ABSENT.jpg", "UNTRACKED.jpg"] {
            fs::write(base.join(name), b"invalid JPEG source").unwrap();
        }
        fs::write(out.join("UNCHANGED.jpg"), b"previous complete export").unwrap();
        fs::write(out.join("EDITED.jpg"), b"the user edited this deliverable").unwrap();
        fs::write(out.join("UNTRACKED.jpg"), b"a deliverable Falcon never recorded").unwrap();
        let original_bytes = fs::read(out.join("UNCHANGED.jpg")).unwrap();
        let edited_bytes = fs::read(out.join("EDITED.jpg")).unwrap();
        let untracked_bytes = fs::read(out.join("UNTRACKED.jpg")).unwrap();
        let mut prior = BTreeMap::new();
        prior.insert("UNCHANGED.jpg".to_string(), stat_rec(&out.join("UNCHANGED.jpg")).unwrap());
        prior.insert("EDITED.jpg".to_string(), ManifestRec { size: 1, mtime: Some(1) });
        prior.insert("ABSENT.jpg".to_string(), ManifestRec { size: 9, mtime: Some(9) });
        let manifest = ExportManifest { version: manifest_version(), files: prior.clone(), ..Default::default() };
        fs::write(out.join(EXPORT_MANIFEST_FILE), serde_json::to_vec(&manifest).unwrap()).unwrap();
        let shots = falcon_decode::scan_folder(&base).expect("scan fixture");
        assert_eq!(shots.len(), 4);
        let progress = ExportProgress::default();
        let (msg, err) = export_web_run(
            &base, &shots, &[MARK_FLAG; 4], 0, MARK_FLAG, 1600, 82, None, false, &HashMap::new(),
            None, falcon_decode::WebFormat::Jpeg, false, WebCollide::Overwrite, &progress,
        );
        assert!(err && msg.contains("4 FAILED"), "all four decodes must fail: {msg}");
        assert_eq!(fs::read(out.join("UNCHANGED.jpg")).unwrap(), original_bytes);
        assert_eq!(fs::read(out.join("EDITED.jpg")).unwrap(), edited_bytes);
        assert_eq!(fs::read(out.join("UNTRACKED.jpg")).unwrap(), untracked_bytes);
        assert!(!out.join("ABSENT.jpg").exists());
        let after = read_export_manifest(&out).unwrap().files;
        assert_eq!(after.get("UNCHANGED.jpg"), prior.get("UNCHANGED.jpg"), "the old output's record survives failure");
        assert_eq!(after.get("EDITED.jpg"), prior.get("EDITED.jpg"), "failure cannot certify a user's edits");
        assert!(!after.contains_key("UNTRACKED.jpg"), "failure never adopts an untracked output");
        assert!(!after.contains_key("ABSENT.jpg"), "an absent output loses its stale record");
        for (name, verdict) in [("UNCHANGED.jpg", ExportVerdict::Unchanged), ("EDITED.jpg", ExportVerdict::Edited)] {
            assert_eq!(export_verdict(&after, &[(name.into(), stat_rec(&out.join(name)))]), verdict);
        }

        // A later successful replacement records the NEW bytes, rather than retaining the prior
        // evidence forever. Only this source is repaired, and only this shot is selected.
        let jpeg = falcon_decode::encode_jpeg_rgb(&[200; 8 * 8 * 3], 8, 8, 90).unwrap();
        fs::write(base.join("UNCHANGED.jpg"), jpeg).unwrap();
        let shots = falcon_decode::scan_folder(&base).unwrap();
        let marks: Vec<_> = shots.iter().map(|s| if s.name == "UNCHANGED" { MARK_FLAG } else { 0 }).collect();
        let (msg, err) = export_web_run(
            &base, &shots, &marks, 0, MARK_FLAG, 1600, 82, None, false, &HashMap::new(),
            None, falcon_decode::WebFormat::Jpeg, false, WebCollide::Overwrite, &progress,
        );
        assert!(!err && msg.contains("1 replaced"), "the repaired source replaces its output: {msg}");
        let replaced = read_export_manifest(&out).unwrap().files;
        assert_ne!(fs::read(out.join("UNCHANGED.jpg")).unwrap(), original_bytes);
        assert_eq!(replaced.get("UNCHANGED.jpg"), stat_rec(&out.join("UNCHANGED.jpg")).as_ref());
        assert_eq!(replaced.get("EDITED.jpg"), prior.get("EDITED.jpg"));
        assert!(fs::read_dir(&out).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().ends_with(".part")));
        fs::remove_dir_all(base).unwrap();
    }

    /// Windows sharing rules let us force the real rename failure without touching permissions
    /// or relying on a racing thread. The old deliverable is readable but cannot be replaced.
    #[cfg(windows)]
    #[test]
    fn failed_web_reexport_rename_preserves_locked_output_provenance() {
        use std::{fs, os::windows::fs::OpenOptionsExt};
        let base = std::env::temp_dir().join(format!("falcon_web_locked_reexport_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let out = base.join("export");
        fs::create_dir_all(&out).unwrap();
        let jpeg = falcon_decode::encode_jpeg_rgb(&[180; 8 * 8 * 3], 8, 8, 90).unwrap();
        fs::write(base.join("LOCKED.jpg"), jpeg).unwrap();
        let dest = out.join("LOCKED.jpg");
        fs::write(&dest, b"original complete output").unwrap();
        let before_bytes = fs::read(&dest).unwrap();
        let before_rec = stat_rec(&dest).unwrap();
        write_export_manifest(&out, &[("LOCKED.jpg".into(), ManifestOutcome::Ok, Some(before_rec))]);
        // FILE_SHARE_READ | FILE_SHARE_WRITE, deliberately excluding FILE_SHARE_DELETE.
        let locked = fs::OpenOptions::new().read(true).share_mode(0x1 | 0x2).open(&dest).unwrap();
        let shots = falcon_decode::scan_folder(&base).unwrap();
        let (msg, err) = export_web_run(
            &base, &shots, &[MARK_FLAG], 0, MARK_FLAG, 1600, 82, None, false, &HashMap::new(),
            None, falcon_decode::WebFormat::Jpeg, false, WebCollide::Overwrite, &ExportProgress::default(),
        );
        assert!(err && msg.contains("1 FAILED"), "the locked output refuses replacement: {msg}");
        assert_eq!(fs::read(&dest).unwrap(), before_bytes);
        assert_eq!(read_export_manifest(&out).unwrap().files.get("LOCKED.jpg"), Some(&before_rec));
        assert!(fs::read_dir(&out).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().ends_with(".part")));
        drop(locked);
        fs::remove_dir_all(base).unwrap();
    }

    /// v0.8.187 (W1 ii/iii): the modal's headline words and the completion sentence's clause, as
    /// pure tables. The verb agrees with the COUNT, not the total; the clause splits three ways on
    /// whether the user was actually asked.
    ///
    /// FALSIFIER (L28): agree the verb with `total` and the singular row reddens; make the clause
    /// ignore `choice` and both "(your choice)" rows redden.
    #[test]
    fn the_collision_modal_and_toast_say_what_happened() {
        // v0.8.187 (X10): the title carries the NOUN, the FOLDER and an honest denominator, so
        // the headline reads "12 | of 30 files this export would write already exist in ./export".
        // "of 30" alone left the reader guessing whether 30 was the folder, the selection or the
        // picks; the object belongs here and NOT in the button labels, which the L5 row measures.
        assert_eq!(
            web_collide_title(1, 30),
            "of 30 files this export would write already exists in ./export",
            "the verb agrees with the COUNT (1 \u{2026} exists), the plural noun with the total"
        );
        assert_eq!(web_collide_title(12, 30), "of 30 files this export would write already exist in ./export");
        assert_eq!(
            web_collide_title(1, 1),
            "of 1 file this export would write already exists in ./export",
            "\u{2026}and a one-file run is singular in BOTH places"
        );
        assert_eq!(
            web_done_collision_clause(WebCollide::NotAsked, 3, 0),
            " · 3 already there",
            "nothing was asked, so the sentence states a fact about the folder"
        );
        assert_eq!(web_done_collision_clause(WebCollide::Skip, 3, 0), " · 3 skipped (your choice)");
        // v0.8.187 (X11): the head count is `ok + overwritten`, so the clause must read as a
        // SUBSET of it. "\u{b7} 3 overwritten" beside "Exported 30" invites 30 + 3.
        assert_eq!(
            web_done_collision_clause(WebCollide::Overwrite, 0, 3),
            " · including 3 replaced (your choice)"
        );
        assert_eq!(web_done_collision_clause(WebCollide::Skip, 0, 0), "", "nothing to report stays silent");
        assert_eq!(
            web_done_collision_clause(WebCollide::Overwrite, 2, 0),
            " · 2 already there",
            "an OVERWRITE run that still skipped something (a race, a source that vanished) reports \
             the skip in the folder-fact words — the user chose to overwrite, not to skip"
        );
    }

    /// v0.8.187 (X3) — **THE COLLISION SCAN IS ONE DIRECTORY READ, AND IT STILL ANSWERS THE RUN'S
    /// OWN QUESTION.**
    ///
    /// The behaviour must be identical to the N-stat version it replaces; what changed is that it is
    /// one round-trip instead of N, which on a network-share ./export was seconds of dead window
    /// between the click and the first pixel. The rows below drive the three cases where a
    /// listing-based answer could diverge from a per-file `metadata()`: a missing ./export, a
    /// zero-byte placeholder, and a DIRECTORY that happens to carry a deliverable's name.
    ///
    /// FALSIFIER (L28): drop the `m.len() > 0` term and the placeholder row reddens (a dead run's
    /// 0-byte file would be offered as something to overwrite, and the run would still refuse it as
    /// NEEDS ATTENTION); drop `m.is_file()` and the directory row reddens.
    #[test]
    fn the_collision_scan_reads_the_directory_once_and_answers_the_runs_question() {
        use std::fs;
        let base = std::env::temp_dir().join(format!("falcon_web_x3_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        fs::write(base.join("IMG_0001.jpg"), b"src").unwrap();
        fs::write(base.join("IMG_0002.jpg"), b"src").unwrap();
        fs::write(base.join("IMG_0003.jpg"), b"src").unwrap();
        let shots = falcon_decode::scan_folder(&base).expect("scan");
        assert_eq!(shots.len(), 3);
        let marks = vec![MARK_FLAG; shots.len()];

        // (1) NO ./export at all — nothing can collide, and the read_dir failure is not an error.
        assert_eq!(web_collision_scan(&base, &shots, &marks, MARK_FLAG, None, falcon_decode::WebFormat::Jpeg, false), (0, 3));

        // (2) one real deliverable, one ZERO-BYTE placeholder, one absent.
        fs::create_dir_all(base.join("export")).unwrap();
        fs::write(base.join("export").join("IMG_0001.jpg"), b"a real deliverable").unwrap();
        fs::write(base.join("export").join("IMG_0002.jpg"), b"").unwrap();
        assert_eq!(
            web_collision_scan(&base, &shots, &marks, MARK_FLAG, None, falcon_decode::WebFormat::Jpeg, false),
            (1, 3),
            "only the NON-EMPTY destination is a collision — a dead run's placeholder is the \
             ATTENTION case, which the run reports separately and does not overwrite on a Skip"
        );

        // (3) a DIRECTORY wearing a deliverable's name is not a deliverable.
        fs::create_dir_all(base.join("export").join("IMG_0003.jpg")).unwrap();
        assert_eq!(
            web_collision_scan(&base, &shots, &marks, MARK_FLAG, None, falcon_decode::WebFormat::Jpeg, false),
            (1, 3),
            "a directory is not a file the export would replace"
        );

        // (4) the suffix moves every name at once, so nothing collides.
        assert_eq!(web_collision_scan(&base, &shots, &marks, MARK_FLAG, Some("Instagram"), falcon_decode::WebFormat::Jpeg, false), (0, 3));
        let _ = fs::remove_dir_all(&base);
    }

    /// Both volume policies are exercised on every OS. The lookup is an oracle, not a guessed
    /// platform default; exact and ordinary missing ASCII names still avoid per-file lookups.
    #[test]
    fn web_collision_candidates_respect_volume_policy_and_keep_ascii_fast_path() {
        let mut names = WebCollisionNames::default();
        assert!(!names.contains("Caf\u{e9}.jpg", || panic!("an empty directory needs no lookup")));
        names.insert("img_0001.jpg".into());
        assert!(names.contains("img_0001.jpg", || panic!("exact listing match needs no lookup")));
        assert!(!names.contains("IMG_0001.jpg", || false), "case-sensitive volume keeps the names distinct");
        assert!(names.contains("IMG_0001.jpg", || true), "case-insensitive volume aliases the names");
        for i in 0..6000 {
            assert!(!names.contains(&format!("new_{i}.jpg"), || panic!("ordinary ASCII miss needs no lookup")));
        }
        names.insert("Cafe\u{301}.jpg".into());
        assert!(names.contains("Caf\u{e9}.jpg", || true), "normalization-equivalent spelling follows the volume");
        assert!(!names.contains("Caf\u{e9}.jpg", || false), "a distinct spelling is not a collision");
        names.insert("\u{17f}.jpg".into());
        assert!(names.contains("S.jpg", || true), "a Unicode entry can alias an ASCII request too");
        assert!(!names.contains("S.jpg", || false), "Unicode equivalence is never assumed");
    }

    /// Ask the filesystem itself for the expected answer. On a default Mac volume case and
    /// canonical Unicode spelling can alias; on a case-sensitive volume they may be distinct.
    /// The same test must hold on either volume, including zero-byte files and directories.
    /// 2026-10-28 (the cloud-only round, owner answer 9) — **THE EXPORT'S CLOUD COUNT IS EXACTLY THE
    /// FILES THE RUN WILL READ THAT ARE ONLY IN THE CLOUD.** The probe stands in for placeholders (no
    /// test can make one); ./export is real, so the "already there" rows are the run's own lookup.
    ///
    /// FALSIFIER (L28): ask about the pair's RAW (or the scan's tag) and the pair rows swap; drop the
    /// `collide` term and the existing-deliverable rows are counted under Skip; count a developed RAW
    /// and the Develop row reddens.
    #[test]
    fn web_cloud_scan_counts_exactly_what_the_run_reads() {
        let dir = std::env::temp_dir().join(format!("falcon_web_cloud_scan_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(EXPORT_SUBFOLDER)).unwrap();
        let mk = |name: &str, raw: bool, jpg: bool, kind: SrcKind| Shot {
            id: 0,
            name: name.into(),
            has_raw: raw,
            has_jpg: jpg && kind != SrcKind::Unsupported,
            raw: raw.then(|| dir.join(format!("{name}.CR3"))),
            jpg: jpg.then(|| dir.join(format!("{name}.JPG"))),
            kind,
            cloud_placeholder: false,
            sniffed: None,
        };
        let shots = vec![
            mk("p0_jpg_cloud", true, true, SrcKind::Jpeg),  // 0: a pair, its JPEG in the cloud
            mk("p1_raw_cloud", true, true, SrcKind::Jpeg),  // 1: a pair, only its RAW in the cloud
            mk("r2_raw_only", true, false, SrcKind::Jpeg),  // 2: RAW-only, in the cloud
            mk("u3_unsup", false, true, SrcKind::Unsupported), // 3: undecodable, in the cloud
            mk("j4_exists", false, true, SrcKind::Jpeg),    // 4: in the cloud, deliverable already there
            mk("j5_empty", false, true, SrcKind::Jpeg),     // 5: in the cloud, a dead run's empty deliverable
            mk("j6_not_target", false, true, SrcKind::Jpeg), // 6: in the cloud, not exported
        ];
        let fmt = falcon_decode::WebFormat::Jpeg;
        std::fs::write(dir.join(EXPORT_SUBFOLDER).join(web_deliverable_name("j4_exists", None, fmt)), b"x").unwrap();
        std::fs::write(dir.join(EXPORT_SUBFOLDER).join(web_deliverable_name("j5_empty", None, fmt)), b"").unwrap();
        let cloud: HashSet<PathBuf> = [
            dir.join("p0_jpg_cloud.JPG"), dir.join("p1_raw_cloud.CR3"), dir.join("r2_raw_only.CR3"),
            dir.join("u3_unsup.JPG"), dir.join("j4_exists.JPG"), dir.join("j5_empty.JPG"), dir.join("j6_not_target.JPG"),
        ]
        .into_iter()
        .collect();
        let marks = [1u8, 1, 1, 1, 1, 1, 0];
        let scan = |policy: RawExportPolicy, collide: WebCollide| {
            web_cloud_scan(&dir, &shots, &marks, 1, None, fmt, policy, collide, |p| cloud.contains(p))
        };
        assert_eq!(scan(RawExportPolicy::Skip, WebCollide::NotAsked), vec![0], "the pair whose JPEG is read; nothing kept or skipped");
        assert_eq!(scan(RawExportPolicy::CameraPreview, WebCollide::NotAsked), vec![0, 2], "a camera preview reads the RAW");
        assert_eq!(scan(RawExportPolicy::Develop, WebCollide::Skip), vec![0], "RAW export refuses a cloud RAW itself");
        assert_eq!(scan(RawExportPolicy::Skip, WebCollide::Overwrite), vec![0, 4, 5], "replacing reads them all");
        assert!(web_cloud_scan(&dir, &shots, &marks, 1, None, fmt, RawExportPolicy::Skip, WebCollide::Overwrite, |_| false).is_empty(), "a local folder: nothing to ask");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 2026-10-28 (the cloud-only round, owner answer 9): the watermark preview samples the first
    /// photo to export that is on this device, else the photo on screen.
    #[test]
    fn the_watermark_preview_never_samples_a_cloud_only_photo() {
        assert_eq!(wm_sample_index(&[4, 7, 9], 2, |_| false), 4, "the first photo the export processes, as before");
        assert_eq!(wm_sample_index(&[4, 7, 9], 2, |i| i == 4), 7, "…unless it is only in the cloud");
        assert_eq!(wm_sample_index(&[4, 7, 9], 2, |_| true), 2, "all in the cloud: the photo on screen");
        assert_eq!(wm_sample_index(&[], 2, |_| false), 2, "nothing to export: the photo on screen");
    }

    #[test]
    fn web_collision_scan_matches_destination_lookup_semantics() {
        use std::fs;
        let base = std::env::temp_dir().join(format!("falcon_web_volume_collisions_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let out = base.join("export");
        fs::create_dir_all(&out).unwrap();
        let source_names = ["IMG_CASE.jpg", "CASE_EMPTY.jpg", "CASE_DIR.jpg", "EXACT.jpg", "Caf\u{e9}.jpg", "S.jpg"];
        for name in source_names {
            fs::write(base.join(name), b"src").unwrap();
        }
        fs::write(out.join("img_case.jpg"), b"prior export").unwrap();
        fs::write(out.join("case_empty.jpg"), b"").unwrap();
        fs::create_dir(out.join("case_dir.jpg")).unwrap();
        fs::write(out.join("EXACT.jpg"), b"exact export").unwrap();
        fs::write(out.join("Cafe\u{301}.jpg"), b"canonically equivalent spelling").unwrap();
        fs::write(out.join("\u{17f}.jpg"), b"a Unicode case variant").unwrap();
        let expected = source_names.iter().filter(|name| {
            matches!(fs::metadata(out.join(name)), Ok(m) if m.is_file() && m.len() > 0)
        }).count();
        let shots = falcon_decode::scan_folder(&base).unwrap();
        assert_eq!(shots.len(), source_names.len());
        assert_eq!(web_collision_scan(
            &base, &shots, &vec![MARK_FLAG; shots.len()], MARK_FLAG, None,
            falcon_decode::WebFormat::Jpeg, false,
        ), (expected, source_names.len()), "the preflight must agree with actual destination lookups on this volume");
        fs::remove_dir_all(base).unwrap();
    }

    /// v1.0.0-rc EXPORT FORMAT (F2) — **A `.png` DELIVERABLE DOES NOT COLLIDE WITH A `.jpg`, AND
    /// THE RUN REALLY WRITES ONE.**
    ///
    /// The ./export skip rule is filename existence. The moment the filename can end in two ways, the
    /// scan and the run have to agree about WHICH name they are asking about, or one of two
    /// symmetrical lies ships: a PNG run raises the overwrite modal about JPEGs it will never
    /// touch, or a JPG run stays silent about files it is about to replace. This row drives both
    /// directions over the SAME folder, and then drives the run itself so the bytes on disk are
    /// evidence rather than inference.
    ///
    /// The second half is also the answer to "can the export path be driven headless?" — it can,
    /// and this is it: real sources, a real `export_web_run`, real files read back off the disk.
    ///
    /// FALSIFIERS (L28): make `web_deliverable_name` ignore its `fmt` and the PNG scan reddens with
    /// `(1, 1)`; route the run's `Png` arm through the JPEG encoder and the signature assert
    /// reddens; drop the `fmt` term from the run's own name and the `.png` existence assert reddens.
    #[test]
    fn a_png_deliverable_does_not_collide_with_the_jpg_beside_it() {
        use std::fs;
        let base = std::env::temp_dir().join(format!("falcon_web_fmt_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("export")).unwrap();
        let real = falcon_decode::encode_jpeg_rgb(&[200u8; 8 * 8 * 3], 8, 8, 90).expect("a source");
        fs::write(base.join("IMG_0001.jpg"), &real).unwrap();
        // ./export already holds the JPG rendering of this photograph.
        fs::write(base.join("export").join("IMG_0001.jpg"), b"an existing JPG deliverable").unwrap();

        let shots = falcon_decode::scan_folder(&base).expect("scan");
        assert_eq!(shots.len(), 1);
        let marks = vec![MARK_FLAG; shots.len()];

        assert_eq!(
            web_collision_scan(&base, &shots, &marks, MARK_FLAG, None, falcon_decode::WebFormat::Jpeg, false),
            (1, 1),
            "a JPG run collides with the JPG that is already there"
        );
        assert_eq!(
            web_collision_scan(&base, &shots, &marks, MARK_FLAG, None, falcon_decode::WebFormat::Png, false),
            (0, 1),
            "…and a PNG run collides with NOTHING: a stem may hold both renderings"
        );

        // THE RUN, HEADLESS, IN PNG. No modal, no clicks — the same entry point the UI dispatches.
        let progress = ExportProgress::default();
        let (msg, err) = export_web_run(
            &base, &shots, &marks, 0, MARK_FLAG, 1600, 82, None, false, &HashMap::new(),
            None, falcon_decode::WebFormat::Png, false, WebCollide::NotAsked, &progress,
        );
        assert!(!err, "the PNG run must not fail: {msg}");
        let out = base.join("export").join("IMG_0001.png");
        let bytes = fs::read(&out).expect("the run wrote ./export/IMG_0001.png");
        assert!(
            bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]),
            "…and it is really a PNG, not a JPEG under a PNG name"
        );
        assert_eq!(
            fs::read(base.join("export").join("IMG_0001.jpg")).unwrap(),
            b"an existing JPG deliverable",
            "the JPG rendering beside it is untouched — two deliverables, two names"
        );
        let leftovers: Vec<_> = fs::read_dir(base.join("export"))
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".part"))
            .collect();
        assert!(leftovers.is_empty(), "the `.part` + rename discipline is format-blind");
        let _ = fs::remove_dir_all(&base);
    }

    /// v1.0.0-rc EXPORT FORMAT (F5) — **A PASSENGER IS A RAW-ONLY PICK FOR THE EXPORT TOO.**
    ///
    /// `export_web_run`'s RAW-only skip existed to refuse shipping "a soft file": a RAW's embedded
    /// preview is a developed-but-UNEDITED proxy, not a deliverable. It tested `s.jpg.is_none()`,
    /// and a PASSENGER — a RAW carrying an undecodable same-stem sibling, `jpg: Some(..)` with
    /// `has_jpg == false` — sailed straight through it. The run then decoded that shot, which
    /// routes through the `has_jpg`-guarded `jpeg_source` to the RAW'S EMBEDDED PREVIEW, and wrote
    /// exactly the soft file the skip refuses, under the passenger's name, with nothing in the
    /// toast to say so.
    ///
    /// THE FIXTURE IS THE 09-03 ONE: AVIF magic bytes in a file called `.jpg`, beside a RAW.
    /// Open-time check (2 November): the scan goes by the name (`has_jpg` true), and the export
    /// loop's own check makes it a real passenger before these arms run. No testkit file is needed:
    /// every arm this row drives decides BEFORE any decode, so the RAW's own bytes are never read.
    ///
    /// RED-FIRST at `b2027bb`: with the skip reading `s.jpg.is_none()` the run does not skip, and
    /// the row reddens on the counter clause.
    ///
    /// FALSIFIER (L28): change the skip back to `s.jpg.is_none()` and the "1 RAW-only skipped"
    /// assert fails; delete the skip entirely and the "nothing was written" assert fails too; delete
    /// the check line above the arms and the run decodes (arm 2 fails, arm 1 ships the preview).
    #[test]
    fn a_passenger_pick_is_skipped_by_the_web_export_not_shipped_as_a_preview() {
        use std::fs;
        // An ISO-BMFF AVIF header — a container this build has no decoder for — in a file the
        // camera would have called a JPEG. Shared by both arms below.
        let mut avif = vec![0u8, 0, 0, 24];
        avif.extend_from_slice(b"ftypavif");
        avif.extend_from_slice(&[0, 0, 0, 0]);
        avif.extend_from_slice(b"mif1miaf");
        let progress = ExportProgress::default();

        // ── ARM 1 (testkit-gated): THE ARM THAT SHOWS WHAT WAS ACTUALLY SHIPPED ──────────────
        //
        // It runs FIRST, deliberately. Arm 2's fixture carries a stand-in RAW, so under the old
        // `s.jpg.is_none()` predicate it reddens with "decode/encode FAILED … no embedded JPEG
        // preview in raw" — a red about the wrong thing: it says the decode could not happen, not
        // that a soft file WOULD have been written. With a REAL RAW the embedded preview decodes,
        // the run writes it, and the red names the defect. Gated on the owner's testkit because the
        // host suite must pass without the corpus; arm 2 is the one that runs everywhere.
        //
        // queue 36 RULED TAIL (§R, T-4 / Y6): the absolute testkit literal that stood here is
        // now `testkit_cr3()`'s alone — ONE spelling of the owner's corpus path in this module,
        // so a corpus that moves is re-pointed once. The helper carries the `is_file` gate with
        // it, which is why this arm now reads as the thing it is: run only where the real RAW
        // exists. It is the HELPER that was kept rather than the literal, because the round's two
        // other gated arms — `a_raw_only_pick_ships_its_cameras_preview_only_when_the_user_asks`
        // and `a_passenger_pick_ships_its_raws_preview_when_the_user_asks` — already call it, and
        // they are NAMED rather than pinned because an edit in this file moves a line number and
        // does not move a function (the 09-05 finder-citation rule, and tail 4's own lesson).
        if let Some(kit) = testkit_cr3() {
            let real = std::env::temp_dir().join(format!("falcon_web_psgr2_{}", std::process::id()));
            let _ = fs::remove_dir_all(&real);
            fs::create_dir_all(&real).unwrap();
            fs::copy(kit, real.join("IMG_0002.CR3")).unwrap();
            fs::write(real.join("IMG_0002.jpg"), &avif).unwrap();
            let rshots = falcon_decode::scan_folder(&real).expect("scan the real fixture");
            assert_eq!(rshots.len(), 1);
            assert!(rshots[0].jpg.is_some() && rshots[0].has_jpg, "the scan's name state");
            assert!(!falcon_decode::shot_by_bytes(&rshots[0]).has_jpg, "a real passenger, once checked");
            // ANTI-VACUITY: this RAW's preview really is decodable, so a run that does NOT skip
            // would have something to write. Without it the assert below could pass emptily.
            assert!(
                falcon_decode::decode_full_rgb(&rshots[0]).is_ok(),
                "the RAW's embedded preview decodes — which is exactly why the skip has to be right"
            );
            let rmarks = vec![MARK_FLAG; rshots.len()];
            let (rmsg, rerr) = export_web_run(
                &real, &rshots, &rmarks, 0, MARK_FLAG, 1600, 82, None, false, &HashMap::new(),
                None, falcon_decode::WebFormat::Jpeg, false, WebCollide::NotAsked, &progress,
            );
            let rwrote: Vec<String> = fs::read_dir(real.join("export"))
                .map(|rd| {
                    rd.filter_map(|e| e.ok())
                        .map(|e| e.file_name().to_string_lossy().into_owned())
                        .collect()
                })
                .unwrap_or_default();
            assert!(
                !rwrote.iter().any(|n| n.ends_with(".jpg")),
                "the RAW's unedited embedded preview must NOT ship as a deliverable, got {rwrote:?}"
            );
            assert!(!rerr, "the run must not fail: {rmsg}");
            assert!(rmsg.contains(" · 1 RAW-only skipped (edit from ./Picks first)"), "{rmsg}");
            let _ = fs::remove_dir_all(&real);
        } else {
            eprintln!("testkit RAW absent — the real-preview arm is skipped");
        }

        // ── ARM 2 (everywhere): the same class with a stand-in RAW ────────────────────────
        let base = std::env::temp_dir().join(format!("falcon_web_psgr_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        fs::write(base.join("IMG_0001.CR3"), b"a RAW nobody reads in this row").unwrap();
        fs::write(base.join("IMG_0001.jpg"), &avif).unwrap();

        let shots = falcon_decode::scan_folder(&base).expect("scan");
        assert_eq!(shots.len(), 1, "the RAW and its passenger are ONE shot");
        let s = &shots[0];
        // The fixture must actually BE a passenger, or the row proves nothing about the class.
        assert!(s.has_raw, "the RAW is there");
        assert!(s.jpg.is_some(), "the passenger file is on the shot (visible, deletable)");
        assert!(s.has_jpg, "the scan went by the name, so this pick's own check decides the arm");
        let s = falcon_decode::shot_by_bytes(s);
        assert!(!s.has_jpg, "…but it is not the PICTURE — this is the state the old test missed");
        assert!(!s.is_unsupported(), "and the shot is NOT unsupported: the RAW is the picture");

        let marks = vec![MARK_FLAG; shots.len()];
        let (msg, err) = export_web_run(
            &base, &shots, &marks, 0, MARK_FLAG, 1600, 82, None, false, &HashMap::new(),
            None, falcon_decode::WebFormat::Jpeg, false, WebCollide::NotAsked, &progress,
        );
        assert!(!err, "a skipped pick is not an error: {msg}");
        assert!(
            msg.contains(" · 1 RAW-only skipped (edit from ./Picks first)"),
            "the passenger is counted RAW-only and sent to ./Picks, like any other RAW: {msg}"
        );
        assert!(!msg.contains("unsupported skipped"), "it is not the unsupported case: {msg}");
        let wrote: Vec<String> = fs::read_dir(base.join("export"))
            .map(|rd| rd.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).collect())
            .unwrap_or_default();
        assert!(
            wrote.is_empty(),
            "NOTHING may be written: the only picture here is the RAW's unedited preview, {wrote:?}"
        );
        let _ = fs::remove_dir_all(&base);
    }
    
    /// v1.0.0-rc EXPORT FORMAT tail (§R-A A-R1) — **THE TWO SKIPS ARE ORDERED, AND THE ORDER IS THE
    /// ONLY THING THAT SEPARATES TWO SENTENCES THE USER READS.**
    ///
    /// `mint_finished` is the one producer of `(kind, has_jpg)` and its undecodable arm is
    /// `(SrcKind::Unsupported, false)`, so `Unsupported` IMPLIES `!has_jpg`. F5 put the `!has_jpg`
    /// test ABOVE the `is_unsupported()` test, which made the second arm unreachable: at `2a6eaf3` a
    /// SOLE-SOURCE undecodable file — AVIF/JXL bytes under a `.jpg` name, or an iPhone HEIC on a
    /// Windows box with no HEVC Image Extension — was counted `raw_only`, and the toast told its owner
    /// to "edit from ./Picks first" about a file that has no RAW anywhere and nothing in ./Picks.
    ///
    /// The row drives all four mint shapes through the REAL `export_web_run` in one folder, so the
    /// separation is measured rather than reasoned about, and it re-asks the collision scan the same
    /// question: its `deliverables` count must equal what the run actually wrote, or the overwrite
    /// modal is counting files the run will skip.
    ///
    /// RED-FIRST at `2a6eaf3` (the shipped order): the sole-source arm reddens on
    /// `unsupported == 1`, reading `left: 0`.
    ///
    /// FALSIFIERS (L28): swap the two `if` blocks in `export_web_run` back and the sole-source arm
    /// reddens; delete the `is_unsupported()` arm entirely and it reddens the same way; make the
    /// RAW-only arm `if !s.has_jpg && !s.is_unsupported()` instead and the row stays GREEN — which is
    /// correct, it is the other spelling of the same ruling.
    #[test]
    fn the_export_skip_arms_ask_the_narrower_question_first() {
        use std::fs;
        // ISO-BMFF AVIF magic — recognised as an image container, undecodable by this build.
        let mut avif = vec![0u8, 0, 0, 24];
        avif.extend_from_slice(b"ftypavif");
        avif.extend_from_slice(&[0, 0, 0, 0]);
        avif.extend_from_slice(b"mif1miaf");
        let progress = ExportProgress::default();
        
        // ONE folder, all four shapes the mint can produce:
        //   SOLO.avif         — undecodable, NO RAW            → unsupported
        //   RAWONLY.CR3       — a RAW with no finished file    → raw_only
        //   PSGR.CR3+PSGR.avif — a RAW with a dead sibling     → raw_only (kind == Jpeg, never Unsupported)
        //   REAL.jpg          — a decodable finished file      → written
        let base = std::env::temp_dir().join(format!("falcon_web_order_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        fs::write(base.join("SOLO.avif"), &avif).unwrap();
        fs::write(base.join("RAWONLY.CR3"), b"a RAW nobody decodes in this row").unwrap();
        fs::write(base.join("PSGR.CR3"), b"a RAW nobody decodes in this row").unwrap();
        fs::write(base.join("PSGR.avif"), &avif).unwrap();
        let real = falcon_decode::encode_jpeg_rgb(&[180u8; 8 * 8 * 3], 8, 8, 90).expect("a source");
        fs::write(base.join("REAL.jpg"), &real).unwrap();
        
        let shots = falcon_decode::scan_folder(&base).expect("scan");
        assert_eq!(shots.len(), 4, "four shots: the passenger's two files are ONE");
        // The fixture must really carry the four shapes, or the row proves nothing about the order.
        let by = |n: &str| shots.iter().find(|s| s.name == n).expect("the fixture shot");
        assert!(by("SOLO").is_unsupported() && !by("SOLO").has_raw, "SOLO is undecodable AND has no RAW");
        assert!(!by("RAWONLY").has_jpg && by("RAWONLY").has_raw && !by("RAWONLY").is_unsupported());
        assert!(by("PSGR").jpg.is_some() && !by("PSGR").has_jpg && !by("PSGR").is_unsupported(),
                "a passenger's kind is Jpeg — the RAW is its picture");
        assert!(by("REAL").has_jpg, "the one deliverable really is a picture");
        
        let marks = vec![MARK_FLAG; shots.len()];
        // THE SCAN'S PROMISE, asked BEFORE the run: it counts only what the run will write.
        let (hit, deliverables) =
            web_collision_scan(&base, &shots, &marks, MARK_FLAG, None, falcon_decode::WebFormat::Jpeg, false);
        assert_eq!((hit, deliverables), (0, 1), "the scan counts the ONE deliverable, not the three skips");
        
        let (msg, err) = export_web_run(
            &base, &shots, &marks, 0, MARK_FLAG, 1600, 82, None, false, &HashMap::new(),
            None, falcon_decode::WebFormat::Jpeg, false, WebCollide::NotAsked, &progress,
        );
        assert!(!err, "three documented skips are not an error: {msg}");
        
        // THE SEPARATION. The sole-source file is UNSUPPORTED — there is no RAW to send anyone to.
        assert!(
            msg.contains(" · 1 unsupported skipped"),
            "a file with no RAW anywhere must NOT be told to edit from ./Picks: {msg}"
        );
        // …and the RAW-only bucket holds exactly the two picks whose picture really is a RAW.
        assert!(
            msg.contains(" · 2 RAW-only skipped (edit from ./Picks first)"),
            "the RAW-only pick and the passenger are the RAW-only bucket, and only they: {msg}"
        );
        
        // The scan and the run agree on the denominator: one file written, one counted.
        let wrote: Vec<String> = fs::read_dir(base.join("export"))
            .map(|rd| {
                rd.filter_map(|e| e.ok())
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .filter(|n| n.ends_with(".jpg"))
                    .collect()
            })
            .unwrap_or_default();
        assert_eq!(wrote, vec!["REAL.jpg".to_string()], "exactly the deliverable the scan counted");
        assert_eq!(wrote.len(), deliverables, "the modal's M is the run's own write count");
        let _ = fs::remove_dir_all(&base);
    }

    /// Open-time check (2 November): **a pick made online-only since the answer is not opened by the
    /// export's own check.** The run's last look reports it, and nothing downloads.
    ///
    /// FALSIFIER (L28): remove the cloud guard on the check in the export loop. The check then reads
    /// the file (a download in real life), sees a passenger and counts it RAW-only, not cloud.
    #[test]
    fn a_pick_made_online_only_since_the_answer_is_not_checked_by_the_export() {
        use std::fs;
        let base = std::env::temp_dir().join(format!("falcon_web_ot_cloud_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        fs::write(base.join("IMG.CR3"), b"a RAW nobody reads in this row").unwrap();
        fs::write(base.join("IMG.jpg"), avif_bytes()).unwrap();
        let shots = falcon_decode::scan_folder(&base).expect("scan");
        assert!(shots[0].has_jpg, "the scan's name state, so the answer depends on the check");
        let marks = vec![MARK_FLAG; shots.len()];
        let deltas = HashMap::new();
        let progress = ExportProgress::default();
        let (msg, _) = export_web_run_with_decoder(
            WebRun {
                dir: &base, shots: &shots, marks: &marks, filt: 0, want: MARK_FLAG, long: 1600, quality: 82,
                wm: None, auto_orient: false, deltas: &deltas, suffix: None, fmt: falcon_decode::WebFormat::Jpeg,
                raw_policy: RawExportPolicy::Skip, collide: WebCollide::NotAsked,
                cloud_ok: HashSet::new(),
                is_cloud: |p| p.file_name().is_some_and(|n| n == "IMG.jpg"),
            },
            &progress,
            |_, _, _, _| panic!("nothing here is decoded"),
        );
        assert!(msg.contains(&clause_cloud_now(1)), "counted as only in the cloud now: {msg}");
        assert!(!msg.contains("RAW-only skipped"), "the check did not read it, so it isn't a passenger: {msg}");
        let _ = fs::remove_dir_all(&base);
    }

    /// An ISO-BMFF AVIF header — a container this build has no decoder for — for a file the camera
    /// would have called a JPEG. The 09-03 passenger fixture, shared by the rows below.
    fn avif_bytes() -> Vec<u8> {
        let mut v = vec![0u8, 0, 0, 24];
        v.extend_from_slice(b"ftypavif");
        v.extend_from_slice(&[0, 0, 0, 0]);
        v.extend_from_slice(b"mif1miaf");
        v
    }

    /// The owner's testkit RAW — a real Canon CR3 with a real embedded preview. Rows that need the
    /// preview to actually DECODE are gated on it, because the host suite must pass without the
    /// corpus; each of them carries a portable arm that proves the same arm moved.
    fn testkit_cr3() -> Option<&'static std::path::Path> {
        let p = crate::fixture_paths::standard_raw();
        p.is_file().then_some(p)
    }

    /// Every `.jpg`/`.png` file in `<dir>/export`, sorted — the deliverables the run actually left.
    fn web_deliverables(dir: &std::path::Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir.join("export"))
            .map(|rd| {
                rd.filter_map(|e| e.ok())
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .filter(|n| n.ends_with(".jpg") || n.ends_with(".png"))
                    .collect()
            })
            .unwrap_or_default();
        v.sort();
        v
    }

    /// queue 36 / R3 + R4 — **THE RAW-ONLY PICK IS SKIPPED UNTIL THE USER ASKS FOR IT, AND WHAT
    /// SHIPS THEN IS THE CAMERA'S OWN PREVIEW AT THE CAMERA'S OWN SIZE.**
    ///
    /// The owner ruled the ./export export's RAW-only skip into an opt-in: *"raw only is a rare case
    /// and exporting the embedded preview is not a bug, it is designed that way, but it would be
    /// helpful to let the user know this limitation"* — *"let the user toggle and default to off"*.
    /// So the round's whole behavioural claim is a DIFFERENTIAL over one bit, and this row is that
    /// differential: ONE folder, one `export_web_run`, run twice, with `include_raw_only` the only
    /// thing that changes between them.
    ///
    /// THE NEVER-UPSCALE PROOF is the second half, and it is why the ON cell asks for `long =
    /// 100000` (the sheet's "Full" stop). A camera preview is whatever the camera embedded, and
    /// `export_web_image`'s early return is the only thing between "Full" and a 100 000 px
    /// upscale of a small proxy. The assertion is not a constant: it is the deliverable's own SOF
    /// dimensions, read back through `source_dimensions`, against what `decode_full_rgb` says the
    /// RAW's largest embedded preview measures. `auto_orient` is `false` so no rotation can turn
    /// the pair into a transposed near-miss.
    ///
    /// RED-FIRST (the shipped arm, `if !s.has_jpg { raw_only += 1; continue; }`): the ON cell
    /// reddens on the deliverable count — `the toggle must let the RAW-only pick through:
    /// left: ["PAIR.jpg"] right: ["PAIR.jpg", "RAWONLY.jpg"]`.
    ///
    /// FALSIFIERS (L28): drop the `include_raw_only &&` term from the run's arm and the OFF cell
    /// reddens (the RAW-only pick ships when nobody asked); drop the `raw_only_pick(s)` term and
    /// the portable arm's sole-source cell reddens; remove `export_web_image`'s never-upscale
    /// early return and the dimension pair reddens with the preset's own long edge.
    #[test]
    fn a_raw_only_pick_ships_its_cameras_preview_only_when_the_user_asks() {
        use std::fs;
        let progress = ExportProgress::default();

        // ── ARM 1 (testkit-gated): A REAL RAW, SO THE PREVIEW REALLY DECODES ────────────────
        if let Some(kit) = testkit_cr3() {
            let base = std::env::temp_dir().join(format!("falcon_web_rawonly_{}", std::process::id()));
            let _ = fs::remove_dir_all(&base);
            fs::create_dir_all(&base).unwrap();
            // The RAW-only pick: the testkit CR3, COPIED — the owner's corpus is read-only and is
            // never exported into in place.
            fs::copy(kit, base.join("RAWONLY.CR3")).unwrap();
            // …beside an unrelated ordinary picture, so every cell below has a control: whatever
            // the toggle says, THIS file is a deliverable and the counts have something to be
            // measured against.
            let real = falcon_decode::encode_jpeg_rgb(&[140u8; 8 * 8 * 3], 8, 8, 90).expect("a source");
            fs::write(base.join("PAIR.jpg"), &real).unwrap();

            let shots = falcon_decode::scan_folder(&base).expect("scan");
            assert_eq!(shots.len(), 2, "one RAW-only shot and one ordinary picture");
            let raw = shots.iter().find(|s| s.name == "RAWONLY").expect("the RAW-only shot");
            assert!(raw_only_pick(raw), "the fixture really is a RAW-only pick");
            // ANTI-VACUITY: the preview decodes, so an ON run has something to write. Also the
            // ground truth the never-upscale assertion is measured against.
            let (_, pw, ph) = falcon_decode::decode_full_rgb(raw).expect("the embedded preview decodes");
            let marks = vec![MARK_FLAG; shots.len()];

            // ── OFF: today's behaviour, exactly ────────────────────────────────────────────
            let (msg, err) = export_web_run(
                &base, &shots, &marks, 0, MARK_FLAG, 1600, 82, None, false, &HashMap::new(),
                None, falcon_decode::WebFormat::Jpeg, false, WebCollide::NotAsked, &progress,
            );
            assert!(!err, "a documented skip is not an error: {msg}");
            assert_eq!(
                web_deliverables(&base),
                vec!["PAIR.jpg".to_string()],
                "OFF: only the finished picture ships"
            );
            assert!(
                msg.contains(" · 1 RAW-only skipped (edit from ./Picks first)"),
                "OFF: the sentence still sends the photographer to ./Picks: {msg}"
            );
            assert!(!msg.contains("from camera previews"), "OFF: nothing came from a preview: {msg}");

            // ── ON: the same folder, the same run, one bit flipped ─────────────────────────
            let _ = fs::remove_dir_all(base.join("export"));
            let (msg, err) = export_web_run(
                &base, &shots, &marks, 0, MARK_FLAG, 100_000, 82, None, false, &HashMap::new(),
                None, falcon_decode::WebFormat::Jpeg, true, WebCollide::NotAsked, &progress,
            );
            assert!(!err, "the opt-in run must not fail: {msg}");
            assert_eq!(
                web_deliverables(&base),
                vec!["PAIR.jpg".to_string(), "RAWONLY.jpg".to_string()],
                "the toggle must let the RAW-only pick through"
            );
            assert!(msg.contains(" · 1 from camera previews"), "ON: the sentence says so: {msg}");
            assert!(
                !msg.contains("RAW-only skipped"),
                "ON: nothing was skipped, so nothing may claim it was: {msg}"
            );

            // …and the deliverable is a JPEG whose pixels are the camera's preview, NOT UPSCALED
            // to the "Full" stop's 100 000 px.
            let out = base.join("export").join("RAWONLY.jpg");
            let bytes = fs::read(&out).expect("the run wrote ./export/RAWONLY.jpg");
            assert!(bytes.starts_with(&[0xFF, 0xD8]), "…and it is really a JPEG (SOI)");
            let back = falcon_decode::scan_folder(&base.join("export")).expect("scan the deliverables");
            let dim = back
                .iter()
                .find(|s| s.name == "RAWONLY")
                .and_then(falcon_decode::source_dimensions)
                .expect("the deliverable's own SOF");
            assert_eq!(
                dim,
                (pw, ph),
                "a camera preview is never upscaled: the deliverable is the preview's own size"
            );
            let _ = fs::remove_dir_all(&base);
        } else {
            eprintln!("testkit RAW absent — the real-preview cells are skipped");
        }

        // ── ARM 2 (everywhere): THE ARM MOVED, proved without a decodable RAW ───────────────
        //
        // A stand-in RAW cannot produce a preview, so this arm cannot show what SHIPS — but it can
        // show, portably, that the toggle decides whether the run ever gets as far as asking. OFF
        // the shot is skipped before any decode; ON it reaches the decode and fails there, which is
        // a different sentence and a different counter. And the third shot pins the predicate's
        // other term: a SOLE-SOURCE undecodable file has no RAW to read a preview out of, so it is
        // never admitted by this toggle however it is set.
        let base = std::env::temp_dir().join(format!("falcon_web_rawarm_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        fs::write(base.join("RAWONLY.CR3"), b"a RAW with no preview in it").unwrap();
        fs::write(base.join("SOLO.avif"), avif_bytes()).unwrap();
        let shots = falcon_decode::scan_folder(&base).expect("scan");
        assert_eq!(shots.len(), 2);
        let marks = vec![MARK_FLAG; shots.len()];

        let (msg_off, _) = export_web_run(
            &base, &shots, &marks, 0, MARK_FLAG, 1600, 82, None, false, &HashMap::new(),
            None, falcon_decode::WebFormat::Jpeg, false, WebCollide::NotAsked, &progress,
        );
        assert!(msg_off.contains(" · 1 RAW-only skipped"), "OFF: skipped before any decode: {msg_off}");
        assert!(!msg_off.contains("FAILED"), "OFF: nothing was decoded, so nothing failed: {msg_off}");

        let (msg_on, _) = export_web_run(
            &base, &shots, &marks, 0, MARK_FLAG, 1600, 82, None, false, &HashMap::new(),
            None, falcon_decode::WebFormat::Jpeg, true, WebCollide::NotAsked, &progress,
        );
        assert!(
            !msg_on.contains("RAW-only skipped"),
            "ON: the arm let it through — it is no longer a skip: {msg_on}"
        );
        assert!(
            msg_on.contains(" · 1 FAILED (see log)"),
            "ON: it reached the decode, which is the whole difference this arm can see: {msg_on}"
        );
        // THE PREDICATE'S SECOND TERM, both ways: the sole-source undecodable file has no RAW, so
        // it stays `unsupported` whatever the toggle says — it is not a bucket the opt-in reaches.
        for m in [&msg_off, &msg_on] {
            assert!(m.contains(" · 1 unsupported skipped"), "a file with no RAW is never admitted: {m}");
        }
        assert!(web_deliverables(&base).is_empty(), "and neither run wrote anything");
        let _ = fs::remove_dir_all(&base);
    }

    /// queue 36 / R5 — **A PASSENGER IS A RAW-ONLY PICK FOR THE OPT-IN TOO.**
    ///
    /// `a_passenger_pick_is_skipped_by_the_web_export_not_shipped_as_a_preview` (unchanged by this
    /// round) pins the OFF direction: a RAW carrying an undecodable same-stem sibling —
    /// `jpg: Some(..)`, `has_jpg == false` — is skipped, and the 09-03 rule is why the skip reads
    /// `has_jpg` rather than `jpg`. This row is the other direction, and the reason it exists
    /// separately is that a passenger is exactly where a `jpg`-shaped predicate would give the
    /// WRONG answer twice: `raw_only_pick` must admit it (its picture is the RAW), and the
    /// deliverable must land under the passenger's own stem with the preview's pixels in it.
    ///
    /// Testkit-gated for the same reason arm 1 above is: only a real RAW has a preview to ship.
    ///
    /// RED-FIRST (the shipped arm): `the passenger's own stem carries the deliverable:
    /// left: [] right: ["IMG_0002.jpg"]`.
    ///
    /// FALSIFIER (L28): spell `raw_only_pick` as `s.jpg.is_none() && s.raw.is_some()` and this row
    /// reddens on the same assert — a passenger has a `jpg`, so the opt-in would silently refuse
    /// the one bucket it was ruled for.
    #[test]
    fn a_passenger_pick_ships_its_raws_preview_when_the_user_asks() {
        use std::fs;
        let Some(kit) = testkit_cr3() else {
            eprintln!("testkit RAW absent — the passenger opt-in row is skipped");
            return;
        };
        let base = std::env::temp_dir().join(format!("falcon_web_psgron_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        fs::copy(kit, base.join("IMG_0002.CR3")).unwrap();
        fs::write(base.join("IMG_0002.avif"), avif_bytes()).unwrap();

        let shots = falcon_decode::scan_folder(&base).expect("scan");
        assert_eq!(shots.len(), 1, "the RAW and its passenger are ONE shot");
        let s = &shots[0];
        assert!(s.jpg.is_some() && !s.has_jpg, "a real passenger, minted by the scan");
        assert!(raw_only_pick(s), "…and THE ONE PREDICATE admits it: its picture is the RAW");

        let marks = vec![MARK_FLAG; shots.len()];
        let progress = ExportProgress::default();
        let (msg, err) = export_web_run(
            &base, &shots, &marks, 0, MARK_FLAG, 1600, 82, None, false, &HashMap::new(),
            None, falcon_decode::WebFormat::Jpeg, true, WebCollide::NotAsked, &progress,
        );
        assert!(!err, "the opt-in run must not fail: {msg}");
        assert_eq!(
            web_deliverables(&base),
            vec!["IMG_0002.jpg".to_string()],
            "the passenger's own stem carries the deliverable"
        );
        assert!(msg.contains(" · 1 from camera previews"), "…counted as what it is: {msg}");
        assert!(!msg.contains("RAW-only skipped"), "…and not as a skip: {msg}");
        // The deliverable is the RAW's picture, not the dead sibling's bytes handed through.
        let bytes = fs::read(base.join("export").join("IMG_0002.jpg")).expect("the deliverable");
        assert!(bytes.starts_with(&[0xFF, 0xD8]), "a JPEG, not the AVIF beside it");
        assert!(
            !bytes.windows(4).any(|w| w == b"ftyp"),
            "…and it is not the passenger's own bytes copied through"
        );
        let _ = fs::remove_dir_all(&base);
    }

    /// queue 36 / R6 — **THE COLLISION SCAN'S MEMBERSHIP MOVES WITH THE RUN'S ARM.**
    ///
    /// F5's own rule, one round later and in the other direction. The pre-run scan answers "N of M
    /// already exist" BEFORE any decode; if its membership predicate and the run's skip disagree,
    /// the modal is a question about a different run. OFF, a RAW-only pick is not a deliverable, so
    /// a `<stem>.jpg` sitting in ./export is not a collision and does not belong in M. ON, it is both.
    ///
    /// It needs no decodable RAW: the scan decides membership from the shot's own fields and the
    /// destination listing, and never opens a source. So this row runs everywhere.
    ///
    /// RED-FIRST (the scan's shipped `!s.has_jpg` membership): the ON cell reddens —
    /// `ON, the same folder is a collision and a deliverable: left: (1, 1) right: (2, 2)`.
    ///
    /// FALSIFIER (L28): drop `include_raw_only` from `web_collision_scan` and the ON cell reddens;
    /// make the run's arm ignore it instead and the run/scan agreement assert at the foot reddens.
    #[test]
    fn the_collision_scan_counts_a_raw_only_pick_exactly_when_the_run_would_write_it() {
        use std::fs;
        let base = std::env::temp_dir().join(format!("falcon_web_rawscan_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("export")).unwrap();
        fs::write(base.join("RAWONLY.CR3"), b"a RAW this row never opens").unwrap();
        let real = falcon_decode::encode_jpeg_rgb(&[90u8; 8 * 8 * 3], 8, 8, 90).expect("a source");
        fs::write(base.join("PAIR.jpg"), &real).unwrap();
        // ./export already holds a deliverable under BOTH stems, so the two cells differ only in
        // whether the RAW-only one is a file this run would touch.
        fs::write(base.join("export").join("RAWONLY.jpg"), b"an earlier preview export").unwrap();
        fs::write(base.join("export").join("PAIR.jpg"), b"an earlier deliverable").unwrap();

        let shots = falcon_decode::scan_folder(&base).expect("scan");
        assert_eq!(shots.len(), 2);
        let marks = vec![MARK_FLAG; shots.len()];
        let scan = |on: bool| {
            web_collision_scan(&base, &shots, &marks, MARK_FLAG, None, falcon_decode::WebFormat::Jpeg, on)
        };
        assert_eq!(
            scan(false),
            (1, 1),
            "OFF, the RAW-only pick is neither a deliverable nor a collision — only the pair is"
        );
        assert_eq!(
            scan(true),
            (2, 2),
            "ON, the same folder is a collision and a deliverable"
        );

        // …AND THE RUN AGREES WITH THE NUMBER THE MODAL WOULD HAVE SHOWN. `deliverables` is the
        // modal's M, so it must equal what a run over a clean ./export actually writes; the scan is
        // asked here with a stand-in RAW, so the OFF direction is the one this arm can complete.
        let _ = fs::remove_dir_all(base.join("export"));
        let progress = ExportProgress::default();
        let (msg, _) = export_web_run(
            &base, &shots, &marks, 0, MARK_FLAG, 1600, 82, None, false, &HashMap::new(),
            None, falcon_decode::WebFormat::Jpeg, false, WebCollide::NotAsked, &progress,
        );
        assert!(!msg.is_empty());
        assert_eq!(
            web_deliverables(&base).len(),
            scan(false).1,
            "the modal's M is the run's own write count, OFF"
        );
        let _ = fs::remove_dir_all(&base);
    }

    /// queue 36 / R7 — **THE ROW'S THREE STRINGS, AND THE ONE PREDICATE ON EVERY SHAPE THE MINT
    /// CAN PRODUCE.**
    ///
    /// The strings are on the round's owner-veto list, so they are pinned verbatim: a wording
    /// change has to come through this row and therefore through the list.
    ///
    /// THE PREDICATE HALF IS DRIVEN BY THE PRODUCTION SCANNER, not by hand-built `Shot`s. Every
    /// shape comes out of one real `scan_folder` over one real folder, so the five states are the
    /// five `mint_finished` can actually mint (`the_mint_has_four_arms_and_only_one_of_them_is_a_
    /// passenger`, falcon-decode) rather than five states a reader believes it can. That matters
    /// most for the two the predicate must SEPARATE and that no name distinguishes: a PASSENGER
    /// (undecodable sibling, RAW beside it → the RAW is the picture → admitted) and a SOLE-SOURCE
    /// undecodable file (no RAW → nothing to preview → refused).
    ///
    /// RED-FIRST: with `raw_only_pick` spelled `s.jpg.is_none()` the passenger cell reddens —
    /// `PSGR: a passenger's picture is the RAW, so it is a RAW-only pick`.
    ///
    /// FALSIFIERS (L28): drop the `raw.is_some()` term and the SOLO cell reddens; drop the `!` from
    /// `!s.has_jpg` and PAIR and JPGONLY redden; change any of the three strings and its own
    /// assert reddens with the new text.
    #[test]
    fn the_raw_only_row_composes_its_own_strings() {
        use std::fs;
        // (1) THE STRINGS, verbatim (§1.D / §4 — the owner-veto list).
        assert_eq!(include_raw_only_label(1), "Include 1 RAW-only photo?");
        assert_eq!(include_raw_only_label(2), "Include 2 RAW-only photos?");
        assert_eq!(include_raw_only_label(0), "Include 0 RAW-only photos?", "the plural is count-driven");
        assert_eq!(
            RAW_ONLY_CAPTION,
            "Uses each camera's built-in preview, not a developed RAW. Some cameras embed a small \
             one, and it is never upscaled."
        );
        assert_eq!(web_preview_log_suffix(true), " [camera preview]");
        assert_eq!(web_preview_log_suffix(false), "", "an ordinary deliverable says nothing extra");
        // The label is the rejects row's shape in a different noun — the owner asked for "similar
        // to the export with rejected image case", and that similarity is a property, not a habit.
        for n in [1usize, 2, 7] {
            let (a, b) = (include_rejects_label(n), include_raw_only_label(n));
            assert_eq!(
                a.replace("rejected photo", "X").replace("photos", "Xs"),
                b.replace("RAW-only photo", "X").replace("photos", "Xs"),
                "the two run-scoped questions are one sentence shape at n = {n}"
            );
        }

        // (2) THE PREDICATE, over every shape the scanner can mint.
        let base = std::env::temp_dir().join(format!("falcon_rawpick_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        let real = falcon_decode::encode_jpeg_rgb(&[70u8; 8 * 8 * 3], 8, 8, 90).expect("a source");
        fs::write(base.join("PAIR.CR3"), b"a RAW").unwrap();
        fs::write(base.join("PAIR.jpg"), &real).unwrap(); // RAW + decodable finished file
        fs::write(base.join("JPGONLY.jpg"), &real).unwrap(); // a finished file, no RAW
        fs::write(base.join("RAWONLY.CR3"), b"a RAW").unwrap(); // no finished file at all
        fs::write(base.join("PSGR.CR3"), b"a RAW").unwrap();
        fs::write(base.join("PSGR.avif"), avif_bytes()).unwrap(); // undecodable sibling → passenger
        fs::write(base.join("SOLO.avif"), avif_bytes()).unwrap(); // undecodable ALONE → no RAW

        let shots = falcon_decode::scan_folder(&base).expect("scan");
        assert_eq!(shots.len(), 5, "five shots: the pair and the passenger are one each");
        let pick = |n: &str| {
            let s = shots.iter().find(|s| s.name == n).unwrap_or_else(|| panic!("{n} is in the fixture"));
            raw_only_pick(s)
        };
        assert!(!pick("PAIR"), "PAIR: the finished file IS the picture");
        assert!(!pick("JPGONLY"), "JPGONLY: nothing RAW about it");
        assert!(pick("RAWONLY"), "RAWONLY: the RAW is the picture");
        assert!(pick("PSGR"), "PSGR: a passenger's picture is the RAW, so it is a RAW-only pick");
        assert!(
            !pick("SOLO"),
            "SOLO: an undecodable file with no RAW has no preview to ship — the opt-in never reaches it"
        );
        let _ = fs::remove_dir_all(&base);
    }

    /// queue 36 / R8 — **NOTHING ABOUT THIS ANSWER PERSISTS.**
    ///
    /// It is a property of the SET being exported, not of the OUTPUT, so it is neither a Setting
    /// nor part of a preset's recipe: a preset is "a COMPLETE recipe" (#3) of what the files will
    /// be, and "was there a RAW-only pick in the folder I happened to have open" is not that. The
    /// contract the user is owed is the opposite of persistence — the answer resets to OFF on
    /// every open of the sheet (`changed export-open`, ledger L18/L43), so an accidental yes can
    /// never govern the next batch.
    ///
    /// ASSERTED AGAINST REAL JSON rather than by reading the structs, because "the field is not
    /// there" is a claim about what gets WRITTEN — a `#[serde(skip)]` field would satisfy a grep
    /// and still be wrong about what a preset carries between machines.
    ///
    /// FALSIFIER (L28): add an `include_raw_only` field to `Settings` or to `WmPreset` and the
    /// matching assert reddens by naming the key it found.
    #[test]
    fn the_raw_only_answer_is_never_written_to_disk() {
        let keys = |json: &str| -> Vec<String> {
            serde_json::from_str::<serde_json::Value>(json)
                .expect("valid JSON")
                .as_object()
                .expect("an object")
                .keys()
                .cloned()
                .collect()
        };
        let s = serde_json::to_string(&Settings::default()).expect("settings serialise");
        let p = serde_json::to_string(&WmPreset::default()).expect("preset serialise");
        for (what, json) in [("settings.json", &s), ("a saved preset", &p)] {
            let found: Vec<String> = keys(json)
                .into_iter()
                .filter(|k| k.contains("raw_only") || k.contains("include_raw") || k.contains("camera_preview")
                    || k.contains("raw_export") || k == "raw_policy")
                .collect();
            assert!(
                found.is_empty(),
                "the RAW-only answer is per-run and must not be stored in {what}, found {found:?}"
            );
        }
        // …and the two keys that DO belong to the output are still there, so the row cannot pass by
        // the structs having lost their serialisation altogether.
        assert!(keys(&p).contains(&"format".to_string()), "a preset still carries its format");
        assert!(keys(&s).contains(&"out_format".to_string()), "settings still carry the format");
    }

    /// W2-4 / spec R-C: the per-verdict merge, all four arms, in ONE walk with a prior map that
    /// distinguishes them. FALSIFIER (L28): make `Skip` overwrite unconditionally and the
    /// carry-forward row reddens (the record's mtime would become the RE-RUN's time, so an edited
    /// file would silently re-certify as unchanged); make `Failed` a no-op and its row reddens;
    /// make `Attention` write and the truncated-file row reddens — the manifest would certify a
    /// file the copier explicitly refused to touch.
    #[test]
    fn the_manifest_merge_honours_every_verdict() {
        let mut prev: BTreeMap<String, ManifestRec> = BTreeMap::new();
        prev.insert("carried.jpg".into(), ManifestRec { size: 10, mtime: Some(1000) });
        prev.insert("bad.jpg".into(), ManifestRec { size: 20, mtime: Some(2000) });
        prev.insert("gone.jpg".into(), ManifestRec { size: 30, mtime: Some(3000) });
        let runs = vec![
            ("fresh.jpg".to_string(), ManifestOutcome::Ok, Some(ManifestRec { size: 40, mtime: Some(4000) })),
            // a Skip over an entry we ALREADY have: the prior record stands.
            ("carried.jpg".to_string(), ManifestOutcome::Skip, Some(ManifestRec { size: 10, mtime: Some(9999) })),
            // a Skip over an entry we do NOT have: adopt the destination's current stat.
            ("adopted.jpg".to_string(), ManifestOutcome::Skip, Some(ManifestRec { size: 50, mtime: Some(5000) })),
            ("bad.jpg".to_string(), ManifestOutcome::Attention, None),
            ("gone.jpg".to_string(), ManifestOutcome::Failed, None),
        ];
        merge_manifest(&mut prev, &runs);
        assert_eq!(prev.get("fresh.jpg"), Some(&ManifestRec { size: 40, mtime: Some(4000) }), "Ok records the destination");
        assert_eq!(prev.get("carried.jpg"), Some(&ManifestRec { size: 10, mtime: Some(1000) }), "Skip carries the PRIOR entry");
        assert_eq!(prev.get("adopted.jpg"), Some(&ManifestRec { size: 50, mtime: Some(5000) }), "Skip with no prior adopts the stat");
        assert_eq!(prev.get("bad.jpg"), Some(&ManifestRec { size: 20, mtime: Some(2000) }), "Attention never certifies");
        assert_eq!(prev.get("gone.jpg"), None, "Failed REMOVES — a re-copy must read as New");
        assert_eq!(prev.len(), 4);
        // v0.8.131 (J13 / F4 f18): Ok with a FAILED STAT removes the entry. Keeping the prior one
        // would certify the PREVIOUS file's size for bytes we just overwrote, and the next
        // "Select new / edited" would compare the user's fresh file against a stranger's stat.
        // FALSIFIER (L28): make the `None` arm a no-op (the v0.8.130 body) and this row reddens.
        let mut prev2: BTreeMap<String, ManifestRec> = BTreeMap::new();
        prev2.insert("rewritten.jpg".into(), ManifestRec { size: 11, mtime: Some(7) });
        merge_manifest(&mut prev2, &[("rewritten.jpg".to_string(), ManifestOutcome::Ok, None)]);
        assert_eq!(prev2.get("rewritten.jpg"), None, "fresh bytes we could not stat certify NOTHING");
    }

    /// W2-4: New / Edited / Unchanged, over a shot whose two files are known, half-known and
    /// unknown.
    ///
    /// FALSIFIER (L28) -- v0.8.132 (J16 (c)): REWRITTEN, because the old wording named a mutation
    /// this function cannot express. `export_verdict` is handed a manifest and the LIVE DESTINATION
    /// stats and nothing else -- there is no source stat in its signature to swap in, so "compare
    /// against the SOURCE stat instead" was a falsifier nobody could have run. What actually
    /// reddens: make the `None` manifest arm fall through instead of returning `New` and the two
    /// New rows redden; drop the `l != rec` comparison and both Edited rows redden; treat a `None`
    /// live stat as evidence of an edit and the unreadable-file row reddens (a locked file would be
    /// reported as edited). The DESTINATION-not-source discipline is held one level up, by
    /// `shot_dest_names`, and has its own row below.
    #[test]
    fn the_export_verdict_separates_new_from_edited() {
        let mut man: BTreeMap<String, ManifestRec> = BTreeMap::new();
        man.insert("A.jpg".into(), ManifestRec { size: 100, mtime: Some(10) });
        man.insert("A.cr3".into(), ManifestRec { size: 900, mtime: Some(10) });
        let same = |n: &str, s: u64, t: i64| (n.to_string(), Some(ManifestRec { size: s, mtime: Some(t) }));
        assert_eq!(
            export_verdict(&man, &[same("A.jpg", 100, 10), same("A.cr3", 900, 10)]),
            ExportVerdict::Unchanged
        );
        assert_eq!(export_verdict(&man, &[same("A.jpg", 100, 77)]), ExportVerdict::Edited, "mtime moved");
        assert_eq!(export_verdict(&man, &[same("A.jpg", 101, 10)]), ExportVerdict::Edited, "size moved");
        assert_eq!(export_verdict(&man, &[same("B.jpg", 5, 5)]), ExportVerdict::New, "Falcon never put B here");
        assert_eq!(
            export_verdict(&man, &[same("A.jpg", 100, 10), same("B.jpg", 5, 5)]),
            ExportVerdict::New,
            "one unknown file makes the whole shot New"
        );
        assert_eq!(
            export_verdict(&man, &[("A.jpg".to_string(), None)]),
            ExportVerdict::Unchanged,
            "an unreadable stat is not evidence of an edit"
        );
        assert_eq!(export_verdict(&man, &[]), ExportVerdict::Unchanged, "a shot with no files is not New");
        assert_eq!(select_new_edited_toast(0, 0), "Nothing new or edited in this folder");
        assert_eq!(select_new_edited_toast(3, 2), "Selected 3 new + 2 edited (by size/date)");
        // The greyed row EXPLAINS itself (L15) — a disabled row with no reason is the defect.
        // v0.8.131 (F-P2 rule 1 / J13): three states, three labels, every one of them naming the
        // COMMAND first. The "(by size/date)" honesty rides `select_new_edited_toast` instead —
        // asserted directly below, so shortening the label did not shorten the truth.
        assert_eq!(select_new_edited_label(ManifestState::Ok), "Select new / edited");
        assert_eq!(select_new_edited_label(ManifestState::Absent), "Select new / edited (no record)");
        assert_eq!(select_new_edited_label(ManifestState::Unreadable), "Select new / edited (unreadable)");
        for st in [ManifestState::Ok, ManifestState::Absent, ManifestState::Unreadable] {
            let l = select_new_edited_label(st);
            assert!(l.starts_with("Select new / edited"), "a greyed row still names its command: {l}");
            assert!(!l.ends_with('…'), "an ellipsis promises a dialog in this menu's grammar: {l}");
        }
        assert_ne!(select_new_edited_label(ManifestState::Absent), select_new_edited_label(ManifestState::Unreadable));
        assert!(select_new_edited_toast(0, 3).contains("by size/date"), "the caveat lives where the claim is made");
    }

    /// v0.8.132 (J16 (c)): THE STATS ARE THE DESTINATION FILE'S.
    ///
    /// `export_verdict` compares a manifest against whatever it is handed. The promise that what it
    /// is handed describes the file IN THE OUTPUT FOLDER — never the source it was made from —
    /// lives in this one function, which pairs each basename with `stat_rec` OF THAT SAME PATH. (On
    /// the Select-new/edited route the open folder IS the output folder, which is why the shot's
    /// own paths are the destination paths.)
    ///
    /// FALSIFIER (L28): pair the JPG's basename with the RAW's path (the "one stat per shot"
    /// simplification) and the ordering row reddens; drop `.file_name()` and the names arrive as
    /// full paths, which match no manifest key, so every shot in a Falcon-exported folder would
    /// classify as New — the row below pins basenames for exactly that reason.
    #[test]
    fn shot_dest_names_pairs_each_output_basename_with_its_own_stat() {
        let pair = Shot {
            id: 0,
            name: "A".to_string(),
            has_raw: true,
            has_jpg: true,
            raw: Some(std::path::PathBuf::from("C:/shoot/Picks/A.cr3")),
            jpg: Some(std::path::PathBuf::from("C:/shoot/Picks/A.jpg")),
            kind: SrcKind::Jpeg,
            cloud_placeholder: false,
            sniffed: None,
        };
        let v = shot_dest_names(&pair);
        assert_eq!(v.len(), 2, "both members of the capture occupy the destination");
        assert_eq!(v[0].0, "A.jpg", "BASENAMES, JPG first — a manifest is keyed on the name in the folder");
        assert_eq!(v[1].0, "A.cr3");
        assert!(
            v.iter().all(|(_, st)| st.is_none()),
            "no such file on disk ⇒ None, never a fabricated record (and None is never evidence of an edit)"
        );
        // a JPG-only shot occupies one name, not two — the RAW slot is absent, not empty-stringed
        let jpg_only = Shot { has_raw: false, raw: None, ..pair.clone() };
        assert_eq!(shot_dest_names(&jpg_only).len(), 1);
        assert_eq!(shot_dest_names(&jpg_only)[0].0, "A.jpg");
        let none = Shot { has_jpg: false, jpg: None, ..jpg_only.clone() };
        assert!(shot_dest_names(&none).is_empty(), "a shot with no files occupies nothing");
    }

    /// W2-4, THE R-C EXCLUSION FALSIFIER: a copy to ./Picks leaves a manifest; a MOVE to ./Rejected
    /// leaves none. Same function, same folder, one parameter apart — so this is a differential,
    /// not a tautology.
    ///
    /// Why it matters: Empty-to-Bin recycles every top-level FILE in ./Rejected. A manifest there
    /// would be recycled by it, would keep `count-bin > 0` armed for ever and would corrupt the
    /// number its confirm dialog leads with.
    ///
    /// FALSIFIER (L28): pass `true` at the move call site in main.rs (or ignore the parameter in
    /// `export_marked`) and the ./Rejected assert reddens.
    #[test]
    fn a_picks_run_writes_a_manifest_and_a_move_run_does_not() {
        let dir = std::env::temp_dir().join(format!("falcon_mani_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let jpg = dir.join("A.jpg");
        std::fs::write(&jpg, vec![7u8; 128]).unwrap();
        let keep = dir.join("B.jpg");
        std::fs::write(&keep, vec![9u8; 64]).unwrap();
        let shots = [shot(0, "A", Some(jpg.clone()), None), shot(1, "B", Some(keep.clone()), None)];
        let never = AtomicBool::new(false);
        // (1) the COPY: A is flagged, B is rejected.
        let (ok, ..) = export_marked(
            &dir, &shots, &[MARK_FLAG, MARK_REJECT], MARK_FLAG, PICKS_SUBFOLDER, false,
            CopyContent::Both, &never, true,
        );
        assert_eq!(ok, 1);
        let picks = dir.join(PICKS_SUBFOLDER);
        let man = read_export_manifest(&picks).expect("./Picks carries a manifest");
        assert_eq!(man.files.len(), 1, "one destination FILE, one entry");
        let rec = man.files.get("A.jpg").expect("keyed by destination file name");
        assert_eq!(rec.size, 128, "the DESTINATION's stat, taken after the rename to final");
        assert!(!man.falcon.is_empty(), "the record names the build that wrote it");
        // (2) the MOVE to ./Rejected, same body, manifest OFF.
        let (mok, ..) = export_marked(
            &dir, &shots, &[MARK_FLAG, MARK_REJECT], MARK_REJECT, "Rejected", true,
            CopyContent::Both, &never, false,
        );
        assert_eq!(mok, 1);
        assert!(dir.join("Rejected").join("B.jpg").exists(), "the move really ran");
        assert!(
            !dir.join("Rejected").join(EXPORT_MANIFEST_FILE).exists(),
            "./Rejected must NEVER carry a manifest — Empty→Bin would recycle it and arm itself for ever"
        );
        assert!(read_export_manifest(&dir.join("Rejected")).is_none());
        // (3) a re-run SKIPS and the entry survives with its ORIGINAL mtime, then a deleted
        // deliverable is PRUNED at the next write.
        let before = *rec;
        let _ = export_marked(
            &dir, &shots, &[MARK_FLAG, MARK_REJECT], MARK_FLAG, PICKS_SUBFOLDER, false,
            CopyContent::Both, &never, true,
        );
        let man2 = read_export_manifest(&picks).expect("still there after a skip run");
        assert_eq!(man2.files.get("A.jpg"), Some(&before), "a Skip carries the original record forward");
        std::fs::remove_file(picks.join("A.jpg")).unwrap();
        write_export_manifest(&picks, &[("ghost.jpg".to_string(), ManifestOutcome::Attention, None)]);
        let man3 = read_export_manifest(&picks).expect("rewritten");
        assert!(man3.files.is_empty(), "entries whose file has left the folder are pruned at the next write");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// COPY PICKS' PROGRESS CARD, THE PHOTO VIEW'S RUN (the owner, 6 December 2026: "when doing copy picks there's no
    /// progress bar like export, add it"): the press starts the card at 0 of the marked photos, as Copy picks
    /// (`ExportProgress::begin_copy`, in `transfers::copy_picks`); the worker's copy counts each marked photo whatever
    /// became of its files (one copied, one with no file of the chosen kind) and passes over the unmarked one; the
    /// worker's `RunGuard` ends the card as Export's ends.
    ///
    /// FALSIFIER (run red): `file_transfer.rs`, `export_marked_counted`: no `_done` count ("each marked photo counted").
    #[test]
    fn the_photo_view_s_copy_picks_counts_each_marked_photo_on_the_progress_card() {
        let dir = std::env::temp_dir().join(format!("falcon_copycard_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (a, c, d) = (dir.join("A.jpg"), dir.join("C.dng"), dir.join("D.jpg"));
        std::fs::write(&a, vec![7u8; 128]).unwrap();
        std::fs::write(&c, vec![8u8; 64]).unwrap();
        std::fs::write(&d, vec![9u8; 32]).unwrap();
        let shots = [shot(0, "A", Some(a), None), shot(1, "C", None, Some(c)), shot(2, "D", Some(d), None)];
        let progress = std::sync::Arc::new(ExportProgress::default());
        progress.begin_copy(2);
        assert!(progress.running.load(Ordering::SeqCst) && progress.copying.load(Ordering::SeqCst), "the card at the press, as Copy picks");
        assert_eq!((progress.done.load(Ordering::SeqCst), progress.total.load(Ordering::SeqCst)), (0, 2), "at 0 of the 2 marked photos");
        {
            let _run = RunGuard(progress.clone());
            let never = AtomicBool::new(false);
            let (ok, _, _, no_content, ..) = export_marked_counted(
                &dir, &shots, &[MARK_FLAG, MARK_FLAG, 0], MARK_FLAG, PICKS_SUBFOLDER, false, CopyContent::JpgOnly, &never, true,
                Some(&progress),
            );
            assert_eq!((ok, no_content), (1, 1));
            assert_eq!(progress.done.load(Ordering::SeqCst), 2, "each marked photo counted");
            assert!(progress.running.load(Ordering::SeqCst), "the card stands while the worker runs");
        }
        assert!(!progress.running.load(Ordering::SeqCst), "the worker's end ends the card");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// COPY PICKS' CARD NAMES THE FILE IN HAND, THE PHOTO VIEW'S RUN (the owner, 6 December 2026: "when doing copy picks
    /// there's no progress bar like export, add it"): as Export's card names the file it works on, the copy names each
    /// file as it copies it, both files of a RAW and JPG pair in turn (the names as the card was given them,
    /// `ExportProgress::names_given`); once the copy has ended the card holds no name.
    ///
    /// FALSIFIER (run red at d9efb7ca): `export_marked_counted` gives the card no name.
    #[test]
    fn the_photo_view_s_copy_picks_names_each_file_on_the_card_as_it_copies_it() {
        let dir = std::env::temp_dir().join(format!("falcon_copyname_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (a, ar, b) = (dir.join("A.jpg"), dir.join("A.dng"), dir.join("B.jpg"));
        std::fs::write(&a, vec![7u8; 128]).unwrap();
        std::fs::write(&ar, vec![8u8; 64]).unwrap();
        std::fs::write(&b, vec![9u8; 32]).unwrap();
        let shots = [shot(0, "A", Some(a), Some(ar)), shot(1, "B", Some(b), None)];
        let progress = std::sync::Arc::new(ExportProgress::default());
        progress.begin_copy(2);
        {
            let _run = RunGuard(progress.clone());
            let never = AtomicBool::new(false);
            let (ok, ..) = export_marked_counted(
                &dir, &shots, &[MARK_FLAG, MARK_FLAG], MARK_FLAG, PICKS_SUBFOLDER, false, CopyContent::Both, &never, true,
                Some(&progress),
            );
            assert_eq!(ok, 3, "the pair's two files and the single file copied");
        }
        assert_eq!(
            *progress.names_given.lock().unwrap(),
            ["A.jpg", "A.dng", "B.jpg"],
            "each file named as it is copied, the pair's two in turn"
        );
        assert_eq!(progress.status().filename, "", "no name once the copy has ended");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn refinement_recovery_does_not_follow_a_linked_final_claim() {
        let dir = std::env::temp_dir().join(format!("falcon_recover_symlink_{}_{}",
            std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("A.jpg"); std::fs::write(&source, b"source").unwrap();
        let target = dir.join("empty.bin"); std::fs::write(&target, []).unwrap();
        let dest = dir.join("B.jpg"); std::os::unix::fs::symlink(&target, &dest).unwrap();
        let marker = part_marker(&dest); std::fs::write(&marker, b"unfinished").unwrap();
        std::fs::File::options().write(true).open(&marker).unwrap().set_times(std::fs::FileTimes::new()
            .set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(120))).unwrap();
        let blocked = part_blocks_claim(&source, &dest);
        let kept = std::fs::symlink_metadata(&dest).unwrap().file_type().is_symlink();
        let part = std::fs::read(&marker).unwrap(); let bytes = std::fs::read(&target).unwrap();
        assert!(dir.canonicalize().unwrap().starts_with(std::env::temp_dir().canonicalize().unwrap()));
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(blocked && kept); assert!(bytes.is_empty()); assert_eq!(part, b"unfinished");
    }
}

#[cfg(test)]
mod r35_export {
    //! ROUND 35 (queue item 35, sheet 2.2c): the ./export RUN's own wiring -- the half of the round
    //! that lives in `falcon/native` rather than in the decoder. The lib's rows prove the pixels;
    //! these two prove that the run asks for them and that the log says what it wrote.
    use super::*;
    use std::collections::HashMap;

    /// **THE RUN, HEADLESS, ON A TRANSPARENT SOURCE.** `export_web_run` is the entry the UI
    /// dispatches; this row drives it over a minted 16x16 RGBA8 PNG with a genuinely transparent
    /// quadrant and reads the deliverable's IHDR off the disk. It is the only row that proves the
    /// WIRING -- that `Keep::for_web(fmt)` is asked for and reaches the decoder, that the exporter
    /// writes into the `.part` and the rename still happens, and that the JPG stop over the same
    /// folder still composites over white.
    ///
    /// The header is read by BYTE OFFSET rather than through a decoder: a PNG's IHDR is fixed at
    /// signature(8) + length(4) + type(4) + width(4) + height(4), so byte 24 is the bit depth and
    /// byte 25 the colour type (2 = RGB, 6 = RGBA). A reader that normalises would hide exactly the
    /// thing this row exists to see.
    ///
    /// FALSIFIER (L28): make the run pass `Keep::NONE` (delete the `Keep::for_web` call and hand
    /// the decoder `Keep::NONE`) and the colour-type assert reddens with `2` on the left; delete
    /// the `.part` rename and the deliverable is missing entirely.
    #[test]
    fn the_web_run_writes_a_transparent_png_deliverable() {
        use std::fs;
        let base = std::env::temp_dir().join(format!("falcon_r35_run_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("export")).unwrap();
        let src = base.join("IMG_0001.png");
        {
            let mut data: Vec<u8> = Vec::with_capacity(16 * 16 * 4);
            for y in 0..16u32 {
                for x in 0..16u32 {
                    let clear = x >= 8 && y >= 8;
                    data.extend_from_slice(&[
                        (x * 16) as u8,
                        (y * 16) as u8,
                        90,
                        if clear { 0 } else { 255 },
                    ]);
                }
            }
            let f = fs::File::create(&src).unwrap();
            let mut enc = png::Encoder::new(std::io::BufWriter::new(f), 16, 16);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().unwrap();
            w.write_image_data(&data).unwrap();
            w.finish().unwrap();
        }

        let shots = falcon_decode::scan_folder(&base).expect("scan");
        assert_eq!(shots.len(), 1, "one source");
        let marks = vec![MARK_FLAG; shots.len()];
        let progress = ExportProgress::default();
        let (msg, err) = export_web_run(
            &base, &shots, &marks, 0, MARK_FLAG, 1600, 82, None, false, &HashMap::new(),
            None, falcon_decode::WebFormat::Png, false, WebCollide::NotAsked, &progress,
        );
        assert!(!err, "the PNG run must not fail: {msg}");
        let out = base.join("export").join("IMG_0001.png");
        let bytes = fs::read(&out).expect("the run wrote ./export/IMG_0001.png");
        assert!(bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]), "a real PNG");
        assert_eq!(
            (bytes[24], bytes[25]),
            (8, 6),
            "the deliverable is 8-bit RGBA: the run asked the decoder to keep the transparency"
        );
        let leftovers: Vec<String> = fs::read_dir(base.join("export"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.contains(".part"))
            .collect();
        assert!(leftovers.is_empty(), "the `.part` was renamed, not left behind: {leftovers:?}");

        // The same folder under the JPG stop: still a JPEG, still composited over white, unchanged
        // by this round (sheet 2.2c, 0.2).
        let (msg2, err2) = export_web_run(
            &base, &shots, &marks, 0, MARK_FLAG, 1600, 82, None, false, &HashMap::new(),
            None, falcon_decode::WebFormat::Jpeg, false, WebCollide::NotAsked, &progress,
        );
        assert!(!err2, "the JPG run must not fail: {msg2}");
        let j = fs::read(base.join("export").join("IMG_0001.jpg")).expect("the JPG deliverable");
        assert!(j.starts_with(&[0xFF, 0xD8]), "the JPG stop still writes a JPEG");
        let _ = fs::remove_dir_all(&base);
    }
}
