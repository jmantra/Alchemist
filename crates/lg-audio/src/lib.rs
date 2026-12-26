//! Audio files and their analysis, for Alchemist's imports: pure Rust. (A part of Echoes Pro
//! Studio's crate of the same name; the modules here are the same files.)
//!
//! - [`file`]: WAV and AIFF/AIFC read and written as they were (rate, channels, bit depth),
//!   unknown chunks kept;
//! - [`transients`]: onsets (spectral flux, peak picking, sample-accurate placement);
//! - [`tempo`]: tempo, beats, downbeats and meter, constant or variable, with its [`hints`];
//! - [`stretch`]: WSOLA time stretch, pitch shift and piecewise warping, and a YIN pitch detector;
//! - [`caf`]: Core Audio Format files (linear PCM, µ-law, A-law, AAC-LC and Apple Lossless
//!   through Symphonia).

pub mod caf;
mod fft;
pub mod file;
pub mod hints;
pub mod stretch;
pub mod tempo;
pub mod transients;

pub use file::{AudioFile, Format};
