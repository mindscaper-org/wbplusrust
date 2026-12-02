// SPDX-License-Identifier: AGPL-3.0-only

//! TCX algebraic codebooks from TS 26.290 §5.3.5.7 and §6.1.2.

use std::{collections::BTreeSet, sync::OnceLock};

use crate::lattice::{DIMENSIONS, Point, contains, nearest};

// Absolute leaders from Stéphane Ragot’s 2003 thesis, Table 4.3.
// Q2 is the first 256 points of Q3. Q4 is disjoint.
const Q3: [Point; 9] = [
    [1; 8],
    [2, 2, 0, 0, 0, 0, 0, 0],
    [4, 0, 0, 0, 0, 0, 0, 0],
    [2, 2, 2, 2, 0, 0, 0, 0],
    [3, 1, 1, 1, 1, 1, 1, 1],
    [4, 2, 2, 0, 0, 0, 0, 0],
    [4, 4, 0, 0, 0, 0, 0, 0],
    [6, 2, 0, 0, 0, 0, 0, 0],
    [8, 0, 0, 0, 0, 0, 0, 0],
];
const Q4: [Point; 27] = [
    [2, 2, 2, 2, 2, 2, 0, 0],
    [3, 3, 1, 1, 1, 1, 1, 1],
    [2; 8],
    [3, 3, 3, 1, 1, 1, 1, 1],
    [4, 2, 2, 2, 2, 0, 0, 0],
    [5, 1, 1, 1, 1, 1, 1, 1],
    [3, 3, 3, 3, 1, 1, 1, 1],
    [4, 2, 2, 2, 2, 2, 2, 0],
    [4, 4, 2, 2, 0, 0, 0, 0],
    [5, 3, 1, 1, 1, 1, 1, 1],
    [4, 4, 4, 0, 0, 0, 0, 0],
    [6, 2, 2, 2, 0, 0, 0, 0],
    [6, 4, 2, 0, 0, 0, 0, 0],
    [7, 1, 1, 1, 1, 1, 1, 1],
    [6, 6, 0, 0, 0, 0, 0, 0],
    [8, 2, 2, 0, 0, 0, 0, 0],
    [8, 4, 0, 0, 0, 0, 0, 0],
    [9, 1, 1, 1, 1, 1, 1, 1],
    [10, 2, 0, 0, 0, 0, 0, 0],
    [8, 8, 0, 0, 0, 0, 0, 0],
    [10, 6, 0, 0, 0, 0, 0, 0],
    [12, 0, 0, 0, 0, 0, 0, 0],
    [12, 4, 0, 0, 0, 0, 0, 0],
    [10, 10, 0, 0, 0, 0, 0, 0],
    [14, 2, 0, 0, 0, 0, 0, 0],
    [12, 8, 0, 0, 0, 0, 0, 0],
    [16, 0, 0, 0, 0, 0, 0, 0],
];
const FACTORIAL: [u32; DIMENSIONS + 1] = [1, 1, 2, 6, 24, 120, 720, 5040, 40320];
static Q3_SIGNED: OnceLock<Vec<Leader>> = OnceLock::new();
static Q4_SIGNED: OnceLock<Vec<Leader>> = OnceLock::new();

struct Leader {
    start: u16,
    values: Point,
    counts: [u8; DIMENSIONS],
}

/// Maps a transmitted codebook number and index components to a lattice point.
/// The eight Voronoi coordinates are zero for the base codebooks.
pub fn decode(book: u8, rank: u16, coordinates: [u16; DIMENSIONS]) -> Option<Point> {
    let (base, order) = match book {
        0 | 2..=4 => (book, 0),
        5..=36 => {
            let order = (book - 3) / 2;
            (book - 2 * order, order)
        }
        _ => return None,
    };
    let point = match (base, rank) {
        (0, 0) => [0; DIMENSIONS],
        (2, 0..256) | (3, 0..4096) => unrank(Q3_SIGNED.get_or_init(|| signed_leaders(&Q3)), rank),
        (4, 0..65520) => unrank(Q4_SIGNED.get_or_init(|| signed_leaders(&Q4)), rank),
        _ => return None,
    };
    if order == 0 {
        return Some(point);
    }
    let scale = 1 << order;
    let k = coordinates.map(i32::from);
    if k.iter().any(|&value| value >= scale) {
        return None;
    }
    // Coordinates in the RE8 generator basis. Move the Voronoi cell origin
    // off the lattice by (2, 0, ..., 0) before finding the nearest point.
    let mut y = k.map(|_| k[7]);
    y[0] += 4 * k[0];
    for (index, &coordinate) in k.iter().enumerate().take(7).skip(1) {
        y[index] += 2 * coordinate;
        y[0] += 2 * coordinate;
    }
    let mut cell = y;
    cell[0] -= 2;
    let center = nearest(cell.map(|value| value as f32 / scale as f32))?;
    Some(std::array::from_fn(|i| {
        scale * (point[i] - center[i]) + y[i]
    }))
}

fn signed_leaders(absolute: &[Point]) -> Vec<Leader> {
    let mut leaders = Vec::new();
    let mut offset = 0;
    for &magnitudes in absolute {
        let mut signed = BTreeSet::new();
        for signs in 0..(1 << DIMENSIONS) {
            let mut point: Point = std::array::from_fn(|index| {
                if signs & (1 << index) == 0 {
                    magnitudes[index]
                } else {
                    -magnitudes[index]
                }
            });
            if contains(&point) {
                point.sort_unstable_by(|a, b| b.cmp(a));
                signed.insert(point);
            }
        }
        for mut point in signed.into_iter().rev() {
            // Rank symbols by the order of the signed absolute-leader entries.
            point.sort_unstable_by_key(|&value| {
                (std::cmp::Reverse(value.abs()), std::cmp::Reverse(value))
            });
            let mut values = [0; DIMENSIONS];
            let mut counts = [0; DIMENSIONS];
            let mut slot = 0;
            values[0] = point[0];
            for value in point {
                if value != values[slot] {
                    slot += 1;
                    values[slot] = value;
                }
                counts[slot] += 1;
            }
            leaders.push(Leader {
                start: offset as u16,
                values,
                counts,
            });
            offset += permutations(&counts, DIMENSIONS);
        }
    }
    leaders
}

fn permutations(counts: &[u8; DIMENSIONS], remaining: usize) -> u32 {
    let denominator: u32 = counts
        .iter()
        .map(|&count| FACTORIAL[usize::from(count)])
        .product();
    FACTORIAL[remaining] / denominator
}

fn unrank(leaders: &[Leader], rank: u16) -> Point {
    let leader = &leaders[leaders.partition_point(|leader| leader.start <= rank) - 1];
    let mut rank = u32::from(rank - leader.start);
    let mut counts = leader.counts;
    let mut result = [0; DIMENSIONS];
    for (position, output) in result.iter_mut().enumerate() {
        for (index, &value) in leader.values.iter().enumerate() {
            if counts[index] == 0 {
                continue;
            }
            counts[index] -= 1;
            let permutations = permutations(&counts, DIMENSIONS - position - 1);
            if rank < permutations {
                *output = value;
                break;
            }
            rank -= permutations;
            counts[index] += 1;
        }
    }
    result
}
