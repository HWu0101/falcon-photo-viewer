//! Bounded embedded JPEG previews for shared photo thumbnails and larger Library tiles.
pub mod packed;

use crate::decode::fallback_miss;
use crate::head::{EmbeddedImage, HeadFacts};
use crate::jpeg_input::{self, Allocation};
use anyhow::{ensure, Context, Result};
/// Keep the decoder error chain through the shared thumbnail cache so a worker can retry on OOM.
pub use anyhow::Error as ThumbnailError;
use std::io::{Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicBool, Ordering};

static FASTER_PROGRESSIVE_THUMBNAILS: AtomicBool = AtomicBool::new(true);

pub fn set_faster_progressive_thumbnails(enabled: bool) {
    FASTER_PROGRESSIVE_THUMBNAILS.store(enabled, Ordering::Relaxed);
}

pub fn faster_progressive_thumbnails() -> bool {
    FASTER_PROGRESSIVE_THUMBNAILS.load(Ordering::Relaxed)
}

/// One worker request uses the same reader for its base, covering upgrade and any retry.
#[derive(Clone, Copy)]
pub struct ThumbnailReader {
    pub(crate) compact: bool,
}

impl ThumbnailReader {
    pub const ORDINARY: Self = Self { compact: false };

    pub fn current() -> Self { Self { compact: faster_progressive_thumbnails() } }

    /// Read the main picture after the usual preview selection. Other formats keep their own lane.
    pub fn main_image(self, shot: &crate::Shot, pixels: u32, lane: crate::Lane) -> Result<crate::BrowseFrame> {
        crate::browse_frame_inner(shot, pixels, true, lane, self.compact)?
            .context("the hardware lane abandoned a decode for a caller that cannot be superseded")
    }

    /// Continue with the main JPEG on the same file when the thumbnail range was declined.
    pub fn main_jpeg_from_file(self, shot: &crate::Shot, file: &mut std::fs::File, pixels: u32) -> Result<Frame> {
        let version = jpeg_input::Version::of(file)?;
        crate::original_finished_jpeg_thumb(shot, file, Vec::new(), version, pixels, false, self.compact, None)?
            .map(|(frame, _)| frame).context("expected a finished JPEG")
    }

    /// A visible base is already on screen. Only a covering candidate or the main picture is needed.
    pub fn covering_from_file(self, shot: &crate::Shot, facts: &HeadFacts, file: Option<std::fs::File>,
        auto: bool, target: u32) -> Result<Frame> {
        self.covering_sized_from_file(shot, facts, file, auto, CoverSize::Long(target))
    }

    /// [`Self::main_image`], keeping the main picture in `kept` when its format is decoded whole
    /// ([`crate::KeptPicture`]), so a larger size can be made from it ([`Self::covering_sized_kept`]).
    pub fn main_image_keeping(self, shot: &crate::Shot, pixels: u32, lane: crate::Lane,
        kept: &mut Option<crate::KeptPicture>) -> Result<crate::BrowseFrame> {
        crate::browse_frame_keeping(shot, pixels, lane, self.compact, kept)?
            .context("the hardware lane abandoned a decode for a caller that cannot be superseded")
    }

    /// Fit the source after resolving the reader's display turn. A tile's size is already in
    /// device pixels and includes any additional quarter-turn the caller will apply.
    pub fn covering_sized_from_file(self, shot: &crate::Shot, facts: &HeadFacts, file: Option<std::fs::File>,
        auto: bool, size: CoverSize) -> Result<Frame> {
        self.covering_sized_kept(shot, facts, file, auto, size, None)
    }

    /// [`Self::covering_sized_from_file`]; where the main picture is needed and `kept` is this photo's picture, its
    /// size is made from `kept` instead of decoding the file again (the same pixels).
    pub fn covering_sized_kept(self, shot: &crate::Shot, facts: &HeadFacts, file: Option<std::fs::File>,
        auto: bool, size: CoverSize, kept: Option<&crate::KeptPicture>) -> Result<Frame> {
        let mut result = None;
        decode_for_library(shot, facts, file, auto, |shown| {
            size.turned(crate::orientation_to_turns(shown.orientation.unwrap_or(1)))
        }, false, self, kept, |_, frame| {
            result = Some(frame);
            true
        })?;
        result.context("no covering picture")
    }
}

/// The atlas supplies a limit, while the displayed fit supplies the amount of detail to read.
#[derive(Clone, Copy)]
pub enum CoverSize {
    Long(u32),
    Tile { device: [u32; 2], fill: bool, limit: u32 },
}

impl CoverSize {
    /// Express the destination axes in the image's stored orientation.
    pub fn turned(mut self, turns: u8) -> Self {
        if let Self::Tile { device, .. } = &mut self {
            if !turns.is_multiple_of(2) { device.swap(0, 1); }
        }
        self
    }

    fn needed(self, shape: Option<(u32, u32)>) -> u32 {
        match self {
            Self::Long(side) => side,
            Self::Tile { device, fill, limit } => shape.filter(|&(w, h)| w != 0 && h != 0)
                .map_or(limit, |(w, h)| fitted_long([w, h], device, fill).max(1)),
        }
    }

    pub fn side(self, shape: Option<(u32, u32)>) -> u32 {
        match self {
            Self::Long(side) => side,
            Self::Tile { limit, .. } => self.needed(shape).min(limit),
        }
    }

    pub(super) fn covers(self, image: (u32, u32), main: (u32, u32)) -> bool {
        image.0.max(image.1) >= self.needed(Some(image)).min(main.0.max(main.1))
    }

    fn sample(self, main: (u32, u32)) -> u32 {
        match self {
            Self::Long(side) => side,
            Self::Tile { .. } => self.needed(Some(main)).min(main.0.max(main.1)),
        }
    }
}

/// A photo fits inside the tile. A calendar cover fills its partition before being cropped.
pub fn fitted_long(image: [u32; 2], device: [u32; 2], fill: bool) -> u32 {
    let long = u64::from(image[0].max(image[1]));
    let [w, h] = std::array::from_fn(|axis| {
        (long * u64::from(device[axis])).div_ceil(u64::from(image[axis].max(1)))
    });
    (if fill { w.max(h) } else { w.min(h) }).min(u64::from(u32::MAX)) as u32
}


#[cfg(any(test, feature = "thumbnail-test-probe"))]
thread_local! {
    #[doc(hidden)]
    pub static COMPACT_RUNS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[derive(Clone)]
pub struct Frame {
    pub rgba: Vec<u8>,
    pub w: u32,
    pub h: u32,
    pub gamut: falcon_color::Gamut,
}

/// Software strings identifying an editor: use the main image even when an old preview fits.
pub fn edited(software: Option<&str>) -> bool {
    known_editor(software.unwrap_or_default())
}

fn contains_ascii_case(s: &str, name: &str) -> bool {
    s.as_bytes().windows(name.len()).any(|part| part.eq_ignore_ascii_case(name.as_bytes()))
}

fn known_editor(s: &str) -> bool {
    [
        "adobe",
        "photoshop",
        "lightroom",
        "capture one",
        "affinity",
        "darktable",
        "rawtherapee",
        "gimp",
        "luminar",
        "dxo",
        "paint.net",
        "falcon",
    ].iter().any(|name| contains_ascii_case(s, name))
}

fn edited_preview(software: Option<&str>) -> bool {
    let s = software.unwrap_or_default();
    known_editor(s) || [
        "snapseed",
        "pixelmator",
        "imagemagick",
        "graphicconverter",
        "acdsee",
        "photomechanic",
        "photo mechanic",
        "on1 photo",
    ]
    .iter()
    .any(|name| contains_ascii_case(s, name))
}

/// Candidate order is independent of the container: CR3 PRVW/THMB and RAF's translated JPEG ranges
/// use the same door as EXIF/MPF/TIFF previews. Unknown sizes are verified by decoding, never trusted.
pub fn candidates(facts: &HeadFacts) -> Vec<&EmbeddedImage> {
    ordered_candidates(facts, |_, _| true).unwrap_or_default()
}

pub(super) fn ordered_candidates(facts: &HeadFacts, include: impl Fn(usize, &EmbeddedImage) -> bool) -> Result<Vec<&EmbeddedImage>> {
    let mut pictures = Vec::new();
    if !facts.embedded.is_empty() {
        jpeg_input::reserve(&mut pictures, facts.embedded.len(), Allocation::Metadata)?;
    }
    pictures.extend(facts.embedded.iter().enumerate().filter_map(|(i, p)| include(i, p).then_some(p)));
    pictures.sort_by_key(|p| {
        (
            p.dims
                .map_or(u64::MAX, |(w, h)| u64::from(w) * u64::from(h)),
            p.range.end.saturating_sub(p.range.start),
        )
    });
    Ok(pictures)
}

/// The real tile door. `emit(false, ..)` publishes a soft preview immediately; `emit(true, ..)`
/// replaces it with covering pixels. Returning false cancels delivery. Colour conversion to the
/// display belongs to the caller; each frame carries its own source gamut.
pub fn decode(
    shot: &crate::Shot,
    facts: &HeadFacts,
    target: u32,
    emit: impl FnMut(bool, Frame) -> bool,
) -> Result<()> {
    decode_with_target(shot, facts, |_| target, emit)
}

/// Choose the decode size after resolving the displayed orientation, including Falcon's sidecar.
/// This callback runs on the decode worker, after the picture and sidecar cloud checks.
pub fn decode_with_target(
    shot: &crate::Shot,
    facts: &HeadFacts,
    target: impl FnOnce(&HeadFacts) -> u32,
    emit: impl FnMut(bool, Frame) -> bool,
) -> Result<()> {
    decode_with_target_from_file(shot, facts, None, target, emit)
}

/// Reuse the handle that read this picture's facts for its bounded embedded preview.
/// `file` must belong to the selected picture; ordinary main-image/codec fallbacks stay unchanged.
pub fn decode_with_target_from_file(
    shot: &crate::Shot,
    facts: &HeadFacts,
    file: Option<std::fs::File>,
    target: impl FnOnce(&HeadFacts) -> u32,
    emit: impl FnMut(bool, Frame) -> bool,
) -> Result<()> {
    decode_with_orientation_from_file(shot, facts, file, true, target, emit)
}

pub fn decode_with_orientation_from_file(
    shot: &crate::Shot, facts: &HeadFacts, file: Option<std::fs::File>, auto: bool,
    target: impl FnOnce(&HeadFacts) -> u32, emit: impl FnMut(bool, Frame) -> bool,
) -> Result<()> {
    decode_for_library(shot, facts, file, auto, |shown| CoverSize::Long(target(shown)), true, ThumbnailReader::current(), None, emit)
}

/// A visible base is already on screen. Read only a covering candidate or the main picture.
pub fn decode_covering_from_file(shot: &crate::Shot, facts: &HeadFacts, file: Option<std::fs::File>,
    auto: bool, target: u32) -> Result<Frame> {
    ThumbnailReader::current().covering_from_file(shot, facts, file, auto, target)
}

/// Synchronously return one covering thumbnail of a locally available finished JPEG.
/// The result carries source gamut and displayed orientation. This explicit single-output
/// entry selects the compact decoder independently of the live developer switch.
pub fn single_finished_jpeg_thumbnail(shot: &crate::Shot, pixels: u32) -> Result<Frame> {
    ensure!((1..=2048).contains(&pixels), "Library thumbnail size");
    let path = shot.jpg.as_deref().filter(|_| shot.has_jpg).context("no finished picture")?;
    ensure!(!crate::file_is_cloud_placeholder(path), "picture is online-only");
    let mut file = std::fs::File::open(path)?;
    let head = match crate::head::try_finished_preview_head(shot, &mut file)? {
        Some(head) if head.facts.kind_by_bytes == Some(crate::SrcKind::Jpeg) => head,
        other => {
            // Preserve the ordinary result/error when these bytes do not identify a JPEG.
            let facts = other.map(|head| head.facts).unwrap_or_else(||
                crate::head::read_open_file_facts(path, crate::head::FileRole::Finished, &mut file));
            return ThumbnailReader::ORDINARY.covering_from_file(shot, &facts, Some(file), true, pixels);
        }
    };
    let orientation = display_facts(shot, path, &head.facts, true)?.orientation.unwrap_or(1);
    let frame = head.single_covering_jpeg(shot, &mut file, pixels)?.context("no covering picture")?;
    finish_jpeg_tile(frame, pixels, orientation)
}

fn finish_jpeg_tile(mut frame: Frame, side: u32, orientation: u32) -> Result<Frame> {
    (frame.rgba, frame.w, frame.h) = crate::try_downscale_rgba(frame.rgba, frame.w, frame.h, side)?;
    (frame.rgba, frame.w, frame.h) = crate::try_rotate_rgba(frame.rgba, frame.w, frame.h,
        crate::orientation_to_turns(orientation))?;
    Ok(frame)
}

fn decode_for_library(
    shot: &crate::Shot, facts: &HeadFacts, mut file: Option<std::fs::File>, auto: bool,
    target: impl FnOnce(&HeadFacts) -> CoverSize, allow_soft: bool, reader: ThumbnailReader, kept: Option<&crate::KeptPicture>,
    mut emit: impl FnMut(bool, Frame) -> bool,
) -> Result<()> {
    facts.preview.check_room()?;
    let path = shot
        .jpg
        .as_deref()
        .filter(|_| shot.has_jpg)
        .or(shot.raw.as_deref())
        .context("no picture")?;
    ensure!(
        !crate::file_is_cloud_placeholder(path),
        "picture is online-only"
    );
    let displayed = display_facts(shot, path, facts, auto)?;
    let target = target(&displayed);
    if shot.has_jpg && shared_container(facts) {
        if can_try_library_preview(shot, facts) {
            if file.is_none() { file = Some(std::fs::File::open(path)?); }
            let input = file.as_mut().expect("open preview source");
            let turns = crate::orientation_to_turns(displayed.orientation.unwrap_or(1));
            let orient = |mut frame: Frame| -> Result<Frame> {
                if turns != 0 {
                    (frame.rgba, frame.w, frame.h) = crate::try_rotate_rgba(frame.rgba, frame.w, frame.h, turns)?;
                }
                Ok(frame)
            };
            let mut active = true;
            let mut soft = |frame| {
                active = emit(false, orient(frame)?);
                Ok(())
            };
            if let Ok(version) = jpeg_input::Version::of(input) {
                let frame = shared_candidates(input, version.len, facts, target,
                    allow_soft.then_some(&mut soft as &mut dyn FnMut(Frame) -> Result<()>), None)?;
                version.check(input)?;
                if !active { return Ok(()); }
                if let Some((frame, _)) = frame { emit(true, orient(frame)?); return Ok(()); }
            }
        }
        if facts.kind_by_bytes == Some(crate::SrcKind::Jpeg) {
            if let Some(input) = file.as_mut() {
                let shape = facts.preview.main_dims.or(facts.stored_dims);
                let frame = reader.main_jpeg_from_file(shot, input, target.side(shape))?;
                let side = target.side(shape.map(|_| (frame.w, frame.h)));
                emit(true, finish_jpeg_tile(frame, side, displayed.orientation.unwrap_or(1))?);
                return Ok(());
            }
        }
    } else {
        let turn = displayed.container_turn.filter(|_| displayed.orientation.is_none());
        let embedded_target = target.turned(crate::orientation_to_turns(turn.unwrap_or(1)));
        if embedded_pixels(path, &displayed, file, embedded_target, allow_soft, &mut emit)? {
            return Ok(());
        }
    }
    decode_pixels(shot, path, &displayed, target, reader, kept, &mut emit)
}

fn display_facts<'a>(shot: &crate::Shot, path: &std::path::Path, facts: &'a HeadFacts, auto: bool)
    -> Result<std::borrow::Cow<'a, HeadFacts>> {
    let (orientation, container_turn) = if auto {
        (preview_orientation_from_sidecar(path, !shot.has_jpg).or(facts.orientation), facts.container_turn)
    } else {
        // The photo view still shows any rotation its codec performed internally.
        let consumed = if shot.kind == crate::SrcKind::Heic { crate::decoder_consumed_turns(shot) } else { 0 };
        (Some(u32::from(crate::apply::turns_to_orientation(consumed))), None)
    };
    if (orientation, container_turn) == (facts.orientation, facts.container_turn) {
        return Ok(std::borrow::Cow::Borrowed(facts));
    }
    // The target callback can inspect all header fields. Copy the variable-sized ones only for an override.
    let copy_text = |s: &str| -> Result<String> { Ok(String::from_utf8(crate::jpeg_metadata_copy(s.as_bytes())?)?) };
    let date = match &facts.date {
        crate::head::DateState::Known(s) => crate::head::DateState::Known(copy_text(s)?),
        other => other.clone(),
    };
    let software = facts.software.as_deref().map(copy_text).transpose()?;
    let mut embedded = Vec::new();
    if !facts.embedded.is_empty() {
        jpeg_input::reserve(&mut embedded, facts.embedded.len(), Allocation::Metadata)?;
        embedded.extend_from_slice(&facts.embedded);
    }
    Ok(std::borrow::Cow::Owned(HeadFacts {
        date, orientation, container_turn, software, embedded, preview: facts.preview.clone(),
        stored_dims: facts.stored_dims, kind_by_bytes: facts.kind_by_bytes, raw_kind_by_bytes: facts.raw_kind_by_bytes,
    }))
}

fn preview_orientation_from_sidecar(path: &std::path::Path, raw: bool) -> Option<u32> {
    let sidecar = crate::apply::sidecar_path_for(path, raw);
    if crate::file_is_cloud_placeholder(&sidecar) { return None; }
    crate::apply::sidecar_orientation(path, raw).map(u32::from)
}

/// The photo-view orientation calculation with a cloud-only sidecar treated as absent.
pub fn local_base_orientation(shot: &crate::Shot) -> Option<u32> {
    let file = shot.jpg.as_deref().filter(|_| shot.has_jpg).or(shot.raw.as_deref())?;
    if !crate::file_is_cloud_placeholder(&crate::apply::sidecar_path_for(file, !shot.has_jpg)) {
        return crate::read_orientation(shot, false);
    }
    if shot.has_jpg { crate::decoded_base_orientation(&crate::shot_by_bytes(shot), file) } else { crate::raw_orientation(file) }
}

/// A finished JPEG/TIFF decoder consumes no turn. Its open header already supplies the file's
/// orientation; only a local sidecar can override it.
pub fn preview_base_orientation(shot: &crate::Shot, facts: &HeadFacts) -> Option<u32> {
    let path = shot.jpg.as_deref().filter(|_| shot.has_jpg)?;
    preview_orientation_from_sidecar(path, false).or(facts.orientation)
}

/// RAW-only Library tiles keep their indexed camera range and orientation. The photo-view RAW
/// decoder can choose a different embedded picture. Return false when the Library needs that decoder.
pub fn try_raw_preview(shot: &crate::Shot, facts: &HeadFacts, file: Option<std::fs::File>,
    target: u32, auto: bool, mut emit: impl FnMut(bool, Frame) -> bool) -> Result<bool> {
    if shot.has_jpg { return Ok(false); }
    let path = shot.raw.as_deref().context("no RAW picture")?;
    ensure!(!crate::file_is_cloud_placeholder(path), "picture is online-only");
    let displayed = display_facts(shot, path, facts, auto)?;
    embedded_pixels(path, &displayed, file, CoverSize::Long(target), true, &mut emit)
}

fn shared_container(facts: &HeadFacts) -> bool {
    matches!(facts.kind_by_bytes, Some(crate::SrcKind::Jpeg | crate::SrcKind::Tiff))
}

pub fn can_try_shared_preview(facts: &HeadFacts) -> bool {
    shared_container(facts) && facts.preview.main_dims.is_some() && !facts.embedded.is_empty()
        && (0..facts.embedded.len().min(crate::head::EMBEDDED_CAP))
            .any(|i| facts.preview.declined & (1 << i) == 0)
        && !edited_preview(facts.software.as_deref())
}

/// The native Library can avoid opening the picture when the header has already ruled it out.
pub fn can_try_library_preview(shot: &crate::Shot, facts: &HeadFacts) -> bool {
    if shot.has_jpg && shared_container(facts) {
        can_try_shared_preview(facts)
    } else {
        !facts.embedded.is_empty() && !edited(facts.software.as_deref())
    }
}

/// Read a covering, unrotated frame on the same handle as its header. A Library subscriber can
/// also receive the first suitable undersized frame. Other callers skip its decode entirely.
pub fn shared_preview(file: &mut std::fs::File, facts: &HeadFacts, target: u32,
    soft: Option<&mut dyn FnMut(Frame)>) -> Option<Frame> {
    try_shared_preview(file, facts, target, soft).ok().flatten()
}

pub fn try_shared_preview(file: &mut std::fs::File, facts: &HeadFacts, target: u32,
    soft: Option<&mut dyn FnMut(Frame)>) -> Result<Option<Frame>> {
    Ok(shared_from_file(file, facts, CoverSize::Long(target), soft, None)?.map(|(frame, _)| frame))
}

/// A photo being viewed can use the actual stored size. The byte allowance is for the
/// resulting RGBA picture. Trust the embedded SOF, never the dimensions in its directory.
pub fn camera_picture(file: &mut std::fs::File, facts: &HeadFacts, thumbnail: bool,
    allowance: u64) -> Option<(Frame, Option<Frame>)> {
    camera_picture_budgeted(file, facts, thumbnail, allowance, |_| Some(())).map(|(picture, base, ())| (picture, base))
}

/// Acquire scratch space for the verified dimensions before reconstructing pixels.
/// The caller's permit is held through JPEG decode, crop verification and RGBA expansion.
pub fn camera_picture_budgeted<P>(file: &mut std::fs::File, facts: &HeadFacts, thumbnail: bool,
    allowance: u64, admit: impl Fn(u64) -> Option<P>) -> Option<(Frame, Option<Frame>, P)> {
    try_camera_picture_budgeted(file, facts, thumbnail, allowance, admit).ok().flatten()
}

pub fn try_camera_picture_budgeted<P>(file: &mut std::fs::File, facts: &HeadFacts, thumbnail: bool,
    allowance: u64, admit: impl Fn(u64) -> Option<P>) -> Result<Option<(Frame, Option<Frame>, P)>> {
    let Ok(meta) = file.metadata() else { return Ok(None); };
    camera_picture_in(file, meta.len(), facts, thumbnail, allowance, admit)
}

/// Whether the stored JPEG can finish a browsing request for this fitted long side.
pub fn camera_final(stored: u32, fitted: u32, source: u32, request: u32, sharper: bool, ultra: bool) -> bool {
    if ultra || (fitted > 0 && fitted <= stored) { return true; }
    let target = crate::fast_decode_target(request, false);
    let rung = [8, 4, 2].into_iter().map(|div| source.div_ceil(div)).find(|&n| n >= target).unwrap_or(source);
    !sharper && stored >= rung
}

fn camera_picture_in<R: Read + Seek, P>(reader: &mut R, len: u64, facts: &HeadFacts,
    mut thumbnail: bool, allowance: u64, admit: impl Fn(u64) -> Option<P>) -> Result<Option<(Frame, Option<Frame>, P)>> {
    facts.preview.check_room()?;
    if facts.kind_by_bytes != Some(crate::SrcKind::Jpeg) || !can_try_shared_preview(facts) { return Ok(None); }
    let Some(main) = facts.preview.main_dims else { return Ok(None); };
    if main.0 == 0 || main.1 == 0 { return Ok(None); }
    let target = CoverSize::Long(256);
    let mut base = None;
    for image in ordered_candidates(facts, |i, _| facts.preview.declined & (1 << i) == 0)? {
        let want_base = thumbnail && base.is_none() && image.dims.is_none_or(|dims| target.covers(dims, main));
        if !want_base && image.dims.is_some_and(|(w, h)| w.max(h) <= 256) { continue; }
        let result = (|| -> Result<Option<(Frame, P)>> {
            let (size, mut prefix) = embedded_prefix(reader, len, image)?;
            let gamut = shared_gamut(&prefix, facts)?;
            let mut header = jpeg_decoder::Decoder::new(prefix.as_slice());
            header.read_info()?;
            let info = header.info().context("camera picture dimensions")?;
            let (w, h) = (u32::from(info.width), u32::from(info.height));
            let side = w.max(h);
            let want_camera = side > 256 && u64::from(w) * u64::from(h) * 4 <= allowance;
            if !want_base && !want_camera { return Ok(None); }
            // Budget the native and secondary RGB reconstruction, codec scratch and RGBA
            // output. Large inputs stream after the colour prefix.
            let input = if size <= 4 << 20 { size } else { 640 << 10 };
            let scratch = 16 * u64::from(w) * u64::from(h) + input;
            let room = admit(scratch).context("camera decode memory in use")?;
            let full = if size <= 4 * 1024 * 1024 {
                finish_small_input(reader, &mut prefix, size as usize)?;
                let pair = if want_camera && want_base { fallback_miss(paired_jpeg(&prefix, 256, side))? } else { None };
                if let Some((small, full)) = pair {
                    base = fallback_miss(covering_frame(small, main, target, gamut))?;
                    Some(full)
                } else {
                    if want_base {
                        base = fallback_miss(decode_preview_rgb(prefix.as_slice(), 256, true)
                            .and_then(|small| covering_frame(small, main, target, gamut)))?;
                    }
                    want_camera.then(|| decode_preview_rgb(prefix.as_slice(), side, true)).transpose()?
                }
            } else {
                // Leave a streamed candidate's base to the normal reader. It may be that reader's
                // first valid choice, so a later embedded picture cannot supply the base either.
                if want_base { thumbnail = false; }
                if !want_camera { return Ok(None); }
                let tail = size - prefix.len() as u64;
                let input = std::io::Cursor::new(prefix).chain(reader.take(tail));
                Some(decode_preview_rgb(jpeg_input::buffered(input, 128 * 1024)?, side, true)?)
            };
            let Some(full) = full else { return Ok(None); };
            let (rgb, w, h) = checked_preview(full, main)?;
            ensure!(w.max(h) > 256, "camera picture is thumbnail size");
            Ok(Some((Frame { rgba: crate::try_rgb_to_rgba(&rgb)?, w, h, gamut }, room)))
        })();
        if let Some((frame, room)) = fallback_miss(result)?.flatten() { return Ok(Some((frame, base, room))); }
    }
    Ok(None)
}

/// A cold Library upgrade can reconstruct the ordinary 256 and larger DCT stops from the
/// same coefficient rows. Both frames are in source colour and stored orientation.
/// When an independent larger candidate or the main image is needed, return just the base.
pub fn shared_preview_pair(file: &mut std::fs::File, facts: &HeadFacts, upgrade_target: CoverSize,
    soft: Option<&mut dyn FnMut(Frame)>) -> Option<(Frame, Option<Frame>)> {
    try_shared_preview_pair(file, facts, upgrade_target, soft).ok().flatten()
}

pub fn try_shared_preview_pair(file: &mut std::fs::File, facts: &HeadFacts, upgrade_target: CoverSize,
    soft: Option<&mut dyn FnMut(Frame)>) -> Result<Option<(Frame, Option<Frame>)>> {
    shared_from_file(file, facts, CoverSize::Long(256), soft, Some(upgrade_target))
}

fn shared_from_file(file: &mut std::fs::File, facts: &HeadFacts, target: CoverSize,
    soft: Option<&mut dyn FnMut(Frame)>, upgrade: Option<CoverSize>) -> Result<Option<(Frame, Option<Frame>)>> {
    facts.preview.check_room()?;
    if !can_try_shared_preview(facts) { return Ok(None); }
    let Ok(version) = jpeg_input::Version::of(file) else { return Ok(None); };
    let mut publish = soft.map(|emit| move |frame| { emit(frame); Ok(()) });
    let soft = publish.as_mut().map(|emit| emit as &mut dyn FnMut(Frame) -> Result<()>);
    let frame = shared_candidates(file, version.len, facts, target, soft, upgrade)?;
    version.check(file)?;
    Ok(frame)
}

pub(super) fn first_stored<R: Read + Seek>(
    reader: &mut R,
    facts: &HeadFacts,
    len: u64,
    max_bytes: u64,
    enough: impl Fn((u32, u32)) -> bool,
) -> Result<Option<Frame>> {
    facts.preview.check_room()?;
    for image in ordered_candidates(facts, |i, p| {
        facts.preview.declined & (1 << i) == 0
            && p.range.end.saturating_sub(p.range.start) <= max_bytes
            && p.dims.is_some_and(&enough)
    })?
    .into_iter()
    .rev()
    {
        let (w, h) = image.dims.unwrap();
        let side = w.max(h).min(2048);
        let _room = crate::admission::raster("stored first picture", w, h, 7, 0)?;
        if let Some(frame) = fallback_miss(embedded_core(
            reader,
            len,
            image,
            facts,
            CoverSize::Long(side),
            PreviewMode { soft: true, shared: true, upgrade: None },
            None,
        ))? {
            if enough((frame.w, frame.h)) {
                return Ok(Some(frame));
            }
        }
    }
    Ok(None)
}

fn shared_candidates<R: Read + Seek>(file: &mut R, len: u64, facts: &HeadFacts, target: CoverSize,
    mut soft: Option<&mut dyn FnMut(Frame) -> Result<()>>, upgrade: Option<CoverSize>) -> Result<Option<(Frame, Option<Frame>)>> {
    let Some(main) = facts.preview.main_dims else { return Ok(None); };
    let mut upgrade = upgrade.filter(|n| (257..=2048).contains(&n.side(Some(main))));
    for image in ordered_candidates(facts, |index, _| facts.preview.declined & (1 << index) == 0)? {
        if soft.is_none() && image.dims.is_some_and(|dims| !target.covers(dims, main)) { continue; }
        let possible = upgrade.filter(|n| image.dims.is_none_or(|dims| n.covers(dims, main)));
        let mut larger = None;
        if let Some(frame) = fallback_miss(embedded_core(file, len, image, facts, target,
            PreviewMode { soft: soft.is_some(), shared: true, upgrade: possible.map(|n| (n, &mut larger)) }, None))? {
            if soft.is_none() || target.covers((frame.w, frame.h), main) { return Ok(Some((frame, larger))); }
            if let Some(publish) = soft.take() { publish(frame)?; }
        }
        // Padding is checked at each DCT stop. The earlier candidate might pass only at the
        // larger stop, so let the ordinary upgrade start at the beginning of the ordered list.
        if possible.is_some() { upgrade = None; }
    }
    Ok(None)
}

// Keep the JPEG entropy and resampling loops inside the optimized media crate, even
// when a debug native caller supplies a different publication closure.
fn decode_pixels(
    shot: &crate::Shot,
    path: &std::path::Path,
    facts: &HeadFacts,
    target: CoverSize,
    reader: ThumbnailReader,
    kept: Option<&crate::KeptPicture>,
    emit: &mut dyn FnMut(bool, Frame) -> bool,
) -> Result<()> {
    // Decode only the selected picture: a malformed finished file cannot cause a speculative
    // download of its RAW partner. Paired date reads remain the head service's separate concern.
    let mut picture = shot.clone();
    if picture.has_jpg {
        picture.raw = None;
        picture.has_raw = false;
    }
    ensure!(
        !crate::file_is_cloud_placeholder(path),
        "picture is online-only"
    );
    let picture = crate::shot_by_bytes(&picture);
    let lane = if edited(facts.software.as_deref()) {
        crate::Lane::Fast
    } else {
        crate::Lane::Thumb
    };
    let shape = facts.preview.main_dims.or(facts.stored_dims);
    // The base read may have reduced this exact fit or retained a whole picture.
    let frame = match crate::kept_frame(kept, &picture, target.side(shape)) {
        Some(frame) => frame?,
        None => reader.main_image(&picture, target.side(shape), lane)?,
    };
    let gamut = crate::try_frame_source_gamut(&picture, frame.source)?;
    let turns = crate::orientation_to_turns(facts.orientation.unwrap_or(1));
    // Match the existing decoded-HEIC residual: its codec can have consumed the container turn.
    let consumed = if picture.kind == crate::SrcKind::Heic {
        crate::decoder_consumed_turns(&picture)
    } else {
        0
    };
    let side = target.turned(consumed).side(shape.map(|_| (frame.w, frame.h)));
    let (rgba, w, h) = crate::try_downscale_rgba(frame.rgba, frame.w, frame.h, side)?;
    let (rgba, w, h) = crate::try_rotate_rgba(rgba, w, h, (turns + 4 - consumed) & 3)?;
    emit(true, Frame { rgba, w, h, gamut });
    Ok(())
}

fn embedded_pixels(path: &std::path::Path, facts: &HeadFacts, file: Option<std::fs::File>,
    target: CoverSize, allow_soft: bool, emit: &mut dyn FnMut(bool, Frame) -> bool) -> Result<bool> {
    if !edited(facts.software.as_deref()) && !facts.embedded.is_empty() {
        let mut file = match file { Some(file) => file, None => std::fs::File::open(path)? };
        let len = file.metadata()?.len();
        let mut soft = !allow_soft;
        let Some(main) = facts.stored_dims else { return Ok(false) };
        for picture in ordered_candidates(facts, |_, _| true)? {
            if !allow_soft && picture.dims.is_some_and(|dims| !target.covers(dims, main)) { continue; }
            if !soft {
                if let Some(frame) = fallback_miss(embedded_core(&mut file, len, picture, facts, target,
                    PreviewMode { soft: true, shared: false, upgrade: None }, None))? {
                    // A covering first preview was already decoded and checked. Reuse its small
                    // pixels instead of paying for a second JPEG decode just to promote readiness.
                    if target.covers((frame.w, frame.h), main) {
                        emit(true, frame);
                        return Ok(true);
                    }
                    if !emit(false, frame) {
                        return Ok(true);
                    }
                    soft = true;
                }
                continue;
            }
            if let Some(frame) = fallback_miss(embedded_core(&mut file, len, picture, facts, target,
                PreviewMode { soft: false, shared: false, upgrade: None }, None))? {
                emit(true, frame);
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// Read only bytes inside `image.range`, and stream the JPEG decoder within that range. The colour
/// probe reads at most 512 KiB from the same range. Previews up to 4 MiB are read once into a
/// contiguous decoder input; larger previews stream through a bounded buffer.
/// `soft` permits an undersized preview, but never a wrong aspect ratio or an unverified crop.
pub fn embedded<R: Read + Seek>(
    reader: &mut R,
    file_len: u64,
    image: &EmbeddedImage,
    facts: &HeadFacts,
    target: u32,
    soft: bool,
) -> Result<Frame> {
    embedded_core(reader, file_len, image, facts, CoverSize::Long(target), PreviewMode { soft, shared: false, upgrade: None }, None)
}

/// Headless speed probes share the production algorithm, including its stream read pattern.
/// All values are aggregate costs; no source identity or metadata is retained.
#[derive(Default, Clone, Copy)]
pub struct EmbeddedTiming {
    pub read_ns: u64,
    pub read_calls: u64,
    pub read_bytes: u64,
    pub decode_ns: u64,
    pub scale_ns: u64,
}

pub fn embedded_measured<R: Read + Seek>(reader: &mut R, file_len: u64,
    image: &EmbeddedImage, facts: &HeadFacts, target: u32, soft: bool,
    timing: &mut EmbeddedTiming) -> Result<Frame> {
    struct Meter<'a, R> { reader: &'a mut R, ns: u64, calls: u64, bytes: u64 }
    impl<R: Read> Read for Meter<'_, R> {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            let start = std::time::Instant::now();
            let result = self.reader.read(out);
            self.ns += start.elapsed().as_nanos() as u64;
            self.calls += 1;
            self.bytes += result.as_ref().copied().unwrap_or(0) as u64;
            result
        }
    }
    impl<R: Seek> Seek for Meter<'_, R> {
        fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> { self.reader.seek(pos) }
    }
    let mut meter = Meter { reader, ns: 0, calls: 0, bytes: 0 };
    let result = embedded_core(&mut meter, file_len, image, facts, CoverSize::Long(target),
        PreviewMode { soft, shared: false, upgrade: None }, Some(timing));
    timing.read_ns += meter.ns;
    timing.read_calls += meter.calls;
    timing.read_bytes += meter.bytes;
    timing.decode_ns = timing.decode_ns.saturating_sub(meter.ns);
    result
}

struct PreviewMode<'a> {
    soft: bool,
    shared: bool,
    upgrade: Option<(CoverSize, &'a mut Option<Frame>)>,
}

/// The EXIF and colour bytes are already in the decoder prefix. Decode the EXIF directory
/// once for modification, rotation and the DCF colour marker.
fn shared_gamut(prefix: &[u8], facts: &HeadFacts) -> Result<falcon_color::Gamut> {
    let segments = crate::try_jpeg_colour_segments_in(prefix)?.context("preview JPEG header")?;
    ensure!(segments.complete && segments.complete_icc, "preview colour header incomplete");
    let exif = segments.exif_tiff.map(|data| exif::Reader::new().read_raw(data)).transpose()?;
    if let Some(e) = &exif {
        ensure!(!crate::head::older(crate::head::modified(e, exif::In::PRIMARY),
            facts.preview.modified), "preview predates main image");
        let orientation = e.get_field(exif::Tag::Orientation, exif::In::PRIMARY)
            .and_then(|f| f.value.get_uint(0));
        ensure!(orientation.is_none_or(|o| crate::orientation_to_turns(o) ==
            crate::orientation_to_turns(facts.orientation.unwrap_or(1))), "preview turn differs");
    }
    if let Some(icc) = segments.icc { return crate::try_profile_gamut(icc); }
    if let Some(gamut) = exif.as_ref().and_then(crate::jpeg_exif_gamut) { return Ok(gamut); }
    ensure!(!facts.preview.colour_unread, "parent colour header incomplete");
    Ok(facts.preview.parent_gamut.unwrap_or_default())
}

fn embedded_prefix<R: Read + Seek>(reader: &mut R, file_len: u64, image: &EmbeddedImage) -> Result<(u64, Vec<u8>)> {
    let len = image.range.end.checked_sub(image.range.start).filter(|n| *n > 0)
        .context("empty embedded range")?;
    ensure!(image.range.end <= file_len, "embedded range outside file");
    reader.seek(SeekFrom::Start(image.range.start))?;
    let _input=crate::admission::claim("Library preview prefix",len.min(512*1024))?;
    let mut prefix = jpeg_input::bytes(len.min(512 * 1024) as usize, 0, Allocation::Input)?;
    reader.read_exact(&mut prefix)?;
    Ok((len, prefix))
}

fn finish_small_input(reader: &mut impl Read, prefix: &mut Vec<u8>, size: usize) -> Result<()> {
    let held = prefix.len();
    if held < size {
        let _input=crate::admission::claim("Library preview input",size as u64)?;
        jpeg_input::reserve(prefix, size - held, Allocation::Input)?;
        prefix.resize(size, 0);
        reader.read_exact(&mut prefix[held..])?;
    }
    Ok(())
}

fn embedded_core<R: Read + Seek>(reader: &mut R, file_len: u64, image: &EmbeddedImage,
    facts: &HeadFacts, target: CoverSize, mode: PreviewMode<'_>, mut timing: Option<&mut EmbeddedTiming>) -> Result<Frame> {
    ensure!(
        mode.shared || !edited(facts.software.as_deref()),
        "edited image uses its main picture"
    );
    let main = if mode.shared { facts.preview.main_dims } else { facts.stored_dims }
        .context("main image dimensions unknown")?;
    ensure!(main.0 > 0 && main.1 > 0, "main image dimensions empty");
    ensure!((1..=2048).contains(&target.side(Some(main))), "Library thumbnail size");
    let sample = target.sample(main);
    let decode_start = timing.as_ref().map(|_| std::time::Instant::now());
    let (len, mut prefix) = embedded_prefix(reader, file_len, image)?;
    let gamut = if mode.shared {
        shared_gamut(&prefix, facts)?
    } else {
        let tag = crate::try_jpeg_colour_segments_in(&prefix)?
            .map(crate::try_into_jpeg_color_tag).transpose()?.unwrap_or_default();
        falcon_color::resolve_source_gamut(tag.icc.as_deref(), tag.desc.as_deref()).gamut
    };
    // Reuse the colour prefix. A contiguous small preview removes the generic stream's per-byte
    // branches; large previews keep a bounded buffered tail, never reading another image/sensor data.
    let (rgb, w, h) = if len <= 4 * 1024 * 1024 {
        finish_small_input(reader, &mut prefix, len as usize)?;
        if let Some((upgrade, larger)) = mode.upgrade {
            match fallback_miss(paired_jpeg(&prefix, sample, upgrade.sample(main)))? {
                Some((base, more)) => {
                    *larger = fallback_miss(covering_frame(more, main, upgrade, gamut))?;
                    base
                }
                None => decode_preview_rgb(std::io::Cursor::new(prefix.as_slice()), sample, mode.shared)?,
            }
        } else {
            decode_preview_rgb(std::io::Cursor::new(prefix.as_slice()), sample, mode.shared)?
        }
    } else {
        let tail = len - prefix.len() as u64;
        let input = std::io::Cursor::new(prefix).chain(reader.take(tail));
        decode_preview_rgb(jpeg_input::buffered(input, 128 * 1024)?, sample, mode.shared)?
    };
    if let (Some(timing), Some(start)) = (timing.as_deref_mut(), decode_start) {
        timing.decode_ns += start.elapsed().as_nanos() as u64;
    }
    let scale_start = timing.as_ref().map(|_| std::time::Instant::now());
    let (rgb, w, h) = checked_preview((rgb, w, h), main)?;
    ensure!(mode.soft || target.covers((w, h), main), "preview does not cover main image");
    let (rgb, w, h) = crate::resize_to_long(rgb, w, h, target.side(Some((w, h))))?;
    let turns = crate::orientation_to_turns(facts.orientation.or(facts.container_turn).unwrap_or(1));
    let rgba = crate::try_rgb_to_rgba(&rgb)?;
    let (rgba, w, h) = if mode.shared || turns == 0 { (rgba, w, h) }
        else { crate::try_rotate_rgba(rgba, w, h, turns)? };
    if let (Some(timing), Some(start)) = (timing, scale_start) {
        timing.scale_ns += start.elapsed().as_nanos() as u64;
    }
    Ok(Frame { rgba, w, h, gamut })
}

type RgbPreview = (Vec<u8>, u32, u32);

fn checked_preview((rgb, w, h): RgbPreview, main: (u32, u32)) -> Result<RgbPreview> {
    let (rgb, w, h) = crop_padding(rgb, w, h, main)?;
    ensure!(crate::preview_is_usable(w, h, main.0, main.1, 1), "preview does not match main image");
    Ok((rgb, w, h))
}

fn covering_frame(rgb: RgbPreview, main: (u32, u32), target: CoverSize, gamut: falcon_color::Gamut) -> Result<Frame> {
    let (rgb, w, h) = checked_preview(rgb, main)?;
    ensure!(target.covers((w, h), main), "preview does not cover main image");
    let (rgb, w, h) = crate::resize_to_long(rgb, w, h, target.side(Some((w, h))))?;
    Ok(Frame { rgba: crate::try_rgb_to_rgba(&rgb)?, w, h, gamut })
}

/// The usual 1,620×1,080 preview fits both stops under this 3 MP scratch budget. Enforce it
/// before decoding: multiple outputs never turn a streamed or very large JPEG into a large
/// parallel allocation. The existing independent path still handles other pictures.
fn paired_jpeg(input: &[u8], target: u32, upgrade: u32) -> Result<(RgbPreview, RgbPreview)> {
    let mut decoder = jpeg_decoder::Decoder::new(std::io::Cursor::new(input));
    decoder.enable_preview_ac();
    decoder.read_info()?;
    let info = decoder.info().context("paired preview information")?;
    ensure!(
        info.coding_process == jpeg_decoder::CodingProcess::DctSequential
            && u32::from(info.width.max(info.height)) >= upgrade,
        "unsuitable paired preview"
    );
    crate::guard_source_dims(u32::from(info.width), u32::from(info.height), "Library preview")?;
    let small_request = target.saturating_mul(2).min(u32::from(u16::MAX)) as u16;
    let large_request = upgrade.saturating_mul(2).min(u32::from(u16::MAX)) as u16;
    let small = decoder.scale(small_request, small_request)?;
    let second = decoder.working_bytes(false, rayon::current_num_threads()).ok_or(crate::DecodeError::Oom)?;
    let large = decoder.scale(large_request, large_request)?;
    let area = |(w, h): (u16, u16)| u64::from(w) * u64::from(h);
    ensure!(area(small) + area(large) <= 3 * 1024 * 1024, "paired preview scratch budget");
    crate::guard_source_dims(u32::from(large.0), u32::from(large.1), "Library preview scaled")?;
    let primary = decoder.working_bytes(false, rayon::current_num_threads()).ok_or(crate::DecodeError::Oom)?;
    let cost = if small == large { primary.max(area(large) * 6) } else { primary + second };
    let _pixels = crate::admission::claim("Library paired preview", cost + input.len() as u64)?;
    if small == large {
        let pixels = decoder.decode()?;
        let rgb = crate::to_rgb(pixels, decoder.info().context("paired preview information")?.pixel_format)?;
        let (w, h) = (u32::from(large.0), u32::from(large.1));
        let mut copy = Vec::new();
        jpeg_input::reserve(&mut copy, rgb.len(), Allocation::Output)?;
        copy.extend_from_slice(&rgb);
        return Ok(((copy, w, h), (rgb, w, h)));
    }
    let (large_rgb, small_rgb) = decoder.decode_with_secondary(small_request, small_request)?;
    let format = decoder.info().context("paired preview information")?.pixel_format;
    Ok((
        (crate::to_rgb(small_rgb, format)?, u32::from(small.0), u32::from(small.1)),
        (crate::to_rgb(large_rgb, format)?, u32::from(large.0), u32::from(large.1)),
    ))
}

fn decode_preview_rgb<R: Read>(input: R, target: u32, shared: bool) -> Result<(Vec<u8>, u32, u32)> {
    let mut decoder = jpeg_decoder::Decoder::new(input);
    if shared {
        if let Some(stop) = crate::admission::stop() { decoder.set_stop_flag(stop); }
        decoder.enable_preview_ac();
    }
    decoder.read_info()?;
    let info = decoder.info().context("embedded JPEG header")?;
    crate::guard_source_dims(info.width as u32, info.height as u32, "Library preview")?;
    // Keep the original DCT sampling and final Lanczos fit, including enough margin to
    // verify and remove camera padding without changing the selected picture's colours.
    let wanted = target.saturating_mul(2).min(u32::from(u16::MAX)) as u16;
    let (w, h) = decoder.scale(wanted, wanted)?;
    crate::guard_source_dims(w as u32, h as u32, "Library preview scaled")?;
    let _pixels = crate::admission::claim(
        "Library preview",
        decoder.working_bytes(false, rayon::current_num_threads()).ok_or(crate::DecodeError::Oom)?,
    )?;
    let pixels = decoder.decode()?;
    let rgb = crate::to_rgb(pixels, decoder.info().context("embedded JPEG format")?.pixel_format)?;
    Ok((rgb, u32::from(w), u32::from(h)))
}

/// Trim only the symmetric excess needed to match the known main-image shape, and only when EVERY
/// pixel removed is black (allowing JPEG's small quantisation noise). A crop or turn with real image
/// content in those edges is refused rather than stretched into the main image's shape.
fn crop_padding(mut rgb: Vec<u8>, w: u32, h: u32, main: (u32, u32)) -> Result<(Vec<u8>, u32, u32)> {
    if crate::preview_is_usable(w, h, main.0, main.1, 1) {
        return Ok((rgb, w, h));
    }
    let ratio = f64::from(main.0) / f64::from(main.1);
    let (cw, ch) = if f64::from(w) / f64::from(h) > ratio {
        ((f64::from(h) * ratio).round() as u32, h)
    } else {
        (w, (f64::from(w) / ratio).round() as u32)
    };
    ensure!(cw > 0 && ch > 0 && cw <= w && ch <= h, "preview shape");
    let (x, y) = ((w - cw) / 2, (h - ch) / 2);
    for row in 0..h {
        for col in 0..w {
            if row < y || row >= y + ch || col < x || col >= x + cw {
                let at = (row as usize * w as usize + col as usize) * 3;
                ensure!(
                    rgb[at..at + 3].iter().all(|v| *v <= 12),
                    "preview crop or turn differs from main image"
                );
            }
        }
    }
    let stride = jpeg_input::packed_len(w as usize, 3)?;
    let row_bytes = jpeg_input::packed_len(cw as usize, 3)?;
    for row in 0..ch as usize {
        let at = (row + y as usize) * stride + x as usize * 3;
        rgb.copy_within(at..at + row_bytes, row * row_bytes);
    }
    rgb.truncate(jpeg_input::packed_len(ch as usize, row_bytes)?);
    Ok((rgb, cw, ch))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::head::{DateState, EmbeddedKind};
    use std::io::Cursor;
    fn jpg(w: u32, h: u32, gamut: falcon_color::Gamut) -> Vec<u8> {
        let pixels = [64, 160, 224].repeat(w as usize * h as usize);
        crate::encode_jpeg(
            &pixels,
            w,
            h,
            98,
            falcon_color::icc_bytes_for_gamut(gamut).as_deref(),
        )
        .unwrap()
    }
    fn shared_preview_in<R: Read + Seek>(file: &mut R, len: u64, facts: &HeadFacts,
        target: CoverSize, soft: Option<&mut dyn FnMut(Frame)>) -> Option<Frame> {
        let mut publish = soft.map(|emit| move |frame| { emit(frame); Ok(()) });
        let soft = publish.as_mut().map(|emit| emit as &mut dyn FnMut(Frame) -> Result<()>);
        shared_candidates(file, len, facts, target, soft, None).unwrap().map(|(base, _)| base)
    }

    struct RangeReader {
        inner: Cursor<Vec<u8>>,
        allowed: std::ops::Range<u64>,
        read: u64,
        calls: usize,
    }
    impl Read for RangeReader {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            let at = self.inner.position();
            assert!(
                at >= self.allowed.start && at + out.len() as u64 <= self.allowed.end,
                "read escaped the embedded range"
            );
            let n = self.inner.read(out)?;
            self.read += n as u64;
            self.calls += 1;
            Ok(n)
        }
    }
    impl Seek for RangeReader {
        fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
            self.inner.seek(to)
        }
    }

    #[test]
    fn camera_picture_uses_the_verified_native_size_and_shares_the_thumbnail_read() {
        let gamut = falcon_color::Gamut::DisplayP3;
        let bytes = jpg(513, 342, gamut);
        let len = bytes.len() as u64;
        let mut facts = HeadFacts { kind_by_bytes: Some(crate::SrcKind::Jpeg),
            embedded: vec![EmbeddedImage { what: EmbeddedKind::MpfImage,
                range: 0..len, dims: None }], ..Default::default() };
        facts.preview.main_dims = Some((6000, 4000));
        let expected = shared_preview_in(&mut Cursor::new(&bytes), len, &facts, CoverSize::Long(256), None).unwrap();
        let mut reader = RangeReader { inner: Cursor::new(bytes), allowed: 0..len, calls: 0, read: 0 };
        let (picture, base, ()) = camera_picture_in(&mut reader, len, &facts, true, 32 << 20, |_| Some(())).unwrap().unwrap();
        assert_eq!((picture.w, picture.h, picture.gamut), (513, 342, gamut));
        assert_eq!(base.unwrap().rgba, expected.rgba);
        assert_eq!(reader.read, len);
        facts.software = Some("Lightroom".into());
        assert!(camera_picture_in(&mut reader, len, &facts, false, 32 << 20, |_| Some(())).unwrap().is_none());
    }

    #[test]
    fn shared_pair_and_camera_stop_on_allocation_failure() {
        // Both requests use the full DCT stop for the 256 and 512 outputs. The first
        // output reservation is the paired reader's copy, before either output is published.
        let data = jpg(512, 320, falcon_color::Gamut::Srgb);
        let end = data.len() as u64;
        let mut facts = HeadFacts { kind_by_bytes: Some(crate::SrcKind::Jpeg),
            embedded: vec![
                EmbeddedImage { what: EmbeddedKind::MpfImage, range: 0..end, dims: Some((512, 320)) },
                EmbeddedImage { what: EmbeddedKind::MpfImage, range: end..2*end, dims: Some((512, 320)) },
            ], ..Default::default() };
        facts.preview.main_dims = Some((512, 320));
        for camera in [false, true] {
            for site in [None, Some("input"), Some("metadata"), Some("output")] {
                // Any retry using the second candidate fails the range assertion; a retry on
                // the first candidate would succeed because allocation injection is one-shot.
                let mut reader = RangeReader { inner: Cursor::new(data.clone()), allowed: 0..end, read: 0, calls: 0 };
                crate::jpeg_stream_tests::FAIL.set(site);
                let result = if camera {
                    camera_picture_in(&mut reader, 2*end, &facts, true, 32 << 20, |_| Some(()))
                        .map(|pair| pair.is_some_and(|(_, base, ())| base.is_some()))
                } else {
                    shared_candidates(&mut reader, 2*end, &facts, CoverSize::Long(256), None, Some(CoverSize::Long(512)))
                        .map(|pair| pair.is_some_and(|(_, larger)| larger.is_some()))
                };
                assert_eq!(crate::jpeg_stream_tests::FAIL.get(), None);
                if site.is_some() {
                    assert_eq!(result.unwrap_err().downcast_ref::<crate::DecodeError>(), Some(&crate::DecodeError::Oom));
                } else {
                    assert!(result.unwrap(), "the same candidate produces both frames");
                }
            }
        }
    }

    #[test]
    fn dual_stop_codec_pressure_reaches_the_paired_selector() {
        use jpeg_decoder::allocation_probe::{FAIL, PARALLEL};
        let data = jpg(1620, 1080, falcon_color::Gamut::Srgb);
        let end = data.len() as u64;
        let mut facts = HeadFacts { kind_by_bytes: Some(crate::SrcKind::Jpeg),
            embedded: vec![
                EmbeddedImage { what: EmbeddedKind::MpfImage, range: 0..end, dims: Some((1620, 1080)) },
                EmbeddedImage { what: EmbeddedKind::MpfImage, range: end..2*end, dims: Some((1620, 1080)) },
            ], ..Default::default() };
        facts.preview.main_dims = Some((6000, 4000));
        // A single Rayon thread runs both the real parallel callbacks and the one-shot probe.
        rayon::ThreadPoolBuilder::new().num_threads(1).build().unwrap().install(|| {
            for parallel in [false, true] {
                PARALLEL.set(Some(parallel));
                for (site, skip) in [("preview AC lookup", 0), ("coefficient row", 0),
                    ("component plane", 0), ("component plane", 1), ("packed output", 0),
                    ("packed output", 1), ("upsampling row", 0)] {
                    FAIL.set(Some((site, skip)));
                    let mut reader = RangeReader { inner: Cursor::new(data.clone()), allowed: 0..end, read: 0, calls: 0 };
                    let result = shared_candidates(&mut reader, 2*end, &facts, CoverSize::Long(256),
                        None, Some(CoverSize::Long(768)));
                    assert_eq!(FAIL.get(), None, "{site}/{skip} was reached");
                    assert_eq!(result.err().and_then(|e| e.downcast::<crate::DecodeError>().ok()),
                        Some(crate::DecodeError::Oom));
                }
            }
        });
        let (base, larger) = paired_jpeg(&data, 256, 768).unwrap();
        assert_ne!((base.1, base.2), (larger.1, larger.2));
    }

    #[test]
    fn camera_picture_fit_rules_use_device_fit_and_the_actual_faster_rung() {
        assert!(camera_final(1620, 1620, 8064, 2880, true, false));
        assert!(!camera_final(1620, 1621, 8064, 2880, true, false));
        assert!(camera_final(1620, 1620, 8064, 2880, false, false));
        assert!(!camera_final(1620, 2500, 8064, 2880, false, false));
        assert!(camera_final(2017, 2500, 8065, 2880, false, false));
        assert!(!camera_final(2016, 2500, 8065, 2880, false, false));
        assert!(camera_final(513, 3840, 8065, 4096, true, true));
    }

    fn exif_segment(jpeg: &[u8], tiff: &[u8]) -> Vec<u8> {
        let mut bytes = vec![0xff, 0xd8, 0xff, 0xe1];
        bytes.extend_from_slice(&((tiff.len() + 8) as u16).to_be_bytes());
        bytes.extend_from_slice(b"Exif\0\0");
        bytes.extend_from_slice(tiff);
        bytes.extend_from_slice(&jpeg[2..]);
        bytes
    }

    #[test]
    fn shared_preview_reads_one_covering_range_and_keeps_unrotated_source_colour() {
        use falcon_color::Gamut;
        let silent = crate::encode_jpeg_rgb(&[50, 110, 170].repeat(384 * 256), 384, 256, 90).unwrap();
        // A header-only master is enough: only the candidate entropy may ever be read.
        let soft = jpg(48, 32, Gamut::Srgb);
        let mut facts = HeadFacts { kind_by_bytes: Some(crate::SrcKind::Jpeg),
            orientation: Some(6), ..Default::default() };
        facts.preview.main_dims = Some((6000, 4000));
        facts.preview.parent_gamut = Some(Gamut::AdobeRgb);
        let explicit_srgb = exif_segment(&silent, &crate::in_camera_adobe_rgb_tests::exif_tiff(1, None));
        for (preview, want) in [(silent.clone(), Gamut::AdobeRgb), (explicit_srgb, Gamut::Srgb),
            (jpg(384, 256, Gamut::DisplayP3), Gamut::DisplayP3)] {
            let bytes = [soft.as_slice(), &preview].concat();
            let len = bytes.len() as u64;
            let cover = soft.len() as u64..len;
            facts.embedded = vec![
                EmbeddedImage { what: EmbeddedKind::ExifThumbnail, range: 0..cover.start, dims: Some((48,32)) },
                EmbeddedImage { what: EmbeddedKind::MpfImage, range: cover.clone(), dims: Some((384,256)) },
            ];
            let mut reader = RangeReader { inner: Cursor::new(bytes), allowed: cover, read: 0, calls: 0 };
            let frame = shared_preview_in(&mut reader, len, &facts, CoverSize::Long(256), None).unwrap();
            assert_eq!((frame.w, frame.h, frame.gamut), (256, 170, want));
            assert_eq!(reader.read, preview.len() as u64);
            // A Library subscriber receives the small preview without changing the covering result.
            reader.allowed.start = 0;
            let mut count = 0;
            let covering = shared_preview_in(&mut reader, len, &facts, CoverSize::Long(256), Some(&mut |f| {
                count += 1; assert_eq!((f.w, f.h), (48,32));
            })).unwrap();
            assert_eq!(count, 1);
            assert_eq!(covering.rgba, frame.rgba);
        }
        facts.preview.colour_unread = true;
        assert!(shared_gamut(&silent, &facts).is_err());
        facts.preview.colour_unread = false;
        // A separately timestamped preview predates its edited parent, even if its shape still fits.
        let mut tiff = b"II*\0\x08\0\0\0\x01\0\x32\x01\x02\0\x14\0\0\0\x1a\0\0\0\0\0\0\0".to_vec();
        let stamp = format!("{:04}:{:02}:{:02} {:02}:{:02}:{:02}", 2000, 1, 2, 3, 4, 5);
        tiff.extend_from_slice(stamp.as_bytes()); tiff.push(0);
        let stamped = exif_segment(&silent, &tiff);
        facts.preview.modified = Some(20000102030406);
        assert!(shared_gamut(&stamped, &facts).is_err());
        facts.preview.modified = Some(20000102030405);
        assert_eq!(shared_gamut(&stamped, &facts).unwrap(), Gamut::AdobeRgb);
        assert!(edited_preview(Some("ImageMagick")));
    }

    /// The two sizes are independently reconstructed from one bounded JPEG read. Changing
    /// the IDCT scale, gamut, fitting or turn for either result disagrees with the ordinary door.
    #[test]
    fn paired_preview_matches_both_independent_sizes_and_keeps_early_soft() {
        let (w, h) = (1620, 1080);
        let rgb: Vec<_> = (0..w*h*3).map(|i| ((i ^ (i >> 5) ^ (i >> 9)) & 255) as u8).collect();
        let gamut = falcon_color::Gamut::DisplayP3;
        let profile = falcon_color::icc_bytes_for_gamut(gamut);
        let large = crate::encode_jpeg(&rgb, w, h, 88, profile.as_deref()).unwrap();
        let small = jpg(60, 40, gamut);
        let start = small.len() as u64;
        let data = [small, large].concat();
        let len = data.len() as u64;
        let mut facts = HeadFacts { kind_by_bytes: Some(crate::SrcKind::Jpeg), orientation: Some(6),
            embedded: vec![
                EmbeddedImage { what: EmbeddedKind::ExifThumbnail, range: 0..start, dims: Some((60,40)) },
                EmbeddedImage { what: EmbeddedKind::MpfImage, range: start..len, dims: Some((w,h)) },
            ], ..Default::default() };
        facts.preview.main_dims = Some((6000, 4000));
        let independent = |target| shared_preview_in(&mut Cursor::new(&data), len, &facts, CoverSize::Long(target), None).unwrap();
        let base = independent(256);
        for target in [512, 1024] {
            let mut reader = RangeReader { inner: Cursor::new(data.clone()), allowed: 0..len, read: 0, calls: 0 };
            let mut soft = 0;
            let (got, larger) = shared_candidates(&mut reader, len, &facts, CoverSize::Long(256), Some(&mut |f| {
                soft += 1; assert_eq!((f.w, f.h), (60,40)); Ok(())
            }), Some(CoverSize::Long(target))).unwrap().unwrap();
            let larger = larger.expect("both sizes accepted from the same range");
            let want = independent(target);
            assert_eq!(reader.read, len, "each selected range read only once");
            assert_eq!(soft, 1);
            for (actual, expected) in [(&got, &base), (&larger, &want)] {
                assert_eq!((actual.gamut, actual.w, actual.h), (gamut, expected.w, expected.h));
                assert!(actual.rgba == expected.rgba, "paired pixels equal an independent decode");
                assert!(actual.w > actual.h, "source stays unrotated");
                let side = actual.w.max(actual.h);
                let (rgb, w, h) = decode_preview_rgb(std::io::Cursor::new(&data[start as usize..]), side, false).unwrap();
                let (rgb, _, _) = crate::resize_to_long(rgb, w, h, side).unwrap();
                assert!(actual.rgba == crate::rgb_to_rgba(&rgb), "preview AC lookup equals ordinary 8-bit table");
            }
        }
        let (still_base, too_small) = shared_candidates(&mut Cursor::new(&data), len, &facts,
            CoverSize::Long(256), None, Some(CoverSize::Long(2048))).unwrap().unwrap();
        assert!(still_base.rgba == base.rgba && too_small.is_none());
    }
    /// Falsifiers: seek zero/read the whole file; use the master's gamut; omit the main-image turn;
    /// bypass coverage/aspect checks; accept a preview from an editor; crop non-black picture edges.
    #[test]
    fn b3_embedded_range_colour_orientation_and_declines() {
        use falcon_color::Gamut;
        let data = jpg(384, 256, Gamut::DisplayP3);
        let start = 123456;
        let mut whole = vec![17; start];
        whole.extend_from_slice(&data);
        whole.extend_from_slice(&[23; 8192]);
        let image = EmbeddedImage {
            what: EmbeddedKind::MpfImage,
            range: start as u64..(start + data.len()) as u64,
            dims: Some((384, 256)),
        };
        let mut r = RangeReader {
            inner: Cursor::new(whole),
            allowed: image.range.clone(),
            read: 0,
            calls: 0,
        };
        let facts = HeadFacts {
            date: DateState::KnownAbsent,
            stored_dims: Some((6000, 4000)),
            orientation: Some(6),
            ..HeadFacts::default()
        };
        let len = r.inner.get_ref().len() as u64;
        let frame = embedded(&mut r, len, &image, &facts, 128, false).unwrap();
        assert_eq!((frame.w, frame.h), (85, 128));
        assert_eq!(frame.gamut, Gamut::DisplayP3);
        assert!(r.read <= 2 * data.len() as u64);
        assert!(embedded(&mut r, len, &image, &facts, 512, false).is_err());
        assert!(embedded(&mut r, len, &image, &facts, 512, true).is_ok());
        let mut bad = facts.clone();
        bad.software = Some("Adobe Photoshop".into());
        assert!(embedded(&mut r, len, &image, &bad, 128, false).is_err());
        bad = facts.clone();
        bad.stored_dims = Some((4000, 6000));
        assert!(embedded(&mut r, len, &image, &bad, 128, false).is_err());
        bad.stored_dims = None;
        assert!(embedded(&mut r, len, &image, &bad, 128, false).is_err());
        let mut padded = vec![0; 120 * 120 * 3];
        for row in 20..100 {
            for col in 0..120 {
                padded[(row * 120 + col) * 3..(row * 120 + col) * 3 + 3]
                    .copy_from_slice(&[80, 160, 220]);
            }
        }
        let (crop, w, h) = crop_padding(padded.clone(), 120, 120, (6000, 4000)).unwrap();
        assert_eq!((w, h), (120, 80));
        assert_eq!(crop, [80, 160, 220].repeat(120 * 80));
        padded[0] = 200;
        assert!(crop_padding(padded, 120, 120, (6000, 4000)).is_err());
        let mut bad_image = image.clone();
        bad_image.range.end = len + 1;
        assert!(embedded(&mut r, len, &bad_image, &facts, 128, false).is_err());
    }

    /// Falsifier: restore the unbuffered stream, reread the colour prefix, or allow read-ahead
    /// beyond the embedded range. The pixel reference uses Cursor at the same covering DCT stop.
    #[test]
    fn embedded_stream_reads_are_bounded_blocks_with_identical_pixels() {
        let (w, h) = (1620u32, 1080u32);
        let mut seed = 0x45dec0deu32;
        let rgb: Vec<_> = (0..w as usize * h as usize * 3).map(|_| {
            seed ^= seed << 13; seed ^= seed >> 17; seed ^= seed << 5;
            seed as u8
        }).collect();
        let data = crate::encode_jpeg_rgb(&rgb, w, h, 90).unwrap();
        assert!(data.len() > 512 * 1024, "exercise the bounded stream after the prefix");
        let start = 73usize;
        let image = EmbeddedImage { what: EmbeddedKind::MpfImage,
            range: start as u64..(start + data.len()) as u64, dims: Some((w,h)) };
        let mut whole = vec![17; start]; whole.extend_from_slice(&data); whole.extend_from_slice(&[23;8192]);
        let len = whole.len() as u64;
        let mut reader = RangeReader { inner: Cursor::new(whole), allowed: image.range.clone(), read: 0, calls: 0 };
        let facts = HeadFacts { stored_dims: Some((6000,4000)), orientation: Some(6), ..HeadFacts::default() };
        let actual = embedded(&mut reader, len, &image, &facts, 256, false).unwrap();

        let mut reference = jpeg_decoder::Decoder::new(Cursor::new(&data));
        let (rw, rh) = reference.scale(512,512).unwrap();
        let pixels = reference.decode().unwrap();
        let rgb = crate::to_rgb(pixels, reference.info().unwrap().pixel_format).unwrap();
        let (rgb, rw, rh) = crate::resize_to_long(rgb, u32::from(rw), u32::from(rh), 256).unwrap();
        let (rgba, rw, rh) = crate::rotate_rgba(&crate::rgb_to_rgba(&rgb), rw, rh, crate::orientation_to_turns(6));
        assert_eq!((actual.w, actual.h), (rw,rh));
        assert_eq!(actual.rgba, rgba, "buffering must not change even one pixel");
        assert_eq!(actual.gamut, falcon_color::Gamut::Srgb);
        assert!(reader.read <= data.len() as u64, "read the colour prefix once");
        let block_limit = 1 + data.len().saturating_sub(512*1024).div_ceil(128*1024) + 1;
        assert!(reader.calls <= block_limit, "entropy bytes must not become filesystem calls");
        // JPEG permits a tail after EOI. This reaches the bounded large-preview strategy without
        // changing the picture or allocating a second uncompressed camera image.
        let mut large = data.clone(); large.resize(4*1024*1024+1,0);
        let mut image = image;
        image.range = 0..large.len() as u64;
        let mut stream = RangeReader { inner:Cursor::new(large),allowed:image.range.clone(),read:0,calls:0 };
        let streamed = embedded(&mut stream,image.range.end,&image,&facts,256,false).unwrap();
        assert_eq!(streamed.rgba,actual.rgba,"streaming and contiguous readers use identical bytes");
        assert!(stream.read <= image.range.end);
        assert!(stream.calls <= 2 + (image.range.end as usize).div_ceil(128*1024));
    }

    /// Reopening the file by path loses the thumbnail after its directory entry is removed.
    #[test]
    fn header_handle_serves_embedded_pixels_without_reopening_picture() {
        let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("falcon-open-picture-{}-{nonce}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("generated.jpg");
        let bytes = jpg(384, 256, falcon_color::Gamut::Srgb);
        std::fs::write(&path, &bytes).unwrap();
        let mut file = std::fs::File::open(&path).unwrap();
        let mut facts = crate::head::read_open_file_facts(&path, crate::head::FileRole::Finished, &mut file);
        assert_eq!(facts.stored_dims, Some((384,256)));
        std::fs::remove_file(&path).unwrap();
        // A synthetic embedded range using the generated JPEG itself avoids camera fixtures.
        facts.embedded = vec![EmbeddedImage { what: EmbeddedKind::ExifThumbnail,
            range: 0..bytes.len() as u64, dims: Some((384,256)) }];
        let shot = crate::Shot { id: 0, name: String::new(), has_raw: false, has_jpg: true,
            raw: None, jpg: Some(path), kind: crate::SrcKind::Jpeg, sniffed: None, cloud_placeholder: false };
        let mut sharp = 0;
        decode_with_target_from_file(&shot, &facts, Some(file), |_| 128, |ready, frame| {
            if ready { sharp += 1; assert_eq!(frame.w.max(frame.h), 128); }
            true
        }).unwrap();
        assert_eq!(sharp, 1);
        std::fs::remove_dir(&dir).unwrap();
    }
}
