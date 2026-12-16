use super::*;
use exif::{In, Tag};

const CANON: [u8; 16] = [
    0x85, 0xc0, 0xb6, 0x87, 0x82, 0x0f, 0x11, 0xe0, 0x81, 0x11, 0xf4, 0xce, 0x46, 0x2b, 0x6a, 0x48,
];
const PREVIEW: [u8; 16] = [
    0xea, 0xf4, 0x2b, 0x5e, 0x1c, 0x98, 0x4b, 0x88, 0xb9, 0xfb, 0xb7, 0xdc, 0x40, 0x6e, 0x4d, 0x16,
];
const BOX_CAP: usize = 256;

pub(super) fn recognises(head: &[u8]) -> bool {
    if head.get(4..8) != Some(b"ftyp") {
        return false;
    }
    let brand_at = if head.get(..4) == Some(&1u32.to_be_bytes()) {
        16
    } else {
        8
    };
    head.get(brand_at..brand_at + 4) == Some(b"crx ")
}

struct Atom {
    kind: [u8; 4],
    payload: u64,
    end: u64,
}

/// A clipped container is still traversable: its complete children in the available prefix are
/// useful. Leaves, including EXIF blocks and pictures, must be present in full before use.
fn atom<R: Read + Seek>(input: &mut Input<R>, at: u64, end: u64) -> Option<Atom> {
    if end.saturating_sub(at) < 8 {
        input.incomplete = true;
        return None;
    }
    let h = input.get(at, 8)?;
    let n = u32::from_be_bytes(h[..4].try_into().ok()?);
    let mut header = 8;
    let size = match n {
        0 => end - at,
        1 => {
            if end - at < 16 {
                input.incomplete = true;
                return None;
            }
            header = 16;
            u64::from_be_bytes(input.get(at + 8, 8)?.try_into().ok()?)
        }
        _ => u64::from(n),
    };
    let stop = at.checked_add(size);
    if size < header || stop.is_none() {
        input.incomplete = true;
        return None;
    }
    Some(Atom {
        kind: h[4..8].try_into().ok()?,
        payload: at + header,
        end: stop?,
    })
}

#[derive(Clone, Copy)]
enum Scope {
    Top,
    Movie,
    Canon,
    Preview,
}

struct Walk {
    boxes: usize,
    date_inspected: bool,
    cmt1_seen: bool,
    cmt2_seen: bool,
}

pub(super) fn read<R: Read + Seek>(input: &mut Input<R>, facts: &mut HeadFacts) -> bool {
    let mut walk = Walk {
        boxes: 0,
        date_inspected: false,
        cmt1_seen: false,
        cmt2_seen: false,
    };
    walk.children(input, facts, 0, input.len, Scope::Top);
    walk.date_inspected
}

impl Walk {
    fn children<R: Read + Seek>(
        &mut self,
        input: &mut Input<R>,
        facts: &mut HeadFacts,
        mut at: u64,
        end: u64,
        scope: Scope,
    ) {
        while at < end {
            if self.boxes == BOX_CAP {
                input.incomplete = true;
                return;
            }
            self.boxes += 1;
            let Some(b) = atom(input, at, end) else {
                return;
            };
            let held_end = b.end.min(end);
            let complete = b.end <= end;
            if !complete {
                input.incomplete = true
            }
            // A full CRAW track can beat PRVW. Only isolated picture boxes
            // describe the entire choice here. The track verifier handles movies.
            if input.ranges_only && matches!(&b.kind, b"trak" | b"mdat" | b"CCTP") {
                input.incomplete = true;
                return;
            }
            match (scope, &b.kind) {
                (Scope::Top, b"moov") => {
                    self.children(input, facts, b.payload, held_end, Scope::Movie)
                }
                (Scope::Top | Scope::Movie, b"uuid")
                    if held_end.saturating_sub(b.payload) >= 16 =>
                {
                    if let Some(uuid) = input.get(b.payload, 16) {
                        if matches!(scope, Scope::Movie) && uuid == CANON {
                            self.children(input, facts, b.payload + 16, held_end, Scope::Canon);
                        } else if matches!(scope, Scope::Top)
                            && uuid == PREVIEW
                            && held_end - b.payload >= 24
                        {
                            // Preview UUID: UUID, version/count (8 bytes), then the PRVW atom.
                            self.children(input, facts, b.payload + 24, held_end, Scope::Preview);
                        } else if input.ranges_only {
                            input.incomplete = true;
                        }
                    }
                }
                (Scope::Canon, b"CMT1" | b"CMT2") if input.ranges_only => (),
                (Scope::Canon, b"CMT1" | b"CMT2") if complete => {
                    let is_date = b.kind == *b"CMT2";
                    let seen = if is_date {
                        &mut self.cmt2_seen
                    } else {
                        &mut self.cmt1_seen
                    };
                    if !*seen {
                        *seen = true;
                        let n = b.end - b.payload;
                        if n > HEAD_CAP as u64 {
                            input.incomplete = true;
                        } else if let Some(bytes) = input.get(b.payload, n as usize) {
                            match exif::Reader::new().read_raw(bytes) {
                                Ok(e) => {
                                    if is_date {
                                        self.date_inspected = true;
                                        date_fields(&e, facts);
                                    } else {
                                        primary_fields(&e, facts);
                                    }
                                }
                                Err(_) => input.incomplete = true,
                            }
                        }
                    }
                }
                (Scope::Canon, b"THMB") if complete => picture(input, facts, &b, false),
                (Scope::Preview, b"PRVW") if complete => picture(input, facts, &b, true),
                (_, b"ftyp" | b"free" | b"skip") => (),
                _ if input.ranges_only => input.incomplete = true,
                _ => (),
            }
            // A box size includes its header (>= 8), so this always moves forward. Overflow,
            // negative-as-u64 and undersized headers cannot wrap the walker back to itself.
            at = held_end;
        }
    }
}

fn primary_fields(e: &exif::Exif, facts: &mut HeadFacts) {
    let uint = |tag| {
        e.get_field(tag, In::PRIMARY)
            .and_then(|f| f.value.get_uint(0))
    };
    facts.orientation = uint(Tag::Orientation).filter(|o| (1..=8).contains(o));
    facts.stored_dims = facts
        .stored_dims
        .or(dims(uint(Tag::ImageWidth), uint(Tag::ImageLength)));
    facts.software = e
        .get_field(Tag::Software, In::PRIMARY)
        .and_then(|f| match &f.value {
            exif::Value::Ascii(p) if p.iter().map(Vec::len).sum::<usize>() <= TEXT_CAP => {
                super::super::exif_string(f)
            }
            _ => None,
        });
}

fn date_fields(e: &exif::Exif, facts: &mut HeadFacts) {
    // CMT2 stores an Exif directory as TIFF IFD0. Match the existing cr3_exif_fields context
    // conversion, including fields already parsed through an Exif pointer, then reuse its text.
    let field = |tag: Tag| {
        e.fields().find(|f| {
            f.ifd_num == In::PRIMARY
                && (f.tag == tag || f.tag == Tag(exif::Context::Tiff, tag.number()))
        })
    };
    if let Some(date) = field(Tag::DateTimeOriginal)
        .and_then(super::super::exif_string)
        .filter(|s| !s.is_empty())
    {
        facts.date = DateState::Known(date);
    }
    let uint = |tag| field(tag).and_then(|f| f.value.get_uint(0));
    facts.stored_dims =
        dims(uint(Tag::PixelXDimension), uint(Tag::PixelYDimension)).or(facts.stored_dims);
}

fn picture<R: Read + Seek>(input: &mut Input<R>, facts: &mut HeadFacts, b: &Atom, preview: bool) {
    if b.end - b.payload < 16 {
        input.incomplete = true;
        return;
    }
    let Some(h) = input.get(b.payload, 16) else {
        return;
    };
    let (dim_at, len_at, what) = if preview {
        (6, 12, EmbeddedKind::Cr3Preview)
    } else {
        (4, 8, EmbeddedKind::Cr3Thumbnail)
    };
    let w = u16::from_be_bytes([h[dim_at], h[dim_at + 1]]) as u32;
    let hgt = u16::from_be_bytes([h[dim_at + 2], h[dim_at + 3]]) as u32;
    let len = u64::from(u32::from_be_bytes(
        h[len_at..len_at + 4].try_into().unwrap(),
    ));
    if len > b.end - b.payload - 16 {
        input.incomplete = true;
        return;
    }
    input.add_image(facts, what, b.payload + 16, len, dims(Some(w), Some(hgt)));
}
