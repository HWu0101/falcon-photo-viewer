use super::*;
use exif::{In, Tag};

/// Walk marker lengths, never entropy or a byte search. The first EXIF segment wins, as in
/// date_exif_from. One window past the head usually covers APP2, its index and the main SOF.
pub(super) fn read<R: Read + Seek>(input: &mut Input<R>, facts: &mut HeadFacts) -> bool {
    let result = try_read(input, facts);
    input.room(result).unwrap_or(false)
}

pub(super) fn try_read<R: Read + Seek>(input: &mut Input<R>, facts: &mut HeadFacts) -> crate::Result<bool> {
    let mut at = 2u64;
    let mut exif_seen = false;
    let mut mpf_seen = false;
    let mut icc: Vec<(u8, u8, Vec<u8>)> = Vec::new();
    facts.preview.colour_unread = true;
    let mut window_at = 0;
    let mut window = crate::jpeg_metadata_copy(&input.head)?;
    for _ in 0..256 {
        if at + 2 > super::super::DATE_JPEG_CAP || at + 2 > input.len {
            input.incomplete = true;
            return Ok(false);
        }
        if at < window_at || at + 2 > window_at + window.len() as u64 {
            let n = (input.len.min(super::super::DATE_JPEG_CAP) - at).min(HEAD_CAP as u64) as usize;
            let Some(bytes) = input.get(at, n) else {
                return Ok(false);
            };
            window_at = at;
            window = bytes;
        }
        let i = (at - window_at) as usize;
        if window[i] != 0xff {
            input.incomplete = true;
            return Ok(false);
        }
        let code = window[i + 1];
        if code == 0xff {
            at += 1;
            continue;
        }
        match code {
            0xd9 | 0xda => {
                if !icc.is_empty() && !facts.embedded.is_empty() {
                    icc.sort_unstable_by_key(|c| c.0);
                    if icc.iter().enumerate().all(|(i, c)| usize::from(c.0) == i + 1
                        && usize::from(c.1) == icc.len()) {
                        let mut profile = Vec::new();
                        let size = icc.iter().map(|(_, _, data)| data.len()).sum();
                        jpeg_input::reserve(&mut profile, size, Metadata)?;
                        for (_, _, data) in icc { profile.extend(data); }
                        facts.preview.parent_gamut = Some(crate::try_profile_gamut(profile)?);
                    } else {
                        return Ok(true); // Date inspection completed, but the ICC sequence is incomplete.
                    }
                }
                facts.preview.colour_unread = false;
                return Ok(true);
            }
            0x01 | 0xd0..=0xd7 => {
                at += 2;
                continue;
            }
            0 | 0xd8 => {
                input.incomplete = true;
                return Ok(false);
            }
            _ => (),
        }
        let Some(length) = window.get(i + 2..i + 4) else {
            let n = (input.len.min(super::super::DATE_JPEG_CAP) - at).min(HEAD_CAP as u64) as usize;
            if n < 4 {
                input.incomplete = true;
                return Ok(false);
            }
            let Some(bytes) = input.get(at, n) else {
                return Ok(false);
            };
            window_at = at;
            window = bytes;
            continue;
        };
        let len = u16::from_be_bytes([length[0], length[1]]) as usize;
        if len < 2 {
            input.incomplete = true;
            return Ok(false);
        }
        let end = at + 2 + len as u64;
        if end > input.len || end > super::super::DATE_JPEG_CAP {
            input.incomplete = true;
            return Ok(false);
        }
        if code == 0xe1 && !exif_seen || code == 0xe2 || is_sof(code) {
            let bytes = if end <= window_at + window.len() as u64 {
                crate::jpeg_metadata_copy(&window[i + 4..(end - window_at) as usize])?
            } else {
                let Some(bytes) = input.get(at + 4, len - 2) else {
                    return Ok(false);
                };
                bytes
            };
            if code == 0xe1 && bytes.starts_with(b"Exif\0\0") {
                exif_seen = true;
                exif(input, facts, &bytes[6..], at + 10)?;
            } else if code == 0xe2 && !mpf_seen && bytes.starts_with(b"MPF\0") {
                mpf_seen = true;
                mpf(input, facts, &bytes[4..], at + 8);
            } else if code == 0xe2 && bytes.len() >= 14 && bytes.starts_with(b"ICC_PROFILE\0") {
                jpeg_input::reserve(&mut icc, 1, Metadata)?;
                let (sequence, total) = (bytes[12], bytes[13]);
                let mut chunk = bytes;
                chunk.drain(..14);
                icc.push((sequence, total, chunk));
            } else if is_sof(code) && facts.preview.main_dims.is_none() {
                facts.preview.main_dims = sof_dims(&bytes);
                facts.preview.layout = crate::admission::Layout::Jpeg {
                    progressive: matches!(code, 0xc2 | 0xc6 | 0xca | 0xce),
                    channels: bytes.get(5).copied().unwrap_or(4),
                };
                facts.stored_dims = facts.stored_dims.or(facts.preview.main_dims);
            }
        }
        at = end;
    }
    input.incomplete = true;
    Ok(false)
}

fn exif<R: Read + Seek>(input: &mut Input<R>, facts: &mut HeadFacts, bytes: &[u8], base: u64) -> crate::Result<()> {
    let Ok(e) = exif::Reader::new().read_raw(crate::jpeg_metadata_copy(bytes)?) else {
        input.incomplete = true;
        return Ok(());
    };
    if let Some(field) = e.get_field(Tag::DateTimeOriginal, In::PRIMARY) {
        if let Some(date) = exif_text(field)? { facts.date = DateState::Known(date); }
    }
    let uint = |tag, group| e.get_field(tag, group).and_then(|f| f.value.get_uint(0));
    facts.preview.modified = modified(&e, In::PRIMARY);
    facts.preview.parent_gamut = crate::jpeg_exif_gamut(&e);
    facts.orientation = uint(Tag::Orientation, In::PRIMARY).filter(|o| (1..=8).contains(o));
    facts.stored_dims = dims(
        uint(Tag::PixelXDimension, In::PRIMARY),
        uint(Tag::PixelYDimension, In::PRIMARY),
    )
    .or(facts.stored_dims);
    if let Some(field) = e.get_field(Tag::Software, In::PRIMARY) {
        if matches!(&field.value, exif::Value::Ascii(parts) if parts.iter().map(Vec::len).sum::<usize>() <= TEXT_CAP) {
            facts.software = exif_text(field)?;
        }
    }
    if let Some((at, len)) = uint(Tag::JPEGInterchangeFormat, In::THUMBNAIL)
        .zip(uint(Tag::JPEGInterchangeFormatLength, In::THUMBNAIL))
    {
        // EXIF pointers are relative to the TIFF header, and must remain inside this APP1.
        if u64::from(at) + u64::from(len) <= bytes.len() as u64 {
            let thumb = &bytes[at as usize..at as usize + len as usize];
            if thumb.starts_with(&[0xff, 0xd8]) && len >= 4 && facts.embedded.len() < EMBEDDED_CAP {
                if older(modified(&e, In::THUMBNAIL), facts.preview.modified)
                    || uint(Tag::Orientation, In::THUMBNAIL).zip(facts.orientation)
                        .is_some_and(|(p, m)| crate::orientation_to_turns(p) != crate::orientation_to_turns(m)) {
                    facts.preview.declined |= 1 << facts.embedded.len();
                }
                jpeg_input::reserve(&mut facts.embedded, 1, Metadata)?;
                facts.embedded.push(EmbeddedImage {
                    what: EmbeddedKind::ExifThumbnail,
                    range: base + u64::from(at)..base + u64::from(at) + u64::from(len),
                    dims: dimensions(thumb),
                });
            }
        }
    }
    Ok(())
}

/// Same text as the date reader: the first nonempty trimmed string, or the displayed value
/// for a non-ASCII field. Both the lossy UTF-8 expansion and formatted text grow fallibly.
fn exif_text(field: &exif::Field) -> crate::Result<Option<String>> {
    use std::fmt::Write;
    #[derive(Default)]
    struct Text(Vec<u8>);
    impl Write for Text {
        fn write_str(&mut self, s: &str) -> std::fmt::Result {
            if self.0.capacity() - self.0.len() < s.len() {
                jpeg_input::reserve(&mut self.0, s.len(), Metadata).map_err(|_| std::fmt::Error)?;
            }
            self.0.extend_from_slice(s.as_bytes());
            Ok(())
        }
    }
    impl Text {
        fn finish(self, delimiter: char) -> Option<String> {
            let mut s = String::from_utf8(self.0).expect("valid UTF-8 text");
            let trimmed = s.trim().trim_matches(delimiter).trim();
            if trimmed.is_empty() { return None; }
            let start = trimmed.as_ptr() as usize - s.as_ptr() as usize;
            let end = start + trimmed.len();
            s.truncate(end);
            s.drain(..start);
            Some(s)
        }
    }
    if let exif::Value::Ascii(parts) = &field.value {
        for part in parts {
            let mut text = Text::default();
            // This is String::from_utf8_lossy's substitution rule, including a replacement
            // for each invalid sequence, in a buffer we can decline to allocate.
            let capacity = part.utf8_chunks().map(|c| c.valid().len() + if c.invalid().is_empty() { 0 } else { 3 }).sum();
            jpeg_input::reserve(&mut text.0, capacity, Metadata)?;
            for chunk in part.utf8_chunks() {
                text.0.extend_from_slice(chunk.valid().as_bytes());
                if !chunk.invalid().is_empty() { text.0.extend_from_slice("�".as_bytes()); }
            }
            if let Some(value) = text.finish('\0') { return Ok(Some(value)); }
        }
        Ok(None)
    } else {
        let mut text = Text::default();
        write!(text, "{}", field.display_value()).map_err(|_| crate::decode::DecodeError::Oom)?;
        Ok(text.finish('"'))
    }
}

fn mpf<R: Read + Seek>(input: &mut Input<R>, facts: &mut HeadFacts, bytes: &[u8], base: u64) {
    let Some(order) = tiff::Order::header(bytes) else {
        return;
    };
    let Some(at) = order.u32(bytes, 4).map(|v| v as usize) else {
        return;
    };
    let Some(n) = order
        .u16(bytes, at)
        .map(usize::from)
        .filter(|&n| n <= tiff::ENTRY_CAP)
    else {
        return;
    };
    let Some(table) = bytes.get(at + 2..at + 2 + 12 * n) else {
        return;
    };
    let mut entries = table.chunks_exact(12).filter_map(|b| tiff::Entry::parse(b, order));
    let count = entries
        .clone()
        .find(|e| e.tag == 0xb001)
        .and_then(|e| e.scalar(order));
    let Some(index) = entries.find(|e| e.tag == 0xb002 && e.ty == 7) else {
        return;
    };
    let Some(count) = count.filter(|&n| n >= 2 && n as usize <= EMBEDDED_CAP + 1) else {
        return;
    };
    if index.count != count * 16 {
        return;
    }
    let Some(off) = order.u32(&index.value, 0).map(|v| v as usize) else {
        return;
    };
    let Some(rows) = bytes.get(off..off + count as usize * 16) else {
        return;
    };
    // First entry names the enclosing image; subsequent offsets use the MP TIFF header as base.
    for row in rows.chunks_exact(16).skip(1) {
        let Some(attr) = order.u32(row, 0) else {
            continue;
        };
        if attr & 0x0700_0000 != 0 {
            continue;
        } // MP image format bits: JPEG is zero
        let (Some(len), Some(off)) = (order.u32(row, 4), order.u32(row, 8)) else {
            continue;
        };
        if off == 0 {
            continue;
        }
        let index = facts.embedded.len();
        input.add_image(
            facts,
            EmbeddedKind::MpfImage,
            base + u64::from(off),
            u64::from(len),
            None,
        );
        // A disparity/stereo, panoramic or alternate-view MP image can share the master's
        // dimensions. Accept an unspecified image or the two individual large-thumbnail types.
        if facts.embedded.len() > index && !matches!(attr & 0x00ff_ffff, 0 | 0x010001 | 0x010002) {
            facts.preview.declined |= 1 << index;
        }
    }
}

fn is_sof(code: u8) -> bool {
    matches!(code, 0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf)
}

fn sof_dims(bytes: &[u8]) -> Option<(u32, u32)> {
    let h = u16::from_be_bytes(bytes.get(1..3)?.try_into().ok()?) as u32;
    let w = u16::from_be_bytes(bytes.get(3..5)?.try_into().ok()?) as u32;
    dims(Some(w), Some(h))
}

pub(super) fn dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if !bytes.starts_with(&[0xff, 0xd8]) {
        return None;
    }
    let mut at = 2;
    for _ in 0..256 {
        if *bytes.get(at)? != 0xff {
            return None;
        }
        let code = *bytes.get(at + 1)?;
        if code == 0xff {
            at += 1;
            continue;
        }
        if matches!(code, 0xda | 0xd9 | 0xd8 | 0) {
            return None;
        }
        if matches!(code, 0x01 | 0xd0..=0xd7) {
            at += 2;
            continue;
        }
        let len = u16::from_be_bytes(bytes.get(at + 2..at + 4)?.try_into().ok()?) as usize;
        if len < 2 {
            return None;
        }
        if is_sof(code) {
            return sof_dims(bytes.get(at + 4..at + 2 + len)?);
        }
        at += len + 2;
    }
    None
}
