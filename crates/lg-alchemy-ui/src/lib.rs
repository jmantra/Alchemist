//! Alchemist's window (Browse, Simple, Advanced, the source edit window, the Import browser), and
//! the controls it's drawn with. Echoes Pro Studio and the Alchemist plug-in both show it, each
//! through its own `host::AlchemistHost`.
#![allow(clippy::too_many_arguments)]

pub mod host;
pub mod dialogs;
mod midifile;
pub mod settings;
pub mod params;

pub mod look;
pub mod theme;
pub mod glyphs;
pub mod menuscroll;
pub mod finescroll;
pub mod gesture;
pub mod widgets;
pub mod pane;

pub mod alchemywin;
pub mod alchemyrack;
pub mod alchemyedit;
pub mod alchemyadd;
pub mod alchemyspec;
pub mod alchemywarp;
pub mod alchfxdisp;
pub mod alchglobal;
pub mod alchimport;
pub mod alchlib;
pub mod alchperform;
pub mod alchpresets;
