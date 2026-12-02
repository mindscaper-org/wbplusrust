// SPDX-License-Identifier: AGPL-3.0-only

//! Low-band spectral dequantization (TS 26.290 §5.3.2 and TS 26.190 §5.2.5).

use std::f64::consts::PI;

use crate::isf_tables::{
    DICO1_ISF, DICO2_ISF, DICO21_ISF, DICO22_ISF, DICO23_ISF, DICO24_ISF, DICO25_ISF, ISF_INIT,
    MEAN_ISF,
};

const ORDER: usize = 16;
const SCALE: f64 = 16384.0;
const GAP: f64 = 128.0;

#[derive(Clone, Default)]
pub struct IsfDecoder {
    previous_residual: [i32; ORDER],
}

impl IsfDecoder {
    pub fn initial_isp() -> [f64; ORDER] {
        to_isp(ISF_INIT.map(f64::from))
    }

    pub fn decode(&mut self, indices: [u8; 7]) -> Option<[f64; ORDER]> {
        let [a, b, c, d, e, f, g] = indices.map(usize::from);
        let mut residual = [0; ORDER];
        add(&mut residual[..9], &DICO1_ISF, a)?;
        add(&mut residual[9..], &DICO2_ISF, b)?;
        add(&mut residual[..3], &DICO21_ISF, c)?;
        add(&mut residual[3..6], &DICO22_ISF, d)?;
        add(&mut residual[6..9], &DICO23_ISF, e)?;
        add(&mut residual[9..12], &DICO24_ISF, f)?;
        add(&mut residual[12..], &DICO25_ISF, g)?;
        let mut frequencies = std::array::from_fn(|i| {
            f64::from(residual[i])
                + f64::from(MEAN_ISF[i])
                + f64::from(self.previous_residual[i]) / 3.0
        });
        self.previous_residual = residual;
        let mut maximum = SCALE - GAP;
        for frequency in frequencies[..ORDER - 1].iter_mut().rev() {
            *frequency = frequency.min(maximum);
            maximum = *frequency - GAP;
        }
        let mut minimum = GAP;
        for frequency in &mut frequencies[..ORDER - 1] {
            *frequency = frequency.max(minimum);
            minimum = *frequency + GAP;
        }
        frequencies[ORDER - 1] = frequencies[ORDER - 1].clamp(0.5, (SCALE - 1.0) / 2.0);
        Some(to_isp(frequencies))
    }
}

fn add(output: &mut [i32], table: &[i16], index: usize) -> Option<()> {
    let length = output.len();
    let offset = index * length;
    for (sample, &value) in output.iter_mut().zip(table.get(offset..offset + length)?) {
        *sample += i32::from(value);
    }
    Some(())
}

fn to_isp(mut frequencies: [f64; ORDER]) -> [f64; ORDER] {
    frequencies[ORDER - 1] *= 2.0;
    frequencies.map(|frequency| (PI * frequency / SCALE).cos())
}
