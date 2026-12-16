//! One sequential pass over packed RGB8 rows, with an independent Lanczos3 reduction per subscriber.
//! The source dimensions and filter phase always describe the entire picture, including across strips.
//! Coefficients and rounding follow fast_image_resize 5.5.0; the whole-picture resizer is the test oracle.

use super::{decode::DecodeError, jpeg_input::packed_len, Result};
use std::mem::{size_of, take};
use std::sync::atomic::{AtomicBool, Ordering};

type Size = (u32, u32);

#[derive(Debug, PartialEq, Eq)]
pub enum Registration {
    Registered(usize),
    /// Rows have already been consumed, or the pass has stopped.
    NeedsSeparatePass,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Flow {
    MoreRows,
    /// All subscribers have received their result or cancelled, or the pass was stopped.
    Stop,
}

pub struct Picture {
    pub size: (u32, u32),
    pub rgb: Vec<u8>,
}

#[cfg(test)]
thread_local! {pub(super) static FAILURE: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };}

fn reserve<T>(v: &mut Vec<T>, additional: usize) -> Result<()> {
    if additional <= v.capacity() - v.len() {
        return Ok(());
    }
    #[cfg(test)]
    if let Some(left) = FAILURE.get() {
        FAILURE.set(left.checked_sub(1));
        if left == 0 {
            return Err(DecodeError::Oom.into());
        }
    }
    v.try_reserve_exact(additional)
        .map_err(|_| DecodeError::Oom)?;
    Ok(())
}

pub(super) fn filled<T: Clone>(len: usize, value: T) -> Result<Vec<T>> {
    let mut v = Vec::new();
    reserve(&mut v, len)?;
    v.resize(len, value);
    Ok(v)
}

fn sum(a: usize, b: usize) -> Result<usize> {
    Ok(a.checked_add(b).ok_or(DecodeError::Oom)?)
}

fn source_row((w, h): Size) -> Result<usize> {
    anyhow::ensure!(w != 0 && h != 0, "empty streaming RGB8 source");
    packed_len(w as usize, 3)
}

#[derive(Clone, Copy, Default)]
struct Span {
    start: u32,
    end: u32,
}

/// The fixed stride is FIR's maximum tap count, clipped to the source extent at large reductions.
#[derive(Clone, Copy)]
struct AxisLayout {
    input: u32,
    output: u32,
    scale: f64,
    radius: f64,
    stride: usize,
    count: usize,
}

impl AxisLayout {
    fn new(input: u32, output: u32) -> Result<Self> {
        let scale = f64::from(input) / f64::from(output);
        let radius = 3.0 * scale;
        let stride = if input == output {
            0
        } else {
            (2.0 * radius.ceil() + 1.0).min(f64::from(input)) as usize
        };
        Ok(Self {
            input,
            output,
            scale,
            radius,
            stride,
            count: packed_len(stride, output as usize)?,
        })
    }

    fn bytes(self) -> Result<usize> {
        if self.stride == 0 {
            return Ok(0);
        }
        sum(
            packed_len(self.count, size_of::<i16>())?,
            packed_len(self.output as usize, size_of::<Span>())?,
        )
    }

    fn window(self, dest: u32) -> (Span, f64) {
        let center = (f64::from(dest) + 0.5) * self.scale;
        let start = (center - self.radius).floor().max(0.0) as u32;
        let end = (center + self.radius).ceil().min(f64::from(self.input)) as u32;
        (Span { start, end }, center - 0.5)
    }
}

struct TargetLayout {
    x: AxisLayout,
    y: AxisLayout,
    output_len: usize,
    accumulator_len: usize,
    intermediate_len: usize,
}

impl TargetLayout {
    fn new(source: Size, size: Size) -> Result<Self> {
        let row_len = source_row(source)?;
        anyhow::ensure!(
            size.0 > 0 && size.1 > 0 && size.0 <= source.0 && size.1 <= source.1,
            "streaming target must fit inside the source"
        );
        let x = AxisLayout::new(source.0, size.0)?;
        let y = AxisLayout::new(source.1, size.1)?;
        let output_len = packed_len(packed_len(size.0 as usize, size.1 as usize)?, 3)?;
        // Centres are scale rows apart. A source row meets centres in an interval of
        // length 6*scale + 1 (including the floor/ceil border), at most eight for scale >= 1.
        let slots = if y.stride == 0 {
            0
        } else {
            size.1.min(8) as usize
        };
        let accumulator_len = packed_len(slots, row_len)?;
        let intermediate_len = if x.stride != 0 && y.stride != 0 {
            row_len
        } else {
            0
        };
        Ok(Self {
            x,
            y,
            output_len,
            accumulator_len,
            intermediate_len,
        })
    }

    fn bytes(&self) -> Result<usize> {
        [
            self.x.bytes()?,
            self.y.bytes()?,
            self.output_len,
            self.intermediate_len,
            packed_len(self.accumulator_len, size_of::<i32>())?,
        ]
        .into_iter()
        .try_fold(0, sum)
    }
}

/// Upper bound in bytes for the reducer's heap reservations, including all output pixels and
/// temporary overlap when growing the subscriber list. The decoder owns its input strip.
/// Delivery transfers the existing output vector to the caller. Feeding rows makes no allocations.
pub fn peak_bytes(source: Size, targets: &[Size]) -> Result<usize> {
    source_row(source)?;
    let metadata = packed_len(targets.len(), size_of::<Subscriber>())?;
    let mut total = sum(metadata, metadata)?;
    for &size in targets {
        total = sum(total, TargetLayout::new(source, size)?.bytes()?)?;
    }
    Ok(total)
}

fn sinc(x: f64) -> f64 {
    if x == 0.0 {
        1.0
    } else {
        let angle = x * std::f64::consts::PI;
        angle.sin() / angle
    }
}

fn lanczos(x: f64) -> f64 {
    if (-3.0..3.0).contains(&x) {
        sinc(x) * sinc(x / 3.0)
    } else {
        0.0
    }
}

struct Axis {
    spans: Vec<Span>,
    weights: Vec<i16>,
    stride: usize,
    precision: u32,
}

impl Axis {
    fn build(layout: AxisLayout) -> Result<Option<Self>> {
        if layout.stride == 0 {
            return Ok(None);
        }
        let mut spans = filled(layout.output as usize, Span::default())?;
        let mut weights = filled(layout.count, 0i16)?;
        // FIR's precompute_coefficients / Normalizer16 are private. Find the maximum normalised
        // weight over the whole axis before quantising any tap; precision local to a strip differs.
        let inverse = 1.0 / layout.scale;
        let stats = |span: Span, center: f64| {
            let mut total = 0.0;
            let mut largest = 0.0_f64;
            for i in span.start..span.end {
                let weight = lanczos((f64::from(i) - center) * inverse);
                total += weight;
                largest = largest.max(weight);
            }
            (total, largest)
        };
        let mut largest = 0.0_f64;
        for dest in 0..layout.output {
            let (span, center) = layout.window(dest);
            let (total, peak) = stats(span, center);
            largest = largest.max(peak / total);
        }
        let precision = (0..22)
            .find(|&p| (largest * f64::from(1 << (p + 1))).round() >= 32768.0)
            .unwrap_or(21);
        let factor = f64::from(1 << precision);
        for (dest, (span, taps)) in spans
            .iter_mut()
            .zip(weights.chunks_exact_mut(layout.stride))
            .enumerate()
        {
            let (window, center) = layout.window(dest as u32);
            let (total, _) = stats(window, center);
            *span = window;
            // Include zero-valued end taps: adding zero has the same result as FIR trimming them.
            for (k, i) in taps.iter_mut().zip(window.start..window.end) {
                let weight = lanczos((f64::from(i) - center) * inverse);
                *k = ((weight / total) * factor).round() as i16;
            }
        }
        Ok(Some(Self {
            spans,
            weights,
            stride: layout.stride,
            precision,
        }))
    }

    #[inline]
    fn clip(&self, sum: i32) -> u8 {
        ((sum.wrapping_add(1 << (self.precision - 1))) >> self.precision).clamp(0, 255) as u8
    }

    fn horizontal<const CHANNELS: usize>(&self, row: &[u8], out: &mut [u8]) {
        for ((span, taps), pixel) in self
            .spans
            .iter()
            .zip(self.weights.chunks_exact(self.stride))
            .zip(out.chunks_exact_mut(CHANNELS))
        {
            let mut rgb = [0i32; 3];
            let input = &row[span.start as usize * 3..span.end as usize * 3];
            for (src, &k) in input.chunks_exact(3).zip(taps) {
                for channel in 0..3 {
                    rgb[channel] =
                        rgb[channel].wrapping_add(i32::from(src[channel]) * i32::from(k));
                }
            }
            pixel[..3].copy_from_slice(&rgb.map(|v| self.clip(v)));
        }
    }

    // A zoom source is already in memory. Walk the taps for one destination row
    // at a time, in cache-sized pieces, instead of keeping several rows of sums.
    fn vertical(&self, src: &[u8], pitch: usize, dest: usize, row: &mut [u8]) {
        const BLOCK: usize = 256;
        let span = self.spans[dest];
        let taps = &self.weights[dest * self.stride..];
        for (block, out) in row.chunks_mut(BLOCK).enumerate() {
            let mut sums = [0i32; BLOCK];
            for (i, &k) in (span.start..span.end).zip(taps) {
                let start = i as usize * pitch + block * BLOCK;
                let input = &src[start..start + out.len()];
                for (sum, &byte) in sums.iter_mut().zip(input) {
                    *sum = sum.wrapping_add(i32::from(byte) * i32::from(k));
                }
            }
            for (byte, &sum) in out.iter_mut().zip(&sums) {
                *byte = self.clip(sum);
            }
        }
    }
}

/// Zoom crops borrow strided rows, so independent groups of output rows can use
/// the same Lanczos weights and rounding as a sequential pass. Reserve one RGB
/// row per group and write directly into the opaque tile.
pub(super) struct Crop {
    x: AxisLayout,
    y: AxisLayout,
    row_len: usize,
    stride: usize,
    rows_per_group: usize,
    scratch: usize,
    output: usize,
}

impl Crop {
    pub(super) fn new(source: Size, size: Size) -> Result<Self> {
        let TargetLayout { x, y, .. } = TargetLayout::new(source, size)?;
        let row_len = source_row(source)?;
        let stride = packed_len(size.0 as usize, 4)?;
        let height = size.1 as usize;
        let rows_per_group = height.div_ceil(rayon::current_num_threads());
        Ok(Self {
            x,
            y,
            row_len,
            stride,
            rows_per_group,
            scratch: packed_len(row_len, height.div_ceil(rows_per_group))?,
            output: packed_len(stride, height)?,
        })
    }

    pub(super) fn bytes(&self) -> Result<usize> {
        sum(
            sum(self.x.bytes()?, self.y.bytes()?)?,
            sum(self.scratch, self.output)?,
        )
    }

    pub(super) fn rgba(self, src: &[u8], pitch: usize) -> Result<Vec<u8>> {
        use rayon::prelude::*;

        let x = Axis::build(self.x)?;
        let y = Axis::build(self.y)?;
        let mut scratch = filled(self.scratch, 0u8)?;
        let mut output =
            super::jpeg_input::bytes(self.output, 255, super::jpeg_input::Allocation::Output)?;
        output
            .par_chunks_mut(self.rows_per_group * self.stride)
            .zip(scratch.par_chunks_exact_mut(self.row_len))
            .enumerate()
            .for_each(|(group, (rows, temp))| {
                for (i, out) in rows.chunks_exact_mut(self.stride).enumerate() {
                    let dest = group * self.rows_per_group + i;
                    let row = if let Some(y) = &y {
                        y.vertical(src, pitch, dest, temp);
                        &temp[..]
                    } else {
                        &src[dest * pitch..dest * pitch + self.row_len]
                    };
                    if let Some(x) = &x {
                        x.horizontal::<4>(row, out);
                    } else {
                        super::copy_rgb_to_rgba(row, out);
                    }
                }
            });
        Ok(output)
    }
}

struct Target {
    size: Size,
    x: Option<Axis>,
    y: Option<Axis>,
    sums: Vec<i32>,
    intermediate: Vec<u8>,
    output: Vec<u8>,
    next: usize,
}

impl Target {
    fn new(layout: TargetLayout) -> Result<Self> {
        let output = filled(layout.output_len, 0)?;
        Ok(Self {
            size: (layout.x.output, layout.y.output),
            x: Axis::build(layout.x)?,
            y: Axis::build(layout.y)?,
            sums: filled(layout.accumulator_len, 0)?,
            intermediate: filled(layout.intermediate_len, 0)?,
            output,
            next: 0,
        })
    }

    fn accept(&mut self, row_index: u32, row: &[u8]) {
        let pitch = self.size.0 as usize * 3;
        let Some(y) = &self.y else {
            let offset = self.next * pitch;
            let out = &mut self.output[offset..offset + pitch];
            if let Some(x) = &self.x {
                x.horizontal::<3>(row, out);
            } else {
                // A stored TIFF level can match one subscriber exactly.
                out.copy_from_slice(row);
            }
            self.next += 1;
            return;
        };
        let slots = self.sums.len() / row.len();
        for dest in self.next..y.spans.len() {
            let span = y.spans[dest];
            if span.start > row_index {
                break;
            }
            let k = i32::from(y.weights[dest * y.stride + (row_index - span.start) as usize]);
            let offset = (dest % slots) * row.len();
            let sums = &mut self.sums[offset..offset + row.len()];
            // Adjacent RGB components are independent, allowing vectorisation along the full row.
            for (sum, &byte) in sums.iter_mut().zip(row) {
                *sum = sum.wrapping_add(i32::from(byte) * k);
            }
            if row_index + 1 == span.end {
                let start = dest * pitch;
                let out = &mut self.output[start..start + pitch];
                let vertical = if self.x.is_some() {
                    self.intermediate.as_mut_slice()
                } else {
                    &mut *out
                };
                for (byte, sum) in vertical.iter_mut().zip(sums) {
                    *byte = y.clip(take(sum));
                }
                if let Some(x) = &self.x {
                    x.horizontal::<3>(&self.intermediate, out);
                }
                self.next += 1;
            }
        }
    }
}

struct Subscriber<'a> {
    id: usize,
    cancel: &'a AtomicBool,
    target: Target,
}

pub struct Reducer<'a> {
    source: Size,
    pitch: usize,
    row: u32,
    next_id: usize,
    closed: bool,
    subscribers: Vec<Subscriber<'a>>,
}

impl<'a> Reducer<'a> {
    pub fn new(source: Size) -> Result<Self> {
        Ok(Self {
            source,
            pitch: source_row(source)?,
            row: 0,
            next_id: 0,
            closed: false,
            subscribers: Vec::new(),
        })
    }

    /// Register an exact output size before feeding any rows. Callers fitting a long side use
    /// the same long_fit dimensions as the whole-picture route. Each flag belongs to its subscriber.
    pub fn subscribe(&mut self, size: Size, cancel: &'a AtomicBool) -> Result<Registration> {
        if self.row != 0 || self.closed {
            return Ok(Registration::NeedsSeparatePass);
        }
        let layout = TargetLayout::new(self.source, size)?;
        reserve(&mut self.subscribers, 1)?;
        let id = self.next_id;
        let next_id = sum(id, 1)?;
        self.subscribers.push(Subscriber {
            id,
            cancel,
            target: Target::new(layout)?,
        });
        self.next_id = next_id;
        Ok(Registration::Registered(id))
    }

    /// Pass the next contiguous group of whole RGB rows. Stop and cancellation are observed
    /// even inside a strip. The callback takes ownership as soon as a target's final row is ready.
    pub fn push(
        &mut self,
        rows: &[u8],
        stop: &AtomicBool,
        mut deliver: impl FnMut(usize, Picture),
    ) -> Result<Flow> {
        if self.closed {
            return Ok(Flow::Stop);
        }
        anyhow::ensure!(
            rows.len().is_multiple_of(self.pitch)
                && rows.len() / self.pitch <= (self.source.1 - self.row) as usize,
            "streaming RGB8 chunk exceeds source or ends in a partial row"
        );
        let mut input = rows.chunks_exact(self.pitch);
        loop {
            if stop.load(Ordering::Relaxed) {
                self.subscribers.clear();
            }
            self.subscribers
                .retain(|s| !s.cancel.load(Ordering::Relaxed));
            if self.subscribers.is_empty() {
                self.subscribers = Vec::new();
                self.closed = true;
                return Ok(Flow::Stop);
            }
            let Some(row) = input.next() else {
                return Ok(Flow::MoreRows);
            };
            self.subscribers.retain_mut(|s| {
                s.target.accept(self.row, row);
                if s.target.next < s.target.size.1 as usize {
                    return true;
                }
                // A consumer can leave while this final row is being filtered, or in the
                // handoff of another size that finished on the same row.
                if !s.cancel.load(Ordering::Relaxed) && !stop.load(Ordering::Relaxed) {
                    deliver(
                        s.id,
                        Picture {
                            size: s.target.size,
                            rgb: take(&mut s.target.output),
                        },
                    );
                }
                false
            });
            self.row += 1;
        }
    }

    #[cfg(test)]
    fn reserved_bytes(&self) -> usize {
        self.subscribers.capacity() * size_of::<Subscriber>()
            + self
                .subscribers
                .iter()
                .map(|s| {
                    let t = &s.target;
                    let tables =
                        t.x.iter()
                            .chain(&t.y)
                            .map(|axis| {
                                axis.spans.capacity() * size_of::<Span>()
                                    + axis.weights.capacity() * size_of::<i16>()
                            })
                            .sum::<usize>();
                    tables
                        + t.sums.capacity() * size_of::<i32>()
                        + t.output.capacity()
                        + t.intermediate.capacity()
                })
                .sum::<usize>()
    }
}

#[cfg(test)]
#[path = "streaming_rgb8_tests.rs"]
mod tests;
