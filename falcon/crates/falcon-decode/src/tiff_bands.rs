//! Scaled RGB8 from the selected TIFF directory. A strip or a horizontal row of tiles supplies
//! the reducer with full-width rows, on the same filter grid as a full-page resize.
use crate::decode::{is_oom, DecodeError};
use crate::head::{tiff::Level, PreviewFacts};
use crate::jpeg_input::{packed_len, Version};
use crate::streaming_rgb8::{self, filled, Flow, Reducer};
use crate::{guard_source_dims, long_fit, over_white, Pixels, Result};
use anyhow::{ensure, Context};
use rayon::prelude::*;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use crate::admission::{TiffJob, TiffSize};
use tiff::decoder::{Decoder, DecodingResult, Limits};
use tiff::{tags::Tag, ColorType};

type Picture = (Pixels, u32, u32);
const INPUT_BUFFER: usize = 16 * 1024;

#[cfg(test)]
#[path = "tiff_bands_tests.rs"]
pub(crate) mod tests;

/// Report the peak working bytes and the separate RGB output before reserving either.
/// Only eligible directories reach this point. Admission uses the same peak calculation.
pub(super) fn scaled(
    path: &Path,
    long: u32,
    stop: &AtomicBool,
    accept: impl Fn(usize, usize) -> bool,
) -> Result<Option<Picture>> {
    scaled_with(path, long, stop, accept, &[])
}

/// The Library resolves both fits together. Other photo workers can also
/// subscribe through the queue while this worker is opening the directory.
pub(super) fn scaled_with(
    path: &Path,
    long: u32,
    stop: &AtomicBool,
    accept: impl Fn(usize, usize) -> bool,
    extra: &[Arc<TiffSize>],
) -> Result<Option<Picture>> {
    let job = crate::admission::tiff(path, long);
    if let Some(job) = &job {
        if let Some(p) = job.size.take() {
            check_stamp(path, job)?;
            ensure!(!stop.load(Ordering::Acquire), Stopped);
            return Ok(Some((Pixels::Rgb8(p.rgb), p.size.0, p.size.1)));
        }
    }
    let batch = Batch {
        job: job.as_ref(),
        extra,
        #[cfg(feature = "thumbnail-test-probe")]
        path,
    };
    #[cfg(not(test))]
    {
        scaled_inner(path, long, stop, accept, batch)
    }
    #[cfg(test)]
    {
        use crate::tiff_band_pixels_tests::PEAK;
        PEAK.set((0, 0, 0));
        tests::WIDTH.set(0);
        // Pool startup belongs to the process, outside the request's working buffers.
        rayon::current_num_threads();
        // So does the process's memory account: it is created at its first use, and on a Mac its lock's system
        // object at its first lock. A metered request that is the first in the process to reserve would count
        // both as its own (48 bytes on Windows when `parallel_stop_and_worker_reservation` ran first).
        let _ = crate::admission::account().working_room();
        // And the test hook's own lock, which every request takes after it is accepted: on a Mac its first lock
        // boxes 64 bytes, inside the meter when this request is the first of the process to take it.
        #[cfg(feature = "thumbnail-test-probe")]
        drop(crate::admission::BEFORE_BANDS.lock());
        let meter = std::sync::Arc::new(crate::alloc_probe::Group::default());
        let result = meter.enter(|| {
            scaled_inner(path, long, stop, |working, output| {
                PEAK.set((0, working, output));
                accept(working, output)
            }, batch)
        });
        let (_, bound, output) = PEAK.get();
        if output != 0 {
            PEAK.set((meter.peak().saturating_sub(output), bound, output));
        }
        tests::LAST_METER.set(Some(meter));
        result
    }
}

#[derive(Debug)]
struct Stopped;

impl std::fmt::Display for Stopped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TIFF decode stopped")
    }
}

fn terminal(error: &anyhow::Error) -> bool {
    is_oom(error) || error.is::<Stopped>()
}

struct Batch<'a> {
    #[cfg(feature = "thumbnail-test-probe")]
    path: &'a Path,
    job: Option<&'a TiffJob>,
    extra: &'a [Arc<TiffSize>],
}

fn check_stamp(path: &Path, job: &TiffJob) -> Result<()> {
    let meta = std::fs::metadata(path)?;
    ensure!(!crate::metadata_is_cloud_placeholder(&meta)
        && (meta.len(), meta.modified()?) == job.stamp, DecodeError::Changed);
    Ok(())
}

type Stop<'a> = dyn Fn() -> bool + Sync + 'a;

fn check_stop(stop: &Stop<'_>) -> Result<()> {
    ensure!(!stop(), Stopped);
    Ok(())
}

fn scaled_inner(
    path: &Path,
    long: u32,
    stop: &AtomicBool,
    accept: impl Fn(usize, usize) -> bool,
    batch: Batch<'_>,
) -> Result<Option<Picture>> {
    if let Some(job) = batch.job {
        check_stamp(path, job)?;
    } else {
        ensure!(!stop.load(Ordering::Acquire), Stopped);
    }
    // An open failure before selection belongs to the original TIFF dispatch.
    let prepared = crate::admission::take(path);
    let opened;
    let (file, prefix, version) = if let Some(input) = &prepared {
        (&input.file, input.head.prefix.as_slice(), input.head.version)
    } else {
        let Ok(file) = File::open(path) else { return Ok(None); };
        opened = file;
        (&opened, &[][..], Version::of(&opened)?)
    };
    version.check(file)?;
    if let Some(job) = batch.job {
        ensure!((version.len, version.modified) == job.stamp, DecodeError::Changed);
    }
    let check_source = || -> Result<()> {
        if batch.job.is_none() {
            ensure!(!stop.load(Ordering::Acquire), Stopped);
        }
        ensure!(Version::of(file)? == version, "TIFF changed during decode");
        ensure!(
            std::fs::metadata(path)
                .and_then(Version::from_metadata)
                .ok()
                == Some(version),
            "TIFF path changed during decode"
        );
        Ok(())
    };
    let index;
    let preview = if let Some(job) = batch.job {
        &job.facts.preview
    } else if let Some(input) = &prepared {
        &input.head.facts.preview
    } else {
        let len = version.len;
        #[cfg(test)]
        let len = len.checked_add(crate::tiff_band_pixels_tests::GAP.get()).ok_or(DecodeError::Oom)?;
        index = crate::head::tiff::index(&mut cursor(file, prefix), len)?;
        &index
    };
    let selection = Selection { preview, level: preview.level(long) };
    let read = |selection| read_scaled(file, prefix, long, stop, &accept, &batch, selection);
    let mut result = read(selection);
    // A damaged or unsupported level cannot take the main page down with it.
    if selection.level.is_some() && matches!(&result, Ok(None) | Err(_))
        && !result.as_ref().is_err_and(terminal)
    {
        check_source()?;
        result = read(Selection { preview, level: None });
    }
    let result = match result {
        Err(error) if terminal(&error) => return Err(error),
        result => result,
    };
    check_source()?;
    match result {
        Err(error) => {
            // The band and reducer have dropped before asking the platform for a whole picture.
            let (px, w, h) = crate::tiff_os_fallback(path, error)?;
            #[cfg(any(test, feature = "thumbnail-test-probe"))]
            crate::WHOLE_DECODES.set(crate::WHOLE_DECODES.get() + 1);
            let picture = crate::finish_source_keep(px, w, h, Some(long))?;
            check_source()?;
            Ok(Some(picture))
        }
        Ok(None) => {
            if let Some(input) = prepared { crate::admission::put(input); }
            Ok(None)
        }
        Ok(Some(mut reduced)) => {
            // All fits use the final source row. Validate the open
            // handle and the name before exposing any one of their vectors.
            for (slot, picture) in reduced.extra {
                if let Some(picture) = picture.filter(|_| !slot.stop.load(Ordering::Acquire)) {
                    slot.deliver(picture, &mut reduced.claim);
                }
            }
            drop(reduced.claim);
            if let Some(job) = batch.job { job.pass.finished(); }
            ensure!(!stop.load(Ordering::Acquire), Stopped);
            Ok(Some(reduced.main.context("incomplete TIFF reduction")?))
        }
    }
}

/// Scan the requested IFD with fixed storage before Decoder::new builds its map
/// and expands offset/count arrays. No pixel payload or other IFD is needed.
struct Directory {
    little: bool,
    entries: usize,
    bytes: u64,
    size: (u32, u32),
    claim: crate::admission::Claim,
    first: Option<FirstIfd>,
}

fn directory(reader: &mut (impl Read + Seek), file: &File, selected: Option<u64>) -> Result<Directory> {
    let mut head = [0; 8];
    reader.read_exact(&mut head)?;
    let little = &head[..2] == b"II";
    ensure!(little || &head[..2] == b"MM", "not a TIFF");
    let number = |bytes: &[u8]| {
        let mut buf = [0; 8];
        if little {
            buf[..bytes.len()].copy_from_slice(bytes);
            u64::from_le_bytes(buf)
        } else {
            buf[8 - bytes.len()..].copy_from_slice(bytes);
            u64::from_be_bytes(buf)
        }
    };
    let big = match number(&head[2..4]) {
        42 => false,
        43 => true,
        _ => anyhow::bail!("not a TIFF"),
    };
    let offset = if big {
        ensure!(number(&head[4..6]) == 8 && number(&head[6..]) == 0, "invalid BigTIFF offset size");
        reader.read_exact(&mut head)?;
        number(&head)
    } else {
        number(&head[4..])
    };
    let offset = selected.unwrap_or(offset);
    let (word, count_size) = if big { (8, 8) } else { (4, 2) };
    #[cfg(test)]
    crate::tiff_band_pixels_tests::levels::DIRECTORY.set(offset);
    reader.seek(SeekFrom::Start(offset))?;
    reader.read_exact(&mut head[..count_size])?;
    let count = number(&head[..count_size]);
    let mut bytes = count.saturating_mul(256).saturating_add((INPUT_BUFFER + 16 * 1024) as u64);
    let mut claim = crate::admission::claim("TIFF directory", bytes)?;
    // Limit even a scan of a corrupt entry count to the file extent.
    let start = offset.checked_add(count_size as u64).ok_or(DecodeError::Oom)?;
    let end =
        count.checked_mul((4 + word * 2) as u64).and_then(|len| start.checked_add(len)).ok_or(DecodeError::Oom)?;
    let len = file.metadata()?.len();
    #[cfg(test)]
    let len = len.checked_add(crate::tiff_band_pixels_tests::GAP.get()).ok_or(DecodeError::Oom)?;
    ensure!(end <= len, "short TIFF directory");
    let mut size = (0, 0);
    let mut samples = 1u64;
    let mut rows = 0;
    let mut planar = false;
    let mut chunks = 0;
    for _ in 0..count {
        let mut entry = [0; 20];
        reader.read_exact(&mut entry[..4 + word * 2])?;
        let tag = number(&entry[..2]);
        let kind = number(&entry[2..4]);
        let n = number(&entry[4..4 + word]);
        if !matches!(tag,256..=259|262|273|277..=279|284|317|322..=325|339|347) {
            continue;
        }
        if n > 1 {
            // TIFF holds converted integers alongside temporary ifd::Values.
            if matches!(tag, 273 | 279 | 324 | 325) {
                chunks = chunks.max(n);
            } else {
                bytes =
                    bytes.saturating_add(n.saturating_mul((size_of::<tiff::decoder::ifd::Value>() + 8) as u64));
            }
            continue;
        }
        if n == 0 {
            continue;
        }
        let len = match kind {
            1 => 1,
            3 => 2,
            4 => 4,
            16 if big => 8,
            _ => continue,
        };
        let v = number(&entry[4 + word..4 + word + len]);
        match tag {
            256 => size.0 = u32::try_from(v).map_err(|_| DecodeError::Oom)?,
            257 => size.1 = u32::try_from(v).map_err(|_| DecodeError::Oom)?,
            277 => samples = v,
            278 => rows = v,
            284 => planar = v == 2,
            _ => {}
        }
    }
    if size.0 != 0 && size.1 != 0 {
        let pixels = u64::from(size.0) * u64::from(size.1);
        if pixels.checked_mul(samples).is_none()
            || (planar
                && rows != 0
                && u64::from(size.1).div_ceil(rows).saturating_mul(samples) > u64::from(u32::MAX))
        {
            return Err(anyhow::Error::new(DecodeError::Oom).context("TIFF sample count or chunk index overflows"));
        }
    }
    bytes = bytes.saturating_add(chunks.saturating_mul((24 + size_of::<tiff::decoder::ifd::Value>()) as u64));
    claim.resize("TIFF directory and chunk tables", bytes)?;
    reader.rewind()?;
    let needs_initial = selected.is_some() || bytes > Limits::default().decoding_buffer_size as u64;
    #[cfg(test)]
    let needs_initial = needs_initial || crate::tiff_band_pixels_tests::GAP.get() != 0;
    let first = needs_initial.then_some(FirstIfd { little, big, offset });
    Ok(Directory { little, entries: count as usize, bytes, size, claim, first })
}

pub(super) fn dimensions(path: &Path) -> Option<(u32, u32)> {
    let file = File::open(path).ok()?;
    let dir = directory(&mut band_input(&file, &[]).ok()?, &file, None).ok()?;
    (dir.size.0 != 0 && dir.size.1 != 0).then_some(dir.size)
}

/// In 0.9.1 with_limits is available only *after* new has parsed page
/// one. For a selected level or a large table, let new see a one-pixel
/// directory, set the admitted limits, then follow its pointer into the real
/// requested IFD. Only this in-memory reader has that extra directory. Offsets
/// and all subsequent reads use the unmodified file.
#[derive(Clone, Copy)]
struct FirstIfd {
    little: bool,
    big: bool,
    offset: u64,
}
struct PageInput<'a> {
    real: BandInput<'a>,
    initial: Option<std::io::Cursor<[u8; 144]>>,
}
impl Read for PageInput<'_> {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        match &mut self.initial {
            Some(c) => c.read(out),
            None => self.real.read(out),
        }
    }
}
impl Seek for PageInput<'_> {
    fn seek(&mut self, from: SeekFrom) -> std::io::Result<u64> {
        if let Some(c) = &mut self.initial {
            if c.position() < c.get_ref().len() as u64 {
                // Position 1 is inside the real signature and cannot collide
                // with the offset of any valid directory.
                if matches!(from, SeekFrom::Start(1)) {
                    let (word, count) = if c.position() == 16 { (8, 8) } else { (4, 2) };
                    c.set_position(FirstIfd::start(word, count) as u64);
                    return Ok(1);
                }
                return c.seek(from);
            }
            self.initial = None;
        }
        self.real.seek(from)
    }
}
impl FirstIfd {
    fn start(word: usize, count: usize) -> usize {
        144 - word - 5 * (4 + 2 * word) - count
    }
    fn initial(self) -> std::io::Cursor<[u8; 144]> {
        let mut bytes = [0; 144];
        bytes[..2].copy_from_slice(if self.little { b"II" } else { b"MM" });
        let put = |dst: &mut [u8], n: u64| {
            if self.little {
                dst.copy_from_slice(&n.to_le_bytes()[..dst.len()]);
            } else {
                dst.copy_from_slice(&n.to_be_bytes()[8 - dst.len()..]);
            }
        };
        let (word, count) = if self.big { (8, 8) } else { (4, 2) };
        put(&mut bytes[2..4], if self.big { 43 } else { 42 });
        if self.big {
            put(&mut bytes[4..6], 8);
        }
        let mut at = Self::start(word, count);
        put(&mut bytes[word..2 * word], 1);
        put(&mut bytes[at..at + count], 5);
        at += count;
        for tag in [256, 257, 262, 273, 279] {
            put(&mut bytes[at..at + 2], tag);
            put(&mut bytes[at + 2..at + 4], 3);
            put(&mut bytes[at + 4..at + 4 + word], 1);
            put(&mut bytes[at + 4 + word..at + 6 + word], 1);
            at += 4 + 2 * word;
        }
        put(&mut bytes[at..], self.offset);
        std::io::Cursor::new(bytes)
    }
}
fn open_decoder(input: BandInput<'_>, first: Option<FirstIfd>) -> Result<BandDecoder<'_>> {
    let reader = PageInput { real: input, initial: first.map(FirstIfd::initial) };
    let mut decoder = Decoder::new(reader)?.with_limits(Limits::unlimited());
    if first.is_some() {
        decoder.next_image()?;
    }
    Ok(decoder)
}

/// Each buffered decoder has its own logical offset on the one checked file. All readers,
/// including the first, use explicit offsets (Windows seek_read can move the OS file cursor).
struct FileCursor<'a> {
    file: &'a File,
    prefix: &'a [u8],
    pos: u64,
    #[cfg(test)]
    gap: u64,
    #[cfg(test)]
    reads: Option<crate::tiff_band_pixels_tests::first::ReadHook>,
}

impl Read for FileCursor<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.pos < self.prefix.len() as u64 {
            let n = (&self.prefix[self.pos as usize..]).read(buf)?;
            self.pos += n as u64;
            return Ok(n);
        }
        #[cfg(test)]
        let pos = self.pos.checked_sub(self.gap).unwrap_or(self.pos);
        #[cfg(not(test))]
        let pos = self.pos;
        #[cfg(windows)]
        let n = std::os::windows::fs::FileExt::seek_read(self.file, buf, pos)?;
        #[cfg(unix)]
        let n = std::os::unix::fs::FileExt::read_at(self.file, buf, pos)?;
        #[cfg(test)]
        if let Some(record) = &self.reads {
            record(pos, n);
        }
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for FileCursor<'_> {
    fn seek(&mut self, from: SeekFrom) -> std::io::Result<u64> {
        self.pos = match from {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::Current(delta) => self.pos.checked_add_signed(delta),
            SeekFrom::End(delta) => self.file.metadata()?.len().checked_add_signed(delta),
        }
        .ok_or(std::io::ErrorKind::InvalidInput)?;
        Ok(self.pos)
    }
}

type BandInput<'a> = crate::jpeg_input::Buffered<FileCursor<'a>, true>;
type BandDecoder<'a> = Decoder<PageInput<'a>>;

fn band_input<'a>(file: &'a File, prefix: &'a [u8]) -> Result<BandInput<'a>> {
    BandInput::new(cursor(file, prefix), INPUT_BUFFER)
}

fn cursor<'a>(file: &'a File, prefix: &'a [u8]) -> FileCursor<'a> {
    FileCursor {
        file,
        prefix,
        pos: 0,
        #[cfg(test)]
        gap: crate::tiff_band_pixels_tests::GAP.get(),
        #[cfg(test)]
        reads: crate::tiff_band_pixels_tests::first::READS.with_borrow(Clone::clone),
    }
}

struct Reduced {
    main: Option<Picture>,
    extra: Vec<(Arc<TiffSize>, Option<streaming_rgb8::Picture>)>,
    claim: crate::admission::Claim,
}

#[derive(Clone, Copy)]
struct Selection<'a> {
    preview: &'a PreviewFacts,
    level: Option<Level>,
}

impl Selection<'_> {
    fn target(self, source: (u32, u32), long: u32) -> Option<(u32, u32)> {
        // Keep the original fit even if rounding in the stored level changed its aspect slightly.
        let (w, h) = if self.level.is_some() { self.preview.main_dims? } else { source };
        if self.level.is_some() && (w, h) == source {
            return Some(source);
        }
        long_fit(w, h, long)
    }
}

fn read_scaled(
    file: &File,
    prefix: &[u8],
    long: u32,
    owner: &AtomicBool,
    accept: impl Fn(usize, usize) -> bool,
    batch: &Batch<'_>,
    selection: Selection<'_>,
) -> Result<Option<Reduced>> {
    let mut input = band_input(file, prefix)?;
    let mut dir = match directory(&mut input, file, selection.level.map(|l| l.offset)) {
        Ok(dir) => dir,
        Err(e) if is_oom(&e) => return Err(e),
        Err(_) => return Ok(None),
    };
    let mut decoder = open_decoder(input, dir.first)?;
    let source = decoder.dimensions()?;
    guard_source_dims(source.0, source.1, "TIFF")?;
    let reduced = selection.level.is_some();
    if selection.level.is_some_and(|l| l.size != source) { return Ok(None); }
    let Some(target) = selection.target(source, long) else {
        return Ok(None);
    };
    if long == 0 {
        return Ok(None);
    }
    let Some(plan) = BandPlan::from_directory(&mut decoder, source, reduced)? else {
        return Ok(None);
    };
    // A main pass that holds whole bands falls back for tall ones. This
    // does not constrain a stored level or a read of just the first row.
    if !reduced && plan.chunk.1 > source.1 / 2 {
        return Ok(None);
    }
    // A cold Library pair may span two directories. Leave the other slot empty:
    // the normal covering read after base publication will open its own level.
    let chosen = selection.preview.level(long);
    let same = |slot: &Arc<TiffSize>| selection.preview.level(slot.long) == chosen;
    let fits = |slot: &Arc<TiffSize>| slot.long != 0 && selection.target(source, slot.long).is_some();
    if batch.extra.iter().any(|slot| same(slot) && !fits(slot)) { return Ok(None); }
    let mut extra = batch.extra.to_vec();
    if let Some(job) = batch.job {
        extra.extend(job.pass.sizes(false).into_iter().filter(|s| {
            !Arc::ptr_eq(s, &job.size) && !batch.extra.iter().any(|p| Arc::ptr_eq(p, s))
        }));
    }
    let live = |s: &Arc<TiffSize>| same(s) && fits(s) && !s.stop.load(Ordering::Acquire);
    extra.retain(live);
    let late = std::sync::OnceLock::<Vec<Arc<TiffSize>>>::new();
    let stop = &|| owner.load(Ordering::Acquire) && !extra.iter().any(live) &&
        !match late.get() {
            Some(slots) => slots.iter().any(live),
            None => batch.job.is_some_and(|j| j.pass.sizes(false).iter().any(live)),
        };
    check_stop(stop)?;
    let mut targets = vec![target];
    targets.extend(extra.iter().map(|s| selection.target(source, s.long).unwrap()));
    let room = dir.claim.working_share() as usize;
    #[cfg(test)]
    let room = tests::RAM_BYTES.get().map_or(room, |n| n / 8);
    let (width, working, output) = plan.peak_bytes(dir.entries, selection.level, &targets, room)?;
    let charge = checked_sum(&[working, output, prefix.len()])? as u64;
    dir.claim.resize("TIFF strips and reduction", charge)?;
    if let Some(job) = batch.job { job.pass.charged(charge); }
    #[cfg(test)]
    tests::WIDTH.set(width);
    if !accept(working, output) {
        return Err(DecodeError::Oom.into());
    }
    #[cfg(feature = "thumbnail-test-probe")]
    {
        let hook = crate::admission::BEFORE_BANDS.lock().unwrap().clone();
        if let Some(hook) = hook { hook(batch.path); }
    }
    check_stop(stop)?;
    let mut reducer = Reducer::new(source)?;
    reducer.subscribe(target, owner)?;
    for (&size, slot) in targets.iter().skip(1).zip(&extra) {
        reducer.subscribe(size, &slot.stop)?;
    }
    let mut result = None;
    let mut others: Vec<_> = extra.iter().map(|s| (s.clone(), None)).collect();
    let never = AtomicBool::new(false);
    let mut push = |bytes: &[u8]| -> Result<Flow> {
        // The first parallel batch is still in the decoder slots. A join
        // here sees every source row without holding any extra input. Once
        // row zero is consumed, a new request needs a separate grant.
        if let Some(job) = batch.job.filter(|_| late.get().is_none()) {
            let slots = late.get_or_init(|| job.pass.sizes(true).into_iter().filter(|s| {
                live(s) && !Arc::ptr_eq(s, &job.size) && !extra.iter().any(|p| Arc::ptr_eq(p, s))
            }).collect());
            if !slots.is_empty() {
                let sizes: Vec<_> = slots.iter().map(|s| selection.target(source, s.long).unwrap()).collect();
                let growth = streaming_rgb8::peak_bytes(source, &sizes)?;
                let joined = charge.checked_add(growth as u64).ok_or(DecodeError::Oom)?;
                // When the extra state cannot fit, preserve the original
                // reservation. The unfilled requests get their own turn.
                if dir.claim.resize("TIFF strips and reduction", joined).is_ok() {
                    job.pass.charged(joined);
                    for (slot, size) in slots.iter().zip(sizes) {
                        reducer.subscribe(size, &slot.stop)?;
                        others.push((slot.clone(), None));
                    }
                } else {
                    job.pass.charged(charge);
                }
            }
        }
        let flow = reducer.push(bytes, &never, |id, pic| {
            if id == 0 {
                result = Some((Pixels::Rgb8(pic.rgb), pic.size.0, pic.size.1));
            } else {
                others[id - 1].1 = Some(pic);
            }
        })?;
        #[cfg(feature = "thumbnail-test-probe")]
        {
            use crate::admission::{AFTER_STRIP, STRIPS};
            STRIPS.set(STRIPS.get() + 1);
            if let Some(f) = AFTER_STRIP.take() { f(); }
        }
        #[cfg(test)]
        if let Some(f) = tests::AFTER_BAND.take() {
            f();
        }
        Ok(flow)
    };
    if width == 1 {
        let mut samples = plan.samples(plan.band_pixels()?)?;
        let mut rgb = plan.rgb_buffer(plan.band_pixels()?)?;
        for band in 0..source.1.div_ceil(plan.chunk.1) {
            plan.read_band_at(&mut decoder, band, &mut samples, stop, 0)?;
            #[cfg(test)]
            crate::tiff_band_pixels_tests::CHUNKS.with(|c| c.set(c.get() + plan.across as usize));
            let rows = plan.chunk.1.min(source.1 - band * plan.chunk.1);
            let pixels = packed_len(rows as usize, source.0 as usize)?;
            if push(plan.rgb_rows(&samples, pixels, &mut rgb))? == Flow::Stop {
                break;
            }
        }
    } else {
        plan.parallel(file, prefix, decoder, width, stop, push, dir.first)?;
    }
    check_stop(stop)?;
    Ok(Some(Reduced { main: result, extra: others, claim: dir.claim }))
}

pub(super) fn estimate(layout: crate::admission::Layout, main: (u32, u32), level: Option<Level>, longs: &[u32]) -> Option<u64> {
    let source = level.map_or(main, |l| l.size);
    let crate::admission::Layout::Tiff { chunk, entries, channels, bits, compression, interleaved } = layout else { return None; };
    if !interleaved || !(matches!(compression, 1 | 5 | 8 | 32946 | 32773) || level.is_some() && compression == 7)
        || chunk.0 == 0 || chunk.1 == 0 || (level.is_none() && chunk.1 > source.1 / 2) || !matches!(bits, 8 | 16) {
        return None;
    }
    let targets = longs.iter().map(|&long| long_fit(main.0, main.1, long)).collect::<Option<Vec<_>>>()?;
    let plan = BandPlan {
        source, chunk, across: source.0.div_ceil(chunk.0), channels: channels as usize,
        word_bytes: usize::from(bits / 8), compression: compression as u16,
        color: match channels {
            1 => ColorType::Gray(bits as u8), 3 => ColorType::RGB(bits as u8),
            4 => ColorType::RGBA(bits as u8), _ => return None,
        }
    };
    let room = crate::admission::working_room();
    let (_, working, output) = plan.peak_bytes(entries, level, &targets, room as usize).ok()?;
    working.checked_add(output).map(|v| v as u64)
}

#[derive(PartialEq)]
struct BandPlan {
    source: (u32, u32),
    chunk: (u32, u32),
    across: u32,
    channels: usize,
    word_bytes: usize,
    color: ColorType,
    compression: u16,
}

impl BandPlan {
    fn from_directory<R: Read + Seek>(
        dec: &mut Decoder<R>,
        source: (u32, u32),
        reduced: bool,
    ) -> Result<Option<Self>> {
        let Ok(color) = dec.colortype() else {
            return Ok(None);
        };
        let (channels, bits) = match color {
            ColorType::Gray(n @ (8 | 16)) => (1, n),
            ColorType::RGB(n @ (8 | 16)) => (3, n),
            ColorType::RGBA(n @ (8 | 16)) => (4, n),
            ColorType::CMYK(8) => (4, 8),
            _ => return Ok(None),
        };
        let compression = dec.find_tag_unsigned::<u16>(Tag::Compression)?.unwrap_or(1);
        if !(matches!(compression, 1 | 5 | 8 | 32946 | 32773) || reduced && compression == 7)
            || dec
                .find_tag_unsigned::<u16>(Tag::PlanarConfiguration)?
                .unwrap_or(1)
                != 1
            || !matches!(
                dec.find_tag_unsigned::<u16>(Tag::Predictor)?.unwrap_or(1),
                1 | 2
            )
            || dec
                .find_tag_unsigned_vec::<u16>(Tag::SampleFormat)?
                .is_some_and(|v| v.len() > channels || !v.iter().all(|&s| s == 1))
        {
            return Ok(None);
        }
        let chunk = dec.chunk_dimensions();
        if chunk.0 == 0 || chunk.1 == 0 {
            return Ok(None);
        }
        let across = source.0.div_ceil(chunk.0);
        // The decoder validates both tables against this geometry during construction.
        across.checked_mul(source.1.div_ceil(chunk.1)).ok_or(DecodeError::Oom)?;
        Ok(Some(Self {
            source,
            chunk,
            across,
            channels,
            word_bytes: usize::from(bits / 8),
            color,
            compression,
        }))
    }

    fn band_pixels(&self) -> Result<usize> {
        packed_len(self.source.0 as usize, self.chunk.1 as usize)
    }

    /// Includes the crate's directory and both offset/count vectors plus a transient Value and
    /// integer per chunk while a table is converted. The IFD map grows by powers of two;
    /// 256 bytes per entry covers bucket slack and overlap of old and new maps during growth.
    /// Each slot pays for its own decoder and directory. Non-JPEG codecs stream their input: LZW's 12-bit dictionary and 32 KiB input, or flate2's
    /// 32 KiB input, 32 KiB history and Huffman tables fit in 128 KiB. Integer tile padding is
    /// discarded in the pinned decoder, with a bounded copy buffer, directly into the band stride.
    fn peak_bytes(
        &self,
        entries: usize,
        level: Option<Level>,
        targets: &[(u32, u32)],
        room: usize,
    ) -> Result<(usize, usize, usize)> {
        let chunks = packed_len(
            self.across as usize,
            self.source.1.div_ceil(self.chunk.1) as usize,
        )?;
        let output = targets.iter().try_fold(0, |total, &(w, h)| {
            checked_sum(&[total, packed_len(packed_len(w as usize, h as usize)?, 3)?])
        })?;
        let reducer = streaming_rgb8::peak_bytes(self.source, targets)? - output;
        let decoder = checked_sum(&[
            INPUT_BUFFER + 16 * 1024,
            packed_len(entries, 256)?,
            packed_len(chunks, 24 + size_of::<tiff::decoder::ifd::Value>())?,
            // Each helper opens its own copy of a JPEG level's shared tables.
            packed_len(level.map_or(0, |l| l.jpeg_tables as usize), size_of::<tiff::decoder::ifd::Value>() + 8)?,
            self.codec_scratch()?,
        ])?;
        let per_pixel = self.channels * self.word_bytes
            + if self.color == ColorType::RGB(8) {
                0
            } else {
                3
            };
        let serial = checked_sum(&[
            reducer,
            decoder,
            packed_len(self.band_pixels()?, per_pixel)?,
        ])?;
        serial.checked_add(output).ok_or(DecodeError::Oom)?;

        // Strips are delivered directly. Tiles need one full-width RGB band for assembly.
        let assembly = if self.across > 1 {
            packed_len(self.band_pixels()?, 3)?
        } else {
            0
        };
        let shared = checked_sum(&[reducer, assembly])?;
        let slot = checked_sum(&[
            decoder,
            packed_len(self.chunk_pixels()?, per_pixel)?,
            size_of::<Slot>(),
        ])?;
        let working_room = room.saturating_sub(output);
        #[cfg(test)]
        let working_room = working_room.min(crate::tiff_band_pixels_tests::SCRATCH_LIMIT.get());
        let count = rayon::current_num_threads()
            .min(chunks)
            .min(working_room.saturating_sub(shared) / slot);
        if count < 2 {
            Ok((1, serial, output))
        } else {
            Ok((count, shared + count * slot, output))
        }
    }

    fn codec_scratch(&self) -> Result<usize> {
        match self.compression {
            1 => Ok(0),
            7 => packed_len(packed_len(self.chunk.0 as usize, self.chunk.1 as usize)?, self.channels * 4),
            _ => Ok(128 * 1024),
        }
    }

    fn chunk_pixels(&self) -> Result<usize> {
        packed_len(
            self.chunk.0.min(self.source.0) as usize,
            self.chunk.1 as usize,
        )
    }

    fn rgb_buffer(&self, pixels: usize) -> Result<Vec<u8>> {
        if self.color == ColorType::RGB(8) {
            Ok(Vec::new())
        } else {
            filled(packed_len(pixels, 3)?, 0u8)
        }
    }

    fn samples(&self, pixels: usize) -> Result<DecodingResult> {
        let len = packed_len(pixels, self.channels)?;
        Ok(if self.word_bytes == 1 {
            DecodingResult::U8(filled(len, 0u8)?)
        } else {
            DecodingResult::U16(filled(len, 0u16)?)
        })
    }

    /// Chunks are independent. Place each at its column with a full-page scanline stride.
    /// expand_chunk performs the same predictor reversal, endian fix and inversion as read_image.
    fn read_band_at<R: Read + Seek>(
        &self,
        dec: &mut Decoder<R>,
        band: u32,
        samples: &mut DecodingResult,
        stop: &Stop<'_>,
        first:usize,
    ) -> Result<()> {
        for col in 0..self.across {
            check_stop(stop)?;
            let offset = packed_len(packed_len(col as usize,self.chunk.0 as usize)?,self.channels)?;
            dec.read_chunk_to_buffer(
                samples.as_buffer(first.checked_add(offset).ok_or(DecodeError::Oom)?),
                band * self.across + col,
                self.source.0 as usize,
            )?;
            #[cfg(test)]
            crate::tiff_band_pixels_tests::levels::record(band * self.across + col);
        }
        Ok(())
    }

    fn parallel<'a>(
        &self,
        file: &'a File,
        prefix: &'a [u8],
        first: BandDecoder<'a>,
        width: usize,
        stop: &Stop<'_>,
        mut push: impl FnMut(&[u8]) -> Result<Flow>,
        initial: Option<FirstIfd>,
    ) -> Result<()> {
        let mut slots = Vec::new();
        slots
            .try_reserve_exact(width)
            .map_err(|_| DecodeError::Oom)?;
        slots.push(Slot::new(first));
        while slots.len() < width {
            check_stop(stop)?;
            let input = band_input(file, prefix)?;
            let mut decoder = open_decoder(input, initial)?;
            let size = decoder.dimensions()?;
            ensure!(
                size == self.source
                    && Self::from_directory(&mut decoder, size, true)?.as_ref() == Some(self),
                "TIFF directory changed during decode"
            );
            slots.push(Slot::new(decoder));
        }
        let mut band = if self.across > 1 {
            filled(packed_len(self.band_pixels()?, 3)?, 0u8)?
        } else {
            Vec::new()
        };
        #[cfg(test)]
        let meter = crate::alloc_probe::Group::current();
        #[cfg(test)]
        let hook = tests::HOOK.with_borrow(Clone::clone);
        let chunks = self.across * self.source.1.div_ceil(self.chunk.1);
        for first in (0..chunks).step_by(width) {
            check_stop(stop)?;
            let count = width.min((chunks - first) as usize);
            let batch = &mut slots[..count];
            batch.par_iter_mut().enumerate().for_each(|(i, slot)| {
                let chunk = first + i as u32;
                slot.status = {
                    #[cfg(test)]
                    {
                        meter.enter(|| slot.unpack(self, chunk, stop, hook.as_ref()))
                    }
                    #[cfg(not(test))]
                    {
                        slot.unpack(self, chunk, stop)
                    }
                };
            });
            // All borrows have joined. Resource errors and a stop precede any codec recovery.
            #[cfg(test)]
            crate::tiff_band_pixels_tests::CHUNKS
                .with(|n| n.set(n.get() + batch.iter().filter(|s| s.status.is_ok()).count()));
            if let Some(slot) = batch
                .iter_mut()
                .find(|s| s.status.as_ref().is_err_and(terminal))
            {
                return std::mem::replace(&mut slot.status, Ok(()));
            }
            check_stop(stop)?;
            for (i, slot) in batch.iter_mut().enumerate() {
                std::mem::replace(&mut slot.status, Ok(()))?;
                let chunk = first + i as u32;
                #[cfg(test)]
                crate::tiff_band_pixels_tests::levels::record(chunk);
                let (w, h) = slot.decoder.chunk_data_dimensions(chunk);
                let rgb = slot.rgb(self, w as usize * h as usize);
                let rows = if self.across == 1 {
                    rgb
                } else {
                    let col = chunk % self.across;
                    let x = packed_len(packed_len(col as usize,self.chunk.0 as usize)?,3)?;
                    let stride = self.source.0 as usize * 3;
                    for (row, tile) in band
                        .chunks_exact_mut(stride)
                        .zip(rgb.chunks_exact(w as usize * 3))
                    {
                        row[x..x + tile.len()].copy_from_slice(tile);
                    }
                    if col + 1 < self.across {
                        continue;
                    }
                    &band[..h as usize * stride]
                };
                if push(rows)? == Flow::Stop {
                    return Ok(());
                }
            }
        }
        Ok(())
    }

    fn rgb_rows<'a>(
        &self,
        samples: &'a DecodingResult,
        pixels: usize,
        rgb: &'a mut [u8],
    ) -> &'a [u8] {
        if let (ColorType::RGB(8), DecodingResult::U8(v)) = (self.color, samples) {
            return &v[..pixels * 3];
        }
        let rgb = &mut rgb[..pixels * 3];
        match samples {
            DecodingResult::U8(v) => self.convert(v, rgb, |s| s),
            DecodingResult::U16(v) => self.convert(v, rgb, |s| (s >> 8) as u8),
            _ => unreachable!("band sample buffer must be unsigned 8/16-bit"),
        }
        rgb
    }

    fn convert<T: Copy>(&self, samples: &[T], rgb: &mut [u8], byte: impl Fn(T) -> u8) {
        for (dest, src) in rgb
            .chunks_exact_mut(3)
            .zip(samples.chunks_exact(self.channels))
        {
            let pixel = match self.color {
                ColorType::Gray(_) => [byte(src[0]); 3],
                ColorType::RGB(_) => [byte(src[0]), byte(src[1]), byte(src[2])],
                ColorType::RGBA(_) => {
                    let a = byte(src[3]);
                    [
                        over_white(byte(src[0]), a),
                        over_white(byte(src[1]), a),
                        over_white(byte(src[2]), a),
                    ]
                }
                ColorType::CMYK(_) => {
                    crate::tiff_cmyk8(byte(src[0]), byte(src[1]), byte(src[2]), byte(src[3]))
                }
                _ => unreachable!("unsupported TIFF sample layout"),
            };
            dest.copy_from_slice(&pixel);
        }
    }
}

fn checked_sum(charges: &[usize]) -> Result<usize> {
    Ok(charges
        .iter()
        .try_fold(0usize, |n, charge| n.checked_add(*charge))
        .ok_or(DecodeError::Oom)?)
}

struct Slot<'a> {
    decoder: BandDecoder<'a>,
    buffers: Option<(DecodingResult, Vec<u8>)>,
    status: Result<()>,
}

impl<'a> Slot<'a> {
    fn new(decoder: BandDecoder<'a>) -> Self {
        Self {
            decoder,
            buffers: None,
            status: Ok(()),
        }
    }

    fn unpack(
        &mut self,
        plan: &BandPlan,
        chunk: u32,
        stop: &Stop<'_>,
        #[cfg(test)] hook: Option<&tests::Hook>,
    ) -> Result<()> {
        check_stop(stop)?;
        if self.buffers.is_none() {
            #[cfg(test)]
            if let Some(f) = hook {
                f(tests::Event::Reserve, chunk);
            }
            let pixels = plan.chunk_pixels()?;
            self.buffers = Some((plan.samples(pixels)?, plan.rgb_buffer(pixels)?));
        }
        let (samples, rgb) = self.buffers.as_mut().unwrap();
        let (w, h) = self.decoder.chunk_data_dimensions(chunk);
        check_stop(stop)?;
        #[cfg(test)]
        if let Some(f) = hook {
            f(tests::Event::Read, chunk);
        }
        self.decoder
            .read_chunk_to_buffer(samples.as_buffer(0), chunk, w as usize)?;
        plan.rgb_rows(samples, w as usize * h as usize, rgb);
        Ok(())
    }

    fn rgb(&self, plan: &BandPlan, pixels: usize) -> &[u8] {
        let (samples, rgb) = self.buffers.as_ref().unwrap();
        if let (ColorType::RGB(8), DecodingResult::U8(v)) = (plan.color, samples) {
            &v[..pixels * 3]
        } else {
            &rgb[..pixels * 3]
        }
    }
}

/// Same row stride and chunk placement as tiff 0.9.1 read_image. The
/// destination belongs to Falcon and becomes the zoom source without a copy.
pub(super) fn whole(file: &File, prefix: &[u8], keep: crate::Keep) -> Result<Picture> {
    let mut input = band_input(file, prefix)?;
    let mut dir = directory(&mut input, file, None)?;
    let mut dec = open_decoder(input, dir.first)?;
    let source @ (w, h) = dec.dimensions()?;
    guard_source_dims(w, h, "TIFF")?;
    let color = dec.colortype()?;
    let (channels, bits) = match color {
        ColorType::Gray(bits @ (8 | 16)) => (1, bits),
        ColorType::RGB(bits @ (8 | 16)) => (3, bits),
        ColorType::RGBA(bits @ (8 | 16)) => (4, bits),
        ColorType::CMYK(8) => (4, 8),
        _ => anyhow::bail!("unsupported TIFF colour type/depth: {color:?}"),
    };
    ensure!(
        dec.find_tag_unsigned::<u16>(Tag::PlanarConfiguration)?.unwrap_or(1) == 1 || channels == 1,
        "unsupported planar TIFF"
    );
    ensure!(
        dec.find_tag_unsigned_vec::<u16>(Tag::SampleFormat)?.is_none_or(|v| v.iter().all(|&s| s == 1)),
        "unsupported TIFF sample format"
    );
    let compression = dec.find_tag_unsigned::<u16>(Tag::Compression)?.unwrap_or(1);
    let (cw, ch) = dec.chunk_dimensions();
    ensure!(cw > 0 && ch > 0, "empty TIFF chunk");
    let across = w.div_ceil(cw);
    let down = h.div_ceil(ch);
    across.checked_mul(down).ok_or(DecodeError::Oom)?;
    let plan = BandPlan {
        source,
        chunk: (cw, ch),
        across,
        channels,
        word_bytes: (bits / 8) as usize,
        color,
        compression,
    };
    let n = packed_len(w as usize, h as usize)?;
    let conversion = match (color, keep.any()) {
        (ColorType::RGB(8), _) | (ColorType::RGB(16) | ColorType::RGBA(_), true) => 0,
        (ColorType::Gray(16), true) => 6,
        _ => 3,
    };
    // Deflate and LZW stream into the destination. JPEG-in-TIFF also
    // materializes one decoded chunk and its component and coefficient planes.
    let scratch = plan.codec_scratch()?;
    let raster = packed_len(n, channels * plan.word_bytes)?;
    let peak = checked_sum(&[raster, scratch.max(packed_len(n, conversion)?), prefix.len(), dir.bytes as usize])?;
    dir.claim.resize("whole TIFF", peak as u64)?;
    let mut samples = plan.samples(n)?;
    let stop = crate::admission::stop();
    let never = AtomicBool::new(false);
    for band in 0..down {
        let first = packed_len(packed_len(band as usize, ch as usize)?, packed_len(w as usize, channels)?)?;
        plan.read_band_at(&mut dec, band, &mut samples, &|| stop.as_deref().unwrap_or(&never).load(Ordering::Acquire), first)?;
    }
    let pixels = match (color, samples) {
        (ColorType::RGB(8), DecodingResult::U8(b)) => Pixels::Rgb8(b),
        (ColorType::RGBA(8), DecodingResult::U8(b)) if keep.any() => Pixels::Rgba8(b),
        (ColorType::RGB(16), DecodingResult::U16(b)) if keep.any() => Pixels::Rgb16(b),
        (ColorType::RGBA(16), DecodingResult::U16(b)) if keep.any() => Pixels::Rgba16(b),
        (ColorType::Gray(16), DecodingResult::U16(b)) if keep.any() => {
            Pixels::Rgb16(crate::collect_pixels(packed_len(n, 3)?, b.into_iter().flat_map(|v| [v; 3]))?)
        }
        (_, samples) => {
            let mut rgb = plan.rgb_buffer(n)?;
            plan.rgb_rows(&samples, n, &mut rgb);
            Pixels::Rgb8(rgb)
        }
    };
    Ok((pixels, w, h))
}


mod strip_rows;

pub(super) fn can_sample(preview: &PreviewFacts, source: (u32, u32)) -> bool {
    let crate::admission::Layout::Tiff { chunk, compression, interleaved: true, .. } = preview.layout else {
        return false;
    };
    long_fit(source.0, source.1, 256).is_some_and(|(_, h)| {
        chunk.1 > 0 && (h <= source.1 / chunk.1 / 8
            || (chunk.0 == source.0 && strip_rows::eligible(source.1, chunk.1, h, compression)))
    })
}

pub(super) fn first(
    _path: &Path,
    file: &File,
    prefix: &[u8],
    preview: &PreviewFacts,
    level: Option<Level>,
    stop: &AtomicBool,
) -> Result<Option<(Vec<u8>, u32, u32)>> {
    let cancelled = || stop.load(Ordering::Acquire);
    check_stop(&cancelled)?;
    if let Some(level) = level {
        let batch = Batch {
            job: None,
            extra: &[],
            #[cfg(feature = "thumbnail-test-probe")]
            path: _path,
        };
        // Use the level's own raster, including the writer's rounding.
        let exact = PreviewFacts { main_dims: Some(level.size), ..Default::default() };
        let selection = Selection { preview: &exact, level: Some(level) };
        let read =
            || read_scaled(file, prefix, level.size.0.max(level.size.1), stop, |_, _| true, &batch, selection);
        #[cfg(test)]
        let read = || Arc::new(crate::alloc_probe::Group::default()).enter(read);
        let Some(mut result) = read()? else {
            return Ok(None);
        };
        let Some((pixels, w, h)) = result.main.take() else {
            return Ok(None);
        };
        return Ok(Some((pixels.into_rgb8()?, w, h)));
    }
    let Some(source) = preview.sampling_dims().filter(|&s| can_sample(preview, s)) else {
        return Ok(None);
    };
    let Some(size) = long_fit(source.0, source.1, 256) else {
        return Ok(None);
    };
    // The directory claim includes its buffered input. Reserve that buffer
    // through the initial scan, then keep the prefix charged for either sample.
    let _prefix = crate::admission::claim("TIFF first picture prefix", prefix.len() as u64)?;
    let buffer = crate::admission::claim("TIFF first picture input", INPUT_BUFFER as u64)?;
    let mut input = band_input(file, prefix)?;
    let mut dir = directory(&mut input, file, None)?;
    drop(buffer);
    let mut dec = open_decoder(input, dir.first)?;
    if dec.dimensions()? != source {
        return Ok(None);
    }
    let Some(plan) = BandPlan::from_directory(&mut dec, source, false)? else {
        return Ok(None);
    };
    let sample = (source.0, size.1);
    let reduction = streaming_rgb8::peak_bytes(sample, &[size])?;
    // A few unusually expensive bands can dominate the file. Check their
    // encoded lengths as well as the fraction of pixels to unpack.
    let row_at = |y: u32| ((2 * u64::from(y) + 1) * u64::from(source.1) / (2 * u64::from(size.1))) as u32;
    let counts = match dec.find_tag_unsigned_vec::<u64>(Tag::StripByteCounts)? {
        Some(counts) => counts,
        None => dec.find_tag_unsigned_vec::<u64>(Tag::TileByteCounts)?.context("missing TIFF chunk sizes")?,
    };
    let across = plan.across as usize;
    let sum = |sizes: &[u64]| sizes.iter().copied().map(u128::from).sum::<u128>();
    let budget = sum(&counts) / 4;
    let mut whole = size.1 <= source.1 / plan.chunk.1 / 8;
    if whole {
        let mut selected = 0u128;
        for y in 0..size.1 {
            check_stop(&cancelled)?;
            let at = (row_at(y) / plan.chunk.1) as usize * across;
            selected += sum(counts.get(at..at + across).context("short TIFF chunk table")?);
        }
        whole = selected <= budget;
    }
    // Keep the old sample, including its exact row within each band, whenever
    // it qualifies. A strip prefix needs room for just one full-width row.
    let (mut strips, pixels) = if whole {
        drop(counts);
        let (_, serial, _) = plan.peak_bytes(dir.entries, None, &[], 0)?;
        let charge = checked_sum(&[serial, reduction])?;
        dir.claim.resize("TIFF sparse bands", charge as u64)?;
        (None, plan.band_pixels()?)
    } else {
        if dec.get_chunk_type() != tiff::decoder::ChunkType::Strip
            || !strip_rows::eligible(source.1, plan.chunk.1, size.1, plan.compression.into())
        {
            return Ok(None);
        }
        let rows = strip_rows::Rows::new(
            cursor(file, prefix), &mut dir, &mut dec, &plan, counts, budget, reduction,
        )?;
        (Some(rows), source.0 as usize)
    };
    let mut reducer = Reducer::new(sample)?;
    reducer.subscribe(size, stop)?;
    let mut samples = plan.samples(pixels)?;
    let mut rgb = plan.rgb_buffer(source.0 as usize)?;
    let mut result = None;
    let pitch = packed_len(source.0 as usize, plan.channels)?;
    for y in 0..size.1 {
        let at = if let Some(rows) = &mut strips {
            rows.read(y, size.1, &mut samples, &cancelled)?;
            0
        } else {
            let row = row_at(y);
            plan.read_band_at(&mut dec, row / plan.chunk.1, &mut samples, &cancelled, 0)?;
            packed_len((row % plan.chunk.1) as usize, pitch)?
        };
        let line = match &samples {
            DecodingResult::U8(data) if plan.color == ColorType::RGB(8) => &data[at..at + pitch],
            DecodingResult::U8(data) => {
                plan.convert(&data[at..at + pitch], &mut rgb, |v| v);
                &rgb
            }
            DecodingResult::U16(data) => {
                plan.convert(&data[at..at + pitch], &mut rgb, |v| (v >> 8) as u8);
                &rgb
            }
            _ => unreachable!(),
        };
        if reducer.push(line, stop, |_, p| result = Some((p.rgb, size.0, size.1)))? == Flow::Stop {
            break;
        }
    }
    check_stop(&cancelled)?;
    Ok(result)
}
