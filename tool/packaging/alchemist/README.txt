Alchemist - a four-source synthesizer
=====================================

In this folder:
  Alchemist.vst3   the plug-in for DAWs that use VST3
  Alchemist.clap   the plug-in for DAWs that use CLAP
  Alchemist        the app: plays without a DAW (Alchemist.exe, Alchemist.app)

You need only one of the two plug-ins. Copy it to its folder, then let your DAW scan for
plug-ins.

Linux
  VST3   ~/.vst3/
  CLAP   ~/.clap/

Windows
  VST3   C:\Program Files\Common Files\VST3\
  CLAP   C:\Program Files\Common Files\CLAP\
  Windows may warn about the app because it isn't signed: More info > Run anyway.

Mac (Apple silicon)
  VST3   ~/Library/Audio/Plug-Ins/VST3/
  CLAP   ~/Library/Audio/Plug-Ins/CLAP/
  The files aren't notarized by Apple, so macOS blocks them after a download. To allow
  them, open Terminal and run this on each file you copied, for example:
    xattr -dr com.apple.quarantine ~/Library/Audio/Plug-Ins/VST3/Alchemist.vst3
  Logic Pro and GarageBand use Audio Units only; Alchemist isn't one.

The app
  Play it from a MIDI keyboard, or from the computer keyboard: A to P on the home and top
  rows are the keys, Z and X change the octave. "Alchemist --help" in a terminal lists the
  audio and MIDI settings.

Presets you save are shared with Echoes Pro Studio when it's installed on the same computer.
Projects keep their samples inside them.

Free software under the GNU GPL, version 3 (LICENSE). It contains libraries, fonts and icons
by others, under the licences in the licences folder.
Source code: from whoever gave you this copy, or see https://github.com/bramble-apps
VST is a trademark of Steinberg Media Technologies GmbH.
