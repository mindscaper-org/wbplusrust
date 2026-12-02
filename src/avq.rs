// SPDX-License-Identifier: AGPL-3.0-only

//! TCX algebraic vector quantizer demultiplexing (TS 26.290 §5.6.1).

use std::fmt;

use crate::{
    codebook,
    core::{Bits, Tcx},
    lattice::{DIMENSIONS, Point},
};

const MAX_CODEBOOK: u8 = 36;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    BitBudget,
    Codebook(u8),
    Index { codebook: u8, rank: u16 },
}

impl fmt::Display for Error {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BitBudget => out.write_str("TCX codebooks exceed their packet bit budget"),
            Self::Codebook(number) => write!(out, "invalid TCX codebook number {number}"),
            Self::Index { codebook, rank } => {
                write!(out, "invalid rank {rank} for TCX codebook {codebook}")
            }
        }
    }
}

impl std::error::Error for Error {}

struct Track<'a> {
    bits: Bits<'a>,
    unary_cursor: usize,
    local_nibbles: usize,
    next_index: usize,
}

impl Track<'_> {
    fn read_tail(&mut self) -> Option<bool> {
        self.unary_cursor = self.unary_cursor.checked_sub(1)?;
        self.bit(self.unary_cursor).map(|bit| bit != 0)
    }

    fn bit(&self, position: usize) -> Option<u16> {
        let word_start = position / 4 * 4;
        let width = self.bits.len().checked_sub(word_start)?.min(4);
        let word = self.bits.read(word_start, width)?;
        Some((word >> (position % 4)) & 1)
    }

    fn fractional_tail(&self) -> impl Iterator<Item = u16> + '_ {
        (self.unary_cursor / 4 * 4..self.unary_cursor).filter_map(|index| self.bit(index))
    }

    fn take_local(&mut self) -> Option<u16> {
        if self.next_index == self.local_nibbles {
            return None;
        }
        let offset = self.next_index * 4;
        self.next_index += 1;
        self.bits.read(offset, 4)
    }

    fn spill(&self) -> impl Iterator<Item = u16> + '_ {
        (self.local_nibbles..self.unary_cursor / 4).map(|index| {
            self.bits
                .read(index * 4, 4)
                .expect("overflow range ends before unary data")
        })
    }
}

/// Reconstructs every quantized eight-coefficient vector in frequency order.
pub fn decode(block: &Tcx<'_>) -> Result<Vec<Point>, Error> {
    let mut tracks: Vec<_> = block
        .vectors()
        .map(|bits| Track {
            bits,
            unary_cursor: bits.len(),
            local_nibbles: 0,
            next_index: 0,
        })
        .collect();
    let count = block.length.transform_samples() / DIMENSIONS;
    let packets = tracks.len();
    let mut numbers = vec![0; count];
    let mut budget = tracks.iter().map(|track| track.bits.len()).sum::<usize>();
    let mut nibble_counts = vec![0; packets];
    for (split, number) in numbers.iter_mut().enumerate() {
        let track = split % packets;
        *number = read_codebook(&mut tracks[track], &mut budget)?;
        nibble_counts[track] += usize::from(*number);
    }
    for (track, words) in tracks.iter_mut().zip(nibble_counts) {
        track.local_nibbles = (track.unary_cursor / 4).min(words);
    }
    let mut overflow: Vec<_> = tracks.iter().flat_map(Track::spill).collect();
    // Whole nibbles are distributed first. Any final bits are combined from
    // the fractional room between each track's index and unary sections.
    let tail: Vec<_> = tracks.iter().flat_map(Track::fractional_tail).collect();
    overflow.extend(tail.chunks_exact(4).map(|bits| {
        bits.iter()
            .enumerate()
            .fold(0, |word, (index, &bit)| word | (bit << index))
    }));
    let mut spill = overflow.into_iter();
    let mut result = vec![[0; DIMENSIONS]; count];
    for (packet, track) in tracks.iter_mut().enumerate() {
        for (split, &number) in numbers.iter().enumerate().skip(packet).step_by(packets) {
            let mut field = || {
                track
                    .take_local()
                    .or_else(|| spill.next())
                    .ok_or(Error::BitBudget)
            };
            result[split] = decode_point(number, &mut field)?;
        }
    }
    Ok(result)
}

fn read_codebook(track: &mut Track<'_>, budget: &mut usize) -> Result<u8, Error> {
    let mut number = 0;
    // When the remaining budget equals the index size, the unary stop bit
    // is implicit. Each leading one reserves a four-bit block of index data.
    while *budget > 4 * usize::from(number) {
        *budget -= 1;
        if !track.read_tail().ok_or(Error::BitBudget)? {
            break;
        }
        number = if number == 0 { 2 } else { number + 1 };
        if number > MAX_CODEBOOK {
            return Err(Error::Codebook(number));
        }
    }
    *budget = budget
        .checked_sub(4 * usize::from(number))
        .ok_or(Error::BitBudget)?;
    Ok(number)
}

fn decode_point(
    number: u8,
    field: &mut impl FnMut() -> Result<u16, Error>,
) -> Result<Point, Error> {
    let base_width = number.min(4 - number % 2);
    let mut rank = 0;
    for word in 0..base_width {
        rank |= field()? << (4 * word);
    }
    let mut coordinates = [0; DIMENSIONS];
    for plane in 0..(number - base_width) / 2 {
        for group in coordinates.chunks_exact_mut(4) {
            let nibble = field()?;
            for (index, coordinate) in group.iter_mut().enumerate() {
                *coordinate |= ((nibble >> (3 - index)) & 1) << plane;
            }
        }
    }
    codebook::decode(number, rank, coordinates).ok_or(Error::Index {
        codebook: number,
        rank,
    })
}
