// SPDX-License-Identifier: AGPL-3.0-only
#![cfg(target_os = "linux")]

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("wbplusrust-{}-{name}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn build(archive: &Path, bin: &Path) -> std::process::Output {
    Command::new("bash")
        .arg("reference/build-amr-wbplus.sh")
        .arg(archive)
        .arg(bin)
        .output()
        .unwrap()
}

fn run(command: &mut Command) {
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn tone(channels: u16) -> Vec<u8> {
    let data_size = 24000 * u32::from(channels) * 2;
    let block_align = channels * 2;
    let mut wav = Vec::new();
    wav.extend(b"RIFF");
    wav.extend((36 + data_size).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(channels.to_le_bytes());
    wav.extend(48000u32.to_le_bytes());
    wav.extend((48000 * u32::from(block_align)).to_le_bytes());
    wav.extend(block_align.to_le_bytes());
    wav.extend(16u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend(data_size.to_le_bytes());
    for i in 0..24000 {
        for channel in 0..channels {
            let frequency = 231.0 + f64::from(channel) * 150.0;
            let phase = std::f64::consts::TAU * f64::from(i) * frequency / 48000.0;
            wav.extend(((phase.sin() * 16384.0) as i16).to_le_bytes());
        }
    }
    wav
}

#[test]
fn rejects_unpinned_reference_input() {
    let scratch = Scratch::new("bad-archive");
    let archive = scratch.0.join("invalid.zip");
    fs::write(&archive, b"wrong file").unwrap();
    let bin = scratch.0.join("bin");
    let output = build(&archive, &bin);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("checksum did NOT match"));
    assert!(!bin.exists());
}

#[test]
fn reference_interoperability() {
    let Some(archive) = std::env::var_os("SCAPE_AMR_WBPLUS_REFERENCE_ARCHIVE") else {
        return;
    };
    let scratch = Scratch::new("roundtrip");
    let bin = scratch.0.join("bin");
    let output = build(Path::new(&archive), &bin);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    for (label, channels, mode, clock_factor, core_rate) in [
        ("mono", 1, 23, "1.0", 12800),
        ("stereo", 2, 47, "1.0", 12800),
        ("faster", 1, 16, "1.25", 16000u32),
    ] {
        let input = scratch.0.join(format!("tone-{label}.wav"));
        let transport = scratch.0.join(format!("tone-{label}.wb+"));
        let storage = scratch.0.join(format!("stored-{label}.wb+"));
        let rebuilt = scratch.0.join(format!("rebuilt-{label}.wb+"));
        let decoded = scratch.0.join(format!("decoded-{label}.wav"));
        fs::write(&input, tone(channels)).unwrap();
        run(Command::new(bin.join("amr-wbplus-encode"))
            .args([
                "-mi",
                &mode.to_string(),
                "-isf",
                clock_factor,
                "-ff",
                "raw",
                "-if",
            ])
            .arg(input)
            .arg("-of")
            .arg(&transport));
        let bytes = fs::read(&transport).unwrap();
        assert_eq!(bytes.first(), Some(&mode));
        let rust = env!("CARGO_BIN_EXE_wbplusrust");
        run(Command::new(rust)
            .args(["repack", "transport", "storage"])
            .arg(&transport)
            .arg(&storage));
        run(Command::new(rust)
            .args(["repack", "storage", "transport"])
            .arg(&storage)
            .arg(&rebuilt));
        assert_eq!(fs::read(&rebuilt).unwrap(), bytes);
        let mut decode = Command::new(bin.join("amr-wbplus-decode"));
        decode.args(["-ff", "raw", "-fs", "48000"]);
        if channels == 1 {
            decode.arg("-mono");
        }
        run(decode.arg("-if").arg(rebuilt).arg("-of").arg(&decoded));
        let core_wave = scratch.0.join(format!("core-{label}.wav"));
        run(Command::new(rust)
            .args(["decode-core", "transport"])
            .arg(&transport)
            .arg(&core_wave));
        let core = fs::read(core_wave).unwrap();
        assert_eq!(&core[..4], b"RIFF");
        assert_eq!(u16::from_le_bytes(core[22..24].try_into().unwrap()), 1);
        assert_eq!(
            u32::from_le_bytes(core[24..28].try_into().unwrap()),
            core_rate
        );
        assert!(
            core[44..]
                .chunks_exact(2)
                .any(|sample| i16::from_le_bytes(sample.try_into().unwrap()).unsigned_abs() > 1000)
        );
        let wave = fs::read(decoded).unwrap();
        assert_eq!(&wave[..4], b"RIFF");
        assert_eq!(
            u16::from_le_bytes(wave[22..24].try_into().unwrap()),
            channels
        );
        assert_eq!(u32::from_le_bytes(wave[24..28].try_into().unwrap()), 48000);
        assert!(
            u32::from_le_bytes(wave[40..44].try_into().unwrap()) >= 15000 * u32::from(channels) * 2
        );
        assert!(wave[44..].iter().any(|byte| *byte != 0));
    }
}
