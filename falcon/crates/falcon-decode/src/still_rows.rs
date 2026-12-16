//! Exact smaller stills. Keep the codec's sample order until the same RGB8 flattening
//! used by the whole-picture path. Orientation and colour stay with the usual callers.
use crate::{
    decode::DecodeError,
    guard_source_dims,
    jpeg_input::packed_len,
    long_fit, open_gif, over_white, png_reader,
    streaming_rgb8::{self, filled, Picture, Reducer},
    time_stage, Keep, Pixels, Result, SrcKind, Stage,
};
use anyhow::{ensure, Context};
use std::{
    fs::File,
    io::{BufReader, Read, Seek, SeekFrom},
    path::Path,
    sync::atomic::AtomicBool,
};

#[cfg(feature = "thumbnail-test-probe")]
thread_local! {
    #[doc(hidden)]
    pub static ROW_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
type Size = (u32, u32);
// Includes fixed buffered input and codec tables, excluding row-dependent space.
const GIF_STATE: usize = 128 * 1024;
const BMP_STATE: usize = 16 * 1024;

fn add(a: usize, b: usize) -> Result<usize> {
    Ok(a.checked_add(b).ok_or(DecodeError::Oom)?)
}
fn raster((w, h): Size, channels: usize) -> Result<usize> {
    packed_len(packed_len(w as usize, h as usize)?, channels)
}

fn png_scratch(width: u32) -> Result<usize> {
    add(512 * 1024, packed_len(width as usize, 64)?)
}
fn gif_scratch(width: u32, frame: usize) -> Result<usize> {
    add(GIF_STATE, add(packed_len(width as usize, 3)?, packed_len(frame, 5)?)?)
}
fn bmp_stride(width: u32, depth: u16) -> Result<usize> {
    packed_len(packed_len(width as usize, depth as usize)?.div_ceil(32), 4)
}
fn bmp_scratch(width: u32, depth: u16) -> Result<usize> {
    add(BMP_STATE, add(bmp_stride(width, depth)?, packed_len(width as usize, 3)?)?)
}

/// The Library already has these bytes. Keep scheduling facts separate from
/// display geometry. A short or unsupported header retains the previous price.
pub(super) fn layout(kind: SrcKind, input: &[u8]) -> Option<crate::admission::Layout> {
    let (source, scratch, channels) = match kind {
        SrcKind::Png if *input.get(28)? == 0 => {
            let w = u32::from_be_bytes(input.get(16..20)?.try_into().ok()?);
            let h = u32::from_be_bytes(input.get(20..24)?.try_into().ok()?);
            let mut chunks = input.get(33..)?;
            loop {
                match chunks.get(4..8)? {
                    b"IDAT" => break,
                    b"acTL" | b"fcTL" => return None,
                    _ => {
                        let len = u32::from_be_bytes(chunks[..4].try_into().ok()?);
                        chunks = chunks.get(12 + len as usize..)?;
                    }
                }
            }
            let channels = match input[25] { 0 => 4, 4 => 5, 6 => 7, _ => 3 };
            ((w, h), png_scratch(w).ok()?, channels)
        }
        SrcKind::Bmp => {
            let word = |at| Some(u32::from_le_bytes(input.get(at..at+4)?.try_into().ok()?));
            let short = |at| Some(u16::from_le_bytes(input.get(at..at+2)?.try_into().ok()?));
            let (w, h, depth) = match word(14)? {
                12 => (u32::from(short(18)?), u32::from(short(20)?), short(24)?),
                40.. if matches!(word(30)?, 0 | 3) => (word(18)?, (word(22)? as i32).unsigned_abs(), short(28)?),
                _ => return None,
            };
            ((w,h), bmp_scratch(w, depth).ok()?, 3)
        }
        SrcKind::Gif => {
            let mut decoder = gif::DecodeOptions::new().read_info(input).ok()?;
            let dims = (u32::from(decoder.width()), u32::from(decoder.height()));
            let first = decoder.next_frame_info().ok()??;
            if first.interlaced { return None; }
            (dims, gif_scratch(dims.0, first.width as usize).ok()?, 11)
        }
        _ => return None,
    };
    let whole = raster(source, channels).ok()?;
    Some(crate::admission::Layout::Rows { source, scratch, whole })
}

pub(super) fn plan<const N: usize>(source: Size, scratch: usize, whole: usize, longs: [u32; N])
    -> Result<Option<([Size; N], usize)>> {
    let mut targets = [(0, 0); N];
    for (size, long) in targets.iter_mut().zip(longs) {
        let Some(fit) = long_fit(source.0, source.1, long) else {
            return Ok(None);
        };
        *size = fit;
    }
    let peak = add(scratch, streaming_rgb8::peak_bytes(source, &targets)?)?;
    // Whole decoding peaks either in conversion or while resizing the
    // packed RGB source with completed outputs still live. Compare both,
    // so an almost-native target doesn't force a second huge allocation.
    let resizing = targets
        .iter()
        .try_fold(raster(source, 3)?, |bytes, &size| {
            add(bytes, raster(size, 3)?)
        })?;
    if peak >= whole.max(resizing) {
        return Ok(None);
    }
    Ok(Some((targets, peak)))
}

struct Request<F, const N: usize> {
    longs: [u32; N],
    accept: F,
}

impl<F: FnOnce(usize) -> bool, const N: usize> Request<F, N> {
    fn run(
        self,
        source: Size,
        scratch: usize,
        whole: usize,
        read: impl FnOnce(&mut dyn FnMut(&[u8]) -> Result<()>) -> Result<()>,
    ) -> Result<Option<[Picture; N]>> {
        let Some((targets, peak)) = plan(source, scratch, whole, self.longs)? else { return Ok(None); };
        let _pixels = crate::admission::claim("still rows and reduction", peak as u64)?;
        if !(self.accept)(peak) {
            return Err(DecodeError::Oom.into());
        }
        #[cfg(feature = "thumbnail-test-probe")]
        ROW_READS.set(ROW_READS.get() + 1);
        let stop = AtomicBool::new(false);
        let mut reducer = Reducer::new(source)?;
        for target in targets {
            reducer.subscribe(target, &stop)?;
        }
        let mut results = std::array::from_fn::<_, N, _>(|_| None);
        read(&mut |row| {
            reducer.push(row, &stop, |id, p| results[id] = Some(p))?;
            Ok(())
        })?;
        ensure!(
            results.iter().all(Option::is_some),
            "incomplete still reduction"
        );
        Ok(Some(results.map(Option::unwrap)))
    }
}

/// Decode the requested long sides together, in order, from one checked source.
/// None means use the existing whole-picture path (including full-size requests).
/// Before allocating pixels, accept receives the byte estimate including reducer
/// outputs and input rows. WebP includes its destination, frame/canvas and
/// raster scratch. Codec-private tables, compressed input and metadata remain
/// separate from this picture-buffer estimate.
pub fn scaled<const N: usize>(
    path: &Path,
    kind: SrcKind,
    longs: [u32; N],
    accept: impl FnOnce(usize) -> bool,
) -> Result<Option<[Picture; N]>> {
    read(path, kind, longs, accept, None, None)
}

// The ordinary one-size dispatch can finish a small file on the reader
// already open. A cost probe or a batch never implicitly admits a full read.
pub(super) fn single(path: &Path, kind: SrcKind, long: u32) -> Result<Option<[Picture; 1]>> {
    single_first(path, kind, long, None)
}

pub(super) fn single_first(path:&Path, kind:SrcKind, long:u32, first:Option<&mut crate::First<'_>>) -> Result<Option<[Picture;1]>> {
    read(path, kind, [long], |_| true, Some(|p| [p]), first)
}

#[derive(Clone, Copy)]
struct Fallback<const N: usize> {
    long: u32,
    wrap: Option<fn(Picture) -> [Picture; N]>,
}
impl<const N: usize> Fallback<N> {
    fn whole(
        self,
        read: impl FnOnce() -> Result<(Pixels, u32, u32)>,
    ) -> Result<Option<[Picture; N]>> {
        let Some(wrap) = self.wrap else {
            return Ok(None);
        };
        let (px, w, h) = read()?;
        #[cfg(any(test, feature = "thumbnail-test-probe"))]
        crate::WHOLE_DECODES.set(crate::WHOLE_DECODES.get() + 1);
        let (px, w, h) = crate::finish_source_keep(px, w, h, Some(self.long))?;
        Ok(Some(wrap(Picture {
            rgb: px.into_rgb8()?,
            size: (w, h),
        })))
    }
}

fn read<const N: usize>(
    path: &Path,
    kind: SrcKind,
    longs: [u32; N],
    accept: impl FnOnce(usize) -> bool,
    wrap: Option<fn(Picture) -> [Picture; N]>,
    first: Option<&mut crate::First<'_>>,
) -> Result<Option<[Picture; N]>> {
    if N == 0 || longs.contains(&0) {
        return Ok(None);
    }
    let fallback = Fallback {
        long: longs[0],
        wrap,
    };
    let request = Request { longs, accept };
    match kind {
        SrcKind::Png => {
            let mut reader = png_reader(path, false)?;
            let info = reader.info();
            let source = (info.width, info.height);
            guard_source_dims(source.0, source.1, "PNG")?;
            if info.interlaced || info.animation_control.is_some() || info.frame_control.is_some() {
                return fallback.whole(|| crate::png_with_first(reader, Keep::NONE, first));
            }
            let channels = reader.output_color_type().0.samples();
            // Inflate window, buffered input and unfilter history (including growth),
            // transformed row and optional RGB row. Raw samples are at most 8 bytes/pixel.
            let scratch = png_scratch(source.0)?;
            let reduced = request.run(
                source,
                scratch,
                raster(source, if channels == 3 { 3 } else { channels + 3 })?,
                |push| {
                    let mut rgb = filled(
                        if channels == 3 {
                            0
                        } else {
                            packed_len(source.0 as usize, 3)?
                        },
                        0,
                    )?;
                    // The terminal next_row also finishes the last IDAT, as next_frame does.
                    while let Some(row) = reader.next_row()? {
                        push(convert(row.data(), channels, &mut rgb))?;
                    }
                    Ok(())
                },
            )?;
            if reduced.is_some() {
                Ok(reduced)
            } else {
                fallback.whole(|| crate::png_from_reader(reader, Keep::NONE))
            }
        }
        SrcKind::Gif => {
            let (mut dec, w, h) = open_gif(path)?;
            // The old compositor keeps its canvas, its opaque output and
            // packed RGB together, even for a tiny first rectangle.
            let canvas = raster((w, h), 11)?;
            if canvas <= GIF_STATE || longs.iter().any(|&long| long >= w.max(h)) {
                return fallback.whole(|| crate::gif_from_reader(dec, w, h, Keep::NONE));
            }
            let frame = dec.next_frame_info()?.context("GIF has no frames")?;
            if frame.interlaced {
                return Ok(None);
            }
            let (left, top, fw, fh) = (
                frame.left as usize,
                frame.top as u32,
                frame.width as usize,
                frame.height as u32,
            );
            let row = packed_len(w as usize, 3)?;
            let sub = packed_len(fw, 4)?;
            let scratch = gif_scratch(w, fw)?;
            request.run((w, h), scratch, canvas, |push| {
                let mut rgb = filled(row, 255)?;
                let mut rgba = filled(sub, 0)?;
                let start = left.min(w as usize) * 3;
                // Consume clipped rows too. A transparent index leaves the initial white canvas.
                for y in 0..h.max(top + fh) {
                    if (top..top + fh).contains(&y) {
                        ensure!(dec.fill_buffer(&mut rgba)?, "short GIF frame");
                        convert(&rgba, 4, &mut rgb[start..]);
                    } else if y == top + fh {
                        rgb.fill(255);
                    }
                    if y < h {
                        push(&rgb)?;
                    }
                }
                Ok(())
            })
        }
        SrcKind::Webp => {
            let mut decoder = crate::webp_reader(path)?;
            let (w, h) = decoder.decoder.dimensions();
            guard_source_dims(w, h, "WebP")?;
            let alpha = decoder.decoder.has_alpha();
            // Opaque single-size reads already resize the decoder's own RGB destination.
            if !alpha && N == 1 {
                return fallback.whole(|| crate::webp_from_reader(decoder, Keep::NONE));
            }
            let bytes = decoder.decoder.output_buffer_size().ok_or(DecodeError::Oom)?;
            let row = if alpha { packed_len(w as usize, 3)? } else { 0 };
            let scratch = add(bytes, add(row, 8192)?)?;
            let whole = if alpha {
                raster((w, h), 7)?
            } else {
                packed_len(bytes, N)?
            };
            // Same codec work on either route. Animation may hold the first
            // rectangle and canvas together. Opaque VP8L uses an RGBA scratch.
            // VP8 decodes padded YUV planes, plus alpha when present.
            let codec = usize::try_from(decoder.scratch).map_err(|_| DecodeError::Oom)?;
            let reduced =
                request.run((w, h), add(scratch, codec)?, add(whole, codec)?, |push| {
                    let mut data = filled(bytes, 0)?;
                    decoder.read(&mut data)?;
                    #[cfg(test)]
                    WEBP_READS.set(WEBP_READS.get() + 1);

                    let mut rgb = filled(row, 0)?;
                    let channels = if alpha { 4 } else { 3 };
                    for input in data.chunks_exact(packed_len(w as usize, channels)?) {
                        push(convert(input, channels, &mut rgb))?;
                    }
                    Ok(())
                })?;
            if reduced.is_some() {
                Ok(reduced)
            } else {
                fallback.whole(|| crate::webp_from_reader(decoder, Keep::NONE))
            }
        }
        SrcKind::Bmp => bmp(path, request, fallback),
        _ => Ok(None),
    }
}

#[cfg(test)]
thread_local! {pub(super) static WEBP_READS:std::cell::Cell<usize>=const{std::cell::Cell::new(0)};}

pub(super) fn convert<'a>(src: &'a [u8], channels: usize, rgb: &'a mut [u8]) -> &'a [u8] {
    if channels == 3 {
        return src;
    }
    for (out, p) in rgb.chunks_exact_mut(3).zip(src.chunks_exact(channels)) {
        match channels {
            1 => out.fill(p[0]),
            2 => out.fill(over_white(p[0], p[1])),
            4 => out.copy_from_slice(&[
                over_white(p[0], p[3]),
                over_white(p[1], p[3]),
                over_white(p[2], p[3]),
            ]),
            _ => unreachable!(),
        }
    }
    rgb
}

// BmpDecoder validates the header, masks and palette. Its read_rect decodes the
// full bitmap, so retain its palette but walk the validated storage rows directly.
fn bmp<const N: usize>(
    path: &Path,
    request: Request<impl FnOnce(usize) -> bool, N>,
    fallback: Fallback<N>,
) -> Result<Option<[Picture; N]>> {
    use image::{codecs::bmp::BmpDecoder, ImageDecoder};
    let mut file = BufReader::new(time_stage(Stage::Open, || File::open(path))?);
    // Retain the same bytes the validator sees. With a normal local file
    // this is one buffered header read, including masks through V3.
    use std::io::BufRead;
    let mut header = [0; 70];
    let input = file.fill_buf()?;
    let count = input.len().min(header.len());
    header[..count].copy_from_slice(&input[..count]);
    if let Some(size) = wide_bmp_header(input) {
        let bmp = Bitmap::wide(input, size)?;
        if matches!(bmp.compression, 1 | 2) || request.longs.iter().any(|&long| long >= size.0.max(size.1)) {
            return fallback.whole(|| bmp.full(&mut file, Keep::NONE));
        }
        return bmp.reduce(&mut file, request, raster(size, 3)?);
    }
    let decoder = BmpDecoder::new(&mut file)?;
    let (w, h) = decoder.dimensions();
    guard_source_dims(w, h, "BMP")?;
    let alpha = decoder.color_type() == image::ColorType::Rgba8;
    let word = |at: usize| u32::from_le_bytes(header[at..at + 4].try_into().unwrap());
    let offset = u64::from(word(10));
    let core = word(14) == 12;
    let at = if core { 24 } else { 28 };
    let depth = u16::from_le_bytes([header[at], header[at + 1]]);
    let compression = if core { 0 } else { word(30) };
    let top_down = !core && (word(22) as i32) < 0;
    let required = match compression {
        3 if alpha => 70,
        3 => 66,
        _ if core => 26,
        _ => 34,
    };
    let whole = raster((w, h), if alpha { 7 } else { 3 })?;
    if count < required
        || !matches!(compression, 0 | 3)
        || whole <= BMP_STATE
        || request.longs.iter().any(|&long| long >= w.max(h))
    {
        return fallback.whole(|| crate::bmp_from_reader(decoder, Keep::NONE));
    }
    let masks = if compression == 3 {
        [word(54), word(58), word(62), if alpha { word(66) } else { 0 }]
    } else {
        [0x7c00, 0x03e0, 0x001f, 0]
    };
    let mut palette = [[0u8; 3]; 256];
    if let Some(colors) = decoder.get_palette() {
        palette[..colors.len()].copy_from_slice(colors)
    }
    drop(decoder);
    let bmp = Bitmap {
        size: (w, h),
        offset,
        depth,
        compression,
        top_down,
        alpha,
        palette,
        fields: masks.map(Channel::new),
    };
    bmp.reduce(&mut file, request, whole)
}

pub(super) fn wide_bmp(file: &mut BufReader<File>, keep: Keep) -> Result<Option<(Pixels, u32, u32)>> {
    use std::io::BufRead;
    let input = file.fill_buf()?;
    let Some(size) = wide_bmp_header(input) else { return Ok(None) };
    Bitmap::wide(input, size)?.full(file, keep).map(Some)
}

// image 0.25 accepts only 16-bit side lengths for Windows bitmaps.
// Let it validate format, masks and palette on a fixed header copy. Its
// synthetic dimensions never reach a pixel read, stride or output size.
pub(super) fn wide_bmp_header(input: &[u8]) -> Option<Size> {
    if input.len() < 54 || &input[..2] != b"BM" {
        return None;
    }
    let word = |at: usize| i32::from_le_bytes(input[at..at + 4].try_into().unwrap());
    if word(14) < 40 {
        return None;
    }
    let (w, h) = (word(18), word(22));
    (w > 0 && h != 0 && h != i32::MIN && (w > 65535 || h.unsigned_abs() > 65535))
        .then_some((w as u32, h.unsigned_abs()))
}

struct Bitmap {
    size: Size,
    offset: u64,
    depth: u16,
    compression: u32,
    top_down: bool,
    alpha: bool,
    palette: [[u8; 3]; 256],
    fields: [Channel; 4],
}

impl Bitmap {
    fn wide(input: &[u8], size: Size) -> Result<Self> {
        use image::ImageDecoder;
        let mut header = [0; 14 + 124 + 256 * 4];
        let len = header.len().min(input.len());
        header[..len].copy_from_slice(&input[..len]);
        let top_down = input[25] & 128 != 0;
        header[18..22].copy_from_slice(&1i32.to_le_bytes());
        header[22..26].copy_from_slice(&(if top_down { -1i32 } else { 1i32 }).to_le_bytes());
        let decoder = image::codecs::bmp::BmpDecoder::new(std::io::Cursor::new(&header[..len]))?;
        let alpha = decoder.color_type() == image::ColorType::Rgba8;
        let mut palette = [[0; 3]; 256];
        if let Some(colors) = decoder.get_palette() {
            palette[..colors.len()].copy_from_slice(colors);
        }
        let word = |at: usize| u32::from_le_bytes(header[at..at + 4].try_into().unwrap());
        let compression = word(30);
        let masks =
            if compression == 3 { [word(54), word(58), word(62), word(66)] } else { [0x7c00, 0x03e0, 0x001f, 0] };
        Ok(Self {
            size,
            offset: u64::from(word(10)),
            depth: u16::from_le_bytes([header[28], header[29]]),
            compression,
            top_down,
            alpha,
            palette,
            fields: masks.map(Channel::new),
        })
    }

    fn stride(&self) -> Result<usize> {
        bmp_stride(self.size.0, self.depth)
    }

    fn scratch(&self) -> Result<usize> {
        bmp_scratch(self.size.0, self.depth)
    }

    fn full(&self, file: &mut BufReader<File>, keep: Keep) -> Result<(Pixels, u32, u32)> {
        let (w, h) = self.size;
        let alpha = self.alpha && keep.alpha;
        let channels = if alpha { 4 } else { 3 };
        let _grant = crate::admission::raster("BMP", w, h, channels, self.stride()? as u64 + BMP_STATE as u64)?;
        let mut bytes = filled(raster(self.size, channels as usize)?, 0u8)?;
        if matches!(self.compression, 1 | 2) {
            self.rle(file, &mut bytes)?;
        } else {
            let mut rows = bytes.chunks_exact_mut(w as usize * channels as usize);
            self.rows(file, |raw| {
                self.unpack(raw, rows.next().unwrap(), alpha);
                Ok(())
            })?;
        }
        Ok((if alpha { Pixels::Rgba8(bytes) } else { Pixels::Rgb8(bytes) }, w, h))
    }

    // RLE4/8 runs are bottom up. Deltas may skip arbitrary blank pixels.
    fn rle(&self, input: &mut BufReader<File>, out: &mut [u8]) -> Result<()> {
        input.seek(SeekFrom::Start(self.offset))?;
        let (w, h) = self.size;
        let (mut x, mut y) = (0, 0);
        let mut data = [0u8; 256];
        while y < h {
            let mut pair = [0; 2];
            input.read_exact(&mut pair)?;
            let count = match pair {
                [0, 0] => {
                    y += 1;
                    x = 0;
                    continue;
                }
                [0, 1] => break,
                [0, 2] => {
                    input.read_exact(&mut pair)?;
                    x += u32::from(pair[0]);
                    y += u32::from(pair[1]);
                    ensure!(x <= w && y <= h, "BMP delta");
                    continue;
                }
                [0, n] => {
                    let len = (n as usize * self.depth as usize).div_ceil(8);
                    input.read_exact(&mut data[..len.next_multiple_of(2)])?;
                    n
                }
                [n, v] => {
                    data[0] = v;
                    n
                }
            };
            ensure!(x + u32::from(count) <= w, "BMP run crosses row");
            for i in 0..count as usize {
                let bit = i * self.depth as usize;
                let value = data[if pair[0] == 0 { bit / 8 } else { 0 }];
                let index = if self.depth == 8 { value } else { (value >> (4 - bit % 8)) & 15 };
                let at = ((h - 1 - y) as usize * w as usize + x as usize) * 3;
                out[at..at + 3].copy_from_slice(&self.palette[index as usize]);
                x += 1;
            }
        }
        Ok(())
    }

    fn reduce<const N: usize>(
        &self,
        file: &mut BufReader<File>,
        request: Request<impl FnOnce(usize) -> bool, N>,
        whole: usize,
    ) -> Result<Option<[Picture; N]>> {
        request.run(self.size, self.scratch()?, whole, |push| {
            let mut rgb = filled(packed_len(self.size.0 as usize, 3)?, 0u8)?;
            self.rows(file, |raw| {
                self.unpack(raw, &mut rgb, false);
                push(&rgb)
            })
        })
    }
    fn rows(&self, file: &mut BufReader<File>, mut row: impl FnMut(&[u8]) -> Result<()>) -> Result<()> {
        let (_, h) = self.size;
        let offset = self.offset;
        let top_down = self.top_down;
        let stride = self.stride()?;
        let len = packed_len(stride, h as usize)?;
        let file_len = file.get_ref().metadata()?.len();
        ensure!(offset.checked_add(len as u64).is_some_and(|end| end <= file_len), "short BMP raster");
        let mut raw = filled(stride, 0u8)?;
        if top_down {
            file.seek(SeekFrom::Start(offset))?;
        }
        for y in 0..h {
            if !top_down {
                file.seek(SeekFrom::Start(offset + u64::from(h - 1 - y) * stride as u64))?;
            }
            file.read_exact(&mut raw)?;
            row(&raw)?;
        }
        Ok(())
    }
    fn unpack(&self, raw: &[u8], rgb: &mut [u8], keep_alpha: bool) {
        let (depth, compression, fields, alpha, palette) =
            (self.depth, self.compression, &self.fields, self.alpha, &self.palette);
        for (x, out) in rgb.chunks_exact_mut(if keep_alpha { 4 } else { 3 }).enumerate() {
            let mut a = 255;
            let color = match depth {
                1 | 2 | 4 | 8 => {
                    let bits = depth as usize;
                    let bit = x * bits;
                    let index = (raw[bit / 8] >> (8 - bits - bit % 8)) & (255 >> (8 - bits));
                    palette[index as usize]
                }
                24 | 32 if compression == 0 => {
                    let i = x * (depth as usize / 8);
                    [raw[i + 2], raw[i + 1], raw[i]]
                }
                16 | 32 => {
                    let data = if depth == 16 {
                        u16::from_le_bytes([raw[x * 2], raw[x * 2 + 1]]) as u32
                    } else {
                        u32::from_le_bytes(raw[x * 4..x * 4 + 4].try_into().unwrap())
                    };
                    a = if alpha { fields[3].sample(data) } else { 255 };
                    std::array::from_fn(|i| {
                        if keep_alpha {
                            fields[i].sample(data)
                        } else {
                            over_white(fields[i].sample(data), a)
                        }
                    })
                }
                _ => unreachable!(),
            };
            out[..3].copy_from_slice(&color);
            if keep_alpha {
                out[3] = a;
            }
        }
    }
}

// Like image 0.25.10, take the high eight bits of wider fields and round
// shorter fields to the nearest 8-bit value. BI_RGB16 defaults to RGB555.
struct Channel {
    shift: u32,
    max: u32,
}
impl Channel {
    fn new(mask: u32) -> Self {
        let bits = mask.count_ones();
        Self {
            shift: mask.trailing_zeros() + bits.saturating_sub(8),
            max: (1 << bits.min(8)) - 1,
        }
    }
    fn sample(&self, pixel: u32) -> u8 {
        (((pixel >> self.shift & self.max) * 255 + self.max / 2) / self.max) as u8
    }
}
