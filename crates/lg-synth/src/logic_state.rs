//! Alchemy's saved sound, beside Alchemist's parameters: an embedded plain-text preset ("Key = value"
//! lines). `state` here is that text, with whatever comes before and after it.
//! The state is kept as loaded: a save patches only the controls whose value was changed since the
//! load, everything else stays byte for byte.
//! (The Alchemy part of Echoes Pro Studio's file of the same name.)

use lg_dsp::logicmap::Conv;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Alchemy,
}

#[derive(Clone, Copy, Debug)]
pub enum Loc {
    /// The text preset's `key = number` line; the first occurrence, or all of them (the performance Controls, repeated per section).
    Text(&'static str, bool),
    /// The text preset's n-th `key = number` line (source A–D, LFO n, AHDSR n…); `true`: only
    /// read while the line carries no modulation (a modulated base value isn't what sounds:
    /// the stand-in keeps its own, which follows Logic's default sound).
    Nth(&'static str, u8, bool),
}

/// One control: the Studio parameter, where Logic keeps it, the conversion (Logic's number -> Studio).
#[derive(Clone, Copy, Debug)]
pub struct Tie {
    pub id: u32,
    pub loc: Loc,
    pub conv: Conv,
}

const fn t(id: u32, loc: Loc, conv: Conv) -> Tie {
    Tie { id, loc, conv }
}

fn db60_in(x: f64) -> f64 {
    if x <= 1e-6 {
        -120.0
    } else {
        60.0 * x.log10()
    }
}
fn db60_out(db: f64) -> f64 {
    10f64.powf(db / 60.0)
}

use Conv::{Lin, Same};
use Loc::{Nth, Text};

pub fn ties(kind: Kind) -> &'static [Tie] {
    match kind {
        Kind::Alchemy => {
            static T: std::sync::OnceLock<Vec<Tie>> = std::sync::OnceLock::new();
            T.get_or_init(alchemy_ties)
        }
    }
}

fn leak(x: String) -> &'static str {
    Box::leak(x.into_boxed_str())
}

fn time20_in(x: f64) -> f64 {
    20.0 * x.clamp(0.0, 1.0).powf(5.75)
}
fn time20_out(s: f64) -> f64 {
    (s.max(0.0) / 20.0).powf(1.0 / 5.75)
}
fn hz_in(x: f64) -> f64 {
    0.02 * 11000f64.powf(x.clamp(0.0, 1.0))
}
fn hz_out(h: f64) -> f64 {
    (h.max(0.02) / 0.02).ln() / 11000f64.ln()
}

/// The source keys of the text preset (per source A–D, its n-th line): (key, read only
/// unmodulated, Logic -> Studio).
const PAN: Conv = Lin(2.0, -1.0);
const COARSE: Conv = Lin(72.0, -36.0);
const FINE: Conv = Lin(200.0, -100.0);

/// Alchemy's text preset -> Alchemist (ids: alchemy_params, alchemy_arp, the source filter block).
fn alchemy_ties() -> Vec<Tie> {
    use crate::alchemy_arp as arp;
    let mut v = Vec::new();
    let mut n = |id: u32, k: &'static str, i: u8, plain: bool, c: Conv| v.push(t(id, Nth(k, i, plain), c));
    for s in 0..4u8 {
        let u = s as u32;
        n(277 + u, "SOn", s, false, Same);
        n(19 + u, "SAmp", s, false, Same);
        n(23 + u, "SPan", s, true, PAN);
        n(27 + u, "STunCrs", s, true, COARSE);
        n(31 + u, "STunFin", s, false, FINE);
        n(35 + u, "SPos", s, true, Same);
        n(293 + u, "SAdOn", s, false, Same);
        n(297 + u, "SVAOn", s, false, Same);
        n(305 + u, "SNsOn", s, false, Same);
        n(309 + u, "SSpOn", s, false, Same);
        n(313 + u, "SGrOn", s, false, Same);
        n(204 + u, "SVAVol", s, true, Same);
        n(208 + u, "SVASym", s, true, Same);
        n(212 + u, "SVAPhas", s, true, Same);
        n(216 + u, "SVAUnis", s, true, Same);
        n(220 + u, "SVANOsc", s, true, Lin(7.0, 1.0));
        n(250 + u, "SVASync", s, true, Same);
        n(47 + u, "SGrDens", s, true, Same);
        for (k, (cut, res)) in [("SF1Cut", "SF1Res"), ("SF2Cut", "SF2Res"), ("SF3Cut", "SF3Res")].into_iter().enumerate() {
            n(51 + 8 * k as u32 + u, cut, s, true, Same);
            n(55 + 8 * k as u32 + u, res, s, true, Same);
        }
        let b = crate::alchemy::SRC_FILT + 16 * u;
        for k in 0..3u32 {
            n(b + k, leak(format!("SF{}On", k + 1)), s, false, Same);
            n(b + 5 + k, leak(format!("SF{}Drv", k + 1)), s, true, Same);
        }
        n(b + 8, "SFiPar", s, false, Same);
        n(crate::alchemy::WAIT + u, "SWait", s, true, Lin(2.0, 0.0));
    }
    // main filters
    for (id, k) in [(364, "F1On"), (366, "F1Fat"), (367, "F2On"), (369, "F2Fat")] {
        n(id, k, 0, false, Same);
    }
    for (id, k) in [(85, "F1Cut"), (86, "F1Res"), (87, "F1Drive"), (88, "F1FxMix"), (89, "F2Cut"), (90, "F2Res"), (91, "F2Drive"), (92, "F2FxMix"), (93, "FSerMix")] {
        n(id, k, 0, true, Same);
    }
    // master
    n(94, "Amp", 0, true, Same);
    n(95, "Pan", 0, true, PAN);
    n(96, "TuneCrs", 0, true, COARSE);
    n(97, "TuneFine", 0, true, FINE);
    n(98, "Porto", 0, true, Lin(2.0, 0.0));
    n(99, "Volume", 0, true, Conv::Fn(db60_in, db60_out));
    n(376, "NmVoices", 0, false, Same);
    n(391, "PbUp", 0, false, Same);
    n(396, "PbDown", 0, false, Lin(-1.0, 0.0));
    // AHDSR 1-2, LFO 1-7 (times and rates on Alchemy's 0..1 knob curves)
    for e in 0..2u8 {
        let u = e as u32;
        n(128 + u, "AhdAttck", e, true, Conv::Fn(time20_in, time20_out));
        n(130 + u, "AhdHold", e, true, Conv::Fn(time20_in, time20_out));
        n(132 + u, "AhdDecay", e, true, Conv::Fn(time20_in, time20_out));
        n(134 + u, "AhdSustn", e, true, Same);
        n(136 + u, "AhdRelse", e, true, Conv::Fn(time20_in, time20_out));
    }
    for l in 0..7u8 {
        let u = l as u32;
        n(100 + u, "LfoRate", l, true, Conv::Fn(hz_in, hz_out));
        n(107 + u, "LfoDelay", l, true, Conv::Fn(time20_in, time20_out));
        n(114 + u, "LfoAttck", l, true, Conv::Fn(time20_in, time20_out));
        n(121 + u, "LfoPhase", l, true, Same);
    }
    // arpeggiator (the main one: the first <arp> lines) and its first pattern's length
    n(arp::MODE, "ArpMode", 0, true, Lin(7.0, 0.0));
    n(arp::RATE, "ArpRate", 0, true, Lin((arp::RATES.len() - 1) as f64, 0.0));
    n(arp::SYNC, "ArpSync", 0, false, Same);
    n(arp::OCTAVE, "ArpOct", 0, true, Lin(3.0, 1.0));
    n(arp::LENGTH, "ArpSustn", 0, true, Same);
    n(arp::SWING, "ArpShuff", 0, true, Same);
    n(arp::NOTE_VEL, "ArpKVel", 0, true, Same);
    n(arp::SPLIT, "ArpSplit", 0, true, Lin(127.0, 0.0));
    n(arp::LATCH, "ArpLatch", 0, true, Lin(2.0, 0.0));
    n(arp::pat(0, 0), "arpNumSteps", 0, false, Same);
    // the performance Controls, X/Y pads and envelope knobs (every snapshot copy written)
    let perform = ["_Contrl1", "_Contrl2", "_Contrl3", "_Contrl4", "_Contrl5", "_Contrl6", "_Contrl7", "_Contrl8", "_XyPad1x", "_XyPad1y", "_XyPad2x", "_XyPad2y", "_EnvAtt", "_EnvDec", "_EnvSust", "_EnvRel"];
    for (k, key) in perform.into_iter().enumerate() {
        v.push(t(crate::alchemy::PERFORM_IDS[k], Text(key, true), Same));
    }
    v
}

// ---- the text preset ------------------------------------------------------------------

/// The byte ranges of the number after `key = ` on each line that starts with it.
pub(crate) fn text_numbers(s: &[u8], key: &str) -> Vec<(usize, usize)> {
    let pat = format!("{key} = ");
    let pat = pat.as_bytes();
    let mut out = Vec::new();
    let mut i = 1;
    while i + pat.len() < s.len() {
        if s[i - 1] == b'\n' && &s[i..i + pat.len()] == pat {
            let a = i + pat.len();
            let b = a + s[a..].iter().take_while(|c| c.is_ascii_digit() || matches!(**c, b'.' | b'-')).count();
            if b > a {
                out.push((a, b));
            }
        }
        i += 1;
    }
    out
}

fn text_get(s: &[u8], key: &str) -> Option<f32> {
    let (a, b) = *text_numbers(s, key).first()?;
    std::str::from_utf8(&s[a..b]).ok()?.parse().ok()
}

/// A `key = value` line carries modulation: `value depth count` with count > 0.
fn modulated(s: &[u8], b: usize) -> bool {
    let end = s[b..].iter().position(|&c| c == b'\r' || c == b'\n').map_or(s.len(), |e| b + e);
    let rest = std::str::from_utf8(&s[b..end]).unwrap_or("");
    rest.split_whitespace().nth(1).and_then(|c| c.parse::<u32>().ok()).is_some_and(|c| c > 0)
}

pub fn text_nth(s: &[u8], key: &str, n: u8, plain: bool) -> Option<f32> {
    let (a, b) = *text_numbers(s, key).get(n as usize)?;
    if plain && modulated(s, b) {
        return None;
    }
    std::str::from_utf8(&s[a..b]).ok()?.parse().ok()
}

/// The n-th `key = text` line's text (SFile, SVAShpe).
pub fn text_value(s: &[u8], key: &str, n: usize) -> Option<String> {
    let pat = format!("\n{key} = ");
    let mut from = 0;
    let mut k = 0;
    while let Some(p) = s[from..].windows(pat.len()).position(|w| w == pat.as_bytes()) {
        let a = from + p + pat.len();
        if k == n {
            let e = s[a..].iter().position(|&c| c == b'\r' || c == b'\n').map_or(s.len(), |e| a + e);
            return Some(String::from_utf8_lossy(&s[a..e]).into_owned());
        }
        k += 1;
        from = a;
    }
    None
}

fn text_put(s: &mut [u8], key: &str, all: bool, v: f64) -> bool {
    let spots = text_numbers(s, key);
    put_spots(s, &spots[..if all { spots.len() } else { spots.len().min(1) }], v)
}

fn put_spots(s: &mut [u8], spots: &[(usize, usize)], v: f64) -> bool {
    let mut done = false;
    for &(a, b) in spots {
        let dec = s[a..b].iter().position(|&c| c == b'.').map_or(0, |p| b - a - p - 1);
        let f = format!("{:.*}", dec, v);
        if f.len() == b - a {
            s[a..b].copy_from_slice(f.as_bytes());
            done = true;
        }
    }
    done
}

// ---- load / save ---------------------------------------------------------------------------

fn raw_get(s: &[u8], loc: Loc) -> Option<f32> {
    match loc {
        Text(k, _) => text_get(s, k),
        Nth(k, n, plain) => text_nth(s, k, n, plain),
    }
}

fn raw_put(s: &mut [u8], loc: Loc, raw: f32) -> bool {
    match loc {
        Text(k, all) => text_put(s, k, all, raw as f64),
        Nth(k, n, _) => {
            let spots = text_numbers(s, k);
            spots.get(n as usize).is_some_and(|&x| put_spots(s, &[x], raw as f64))
        }
    }
}

/// A loaded state and the Studio value each tie had once loaded.
#[derive(Clone, Debug)]
pub struct LogicState {
    kind: Kind,
    seen: Vec<Option<u32>>,
    /// Alchemy: the structured settings (routes, MSEG, arp lanes, effects) as loaded (logic_alch).
    alch: Vec<u32>,
}

impl LogicState {
    /// Sets the Studio parameters from Logic's state (`set`), then notes what they read back as (`get`).
    pub fn load(kind: Kind, state: &[u8], mut set: impl FnMut(u32, f32), get: impl Fn(u32) -> f32) -> LogicState {
        let ties = ties(kind);
        let mut seen = Vec::with_capacity(ties.len());
        for tie in ties {
            match raw_get(state, tie.loc) {
                Some(x) => {
                    set(tie.id, tie.conv.to_studio(x));
                    seen.push(Some(get(tie.id).to_bits()));
                }
                None => seen.push(None),
            }
        }
        LogicState { kind, seen, alch: Vec::new() }
    }

    /// Notes the loaded values again (after the stand-in filled in what Logic's state can't give it).
    pub fn resnap(&mut self, get: impl Fn(u32) -> f32) {
        for (k, tie) in ties(self.kind).iter().enumerate() {
            if let Some(v) = self.seen.get_mut(k).and_then(|x| x.as_mut()) {
                *v = get(tie.id).to_bits();
            }
        }
    }

    /// `state` with each tied control whose Studio value changed since the load written; every other byte as it was.
    pub fn save(&self, state: &[u8], get: impl Fn(u32) -> f32) -> Vec<u8> {
        let mut out = state.to_vec();
        for (k, tie) in ties(self.kind).iter().enumerate() {
            let v = get(tie.id);
            if self.seen.get(k).copied().flatten().map_or(true, |s| s == v.to_bits()) {
                continue;
            }
            raw_put(&mut out, tie.loc, tie.conv.to_logic(v));
        }
        if !self.alch.is_empty() {
            out = crate::logic_alch::save(&out, &self.alch, &get);
        }
        out
    }
}

// ---- the stand-in side ---------------------------------------------------------------------

/// Loads Alchemy's `state` into the stand-in `p`.
pub fn apply<P: lg_dsp::Instrument + ?Sized>(p: &mut P, kind: Kind, state: &[u8]) -> LogicState {
    let cell = std::cell::RefCell::new(p);
    let mut ls = LogicState::load(
        kind,
        state,
        |id, v| {
            let mut p = cell.borrow_mut();
            if p.params().iter().any(|q| q.id == id) {
                p.set(id, v);
            }
        },
        |id| cell.borrow().get(id),
    );
    alchemy_sources(state, |id, v| cell.borrow_mut().set(id, v));
    let have: std::collections::HashSet<u32> = cell.borrow().params().iter().map(|q| q.id).collect();
    crate::logic_alch::load(state, &mut |id, v| {
        if have.contains(&id) {
            cell.borrow_mut().set(id, v);
        }
    });
    // (what the stand-in plays in place of a missing sample isn't an edit)
    ls.resnap(|id| cell.borrow().get(id));
    ls.alch = crate::logic_alch::snapshot(&|id| cell.borrow().get(id));
    ls
}

/// A sample file the text preset names is on this computer (as saved, or under the imported
/// library's roots).
fn sample_here(file: &str, data_loc: Option<&str>) -> bool {
    let p = std::path::Path::new(file);
    p.is_file() || data_loc.is_some_and(|d| std::path::Path::new(d).join(file).is_file()) || crate::sampler::reroot(p).is_some()
}

/// Alchemy's sources beyond their numbers: each VA wave by its file's name (Saw.raw -> Saw), and
/// never a silent source: one switched on with no element running here (none on, or only the
/// spectral / granular elements of a sample that isn't on this computer) plays Alchemist's VA
/// oscillator, the closest built-in source.
fn alchemy_sources(state: &[u8], mut set: impl FnMut(u32, f32)) {
    let on = |k: &str, s: u8| text_nth(state, k, s, false).is_some_and(|x| x >= 0.5);
    let data_loc = text_value(state, "DataLoc", 0);
    for s in 0..4u8 {
        let u = s as u32;
        if let Some(shape) = text_value(state, "SVAShpe", s as usize) {
            let stem = std::path::Path::new(&shape).file_stem().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
            let names = crate::alchemy::VA_SHAPES;
            if let Some(i) = names.iter().position(|n| n.to_lowercase() == stem).or_else(|| names.iter().position(|n| !stem.is_empty() && n.to_lowercase().contains(&stem))) {
                set(301 + u, i as f32);
            }
        }
        if !on("SOn", s) || on("SAdOn", s) || on("SVAOn", s) || on("SNsOn", s) {
            continue;
        }
        let file = text_value(state, "SFile", s as usize).unwrap_or_default();
        let sampled = on("SSpOn", s) || on("SGrOn", s);
        if sampled && !file.trim().is_empty() && sample_here(file.trim(), data_loc.as_deref()) {
            continue;
        }
        set(297 + u, 1.0);
        if sampled {
            set(309 + u, 0.0);
            set(313 + u, 0.0);
        }
    }
}

/// Logic's state for the stand-in's values: `p` freshly loaded from `state` (apply), then
/// `edits` made; the edited controls patched into `state`, every other byte as it was.
pub fn resave<P: lg_dsp::Instrument + ?Sized>(p: &mut P, kind: Kind, state: &[u8], edits: &[(u32, f32)]) -> Vec<u8> {
    let ls = apply(p, kind, state);
    for &(id, v) in edits {
        p.set(id, v);
    }
    ls.save(state, |id| p.get(id))
}
