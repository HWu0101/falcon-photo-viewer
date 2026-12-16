use super::*;
use falcon_decode::CardJpeg;

/// The decoded layout is independent of how much compressed input has been read.
pub(super) struct Layout {
    pub w: u32,
    pub h: u32,
    pub cw: u32,
    pub ch: u32,
    pub first: usize,
    pub chroma: usize,
    pub device: usize,
    pub scale: c_int,
}

fn area(w: u32, h: u32) -> Result<usize, DecodeError> {
    (w as usize).checked_mul(h as usize).ok_or(DecodeError::Oom)
}

impl Layout {
    pub fn new(
        w: u32,
        h: u32,
        target: u32,
        sampling: Option<(usize, usize)>,
    ) -> Result<Self, DecodeError> {
        if w == 0 || h == 0 || w > u16::MAX.into() || h > u16::MAX.into() {
            return Err(DecodeError::Corrupt);
        }
        // Preserve the device-only MCU padding. Host lengths and device pitches are tight.
        let (mw, mh) = (w.next_multiple_of(16), h.next_multiple_of(16));
        if let Some((dx, dy)) = sampling {
            if target != 0 && w.max(h) > target {
                return Err(DecodeError::Unsupported);
            }
            let (dx, dy) = (dx as u32, dy as u32);
            let (cw, ch) = (w.div_ceil(dx), h.div_ceil(dy));
            let first = area(w, h)?;
            let chroma = area(cw, ch)?;
            let pad = area(mw / dx + 16, mh / dy + 16)?;
            let device = area(mw, mh)?
                .checked_add(pad.checked_mul(2).ok_or(DecodeError::Oom)?)
                .ok_or(DecodeError::Oom)?;
            Ok(Self {
                w,
                h,
                cw,
                ch,
                first,
                chroma,
                device,
                scale: 0,
            })
        } else {
            let scale = scale_factor(w.max(h), target);
            let factor = 1 << scale;
            let (w, h) = (w.div_ceil(factor), h.div_ceil(factor));
            let first = area(w, h)?.checked_mul(3).ok_or(DecodeError::Oom)?;
            let device = area(mw / factor, mh / factor)?
                .checked_mul(3)
                .ok_or(DecodeError::Oom)?;
            Ok(Self {
                w,
                h,
                cw: 0,
                ch: 0,
                first,
                chroma: 0,
                device,
                scale,
            })
        }
    }

    pub fn check_room(
        &self,
        remaining: usize,
        host: Option<u64>,
        free: usize,
        reuse: usize,
    ) -> Result<(), DecodeError> {
        let need = remaining
            .checked_add(self.first)
            .and_then(|n| n.checked_add(self.chroma.checked_mul(2)?))
            .ok_or(DecodeError::Oom)?;
        if host.is_some_and(|n| n < need as u64) {
            return Err(DecodeError::Oom);
        }
        if self.device > free.saturating_add(reuse) {
            return Err(DecodeError::Device);
        }
        Ok(())
    }
}

// Stop at the first scan. Never interpret a thumbnail inside an APP segment or
// a stuffed byte in entropy data as the frame used for sizing the device planes.
struct Markers {
    at: usize,
}

impl Markers {
    fn next(&mut self, bytes: &[u8]) -> Result<Option<(u8, usize)>, DecodeError> {
        let Some(&byte) = bytes.get(self.at) else {
            return Ok(None);
        };
        if byte != 255 {
            return Err(DecodeError::Corrupt);
        }
        while bytes.get(self.at + 1) == Some(&255) {
            self.at += 1;
        }
        let Some(p) = bytes.get(self.at..self.at + 4) else {
            return Ok(None);
        };
        let len = u16::from_be_bytes([p[2], p[3]]) as usize;
        if len < 2 || p[1] == 217 {
            return Err(DecodeError::Corrupt);
        }
        let start = self.at + 4;
        self.at += 2 + len;
        Ok(Some((p[1], start)))
    }
}

pub(super) fn sampling(bytes: &[u8]) -> Option<(usize, usize)> {
    let mut markers = Markers { at: 2 };
    while let Some((marker, start)) = markers.next(bytes).ok()? {
        if marker == 0xda {
            break;
        }
        if matches!(marker, 0xc0..=0xc2) {
            let sof = bytes.get(start..markers.at)?;
            if sof.len() < 15 || sof[5] != 3 || sof[10] != 0x11 || sof[13] != 0x11 {
                return None;
            }
            let (x, y) = ((sof[7] >> 4) as usize, (sof[7] & 15) as usize);
            return (x != 0 && y != 0).then_some((x, y));
        }
    }
    None
}

pub(super) fn header(
    source: &mut CardJpeg<'_>,
    cancelled: &impl Fn() -> bool,
) -> Result<(), DecodeError> {
    let mut markers = Markers { at: 2 };
    let mut components = 0;
    loop {
        let bytes = source.prefix(markers.at + 4, cancelled)?;
        let Some((marker, start)) = markers.next(bytes)? else {
            if source.remaining() == 0 {
                return Err(DecodeError::Corrupt);
            }
            continue;
        };
        if matches!(marker, 0xc0..=0xcf) && !matches!(marker, 0xc4 | 0xc8 | 0xcc) {
            if marker != 0xc0 {
                return Err(DecodeError::Unsupported);
            }
            let bytes = source.prefix(markers.at, cancelled)?;
            let sof = bytes
                .get(start..markers.at)
                .filter(|s| s.len() >= 6)
                .ok_or(DecodeError::Corrupt)?;
            components = sof[5];
            if sof[0] != 8 || !matches!(components, 1 | 3) {
                return Err(DecodeError::Unsupported);
            }
        }
        if marker == 0xda {
            let bytes = source.prefix(markers.at, cancelled)?;
            let scan = bytes
                .get(start..markers.at)
                .and_then(|s| s.first())
                .ok_or(DecodeError::Corrupt)?;
            if *scan != components {
                return Err(DecodeError::Unsupported);
            }
            return Ok(());
        }
    }
}
