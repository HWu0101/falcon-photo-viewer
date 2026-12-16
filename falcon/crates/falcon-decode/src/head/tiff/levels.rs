//! Only real reduced image directories participate. Independent camera JPEG ranges
//! retain their own validation, priority and colour handling in roll_thumb.
use super::*;
use crate::admission::Layout;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Level {
    pub offset: u64,
    pub size: (u32, u32),
    pub layout: Layout,
    pub encoded: u64,
    pub jpeg_tables: u32,
}

impl PreviewFacts {
    pub(crate) fn level(&self, long: u32) -> Option<Level> {
        if long == 0 {
            return None;
        }
        let (w, h) = self.main_dims?;
        let levels = self.levels.as_deref()?;
        let fit = crate::long_fit(w, h, long)?;
        levels.iter().copied().find(|l| l.size.0 >= fit.0 && l.size.1 >= fit.1)
    }
}

#[derive(PartialEq)]
struct Appearance {
    model: u32,
    channels: u32,
    bits: u16,
    alpha: Option<u32>,
    orientation: u32,
    profile: Option<Vec<u8>>,
}

struct Page<'a> {
    entries: &'a [Entry],
    order: Order,
}

impl Page<'_> {
    fn find(&self, tag: u16) -> Option<&Entry> {
        self.entries.iter().find(|e| e.tag == tag)
    }
    fn uint(&self, tag: u16, default: u32) -> Option<u32> {
        match self.find(tag) {
            Some(e) if matches!(e.ty, 3 | 4 | 16) => e.scalar(self.order),
            Some(_) => None,
            None => Some(default),
        }
    }
    fn uniform<R: Read + Seek>(&self, input: &mut Input<R>, tag: u16, channels: u32) -> Option<u16> {
        let e = self.find(tag)?;
        if e.ty != 3 || !(e.count == 1 || e.count == channels) {
            return None;
        }
        let bytes = e.data(input, self.order, 2, 8)?;
        let first = self.order.u16(&bytes, 0)?;
        bytes.chunks_exact(2).all(|v| self.order.u16(v, 0) == Some(first)).then_some(first)
    }

    fn appearance<R: Read + Seek>(
        &self,
        input: &mut Input<R>,
        reduced: bool,
    ) -> Option<(Appearance, Option<u64>)> {
        // Positions, transfer/colour instructions, ink definitions and
        // DNG crops outside the supported RGB/grey/CMYK interpretation.
        const OTHER_RENDERING: &[u16] =
            &[286, 287, 291, 297, 301, 318, 319, 320, 332, 333, 334, 342, 532, 50719, 50720, 50829, 51125];
        if self
            .entries
            .iter()
            .enumerate()
            .any(|(i, e)| OTHER_RENDERING.contains(&e.tag) || self.entries[..i].iter().any(|p| p.tag == e.tag))
            || self.uint(254, 0)? != u32::from(reduced)
            || self.uint(255, 1 + u32::from(reduced))? != 1 + u32::from(reduced)
        {
            return None;
        }
        let model = self.uint(262, u32::MAX)?;
        let channels = self.uint(277, 1)?;
        let bits = self.uniform(input, 258, channels)?;
        if !matches!((model, channels, bits), (0 | 1, 1, 8 | 16) | (2, 3 | 4, 8 | 16) | (5, 4, 8))
            || (self.find(339).is_some() && self.uniform(input, 339, channels)? != 1)
        {
            return None;
        }
        let alpha = match self.find(338) {
            None => None,
            Some(_) if model == 2 && channels == 4 => Some(self.uint(338, 0).filter(|&v| v <= 2)?),
            _ => return None,
        };
        let orientation = self.uint(274, 1).filter(|v| (1..=8).contains(v))?;
        let date = match self.find(306) {
            None => None,
            Some(e) if e.ty == 2 => Some(timestamp(&e.data(input, self.order, 1, 32)?)?),
            _ => return None,
        };
        let profile = match self.find(34675) {
            None => None,
            Some(e) if matches!(e.ty, 1 | 7) && e.count > 0 => Some(e.data(input, self.order, 1, HEAD_CAP)?),
            _ => return None,
        };
        Some((Appearance { model, channels, bits, alpha, orientation, profile }, date))
    }

    fn level<R: Read + Seek>(
        &self,
        input: &mut Input<R>,
        offset: u64,
        main: (u32, u32),
        parent: &(Appearance, Option<u64>),
    ) -> Option<Level> {
        let size @ (w, h) = dims(self.uint(256, 0), self.uint(257, 0))?;
        // At most the fraction of one short-side pixel lost to rounding.
        let difference = (u64::from(w) * u64::from(main.1)).abs_diff(u64::from(h) * u64::from(main.0));
        if w.max(h) >= main.0.max(main.1) || difference >= u64::from(main.0.max(main.1)) {
            return None;
        }
        let (appearance, date) = self.appearance(input, true)?;
        if appearance != parent.0 || older(date, parent.1) {
            return None;
        }
        let compression = self.uint(259, 1)?;
        if !matches!(compression, 1 | 5 | 7 | 8 | 32946 | 32773)
            || self.uint(284, 1)? != 1
            || !matches!(self.uint(317, 1)?, 1 | 2)
            || self.find(513).is_some()
            || self.find(514).is_some()
        {
            return None;
        }
        let (chunk, offsets, counts) = match (self.find(273), self.find(324)) {
            (Some(e), None) => ((w, self.uint(278, h)?.min(h)), e, self.find(279)?),
            (None, Some(e)) => ((self.uint(322, 0)?, self.uint(323, 0)?), e, self.find(325)?),
            _ => return None,
        };
        if chunk.0 == 0 || chunk.1 == 0 {
            return None;
        }
        let n = w.div_ceil(chunk.0).checked_mul(h.div_ceil(chunk.1))?;
        if n != offsets.count || n != counts.count || !matches!(offsets.ty, 3 | 4 | 16) {
            return None;
        }
        // A single JPEG strip can be a camera preview. Never bypass the range selector.
        let camera_strip = offsets.word == 4 && n == 1 && offsets.tag == 273;
        if compression == 7 && (camera_strip || appearance.bits != 8) {
            return None;
        }
        let width = match counts.ty {
            3 => 2,
            4 => 4,
            16 if counts.word == 8 => 8,
            _ => return None,
        };
        let encoded = if n as usize <= HEAD_CAP / width {
            let bytes = counts.data(input, self.order, width, HEAD_CAP)?;
            bytes
                .chunks_exact(width)
                .try_fold(0u64, |sum, b| sum.checked_add(self.order.number(b).filter(|&v| v != 0)?))?
        } else {
            // Do not pull a huge table into the header. Use the level's padded raw size for work.
            u64::from(n)
                .checked_mul(u64::from(chunk.0))?
                .checked_mul(u64::from(chunk.1))?
                .checked_mul(u64::from(appearance.channels) * u64::from(appearance.bits / 8))?
        };
        let jpeg_tables = match self.find(347) {
            Some(e) if compression == 7 && e.ty == 7 => e.count,
            Some(_) => return None,
            None => 0,
        };
        let encoded = encoded.checked_add(u64::from(jpeg_tables))?;
        let layout = Layout::Tiff {
            chunk,
            entries: self.entries.len(),
            channels: appearance.channels,
            bits: appearance.bits,
            compression,
            interleaved: true,
        };
        Some(Level { offset, size, layout, encoded, jpeg_tables })
    }
}

pub(super) fn collect<R: Read + Seek>(
    input: &mut Input<R>,
    order: Order,
    dirs: &[(u64, Vec<Entry>)],
    preview: &mut PreviewFacts,
) {
    let Some(main) = preview.main_dims else { return };
    let Some(parent) = (Page { entries: &dirs[0].1, order }).appearance(input, false) else { return };
    let mut levels: Vec<_> = dirs[1..]
        .iter()
        .filter_map(|(at, entries)| Page { entries, order }.level(input, *at, main, &parent))
        .collect();
    if !levels.is_empty() {
        levels.sort_unstable_by_key(|l| (u64::from(l.size.0) * u64::from(l.size.1), l.offset));
        preview.levels = Some(levels.into());
    }
}
