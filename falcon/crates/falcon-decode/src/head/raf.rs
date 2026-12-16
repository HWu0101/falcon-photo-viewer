use super::*;

/// The header names a JPEG substream. Reuse the JPEG walk with a shifted origin, the head bytes
/// already held and the SAME I/O counters; nesting must not multiply either work budget.
pub(super) fn read<R: Read + Seek>(input: &mut Input<R>, facts: &mut HeadFacts) -> bool {
    let Some(header) = input.get(84, 8) else {
        return false;
    };
    let at = u64::from(u32::from_be_bytes(header[..4].try_into().unwrap()));
    let len = u64::from(u32::from_be_bytes(header[4..].try_into().unwrap()));
    if at < 92 || len < 4 {
        input.incomplete = true;
        return false;
    }
    let Some(range) = input.range(at, len) else {
        return false;
    };
    if input.ranges_only {
        // A trailer outside the declared camera metadata and sensor sections
        // may carry another JPEG. Do not silently discard that candidate.
        if range.end < input.len {
            if at < 108 { return false; }
            let Some(sections) = input.get(92, 16) else { return false; };
            let mut end = range.end;
            for pair in sections.chunks_exact(8) {
                let start = u64::from(u32::from_be_bytes(pair[..4].try_into().unwrap()));
                let size = u64::from(u32::from_be_bytes(pair[4..].try_into().unwrap()));
                if size != 0 { end = end.max(start + size); }
            }
            if end != input.len { return false; }
        }
        input.add_image(facts, EmbeddedKind::RafPreview, at, len, None);
        return true;
    }
    let Some(head) = input.get(at, len.min(HEAD_CAP as u64) as usize) else {
        return false;
    };
    if !head.starts_with(&[0xff, 0xd8]) {
        input.incomplete = true;
        return false;
    }
    let preview_dims = jpeg::dimensions(&head);
    let mut child = Input {
        r: &mut *input.r,
        ranges_only: false,
        base: at,
        len,
        head,
        calls: input.calls,
        bytes: input.bytes,
        failed: false,
        out_of_memory: false,
        incomplete: false,
    };
    let inspected = jpeg::read(&mut child, facts);
    input.calls = child.calls;
    input.bytes = child.bytes;
    input.failed |= child.failed;
    input.out_of_memory |= child.out_of_memory;
    input.incomplete |= child.incomplete;
    // The embedded JPEG and ALL its nested pictures are bounded by len. Translate only here.
    for picture in &mut facts.embedded {
        picture.range = picture.range.start + at..picture.range.end + at;
    }
    if facts.embedded.len() == EMBEDDED_CAP {
        facts.embedded.pop();
    }
    facts.embedded.insert(
        0,
        EmbeddedImage {
            what: EmbeddedKind::RafPreview,
            range,
            dims: preview_dims,
        },
    );
    inspected
}
