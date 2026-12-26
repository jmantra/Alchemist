# Third-party material

Alchemist is GPL-3.0-only (`LICENSE`). What it contains that isn't our own:

| What | Where | Licence | Source | Copyright |
|---|---|---|---|---|
| Sfera (Regular, Semibold, Bold), derived from Inter | `crates/lg-app/assets/fonts/sfera/` (`OFL.txt`) | SIL OFL 1.1 | https://github.com/rsms/inter | The Inter Project Authors |
| DejaVu Sans | `crates/lg-alchemy-ui/data/` (`DejaVuSans-LICENSE.txt`) | Bitstream Vera and Arev licences | https://dejavu-fonts.github.io | Bitstream, Tavmjong Bah, the DejaVu authors |
| Phosphor Icons 2.1.1 (in `BrambleIcons.ttf`) | `crates/lg-app/data/icons/` (`LICENSE-phosphor.txt`) | MIT | https://github.com/phosphor-icons/core | 2023 Phosphor Icons |
| Tabler Icons 3.24.0 (in `BrambleIcons.ttf`) | `crates/lg-app/data/icons/` (`LICENSE-tabler.txt`) | MIT | https://github.com/tabler/tabler-icons | 2020-2024 Paweł Kuna |

The plug-ins and the app are built on nice-plug (ISC, https://codeberg.org/RustAudio/nice-plug), a
continuation of NIH-plug by Robbert van der Helm, with egui, egui-baseview, baseview, clap-sys, vst3,
cpal and midir (MIT and/or Apache-2.0). None of the Rust libraries are copied into this repo; their
versions are in `Cargo.lock`. The packages hold the full licence text of every one, in `licences/`
(written by `tool/packaging/alchemist/licences.py`), with those of the fonts and icons above.

The factory presets are our own. Nothing of Apple's is included: no samples, presets, code or
artwork. `crates/lg-fx/tests/data/` and `crates/lg-dsp/tests/data/` hold tables of parameter names,
numbers and ranges, for the tests.

VST is a trademark of Steinberg Media Technologies GmbH. Logic Pro is a trademark of Apple Inc.
