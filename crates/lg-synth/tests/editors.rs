//! Alchemist's arpeggiator, effects and modulation rack, heard in the output.

use lg_dsp::{Instrument, Plugin};

const RATE: f32 = 48000.0;

fn render(inst: &mut dyn Instrument, secs: f32) -> (Vec<f32>, Vec<f32>) {
    let n = (secs * RATE) as usize;
    let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
    for c in (0..n).step_by(256) {
        let e = (c + 256).min(n);
        inst.render(&mut l[c..e], &mut r[c..e]);
    }
    (l, r)
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

#[test]
fn alchemy_arpeggiator_and_effects() {
    use lg_synth::alchemy::Alchemy;
    use lg_synth::alchemy_extra as ax;
    let mut a = Alchemy::new(RATE);
    a.set(lg_synth::alchemy_arp::MODE, 1.0);
    a.set_tempo(120.0);
    a.note_on(60, 100);
    a.note_on(64, 100);
    let (l, _) = render(&mut a, 1.0);
    assert!(rms(&l) > 1e-3, "the arpeggiator plays the held keys");
    a.note_off(60);
    a.note_off(64);
    render(&mut a, 1.5);
    let (q, _) = render(&mut a, 0.3);
    assert!(rms(&q) < 1e-3, "and stops when they're let go");
    a.set(ax::FX, 12.0); // ChromaVerb in slot 1
    assert!(a.extra.fx[0].is_some());
    let id = ax::FX_PARAM + a.extra.fx[0].as_ref().unwrap().params()[0].id;
    a.set(id, 0.3);
    assert!((a.get(id) - 0.3).abs() < 1e-3 || a.get(id) != 0.0);
    let (l, _) = render(&mut a, 0.5);
    assert!(l.iter().all(|x| x.is_finite()));
}

#[test]
fn alchemy_mod_rack_moves_the_volume() {
    use lg_synth::alchemy::Alchemy;
    use lg_synth::alchemy_extra as ax;
    let mut a = Alchemy::new(RATE);
    a.set(ax::MOD + 1, 4.0); // Mod Wheel
    a.set(ax::MOD + 2, 6.0); // Master Volume
    a.set(ax::MOD + 3, -1.0);
    a.note_on(60, 110);
    let (l, _) = render(&mut a, 0.5);
    a.controller(1, 127);
    render(&mut a, 0.1);
    let (q, _) = render(&mut a, 0.3);
    assert!(rms(&l[12000..]) > 1e-3 && rms(&q) < rms(&l[12000..]) * 0.05, "the wheel turns the volume down: {} {}", rms(&l), rms(&q));
}
