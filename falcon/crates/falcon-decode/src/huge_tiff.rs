//! Generated RGB8 strips shared by decoder and native zoom tests.
use std::io::{Seek, SeekFrom, Write};
use std::path::Path;
pub const SIZE: (u32, u32) = (56000, 55296);
pub const RGB_BYTES: u64 = SIZE.0 as u64 * SIZE.1 as u64 * 3;
const ROWS: u32 = 128;

pub fn write(path: &Path, big: bool, dims: (u32, u32), gap: u64) {
    let (w, h) = dims;
    let absurd = w == u32::MAX;
    let mut f = std::fs::File::create(path).unwrap();
    let len = if big { 8 } else { 4 };
    f.write_all(if big { b"II+\0\x08\0\0\0" as &[u8] } else { b"II*\0" }).unwrap();
    f.write_all(&[0; 8][..len]).unwrap();
    let mut offsets = Vec::new();
    let mut counts = Vec::new();
    // Encode three strips only. After reversing horizontal prediction each row
    // has three solid patches; the G channel distinguishes the three row groups.
    for group in 0..3u32 {
        let payload = if absurd {
            vec![0]
        } else {
            let mut delta = vec![0; w as usize * ROWS as usize * 3];
            for row in delta.chunks_exact_mut(w as usize * 3) {
                row[..3].copy_from_slice(&[40, 40 + group as u8 * 80, 100]);
                row[w as usize / 3 * 3] = 80;
                row[w as usize * 2 / 3 * 3] = 80;
            }
            miniz_oxide::deflate::compress_to_vec_zlib(&delta, 2)
        };
        for _ in 0..if absurd { 1 } else { h / ROWS / 3 } {
            offsets.push(f.stream_position().unwrap() + gap);
            counts.push(payload.len() as u64);
            f.write_all(&payload).unwrap();
        }
    }
    let ty = if big { 16 } else { 4 };
    let tags = [
        (256u16, 4u16, vec![u64::from(w)]),
        (257, 4, vec![u64::from(h)]),
        (258, 3, vec![8; 3]),
        (259, 3, vec![8]),
        (262, 3, vec![2]),
        (273, ty, offsets),
        (277, 3, vec![3]),
        (278, 4, vec![u64::from(ROWS)]),
        (279, ty, counts),
        (317, 3, vec![2]),
    ];
    let mut entries = Vec::new();
    for (tag, kind, values) in tags {
        let unit = match kind {
            3 => 2,
            4 => 4,
            _ => 8,
        };
        let mut bytes = Vec::new();
        for value in &values {
            bytes.extend_from_slice(&value.to_le_bytes()[..unit]);
        }
        if bytes.len() > len {
            let offset = f.stream_position().unwrap() + gap;
            f.write_all(&bytes).unwrap();
            bytes = offset.to_le_bytes().to_vec();
        }
        bytes.resize(len, 0);
        entries.extend_from_slice(&tag.to_le_bytes());
        entries.extend_from_slice(&kind.to_le_bytes());
        entries.extend_from_slice(&(values.len() as u64).to_le_bytes()[..len]);
        entries.extend_from_slice(&bytes);
    }
    let dir = f.stream_position().unwrap() + gap;
    f.write_all(&10u64.to_le_bytes()[..if big { 8 } else { 2 }]).unwrap();
    f.write_all(&entries).unwrap();
    f.write_all(&[0; 8][..len]).unwrap();
    f.seek(SeekFrom::Start(len as u64)).unwrap();
    f.write_all(&dir.to_le_bytes()[..len]).unwrap();
}
