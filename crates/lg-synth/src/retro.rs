//! The LFO shared with Echoes Pro Studio's Retro Synth (all that Alchemist uses of that file).

use crate::dsp::{self, Rng};

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Lfo {
    phase: f32,
    hold: f32,
    last: f32,
    target: f32,
}

impl Lfo {
    pub(crate) fn step(&mut self, wave: u8, inc: f32, rng: &mut Rng) -> f32 {
        let p = self.phase;
        let wrapped = {
            self.phase += inc;
            if self.phase >= 1.0 {
                self.phase -= 1.0;
                true
            } else {
                false
            }
        };
        match wave {
            0 => dsp::sin_cycles(p),
            1 => 1.0 - 4.0 * (p - 0.5).abs(),
            2 => 2.0 * p - 1.0,
            3 => 1.0 - 2.0 * p,
            4 => {
                if p < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
            5 => {
                if wrapped {
                    self.hold = rng.bipolar();
                }
                self.hold
            }
            _ => {
                if wrapped {
                    self.last = self.target;
                    self.target = rng.bipolar();
                }
                dsp::lerp(self.last, self.target, p)
            }
        }
    }
}
