//! Canon's single-sample CR3 tracks can supply a requested compressed JPEG directly.
//! The block search also considers JPEGs outside those tracks. Verify the prefix and trailer
//! before returning the sample; the caller retains the original scan for ambiguous inputs.

use std::io::Read;
use std::ops::Range;

use jpeg_decoder::Decoder;
use memchr::memmem;

const PREFIX_LIMIT: usize = 2 * 1024 * 1024;
const BLOCK: usize = crate::jpeg_input::BLOCK;
const CANON: &[u8; 16] = &[
    0x85, 0xc0, 0xb6, 0x87, 0x82, 0x0f, 0x11, 0xe0, 0x81, 0x11, 0xf4, 0xce, 0x46, 0x2b, 0x6a, 0x48,
];

fn word(b: &[u8]) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(..4)?.try_into().ok()?))
}

fn fields(bytes: &[u8], expected: &[u32]) -> bool {
    bytes.len() == 4 * expected.len()
        && bytes
            .chunks_exact(4)
            .zip(expected)
            .all(|(b, &n)| word(b) == Some(n))
}

type BoxBody<'a> = (&'a [u8], &'a [u8]);

/// Validated, complete children only. Limit count before allocating from a box's contents.
fn boxes(mut bytes: &[u8]) -> Option<Vec<BoxBody<'_>>> {
    let mut result = Vec::new();
    while !bytes.is_empty() {
        if result.len() == 64 {
            return None;
        }
        let size = word(bytes)? as usize;
        let kind = bytes.get(4..8)?;
        result.push((kind, bytes.get(8..size)?));
        bytes = bytes.get(size..)?;
    }
    Some(result)
}

fn one<'a>(boxes: &[(&[u8], &'a [u8])], kind: &[u8; 4]) -> Option<&'a [u8]> {
    let mut hits = boxes.iter().filter(|(k, _)| *k == kind);
    let (_, data) = hits.next()?;
    hits.next().is_none().then_some(*data)
}

fn track(data: &[u8], expected: &[u8; 4]) -> Option<Range<u64>> {
    let mdia = boxes(one(&boxes(data)?, b"mdia")?)?;
    let minf = boxes(one(&mdia, b"minf")?)?;
    let tables = boxes(one(&minf, b"stbl")?)?;
    let sd = one(&tables, b"stsd")?;
    if !fields(sd.get(..8)?, &[0, 1])
        || sd.get(12..16)? != expected
        || word(&sd[8..])? as usize != sd.len() - 8
    {
        return None;
    }
    let sc = one(&tables, b"stsc")?;
    if !fields(sc, &[0, 1, 1, 1, 1]) {
        return None;
    }
    let ts = one(&tables, b"stts")?;
    if ts.len() != 16 || !fields(&ts[..12], &[0, 1, 1]) {
        return None;
    }
    let sz = one(&tables, b"stsz")?;
    if word(sz)? != 0 || word(sz.get(8..)?)? != 1 {
        return None;
    }
    let len = match (word(sz.get(4..)?)?, sz.len()) {
        (0, 16) => word(&sz[12..])?,
        (n, 12) => n,
        _ => return None,
    };
    let co = one(&tables, b"co64")?;
    if len == 0
        || co.len() != 16
        || !fields(&co[..8], &[0, 1])
        || tables.iter().any(|(k, _)| *k == b"stco" || *k == b"stz2")
    {
        return None;
    }
    let start = u64::from_be_bytes(co[8..].try_into().ok()?);
    Some(start..start.checked_add(u64::from(len))?)
}

/// Read the cloud state before opening. Opening one explicitly requested cloud-only RAW can
/// hydrate it. Passing that file through the original read avoids a retry of downloaded bytes.
pub(super) fn local_stamp(
    path: &std::path::Path,
    placeholder: bool,
    cap: u64,
) -> Option<(u64, std::time::SystemTime)> {
    if placeholder || !path.extension()?.eq_ignore_ascii_case("cr3") {
        return None;
    }
    stamp(&std::fs::metadata(path).ok()?, cap)
}

fn stamp(meta: &std::fs::Metadata, cap: u64) -> Option<(u64, std::time::SystemTime)> {
    if !meta.is_file() || meta.len() > cap || crate::metadata_is_cloud_placeholder(meta) {
        return None;
    }
    Some((meta.len(), meta.modified().ok()?))
}

#[cfg(test)]
thread_local! {
    static INDEX_ATTEMPTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub(super) static ORDINARY_SCANS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub(super) fn from_file(
    file: &mut std::fs::File,
    before: (u64, std::time::SystemTime),
    cap: u64,
) -> std::io::Result<Option<(u64, Vec<u8>)>> {
    use std::io::Seek;
    #[cfg(test)]
    INDEX_ATTEMPTS.set(INDEX_ATTEMPTS.get() + 1);
    if file.metadata().ok().and_then(|m| stamp(&m, cap)) != Some(before) {
        return Ok(None);
    }
    if let Some(bytes) = checked_read(file, before.0)? {
        if file.metadata().ok().and_then(|m| stamp(&m, cap)) == Some(before) {
            return Ok(Some(bytes));
        }
    }
    file.rewind()?;
    Ok(None)
}

/// A short file is an ambiguous layout. A real operating-system read failure is the
/// original reader's error and must not silently turn into a second, successful attempt.
fn checked_read(reader: &mut impl Read, file_len: u64) -> std::io::Result<Option<(u64, Vec<u8>)>> {
    struct Source<'a, R> {
        reader: &'a mut R,
        error: Option<std::io::Error>,
    }
    impl<R: Read> Read for Source<'_, R> {
        fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
            match self.reader.read(bytes) {
                Err(e) if e.kind() != std::io::ErrorKind::Interrupted => {
                    let kind = e.kind();
                    self.error = Some(e);
                    Err(kind.into())
                }
                result => result,
            }
        }
    }
    let mut source = Source {
        reader,
        error: None,
    };
    let result = verified(&mut source, file_len);
    match source.error {
        Some(error) => Err(error),
        None => Ok(result),
    }
}

/// The known four-track layout has three Canon image designations, followed by timed metadata.
/// In this layout the full JPEG is the first CRAW track. Do not guess at other designations.
fn sample(movie: &[u8], mdat: Range<u64>) -> Option<Range<u64>> {
    let children = boxes(movie)?;
    let mut canon = children.iter().filter_map(|(k, v)| {
        (*k == b"uuid")
            .then(|| v.strip_prefix(CANON.as_slice()))
            .flatten()
    });
    let descriptor = boxes(canon.next()?)?;
    if canon.next().is_some() {
        return None;
    }
    let cctp = one(&descriptor, b"CCTP")?;
    if !fields(cctp.get(..12)?, &[0, 1, 3]) {
        return None;
    }
    let designations = boxes(&cctp[12..])?;
    if designations.len() != 3 {
        return None;
    }
    for ((kind, data), (ty, index)) in designations.iter().zip([(16, 1), (1, 2), (0, 3)]) {
        if *kind != b"CCDT" || !fields(data, &[0, ty, 0, index]) {
            return None;
        }
    }
    let mut tracks = children
        .iter()
        .filter_map(|(k, v)| (*k == b"trak").then_some(*v));
    let mut previous_end = mdat.start;
    let mut first = None;
    for ty in [b"CRAW", b"CRAW", b"CRAW", b"CTMD"] {
        let range = track(tracks.next()?, ty)?;
        if range.start < previous_end || range.end > mdat.end {
            return None;
        }
        previous_end = range.end;
        if first.is_none() {
            first = Some(range);
        }
    }
    let first = first?;
    (tracks.next().is_none() && first.start == mdat.start).then_some(first)
}

fn append(reader: &mut impl Read, bytes: &mut Vec<u8>, len: usize) -> Option<()> {
    if len > PREFIX_LIMIT {
        return None;
    }
    let at = bytes.len();
    crate::jpeg_input::reserve(bytes, len - at, crate::jpeg_input::Allocation::Metadata).ok()?;
    bytes.resize(len, 0);
    reader.read_exact(bytes.get_mut(at..)?).ok()
}

/// Keep the prefix in its original order so its smaller previews can be checked. Read each
/// top-level box header once, including the wide mdat header.
fn index(reader: &mut impl Read, file_len: u64) -> Option<(Vec<u8>, Range<u64>)> {
    let mut prefix = Vec::new();
    let mut movie = None;
    for _ in 0..32 {
        let at = prefix.len();
        append(reader, &mut prefix, at + 8)?;
        let typ: [u8; 4] = prefix[at + 4..at + 8].try_into().ok()?;
        let size = match word(&prefix[at..])? {
            0 => return None,
            1 => {
                append(reader, &mut prefix, at + 16)?;
                u64::from_be_bytes(prefix[at + 8..].try_into().ok()?)
            }
            n => u64::from(n),
        };
        let end = (at as u64).checked_add(size)?;
        let body = prefix.len();
        if end < body as u64 || end > file_len || (at == 0 && &typ != b"ftyp") {
            return None;
        }
        if &typ == b"mdat" {
            if end != file_len {
                return None;
            }
            let selected = sample(prefix.get(movie?)?, body as u64..end)?;
            return Some((prefix, selected));
        }
        let end = usize::try_from(end).ok()?;
        append(reader, &mut prefix, end)?;
        match &typ {
            b"ftyp" if at == 0 && prefix[body..].starts_with(b"crx ") => (),
            b"moov" if movie.is_none() => movie = Some(body..end),
            b"uuid" | b"free" | b"skip" => (),
            _ => return None,
        }
    }
    None
}

/// A rejected header is conclusive only if the decoder never asked for bytes beyond the
/// slice. A candidate that straddles a read block goes to the original scanner.
struct Header<'a> {
    bytes: &'a [u8],
    short: bool,
}

impl Read for Header<'_> {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        self.short |= !out.is_empty() && self.bytes.is_empty();
        self.bytes.read(out)
    }
}

fn verify(bytes: &[u8], prefix_area: Option<u64>, probes: &mut usize) -> Option<()> {
    let soi = memmem::Finder::new(&[255, 216, 255]);
    let mut p = 0;
    while let Some(delta) = soi.find(&bytes[p..]) {
        p += delta;
        *probes += 1;
        if *probes >= super::MAX_RAW_JPEG_CANDIDATES {
            return None;
        }
        let mut header = Header {
            bytes: &bytes[p..],
            short: false,
        };
        let mut jpeg = Decoder::new(&mut header);
        let valid = jpeg.read_info().is_ok();
        let info = jpeg.info();
        if header.short {
            return None;
        }
        if valid {
            let info = info?;
            if u64::from(info.width) * u64::from(info.height) >= prefix_area? {
                return None;
            }
            // largest_embedded_jpeg skips to the first literal EOI, even inside an APP segment.
            p += 3 + memmem::find(&bytes[p + 3..], &[255, 217])? + 2;
        } else {
            p += 1;
        }
    }
    Some(())
}

#[cfg(test)]
fn read(reader: &mut impl Read, file_len: u64) -> Option<Vec<u8>> {
    verified(reader, file_len).map(|(_, bytes)| bytes)
}

fn verified(reader: &mut impl Read, file_len: u64) -> Option<(u64, Vec<u8>)> {
    use crate::jpeg_input::{self, Allocation};
    let stop = crate::admission::stop();
    let _table = crate::admission::claim("CR3 index", file_len.min(PREFIX_LIMIT as u64)).ok()?;
    let (prefix, range) = index(reader, file_len)?;
    let len = range.end - range.start;
    let _picture = crate::admission::claim("CR3 picture", len).ok()?;
    let mut picture = jpeg_input::bytes(usize::try_from(len).ok()?, 0, Allocation::Input).ok()?;
    for chunk in picture.chunks_mut(BLOCK) {
        crate::check_zoom_stop(stop.as_deref()).ok()?;
        reader.read_exact(chunk).ok()?;
    }
    if !picture.starts_with(&[255, 216, 255])
        || prefix.ends_with(&[255, 216])
        || super::embedded_jpeg_end(&picture, 0)? != picture.len()
        || memmem::find(&picture[3..], &[255, 217])? + 5 != picture.len()
    {
        return None;
    }
    let mut decoder = Decoder::new(&picture[..]);
    decoder.read_info().ok()?;
    let info = decoder.info()?;
    let area = u64::from(info.width) * u64::from(info.height);
    let mut probes = 0;
    verify(&prefix, Some(area), &mut probes)?;
    drop(prefix);
    drop(_table);
    let mut left = file_len - range.end;
    let size = left.min(BLOCK as u64) + 2;
    let _block = crate::admission::claim("CR3 verification", size).ok()?;
    let mut block = jpeg_input::bytes(size as usize, 0, Allocation::Input).ok()?;
    let mut carry = 0;
    while left > 0 {
        crate::check_zoom_stop(stop.as_deref()).ok()?;
        let n = left.min(BLOCK as u64) as usize;
        let end = carry + n;
        reader.read_exact(&mut block[carry..end]).ok()?;
        verify(&block[..end], None, &mut probes)?;
        carry = end.min(2);
        block.copy_within(end - carry..end, 0);
        left -= n as u64;
    }
    Some((range.start, picture))
}
#[cfg(test)]
#[path = "cr3_view_tests.rs"]
mod tests;
