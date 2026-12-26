//! Alchemist's whole sound as bytes, for the plug-in's state in a DAW project: the changed
//! parameters, the preset's name, the zones and rules, and the sounds themselves (samples,
//! additive, spectral and formant data), so a project opens without the original files.
//!
//! Two blocks: `settings` (small, written every time the DAW asks) and `sounds` (large, written
//! again only when `Pool::same` says it changed). Each is a header — "ALCHMIST", a format version —
//! then deflated chunks: a four-letter tag, a length, the data. A reader skips tags it doesn't
//! know, so newer versions may add chunks; `VERSION` goes up only when an old reader would get the
//! sound wrong.

use std::io::{Read as _, Write as _};
use std::path::PathBuf;
use std::sync::Arc;

use crate::alchemy_add::{AddData, Pt};
use crate::alchemy_formant::FormantData;
use crate::alchemy_spec::{BINS, SpecData};
use crate::alchemy_zones::{Cond, Ctrl, Group, Ks, Rule, RuleLine, ZAudio, Zone, ZoneDoc};
use crate::wav::Audio;

pub const VERSION: u16 = 1;
const MAGIC: &[u8; 8] = b"ALCHMIST";
/// The most a block may unpack to: a damaged one can't fill the memory.
const LIMIT: u64 = 4 << 30;

#[derive(Clone, Debug, Default)]
pub struct State {
    pub name: String,
    /// The parameters that aren't at their defaults, and whether the Transform pad drives the
    /// Perform controls.
    pub values: Vec<(u32, f32)>,
    pub transform: bool,
    pub zones: ZoneDoc,
    /// The granular sources' sample and its file.
    pub audio: Option<(PathBuf, Arc<Audio>)>,
}

/// The sounds of a state, each once; the settings refer to them by number.
#[derive(Clone, Default)]
pub struct Pool {
    audio: Vec<Arc<ZAudio>>,
    add: Vec<Arc<AddData>>,
    spec: Vec<Arc<SpecData>>,
    formant: Vec<Arc<FormantData>>,
    grain: Option<Arc<Audio>>,
}

fn number<T>(v: &mut Vec<Arc<T>>, x: &Option<Arc<T>>) -> u32 {
    let Some(x) = x else { return u32::MAX };
    match v.iter().position(|y| Arc::ptr_eq(x, y)) {
        Some(i) => i as u32,
        None => {
            v.push(x.clone());
            v.len() as u32 - 1
        }
    }
}

impl Pool {
    /// The same sounds, still in place (nothing to write again).
    pub fn same(&self, o: &Pool) -> bool {
        fn eq<T>(a: &[Arc<T>], b: &[Arc<T>]) -> bool {
            a.len() == b.len() && a.iter().zip(b).all(|(x, y)| Arc::ptr_eq(x, y))
        }
        eq(&self.audio, &o.audio)
            && eq(&self.add, &o.add)
            && eq(&self.spec, &o.spec)
            && eq(&self.formant, &o.formant)
            && match (&self.grain, &o.grain) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (a, b) => a.is_none() && b.is_none(),
            }
    }
    pub fn is_empty(&self) -> bool {
        self.audio.is_empty() && self.add.is_empty() && self.spec.is_empty() && self.formant.is_empty() && self.grain.is_none()
    }

    /// The `sounds` block.
    pub fn write(&self) -> Vec<u8> {
        let mut w = Chunks::new();
        for a in &self.audio {
            w.chunk(b"AUDI", |b| {
                b.f32(a.rate);
                b.u32(a.ch.len() as u32);
                a.ch.iter().for_each(|c| b.samples(c));
            });
        }
        for a in &self.add {
            w.chunk(b"ADDI", |b| {
                b.f32(a.f0);
                b.u8(a.root);
                b.floats(&a.phase);
                b.floats(&a.markers);
                b.u32(a.partials.len() as u32);
                for p in &a.partials {
                    b.floats(&p.iter().flat_map(|q| [q.t, q.amp, q.tune, q.pan]).collect::<Vec<_>>());
                }
            });
        }
        for a in &self.spec {
            w.chunk(b"SPEC", |b| {
                b.u32(a.cols as u32);
                b.u32(BINS as u32);
                b.u8(a.root);
                b.floats(&a.markers);
                b.samples(&a.l);
                b.samples(&a.r);
                b.samples(&a.phase);
                b.u8(a.mask.is_some() as u8);
                b.samples(a.mask.as_deref().unwrap_or(&[]));
            });
        }
        for a in &self.formant {
            w.chunk(b"FORM", |b| {
                b.f32(a.hop);
                b.u32(crate::alchemy_formant::NB as u32);
                b.samples(&a.frames.concat());
            });
        }
        if let Some(a) = &self.grain {
            w.chunk(b"GRAN", |b| {
                b.u32(a.rate);
                b.u8(a.root.map_or(255, |r| r.min(127)));
                b.u8(a.loop_points.is_some() as u8);
                let (s, e) = a.loop_points.unwrap_or_default();
                b.u32(s);
                b.u32(e);
                b.u32(a.channels.len() as u32);
                a.channels.iter().for_each(|c| b.samples(c));
            });
        }
        w.finish()
    }

    fn read(bytes: &[u8]) -> Result<Pool, String> {
        let mut p = Pool::default();
        for (tag, data) in chunks(bytes)? {
            let mut b = R(&data);
            match &tag {
                b"AUDI" => {
                    let rate = b.f32()?;
                    let n = b.u32()?;
                    let ch = (0..n).map(|_| b.samples()).collect::<Result<Vec<_>, _>>()?;
                    let len = ch.first().map_or(0, |c| c.len());
                    if len == 0 || rate <= 0.0 || ch.iter().any(|c| c.len() != len) {
                        return Err("a sample is damaged".into());
                    }
                    p.audio.push(Arc::new(ZAudio { ch, rate }));
                }
                b"ADDI" => {
                    let (f0, root, phase, markers) = (b.f32()?, b.u8()?.min(127), b.floats()?, b.floats()?);
                    let n = b.u32()?;
                    let partials = (0..n).map(|_| Ok(b.floats()?.chunks_exact(4).map(|q| Pt { t: q[0], amp: q[1], tune: q[2], pan: q[3] }).collect())).collect::<Result<Vec<Vec<Pt>>, String>>()?;
                    if phase.len() != partials.len() && !phase.is_empty() {
                        return Err("the additive data is damaged".into());
                    }
                    p.add.push(Arc::new(AddData { partials, phase, f0, root, markers }));
                }
                b"SPEC" => {
                    let (cols, bins, root, markers) = (b.u32()? as usize, b.u32()? as usize, b.u8()?.min(127), b.floats()?);
                    let (l, r, phase) = (b.samples()?, b.samples()?, b.samples()?);
                    let masked = b.u8()? != 0;
                    let mask = Some(b.samples()?).filter(|_| masked);
                    let n = cols.saturating_mul(BINS);
                    if bins != BINS || l.len() != n || r.len() != n || !(phase.is_empty() || phase.len() == n) || mask.as_ref().is_some_and(|m| m.len() != n) {
                        return Err("the spectral data is damaged".into());
                    }
                    p.spec.push(Arc::new(SpecData { cols, l, r, root, mask, markers, phase }));
                }
                b"FORM" => {
                    const NB: usize = crate::alchemy_formant::NB;
                    let (hop, nb, v) = (b.f32()?, b.u32()? as usize, b.samples()?);
                    if nb != NB || !v.len().is_multiple_of(NB) || hop <= 0.0 {
                        return Err("the formant data is damaged".into());
                    }
                    p.formant.push(Arc::new(FormantData { hop, frames: v.chunks_exact(NB).map(|c| std::array::from_fn(|i| c[i])).collect() }));
                }
                b"GRAN" => {
                    let (rate, root, looped, s, e) = (b.u32()?, b.u8()?, b.u8()? != 0, b.u32()?, b.u32()?);
                    let n = b.u32()?;
                    let channels = (0..n).map(|_| b.samples()).collect::<Result<Vec<_>, _>>()?;
                    if rate == 0 || channels.first().is_none_or(|c| c.is_empty() || channels.iter().any(|d| d.len() != c.len())) {
                        return Err("the granular sample is damaged".into());
                    }
                    p.grain = Some(Arc::new(Audio { rate, channels, loop_points: looped.then_some((s, e)), root: (root < 128).then_some(root) }));
                }
                _ => {}
            }
        }
        Ok(p)
    }
}

impl State {
    pub fn pool(&self) -> Pool {
        self.numbered().0
    }

    /// The sounds, and each source's numbers in them: (additive, spectral, formant, zones').
    fn numbered(&self) -> (Pool, Vec<([u32; 3], Vec<u32>)>) {
        let mut p = Pool { grain: self.audio.as_ref().map(|a| a.1.clone()), ..Default::default() };
        let v = self.zones.src.iter().map(|s| {
            let k = [number(&mut p.add, &s.add), number(&mut p.spec, &s.spec), number(&mut p.formant, &s.formant)];
            (k, s.groups.iter().flat_map(|g| &g.zones).map(|z| number(&mut p.audio, &z.audio)).collect())
        }).collect();
        (p, v)
    }

    /// The `settings` block.
    pub fn write(&self) -> Vec<u8> {
        let mut w = Chunks::new();
        w.chunk(b"NAME", |b| b.text(&self.name));
        w.chunk(b"VALS", |b| {
            b.u8(self.transform as u8);
            b.u32(self.values.len() as u32);
            for &(id, v) in &self.values {
                b.u32(id);
                b.f32(v);
            }
        });
        if let Some((path, _)) = &self.audio {
            w.chunk(b"GRNF", |b| b.text(&path.to_string_lossy()));
        }
        for (i, (s, (data, audio))) in self.zones.src.iter().zip(self.numbered().1).enumerate() {
            if s.groups.is_empty() && data == [u32::MAX; 3] && s.path.is_none() {
                continue;
            }
            w.chunk(b"SRCE", |b| {
                b.u8(i as u8);
                data.iter().for_each(|k| b.u32(*k));
                b.opt_path(&s.path);
                b.u32(s.groups.len() as u32);
                let mut audio = audio.into_iter();
                for g in &s.groups {
                    b.text(&g.name);
                    b.u8(g.trigger);
                    b.f32(g.fade);
                    b.u8(g.poly);
                    b.u32(g.rules.len() as u32);
                    g.rules.iter().for_each(|r| rule(b, r));
                    b.u32(g.zones.len() as u32);
                    for z in &g.zones {
                        b.text(&z.name);
                        b.opt_path(&z.file);
                        b.u32(audio.next().unwrap_or(u32::MAX));
                        [z.key, z.lo_key, z.hi_key, z.lo_vel, z.hi_vel, z.curve, z.left, z.right, z.bottom, z.top, z.xfade_on as u8].iter().for_each(|x| b.u8(*x));
                        [z.coarse, z.fine, z.vol_db, z.pan].iter().for_each(|x| b.f32(*x));
                        [z.start, z.end, z.loop_start, z.loop_end, z.xfade].iter().for_each(|x| b.u32(*x));
                    }
                }
            });
        }
        w.finish()
    }

    /// Reads a state back. An error: a newer format, or damaged data (use nothing of it).
    pub fn read(settings: &[u8], sounds: Option<&[u8]>) -> Result<State, String> {
        let pool = sounds.map(Pool::read).transpose()?.unwrap_or_default();
        let mut st = State::default();
        let get = |k: u32, n: usize| -> Result<Option<usize>, String> {
            match k {
                u32::MAX => Ok(None),
                k if (k as usize) < n => Ok(Some(k as usize)),
                _ => Err("a sound is missing".into()),
            }
        };
        for (tag, data) in chunks(settings)? {
            let mut b = R(&data);
            match &tag {
                b"NAME" => st.name = b.text()?,
                b"VALS" => {
                    st.transform = b.u8()? != 0;
                    let n = b.u32()?;
                    st.values = (0..n).map(|_| Ok((b.u32()?, b.any_f32()?))).collect::<Result<_, String>>()?;
                }
                b"GRNF" => {
                    let path = PathBuf::from(b.text()?);
                    st.audio = pool.grain.clone().map(|a| (path, a));
                }
                b"SRCE" => {
                    let Some(s) = st.zones.src.get_mut(b.u8()? as usize) else { continue };
                    s.add = get(b.u32()?, pool.add.len())?.map(|k| pool.add[k].clone());
                    s.spec = get(b.u32()?, pool.spec.len())?.map(|k| pool.spec[k].clone());
                    s.formant = get(b.u32()?, pool.formant.len())?.map(|k| pool.formant[k].clone());
                    s.path = b.opt_path()?;
                    let groups = b.u32()?;
                    for _ in 0..groups {
                        let mut g = Group::new(&b.text()?);
                        g.trigger = b.u8()?;
                        g.fade = b.f32()?;
                        g.poly = b.u8()?;
                        let n = b.u32()?;
                        g.rules = (0..n).map(|_| read_rule(&mut b)).collect::<Result<_, _>>()?;
                        let n = b.u32()?;
                        for _ in 0..n {
                            let (name, file) = (b.text()?, b.opt_path()?);
                            let audio = get(b.u32()?, pool.audio.len())?.map(|k| pool.audio[k].clone());
                            let mut k = [0u8; 11];
                            for x in &mut k {
                                *x = b.u8()?;
                            }
                            let mut z = Zone::new(&name, file, audio, k[0].min(127));
                            [z.lo_key, z.hi_key, z.lo_vel, z.hi_vel] = [k[1], k[2], k[3], k[4]].map(|x| x.min(127));
                            [z.curve, z.left, z.right, z.bottom, z.top] = [k[5], k[6], k[7], k[8], k[9]];
                            z.xfade_on = k[10] != 0;
                            (z.coarse, z.fine, z.vol_db, z.pan) = (b.f32()?, b.f32()?, b.f32()?, b.f32()?);
                            let len = z.frames();
                            (z.start, z.end) = (b.u32()?.min(len), b.u32()?.min(len));
                            let (a, e) = (b.u32()?, b.u32()?);
                            z.set_loop(a, e);
                            z.xfade = b.u32()?;
                            g.zones.push(z);
                        }
                        s.groups.push(g);
                    }
                }
                _ => {}
            }
        }
        Ok(st)
    }
}

fn rule(b: &mut W, r: &RuleLine) {
    let ks = |k: Ks| match k {
        Ks::Snap(n) => [0, n],
        Ks::Keysw(n) => [1, n],
        Ks::Note(n) => [2, n],
    };
    b.u8(match r.cond {
        Cond::And => 0,
        Cond::Or => 1,
        Cond::Not => 2,
    });
    b.u8(r.rule.menu_index() as u8);
    match r.rule {
        Rule::Always | Rule::RandomRR => {}
        Rule::RoundRobin(o) => b.u32(o as u32),
        Rule::Keyswitch(x, y) => [ks(x), ks(y)].concat().iter().for_each(|v| b.u8(*v)),
        Rule::Controller(c, lo, hi) => {
            let (k, n) = match c {
                Ctrl::Perform(n) => (0, n),
                Ctrl::PadX(n) => (1, n),
                Ctrl::PadY(n) => (2, n),
                Ctrl::Env(n) => (3, n),
                Ctrl::Cc(n) => (4, n),
            };
            b.u8(k);
            b.u8(n);
            b.f32(lo);
            b.f32(hi);
        }
    }
}

fn read_rule(b: &mut R) -> Result<RuleLine, String> {
    let bad = || "a zone rule is damaged".to_string();
    let cond = match b.u8()? {
        0 => Cond::And,
        1 => Cond::Or,
        2 => Cond::Not,
        _ => return Err(bad()),
    };
    let ks = |b: &mut R| match (b.u8()?, b.u8()?) {
        (0, n @ 1..=8) => Ok(Ks::Snap(n)),
        (1, n @ 1..=10) => Ok(Ks::Keysw(n)),
        (2, n @ 0..=127) => Ok(Ks::Note(n)),
        _ => Err(bad()),
    };
    let rule = match b.u8()? {
        0 => Rule::Always,
        1 => Rule::RoundRobin(b.u32()? as i32),
        2 => Rule::RandomRR,
        3 => Rule::Keyswitch(ks(b)?, ks(b)?),
        4 => {
            let c = match (b.u8()?, b.u8()?) {
                (0, n @ 0..=7) => Ctrl::Perform(n),
                (1, n @ 0..=1) => Ctrl::PadX(n),
                (2, n @ 0..=1) => Ctrl::PadY(n),
                (3, n @ 0..=3) => Ctrl::Env(n),
                (4, n @ 0..=127) => Ctrl::Cc(n),
                _ => return Err(bad()),
            };
            Rule::Controller(c, b.f32()?, b.f32()?)
        }
        _ => return Err(bad()),
    };
    Ok(RuleLine { rule, cond })
}

// ---- the bytes

struct Chunks(flate2::write::DeflateEncoder<Vec<u8>>);

impl Chunks {
    fn new() -> Chunks {
        let mut v = MAGIC.to_vec();
        v.extend(VERSION.to_le_bytes());
        Chunks(flate2::write::DeflateEncoder::new(v, flate2::Compression::fast()))
    }
    fn chunk(&mut self, tag: &[u8; 4], f: impl FnOnce(&mut W)) {
        let mut b = W(Vec::new());
        f(&mut b);
        // (writing to a Vec can't fail)
        let _ = self.0.write_all(tag);
        let _ = self.0.write_all(&(b.0.len() as u64).to_le_bytes());
        let _ = self.0.write_all(&b.0);
    }
    fn finish(self) -> Vec<u8> {
        self.0.finish().unwrap_or_default()
    }
}

type Chunk = ([u8; 4], Vec<u8>);

fn chunks(bytes: &[u8]) -> Result<Vec<Chunk>, String> {
    let rest = bytes.strip_prefix(MAGIC).ok_or("not an Alchemist sound")?;
    let (v, rest) = rest.split_first_chunk::<2>().ok_or("the sound is cut off")?;
    if u16::from_le_bytes(*v) > VERSION {
        return Err("saved by a newer Alchemist".into());
    }
    let mut z = flate2::read::DeflateDecoder::new(rest).take(LIMIT);
    let cut = |_| "the sound is cut off".to_string();
    let mut out = Vec::new();
    loop {
        let mut tag = [0u8; 4];
        let mut n = 0;
        while n < 4 {
            match z.read(&mut tag[n..]).map_err(cut)? {
                0 if n == 0 => return Ok(out),
                0 => return Err("the sound is cut off".into()),
                k => n += k,
            }
        }
        let mut len = [0u8; 8];
        z.read_exact(&mut len).map_err(cut)?;
        let len = u64::from_le_bytes(len);
        let mut data = Vec::new();
        (&mut z).take(len).read_to_end(&mut data).map_err(cut)?;
        if data.len() as u64 != len {
            return Err("the sound is cut off".into());
        }
        out.push((tag, data));
    }
}

struct W(Vec<u8>);

impl W {
    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    fn u32(&mut self, v: u32) {
        self.0.extend(v.to_le_bytes());
    }
    fn f32(&mut self, v: f32) {
        self.0.extend(v.to_le_bytes());
    }
    fn text(&mut self, s: &str) {
        self.u32(s.len() as u32);
        self.0.extend(s.as_bytes());
    }
    fn opt_path(&mut self, p: &Option<PathBuf>) {
        self.u8(p.is_some() as u8);
        self.text(&p.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default());
    }
    fn floats(&mut self, v: &[f32]) {
        self.u32(v.len() as u32);
        v.iter().for_each(|x| self.f32(*x));
    }
    /// Audio, exactly: as 16- or 24-bit steps when that's what it is (most files), else as floats.
    /// The bytes of the same weight go together, which packs much better.
    fn samples(&mut self, v: &[f32]) {
        let whole = |scale: f32| v.iter().all(|x| (-1.0..1.0).contains(x) && { let y = x * scale; y == y.trunc() });
        let (kind, words): (u8, Vec<u32>) = if whole(32768.0) {
            (2, steps(v.iter().map(|x| (x * 32768.0) as i32)))
        } else if whole(8_388_608.0) {
            (3, steps(v.iter().map(|x| (x * 8_388_608.0) as i32)))
        } else {
            (4, v.iter().map(|x| x.to_bits()).collect())
        };
        self.u8(kind);
        self.u32(v.len() as u32);
        for k in 0..kind {
            self.0.extend(words.iter().map(|w| (w >> (8 * k)) as u8));
        }
    }
}

/// Each value as its difference from the one before (in the low bytes, wrapping).
fn steps(v: impl Iterator<Item = i32>) -> Vec<u32> {
    let mut last = 0i32;
    v.map(|x| x.wrapping_sub(std::mem::replace(&mut last, x)) as u32).collect()
}

struct R<'a>(&'a [u8]);

impl R<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], String> {
        let (a, b) = self.0.split_at_checked(n).ok_or("the sound is cut off")?;
        self.0 = b;
        Ok(a)
    }
    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }
    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap_or_default()))
    }
    fn any_f32(&mut self) -> Result<f32, String> {
        Ok(f32::from_bits(self.u32()?))
    }
    fn f32(&mut self) -> Result<f32, String> {
        self.any_f32().and_then(|x| if x.is_finite() { Ok(x) } else { Err("a value is damaged".into()) })
    }
    fn text(&mut self) -> Result<String, String> {
        let n = self.u32()? as usize;
        Ok(String::from_utf8_lossy(self.take(n)?).into_owned())
    }
    fn opt_path(&mut self) -> Result<Option<PathBuf>, String> {
        let some = self.u8()? != 0;
        let t = self.text()?;
        Ok(some.then(|| t.into()))
    }
    fn floats(&mut self) -> Result<Vec<f32>, String> {
        let n = self.u32()? as usize;
        let v: Vec<f32> = self.take(n.saturating_mul(4))?.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
        if v.iter().all(|x| x.is_finite()) { Ok(v) } else { Err("a value is damaged".into()) }
    }
    fn samples(&mut self) -> Result<Vec<f32>, String> {
        let kind = self.u8()? as usize;
        let n = self.u32()? as usize;
        if !(2..=4).contains(&kind) {
            return Err("a sample is damaged".into());
        }
        let raw = self.take(n.saturating_mul(kind))?;
        let word = |i: usize| (0..kind).fold(0u32, |w, k| w | (raw[k * n + i] as u32) << (8 * k));
        let v: Vec<f32> = if kind == 4 {
            (0..n).map(|i| f32::from_bits(word(i))).collect()
        } else {
            let (shift, scale) = if kind == 2 { (16, 32768.0) } else { (8, 8_388_608.0) };
            let mut at = 0u32;
            (0..n).map(|i| {
                at = at.wrapping_add(word(i));
                ((at << shift) as i32 >> shift) as f32 / scale
            }).collect()
        };
        if v.iter().all(|x| x.is_finite()) { Ok(v) } else { Err("a sample is damaged".into()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alchemy::Alchemy;
    use lg_dsp::{Instrument as _, Plugin as _};

    fn noise(n: usize, seed: u32) -> Vec<f32> {
        let mut s = seed;
        (0..n).map(|_| {
            s = s.wrapping_mul(1664525).wrapping_add(1013904223);
            (s >> 8) as f32 / 8_388_608.0 - 1.0
        }).collect()
    }

    fn full() -> State {
        let q = |v: Vec<f32>, k: f32| v.iter().map(|x| (x * k).trunc() / k).collect::<Vec<_>>();
        let shared = Arc::new(ZAudio { ch: vec![q(noise(5000, 1), 32768.0), q(noise(5000, 2), 32768.0)], rate: 44100.0 });
        let deep = Arc::new(ZAudio { ch: vec![q(noise(3000, 3), 8_388_608.0)], rate: 96000.0 });
        let float = Arc::new(ZAudio { ch: vec![noise(700, 4).iter().map(|x| x * 1.7 / 3.0).collect()], rate: 48000.0 });
        let mut st = State { name: "Déjà – “Test”".into(), values: vec![(1, 0.25), (17, 0.7), (36, -3.5)], transform: true, ..Default::default() };
        let mut g = Group::new("Group 1");
        g.trigger = 1;
        g.fade = 33.0;
        g.poly = 4;
        g.rules = vec![
            RuleLine { rule: Rule::RoundRobin(3), cond: Cond::Or },
            RuleLine { rule: Rule::Keyswitch(Ks::Snap(2), Ks::Snap(5)), cond: Cond::Not },
            RuleLine { rule: Rule::Keyswitch(Ks::Note(24), Ks::Note(30)), cond: Cond::And },
            RuleLine { rule: Rule::Controller(Ctrl::Cc(11), 10.0, 90.0), cond: Cond::And },
            RuleLine { rule: Rule::RandomRR, cond: Cond::And },
            RuleLine { rule: Rule::Always, cond: Cond::And },
        ];
        let mut z = Zone::new("a", Some("/x/a.wav".into()), Some(shared.clone()), 60);
        (z.coarse, z.fine, z.vol_db, z.pan) = (-2.0, 13.0, -4.5, 0.3);
        (z.lo_key, z.hi_key, z.lo_vel, z.hi_vel, z.left, z.top, z.curve) = (40, 80, 10, 100, 3, 5, 1);
        (z.start, z.end, z.xfade_on, z.xfade) = (12, 4000, true, 64);
        z.set_loop(100, 3500);
        g.zones = vec![z, Zone::new("empty", None, None, 48)];
        let mut h = Group::new("Group 2");
        h.zones = vec![Zone::new("b", None, Some(deep), 72), Zone::new("a again", None, Some(shared), 61)];
        st.zones.src[0].groups = vec![g, h];
        st.zones.src[3].groups = vec![Group::new("bare")];
        st.zones.src[3].groups[0].zones = vec![Zone::new("f", None, Some(float), 60)];
        st.zones.src[1].path = Some("/x/é.wav".into());
        st.zones.src[1].add = Some(Arc::new(AddData { partials: vec![vec![Pt { t: 0.0, amp: 1.0, tune: 0.1, pan: -0.5 }, Pt { t: 1.0, amp: 0.2, tune: 0.0, pan: 0.5 }], vec![]], phase: vec![0.0, 0.5], f0: 220.0, root: 57, markers: vec![0.1, 0.4] }));
        let n = 3 * BINS;
        st.zones.src[2].spec = Some(Arc::new(SpecData { cols: 3, l: noise(n, 5), r: noise(n, 6), root: 60, mask: Some(vec![0.5; n]), markers: vec![0.2], phase: vec![] }));
        st.zones.src[2].formant = Some(Arc::new(FormantData { hop: 0.01, frames: vec![[0.3; crate::alchemy_formant::NB]; 4] }));
        st.audio = Some(("/x/g.aif".into(), Arc::new(Audio { rate: 44100, channels: vec![noise(900, 7)], loop_points: Some((5, 800)), root: Some(64) })));
        st
    }

    #[test]
    fn everything_comes_back_exactly() {
        let a = full();
        let sounds = a.pool().write();
        let b = State::read(&a.write(), Some(&sounds)).unwrap();
        assert_eq!(format!("{a:?}"), format!("{b:?}"));
        // the sample two zones share is stored once and shared again
        let z = |s: &State, g: usize, k: usize| s.zones.src[0].groups[g].zones[k].audio.clone().unwrap();
        assert!(Arc::ptr_eq(&z(&b, 0, 0), &z(&b, 1, 1)));
        assert!(a.pool().same(&a.clone().pool()), "an unchanged sound isn't written again");
        assert!(!a.pool().same(&b.pool()));
        // (an empty state too)
        let e = State::default();
        assert!(e.pool().is_empty());
        assert_eq!(format!("{e:?}"), format!("{:?}", State::read(&e.write(), None).unwrap()));
    }

    #[test]
    fn sixteen_bit_audio_takes_no_more_than_its_file() {
        let v: Vec<f32> = (0..48000).map(|i| ((i as f32 * 0.05).sin() * 20000.0).round() / 32768.0).collect();
        let mut st = State::default();
        let mut g = Group::new("g");
        g.zones = vec![Zone::new("s", None, Some(Arc::new(ZAudio { ch: vec![v], rate: 48000.0 })), 60)];
        st.zones.src[0].groups = vec![g];
        let n = st.pool().write().len();
        assert!(n < 48000 * 2, "{n}");
    }

    #[test]
    fn damaged_and_newer_states_are_refused_not_crashed_on() {
        let a = full();
        let (set, snd) = (a.write(), a.pool().write());
        let mut newer = set.clone();
        newer[8] = VERSION as u8 + 1;
        assert!(State::read(&newer, Some(&snd)).unwrap_err().contains("newer"));
        assert!(State::read(b"{}", None).is_err());
        assert!(State::read(&set, None).is_err(), "zones without their sounds");
        for cut in (0..set.len()).step_by(7) {
            assert!(State::read(&set[..cut], Some(&snd)).is_err(), "{cut}");
        }
        // any single damaged byte: an answer or an error
        for i in 0..set.len() {
            let mut x = set.clone();
            x[i] ^= 0x55;
            let _ = State::read(&x, Some(&snd));
        }
        for i in (0..snd.len()).step_by(snd.len() / 400 + 1) {
            let mut x = snd.clone();
            x[i] ^= 0x55;
            let _ = State::read(&set, Some(&x));
        }
    }

    #[test]
    fn chunks_of_a_later_version_are_skipped() {
        let mut w = Chunks::new();
        w.chunk(b"NAME", |b| b.text("x"));
        w.chunk(b"WHAT", |b| b.f32(1.0));
        w.chunk(b"VALS", |b| {
            b.u8(0);
            b.u32(1);
            b.u32(3);
            b.f32(0.5);
        });
        let s = State::read(&w.finish(), None).unwrap();
        assert_eq!((s.name.as_str(), s.values.as_slice()), ("x", &[(3, 0.5)][..]));
    }

    /// A preset saved and restored plays the very same samples.
    #[test]
    fn restored_presets_sound_the_same() {
        let play = |a: &mut Alchemy| {
            let mut out = Vec::new();
            for k in 0..150 {
                if k == 2 {
                    a.note_on(48, 100);
                    a.note_on(60, 80);
                }
                if k == 90 {
                    a.note_off(48);
                    a.note_off(60);
                }
                let (mut l, mut r) = ([0.0f32; 256], [0.0f32; 256]);
                a.render(&mut l, &mut r);
                out.extend(l.into_iter().chain(r));
            }
            out
        };
        let mut heard = 0;
        for name in crate::alchemy_presets::names() {
            let mut a = Alchemy::new(48000.0);
            for (id, v) in crate::alchemy_presets::setting(name).unwrap() {
                a.set(id, v);
            }
            let st = State { values: a.changed(), transform: a.transform_on(), ..Default::default() };
            let back = State::read(&st.write(), None).unwrap();
            let mut b = Alchemy::new(48000.0);
            b.restore(&back.values, back.transform);
            let (x, y) = (play(&mut a), play(&mut b));
            assert!(x == y, "{name}");
            heard += x.iter().any(|v| v.abs() > 0.01) as usize;
        }
        assert!(heard > 10, "{heard}");
    }
}
