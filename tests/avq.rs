// SPDX-License-Identifier: AGPL-3.0-only

use wbplusrust::{
    avq,
    bitstream::{Layout, UnitReader},
    core::{self, Block},
};

fn spectrum(
    fields: &[(&str, usize, usize)],
    mode: u8,
    frame_type: u8,
    packet_size: usize,
) -> Vec<[i32; 8]> {
    let mut storage = vec![0; 2 + 4 * packet_size];
    storage[..2].copy_from_slice(&[frame_type, 8]);
    for (packet, &(hex, start, length)) in fields.iter().enumerate() {
        let payload = &mut storage[2 + packet * packet_size..];
        payload[0] = mode << 6;
        let mut offset = start;
        for (index, digit) in hex.chars().enumerate() {
            let end = (length - 4 * index).min(4);
            let nibble = digit.to_digit(16).unwrap() as u8;
            for bit in (0..end).rev() {
                payload[offset / 8] |= ((nibble >> bit) & 1) << (7 - offset % 8);
                offset += 1;
            }
        }
        assert_eq!(offset, start + length);
    }
    let unit = UnitReader::new(storage.as_slice(), Layout::Storage)
        .read_unit()
        .unwrap()
        .unwrap();
    let blocks = core::parse(&unit).unwrap().unwrap();
    let Block::Tcx(first) = &blocks[0] else {
        panic!("expected a TCX block")
    };
    avq::decode(first).unwrap()
}

fn assert_spectrum(fields: &[(&str, usize, usize)], mode: u8, expected: &[[i32; 8]]) {
    let decoded = spectrum(fields, mode, 16, 26);
    assert_eq!(&decoded[..expected.len()], expected);
    assert!(
        decoded[expected.len()..]
            .iter()
            .all(|point| *point == [0; 8])
    );
}

#[test]
fn decodes_the_base_and_extension_indices_of_tcx256() {
    assert_spectrum(
        &[("29c06dd27b0774872829000000008dfbb3", 58, 134)],
        1,
        &[
            [-3, 1, -1, 3, -1, 1, -1, 1],
            [-1, -1, -1, 1, 1, -3, 3, -3],
            [3, -1, 27, -5, -11, 3, -5, 1],
            [-3, 1, -1, -1, -1, -1, -1, -1],
        ],
    );
}

#[test]
fn reads_the_overflow_nibbles_of_a_split_tcx_block() {
    assert_spectrum(
        &[
            ("832898250ccf3b4ae4a3282c82000000008dffbfd", 28, 164),
            ("4310c4805259808fd87c6de0000000000ffefb3", 38, 154),
        ],
        2,
        &[
            [0, 0, 2, 0, 2, 0, 2, -2],
            [2, -2, 2, 0, 2, 0, 2, -2],
            [1, -3, -1, -3, 1, -5, 5, -11],
            [4, -8, 2, -8, 6, 2, 20, 18],
            [10, 8, 22, 18, 76, 70, -68, -64],
            [-27, -19, -15, -7, -7, -1, -1, 1],
            [2, 0, 2, -2, 0, -2, 0, 0],
        ],
    );
}

#[test]
fn rejoins_four_tracks_without_changing_frequency_order() {
    assert_spectrum(
        &[
            ("5f95000147e00078d3496cbd800000000007fffe77", 25, 167),
            ("71708aa1703c2d5610f1f7fa29e4000000004fffbffe3", 14, 178),
            ("7170aa0051bf5d7c131614070eae0000000000e7ffd7", 17, 175),
            ("0051d07170ee409cd7131146a0000000000008fdffd7", 17, 175),
        ],
        3,
        &[
            [3, -1, 3, -1, 3, 1, 3, 1],
            [2, 2, 2, 2, 4, 2, 4, 2],
            [4, 2, 4, 2, 4, 2, 4, 2],
            [4, 2, 4, 2, 4, 4, 4, 4],
            [4, 4, 4, 6, 4, 6, 4, 8],
            [6, 10, 8, 12, 8, 16, 10, 18],
            [9, 15, 13, 17, 17, 17, 21, 19],
            [18, 14, 26, 16, 34, 18, 42, 24],
            [34, 20, 40, 28, 48, 38, 58, 54],
            [35, 39, -177, -231, -7, -7, 1, 3],
            [1, 7, 3, 9, 1, 9, 1, 9],
            [0, 8, 0, 6, 0, 6, 0, 4],
            [1, 3, 1, 3, 1, 1, 1, 1],
            [1; 8],
        ],
    );
}

#[test]
fn combines_fractional_overflow_after_the_whole_nibbles() {
    let points = spectrum(
        &[
            (
                "7f79396712e25d844b07b857af087c2904f0aa717de4386cc7763c4e4140f70000000aebffdffffdffbff",
                28,
                340,
            ),
            (
                "bf419a612b88a0cf90db9c132442b85db0ec8e10521dcece41bb50f7f77f00000000aefefffefffeff3",
                38,
                330,
            ),
        ],
        2,
        21,
        48,
    );
    assert_eq!(&points[10..13], &[[-1; 8]; 3]);
    assert!(points[13..].iter().all(|point| *point == [0; 8]));
}
