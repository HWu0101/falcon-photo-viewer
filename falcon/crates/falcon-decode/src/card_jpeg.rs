//! One request owns the compressed input until the last decoder that can use it returns.
//! A header refusal carries the prefix into the bounded CPU reader. A later refusal
//! carries the entire verified slice. Neither path reopens the JPEG.
use super::{
    decode_finished_jpeg, decode_jpeg_arm_reader,
    jpeg_input::{self, Allocation, Version},
    time_stage, DecodeError, Shot, Stage,
};
use std::{
    fs::File,
    io::{Cursor, Read, Seek, SeekFrom},
};

pub struct CardJpeg<'a> {
    shot: &'a Shot,
    file: Option<(File, Version)>,
    bytes: Vec<u8>,
    len: usize,
    _camera: Option<crate::admission::Claim>,
}

fn read_error(e: std::io::Error) -> DecodeError {
    match e.kind() {
        std::io::ErrorKind::OutOfMemory => DecodeError::Oom,
        _ => DecodeError::Io,
    }
}

fn classify(e: anyhow::Error) -> DecodeError {
    if super::is_oom(&e) {
        DecodeError::Oom
    } else if let Some(e) = e.downcast_ref::<DecodeError>() {
        *e
    } else if e.downcast_ref::<std::io::Error>().is_some() {
        DecodeError::Io
    } else {
        DecodeError::Corrupt
    }
}

impl<'a> CardJpeg<'a> {
    pub fn open(shot: &'a Shot, mut bytes: Vec<u8>) -> Result<Self, DecodeError> {
        if !shot.is_jpeg_source() {
            return Err(DecodeError::Unsupported);
        }
        if !shot.has_jpg {
            // Keep the camera preview selected by the existing RAW reader.
            let bytes = super::jpeg_bytes(shot).map_err(classify)?;
            return Ok(Self {
                shot,
                _camera: Some(crate::admission::claim("RAW embedded JPEG", bytes.capacity() as u64).map_err(classify)?),
                len: bytes.len(),
                bytes,
                file: None,
            });
        }
        let path = shot.jpg.as_deref().ok_or(DecodeError::Io)?;
        bytes.clear();
        let (file, version, bytes) = if let Some(input) = super::admission::take(path) {
            input.parts()
        } else {
            let file = File::open(path).map_err(read_error)?;
            let version = Version::of(&file).map_err(read_error)?;
            (file, version, bytes)
        };
        let len = usize::try_from(version.len).map_err(|_| DecodeError::Oom)?;
        let mut input = Self {
            shot,
            _camera: None,
            file: Some((file, version)),
            len,
            bytes,
        };
        input.extend(4096.min(len), Allocation::Metadata, &|| false)?;
        let head = &input.bytes[..len.min(super::SNIFF_HEAD_BYTES)];
        let sniff = super::jpeg_metadata_copy(head).map_err(classify)?;
        let checked = super::by_bytes_with(shot, |_| Some(sniff), super::file_is_cloud_placeholder);
        if !checked.is_jpeg_source() || !checked.has_jpg || !head.starts_with(&[255, 216]) {
            return Err(DecodeError::Unsupported);
        }
        Ok(input)
    }

    pub fn verify(&self) -> Result<(), DecodeError> {
        if let Some((file, version)) = &self.file {
            let opened = file.metadata().map_err(read_error)?;
            let path = self.shot.jpg.as_deref().ok_or(DecodeError::Changed)?;
            let current = path.metadata().map_err(|_| DecodeError::Changed)?;
            if opened.created().ok() != current.created().ok()
                || Version::from_metadata(opened).map_err(read_error)? != *version
                || Version::from_metadata(current).map_err(read_error)? != *version
            {
                return Err(DecodeError::Changed);
            }
        }
        Ok(())
    }

    fn extend(
        &mut self,
        end: usize,
        site: Allocation,
        cancelled: &impl Fn() -> bool,
    ) -> Result<(), DecodeError> {
        let at = self.bytes.len();
        if end <= at {
            return Ok(());
        }
        let (file, _) = self.file.as_mut().ok_or(DecodeError::Corrupt)?;
        if end > self.len {
            return Err(DecodeError::Corrupt);
        }
        let extra = end.saturating_sub(self.bytes.capacity()) as u64;
        let _input = crate::admission::claim("JPEG card input", extra).map_err(classify)?;
        jpeg_input::reserve(&mut self.bytes, end - at, site).map_err(classify)?;
        self.bytes.resize(end, 0);
        let result = time_stage(Stage::OpenRead, || {
            // A failed or cancelled extension can leave the handle ahead of the saved prefix.
            file.seek(SeekFrom::Start(at as u64)).map_err(read_error)?;
            for chunk in self.bytes[at..].chunks_mut(4 << 20) {
                if cancelled() {
                    return Err(DecodeError::Cancelled);
                }
                file.read_exact(chunk).map_err(read_error)?;
                #[cfg(any(test, feature = "jpeg-allocation-test-probe"))]
                super::jpeg_allocation_probe::CARD_READ.with(|n| n.set(n.get() + chunk.len()));
            }
            Ok(())
        });
        if result.is_err() {
            self.bytes.truncate(at);
            self.verify()?;
        }
        result
    }

    /// Grow only through the next header segment, with a small read-ahead for short markers.
    pub fn prefix(
        &mut self,
        need: usize,
        cancelled: &impl Fn() -> bool,
    ) -> Result<&[u8], DecodeError> {
        if need > self.bytes.len() {
            self.extend(
                need.saturating_add(4096).min(self.len),
                Allocation::Metadata,
                cancelled,
            )?;
        }
        Ok(&self.bytes)
    }

    pub fn buffered(&self) -> &[u8] {
        &self.bytes
    }
    pub fn additional(&self) -> usize {
        self.len.saturating_sub(self.bytes.capacity())
    }
    pub fn remaining(&self) -> usize {
        self.len - self.bytes.len()
    }

    pub fn complete(&mut self, cancelled: &impl Fn() -> bool) -> Result<&[u8], DecodeError> {
        self.extend(self.len, Allocation::Input, cancelled)?;
        self.verify()?;
        Ok(&self.bytes)
    }

    pub fn into_storage(self) -> Vec<u8> {
        self.bytes
    }

    /// Match the detail worker's portable DCT stop, near-stop rule and timings.
    pub fn cpu_detail(self, target: u32) -> super::Result<Option<super::BrowseFrame>> {
        let start = std::time::Instant::now();
        let (rgb, w, h) = self.cpu(Some(super::fast_decode_target(target, true)))?;
        let decoded = start.elapsed().as_millis() as u32;
        let (rgba, w, h, resize, exp_ms) = time_stage(Stage::Rgba, || {
            if super::near_stop_skip_resize(w.max(h), target) {
                super::finish_fast_rgba_timed(rgb, w, h, target)
            } else {
                let finish = std::time::Instant::now();
                let (rgba, w, h) = super::try_downscale_rgb_to_rgba(rgb, w, h, target)?;
                Ok((rgba, w, h, finish.elapsed().as_millis() as u32, 0))
            }
        })?;
        Ok(Some(super::BrowseFrame {
            rgba,
            w,
            h,
            dec_ms: decoded + resize,
            exp_ms,
            source: super::FrameSource::MainImage,
            route: super::DecodeRoute::Cpu,
        }))
    }

    pub fn cpu(mut self, target: Option<u32>) -> Result<(Vec<u8>, u32, u32), DecodeError> {
        self.verify()?;
        let file = self.file.as_ref().map(|(f, v)| (f, *v));
        let result = if let Some((file, version)) = file.filter(|_| self.remaining() != 0) {
            decode_finished_jpeg(
                self.shot,
                file,
                version,
                std::mem::take(&mut self.bytes),
                target,
                false,
                None,
                || {},
                None,
            )
        } else {
            time_stage(Stage::Decode, || {
                decode_jpeg_arm_reader(
                    self.shot,
                    &mut Cursor::new(self.bytes.as_slice()),
                    file,
                    target,
                    false,
                    None,
                    None,
                )
            })
        };
        self.verify()?;
        result.map_err(classify)
    }
}

#[cfg(test)]
#[test]
fn jpeg_retry_after_a_partial_read_uses_the_saved_prefix() {
    let shot = super::jpeg_stream_tests::generated("card-retry");
    let path = shot.jpg.as_ref().unwrap();
    let mut bytes = std::fs::read(path).unwrap();
    bytes.extend((0..(4 << 20) + 8192).map(|i| (i % 251) as u8));
    std::fs::write(path, &bytes).unwrap();
    let mut input = CardJpeg::open(&shot, Vec::new()).unwrap();
    let prefix = input.buffered().len();
    // Inject a short read in the second chunk without changing the file version.
    input.len += 1;
    assert_eq!(input.complete(&|| false).unwrap_err(), DecodeError::Io);
    assert_eq!(input.buffered().len(), prefix);
    input.len -= 1;
    assert!(input.complete(&|| false).unwrap() == bytes);
    drop(input);
    std::fs::remove_file(path).unwrap();
}
