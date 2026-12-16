//! The Windows executable's NUMERIC version, read by `build.rs` and pinned by `src/version_tests.rs`.
//!
//! A Windows version resource has two kinds of version. The strings (`FileVersion`, `ProductVersion`)
//! are the Cargo version as it is ("2.0.0-test.22"), and Properties → Details shows the product
//! version that way. The fixed fields (`FILEVERSION`, `PRODUCTVERSION`) are four 16-bit numbers with no
//! room for words, and Details shows the file version from them. A test build's number goes in the
//! fourth: "2.0.0-test.22" is 2.0.0.22, so two test builds' executables tell apart there too; a release
//! ("2.0.0") is 2.0.0.0, as every release before it was. Nothing on Windows orders Falcon by these
//! numbers (the zip has no installer), so the release reading lower than its test builds there is
//! harmless; the order that matters is the app's own (`version_cmp`).

/// `(packed, pre_release)`: the four numbers packed as winresource's `set_version_info` takes them
/// (major in the top 16 bits), and whether the version is a pre-release (`VS_FF_PRERELEASE`). The
/// fourth number is the pre-release's last part when it is a number that fits (`test.22` → 22),
/// otherwise 0; any of the four parts that isn't a number or doesn't fit 16 bits is 0 here. Build metadata
/// (`+…`) is ignored.
#[must_use]
pub fn windows_file_version(version: &str) -> (u64, bool) {
    let version = version.trim();
    let version = version.split_once('+').map_or(version, |(core, _)| core);
    let (core, pre) = version.split_once('-').map_or((version, None), |(core, pre)| (core, Some(pre)));
    let word = |part: Option<&str>| u64::from(part.and_then(|p| p.parse::<u16>().ok()).unwrap_or(0));
    let mut numbers = core.split('.');
    let (major, minor, patch) = (word(numbers.next()), word(numbers.next()), word(numbers.next()));
    let build = word(pre.and_then(|p| p.rsplit('.').next()));
    ((major << 48) | (minor << 32) | (patch << 16) | build, pre.is_some())
}
