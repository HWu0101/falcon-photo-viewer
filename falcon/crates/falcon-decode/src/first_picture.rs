//! A one-shot, synchronous offer from the worker already making the proper
//! picture. The consumer owns publication. Skipping the offer never changes
//! the requested decoder stop, filter or fallback.
use crate::*;
use roll_thumb::Frame;
use std::sync::atomic::Ordering;

type Size = (u32, u32);
pub(super) struct First<'a> {
    pub shot: &'a Shot,
    pub cap: u32,
    pub limit: u32,
    pub gamut: Option<falcon_color::Gamut>,
    pub emit: &'a mut dyn FnMut(Size, Frame),
}

impl First<'_> {
    pub fn wants(&self, (w, h): Size) -> bool {
        self.cap != 0 && w.max(h) > self.cap && !stopped()
    }

    pub fn rgb(&mut self, source: Size, rgb: Vec<u8>, w: u32, h: u32) -> Result<()> {
        if !self.wants(source) {
            return Ok(());
        }
        let (rgb, w, h) = resize_to_long(rgb, w, h, self.limit)?;
        let gamut = match self.gamut {
            Some(gamut) => gamut,
            None => try_shot_source_gamut(self.shot)?,
        };
        let frame = Frame { rgba: try_rgb_to_rgba(&rgb)?, w, h, gamut };
        if !stopped() {
            (self.emit)(source, frame);
        }
        Ok(())
    }
}

fn stopped() -> bool {
    admission::stop().is_some_and(|stop| stop.load(Ordering::Acquire))
}

/// For a finished photo only, after the ordinary camera-picture lookup.
/// The worker keeps its grant and stop signal until the regular reply.
pub fn browse(
    shot: &Shot,
    dim: u32,
    sup: bool,
    cap: u32,
    mut emit: impl FnMut(Size, Frame),
) -> Result<Option<BrowseFrame>> {
    let mut first = First { shot, cap, limit: dim, gamut: None, emit: &mut emit };
    browse_frame_inner_first(shot, dim, sup, Lane::Fast, false, Some(&mut first))
}

/// Another admitted worker is already making the target. Leave its
/// subscription in place and use only a separate, short TIFF read.
pub fn while_sharing(shot: &Shot, long: u32, cap: u32, mut emit: impl FnMut(Size, Frame)) {
    if let Some(path) = shot.jpg.as_deref() {
        tiff(path, long, &mut First { shot, cap, limit: long, gamut: None, emit: &mut emit }, None);
    }
}

#[cfg(test)]
thread_local! {pub(super) static SAMPLES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };}

// A thumbnail indexed by the JPEG head is too small for the
// camera-picture route. Never compete with one of its larger candidates.
pub(super) fn jpeg_head(first: &mut First<'_>, input: &admission::Input) -> Result<bool> {
    let head = &input.head;
    let facts = &head.facts;
    let Some(source) = facts.preview.main_dims.filter(|&s| first.wants(s)) else { return Ok(false) };
    if roll_thumb::can_try_shared_preview(facts)
        && facts.embedded.iter().all(|p| p.dims.is_some_and(|(w, h)| w.max(h) <= 256))
    {
        let mut cursor = Cursor::new(&head.prefix);
        let smaller = |(w, h): (u32, u32)| w.max(h) < first.limit;
        let stored = if facts.embedded.iter().all(|p| p.range.end <= head.prefix.len() as u64) {
            roll_thumb::first_stored(&mut cursor, facts, head.prefix.len() as u64, head.version.len / 4, smaller)?
        } else {
            roll_thumb::first_stored(&mut &input.file, facts, head.version.len, head.version.len / 4, smaller)?
        };
        if let Some(frame) = stored {
            head.version.check(&input.file)?;
            if !stopped() {
                (first.emit)(source, frame);
            }
            return Ok(true);
        }
    }
    if matches!(facts.preview.layout, admission::Layout::Jpeg { progressive: true, .. }) {
        if let (Some(path), Some(colour)) = (first.shot.jpg.as_deref(), try_jpeg_colour_segments_in(&head.prefix)?)
        {
            if colour.complete && colour.complete_icc {
                first.gamut = Some(resolve_source_gamut_noting(&try_into_jpeg_color_tag(colour)?, path));
            }
        }
    }
    Ok(false)
}

type RenderDc<'a> = dyn Fn() -> std::result::Result<Vec<u8>, jpeg_decoder::Error> + 'a;
pub(super) fn jpeg<'a, 'b: 'a>(
    first: &'a mut First<'b>,
    info: jpeg_decoder::ImageInfo,
    file: &'a std::fs::File,
    version: jpeg_input::Version,
) -> Option<impl FnMut(&RenderDc<'_>) + 'a + use<'a, 'b>> {
    use std::io::Seek;
    let source = (u32::from(info.width), u32::from(info.height));
    if !first.wants(source) {
        return None;
    }
    Some(move |render: &RenderDc<'_>| {
        let mut handle = file;
        if stopped() || handle.stream_position().map_or(true, |end| end > version.len / 4) {
            return;
        }
        let (w, h) = (source.0.div_ceil(8), source.1.div_ceil(8));
        // Padded component planes, packed pixels, conversion and RGBA handoff.
        let Ok(_room) = admission::claim("JPEG first scans", u64::from(w + 4) * u64::from(h + 4) * 16) else {
            return;
        };
        let Ok(pixels) = render() else {
            return;
        };
        if version.check(file).is_err() || stopped() {
            return;
        }
        if let Ok(rgb) = to_rgb(pixels, info.pixel_format) {
            let _ = first.rgb(source, rgb, w, h);
        }
    })
}

/// Bytes still needed for a complete low-frequency picture, or no short
/// offer. A loading render alone is not proof that all the groups arrived.
/// Use actual group lengths so container boxes count against the same
/// quarter-file budget as the progressive JPEG reader.
pub(super) fn jxl_more(image: &jxl_oxide::JxlImage, fed: u64, budget: u64) -> Option<u64> {
    use jxl_oxide::frame::{Encoding, FrameType};
    let left = budget.checked_sub(fed)?;
    let Some(frame) = image.frame(0) else {
        return (left > 0).then_some(left.min(fed.max(1)));
    };
    let header = frame.header();
    let toc = frame.toc();
    let lf_frame = header.frame_type == FrameType::LfFrame;
    if lf_frame {
        // A separate LF frame is upsampled with opaque alpha by jxl-render.
        if !image.image_header().metadata.ec_info.is_empty() || image.frame(1).is_some() {
            return None;
        }
    } else if header.frame_type != FrameType::RegularFrame
        || header.encoding != Encoding::VarDct
        || !header.is_keyframe()
        || header.have_crop
        || frame.is_loading_done()
    {
        return None;
    } else if toc.is_single_entry() {
        // The header gives no inner offsets in a single combined group.
        // Probe once at the budget, then require a complete LF parse below.
        return Some(left);
    }

    // jxl-oxide re-exports Frame but not TocGroupKind. Its Ord is the
    // logical order (LF global, every LF group, HF global, passes).
    // The file may permute those groups. Stop at the last required one
    // in file order, including any intervening groups.
    let mut groups: Vec<_> = toc.iter_bitstream_order().collect();
    let end = if lf_frame {
        usize::MAX
    } else {
        let (lf, _, _) = groups.select_nth_unstable_by_key(1 + header.num_lf_groups() as usize, |g| g.kind);
        lf.iter().map(|g| g.offset).max()?
    };
    let remaining = groups.iter().filter(|g| g.offset <= end).try_fold(0u64, |total, g| {
        let loaded = frame.data(g.kind)?.len() as u64;
        total.checked_add(u64::from(g.size).checked_sub(loaded)?)
    })?;
    (remaining <= left).then_some(remaining)
}

fn jxl_complete(frame: &jxl_oxide::Frame) -> Option<()> {
    let single = frame.toc().is_single_entry();
    if frame.header().frame_type == jxl_oxide::frame::FrameType::LfFrame
        || (!single && frame.image_header().metadata.ec_info.is_empty())
    {
        return Some(());
    }
    // Extra planes (including alpha) may be stored with the later detail
    // passes. A partial modular plane could turn opaque areas white.
    let mut global = frame.try_parse_lf_global::<i32>()?.ok()?;
    if global.gmodular.is_partial() {
        return None;
    }
    let mut modular = global.gmodular.modular.image_mut();
    let mut groups = modular.as_mut().map(|m| m.prepare_groups(frame.pass_shifts())).transpose().ok()?;
    if groups.as_ref().is_some_and(|g| g.pass_groups.iter().flatten().any(|p| !p.is_empty())) {
        return None;
    }
    if single {
        let lf = frame
            .try_parse_lf_group::<i32>(
                global.vardct.as_ref(),
                global.gmodular.ma_config.as_ref(),
                groups.as_mut().and_then(|g| g.lf_groups.pop()),
                0,
            )?
            .ok()?;
        if lf.partial {
            return None;
        }
    }
    Some(())
}

pub(super) fn jxl(
    image: &mut jxl_oxide::JxlImage,
    first: &mut First<'_>,
    stop: Option<&AtomicBool>,
    encoded: u64,
) -> Result<()> {
    let source = (image.width(), image.height());
    let (w, h) = long_fit(source.0, source.1, first.limit).unwrap_or(source);
    // jxl_render and the same AllocTracker cover the grids and sample
    // buffer sequentially. Only the fitted handoff can outlive this render.
    let _room = admission::raster("JPEG XL first picture", w, h, 4, 0)?;
    if image.frame(0).and_then(|f| jxl_complete(f)).is_none() {
        return Ok(());
    }
    check_zoom_stop(stop)?;
    let render = image.render_loading_frame().map_err(jxl_failure)?;
    let (pixels, sw, sh) = jxl_pixels(image, &render, Keep::NONE, stop)?;
    drop(render);
    if (sw, sh) == source && !stopped() {
        if let Some(path) = first.shot.jpg.as_deref() {
            let tag = jxl_tag_from(image.original_icc(), jxl_cicp_name(image));
            // The normal bounded metadata probe may fall back to sRGB when
            // an encoded group extends past its allocation limit. Share its
            // verdict for wide colour in that case, even if this full decoder
            // could read more. No extra probe for the usual sRGB picture.
            let gamut = resolve_source_gamut_noting(&tag, path);
            first.gamut = Some(if encoded > JXL_HEADER_PROBE_BYTES as u64 && gamut != falcon_color::Gamut::Srgb {
                try_shot_source_gamut(first.shot)?
            } else {
                gamut
            });
        }
        first.rgb(source, pixels.into_rgb8()?, sw, sh)?;
    }
    Ok(())
}

pub(super) fn adam7(reader: &mut png::Reader<PngInput>, buf: &mut [u8], first: &mut First<'_>) -> Result<()> {
    let source = (reader.info().width, reader.info().height);
    let channels = reader.output_color_type().0.samples();
    let stride = source.0 as usize * channels;
    let (w, h) = (source.0.div_ceil(8), source.1.div_ceil(8));
    let stop = admission::stop();
    let mut line = 0;
    while let Some(row) = reader.next_interlaced_row()? {
        check_zoom_stop(stop.as_deref())?;
        let png::InterlaceInfo::Adam7(pass) = row.interlace() else { anyhow::bail!("missing PNG pass") };
        png::expand_interlaced_row(buf, stride, row.data(), pass, (channels * 8) as u8);
        #[cfg(test)]
        SAMPLES.set(SAMPLES.get() + row.data().len() / channels);
        line += 1;
        if line == h {
            // The first pass now occupies every eighth pixel of every eighth
            // row of the final buffer. The next call continues the same inflater.
            let _ = (|| -> Result<()> {
                let _room = admission::raster("PNG first pass", w, h, 10, 0)?;
                let mut rgb = streaming_rgb8::filled(w as usize * h as usize * 3, 0u8)?;
                for (out, src) in rgb.chunks_exact_mut(w as usize * 3).zip(buf.chunks_exact(stride).step_by(8)) {
                    check_zoom_stop(stop.as_deref())?;
                    for (dst, p) in out.chunks_exact_mut(3).zip(src.chunks_exact(channels).step_by(8)) {
                        if channels == 3 {
                            dst.copy_from_slice(p);
                        } else {
                            still_rows::convert(p, channels, dst);
                        }
                    }
                }
                if let Some(path) = first.shot.jpg.as_deref() {
                    first.gamut = Some(resolve_source_gamut_noting(&png_tag(reader.info()), path));
                }
                first.rgb(source, rgb, w, h)
            })();
        }
    }
    Ok(())
}

// A separate TIFF read never joins the shared main pass or claims one of its
// output slots. In particular a corrupt small directory must not fall back to
// decoding the whole original just to provide a temporary picture.
pub(super) fn tiff(path: &Path, long: u32, first: &mut First<'_>, library: Option<&head::HeadFacts>) {
    let job = admission::tiff_first(path);
    if job.as_ref().is_some_and(|j| j.size.ready()) {
        return;
    }
    let input = admission::take(path);
    let facts = library
        .or_else(|| input.as_ref().map(|i| &i.head.facts))
        .or_else(|| job.as_ref().map(|j| j.facts.as_ref()));
    if let Some(facts) = facts {
        let _ = tiff_read(path, long, first, library.is_none(), facts, input.as_ref(), job.as_ref());
    }
    if let Some(input) = input {
        admission::put(input);
    }
}

fn tiff_read(
    path: &Path,
    long: u32,
    first: &mut First<'_>,
    check_stored: bool,
    facts: &head::HeadFacts,
    input: Option<&admission::Input>,
    job: Option<&admission::TiffJob>,
) -> Result<()> {
    let preview = &facts.preview;
    let Some(source) = preview.sampling_dims().filter(|&s| first.wants(s)) else { return Ok(()) };
    let area = |(w, h): Size| u64::from(w) * u64::from(h);
    let proper = preview.level(long);
    let full = proper.map_or(source, |l| l.size);
    let enough = |size: Size| size.0.max(size.1) < long && area(size) <= area(full) / 4;
    let metadata = std::fs::metadata(path)?;
    if metadata_is_cloud_placeholder(&metadata) {
        return Ok(());
    }
    let version = jpeg_input::Version::from_metadata(metadata)?;
    if job.is_some_and(|j| j.stamp != (version.len, version.modified)) {
        return Ok(());
    }
    let bytes = proper.map_or(version.len, |l| l.encoded);
    let level = preview
        .levels
        .iter()
        .flat_map(|levels| levels.iter())
        .rev()
        .find(|l| enough(l.size) && l.encoded <= bytes / 4)
        .copied();
    let stored = check_stored && roll_thumb::can_try_shared_preview(facts);
    let sparse = proper.is_none() && tiff_bands::can_sample(preview, source);
    if level.is_none() && !stored && !sparse {
        return Ok(());
    }
    let opened;
    let (mut file, prefix) = if let Some(i) = input {
        if version != i.head.version {
            return Ok(());
        }
        (&i.file, i.head.prefix.as_slice())
    } else {
        opened = std::fs::File::open(path)?;
        (&opened, &[][..])
    };
    version.check(file)?;
    let valid = || {
        !stopped() && std::fs::metadata(path).and_then(jpeg_input::Version::from_metadata).ok() == Some(version)
    };
    if stored && level.is_none() {
        if let Some(frame) = roll_thumb::first_stored(&mut file, facts, version.len, bytes / 4, enough)? {
            if valid() {
                (first.emit)(source, frame);
            }
            return Ok(());
        }
    }
    if level.is_some() || sparse {
        let stop = admission::stop().unwrap_or_default();
        if let Some((rgb, w, h)) = tiff_bands::first(path, file, prefix, preview, level, &stop)? {
            version.check(file)?;
            let _room = admission::raster("TIFF first picture", w, h, 7, 0)?;
            if valid() {
                first.rgb(source, rgb, w, h)?;
            }
        }
    }
    Ok(())
}

/// A cold large tile can request the desired JPEG stop directly. A ready
/// shared base or an embedded preview takes priority in the caller.
pub fn progressive_tile(facts: &head::HeadFacts, cap: u32) -> bool {
    cap != 0
        && matches!(facts.preview.layout, admission::Layout::Jpeg { progressive: true, .. })
        && facts.preview.main_dims.is_some_and(|(w, h)| w.max(h) > cap)
        && !roll_thumb::can_try_shared_preview(facts)
}

pub fn jpeg_tile(
    shot: &Shot,
    file: Option<&mut std::fs::File>,
    reader: roll_thumb::ThumbnailReader,
    cap: u32,
    target: roll_thumb::CoverSize,
    shape: Option<Size>,
    mut emit: impl FnMut(Frame),
) -> Result<Frame> {
    let mut publish = |_, frame| emit(frame);
    let mut first = First { shot, cap, limit: 256, gamut: None, emit: &mut publish };
    let mut opened;
    let file = match file {
        Some(input) => input,
        None => {
            let path = shot.jpg.as_deref().context("missing finished picture")?;
            anyhow::ensure!(!file_is_cloud_placeholder(path), "picture is online-only");
            opened = std::fs::File::open(path)?;
            &mut opened
        }
    };
    let version = jpeg_input::Version::of(file)?;
    let long = target.side(shape);
    let (frame, _) = original_finished_jpeg_thumb(
        shot,
        file,
        Vec::new(),
        version,
        long,
        false,
        reader.compact,
        Some(&mut first),
    )?
    .context("expected a finished JPEG")?;
    if matches!(target, roll_thumb::CoverSize::Long(256)) {
        return Ok(frame);
    }
    let side = target.side(Some((frame.w, frame.h)));
    let (rgba, w, h) = try_downscale_rgba(frame.rgba, frame.w, frame.h, side)?;
    Ok(Frame { rgba, w, h, gamut: frame.gamut })
}

/// Called only on a cold Library base after the checked embedded candidates.
/// A TIFF uses a separate short read, so the caller then continues through the
/// ordinary shared band pass. Pass-based codecs return their final base here.
pub fn tile(
    shot: &Shot,
    facts: &head::HeadFacts,
    file: Option<&mut std::fs::File>,
    reader: roll_thumb::ThumbnailReader,
    cap: u32,
    kept: Option<&mut Option<KeptPicture>>,
    mut emit: impl FnMut(Frame),
) -> Result<Option<Frame>> {
    let Some(path) = shot.jpg.as_deref().filter(|_| shot.has_jpg && cap != 0) else { return Ok(None) };
    let kind = facts.kind_by_bytes.unwrap_or(shot.kind);
    if kind == SrcKind::Jpeg {
        return if progressive_tile(facts, cap) {
            jpeg_tile(shot, file, reader, cap, roll_thumb::CoverSize::Long(256), facts.preview.main_dims, emit)
                .map(Some)
        } else {
            Ok(None)
        };
    }
    let mut publish = |_, frame| emit(frame);
    let mut first = First { shot, cap, limit: 256, gamut: None, emit: &mut publish };
    let (px, w, h) = match kind {
        SrcKind::Tiff => {
            tiff(path, 256, &mut first, Some(facts));
            return Ok(None);
        }
        SrcKind::Jxl => {
            anyhow::ensure!(!file_is_cloud_placeholder(path), "picture is online-only");
            jxl_with_first(path, Keep::NONE, Some(&mut first))?
        }
        SrcKind::Png if facts.preview.adam7 => {
            png_with_first(png_reader(path, false)?, Keep::NONE, Some(&mut first))?
        }
        _ => return Ok(None),
    };
    #[cfg(any(test, feature = "thumbnail-test-probe"))]
    WHOLE_DECODES.set(WHOLE_DECODES.get() + 1);
    let picture = KeptPicture { pixels: KeptPixels::Whole(px.into_rgb8()?), w, h, path: shot.jpg.clone(), kind };
    let frame = picture.frame(256)?;
    if let Some(out) = kept {
        *out = Some(picture);
    }
    Ok(Some(Frame {
        rgba: frame.rgba,
        w: frame.w,
        h: frame.h,
        gamut: match first.gamut {
            Some(g) => g,
            None => try_frame_source_gamut(shot, frame.source)?,
        },
    }))
}
