//! Locate the photo view's compressed camera JPEG. Only complete directory lists
//! can answer directly. The fallback remembers offsets, never compressed pixels.
use crate::{
    admission::{self, Layout},
    cr3_view, head,
    jpeg_input::{self, Allocation, Version},
    Result, Shot,
};
use anyhow::{ensure, Context};
use jpeg_decoder::{Decoder, ImageInfo};
use std::{
    collections::HashMap,
    fs::File,
    io::{self, BufRead, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, LazyLock, Mutex, OnceLock,
    },
};

// Preserve the winner of a successful old search when another image follows it.
// This is a priority boundary only. A picture may start or end anywhere.
pub(crate) const LEGACY_END: u64 = 600_000_000;
pub(crate) const TABLE_ROOM: u64 = head::READ_BYTE_CAP as u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    start: u64,
    pub len: u64,
    dims: (u32, u32),
    layout: Layout,
}

impl Place {
    fn new(start: u64, len: u64, info: ImageInfo) -> Self {
        let channels = match info.pixel_format {
            jpeg_decoder::PixelFormat::RGB24 => 3,
            jpeg_decoder::PixelFormat::CMYK32 => 4,
            _ => 1,
        };
        Self {
            start,
            len,
            dims: (info.width.into(), info.height.into()),
            layout: Layout::Jpeg {
                progressive: info.coding_process != jpeg_decoder::CodingProcess::DctSequential,
                channels,
            },
        }
    }
}

#[derive(Default)]
struct Entry {
    // A queue probe never waits on a scan. Concurrent decoders of one version
    // serialize discovery only. They read the chosen bytes independently.
    place: OnceLock<Option<Place>>,
    searching: Mutex<()>,
}
type Store = HashMap<PathBuf, (Version, Arc<Entry>)>;
static PLACES: LazyLock<Mutex<Store>> = LazyLock::new(Default::default);
fn entry(path: &Path, version: Version) -> Arc<Entry> {
    let mut store = PLACES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((v, hit)) = store.get(path) {
        if *v == version {
            return hit.clone();
        }
    }
    if store.len() >= 8192 {
        store.clear();
    }
    let slot = Arc::new(Entry::default());
    store.insert(path.to_owned(), (version, slot.clone()));
    slot
}

#[cfg(test)]
pub(super) fn forget(path: &Path) {
    PLACES.lock().unwrap().remove(path);
}

struct Source<'a> {
    file: &'a mut File,
    stop: Option<Arc<AtomicBool>>,
}
impl Read for Source<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.stop.as_ref().is_some_and(|s| s.load(Ordering::Relaxed)) {
            return Err(io::Error::other("RAW preview stopped"));
        }
        let n = buf.len().min(jpeg_input::BLOCK);
        let got = self.file.read(&mut buf[..n])?;
        #[cfg(test)]
        crate::raw_preview_tests::record(self.file.stream_position()? - got as u64, got);
        Ok(got)
    }
}
impl Seek for Source<'_> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.file.seek(to)
    }
}

fn info(bytes: &[u8]) -> Option<ImageInfo> {
    if !bytes.starts_with(&[255, 216, 255]) {
        return None;
    }
    let mut decoder = Decoder::new(bytes);
    decoder.read_info().ok()?;
    decoder.info()
}

fn table(source: &mut Source<'_>, version: Version) -> Result<Option<(Place, Vec<u8>)>> {
    let _room = admission::claim("RAW preview table", TABLE_ROOM)?;
    let Some(image) = head::camera(source, version.len)? else { return Ok(None) };
    let start = image.range.start;
    let len = image.range.end - start;
    // Save the winning header for the actual read. RAF supplies only location
    // and length. A late SOF can still use the table's declared dimensions.
    source.seek(SeekFrom::Start(start))?;
    let mut prefix = jpeg_input::bytes(len.min(4096) as usize, 0, Allocation::Metadata)?;
    source.read_exact(&mut prefix)?;
    let place = if let Some(frame) = info(&prefix) {
        let p = Place::new(start, len, frame);
        if image.dims.is_some_and(|d| d != p.dims) {
            return Ok(None);
        }
        p
    } else {
        if !prefix.starts_with(&[255, 216, 255]) {
            return Ok(None);
        }
        Place {
            start,
            len,
            dims: image.dims.unwrap_or_default(),
            layout: Layout::Jpeg { progressive: true, channels: 4 },
        }
    };
    Ok(Some((place, prefix)))
}

/// Scheduling reads only a local table or a previous answer. Unknown containers
/// wait for a real decode grant before doing any linear work.
pub(super) fn open(shot: &Shot) -> Result<Option<admission::Input>> {
    let Some(path) = shot.raw.as_deref().filter(|_| !shot.cloud_placeholder) else { return Ok(None) };
    let meta = std::fs::metadata(path)?;
    if crate::metadata_is_cloud_placeholder(&meta) {
        return Ok(None);
    }
    let version = Version::from_metadata(meta)?;
    let cached = entry(path, version).place.get().copied();
    let enabled = crate::FASTER_RAW_PREVIEW.load(Ordering::Relaxed);
    if cached == Some(None) || cached.is_none() && !enabled {
        return Ok(None);
    }
    let mut file = File::open(path)?;
    version.check(&file)?;
    let (place, prefix) = if let Some(Some(place)) = cached {
        (place, Vec::new())
    } else {
        let mut source = Source { file: &mut file, stop: admission::stop() };
        let Some(choice) = table(&mut source, version)? else { return Ok(None) };
        version.check(&file)?;
        choice
    };
    let mut facts = head::HeadFacts::default();
    facts.preview.camera = Some(place);
    facts.preview.main_dims = Some(place.dims);
    facts.preview.layout = place.layout;
    Ok(Some(admission::Input { file, head: head::FinishedPreviewHead { facts, prefix, version } }))
}

fn load(source: &mut Source<'_>, place: Place, mut bytes: Vec<u8>) -> Result<Vec<u8>> {
    let _room = admission::claim("RAW embedded JPEG", place.len)?;
    let len = usize::try_from(place.len).map_err(|_| crate::DecodeError::Oom)?;
    let held = bytes.len();
    jpeg_input::reserve(&mut bytes, len - held, Allocation::Input)?;
    bytes.resize(len, 0);
    source.seek(SeekFrom::Start(place.start + held as u64))?;
    source.read_exact(&mut bytes[held..])?;
    Ok(bytes)
}

pub(super) fn read(path: &Path, cloud: bool, indexed: bool) -> Result<Vec<u8>> {
    let local = indexed && !cloud && !crate::file_is_cloud_placeholder(path);
    let prepared = admission::take(path);
    let (mut file, version, choice) = if let Some(input) = prepared {
        let place = input.head.facts.preview.camera;
        let (file, version, prefix) = input.parts();
        version.check(&file)?;
        ensure!(Version::from_metadata(std::fs::metadata(path)?)? == version, "RAW changed before preview");
        (file, version, place.map(|p| (p, prefix)))
    } else {
        let file = File::open(path)?;
        let version = Version::of(&file)?;
        (file, version, None)
    };
    let mut src = Source { file: &mut file, stop: admission::stop() };
    let slot = entry(path, version);
    let (result, dims) = locate(&mut src, path, version, &slot, local, choice)?;
    version.check(&file)?;
    admission::camera_read(path, dims);
    Ok(result)
}

type Picture = (Vec<u8>, (u32, u32));

fn located(src: &mut Source<'_>, place: Place) -> Result<Picture> {
    Ok((load(src, place, Vec::new())?, place.dims))
}

fn locate(
    src: &mut Source<'_>,
    path: &Path,
    version: Version,
    slot: &Entry,
    local: bool,
    choice: Option<(Place, Vec<u8>)>,
) -> Result<Picture> {
    let missing = "no embedded JPEG preview in raw";
    if let Some(hit) = slot.place.get() {
        return located(src, hit.context(missing)?);
    }
    if local {
        let indexed = match choice {
            Some(p) => Some(p),
            None => table(src, version)?,
        };
        if let Some((p, bytes)) = indexed {
            let mut picture = load(src, p, bytes)?;
            if let Some(frame) = info(&picture) {
                let dims = (u32::from(frame.width), u32::from(frame.height));
                if p.dims == (0, 0) || p.dims == dims {
                    if let Some(end) = crate::embedded_jpeg_end(&picture, 0) {
                        picture.truncate(end);
                        return Ok((picture, dims));
                    }
                }
            }
        }
    }
    let guard = slot.searching.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(hit) = slot.place.get() {
        drop(guard);
        return located(src, hit.context(missing)?);
    }
    crate::check_zoom_stop(src.stop.as_deref())?;
    if local && cr3_view::local_stamp(path, false, version.len) == Some((version.len, version.modified)) {
        src.rewind()?;
        if let Some((start, picture)) =
            cr3_view::from_file(src.file, (version.len, version.modified), version.len)?
        {
            let place = Place::new(start, picture.len() as u64, info(&picture).context(missing)?);
            let _ = slot.place.set(Some(place));
            return Ok((picture, place.dims));
        }
    }
    #[cfg(test)]
    cr3_view::ORDINARY_SCANS.set(cr3_view::ORDINARY_SCANS.get() + 1);
    src.rewind()?;
    let found = search(src, version.len)?;
    crate::check_zoom_stop(src.stop.as_deref())?;
    version.check(src.file)?;
    let _ = slot.place.set(found);
    drop(guard);
    located(src, found.context(missing)?)
}

/// Leave the reader just past the literal marker. Carry partial matches over
/// block boundaries, including FF FF D8 FF and very short physical reads.
fn find(r: &mut (impl BufRead + Seek), needle: &[u8]) -> io::Result<Option<u64>> {
    let mut at = r.stream_position()?;
    let mut matched = 0;
    loop {
        let bytes = r.fill_buf()?;
        if bytes.is_empty() {
            return Ok(None);
        }
        let mut i = 0;
        while i < bytes.len() {
            if matched == 0 {
                let Some(delta) = memchr::memchr(255, &bytes[i..]) else {
                    i = bytes.len();
                    break;
                };
                i += delta;
            }
            let c = bytes[i];
            i += 1;
            if c == needle[matched] {
                matched += 1;
                if matched == needle.len() {
                    r.consume(i);
                    return Ok(Some(at + i as u64 - needle.len() as u64));
                }
            } else {
                matched = usize::from(c == 255);
            }
        }
        r.consume(i);
        at += i as u64;
    }
}

/// Preserve the old SOI probe count, literal EOI skip and cumulative work
/// guard. A missing EOI does not hide another candidate in the same block.
fn search(src: &mut Source<'_>, len: u64) -> Result<Option<Place>> {
    let stop = src.stop.clone();
    let block = len.min(jpeg_input::BLOCK as u64);
    let _room = admission::claim("RAW search block", block)?;
    let mut r = jpeg_input::buffered(src, block as usize)?;
    let mut best = None;
    let mut area = 0;
    let mut scanned = 0u64;
    let budget = len.saturating_mul(4).max(64 << 20);
    for _ in 0..crate::MAX_RAW_JPEG_CANDIDATES {
        crate::check_zoom_stop(stop.as_deref())?;
        if scanned >= budget {
            break;
        }
        let Some(at) = find(&mut r, &[255, 216, 255])? else {
            break;
        };
        if at + 3 >= len || at >= LEGACY_END && best.is_some_and(|p: Place| p.start < LEGACY_END) {
            break;
        }
        r.seek(SeekFrom::Start(at))?;
        let mut decoder = Decoder::new(&mut r);
        match decoder.read_info() {
            Ok(()) => {
                if let Some(frame) = decoder.info() {
                    let pixels = u64::from(frame.width) * u64::from(frame.height);
                    if pixels > area {
                        best = Some(Place::new(at, 0, frame));
                        area = pixels;
                    }
                }
                r.seek(SeekFrom::Start(at + 3))?;
                let eoi = find(&mut r, &[255, 217])?;
                scanned = scanned.saturating_add(eoi.unwrap_or(len) - (at + 3));
                if eoi.is_some() {
                    continue;
                }
            }
            Err(jpeg_decoder::Error::Io(e)) if e.kind() != io::ErrorKind::UnexpectedEof => return Err(e.into()),
            Err(_) => (),
        }
        r.seek(SeekFrom::Start(at + 1))?;
    }
    if let Some(place) = &mut best {
        r.seek(SeekFrom::Start(place.start + 2))?;
        let end = match jpeg_end(&mut r, len) {
            Ok(end) => end.unwrap_or(len),
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => len,
            Err(e) => return Err(e.into()),
        };
        place.len = end - place.start;
    }
    Ok(best)
}

/// The winning range, unlike candidate skipping, respects JPEG segment
/// lengths. Start immediately after SOI. Stop at the first outer EOI.
pub(super) fn jpeg_end(r: &mut (impl BufRead + Seek), len: u64) -> io::Result<Option<u64>> {
    let mut scan = false;
    loop {
        if scan {
            loop {
                let data = r.fill_buf()?;
                if data.is_empty() {
                    return Ok(None);
                }
                let found = memchr::memchr(255, data);
                let n = found.unwrap_or(data.len());
                r.consume(n);
                if found.is_some() {
                    break;
                }
            }
        }
        let mut byte = [0];
        r.read_exact(&mut byte)?;
        if byte[0] != 255 {
            return Ok(None);
        }
        while byte[0] == 255 {
            r.read_exact(&mut byte)?;
        }
        match byte[0] {
            0xd9 => return r.stream_position().map(Some),
            0 | 0xd0..=0xd7 if scan => continue,
            1 => continue,
            0 | 0xd8 | 0xd0..=0xd7 => return Ok(None),
            marker => {
                let mut size = [0; 2];
                r.read_exact(&mut size)?;
                let size = u16::from_be_bytes(size);
                if size < 2 || r.seek(SeekFrom::Current(i64::from(size) - 2))? > len {
                    return Ok(None);
                }
                scan = marker == 0xda || marker == 0xdc && scan;
            }
        }
    }
}
