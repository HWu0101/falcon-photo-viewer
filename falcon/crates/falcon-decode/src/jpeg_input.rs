//! A finished JPEG stays on one open file across header inspection, decoding and retries.
use super::{decode::DecodeError, Result};
use std::fs::File;
use std::io::{self, BufRead, Read, Seek, SeekFrom};
use std::time::SystemTime;

pub(super) const BLOCK: usize = 128 * 1024;

#[derive(Clone, Copy)]
pub(super) enum Allocation { Input, Metadata, Output }

pub(super) fn reserve<T>(v: &mut Vec<T>, additional: usize, site: Allocation) -> Result<()> {
    if additional <= v.capacity() - v.len() { return Ok(()); }
    #[cfg(any(test, feature = "jpeg-allocation-test-probe"))]
    let name = match site {
        Allocation::Input => "input", Allocation::Metadata => "metadata", Allocation::Output => "output",
    };
    #[cfg(any(test, feature = "jpeg-allocation-test-probe"))]
    if super::jpeg_allocation_probe::FAIL.get() == Some(name)
        || (name == "metadata" && super::jpeg_allocation_probe::METADATA_SIZE.get() == Some(additional)) {
        super::jpeg_allocation_probe::METADATA_SIZE.set(None);
        super::jpeg_allocation_probe::FAIL.set(None);
        return Err(DecodeError::Oom.into());
    }
    let _ = site;
    v.try_reserve_exact(additional).map_err(|_| DecodeError::Oom)?;
    Ok(())
}

pub(super) fn bytes(len: usize, fill: u8, site: Allocation) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    reserve(&mut out, len, site)?;
    out.resize(len, fill);
    Ok(out)
}

pub(super) fn packed_len(pixels: usize, channels: usize) -> Result<usize> {
    Ok(pixels.checked_mul(channels).ok_or(DecodeError::Oom)?)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Version {
    pub len: u64,
    pub(super) modified: SystemTime,
}

impl Version {
    pub fn of(file: &File) -> io::Result<Self> {
        Self::from_metadata(file.metadata()?)
    }

    pub(super) fn from_metadata(metadata: std::fs::Metadata) -> io::Result<Self> {
        Ok(Self { len: metadata.len(), modified: metadata.modified()? })
    }

    pub fn check(self, file: &File) -> io::Result<()> {
        if self != Self::of(file)? { return Err(io::Error::other("JPEG changed during decode")); }
        Ok(())
    }
}

/// Generic decoder buffer. Embedded streams only need Read. A finished JPEG can
/// also rewind, with small files and already-probed headers served from this buffer.
pub(super) struct Buffered<R, const DIRECT: bool = false> {
    inner: R,
    buf: Vec<u8>,
    pos: usize,
    end: usize,
}

pub(super) fn buffered<R: Read>(inner: R, capacity: usize) -> Result<Buffered<R>> {
    Buffered::new(inner, capacity)
}

impl<R: Read, const DIRECT: bool> Buffered<R, DIRECT> {
    pub(super) fn new(inner: R, capacity: usize) -> Result<Self> {
        Ok(Self { inner, buf: bytes(capacity, 0, Allocation::Input)?, pos: 0, end: 0 })
    }

    #[cold]
    fn read_across_blocks(&mut self, out: &mut [u8]) -> io::Result<()> {
        // Take delegates to read() with the standard read_exact loop, including
        // Interrupted retries and UnexpectedEof on a truncated input.
        self.take(out.len() as u64).read_exact(out)
    }
}

impl<R: Read, const DIRECT: bool> Read for Buffered<R, DIRECT> {
    // Huffman decoding calls read_exact for each compressed byte. Keep that
    // load as cheap as a slice cursor, with refill and short reads off its path.
    #[inline(always)]
    fn read_exact(&mut self, out: &mut [u8]) -> io::Result<()> {
        if DIRECT {
            // TIFF reads multi-byte fields. Like BufReader, serve a field already in the buffer in one copy.
            if out.len() <= self.end - self.pos {
                out.copy_from_slice(&self.buf[self.pos..self.pos + out.len()]);
                self.pos += out.len();
                return Ok(());
            }
        } else if let [byte] = out {
            if self.pos < self.end {
                *byte = self.buf[self.pos];
                self.pos += 1;
                return Ok(());
            }
        }
        self.read_across_blocks(out)
    }

    #[inline]
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        // Match BufReader's direct large reads for TIFF. JPEG retains its bounded refill pattern.
        if DIRECT && self.pos == self.end && out.len() >= self.buf.len() {
            self.pos = 0;
            self.end = 0;
            return self.inner.read(out);
        }
        let src = self.fill_buf()?;
        let n = out.len().min(src.len());
        out[..n].copy_from_slice(&src[..n]);
        self.consume(n);
        Ok(n)
    }
}

impl<R: Read, const DIRECT: bool> BufRead for Buffered<R, DIRECT> {
    #[inline]
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        if self.pos == self.end {
            self.end = self.inner.read(&mut self.buf)?;
            self.pos = 0;
        }
        Ok(&self.buf[self.pos..self.end])
    }

    #[inline]
    fn consume(&mut self, n: usize) { self.pos += n.min(self.end - self.pos); }
}

impl<R: Seek, const DIRECT: bool> Seek for Buffered<R, DIRECT> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let end = self.inner.stream_position()?;
        let start = end - self.end as u64;
        let target = match to {
            SeekFrom::Start(n) => n,
            SeekFrom::Current(d) => (start + self.pos as u64).checked_add_signed(d)
                .ok_or(io::ErrorKind::InvalidInput)?,
            SeekFrom::End(d) => self.inner.seek(SeekFrom::End(d))?,
        };
        if !matches!(to, SeekFrom::End(_)) && (start..=end).contains(&target) {
            self.pos = (target - start) as usize;
        } else {
            self.inner.seek(SeekFrom::Start(target))?;
            self.pos = 0;
            self.end = 0;
        }
        Ok(target)
    }
}

/// The logical file position is independent of any OS decoder borrowing the same
/// handle. A short read is legal; growth beyond the original extent is never read.
pub(super) struct Extent<'a> {
    file: &'a File,
    len: u64,
    at: u64,
    stop: Option<&'a std::sync::atomic::AtomicBool>,
}

impl Read for Extent<'_> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.stop.is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Relaxed)) {
            return Err(io::Error::other("zoom preparation stopped"));
        }
        let n = self.len.saturating_sub(self.at).min(out.len() as u64) as usize;
        if n == 0 { return Ok(0); }
        // A streamed JPEG refills inside the decoder. Separate its I/O from CPU time
        // in the existing optional stage breakdown, including waits on shared storage.
        let _io = crate::stage_timing::begin(crate::stage_timing::Part::CodecIo);
        self.file.seek(SeekFrom::Start(self.at))?;
        let n = self.file.read(&mut out[..n])?;
        self.at += n as u64;
        #[cfg(test)]
        super::jpeg_stream_tests::BYTES.set(super::jpeg_stream_tests::BYTES.get() + n as u64);
        #[cfg(test)]
        super::jpeg_stream_tests::READ_END.set(super::jpeg_stream_tests::READ_END.get().max(self.at));
        Ok(n)
    }
}

impl Seek for Extent<'_> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.at = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::Current(d) => self.at.checked_add_signed(d),
            SeekFrom::End(d) => self.len.checked_add_signed(d),
        }.ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.at)
    }
}

pub(super) fn file_reader<'a>(
    file: &'a File, version: Version, mut prefix: Vec<u8>, stop: Option<&'a std::sync::atomic::AtomicBool>,
) -> Result<Buffered<Extent<'a>>> {
    version.check(file)?;
    let end = prefix.len();
    anyhow::ensure!(end as u64 <= version.len, "JPEG prefix exceeds file length");
    let size = version.len.min(BLOCK as u64) as usize;
    if size > end {
        reserve(&mut prefix, size - end, Allocation::Input)?;
        prefix.resize(size, 0);
    }
    #[cfg(test)]
    super::jpeg_stream_tests::INPUT_PEAK.set(super::jpeg_stream_tests::INPUT_PEAK.get().max(prefix.capacity()));
    Ok(Buffered { inner: Extent { file, len: version.len, at: end as u64, stop }, buf: prefix, pos: 0, end })
}
