//! The still request for WebP. image-webp 0.2.4 sizes its animation
//! canvas in u32 bytes. For a larger canvas give it the first frame
//! at its own size and put the composited rectangle at its real offset.
use crate::{admission, streaming_rgb8::filled, DecodeError, Result};
use anyhow::ensure;
use std::{
    fs::File,
    io::{BufReader, Cursor, Read, Seek, SeekFrom},
};

type Decoder = image_webp::WebPDecoder<BufReader<File>>;
pub(super) struct Still {
    pub decoder: Decoder,
    pub scratch: u64,
    large: Option<Rectangle>,
}
struct Rectangle {
    file: File,
    len: usize,
    x: usize,
    y: usize,
    w: usize,
    h: usize,
}

fn u24(bytes: &[u8]) -> usize {
    usize::from(bytes[0]) | usize::from(bytes[1]) << 8 | usize::from(bytes[2]) << 16
}

impl Still {
    pub fn new(file: File) -> Result<Self> {
        use std::io::BufRead;
        let mut reader = BufReader::new(file);
        let header = reader.fill_buf()?;
        let huge = header.len() >= 30
            && &header[12..16] == b"VP8X"
            && header[20] & 2 != 0
            && (1 + u24(&header[24..])) as u64 * (1 + u24(&header[27..])) as u64 > u64::from(u32::MAX) / 4;
        let mut extra = if huge { Some(reader.get_ref().try_clone()?) } else { None };
        let encoded = reader.get_ref().metadata()?.len();
        let mut decoder = image_webp::WebPDecoder::new(reader)?;
        let (w, h) = decoder.dimensions();
        crate::guard_source_dims(w, h, "WebP")?;
        let large = if let Some(mut file) = extra.take() {
            let mut next = 12u64;
            loop {
                file.seek(SeekFrom::Start(next))?;
                let mut chunk = [0; 8];
                file.read_exact(&mut chunk)?;
                let len = u32::from_le_bytes(chunk[4..].try_into().unwrap()) as usize;
                next += 8 + len.next_multiple_of(2) as u64;
                ensure!(next <= encoded, "incomplete WebP chunk");
                if &chunk[..4] == b"ANMF" {
                    ensure!(len >= 24, "short WebP frame");
                    let mut rect = [0; 16];
                    file.read_exact(&mut rect)?;
                    let (x, y) = (2 * u24(&rect), 2 * u24(&rect[3..]));
                    let (fw, fh) = (1 + u24(&rect[6..]), 1 + u24(&rect[9..]));
                    ensure!(
                        fw <= 16384 && fh <= 16384 && x + fw <= w as usize && y + fh <= h as usize,
                        "invalid WebP frame"
                    );
                    file.seek(SeekFrom::Current(-16))?;
                    break Some(Rectangle { file, len, x, y, w: fw, h: fh });
                }
            }
        } else {
            None
        };
        let (fw, fh) = large.as_ref().map_or((w, h), |r| (r.w as u32, r.h as u32));
        let frame = large.as_ref().map_or(encoded, |r| r.len as u64);
        let scratch =
            admission::webp_scratch(fw, fh, decoder.is_lossy(), decoder.has_alpha(), decoder.is_animated(), frame)
                .saturating_add(if huge { frame + 4 * u64::from(fw) * u64::from(fh) } else { 0 });
        Ok(Self { decoder, scratch, large })
    }

    pub fn read(&mut self, output: &mut [u8]) -> Result<()> {
        let Some(r) = &mut self.large else { return Ok(self.decoder.read_image(output)?) };
        let channels = if self.decoder.has_alpha() { 4 } else { 3 };
        // A single animation frame on a transparent canvas retains the
        // codec's exact alpha blending and colour conversion.
        let size = r.len.checked_add(52).ok_or(DecodeError::Oom)?;
        let mut riff = filled(size, 0u8)?;
        riff[..4].copy_from_slice(b"RIFF");
        riff[4..8].copy_from_slice(&u32::try_from(size - 8).map_err(|_| DecodeError::Oom)?.to_le_bytes());
        riff[8..20].copy_from_slice(b"WEBPVP8X\x0a\0\0\0");
        riff[20] = if channels == 4 { 18 } else { 2 };
        riff[24..27].copy_from_slice(&(r.w - 1).to_le_bytes()[..3]);
        riff[27..30].copy_from_slice(&(r.h - 1).to_le_bytes()[..3]);
        riff[30..38].copy_from_slice(b"ANIM\x06\0\0\0");
        riff[44..48].copy_from_slice(b"ANMF");
        riff[48..52].copy_from_slice(&(r.len as u32).to_le_bytes());
        r.file.read_exact(&mut riff[52..])?;
        riff[52..58].fill(0);
        let mut dec = image_webp::WebPDecoder::new(Cursor::new(riff))?;
        let mut data = filled(r.w * r.h * channels, 0u8)?;
        dec.read_image(&mut data)?;
        let stride = self.decoder.dimensions().0 as usize * channels;
        for (src, dest) in data.chunks_exact(r.w * channels).zip(output.chunks_exact_mut(stride).skip(r.y)) {
            dest[r.x * channels..(r.x + r.w) * channels].copy_from_slice(src);
        }
        Ok(())
    }
}
