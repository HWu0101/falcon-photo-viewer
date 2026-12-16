use super::{decode_initial_ac, FrameInfo, ScanInfo, MAX_COMPONENTS};
use crate::error::{Error, Result};
use crate::huffman::{HuffmanDecoder, HuffmanTable};
use alloc::vec::Vec;
use std::io::Read;

/// One bit per AC position suffices to locate the correction bits in later scans.
/// DC values live in the decoder's coefficient buffer, one per block.
pub(super) struct Compact {
    significant: Vec<Vec<u64>>,
    previous_low: [[u8; 64]; MAX_COMPONENTS],
}

impl Compact {
    pub(super) fn new() -> Self {
        Self { significant: Vec::new(), previous_low: [[u8::MAX; 64]; MAX_COMPONENTS] }
    }

    // Match the ordinary reader's allocation point: a frame header without a scan
    // does not justify allocating a coefficient plane.
    pub(super) fn allocate_blocks(&mut self, frame: &FrameInfo) -> Result<()> {
        self.significant = frame.components.iter().map(|component| {
            let blocks = crate::allocation::product(component.block_size.width.into(), component.block_size.height.into())?;
            crate::allocation::filled(blocks, 0, "compact mask")
        }).collect::<Result<_>>()?;
        Ok(())
    }

    // Establish that AC can never overflow or become zero as its lower bits arrive.
    // The full decoder decides the outcome for unusual but readable scan scripts.
    pub(super) fn check_scan(&mut self, scan: &ScanInfo, ac: Option<&HuffmanTable>) -> Result<()> {
        let high = scan.successive_approximation_high;
        let low = scan.successive_approximation_low;
        let previous = if high == 0 { u8::MAX } else { high };
        for &plane in &scan.component_indices {
            for index in scan.spectral_selection.clone() {
                let last = &mut self.previous_low[plane][usize::from(index)];
                if *last != previous {
                    return Err(retry());
                }
                *last = low;
            }
        }
        if scan.spectral_selection.start != 0 && high == 0 && !ac.unwrap().magnitudes_fit(low) {
            return Err(retry());
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn ac_block<R: Read>(
        &mut self,
        reader: &mut R,
        bits: &mut HuffmanDecoder,
        table: &HuffmanTable,
        scan: &ScanInfo,
        eob_run: &mut u16,
        plane: usize,
        block: usize,
    ) -> Result<()> {
        let occupied = &mut self.significant[plane][block];
        let band = scan.spectral_selection.clone();
        if scan.successive_approximation_high == 0 {
            return decode_initial_ac(reader, bits, table, band, eob_run, |index, _| {
                *occupied |= 1 << index
            });
        }

        let mut remaining = (u64::MAX << band.start) & (u64::MAX >> (64 - band.end));
        if *eob_run > 0 {
            *eob_run -= 1;
            return bits.skip_corrections(reader, (*occupied & remaining).count_ones() as u8);
        }

        while remaining != 0 {
            let symbol = bits.decode(reader, table)?;
            let run = symbol >> 4;
            let size = symbol & 15;
            match size {
                0 if run != 15 => {
                    *eob_run = (1 << run) - 1;
                    if run != 0 {
                        *eob_run += bits.get_bits(reader, run)?;
                    }
                    return bits
                        .skip_corrections(reader, (*occupied & remaining).count_ones() as u8);
                }
                1 => {
                    bits.get_bits(reader, 1)?;
                } // Sign of a newly significant coefficient.
                0 => {} // ZRL consumes sixteen zero positions.
                _ => return Err(retry()),
            }
            // Locate the (run+1)th zero. Only the previously significant positions
            // before it carry correction bits. Beyond the band is an unusual run.
            let mut zeros = remaining & !*occupied;
            for _ in 0..run {
                zeros &= zeros.wrapping_sub(1);
            }
            if zeros == 0 {
                return Err(retry());
            }
            let next = zeros & zeros.wrapping_neg();
            let consumed = (next - 1) | next;
            bits.skip_corrections(
                reader,
                (*occupied & remaining & consumed).count_ones() as u8,
            )?;
            if size == 1 {
                *occupied |= next;
            }
            remaining &= !consumed;
        }
        Ok(())
    }
}

fn retry() -> Error {
    Error::Format("progressive thumbnail requires ordinary coefficient decoding".into())
}
