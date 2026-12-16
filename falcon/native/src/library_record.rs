//! The Library's compact record of a folder's photos: what a walk keeps per photo, in one fixed row
//! of 64 bytes and the photo's file names in a block shared by the folder. A separate immutable
//! column adds eight bytes a photo when that folder has a distinct primary creation time.
//!
//! The mounted Library uses this through its roll model and picture worker.
//!
//! Why it exists. A walk of 300,000 photos kept in today's shapes costs about 376 bytes a photo for
//! the `Shot` and about 600 for its files' metadata (measured, `READINESS.md` 10): close to 300 MB
//! before a single picture is held. This form keeps the same facts in about a quarter of that, so the
//! whole tree fits beside the picture caches. The `FolderScan` a record is made from is dropped at
//! once.
//!
//! What it must never lose: a row turns back into exactly the `Shot` today's scan made (every field,
//! the paths byte for byte), so the roll can open any photo in the photo view with no second listing;
//! and exactly the listing stamps (length and modified time per file) today's date sort and carry
//! read. The round trip is the test.
//!
//! Ids: a row stores no id. A folder's photos take a fresh block of `ShotId`s when the roll lands
//! them (stage 1's cheap first list); a `Shot` comes back with its position as `id`, as the scan gave.

use std::ffi::{OsStr, OsString};
use std::path::Path;
#[cfg(test)]
use std::path::PathBuf;
use std::sync::{Arc, OnceLock, atomic::{AtomicU64, AtomicU8, Ordering}};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use falcon_decode::dir_class::{DirKind, Tags};
use falcon_decode::{FolderScan, Shot, SrcKind};

use crate::identity::FolderIx;

// The walk creates the directory. Only a marked or locally edited page needs its bytes.
const MARKS_PER_PAGE: usize = 128;
type MarkPage = OnceLock<Box<[AtomicU8; MARKS_PER_PAGE]>>;
const LOCAL_EDIT: u8 = 1 << 7;
const BADGE_BITS: u8 = 0b1_1111;

/// Where a folder of the walk stands, without its photos.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FolderState {
    /// Found, not listed yet (the sidecar catch-up waits for it: `xmp_catch_up::plan`).
    InProgress,
    /// Listed and paired: its rows are the photos.
    Complete,
    /// Its directory carries a cloud recall bit: not listed.
    InTheCloud,
    /// Behind a permission prompt (macOS): not looked into.
    NotLookedInto,
    /// Its listing ran past the time allowed.
    NotAnswering,
    /// The system refused; the kind of error, never a name.
    Failed(std::io::ErrorKind),
    /// Not entered: a link, another volume, a package.
    Passed(DirKind),
}

/// What a folder's date slot holds for one photo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DateSlot {
    /// Not read yet.
    Unread,
    /// Read: the photo has no date taken.
    KnownAbsent,
    /// Could not be read without a download (the photo is online-only), or the read failed.
    Unavailable,
    /// The date taken, as today's sort key: [`date_slot_for`] (`support::exif_datetime_epoch`).
    Known(i64),
}

/// One file's facts as the listing gave them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FileFacts {
    pub(crate) len: u64,
    /// `None` where the system gave no modified time (then the file has no listing stamp, as today).
    pub(crate) modified: Option<SystemTime>,
    /// Online-only, from the listing's own bits (Windows' cloud attributes, macOS `SF_DATALESS`).
    pub(crate) cloud: bool,
    pub(crate) hidden_system: bool,
}

impl FileFacts {
    pub(crate) fn of(meta: &std::fs::Metadata) -> FileFacts {
        #[cfg(windows)]
        let cloud = {
            use std::os::windows::fs::MetadataExt;
            falcon_decode::is_cloud_placeholder(meta.file_attributes())
        };
        #[cfg(target_os = "macos")]
        let cloud = {
            use std::os::macos::fs::MetadataExt;
            falcon_decode::is_dataless(meta.st_flags())
        };
        #[cfg(not(any(windows, target_os = "macos")))]
        let cloud = false;
        #[cfg(windows)]
        let hidden_system = {
            use std::os::windows::fs::MetadataExt;
            meta.file_attributes() & 6 != 0
        };
        #[cfg(target_os = "macos")]
        let hidden_system = {
            use std::os::macos::fs::MetadataExt;
            meta.st_flags() & 0x8000 != 0
        };
        #[cfg(not(any(windows, target_os = "macos")))]
        let hidden_system = false;
        FileFacts { len: meta.len(), modified: meta.modified().ok(), cloud, hidden_system }
    }
}

/// One photo, in 64 bytes. The layout, largest fields first so nothing pads but the tail:
///
/// | bytes | field |
/// | --- | --- |
/// | 0..8 | the finished file's length |
/// | 8..16 | the RAW's length |
/// | 16..24 | the finished file's modified time, whole seconds from 1970 (negative before) |
/// | 24..32 | the RAW's, the same |
/// | 32..40 | the date slot's value (the sort key, seconds; signed) |
/// | 40..44 | the finished file's modified time, nanoseconds within the second |
/// | 44..48 | the RAW's, the same |
/// | 48..52 | where the photo's names start in the folder's block |
/// | 52..54 | the first file name's length (the finished file's, else the RAW's) |
/// | 54..56 | the second's: its whole name, or only its extension when it shares the first's stem |
/// | 56..58 | the photo's name length, including when it borrows the first file's stem |
/// | 58 | the kind (`SrcKind`) |
/// | 59 | low four bits: what the bytes said (0 = nothing); bit 4 estimate, bit 5 unsure; 6..7 reserved |
/// | 60 | the pair's shape ([`shape`]) |
/// | 61 | the files' bits ([`bits`]) and the date slot's state |
/// | 62 | bit 0: primary creation time before 1970 had a fractional second |
/// | 63 | file-oriented aspect ratio, excluding sidecar turns (0 unknown; logarithmic 1/32-octave steps) |
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct PhotoRow {
    jpg_len: u64,
    raw_len: u64,
    jpg_secs: i64,
    raw_secs: i64,
    date: i64,
    jpg_nanos: u32,
    raw_nanos: u32,
    off: u32,
    a_len: u16,
    b_len: u16,
    name_len: u16,
    kind: u8,
    sniffed: u8,
    shape: u8,
    bits: u8,
    reserved: u8,
    aspect: u8,
}

/// The pair's shape: which files there are and how the names are kept.
mod shape {
    pub(super) const HAS_RAW: u8 = 1;
    pub(super) const HAS_JPG: u8 = 1 << 1;
    pub(super) const RAW_PATH: u8 = 1 << 2;
    pub(super) const JPG_PATH: u8 = 1 << 3;
    /// The second name is only an extension after the first name's stem.
    pub(super) const B_SHARES_STEM: u8 = 1 << 4;
    /// The photo's name is the first file's stem, so it is not kept.
    pub(super) const NAME_IS_STEM: u8 = 1 << 5;
}

/// The files' bits and the date slot's state.
mod bits {
    pub(super) const JPG_CLOUD: u8 = 1;
    pub(super) const RAW_CLOUD: u8 = 1 << 1;
    /// The `Shot`'s own flag (today: either file online-only).
    pub(super) const SHOT_CLOUD: u8 = 1 << 2;
    /// The finished file has a listing stamp (length and modified time).
    pub(super) const JPG_STAMP: u8 = 1 << 3;
    pub(super) const RAW_STAMP: u8 = 1 << 4;
    pub(super) const HIDDEN_SYSTEM: u8 = 1 << 7;
    pub(super) const DATE_SHIFT: u8 = 5;
    pub(super) const DATE_MASK: u8 = 0b11 << DATE_SHIFT;
}

const DATE_UNREAD: u8 = 0;
const DATE_ABSENT: u8 = 1;
const DATE_UNAVAILABLE: u8 = 2;
const DATE_KNOWN: u8 = 3;
const EST: u8 = 1 << 4;
const UNSURE: u8 = 1 << 5;

/// Every `SrcKind`, by its code. `kind_code` matches without a wildcard, so a new kind fails to
/// compile until it has a code here.
const KINDS: [SrcKind; 9] = [
    SrcKind::Jpeg,
    SrcKind::Png,
    SrcKind::Tiff,
    SrcKind::Webp,
    SrcKind::Heic,
    SrcKind::Jxl,
    SrcKind::Bmp,
    SrcKind::Gif,
    SrcKind::Unsupported,
];

fn kind_code(kind: SrcKind) -> u8 {
    match kind {
        SrcKind::Jpeg => 0,
        SrcKind::Png => 1,
        SrcKind::Tiff => 2,
        SrcKind::Webp => 3,
        SrcKind::Heic => 4,
        SrcKind::Jxl => 5,
        SrcKind::Bmp => 6,
        SrcKind::Gif => 7,
        SrcKind::Unsupported => 8,
    }
}

/// A modified time as whole seconds from 1970 and nanoseconds within the second, exactly (both
/// systems keep a time finer than a second: Windows in 100 ns steps, Unix in nanoseconds).
fn split_time(t: SystemTime) -> (i64, u32) {
    match t.duration_since(UNIX_EPOCH) {
        Ok(d) => (d.as_secs() as i64, d.subsec_nanos()),
        Err(before) => {
            let d = before.duration();
            if d.subsec_nanos() == 0 {
                (-(d.as_secs() as i64), 0)
            } else {
                (-(d.as_secs() as i64) - 1, 1_000_000_000 - d.subsec_nanos())
            }
        }
    }
}

fn join_time(secs: i64, nanos: u32) -> SystemTime {
    if secs >= 0 {
        UNIX_EPOCH + Duration::new(secs as u64, nanos)
    } else {
        UNIX_EPOCH - Duration::from_secs(secs.unsigned_abs()) + Duration::from_nanos(u64::from(nanos))
    }
}

/// The slot for the text a date read returned: exactly the key today's Date taken sort makes of it
/// (`support::exif_datetime_epoch`), so the Library and the sort can never order a photo differently.
/// No text, or a text that key refuses (the camera's unset stamp, an out-of-range field), is
/// "known absent", as the sort treats it. The text itself is not kept.
pub(crate) fn date_slot_for(text: Option<&str>) -> DateSlot {
    match text.and_then(crate::support::exif_datetime_epoch) {
        Some(key) => DateSlot::Known(key),
        None => DateSlot::KnownAbsent,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum RowFiles {
    Same,
    GainedPartner,
    Repaired,
}

/// One folder of the walk: its index in the session's registry, its tags and state, and its photos.
#[derive(Clone)]
pub(crate) struct FolderRecord<I = FolderIx> {
    pub(crate) folder: I,
    /// Creation order of full folder reads, shared by their date/mark updates and adoption.
    /// A retained editing session uses it to avoid reinstalling an older display's membership.
    pub(crate) listing_read: u64,
    // Stable across appends. Only old rows that changed files need individual revisions.
    picture_listing: u64,
    pub(crate) picture_files: crate::support::PictureFileStates,
    changed_pictures: Option<Arc<std::collections::BTreeMap<u32, u64>>>,
    pub(crate) tags: Tags,
    pub(crate) state: FolderState,
    /// How many photos are online-only (either file), from the listing's bits.
    pub(crate) online_only: u32,
    names: Vec<u8>,
    rows: Vec<PhotoRow>,
    // Whole primary-file creation seconds. Only allocated when the listing differs from
    // modification time; immutable across date/mark publications.
    created: Option<Arc<[i64]>>,
    // A retained member rescan keeps row identities, so appended rows can precede old
    // rows in the newest canonical scan order. Fresh walk records need no permutation.
    scan_order: Option<Arc<[u32]>>,
    /// Natural Name order, shared by Folder and Timeline. Canonically ordered rows need
    /// no permutation. Other folders retain four bytes per row for all later publications.
    natural_order: Option<Arc<[u32]>>,
    // Copies of a folder share its mark bytes across model publications.
    review: Arc<[MarkPage]>,
    pub(crate) mark_revision: Arc<AtomicU64>,
    // A name collision can add a suffix after the scan sorts the original names.
    name_order: Option<Arc<[u32]>>,
}

/// Folder reads and JPEG write receipts share this order so a fresh walk can accept
/// an external edit even while an older displayed listing must still refuse it.
pub(crate) fn next_listing_read() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

// A menu can check one word per frame. Only after a mark changes does it check its folders.
pub(crate) static MARK_REVISION: AtomicU64 = AtomicU64::new(0);

impl<I> FolderRecord<I> {
    fn changed_mark(&self, before: u8, after: u8) {
        if (before ^ after) & 24 != 0 {
            self.mark_revision.fetch_add(1, Ordering::Release);
            MARK_REVISION.fetch_add(1, Ordering::Release);
        }
    }

    /// A folder with no photos to keep: anything but Complete, or an empty folder.
    pub(crate) fn empty(folder: I, tags: Tags, state: FolderState) -> FolderRecord<I> {
        let listing_read = next_listing_read();
        FolderRecord { folder, listing_read, picture_listing: listing_read, picture_files: Default::default(), changed_pictures: None, tags, state, online_only: 0, names: Vec::new(), rows: Vec::new(), created: None, scan_order: None, natural_order: None, review: Arc::default(), mark_revision: Arc::default(), name_order: None }
    }

    /// A complete folder's compact record. The walk can then transfer the scan's primary paths.
    pub(crate) fn from_scan(folder: I, tags: Tags, scan: &FolderScan) -> FolderRecord<I> {
        let FolderScan { shots, metadata, .. } = scan;
        let mut record = Self::from_listing(folder, tags, shots, |path| metadata.get(path).map(|m| (FileFacts::of(m), m.created().ok())));
        record.picture_files = crate::support::PictureFileStates::from_scan(scan);
        record
    }

    /// The same from photos and their files' facts (rows give synthetic facts with no disk).
    #[cfg(test)]
    pub(crate) fn from_shots(
        folder: I,
        tags: Tags,
        shots: &[Shot],
        facts: impl Fn(&Path) -> Option<FileFacts>,
    ) -> FolderRecord<I> {
        Self::from_listing(folder, tags, shots, |path| facts(path).map(|f| (f, None)))
    }

    pub(crate) fn from_listing(
        folder: I,
        tags: Tags,
        shots: &[Shot],
        facts: impl Fn(&Path) -> Option<(FileFacts, Option<SystemTime>)>,
    ) -> FolderRecord<I> {
        let mut created_seconds = None;
        let mut names: Vec<u8> = Vec::new();
        let mut rows = Vec::with_capacity(shots.len());
        let mut online_only = 0u32;
        for shot in shots {
            let mut row = PhotoRow { kind: kind_code(shot.kind), sniffed: shot.sniffed.map_or(0, |k| kind_code(k) + 1), ..PhotoRow::default() };
            row.off = u32::try_from(names.len()).expect("a folder's names fit in 4 GiB");
            let len16 = |n: usize| u16::try_from(n).expect("a file name is shorter than 64 KiB");
            if shot.has_raw {
                row.shape |= shape::HAS_RAW;
            }
            if shot.has_jpg {
                row.shape |= shape::HAS_JPG;
            }
            if shot.cloud_placeholder {
                row.bits |= bits::SHOT_CLOUD;
                online_only += 1;
            }
            let jpg_name = shot.jpg.as_deref().map(|p| p.file_name().unwrap_or(p.as_os_str()));
            let raw_name = shot.raw.as_deref().map(|p| p.file_name().unwrap_or(p.as_os_str()));
            if jpg_name.is_some() {
                row.shape |= shape::JPG_PATH;
            }
            if raw_name.is_some() {
                row.shape |= shape::RAW_PATH;
            }
            // The first name is the finished file's when there is one, else the RAW's.
            let (a, b) = match (jpg_name, raw_name) {
                (Some(j), r) => (Some(j), r),
                (None, r) => (r, None),
            };
            if let Some(a) = a {
                names.extend_from_slice(a.as_encoded_bytes());
                row.a_len = len16(a.len());
                if let Some(b) = b {
                    let a_stem = Path::new(a).file_stem();
                    let b_path = Path::new(b);
                    let shared = b_path.extension().filter(|ext| {
                        a_stem.is_some() && a_stem == b_path.file_stem() && rebuilt(a_stem.unwrap_or_default(), ext).as_os_str() == b
                    });
                    let kept = match shared {
                        Some(ext) => {
                            row.shape |= shape::B_SHARES_STEM;
                            ext
                        }
                        None => b,
                    };
                    names.extend_from_slice(kept.as_encoded_bytes());
                    row.b_len = len16(kept.len());
                }
                if Path::new(a).file_stem().and_then(OsStr::to_str) == Some(shot.name.as_str()) {
                    row.shape |= shape::NAME_IS_STEM;
                }
            }
            if row.shape & shape::NAME_IS_STEM == 0 {
                names.extend_from_slice(shot.name.as_bytes());
            }
            row.name_len = len16(shot.name.len());
            for (path, cloud_bit, stamp_bit, is_jpg) in [
                (shot.jpg.as_deref(), bits::JPG_CLOUD, bits::JPG_STAMP, true),
                (shot.raw.as_deref(), bits::RAW_CLOUD, bits::RAW_STAMP, false),
            ] {
                let Some((f, created)) = path.and_then(&facts) else { continue };
                if is_jpg || shot.jpg.is_none() {
                    if let Some(created) = created.filter(|&t| f.modified != Some(t)) {
                        let (sec, nanos) = split_time(created);
                        created_seconds.get_or_insert_with(|| vec![i64::MIN; shots.len()])[rows.len()] = sec;
                        // Before 1970 the Timeline floors to the containing second while the photo
                        // sort truncates toward zero. One bit preserves both whole-second keys.
                        if sec < 0 && nanos != 0 { row.reserved |= 1; }
                    }
                }
                if f.hidden_system || path.and_then(Path::file_name).is_some_and(|n| n.as_encoded_bytes().starts_with(b".")) {
                    row.bits |= bits::HIDDEN_SYSTEM;
                }
                if f.cloud {
                    row.bits |= cloud_bit;
                }
                let (secs, nanos) = f.modified.map(split_time).unwrap_or((0, 0));
                if f.modified.is_some() {
                    row.bits |= stamp_bit;
                }
                if is_jpg {
                    (row.jpg_len, row.jpg_secs, row.jpg_nanos) = (f.len, secs, nanos);
                } else {
                    (row.raw_len, row.raw_secs, row.raw_nanos) = (f.len, secs, nanos);
                }
            }
            rows.push(row);
        }
        names.shrink_to_fit();
        let name_order = (!shots.windows(2).all(|pair| pair[0].name <= pair[1].name)).then(|| {
            let mut order: Vec<u32> = (0..shots.len().try_into().expect("folder row count fits u32")).collect();
            order.sort_unstable_by(|&a, &b| shots[a as usize].name.cmp(&shots[b as usize].name));
            Arc::from(order)
        });
        let review = (0..shots.len().div_ceil(MARKS_PER_PAGE)).map(|_| MarkPage::new()).collect();
        let natural_order = crate::support::ascending_name_rows(shots, name_order.is_none()).map(Arc::from);
        let listing_read = next_listing_read();
        FolderRecord { folder, listing_read, picture_listing: listing_read, picture_files: Default::default(), changed_pictures: None, tags, state: FolderState::Complete, online_only, names, rows, created: created_seconds.map(Arc::from), scan_order: None, natural_order, review, mark_revision: Arc::default(), name_order }
    }

    pub(crate) fn len(&self) -> usize {
        self.rows.len()
    }

    #[cfg(test)]
    fn row_bytes(&self) -> usize {
        std::mem::size_of::<Self>() + self.rows.capacity() * std::mem::size_of::<PhotoRow>() + self.names.capacity()
    }

    #[cfg(test)]
    fn page_bytes(&self) -> usize {
        self.review.len() * std::mem::size_of::<MarkPage>()
            + self.review.iter().filter(|page| page.get().is_some()).count() * MARKS_PER_PAGE
    }

    /// Count each shared allocation once across snapshots.
    #[cfg(test)]
    pub(crate) fn measure(&self, m: &mut crate::roll_measure::Memory) {
        m.add("model.records", self.row_bytes());
        if let Some(created) = self.created.as_ref().filter(|v| m.once(v)) {
            m.add("folder records", std::mem::size_of_val(&**created));
        }
        if let Some(order) = self.scan_order.as_ref().filter(|v| m.once(v)) {
            m.add("folder records", std::mem::size_of_val(&**order));
        }
        if m.once(&self.mark_revision) { m.add("model.records", std::mem::size_of::<AtomicU64>()); }
        if m.once(&self.review) { m.add("model.records", self.page_bytes()); }
        if let Some(order) = self.name_order.as_ref().filter(|order| m.once(order)) {
            m.add("model.records", std::mem::size_of_val(&**order));
        }
        if let Some(order) = self.natural_order.as_ref().filter(|order| m.once(order)) {
            m.add("model.records", std::mem::size_of_val(&**order));
        }
    }

    /// The bytes this record holds on the heap and in itself.
    #[cfg(test)]
    pub(crate) fn bytes(&self) -> usize {
        self.row_bytes() + self.page_bytes() + std::mem::size_of::<AtomicU64>() + self.scan_order.as_deref().map_or(0, std::mem::size_of_val) + self.created.as_deref().map_or(0, std::mem::size_of_val) + self.name_order.as_deref().map_or(0, std::mem::size_of_val) + self.natural_order.as_deref().map_or(0, std::mem::size_of_val)
    }

    fn segment(&self, from: usize, len: u16) -> &OsStr {
        let bytes = &self.names[from..from + usize::from(len)];
        // SAFETY: every segment was written whole from one `OsStr::as_encoded_bytes()` of this
        // process (a file name, or an extension `Path::extension` cut from one at a `.`), and is read
        // back whole: the condition `from_encoded_bytes_unchecked` asks for.
        unsafe { OsStr::from_encoded_bytes_unchecked(bytes) }
    }

    /// The physical file used as a photo's identity in the pending set and the NEW marks.
    pub(crate) fn primary_leaf(&self, index: usize) -> Option<&OsStr> {
        let row = self.rows.get(index)?;
        (row.a_len != 0).then(|| self.segment(row.off as usize, row.a_len))
    }

    /// Borrow just the photo's name for ordering, without allocating paths or rebuilding a Shot.
    pub(crate) fn name(&self, index: usize) -> &str {
        self.name_of(&self.rows[index])
    }

    fn name_of(&self, row: &PhotoRow) -> &str {
        let at = if row.shape & shape::NAME_IS_STEM != 0 { row.off as usize }
            else { row.off as usize + usize::from(row.a_len) + usize::from(row.b_len) };
        std::str::from_utf8(&self.names[at..at + usize::from(row.name_len)])
            .expect("the stored span was matched to the scan's UTF-8 photo name")
    }

    /// Whether the photo at `index` is a RAW with no finished picture beside it: `support::raw_only_pick` of the photo's
    /// `Shot` ([`FolderRecord::shot`]), read from the row's shape alone (no path or `Shot` is made), for the Library's
    /// export sheet, which counts it over a whole Review list at each change of the list.
    pub(crate) fn raw_only(&self, index: usize) -> bool {
        let shape = self.rows[index].shape;
        shape & shape::HAS_JPG == 0 && shape & shape::RAW_PATH != 0
    }

    /// The photo at `index` as the `Shot` today's scan made of it, in the folder spelled `dir` (the
    /// spelling the walk listed), with its position as its id.
    pub(crate) fn shot(&self, dir: &Path, index: usize) -> Shot {
        #[cfg(test)] SHOT_BUILDS.with(|n| n.set(n.get() + 1));
        let row = &self.rows[index];
        let mut at = row.off as usize;
        let mut a: Option<OsString> = None;
        let mut b: Option<OsString> = None;
        let has_any = row.shape & (shape::JPG_PATH | shape::RAW_PATH) != 0;
        if has_any {
            let first = self.segment(at, row.a_len).to_os_string();
            at += usize::from(row.a_len);
            if row.shape & shape::JPG_PATH != 0 && row.shape & shape::RAW_PATH != 0 {
                let second = self.segment(at, row.b_len);
                at += usize::from(row.b_len);
                b = Some(if row.shape & shape::B_SHARES_STEM != 0 {
                    rebuilt(Path::new(&first).file_stem().unwrap_or_default(), second)
                } else {
                    second.to_os_string()
                });
            }
            a = Some(first);
        }
        let name = if row.shape & shape::NAME_IS_STEM != 0 {
            a.as_deref().and_then(|a| Path::new(a).file_stem()).and_then(OsStr::to_str).unwrap_or_default().to_string()
        } else {
            let bytes = &self.names[at..at + usize::from(row.name_len)];
            String::from_utf8(bytes.to_vec()).expect("a shot's name was kept from a String")
        };
        let (jpg, raw) = if row.shape & shape::JPG_PATH != 0 { (a, b) } else { (None, a) };
        let kind = KINDS[usize::from(row.kind)];
        let sniffed_code = row.sniffed & 0x0f;
        let sniffed = (sniffed_code != 0).then(|| KINDS[usize::from(sniffed_code - 1)]);
        Shot {
            id: index,
            name,
            has_raw: row.shape & shape::HAS_RAW != 0,
            has_jpg: row.shape & shape::HAS_JPG != 0,
            raw: raw.map(|n| dir.join(n)),
            jpg: jpg.map(|n| dir.join(n)),
            kind,
            cloud_placeholder: row.bits & bits::SHOT_CLOUD != 0,
            sniffed,
        }
    }

    /// Every photo, as the scan's list.
    pub(crate) fn shots(&self, dir: &Path) -> Vec<Shot> {
        (0..self.rows.len()).map(|i| self.shot(dir, i)).collect()
    }

    #[cfg(test)]
    pub(crate) fn test_primary_paths(&self, dir: &Path) -> Vec<(usize, PathBuf)> {
        self.shots(dir).into_iter().enumerate().filter_map(|(row, s)| {
            s.jpg.filter(|_| s.has_jpg).or(s.raw).map(|path| (row, path))
        }).collect()
    }

    /// The listing stamps of every file that has one (length and modified time), as today's
    /// `support::listing_stamps` makes them from the scan's metadata.
    #[cfg(test)]
    pub(crate) fn stamps(&self, dir: &Path) -> Vec<(PathBuf, (u64, SystemTime))> {
        let mut out = Vec::new();
        for (i, row) in self.rows.iter().enumerate() {
            let shot = self.shot(dir, i);
            if let (Some(p), true) = (shot.jpg, row.bits & bits::JPG_STAMP != 0) {
                out.push((p, (row.jpg_len, join_time(row.jpg_secs, row.jpg_nanos))));
            }
            if let (Some(p), true) = (shot.raw, row.bits & bits::RAW_STAMP != 0) {
                out.push((p, (row.raw_len, join_time(row.raw_secs, row.raw_nanos))));
            }
        }
        out
    }

    /// The two files' exact listing stamps without reconstructing another Shot. An opening
    /// worker already owns that Shot and attaches these values to its actual paths.
    #[expect(clippy::type_complexity, reason = "the type is written out where it is used; a named alias would only move it")]
    pub(crate) fn file_stamps(&self, index: usize) -> (Option<(u64, SystemTime)>, Option<(u64, SystemTime)>) {
        let row = &self.rows[index];
        let jpg = (row.bits & bits::JPG_STAMP != 0).then(|| (row.jpg_len, join_time(row.jpg_secs, row.jpg_nanos)));
        let raw = (row.bits & bits::RAW_STAMP != 0).then(|| (row.raw_len, join_time(row.raw_secs, row.raw_nanos)));
        (jpg, raw)
    }

    /// A scrub must not authorize downloading either file of this photo.
    pub(crate) fn overview_cloud(&self, index: usize) -> bool {
        self.rows[index].bits & (bits::SHOT_CLOUD | bits::JPG_CLOUD | bits::RAW_CLOUD) != 0
    }

    /// Each file's own online-only bit: (the finished file's, the RAW's). A thumbnail reads the
    /// finished file, so a pair whose RAW alone is online-only can still show its picture.
    pub(crate) fn file_cloud(&self, index: usize) -> (bool, bool) {
        let b = self.rows[index].bits;
        (b & bits::JPG_CLOUD != 0, b & bits::RAW_CLOUD != 0)
    }

    pub(crate) fn date(&self, index: usize) -> DateSlot {
        let row = &self.rows[index];
        match (row.bits & bits::DATE_MASK) >> bits::DATE_SHIFT {
            DATE_UNREAD => DateSlot::Unread,
            DATE_ABSENT => DateSlot::KnownAbsent,
            DATE_UNAVAILABLE => DateSlot::Unavailable,
            _ => DateSlot::Known(row.date),
        }
    }

    pub(crate) fn set_date(&mut self, index: usize, slot: DateSlot) {
        let row = &mut self.rows[index];
        let (state, value) = match slot {
            DateSlot::Unread => (DATE_UNREAD, 0),
            DateSlot::KnownAbsent => (DATE_ABSENT, 0),
            DateSlot::Unavailable => (DATE_UNAVAILABLE, 0),
            DateSlot::Known(v) => (DATE_KNOWN, v),
        };
        row.bits = (row.bits & !bits::DATE_MASK) | (state << bits::DATE_SHIFT);
        row.date = value;
        row.sniffed &= !(EST | UNSURE);
    }

    /// Estimates only update unread rows. A read result, including absent/unavailable, is retained.
    /// A real answer clears both flags.
    pub(crate) fn set_estimate(&mut self, index: usize, value: i64, unsure: bool) {
        if self.date(index) != DateSlot::Unread { return; }
        self.set_date(index, DateSlot::Unread);
        let row = &mut self.rows[index];
        row.date = value;
        row.sniffed |= EST | if unsure { UNSURE } else { 0 };
    }

    pub(crate) fn estimate(&self, index: usize) -> Option<i64> {
        (self.date(index) == DateSlot::Unread && self.rows[index].sniffed & EST != 0)
            .then_some(self.rows[index].date)
    }

    pub(crate) fn unsure(&self, index: usize) -> bool {
        self.date(index) == DateSlot::Unread && self.rows[index].sniffed & UNSURE != 0
    }

    /// A new or re-saved photo in a remembered folder must be read before rough placement.
    /// UNSURE can stand alone: a new photo has no old date to use as an estimate.
    pub(crate) fn read_early(&mut self, index: usize) {
        if self.date(index) == DateSlot::Unread { self.rows[index].sniffed |= UNSURE; }
    }

    /// The file that supplies the picture. A local JPEG with an online-only RAW is still local.
    pub(crate) fn picture_cloud(&self, index: usize) -> bool {
        let r = &self.rows[index];
        let jpg = r.shape & (shape::HAS_JPG | shape::JPG_PATH) == (shape::HAS_JPG | shape::JPG_PATH);
        r.bits & if jpg { bits::JPG_CLOUD } else { bits::RAW_CLOUD } != 0
    }

    pub(crate) fn picture_read(&self, row: u32) -> u64 {
        self.changed_pictures.as_ref().and_then(|rows| rows.get(&row)).copied().unwrap_or(self.picture_listing)
    }

    pub(crate) fn changed_picture_rows(&self) -> impl Iterator<Item = u32> + '_ {
        self.changed_pictures.iter().flat_map(|rows| rows.keys().copied())
    }

    pub(crate) fn picture_stamp(&self, index: usize) -> Option<(u64, SystemTime)> {
        let r = &self.rows[index];
        let (jpg, raw) = self.file_stamps(index);
        if r.shape & (shape::HAS_JPG | shape::JPG_PATH) == (shape::HAS_JPG | shape::JPG_PATH) { jpg } else { raw }
    }
    /// Capture or provisional date in the camera-clock time base; `file_time` was converted once by the worker.
    pub(crate) fn date_key(&self, index: usize, file_time: i64) -> i64 {
        match self.date(index) {
            DateSlot::Known(t) => t,
            DateSlot::Unread if !self.picture_cloud(index) => self.estimate(index).unwrap_or(file_time),
            DateSlot::Unread => file_time,
            DateSlot::KnownAbsent | DateSlot::Unavailable => file_time,
        }
    }

    pub(crate) fn hidden_system(&self, index: usize) -> bool {
        self.rows[index].bits & bits::HIDDEN_SYSTEM != 0
    }

    pub(crate) fn aspect(&self, index: usize) -> u8 { self.rows[index].aspect }
    pub(crate) fn set_aspect(&mut self, index: usize, code: u8) { self.rows[index].aspect = code; }

    /// The picture's listed modification time, falling back to its RAW partner if absent.
    pub(crate) fn modified(&self, index: usize) -> Option<SystemTime> {
        let r = &self.rows[index];
        if r.bits & bits::JPG_STAMP != 0 { Some(join_time(r.jpg_secs, r.jpg_nanos)) }
        else if r.bits & bits::RAW_STAMP != 0 { Some(join_time(r.raw_secs, r.raw_nanos)) }
        else { None }
    }

    /// Match the photo sort's primary path even when only its partner has a stamp.
    pub(crate) fn primary_modified(&self, index: usize) -> Option<SystemTime> {
        let r = &self.rows[index];
        if r.shape & shape::JPG_PATH != 0 {
            (r.bits & bits::JPG_STAMP != 0).then(|| join_time(r.jpg_secs, r.jpg_nanos))
        } else {
            (r.bits & bits::RAW_STAMP != 0).then(|| join_time(r.raw_secs, r.raw_nanos))
        }
    }

    /// Creation at the sort and calendar's shared whole-second resolution, with the photo
    /// view's modified-time fallback when the filesystem gives no separate birth time.
    pub(crate) fn created(&self, index: usize) -> Option<SystemTime> {
        match self.created.as_ref().map(|seconds| seconds[index]) {
            Some(sec) if sec != i64::MIN => Some(join_time(sec, u32::from(self.rows[index].reserved & 1))),
            _ => self.primary_modified(index),
        }
    }

    pub(crate) fn primary_size(&self, index: usize) -> u64 {
        let r = &self.rows[index];
        if r.shape & shape::JPG_PATH != 0 { r.jpg_len } else { r.raw_len }
    }

    pub(crate) fn ordered_rows(&self, natural: bool) -> impl Iterator<Item = usize> + '_ {
        let order = if natural { self.natural_order.as_deref() } else { self.scan_order.as_deref() };
        (0..order.map_or(self.len(), |rows| rows.len())).map(move |i| order.map_or(i, |rows| rows[i] as usize))
    }

    pub(crate) fn scan_rows(&self) -> impl Iterator<Item = usize> + '_ { self.ordered_rows(false) }

    pub(crate) fn has_scan_permutation(&self) -> bool { self.scan_order.is_some() }

    pub(crate) fn set_scan_order(&mut self, rows: Vec<u32>) {
        self.scan_order = (!rows.iter().copied().eq(0..self.len() as u32)).then(|| rows.into());
    }

    /// Stable rows keep their file facts, dates, picture revision and review state.
    /// New pairs retain the old photo's date with the new listing's two sets of file facts.
    /// Every row uses the freshly packed name offsets, including newly split stems.
    pub(crate) fn keep_existing_rows(&mut self, old: &Self, files: &[RowFiles]) {
        self.picture_listing = old.picture_listing;
        self.changed_pictures.clone_from(&old.changed_pictures);
        let mut created = self.created.as_ref().map(|times| times.to_vec());
        if old.created.is_some() && created.is_none() { created = Some(vec![i64::MIN; self.len()]); }
        for (i, before) in old.rows.iter().enumerate() {
            self.copy_marks(i, old, i, None);
            if files[i] != RowFiles::Same {
                Arc::make_mut(self.changed_pictures.get_or_insert_with(Default::default))
                    .insert(i as u32, self.listing_read);
                if files[i] == RowFiles::GainedPartner {
                    // Keep the photo's acquired facts, while the packed row describes both files.
                    let row = &mut self.rows[i];
                    row.date = before.date;
                    row.bits = (row.bits & !bits::DATE_MASK) | (before.bits & bits::DATE_MASK);
                    row.sniffed = (row.sniffed & !(EST | UNSURE)) | (before.sniffed & (EST | UNSURE));
                    row.aspect = before.aspect;
                    if let Some(time) = old.created(i) {
                        let (sec, nanos) = split_time(time);
                        created.get_or_insert_with(|| vec![i64::MIN; self.rows.len()])[i] = sec;
                        self.rows[i].reserved = (self.rows[i].reserved & !1) | u8::from(sec < 0 && nanos != 0);
                    }
                }
                continue;
            }
            if let Some(times) = &mut created {
                times[i] = old.created.as_ref().map_or(i64::MIN, |time| time[i]);
            }
            let names = self.rows[i];
            self.online_only -= u32::from(names.bits & bits::SHOT_CLOUD != 0);
            self.online_only += u32::from(before.bits & bits::SHOT_CLOUD != 0);
            self.rows[i] = PhotoRow {
                off: names.off, a_len: names.a_len, b_len: names.b_len, name_len: names.name_len,
                shape: names.shape, ..*before
            };
        }
        self.created = created.map(Into::into);
    }

    pub(crate) fn copy_marks(&self, row: usize, old: &Self, old_row: usize, saved: Option<u8>) {
        let old = old.review[old_row / MARKS_PER_PAGE].get().map_or(0, |p| p[old_row % MARKS_PER_PAGE].load(Ordering::Relaxed));
        let value = if old & LOCAL_EDIT != 0 { old } else { saved.unwrap_or(old) };
        if value != 0 { self.mark_byte(row).store(value, Ordering::Relaxed); }
    }

    pub(crate) fn badge_label(&self, index: usize) -> String {
        let r = &self.rows[index];
        let sniffed = r.sniffed & 0x0f;
        let jpg = (r.shape & shape::JPG_PATH != 0).then(|| Path::new(self.segment(r.off as usize, r.a_len)));
        Shot::badge_label_for(KINDS[usize::from(r.kind)], r.shape & shape::HAS_RAW != 0,
            r.shape & shape::HAS_JPG != 0, (sniffed != 0).then(|| KINDS[usize::from(sniffed - 1)]), jpg)
    }

    /// The badge a tile SHOWS for this photo (its rating in the low three bits, 8 flag, 16 reject): a read or an edit
    /// made here, else nothing. Not the saved value: 0 also stands for a photo no read or edit has reached (R61 A1: a
    /// decision about saved marks asks the folder's editing session, `LibrarySaving::values_many`).
    pub(crate) fn marks(&self, index: usize) -> u8 {
        self.review[index / MARKS_PER_PAGE].get().map_or(0, |page| page[index % MARKS_PER_PAGE].load(Ordering::Relaxed) & BADGE_BITS)
    }

    pub(crate) fn set_marks(&self, index: usize, marks: u8) {
        // A photo view edit owns this byte, including a clear. A late peek can fill only an unedited byte.
        let page = &self.review[index / MARKS_PER_PAGE];
        if marks == 0 && page.get().is_none() { return; }
        let before = self.mark_byte(index).fetch_update(Ordering::Relaxed, Ordering::Relaxed, |old| {
            (old & LOCAL_EDIT == 0).then_some(marks & BADGE_BITS)
        });
        if let Ok(before) = before { self.changed_mark(before, marks); }
    }

    pub(crate) fn named_row(&self, name: &str) -> Option<u32> {
        let row = match &self.name_order {
            Some(order) => order[order.binary_search_by(|&row| self.name(row as usize).cmp(name)).ok()?] as usize,
            None => self.rows.binary_search_by(|row| self.name_of(row).cmp(name)).ok()?,
        };
        Some(row as u32)
    }

    /// A notification can name the picture or its orientation sidecar. Search just
    /// this stem and its split-name rows in the existing alphabetical index.
    pub(crate) fn pixel_rows(&self, path: &Path) -> Vec<u32> {
        let Some(dir) = path.parent() else { return Vec::new() };
        let sidecar = path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("xmp"));
        let mut stem = path.file_stem().unwrap_or_default();
        let mut stems = vec![stem];
        if sidecar {
            stem = Path::new(stem).file_stem().unwrap_or(stem);
            if stems[0] != stem { stems.push(stem); }
        }
        let mut rows = Vec::new();
        let ordered_row = |i| self.name_order.as_ref().map_or(i, |order| order[i] as usize);
        for stem in stems.into_iter().filter_map(OsStr::to_str) {
            let mut lo = 0;
            let mut hi = self.len();
            while lo < hi {
                let mid = lo + (hi - lo) / 2;
                if self.name(ordered_row(mid)) < stem { lo = mid + 1; } else { hi = mid; }
            }
            for index in lo..self.len() {
                let row = ordered_row(index);
                let Some(rest) = self.name(row).strip_prefix(stem) else { break };
                if !rest.is_empty() && !rest.starts_with('.') { continue; }
                let shot = self.shot(dir, row);
                if let Some(file) = shot.jpg.as_ref().filter(|_| shot.has_jpg).or(shot.raw.as_ref()) {
                    if file == path || (sidecar && falcon_decode::sidecar_path_for(file, !shot.has_jpg) == path) {
                        rows.push(row as u32);
                    }
                }
            }
        }
        rows
    }

    pub(crate) fn edit_marks(&self, name: &str, marks: u8) -> Option<u32> {
        let row = self.named_row(name)?;
        let before = self.mark_byte(row as usize).swap(LOCAL_EDIT | marks, Ordering::Relaxed);
        self.changed_mark(before, marks);
        Some(row)
    }

    fn mark_byte(&self, row: usize) -> &AtomicU8 {
        let page = self.review[row / MARKS_PER_PAGE].get_or_init(|| Box::new(std::array::from_fn(|_| AtomicU8::new(0))));
        &page[row % MARKS_PER_PAGE]
    }
}

impl FolderRecord<()> {
    /// Build on the walk worker. No thread-local folder interning or per-photo work in `adopt`.
    pub(crate) fn prepare(tags: Tags, scan: &FolderScan) -> Self { Self::from_scan((), tags, scan) }
    pub(crate) fn adopt(self, folder: FolderIx) -> FolderRecord {
        FolderRecord { folder, listing_read: self.listing_read, picture_listing: self.picture_listing, picture_files: self.picture_files, changed_pictures: self.changed_pictures, tags: self.tags, state: self.state, online_only: self.online_only, names: self.names, rows: self.rows, created: self.created, scan_order: self.scan_order, natural_order: self.natural_order, review: self.review, mark_revision: self.mark_revision, name_order: self.name_order }
    }
}

/// Aspect after the file's absolute orientation, excluding Falcon's sidecar turn (D7). HEIF's container is the fallback when EXIF is
/// absent: EXIF is an absolute orientation, not an additional turn to add to the container.
pub(crate) fn aspect_code(dims: Option<(u32, u32)>, orientation: Option<u32>, container: Option<u32>) -> u8 {
    let Some((mut w, mut h)) = dims.filter(|(w,h)| *w > 0 && *h > 0) else { return 0 };
    if falcon_decode::orientation_to_turns(orientation.or(container).unwrap_or(1)) & 1 != 0 {
        std::mem::swap(&mut w, &mut h);
    }
    // 0 is unknown; 128 is square. Endpoints saturate to the nearest representable ratio.
    (128.0 + 32.0 * (f64::from(w) / f64::from(h)).log2()).round().clamp(1.0, 255.0) as u8
}

#[cfg(test)]
pub(crate) fn aspect_ratio(code: u8) -> Option<f64> {
    (code != 0).then(|| 2f64.powf((f64::from(code) - 128.0) / 32.0))
}

/// `stem.ext`, from the two parts as the system gave them.
fn rebuilt(stem: &OsStr, ext: &OsStr) -> OsString {
    let mut name = stem.to_os_string();
    name.push(".");
    name.push(ext);
    name
}

#[cfg(test)]
thread_local! { pub(crate) static SHOT_BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::Folders;

    /// Falsifier: ignore EST in date_key; the unread estimated row then falls back to its file time.
    #[test]
    fn b4_estimate_bits_preserve_old_rows_and_every_date_state() {
        let dir = Path::new("R");
        let shot = Shot { id: 0, name: "a".into(), has_raw: false, has_jpg: true,
            jpg: Some(dir.join("a.jpg")), raw: None, kind: SrcKind::Jpeg,
            cloud_placeholder: false, sniffed: Some(SrcKind::Png) };
        let mut r = FolderRecord::from_shots((), Tags::NONE, std::slice::from_ref(&shot), |_| None);
        assert_eq!(std::mem::size_of::<PhotoRow>(), 64);
        assert_eq!(std::mem::offset_of!(PhotoRow, sniffed), 59);
        assert_eq!(r.estimate(0), None, "rows made before this step have no estimate");
        assert_eq!(r.date_key(0, 100), 100);
        r.set_estimate(0, -25, true);
        assert_eq!(r.date(0), DateSlot::Unread);
        assert_eq!(r.estimate(0), Some(-25));
        assert!(r.unsure(0));
        assert_eq!(r.date_key(0, 100), -25);
        assert_eq!(exact(&r.shot(dir, 0)), exact(&shot));
        for slot in [DateSlot::Known(40), DateSlot::KnownAbsent, DateSlot::Unavailable, DateSlot::Unread] {
            r.set_estimate(0, -25, true);
            r.set_date(0, slot);
            assert_eq!(r.estimate(0), None);
            assert!(!r.unsure(0));
            assert_eq!(r.date_key(0, 100), if slot == DateSlot::Known(40) { 40 } else { 100 });
            assert_eq!(r.shot(dir, 0).sniffed, shot.sniffed);
        }
        r.set_estimate(0, -25, false);
        assert!(!r.unsure(0));
        r.rows[0].bits |= bits::JPG_CLOUD;
        assert_eq!(r.date_key(0, 100), 100, "cloud placement uses the file time");
        r.set_date(0, DateSlot::Known(40));
        assert_eq!(r.date_key(0, 100), 40, "the stored capture date remains available to other callers");
    }


    /// Falsifier: remove the unread guard in set_estimate.
    #[test]
    fn b4_review_estimates_never_replace_read_results() {
        let shot=Shot {id:0,name:"sample".into(),has_raw:false,has_jpg:true,jpg:Some(PathBuf::from("sample.jpg")),
            raw:None,kind:SrcKind::Jpeg,cloud_placeholder:false,sniffed:None};
        let mut record=FolderRecord::from_shots((),Tags::NONE,&[shot],|_|None);
        for slot in [DateSlot::Known(123),DateSlot::KnownAbsent,DateSlot::Unavailable] {
            record.set_date(0,slot);let original=record.rows[0];
            record.set_estimate(0,456,true);
            assert_eq!(record.rows[0],original,"a read result is not an estimate candidate");
        }
        record.set_date(0,DateSlot::Unread);record.set_estimate(0,456,true);
        assert_eq!(record.estimate(0),Some(456));
    }

    fn exact(shot: &Shot) -> String {
        format!("{shot:?}")
    }

    struct Scratch(PathBuf);
    impl Scratch {
        fn new() -> Self {
            static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
            let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!("falcon_record_{}_{nonce}_{n}", std::process::id()));
            std::fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Step 4 (D4): **generated folders go to records and back to exactly today's `Shot`s**, and the
    /// listing stamps and each file's cloud bit come back exactly too: pairs, split stems, extra RAWs,
    /// misnamed files (the bytes' kind), cloud bits (Windows: files made with the OFFLINE bit), long
    /// and non-ASCII names, dotted names.
    ///
    /// FALSIFIER: drop the nanoseconds of a modified time (the stamps red), or derive the name from
    /// the stem always (a split shot's name reds).
    #[test]
    fn generated_folders_go_to_records_and_back_to_exactly_todays_shots() {
        let scratch = Scratch::new();
        let dir = &scratch.0;
        let png: &[u8] = b"\x89PNG\r\n\x1a\n0000000000000000000000000";
        let jpeg: &[u8] = b"\xff\xd8\xff\xe0000000000000000000000000000";
        let long = "L".repeat(180);
        let files: Vec<(String, &[u8])> = vec![
            ("pair.CR3".into(), b"raw"),
            ("pair.JPG".into(), jpeg),
            ("split.jpg".into(), jpeg),
            ("split.tif".into(), b"II\x2a\0\x08\0\0\0"),
            ("multi.CR3".into(), b"raw"),
            ("multi.DNG".into(), b"raw"),
            ("multi.jpg".into(), jpeg),
            ("misnamed.jpg".into(), png),
            ("misnamed.png".into(), jpeg),
            ("rawonly.NEF".into(), b"raw"),
            ("a.tif.png".into(), png),
            ("a.tif".into(), b"II\x2a\0\x08\0\0\0"),
            ("a.jpg".into(), jpeg),
            (format!("{long}.jpg"), jpeg),
            ("Ålesund café 日本 📷.JPG".into(), jpeg),
            ("Ålesund café 日本 📷.ARW".into(), b"raw"),
            ("plain.heic".into(), b"x"),
        ];
        for (name, bytes) in &files {
            std::fs::write(dir.join(name), bytes).unwrap();
        }
        #[cfg(windows)]
        {
            use std::io::Write;
            use std::os::windows::fs::OpenOptionsExt;
            for name in ["cloudpair.CR3", "cloudonly.jpg"] {
                let mut f = std::fs::OpenOptions::new().write(true).create_new(true)
                    .attributes(falcon_decode::FILE_ATTRIBUTE_OFFLINE).open(dir.join(name)).unwrap();
                f.write_all(b"x").unwrap();
            }
            std::fs::write(dir.join("cloudpair.jpg"), jpeg).unwrap();
        }
        let scan = falcon_decode::scan_folder_with_metadata(dir).unwrap();
        let expected: Vec<String> = scan.shots.iter().map(exact).collect();
        let stamps = crate::support::listing_stamps_of(&scan.metadata);
        let per_file: Vec<(bool, bool)> = scan.shots.iter().map(|s| {
            let cloud = |p: &Option<PathBuf>| p.as_ref().and_then(|p| scan.metadata.get(p)).is_some_and(|m| FileFacts::of(m).cloud);
            (cloud(&s.jpg), cloud(&s.raw))
        }).collect();
        assert!(scan.shots.iter().any(|s| s.sniffed.is_some()), "a misnamed file is in the folder");
        assert!(scan.shots.iter().any(|s| s.name.ends_with(".tif")), "a split stem is in the folder");
        #[cfg(windows)]
        assert_eq!(scan.shots.iter().filter(|s| s.cloud_placeholder).count(), 2, "both cloud photos");
        let count = scan.shots.len();

        let folder = Folders::new().intern("a folder");
        let record = FolderRecord::from_scan(folder, Tags::HIDDEN, &scan);
        assert_eq!(record.len(), count);
        let back: Vec<String> = record.shots(dir).iter().map(exact).collect();
        assert_eq!(back, expected, "every Shot exactly");
        let mut a: Vec<_> = record.stamps(dir);
        let mut b: Vec<_> = stamps.into_iter().collect();
        a.sort();
        b.sort();
        assert_eq!(a, b, "every listing stamp exactly");
        assert_eq!((0..count).map(|i| record.file_cloud(i)).collect::<Vec<_>>(), per_file, "each file's own cloud bit");
        #[cfg(windows)]
        assert_eq!(record.online_only, 2);
        assert_eq!((record.folder, record.tags, record.state), (folder, Tags::HIDDEN, FolderState::Complete));
    }

    /// Step 4 (D4): **rows the scan can make only on some systems round-trip too**: a file name that is
    /// not Unicode (Windows allows an unpaired surrogate), a shot with no files, odd times (before
    /// 1970, at a whole second, the furthest a 100 ns clock goes), a file with no modified time.
    ///
    /// FALSIFIER: keep names with `to_string_lossy` (the unpaired surrogate reds), keep a second name
    /// as its extension without checking that it shares the first's stem (the pair of two stems reds),
    /// or split a time before 1970 without borrowing a second (its row reds).
    #[test]
    fn unusual_names_and_times_round_trip() {
        let dir = PathBuf::from("X");
        #[cfg(windows)]
        let odd: OsString = {
            use std::os::windows::ffi::OsStringExt;
            OsString::from_wide(&[0xD800, b'a' as u16, b'.' as u16, b'j' as u16, b'p' as u16, b'g' as u16])
        };
        #[cfg(unix)]
        let odd: OsString = {
            use std::os::unix::ffi::OsStringExt;
            OsString::from_vec(vec![0xff, b'a', b'.', b'j', b'p', b'g'])
        };
        let shot = |name: &str, jpg: Option<PathBuf>, raw: Option<PathBuf>| Shot {
            id: 0, name: name.into(), has_raw: raw.is_some(), has_jpg: jpg.is_some(), raw, jpg,
            kind: SrcKind::Jpeg, cloud_placeholder: false, sniffed: None,
        };
        let shots = vec![
            shot("", Some(dir.join(&odd)), None),
            shot(" (2)", Some(dir.join(&odd)), Some(dir.join("other.CR3"))),
            shot("nothing", None, None),
            Shot { kind: SrcKind::Unsupported, sniffed: Some(SrcKind::Heic), cloud_placeholder: true, ..shot("x", Some(dir.join("x.jpg")), None) },
        ];
        let times = [
            UNIX_EPOCH - Duration::new(5, 300),
            UNIX_EPOCH - Duration::from_secs(7),
            UNIX_EPOCH + Duration::new(1_700_000_000, 123_456_700),
            UNIX_EPOCH,
        ];
        let facts = |p: &Path| -> Option<FileFacts> {
            let i = p.file_name()?.len() % times.len();
            Some(FileFacts { len: 9_876_543_210, modified: (p.extension()? != "CR3").then_some(times[i]), cloud: i == 1, hidden_system: false })
        };
        let record = FolderRecord::from_shots(Folders::new().intern("x"), Tags::NONE, &shots, facts);
        for (i, s) in shots.iter().enumerate() {
            let back = record.shot(&dir, i);
            assert_eq!(record.name(i), back.name);
            assert_eq!(exact(&back), exact(&Shot { id: i, ..s.clone() }), "row {i}");
        }
        for (path, (len, t)) in record.stamps(&dir) {
            let f = facts(&path).unwrap();
            assert_eq!((len, Some(t)), (f.len, f.modified), "a stamp exactly");
        }
        assert!(record.stamps(&dir).iter().all(|(p, _)| p.extension() != Some(OsStr::new("CR3"))), "no modified time, no stamp");
        for t in times {
            let (s, n) = split_time(t);
            assert_eq!(join_time(s, n), t);
            assert!(n < 1_000_000_000);
        }
    }

    /// Step 4 (D4): **bytes per photo under a stated bound at 300,000 synthetic rows**: one row is 64
    /// bytes, and with typical camera names the whole record is under 80 bytes a photo (today's shapes:
    /// about 376 + 600).
    ///
    /// FALSIFIER: keep the second name whole (no shared stem: the bound reds), or widen a field so the
    /// row passes 64 bytes (the size row reds).
    #[test]
    fn bytes_per_photo_stay_under_the_bound_at_300000() {
        assert_eq!(std::mem::size_of::<PhotoRow>(), 64, "one row is 64 bytes");
        let mut folders = Folders::new();
        let mut total = 0usize;
        let mut photos = 0usize;
        let t = UNIX_EPOCH + Duration::new(1_700_000_000, 5_000_000);
        let facts = |_: &Path| Some(FileFacts { len: 24_000_000, modified: Some(t), cloud: false, hidden_system: false });
        for f in 0..1_000 {
            let dir = PathBuf::from(format!("D{f}"));
            let shots: Vec<Shot> = (0..300)
                .map(|i| {
                    let name = format!("IMG_{:04}", f * 300 + i);
                    let pair = i % 2 == 0;
                    Shot {
                        id: i, name: name.clone(), has_raw: pair, has_jpg: true,
                        raw: pair.then(|| dir.join(format!("{name}.CR3"))), jpg: Some(dir.join(format!("{name}.JPG"))),
                        kind: SrcKind::Jpeg, cloud_placeholder: false, sniffed: None,
                    }
                })
                .collect();
            let record = FolderRecord::from_shots(folders.intern(&format!("D{f}")), Tags::NONE, &shots, facts);
            if f == 0 {
                for (i, s) in shots.iter().enumerate() {
                    assert_eq!(exact(&record.shot(&dir, i)), exact(s));
                }
            }
            if f == 0 {
                let created = UNIX_EPOCH + Duration::from_secs(100);
                let distinct = FolderRecord::from_listing(record.folder, Tags::NONE, &shots, |p|
                    facts(p).map(|f| (f,Some(created))));
                assert_eq!(distinct.bytes() - record.bytes(), 8 * record.len());
                assert_eq!(distinct.created(0),Some(created));
            }
            total += record.bytes();
            photos += record.len();
        }
        assert_eq!(photos, 300_000);
        let per_photo = total as f64 / photos as f64;
        println!("compact record: {per_photo:.1} bytes a photo over {photos} photos ({:.1} MB)", total as f64 / 1e6);
        assert!(per_photo < 80.0, "{per_photo:.1} bytes a photo");
    }

    /// Step 4 (D4): **a folder's tags and state survive**, the date slot holds each of its states, and
    /// the marks byte is the roll's.
    ///
    /// FALSIFIER: let `set_date` keep the old state bits (the second write reads back the first), or
    /// let the date share bits with the cloud flags (the cloud row reds after a write).
    #[test]
    fn tags_state_dates_and_marks_survive() {
        let mut folders = Folders::new();
        for state in [FolderState::InProgress, FolderState::InTheCloud, FolderState::NotLookedInto, FolderState::NotAnswering,
            FolderState::Failed(std::io::ErrorKind::PermissionDenied), FolderState::Passed(DirKind::Link)] {
            let r = FolderRecord::empty(folders.intern("f"), Tags::SYSTEM.with(Tags::HELPER), state);
            assert_eq!((r.state, r.tags, r.len()), (state, Tags::SYSTEM.with(Tags::HELPER), 0));
        }
        let dir = PathBuf::from("D");
        let shot = Shot { id: 0, name: "a".into(), has_raw: true, has_jpg: true, raw: Some(dir.join("a.CR3")), jpg: Some(dir.join("a.jpg")),
            kind: SrcKind::Jpeg, cloud_placeholder: true, sniffed: None };
        let mut r = FolderRecord::from_shots(folders.intern("D"), Tags::NONE, &[shot], |p| {
            Some(FileFacts { len: 1, modified: None, cloud: p.extension() == Some(OsStr::new("CR3")), hidden_system: false })
        });
        assert_eq!(r.date(0), DateSlot::Unread, "a new row's date is unread");
        // Before 1970 the key is negative: the slot keeps its sign.
        for slot in [DateSlot::Known(1_722_470_398), DateSlot::KnownAbsent, DateSlot::Unavailable, DateSlot::Unread,
            DateSlot::Known(-86_400 * 365), DateSlot::Known(i64::MIN), DateSlot::Known(i64::MAX)] {
            r.set_date(0, slot);
            assert_eq!(r.date(0), slot);
            assert_eq!(r.file_cloud(0), (false, true), "the cloud bits are untouched by a date");
            assert!(r.shot(&dir, 0).cloud_placeholder);
        }
        r.set_marks(0, 0b101);
        assert_eq!(r.marks(0), 0b101);
    }

    /// Ruling 2 of `PLAN-B2` section 11: **the slot holds exactly today's sort key for the reader's
    /// text** (`support::exif_datetime_epoch`), whatever form the text has; a text the key refuses,
    /// and no text, are known absent. Through the record, so the row's bytes keep the key exactly.
    ///
    /// FALSIFIER: give the slot a parser of its own that takes only the standard's 19-character form
    /// (the dashed and the date-only rows red), or store a refused text as Unavailable (the refused
    /// rows red).
    #[test]
    fn the_date_slot_holds_exactly_todays_sort_key() {
        let dir = PathBuf::from("D");
        let shot = Shot { id: 0, name: "a".into(), has_raw: false, has_jpg: true, raw: None, jpg: Some(dir.join("a.jpg")),
            kind: SrcKind::Jpeg, cloud_placeholder: false, sniffed: None };
        let mut r = FolderRecord::from_shots(Folders::new().intern("D"), Tags::NONE, &[shot], |_| None);
        for text in ["2024:07:31 23:59:58", "2025-02-23 00:00:00", "2025:02:22", "1969:12:31 23:59:59", "2016:12:31 23:59:60",
            "2024:07:31 23:59:58.5", "  2024:07:31 23:59:58  "] {
            let key = crate::support::exif_datetime_epoch(text).unwrap_or_else(|| panic!("today's sort takes {text:?}"));
            r.set_date(0, date_slot_for(Some(text)));
            assert_eq!(r.date(0), DateSlot::Known(key), "{text:?}: exactly the sort's key");
        }
        for refused in ["0000:00:00 00:00:00", "    :  :     :  :  ", "2025:13:01 00:00:00", "2024:01:01 24:00:00", "not a date", ""] {
            assert_eq!(crate::support::exif_datetime_epoch(refused), None, "today's sort refuses {refused:?}");
            r.set_date(0, date_slot_for(Some(refused)));
            assert_eq!(r.date(0), DateSlot::KnownAbsent, "{refused:?}");
        }
        r.set_date(0, date_slot_for(None));
        assert_eq!(r.date(0), DateSlot::KnownAbsent, "no date in the file");
    }

    /// Falsifiers: discard the aspect/hidden bit; add HEIF's two absolute turns; copy rows in adopt.
    #[test]
    fn b3_record_shape_hidden_and_constant_adoption() {
        assert_eq!(std::mem::size_of::<PhotoRow>(), 64);
        assert_eq!(std::mem::offset_of!(PhotoRow, aspect), 63);
        let old = PhotoRow::default(); // the former reserved bytes were zero
        assert_eq!(old.aspect, 0);
        assert_eq!(old.bits & bits::HIDDEN_SYSTEM, 0);
        let shot = Shot { id: 0, name: "picture".into(), has_raw: false, has_jpg: true,
            jpg: Some(Path::new("R").join("picture.jpg")), raw: None, kind: SrcKind::Jpeg,
            cloud_placeholder: false, sniffed: Some(SrcKind::Png) };
        let mut prepared = FolderRecord::from_shots((), Tags::NONE, std::slice::from_ref(&shot), |_| Some(FileFacts {
            len: 12, modified: None, cloud: false, hidden_system: true }));
        assert!(prepared.hidden_system(0));
        prepared.set_date(0, DateSlot::Known(123));
        assert!(prepared.hidden_system(0), "date bits preserve hidden status");
        prepared.set_marks(0, 5 | 8);
        prepared.set_aspect(0, aspect_code(Some((6000,4000)), Some(6), None));
        prepared.rows[0].sniffed |= 0xf0; // future date bits must not change today's Shot
        let (rows,names) = (prepared.rows.as_ptr(), prepared.names.as_ptr());
        let record = prepared.adopt(Folders::new().intern("R"));
        assert_eq!(rows, record.rows.as_ptr());
        assert_eq!(names, record.names.as_ptr());
        assert_eq!(record.marks(0),13);
        assert_eq!(record.date(0),DateSlot::Known(123));
        assert_eq!(record.aspect(0),109);
        assert_eq!(exact(&record.shot(Path::new("R"),0)),exact(&shot));
        assert_eq!(aspect_code(None,Some(6),None),0);
        for o in 1..=8 {
            let want = if [5,6,7,8].contains(&o) { 109 } else { 147 };
            assert_eq!(aspect_code(Some((6000,4000)),Some(o),None),want);
            assert_eq!(aspect_code(Some((6000,4000)),Some(o),Some(6)),want,"EXIF absolute, not added");
        }
        assert_eq!(aspect_code(Some((6000,4000)),None,Some(6)),109);
        assert_eq!(aspect_code(Some((6000,4000)),Some(1),Some(6)),147);
        assert!(aspect_ratio(147).unwrap() / 1.5 - 1.0 < 0.012);
    }

}
