// SPDX-License-Identifier: AGPL-3.0-only

use std::collections::HashSet;
use wbplusrust::{codebook::decode, lattice::contains};

#[test]
fn unpacks_ranked_signed_permutations() {
    for (book, rank, expected) in [
        (0, 0, [0; 8]),
        (2, 1, [1, 1, 1, 1, 1, 1, -1, -1]),
        (2, 239, [0, 0, 0, 0, 0, 0, -2, -2]),
        (3, 1376, [3, 1, 1, 1, 1, 1, 1, -1]),
        (4, 1792, [3, 3, 1, 1, 1, 1, 1, 1]),
        (4, 65519, [0, 0, 0, 0, 0, 0, 0, -16]),
    ] {
        assert_eq!(decode(book, rank, [0; 8]), Some(expected));
    }
}

#[test]
fn generates_every_valid_rank_without_collisions() {
    for (book, size) in [(2, 256), (3, 4096), (4, 65520)] {
        let mut points = HashSet::with_capacity(size);
        for rank in 0..size {
            let point = decode(book, rank as u16, [0; 8]).unwrap();
            assert!(contains(&point));
            assert!(points.insert(point));
        }
    }
    assert!(decode(2, 256, [0; 8]).is_none());
    assert!(decode(4, 65520, [0; 8]).is_none());
}
