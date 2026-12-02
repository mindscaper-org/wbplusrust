# wbplusrust

An independent Rust implementation of 3GPP AMR-WB+ under AGPL-3.0-only.
The library handles the raw storage and transport formats and decodes the
mono core of AMR-WB+. It parses ACELP and TCX parameters, decodes the
algebraic excitation and spectral codebooks, and synthesizes PCM at the
bitstream's core sampling rate. Full-band and stereo synthesis and encoding
are in development.

The [GitHub releases](https://github.com/mindscaper-org/wbplusrust/releases)
list the binaries available for each tag. The initial CI release provides
Linux x64. Verify the archive against `SHA256SUMS` for its exact release tag
before extracting it. Each archive contains the license and third-party
notices. The release workflow targets Linux and Windows on x64 and arm64,
and macOS on arm64, using Rust 1.85.1 and the tagged source.

Install Rust 1.85 or newer. The first command below reads a transport stream
written by the reference tools. The second repacks it into the storage layout
from TS 26.290 §8.3, preserving each packet's payload.

```sh
cargo run --locked --offline -- inspect transport stereo.wb+
cargo run --locked --offline -- repack transport storage stereo.wb+ storage.wb+
cargo run --locked --offline -- decode-core transport mono.wb+ core.wav
cargo test --locked --offline
```

The Rust implementation follows [3GPP TS 26.290][ts-26.290] and
[3GPP TS 26.190][ts-26.190], with the TCX absolute leaders from
[Stéphane Ragot’s thesis][ragot], Table 4.3. The standard specifies how to use the high-band
and stereo codebooks. The [reference package][reference-guide] supplies their
entries. The Rust build includes the shared AMR-WB low-band tables under
[Apache-2.0](LICENSES/amr-wb-provenance.md). The reference implementation and
the AMR-WB+ extension tables stay outside the repository.

`decode-core` writes a mono WAV at the core sampling rate, including when the
input carries stereo extension data. It requires a constant rate throughout
the file. `decode-core-pcm` is Soundscaper's development import interface. It
accepts mono raw transport or storage at the nominal internal clock and writes
bounded 12.8 kHz float32 little-endian PCM.

## Local reference tools

The optional Linux build script compiles a separately obtained
[ETSI V18.0.0 source archive][reference-archive] for interoperability tests.
It checks the archive's SHA-256, compiles v6.6.0 in a scratch directory, and
links local stubs for the 3GP container interfaces. The archive and compiled
programs are outside the distributed crate. The archive carries no explicit
redistribution license for the [original v6.6.0 implementation][origin].
The [V19.0.0 download][reference-release-19] contains the same inner source
archive byte for byte. ETSI added its [software copyright clause][software-copyright]
in 2011.

```sh
bash reference/build-amr-wbplus.sh /path/to/ts_126304v180000p0.zip /path/to/new-oracle-directory
```

Run the reference interoperability test by passing the same archive.

```sh
SCAPE_AMR_WBPLUS_REFERENCE_ARCHIVE=/path/to/ts_126304v180000p0.zip cargo test --locked --offline --test reference
```

See the [reference guide][reference-guide] for `-ff raw`, encoder mode, input
sample rate, and decoder output options.

[ts-26.290]: https://www.etsi.org/deliver/etsi_ts/126200_126299/126290/18.00.00_60/ts_126290v180000p.pdf
[ts-26.190]: https://www.etsi.org/deliver/etsi_ts/126100_126199/126190/18.00.00_60/ts_126190v180000p.pdf
[ragot]: https://savoirs.usherbrooke.ca/bitstream/handle/11143/1776/ragot_stephane_PhD_2003.pdf#page=186
[reference-guide]: https://www.etsi.org/deliver/etsi_ts/126300_126399/126304/18.00.00_60/ts_126304v180000p.pdf
[reference-archive]: https://www.etsi.org/deliver/etsi_ts/126300_126399/126304/18.00.00_60/ts_126304v180000p0.zip
[reference-release-19]: https://www.etsi.org/deliver/etsi_ts/126300_126399/126304/19.00.00_60/ts_126304v190000p0.zip
[origin]: https://www.etsi.org/deliver/etsi_ts/126300_126399/126304/06.06.00_60/ts_126304v060600p.pdf#page=2
[software-copyright]: https://portal.etsi.org/directives/29_directives_jan_2012.pdf#page=37
