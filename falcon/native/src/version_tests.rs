//! Test builds as pre-releases of the coming release. The owner, 30 November 2026: "the new test builds
//! should say 2.0.0 test x instead of saying 1.1.2 text x", picking "c, as the current version is almost
//! what 2.0.0 is so you can treat the next test builds as a pre-release". The version is
//! "2.0.0-test.<n>" (`scripts/set-version.py` sets it); these rows pin every place that orders, records
//! or maps such a string: the update prompt's order and its versions-run record, the welcome guide's
//! feature version, and the Windows executable's numeric version.
//!
//! FALSIFIERS (all five applied together in run `version-red`, 30 November 2026: every row below red):
//! - F1 pre-release parts compared as text (`version_cmp`'s number arm `x.cmp(&y)` → `x.cmp(y)` on the
//!   strings): `test_builds_order_below_their_release` reddens (test.100 below test.22).
//! - F2 the record cut at the hyphen (`newest_version_boot` records `running.split('-').next()`):
//!   `an_older_copy_after_a_test_build` reddens (test.23 reads as older than the "2.0.0" recorded).
//! - F3 a feature version that demands a numeric third part (`feature_version` reads three numbers):
//!   `the_guide_opens_once_for_2_0` reddens ("2.0.0-test.22" reads as 1.0).
//! - F4 the guide compares whole strings (`guide_boot`: `seen_feature < running`):
//!   `the_guide_does_not_return_at_the_next_test_build` reddens.
//! - F5 the test number dropped from the Windows number (`windows_file_version`'s fourth part 0):
//!   `the_windows_number_carries_the_test_number` reddens.

use crate::support::{feature_version_text, guide_boot, newest_version_boot, version_cmp, VERSIONS_RUN_DIR};
use std::cmp::Ordering::{Greater, Less};

#[path = "../build_version.rs"]
mod build_version;

/// 2.0.0-test.21 < 2.0.0-test.22 < 2.0.0-test.100 < 2.0.0, all above 1.1.2 (the brief's order).
#[test]
fn test_builds_order_below_their_release() {
    let chain = ["1.1.1", "1.1.2", "2.0.0-test.1", "2.0.0-test.21", "2.0.0-test.22", "2.0.0-test.100", "2.0.0",
                 "2.0.1", "2.1.0-test.1"];
    for (i, a) in chain.iter().enumerate() {
        for b in &chain[i + 1..] {
            assert_eq!(version_cmp(a, b), Some(Less), "{a} < {b}");
            assert_eq!(version_cmp(b, a), Some(Greater), "{b} > {a}");
        }
    }
}

/// The owner's installed 1.1.1 after a test build has run on the same computer: the versions-run
/// record makes it the older copy (it no longer offers "Update to Falcon 1.1.1"), while the next test
/// build and the real 2.0.0 are still newer and can still offer theirs.
#[test]
fn an_older_copy_after_a_test_build() {
    let base = std::env::temp_dir().join(format!("falcon-version-rows-{}-{}", std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    let dir = base.join(VERSIONS_RUN_DIR);
    assert!(!newest_version_boot(&dir, "1.1.1"), "the installed release first: nothing newer has run");
    assert!(!newest_version_boot(&dir, "2.0.0-test.22"), "a test build is newer than 1.1.1");
    assert!(dir.join("2.0.0-test.22").is_file(), "recorded under its whole name");
    assert!(newest_version_boot(&dir, "1.1.1"), "1.1.1 again: the older copy, no update prompt");
    assert!(!newest_version_boot(&dir, "2.0.0-test.23"), "the next test build is newer");
    assert!(newest_version_boot(&dir, "2.0.0-test.22"), "…and the one before it now older");
    assert!(!newest_version_boot(&dir, "2.0.0"), "the release is newer than every test build");
    // This build's own version reads, and is newer than the installed 1.1.1.
    assert_eq!(version_cmp("1.1.1", env!("CARGO_PKG_VERSION")), Some(Less));
    std::fs::remove_dir_all(&base).unwrap();
}

/// The first run of 2.0.0-test.22 over an install whose guide last showed for 1.1: the guide opens
/// once, in the wording for people who already use Falcon ("New in Falcon 2.0").
#[test]
fn the_guide_opens_once_for_2_0() {
    assert_eq!(feature_version_text("2.0.0-test.22"), "2.0", "the heading's number and the record");
    assert_eq!(guide_boot(true, "1.1", "2.0.0-test.22"), (true, true), "1.1 → 2.0: once, updating wording");
    assert_eq!(guide_boot(true, "", "2.0.0-test.22"), (true, true), "a file from before the record: 1.0 → 2.0");
    assert_eq!(guide_boot(false, "", "2.0.0-test.22"), (true, false), "a first run: the first-run wording");
}

/// What test.22 records ("2.0") keeps the guide shut at test.23, at the real 2.0.0, and in 1.1.1 (the
/// same `guide_boot` in its source) when the owner goes back to it.
#[test]
fn the_guide_does_not_return_at_the_next_test_build() {
    let seen = feature_version_text("2.0.0-test.22");
    for running in ["2.0.0-test.23", "2.0.0-test.100", "2.0.0", "1.1.1"] {
        assert_eq!(guide_boot(true, &seen, running), (false, false), "{seen} seen, {running} runs");
    }
}

/// The executable's fixed version numbers: 2.0.0.22 for "2.0.0-test.22" (marked pre-release), 2.0.0.0
/// for the release.
#[test]
fn the_windows_number_carries_the_test_number() {
    use build_version::windows_file_version as numeric;
    let words = |a: u64, b: u64, c: u64, d: u64| (a << 48) | (b << 32) | (c << 16) | d;
    assert_eq!(numeric("2.0.0-test.22"), (words(2, 0, 0, 22), true));
    assert_eq!(numeric("2.0.0-test.100"), (words(2, 0, 0, 100), true));
    assert_eq!(numeric("2.0.0"), (words(2, 0, 0, 0), false));
    assert_eq!(numeric("1.1.2"), (words(1, 1, 2, 0), false));
    assert_eq!(numeric("2.0.0-test"), (words(2, 0, 0, 0), true), "no number: 0, still a pre-release");
    assert_eq!(numeric("2.0.0-test.70000"), (words(2, 0, 0, 0), true), "past 16 bits: 0");
    assert_eq!(numeric(env!("CARGO_PKG_VERSION")).1, env!("CARGO_PKG_VERSION").contains('-'));
}
