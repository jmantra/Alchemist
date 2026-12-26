//! Alchemist as a VST3 and CLAP plug-in and an app of its own (src/main.rs). nice-plug speaks to
//! the DAW and is used in this crate only; the instrument is lg-synth's, the window lg-alchemy-ui's,
//! both shared with Echoes Pro Studio.

pub mod app;
mod audio;
mod auto;
mod core;
mod window;

use std::sync::Arc;

use nice_plug::prelude::*;
use nice_plug_egui::EguiEditor;

pub struct Alchemist {
    engine: audio::Engine,
    shared: Arc<core::Shared>,
    _worker: core::Worker,
    _keyboards: Option<app::Keyboards>,
}

impl Default for Alchemist {
    fn default() -> Self {
        let (shared, mut ends, worker) = core::new();
        let (keyboards, midi) = app::keyboards().unzip();
        ends.midi = midi;
        // (the sound the user saved as the default, if there is one)
        if let Some(set) = lg_alchemy_ui::settings::user_default("Alchemy").and_then(|p| lg_alchemy_ui::settings::read_setting(&p)) {
            shared.edit(|e| e.set(&set));
        }
        Alchemist { engine: audio::Engine::new(shared.clone(), ends), shared, _worker: worker, _keyboards: keyboards }
    }
}

impl Plugin for Alchemist {
    const NAME: &'static str = "Alchemist";
    const VENDOR: &'static str = "Bramble Apps";
    const URL: &'static str = "https://github.com/bramble-apps";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");
    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[AudioIOLayout { main_input_channels: None, main_output_channels: NonZeroU32::new(2), ..AudioIOLayout::const_default() }];
    const MIDI_INPUT: MidiConfig = MidiConfig::MidiCCs;
    const SAMPLE_ACCURATE_AUTOMATION: bool = true;
    type Editor = EguiEditor<window::Window>;
    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.shared.clone()
    }
    fn editor(&mut self, _: AsyncExecutor<Self>) -> Option<Self::Editor> {
        window::editor(self.shared.clone())
    }
    fn activate(&mut self, _: &AudioIOLayout, b: &BufferConfig, _: &mut impl ActivateContext<Self>) -> bool {
        self.engine.start(b.sample_rate);
        true
    }
    fn deactivate(&mut self) {
        self.shared.stop();
    }
    fn reset(&mut self) {
        self.engine.reset();
    }
    fn process(&mut self, buffer: &mut Buffer, _: &mut AuxiliaryBuffers, cx: &mut impl ProcessContext<Self>) -> ProcessStatus {
        let t = cx.transport();
        self.engine.begin(lg_dsp::Transport { beats: t.pos_beats.unwrap_or(0.0), bpm: t.tempo.filter(|b| *b > 0.0).unwrap_or(120.0), playing: t.playing && t.pos_beats.is_some() });
        let [l, r] = buffer.as_slice() else { return ProcessStatus::Normal };
        let n = l.len().min(r.len());
        let mut next = cx.next_event();
        let mut at = 0;
        while at < n {
            while let Some(e) = next.take_if(|e| e.timing() as usize <= at) {
                self.engine.event(e);
                next = cx.next_event();
            }
            let to = next.as_ref().map_or(n, |e| (e.timing() as usize).min(n));
            self.engine.render(&mut l[at..to], &mut r[at..to]);
            at = to;
        }
        // (events past the block's end, or in an empty one)
        while let Some(e) = next {
            self.engine.event(e);
            next = cx.next_event();
        }
        self.engine.end();
        // a latched arpeggiator is silent between its notes: the DAW mustn't take it for asleep
        ProcessStatus::KeepAlive
    }
}

impl ClapPlugin for Alchemist {
    const CLAP_ID: &'static str = "io.github.bramble_apps.Alchemist";
    const CLAP_DESCRIPTION: Option<&'static str> = Some("Four-source synthesizer");
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[ClapFeature::Instrument, ClapFeature::Synthesizer, ClapFeature::Stereo];
}

impl Vst3Plugin for Alchemist {
    const VST3_CLASS_ID: [u8; 16] = *b"BrmbleAlchemist1";
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] = &[Vst3SubCategory::Instrument, Vst3SubCategory::Synth, Vst3SubCategory::Stereo];
}

nice_export_clap!(Alchemist);
nice_export_vst3!(Alchemist);
