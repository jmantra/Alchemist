//! Alchemist's engine: four sources (virtual analog, additive, spectral, granular and sampled),
//! filters, modulation, arpeggiator, effects, Perform knobs and the Transform pad, written from
//! scratch, with its own factory presets.
//!
//! This is the Alchemist part of Echoes Pro Studio's crate of the same name. `sampler*`, `quick` and
//! `wav` read the user's sample files (WAV, AIFF, CAF, FLAC, SFZ, SoundFont, EXS) for imports.

pub mod alchemy;
pub mod alchemy_add;
pub mod alchemy_arp;
pub mod alchemy_extra;
pub mod alchemy_filter;
pub mod alchemy_formant;
pub mod alchemy_fx;
pub mod alchemy_gran;
pub mod alchemy_maxsize;
pub mod alchemy_mdata;
pub mod alchemy_mod;
pub mod alchemy_names;
pub mod alchemy_osc;
pub mod alchemy_partials;
pub mod alchemy_pitch;
pub mod alchemy_presets;
pub mod alchemy_spec;
pub mod alchemy_srcmod;
pub mod alchemy_state;
pub mod alchemy_vawaves;
pub mod alchemy_zones;
pub mod arp;
pub mod dsp;
pub mod logic_alch;
pub mod logic_fx_map;
pub mod logic_state;
pub mod poly;
pub mod quick;
pub mod sample_alchemy_an;
pub mod sampler;
pub mod sampler_doc;
pub mod sampler_stream;
pub mod sampler_synth;
pub mod sampler_tail;
pub mod surround_place;
pub mod wav;
mod retro;

/// The engine's name in both programs.
pub const NAME_ALCHEMY: &str = "Alchemist";
