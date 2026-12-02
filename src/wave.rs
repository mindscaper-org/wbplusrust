// SPDX-License-Identifier: AGPL-3.0-only

use std::io::{self, Seek, SeekFrom, Write};

pub(crate) struct Writer<'a, W> {
    output: &'a mut W,
    bytes: u32,
}

impl<'a, W: Write + Seek> Writer<'a, W> {
    pub(crate) fn new(output: &'a mut W, sample_rate: u32) -> io::Result<Self> {
        output.write_all(b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0")?;
        output.write_all(&sample_rate.to_le_bytes())?;
        output.write_all(&(2 * sample_rate).to_le_bytes())?;
        output.write_all(b"\x02\0\x10\0data\0\0\0\0")?;
        Ok(Self { output, bytes: 0 })
    }

    pub(crate) fn write_samples<const N: usize>(&mut self, pcm: [f32; N]) -> io::Result<()> {
        let count = u32::try_from(N)
            .ok()
            .and_then(|length| length.checked_mul(2));
        self.bytes = count
            .and_then(|size| self.bytes.checked_add(size))
            .filter(|&size| size <= u32::MAX - 36)
            .ok_or_else(|| io::Error::other("decoded audio exceeds the WAV size limit"))?;
        for samples in pcm.chunks(256) {
            let mut bytes = [0; 512];
            for (&sample, output) in samples.iter().zip(bytes.chunks_exact_mut(2)) {
                let integer = (sample * 32768.0).round() as i16;
                output.copy_from_slice(&integer.to_le_bytes());
            }
            self.output.write_all(&bytes[..2 * samples.len()])?;
        }
        Ok(())
    }

    pub(crate) fn finish(self) -> io::Result<()> {
        if self.bytes == 0 {
            return Err(io::Error::other(
                "the raw stream has no AMR-WB+ superframes",
            ));
        }
        self.output.seek(SeekFrom::Start(4))?;
        self.output.write_all(&(36 + self.bytes).to_le_bytes())?;
        self.output.seek(SeekFrom::Start(40))?;
        self.output.write_all(&self.bytes.to_le_bytes())
    }
}
