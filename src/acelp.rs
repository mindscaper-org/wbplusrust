// SPDX-License-Identifier: AGPL-3.0-only

//! Low-band adaptive and fixed excitation (TS 26.290 §5.3.4 and TS 26.190 §6.1).

use crate::{
    acelp_tables::{INTER4_2, T_QUA_GAIN7B},
    core::Subframe,
    innovation,
    synthesis::SUBFRAME_SAMPLES,
};

// The nominal 12.8 kHz core uses pitch delays from 34 through 231 samples.
const MIN_PITCH: usize = 34;
const MAX_PITCH: usize = 231;
const HALF_SAMPLE_PITCH: usize = 128;
const INTEGER_PITCH: usize = 160;
const FIR_LENGTH: usize = 32;
const HISTORY: usize = MAX_PITCH + 6 * (MIN_PITCH / 2) + FIR_LENGTH;

#[derive(Clone, Copy)]
pub(crate) struct PitchRange {
    minimum: usize,
    half_sample: usize,
    maximum: usize,
}

impl PitchRange {
    pub(crate) fn at_clock((numerator, denominator): (u32, u32)) -> Self {
        let minimum =
            (MIN_PITCH * numerator as usize + denominator as usize / 2) / denominator as usize;
        // Moving the quarter- and half-sample boundaries in opposite directions
        // lets the original nine-bit index address the wider range of lags.
        let half_sample = HALF_SAMPLE_PITCH + MIN_PITCH - minimum;
        let maximum = MAX_PITCH - 6 * MIN_PITCH + 6 * minimum;
        Self {
            minimum,
            half_sample,
            maximum,
        }
    }
}

#[derive(Clone)]
pub(crate) struct Excitation {
    history: [f64; HISTORY],
    previous_pitch: usize,
    tilt: f64,
}

impl Default for Excitation {
    fn default() -> Self {
        Self {
            history: [0.0; HISTORY],
            previous_pitch: MIN_PITCH,
            tilt: 0.0,
        }
    }
}

impl Excitation {
    pub(crate) fn update(&mut self, values: &[f64; SUBFRAME_SAMPLES]) {
        self.history.copy_within(SUBFRAME_SAMPLES.., 0);
        self.history[HISTORY - SUBFRAME_SAMPLES..].copy_from_slice(values);
    }

    pub(crate) fn decode(
        &mut self,
        subframe: &Subframe<'_>,
        energy: u8,
        absolute_pitch: bool,
        range: PitchRange,
    ) -> Option<[f64; SUBFRAME_SAMPLES]> {
        let pitch = self.pitch(subframe.pitch_index, absolute_pitch, range);
        let adaptive = self.adaptive(pitch, subframe.pitch_filter);
        let mut fixed = innovation::decode(subframe.innovation)?.map(f64::from);
        for i in (1..fixed.len()).rev() {
            fixed[i] -= self.tilt * fixed[i - 1];
        }
        let delay = (pitch + 2) / 4;
        for i in delay..fixed.len() {
            fixed[i] += 0.85 * fixed[i - delay];
        }
        let power = mean_power(&fixed).max(1e-12);
        let mean_db = 18.0 + 12.0 * f64::from(energy);
        let correction = 10.0_f64.powf(mean_db / 20.0) / power.sqrt();
        let gains = &T_QUA_GAIN7B[usize::from(subframe.gain_index) * 2..];
        let pitch_gain = f64::from(gains[0]) / 16384.0;
        let fixed_gain = f64::from(gains[1]) / 2048.0 * correction;
        let result = std::array::from_fn(|i| adaptive[i] * pitch_gain + fixed[i] * fixed_gain);
        let harmonic = mean_power(&adaptive) * pitch_gain * pitch_gain;
        let innovation = power * fixed_gain * fixed_gain;
        self.tilt = 0.25 + 0.25 * (harmonic - innovation) / (harmonic + innovation);
        self.update(&result);
        Some(result)
    }

    fn pitch(&mut self, index: u16, absolute: bool, range: PitchRange) -> usize {
        let index = usize::from(index);
        let pitch = if absolute {
            let half_sample_start = (range.half_sample - range.minimum) * 4;
            let integer_start = half_sample_start + (INTEGER_PITCH - range.half_sample) * 2;
            if index < half_sample_start {
                range.minimum * 4 + index
            } else if index < integer_start {
                range.half_sample * 4 + (index - half_sample_start) * 2
            } else {
                INTEGER_PITCH * 4 + (index - integer_start) * 4
            }
        } else {
            let start = self
                .previous_pitch
                .saturating_sub(8)
                .clamp(range.minimum, range.maximum - 15);
            4 * start + index
        };
        self.previous_pitch = (pitch + 2) / 4;
        pitch
    }

    fn adaptive(&self, pitch: usize, bypass_filter: bool) -> [f64; SUBFRAME_SAMPLES] {
        let mut buffer = [0.0; HISTORY + SUBFRAME_SAMPLES + 1];
        buffer[..HISTORY].copy_from_slice(&self.history);
        let phase = pitch % 4;
        let start = HISTORY - pitch.div_ceil(4) - (FIR_LENGTH / 2 - 1);
        let row = (phase + 3) % 4 * FIR_LENGTH;
        let coefficients = &INTER4_2[row..row + FIR_LENGTH];
        for offset in 0..=SUBFRAME_SAMPLES {
            let window = &buffer[start + offset..start + offset + FIR_LENGTH];
            buffer[HISTORY + offset] = window
                .iter()
                .zip(coefficients)
                .map(|(sample, &coef)| sample * f64::from(coef))
                .sum::<f64>()
                / 16384.0;
        }
        std::array::from_fn(|offset| {
            let index = HISTORY + offset;
            if bypass_filter {
                buffer[index]
            } else {
                0.18 * (buffer[index - 1] + buffer[index + 1]) + 0.64 * buffer[index]
            }
        })
    }
}

fn mean_power(values: &[f64; SUBFRAME_SAMPLES]) -> f64 {
    values.iter().map(|sample| sample * sample).sum::<f64>() / SUBFRAME_SAMPLES as f64
}
