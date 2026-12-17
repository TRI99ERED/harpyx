# hARPyX

[![Latest release](https://img.shields.io/github/v/release/TRI99ERED/harpyx?label=release)](https://github.com/TRI99ERED/harpyx/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/TRI99ERED/harpyx/total)](https://github.com/TRI99ERED/harpyx/releases)
[![Stars](https://img.shields.io/github/stars/TRI99ERED/harpyx?style=flat)](https://github.com/TRI99ERED/harpyx/stargazers)
[![Issues](https://img.shields.io/github/issues/TRI99ERED/harpyx)](https://github.com/TRI99ERED/harpyx/issues)
[![Last commit](https://img.shields.io/github/last-commit/TRI99ERED/harpyx)](https://github.com/TRI99ERED/harpyx/commits/main)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue)](#license)
[![Made with Rust](https://img.shields.io/badge/made%20with-Rust-orange?logo=rust)](https://www.rust-lang.org)

A simple arpeggiator MIDI effect: hold a chord and hARPyX plays it back one note at a time, in sync with your host's tempo.

It's a Rust rewrite of [hARPy](https://github.com/TRI99ERED/hARPy), originally written in C++ with JUCE, built on the [truce](https://truce.audio/) plugin framework.

![hARPyX plugin window](assets/hARPyX.png)

## Features

- **8 orders:** Up, Down, Up/Down, Down/Up, Up & Down, Down & Up, Random and Chord Repeat
- **Tempo-synced rates** from 1/1 down to 1/64
- **Offsets:** add transposed copies of every held note to build wider arpeggios from a single key
- **Repeats:** play the pattern a set number of times, or loop it for as long as you hold the keys
- **Sample-accurate timing**, and no hanging notes: every note it starts gets a note-off, even if you change settings mid-note, stop the transport or the host sends All Notes Off
- **Formats:** CLAP, VST3 and a standalone app

## Parameters

| Parameter | Range | What it does |
|---|---|---|
| **Rate** | 1/1 – 1/64 | Length of each step, synced to the host tempo. Default 1/8. |
| **Order** | see below | The order the held notes are played in. |
| **Velocity** | 0 – 100% | Scales the velocity of the keys you play. At 0% the arp runs silently. |
| **Note Length** | 1 – 100% | How much of each step a note sounds for. 100% is legato. |
| **Repeats** | 0 – 16 | How many times the pattern plays before stopping. 0 means it loops while keys are held. |
| **Delta** | −24 – +24 | Interval, in semitones, between each offset copy. |
| **Offsets** | 0 – 8 | How many transposed copies of each held note to add, each one Delta semitones further away. |

For example, Delta +12 with Offsets 2 turns a held C3 into C3, C4 and C5. Copies that would fall outside the MIDI note range are skipped.

### Orders

With C, E and G held:

| Order | Plays |
|---|---|
| Up | C E G C E G … |
| Down | G E C G E C … |
| Up/Down | C E G E C E … |
| Down/Up | G E C E G E … |
| Up & Down | C E G G E C … (top and bottom notes repeat) |
| Down & Up | G E C C E G … |
| Random | A random held note each step, never the same one twice in a row |
| Chord Repeat | The whole chord, re-struck every step |

Notes are always ordered by pitch, not by the order you pressed the keys.

## Installation

Download the installer from the [latest release](https://github.com/TRI99ERED/harpyx/releases/latest) and run it. It installs the CLAP and VST3 plugins and the standalone app.

The installer isn't code-signed yet, so Windows SmartScreen may warn about an unknown publisher. Click **More info → Run anyway** to continue.

## Usage

hARPyX is a MIDI effect: it takes notes in and sends notes out, and makes no sound itself. Place it before an instrument:

- **Hosts with MIDI effect slots** (Bitwig, Reaper and others): put hARPyX on the instrument track, before the synth.
- **Hosts without them:** put hARPyX on its own MIDI track and route that track's MIDI output to your instrument track.

Hold a chord, and the arp follows the host's tempo. Without a transport, for example in the standalone app, it runs at 120 BPM.

## Building from source

You need [Rust](https://rustup.rs/) and the truce cargo tool:

```sh
cargo install cargo-truce
```

On Windows you also need the Visual Studio Build Tools with the C++ workload.

Then, from the project folder:

```sh
cargo truce run          # launch the standalone app
cargo truce install      # build and install the CLAP and VST3 plugins
cargo test               # run the arpeggiator tests
```

To build an installer, which lands in `target/dist/`:

```sh
cargo truce package --host-only --no-sign
```

- `--host-only` builds for your own CPU architecture only. Without it, truce also builds for Windows on ARM, which needs the Visual Studio "C++ ARM64/ARM64EC build tools".
- `--no-sign` skips code signing. To sign, set your certificate in `.cargo/config.toml` (see [truce.audio](https://truce.audio/)).

## Credits

Made by [tri99er](https://github.com/TRI99ERED). Based on [hARPy](https://github.com/TRI99ERED/hARPy).

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or <http://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or <http://opensource.org/licenses/MIT>)

at your option.

### Contribution

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
