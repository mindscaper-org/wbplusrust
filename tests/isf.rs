// SPDX-License-Identifier: AGPL-3.0-only

use wbplusrust::{isf::IsfDecoder, synthesis::Predictor};

#[test]
fn decodes_and_interpolates_the_shared_amr_wb_spectral_codebooks() {
    let mut decoder = IsfDecoder::default();
    let first = decoder.decode([0; 7]).unwrap();
    let repeated = decoder.decode([0; 7]).unwrap();
    assert_ne!(first, repeated);
    assert_eq!(first, IsfDecoder::default().decode([0; 7]).unwrap());
    Predictor::from_isp(first).unwrap();
    Predictor::from_isp(repeated).unwrap();
}

#[test]
fn validates_split_indices_without_advancing_predictor_memory() {
    let mut decoder = IsfDecoder::default();
    assert!(decoder.decode([0, 0, 64, 0, 0, 0, 0]).is_none());
    let last = [255, 255, 63, 127, 127, 31, 31];
    assert_eq!(decoder.decode(last), IsfDecoder::default().decode(last));
    Predictor::from_isp(decoder.decode(last).unwrap()).unwrap();
}
