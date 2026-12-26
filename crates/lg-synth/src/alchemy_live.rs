//! Alchemist while a plug-in host drives it: a whole setting put in at once, and the parts the
//! audio thread may do (nothing here allocates or frees unless it says so).

use std::sync::Arc;

use super::*;
use crate::alchemy_fx::{FXR, RACKS, SLOTS, Unit3};
use crate::alchemy_zones::ZoneDoc;

/// Which effect slot (rack × SLOTS + slot) a parameter belongs to, when it's an effect's.
pub fn fx_unit(id: u32) -> Option<usize> {
    let k = id.checked_sub(FXR).filter(|k| *k < RACKS as u32 * 256)?;
    let slot = ((k % 256) / 24) as usize;
    (slot < SLOTS).then_some((k / 256) as usize * SLOTS + slot)
}

/// An effect as a slot's values describe it, ready to run. Allocates and may read a file.
pub fn build_unit(rate: f32, values: &[(u32, f32)]) -> Box<Unit3> {
    let k = |i: usize| values.get(i).map_or(0.0, |v| v.1);
    Box::new(Unit3::build(rate, k(0), &std::array::from_fn(|i| k(2 + i))))
}

impl Alchemy {
    /// Every parameter at once, as if each had been set in the parameters' order, without the
    /// changes one knob makes to another. Builds effects: not for the audio thread.
    pub fn restore(&mut self, values: &[(u32, f32)], transform: bool) {
        self.params.reset_defaults();
        for &(id, v) in values {
            self.params.set(id, v);
        }
        self.transform = transform;
        let params = &self.params;
        self.mods.read_all(&|i| params.get(i));
        self.mods_changed();
        let params = &self.params;
        self.arp_cfg.read_all(&|i| params.get(i));
        self.read_sarps();
        let params = &self.params;
        self.racks.read_all(&|i| params.get(i));
        self.update();
    }

    /// The sample rate it runs at.
    pub fn rate(&self) -> f32 {
        self.rate
    }

    /// The parameters that aren't at their defaults.
    pub fn changed(&self) -> Vec<(u32, f32)> {
        all_params().iter().map(|p| (p.id, self.params.get(p.id), p.default)).filter(|v| v.1.to_bits() != v.2.to_bits()).map(|v| (v.0, v.1)).collect()
    }

    /// Whether the Transform pad drives the Perform controls (else the controls themselves).
    pub fn transform_on(&self) -> bool {
        self.transform
    }

    /// A Perform or pad value another copy of this instrument moved by itself (the mod wheel, a
    /// keyswitched snapshot): taken as it is.
    pub fn follow(&mut self, id: u32, v: f32, transform: bool) {
        self.params.set(id, v);
        self.transform = transform;
        self.update();
    }

    /// Whether setting this parameter to `v` may build something (an effect, an impulse
    /// response): then the audio thread needs the unit from `build_unit` first.
    pub fn builds(&self, id: u32, v: f32) -> bool {
        if (crate::alchemy_extra::FX..crate::alchemy_extra::FX_PARAM).contains(&id) {
            return (id - crate::alchemy_extra::FX) % 10 == 0 && self.params.get(id).round() != v.round();
        }
        let Some(u) = fx_unit(id) else { return false };
        let f = ((id - FXR) % 256) % 24;
        let ty = self.params.get(crate::alchemy_fx::id(u / SLOTS, u % SLOTS, 0)).round();
        if f == 0 { ty != v.round() } else { ty == 3.0 && f >= 2 }
    }

    /// The values of an effect slot, for `build_unit` and `swap_unit`.
    pub fn unit_values(&self, unit: usize) -> Vec<(u32, f32)> {
        (0..2 + crate::alchemy_fx::KNOBS as u32).map(|k| crate::alchemy_fx::id(unit / SLOTS, unit % SLOTS, k)).map(|id| (id, self.params.get(id))).collect()
    }

    /// Every value, in the parameters' order.
    pub fn values(&self) -> &[f32] {
        self.params.values()
    }

    /// Keeps a value without acting on it (a copy that only answers what the values are).
    pub fn note_value(&mut self, id: u32, v: f32) {
        self.params.set(id, v);
    }

    /// Many values one after the other, with what one knob does to another (as `set` would), for a
    /// copy that never sounds: effects stay unbuilt, and the rest is worked out once at the end.
    pub fn note_all(&mut self, set: &[(u32, f32)]) {
        let mut routes = false;
        for &(id, v) in set {
            if self.builds(id, v) || !self.params.set(id, v) {
                self.params.set(id, v);
                continue;
            }
            if (crate::alchemy_mod::ROUTE..=14604).contains(&id) {
                routes = true;
                continue;
            }
            // (the envelope link asks which envelope the routes make the level's)
            if std::mem::take(&mut routes) {
                self.read_mods();
            }
            if id == 17 || id == 18 {
                self.transform = true;
            } else if let Some(k) = PERFORM_IDS.iter().position(|&x| x == id) {
                self.transform = false;
                if self.p(SNAP_UPDATE) >= 0.5 {
                    let n = nearest_snapshot(self.p(17), self.p(18));
                    self.params.set(snapv(n, k), v);
                }
            } else if (SNAPV..SNAPV + 128).contains(&id) {
                self.transform = true;
            }
            self.latch_turns_on(id, v);
            self.link_env(id, v);
        }
        self.read_mods();
        let params = &self.params;
        self.arp_cfg.read_all(&|i| params.get(i));
        self.read_sarps();
        self.update();
    }

    fn read_mods(&mut self) {
        let params = &self.params;
        self.mods.read_all(&|i| params.get(i));
        self.mods_changed();
    }

    /// Puts a prepared unit in and leaves the old one in the box, with the values it was made for.
    pub fn swap_unit(&mut self, unit: usize, new: &mut Unit3, ids: &[(u32, f32)]) {
        for &(id, v) in ids {
            self.params.set(id, v);
        }
        let params = &self.params;
        self.racks.swap(unit, new, &|i| params.get(i));
    }

    /// The zones and the sample the instrument plays now (kept elsewhere, letting go of them here
    /// frees nothing).
    pub fn held_sounds(&self) -> (Option<Arc<ZoneDoc>>, Option<Arc<(Vec<f32>, f32)>>) {
        (self.zdoc.clone(), self.sample.clone())
    }

    /// The granular sources' sample and the pitch (Hz) it has when played a frame per output
    /// frame; none: the built-in sound.
    pub fn set_sample(&mut self, s: Option<Arc<(Vec<f32>, f32)>>) {
        for v in &mut self.poly.voices {
            v.sample = s.clone();
        }
        self.sample = s;
    }

    /// Takes over from another instrument between two blocks: wheels, pedals, controllers, tempo
    /// and the song position (not its keys).
    pub fn carry_on_from(&mut self, o: &Alchemy) {
        (self.ch, self.ch.bend_up, self.ch.bend_down) = (o.ch, self.ch.bend_up, self.ch.bend_down);
        self.ch.update_bend();
        self.mg.cc = o.mg.cc;
        self.mg.beats = o.mg.beats;
        self.playing = o.playing;
        self.bpm = o.bpm;
        self.extra.set_tempo(o.bpm as f64);
        self.update();
    }

    /// One note's own expression (CLAP and VST3 note expression): tuning in semitones, pressure
    /// 0–1. `channel`: any when none.
    pub fn note_expression(&mut self, channel: Option<u8>, note: u8, e: Expression) {
        for v in &mut self.poly.voices {
            if !v.on || v.note != note || !v.held || channel.is_some_and(|c| v.chan != c) {
                continue;
            }
            match e {
                Expression::Tuning(st) => v.mpe_bend = st,
                Expression::Pressure(x) => v.pat = x.clamp(0.0, 1.0),
            }
        }
    }

    /// Whether anything sounds or is about to (keys, voices, arpeggiators, the pad's glide).
    pub fn busy(&self) -> bool {
        self.extra.held > 0 || self.pad_to.is_some() || !self.preview.is_empty() || self.poly.voices.iter().any(|v| v.on)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Expression {
    Tuning(f32),
    Pressure(f32),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alchemy_presets::{init_pairs, names, setting};

    /// Loading every preset over the one before: the quick way ends with the same values as one
    /// knob after the other.
    #[test]
    fn many_values_at_once_are_the_same_values() {
        let (mut a, mut b) = (Alchemy::new(48000.0), Alchemy::new(48000.0));
        for n in names() {
            let given: std::collections::HashMap<u32, f32> = setting(n).unwrap().into_iter().collect();
            let set: Vec<(u32, f32)> = init_pairs(all_params()).into_iter().map(|(id, v)| (id, given.get(&id).copied().unwrap_or(v))).filter(|(id, v)| a.params.get(*id) != *v).collect();
            for &(id, v) in &set {
                if a.builds(id, v) { a.note_value(id, v) } else { a.set(id, v) }
            }
            b.note_all(&set);
            assert_eq!(a.changed(), b.changed(), "{n}");
            assert_eq!(a.transform, b.transform, "{n}");
        }
    }

    /// Two keys at the same instant on an instrument that plays one note at a time.
    #[test]
    fn keys_struck_together_sound_on_mono_presets() {
        for n in names() {
            let mut a = Alchemy::new(48000.0);
            for (id, v) in setting(n).unwrap() {
                a.set(id, v);
            }
            a.note_on(48, 100);
            a.note_on(60, 100);
            let (mut l, mut r) = (vec![0.0; 24000], vec![0.0; 24000]);
            a.render(&mut l, &mut r);
            let p = l.iter().chain(&r).fold(0.0f32, |m, x| m.max(x.abs()));
            assert!(p > 1e-3, "{n}: {p}");
        }
    }

    /// The granular sources' sound has the key's pitch at every rate the engine and the sample
    /// may have.
    #[test]
    fn grains_keep_their_pitch_at_every_rate() {
        for (rate, sample) in [(44100.0, None), (48000.0, None), (96000.0, None), (48000.0, Some(44100.0)), (96000.0, Some(48000.0f32))] {
            let mut a = Alchemy::new(rate);
            // source A alone, granular, no velocity on the level
            for (id, v) in [(277, 1.0), (278, 0.0), (279, 0.0), (280, 0.0), (297, 0.0), (313, 1.0), (293, 0.0), (309, 0.0), (5, 0.0)] {
                a.set(id, v);
            }
            if let Some(sr) = sample {
                let w: Vec<f32> = (0..sr as usize).map(|i| (i as f32 / sr * 261.63 * std::f32::consts::TAU).sin()).collect();
                a.set_granular_sample(w, sr, 261.63);
            }
            a.note_on(69, 100);
            let mut l = vec![0.0; rate as usize];
            let mut r = l.clone();
            a.render(&mut l, &mut r);
            // (each grain starts at a phase of its own: the power over short windows)
            let level = |hz: f32| -> f64 {
                l[rate as usize / 4..].chunks_exact(rate as usize / 12).map(|w| {
                    let (mut re, mut im) = (0.0f64, 0.0f64);
                    for (i, x) in w.iter().enumerate() {
                        let t = i as f64 / rate as f64 * hz as f64 * std::f64::consts::TAU;
                        let win = 1.0 - (i as f64 / w.len() as f64 * std::f64::consts::TAU).cos();
                        re += *x as f64 * win * t.cos();
                        im += *x as f64 * win * t.sin();
                    }
                    re * re + im * im
                }).sum()
            };
            // (against a semitone below and above, and what a rate mix-up would give)
            for wrong in [1.0595, 0.9439, 48.0 / 44.1, 44.1 / 48.0, 0.5f32] {
                assert!(level(440.0) > level(440.0 * wrong) * 2.0, "{rate} {sample:?}: {} against {} at ×{wrong}", level(440.0), level(440.0 * wrong));
            }
        }
    }
}
