//! Lossless storage for display-space thumbnail pixels.
use super::Frame;
use miniz_oxide::{deflate::compress_to_vec, inflate::decompress_to_vec_with_limit};

#[derive(Clone)]
pub struct Packed {
    pub width: u32,
    pub height: u32,
    channels: usize,
    compressed: bool,
    data: Box<[u8]>,
}

impl Packed {
    pub fn new(frame: &Frame) -> Self {
        let opaque = frame.rgba.chunks_exact(4).all(|p| p[3] == 255);
        let channels = if opaque { 3 } else { 4 };
        let count = frame.rgba.len() / 4;
        let mut planes = Vec::with_capacity(count * channels);
        // Difference each colour plane separately. Red and blue usually follow green.
        for channel in 0..channels {
            let mut last = 0;
            for p in frame.rgba.chunks_exact(4) {
                let v = if channel == 0 || channel == 2 {
                    p[channel].wrapping_sub(p[1])
                } else {
                    p[channel]
                };
                planes.push(v.wrapping_sub(last));
                last = v;
            }
        }
        let deflated = compress_to_vec(&planes, 1);
        let compressed = deflated.len() < planes.len();
        let data = if compressed {
            deflated
        } else if opaque {
            let mut rgb = Vec::with_capacity(count * 3);
            for p in frame.rgba.chunks_exact(4) {
                rgb.extend_from_slice(&p[..3]);
            }
            rgb
        } else {
            frame.rgba.clone()
        };
        Self {
            width: frame.w,
            height: frame.h,
            channels,
            compressed,
            data: data.into_boxed_slice(),
        }
    }

    pub fn bytes(&self) -> usize {
        self.data.len()
    }

    pub fn rgba(&self) -> Vec<u8> {
        let size = self.width as usize * self.height as usize;
        let mut rgba = Vec::with_capacity(size * 4);
        if !self.compressed {
            if self.channels == 4 {
                return self.data.to_vec();
            }
            for p in self.data.chunks_exact(3) {
                rgba.extend_from_slice(&[p[0], p[1], p[2], 255]);
            }
            return rgba;
        }
        let data = decompress_to_vec_with_limit(&self.data, size * self.channels)
            .expect("thumbnail bytes come from the in-memory encoder");
        let (r, rest) = data.split_at(size);
        let (g, rest) = rest.split_at(size);
        let (b, a) = rest.split_at(size);
        let (mut red, mut green, mut blue, mut alpha) = (0u8, 0u8, 0u8, 0u8);
        for i in 0..size {
            red = red.wrapping_add(r[i]);
            green = green.wrapping_add(g[i]);
            blue = blue.wrapping_add(b[i]);
            alpha = if a.is_empty() {
                255
            } else {
                alpha.wrapping_add(a[i])
            };
            rgba.extend_from_slice(&[
                red.wrapping_add(green),
                green,
                blue.wrapping_add(green),
                alpha,
            ]);
        }
        rgba
    }
}
