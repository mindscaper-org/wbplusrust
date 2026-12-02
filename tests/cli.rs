// SPDX-License-Identifier: AGPL-3.0-only

use std::{fs, path::PathBuf, process::Command};

struct Scratch(PathBuf);

impl Scratch {
    fn create(case: &str) -> Self {
        let path = std::env::temp_dir().join(format!("wbplusrust-{}-{case}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn cli(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_wbplusrust"));
        command.current_dir(&self.0);
        command
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn frame() -> Vec<u8> {
    let mut input = Vec::new();
    for slot in 0..4 {
        input.extend([16, (slot << 6) | 8]);
        input.extend([0; 26]);
    }
    input
}

#[test]
fn inspects_and_repacks_a_stream_without_changing_the_payload() {
    let scratch = Scratch::create("round-trip");
    let bytes = frame();
    fs::write(scratch.0.join("source.wb+"), &bytes).unwrap();
    let output = scratch
        .cli()
        .args(["inspect", "transport", "source.wb+"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let summary = String::from_utf8(output.stdout).unwrap();
    assert!(summary.contains("4 transport frames"));
    assert!(summary.contains("0.080000 seconds"));
    assert!(summary.contains("4 ACELP"));

    for args in [
        ["repack", "transport", "storage", "source.wb+", "stored.wb+"],
        [
            "repack",
            "storage",
            "transport",
            "stored.wb+",
            "rebuilt.wb+",
        ],
    ] {
        let output = scratch.cli().args(args).output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    assert_eq!(
        fs::metadata(scratch.0.join("stored.wb+")).unwrap().len(),
        106
    );
    assert_eq!(fs::read(scratch.0.join("rebuilt.wb+")).unwrap(), bytes);
}

#[test]
fn preserves_an_existing_destination_and_removes_a_failed_conversion() {
    let scratch = Scratch::create("failure");
    let mut bytes = frame();
    bytes.extend([16, 8, 0]);
    fs::write(scratch.0.join("truncated.wb+"), bytes).unwrap();
    let output = scratch
        .cli()
        .args([
            "repack",
            "transport",
            "storage",
            "truncated.wb+",
            "partial.wb+",
        ])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("incomplete AMR-WB+"));
    assert!(!scratch.0.join("partial.wb+").exists());

    fs::write(scratch.0.join("prior.wb+"), [7, 8, 9]).unwrap();
    let output = scratch
        .cli()
        .args([
            "repack",
            "transport",
            "storage",
            "truncated.wb+",
            "prior.wb+",
        ])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert_eq!(fs::read(scratch.0.join("prior.wb+")).unwrap(), [7, 8, 9]);
}

#[test]
fn decodes_the_nominal_core_to_a_mono_wave_file() {
    let scratch = Scratch::create("core-wave");
    let mut bytes = frame();
    for packet in bytes.chunks_exact_mut(28) {
        packet[8] = 0xc0;
    }
    fs::write(scratch.0.join("source.wb+"), bytes).unwrap();
    let output = scratch
        .cli()
        .args(["decode-core", "transport", "source.wb+", "core.wav"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let wav = fs::read(scratch.0.join("core.wav")).unwrap();
    assert_eq!(&wav[..12], b"RIFF$\x08\0\0WAVE");
    assert_eq!(&wav[22..28], b"\x01\0\0\x32\0\0");
    assert_eq!(wav.len(), 44 + 1024 * 2);
    assert!(wav[44..].iter().any(|&byte| byte != 0));
}

#[test]
fn writes_a_constant_clock_wave_and_rejects_changes_to_its_rate() {
    let scratch = Scratch::create("core-wave-clock");
    let mut bytes = frame();
    for packet in bytes.chunks_exact_mut(28) {
        packet[1] = (packet[1] & 0xc0) | 13;
    }
    fs::write(scratch.0.join("source.wb+"), &bytes).unwrap();
    let output = scratch
        .cli()
        .args(["decode-core", "transport", "source.wb+", "core.wav"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let wav = fs::read(scratch.0.join("core.wav")).unwrap();
    assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 19200);
    assert_eq!(wav.len(), 44 + 1024 * 2);

    let output = scratch
        .cli()
        .args(["decode-core-pcm", "source.wb+", "core.pcm", "4096"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("nominal clock"));
    assert!(!scratch.0.join("core.pcm").exists());

    bytes.extend(frame());
    fs::write(scratch.0.join("mixed.wb+"), bytes).unwrap();
    let output = scratch
        .cli()
        .args(["decode-core", "transport", "mixed.wb+", "mixed.wav"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("clock changes"));
    assert!(!scratch.0.join("mixed.wav").exists());
}

#[test]
fn decodes_bounded_mono_raw_pcm_in_either_layout() {
    let scratch = Scratch::create("core-pcm");
    let mut transport = frame();
    for packet in transport.chunks_exact_mut(28) {
        packet[8] = 0xc0;
    }
    let storage: Vec<_> = transport
        .chunks_exact(28)
        .enumerate()
        .flat_map(|(slot, packet)| if slot == 0 { packet } else { &packet[2..] })
        .copied()
        .collect();
    for (name, bytes) in [("transport.wb+", transport), ("storage.wb+", storage)] {
        fs::write(scratch.0.join(name), bytes).unwrap();
        let output = scratch
            .cli()
            .args(["decode-core-pcm", name, "limited.pcm", "4095"])
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(!scratch.0.join("limited.pcm").exists());
        let target = format!("{name}.pcm");
        let output = scratch
            .cli()
            .args(["decode-core-pcm", name, &target, "4096"])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(fs::metadata(scratch.0.join(&target)).unwrap().len(), 4096);
    }
    assert_eq!(
        fs::read(scratch.0.join("transport.wb+.pcm")).unwrap(),
        fs::read(scratch.0.join("storage.wb+.pcm")).unwrap()
    );
}
