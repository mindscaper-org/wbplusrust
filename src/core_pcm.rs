// SPDX-License-Identifier: AGPL-3.0-only

use std::{
    error::Error,
    fs::File,
    io::{BufReader, Seek, Write},
};

use wbplusrust::{
    bitstream::{self, Layout, UnitReader},
    low_band::{self, Decoder, SUPERFRAME_SAMPLES},
};

const BYTES_PER_SUPERFRAME: usize = SUPERFRAME_SAMPLES * size_of::<f32>();

pub(crate) fn decode(
    mut input: BufReader<File>,
    mut output: impl Write,
    maximum_bytes: usize,
) -> Result<(), Box<dyn Error>> {
    let (layout, units) = discover(&mut input)?;
    if u64::try_from(maximum_bytes / BYTES_PER_SUPERFRAME)? < units {
        return Err("AMR-WB+ PCM exceeds the declared output bound".into());
    }
    let mut reader = UnitReader::new(input, layout);
    let mut decoder = Decoder::default();
    let mut bytes = [0; BYTES_PER_SUPERFRAME];
    for _ in 0..units {
        let unit = reader
            .read_unit()?
            .ok_or("AMR-WB+ input changed during decoding")?;
        if unit.mode().channels() != Some(1) {
            return Err(
                "stereo synthesis is unavailable in the mono AMR-WB+ import decoder".into(),
            );
        }
        if low_band::sample_rate(&unit) != low_band::SAMPLE_RATE {
            return Err("the mono AMR-WB+ import decoder requires the nominal clock".into());
        }
        for (sample, destination) in decoder
            .decode(&unit)?
            .into_iter()
            .zip(bytes.chunks_exact_mut(4))
        {
            destination.copy_from_slice(&sample.to_le_bytes());
        }
        output.write_all(&bytes)?;
    }
    if reader.read_unit()?.is_some() {
        return Err("AMR-WB+ input changed during decoding".into());
    }
    Ok(())
}

fn discover(input: &mut BufReader<File>) -> Result<(Layout, u64), Box<dyn Error>> {
    let transport = count_units(input, Layout::Transport);
    input.rewind()?;
    let storage = count_units(input, Layout::Storage);
    input.rewind()?;
    match (transport, storage) {
        (Ok(units), Err(_)) if units > 0 => Ok((Layout::Transport, units)),
        (Err(_), Ok(units)) if units > 0 => Ok((Layout::Storage, units)),
        (Ok(a), Ok(b)) if a > 0 || b > 0 => Err("ambiguous raw AMR-WB+ packet layout".into()),
        (Err(error), Err(_)) => Err(error.into()),
        _ => Err("the raw stream has no AMR-WB+ superframes".into()),
    }
}

fn count_units(input: &mut BufReader<File>, layout: Layout) -> Result<u64, bitstream::Error> {
    let mut reader = UnitReader::new(input, layout);
    let mut count = 0;
    while reader.read_unit()?.is_some() {
        count += 1;
    }
    Ok(count)
}
