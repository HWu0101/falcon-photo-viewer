use super::*;
use std::{
    cell::Cell,
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex,
    },
};

struct Scratch(std::path::PathBuf);
impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let p = std::env::temp_dir().join(format!(
            "falcon-peek-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&p).unwrap();
        Self(p)
    }
    fn put(&self, name: &str, bytes: &[u8]) {
        fs::write(self.0.join(name), bytes).unwrap();
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const A: &[u8] = br#"{"photos":{"sample":{"rating":4,"flag":true}},"rotations":{"sample":3},"sort":"name.desc","resume_shot":"sample","info_min":true,"raw_min":false,"info_view":2}"#;
const B: &[u8] = br#"{"photos":{"sample":{"rating":2,"reject":true}}}"#;

// Include names only in comparisons, never assertion output (nor test names).
fn listing(dir: &Path) -> Vec<(std::ffi::OsString, u64, SystemTime, bool)> {
    let mut rows: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|e| {
            let e = e.unwrap();
            let m = fs::symlink_metadata(e.path()).unwrap();
            (e.file_name(), m.len(), m.modified().unwrap(), m.is_dir())
        })
        .collect();
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    rows
}

fn check_untouched(dir: &Path, run: impl FnOnce() -> ReviewPeek) -> ReviewPeek {
    let before = listing(dir);
    let result = run();
    assert!(before == listing(dir), "peek changed the folder listing");
    result
}

fn expected(bytes: &[u8]) -> ReviewSnapshot {
    support::parse_selection(bytes).unwrap().into()
}
fn assert_known(result: ReviewPeek, bytes: &[u8], source: ReviewSource) -> Option<FileStamp> {
    match result {
        ReviewPeek::Known {
            snapshot,
            source: s,
            stamp,
        } => {
            assert!(snapshot == expected(bytes), "snapshot differs");
            assert_eq!(s, source);
            stamp
        }
        _ => panic!("expected a known snapshot"),
    }
}

/// Falsifier: always prefer the new name, remove zero-byte fallback, or call the conversion
/// ladder: the chosen map or the unchanged listing fails. Covers both-name parser precedence.
#[test]
fn file_choice_matches_the_existing_door_without_mutating_the_folder() {
    let rows = [
        (None, None, None),
        (Some(A), None, Some((A, ReviewSource::New))),
        (None, Some(A), Some((A, ReviewSource::Legacy))),
        (Some(A), Some(A), Some((A, ReviewSource::New))),
        (Some(A), Some(B), Some((A, ReviewSource::New))),
        (Some(&b""[..]), Some(B), Some((B, ReviewSource::Legacy))),
        (
            Some(&b"broken"[..]),
            Some(B),
            Some((B, ReviewSource::Legacy)),
        ),
        (Some(&b""[..]), None, None),
    ];
    for (new, old, answer) in rows {
        let d = Scratch::new();
        let copy = Scratch::new();
        for (name, bytes) in [(SELECTION_FILE, new), (LEGACY_SELECTION_FILE, old)] {
            if let Some(b) = bytes {
                d.put(name, b);
                copy.put(name, b);
            }
        }
        let result = check_untouched(&d.0, || review_peek(&d.0));
        let observed = match answer {
            Some((bytes, src)) => {
                let s = assert_known(result, bytes, src).unwrap();
                // A metadata-only read deliberately cannot choose two nonempty files.
                let fast = review_stamp(&d.0);
                if new.is_some_and(|b| !b.is_empty()) && old.is_some() {
                    assert!(fast.is_none());
                } else {
                    assert_eq!(fast, Some(s));
                }
                expected(bytes)
            }
            None => {
                assert_eq!(result, ReviewPeek::Absent);
                ReviewSnapshot {
                    photos: BTreeMap::new(),
                    rotations: BTreeMap::new(),
                    attrs: FolderAttrs::default(),
                }
            }
        };
        let warning = Mutex::new(None);
        let (photos, rotations, attrs, _) =
            support::load_selection(support::review_data_state(&copy.0), &copy.0, &warning);
        assert!(
            observed
                == ReviewSnapshot {
                    photos,
                    rotations,
                    attrs
                },
            "peek and open disagree"
        );
    }
}

/// Falsifier: omit any shared-parser fields/defaults, clamp rotations or filter unknown photo
/// keys. Historical missing-version/v1 files and all optional attribute generations disagree.
#[test]
fn every_written_format_keeps_the_same_snapshot() {
    let formats: &[&[u8]] = &[
        br#"{}"#,
        br#"{"photos":{"sample":{"rating":5}},"last_viewed":"sample"}"#,
        br#"{"version":1,"photos":{"sample":{"flag":true,"reject":false}}}"#,
        br#"{"photos":{},"rotations":{"not-in-folder":2}}"#,
        br#"{"photos":{},"sort":"taken.desc","resume_shot":"not-in-folder"}"#,
        br#"{"photos":{},"info_min":true,"raw_min":false}"#,
        br#"{"photos":{},"info_view":0}"#,
        br#"{"photos":{},"info_view":99}"#,
        A,
    ];
    for bytes in formats {
        for name in [SELECTION_FILE, LEGACY_SELECTION_FILE] {
            let d = Scratch::new();
            let copy = Scratch::new();
            d.put(name, bytes);
            copy.put(name, bytes);
            let actual = check_untouched(&d.0, || review_peek(&d.0));
            let ReviewPeek::Known { snapshot, .. } = actual else {
                panic!("format not read");
            };
            let (photos, rotations, attrs, _) = support::load_selection(
                support::review_data_state(&copy.0),
                &copy.0,
                &Mutex::new(None),
            );
            assert!(
                snapshot
                    == ReviewSnapshot {
                        photos,
                        rotations,
                        attrs
                    },
                "historical format differs"
            );
        }
    }
}

/// Falsifier: consult disk before the queued save, or return Unknown for bad queued bytes.
#[test]
fn unsaved_bytes_win_and_bad_unsaved_bytes_fall_through() {
    let d = Scratch::new();
    d.put(SELECTION_FILE, B);
    let result = check_untouched(&d.0, || {
        peek_with_open(
            &d.0,
            |_| true,
            |_| Some(Arc::from(A)),
            |_| -> io::Result<File> { panic!("opened behind unsaved bytes") },
        )
    });
    assert_eq!(assert_known(result, A, ReviewSource::Ledger), None);
    let result = check_untouched(&d.0, || {
        review_peek_with(&d.0, |_| false, |_| Some(Arc::from(&b"bad"[..])))
    });
    assert_known(result, B, ReviewSource::New);
    let empty = review_peek_with(
        Path::new(""),
        |_| panic!("empty path probed"),
        |_| panic!("empty path consulted ledger"),
    );
    assert_eq!(empty, ReviewPeek::Absent);
}

/// Falsifier: open before cloud refusal, follow non-regular entries, or rename damaged bytes.
#[test]
fn refused_reads_are_untouched_and_never_open_cloud_files() {
    let d = Scratch::new();
    d.put(SELECTION_FILE, A);
    let cloud = check_untouched(&d.0, || {
        peek_with_open(
            &d.0,
            |_| true,
            |_| None,
            |_| -> io::Result<File> { panic!("cloud file opened") },
        )
    });
    assert_eq!(cloud, ReviewPeek::Unknown(PeekWhy::CloudOnly));
    let error = check_untouched(&d.0, || {
        peek_with_open(
            &d.0,
            |_| false,
            |_| None,
            |_| -> io::Result<File> { Err(io::Error::from(io::ErrorKind::PermissionDenied)) },
        )
    });
    assert_eq!(error, ReviewPeek::Unknown(PeekWhy::ReadError));
    for bytes in [&b"broken"[..], &b"\xff"[..]] {
        d.put(SELECTION_FILE, bytes);
        assert_eq!(
            check_untouched(&d.0, || review_peek(&d.0)),
            ReviewPeek::Unknown(PeekWhy::Damaged)
        );
    }
    let dir_entry = Scratch::new();
    fs::create_dir(dir_entry.0.join(SELECTION_FILE)).unwrap();
    assert_eq!(
        check_untouched(&dir_entry.0, || review_peek(&dir_entry.0)),
        ReviewPeek::Unknown(PeekWhy::NotRegular)
    );
    assert_eq!(
        review_peek(&d.0.join(SELECTION_FILE)),
        ReviewPeek::Unknown(PeekWhy::NotSafeDir)
    );
}

/// Falsifier: discard the length guard or replace the bounded read with fs::read/read_to_end.
#[test]
fn cap_applies_before_open_and_to_growth_after_the_stat() {
    let d = Scratch::new();
    d.put(SELECTION_FILE, A);
    OpenOptions::new()
        .write(true)
        .open(d.0.join(SELECTION_FILE))
        .unwrap()
        .set_len(SELECTION_MAX_BYTES + 1)
        .unwrap();
    let result = check_untouched(&d.0, || {
        peek_with_open(
            &d.0,
            |_| false,
            |_| None,
            |_| -> io::Result<File> { panic!("oversized file opened") },
        )
    });
    assert_eq!(result, ReviewPeek::Unknown(PeekWhy::TooLarge));
    d.put(LEGACY_SELECTION_FILE, B);
    assert_known(
        check_untouched(&d.0, || review_peek(&d.0)),
        B,
        ReviewSource::Legacy,
    );
    d.put(SELECTION_FILE, A);
    fs::remove_file(d.0.join(LEGACY_SELECTION_FILE)).unwrap();
    struct Growing<'a>(&'a Cell<u64>);
    impl Read for Growing<'_> {
        fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
            out.fill(b' ');
            self.0.set(self.0.get() + out.len() as u64);
            Ok(out.len())
        }
    }
    let read = Cell::new(0);
    let result = check_untouched(&d.0, || {
        peek_with_open(&d.0, |_| false, |_| None, |_| Ok(Growing(&read)))
    });
    assert_eq!(result, ReviewPeek::Unknown(PeekWhy::TooLarge));
    assert_eq!(read.get(), SELECTION_MAX_BYTES + 1);
    let oversized: Arc<[u8]> = vec![b' '; SELECTION_MAX_BYTES as usize + 1].into();
    let result = check_untouched(&d.0, || {
        peek_with_open(
            &d.0,
            |_| false,
            |_| Some(oversized.clone()),
            |_| -> io::Result<File> { panic!("read stale disk behind oversized queued state") },
        )
    });
    assert_eq!(result, ReviewPeek::Unknown(PeekWhy::TooLarge));
}

/// Falsifier: a cloud legacy file overrides a valid new one, or an undecidable choice returns
/// a snapshot. Probe by distinct lengths; no file contents are opened when refused.
#[test]
fn two_name_cloud_choices_are_conservative() {
    let d = Scratch::new();
    d.put(SELECTION_FILE, A);
    d.put(LEGACY_SELECTION_FILE, B);
    let result = check_untouched(&d.0, || {
        peek_with_open(
            &d.0,
            |m| m.len() == B.len() as u64,
            |_| None,
            |p| {
                assert!(
                    p.file_name().unwrap() == SELECTION_FILE,
                    "opened refused legacy file"
                );
                open_local(p)
            },
        )
    });
    assert_known(result, A, ReviewSource::New);
    d.put(SELECTION_FILE, b"broken");
    let result = check_untouched(&d.0, || {
        review_peek_with(&d.0, |m| m.len() == B.len() as u64, |_| None)
    });
    assert_eq!(result, ReviewPeek::Unknown(PeekWhy::Ambiguous));
    let result = check_untouched(&d.0, || {
        peek_with_open(
            &d.0,
            |_| true,
            |_| None,
            |_| -> io::Result<File> { panic!("cloud choice opened") },
        )
    });
    assert_eq!(result, ReviewPeek::Unknown(PeekWhy::Ambiguous));
}

/// Falsifier: replace symlink_metadata with metadata, or remove O_NOFOLLOW/reparse-point open.
#[test]
fn links_are_not_followed() {
    let d = Scratch::new();
    let target = Scratch::new();
    target.put(SELECTION_FILE, A);
    #[cfg(windows)]
    let link =
        std::os::windows::fs::symlink_file(target.0.join(SELECTION_FILE), d.0.join(SELECTION_FILE));
    #[cfg(unix)]
    let link = std::os::unix::fs::symlink(target.0.join(SELECTION_FILE), d.0.join(SELECTION_FILE));
    // Windows without developer mode may not grant symlink creation to tests.
    if let Err(e) = link {
        assert!(
            cfg!(windows) && e.raw_os_error() == Some(1314),
            "could not create test link"
        );
        eprintln!("link test skipped: Windows did not grant symlink creation");
        return;
    }
    assert_eq!(
        check_untouched(&d.0, || review_peek(&d.0)),
        ReviewPeek::Unknown(PeekWhy::NotRegular)
    );
    assert!(open_local(&d.0.join(SELECTION_FILE)).is_err());
    assert!(review_stamp(&d.0).is_none());
}

/// FIX124 F3: THE LIBRARY'S ORDER READ (`order_peek`, the worker of `roll_open::read_order`) ASKS NOTHING INSIDE A
/// CLOUD-ONLY FOLDER AND OPENS NO CLOUD-ONLY REVIEW FILE: with the folder marked cloud-only (the rows' cloud double),
/// only the folder's own metadata is asked, and the read is "not readable now"; with the review file marked
/// cloud-only, or one of two names whose choice needs it, nothing is opened and the read is "not readable now" too
/// (the waiting side takes the folder's fallback). A local folder: its file's sort and its review data flag, as before.
///
/// FALSIFIER: `review_peek.rs` `pair_with`: the review files' names asked before the folder's cloud check (the asked
/// list holds more than the folder).
#[test]
fn the_order_read_asks_nothing_in_a_cloud_only_folder_and_opens_no_cloud_only_file() {
    let d = Scratch::new();
    d.put(SELECTION_FILE, A);
    d.put(LEGACY_SELECTION_FILE, B);
    let asked = std::cell::RefCell::new(Vec::new());
    let stat = |p: &Path| {
        asked.borrow_mut().push(p.to_path_buf());
        fs::symlink_metadata(p)
    };
    let never = |_: &Path| -> io::Result<File> { panic!("a review file opened") };
    let before = listing(&d.0);
    let folder = order_peek_with(&d.0, true, &stat, &|m: &Metadata| m.is_dir(), &|_| None, &never);
    assert_eq!(folder, Err(PeekWhy::CloudOnly), "a cloud-only folder is not readable now");
    assert!(*asked.borrow() == [d.0.clone()], "nothing asked inside a cloud-only folder");
    let files = order_peek_with(&d.0, true, &stat, &|m: &Metadata| m.is_file(), &|_| None, &never);
    assert_eq!(files, Err(PeekWhy::CloudOnly), "cloud-only review files are not readable now");
    let new = order_peek_with(&d.0, true, &stat, &|m: &Metadata| m.len() == A.len() as u64, &|_| None, &never);
    assert_eq!(new, Err(PeekWhy::CloudOnly), "two names, the one that wins cloud-only: not readable now");
    assert!(before == listing(&d.0), "the order read changed nothing in the folder");
    fs::remove_file(d.0.join(LEGACY_SELECTION_FILE)).unwrap();
    // A local folder, as before: the file's sort and the review data flag; without reading, the flag alone.
    assert_eq!(order_peek(&d.0, true), Ok((true, Some("name.desc".to_owned()))));
    assert_eq!(order_peek(&d.0, false), Ok((true, None)));
    let empty = Scratch::new();
    assert_eq!(order_peek(&empty.0, true), Ok((false, None)));
}
