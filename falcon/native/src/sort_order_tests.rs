//! Tests of `sort_order.rs`, mounted from it as `tests`: the sort methods and natural order, the Date taken pass and
//! its cache, and (with this file's own photo fixtures) the export marker protocol and side files.
use super::*;

#[cfg(test)]
mod sort_tests {
    use super::*;
    use falcon_decode::SrcKind;

    #[test]
    fn ascending_numbered_names_match_the_general_comparator_and_its_ties() {
        let names = |prefix: &str, suffixes: &[&str]| suffixes.iter().map(|s| format!("{prefix}{s}")).collect::<Vec<_>>();
        let mut long = names("", &["1", "2"]);
        long.push("9".repeat(80));
        let cases = [
            (names("", &["0", "1", "10", "100", "2", "2", "20"]), true),
            (names("Q8-", &["0", "9", "10", "9", "101"]), true),
            (names("Q8-", &["00", "09", "10", "09"]), true),
            (names("", &["00", "2", "9", "10"]), false),
            (names("", &["01", "01", "001", "1"]), false),
            (names("", &["Q1", "q1", "Q2", "q10"]), false),
            (names("", &["1", "2", "3x", "4"]), false),
            (names("Q", &["", "1", "20"]), false),
            (long, false),
        ];
        for (mut values, eligible) in cases {
            values.sort();
            let mut shots: Vec<_> = values.iter().enumerate().map(|(row, s)| shot(row, s, None, None)).collect();
            assert_eq!(numbered_name_rows(&shots).is_some(), eligible);
            for byte_sorted in [true, false] {
                if !byte_sorted { shots.reverse(); }
                let mut expected: Vec<_> = (0..shots.len() as u32).collect();
                expected.sort_by(|&a, &b| natural_name_cmp(&shots[a as usize].name, &shots[b as usize].name));
                assert_eq!(ascending_name_rows(&shots, byte_sorted).unwrap_or_else(|| (0..shots.len() as u32).collect()), expected);
            }
        }
    }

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

    /// v0.8.85: the folder-aware number-chip WIRING through real `Shot`s — `plan_from_shots` derives
    /// the plan from each shot's `seq_stem()` (the SAME input make_film_item feeds the chip, including
    /// seq_stem's image-extension stripping), and `tile_number_label_planned` then shows each tile's
    /// own varying id rather than the constant `2048` tail the folder-blind label would repeat.
    #[test]
    fn tile_number_plan_from_shots_wiring() {
        let shots = vec![
            shot(0, "10001_v1_2048.jpg", Some(PathBuf::from("10001_v1_2048.jpg")), None),
            shot(1, "10002_v1_2048.jpg", Some(PathBuf::from("10002_v1_2048.jpg")), None),
            shot(2, "10003_v2_2048.jpg", Some(PathBuf::from("10003_v2_2048.jpg")), None),
        ];
        let plan = plan_from_shots(&shots);
        let chips: Vec<String> = shots
            .iter()
            .map(|s| falcon_decode::tile_number_label_planned(&s.seq_stem(), &plan))
            .collect();
        assert_eq!(chips, vec!["10001".to_string(), "10002".to_string(), "10003".to_string()]);
        // the folder-blind chip would be the useless constant tail — proof the plan is engaged
        assert_eq!(falcon_decode::tile_number_label(&shots[0].seq_stem()), "2048");
        // an empty folder yields an empty plan (per-file application would fall through)
        assert!(plan_from_shots(&[]).is_empty());
    }

    /// v0.8.69 (E/H2): the XMP-sync journal diff. A fresh journal treats every non-zero rating as a delta;
    /// a reseed then makes the SAME ratings a no-op; a change (incl. a clear→0 on a previously-synced shot)
    /// re-arms exactly that shot; the diff is name-keyed so a re-ordered shot list can't misfire.
    #[test]
    fn xmp_rating_deltas_and_journal_reseed() {
        let shots = vec![
            shot(0, "A", Some(PathBuf::from("A.jpg")), None),
            shot(1, "B", Some(PathBuf::from("B.jpg")), None),
            shot(2, "C", Some(PathBuf::from("C.jpg")), None),
        ];
        let journal = RefCell::new(HashMap::new());
        // Fresh journal: only the rated shots (A=5, C=3) are deltas; B=0 is not written.
        reseed_xmp_journal(&shots, &[0, 0, 0], &journal); // open with everything unrated
        let d = xmp_rating_deltas(&shots, &[5, 0, 3], &mut journal.borrow_mut());
        assert_eq!(d, vec![(0, 5u8), (2, 3u8)], "only changed ratings, in index order");
        // Re-running the SAME ratings is a no-op (journal absorbed them).
        assert!(xmp_rating_deltas(&shots, &[5, 0, 3], &mut journal.borrow_mut()).is_empty());
        // Clearing A (5→0) re-arms A with rating 0 (the standard "unrated" — must sync, not be dropped).
        let d = xmp_rating_deltas(&shots, &[0, 0, 3], &mut journal.borrow_mut());
        assert_eq!(d, vec![(0, 0u8)], "a clear on a previously-synced shot writes 0");
        // A folder reseed to the current ratings makes the next diff empty (open never mass-writes).
        reseed_xmp_journal(&shots, &[4, 2, 3], &journal);
        assert!(xmp_rating_deltas(&shots, &[4, 2, 3], &mut journal.borrow_mut()).is_empty(), "reseed → no writes on open");
        // Ratings clamp to 0..=5 (a stray out-of-range value can't produce an invalid xmp:Rating).
        let d = xmp_rating_deltas(&shots, &[9, 2, 3], &mut journal.borrow_mut());
        assert_eq!(d, vec![(0, 5u8)], "a >5 rating clamps to 5");
    }

    /// A normal save while sync is on must send an explicit clear for a previously synced star.
    #[test]
    fn xmp_reconcile_while_enabled_emits_zero_clear() {
        let shots = vec![shot(0, "X", Some(PathBuf::from("X.jpg")), None)];
        let mut journal = HashMap::new();
        journal.insert("X".to_string(), 3u8); // frozen at the last-synced star
        assert_eq!(
            xmp_rating_deltas(&shots, &[0], &mut journal),
            vec![(0, 0u8)],
            "a clear while sync is on must write 0"
        );
        assert_eq!(journal.get("X").copied(), Some(0), "journal advanced to the reconciled value");
    }

    /// Restoring the zero-rating branch would overwrite the existing 3 and queue a second write.
    /// With no background writer in this test, the queued writes are visible on disk immediately.
    #[test]
    fn xmp_backfill_writes_only_rated_photos_and_reseeds_all() {
        let dir = std::env::temp_dir().join(format!(
            "falcon_backfill_{}_{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let mk = |name: &str, rating: &str| {
            let sc = dir.join(format!("{name}.xmp"));
            std::fs::write(
                &sc,
                format!("<?xpacket begin=\"\"?><rdf:Description rdf:about=\"\" xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\" xmp:Rating=\"{rating}\"/><?xpacket end=\"w\"?>"),
            )
            .unwrap();
            (dir.join(name), sc)
        };
        let (other_jpg, other_sc) = mk("OTHER.jpg", "3");
        let (rej_jpg, rej_sc) = mk("REJ.jpg", "-1"); // foreign "rejected" → leave
        let (zero_jpg, zero_sc) = mk("ZERO.jpg", "0"); // already unrated → leave
        let never_jpg = dir.join("NEVER.jpg"); // no sidecar → stays sidecar-less

        let shots = vec![
            shot(0, "OTHER", Some(other_jpg), None),
            shot(1, "REJ", Some(rej_jpg), None),
            shot(2, "ZERO", Some(zero_jpg), None),
            shot(3, "NEVER", Some(never_jpg), None),
            shot(4, "RATED", Some(dir.join("RATED.jpg")), None),
        ];
        let journal = RefCell::new(HashMap::new());
        let ratings = [0, 0, 0, 0, 5];
        let (files, photos) = xmp_backfill(&shots, &ratings, &journal);
        assert_eq!(journal.borrow().get("OTHER").copied(), Some(0));
        assert!(xmp_rating_deltas(&shots, &ratings, &mut journal.borrow_mut()).is_empty(), "no writes on the next save");
        assert_eq!(falcon_decode::sidecar_rating(&other_sc).as_deref(), Some("3"));
        assert_eq!((files, photos), (1, 1), "only the rated photo queues a write");
        assert_eq!(falcon_decode::sidecar_rating(&dir.join("RATED.jpg.xmp")).as_deref(), Some("5"));
        assert!(std::fs::read_to_string(&rej_sc).unwrap().contains("xmp:Rating=\"-1\""), "foreign -1 left untouched");
        assert!(std::fs::read_to_string(&zero_sc).unwrap().contains("xmp:Rating=\"0\""), "already-0 left untouched");
        assert!(!dir.join("NEVER.jpg.xmp").exists(), "never-rated photo gets NO fresh 0-sidecar");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Spec tokens round-trip; bare tokens read ascending; unknown tokens fall through to None.
    #[test]
    fn sort_spec_encode_decode() {
        for m in [
            SortMethod::Name,
            SortMethod::Taken,
            SortMethod::Modified,
            SortMethod::Created,
            SortMethod::Size,
            SortMethod::Kind,
            SortMethod::Rating,
        ] {
            for desc in [false, true] {
                assert_eq!(decode_sort_spec(&encode_sort_spec(m, desc)), Some((m, desc)));
                assert_eq!(SortMethod::from_i32(m.as_i32()), m, "Slint bridge round-trip");
            }
        }
        assert_eq!(decode_sort_spec("taken"), Some((SortMethod::Taken, false)), "bare token = asc");
        assert_eq!(decode_sort_spec("status.desc"), None, "unknown method rejected");
        assert_eq!(decode_sort_spec(""), None);
        assert_eq!(decode_sort_spec("taken.upsidedown"), Some((SortMethod::Taken, false)), "unknown direction = asc");
    }

    /// Precedence (v0.8.61 owner rule): json attr → MRU → NAME ASCENDING — an unconfigured folder
    /// always opens name-sorted (the v0.8.49 global last-used is retired from resolution); cap 0 =
    /// memory OFF (Name always, even with both memories set — picks are session-scoped); a corrupt
    /// json attr falls through to the MRU; nothing recorded → Name.
    #[test]
    fn sort_spec_resolution_precedence() {
        let mru = vec![("C:/A".to_string(), "size.desc".to_string())];
        assert_eq!(
            resolve_sort_spec(Some("taken.desc"), &mru, "C:/A", 10),
            (SortMethod::Taken, true),
            "the folder's json attr wins (rule 3 — json folders bypass the MRU)"
        );
        assert_eq!(
            resolve_sort_spec(None, &mru, "C:/A", 10),
            (SortMethod::Size, true),
            "no json attr → the capped MRU"
        );
        assert_eq!(
            resolve_sort_spec(None, &mru, "C:/B", 10),
            (SortMethod::Name, false),
            "unconfigured folder → Name ascending (the retired global no longer leaks in)"
        );
        assert_eq!(
            resolve_sort_spec(Some("taken.desc"), &mru, "C:/A", 0),
            (SortMethod::Name, false),
            "cap 0 = sort memory OFF: json attr + MRU both ignored → every open is Name"
        );
        assert_eq!(
            resolve_sort_spec(Some("garbage"), &mru, "C:/A", 10),
            (SortMethod::Size, true),
            "a corrupt json attr falls through to the MRU"
        );
        assert_eq!(
            resolve_sort_spec(None, &[], "C:/B", 10),
            (SortMethod::Name, false),
            "nothing recorded anywhere → Name ascending"
        );
    }

    /// The EXIF datetime parser: ordering, separators, the all-zero unset stamp, missing parts.
    #[test]
    fn exif_datetime_epoch_parses_and_orders() {
        let a = exif_datetime_epoch("2025:02:22 14:08:30").unwrap();
        let b = exif_datetime_epoch("2025:02:22 14:08:31").unwrap();
        let c = exif_datetime_epoch("2025-02-23 00:00:00").unwrap(); // dashed separators tolerated
        assert!(a < b && b < c);
        // A known epoch: 2024-01-01 00:00:00 UTC-naive = 19723 days * 86400.
        assert_eq!(exif_datetime_epoch("2024:01:01 00:00:00"), Some(19723 * 86400));
        assert_eq!(exif_datetime_epoch("0000:00:00 00:00:00"), None, "the camera 'unset' stamp");
        assert_eq!(exif_datetime_epoch("2025:13:01 00:00:00"), None, "month out of range");
        assert_eq!(exif_datetime_epoch("not a date"), None);
        assert_eq!(
            exif_datetime_epoch("2025:02:22"),
            Some(exif_datetime_epoch("2025:02:22 00:00:00").unwrap()),
            "date-only reads as midnight"
        );
    }

    /// v0.8.151 — **A HOSTILE `DateTimeOriginal` FAILS CLOSED INSTEAD OF OVERFLOWING.**
    ///
    /// `y`/`mo`/`d` were range-checked; `h`/`mi`/`se` were not, and all six are `i64`s parsed
    /// straight out of a photograph's EXIF. A 19-digit hour parses fine and `h * 3600` overflows:
    /// a release build WRAPPED to a nonsense sort key (Cargo's default `overflow-checks = false`)
    /// and a debug build or `cargo test` PANICKED — so a crafted file could abort a debug boot or a
    /// fixture-driven test run, and silently mis-sort a shipping one. Reached from a date read's
    /// threads, and from the few dates a reread reads.
    ///
    /// FALSIFIER (L28): delete the `h`/`mi`/`se` clauses from the guard and the first row panics
    /// with an arithmetic overflow under `cargo test` — which is the finding, executed.
    #[test]
    fn a_hostile_exif_datetime_fails_closed_rather_than_overflowing() {
        assert_eq!(
            exif_datetime_epoch("2024:01:01 9223372036854775807:00:00"),
            None,
            "the i64::MAX hour is refused — the caller falls back to the file's mtime"
        );
        assert_eq!(exif_datetime_epoch("2024:01:01 24:00:00"), None, "hour out of range");
        assert_eq!(exif_datetime_epoch("2024:01:01 00:60:00"), None, "minute out of range");
        assert_eq!(exif_datetime_epoch("2024:01:01 00:00:61"), None, "second out of range");
        // …and the two legitimate edges the guard must NOT reject.
        assert!(exif_datetime_epoch("2024:01:01 23:59:59").is_some(), "the last second of a day");
        assert!(exif_datetime_epoch("2016:12:31 23:59:60").is_some(), "a real leap second");
    }

    /// v0.8.151 — the Date-taken memo's BOUND. It was the one per-shot cache in this partition with
    /// no reset at the folder-swap chokepoint, so it grew with every distinct path the process had
    /// ever keyed — ~1 MB per `bigtest`-sized folder, held for the session.
    ///
    /// FALSIFIER (L28): make `taken_cache_full` answer `false` unconditionally and the bound is
    /// gone again; make it clear per folder instead and a sort → swap → sort-back re-reads every
    /// file's EXIF, which is what the cache exists to prevent.
    /// 2026-10-28 (the cloud-only round, owner answer 12) — **A RE-SORT NEVER READS A FILE FREED UP
    /// SINCE THE SCAN.** The scan's tag is false (the file was here then); the metadata the sort
    /// already reads for the modified time says the file is only in the cloud now (the probe stands
    /// in for a placeholder). The key is the modified time and nothing is read: the date memo, which
    /// every read fills, has no entry for it. On this device the file is read as before.
    ///
    /// FALSIFIER (L28): drop the metadata term in `read_dates_inline_with` and the cloud row fills the
    /// memo.
    #[test]
    fn a_resort_never_reads_a_file_freed_up_since_the_scan() {
        let dir = std::env::temp_dir().join(format!("falcon_cloud_resort_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("freed.jpg");
        std::fs::write(&p, b"not a real jpeg").unwrap();
        let s = shot(0, "freed", Some(p.clone()), None);
        let meta = std::fs::metadata(&p).unwrap();
        let modified = meta.modified().ok();
        let mtime = systemtime_epoch(modified.unwrap());
        let metadata = BTreeMap::from([(p.clone(), meta)]);
        let memo = || TAKEN_CACHE.lock().unwrap_or_else(|e| e.into_inner()).contains_key(&p);
        let real = |s: &Shot, stamp| read_taken_row_with(s, stamp, |_| false, |_| false);
        let key = || taken_key(|q| TAKEN_CACHE.lock().unwrap_or_else(|e| e.into_inner()).get(q).copied(), &s, modified);
        assert_eq!(read_dates_inline_with(std::slice::from_ref(&s), &metadata, INLINE_DATE_READS, |_| true, real), 0);
        assert_eq!(key(), mtime, "only in the cloud now: the modified time");
        assert!(!memo(), "…and the file was not read");
        assert_eq!(read_dates_inline_with(std::slice::from_ref(&s), &metadata, INLINE_DATE_READS, |_| false, real), 1);
        assert_eq!(key(), mtime, "no EXIF: the modified time");
        assert!(memo(), "on this device it is read as before");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[expect(clippy::assertions_on_constants, reason = "the row pins how named constants relate, checked when the tests run")]
    fn the_date_taken_memo_is_bounded() {
        assert!(!taken_cache_full(0));
        assert!(!taken_cache_full(TAKEN_CACHE_MAX - 1));
        assert!(taken_cache_full(TAKEN_CACHE_MAX));
        assert!(taken_cache_full(TAKEN_CACHE_MAX * 3));
        // The bound has to clear a real folder by a wide margin or it would thrash inside ONE sort:
        // the documented `bigtest` folder is ~5,934 pairs.
        assert!(TAKEN_CACHE_MAX >= 8 * 5_934, "a single large folder must never trip the bound");
    }

    // ── Date taken sort: the date read ─────────────────────────────────────────────────────

    fn pass_shot(name: &str, cloud: bool) -> Shot {
        let mut s = shot(0, name, Some(PathBuf::from(format!("C:/falcon-date-read/{}/{name}.jpg", std::process::id()))), None);
        s.cloud_placeholder = cloud;
        s
    }

    fn pass_input(shots: Vec<Shot>) -> PassInput {
        PassInput { dir: PathBuf::from("C:/falcon-date-read"), shots: Arc::new(shots), stamps: ListingStamps::new(), order_desc: None, write_allowed: false }
    }

    fn wait_ended(handle: &PassHandle) {
        let until = Instant::now() + Duration::from_secs(30);
        while !handle.ended() {
            assert!(Instant::now() < until, "the pass never ended");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn row_reader(date: i64) -> PassReader {
        Arc::new(move |s, stamp| Some(TakenRow { path: primary_file(s).unwrap().clone(), modified: stamp, date: Some(date) }))
    }

    /// The hard rule for batch work: a date read never opens a cloud-only photo, by the scan's tag, by
    /// the fresh stat (a file freed up since the scan) or through a pair's RAW. Replaces the coverage of
    /// the old `taken_epoch` row of the same shape.
    ///
    /// FALSIFIER (L28): drop the tag or metadata term in `read_taken_row_with`, drop the path probe
    /// passed to `read_date_taken_with`, or count a tagged photo as unread in `run_taken_pass`.
    #[test]
    fn the_pass_never_reads_a_cloud_only_photo() {
        // By the scan's tag: no reader call at all, and not part of the count.
        let calls = Arc::new(AtomicUsize::new(0));
        let counted = calls.clone();
        let reader: PassReader = Arc::new(move |s, stamp| {
            counted.fetch_add(1, Ordering::SeqCst);
            Some(TakenRow { path: primary_file(s).unwrap().clone(), modified: stamp, date: None })
        });
        let handle = TakenPass::start_with(pass_input(vec![pass_shot("tagged-cloud", true), pass_shot("tagged-local", false)]), reader, 2);
        wait_ended(&handle);
        assert_eq!(calls.load(Ordering::SeqCst), 1, "only the local photo is read");
        assert_eq!(handle.0.total.load(Ordering::SeqCst), 1);
        // Freed up since the scan: the reader finds out, gives no row, and it leaves the count.
        let freed: PassReader = Arc::new(|_, _| None);
        let handle = TakenPass::start_with(pass_input(vec![pass_shot("freed", false)]), freed, 2);
        wait_ended(&handle);
        assert_eq!((handle.0.total.load(Ordering::SeqCst), handle.0.done.load(Ordering::SeqCst)), (0, 0));

        // The real reader, on a real file, with the probes standing in for a placeholder.
        let dir = std::env::temp_dir().join(format!("falcon_date_read_cloud_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let jpg = dir.join("freed.jpg");
        std::fs::write(&jpg, b"not a real jpeg").unwrap();
        let s = shot(0, "freed", Some(jpg.clone()), None);
        assert_eq!(read_taken_row_with(&s, None, |_| true, |_| false), None, "only in the cloud now: nothing is read");
        let mut tagged = s.clone();
        tagged.cloud_placeholder = true;
        assert_eq!(read_taken_row_with(&tagged, None, |_| false, |_| false), None, "the scan's tag counts too");
        assert!(read_taken_row_with(&s, None, |_| false, |_| false).is_some(), "on this device it is read");
        // A pair's RAW is asked about before it is opened, and the finished file itself isn't.
        let raw = dir.join("freed.CR3");
        std::fs::write(&raw, b"not a real raw").unwrap();
        let mut pair = s.clone();
        pair.raw = Some(raw.clone());
        let asked = Mutex::new(Vec::new());
        let row = read_taken_row_with(&pair, None, |_| false, |q| { asked.lock().unwrap().push(q.to_path_buf()); true });
        assert_eq!(row.unwrap().date, None, "the JPEG has no date and the RAW isn't opened");
        assert_eq!(*asked.lock().unwrap(), [raw]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Choosing another sort stops the read at once, and what it read stays for the session.
    ///
    /// FALSIFIER (L28): remove the per-file `cancel` check in `read_next`, or skip the merge on cancel
    /// (`merge_taken_rows(rows)` in the cancelled arm of `run_taken_pass`).
    #[test]
    fn cancel_stops_the_claim_loop_and_keeps_its_rows() {
        let shots: Vec<Shot> = (0..200).map(|i| pass_shot(&format!("cancel-{i}"), false)).collect();
        let paths: Vec<PathBuf> = shots.iter().map(|s| primary_file(s).unwrap().clone()).collect();
        let calls = Arc::new(AtomicUsize::new(0));
        let slot: Arc<Mutex<Option<Arc<TakenPass>>>> = Arc::new(Mutex::new(None));
        let (counted, pass_slot) = (calls.clone(), slot.clone());
        let threads = 2;
        let reader: PassReader = Arc::new(move |s, stamp| {
            // No read starts until the test holds the pass, so the count below means what it says.
            let pass = loop {
                if let Some(pass) = pass_slot.lock().unwrap().as_ref() {
                    break pass.clone();
                }
                std::thread::yield_now();
            };
            // Stands in for the person's next pick: the read is told to stop after five files.
            if counted.fetch_add(1, Ordering::SeqCst) + 1 == 5 {
                pass.cancel.store(true, Ordering::SeqCst);
            }
            Some(TakenRow { path: primary_file(s).unwrap().clone(), modified: stamp, date: Some(1) })
        });
        let handle = TakenPass::start_with(pass_input(shots), reader, threads);
        *slot.lock().unwrap() = Some(handle.0.clone());
        wait_ended(&handle);
        let read = calls.load(Ordering::SeqCst);
        assert!((5..=5 + threads).contains(&read), "stops within one read per thread: {read}");
        let memo = TAKEN_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(paths.iter().filter(|p| memo.contains_key(*p)).count(), read, "every row read is kept");
    }

    /// The card counts only what this read has to read.
    ///
    /// FALSIFIER (L28): set `total` to `shots.len()`, or add memo hits to `done`.
    #[test]
    fn the_done_count_reaches_the_misses_only() {
        let shots: Vec<Shot> = (0..10).map(|i| pass_shot(&format!("count-{i}"), false)).collect();
        // Three are known already, at the listing's modified time.
        let t = std::time::UNIX_EPOCH + Duration::from_secs(1_000);
        let stamps: ListingStamps = shots.iter().map(|s| (primary_file(s).unwrap().clone(), (1, t))).collect();
        merge_taken_rows(shots[..3].iter().map(|s| TakenRow { path: primary_file(s).unwrap().clone(), modified: Some(t), date: Some(5) }).collect());
        let input = PassInput { dir: PathBuf::from("C:/falcon-date-read"), shots: Arc::new(shots), stamps, order_desc: None, write_allowed: false };
        let handle = TakenPass::start_with(input, row_reader(9), 3);
        wait_ended(&handle);
        assert_eq!(handle.0.total.load(Ordering::SeqCst), 7);
        assert_eq!(handle.0.done.load(Ordering::SeqCst), 7);
        assert_eq!(handle.0.finished.lock().unwrap().as_ref().unwrap().rows.len(), 10, "the rows hold the memo hits too");
        // The share of the machine it takes.
        assert_eq!([1, 2, 3, 4, 8, 16, 64].map(date_read_threads_for), [1, 1, 1, 2, 4, 8, 8]);
    }

    /// The memo's bound is asked once, before any row goes in.
    ///
    /// FALSIFIER (L28): check `taken_cache_full` per insert, as the old read did.
    #[test]
    fn merge_clears_first_and_keeps_the_whole_pass() {
        let row = |i: usize| TakenRow { path: PathBuf::from(format!("p{i}")), modified: None, date: Some(i as i64) };
        let mut memo = BTreeMap::new();
        assert!(!merge_rows_into(&mut memo, (0..TAKEN_CACHE_MAX - 10).map(row).collect()));
        // Near the bound, a read of 20,000 photos ends with all of them present.
        assert!(merge_rows_into(&mut memo, (100_000..120_000).map(row).collect()));
        assert_eq!(memo.len(), 20_000);
        assert!((100_000..120_000).all(|i| memo.contains_key(&row(i).path)));
        // A folder over the bound keeps all of its rows.
        let mut memo = BTreeMap::new();
        merge_rows_into(&mut memo, (0..60_000).map(row).collect());
        assert_eq!(memo.len(), 60_000);
        // A folder's own rows coming back don't cost the other folders theirs.
        let mut memo = BTreeMap::new();
        merge_rows_into(&mut memo, (0..30_000).map(row).collect());
        assert!(!merge_rows_into(&mut memo, (0..30_000).map(row).collect()));
        assert_eq!(memo.len(), 30_000);
    }

    /// A damaged RAW costs that one photo its date. The read goes on, the card clears, and the photo
    /// is stored as read so it isn't tried on every open. Then a thread holding the `PassEnded` guard
    /// panics outside the reader and unwinds through the guard.
    ///
    /// FALSIFIER (L28): remove the `catch_unwind` around the reader (the pass ends without finishing:
    /// no rows, and the card's count stops short).
    #[test]
    fn a_reader_panic_still_ends_the_pass() {
        let shots: Vec<Shot> = (0..6).map(|i| pass_shot(&format!("panic-{i}"), false)).collect();
        let bad = primary_file(&shots[2]).unwrap().clone();
        let bad_r = bad.clone();
        let reader: PassReader = Arc::new(move |s, stamp| {
            let p = primary_file(s).unwrap();
            assert!(*p != bad_r, "a damaged file (this panic is the test)");
            Some(TakenRow { path: p.clone(), modified: stamp, date: Some(7) })
        });
        let handle = TakenPass::start_with(pass_input(shots), reader, 2);
        wait_ended(&handle);
        let finished = handle.0.finished.lock().unwrap();
        let rows = &finished.as_ref().expect("the pass finished, not only ended").rows;
        assert_eq!(rows.len(), 6, "the other five were read too");
        assert_eq!(rows.iter().find(|r| r.path == bad).unwrap().date, None, "read, no date");
        assert_eq!(handle.0.done.load(Ordering::SeqCst), 6, "the card reaches its end");
        // A panic outside the reader, on a thread that holds the guard: the thread unwinds through it.
        let pass = handle.0.clone();
        let ended_by_guard = std::thread::spawn(move || {
            let _ended = PassEnded(pass);
            panic!("a panic outside the reader (the test)");
        }).join();
        assert!(ended_by_guard.is_err());
    }

    /// The apply rule. Named by what the person did: a read keeps going through a Delete during it,
    /// stops on leaving the folder, and stops when the list leaves Date taken, except that a pick's own
    /// read is waiting behind rereads in the old order.
    ///
    /// FALSIFIER (L28): bring back a generation comparison, or drop any one term.
    #[test]
    fn a_same_folder_landing_keeps_the_pass_and_others_drop_it() {
        assert!(pass_survives_landing(true, true, false), "a Delete during a handed-over read");
        assert!(pass_survives_landing(true, false, true), "a Delete during a pick's read, in the old order");
        assert!(pass_survives_landing(true, true, true), "a direction flip's read in a Date taken list");
        assert!(!pass_survives_landing(false, true, false), "another folder");
        assert!(!pass_survives_landing(false, true, true), "another folder, even with a pick");
        assert!(!pass_survives_landing(false, false, true));
        assert!(!pass_survives_landing(true, false, false), "the same folder has left Date taken");
    }

    /// The menu shows what the person chose while the list waits, through any reread.
    ///
    /// FALSIFIER (L28): `menu_sort` ignores the direction, or the pick waiting.
    #[test]
    fn a_mid_read_reread_keeps_the_pending_sort_on_the_menu() {
        assert_eq!(menu_sort((SortMethod::Name, false), Some(true)), (SortMethod::Taken, true), "a Delete's reread, in Name order");
        assert_eq!(menu_sort((SortMethod::Name, false), None), (SortMethod::Name, false), "no pick waiting");
        assert_eq!(menu_sort((SortMethod::Taken, false), Some(true)), (SortMethod::Taken, true), "a flip waiting");
    }

    /// R1: what the person chose changes once. The sort memory is written at the landing, so any reread
    /// during the read uses the old order, and closing Falcon during it leaves the old order for next
    /// time. This row runs the memory's routing: until `remember_sort` runs the old order is the one
    /// read; with sort memory off nothing is kept; a review file's folder takes no slot in the list.
    ///
    /// FALSIFIER (L28): `remember_sort` keeps the order with sort memory off, or gives a review file's
    /// folder a slot in the list.
    #[test]
    fn a_pick_changes_the_order_once() {
        // The memory's routing, and that the old order is what the next reread reads until then.
        let (mut attrs, mut lru) = (FolderAttrs::default(), Vec::new());
        let spec = encode_sort_spec(SortMethod::Taken, true);
        assert_eq!(resolve_sort_spec(attrs.sort.as_deref(), &lru, "C:/f", 10), (SortMethod::Name, false), "during the read, and after a close");
        remember_sort(0, false, &mut attrs, &mut lru, "C:/f", spec.clone());
        assert_eq!(resolve_sort_spec(attrs.sort.as_deref(), &lru, "C:/f", 10), (SortMethod::Name, false), "sort memory off keeps nothing");
        remember_sort(10, false, &mut attrs, &mut lru, "C:/f", spec.clone());
        assert_eq!(resolve_sort_spec(attrs.sort.as_deref(), &lru, "C:/f", 10), (SortMethod::Taken, true), "the list");
        lru.clear();
        remember_sort(10, true, &mut attrs, &mut lru, "C:/f", spec);
        assert!(lru.is_empty(), "a review file's folder takes no slot");
        assert_eq!(resolve_sort_spec(attrs.sort.as_deref(), &lru, "C:/f", 10), (SortMethod::Taken, true), "the attr");
    }

    /// A generated folder for the date rows: 0-byte PNGs named as given, each with its modified time
    /// in seconds, removed on drop. Named for what the rows care about: which photo, never where.
    struct DatedFolder(PathBuf);
    impl Drop for DatedFolder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn dated_folder(tag: &str, photos: &[(&str, u64)]) -> DatedFolder {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("falcon-dates-{tag}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (name, secs) in photos {
            set_file_time(&dir.join(format!("{name}.png")), *secs);
        }
        DatedFolder(dir)
    }
    fn set_file_time(path: &Path, secs: u64) {
        let file = std::fs::File::options().create(true).truncate(false).write(true).open(path).unwrap();
        file.set_modified(std::time::UNIX_EPOCH + Duration::from_secs(secs)).unwrap();
    }
    fn listed(dir: &Path, method: SortMethod, desc: bool) -> Vec<Shot> {
        let scan = falcon_decode::scan_folder_with_metadata(dir).unwrap();
        let mut shots = scan.shots;
        sort_scanned_shots(&mut shots, method, desc, &BTreeMap::new(), &scan.metadata);
        shots
    }
    fn names(shots: &[Shot]) -> Vec<&str> {
        shots.iter().map(|s| s.name.as_str()).collect()
    }
    /// A reader that knows capture dates by photo name, and can be held on one photo.
    fn dates_by_name(dates: &[(&str, i64)], hold_on: Option<(&str, std::sync::mpsc::Receiver<()>)>) -> PassReader {
        let dates: HashMap<String, i64> = dates.iter().map(|(n, d)| (n.to_string(), *d)).collect();
        let hold_name = hold_on.as_ref().map(|h| h.0.to_string());
        let hold = Mutex::new(hold_on.map(|h| h.1));
        Arc::new(move |s, stamp| {
            if hold_name.as_deref() == Some(s.name.as_str()) {
                if let Some(rx) = hold.lock().unwrap().take() {
                    let _ = rx.recv();
                }
            }
            Some(TakenRow { path: primary_file(s).unwrap().clone(), modified: stamp, date: dates.get(&s.name).copied() })
        })
    }

    /// R3: the sort reads no file, whatever the memo holds. With nothing known it orders by modified
    /// time and the memo stays empty; once a row is merged the same call orders by capture date.
    /// Together with `the_inline_budget_caps_reads`, this is what keeps a date read off the interface
    /// thread at any scale.
    ///
    /// FALSIFIER (L28): call the reader from the Taken arm of `sort_scanned_shots`.
    #[test]
    fn a_date_sort_reads_no_file() {
        let folder = dated_folder("noread", &[("A", 3_000), ("B", 1_000), ("C", 2_000)]);
        let in_memo = |shots: &[Shot]| {
            let memo = TAKEN_CACHE.lock().unwrap_or_else(|e| e.into_inner());
            shots.iter().filter(|s| memo.contains_key(primary_file(s).unwrap())).count()
        };
        let shots = listed(&folder.0, SortMethod::Taken, false);
        assert_eq!(names(&shots), ["B", "C", "A"], "nothing known: the modified time");
        assert_eq!(in_memo(&shots), 0, "and nothing was read");
        let rows: Vec<TakenRow> = shots.iter().map(|s| {
            let date = match s.name.as_str() { "A" => 10, "B" => 30, _ => 20 };
            let modified = std::fs::metadata(primary_file(s).unwrap()).unwrap().modified().ok();
            TakenRow { path: primary_file(s).unwrap().clone(), modified, date: Some(date) }
        }).collect();
        merge_taken_rows(rows);
        assert_eq!(names(&listed(&folder.0, SortMethod::Taken, false)), ["A", "C", "B"], "the same call, by capture date");
        assert_eq!(names(&listed(&folder.0, SortMethod::Taken, true)), ["B", "C", "A"], "and the other way round");
    }

    /// R3: a reread reads at most its budget, never a cloud-only photo, and nothing known. A budget of 0
    /// (a read is running for the folder) reads nothing.
    ///
    /// FALSIFIER (L28): drop `.take(budget)`, the tag or the metadata term, or the memo term in
    /// `read_dates_inline_with`.
    #[test]
    fn the_inline_budget_caps_reads() {
        let photos: Vec<(String, u64)> = (0..40).map(|i| (format!("P{i:02}"), 1_000 + i as u64)).collect();
        let refs: Vec<(&str, u64)> = photos.iter().map(|(n, s)| (n.as_str(), *s)).collect();
        let folder = dated_folder("budget", &refs);
        let scan = falcon_decode::scan_folder_with_metadata(&folder.0).unwrap();
        let calls = AtomicUsize::new(0);
        let read = |s: &Shot, stamp| {
            calls.fetch_add(1, Ordering::SeqCst);
            Some(TakenRow { path: primary_file(s).unwrap().clone(), modified: stamp, date: Some(1) })
        };
        let mut shots = scan.shots.clone();
        assert_eq!(read_dates_inline_with(&shots, &scan.metadata, 0, |_| false, read), 0);
        assert_eq!(calls.load(Ordering::SeqCst), 0, "budget 0 reads nothing");
        assert_eq!(read_dates_inline_with(&shots, &scan.metadata, 5, |_| true, read), 0, "every photo is only in the cloud now");
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        for s in shots.iter_mut() { s.cloud_placeholder = true; }
        assert_eq!(read_dates_inline_with(&shots, &scan.metadata, 5, |_| false, read), 0, "the scan's tag counts too");
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        let shots = scan.shots;
        assert_eq!(read_dates_inline_with(&shots, &scan.metadata, INLINE_DATE_READS, |_| false, read), INLINE_DATE_READS);
        assert_eq!(calls.load(Ordering::SeqCst), INLINE_DATE_READS, "at most the budget");
        assert_eq!(read_dates_inline_with(&shots, &scan.metadata, INLINE_DATE_READS, |_| false, read), 8, "the known ones aren't read again");
        assert_eq!(read_dates_inline_with(&shots, &scan.metadata, INLINE_DATE_READS, |_| false, read), 0);
        assert_eq!(calls.load(Ordering::SeqCst), 40);
    }

    /// R2: an open waits on what's unread. A shoot-sized folder that finishes in time lands once, in the
    /// right order. One that doesn't lands in file-date order and hands the read over. A large unread
    /// count doesn't wait beyond working out that count.
    ///
    /// FALSIFIER (L28): wait for the read to end whatever it takes, or drop the `taken_wait_worthwhile`
    /// term.
    #[test]
    fn opening_waits_at_most_the_limit_then_hands_over() {
        let limit = Duration::from_millis(300);
        let never = || false;
        // A fast reader: no handle, and the list is in capture-date order.
        let folder = dated_folder("wait-fast", &[("A", 3_000), ("B", 1_000), ("C", 2_000)]);
        let scan = falcon_decode::scan_folder_with_metadata(&folder.0).unwrap();
        let input = PassInput { dir: folder.0.clone(), shots: Arc::new(scan.shots.clone()), stamps: listing_stamps_of(&scan.metadata), order_desc: Some(false), write_allowed: false };
        let handle = TakenPass::start_with(input, dates_by_name(&[("A", 30), ("B", 10), ("C", 20)], None), 2);
        assert!(wait_for_taken_pass(handle, &never, Duration::from_secs(30)).is_none(), "finished in time: nothing to hand over");
        assert_eq!(names(&listed(&folder.0, SortMethod::Taken, false)), ["B", "C", "A"]);
        let folder = dated_folder("wait-fast2", &[("A", 1_000), ("B", 2_000), ("C", 3_000)]);
        let scan = falcon_decode::scan_folder_with_metadata(&folder.0).unwrap();
        let input = PassInput { dir: folder.0.clone(), shots: Arc::new(scan.shots.clone()), stamps: listing_stamps_of(&scan.metadata), order_desc: Some(false), write_allowed: false };
        let handle = TakenPass::start_with(input, dates_by_name(&[("A", 30), ("B", 20), ("C", 10)], None), 2);
        assert!(wait_for_taken_pass(handle, &never, Duration::from_secs(30)).is_none());
        assert_eq!(names(&listed(&folder.0, SortMethod::Taken, false)), ["C", "B", "A"], "capture dates, not file dates");
        // A reader held on a small folder: the wait ends at the limit, in file-date order.
        let folder = dated_folder("wait-held", &[("A", 3_000), ("B", 1_000), ("C", 2_000)]);
        let scan = falcon_decode::scan_folder_with_metadata(&folder.0).unwrap();
        let (release, held) = std::sync::mpsc::channel();
        let input = PassInput { dir: folder.0.clone(), shots: Arc::new(scan.shots.clone()), stamps: listing_stamps_of(&scan.metadata), order_desc: Some(false), write_allowed: false };
        let handle = TakenPass::start_with(input, dates_by_name(&[("A", 10), ("B", 20), ("C", 30)], Some(("B", held))), 2);
        let at = Instant::now();
        let handed = wait_for_taken_pass(handle, &never, limit).expect("a read still running is handed over");
        assert!(at.elapsed() >= limit && at.elapsed() < limit + Duration::from_secs(5), "waited the limit: {:?}", at.elapsed());
        assert_eq!(names(&listed(&folder.0, SortMethod::Taken, false)), ["B", "C", "A"], "file-date order until it lands");
        release.send(()).unwrap();
        wait_ended(&handed);
        // More unread than the limit: no wait beyond the count, however long the limit.
        let many: Vec<Shot> = (0..TAKEN_WAIT_MAX_UNREAD + 1).map(|i| pass_shot(&format!("many-{i}"), false)).collect();
        let (release, held) = std::sync::mpsc::channel();
        let input = pass_input(many);
        let first = input.shots[0].name.clone();
        let handle = TakenPass::start_with(input, dates_by_name(&[], Some((first.as_str(), held))), 1);
        let at = Instant::now();
        let handed = wait_for_taken_pass(handle, &never, Duration::from_secs(60)).expect("handed over");
        assert!(at.elapsed() < Duration::from_secs(10), "no wait on the read itself: {:?}", at.elapsed());
        assert_eq!(handed.0.total.load(Ordering::SeqCst), TAKEN_WAIT_MAX_UNREAD + 1);
        drop(release);
        // A superseded open stops waiting at once.
        let (_release, held) = std::sync::mpsc::channel();
        let input = pass_input(vec![pass_shot("superseded", false)]);
        let handle = TakenPass::start_with(input, dates_by_name(&[], Some(("superseded", held))), 1);
        let at = Instant::now();
        assert!(wait_for_taken_pass(handle, &|| true, Duration::from_secs(60)).is_some());
        assert!(at.elapsed() < Duration::from_secs(10));
        assert!(taken_wait_worthwhile(TAKEN_WAIT_MAX_UNREAD) && !taken_wait_worthwhile(TAKEN_WAIT_MAX_UNREAD + 1), "2,000 or fewer");
    }

    /// A `ScanDone` that never lands (a newer open replaced it) stops its read, and keeps the rows of a
    /// read that had finished. `Drop` is the only thing that can do this: the worker has already gone.
    ///
    /// FALSIFIER (L28): remove `PassHandle`'s `Drop`, or its merge.
    #[test]
    fn a_retired_scan_stops_its_pass() {
        // A read still running is told to stop.
        let (_release, held) = std::sync::mpsc::channel();
        let handle = TakenPass::start_with(pass_input(vec![pass_shot("retired-0", false)]), dates_by_name(&[], Some(("retired-0", held))), 1);
        let pass = handle.0.clone();
        let mut done = stale_scan_for_pass();
        done.taken_pass = Some(handle);
        assert!(!pass.cancel.load(Ordering::SeqCst));
        drop(done);
        assert!(pass.cancel.load(Ordering::SeqCst), "the read stops");
        // A read that had finished leaves its rows for the session.
        let shot = pass_shot("retired-1", false);
        let path = primary_file(&shot).unwrap().clone();
        let handle = TakenPass::start_with(pass_input(vec![shot]), row_reader(5), 1);
        wait_ended(&handle);
        let mut done = stale_scan_for_pass();
        done.taken_pass = Some(handle);
        assert!(!TAKEN_CACHE.lock().unwrap_or_else(|e| e.into_inner()).contains_key(&path), "not before the landing");
        drop(done);
        assert_eq!(TAKEN_CACHE.lock().unwrap_or_else(|e| e.into_inner()).get(&path).map(|r| r.1), Some(Some(5)));
    }

    fn stale_scan_for_pass() -> ScanDone {
        ScanDone { ahead: Default::default(), review_origin: Default::default(), changed_sources: HashSet::new(), stamps: None, partial: false, pending_edges: (false, false), source_order: Vec::new(), id: 9, dir: PathBuf::from("retired"), shots: Vec::new(), ratings: Vec::new(),
            marks: Vec::new(), start: 0, land: None, land_by_photo: None, extra: BTreeMap::new(), rotations: BTreeMap::new(),
            attrs: FolderAttrs::default(), had_file: false, from_ledger: false, identity: None, manifest: None,
            sort: (SortMethod::Taken, false), front_page: false, scan_err: false, scan_denied: false, unlisted_target: None, review_load: ReviewLoad::Loaded, taken_pass: None, delete_asks: None , reread_moves: None, member_listing: None, library: None }
    }

    /// One Delete of the photo on screen, as the reread after it runs: the file leaves, the folder is
    /// listed and sorted by the sort the folder has now, and the landing is by photo.
    fn delete_on_screen(dir: &Path, on_screen: &[Shot], at: usize, method: SortMethod) -> (Vec<Shot>, usize) {
        std::fs::remove_file(primary_file(&on_screen[at]).unwrap()).unwrap();
        let after = listed(dir, method, false);
        let land = land_by_photo(on_screen, at, &after, &[]);
        (after, land)
    }

    /// The memo doesn't change until the landing, so a Delete during the read lands on the next photo,
    /// in the order on screen, each time it is pressed. Two cases: a pick (the reread is
    /// still in the old order) and an open handed over (the list is in file-date order, unmerged). A
    /// Delete can also arrive after the read ended, with the landing held behind its dialog. Then the
    /// landing keeps the person on the same photo. Named by photo, never by position (L52, L53).
    ///
    /// FALSIFIER (L28): merge rows into the memo as they are read, or at the end of the read instead of
    /// at the landing (`run_taken_pass`).
    #[test]
    fn a_delete_during_the_read_lands_on_the_next_photo() {
        // File dates run P1 upward; capture dates run the other way, so any early merge shows.
        let photos: Vec<(String, u64)> = (1..=9).map(|i| (format!("P{i}"), 1_000 + i as u64)).collect();
        let refs: Vec<(&str, u64)> = photos.iter().map(|(n, s)| (n.as_str(), *s)).collect();
        let dates: Vec<(&str, i64)> = refs.iter().enumerate().map(|(i, (n, _))| (*n, 100 - i as i64)).collect();
        for (case, old_sort, order_desc) in [("a pick", SortMethod::Name, None), ("a handed-over open", SortMethod::Taken, Some(false))] {
            let folder = dated_folder("delete", &refs);
            let mut on_screen = listed(&folder.0, old_sort, false);
            assert_eq!(names(&on_screen), ["P1", "P2", "P3", "P4", "P5", "P6", "P7", "P8", "P9"], "{case}: the old order");
            let scan = falcon_decode::scan_folder_with_metadata(&folder.0).unwrap();
            let (release, held) = std::sync::mpsc::channel();
            let input = PassInput { dir: folder.0.clone(), shots: Arc::new(scan.shots), stamps: listing_stamps_of(&scan.metadata), order_desc, write_allowed: false };
            // One thread, so the rows before the held photo really have been read when the Deletes run.
            let handle = TakenPass::start_with(input, dates_by_name(&dates, Some(("P8", held))), 1);
            let until = Instant::now() + Duration::from_secs(30);
            while handle.0.done.load(Ordering::SeqCst) < 6 {
                assert!(Instant::now() < until, "{case}: the reader didn't reach the held photo");
                std::thread::yield_now();
            }
            // On P2, press Delete three times during the read.
            let mut at = 1;
            for next in ["P3", "P4", "P5"] {
                let (after, land) = delete_on_screen(&folder.0, &on_screen, at, old_sort);
                assert_eq!(after[land].name, next, "{case}: a Delete moves to the next photo");
                (on_screen, at) = (after, land);
            }
            // The read ends with its landing held behind a confirm dialog, and that Delete goes ahead.
            release.send(()).unwrap();
            wait_ended(&handle);
            let (after, land) = delete_on_screen(&folder.0, &on_screen, at, old_sort);
            assert_eq!(after[land].name, "P6", "{case}: still the old order, with the read finished");
            (on_screen, at) = (after, land);
            // The landing: rows in the memo, the new order, and the person on the same photo.
            handle.merge_finished();
            // It lands by photo: the one on screen now, found in the new order, as the landing finds it
            // (`land_by_photo`, which `photo_open::settle_landing` runs).
            let landed = listed(&folder.0, SortMethod::Taken, false);
            assert_eq!(names(&landed), ["P9", "P8", "P7", "P6", "P1"], "{case}: capture dates");
            let land = land_by_photo(&on_screen, at, &landed, &[]);
            assert_eq!(landed[land].name, "P6", "{case}: the same photo");
        }
    }

    /// R3: a photo whose modified time changed (Apply rotations, or saved in another program) keeps its
    /// place until it is read again, so nothing shifts and the next Delete still lands on the next photo.
    ///
    /// FALSIFIER (L28): in `taken_key`, make a row for another modified time fall to the file date.
    #[test]
    fn a_changed_file_keeps_its_place() {
        let folder = dated_folder("changed", &[("A", 1_000), ("B", 2_000), ("C", 3_000), ("D", 4_000), ("E", 5_000)]);
        let scan = falcon_decode::scan_folder_with_metadata(&folder.0).unwrap();
        // Capture dates in the opposite order to the file dates.
        let dates = |n: &str| match n { "A" => 50, "B" => 40, "C" => 30, "D" => 20, _ => 10 };
        merge_taken_rows(scan.shots.iter().map(|s| {
            let p = primary_file(s).unwrap();
            TakenRow { path: p.clone(), modified: scan.metadata[p].modified().ok(), date: Some(dates(&s.name)) }
        }).collect());
        let on_screen = listed(&folder.0, SortMethod::Taken, false);
        assert_eq!(names(&on_screen), ["E", "D", "C", "B", "A"]);
        // D is rotated and written: its file date moves past every other photo.
        set_file_time(primary_file(&on_screen[1]).unwrap(), 9_000);
        let kept = listed(&folder.0, SortMethod::Taken, false);
        assert_eq!(names(&kept), ["E", "D", "C", "B", "A"], "D keeps its place");
        // On C, delete: the next photo is B.
        let (after, land) = delete_on_screen(&folder.0, &kept, 2, SortMethod::Taken);
        assert_eq!(after[land].name, "B");
        // A photo read and found to have no date keeps its old place the same way.
        let p = primary_file(&after[3]).unwrap().clone();
        assert_eq!(after[3].name, "A");
        let was = std::fs::metadata(&p).unwrap().modified().ok();
        TAKEN_CACHE.lock().unwrap_or_else(|e| e.into_inner()).insert(p.clone(), (was, None));
        set_file_time(&p, 9_500);
        let row = |q: &PathBuf| TAKEN_CACHE.lock().unwrap_or_else(|e| e.into_inner()).get(q).copied();
        let now = std::fs::metadata(&p).unwrap().modified().ok();
        assert_eq!(taken_key(row, &after[3], now), systemtime_epoch(was.unwrap()), "its old file date");
        // A photo with no row at all still sorts by its file date.
        assert_eq!(taken_key(|_| None, &after[3], now), 9_500);
    }

    // ── Date taken sort: `falcon.cache` ────────────────────────────────────────────────────

    fn real_probe(m: &std::fs::Metadata) -> bool {
        falcon_decode::metadata_is_cloud_placeholder(m)
    }

    /// Run a read of `dir`, as an open or a pick does, with a counting reader. Returns how many photos
    /// it read, and the rows it would hand the memo.
    fn read_with_counter(dir: &Path, write_allowed: bool) -> (usize, Vec<TakenRow>) {
        let scan = falcon_decode::scan_folder_with_metadata(dir).unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let counted = calls.clone();
        let reader: PassReader = Arc::new(move |s, stamp| {
            counted.fetch_add(1, Ordering::SeqCst);
            Some(TakenRow { path: primary_file(s).unwrap().clone(), modified: stamp, date: Some(77) })
        });
        let input = PassInput { dir: dir.to_path_buf(), shots: Arc::new(scan.shots), stamps: listing_stamps_of(&scan.metadata), order_desc: None, write_allowed };
        let handle = TakenPass::start_with(input, reader, 2);
        wait_ended(&handle);
        writer_barrier(Duration::from_secs(5)); // the write, if the writer is up in this test process
        let rows = handle.0.finished.lock().unwrap().take().map_or(Vec::new(), |f| f.rows);
        (calls.load(Ordering::SeqCst), rows)
    }

    /// The format keeps what the memo needs: the listing's modified time to the digit, a date before
    /// 1970, and "read, no date", so a photo without one isn't read on every open. Against a real
    /// listing, because that is what a row is compared with.
    ///
    /// FALSIFIER (L28): store seconds, leave out rows with no date, or give up on negative dates.
    #[test]
    fn a_cache_round_trips_exactly() {
        let folder = dated_folder("roundtrip", &[("A", 0), ("B", 0), ("C", 0)]);
        let sub_second = std::time::UNIX_EPOCH + Duration::new(1_700_000_000, 123_456_700);
        for name in ["A", "B", "C"] {
            std::fs::File::options().write(true).open(folder.0.join(format!("{name}.png"))).unwrap().set_modified(sub_second).unwrap();
        }
        let scan = falcon_decode::scan_folder_with_metadata(&folder.0).unwrap();
        let stamps = listing_stamps_of(&scan.metadata);
        let row = |name: &str, date| {
            let p = folder.0.join(format!("{name}.png"));
            TakenRow { modified: Some(stamps[&p].1), path: p, date }
        };
        let rows = [row("A", Some(1_600_000_000)), row("B", None), row("C", Some(-86_400))];
        let bytes = encode_date_cache(&rows);
        assert_eq!(bytes.len(), DATE_CACHE_HEADER + 3 * DATE_CACHE_ROW);
        assert_eq!(DATE_CACHE_HEADER + 16_775 * DATE_CACHE_ROW, 402_632, "the size the owner was told");
        std::fs::write(folder.0.join(DATE_CACHE_NAME), &bytes).unwrap();
        assert_eq!(classify_date_cache(&folder.0), DateCacheState::Ours);
        let known = load_date_cache(&folder.0).expect("valid");
        for r in &rows {
            assert_eq!(known.date_of(&r.path, r.modified.unwrap()), Some(r.date), "{}", r.path.display());
        }
        // A fresh stat of the file agrees to the digit, so it stays a hit; and a time one tick away is
        // a different time, however near.
        let p = &rows[0].path;
        let exact = std::fs::metadata(p).unwrap().modified().unwrap();
        assert_eq!(known.date_of(p, exact), Some(rows[0].date));
        assert_eq!(known.date_of(p, exact + Duration::from_nanos(100)), None, "not the same modified time");
        // Through a real read: none of the three is read, and the no-date photo isn't a miss.
        let (reads, kept) = read_with_counter(&folder.0, true);
        assert_eq!(reads, 0, "nothing is read");
        assert_eq!(kept.len(), 3);
        assert_eq!(kept.iter().find(|r| r.path == rows[1].path).unwrap().date, None);
        assert_eq!(kept.iter().find(|r| r.path == rows[2].path).unwrap().date, Some(-86_400));
    }

    /// The hard rule for the file: a wrong or damaged one can only cost a re-read. It can't change
    /// which photo is which, lose a star or block opening. It also never shows up as a photo.
    ///
    /// FALSIFIER (L28): remove the checksum check, the version check, the length check, or the
    /// modified-time comparison in `date_of`.
    #[test]
    fn a_wrong_cache_costs_only_a_read() {
        let photos = [("A", 1_000), ("B", 2_000), ("C", 3_000)];
        let good = |folder: &DatedFolder| {
            let scan = falcon_decode::scan_folder_with_metadata(&folder.0).unwrap();
            let stamps = listing_stamps_of(&scan.metadata);
            let rows: Vec<TakenRow> = scan.shots.iter().map(|s| {
                let p = primary_file(s).unwrap();
                TakenRow { path: p.clone(), modified: Some(stamps[p].1), date: Some(5) }
            }).collect();
            encode_date_cache(&rows)
        };
        type Spoil = fn(&DatedFolder, Vec<u8>) -> Vec<u8>;
        let cases: [(&str, Spoil, usize); 7] = [
            ("truncated", |_, b| b[..b.len() - 3].to_vec(), 3),
            ("cut at the header", |_, b| b[..DATE_CACHE_HEADER].to_vec(), 3),
            ("one flipped byte", |_, mut b| { let at = b.len() - 1; b[at] ^= 1; b }, 3),
            ("a wrong version", |_, mut b| { b[16] = 9; b }, 3),
            ("a count that disagrees", |_, mut b| { b[20] = 2; b }, 3),
            ("a changed modified time", |f, b| { set_file_time(&f.0.join("B.png"), 9_000); b }, 1),
            ("an unknown name", |f, b| { std::fs::rename(f.0.join("B.png"), f.0.join("Z.png")).unwrap(); b }, 1),
        ];
        for (i, (what, spoil, unread)) in cases.into_iter().enumerate() {
            let folder = dated_folder(&format!("wrong-{i}"), &photos);
            let bytes = spoil(&folder, good(&folder));
            std::fs::write(folder.0.join(DATE_CACHE_NAME), bytes).unwrap();
            let (reads, rows) = read_with_counter(&folder.0, false);
            assert_eq!(reads, unread, "{what}: those photos are read again");
            assert_eq!(rows.len(), 3, "{what}: every photo has its date");
            // The photos and their stars are untouched, in any sort, and the file is no photo.
            let sel = BTreeMap::from([("A".to_string(), Sel { rating: 5, ..Sel::default() })]);
            let scan = falcon_decode::scan_folder_with_metadata(&folder.0).unwrap();
            assert_eq!(scan.shots.len(), 3, "{what}: falcon.cache is never a photo");
            let mut shots = scan.shots;
            sort_scanned_shots(&mut shots, SortMethod::Taken, false, &sel, &scan.metadata);
            let (ratings, _) = apply_selection(&sel, &shots);
            let starred = shots.iter().position(|s| s.name == "A").unwrap();
            assert_eq!(ratings[starred], 5, "{what}: A keeps its star");
        }
        // Over the cap: left alone and never read, so every photo is read.
        let folder = dated_folder("wrong-over", &photos);
        let big = std::fs::File::create(folder.0.join(DATE_CACHE_NAME)).unwrap();
        { use std::io::Write; (&big).write_all(DATE_CACHE_MAGIC).unwrap(); }
        big.set_len(DATE_CACHE_MAX_BYTES + 1).unwrap();
        drop(big);
        assert_eq!(classify_date_cache(&folder.0), DateCacheState::LeaveAlone);
        assert_eq!(read_with_counter(&folder.0, false).0, 3);
    }

    /// 14 November 2026 (the date-read fix): a version 1 file's "no date" rows were written by a
    /// reader that missed an iPhone HEIC's date (and a JPEG's cut off at 64 KiB), so they are not
    /// trusted: only those photos are read again, the dated rows are served, and the file is
    /// rewritten as version 2, whose rows are all trusted. A photo that again has no date is stored
    /// as a version 2 "no date" row, so it is read once and not on every open.
    ///
    /// FALSIFIER (L28): keep version 1's "no date" rows (the code before the fix, where
    /// `DATE_CACHE_VERSION` was 1: nothing is read again), accept only the current version in
    /// `decode_date_cache` (every photo is read), or write version 1 again (the second open reads the
    /// no-date photo again).
    #[test]
    fn a_version_1_no_date_row_is_read_again_once() {
        let folder = dated_folder("v1", &[("A", 1_000), ("B", 2_000), ("C", 3_000)]);
        let file = folder.0.join(DATE_CACHE_NAME);
        let scan = falcon_decode::scan_folder_with_metadata(&folder.0).unwrap();
        let stamps = listing_stamps_of(&scan.metadata);
        let path = |name: &str| folder.0.join(format!("{name}.png"));
        let row = |name: &str, date| TakenRow { modified: Some(stamps[&path(name)].1), path: path(name), date };
        let version_1 = |rows: &[TakenRow]| {
            let mut bytes = encode_date_cache(rows);
            bytes[16..20].copy_from_slice(&1u32.to_le_bytes());
            bytes
        };
        // One open, as a pick of Date taken does. The reader finds B's date; A and C have none.
        let open = || {
            let read = Arc::new(std::sync::Mutex::new(Vec::new()));
            let seen = read.clone();
            let reader: PassReader = Arc::new(move |s, stamp| {
                seen.lock().unwrap().push(s.name.clone());
                Some(TakenRow { path: primary_file(s).unwrap().clone(), modified: stamp, date: (s.name == "B").then_some(77) })
            });
            let scan = falcon_decode::scan_folder_with_metadata(&folder.0).unwrap();
            let input = PassInput { dir: folder.0.clone(), shots: Arc::new(scan.shots), stamps: listing_stamps_of(&scan.metadata), order_desc: None, write_allowed: true };
            let handle = TakenPass::start_with(input, reader, 2);
            wait_ended(&handle);
            writer_barrier(Duration::from_secs(5)); // the write, if the writer is up in this test process
            let rows = handle.0.finished.lock().unwrap().take().map_or(Vec::new(), |f| f.rows);
            let mut read = read.lock().unwrap().clone();
            read.sort();
            (read, rows)
        };
        let date = |rows: &[TakenRow], name: &str| rows.iter().find(|r| r.path == path(name)).map(|r| r.date);
        let version = || u32::from_le_bytes(std::fs::read(&file).unwrap()[16..20].try_into().unwrap());

        // Dated and "no date" rows: the dated one is served, the no-date ones are read again.
        std::fs::write(&file, version_1(&[row("A", Some(5)), row("B", None), row("C", None)])).unwrap();
        let (read, rows) = open();
        assert_eq!(read, ["B", "C"], "only the version 1 no-date rows are read again");
        assert_eq!(date(&rows, "A"), Some(Some(5)), "a dated version 1 row is served");
        assert_eq!(date(&rows, "B"), Some(Some(77)), "B gets its date");
        assert_eq!(date(&rows, "C"), Some(None), "C really has none");
        assert_eq!(version(), 2, "rewritten as version 2");
        assert_eq!(classify_date_cache(&folder.0), DateCacheState::Ours);
        // Version 2 is trusted in full: C's no-date row is not read again, and nothing is written.
        let written = std::fs::read(&file).unwrap();
        let (read, rows) = open();
        assert!(read.is_empty(), "a version 2 file is trusted: read {read:?}");
        assert_eq!((rows.len(), date(&rows, "B"), date(&rows, "C")), (3, Some(Some(77)), Some(None)));
        assert_eq!(std::fs::read(&file).unwrap(), written, "an unchanged folder writes nothing");

        // Every re-read photo again has no date: still rewritten, so the next open reads nothing.
        std::fs::write(&file, version_1(&[row("A", None), row("B", Some(6)), row("C", Some(7))])).unwrap();
        let (read, rows) = open();
        assert_eq!(read, ["A"]);
        assert_eq!(date(&rows, "A"), Some(None));
        assert_eq!(version(), 2, "rewritten although nothing new was dated");
        assert!(open().0.is_empty(), "…so the folder is not read again on every open");

        // A version 1 file with no "no date" row is trusted as it is, and stays as it is.
        let dated = version_1(&[row("A", Some(5)), row("B", Some(6)), row("C", Some(7))]);
        std::fs::write(&file, &dated).unwrap();
        let (read, rows) = open();
        assert!(read.is_empty(), "nothing to read again: read {read:?}");
        assert_eq!(date(&rows, "C"), Some(Some(7)));
        assert_eq!(std::fs::read(&file).unwrap(), dated, "left exactly as it was");
    }

    /// A cloud-only `falcon.cache` is never opened, replaced or removed: reading it would download it.
    /// The probe stands in for a placeholder, and a file that would fail to parse shows any read.
    ///
    /// FALSIFIER (L28): drop the `is_cloud` term from the classifier.
    #[test]
    fn a_cloud_only_cache_is_never_opened() {
        let folder = dated_folder("cloud", &[("A", 1_000)]);
        let file = folder.0.join(DATE_CACHE_NAME);
        let scan = falcon_decode::scan_folder_with_metadata(&folder.0).unwrap();
        let stamps = listing_stamps_of(&scan.metadata);
        let rows: Vec<TakenRow> = scan.shots.iter().map(|s| {
            let p = primary_file(s).unwrap();
            TakenRow { path: p.clone(), modified: Some(stamps[p].1), date: Some(5) }
        }).collect();
        let bytes = encode_date_cache(&rows);
        std::fs::write(&file, &bytes).unwrap();
        assert_eq!(classify_date_cache_with(&folder.0, |_| true), DateCacheState::LeaveAlone);
        assert!(load_date_cache_with(&folder.0, |_| true).is_none(), "no bytes are read");
        assert!(load_date_cache_with(&folder.0, |_| false).is_some(), "the same file, local");
        let wrote = write_date_cache_with(&folder.0, b"replacement", |_| true, |_, _| panic!("never written"));
        assert!(!wrote);
        assert_eq!(std::fs::read(&file).unwrap(), bytes, "byte-identical");
    }

    /// `write_atomic` renames over its target, so the classifier guards the write: someone else's file
    /// with this name is never overwritten, and Falcon's own with a damaged body is replaced.
    ///
    /// FALSIFIER (L28): call `write_atomic` without the classifier in `write_date_cache_with`.
    #[test]
    fn a_foreign_cache_is_never_overwritten() {
        let folder = dated_folder("foreign", &[("A", 1_000)]);
        let file = folder.0.join(DATE_CACHE_NAME);
        let new = encode_date_cache(&[]);
        for foreign in [&b"my own notes, nothing to do with Falcon, and long enough"[..], b"", b"short"] {
            std::fs::write(&file, foreign).unwrap();
            assert!(!write_date_cache(&folder.0, &new));
            assert_eq!(std::fs::read(&file).unwrap(), foreign, "left exactly as it was");
        }
        std::fs::remove_file(&file).unwrap();
        // A folder with this name.
        std::fs::create_dir(&file).unwrap();
        assert!(!write_date_cache(&folder.0, &new));
        assert!(file.is_dir());
        std::fs::remove_dir(&file).unwrap();
        // Nothing there: it is written.
        assert!(write_date_cache(&folder.0, &new));
        assert_eq!(std::fs::read(&file).unwrap(), new);
        // Falcon's header with a damaged body: replaced.
        let mut damaged = new.clone();
        damaged.extend_from_slice(b"junk");
        std::fs::write(&file, &damaged).unwrap();
        assert_eq!(classify_date_cache(&folder.0), DateCacheState::Ours);
        assert!(load_date_cache(&folder.0).is_none());
        assert!(write_date_cache(&folder.0, &new));
        assert_eq!(std::fs::read(&file).unwrap(), new);
    }

    /// The owner's limit decides only creation. It is created at 2,000 photos and above, where the
    /// person chose Date taken and sort memory is on, and never empty. An existing file goes on being
    /// used and updated below the limit, and an unchanged folder writes nothing. Run for real at the
    /// edge, because the file is what a person sees.
    ///
    /// FALSIFIER (L28): change `>=` to `>`, change the constant, or drop the `Ours` no-new-rows term or
    /// the no-rows term.
    #[test]
    fn the_limit_decides_only_creation() {
        use DateCacheState::*;
        assert_eq!(DATE_CACHE_MIN_PHOTOS, 2_000, "owner: 2,000 is fine");
        assert!(!date_cache_should_write(Absent, 1_999, 1_999, 1_999, true), "below the limit");
        assert!(date_cache_should_write(Absent, 2_000, 2_000, 2_000, true), "at the limit");
        assert!(date_cache_should_write(Absent, 2_000, 0, 2_000, true), "back to Date taken after a removal, nothing new read");
        assert!(!date_cache_should_write(Absent, 2_000, 2_000, 2_000, false), "sort memory off: nothing would use it");
        assert!(!date_cache_should_write(Absent, 5_000, 0, 0, true), "never an empty file: a folder all in the cloud");
        assert!(!date_cache_should_write(Ours, 16_775, 0, 16_775, true), "an unchanged folder writes nothing");
        assert!(date_cache_should_write(Ours, 16_775, 1, 16_775, true), "one new photo");
        assert!(date_cache_should_write(Ours, 1_500, 3, 1_500, true), "still in use below the limit");
        assert!(!date_cache_should_write(Ours, 16_775, 5, 16_775, false));
        assert!(!date_cache_should_write(LeaveAlone, 16_775, 5, 16_775, true), "someone else's");
        // The real thing, in a real folder, with listed photos that needn't exist.
        let t = std::time::UNIX_EPOCH + Duration::from_secs(1_000);
        let run = |tag: &str, photos: usize, cloud: bool, write_allowed: bool| {
            let folder = dated_folder(tag, &[]);
            let shots: Vec<Shot> = (0..photos).map(|i| {
                let mut s = shot(0, &format!("L{i}"), Some(folder.0.join(format!("L{i}.jpg"))), None);
                s.cloud_placeholder = cloud;
                s
            }).collect();
            let stamps: ListingStamps = shots.iter().map(|s| (primary_file(s).unwrap().clone(), (1, t))).collect();
            let input = PassInput { dir: folder.0.clone(), shots: Arc::new(shots), stamps, order_desc: None, write_allowed };
            let handle = TakenPass::start_with(input, row_reader(1), 4);
            wait_ended(&handle);
            writer_barrier(Duration::from_secs(5));
            std::fs::metadata(folder.0.join(DATE_CACHE_NAME)).ok().map(|m| m.len())
        };
        assert_eq!(run("limit-under", 1_999, false, true), None);
        assert_eq!(run("limit-at", 2_000, false, true), Some((DATE_CACHE_HEADER + 2_000 * DATE_CACHE_ROW) as u64));
        assert_eq!(run("limit-off", 2_000, false, false), None, "sort memory off");
        assert_eq!(run("limit-cloud", 2_000, true, true), None, "no rows, no file");
    }

    /// A cache is not a save. Through the real `writer_loop`, a cache write that can't happen raises no
    /// notice, never reaches the save sink, and touches no review save record. A folder Falcon can't
    /// write to just reads again next session.
    ///
    /// FALSIFIER (L28): route the cache through `WriteMsg::Write` (`enqueue_write`), or call `on_fail`
    /// from the arm.
    #[test]
    fn a_failed_cache_write_raises_no_notice() {
        let folder = dated_folder("no-notice", &[]);
        let missing = folder.0.join("gone");
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(WriteMsg::DateCacheWrite { dir: missing.clone(), data: encode_date_cache(&[]) }).unwrap();
        drop(tx);
        let mut sink_calls = 0;
        let mut fails = 0;
        writer_loop(rx, |_, _| { sink_calls += 1; Ok(()) }, |_, _| Ok(()), |_, _, _| fails += 1, |d| d.to_path_buf(), |_, _, _| {});
        assert_eq!((sink_calls, fails), (0, 0), "no save, no notice");
        assert!(!missing.exists());
        assert_eq!(review_save_status(&missing), None);
        assert_eq!(review_final_status(&missing), None);
        // A write that really fails is only an answer, and a panic inside it is too.
        assert!(!write_date_cache_with(&folder.0, b"x", |_| false, |_, _| Err(std::io::Error::other("read-only"))));
        assert!(!write_date_cache_with(&folder.0, b"x", |_| false, |_, _| panic!("a write that panics (the test)")));
        assert_eq!(classify_date_cache_with(&folder.0, real_probe), DateCacheState::Absent, "and leaves nothing behind");
    }

    /// A second spelling of a path that is no real file or folder of its own: a junction on Windows (no
    /// admin rights needed), a symbolic link on Unix.
    fn junction(link: &Path, target: &Path) {
        #[cfg(windows)]
        {
            let made = std::process::Command::new("cmd").arg("/C").arg("mklink").arg("/J").arg(link).arg(target)
                .stdout(std::process::Stdio::null()).status().unwrap();
            assert!(made.success(), "mklink /J {}", link.display());
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, link).unwrap();
    }

    /// THE HARD RULE (owner, twice): the only thing ever deleted is Falcon's own `falcon.cache`, never a
    /// photo or any other file. Everything beside it stays byte for byte in every case, and a file with
    /// the right name but anything else about it stays too. (That one line removes the file and the door
    /// has three callers is `the_date_cache_file_is_removed_through_one_door`, in `source_rules_tests.rs`.)
    ///
    /// FALSIFIER (L28): drop the header check, use `metadata` instead of `symlink_metadata` in the
    /// classifier (the file-link case, where this account can make a file link), drop the file-type
    /// term, or the safe-folder term.
    #[test]
    fn only_falcons_own_cache_is_ever_removed() {
        let valid = encode_date_cache(&[]);
        let photo = b"a photograph, not a cache".to_vec();
        let review = br#"{"photos":{}}"#.to_vec();
        let bystanders = |dir: &Path| {
            std::fs::write(dir.join("IMG_0001.jpg"), &photo).unwrap();
            std::fs::write(dir.join("falcon.jpg"), &photo).unwrap();
            std::fs::write(dir.join(SELECTION_FILE), &review).unwrap();
            std::fs::write(dir.join("falcon.cache.bak"), &valid).unwrap();
        };
        let bystanders_intact = |dir: &Path, what: &str| {
            assert_eq!(std::fs::read(dir.join("IMG_0001.jpg")).unwrap(), photo, "{what}: the photo");
            assert_eq!(std::fs::read(dir.join("falcon.jpg")).unwrap(), photo, "{what}: a photo called falcon");
            assert_eq!(std::fs::read(dir.join(SELECTION_FILE)).unwrap(), review, "{what}: the review file");
            assert_eq!(std::fs::read(dir.join("falcon.cache.bak")).unwrap(), valid, "{what}: another name");
        };
        // Files with the right name and the wrong everything else.
        let mut wrong_magic = valid.clone();
        wrong_magic[0] ^= 1;
        let mut longer = b"this is someone else's notes file, long enough to pass the size check".to_vec();
        longer.extend_from_slice(&[0; 64]);
        for (what, bytes) in [("a wrong header", wrong_magic.as_slice()), ("no header", longer.as_slice()), ("0 bytes", b"".as_slice()), ("31 bytes", &valid[..31])] {
            let folder = dated_folder("own-wrong", &[]);
            bystanders(&folder.0);
            let file = folder.0.join(DATE_CACHE_NAME);
            std::fs::write(&file, bytes).unwrap();
            assert!(!remove_own_date_cache(&folder.0), "{what}");
            assert_eq!(std::fs::read(&file).unwrap(), bytes, "{what}: left exactly as it was");
            bystanders_intact(&folder.0, what);
        }
        // A folder with this name, holding something.
        let folder = dated_folder("own-folder", &[]);
        bystanders(&folder.0);
        let file = folder.0.join(DATE_CACHE_NAME);
        std::fs::create_dir(&file).unwrap();
        std::fs::write(file.join("inside.txt"), b"kept").unwrap();
        assert!(!remove_own_date_cache(&folder.0));
        assert_eq!(std::fs::read(file.join("inside.txt")).unwrap(), b"kept");
        bystanders_intact(&folder.0, "a folder");
        // A link with this name to somewhere else, whose contents look like Falcon's own file.
        let folder = dated_folder("own-link", &[]);
        bystanders(&folder.0);
        let elsewhere = dated_folder("own-link-target", &[]);
        std::fs::write(elsewhere.0.join("keep.jpg"), &photo).unwrap();
        let link = folder.0.join(DATE_CACHE_NAME);
        junction(&link, &elsewhere.0);
        assert!(!remove_own_date_cache(&folder.0));
        assert!(std::fs::symlink_metadata(&link).is_ok(), "the link stays");
        assert_eq!(std::fs::read(elsewhere.0.join("keep.jpg")).unwrap(), photo);
        bystanders_intact(&folder.0, "a link");
        let _ = std::fs::remove_dir(&link).or_else(|_| std::fs::remove_file(&link));
        // A link to a file that looks like Falcon's own. Windows only lets some accounts make one, so
        // this row runs where it can; the link stays, and so does what it points at.
        #[cfg(windows)]
        let linked = std::os::windows::fs::symlink_file(elsewhere.0.join("target.cache"), &link);
        #[cfg(unix)]
        let linked = std::os::unix::fs::symlink(elsewhere.0.join("target.cache"), &link);
        std::fs::write(elsewhere.0.join("target.cache"), &valid).unwrap();
        if linked.is_ok() {
            assert_eq!(classify_date_cache(&folder.0), DateCacheState::LeaveAlone, "a link is never Falcon's own");
            assert!(!remove_own_date_cache(&folder.0));
            assert_eq!(std::fs::read(elsewhere.0.join("target.cache")).unwrap(), valid);
            assert!(std::fs::symlink_metadata(&link).is_ok());
            std::fs::remove_file(&link).unwrap();
        }
        // A valid file inside a folder reached through a link: not a safe folder, so it stays.
        let real = dated_folder("own-through-link", &[]);
        std::fs::write(real.0.join(DATE_CACHE_NAME), &valid).unwrap();
        let spelled = folder.0.join("spelled");
        junction(&spelled, &real.0);
        assert!(!remove_own_date_cache(&spelled));
        assert_eq!(std::fs::read(real.0.join(DATE_CACHE_NAME)).unwrap(), valid);
        let _ = std::fs::remove_dir(&spelled).or_else(|_| std::fs::remove_file(&spelled));
        // Cloud-only: never opened or removed.
        let folder = dated_folder("own-cloud", &[]);
        bystanders(&folder.0);
        std::fs::write(folder.0.join(DATE_CACHE_NAME), &valid).unwrap();
        assert!(!remove_own_date_cache_with(&folder.0, |_| true));
        assert_eq!(std::fs::read(folder.0.join(DATE_CACHE_NAME)).unwrap(), valid);
        // Nothing there, and no folder there.
        let folder = dated_folder("own-absent", &[]);
        bystanders(&folder.0);
        assert!(!remove_own_date_cache(&folder.0));
        assert!(!remove_own_date_cache(&folder.0.join("gone")));
        bystanders_intact(&folder.0, "nothing there");
        // Falcon's own file: removed, and nothing else.
        std::fs::write(folder.0.join(DATE_CACHE_NAME), &valid).unwrap();
        assert!(remove_own_date_cache(&folder.0));
        assert!(!folder.0.join(DATE_CACHE_NAME).exists());
        bystanders_intact(&folder.0, "the valid case");
        // Falcon's header with a damaged body is still Falcon's own.
        let mut damaged = valid.clone();
        damaged.extend_from_slice(b"junk");
        std::fs::write(folder.0.join(DATE_CACHE_NAME), &damaged).unwrap();
        assert!(remove_own_date_cache(&folder.0));
        bystanders_intact(&folder.0, "a damaged body");
    }

    /// The timing. Twenty seconds, or when Falcon closes, whichever comes first. Date taken within the
    /// twenty seconds keeps the file. A cache write for a folder about to lose its file, or while
    /// closing, is refused, so it can't come back.
    ///
    /// FALSIFIER (L28): change the delay, drop the refusal in `send_date_cache_write`, or let `close`
    /// leave a waiting removal unsent.
    #[test]
    fn removal_waits_twenty_seconds_and_a_repick_cancels_it() {
        let (a, b) = (PathBuf::from("C:/shoot-a"), PathBuf::from("C:/shoot-b"));
        let t0 = Instant::now();
        let mut pending = DateCachePending::default();
        pending.schedule(&a, t0);
        assert!(pending.take_due(t0 + Duration::from_millis(19_900)).is_empty(), "not at 19.9 s");
        assert!(pending.refuses_write(&a), "a write can't undo the removal to come");
        assert!(!pending.refuses_write(&b), "another folder writes as usual");
        assert_eq!(pending.take_due(t0 + Duration::from_secs(20)), vec![a.clone()], "at 20 s");
        assert!(pending.take_due(t0 + Duration::from_secs(40)).is_empty(), "once");
        assert!(!pending.refuses_write(&a), "and the folder can write again");
        // Date taken again within the twenty seconds keeps the file.
        pending.schedule(&a, t0);
        pending.cancel(&a);
        assert!(pending.take_due(t0 + Duration::from_secs(60)).is_empty());
        assert!(!pending.refuses_write(&a));
        // Closing sends everything still waiting, and raises the latch.
        pending.schedule(&a, t0);
        pending.schedule(&b, t0);
        let mut closing = pending.close();
        closing.sort();
        assert_eq!(closing, [a.clone(), b.clone()]);
        assert!(pending.take_due(t0 + Duration::from_secs(60)).is_empty(), "nothing twice");
        assert!(pending.refuses_write(&PathBuf::from("C:/shoot-c")), "no cache writes after the latch");
        // For real, on the process's own map: the write is refused, and goes through once cancelled.
        let folder = dated_folder("removal", &[]);
        let bytes = encode_date_cache(&[]);
        schedule_date_cache_removal(&folder.0);
        assert!(!send_date_cache_write(&folder.0, bytes.clone()), "refused while pending");
        writer_barrier(Duration::from_secs(5));
        assert!(!folder.0.join(DATE_CACHE_NAME).exists());
        cancel_date_cache_removal(&folder.0);
        assert!(send_date_cache_write(&folder.0, bytes));
        writer_barrier(Duration::from_secs(5));
        assert!(folder.0.join(DATE_CACHE_NAME).exists());
        // A due removal goes through the door when its time comes, and leaves the photo.
        std::fs::write(folder.0.join("IMG.jpg"), b"photo").unwrap();
        schedule_date_cache_removal(&folder.0);
        DATE_CACHE_PENDING.lock().unwrap_or_else(|e| e.into_inner()).due.insert(folder.0.clone(), Instant::now());
        send_due_date_cache_removals(Instant::now() + Duration::from_millis(1));
        writer_barrier(Duration::from_secs(5));
        assert!(!folder.0.join(DATE_CACHE_NAME).exists(), "removed");
        assert_eq!(std::fs::read(folder.0.join("IMG.jpg")).unwrap(), b"photo");
    }

    /// Owner: going back to the default order removes the file; the other sorts leave it, so moving to
    /// Rating and back to Date taken stays instant.
    ///
    /// FALSIFIER (L28): drop the `!desc` term in `date_cache_removal_wanted`, or widen it to other sorts.
    #[test]
    fn only_name_ascending_schedules_a_removal() {
        for method in [SortMethod::Taken, SortMethod::Modified, SortMethod::Created, SortMethod::Size, SortMethod::Kind, SortMethod::Rating] {
            for desc in [false, true] {
                assert!(!date_cache_removal_wanted(method, desc), "{method:?} {desc}");
            }
        }
        assert!(date_cache_removal_wanted(SortMethod::Name, false), "the default order");
        assert!(!date_cache_removal_wanted(SortMethod::Name, true), "Name descending isn't the default");
    }

    /// R8: the card shows the count in plain digits, with no grouping comma (the owner, 19 November 2026: "DO NOT
    /// use commas for ANY numbers it is unnecessary"), and appears only when a person would otherwise wonder: past a
    /// second, with reading still to do, and not for the last moment of a read.
    ///
    /// FALSIFIER: group the digits again (`4,210 of 16,775`); drop the elapsed term, or drop the time-left term in
    /// `date_card_shows`.
    #[test]
    fn the_card_shows_plain_digits_and_shows_after_a_second() {
        assert_eq!(date_card_text(4_210, 16_775), "Reading capture dates: 4210 of 16775");
        assert_eq!(date_card_text(999_999, 1_000_000), "Reading capture dates: 999999 of 1000000");
        let s = |secs: f64| Duration::from_secs_f64(secs);
        assert!(!date_card_shows(true, s(0.9), 100, 16_775), "not before a second");
        assert!(date_card_shows(true, s(1.0), 100, 16_775), "from a second on");
        assert!(date_card_shows(true, s(1.0), 0, 16_775), "a slow start is exactly when it matters");
        assert!(!date_card_shows(true, s(5.0), 0, 0), "nothing to read");
        assert!(!date_card_shows(true, s(5.0), 300, 300), "all read");
        assert!(!date_card_shows(false, s(5.0), 100, 300), "ended");
        // 2,000 photos read in 1.2 s: at a second, 1,667 are done and 0.2 s are left, so no flash.
        assert!(!date_card_shows(true, s(1.0), 1_667, 2_000));
        assert!(date_card_shows(true, s(1.0), 1_000, 2_000), "a second left");
    }

    /// R5: an open's read whose final order is the order on screen runs no reread, so no pause, no blank
    /// Info panel and no restarted decode at a moment the person didn't choose. It is asked once, and
    /// not if the folder was reread since that landing, or a pick is waiting.
    ///
    /// FALSIFIER (L28): drop the generation term or the pick term in `order_is_settled`, or compare
    /// without the read's rows (`taken_order_with`).
    #[test]
    fn same_order_skips_the_landing() {
        let photos = [("A", 1_000), ("B", 2_000), ("C", 3_000)];
        let run = |tag: &str, dates: &[(&str, i64)]| {
            let folder = dated_folder(tag, &photos);
            let scan = falcon_decode::scan_folder_with_metadata(&folder.0).unwrap();
            let input = PassInput { dir: folder.0.clone(), shots: Arc::new(scan.shots), stamps: listing_stamps_of(&scan.metadata), order_desc: Some(false), write_allowed: false };
            let handle = TakenPass::start_with(input, dates_by_name(dates, None), 2);
            wait_ended(&handle);
            let on_screen = listed(&folder.0, SortMethod::Taken, false);
            assert_eq!(names(&on_screen), ["A", "B", "C"], "file-date order on screen");
            (folder, handle, on_screen)
        };
        // Capture dates in the same order as the file dates.
        let same = [("A", 1), ("B", 2), ("C", 3)];
        let (_folder, handle, on_screen) = run("same", &same);
        let mut active = ActivePass::handed_over(handle, 7);
        assert!(active.order_is_settled(7, &on_screen), "nothing moves: no landing");
        assert!(!active.order_is_settled(7, &on_screen), "asked once");
        // No date at all also keeps the order: those photos sort by the same file dates.
        let (_folder, handle, on_screen) = run("no-dates", &[]);
        assert!(ActivePass::handed_over(handle, 7).order_is_settled(7, &on_screen));
        // Capture dates in another order land.
        let (_folder, handle, on_screen) = run("other", &[("A", 3), ("B", 2), ("C", 1)]);
        assert!(!ActivePass::handed_over(handle, 7).order_is_settled(7, &on_screen), "the order moves");
        // A Delete since that landing: its reread changed the list, so land.
        let (_folder, handle, on_screen) = run("reread", &same);
        assert!(!ActivePass::handed_over(handle, 7).order_is_settled(8, &on_screen));
        // A direction flip is waiting behind the read: land.
        let (_folder, handle, on_screen) = run("flip", &same);
        let mut flipped = ActivePass::handed_over(handle, 7);
        flipped.pick = Some(true);
        assert!(!flipped.order_is_settled(7, &on_screen));
        // A pick's read works out no order, so it always lands.
        let (_folder, handle, on_screen) = run("picked", &same);
        assert!(!ActivePass::picked(handle, false).order_is_settled(7, &on_screen));
        // The decision, and that it isn't held behind anything: nothing would close.
        assert_eq!(pass_landing_due(true, true, true), PassDue::Settled);
        assert_eq!(pass_landing_due(false, true, false), PassDue::Reading);
    }

    /// R6: the Resume offer follows the photo. After the order settles, `resume_index` finds that photo
    /// wherever it now sits, and nowhere if it has gone (L52).
    ///
    /// FALSIFIER (L28): make `resume_index` answer by the old position, or give a position when the name
    /// is gone.
    #[test]
    fn resume_follows_the_photo_name() {
        let shot_named = |n: &str| shot(0, n, Some(PathBuf::from(format!("{n}.jpg"))), None);
        let stand_in: Vec<Shot> = ["A", "B", "C", "D"].iter().map(|n| shot_named(n)).collect();
        let settled: Vec<Shot> = ["D", "C", "B", "A"].iter().map(|n| shot_named(n)).collect();
        let at_offer = resume_index(&stand_in, "B").unwrap();
        assert_eq!(stand_in[at_offer].name, "B");
        assert_eq!(settled[resume_index(&settled, "B").unwrap()].name, "B", "the same photo after the order settled");
        assert_ne!(resume_index(&settled, "B"), Some(at_offer), "where the old index would have gone wrong");
        assert_eq!(resume_index(&settled, "GONE"), None, "no jump");
    }

    /// v0.8.61 (owner ruling — replaces the v0.8.49 "Name-asc == scan order no-op" contract):
    /// Name sorts NATURALLY like Explorer — the a1b/a10b case, descending flips the comparator
    /// only, equal (case-insensitively identical) keys keep scan order BOTH directions, ids
    /// reassigned to keep id == index.
    #[test]
    fn sort_shots_name_natural_order_and_mirror() {
        // Scan order deliberately byte-ordered (a10b < a1b bytewise) — natural order must differ.
        let mk = || {
            vec![
                shot(0, "a10b", None, None),
                shot(1, "a1b", None, None),
                shot(2, "A2B", None, None), // case-insensitive: ranks between a1b and a9b
                shot(3, "a9b", None, None),
            ]
        };
        let sel = BTreeMap::new();
        let mut v = mk();
        sort_shots(&mut v, SortMethod::Name, false, &sel);
        assert_eq!(
            v.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
            ["a1b", "A2B", "a9b", "a10b"],
            "natural ascending (Explorer order, case-insensitive)"
        );
        assert_eq!(v.iter().map(|s| s.id).collect::<Vec<_>>(), [0, 1, 2, 3], "ids reassigned");
        let mut v = mk();
        sort_shots(&mut v, SortMethod::Name, true, &sel);
        assert_eq!(
            v.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
            ["a10b", "a9b", "A2B", "a1b"],
            "descending = flipped comparator"
        );
        assert_eq!(v.iter().map(|s| s.id).collect::<Vec<_>>(), [0, 1, 2, 3]);
        // Equal keys (case-insensitively identical names) keep SCAN order in BOTH directions.
        let mk2 = || vec![shot(0, "IMG", None, None), shot(1, "img", None, None), shot(2, "Img", None, None)];
        for desc in [false, true] {
            let mut v = mk2();
            sort_shots(&mut v, SortMethod::Name, desc, &sel);
            assert_eq!(
                v.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
                ["IMG", "img", "Img"],
                "case-equal names are ties → stable scan order (desc={desc})"
            );
        }
    }

    /// The natural comparator's concrete pins (the owner's a1b/a10b case + the classic traps).
    #[test]
    fn natural_name_cmp_pins() {
        use std::cmp::Ordering::*;
        let lt = |a: &str, b: &str| {
            assert_eq!(natural_name_cmp(a, b), Less, "{a:?} < {b:?}");
            assert_eq!(natural_name_cmp(b, a), Greater, "{b:?} > {a:?}");
        };
        // the owner's case: digit runs as whole numbers
        lt("a1b", "a2b");
        lt("a2b", "a9b");
        lt("a9b", "a10b");
        lt("a10b", "a11b");
        // leading zeros: numeric value first (IMG_001 < IMG_2), fewer digits break value ties
        lt("IMG_001", "IMG_2");
        lt("IMG_1", "IMG_001"); // equal value 1 → fewer digits first (deterministic)
        lt("IMG_1", "IMG_01");
        // case-insensitive text (equality is a tie, not an order)
        assert_eq!(natural_name_cmp("img", "IMG"), Equal);
        assert_eq!(natural_name_cmp("IMG_5", "img_7"), Less);
        // pure digits, and digits-only vs mixed (digits sort before text)
        lt("9", "10");
        lt("0", "00"); // equal value → fewer digits first
        lt("10", "10a"); // exhausted prefix first
        lt("1cat", "acat"); // digit run before text run
        // unicode stems: stable by codepoint; digit fields still compare numerically
        lt("截屏2025-12-13 21.24.9", "截屏2025-12-13 21.24.40");
        assert_eq!(natural_name_cmp("截屏a", "截屏a"), Equal);
        // huge digit runs must not overflow (value compared by stripped length, not parsed)
        lt("99999999999999999999999999999999", "100000000000000000000000000000000");
        // v0.8.61 owner amendment: multi-run date/time filenames are FIRST-CLASS cases.
        // A screenshot burst resolves on the TIME run (dates equal, spaces + multiple runs):
        lt("Screenshot 2026-07-16 125538", "Screenshot 2026-07-16 125540");
        // adjacent DATES resolve on the day run:
        lt("Screenshot 2026-07-16 a", "Screenshot 2026-07-17 a");
        lt("截屏2025-12-13 21.24.40", "截屏2025-12-14 21.24.40");
        // numerically-EQUAL runs with different zero-padding (the leading-zero tiebreak — the
        // classic total-order trap): 7 == 07 by value → fewer digits first, deterministically,
        // and the compare must NOT fall through to the later runs.
        lt("Screenshot 2026-7-16 x", "Screenshot 2026-07-16 x");
        // …but a REAL numeric difference in a later run still wins over the padding tiebreak
        // of an earlier EQUAL-VALUE pair? No — segments compare left to right: the padded pair
        // decides FIRST (total order needs exactly this determinism). Pin the precedence:
        lt("a 7 9", "a 07 8"); // 7 vs 07 decides (fewer digits first); the 9-vs-8 never speaks
    }

    /// Property-style total-order audit on a NASTY fixture set (Rust's sort PANICS on a comparator
    /// that violates total order — mixed digit/text boundaries and leading-zero ties are the classic
    /// traps): antisymmetry + transitivity over all pairs/triples, plus an actual sort (no panic).
    #[test]
    fn natural_name_cmp_is_a_total_order() {
        use std::cmp::Ordering;
        let fx = [
            "", "0", "00", "1", "01", "001", "10", "9", "a", "A", "a0", "0a", "a01b", "a1b",
            "a1b2", "a10b", "a2b", "A2B", "a2c", "IMG_001", "IMG_1", "img_2", "IMG", "img",
            "HWU_0544E", "7O7A1389", "DSC00042", "截屏2025-12-13 21.24.40", "截屏2025-12-13 21.24.4",
            "shot (2)", "shot (10)", "99999999999999999999999999999999", "1a1", "1a01", "a-1", "a_1",
            // v0.8.61 owner amendment: multi-run date/time shapes (spaces + several digit runs +
            // zero-padding variants of NUMERICALLY-EQUAL runs — the total-order trap set).
            "Screenshot 2026-07-16 125538", "Screenshot 2026-07-16 125540",
            "Screenshot 2026-7-16 x", "Screenshot 2026-07-16 x", "Screenshot 2026-07-17 x",
            "IMG 2026-7-9 1.2.3", "IMG 2026-07-09 1.2.3", "a 7 9", "a 07 8",
        ];
        // antisymmetry (+ the Equal cases agreeing both ways)
        for a in fx {
            assert_eq!(natural_name_cmp(a, a), Ordering::Equal, "reflexive Equal for {a:?}");
            for b in fx {
                assert_eq!(
                    natural_name_cmp(a, b),
                    natural_name_cmp(b, a).reverse(),
                    "antisymmetry broke on ({a:?}, {b:?})"
                );
            }
        }
        // transitivity: a<=b && b<=c ⇒ a<=c over every triple (covers Less and Equal chains)
        for a in fx {
            for b in fx {
                for c in fx {
                    let (ab, bc, ac) =
                        (natural_name_cmp(a, b), natural_name_cmp(b, c), natural_name_cmp(a, c));
                    if ab != Ordering::Greater && bc != Ordering::Greater {
                        assert_ne!(
                            ac,
                            Ordering::Greater,
                            "transitivity broke: {a:?} <= {b:?} <= {c:?} but {a:?} > {c:?}"
                        );
                    }
                }
            }
        }
        // and the real thing: a full sort of the nasty set must not panic
        let mut v: Vec<&str> = fx.to_vec();
        v.sort_by(|a, b| natural_name_cmp(a, b));
    }

    /// Rating: from the selection map (unrated = 0); DESC puts the stars first; ties keep the scan
    /// order in BOTH directions (stable — descending is not a blind reverse).
    #[test]
    fn sort_shots_rating_stable_ties() {
        let mut sel = BTreeMap::new();
        sel.insert("b".to_string(), Sel { rating: 5, flag: false, reject: false });
        sel.insert("d".to_string(), Sel { rating: 3, flag: false, reject: false });
        let mk = || {
            vec![
                shot(0, "a", None, None), // unrated
                shot(1, "b", None, None), // ★5
                shot(2, "c", None, None), // unrated
                shot(3, "d", None, None), // ★3
            ]
        };
        let mut v = mk();
        sort_shots(&mut v, SortMethod::Rating, true, &sel);
        assert_eq!(v.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["b", "d", "a", "c"], "stars first, unrated ties keep scan order");
        let mut v = mk();
        sort_shots(&mut v, SortMethod::Rating, false, &sel);
        assert_eq!(v.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["a", "c", "d", "b"], "asc: unrated (0) first, ties stable");
    }

    /// Kind: sorts by the visible badge label; the PAIR key is the shot (a RAW+JPG pair is one
    /// unit — badge "R+J"), ties keep scan order.
    #[test]
    fn sort_shots_kind_uses_badge_and_pair_semantics() {
        let sel = BTreeMap::new();
        let mut v = vec![
            shot(0, "t", Some(PathBuf::from("t.tif")), None),                            // TIFF
            shot(1, "p1", Some(PathBuf::from("p1.jpg")), Some(PathBuf::from("p1.cr3"))), // R+J (one unit)
            shot(2, "r", None, Some(PathBuf::from("r.cr3"))),                            // RAW
            shot(3, "j", Some(PathBuf::from("j.jpg")), None),                            // JPG
            shot(4, "p2", Some(PathBuf::from("p2.jpg")), Some(PathBuf::from("p2.cr3"))), // R+J (tie w/ p1)
        ];
        sort_shots(&mut v, SortMethod::Kind, false, &sel);
        assert_eq!(
            v.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
            ["j", "p1", "p2", "r", "t"],
            "JPG < R+J < RAW < TIFF (byte order of the badge), pair ties in scan order"
        );
    }

    /// Size: keyed on the PRIMARY file (finished image first, else the RAW) with real on-disk
    /// files; both directions; a pathless/missing file keys 0 (sorts first ascending).
    #[test]
    fn sort_shots_size_primary_file() {
        let dir = std::env::temp_dir().join("falcon_test_sort_size");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mk_file = |name: &str, len: usize| {
            let p = dir.join(name);
            std::fs::write(&p, vec![0u8; len]).unwrap();
            p
        };
        let big = mk_file("big.jpg", 3000);
        let mid = mk_file("mid.jpg", 2000);
        let small = mk_file("small.jpg", 1000);
        let raw_big = mk_file("pair.cr3", 9000); // the RAW is NOT the pair's size key…
        let pair_jpg = mk_file("pair.jpg", 1500); // …its finished JPG is (the primary file)
        let sel = BTreeMap::new();
        let mut v = vec![
            shot(0, "big", Some(big), None),
            shot(1, "mid", Some(mid), None),
            shot(2, "small", Some(small), None),
            shot(3, "pair", Some(pair_jpg), Some(raw_big)),
        ];
        sort_shots(&mut v, SortMethod::Size, false, &sel);
        assert_eq!(
            v.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
            ["small", "pair", "mid", "big"],
            "ascending by the PRIMARY file's size (the pair keys on its 1500-byte JPG, not the 9000-byte RAW)"
        );
        let mut v2 = v.clone();
        sort_shots(&mut v2, SortMethod::Size, true, &sel);
        assert_eq!(v2.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["big", "mid", "pair", "small"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// v0.8.128 (A1.3): the DISPOSITION of a destination that already exists, as a pure decision.
    /// This is the line that closes the corruption masking: before it, every `AlreadyExists` was
    /// "skip (exists)", so a file truncated by a quit, a crash or a power cut — from this build or
    /// from any build before the marker protocol — was reported as already-delivered for ever.
    ///
    /// Falsifier: skip a present marker or size mismatch; both require attention.
    /// Marker age cannot authorize deleting files. Missing stats alone accuse nobody.
    #[test]
    fn an_existing_destination_is_a_skip_or_attention_but_never_an_unowned_rewrite() {
        // v0.8.131 (F-P9): with NO manifest record every arm below is byte-identical to v0.8.130 —
        // which is the point of `None` meaning "today's behaviour". The record-bearing arms are the
        // row underneath.
        let none: Option<ManifestRec> = None;
        // No marker, sizes agree → the ordinary re-run skip.
        assert_eq!(dest_verdict(false, Some(1000), Some(1000), none), DestVerdict::Skip);
        // No marker, sizes DIFFER → the truncation class, made visible.
        assert_eq!(
            dest_verdict(false, Some(12), Some(1000), none),
            DestVerdict::Attention,
            "a size mismatch is never a silent skip"
        );
        assert_eq!(dest_verdict(false, Some(0), Some(1000), none), DestVerdict::Attention, "0 bytes counts");
        // Any marker: age does not establish ownership or writer liveness.
        assert_eq!(
            dest_verdict(true, Some(0), Some(1000), none),
            DestVerdict::Attention,
            "a marker never authorizes reclaiming files"
        );
        // A FRESH marker: bytes are landing in it right now. Multi-instance Falcon is supported, so
        // this is somebody else's copy in flight — shout, never delete.
        assert_eq!(
            dest_verdict(true, Some(0), Some(1000), none),
            DestVerdict::Attention,
            "a marker still being written belongs to a live run"
        );
        assert_eq!(dest_verdict(true, Some(500), Some(1000), none), DestVerdict::Attention);
        // Evidence-free: a stat we could not read may not be used to accuse a file of being wrong.
        assert_eq!(dest_verdict(false, None, Some(1000), none), DestVerdict::Skip, "an unreadable stat accuses nobody");
        assert_eq!(dest_verdict(false, Some(1000), None, none), DestVerdict::Skip);
    }

    /// v0.8.131 (F-P9) — WHAT THE MANIFEST RECORD CHANGES, AND WHAT IT MUST NEVER CHANGE.
    ///
    /// The headline workflow is copy → edit in ./Picks → re-copy, and v0.8.130 reported its
    /// result as "· N need attention (see log)" in error styling: the feature's own success,
    /// described as a fault. The discriminator is SIZE-KEYED and clock-free — the mtime one the
    /// intent proposed is dead (NTFS ordering is unspecified, FAT's DST volume shift moves whole
    /// hours, the stored 0 was a sentinel, and two producers write these files).
    ///
    /// THE ANTI-MASKING ROW is the third block: a record-present destination that changed is still
    /// COUNTED and still logged. It reddens if anyone later silences that arm, which is the
    /// v0.8.128 truncation-masking class trying to come back through the new door.
    ///
    /// FALSIFIER (L28): drop the `d == 0` arm and the zero-byte row reddens (Falcon's own dead run
    /// leaves exactly that shape at a final name); return `Skip` for `Diverged` and the anti-masking
    /// row reddens; compare against `src_len` instead of `rec.size` and the source-changed row
    /// reddens — the two are the same number only when nothing has moved, which is the case this
    /// whole verdict exists to tell apart.
    #[test]
    fn a_recorded_destination_tells_an_edit_from_a_truncation() {
        let rec = |size: u64| Some(ManifestRec { size, mtime: Some(1_700_000_000) });
        // (1) We wrote 1000 bytes; the file is 1200 now and the source is unchanged at 1000.
        // Something changed the deliverable — counted, logged, NOT an error, and never "edited".
        assert_eq!(
            dest_verdict(false, Some(1200), Some(1000), rec(1000)),
            DestVerdict::Diverged { dest_changed: true },
            "the destination is not what Falcon wrote"
        );
        // (2) The destination is EXACTLY what we wrote; the source is what moved.
        assert_eq!(
            dest_verdict(false, Some(1000), Some(1400), rec(1000)),
            DestVerdict::Diverged { dest_changed: false },
            "the mismatch is source-side"
        );
        // (3) THE ANTI-MASKING ROW: a record must never turn a mismatch into silence.
        assert_ne!(dest_verdict(false, Some(1200), Some(1000), rec(1000)), DestVerdict::Skip);
        assert_ne!(dest_verdict(false, Some(1000), Some(1400), rec(1000)), DestVerdict::Skip);
        // (4) ZERO BYTES is always Attention, record or no record: it is the one bad state Falcon's
        // OWN dead run can leave at a final name (claim, then die before the rename).
        assert_eq!(dest_verdict(false, Some(0), Some(1000), rec(0)), DestVerdict::Attention);
        assert_eq!(dest_verdict(false, Some(0), Some(1000), rec(1000)), DestVerdict::Attention);
        // (5) A FRESH .part still wins — the fourth verdict is decided inside the no-marker branch,
        // never as a post-hoc filter over the result.
        assert_eq!(dest_verdict(true, Some(1200), Some(1000), rec(1000)), DestVerdict::Attention);
        // (6) …and a record cannot manufacture a mismatch: equal sizes are still a plain Skip.
        assert_eq!(dest_verdict(false, Some(1000), Some(1000), rec(4)), DestVerdict::Skip);
        // (7) NO CLOCK ANYWHERE: the verdict is identical with the mtime absent.
        assert_eq!(
            dest_verdict(false, Some(1200), Some(1000), Some(ManifestRec { size: 1000, mtime: None })),
            DestVerdict::Diverged { dest_changed: true }
        );
    }

    // Falsifier: infer ownership/death from marker age and remove the final file.
    // Real filesystem evidence: a marker older than a minute is not authority to
    // delete a pre-existing finished photo. No live writer or large copy is needed.
    #[test]
    fn refinement_old_marker_does_not_authorize_deleting_a_deliverable() {
        let dir=std::env::temp_dir().join(format!("falcon_marker_old_{}",std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let source=dir.join("A.jpg"); std::fs::write(&source,b"original photo").unwrap();
        let out=dir.join("Sel"); std::fs::create_dir_all(&out).unwrap();
        let final_path=out.join("A.jpg"); std::fs::write(&final_path,b"edited copy that must survive").unwrap();
        let marker=part_marker(&final_path); std::fs::write(&marker,b"unrelated old work").unwrap();
        let old=std::time::SystemTime::now()-std::time::Duration::from_secs(120);
        std::fs::File::options().write(true).open(&marker).unwrap()
            .set_times(std::fs::FileTimes::new().set_modified(old)).unwrap();
        let prior=stat_rec(&final_path).unwrap();
        write_export_manifest(&out,&[("A.jpg".into(),ManifestOutcome::Ok,Some(prior))]);
        let shots=[shot(0,"A",Some(source),None)];
        let result=export_marked(&dir,&shots,&[MARK_FLAG],MARK_FLAG,"Sel",false,
            CopyContent::JpgOnly,&AtomicBool::new(false),true);
        let final_bytes=std::fs::read(&final_path).unwrap();
        let marker_bytes=std::fs::read(&marker).ok();
        let recorded=read_export_manifest(&out).unwrap().files.get("A.jpg").copied();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(final_bytes,b"edited copy that must survive","age does not prove a dead/owned copy");
        assert_eq!(marker_bytes,Some(b"unrelated old work".to_vec()));
        assert_eq!(recorded.map(|r|r.size),Some(prior.size),"attention preserves the prior record");
        assert_eq!((result.0,result.1,result.2,result.4),(0,0,0,1));
    }

    // O1 falsifier: omit stale-empty recovery. The first run must finish the actual file,
    // not keep reporting Attention. Re-running a completed copy remains an ordinary skip.
    #[test]
    fn refinement_interrupted_copy_and_move_recover_without_truncating_linked_markers() {
        let dir = std::env::temp_dir().join(format!("falcon_recover_copy_{}_{}",
            std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir_all(&dir).unwrap();
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(120);
        let mut results = Vec::new();
        for move_files in [false, true] {
            let name = if move_files { "move" } else { "copy" };
            let source = dir.join(format!("{name}.jpg"));
            let bytes = vec![0xa5; 4096];
            std::fs::write(&source, &bytes).unwrap();
            let out = dir.join(name); std::fs::create_dir_all(&out).unwrap();
            let dest = out.join(source.file_name().unwrap());
            std::fs::write(&dest, []).unwrap();
            // A hard link makes an accidental truncating open observable on both platforms.
            let sentinel = dir.join(format!("{name}.bin"));
            std::fs::write(&sentinel, vec![0x77; 1000]).unwrap();
            let part = part_marker(&dest); std::fs::hard_link(&sentinel, &part).unwrap();
            std::fs::File::options().write(true).open(&part).unwrap()
                .set_times(std::fs::FileTimes::new().set_modified(old)).unwrap();
            let shots = [shot(0, name, Some(source.clone()), None)];
            let first = export_marked(&dir, &shots, &[MARK_FLAG], MARK_FLAG, name, move_files,
                CopyContent::JpgOnly, &AtomicBool::new(false), !move_files);
            let next = if move_files { None } else { Some(export_marked(&dir, &shots, &[MARK_FLAG],
                MARK_FLAG, name, false, CopyContent::JpgOnly, &AtomicBool::new(false), true)) };
            results.push((name, (first.0, first.1, first.2, first.4),
                next.map(|r| (r.0, r.1, r.2, r.4)), std::fs::read(&dest).unwrap(),
                part.exists(), std::fs::read(&sentinel).unwrap(), source.exists(),
                read_export_manifest(&out).and_then(|m| m.files.get(&format!("{name}.jpg")).copied())));
        }
        assert!(dir.canonicalize().unwrap().starts_with(std::env::temp_dir().canonicalize().unwrap()));
        std::fs::remove_dir_all(&dir).unwrap();
        for (name, first, next, bytes, marker, sentinel, source, record) in results {
            assert_eq!(first, (1, 0, 0, 0), "{name}: abandoned copy must recover on first run");
            assert_eq!(bytes, vec![0xa5; 4096]); assert!(!marker);
            assert_eq!(sentinel, vec![0x77; 1000], "unlink must not truncate a linked file");
            assert_eq!(source, name == "copy");
            if name == "copy" {
                assert_eq!(next, Some((0, 1, 0, 0)));
                assert_eq!(record.unwrap().size, 4096, "only completed output is recorded");
            }
        }
    }

    #[test]
    fn refinement_interrupted_undo_recovers_the_complete_original() {
        let dir = std::env::temp_dir().join(format!("falcon_recover_undo_{}_{}",
            std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        let rejected = dir.join("Rejected"); std::fs::create_dir_all(&rejected).unwrap();
        let original = dir.join("A.jpg"); let moved = rejected.join("A.jpg");
        std::fs::write(&moved, vec![0xa5; 4096]).unwrap();
        std::fs::write(&original, []).unwrap();
        let marker = part_marker(&original); std::fs::write(&marker, vec![0x77; 1000]).unwrap();
        std::fs::File::options().write(true).open(&marker).unwrap().set_times(
            std::fs::FileTimes::new().set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(120))).unwrap();
        let moves = [(original.clone(), moved.clone())];
        let result = undo_moves(&moves); let next = undo_moves(&moves);
        let bytes = std::fs::read(&original).unwrap();
        let remains = (moved.exists(), marker.exists());
        assert!(dir.canonicalize().unwrap().starts_with(std::env::temp_dir().canonicalize().unwrap()));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(result, (1, 0, 0, 0), "restore must recover the stale empty claim");
        assert_eq!(next, (0, 1, 0, 0));
        assert_eq!(bytes, vec![0xa5; 4096]); assert_eq!(remains, (false, false));
    }

    #[test]
    fn refinement_recovery_refuses_fresh_or_ambiguous_leftovers() {
        let dir = std::env::temp_dir().join(format!("falcon_recover_refuse_{}_{}",
            std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut results = Vec::new();
        for case in ["fresh", "future", "nonempty", "missing-final", "directory-final", "missing-source"] {
            let base = dir.join(case); std::fs::create_dir_all(&base).unwrap();
            let src = base.join("A.jpg");
            if case != "missing-source" { std::fs::write(&src, b"complete source").unwrap(); }
            let out = base.join("Sel"); std::fs::create_dir_all(&out).unwrap();
            let dest = out.join("A.jpg");
            match case {
                "missing-final" => {},
                "directory-final" => std::fs::create_dir(&dest).unwrap(),
                "nonempty" => std::fs::write(&dest, b"edited photo").unwrap(),
                _ => std::fs::write(&dest, []).unwrap(),
            }
            let before = std::fs::read(&dest).ok();
            let marker = part_marker(&dest); std::fs::write(&marker, b"unfinished").unwrap();
            let now = std::time::SystemTime::now();
            let time = match case {
                "fresh" => now,
                "future" => now + std::time::Duration::from_secs(120),
                _ => now - std::time::Duration::from_secs(120),
            };
            std::fs::File::options().write(true).open(&marker).unwrap()
                .set_times(std::fs::FileTimes::new().set_modified(time)).unwrap();
            let prior = ManifestRec { size: 900, mtime: Some(1) };
            write_export_manifest(&out, &[("A.jpg".into(), ManifestOutcome::Ok, Some(prior))]);
            let shots = [shot(0, "A", Some(src.clone()), None)];
            let r = export_marked(&base, &shots, &[MARK_FLAG], MARK_FLAG, "Sel", false,
                CopyContent::JpgOnly, &AtomicBool::new(false), true);
            let undo = undo_moves(&[(dest.clone(), src)]);
            results.push((case, (r.0, r.1, r.2, r.4), undo, before == std::fs::read(&dest).ok(),
                std::fs::read(&marker).ok(), read_export_manifest(&out).unwrap().files.get("A.jpg").map(|r| r.size)));
        }
        assert!(dir.canonicalize().unwrap().starts_with(std::env::temp_dir().canonicalize().unwrap()));
        std::fs::remove_dir_all(&dir).unwrap();
        for (case, export, undo, unchanged, marker, record) in results {
            assert_eq!(export, (0, 0, 0, 1), "{case}");
            assert_eq!(undo, if case == "missing-source" { (0, 1, 0, 0) } else { (0, 0, 1, 0) }, "{case}");
            assert!(unchanged, "{case}: final changed");
            assert_eq!(marker.as_deref(), Some(b"unfinished".as_slice()), "{case}");
            assert_eq!(record, if case == "missing-final" { None } else { Some(900) },
                "{case}: keep existing records; the manifest normally prunes confirmed missing outputs");
        }
        // Unknown/future times fail closed, and the timeout boundary is explicit.
        let now = std::time::SystemTime::now();
        assert!(!part_recovery_due(None, now));
        assert!(!part_recovery_due(Some(now + std::time::Duration::from_secs(1)), now));
        assert!(!part_recovery_due(Some(now - std::time::Duration::from_secs(59)), now));
        assert!(part_recovery_due(Some(now - std::time::Duration::from_secs(60)), now));
    }

    #[cfg(windows)]
    #[test]
    fn refinement_recovery_unlink_failure_preserves_the_claim_and_record() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = std::env::temp_dir().join(format!("falcon_recover_locked_{}_{}",
            std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("A.jpg"); std::fs::write(&source, b"complete source").unwrap();
        let out = dir.join("Sel"); std::fs::create_dir_all(&out).unwrap();
        let dest = out.join("A.jpg"); std::fs::write(&dest, []).unwrap();
        let marker = part_marker(&dest); std::fs::write(&marker, b"unfinished").unwrap();
        std::fs::File::options().write(true).open(&marker).unwrap().set_times(std::fs::FileTimes::new()
            .set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(120))).unwrap();
        write_export_manifest(&out, &[("A.jpg".into(), ManifestOutcome::Ok, Some(ManifestRec { size: 99, mtime: None }))]);
        // Readers/writers allowed, deletion denied; exercises an actual unlink error.
        let locked = std::fs::OpenOptions::new().read(true).share_mode(0x1 | 0x2).open(&marker).unwrap();
        let result = export_marked(&dir, &[shot(0, "A", Some(source.clone()), None)], &[MARK_FLAG],
            MARK_FLAG, "Sel", false, CopyContent::JpgOnly, &AtomicBool::new(false), true);
        let undo = undo_moves(&[(dest.clone(), source)]);
        let bytes = std::fs::read(&dest).unwrap(); let part = std::fs::read(&marker).unwrap();
        let record = read_export_manifest(&out).unwrap().files["A.jpg"].size;
        drop(locked);
        assert!(dir.canonicalize().unwrap().starts_with(std::env::temp_dir().canonicalize().unwrap()));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!((result.0, result.1, result.2, result.4), (0, 0, 0, 1));
        assert_eq!(undo, (0, 0, 1, 0)); assert!(bytes.is_empty());
        assert_eq!(part, b"unfinished"); assert_eq!(record, 99);
    }

    /// An interrupted copy's leftovers, as `refinement_recovery_unlink_failure_preserves_the_claim_and_record`
    /// builds them: the source, the empty claim at the final name, a marker two minutes old, the old record.
    #[cfg(windows)]
    fn interrupted_copy(tag: &str) -> (PathBuf, PathBuf, PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("falcon_recover_{tag}_{}_{}",
            std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("A.jpg"); std::fs::write(&source, b"complete source").unwrap();
        let out = dir.join("Sel"); std::fs::create_dir_all(&out).unwrap();
        let dest = out.join("A.jpg"); std::fs::write(&dest, []).unwrap();
        let marker = part_marker(&dest); std::fs::write(&marker, b"unfinished").unwrap();
        std::fs::File::options().write(true).open(&marker).unwrap().set_times(std::fs::FileTimes::new()
            .set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(120))).unwrap();
        write_export_manifest(&out, &[("A.jpg".into(), ManifestOutcome::Ok, Some(ManifestRec { size: 99, mtime: None }))]);
        (dir, source, dest, marker)
    }

    #[cfg(windows)]
    fn remove_scratch(dir: &Path) {
        assert!(dir.canonicalize().unwrap().starts_with(std::env::temp_dir().canonicalize().unwrap()));
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 2026-09-28 review Y2 (accepted 27 October): **RECOVERY WAITS OUT AN EMPTY CLAIM HELD FOR A
    /// BEAT.** Another program holds the leftover empty file (deletion denied) for about 60 ms when
    /// recovery tries to remove it; the bounded retry removes it once it is let go, and the copy
    /// completes instead of leaving the photo "needs attention".
    ///
    /// FALSIFIER: back to one `remove_file` in `part_blocks_claim` and this reddens (attention 1, the
    /// destination still empty).
    #[cfg(windows)]
    #[test]
    fn refinement_recovery_retries_a_briefly_held_empty_claim() {
        use std::os::windows::fs::OpenOptionsExt;
        let (dir, source, dest, marker) = interrupted_copy("held");
        let held = std::fs::OpenOptions::new().read(true).share_mode(0x1 | 0x2).open(&dest).unwrap();
        let release = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(60));
            drop(held);
        });
        let result = export_marked(&dir, &[shot(0, "A", Some(source), None)], &[MARK_FLAG],
            MARK_FLAG, "Sel", false, CopyContent::JpgOnly, &AtomicBool::new(false), true);
        release.join().unwrap();
        let bytes = std::fs::read(&dest).unwrap();
        let marker_left = marker.exists();
        let record = read_export_manifest(dest.parent().unwrap()).unwrap().files["A.jpg"].size;
        remove_scratch(&dir);
        assert_eq!((result.0, result.4), (1, 0), "copied, not \"needs attention\"");
        assert_eq!(bytes, b"complete source");
        assert!(!marker_left, "the marker is gone");
        assert_eq!(record, 15, "the record is the finished copy's");
    }

    /// 2026-09-28 review Y2: **THE RETRY GIVES UP SAFELY.** (a) A claim held throughout is refused for
    /// this run after the retries, in the documented state (the marker gone, the empty file kept), so a
    /// later run still needs attention, as `logic.md` says. (b) A claim that gains bytes while held is
    /// never removed: each retry first asks whether it is still empty.
    ///
    /// FALSIFIERS: drop the recheck in `remove_empty_claim_retry` and (b) reddens; report success after
    /// giving up and (a) reddens; no retries and (a)'s wait reddens.
    #[cfg(windows)]
    #[test]
    fn refinement_recovery_claim_removal_gives_up_safely() {
        use std::io::Write;
        use std::os::windows::fs::OpenOptionsExt;
        // (a) Held throughout.
        let (dir, source, dest, marker) = interrupted_copy("held_on");
        let held = std::fs::OpenOptions::new().read(true).share_mode(0x1 | 0x2).open(&dest).unwrap();
        let t0 = std::time::Instant::now();
        let blocked = part_blocks_claim(&source, &dest);
        let waited = t0.elapsed();
        let (len, marker_left) = (std::fs::metadata(&dest).unwrap().len(), marker.exists());
        drop(held);
        let later = export_marked(&dir, &[shot(0, "A", Some(source), None)], &[MARK_FLAG],
            MARK_FLAG, "Sel", false, CopyContent::JpgOnly, &AtomicBool::new(false), true);
        remove_scratch(&dir);
        assert!(blocked, "held throughout: refused this run");
        assert!(waited >= std::time::Duration::from_millis(300), "…after the retries: {waited:?}");
        assert_eq!((len, marker_left), (0, false), "the documented state: the empty file kept, the marker gone");
        assert_eq!(later.4, 1, "…so a later run still needs attention (the documented limit)");

        // (b) Gains bytes while held.
        let (dir, source, dest, marker) = interrupted_copy("grows");
        let mut held = std::fs::OpenOptions::new().read(true).write(true).share_mode(0x1 | 0x2).open(&dest).unwrap();
        let writer = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(20));
            held.write_all(b"late").unwrap();
            held.flush().unwrap();
            std::thread::sleep(std::time::Duration::from_millis(100));
            drop(held);
        });
        let blocked = part_blocks_claim(&source, &dest);
        writer.join().unwrap();
        let (bytes, marker_left) = (std::fs::read(&dest).ok(), marker.exists());
        remove_scratch(&dir);
        assert!(blocked);
        assert!(!marker_left, "premise: recovery got as far as the claim");
        assert_eq!(bytes.as_deref(), Some(&b"late"[..]), "a claim that gained bytes is never removed");
    }

    // Falsifier: truncate an existing marker, or remove it from a caller's error cleanup.
    // A hard link reproduces the same unrelated-file overwrite on Windows and macOS
    // without requiring symbolic-link privileges. Only synthetic files are involved.
    #[test]
    fn refinement_marked_copy_preserves_a_marker_owned_by_someone_else() {
        let dir=std::env::temp_dir().join(format!("falcon_marker_owner_{}",std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let source=dir.join("A.jpg");
        let sentinel=dir.join("unrelated.bin");
        std::fs::write(&source,b"photo bytes").unwrap();
        std::fs::write(&sentinel,b"must remain unchanged").unwrap();
        let out=dir.join("Sel"); std::fs::create_dir_all(&out).unwrap();
        let marker=part_marker(&out.join("A.jpg"));
        std::fs::hard_link(&sentinel,&marker).unwrap();
        let shots=[shot(0,"A",Some(source.clone()),None)];
        let result=export_marked(&dir,&shots,&[MARK_FLAG],MARK_FLAG,"Sel",false,
            CopyContent::JpgOnly,&AtomicBool::new(false),false);
        let bytes=std::fs::read(&sentinel).unwrap();
        let marker_exists=marker.exists(); let final_exists=out.join("A.jpg").exists();
        // Direct helper check covers a marker arriving after export's early check.
        let reserved=out.join("B.jpg"); drop(claim_new(&reserved).unwrap());
        let late_marker=part_marker(&reserved);
        std::fs::hard_link(&sentinel,&late_marker).unwrap();
        let direct=copy_via_part(&source,&reserved);
        let bytes_after_direct=std::fs::read(&sentinel).unwrap();
        let late_marker_exists=late_marker.exists();
        // Cleanup only this test's checked temporary directory, before an assertion can fail.
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(bytes,b"must remain unchanged","copy truncated an unrelated linked file");
        assert_eq!(direct.unwrap_err().kind(),std::io::ErrorKind::AlreadyExists);
        assert_eq!(bytes_after_direct,b"must remain unchanged");
        assert!(late_marker_exists,"helper cannot remove an unowned marker after refusal");
        assert!(marker_exists,"the failed operation never owned this marker");
        assert!(!final_exists,"no finished file or empty reservation after refusal");
        assert_eq!((result.0,result.1,result.2,result.4),(0,0,0,1));
    }

    /// v0.8.128 (A1.3): the protocol END TO END, on a real filesystem — the SHARED behaviour both
    /// trunks ship. Three properties, in one folder so their interaction is real: a clean copy
    /// leaves no marker; a truncated destination is reported and NEVER overwritten (the
    /// never-overwrite contract this fn documents is what the rename-onto-our-own-placeholder shape
    /// exists to keep); and the cancel latch stops the batch at a FILE boundary with nothing
    /// half-written behind it.
    ///
    /// FALSIFIERS (assert granularity — each one VERIFIED to move the row it names):
    /// * make `copy_via_part` skip its `rename_retry` (leave the bytes in the `.part`) → the row
    ///   that reddens FIRST is `"the deliverable wears its full byte count, not the marker's"`
    ///   (0 instead of 4096, because the bytes are still in the marker), and
    ///   `"a clean run leaves no marker beside the deliverable"` reddens right behind it. Both are
    ///   named because the byte-count row is the one that moves first (J5).
    /// * make the `DestVerdict::Attention` arm unreachable (restore the old blanket
    ///   `skip (exists)`) → `"a truncated destination is counted, not skipped"` reddens with 0.
    /// * make the cancel poll unconditional-false (never check the latch) → `"a cancelled batch
    ///   does no work and blames nobody"` reddens with 2 copied.
    ///
    /// HONEST NON-FALSIFIER, stated because the obvious claim is WRONG and a reader would otherwise
    /// assume it: writing the bytes straight into the claimed handle — i.e. deleting the marker
    /// round-trip entirely — reddens NOTHING here. Property 3 raises the cancel latch BEFORE the
    /// batch begins, so no file is ever started and there is no in-flight file to leave behind; and
    /// property 2's destination already exists, so the claim fails and nothing is written either
    /// way. Proving the marker's real value needs a WRITE INTERRUPTED MID-FILE, which a
    /// single-threaded test cannot stage without a fault-injection seam this code does not have.
    /// What the rows below genuinely pin is the protocol's OBSERVABLE contract — no marker survives
    /// a clean run, an existing file is never overwritten, and a cancel is a clean whole-file
    /// boundary — not the mid-file crash behaviour itself.
    #[allow(clippy::assertions_on_constants)]
    #[test]
    fn the_export_marker_protocol_never_overwrites_and_never_hides_a_truncation() {
        let dir = std::env::temp_dir().join(format!("falcon_a13_part_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mk = |name: &str, len: usize| {
            let p = dir.join(name);
            std::fs::write(&p, vec![0xA5u8; len]).unwrap();
            p
        };
        let a = mk("A.jpg", 4096);
        let b = mk("B.jpg", 2048);
        let shots = [shot(0, "A", Some(a), None), shot(1, "B", Some(b), None)];
        let marks = [MARK_FLAG, MARK_FLAG];
        let never = AtomicBool::new(false);

        // 1) A CLEAN RUN leaves the deliverables and no markers.
        let (ok, sk, fail, _nc, att, _dv, _un, _side, _ops) = export_marked(
            &dir, &shots, &marks, MARK_FLAG, "Sel", false, CopyContent::JpgOnly, &never, false,
        );
        assert_eq!((ok, sk, fail, att), (2, 0, 0, 0));
        let out = dir.join("Sel");
        assert_eq!(
            std::fs::metadata(out.join("A.jpg")).unwrap().len(),
            4096,
            "the deliverable wears its full byte count, not the marker's"
        );
        assert!(
            !out.join("A.jpg.part").exists() && !out.join("B.jpg.part").exists(),
            "a clean run leaves no marker beside the deliverable"
        );

        // 2) A TRUNCATED destination (what a pre-protocol quit left behind) is COUNTED and LEFT
        //    ALONE. The old code reported this "skip (exists)" and the corruption was invisible.
        std::fs::write(out.join("A.jpg"), vec![0u8; 7]).unwrap();
        let (ok, sk, fail, _nc, att, _dv, _un, _side, _ops) = export_marked(
            &dir, &shots, &marks, MARK_FLAG, "Sel", false, CopyContent::JpgOnly, &never, false,
        );
        assert_eq!(att, 1, "a truncated destination is counted, not skipped");
        assert_eq!(sk, 1, "…and the intact one is still an ordinary skip");
        assert_eq!((ok, fail), (0, 0));
        assert_eq!(
            std::fs::metadata(out.join("A.jpg")).unwrap().len(),
            7,
            "the truncated file is left EXACTLY as it was — nothing is ever overwritten"
        );

        // 3) THE CANCEL LATCH: raised before the batch starts, so no file is begun at all, and no
        //    marker or partial deliverable is left in the destination.
        let out2 = dir.join("Sel2");
        let cancelled = AtomicBool::new(true);
        let (ok, sk, fail, _nc, att, _dv, _un, _side, ops) = export_marked(
            &dir, &shots, &marks, MARK_FLAG, "Sel2", false, CopyContent::JpgOnly, &cancelled, false,
        );
        assert_eq!((ok, sk, fail, att), (0, 0, 0, 0), "a cancelled batch does no work and blames nobody");
        assert!(ops.is_empty());
        let leftovers: Vec<String> = std::fs::read_dir(&out2)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(leftovers.is_empty(), "nothing half-written is left behind, got {leftovers:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// v0.8.134 (F-8) — **A DIVERGENCE IS COUNTED *AND* SAID.**
    ///
    /// F-P9's rule is "counted, logged, and not an error". The LOGGED half has a row; the COUNTED
    /// half had none, and the sentence the photographer actually reads had none either — the two
    /// counters left `export_marked` in a tuple slot and the clauses were composed by two
    /// hand-written `format!`s inside two worker closures, where no test can reach them. So
    /// deleting `diverged_dest += 1` would have turned the app's headline workflow (copy to
    /// ./Picks, edit there, re-copy) silent again with the whole suite green.
    ///
    /// This row drives the real function over a real folder and then asks the SHIPPED composer
    /// (`support::divergence_clauses`, which both op paths now consume) what it says about it.
    ///
    /// FALSIFIER (L28): delete the `diverged_dest += 1` in `export_marked`'s `Diverged` arm and
    /// BOTH halves redden — the count row directly, the sentence row because a 0 count emits no
    /// clause. Make the arm fall back to `Attention` (v0.8.130's behaviour) and the `att` row
    /// reddens beside them.
    #[test]
    fn a_diverged_destination_is_counted_and_named_in_the_sentence() {
        let dir = std::env::temp_dir().join(format!("falcon_f8_dv_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("A.jpg");
        std::fs::write(&src, vec![0xA5u8; 4096]).unwrap();
        let shots = [shot(0, "A", Some(src), None)];
        let marks = [MARK_FLAG];
        let never = AtomicBool::new(false);

        // (1) the first copy writes the deliverable AND the manifest record the verdict reads.
        let (ok, _sk, _fail, _nc, _att, dv0, _un, _side, _ops) = export_marked(
            &dir, &shots, &marks, MARK_FLAG, "Picks", false, CopyContent::JpgOnly, &never, true,
        );
        assert_eq!((ok, dv0), (1, (0, 0)), "premise: a first copy diverges from nothing");
        let out = dir.join("Picks");
        assert!(read_export_manifest(&out).is_some(), "premise: ./Picks carries Falcon's own record now");

        // (2) EDIT the deliverable in ./Picks — the workflow, not a fault.
        std::fs::write(out.join("A.jpg"), vec![0x11u8; 5000]).unwrap();
        let (ok, sk, fail, _nc, att, (dv_dest, dv_src), _un, _side, _ops) = export_marked(
            &dir, &shots, &marks, MARK_FLAG, "Picks", false, CopyContent::JpgOnly, &never, true,
        );
        // COUNTED — in the returned tuple, which is the only place a caller can see it.
        assert_eq!(dv_dest, 1, "the edited deliverable is counted as diverged-from-the-original");
        assert_eq!(
            (ok, sk, fail, att, dv_src),
            (0, 0, 0, 0, 0),
            "…and it is none of the other four things: not copied, not a plain skip, not a failure, not 'needs attention'"
        );
        // SAID — through the composer both op results now build their sentence from.
        let clauses = divergence_clauses(dv_dest, dv_src);
        assert!(
            clauses.contains("differ from the originals"),
            "the counted divergence reaches the sentence the photographer reads (got {clauses:?})"
        );
        assert!(!clauses.contains("already there"), "…and the SOURCE-side clause stays silent, because the source did not change");
        assert_eq!(divergence_clauses(0, 0), "", "a clean run says nothing at all — no empty clause, no stray separator");
        assert_eq!(
            std::fs::metadata(out.join("A.jpg")).unwrap().len(),
            5000,
            "the user's edit is left EXACTLY as it was — nothing was overwritten"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// v0.8.128 (WAVE B ADDENDUM B4-b) — THE UNDO OF A MOVE GOES THROUGH THE SAME MARKER.
    ///
    /// `undo_moves` restores a mis-rejected photograph to the folder it came from. Its cross-volume
    /// fallback was a bare `copy(to, from)` streaming bytes into the reclaimed ORIGINAL's own name —
    /// the exact truncation class A1.3 closed for export, and worse placed: a quit or a crash mid-copy
    /// left a short file wearing the original photograph's filename, back among the user's photos,
    /// with nothing to distinguish it from the real thing. `move_via_part` carries the same claim +
    /// rename discipline, so the only file that ever wears the final name is a complete, fsynced one.
    ///
    /// The same-volume path (a plain rename) is what this test exercises directly — it is the common
    /// case and it is `move_via_part`'s first branch; the cross-volume fallback is the same
    /// `copy_via_part` already pinned by the export row above, reached through one extra `claim_new`.
    ///
    /// FALSIFIER (assert granularity): drop the `AlreadyExists` skip arm of `claim_new(from)` (fall
    /// through and overwrite) → the row that reddens FIRST is `assert_eq!((ok, skipped, failed),
    /// (1, 1, 0), "one restored, one refused because its name is taken, nothing failed")`, which
    /// becomes (2, 0, 0); `"a file that reappeared at the original name is never clobbered"` is the
    /// row behind it. The counts row is named because it is the one that moves first (J5).
    ///
    /// HONEST LIMIT, stated rather than implied: reverting the body to
    /// `rename(...).or_else(copy + remove)` reddens NOTHING here, because on one volume both shapes
    /// are the same atomic rename. The marker asserts below pin that neither outcome leaves debris;
    /// the truncation this change closes is a CROSS-VOLUME one, and proving it would need a second
    /// filesystem this test cannot conjure. What carries that half is `copy_via_part` itself, pinned
    /// end-to-end by `the_export_marker_protocol_never_overwrites_and_never_hides_a_truncation`
    /// above — `undo_moves` now reaches exactly that code instead of a bare `std::fs::copy`.
    #[test]
    fn undo_move_restores_through_the_marker_and_never_clobbers() {
        let dir = std::env::temp_dir().join(format!("falcon_b4b_undo_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let rej = dir.join("Rejected");
        std::fs::create_dir_all(&rej).unwrap();

        // Two moved-away originals, one of which the user has since re-created at its old name.
        let payload = vec![0x7Eu8; 3000];
        let from_a = dir.join("A.jpg");
        let to_a = rej.join("A.jpg");
        std::fs::write(&to_a, &payload).unwrap();
        let from_b = dir.join("B.jpg");
        let to_b = rej.join("B.jpg");
        std::fs::write(&to_b, vec![0x11u8; 64]).unwrap();
        std::fs::write(&from_b, vec![0x22u8; 99]).unwrap(); // reappeared at the original name

        let (ok, skipped, failed, _side) =
            undo_moves(&[(from_a.clone(), to_a.clone()), (from_b.clone(), to_b.clone())]);
        assert_eq!(
            (ok, skipped, failed),
            (1, 1, 0),
            "one restored, one refused because its name is taken, nothing failed"
        );
        // A really came home, whole.
        assert_eq!(std::fs::read(&from_a).unwrap(), payload, "the restored file is byte-complete");
        assert!(!to_a.exists(), "…and the Rejected copy is gone");
        // B was NOT clobbered — the reclaimed name belongs to whatever is there now.
        assert_eq!(
            std::fs::read(&from_b).unwrap().len(),
            99,
            "a file that reappeared at the original name is never clobbered"
        );
        assert!(to_b.exists(), "…and its Rejected copy is left where it was");
        // No marker survives either outcome.
        assert!(!part_marker(&from_a).exists(), "a completed restore leaves no marker behind");
        assert!(!part_marker(&from_b).exists(), "a failed restore leaves no marker behind");
        // A source that is simply gone is a skip, never a failure.
        let (ok, skipped, failed, _side) = undo_moves(&[(dir.join("C.jpg"), rej.join("C.jpg"))]);
        assert_eq!((ok, skipped, failed), (0, 1, 0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ── Fix round 1 (1 November, CS-26): the XMP sidecars travel with Copy picks and Move rejected ──
    fn side_tmp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("falcon_side_{tag}_{}_{}",
            std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
    fn side_done(dir: &Path) {
        assert!(dir.canonicalize().unwrap().starts_with(std::env::temp_dir().canonicalize().unwrap()));
        std::fs::remove_dir_all(dir).unwrap();
    }
    fn names_in(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir).map(|rd| rd.flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
        v.sort();
        v
    }

    /// Copy picks takes a RAW's XMP sidecar (its applied turn, its synced stars) into ./Picks beside
    /// it; the counts stay photo files and the export record stays photos-only. A re-copy that skips
    /// the photo carries nothing (fix round 1 plan: side files travel only with files copied now).
    /// FALSIFIERS: R1F2-F1 (no carry), R1F2-F6 (counted as a photo), R1F2-F7 (in the record),
    /// R1F2-F8 (carried on a skip).
    #[test]
    fn copy_picks_carries_the_raw_side_file() {
        let dir = side_tmp("copy");
        let raw = dir.join("A.CR3");
        std::fs::write(&raw, vec![0x5a; 4096]).unwrap();
        let xmp = b"<x:xmpmeta tiff:Orientation=\"6\"/>".to_vec();
        std::fs::write(dir.join("A.xmp"), &xmp).unwrap();
        let shots = [shot(0, "A", None, Some(raw))];
        let never = AtomicBool::new(false);
        let picks = dir.join(PICKS_SUBFOLDER);
        let first = export_marked(&dir, &shots, &[MARK_FLAG], MARK_FLAG, PICKS_SUBFOLDER, false, CopyContent::Both, &never, true);
        let carried = std::fs::read(picks.join("A.xmp")).ok();
        let source_kept = dir.join("A.xmp").exists();
        let marker = part_marker(&picks.join("A.xmp")).exists();
        let keys: Vec<String> = read_export_manifest(&picks).map(|m| m.files.keys().cloned().collect()).unwrap_or_default();
        std::fs::remove_file(picks.join("A.xmp")).unwrap();
        let again = export_marked(&dir, &shots, &[MARK_FLAG], MARK_FLAG, PICKS_SUBFOLDER, false, CopyContent::Both, &never, true);
        let brought_back = picks.join("A.xmp").exists();
        side_done(&dir);
        assert_eq!((first.0, first.1, first.2, first.4), (1, 0, 0, 0), "one photo file copied; the sidecar is not counted as one");
        assert_eq!(first.7, (1, 0), "one sidecar carried");
        assert_eq!(carried, Some(xmp), "./Picks holds the source's sidecar bytes");
        assert!(source_kept && !marker, "a copy keeps the source and leaves no marker");
        assert_eq!(keys, vec!["A.CR3".to_string()], "sidecars stay out of the export record");
        assert_eq!((again.0, again.1, again.7), (0, 1, (0, 0)), "the re-copy is a skip");
        assert!(!brought_back, "a skipped photo carries no sidecar");
    }

    /// Each file takes only its OWN sidecar, chosen by its slot: the RAW `A.xmp`, the image
    /// `A.JPG.xmp`; another program's `A.CR3.xmp` and an `B.xmp` beside a JPEG-only photo never go.
    /// FALSIFIERS: R1F2-F2 (every file takes the basename form), R1F2-F3 (every file the full-name form).
    #[test]
    fn each_file_takes_only_its_own_side_file() {
        let dir = side_tmp("own");
        for (name, bytes) in [("A.CR3", &b"raw"[..]), ("A.JPG", b"jpg"), ("A.xmp", b"raw side"), ("A.JPG.xmp", b"jpg side"),
            ("A.CR3.xmp", b"foreign"), ("B.JPG", b"jpg b"), ("B.xmp", b"foreign b")] {
            std::fs::write(dir.join(name), bytes).unwrap();
        }
        let shots = [shot(0, "A", Some(dir.join("A.JPG")), Some(dir.join("A.CR3"))), shot(1, "B", Some(dir.join("B.JPG")), None)];
        let never = AtomicBool::new(false);
        let mut got = Vec::new();
        for (sub, content) in [("S1", CopyContent::Both), ("S2", CopyContent::RawOnly), ("S3", CopyContent::JpgOnly)] {
            let r = export_marked(&dir, &shots, &[MARK_FLAG, MARK_FLAG], MARK_FLAG, sub, false, content, &never, false);
            got.push((sub, names_in(&dir.join(sub)), r.7));
        }
        side_done(&dir);
        let want = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(got[0], ("S1", want(&["A.CR3", "A.JPG", "A.JPG.xmp", "A.xmp", "B.JPG"]), (2, 0)), "both files, both own sidecars");
        assert_eq!(got[1], ("S2", want(&["A.CR3", "A.xmp"]), (1, 0)), "RAW only: the RAW's sidecar only");
        assert_eq!(got[2], ("S3", want(&["A.JPG", "A.JPG.xmp", "B.JPG"]), (1, 0)), "image only: the image's sidecar only");
    }

    /// Move rejected moves the sidecar with its photo (no orphan left in the shoot folder), records
    /// it right after its photo, and Undo move brings both back.
    /// FALSIFIERS: R1F2-F4 (pair not recorded), R1F2-F11 (Undo counts sidecars as photos).
    #[test]
    fn move_rejected_moves_the_side_file_and_undo_brings_it_back() {
        let dir = side_tmp("move");
        let (raw, side) = (dir.join("A.CR3"), dir.join("A.xmp"));
        std::fs::write(&raw, vec![0x5a; 4096]).unwrap();
        std::fs::write(&side, b"turned").unwrap();
        let rej = dir.join("Rejected");
        let shots = [shot(0, "A", None, Some(raw.clone()))];
        let r = export_marked(&dir, &shots, &[MARK_REJECT], MARK_REJECT, "Rejected", true, CopyContent::Both, &AtomicBool::new(false), false);
        let after_move = (side.exists(), std::fs::read(rej.join("A.xmp")).ok());
        let undo = undo_moves(&r.8);
        let back = (std::fs::read(&raw).ok().map(|b| b.len()), std::fs::read(&side).ok(), names_in(&rej));
        side_done(&dir);
        assert_eq!((r.0, r.7), (1, (1, 0)), "one photo moved, its sidecar with it");
        assert_eq!(after_move, (false, Some(b"turned".to_vec())), "no sidecar left behind in the folder");
        assert_eq!(r.8, vec![(raw, rej.join("A.CR3")), (side, rej.join("A.xmp"))], "the sidecar's pair follows its photo's");
        assert_eq!(undo, (1, 0, 0, 0), "Undo counts the photo file; the sidecar comes back without a word");
        assert_eq!(back, (Some(4096), Some(b"turned".to_vec()), Vec::<String>::new()), "both are home; ./Rejected is empty");
    }

    /// Never overwrite: a DIFFERENT sidecar already at the destination is left untouched and counted;
    /// an identical one (two same-stem RAWs share one) is fine and silent; a move whose sidecar
    /// cannot go leaves it beside the photo's old place and records only the photo.
    /// FALSIFIERS: R1F2-F5 (overwrites), R1F2-F16 (identical counted as a problem).
    #[test]
    fn side_file_collisions_never_overwrite() {
        let never = AtomicBool::new(false);
        let mut got = Vec::new();
        for case in ["copy-different", "copy-identical", "move-different"] {
            let dir = side_tmp("clash");
            let raw = dir.join("A.CR3");
            std::fs::write(&raw, vec![0x5a; 4096]).unwrap();
            std::fs::write(dir.join("A.xmp"), b"source side").unwrap();
            let moving = case.starts_with("move");
            let sub = if moving { "Rejected" } else { "Picks" };
            std::fs::create_dir_all(dir.join(sub)).unwrap();
            let there: &[u8] = if case == "copy-identical" { b"source side" } else { b"already here" };
            std::fs::write(dir.join(sub).join("A.xmp"), there).unwrap();
            let r = export_marked(&dir, &[shot(0, "A", None, Some(raw))], &[MARK_FLAG], MARK_FLAG, sub, moving,
                CopyContent::Both, &never, false);
            got.push((case, r.0, r.7, r.8.len(), std::fs::read(dir.join(sub).join("A.xmp")).unwrap() == there,
                dir.join("A.xmp").exists()));
            side_done(&dir);
        }
        assert_eq!(got[0], ("copy-different", 1, (0, 1), 1, true, true), "the photo copies; the other sidecar is untouched and counted");
        assert_eq!(got[1], ("copy-identical", 1, (0, 0), 1, true, true), "an identical one is not a problem");
        // `ops` (r.8) holds the photo's pair in every case: a sidecar that did not travel adds none.
        assert_eq!(got[2], ("move-different", 1, (0, 1), 1, true, true), "the photo moves; its sidecar stays, counted; only the photo is recorded");
    }

    /// A sidecar goes through the photos' interrupted-copy recovery: an old empty claim with its
    /// marker is recovered and the sidecar carried; a fresh marker (a copy maybe in flight) blocks it,
    /// counted, both left as they were.
    /// FALSIFIER: R1F2-F10 (no recovery step).
    #[test]
    fn a_side_file_uses_the_interrupted_copy_recovery() {
        let never = AtomicBool::new(false);
        let mut got = Vec::new();
        for stale in [true, false] {
            let dir = side_tmp("part");
            let raw = dir.join("A.CR3");
            std::fs::write(&raw, vec![0x5a; 4096]).unwrap();
            std::fs::write(dir.join("A.xmp"), b"source side").unwrap();
            let picks = dir.join("Picks");
            std::fs::create_dir_all(&picks).unwrap();
            let claim = picks.join("A.xmp");
            std::fs::write(&claim, []).unwrap();
            let marker = part_marker(&claim);
            std::fs::write(&marker, b"unfinished").unwrap();
            if stale {
                std::fs::File::options().write(true).open(&marker).unwrap().set_times(std::fs::FileTimes::new()
                    .set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(120))).unwrap();
            }
            let r = export_marked(&dir, &[shot(0, "A", None, Some(raw))], &[MARK_FLAG], MARK_FLAG, "Picks", false,
                CopyContent::Both, &never, false);
            got.push((stale, r.0, r.7, std::fs::read(&claim).unwrap(), std::fs::read(&marker).ok()));
            side_done(&dir);
        }
        assert_eq!(got[0], (true, 1, (1, 0), b"source side".to_vec(), None), "an abandoned sidecar copy is finished");
        assert_eq!(got[1], (false, 1, (0, 1), Vec::new(), Some(b"unfinished".to_vec())), "a fresh marker blocks it, untouched");
    }

    /// Undo move counts sidecars apart: a sidecar whose old name is taken again is never clobbered
    /// and is reported as not restored; the photo's count is unchanged.
    /// FALSIFIERS: R1F2-F11, R1F2-F17 (a sidecar left in ./Rejected is not reported).
    #[test]
    fn undo_counts_side_files_apart() {
        let dir = side_tmp("undo");
        let rej = dir.join("Rejected");
        std::fs::create_dir_all(&rej).unwrap();
        std::fs::write(rej.join("A.CR3"), vec![0x5a; 4096]).unwrap();
        std::fs::write(rej.join("A.xmp"), b"moved side").unwrap();
        std::fs::write(dir.join("A.xmp"), b"written since").unwrap();
        let r = undo_moves(&[(dir.join("A.CR3"), rej.join("A.CR3")), (dir.join("A.xmp"), rej.join("A.xmp"))]);
        let state = (dir.join("A.CR3").exists(), std::fs::read(dir.join("A.xmp")).unwrap(), rej.join("A.xmp").exists());
        side_done(&dir);
        assert_eq!(r, (1, 0, 0, 1), "the photo is restored; the sidecar is counted apart");
        assert_eq!(state, (true, b"written since".to_vec(), true), "nothing clobbered; the moved sidecar stays in ./Rejected");
    }

    /// Undo move's classifier: no photo extension is `.xmp`, so a sidecar pair can never be a photo's.
    /// FALSIFIER: R1F2-F12.
    #[test]
    fn no_photo_extension_is_a_side_file() {
        let finished = ["jpg", "jpeg", "png", "tif", "tiff", "heic", "heif", "webp", "jxl", "bmp", "gif", "apng", "avif", "tga"];
        for ext in falcon_decode::RAW_EXTS.iter().chain(finished.iter()) {
            for e in [ext.to_string(), ext.to_ascii_uppercase()] {
                assert!(!is_side_file(Path::new(&format!("A.{e}"))), "{e} is a photo, not a sidecar");
            }
        }
        assert!(is_side_file(Path::new("A.xmp")) && is_side_file(Path::new("A.JPG.XMP")));
    }

    /// The owner's wording (1 November, "XMP sidecar").
    #[test]
    fn clause_side_files_text() {
        assert_eq!(clause_side_files(0, SideVerb::Copied), "");
        assert_eq!(clause_side_files(1, SideVerb::Copied), " · 1 XMP sidecar not copied (see log)");
        assert_eq!(clause_side_files(2, SideVerb::Copied), " · 2 XMP sidecars not copied (see log)");
        assert_eq!(clause_side_files(1, SideVerb::Moved), " · 1 XMP sidecar not moved (see log)");
        assert_eq!(clause_side_files(3, SideVerb::Moved), " · 3 XMP sidecars not moved (see log)");
        assert_eq!(clause_side_files(1, SideVerb::Restored), " · 1 XMP sidecar not restored (see log)");
        assert_eq!(clause_side_files(2, SideVerb::Restored), " · 2 XMP sidecars not restored (see log)");
    }

    /// v0.8.100 (A1 / design-sweep O13), the NON-WEB half of the colour ruling: `export_marked` —
    /// the ./Picks and ./Rejected targets — must hand over the ORIGINAL FILE BYTE FOR BYTE. The
    /// ./export fix converts + tags; these two must be provably untouched by it, because they deliver
    /// the photographer's wide-gamut MASTERS (an in-camera Adobe RGB JPEG here, carrying an APP2
    /// ICC segment) and re-encoding or re-tagging those would be data loss.
    ///
    /// FALSIFIER (L28): this is a byte-equality assert over the whole file, taken against a payload
    /// the export code never sees a decoded form of. Route ./Picks through any decode→encode step
    /// (the shape the ./export path now has) and the lengths alone diverge; strip or rewrite the ICC
    /// segment and the `icc_pos` assert fires while the length stays plausible. The RAW sibling is
    /// carried too, so a "convert the finished image only" regression is also caught.
    #[test]
    fn export_marked_copies_original_bytes_untouched() {
        let dir = std::env::temp_dir().join(format!("falcon_a1_copy_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // A stand-in "wide-gamut original": arbitrary bytes with a real APP2 ICC_PROFILE marker
        // embedded, plus a high byte the sRGB/AdobeRGB transform would certainly move if run.
        let mut original = vec![0xFFu8, 0xD8, 0xFF, 0xE2];
        original.extend_from_slice(b"ICC_PROFILE\0\x01\x01");
        original.extend_from_slice(&[0x28, 0xC8, 0x6E, 0x00, 0x7F, 0xFE]);
        original.extend_from_slice(&vec![0xABu8; 512]);
        let jpg = dir.join("MASTER.jpg");
        std::fs::write(&jpg, &original).unwrap();
        let raw_bytes = vec![0x5Au8; 300];
        let raw = dir.join("MASTER.cr3");
        std::fs::write(&raw, &raw_bytes).unwrap();

        let shots = [shot(0, "MASTER", Some(jpg.clone()), Some(raw.clone()))];
        let never = AtomicBool::new(false); // v0.8.128 (A1.3): no quit — the batch runs to the end
        let (ok, skipped, failed, no_content, attention, _dv, _un, _side, _ops) = export_marked(
            &dir, &shots, &[MARK_FLAG], MARK_FLAG, PICKS_SUBFOLDER, false, CopyContent::Both, &never, true,
        );
        assert_eq!((ok, skipped, failed, no_content, attention), (2, 0, 0, 0, 0), "both files copied");
        // v0.8.128 (A1.3): the marker protocol leaves NOTHING behind on a clean run.
        assert!(!dir.join(PICKS_SUBFOLDER).join("MASTER.jpg.part").exists(), "the .part marker is renamed away");
        assert!(!dir.join(PICKS_SUBFOLDER).join("MASTER.cr3.part").exists());

        let out = std::fs::read(dir.join(PICKS_SUBFOLDER).join("MASTER.jpg")).unwrap();
        assert_eq!(out.len(), original.len(), "./Picks must not re-encode — length changed");
        assert_eq!(out, original, "./Picks must be a byte-identical copy of the master");
        let icc_pos = out.windows(12).position(|w| w == b"ICC_PROFILE\0");
        assert_eq!(icc_pos, Some(4), "the master's own embedded profile survives at its own offset");
        assert_eq!(
            std::fs::read(dir.join(PICKS_SUBFOLDER).join("MASTER.cr3")).unwrap(),
            raw_bytes,
            "the RAW sibling rides along untouched too"
        );

        // And the policy the ./export path consults agrees, for the widest source we model.
        assert_eq!(
            falcon_decode::export_color_action(
                falcon_decode::ExportTarget::Selected,
                falcon_color::Gamut::AdobeRgb
            ),
            falcon_decode::ExportColorAction::CopyOriginal
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Date taken on a file with NO EXIF falls back to the file's modified time (and the session
    /// cache serves the repeat lookup — same answer twice).
    #[test]
    fn taken_falls_back_to_mtime_and_caches() {
        let dir = std::env::temp_dir().join("falcon_test_sort_taken");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("noexif.jpg");
        std::fs::write(&p, b"not a real jpeg").unwrap();
        let s = shot(0, "noexif", Some(p.clone()), None);
        let meta = std::fs::metadata(&p).unwrap();
        let modified = meta.modified().ok();
        let expect = systemtime_epoch(modified.unwrap());
        let metadata = BTreeMap::from([(p.clone(), meta)]);
        let key = || taken_key(|q| TAKEN_CACHE.lock().unwrap_or_else(|e| e.into_inner()).get(q).copied(), &s, modified);
        let shots = std::slice::from_ref(&s);
        assert_eq!(read_dates_inline(shots, &metadata, 1), 1, "read once");
        assert_eq!(key(), expect, "no EXIF → the file's mtime");
        assert_eq!(read_dates_inline(shots, &metadata, 1), 0, "known now, so not read again");
        assert_eq!(key(), expect, "cache hit returns the same key");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The sort-memory MRU shares the resume machinery: cap eviction + 0-clears hold for specs.
    #[test]
    fn sort_mru_cap_eviction() {
        let mut l: Vec<(String, String)> = Vec::new();
        for i in 0..10 {
            lru_upsert(&mut l, &format!("C:/f{i}"), "taken.desc", 3);
        }
        assert_eq!(l.len(), 3);
        assert_eq!(lru_get(&l, "C:/f9").as_deref(), Some("taken.desc"), "newest kept");
        assert_eq!(lru_get(&l, "C:/f5"), None, "older-than-cap evicted");
        trim_resume_lru(&mut l, 0);
        assert!(l.is_empty(), "cap 0 clears the sort memory");
    }
}
