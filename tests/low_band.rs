// SPDX-License-Identifier: AGPL-3.0-only

use wbplusrust::{
    bitstream::{Layout, UnitReader},
    low_band::{self, Decoder},
};

fn unit(clock: u8, tcx: bool) -> Vec<u8> {
    let mut storage = vec![16, clock];
    let mut packet = [0; 26];
    if tcx {
        packet[0] = 0x40;
    } else {
        packet[6] = 0xc0;
    }
    for _ in 0..4 {
        storage.extend(packet);
    }
    storage
}

#[test]
fn decodes_core_samples_and_continues_across_modes() {
    let mut decoder = Decoder::default();
    for tcx in [false, true, false] {
        let bytes = unit(8, tcx);
        let frame = UnitReader::new(bytes.as_slice(), Layout::Storage)
            .read_unit()
            .unwrap()
            .unwrap();
        let pcm = decoder.decode(&frame).unwrap();
        assert_eq!(pcm.len(), 1024);
        assert!(pcm.iter().all(|sample| sample.is_finite()));
        assert!(pcm.iter().any(|sample| sample.abs() > 0.00001));
    }
}

#[test]
fn decodes_core_samples_at_each_internal_clock() {
    let rates = [
        6400, 7200, 8000, 8533, 9600, 10667, 12000, 12800, 14400, 16000, 17067, 18000, 19200,
    ];
    for (index, rate) in (1..=13).zip(rates) {
        let bytes = unit(index, false);
        let frame = UnitReader::new(bytes.as_slice(), Layout::Storage)
            .read_unit()
            .unwrap()
            .unwrap();
        assert_eq!(low_band::sample_rate(&frame), rate);
        let pcm = Decoder::default().decode(&frame).unwrap();
        assert_eq!(pcm.len(), 1024);
        assert!(pcm.iter().all(|sample| sample.is_finite()));
        assert!(pcm.iter().any(|sample| sample.abs() > 0.00001));
    }
}
