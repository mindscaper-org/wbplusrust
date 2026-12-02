// SPDX-License-Identifier: AGPL-3.0-only

//! ACELP innovation pulses, from TS 26.290 §5.3.4.5 and TS 26.190 §5.8.2.

use crate::{core::Bits, synthesis::SUBFRAME_SAMPLES};

/// Reconstructs the unshaped innovation for all eight AMR-WB+ core rates.
/// Successive pulses at the same position add in the output.
pub fn decode(bits: Bits<'_>) -> Option<[i8; SUBFRAME_SAMPLES]> {
    let (pulses, high_widths, low_widths) = match bits.len() {
        20 => ([1; 4], [5; 4], [0; 4]),
        28 => ([2, 1, 2, 1], [9, 5, 9, 5], [0; 4]),
        36 => ([2; 4], [9; 4], [0; 4]),
        44 => ([3, 3, 2, 2], [13, 13, 9, 9], [0; 4]),
        52 => ([3; 4], [13; 4], [0; 4]),
        64 => ([4; 4], [2; 4], [14; 4]),
        72 => ([5, 5, 4, 4], [10, 10, 2, 2], [10, 10, 14, 14]),
        88 => ([6; 4], [11; 4], [11; 4]),
        _ => return None,
    };
    let mut excitation = [0; SUBFRAME_SAMPLES];
    let mut high_offset = 0;
    let mut low_offset: usize = high_widths.iter().sum();
    for (track, count) in pulses.into_iter().enumerate() {
        let hi = u32::from(bits.read(high_offset, high_widths[track])?);
        let lo = u32::from(bits.read(low_offset, low_widths[track])?);
        let index = (hi << low_widths[track]) | lo;
        let mut add = |position, negative| {
            excitation[4 * position + track] += if negative { -1 } else { 1 };
        };
        PulseField {
            index,
            width: 4,
            start: 0,
        }
        .decode(count, &mut add);
        high_offset += high_widths[track];
        low_offset += low_widths[track];
    }
    Some(excitation)
}

#[derive(Clone, Copy)]
struct PulseField {
    index: u32,
    width: usize,
    start: usize,
}

impl PulseField {
    fn decode(self, count: u8, add: &mut impl FnMut(usize, bool)) {
        let w = self.width;
        let low = |bits| self.index & ((1u32 << bits) - 1);
        let high = |bits| Self {
            index: self.index >> bits,
            ..self
        };
        match count {
            1 => add(self.start + low(w) as usize, (self.index >> w) & 1 != 0),
            2 => {
                let a = ((self.index >> w) & ((1 << w) - 1)) as usize;
                let b = low(w) as usize;
                let sign = (self.index >> (2 * w)) & 1 != 0;
                add(self.start + a, sign);
                add(self.start + b, sign ^ (a > b));
            }
            3 => {
                let pair_bits = 2 * w - 1;
                self.half(pair_bits, low(pair_bits)).decode(2, add);
                high(pair_bits + 1).decode(1, add);
            }
            4 => {
                let case = (self.index >> (4 * w - 2)) & 3;
                if case == 0 {
                    let special_width = 4 * w - 3;
                    let half = self.half(special_width, low(special_width));
                    let pair_bits = 2 * w - 3;
                    half.half(pair_bits, low(pair_bits)).decode(2, add);
                    Self {
                        index: low(special_width) >> (pair_bits + 1),
                        ..half
                    }
                    .decode(2, add);
                } else {
                    self.partition(case as u8, 4 - case as u8, add);
                }
            }
            5 => {
                let pair_bits = 2 * w + 1;
                self.half(5 * w - 1, self.index >> pair_bits).decode(3, add);
                self.decode(2, add);
            }
            6 => match (self.index >> (6 * w - 4)) & 3 {
                0 => {
                    self.half(6 * w - 5, self.index >> w).decode(5, add);
                    self.half(6 * w - 5, self.index).decode(1, add);
                }
                1 => {
                    self.half(6 * w - 5, self.index >> w).decode(5, add);
                    self.other_half(6 * w - 5, self.index).decode(1, add);
                }
                2 => {
                    self.half(6 * w - 5, self.index >> (2 * w - 1))
                        .decode(4, add);
                    self.other_half(6 * w - 5, self.index).decode(2, add);
                }
                _ => self.partition(3, 3, add),
            },
            _ => unreachable!("invalid pulse count"),
        }
    }

    fn half(self, selector: usize, index: u32) -> Self {
        self.side((self.index >> selector) & 1, index)
    }

    fn other_half(self, selector: usize, index: u32) -> Self {
        self.side(1 - ((self.index >> selector) & 1), index)
    }

    fn side(self, half: u32, index: u32) -> Self {
        let width = self.width - 1;
        Self {
            index,
            width,
            start: self.start + ((half as usize) << width),
        }
    }

    fn partition(self, lower_count: u8, upper_count: u8, add: &mut impl FnMut(usize, bool)) {
        let upper_bits = usize::from(upper_count) * (self.width - 1) + 1;
        self.side(0, self.index >> upper_bits)
            .decode(lower_count, add);
        self.side(1, self.index).decode(upper_count, add);
    }
}
