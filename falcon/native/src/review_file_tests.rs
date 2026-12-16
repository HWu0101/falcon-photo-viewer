//! Tests of `review_file.rs`, mounted from it as `tests`: the review file's rescan carry, its writes and its keys.
use super::*;

#[cfg(test)]
mod rescan_review_tests {
    use super::*;

    fn shot(id: usize, name: &str) -> Shot {
        Shot { id, name: name.into(), jpg: Some(PathBuf::from(format!("{name}.png"))),
            raw: None, has_jpg: true, has_raw: false, kind: falcon_decode::SrcKind::Png,
            cloud_placeholder: false, sniffed: None }
    }

    fn stale_scan(shots: Vec<Shot>) -> ScanDone {
        let len = shots.len();
        ScanDone { ahead: Default::default(), review_origin: Default::default(), changed_sources: HashSet::new(), stamps: None, partial: false, pending_edges: (false, false), source_order: Vec::new(), id: 0, dir: PathBuf::from("same-folder"), shots, ratings: vec![1; len],
            marks: vec![MARK_FLAG; len], start: 1, land: Some(1), land_by_photo: None,
            extra: BTreeMap::from([("STALE_DISK_ONLY".into(), Sel { rating: 5, ..Sel::default() })]),
            rotations: BTreeMap::from([("CLEARED".into(), 2), ("A".into(), 2)]),
            attrs: FolderAttrs::default(), had_file: true, from_ledger: false, identity: None, manifest: None,
            sort: (SortMethod::Rating, true), front_page: false, scan_err: false, scan_denied: false, unlisted_target: None, review_load: ReviewLoad::Loaded, taken_pass: None, delete_asks: None , reread_moves: None, member_listing: None, library: None }
    }

    #[test]
    fn same_folder_rescan_preserves_live_clears_restores_and_drained_rotations() {
        let old = vec![shot(0, "A"), shot(1, "CLEARED"), shot(2, "REMOVED")];
        let mut scan = stale_scan(vec![shot(0, "RESTORED"), shot(1, "A"), shot(2, "CLEARED")]);
        let extra = BTreeMap::from([
            ("RESTORED".into(), Sel { rating: 2, reject: true, ..Sel::default() }),
            ("STILL_MOVED".into(), Sel { rating: 4, ..Sel::default() }),
        ]);
        let rot = RotState::new(true);
        rot.load_rotations(&BTreeMap::from([("A".into(), 2), ("REMOVED".into(), 3)]), &old);
        // The scan read A=2 from disk, then an Apply completion drained before the swap. Only one
        // turn remains pending. Carry must sample AFTER that drain rather than restore the old 2.
        rebase_only(&rot, &RefCell::new(UndoRedo::default()), &[(0, "A".into(), 1, 1)]);
        carry_live_review_on_rescan(&mut scan, &old, &[5, 0, 3], &[MARK_FLAG, 0, MARK_REJECT], &extra, rot.rotations_snapshot());
        assert_eq!(scan.ratings, [2, 5, 0]);
        assert_eq!(scan.marks, [MARK_REJECT, MARK_FLAG, 0]);
        assert_eq!(scan.extra.get("REMOVED"), Some(&Sel { rating: 3, reject: true, ..Sel::default() }));
        assert_eq!(scan.extra.get("STILL_MOVED"), extra.get("STILL_MOVED"));
        assert_eq!(scan.extra.len(), 2, "restored entries leave extras; stale disk-only entries never return");
        assert_eq!(scan.rotations, BTreeMap::from([("A".into(), 1), ("REMOVED".into(), 3)]));
        assert_eq!((scan.start, scan.land, scan.sort), (1, Some(1), (SortMethod::Rating, true)), "carry cannot change the scan's sorted landing");
        assert!(rot.on_folder_swap(&scan.rotations, &scan.shots).is_none());
        assert_eq!(rot.delta_of(1), 1, "remaining turn follows A to its new index");
        assert_eq!(rot.delta_of(2), 0, "cleared rotation is not resurrected from disk");
        assert_eq!(rot.rotations_snapshot().get("REMOVED"), Some(&3));
    }

    /// Keeping prepared work (2 November): the owner's Photoshop round trip, on real files through
    /// the real listing, after the writer's handle has closed (L32: what the listing itself reports).
    /// Each photo's files are stamped under the same paths the shots hold.
    ///
    /// FALSIFIER (L28): `listing_stamps` keeps only the size or only the date; or the listing lags
    /// a closed file on this file system, which would disprove the rule the carry rests on.
    #[test]
    fn listing_stamps_notice_a_save_over_in_place() {
        let dir = std::env::temp_dir().join(format!("falcon-stamps-{}-{}", std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir(&dir).unwrap();
        struct Remove(PathBuf);
        impl Drop for Remove { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }
        let _remove = Remove(dir.clone());
        let old_date = std::time::UNIX_EPOCH + Duration::from_secs(1_000_000);
        let set_date = |p: &Path, date| std::fs::File::options().write(true).open(p).unwrap()
            .set_times(std::fs::FileTimes::new().set_modified(date)).unwrap();
        let (saved, resized, untouched) = (dir.join("SAVED.png"), dir.join("RESIZED.png"), dir.join("UNTOUCHED.png"));
        let (pair_jpg, pair_raw) = (dir.join("PAIR.jpg"), dir.join("PAIR.CR3"));
        for p in [&saved, &resized, &untouched, &pair_jpg, &pair_raw] {
            std::fs::write(p, [1u8; 16]).unwrap();
            set_date(p, old_date);
        }
        let list = || {
            let scan = falcon_decode::scan_folder_with_metadata(&dir).unwrap();
            for s in &scan.shots {
                for p in s.jpg.iter().chain(s.raw.iter()) {
                    assert!(scan.metadata.contains_key(p), "{}: the listing holds the shot's own path", p.display());
                }
            }
            assert_eq!(scan.shots.len(), 4, "a RAW+JPEG pair is one photo");
            listing_stamps(scan.metadata)
        };
        let before = list();
        std::fs::write(&saved, [2u8; 16]).unwrap(); // same size, a new date
        std::fs::write(&resized, [2u8; 32]).unwrap(); // a new size...
        set_date(&resized, old_date); // ...and the date put back
        let after = list();
        assert_ne!(before[&saved], after[&saved], "a save over in place, same size, new date");
        assert_ne!(before[&resized], after[&resized], "a new size under the old date");
        assert_eq!(before[&untouched], after[&untouched], "an untouched file reads the same");
        assert_eq!(before[&pair_jpg], after[&pair_jpg]);
        assert_eq!(before[&pair_raw], after[&pair_raw]);
    }

    #[test]
    fn same_folder_rescan_to_empty_retains_journal_for_recovery() {
        let old = vec![shot(0, "LAST")];
        let mut scan = stale_scan(Vec::new());
        scan.start = 0;
        carry_live_review_on_rescan(&mut scan, &old, &[5], &[MARK_REJECT], &BTreeMap::new(), BTreeMap::from([("LAST".into(), 1)]));
        assert!(scan.ratings.is_empty() && scan.marks.is_empty());
        assert_eq!(scan.extra, BTreeMap::from([("LAST".into(), Sel { rating: 5, reject: true, ..Sel::default() })]));
        assert_eq!(scan.rotations, BTreeMap::from([("LAST".into(), 1)]));
        assert_eq!(scan.start, 0);
    }

    #[test]
    fn same_folder_rating_sort_uses_live_map_before_resolving_target() {
        let old = vec![shot(0, "A"), shot(1, "B"), shot(2, "C")];
        // Disk would rank C, B, A. The live journal has A and C tied; canonical scan order breaks
        // that tie in BOTH directions. Sort the raw scan with live values, never re-sort stale order.
        let live = selection_map(&old, &[4, 1, 4], &[0; 3]);
        for desc in [false, true] {
            let mut shots = old.clone();
            sort_shots(&mut shots, SortMethod::Rating, desc, &live);
            let names: Vec<_> = shots.iter().map(|s| s.name.as_str()).collect();
            assert_eq!(names, if desc { vec!["A", "C", "B"] } else { vec!["B", "A", "C"] });
            let target = select_start(&shots, &Some("C.png".into()));
            assert_eq!(shots[target].name, "C", "explicit file identity survives the live rating sort");
            // The person was on B before this sort. Named by photo, wherever the sort put it (L52).
            assert_eq!(shots[land_by_photo(&old, 1, &shots, &[])].name, "B", "a reread that names nothing stays on the photo");
        }
    }
}

// ───────────────────── v0.8.36 durable-writer + data-safety tests ─────────────────────
#[cfg(test)]
mod writer_tests {
    use super::*;

    /// v0.8.143 (D1): THE BOOT FOLDER'S CONVERSION LADDER RUNS ONCE PER OPEN, COUNTED.
    ///
    /// The ladder is not a pure question — it claims a name with O_EXCL, renames, and on the refusal
    /// path sleeps 50 + 100 + 200 ms before giving up — so a second run is not a wasted stat, it is
    /// up to ~700 ms of pre-window time spent re-learning an answer already in hand, on exactly the
    /// folders (a locked card, a folder mid-OneDrive-sync) where the open is already slow.
    ///
    /// RED THEN GREEN IN ONE ROW: the OLD boot shape — `peek_selection` for the sort, then
    /// `review_data_state` for the load — enters the ladder TWICE for one open. The NEW shape
    /// resolves once and hands the verdict to both consumers, and enters it ONCE. Both shapes are
    /// exercised against the same folder so the difference cannot be the input.
    ///
    /// …and the two shapes must AGREE, or the saving would be a behaviour change wearing a
    /// perf-fix's clothes: the peek reads the same file and returns the same photos map either way.
    ///
    /// FALSIFIER: put `review_data_state` back inside the boot peek (i.e. call `peek_selection` in
    /// the second block) and the GREEN row reads 2; drop the counter's increment and the RED row
    /// reads 0.
    #[test]
    fn the_boot_review_ladder_runs_once_per_open() {
        use std::fs;
        let dir = std::env::temp_dir().join(format!("falcon_ladder_once_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        // A LEGACY folder — the shape with real work to do, so the ladder is not a no-op.
        fs::write(dir.join(LEGACY_SELECTION_FILE), br#"{"photos":{"IMG_1":{"rating":4,"mark":0}}}"#)
            .unwrap();

        // ── RED: the shape the boot path used to have. The first line is `peek_selection(&dir)`
        //    written out — that function's whole body was this pair — and the second is the load's
        //    own resolve ~2500 lines further down main(). ──
        let before = review_ladder_runs();
        let (old_sel, _, old_present) = peek_selection_of(review_data_state(&dir), &dir);
        let old_st = review_data_state(&dir);
        assert_eq!(
            review_ladder_runs() - before,
            2,
            "RED: the sort peek resolved the ladder, threw the verdict away, and the load resolved it again"
        );

        // ── GREEN: resolve ONCE, hand it to both consumers ──
        let mark = review_ladder_runs();
        let st = review_data_state(&dir);
        let (new_sel, _, new_present) = peek_selection_of(st, &dir);
        let _had_file = review_data_present(st, &dir);
        assert_eq!(review_ladder_runs() - mark, 1, "GREEN: one open, one ladder run");

        // …and the answers are the same ones, which is what makes this a saving and not a change.
        assert_eq!(old_sel, new_sel, "the peek reads the same file either way");
        assert_eq!(old_present, new_present);
        assert_eq!(st, old_st, "…and the resolved state is the same verdict");
        assert_eq!(new_sel.get("IMG_1").map(|s| s.rating), Some(4), "the legacy file really was read");

        let _ = fs::remove_dir_all(&dir);
    }

    // ─── v0.8.131 (F-P3): the conversion ladder, on a filesystem that can be told to refuse ───
    // v0.8.130's Failed arm shipped a data-loss bug BECAUSE it was unreachable from a test: no real
    // filesystem can be asked to refuse a rename on demand. This double can.

    struct FakeIo {
        files: RefCell<BTreeMap<PathBuf, Vec<u8>>>,
        /// Paths that refuse to be renamed-from or removed — a delete-locked source.
        locked: RefCell<Vec<PathBuf>>,
        /// When set, `claim_new` fails with this kind (a read-only folder).
        claim_err: RefCell<Option<std::io::ErrorKind>>,
        copy_fails: Cell<bool>,
        pauses: Cell<u32>,
        /// v0.8.134 (ORANGE-1): THE INTERLEAVE SEAM. Two conversions of one legacy folder can run
        /// concurrently in a single process (the sync reload racing an async open worker — nothing
        /// serialises them), and the damaging interleaving happens at exactly one instant: between
        /// our claim landing and our rename being tried. Set this and the instant we claim, the
        /// PEER does what the ladder tells it to do — sees our 0-byte file, removes it as debris,
        /// and completes the conversion — so the sequence the ladder then walks is the real one.
        peer_converts_after_claim: Cell<bool>,
    }
    impl FakeIo {
        fn new(entries: &[(&Path, &[u8])]) -> Self {
            let mut m = BTreeMap::new();
            for (p, b) in entries {
                m.insert(p.to_path_buf(), b.to_vec());
            }
            FakeIo {
                files: RefCell::new(m),
                locked: RefCell::new(Vec::new()),
                claim_err: RefCell::new(None),
                copy_fails: Cell::new(false),
                pauses: Cell::new(0),
                peer_converts_after_claim: Cell::new(false),
            }
        }
        fn lock(self, p: &Path) -> Self {
            self.locked.borrow_mut().push(p.to_path_buf());
            self
        }
        fn no_copy(self) -> Self {
            self.copy_fails.set(true);
            self
        }
        fn peer_converts(self) -> Self {
            self.peer_converts_after_claim.set(true);
            self
        }
        fn is_locked(&self, p: &Path) -> bool {
            self.locked.borrow().iter().any(|q| q == p)
        }
        fn get(&self, p: &Path) -> Option<Vec<u8>> {
            self.files.borrow().get(p).cloned()
        }
    }
    fn refused() -> std::io::Error {
        std::io::Error::new(std::io::ErrorKind::PermissionDenied, "refused (test)")
    }
    impl ReviewIo for FakeIo {
        fn exists(&self, p: &Path) -> bool {
            self.files.borrow().contains_key(p)
        }
        fn len(&self, p: &Path) -> Option<u64> {
            self.files.borrow().get(p).map(|b| b.len() as u64)
        }
        fn claim_new(&self, p: &Path) -> std::io::Result<()> {
            if let Some(k) = *self.claim_err.borrow() {
                return Err(std::io::Error::new(k, "claim refused (test)"));
            }
            if self.exists(p) {
                return Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists, "claimed (test)"));
            }
            self.files.borrow_mut().insert(p.to_path_buf(), Vec::new()); // the 0-byte reservation
            // v0.8.134 (ORANGE-1): the peer, at the one instant it can hurt us. This is exactly
            // `both_present` arm (a) followed by a successful rung 2, performed by the OTHER run.
            if self.peer_converts_after_claim.replace(false) {
                let dir = p.parent().unwrap_or(Path::new("")).to_path_buf();
                let old = dir.join(LEGACY_SELECTION_FILE);
                let mut f = self.files.borrow_mut();
                f.remove(p); // "a 0-byte new file is OUR debris" — from the peer's point of view
                if let Some(b) = f.remove(&old) {
                    f.insert(p.to_path_buf(), b); // …and its rename lands the whole history
                }
            }
            Ok(())
        }
        fn rename(&self, from: &Path, to: &Path) -> std::io::Result<()> {
            if self.is_locked(from) {
                return Err(refused());
            }
            let Some(b) = self.files.borrow_mut().remove(from) else {
                return Err(std::io::Error::new(std::io::ErrorKind::NotFound, "no source (test)"));
            };
            self.files.borrow_mut().insert(to.to_path_buf(), b); // REPLACES, like the real primitive
            Ok(())
        }
        fn read(&self, p: &Path) -> std::io::Result<Vec<u8>> {
            self.get(p).ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "no file (test)"))
        }
        fn copy_via_part(&self, to: &Path, data: &[u8]) -> std::io::Result<()> {
            if self.copy_fails.get() {
                return Err(refused());
            }
            self.files.borrow_mut().insert(to.to_path_buf(), data.to_vec());
            Ok(())
        }
        fn remove(&self, p: &Path) -> std::io::Result<()> {
            if self.is_locked(p) {
                return Err(refused());
            }
            self.files
                .borrow_mut()
                .remove(p)
                .map(|_| ())
                .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "no file (test)"))
        }
        fn pause(&self, _ms: u64) {
            self.pauses.set(self.pauses.get() + 1);
        }
    }

    /// The ladder's four outcomes AND the two refusal shapes v0.8.130 could not reach.
    ///
    /// FALSIFIER (L28): drop the `abandon_claim` removal (return `done(Failed, true)` directly) and
    /// the locked-source row's "no 0-byte file left behind" assert reddens — that is the exact
    /// shape that puts an empty falcon_review_data.json where a folder's history used to be.
    /// Second falsifier: return `read_legacy: false` from the Failed arm and the read-through
    /// asserts redden (the v0.8.130 data-loss bug itself).
    #[test]
    fn the_conversion_ladder_walks_its_rungs() {
        let dir = Path::new("/f");
        let old = dir.join(LEGACY_SELECTION_FILE);
        let new = dir.join(SELECTION_FILE);
        const BODY: &[u8] = br#"{"photos":{"A.jpg":{"rating":3,"flag":false,"reject":false}}}"#;

        // (1) NOTHING — no legacy file. Nothing is claimed: a folder with no conversion to do must
        // not gain a 0-byte review file just because something probed it.
        let io = FakeIo::new(&[]);
        assert_eq!(convert_with(&io, dir), ReviewDataState { outcome: ReviewDataRename::Nothing, read_legacy: false });
        assert!(!io.exists(&new), "the probe never creates a file");

        // (2) RENAMED — legacy only. Raw bytes, first attempt, no sleeping on the good path.
        let io = FakeIo::new(&[(&old, BODY)]);
        assert_eq!(convert_with(&io, dir), ReviewDataState { outcome: ReviewDataRename::Renamed, read_legacy: false });
        assert_eq!(io.get(&new).as_deref(), Some(BODY), "bytes move verbatim — the hand-edit promise");
        assert!(!io.exists(&old));
        assert_eq!(io.pauses.get(), 0, "the ordinary path never sleeps");
        // v0.8.132 (J16 (d) / ledger L30): the success line's re-read, ASSERTED. v0.8.131 already
        // re-read the two names, but only into a `format!`, where no test could look at it — a log
        // that asserts the OS-visible outcome and a test that asserts the log's own claim are two
        // different things, and only the second one fails when the claim stops being true.
        assert_eq!(review_files_on_disk(&io, dir), (true, false), "the folder REALLY holds one file, under the new name");

        // (3) BOTH PRESENT, claim lost to a peer — the TOCTOU the claim closes. Neither file moves.
        let io = FakeIo::new(&[(&old, b"OLD"), (&new, b"NEW")]);
        assert_eq!(convert_with(&io, dir), ReviewDataState { outcome: ReviewDataRename::BothPresent, read_legacy: false });
        assert_eq!(io.get(&new).as_deref(), Some(&b"NEW"[..]), "the newer file is NEVER replaced by the older one");
        assert_eq!(io.get(&old).as_deref(), Some(&b"OLD"[..]));

        // (4) RENAME REFUSED, copy lands — the delete-locked source. One history, both names, and
        // the source removal fails too (locked), so the folder self-heals at the next open.
        let io = FakeIo::new(&[(&old, BODY)]).lock(&old);
        assert_eq!(convert_with(&io, dir), ReviewDataState { outcome: ReviewDataRename::Renamed, read_legacy: false });
        assert_eq!(io.get(&new).as_deref(), Some(BODY), "the bytes reached the new name through .part");
        assert_eq!(io.pauses.get(), REVIEW_RENAME_TRIES - 1, "…after the full retry beat, and only then");
        // L30 again, on the rung that reports "converted … by COPY": both names are on disk here,
        // and the log says so rather than claiming the source is gone.
        assert_eq!(review_files_on_disk(&io, dir), (true, true), "a locked source stays — the line must not claim otherwise");
        // …and the next open sees two identical files and completes the conversion (rule 5b).
        assert_eq!(convert_with(&io, dir).outcome, ReviewDataRename::BothPresent, "the locked source cannot be removed");
        let io2 = FakeIo::new(&[(&old, BODY), (&new, BODY)]);
        assert_eq!(convert_with(&io2, dir), ReviewDataState { outcome: ReviewDataRename::Renamed, read_legacy: false });
        assert!(!io2.exists(&old), "identical bytes are ONE history — the conversion completes");

        // (5) EVERY RUNG REFUSED — the audit's lossy fifth state. The session reads through the old
        // name and our 0-byte claim is cleared: never the truncated-new shape.
        let io = FakeIo::new(&[(&old, BODY)]).lock(&old).no_copy();
        assert_eq!(convert_with(&io, dir), ReviewDataState { outcome: ReviewDataRename::Failed, read_legacy: true });
        assert!(!io.exists(&new), "no 0-byte file is left standing where the history is");
        assert_eq!(io.get(&old).as_deref(), Some(BODY), "and the legacy bytes are untouched");
        assert_eq!(review_files_on_disk(&io, dir), (false, true), "…which is exactly what the abandonment line reports");

        // (6) The folder itself refuses the claim (read-only card): same read-through, no claim to clear.
        let io = FakeIo::new(&[(&old, BODY)]);
        *io.claim_err.borrow_mut() = Some(std::io::ErrorKind::PermissionDenied);
        assert_eq!(convert_with(&io, dir), ReviewDataState { outcome: ReviewDataRename::Failed, read_legacy: true });
        assert!(!io.exists(&new));
    }

    /// The reader-tolerance rungs: 0-byte debris, and an unreadable new file beside a legacy file
    /// that parses.
    ///
    /// FALSIFIER (L28): make the 0-byte arm `return done(BothPresent, false)` instead of removing
    /// and retrying, and the first block's "converted" assert reddens — the folder then reads an
    /// empty file for ever while its history sits beside it. For the second block, drop the
    /// `!new_parses && old_parses` arm and `read_legacy` reddens to false.
    #[test]
    fn the_ladder_tolerates_debris_and_an_unreadable_new_file() {
        let dir = Path::new("/f");
        let old = dir.join(LEGACY_SELECTION_FILE);
        let new = dir.join(SELECTION_FILE);
        const BODY: &[u8] = br#"{"photos":{"A.jpg":{"rating":5,"flag":true,"reject":false}}}"#;

        // A 0-byte new file is OUR abandoned claim, not a second history: remove it, retry, convert.
        let io = FakeIo::new(&[(&old, BODY), (&new, b"")]);
        assert_eq!(convert_with(&io, dir), ReviewDataState { outcome: ReviewDataRename::Renamed, read_legacy: false });
        assert_eq!(io.get(&new).as_deref(), Some(BODY));
        assert!(!io.exists(&old));

        // …but debris we cannot remove must NOT loop: one retry, then the ordinary doctrine.
        let io = FakeIo::new(&[(&old, BODY), (&new, b"")]).lock(&new);
        assert_eq!(convert_with(&io, dir).outcome, ReviewDataRename::BothPresent);
        assert!(
            convert_with(&io, dir).read_legacy,
            "an unremovable 0-byte new file does not parse while the legacy one does — read through it"
        );

        // An unreadable (not empty) new file beside a legacy file that parses: read the legacy one,
        // and touch NEITHER — two files with content are two histories and the user owns both.
        let io = FakeIo::new(&[(&old, BODY), (&new, b"{ truncated")]);
        assert_eq!(convert_with(&io, dir), ReviewDataState { outcome: ReviewDataRename::BothPresent, read_legacy: true });
        assert_eq!(io.get(&new).as_deref(), Some(&b"{ truncated"[..]), "nothing is preserved aside or overwritten");
        assert_eq!(io.get(&old).as_deref(), Some(BODY));

        // Both unreadable → the doctrine stands (the new name wins); nothing is invented.
        let io = FakeIo::new(&[(&old, b"also bad"), (&new, b"{ truncated")]);
        assert_eq!(convert_with(&io, dir), ReviewDataState { outcome: ReviewDataRename::BothPresent, read_legacy: false });
    }

    /// v0.8.134 (ORANGE-1) — **AN ABANDONED CONVERSION CANNOT DELETE A PEER'S COMPLETED ONE.**
    ///
    /// Two conversions of one legacy folder run concurrently INSIDE ONE PROCESS: the sync reload
    /// and the async open worker both call the resolver, and nothing serialises them. The
    /// interleaving below is not exotic — it is the only one the ladder's own rungs produce:
    ///
    ///   A claims `falcon_review_data.json` (0 bytes)
    ///   B's claim answers `AlreadyExists` → B reads a 0-byte new file as OUR DEBRIS (rule 5a),
    ///     removes it, retries, and CONVERTS: the legacy file's whole history is now at the new name
    ///   A's rung 2 renames `old` → `new`, and `old` is gone, so every retry fails `NotFound`
    ///   A's rung 3 reads `old` → `None`
    ///   A's rung 4 removed `new` — **B's converted history** — and told the user it was
    ///     "reading it in place this session", pointing at a file that no longer existed either.
    ///
    /// Both names gone; the folder's ratings, flags, rejects, rotations and sort attrs with them.
    /// The fix is a two-question rule at rung 4: never remove a name whose bytes are not our own
    /// 0-byte reservation, and re-probe the LEGACY name first — if it is gone, somebody else
    /// finished the job and the file standing there is theirs.
    ///
    /// FALSIFIER (L28) — MUTATION-RUN, and the results are what this reads rather than what the
    /// two guards look like they should do. They are INDEPENDENT, so either one alone still saves
    /// the file and the row says which assert each edit actually costs:
    ///  • restore v0.8.133's shape — BOTH the `!io.exists(old)` re-probe and the `len(new)` test
    ///    removed, i.e. a bare `io.remove(new)` — and the SURVIVAL assert reddens (`left: None`).
    ///    That is the data loss itself, reproduced.
    ///  • drop ONLY the `!io.exists(old)` re-probe and the file survives (the `len` test refuses to
    ///    remove bytes that are not our 0-byte claim) while the OUTCOME assert reddens: the run
    ///    falls through to the both-names doctrine and reports `BothPresent` for a folder holding
    ///    exactly one file.
    ///  • drop ONLY the `len(new)` test and nothing reddens — the re-probe returns first. Stated
    ///    because it is the obvious edit and a reader would otherwise assume this row catches it;
    ///    it is caught by the row's second guard, not by this test.
    #[test]
    fn an_abandoned_conversion_never_deletes_the_file_a_peer_converted() {
        let dir = Path::new("/f");
        let old = dir.join(LEGACY_SELECTION_FILE);
        let new = dir.join(SELECTION_FILE);
        const BODY: &[u8] = br#"{"photos":{"A.jpg":{"rating":4,"flag":true,"reject":false}}}"#;

        let io = FakeIo::new(&[(&old, BODY)]).peer_converts();
        let st = convert_with(&io, dir);

        // THE PROPERTY: the converted history is still on disk, byte for byte.
        assert_eq!(io.get(&new).as_deref(), Some(BODY), "the peer's converted review data SURVIVES the abandonment");
        assert!(!io.exists(&old), "…and the legacy name stays gone — the peer's rename really happened");
        assert_eq!(review_files_on_disk(&io, dir), (true, false), "one folder, one history, under the new name");

        // …and A reports WITHOUT LOSS: the folder holds exactly the converted file, so that is what
        // this session reads. `Failed`/`read_legacy` here would send every reader to a dead name.
        assert_eq!(st, ReviewDataState { outcome: ReviewDataRename::Renamed, read_legacy: false });
        assert_eq!(review_read_path_of(st, dir), new, "the session is pointed at the file that exists");

        // …and it really did walk A's refusal path to get here (else the row proves nothing).
        assert_eq!(io.pauses.get(), REVIEW_RENAME_TRIES - 1, "the full retry beat ran — this IS the rung-4 arm");

        // THE OTHER HALF MUST NOT REGRESS: our OWN 0-byte claim is still cleared, so a genuinely
        // refused conversion never leaves an empty file where a folder's history used to be.
        let io = FakeIo::new(&[(&old, BODY)]).lock(&old).no_copy();
        assert_eq!(convert_with(&io, dir), ReviewDataState { outcome: ReviewDataRename::Failed, read_legacy: true });
        assert!(!io.exists(&new), "rule 4 still holds for the claim we actually made");
    }

    /// v0.8.134 (F-3) — **THE CRASH-INSIDE-THE-COPY WINDOW LEAVES NO LITTER.**
    ///
    /// Rung 3 writes the legacy bytes through `<new>.part`. A run that dies between the open and
    /// the rename leaves that `.part` — a PARTIAL copy of the folder's whole history — beside its
    /// 0-byte claim, and nothing in the app reaps it: `reap_stale_temps` only knows `.falcontmp`,
    /// and the export path's marker-presence protocol never looks at a review file. So it was
    /// permanent, and it wore a name the ladder itself claims.
    ///
    /// FALSIFIER (L28): drop the `clear_review_part` call from `both_present`'s 0-byte-debris arm
    /// and block 1's "no litter" assert reddens; drop it from `abandon_claim` and block 2's does.
    #[test]
    fn a_dead_run_inside_the_copy_rung_leaves_no_part_behind() {
        let dir = Path::new("/f");
        let old = dir.join(LEGACY_SELECTION_FILE);
        let new = dir.join(SELECTION_FILE);
        let part = part_marker(&new);
        const BODY: &[u8] = br#"{"photos":{"A.jpg":{"rating":2,"flag":false,"reject":true}}}"#;

        // (1) THE RECOVERING OPEN. The dead run left its 0-byte claim AND a half-written .part; the
        // legacy file is intact. The next open removes both and converts.
        let io = FakeIo::new(&[(&old, BODY), (&new, b""), (&part, br#"{"photos":{"A.jp"#)]);
        assert_eq!(convert_with(&io, dir), ReviewDataState { outcome: ReviewDataRename::Renamed, read_legacy: false });
        assert_eq!(io.get(&new).as_deref(), Some(BODY), "the recovering open converts the real history");
        assert!(!io.exists(&old));
        assert!(!io.exists(&part), "…and the dead run's partial copy is gone with its claim");

        // (2) AND THE ABANDONING RUN SWEEPS ITS OWN. Every rung refuses with a stale .part already
        // beside the claim: rung 4 clears the claim and the marker together.
        let io = FakeIo::new(&[(&old, BODY), (&part, b"partial")]).lock(&old).no_copy();
        assert_eq!(convert_with(&io, dir), ReviewDataState { outcome: ReviewDataRename::Failed, read_legacy: true });
        assert!(!io.exists(&new), "no 0-byte file stands where the history is");
        assert!(!io.exists(&part), "…and no partial history stands beside it either");
        assert_eq!(io.get(&old).as_deref(), Some(BODY), "the legacy bytes are untouched — this session reads them");
    }

    /// F-P3 rule 6, the SAVE RESOLVER: new-if-exists → old-if-exists → new. Pure, so the fork the
    /// writer thread closes is table-tested rather than raced.
    ///
    /// FALSIFIER (L28): return `SELECTION_FILE` unconditionally and the middle row reddens — that
    /// is the mint: a folder reading through its legacy file gains a SECOND review file on the
    /// first edit, and the two histories diverge from that moment on.
    #[test]
    fn the_review_write_target_follows_the_folder() {
        assert_eq!(review_write_name(true, true), SELECTION_FILE, "both present → the new name (the BothPresent doctrine)");
        assert_eq!(review_write_name(false, true), LEGACY_SELECTION_FILE, "reading through the legacy name → writing there too");
        assert_eq!(review_write_name(true, false), SELECTION_FILE);
        assert_eq!(review_write_name(false, false), SELECTION_FILE, "a fresh folder mints the NEW name");
    }

    /// ONE HISTORY, end to end, on a real filesystem: a folder that still carries the legacy name
    /// takes this session's edits into THAT file (no mint), and the next open converts it — edits
    /// and all. This is the property the audit found broken; it needs no lock to demonstrate,
    /// because `save_selection` never converts and the resolver reads the folder as it is.
    ///
    /// FALSIFIER (L28): make `review_write_name` prefer the new name unconditionally and the
    /// "nothing was minted" assert reddens with the legacy file still holding the OLD rating.
    #[test]
    fn a_legacy_folder_keeps_one_history_through_a_save_and_a_convert() {
        let dir = std::env::temp_dir().join(format!("falcon_onehist_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(LEGACY_SELECTION_FILE), br#"{"photos":{"A.jpg":{"rating":1}}}"#).unwrap();

        let mut map = BTreeMap::new();
        map.insert("A.jpg".to_string(), Sel { rating: 5, flag: true, reject: false });
        save_selection(&dir, &map, &BTreeMap::new(), &FolderAttrs::default()).expect("saved");
        assert!(!dir.join(SELECTION_FILE).exists(), "nothing was minted beside the folder's own file");
        let legacy_txt = std::fs::read_to_string(dir.join(LEGACY_SELECTION_FILE)).unwrap();
        assert!(legacy_txt.contains("\"rating\": 5"), "the session's edit landed in the file the folder HAS");

        // The next open converts, carrying those edits — and the load reads them back.
        assert_eq!(review_data_state(&dir), ReviewDataState { outcome: ReviewDataRename::Renamed, read_legacy: false });
        assert!(dir.join(SELECTION_FILE).exists() && !dir.join(LEGACY_SELECTION_FILE).exists());
        let slot = Mutex::new(None);
        let (loaded, _rots, _attrs, _load) = load_selection(review_data_state(&dir), &dir, &slot);
        assert_eq!(loaded.get("A.jpg").map(|s| s.rating), Some(5), "one history, across the rename");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// W2-5, on disk: only-old converts (and the OS agrees), both-present leaves the old file
    /// exactly where it is, and a converted folder answers the N8 `had_file` probe TRUE — which is
    /// the half that matters, because probing before the rename would have discarded the folder's
    /// moved-out cull state on its first open under this build.
    ///
    /// FALSIFIER (L28): make the resolver skip the conversion (return `Nothing` before the rungs)
    /// and the third assert reddens; make the both-present arm rename anyway and the fourth reddens.
    ///
    /// v0.8.134 (F-4): the probe takes the RESOLVED state now — the same two-step the folder-open
    /// paths perform, so the row drives what production drives rather than a convenience wrapper
    /// that ran the ladder a second time.
    #[test]
    fn legacy_review_data_converts_once_and_never_clobbers() {
        let dir = std::env::temp_dir().join(format!("falcon_conv_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // (a) only-old → renamed, contents intact, old name gone.
        std::fs::write(dir.join(LEGACY_SELECTION_FILE), br#"{"photos":{}}"#).unwrap();
        assert!(review_data_present(review_data_state(&dir), &dir), "a legacy folder answers the had_file probe TRUE");
        assert!(dir.join(SELECTION_FILE).exists(), "…because the file is under the new name now");
        assert!(!dir.join(LEGACY_SELECTION_FILE).exists(), "…and the old name is gone");
        assert_eq!(std::fs::read(dir.join(SELECTION_FILE)).unwrap(), br#"{"photos":{}}"#, "bytes untouched");
        // (b) idempotent: a second open does nothing at all.
        assert_eq!(review_data_state(&dir).outcome, ReviewDataRename::Nothing);
        // (c) BOTH present, both unreadable → the new one wins and the old is left exactly as the
        // user left it. (Readable-vs-unreadable is the reader-tolerance row; this is the doctrine.)
        std::fs::write(dir.join(LEGACY_SELECTION_FILE), b"OLD").unwrap();
        std::fs::write(dir.join(SELECTION_FILE), b"NEW").unwrap();
        assert_eq!(review_data_state(&dir).outcome, ReviewDataRename::BothPresent);
        assert_eq!(std::fs::read(dir.join(SELECTION_FILE)).unwrap(), b"NEW", "the new file is untouched");
        assert_eq!(std::fs::read(dir.join(LEGACY_SELECTION_FILE)).unwrap(), b"OLD", "…and so is the old one");
        // (d) a folder with neither is silent.
        let empty = dir.join("sub");
        std::fs::create_dir_all(&empty).unwrap();
        assert_eq!(review_data_state(&empty).outcome, ReviewDataRename::Nothing);
        assert!(!review_data_present(review_data_state(&empty), &empty));
        assert!(!empty.join(SELECTION_FILE).exists(), "…and it gains no 0-byte claim from being probed");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The corrupt-preserve primitive that BOTH settings.json (ITEM 2) and the selection JSON use: a bad
    /// file is renamed aside (content kept for recovery), and a second corruption doesn't collide.
    #[test]
    fn corrupt_file_is_preserved_not_clobbered() {
        let dir = std::env::temp_dir().join(format!("falcon_corrupt_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("settings.json");
        std::fs::write(&f, b"{ not valid json").unwrap();
        let bak = preserve_corrupt_file(&f).expect("preserved");
        assert!(!f.exists(), "the corrupt original is moved aside (not left to be overwritten)");
        assert_eq!(std::fs::read(&bak).unwrap(), b"{ not valid json", "content kept for recovery");
        assert!(bak.to_string_lossy().contains(".corrupt"));
        std::fs::write(&f, b"also bad").unwrap();
        let bak2 = preserve_corrupt_file(&f).expect("second preserve");
        assert_ne!(bak, bak2, "a second corruption uses a non-colliding .corrupt suffix");
        // v0.8.131 (JV3 / F-P3 rule 5): 0 bytes is DEBRIS — an abandoned conversion claim, a
        // create that died before its first write — and is never preserved. FALSIFIER: drop the
        // zero-length guard and this asserts a `.corrupt` sibling appears for an empty file.
        let empty = dir.join("empty.json");
        std::fs::write(&empty, b"").unwrap();
        assert!(preserve_corrupt_file(&empty).is_none(), "a 0-byte file is never preserved aside");
        assert!(empty.exists(), "…and it is left exactly where it is");
        assert!(!dir.join("empty.json.corrupt").exists(), "no recovery artefact is manufactured");
        // …and load_selection reads that debris as ABSENT: no .corrupt, no red warning.
        let deb = dir.join("debris");
        std::fs::create_dir_all(&deb).unwrap();
        std::fs::write(deb.join(SELECTION_FILE), b"").unwrap();
        let slot = Mutex::new(None);
        let (m, _r, _a, load) = load_selection(review_data_state(&deb), &deb, &slot);
        assert!(m.is_empty(), "0 bytes opens with no stars");
        assert_eq!(load, ReviewLoad::Absent, "R6: 0 bytes is a clean empty start, never a refusal to save");
        assert!(slot.lock().unwrap().is_none(), "0 bytes raises no corruption warning");
        assert!(!deb.join("falcon_review_data.json.corrupt").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// R5 (1 November safety round): a folder's stars come only from that folder's own review file.
    /// Every arm that finds no readable file (absent, 0 bytes, damaged, over the cap) opens with
    /// nothing, whatever else is on the machine.
    ///
    /// FALSIFIER (L28): make one arm return ratings read from outside the folder (the 1.1.0
    /// behaviour) and, with such a source present, that arm's row reddens.
    #[test]
    fn a_folder_without_readable_review_data_opens_with_no_stars() {
        let root = std::env::temp_dir().join(format!("falcon_r5_nostars_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for case in ["absent", "debris", "damaged", "over-cap"] {
            let dir = root.join(case);
            std::fs::create_dir_all(&dir).unwrap();
            let file = dir.join(SELECTION_FILE);
            match case {
                "debris" => std::fs::write(&file, b"").unwrap(),
                "damaged" => std::fs::write(&file, b"{ not json").unwrap(),
                "over-cap" => std::fs::File::create(&file).unwrap().set_len(SELECTION_MAX_BYTES + 1).unwrap(),
                _ => {}
            }
            let (m, r, _a, _load) = load_selection(review_data_state(&dir), &dir, &Mutex::new(None));
            assert_eq!((m.len(), r.len()), (0, 0), "{case}: the folder opens with no stars: {m:?}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// 4b (v0.8.63): the selection-file byte-cap predicate. At/under the cap reads clean; over it trips;
    /// a failed stat (None) reads as under-cap so the normal read path still runs and reports the real IO
    /// error rather than the file silently vanishing.
    #[test]
    fn selection_byte_cap_predicate() {
        assert_eq!(SELECTION_MAX_BYTES, 16 * 1024 * 1024);
        assert!(!over_selection_cap(None), "no stat → under cap (normal read path runs)");
        assert!(!over_selection_cap(Some(0)));
        assert!(!over_selection_cap(Some(SELECTION_MAX_BYTES)), "exactly at the cap is allowed");
        assert!(over_selection_cap(Some(SELECTION_MAX_BYTES + 1)), "one byte over trips");
    }
}

/// The review file and its in-memory maps, held to one folder at a time.
#[cfg(test)]
mod review_key_tests {
    use super::*;
    use crate::identity::{FolderIx, ListFolders, ReviewKey};

    fn shot_in(dir: &str, name: &str) -> Shot {
        Shot {
            id: 0, name: name.into(), has_raw: false, has_jpg: true, raw: None,
            jpg: Some(PathBuf::from(format!("X:/{dir}/{name}.jpg"))), kind: SrcKind::Jpeg, cloud_placeholder: false, sniffed: None,
        }
    }

    /// THE GOLDEN FILE. A review file written for a fixed state, through the map builder the saves
    /// use and the one choke point every save passes, is byte for byte the file Falcon wrote for
    /// that state before a photo's name carried its folder. The bytes below were produced by the
    /// code before that change, from this same state (the map built by the bare `selection_map`).
    ///
    /// FALSIFIER: put the folder into an entry's key on its way to the file (a `ReviewKey` printed
    /// as the name), reorder or rename a field of `SelectionFile`, or let another folder's photo
    /// into the map (`selection_map_of` without its folder test).
    #[test]
    fn the_review_file_is_byte_for_byte_what_it_was() {
        const GOLDEN: &str = "{\n  \"_comment\": \"Falcon review data. rating = 0-5 stars; flag = picked for editing (copied to ./Picks); reject = marked for cull (moved to ./Rejected). Keyed by file name; safe to view/edit by hand.\",\n  \"version\": 1,\n  \"photos\": {\n    \"a\": {\n      \"rating\": 5,\n      \"flag\": true\n    },\n    \"b\": {\n      \"reject\": true\n    },\n    \"c\": {\n      \"rating\": 3\n    },\n    \"moved\": {\n      \"rating\": 2,\n      \"flag\": true\n    }\n  },\n  \"rotations\": {\n    \"b\": 1,\n    \"gone\": 3\n  },\n  \"sort\": \"rating.desc\",\n  \"resume_shot\": \"c\",\n  \"info_min\": true,\n  \"raw_min\": false,\n  \"info_view\": 2\n}";
        const GOLDEN_DIRTY: &str = "{\n  \"photos\": {\n    \"a\": {\n      \"rating\": 5,\n      \"flag\": true\n    },\n    \"b\": {\n      \"reject\": true\n    },\n    \"c\": {\n      \"rating\": 3\n    },\n    \"moved\": {\n      \"rating\": 2,\n      \"flag\": true\n    }\n  },\n  \"rotations\": {\n    \"b\": 1,\n    \"gone\": 3\n  },\n  \"sort\": \"rating.desc\",\n  \"resume_shot\": \"c\",\n  \"panel_min\": [\n    true,\n    false,\n    2\n  ]\n}";
        // The folder's four photos, in a list that also holds another folder's photos of the SAME
        // names, with other stars and marks: none of those may reach this folder's file.
        let (golden, other) = (FolderIx::of("X:/golden"), FolderIx::of("X:/other"));
        let list = vec![shot_in("other", "a"), shot_in("golden", "a"), shot_in("golden", "b"), shot_in("other", "c"), shot_in("golden", "c"), shot_in("golden", "d"), shot_in("other", "zz")];
        let owners = [other, golden, golden, other, golden, golden, other];
        let (ratings, marks) = (vec![1, 5, 0, 4, 3, 0, 2], vec![MARK_REJECT, MARK_FLAG, MARK_REJECT, MARK_FLAG, 0, 0, MARK_FLAG]);
        let mut map = selection_map_of(golden, &list, &ListFolders::Each(&owners), &ratings, &marks);
        merge_selection_extra(&mut map, &BTreeMap::from([("moved".to_string(), Sel { rating: 2, flag: true, reject: false })]));
        // The rotation journal, through the keyed door: the folder's own row takes its turns.
        let table = Rc::new(crate::folder_table::FolderTable::new());
        let row = table.land_open("X:/golden", false);
        let beside = table.keep_beside("X:/other");
        let rot = RotState::in_table(false, table.clone());
        rot.set_delta(&ReviewKey::new(golden, "b"), 2, 1);
        rot.set_delta(&ReviewKey::new(golden, "gone"), 99, 3);
        rot.set_delta(&ReviewKey::new(other, "b"), 0, 2);
        let rotations = rot.rotations_snapshot();
        let attrs = FolderAttrs { sort: Some(encode_sort_spec(SortMethod::Rating, true)), resume_shot: Some("c".into()), panel_min: Some((true, false, 2)) };
        let dir = std::env::temp_dir().join(format!("falcon_golden_never_made_{}", std::process::id()));
        let mut bytes = Vec::new();
        let written = save_selection_via(&dir, &map, &rotations, &attrs, |_, data| {
            bytes = data;
            Ok(())
        });
        assert_eq!(written, Ok(4));
        assert_eq!(String::from_utf8(bytes).expect("text"), GOLDEN, "the file's bytes");
        assert_eq!(selection_dirty_json(&map, &rotations, &attrs), GOLDEN_DIRTY, "and the string every flush compares");
        assert!(!dir.exists(), "nothing was written to disk for this");
        // The other folder's turn went into its own journal, and stayed out of this one's.
        assert_eq!(*beside.rotations.borrow(), HashMap::from([("b".to_string(), 2u8)]));
        assert_eq!(row.rotations.borrow().len(), 2);
    }

    /// Two folders with the same names and different stars, marks and turns, in one list: each
    /// function that builds, projects or trims a folder's map works on that folder's photos only,
    /// in both directions.
    ///
    /// FALSIFIER: drop the `folders.at(i) == Some(folder)` test from `selection_map_where`'s caller,
    /// `selection_leftover_of` or `apply_selection_of`; let `RotState::set_delta` or `delta_named`
    /// use the open row for every key.
    #[test]
    fn two_folders_with_equal_names_keep_their_own_review_data() {
        let (a, b) = (FolderIx::of("X:/A"), FolderIx::of("X:/B"));
        let list = vec![shot_in("A", "one"), shot_in("B", "one"), shot_in("A", "two"), shot_in("B", "two")];
        let owners = [a, b, a, b];
        let folders = ListFolders::Each(&owners);
        let (ratings, marks) = (vec![5, 1, 0, 0], vec![0, 0, MARK_FLAG, MARK_REJECT]);
        let star = |rating| Sel { rating, flag: false, reject: false };
        // Building each folder's map.
        let map_a = selection_map_of(a, &list, &folders, &ratings, &marks);
        let map_b = selection_map_of(b, &list, &folders, &ratings, &marks);
        assert_eq!(map_a, BTreeMap::from([("one".to_string(), star(5)), ("two".to_string(), Sel { rating: 0, flag: true, reject: false })]));
        assert_eq!(map_b, BTreeMap::from([("one".to_string(), star(1)), ("two".to_string(), Sel { rating: 0, flag: false, reject: true })]));
        // Projecting them back, each onto its own photos, in either order.
        for order in [[a, b], [b, a]] {
            let (mut rv, mut mv) = (vec![9; 4], vec![9u8; 4]);
            for folder in order {
                apply_selection_of(folder, if folder == a { &map_a } else { &map_b }, &list, &folders, &mut rv, &mut mv);
            }
            assert_eq!((rv, mv), (ratings.clone(), marks.clone()), "each photo has its own folder's entry");
        }
        // What is left over: an entry is used up only by a photo of its own folder.
        let with_gone = |mut map: BTreeMap<String, Sel>| { map.insert("gone".into(), star(3)); map };
        assert_eq!(selection_leftover_of(a, with_gone(map_a.clone()), &list, &folders), BTreeMap::from([("gone".to_string(), star(3))]));
        assert_eq!(selection_leftover_of(a, map_a.clone(), &list[1..2], &ListFolders::One(b)), map_a, "B's `one` does not use up A's entry");
        // The live carry of a same-folder reread: only A's photos hand their values on to A's listing.
        let mut scan = ScanDone {
            ahead: Default::default(), review_origin: Default::default(), changed_sources: HashSet::new(), stamps: None, partial: false, pending_edges: (false, false), source_order: Vec::new(), id: 0, dir: PathBuf::from("X:/A"),
            shots: vec![shot_in("A", "two"), shot_in("A", "one")], ratings: vec![0, 0], marks: vec![0, 0], start: 0, land: None, land_by_photo: None, extra: BTreeMap::new(), rotations: BTreeMap::new(),
            attrs: FolderAttrs::default(), had_file: true, from_ledger: false, identity: None, manifest: None, sort: (SortMethod::Name, false), front_page: false, scan_err: false, scan_denied: false, unlisted_target: None,
            review_load: ReviewLoad::Loaded, taken_pass: None, delete_asks: None,
         reread_moves: None, member_listing: None, library: None };
        carry_live_review_of(Some((a, &folders)), &mut scan, &list, &ratings, &marks, &BTreeMap::new(), BTreeMap::new());
        assert_eq!((scan.ratings, scan.marks), (vec![0, 5], vec![MARK_FLAG, 0]), "A's two and A's one, not B's");
        // Turns: each folder's journal takes its own, by the key's folder.
        let table = Rc::new(crate::folder_table::FolderTable::new());
        let row_a = table.land_open("X:/A", false);
        let row_b = table.keep_beside("X:/B");
        let rot = RotState::in_table(false, table);
        rot.set_delta(&ReviewKey::new(a, "one"), 0, 1);
        rot.set_delta(&ReviewKey::new(b, "one"), 1, 3);
        assert_eq!((rot.delta_named(&ReviewKey::new(a, "one")), rot.delta_named(&ReviewKey::new(b, "one"))), (1, 3));
        assert_eq!(rot.rotate(&ReviewKey::new(b, "one"), 1, 1), (3, 0), "B's one turns once more, back to upright");
        assert_eq!((row_a.rotations.borrow().get("one"), row_b.rotations.borrow().get("one")), (Some(&1), None), "and A's is as it was");
        assert_eq!(rot.rotations_snapshot(), BTreeMap::from([("one".to_string(), 1u8)]), "the open folder's journal is A's alone");
        // A folder with no row has no journal to write.
        rot.set_delta(&ReviewKey::new(FolderIx::of("X:/nowhere"), "one"), 2, 2);
        assert_eq!((row_a.rotations.borrow().len(), row_b.rotations.borrow().len()), (1, 0));
    }
}
