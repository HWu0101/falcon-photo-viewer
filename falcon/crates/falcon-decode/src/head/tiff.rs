use super::*;
use std::collections::VecDeque;

mod levels;
pub(crate) use levels::Level;


pub(super) const ENTRY_CAP: usize = 256;
const IFD_CAP: usize = 32;

#[derive(Clone, Copy)]
pub(super) enum Order {
    Little,
    Big,
}

impl Order {
    pub(super) fn header(b: &[u8]) -> Option<Self> {
        match b.get(..4)? {
            b"II*\0" | b"IIU\0" | b"IIRO" | b"IIRS" => Some(Self::Little),
            b"MM\0*" | b"MMOR" => Some(Self::Big),
            _ => None,
        }
    }
    fn number(self, b: &[u8]) -> Option<u64> {
        match b.len() {
            2 => self.u16(b, 0).map(u64::from),
            4 => self.u32(b, 0).map(u64::from),
            8 => Some(match self {
                Self::Little => u64::from_le_bytes(b.try_into().ok()?),
                Self::Big => u64::from_be_bytes(b.try_into().ok()?),
            }),
            _ => None,
        }
    }
    pub(super) fn u16(self, b: &[u8], at: usize) -> Option<u16> {
        let v = b.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(match self {
            Self::Little => u16::from_le_bytes(v),
            Self::Big => u16::from_be_bytes(v),
        })
    }
    pub(super) fn u32(self, b: &[u8], at: usize) -> Option<u32> {
        let v = b.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(match self {
            Self::Little => u32::from_le_bytes(v),
            Self::Big => u32::from_be_bytes(v),
        })
    }
}

#[derive(Clone, Copy)]
pub(super) struct Entry {
    pub tag: u16,
    pub ty: u16,
    pub count: u32,
    pub value: [u8; 8],
    word: usize,
}
impl Entry {
    pub(super) fn parse(bytes: &[u8], o: Order) -> Option<Self> {
        let word = if bytes.len() == 20 { 8 } else { 4 };
        let mut value = [0; 8];
        value[..word].copy_from_slice(bytes.get(4 + word..4 + 2 * word)?);
        Some(Self {
            word,
            tag: o.u16(bytes, 0)?,
            ty: o.u16(bytes, 2)?,
            count: u32::try_from(o.number(&bytes[4..4 + word])?).ok()?,
            value,
        })
    }
    pub(super) fn scalar(&self, o: Order) -> Option<u32> {
        u32::try_from(self.offset(o)?).ok()
    }
    fn offset(&self, o: Order) -> Option<u64> {
        if self.count != 1 { return None; }
        match self.ty {
            3 => o.number(&self.value[..2]),
            4 | 13 => o.number(&self.value[..4]),
            16 | 18 if self.word == 8 => o.number(&self.value),
            _ => None,
        }
    }
    fn data<R: Read + Seek>(
        &self,
        input: &mut Input<R>,
        o: Order,
        width: usize,
        cap: usize,
    ) -> Option<Vec<u8>> {
        let n = usize::try_from(self.count).ok()?.checked_mul(width)?;
        if n > cap {
            input.incomplete = true;
            return None;
        }
        if n <= self.word {
            Some(self.value[..n].to_vec())
        } else {
            input.get(o.number(&self.value[..self.word])?, n)
        }
    }
    fn text<R: Read + Seek>(
        &self,
        input: &mut Input<R>,
        o: Order,
        tag: exif::Tag,
    ) -> Option<String> {
        if self.ty != 2 {
            return None;
        }
        ascii(self.data(input, o, 1, TEXT_CAP)?, tag)
    }
}

fn directory<R: Read + Seek>(input: &mut Input<R>, o: Order, at: u64, big: bool) -> Option<(Vec<Entry>, u64)> {
    let (width, stride, word) = if big { (8, 20, 8) } else { (2, 12, 4) };
    let count = o.number(&input.get(at, width)?)?;
    if count > ENTRY_CAP as u64 {
        input.incomplete = true;
        return None;
    }
    let n = count as usize * stride;
    let bytes = input.get(at.checked_add(width as u64)?, n + word)?;
    let entries = bytes[..n].chunks_exact(stride).map(|b| Entry::parse(b, o)).collect::<Option<Vec<_>>>()?;
    Some((entries, o.number(&bytes[n..])?))
}

/// A worker without a prepared header needs only the directory walk. Never probe a JPEG payload here.
pub(crate) fn index<R: Read + Seek>(r: &mut R, len: u64) -> crate::Result<PreviewFacts> {
    let mut input = Input::with_cap(r, len, 16);
    let mut facts = HeadFacts::default();
    walk(&mut input, &mut facts, false);
    input.check_room()?;
    Ok(facts.preview)
}

/// IFD0's EXIF pointer owns the capture date and EXIF dimensions. Full-resolution image IFDs
/// supply dimensions when EXIF does not; reduced IFDs supply previews, never the main size or turn.
pub(super) fn read<R: Read + Seek>(input: &mut Input<R>, facts: &mut HeadFacts) -> bool {
    walk(input, facts, true)
}

fn walk<R: Read + Seek>(input: &mut Input<R>, facts: &mut HeadFacts, metadata: bool) -> bool {
    let (o, big) = match input.head.get(..4) {
        Some(b"II+\0") => (Order::Little, true),
        Some(b"MM\0+") => (Order::Big, true),
        _ => match Order::header(&input.head) {
            Some(o) => (o, false),
            None => return false,
        },
    };
    let first = if big {
        if o.u16(&input.head, 4) != Some(8) || o.u16(&input.head, 6) != Some(0) { return false; }
        input.head.get(8..16).and_then(|b| o.number(b)).filter(|&v| v >= 16)
    } else {
        o.u32(&input.head, 4).filter(|&v| v >= 8).map(u64::from)
    };
    let Some(first) = first else { return false; };
    // Keep the existing classic-only EXIF, RAW and independent JPEG preview policies.
    let metadata = metadata && !big && !input.ranges_only;
    // Same reader and same conversion as today's date path when it can answer from the head.
    if let Some(e) = metadata.then(|| super::super::exif_from_bytes(&input.head)).flatten() {
        if let Some(date) = e
            .get_field(exif::Tag::DateTimeOriginal, exif::In::PRIMARY)
            .and_then(super::super::exif_string)
            .filter(|s| !s.is_empty())
        {
            facts.date = DateState::Known(date);
        }
    }
    // Once a chain reaches a separate page, none of its descendants belongs to IFD0.
    let mut queue = VecDeque::from([(first, true, false, big || o.u16(&input.head, 2) == Some(42))]);
    let mut camera_spans = Vec::new();
    let mut directories = Vec::new();
    let mut seen = Vec::new();
    let mut inspected = false;
    let mut main_dims = None;
    let mut exif_dims = None;
    let mut master_icc = None;
    while let Some((at, primary, exif, related)) = queue.pop_front() {
        if seen.contains(&at) {
            input.incomplete = true;
            continue;
        }
        if seen.len() == IFD_CAP {
            input.incomplete = true;
            break;
        }
        seen.push(at);
        let Some((entries, next)) = directory(input, o, at, big) else {
            if input.ranges_only { input.incomplete = true; }
            continue;
        };
        let find = |tag| entries.iter().find(|e| e.tag == tag);
        let uint = |tag| find(tag).and_then(|e| e.scalar(o));
        if primary && metadata {
            inspected = true;
            facts.orientation = uint(0x0112).filter(|v| (1..=8).contains(v));
            facts.software = find(0x0131).and_then(|e| e.text(input, o, exif::Tag::Software));
            master_icc = find(34675).copied();
            facts.preview.modified = find(0x0132).filter(|e| e.ty == 2 && e.count <= 32)
                .and_then(|e| timestamp(&e.data(input, o, 1, 32)?));
            if let Some(e) = find(0x8769) {
                match e.scalar(o).filter(|&v| v >= 8) {
                    Some(v) => queue.push_front((u64::from(v), false, true, false)),
                    None => input.incomplete = true,
                }
            }
        }
        if exif {
            if !matches!(facts.date, DateState::Known(_)) {
                if let Some(e) = find(0x9003) {
                    if e.ty != 2 {
                        input.incomplete = true;
                    } else if let Some(bytes) = e.data(input, o, 1, TEXT_CAP) {
                        // A readable empty ASCII field is absent, not an unfinished read.
                        if let Some(date) = ascii(bytes, exif::Tag::DateTimeOriginal) {
                            facts.date = DateState::Known(date);
                        }
                    }
                }
            }
            exif_dims = dims(uint(0xa002), uint(0xa003)).or(exif_dims);
            continue; // the EXIF next pointer is not a preview chain
        }
        let reduced = uint(0x00fe).is_some_and(|v| v & 1 != 0);
        if input.ranges_only {
            let size = if big { 16 + 20 * entries.len() } else { 6 + 12 * entries.len() };
            camera_spans.push(at..at + size as u64);
            if camera_directory(input, facts, &entries, o, &mut camera_spans).is_none() {
                input.incomplete = true;
            }
        }
        if primary && !reduced && !input.ranges_only {
            facts.preview.main_dims = dims(uint(0x0100), uint(0x0101));
            if let Some((w, h)) = facts.preview.main_dims {
                // Only the small, bounded sample-depth vector is needed, never the strip tables.
                let bits = find(258).filter(|e| e.ty == 3 && e.count <= 4)
                    .and_then(|e| e.data(input, o, 2, 8))
                    .and_then(|v| o.u16(&v, 0)).unwrap_or(16);
                facts.preview.layout = crate::admission::Layout::Tiff {
                    chunk: (uint(322).unwrap_or(w), uint(323).or_else(|| uint(278)).unwrap_or(h)),
                    entries: entries.len(), channels: uint(277).unwrap_or(1), bits,
                    compression: uint(259).unwrap_or(1),
                    interleaved: uint(284).unwrap_or(1) == 1 && matches!(uint(317), None | Some(1 | 2)),
                };
            }
        }
        if !reduced {
            if let Some(size) = dims(uint(0x0100), uint(0x0101)) {
                if main_dims.is_none_or(|(w, h)| u64::from(size.0) * u64::from(size.1) > u64::from(w) * u64::from(h)) {
                    main_dims = Some(size);
                }
            }
        }
        if reduced && metadata {
            let preview = uint(0x0201).zip(uint(0x0202)).or_else(|| {
                matches!(uint(0x0103), Some(6 | 7))
                    .then(|| uint(0x0111).zip(uint(0x0117)))
                    .flatten()
            });
            if let Some((off, len)) = preview {
                let index = facts.embedded.len();
                input.add_image(
                    facts,
                    EmbeddedKind::TiffPreview,
                    u64::from(off),
                    u64::from(len),
                    dims(uint(0x0100), uint(0x0101)),
                );
                if facts.embedded.len() > index {
                    let stamp = find(0x0132).filter(|e| e.ty == 2 && e.count <= 32)
                        .and_then(|e| timestamp(&e.data(input, o, 1, 32)?));
                    if older(stamp, facts.preview.modified) || uint(0x0112).zip(facts.orientation)
                        .is_some_and(|(p, m)| crate::orientation_to_turns(p) != crate::orientation_to_turns(m)) {
                        facts.preview.declined |= 1 << index;
                    }
                }
            }
        }
        let related = related && find(297).is_none()
            && if primary { !reduced } else { uint(254) == Some(1) };
        if next != 0 {
            queue.push_back((next, false, false, related));
        }
        if let Some(e) = find(330).filter(|e| matches!(e.ty, 4 | 13) || big && matches!(e.ty, 16 | 18)) {
            let width = if matches!(e.ty, 16 | 18) { 8 } else { 4 };
            if let Some(bytes) = e.data(input, o, width, IFD_CAP * width) {
                for b in bytes.chunks_exact(width) {
                    if let Some(v) = o.number(b).filter(|&v| v != 0) {
                        queue.push_back((v, false, false, related));
                    }
                }
            }
        }
        if !input.ranges_only && related && at >= if big { 16 } else { 8 } {
            directories.push((at, entries));
        }
        if queue.len() > IFD_CAP {
            input.incomplete = true;
            queue.truncate(IFD_CAP);
        }
    }
    if input.ranges_only {
        // A private preview can sit outside the declared images. A gap
        // larger than alignment padding means we cannot rank by table alone.
        camera_spans.sort_unstable_by_key(|span| span.start);
        let mut end = input.head.len() as u64;
        for span in camera_spans {
            if span.start.saturating_sub(end) > 7 { input.incomplete = true; }
            end = end.max(span.end);
        }
        if input.len.saturating_sub(end) > 7 { input.incomplete = true; }
        return false;
    }
    if metadata { facts.stored_dims = exif_dims.or(main_dims); }
    if let Some(e) = master_icc.filter(|_| !facts.embedded.is_empty() && facts.preview.main_dims.is_some()) {
        let previous = (input.incomplete, input.failed);
        let icc = (matches!(e.ty, 1 | 7) && e.count != 0 && e.count <= HEAD_CAP as u32)
            .then(|| e.data(input, o, 1, HEAD_CAP)).flatten();
        facts.preview.parent_gamut = icc.and_then(|profile| input.room(crate::try_profile_gamut(profile)));
        facts.preview.colour_unread = facts.preview.parent_gamut.is_none();
        // Budget or format refusal for optional colour does not undo a completed date inspection.
        (input.incomplete, input.failed) = previous;
    }
    // Optional validation spends only what remains after the existing metadata requests.
    if directories.len() > 1 && directories[0].0 == first {
        let previous = (input.incomplete, input.failed);
        levels::collect(input, o, &directories, &mut facts.preview);
        (input.incomplete, input.failed) = previous;
    }
    if big && facts.preview.levels.is_none() {
        // Only sampling sees this size. Keep the strip layout and colour facts together,
        // without enabling shared JPEG selection, Library sizing or a preflight price.
        facts.preview.flat_tiff_dims = facts.preview.main_dims.take();
    }
    inspected
}

/// Interchange data can be in IFD0 too. Only accept self-contained JPEG strips.
/// A multi-strip or tiled JPEG sensor, an opaque maker block or an ambiguous
/// offset pair needs the byte search, even if a thumbnail is also indexed.
fn camera_directory<R: Read + Seek>(
    input: &mut Input<R>,
    facts: &mut HeadFacts,
    entries: &[Entry],
    order: Order,
    spans: &mut Vec<Range<u64>>,
) -> Option<()> {
    let find = |tag| entries.iter().find(|e| e.tag == tag);
    let offset = |tag| find(tag)?.offset(order);
    let uint = |tag| find(tag)?.scalar(order);
    let size = dims(uint(256), uint(257));
    for tag in [256, 257, 259, 273, 279, 324, 325, 330, 513, 514] {
        if entries.iter().filter(|e| e.tag == tag).count() > 1 { return None; }
    }
    if let Some(e) = find(330) {
        let width = match e.ty {
            4 | 13 => 4,
            16 | 18 if e.word == 8 => 8,
            _ => return None,
        };
        let bytes = u64::from(e.count) * width;
        if bytes > e.word as u64 {
            spans.push(input.range(order.number(&e.value[..e.word])?, bytes)?);
        }
    }
    let compression = if find(259).is_some() { uint(259)? } else { 1 };
    for (start, length) in [(513, 514), (273, 279), (324, 325)] {
        if find(start).is_none() && find(length).is_none() { continue; }
        let (at, len) = (offset(start)?, offset(length)?);
        spans.push(input.range(at, len)?);
        match (start, compression) {
            (513, _) | (273, 6 | 7) => {
                input.add_image(facts, EmbeddedKind::TiffPreview, at, len, size);
            }
            (_, 1) => (), // uncompressed sensor plane
            _ => return None,
        }
    }
    Some(())
}
