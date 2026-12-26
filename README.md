# Alchemist

A four-source synthesizer as a VST3 plug-in, a CLAP plug-in and an app that plays without a DAW. For
Linux, Windows and Mac (Apple silicon).

Each source can be virtual analog, additive, spectral, granular or sampled, and sources can morph into
each other. After them come two main filters, a modulation matrix, an arpeggiator, effects racks, and
Perform knobs with a Transform pad. It imports WAV, AIFF, CAF, FLAC, SFZ, SoundFont and EXS.

## Build

You need Rust (https://rustup.rs). On Debian or Ubuntu, also:

```
sudo apt install libasound2-dev libjack-jackd2-dev libdbus-1-dev libx11-dev libx11-xcb-dev libxcb1-dev \
  libxcb-icccm4-dev libxcb-dri2-0-dev libxcursor-dev libxkbcommon-dev libxkbcommon-x11-dev \
  libgl1-mesa-dev zip
```

Then, on any of the three systems (Git Bash on Windows; Python 3 is needed for the licence list):

```
tool/packaging/alchemist.sh
```

It writes `dist/Alchemist-<system>/` and a zip of it. The `README.txt` inside says where the plug-ins go.
To run the app straight from the source: `cargo run --release -p alchemist-plugin`.

A Linux build runs on systems with the same glibc as the one it was built on, or a newer one. The GitHub
workflow builds on Ubuntu 22.04 for that reason.

## Test

```
cargo test --workspace
```

This takes about ten minutes; one stress test of the effects is most of it. Add
`--exclude lg-fx` to leave that crate out. `LG_HOST_GUI_TEST=1` also opens the plug-in's window from a
host, on Linux with an X display.

`tool/packaging/alchemist-validate.sh dist/Alchemist-<system>` runs clap-validator and pluginval (at its
strictest) on a package.

To check that a change leaves the sound as it was, sample for sample, render every factory preset before
the change and compare after it (1.2 GB, about four minutes each):

```
cargo run --release -p lg-alchemy-ui --example reference -- write target/reference
cargo run --release -p lg-alchemy-ui --example reference -- compare target/reference
```

## What's where

| Folder | |
|---|---|
| `crates/alchemist-plugin` | the plug-ins and the app |
| `crates/lg-alchemy-ui` | the window |
| `crates/lg-synth` | the engine, the factory presets and sample import |
| `crates/lg-fx`, `crates/lg-dsp`, `crates/lg-audio` | effects, shared signal processing, audio files |
| `crates/lg-host` | loads plug-ins, for the tests only |
| `crates/lg-app` | only the font and the icons, at the paths they have in Studio |
| `tool` | packaging, and the icon font's generator |

These must stay as they are, or DAW projects and presets people have saved stop loading: the plug-in ids
in `crates/alchemist-plugin/src/lib.rs`, the parameter ids (`p<number>`), the saved state's format
(`crates/lg-synth/src/alchemy_state.rs`), and the presets folder, which is shared with Echoes Pro Studio
(`crates/lg-alchemy-ui/src/settings.rs`).

## Echoes Pro Studio

The engine and the window began in [Echoes Pro Studio](https://github.com/bramble-apps/echoes-pro-studio),
which has its own copy of both. The two are maintained separately: a fix in one doesn't reach the other by
itself. Crate names and file paths are the same in both, so a fix can be carried over as a patch.

From Studio to here, for a commit `C` (swap the two folders for the other direction):

```
cd alchemist
git -C ../echoes-pro-studio diff C~ C -- crates/lg-synth crates/lg-alchemy-ui crates/lg-fx crates/lg-dsp crates/lg-audio > /tmp/fix.patch
git apply --reject /tmp/fix.patch
```

Parts that don't fit are left in `.rej` files to do by hand. Expect that in the files that differ here:

- `lg-synth`: `lib.rs`, `logic_state.rs` (Alchemy's part only), `retro.rs` (its LFO only),
  `surround_place.rs`, `sampler/surround.rs`. Studio's other instruments aren't here.
- `lg-audio`: `lib.rs`, `file.rs`, `caf.rs`. Studio's editing and recording modules aren't here.
- `lg-alchemy-ui`: `lib.rs`, `look.rs`, `alchemywin.rs` (MIDI import). `theme.rs` and `midifile.rs` are
  only here; in Studio they come from other crates.

Then run the tests in both, and the reference comparison above when the sound shouldn't change.

## Licence

GPL-3.0-only, see `LICENSE`. `THIRD-PARTY.md` lists what's by others.
