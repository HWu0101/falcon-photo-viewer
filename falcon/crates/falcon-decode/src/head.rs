//! Bounded, read-only metadata for the Library and its shared photo-view thumbnails.
//!
//! One 64 KiB head, then positioned reads only. JPEG and TIFF (including BigTIFF and DNG) have their
//! own bounded readers here, as do CR3 and RAF; HEIF, PNG and WebP go through the date read's own
//! path on the same head. In the file door, rawler (which maps the whole file) is a fallback only:
//! asked for a RAW's date when no date was found, and for a CR3's or RAF's turn when its bounded
//! reader found none. Offsets are always in the original file. The caller owns opening/cloud policy:
//! [`read_head_facts`] accepts an already-open reader, never a path; [`read_file_facts`] opens one
//! file the caller has already let through its cloud gate. Limits are work limits, not format
//! claims: exhausting one means Unread, never KnownAbsent.
//!
//! **A date is the same date.** Wherever today's `read_date_taken_with` finds a date, the door
//! returns the identical text: HEIF, PNG and WebP use its very path; JPEG and TIFF use the bounded
//! readers (which use its text conversion), and when those cannot tell (`Unread`) the file door
//! [`read_file_facts`] asks today's parse (`date_exif_from`) once more; a RAW still undated asks
//! rawler, as today does. [`read_head_facts`] itself keeps the bounded readers' budget.
//!
//! Read bound per kind (the counting rows in `door_tests` hold them):
//!
//! | Kind | Reads |
//! | --- | --- |
//! | JPEG, TIFF, DNG | the bounded readers: at most 512 KiB and 128 read calls (a cut EXIF block up to 3 calls, a distant TIFF date 4); when they say Unread, [`read_file_facts`] runs today's date read once more (its head, plus one read to a cut segment's end) |
//! | HEIF | the head; at most one read to `meta`'s end (at most 1 MiB); one read per Exif item extent not in hand (at most 256 KiB in all) |
//! | PNG, WebP | the head only |
//! | CR3, RAF | bounded readers: at most 512 KiB and 128 calls including the head; CR3 walks at most 256 box headers; RAF shares the budget with its JPEG substream. A dated CR3 or RAF with a turn costs nothing more; [`read_file_facts`] asks rawler (a whole-file mapping) only for a date not found (the row below) or a turn not found (`raw_orientation`) |
//! | any RAW with no date found (Unread or KnownAbsent) | rawler's whole-file date read, as today's sort does |
//! | anything else | the head; in [`read_file_facts`], today's date read once more when Unread |

use std::io::{Read, Seek, SeekFrom};
use std::ops::Range;
use crate::jpeg_input::{self, Allocation::Metadata, Version};

#[cfg(test)]
mod door_tests;
mod cr3;
mod jpeg;
mod raf;
#[cfg(test)]
mod raw_tests;
#[cfg(test)]
mod tests;
pub(crate) mod tiff;

pub const HEAD_CAP: usize = super::DATE_HEAD_CAP as usize;
/// Total requested I/O including the head, independent of the file's length.
pub const READ_BYTE_CAP: usize = 512 * 1024;
/// Physical Read calls, including short reads and Interrupted retries.
pub const READ_CALL_CAP: usize = 128;
pub const EMBEDDED_CAP: usize = 16;
pub const TEXT_CAP: usize = 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DateState {
    Known(String),
    KnownAbsent,
    /// Unsupported, malformed, truncated, or beyond the work limits. Not proof of no date.
    Unread,
    /// A read or seek failed. The caller may try again later.
    Unavailable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmbeddedKind {
    ExifThumbnail,
    MpfImage,
    TiffPreview,
    Cr3Thumbnail,
    Cr3Preview,
    RafPreview,
}

/// RAW byte classification is separate from `SrcKind`, the existing finished-image dispatch key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RawKind {
    Cr3,
    Raf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmbeddedImage {
    pub what: EmbeddedKind,
    pub range: Range<u64>,
    /// Stored pixels, before orientation; None if the bounded header did not reach a SOF.
    pub dims: Option<(u32, u32)>,
}

/// Small facts needed only to trust a finished file's independent thumbnail. A bit indexes
/// the original range list, before candidates are sorted for decoding.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PreviewFacts {
    /// Validated TIFF levels, smallest first. Shared across Library and photo worker requests.
    pub(crate) levels: Option<std::sync::Arc<[tiff::Level]>>,
    /// Stored dimensions of the main image, before orientation, from the JPEG's own
    /// frame header or the TIFF's primary, unreduced image directory.
    pub main_dims: Option<(u32, u32)>,
    /// A flat BigTIFF can supply sample rows without supplying a Library fit or a queue price.
    pub(crate) flat_tiff_dims: Option<(u32, u32)>,
    pub(crate) adam7: bool,
    pub(crate) layout: crate::admission::Layout,
    /// Photo view only. Never put this choice into the Library's candidate order.
    pub(crate) camera: Option<crate::raw_preview::Place>,
    pub(crate) parent_gamut: Option<falcon_color::Gamut>,
    pub(crate) colour_unread: bool,
    /// Date readers can use partial facts. Pixel readers must defer and ask for a fresh header.
    pub out_of_memory: bool,
    pub(crate) modified: Option<u64>,
    pub(crate) declined: u16,
}

impl PreviewFacts {
    pub(crate) fn sampling_dims(&self) -> Option<(u32, u32)> {
        self.main_dims.or(self.flat_tiff_dims)
    }

    pub fn check_room(&self) -> super::Result<()> {
        if self.out_of_memory { return Err(crate::decode::DecodeError::Oom.into()); }
        Ok(())
    }
}

fn timestamp(bytes: &[u8]) -> Option<u64> {
    let d = exif::DateTime::from_ascii(bytes).ok()?;
    if d.year == 0 || !(1..=12).contains(&d.month) || !(1..=31).contains(&d.day)
        || d.hour > 23 || d.minute > 59 || d.second > 60 { return None; }
    Some([d.month, d.day, d.hour, d.minute, d.second].into_iter()
        .fold(u64::from(d.year), |n, v| n * 100 + u64::from(v)))
}

pub(crate) fn modified(e: &exif::Exif, group: exif::In) -> Option<u64> {
    match &e.get_field(exif::Tag::DateTime, group)?.value {
        exif::Value::Ascii(parts) => timestamp(parts.first()?),
        _ => None,
    }
}

pub(crate) fn older(preview: Option<u64>, master: Option<u64>) -> bool {
    preview.zip(master).is_some_and(|(p, m)| p < m)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeadFacts {
    pub date: DateState,
    pub orientation: Option<u32>,
    pub stored_dims: Option<(u32, u32)>,
    pub software: Option<String>,
    pub embedded: Vec<EmbeddedImage>,
    pub preview: PreviewFacts,
    /// Byte classification, not a filename guess. TIFF includes TIFF-based RAW formats.
    pub kind_by_bytes: Option<super::SrcKind>,
    /// Recognised RAW container, without adding RAW variants to the viewer's decoder dispatch.
    pub raw_kind_by_bytes: Option<RawKind>,
    /// HEIF only: the primary item's own turn (`irot`, `imir`) as an EXIF orientation (1 to 8). It is
    /// the container's transform, which a Windows codec applies while decoding; `orientation` stays
    /// the file's EXIF tag, as for every other kind. `None` elsewhere, or with no association.
    pub container_turn: Option<u32>,
}

impl Default for HeadFacts {
    fn default() -> Self {
        Self {
            date: DateState::Unread,
            orientation: None,
            stored_dims: None,
            software: None,
            embedded: Vec::new(),
            preview: PreviewFacts::default(),
            kind_by_bytes: None,
            raw_kind_by_bytes: None,
            container_turn: None,
        }
    }
}

/// Reads from file offset zero regardless of the reader's initial position. Does not decode,
/// write, log, or change any application state. `file_len` must be the opened file's length.
pub fn read_head_facts<R: Read + Seek>(r: &mut R, file_len: u64) -> HeadFacts {
    read_with_head(r, file_len).0
}

/// [`read_head_facts`], and the file's first bytes (up to 32) for the caller's own checks.
fn read_with_head<R: Read + Seek>(r: &mut R, file_len: u64) -> (HeadFacts, Vec<u8>) {
    let mut input = Input::new(r, file_len);
    let mut facts = HeadFacts {
        kind_by_bytes: super::sniff_kind(&input.head),
        ..HeadFacts::default()
    };
    if tiff::Order::header(&input.head).is_some() {
        // Some TIFF-based RAWs replace the TIFF magic (as raw_exif_from_bytes already handles).
        facts.kind_by_bytes = Some(super::SrcKind::Tiff);
    }
    facts.raw_kind_by_bytes = if cr3::recognises(&input.head) {
        Some(RawKind::Cr3)
    } else if input.head.starts_with(b"FUJIFILMCCD-RAW") {
        Some(RawKind::Raf)
    } else {
        None
    };
    facts.preview.adam7 = facts.kind_by_bytes == Some(super::SrcKind::Png) && input.head.get(28) == Some(&1);
    if let Some(layout) = facts.kind_by_bytes.and_then(|kind| super::still_rows::layout(kind, &input.head)) {
        facts.preview.layout = layout;
    }
    let inspected = match (facts.raw_kind_by_bytes, facts.kind_by_bytes) {
        (Some(RawKind::Cr3), _) => cr3::read(&mut input, &mut facts),
        (Some(RawKind::Raf), _) => raf::read(&mut input, &mut facts),
        (_, Some(super::SrcKind::Jpeg)) => jpeg::read(&mut input, &mut facts),
        (_, Some(super::SrcKind::Tiff)) => tiff::read(&mut input, &mut facts),
        (_, Some(super::SrcKind::Heic)) => heif(&mut input, &mut facts),
        (_, Some(super::SrcKind::Png | super::SrcKind::Webp)) => container(&mut input, &mut facts),
        _ => false,
    };
    facts.preview.out_of_memory = input.out_of_memory;
    if !matches!(facts.date, DateState::Known(_)) {
        facts.date = if input.failed {
            DateState::Unavailable
        } else if inspected && !input.incomplete {
            DateState::KnownAbsent
        } else {
            DateState::Unread
        };
    }
    let first = input.head[..input.head.len().min(super::SNIFF_HEAD_BYTES)].to_vec();
    (facts, first)
}

/// A camera read shares the Library walkers, but skips date, colour, pyramid and
/// candidate payload probes. A partial list is never enough to decide the winner.
pub(crate) fn camera<R: Read + Seek>(r: &mut R, len: u64) -> crate::Result<Option<EmbeddedImage>> {
    let mut input = Input::with_cap(r, len, 8);
    input.ranges_only = true;
    let mut facts = HeadFacts::default();
    let need = match input.head.get(..4) {
        Some(b"II+\0" | b"MM\0+") => 16,
        Some(b"FUJI") => 15,
        _ if input.head.get(4..8) == Some(b"ftyp") => if input.head[..4] == 1u32.to_be_bytes() { 20 } else { 12 },
        _ => 8,
    };
    if need > 8 {
        if let Some(tail) = input.disk(8, need - 8) {
            input.head.extend(tail);
        }
    }
    if cr3::recognises(&input.head) {
        cr3::read(&mut input, &mut facts);
    } else if input.head.starts_with(b"FUJIFILMCCD-RAW") {
        raf::read(&mut input, &mut facts);
    } else {
        tiff::read(&mut input, &mut facts);
    }
    input.check_room()?;
    if input.failed || input.incomplete || facts.embedded.is_empty() {
        return Ok(None);
    }
    let images = &mut facts.embedded;
    images.sort_unstable_by_key(|p| p.range.start);
    if images.len() > 1 && (images.iter().any(|p| p.dims.is_none())
        || images.windows(2).any(|pair| pair[0].range.end > pair[1].range.start)) {
        return Ok(None);
    }
    // The first physical occurrence wins equal areas, even for reversed SubIFDs.
    Ok(facts.embedded.into_iter().min_by_key(|p| {
        let (w, h) = p.dims.unwrap_or_default();
        (p.range.start >= crate::raw_preview::LEGACY_END, std::cmp::Reverse(u64::from(w) * u64::from(h)))
    }))
}

/// Today's date from a parsed EXIF block: exactly `read_date_taken_with`'s `date_of`.
fn todays_date(e: &exif::Exif) -> Option<String> {
    e.get_field(exif::Tag::DateTimeOriginal, exif::In::PRIMARY)
        .and_then(super::exif_string)
        .filter(|s| !s.is_empty())
}

/// Date, EXIF orientation and Software from a parsed EXIF block, as the JPEG reader takes them.
fn from_exif(e: &exif::Exif, facts: &mut HeadFacts) {
    if let Some(date) = todays_date(e) {
        facts.date = DateState::Known(date);
    }
    facts.orientation = e
        .get_field(exif::Tag::Orientation, exif::In::PRIMARY)
        .and_then(|f| f.value.get_uint(0))
        .filter(|o| (1..=8).contains(o));
    facts.software = e.get_field(exif::Tag::Software, exif::In::PRIMARY).and_then(|f| match &f.value {
        exif::Value::Ascii(parts) if parts.iter().map(Vec::len).sum::<usize>() <= TEXT_CAP => super::exif_string(f),
        _ => None,
    });
}

/// HEIF: the date read's own path (the file's index to its Exif item, `meta` read to its end when
/// it runs past the head, else the head as a container), then the primary item's turn and stored
/// size from the same bytes. A whole Exif item found through the index is a completed inspection.
/// These reads go straight to the reader (today's functions), not through `Input`'s counters; their
/// bound is the date read's own (see the module's table).
fn heif<R: Read + Seek>(input: &mut Input<R>, facts: &mut HeadFacts) -> bool {
    let mut held = input.head.clone();
    let indexed = super::heif_exif_by_index(&mut *input.r, &mut held, input.len);
    let found = indexed.is_some();
    if let Some(e) = indexed.or_else(|| super::exif_from_bytes(&held)) {
        from_exif(&e, facts);
    }
    facts.container_turn = super::heif_grid::primary_orientation_from_bytes(&held);
    facts.stored_dims = super::heif_grid::heif_primary_ispe_from_bytes(&held);
    found
}

/// PNG and WebP: the head as a container, exactly today's parse. An EXIF block found there is a
/// completed inspection; none found may mean one past the head, so that is Unread.
fn container<R: Read + Seek>(input: &mut Input<R>, facts: &mut HeadFacts) -> bool {
    match super::exif_from_bytes(&input.head) {
        Some(e) => {
            from_exif(&e, facts);
            true
        }
        None => false,
    }
}

/// Which file of a photo is read: its finished file, or its RAW.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileRole {
    Finished,
    Raw,
}

/// The door for one file on disk: open it, [`read_head_facts`] on it, then what only a path can
/// give. The caller has already asked its cloud gates about this file: nothing here asks again.
///
/// - A finished file's first bytes feed the session's learned-kinds table, as every check of a
///   file's bytes does (the same rule as the open's, with no line written).
/// - A RAW: rawler is a fallback only (the RAW block below). Whenever no date was found (the bounded
///   readers and today's head parse could not tell, or found none), rawler's date is asked, as
///   `read_date_taken_with`'s last step is; a CR3 or RAF whose bounded reader found no turn takes
///   today's turn (`raw_orientation`).
///
/// A file that cannot be opened or measured is `Unavailable` (the caller may try again later).
pub fn read_file_facts(path: &std::path::Path, role: FileRole) -> HeadFacts {
    read_file_facts_with(path, role, super::rawler_date_taken, super::raw_orientation)
}

/// Read the same facts/fallbacks while retaining the caller's already-open picture handle.
/// The caller must check the picture's cloud state before opening or passing it here.
pub fn read_open_file_facts(path: &std::path::Path, role: FileRole, file: &mut std::fs::File) -> HeadFacts {
    read_open_file_facts_with(path, role, file, super::rawler_date_taken, super::raw_orientation)
}

/// Facts and the contiguous bytes read from the start of the selected picture. The prefix
/// stays with the caller's open handle so a rejected JPEG preview need not reopen the source.
pub struct FinishedPreviewHead {
    pub facts: HeadFacts,
    pub(super) prefix: Vec<u8>,
    pub(super) version: Version,
}

impl FinishedPreviewHead {
    /// After declining the preview, reuse this probe's bytes on the same handle. The caller can
    /// also use the file's orientation when it has established that no sidecar can override it.
    pub fn original_jpeg_thumb(self, shot: &super::Shot, file: &mut std::fs::File, pixels: u32,
        trust_file_orientation: bool) -> super::Result<Option<(super::roll_thumb::Frame, Option<u32>)>> {
        self.original_jpeg_thumb_for(shot, file, pixels, trust_file_orientation, super::roll_thumb::ThumbnailReader::current())
    }

    pub fn original_jpeg_thumb_for(self, shot: &super::Shot, file: &mut std::fs::File, pixels: u32,
        trust_file_orientation: bool, reader: super::roll_thumb::ThumbnailReader)
        -> super::Result<Option<(super::roll_thumb::Frame, Option<u32>)>> {
        if self.facts.kind_by_bytes != Some(super::SrcKind::Jpeg) { return Ok(None); }
        super::original_finished_jpeg_thumb(shot, file, self.prefix, self.version, pixels, trust_file_orientation, reader.compact, None)
    }

    /// A single output can use compact main coefficients only after the ordinary shared
    /// selector has checked all trusted candidates on this same file.
    pub(super) fn single_covering_jpeg(self, shot: &super::Shot, file: &mut std::fs::File,
        pixels: u32) -> super::Result<Option<super::roll_thumb::Frame>> {
        self.version.check(file)?;
        if let Some(frame) = super::roll_thumb::try_shared_preview(file, &self.facts, pixels, None)? {
            self.version.check(file)?;
            return Ok(Some(frame));
        }
        Ok(super::original_finished_jpeg_thumb(shot, file, self.prefix, self.version, pixels,
            false, true, None)?.map(|(frame, _)| frame))
    }

}

/// Discover only the finished JPEG/TIFF thumbnail ranges. For a name suggesting a different codec,
/// sniff the first 32 bytes before spending a full header read. The caller has admitted this local
/// picture and keeps the same open file. Date and RAW fallbacks are unnecessary.
pub fn finished_preview_head(shot: &super::Shot, file: &mut std::fs::File) -> Option<FinishedPreviewHead> {
    try_finished_preview_head(shot, file).ok().flatten()
}

/// A decode must distinguish a missing thumbnail from memory pressure while inspecting it.
pub fn try_finished_preview_head(shot: &super::Shot, file: &mut std::fs::File)
    -> super::Result<Option<FinishedPreviewHead>> {
    use super::SrcKind::{Jpeg, Tiff};
    let Some(path) = shot.jpg.as_deref().filter(|_| shot.has_jpg) else { return Ok(None); };
    let Ok(version) = Version::of(file) else { return Ok(None); };
    let len = version.len;
    let expected = matches!(shot.sniffed.unwrap_or(shot.kind), Jpeg | Tiff);
    let size = if expected { HEAD_CAP } else { super::SNIFF_HEAD_BYTES };
    let mut input = Input::with_cap(file, len, size);
    input.check_room()?;
    let Some(kind @ (Jpeg | Tiff)) = super::sniff_kind(&input.head) else { return Ok(None); };
    learn_kind(path, &input.head[..input.head.len().min(super::SNIFF_HEAD_BYTES)]);
    let full = len.min(HEAD_CAP as u64) as usize;
    if input.head.len() < full {
        let held = input.head.len();
        let tail = input.disk(held as u64, full - held);
        input.check_room()?;
        let Some(tail) = tail else { return Ok(None); };
        jpeg_input::reserve(&mut input.head, tail.len(), Metadata)?;
        input.head.extend(tail);
    }
    let mut facts = HeadFacts { kind_by_bytes: Some(kind), ..Default::default() };
    if kind == Jpeg { jpeg::try_read(&mut input, &mut facts)?; }
    else { tiff::read(&mut input, &mut facts); }
    input.check_room()?;
    version.check(input.r)?;
    Ok(Some(FinishedPreviewHead { facts, prefix: input.head, version }))
}

pub fn finished_preview_facts(shot: &super::Shot, file: &mut std::fs::File) -> Option<HeadFacts> {
    finished_preview_head(shot, file).map(|head| head.facts)
}

/// [`read_file_facts`] with rawler's two steps handed in (the date, and the turn `raw_orientation`
/// reads), so a row can count their calls without a real camera file.
fn read_file_facts_with(
    path: &std::path::Path,
    role: FileRole,
    rawler_date: impl Fn(&std::path::Path) -> Option<String>,
    rawler_turn: impl Fn(&std::path::Path) -> Option<u32>,
) -> HeadFacts {
    let Ok(mut file) = std::fs::File::open(path) else {
        return HeadFacts { date: DateState::Unavailable, ..HeadFacts::default() };
    };
    read_open_file_facts_with(path, role, &mut file, rawler_date, rawler_turn)
}

fn read_open_file_facts_with(
    path: &std::path::Path,
    role: FileRole,
    file: &mut std::fs::File,
    rawler_date: impl Fn(&std::path::Path) -> Option<String>,
    rawler_turn: impl Fn(&std::path::Path) -> Option<u32>,
) -> HeadFacts {
    let Ok(len) = file.metadata().map(|m| m.len()) else {
        return HeadFacts { date: DateState::Unavailable, ..HeadFacts::default() };
    };
    let (mut facts, first) = read_with_head(file, len);
    // A date is the same date: where a bounded reader could not tell, today's parse is asked once
    // more (HEIF, PNG and WebP already went through it). Here, not in `read_head_facts`, whose own
    // budget is the bounded readers' (an Unread costs what it cost).
    let todays_path = matches!(facts.kind_by_bytes, Some(super::SrcKind::Heic | super::SrcKind::Png | super::SrcKind::Webp));
    if facts.date == DateState::Unread && !todays_path && file.seek(SeekFrom::Start(0)).is_ok() {
        if let Some(date) = super::date_exif_from(file, len).as_ref().and_then(todays_date) {
            facts.date = DateState::Known(date);
        }
    }
    match role {
        FileRole::Finished => learn_kind(path, &first),
        FileRole::Raw => {
            // ── The RAW fallbacks: rawler, only for what no bounded reader found ──
            // CR3 and RAF have their own bounded readers (`cr3`, `raf`), which give the date and the
            // turn from the head and a few positioned reads; for a dated CR3 or RAF with a turn,
            // rawler is never asked. rawler maps the whole file, so it is asked only where a gap
            // would otherwise make the answer differ from today's readers':
            // - no date found (Unread or KnownAbsent), any RAW: rawler's date, as today's last step
            //   (`read_date_taken_with`) asks rawler whenever its direct parse found none;
            // - a CR3 or RAF (by its bytes) with no turn found: today's turn for them,
            //   `raw_orientation`.
            if matches!(facts.date, DateState::Unread | DateState::KnownAbsent) {
                if let Some(date) = rawler_date(path) {
                    facts.date = DateState::Known(date);
                }
            }
            if matches!(facts.raw_kind_by_bytes, Some(RawKind::Cr3 | RawKind::Raf)) && facts.orientation.is_none() {
                facts.orientation = rawler_turn(path);
            }
            // ── end of the RAW fallbacks ──
        }
    }
    facts
}

/// The learned-kinds table, fed as `shot_by_bytes` feeds it for a finished file: what the name says,
/// what the bytes say, and the stamp the scan's rules make of the two.
fn learn_kind(path: &std::path::Path, first: &[u8]) {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    let Some(name_kind) = super::finished_name_kind(&ext, super::heic_scan_kind_here) else { return };
    if first.is_empty() {
        return;
    }
    let head = first.to_vec();
    let (stamped, sniffed) = super::scan_classify(name_kind, false, || Some(head), super::heic_scan_kind_here);
    super::remember_bytes(path, stamped, sniffed);
}

struct Input<'a, R> {
    r: &'a mut R,
    // The camera view ranks directory entries without touching losing JPEGs.
    ranges_only: bool,
    // Only RAF's bounded JPEG view uses a nonzero base. Ranges stay local until translated once.
    base: u64,
    len: u64,
    head: Vec<u8>,
    calls: usize,
    bytes: usize,
    failed: bool,
    out_of_memory: bool,
    incomplete: bool,
}

impl<'a, R: Read + Seek> Input<'a, R> {
    fn new(r: &'a mut R, len: u64) -> Self {
        Self::with_cap(r, len, HEAD_CAP)
    }

    fn with_cap(r: &'a mut R, len: u64, cap: usize) -> Self {
        let mut s = Self {
            r,
            ranges_only: false,
            base: 0,
            len,
            head: Vec::new(),
            calls: 0,
            bytes: 0,
            failed: false,
            out_of_memory: false,
            incomplete: false,
        };
        s.head = s
            .disk(0, len.min(cap as u64) as usize)
            .unwrap_or_default();
        s
    }

    // The format walkers use Option for incomplete or unreadable fields. Remember an allocation
    // refusal separately so the pixel-producing caller cannot mistake it for a missing preview.
    fn room<T>(&mut self, result: super::Result<T>) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(_) => { self.out_of_memory = true; None }
        }
    }

    fn check_room(&self) -> super::Result<()> {
        if self.out_of_memory { return Err(crate::decode::DecodeError::Oom.into()); }
        Ok(())
    }

    fn range(&mut self, at: u64, n: u64) -> Option<Range<u64>> {
        match at.checked_add(n).filter(|&end| end <= self.len) {
            Some(end) => Some(at..end),
            None => {
                self.incomplete = true;
                None
            }
        }
    }

    fn get(&mut self, at: u64, n: usize) -> Option<Vec<u8>> {
        let range = self.range(at, n as u64)?;
        if range.end <= self.head.len() as u64 {
            return self.room(crate::jpeg_metadata_copy(&self.head[at as usize..range.end as usize]));
        }
        // Retain the portion already in the head; a cut APP1 costs only its missing suffix.
        let held = if at < self.head.len() as u64 {
            self.head.len() - at as usize
        } else {
            0
        };
        let mut out = self.disk(at + held as u64, n - held)?;
        if held != 0 {
            self.room(jpeg_input::reserve(&mut out, held, Metadata))?;
            out.resize(n, 0);
            out.copy_within(..n - held, held);
            out[..held].copy_from_slice(&self.head[at as usize..]);
        }
        Some(out)
    }

    fn disk(&mut self, at: u64, n: usize) -> Option<Vec<u8>> {
        self.range(at, n as u64)?;
        if n > HEAD_CAP + 4 || n > READ_BYTE_CAP - self.bytes {
            self.incomplete = true;
            return None;
        }
        if n == 0 {
            return Some(Vec::new());
        }
        let Some(absolute) = self.base.checked_add(at) else {
            self.incomplete = true;
            return None;
        };
        if self.r.seek(SeekFrom::Start(absolute)).is_err() {
            self.failed = true;
            return None;
        }
        self.bytes += n;
        let mut out = self.room(jpeg_input::bytes(n, 0, Metadata))?;
        let mut got = 0;
        while got < n {
            if self.calls == READ_CALL_CAP {
                self.incomplete = true;
                return None;
            }
            self.calls += 1;
            match self.r.read(&mut out[got..]) {
                Ok(0) => {
                    self.incomplete = true;
                    return None;
                }
                Ok(k) => got += k,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => (),
                Err(_) => {
                    self.failed = true;
                    return None;
                }
            }
        }
        Some(out)
    }

    fn add_image(
        &mut self,
        facts: &mut HeadFacts,
        what: EmbeddedKind,
        at: u64,
        len: u64,
        dims: Option<(u32, u32)>,
    ) {
        if facts.embedded.len() >= EMBEDDED_CAP || len < 4 {
            if self.ranges_only { self.incomplete = true; }
            return;
        }
        let Some(range) = self.range(at, len) else {
            return;
        };
        if facts.embedded.iter().any(|p| p.range == range) {
            return;
        }
        if self.ranges_only {
            if self.room(jpeg_input::reserve(&mut facts.embedded, 1, Metadata)).is_some() {
                facts.embedded.push(EmbeddedImage { what, range, dims });
            }
            return;
        }
        let Some(bytes) = self.get(at, len.min(4096) as usize) else {
            return;
        };
        if !bytes.starts_with(&[0xff, 0xd8]) {
            return;
        }
        // Prefer the JPEG's own dimensions over an occasionally stale directory width/height.
        let dims = jpeg::dimensions(&bytes).or(dims);
        if self.room(jpeg_input::reserve(&mut facts.embedded, 1, Metadata)).is_some() {
            facts.embedded.push(EmbeddedImage { what, range, dims });
        }
    }
}

fn dims(x: Option<u32>, y: Option<u32>) -> Option<(u32, u32)> {
    x.zip(y).filter(|&(x, y)| x != 0 && y != 0)
}

/// Reuse the existing EXIF text conversion, including its first-nonempty-part semantics.
fn ascii(bytes: Vec<u8>, tag: exif::Tag) -> Option<String> {
    let parts = bytes.split(|&b| b == 0).map(|p| p.to_vec()).collect();
    super::exif_string(&exif::Field {
        tag,
        ifd_num: exif::In::PRIMARY,
        value: exif::Value::Ascii(parts),
    })
}
