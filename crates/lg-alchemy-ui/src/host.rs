//! What Alchemist's window needs from the program it's in: Echoes Pro Studio (lg-app's
//! alchhost.rs) or the plug-in and app (crates/alchemist-plugin). The window reads values and
//! live positions, and hands back every change; the host keeps the undo list and owns the sound.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use lg_dsp::Param;
use lg_synth::alchemy::Alchemy;
use lg_synth::alchemy_extra::FX_SLOTS;
use lg_synth::alchemy_zones::ZoneDoc;

use crate::alchemyrack::Live;
use crate::pane::{Pane, Skin};

/// The imported sound of the granular sources and the file it came from.
pub type SourceAudio = (PathBuf, Arc<lg_synth::wav::Audio>);

/// An effect's parameters and their values now.
pub type FxValues = Option<(Vec<Param>, Vec<f32>)>;

/// What the displays follow, read from the sounding instrument.
#[derive(Clone, Default)]
pub struct Meters {
    pub live: Live,
    /// The newest zone voice of the source asked for: (group, zone, frame).
    pub zone: Option<(usize, usize, f64)>,
    /// Each source's newest additive / spectral and granular play position.
    pub data: [Option<f32>; 4],
    pub grain: [Option<f32>; 4],
}

impl Meters {
    /// The meters of a running instrument; `src`: the source whose zones are shown.
    pub fn read(a: &Alchemy, src: usize) -> Meters {
        Meters {
            live: Live { levels: a.mg.levels, perform: a.mg.perform, envf: a.mg.envf, lfo: std::array::from_fn(|i| a.lfo_phase(i)) },
            zone: a.zone_position(src),
            data: std::array::from_fn(|k| a.data_position(k)),
            grain: std::array::from_fn(|k| a.grain_position(k)),
        }
    }
}

/// The effect slots' own parameters, read from an instrument.
pub fn read_fx(a: &Alchemy) -> Vec<FxValues> {
    (0..FX_SLOTS).map(|s| a.extra.fx[s].as_ref().map(|f| {
        let p = f.params().to_vec();
        let v = p.iter().map(|x| f.get(x.id)).collect();
        (p, v)
    })).collect()
}

/// A sound played from the edit window, outside the keys.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Audition {
    /// (source, note, velocity)
    Key(usize, u8, u8),
    /// (source, group, zone)
    Zone(usize, usize, usize),
    Stop,
}

/// The panel the window draws this frame.
pub struct Frame<'a> {
    pub size: egui::Vec2,
    pub skin: Skin,
    /// The extended parameters (under the window's disclosure triangle).
    pub ext: &'a [u32],
}

pub trait AlchemistHost {
    /// This instance (stable: a finished import or dialog finds its way back by it).
    fn key(&self) -> u64;
    /// The instance's number in the controls' ids.
    fn index(&self) -> usize;

    fn values(&self) -> (&[Param], &[f32]);
    fn set_params(&mut self, set: &[(u32, f32)]);
    fn meters(&mut self, src: usize) -> Meters;
    fn fx(&mut self) -> Vec<FxValues>;

    /// The sample zones and the additive, spectral and formant data.
    fn zones(&self) -> ZoneDoc;
    fn set_zones(&mut self, doc: ZoneDoc);
    fn audio(&self) -> Option<SourceAudio>;
    fn set_audio(&mut self, audio: Option<SourceAudio>);
    /// After an import: the running instrument gets the audio, zones and values again.
    fn reload(&mut self);

    fn preset_name(&self) -> String;
    fn set_preset_name(&mut self, name: &str);
    /// The user's name for the presets they save.
    fn artist(&self) -> String {
        String::new()
    }

    /// Before a change: the state as it is goes on the undo list.
    fn checkpoint(&mut self, what: &str);
    /// The same, once for a whole drag.
    fn checkpoint_once(&mut self, ctx: &egui::Context, what: &str);
    fn undo(&mut self) -> bool;
    fn redo(&mut self) -> bool;
    /// The undo steps, oldest first.
    fn history(&self) -> Vec<String>;

    /// A message for the user.
    fn tell(&mut self, message: String);
    fn audition(&mut self, a: Audition);
    /// Plays an audio file as it is (the Import browser's Preview).
    fn preview_file(&mut self, file: &Path);
    /// The notes played since the last call (Select MIDI, Learn).
    fn take_notes(&mut self) -> Vec<u8>;
    /// Files dropped on the window this frame, and where.
    fn take_dropped(&mut self, ctx: &egui::Context) -> (Vec<PathBuf>, Option<egui::Pos2>);
    fn dragging_files(&self, ctx: &egui::Context) -> bool;

    /// Shows the panel in the host's own window: calls `body` with it, applies the values it
    /// changed, and returns the actions it asked for.
    fn frame(&mut self, ctx: &egui::Context, f: &Frame, body: &mut dyn FnMut(&mut Pane)) -> Vec<String>;
}

/// An installed Logic sound library the user has imported into Studio: its root and its Alchemy
/// folders (relative to it).
#[derive(Clone, Debug, Default)]
pub struct SoundLibrary {
    pub root: PathBuf,
    pub alchemy: Vec<PathBuf>,
}

static LIBRARY: std::sync::OnceLock<fn() -> Option<SoundLibrary>> = std::sync::OnceLock::new();

/// Tells the preset library and the Import browser where the user's sound library is.
pub fn set_library(f: fn() -> Option<SoundLibrary>) {
    let _ = LIBRARY.set(f);
}

pub fn library() -> Option<SoundLibrary> {
    LIBRARY.get().and_then(|f| f())
}
