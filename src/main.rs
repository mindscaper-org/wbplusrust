// SPDX-License-Identifier: AGPL-3.0-only

use std::{
    env,
    error::Error,
    ffi::OsStr,
    fs::{self, File, OpenOptions},
    io::{BufReader, BufWriter, Write},
    path::Path,
    process::ExitCode,
};

use wbplusrust::{
    bitstream::{self, CLOCK_HZ, Layout, StreamInfo, UnitReader},
    core::{self, Block},
    low_band,
    spectrum::FrameLength,
};

mod core_pcm;
mod wave;

const USAGE: &str = "Usage: wbplusrust inspect <transport|storage> <input>\n       wbplusrust repack <from-layout> <to-layout> <input> <output>\n       wbplusrust decode-core <transport|storage> <input> <wave-output>\n       wbplusrust decode-core-pcm <input> <pcm-output> <maximum-bytes>";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    match args.as_slice() {
        [command] if command == "--help" => println!("{USAGE}"),
        [command, layout, input] if command == "inspect" => {
            inspect(Path::new(input), parse_layout(layout)?)?;
        }
        [command, from, to, input, output] if command == "repack" => {
            let info = repack(
                Path::new(input),
                parse_layout(from)?,
                Path::new(output),
                parse_layout(to)?,
            )?;
            print_summary(&info);
        }
        [command, layout, input, output] if command == "decode-core" => {
            decode_core(Path::new(input), parse_layout(layout)?, Path::new(output))?;
        }
        [command, input, output, maximum] if command == "decode-core-pcm" => {
            let maximum = maximum.to_str().ok_or(USAGE)?.parse()?;
            let input = open_input(Path::new(input))?;
            with_output(Path::new(output), |writer| {
                core_pcm::decode(input, writer, maximum)
            })?;
        }
        _ => return Err(USAGE.into()),
    }
    Ok(())
}

fn parse_layout(name: &OsStr) -> Result<Layout, Box<dyn Error>> {
    match name.to_str() {
        Some("storage") => Ok(Layout::Storage),
        Some("transport") => Ok(Layout::Transport),
        _ => Err(format!("expected a transport or storage layout\n{USAGE}").into()),
    }
}

fn open_input(path: &Path) -> Result<BufReader<File>, Box<dyn Error>> {
    let file = File::open(path).map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(BufReader::new(file))
}

fn inspect(path: &Path, layout: Layout) -> Result<(), Box<dyn Error>> {
    let mut reader = UnitReader::new(open_input(path)?, layout);
    let mut info = StreamInfo::default();
    let mut core_counts = [0u64; 4];
    while let Some(unit) = reader.read_unit()? {
        info.scan_unit(&unit)?;
        if let Some(blocks) = core::parse(&unit)? {
            for block in blocks {
                let index = match block {
                    Block::Acelp(_) => 0,
                    Block::Tcx(tcx) => match tcx.length {
                        FrameLength::Tcx256 => 1,
                        FrameLength::Tcx512 => 2,
                        FrameLength::Tcx1024 => 3,
                    },
                };
                core_counts[index] += 1;
            }
        }
    }
    print_summary(&info);
    let [acelp, short, medium, long] = core_counts;
    println!("{acelp} ACELP, {short} TCX256, {medium} TCX512, {long} TCX1024 blocks");
    Ok(())
}

fn repack(
    input: &Path,
    from: Layout,
    output: &Path,
    to: Layout,
) -> Result<StreamInfo, Box<dyn Error>> {
    let input = open_input(input)?;
    with_output(output, |writer| {
        Ok(bitstream::convert(input, from, writer, to)?)
    })
}

fn decode_core(input: &Path, layout: Layout, output: &Path) -> Result<(), Box<dyn Error>> {
    let mut reader = UnitReader::new(open_input(input)?, layout);
    let mut decoder = low_band::Decoder::default();
    let mut next = reader.read_unit()?;
    let sample_rate = next
        .as_ref()
        .map_or(low_band::SAMPLE_RATE, low_band::sample_rate);
    with_output(output, |output| {
        let mut writer = wave::Writer::new(output, sample_rate)?;
        while let Some(unit) = next {
            if low_band::sample_rate(&unit) != sample_rate {
                return Err(
                    "a WAV output requires a fixed sample rate, but the AMR-WB+ clock changes"
                        .into(),
                );
            }
            writer.write_samples(decoder.decode(&unit)?)?;
            next = reader.read_unit()?;
        }
        writer.finish()?;
        Ok(())
    })
}

fn with_output<T>(
    path: &Path,
    run: impl FnOnce(&mut BufWriter<File>) -> Result<T, Box<dyn Error>>,
) -> Result<T, Box<dyn Error>> {
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|error| format!("{}: {error}", path.display()))?;
    let mut writer = BufWriter::new(file);
    let result = run(&mut writer).and_then(|info| {
        writer.flush()?;
        Ok(info)
    });
    // Extract the file without retrying pending writes on a failed conversion.
    drop(writer.into_parts());
    match result {
        Ok(info) => Ok(info),
        Err(error) => {
            fs::remove_file(path)
                .map_err(|cleanup| format!("{error}\n{}: {cleanup}", path.display()))?;
            Err(error)
        }
    }
}

fn print_summary(info: &StreamInfo) {
    let seconds = info.duration_ticks as f64 / CLOCK_HZ as f64;
    println!(
        "{} transport frames, {seconds:.6} seconds",
        info.transport_frames
    );
    if let Some(channels) = info.channels() {
        println!(
            "{channels} channel(s), {} clock changes",
            info.clock_changes
        );
    }
}
