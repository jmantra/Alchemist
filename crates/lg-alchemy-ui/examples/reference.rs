//! Checks that a change leaves Alchemist's sound as it was, sample for sample: every factory
//! preset played at three sample rates, imported audio analysed and played, pitch and tempo
//! detection.
//!   reference write DIR            the renders of this build, one file each
//!   reference compare DIR          this build against them (exit code 1 when something differs)
use lg_dsp::{Instrument, Plugin};
use lg_synth::alchemy::Alchemy;
use std::path::Path;

/// Six seconds: a held chord, the wheel, a bend, more keys, a legato line, all let go, the tail.
fn play(a: &mut Alchemy, rate: f32) -> Vec<f32> {
    let block = 256;
    let at = |s: f32| (s * rate / block as f32) as usize;
    let mut keys: Vec<(usize, bool, u8)> = Vec::new();
    for p in [48u8, 55, 60, 64] {
        keys.extend([(0, true, p), (at(1.5), false, p)]);
    }
    for (i, p) in [62u8, 65, 69, 74].into_iter().enumerate() {
        keys.extend([(at(1.8 + i as f32 * 0.35), true, p), (at(2.3 + i as f32 * 0.35), false, p)]);
    }
    keys.extend([(at(3.6), true, 36), (at(3.6), true, 84), (at(4.4), false, 36), (at(4.4), false, 84)]);
    a.set_tempo(120.0);
    let mut out = Vec::new();
    for k in 0..at(6.0) {
        for &(_, on, p) in keys.iter().filter(|e| e.0 == k) {
            if on { a.note_on(p, 60 + p % 60) } else { a.note_off(p) }
        }
        if k == at(0.7) {
            a.controller(1, 90);
        }
        if k == at(1.0) {
            a.pitch_bend(3000);
        }
        if k == at(1.3) {
            a.pitch_bend(0);
            a.controller(1, 0);
        }
        let (mut l, mut r) = (vec![0.0f32; block], vec![0.0f32; block]);
        a.render(&mut l, &mut r);
        out.extend(l.iter().zip(&r).flat_map(|(l, r)| [*l, *r]));
    }
    out
}

/// A plucked, slightly detuned stereo tone at 440 Hz with a click on each beat of 100 BPM.
fn recording() -> lg_synth::wav::Audio {
    let rate = 44100u32;
    let n = rate as usize * 5;
    let ch = |det: f32, pan: f32| -> Vec<f32> {
        (0..n)
            .map(|i| {
                let t = i as f32 / rate as f32;
                let beat = t % 0.6;
                let tone: f32 = (1..9).map(|h| (t * 440.0 * det * h as f32 * std::f32::consts::TAU).sin() / h as f32 * (-beat * h as f32).exp()).sum();
                let click = if beat < 0.004 { ((i * 7919 % 1000) as f32 / 500.0 - 1.0) * 0.6 } else { 0.0 };
                (tone * 0.25 + click) * pan
            })
            .collect()
    };
    lg_synth::wav::Audio { rate, channels: vec![ch(1.0, 1.0), ch(1.001, 0.7)], loop_points: None, root: None }
}

fn bytes(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

fn renders(mut each: impl FnMut(String, Vec<u8>)) {
    for name in lg_synth::alchemy_presets::names() {
        let set = lg_synth::alchemy_presets::setting(name).unwrap();
        for rate in [44100.0f32, 48000.0, 96000.0] {
            let mut a = Alchemy::new(rate);
            for &(id, v) in &set {
                a.set(id, v);
            }
            each(format!("{}-{}.f32", name.replace(' ', "_"), rate as u32), bytes(&play(&mut a, rate)));
        }
    }
    let au = recording();
    for mode in 0..3 {
        for formant in [false, true] {
            let r = lg_alchemy_ui::alchimport::analyse(&au, mode, formant);
            each(format!("analysis-{mode}-{formant}.txt"), format!("{:?}\n{:?}\n{:?}", r.add, r.spec, r.formant).into_bytes());
        }
    }
    let mut a = Alchemy::new(48000.0);
    lg_alchemy_ui::alchemywin::apply(&au, &mut a);
    for (id, v) in [(277, 1.0), (278, 0.0), (279, 0.0), (280, 0.0), (297, 0.0), (313, 1.0), (293, 0.0), (309, 0.0)] {
        a.set(id, v);
    }
    each("granular-import.f32".into(), bytes(&play(&mut a, 48000.0)));
    each("tempo.txt".into(), format!("{:?}", lg_synth::quick::detect_tempo(&au)).into_bytes());
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (Some(what), Some(dir)) = (args.get(1), args.get(2).map(Path::new)) else {
        eprintln!("reference write|compare DIR");
        std::process::exit(2);
    };
    let (mut n, mut bad, mut silent) = (0, 0, 0);
    if what == "write" {
        std::fs::create_dir_all(dir).unwrap();
    }
    renders(|name, data| {
        n += 1;
        if name.ends_with(".f32") && data.iter().all(|b| *b == 0) {
            println!("silent: {name}");
            silent += 1;
        }
        if what == "write" {
            std::fs::write(dir.join(&name), &data).unwrap();
        } else if std::fs::read(dir.join(&name)).ok().as_deref() != Some(&data[..]) {
            println!("differs: {name}");
            bad += 1;
        }
    });
    println!("{n} renders, {bad} differ, {silent} silent");
    std::process::exit((bad > 0) as i32);
}
