// SPDX-License-Identifier: AGPL-3.0-only

//! Stateful reconstruction of the AMR-WB+ low-band core.

use std::fmt;

use crate::{
    acelp::{Excitation, PitchRange},
    avq,
    bitstream::Unit,
    core::{self, Acelp, Block, Tcx},
    isf::IsfDecoder,
    lattice::Point,
    spectrum::{FrameLength, PackedSpectrum},
    synthesis::{self, Predictor, SUBFRAME_SAMPLES},
    tcx,
};

pub const SAMPLE_RATE: u32 = 12_800;
pub const SUPERFRAME_SAMPLES: usize = 1024;
const PREEMPHASIS: f64 = 0.68;
const PERCEPTUAL_WEIGHT: f64 = 0.92;

/// Low-band output rate for an extension superframe, rounded to the nearest hertz.
pub fn sample_rate(unit: &Unit) -> u32 {
    let (numerator, denominator) = unit.clock_ratio();
    (SAMPLE_RATE * numerator + denominator / 2) / denominator
}

#[derive(Debug)]
pub enum Error {
    FrameType(u8),
    Parameters(core::Error),
    Spectrum(avq::Error),
    Predictor(synthesis::Error),
    Excitation,
    Target(tcx::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FrameType(mode) => write!(out, "frame type {mode} has no AMR-WB+ low-band core"),
            Self::Parameters(error) => error.fmt(out),
            Self::Spectrum(error) => error.fmt(out),
            Self::Predictor(error) => error.fmt(out),
            Self::Excitation => {
                out.write_str("invalid AMR-WB+ low-band excitation or spectral indices")
            }
            Self::Target(error) => error.fmt(out),
        }
    }
}

impl std::error::Error for Error {}

#[derive(Clone)]
pub struct Decoder {
    isf: IsfDecoder,
    previous_isp: [f64; 16],
    signal: Signal,
    acelp: Excitation,
    tcx: tcx::Target,
    was_acelp: bool,
    rng: u32,
}

impl Default for Decoder {
    fn default() -> Self {
        Self {
            isf: IsfDecoder::default(),
            previous_isp: IsfDecoder::initial_isp(),
            signal: Signal::default(),
            acelp: Excitation::default(),
            tcx: tcx::Target::default(),
            was_acelp: false,
            rng: 31_877,
        }
    }
}

impl Decoder {
    /// Decodes one complete extension superframe at its mono core sample rate.
    /// Multichannel packets carry the same mono core plus separate stereo data.
    pub fn decode(&mut self, unit: &Unit) -> Result<[f32; SUPERFRAME_SAMPLES], Error> {
        let blocks = core::parse(unit)
            .map_err(Error::Parameters)?
            .ok_or(Error::FrameType(unit.mode().number()))?;
        let mut next = self.clone();
        let mut output = [0.0; SUPERFRAME_SAMPLES];
        let mut offset = 0;
        let pitch_range = PitchRange::at_clock(unit.clock_ratio());
        for block in blocks {
            match block {
                Block::Acelp(block) => {
                    next.decode_acelp(&block, &mut output[offset..offset + 256], pitch_range)?;
                    offset += 256;
                }
                Block::Tcx(block) => {
                    let length = block.length.core_samples();
                    let dest = &mut output[offset..offset + length];
                    match block.length {
                        FrameLength::Tcx256 => next.decode_tcx::<4>(&block, dest)?,
                        FrameLength::Tcx512 => next.decode_tcx::<8>(&block, dest)?,
                        FrameLength::Tcx1024 => next.decode_tcx::<16>(&block, dest)?,
                    }
                    offset += length;
                }
            }
        }
        *self = next;
        Ok(output)
    }

    fn predictors<const N: usize>(&mut self, indices: [u8; 7]) -> Result<[Predictor; N], Error> {
        let next = self.isf.decode(indices).ok_or(Error::Excitation)?;
        let filters = synthesis::interpolate(self.previous_isp, next).map_err(Error::Predictor)?;
        self.previous_isp = next;
        Ok(filters)
    }

    fn decode_acelp(
        &mut self,
        block: &Acelp<'_>,
        output: &mut [f32],
        pitch_range: PitchRange,
    ) -> Result<(), Error> {
        let predictors = self.predictors::<4>(block.isp_indices)?;
        for (index, ((subframe, predictor), destination)) in block
            .subframes
            .iter()
            .zip(predictors)
            .zip(output.chunks_exact_mut(SUBFRAME_SAMPLES))
            .enumerate()
        {
            let excitation = self
                .acelp
                .decode(
                    subframe,
                    block.mean_energy_index,
                    index % 2 == 0,
                    pitch_range,
                )
                .ok_or(Error::Excitation)?;
            let filter = Filter::new(predictor);
            for (output, sample) in destination.iter_mut().zip(excitation) {
                let feedback = self.signal.feedback(&filter.predictor);
                let speech = sample - feedback;
                self.signal
                    .store_weighted(speech + self.signal.feedback(&filter.weighted));
                *output = self.signal.store_speech(speech)?;
            }
        }
        self.was_acelp = true;
        Ok(())
    }

    fn decode_tcx<const N: usize>(
        &mut self,
        block: &Tcx<'_>,
        output: &mut [f32],
    ) -> Result<(), Error> {
        let predictors = self.predictors::<N>(block.isp_indices)?.map(Filter::new);
        if self.was_acelp {
            self.tcx
                .after_acelp(&self.signal.zero_input_response(&predictors[..2]))
                .map_err(Error::Target)?;
        }
        let points = avq::decode(block).map_err(Error::Spectrum)?;
        let spectrum = self.tcx_spectrum(block, &points)?;
        let weighted = self
            .tcx
            .decode(block.length, &spectrum, block.global_gain)
            .map_err(Error::Target)?;
        for ((target, destination), filter) in weighted
            .chunks_exact(SUBFRAME_SAMPLES)
            .zip(output.chunks_exact_mut(SUBFRAME_SAMPLES))
            .zip(&predictors)
        {
            let mut residual = [0.0; SUBFRAME_SAMPLES];
            for ((output, residual), &sample) in
                destination.iter_mut().zip(&mut residual).zip(target)
            {
                let weighted_input = f64::from(sample) - PREEMPHASIS * self.signal.weighted_memory;
                let speech = weighted_input - self.signal.feedback(&filter.weighted);
                *residual = speech + self.signal.feedback(&filter.predictor);
                self.signal.weighted_memory = f64::from(sample);
                *output = self.signal.store_speech(speech)?;
            }
            self.acelp.update(&residual);
        }
        self.was_acelp = false;
        Ok(())
    }

    fn tcx_spectrum(&mut self, block: &Tcx<'_>, points: &[Point]) -> Result<PackedSpectrum, Error> {
        let mut coefficients: Vec<_> = points
            .iter()
            .flatten()
            .map(|&sample| sample as f32)
            .collect();
        let gain = 0.1 * f32::from(8 - block.noise_factor);
        for group in coefficients.chunks_exact_mut(8).skip(points.len() / 6) {
            if group.iter().all(|sample| *sample == 0.0) {
                for pair in group.chunks_exact_mut(2) {
                    self.rng = self.rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    let phase = std::f64::consts::TAU * f64::from(self.rng) / 4_294_967_296.0;
                    let (sine, cosine) = phase.sin_cos();
                    pair.copy_from_slice(&[gain * cosine as f32, gain * sine as f32]);
                }
            }
        }
        coefficients[1] = 0.0;
        deemphasize(&mut coefficients[..points.len() / 4 * 8]);
        PackedSpectrum::from_coefficients(block.length, coefficients).map_err(|_| Error::Excitation)
    }
}

fn deemphasize(bins: &mut [f32]) {
    let power = |group: &[f32]| group.iter().map(|sample| sample * sample).sum::<f32>();
    let mut peak = 0;
    let mut maximum = 0.0;
    for (index, group) in bins.chunks_exact(8).enumerate() {
        let energy = power(group);
        if energy > maximum {
            maximum = energy;
            peak = index;
        }
    }
    let mut previous = 0.1_f32;
    for group in bins.chunks_exact_mut(8).take(peak) {
        let gain = (power(group) / maximum).sqrt().sqrt().max(previous);
        for value in group {
            *value *= gain;
        }
        previous = gain;
    }
}

struct Filter {
    predictor: [f64; 16],
    weighted: [f64; 16],
}

impl Filter {
    fn new(predictor: Predictor) -> Self {
        let predictor = *predictor.coefficients();
        let mut power = PERCEPTUAL_WEIGHT;
        let weighted = predictor.map(|value| {
            let result = power * value;
            power *= PERCEPTUAL_WEIGHT;
            result
        });
        Self {
            predictor,
            weighted,
        }
    }
}

#[derive(Clone, Default)]
struct Signal {
    history: [f64; 16],
    weighted_memory: f64,
    deemphasis: f64,
}

impl Signal {
    fn feedback(&self, coefficients: &[f64; 16]) -> f64 {
        self.history
            .iter()
            .zip(coefficients)
            .map(|(sample, coefficient)| sample * coefficient)
            .sum()
    }

    fn store_weighted(&mut self, input: f64) {
        self.weighted_memory = input + PREEMPHASIS * self.weighted_memory;
    }

    fn store_speech(&mut self, input: f64) -> Result<f32, Error> {
        self.deemphasis = input + PREEMPHASIS * self.deemphasis;
        if !self.deemphasis.is_finite() {
            return Err(Error::Excitation);
        }
        self.history.copy_within(..15, 1);
        self.history[0] = input;
        Ok((self.deemphasis / 32768.0).clamp(-1.0, 1.0) as f32)
    }

    fn zero_input_response(&self, filters: &[Filter]) -> [f32; 128] {
        let mut simulated = self.clone();
        std::array::from_fn(|i| {
            let filter = &filters[i / SUBFRAME_SAMPLES];
            let speech = -simulated.feedback(&filter.predictor);
            simulated.store_weighted(speech + simulated.feedback(&filter.weighted));
            simulated.history.copy_within(..15, 1);
            simulated.history[0] = speech;
            simulated.weighted_memory as f32
        })
    }
}
