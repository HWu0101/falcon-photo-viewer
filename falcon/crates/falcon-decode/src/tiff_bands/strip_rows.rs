//! Independent strip starts when reading entire bands would cost too much.
//! Keep the band sampler's limits: at most an eighth of the main rows and
//! a quarter of its encoded bytes, including the last block read per strip.
use super::*;
use miniz_oxide::inflate::{
    core::{decompress, inflate_flags::*, DecompressorOxide},
    TINFLStatus,
};
use weezl::decode::{Configuration, Decoder as Lzw};

pub(super) fn eligible(height: u32, rows: u32, samples: u32, compression: u32) -> bool {
    matches!(compression, 1 | 5 | 8 | 32946) && samples <= height / 8 && samples <= height.div_ceil(rows)
}

pub(super) struct Rows<'a> {
    input: FileCursor<'a>,
    offsets: Vec<u64>,
    counts: Vec<u64>,
    remaining: u64,
    block: Vec<u8>,
    codec: Codec,
    little: bool,
    stride: usize,
    invert: bool,
}

impl<'a> Rows<'a> {
    pub(super) fn new(
        input: FileCursor<'a>,
        dir: &mut Directory,
        dec: &mut BandDecoder<'_>,
        plan: &BandPlan,
        counts: Vec<u64>,
        budget: u128,
        reduction: usize,
    ) -> Result<Self> {
        let width = plan.source.0 as usize;
        let block = if plan.compression == 1 { 0 } else { INPUT_BUFFER };
        // The directory already covers the decoder's tables and one tag conversion.
        // Keep counts while converting offsets. Both tables survive through the last row.
        let charge = checked_sum(&[
            dir.bytes as usize,
            packed_len(counts.len(), size_of::<u64>())?,
            plan.codec_scratch()?,
            block,
            reduction,
            packed_len(width, plan.channels * plan.word_bytes)?,
            if plan.color == ColorType::RGB(8) { 0 } else { packed_len(width, 3)? },
        ])?;
        dir.claim.resize("TIFF strip starts", charge as u64)?;
        let offsets = dec.get_tag_u64_vec(Tag::StripOffsets)?;
        ensure!(
            counts.len() == plan.source.1.div_ceil(plan.chunk.1) as usize && offsets.len() == counts.len(),
            "invalid TIFF strip tables"
        );
        let horizontal = dec.find_tag_unsigned::<u16>(Tag::Predictor)? == Some(2);
        let invert = dec.get_tag_unsigned::<u16>(Tag::PhotometricInterpretation)? == 0;
        let remaining = budget.min(u128::from(input.file.metadata()?.len() / 4)) as u64;
        let codec = match plan.compression {
            1 => Codec::Plain,
            5 => Codec::Lzw(
                Configuration::with_tiff_size_switch(weezl::BitOrder::Msb, 8)
                    .with_yield_on_full_buffer(true)
                    .build(),
            ),
            8 | 32946 => Codec::Deflate(Box::default()),
            _ => unreachable!(),
        };
        Ok(Self {
            input,
            offsets,
            counts,
            remaining,
            block: filled(block, 0)?,
            codec,
            little: dir.little,
            stride: if horizontal { plan.channels } else { 0 },
            invert,
        })
    }

    pub(super) fn read(
        &mut self,
        y: u32,
        height: u32,
        samples: &mut DecodingResult,
        stop: &Stop<'_>,
    ) -> Result<()> {
        // Centre each interval in strip space so even a short last strip
        // cannot cause two output rows to choose the same source strip.
        let i = ((2 * u64::from(y) + 1) * self.counts.len() as u64 / (2 * u64::from(height))) as usize;
        let count = self.counts[i];
        self.input.seek(SeekFrom::Start(self.offsets[i]))?;
        let out = match samples {
            DecodingResult::U8(v) => v.as_mut_slice(),
            DecodingResult::U16(v) => bytemuck::cast_slice_mut(v),
            _ => unreachable!(),
        };
        self.codec.reset();
        // On highly compressed strips, shrink the read granularity with
        // the strip so that read-ahead alone need not exhaust the budget.
        let block = count.div_ceil(8).min(INPUT_BUFFER as u64);
        let mut left = count.min(self.remaining);
        let mut written = 0;
        while written < out.len() {
            check_stop(stop)?;
            let n = block.min(left) as usize;
            ensure!(n != 0, "short TIFF strip or sample budget exhausted");
            let dst = if matches!(self.codec, Codec::Plain) {
                let n = n.min(out.len() - written);
                &mut out[written..written + n]
            } else {
                &mut self.block[..n]
            };
            let len = dst.len();
            self.remaining -= len as u64;
            left -= len as u64;
            self.input.read_exact(dst)?;
            check_stop(stop)?;
            match self.codec {
                Codec::Plain => written += len,
                _ => self.codec.expand(&self.block[..len], out, &mut written)?,
            }
        }
        // tiff 0.9.1 expand_chunk: native words first, horizontal
        // differencing per component second, WhiteIsZero last.
        match samples {
            DecodingResult::U8(v) => self.restore(v, u8::wrapping_add),
            DecodingResult::U16(v) => {
                if self.little != cfg!(target_endian = "little") {
                    for s in &mut *v {
                        *s = s.swap_bytes();
                    }
                }
                self.restore(v, u16::wrapping_add);
            }
            _ => unreachable!(),
        }
        Ok(())
    }

    fn restore<T: Copy + std::ops::Not<Output = T>>(&self, row: &mut [T], add: fn(T, T) -> T) {
        if self.stride != 0 {
            for i in self.stride..row.len() {
                row[i] = add(row[i], row[i - self.stride]);
            }
        }
        if self.invert {
            for v in row {
                *v = !*v;
            }
        }
    }
}

enum Codec {
    Plain,
    Lzw(Lzw),
    Deflate(Box<DecompressorOxide>),
}

impl Codec {
    fn reset(&mut self) {
        match self {
            Self::Plain => (),
            Self::Lzw(dec) => dec.reset(),
            Self::Deflate(dec) => dec.init(),
        }
    }

    fn expand(&mut self, mut input: &[u8], out: &mut [u8], written: &mut usize) -> Result<()> {
        while !input.is_empty() && *written < out.len() {
            let (used, made, done) = match self {
                Self::Plain => unreachable!(),
                Self::Lzw(dec) => {
                    let r = dec.decode_bytes(input, &mut out[*written..]);
                    (r.consumed_in, r.consumed_out, matches!(r.status?, weezl::LzwStatus::Done))
                }
                Self::Deflate(dec) => {
                    // Both Deflate tags carry zlib. The output row itself is
                    // the history window. Never ask for a second row.
                    let flags = TINFL_FLAG_PARSE_ZLIB_HEADER
                        | TINFL_FLAG_HAS_MORE_INPUT
                        | TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF;
                    let (status, used, made) = decompress(dec, input, out, *written, flags);
                    ensure!(
                        matches!(
                            status,
                            TINFLStatus::NeedsMoreInput | TINFLStatus::HasMoreOutput | TINFLStatus::Done
                        ),
                        "bad TIFF Deflate strip"
                    );
                    (used, made, status == TINFLStatus::Done)
                }
            };
            *written += made;
            ensure!((used != 0 || made != 0) && (!done || *written == out.len()), "incomplete TIFF row");
            input = &input[used..];
        }
        Ok(())
    }
}
