//! The audio thread's side: the sounding instrument, the ones fading out after a preset change,
//! and what comes in from the DAW and the window. Nothing here allocates, frees or waits.

use std::sync::Arc;
use std::sync::atomic::Ordering::*;

use lg_alchemy_ui::host::{Audition, Meters};
use lg_dsp::{Instrument as _, Plugin as _, Transport};
use lg_synth::alchemy::live::Expression;
use lg_synth::wav::Audio;
use nice_plug::prelude::*;

use crate::core::{AudioEnds, Cmd, Junk, MOVED, Shared, Sound, What, take_sound};

/// How long the old sound takes to fade after a preset change.
const FADE_SECONDS: f32 = 0.35;
/// How many old sounds may fade at once (stepping quickly through presets).
const FADES: usize = 4;
const CHUNK: usize = 256;

struct Fade {
    s: Box<Sound>,
    gain: f32,
}

struct FilePlayer {
    a: Arc<Audio>,
    pos: f64,
    /// Fading out when it was stopped.
    gain: f32,
    stop: bool,
}

pub struct Engine {
    shared: Arc<Shared>,
    ends: AudioEnds,
    cur: Option<Box<Sound>>,
    fades: [Option<Fade>; FADES],
    /// The keys the current sound was given, by channel: a key held over a preset change belongs
    /// to the old sound.
    keys: [u128; 16],
    /// The DAW's parameters as last taken over.
    seen: Vec<f32>,
    before: [f32; MOVED],
    file: Option<FilePlayer>,
    rate: f32,
}

impl Engine {
    pub fn new(shared: Arc<Shared>, ends: AudioEnds) -> Engine {
        Engine { seen: vec![0.0; shared.auto.len()], shared, ends, cur: None, fades: [const { None }; FADES], keys: [0; 16], before: [0.0; MOVED], file: None, rate: 48000.0 }
    }

    /// Before the audio starts (not on the audio thread).
    pub fn start(&mut self, rate: f32) {
        self.rate = rate;
        let s = self.shared.start(rate);
        while self.ends.cmds.pop().is_ok() {}
        self.seen.copy_from_slice(&s.seen);
        self.cur = Some(s);
        self.fades = [const { None }; FADES];
        self.keys = [0; 16];
        self.file = None;
        self.remember();
    }

    /// Silence now: every key up, every tail gone.
    pub fn reset(&mut self) {
        if let Some(s) = &mut self.cur {
            s.a.controller(120, 0);
            s.a.reset();
        }
        self.keys = [0; 16];
        for f in self.fades.iter_mut().flatten() {
            f.gain = 0.0;
        }
    }

    fn room(&self) -> bool {
        self.ends.junk.slots() > FADES + 2
    }
    fn junk(&mut self, j: Junk) {
        // (`room` was asked first; a full queue would free here rather than lose anything)
        let _ = self.ends.junk.push(j);
    }

    /// A new sound the worker finished: the old one lets its keys go and fades.
    fn take_next(&mut self) {
        if !self.room() || self.shared.next.load(Relaxed).is_null() {
            return;
        }
        let Some(mut new) = take_sound(&self.shared.next) else { return };
        let stale = new.rate != self.rate || self.cur.as_ref().is_some_and(|c| new.epoch <= c.epoch);
        if stale {
            return self.junk(Junk::Sound(new));
        }
        let Some(mut old) = self.cur.take() else {
            self.seen.copy_from_slice(&new.seen);
            self.cur = Some(new);
            return;
        };
        new.a.carry_on_from(&old.a);
        old.a.controller(123, 0);
        self.keys = [0; 16];
        self.seen.copy_from_slice(&new.seen);
        self.cur = Some(new);
        // the quietest makes room when too many fade
        let quiet = |f: &Option<Fade>| f.as_ref().map_or(-1.0, |f| f.gain);
        let slot = (0..FADES).min_by(|a, b| quiet(&self.fades[*a]).total_cmp(&quiet(&self.fades[*b]))).unwrap_or(0);
        if let Some(f) = self.fades[slot].replace(Fade { s: old, gain: 1.0 }) {
            self.junk(Junk::Sound(f.s));
        }
    }

    fn command(&mut self, c: Cmd) {
        let Some(cur) = &mut self.cur else { return self.junk(Junk::What(c.what)) };
        if c.epoch != 0 && c.epoch < cur.epoch {
            return self.junk(Junk::What(c.what));
        }
        let a = &mut cur.a;
        match c.what {
            What::Set(id, v) => a.set(id, v),
            What::Unit(u, mut unit, ids) => {
                a.swap_unit(u, &mut unit, &ids);
                self.junk(Junk::What(What::Unit(u, unit, ids)));
            }
            What::Zones(z) => {
                let (old, _) = a.held_sounds();
                a.set_zones(z);
                self.junk(Junk::Held(old, None));
            }
            What::Sample(s) => {
                let (_, old) = a.held_sounds();
                a.set_sample(s);
                self.junk(Junk::Held(None, old));
            }
            What::Audition(x) => {
                a.audition_stop();
                match x {
                    Audition::Key(s, note, vel) => a.audition_key(s, note, vel),
                    Audition::Zone(s, g, z) => a.audition_zone(s, g, z),
                    Audition::Stop => {}
                }
            }
            What::Key(n, true) => {
                self.keys[0] |= 1 << (n & 127);
                a.note_on_ch(0, n & 127, 100);
            }
            What::Key(n, false) => self.key_up(0, n & 127),
            What::File(f) => {
                let new = f.map(|a| FilePlayer { a, pos: 0.0, gain: 1.0, stop: false });
                if let Some(old) = std::mem::replace(&mut self.file, new) {
                    self.junk(Junk::What(What::File(Some(old.a))));
                }
            }
        }
    }

    /// The start of a block: new sounds, the window's changes, the DAW's automation, tempo.
    pub fn begin(&mut self, t: Transport) {
        self.take_next();
        while self.room() {
            // a change meant for a sound that's just been put in `next`
            let Ok(c) = self.ends.cmds.peek() else { break };
            if c.epoch > self.cur.as_ref().map_or(0, |c| c.epoch) {
                let e = c.epoch;
                self.take_next();
                if e > self.cur.as_ref().map_or(0, |c| c.epoch) {
                    break;
                }
            }
            let Ok(c) = self.ends.cmds.pop() else { break };
            self.command(c);
        }
        let Some(cur) = &mut self.cur else { return };
        for (seen, p) in self.seen.iter_mut().zip(&self.shared.auto) {
            let v = p.param.modulated_plain_value();
            if v != *seen {
                *seen = v;
                if !p.close(cur.a.get(p.id), v) {
                    cur.a.set(p.id, v);
                }
            }
        }
        cur.a.set_tempo(t.bpm);
        cur.a.set_transport(t);
        self.remember();
        while let Some(Ok((m, n))) = self.ends.midi.as_mut().map(|q| q.pop()) {
            if let Ok(e) = NoteEvent::<()>::from_midi(0, &m[..n]) {
                self.event(e);
            }
        }
    }

    fn remember(&mut self) {
        if let Some(c) = &self.cur {
            self.before = std::array::from_fn(|k| c.a.get(k as u32 + 1));
        }
    }

    pub fn event<S>(&mut self, e: NoteEvent<S>) {
        let Some(cur) = &mut self.cur else { return };
        let a = &mut cur.a;
        let to7 = |v: f32| (v.clamp(0.0, 1.0) * 127.0).round() as u8;
        match e {
            NoteEvent::NoteOn { channel, key, velocity, .. } => {
                let (c, n) = (channel.number().unwrap_or(0) & 15, key.number_or_middle_c() & 127);
                self.keys[c as usize] |= 1 << n;
                let _ = self.ends.notes.push(n);
                a.note_on_ch(c, n, to7(velocity).max(1));
            }
            // (the release velocity isn't used: DAWs send all sorts of values for "none")
            NoteEvent::NoteOff { channel, key, .. } | NoteEvent::Choke { channel, key, .. } => self.keys_up(channel.number(), key.number()),
            NoteEvent::PolyPressure { channel, key, pressure, .. } => a.note_expression(channel.number(), key.number_or_middle_c(), Expression::Pressure(pressure)),
            NoteEvent::PolyTuning { channel, key, tuning, .. } => a.note_expression(channel.number(), key.number_or_middle_c(), Expression::Tuning(tuning)),
            NoteEvent::MidiChannelPressure { channel, pressure, .. } => a.pressure_ch(channel & 15, to7(pressure)),
            NoteEvent::MidiPitchBend { channel, value, .. } => a.pitch_bend_ch(channel & 15, ((value.clamp(0.0, 1.0) * 16384.0).round() as i32 - 8192).min(8191) as i16),
            NoteEvent::MidiCC { channel, cc, value, .. } => {
                if cc == 120 || cc == 123 {
                    self.keys = [0; 16];
                }
                a.controller_ch(channel & 15, cc & 127, to7(value));
            }
            _ => {}
        }
    }

    fn key_up(&mut self, c: u8, n: u8) {
        let k = &mut self.keys[c as usize];
        if *k & (1 << n) == 0 {
            return;
        }
        *k &= !(1 << n);
        if let Some(s) = &mut self.cur {
            s.a.note_off_ch(c, n);
        }
    }

    /// Every key up that a wildcard means.
    fn keys_up(&mut self, c: Option<u8>, n: Option<u8>) {
        for ch in (0..16u8).filter(|x| c.is_none_or(|c| c == *x)) {
            let mut held = self.keys[ch as usize] & n.map_or(u128::MAX, |n| 1 << (n & 127));
            while held != 0 {
                let k = held.trailing_zeros() as u8;
                held &= held - 1;
                self.key_up(ch, k);
            }
        }
    }

    pub fn render(&mut self, l: &mut [f32], r: &mut [f32]) {
        l.fill(0.0);
        r.fill(0.0);
        if let Some(c) = &mut self.cur {
            c.a.render(l, r);
        }
        let step = 1.0 / (FADE_SECONDS * self.rate);
        for f in self.fades.iter_mut().flatten() {
            for (l, r) in l.chunks_mut(CHUNK).zip(r.chunks_mut(CHUNK)) {
                if f.gain <= 0.0 {
                    break;
                }
                let (mut a, mut b) = ([0.0f32; CHUNK], [0.0f32; CHUNK]);
                let n = l.len();
                f.s.a.render(&mut a[..n], &mut b[..n]);
                for i in 0..n {
                    f.gain = (f.gain - step).max(0.0);
                    // (squared: a fall that sounds even)
                    l[i] += a[i] * f.gain * f.gain;
                    r[i] += b[i] * f.gain * f.gain;
                }
            }
        }
        if let Some(p) = &mut self.file {
            p.render(self.rate, l, r);
        }
    }

    /// The end of a block: finished sounds go back, the displays get their positions.
    pub fn end(&mut self) {
        for k in 0..FADES {
            if self.room()
                && let Some(f) = self.fades[k].take_if(|f| f.gain <= 0.0)
            {
                self.junk(Junk::Sound(f.s));
            }
        }
        if self.room()
            && let Some(f) = self.file.take_if(|f| f.done())
        {
            self.junk(Junk::What(What::File(Some(f.a))));
        }
        let Some(cur) = &self.cur else { return };
        let mut moved = 0u32;
        for k in 0..MOVED {
            let v = cur.a.get(k as u32 + 1);
            if v != self.before[k] {
                self.shared.moved_to[k].store(v.to_bits(), Relaxed);
                moved |= 1 << k;
            }
        }
        if moved != 0 {
            self.shared.moved_pad.store(cur.a.transform_on(), Relaxed);
            self.shared.moved.fetch_or(moved, AcqRel);
        }
        if self.ends.meters.slots() > 0 {
            let _ = self.ends.meters.push(Meters::read(&cur.a, self.shared.meter_src.load(Relaxed)));
        }
    }

    /// Whether anything still sounds or fades.
    #[cfg(test)]
    pub fn fading(&self) -> usize {
        self.fades.iter().flatten().count()
    }
}

impl FilePlayer {
    fn done(&self) -> bool {
        self.pos as usize >= self.a.frames() || self.gain <= 0.0
    }
    fn render(&mut self, rate: f32, l: &mut [f32], r: &mut [f32]) {
        let step = self.a.rate as f64 / rate as f64;
        let (Some(a), Some(b)) = (self.a.channels.first(), self.a.channels.get(1).or(self.a.channels.first())) else { return };
        for (l, r) in l.iter_mut().zip(r) {
            let (i, f) = (self.pos as usize, self.pos.fract() as f32);
            if i + 1 >= a.len().min(b.len()) || self.gain <= 0.0 {
                self.pos = a.len() as f64;
                return;
            }
            *l += (a[i] + (a[i + 1] - a[i]) * f) * self.gain;
            *r += (b[i] + (b[i + 1] - b[i]) * f) * self.gain;
            self.pos += step;
            if self.stop {
                self.gain -= 1.0 / (0.01 * rate);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nice_plug::midi::{Channel, Key, VoiceID};
    use crate::core::{self, Worker};
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;
    use std::time::{Duration, Instant};

    /// Counts what a thread allocates and frees while it plays the DAW's audio thread.
    struct Counting;
    thread_local! {
        static WATCH: Cell<bool> = const { Cell::new(false) };
        static COUNT: Cell<usize> = const { Cell::new(0) };
    }
    fn count() {
        if WATCH.try_with(|w| w.get()).unwrap_or(false) {
            COUNT.with(|c| c.set(c.get() + 1));
            if std::env::var_os("ALCH_TRACE").is_some() {
                WATCH.with(|w| w.set(false));
                eprintln!("{}", std::backtrace::Backtrace::force_capture());
                WATCH.with(|w| w.set(true));
            }
        }
    }
    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, l: Layout) -> *mut u8 {
            count();
            unsafe { System.alloc(l) }
        }
        unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
            count();
            unsafe { System.dealloc(p, l) }
        }
    }
    #[global_allocator]
    static ALLOC: Counting = Counting;

    const N: usize = 256;

    struct Daw {
        s: Arc<Shared>,
        e: Engine,
        _w: Worker,
        beats: f64,
        l: [f32; N],
        r: [f32; N],
    }
    impl Daw {
        fn new() -> Daw {
            let (s, ends, w) = core::new();
            let mut e = Engine::new(s.clone(), ends);
            e.start(48000.0);
            Daw { s, e, _w: w, beats: 0.0, l: [0.0; N], r: [0.0; N] }
        }
        /// One block as the DAW's audio thread runs it; its peak. Counts allocations.
        fn block(&mut self, events: &[NoteEvent<()>]) -> f32 {
            WATCH.with(|w| w.set(true));
            self.e.begin(Transport { beats: self.beats, bpm: 120.0, playing: true });
            for e in events {
                self.e.event(*e);
            }
            self.e.render(&mut self.l, &mut self.r);
            self.e.end();
            WATCH.with(|w| w.set(false));
            self.beats += N as f64 / 24000.0;
            self.l.iter().chain(&self.r).fold(0.0, |m, x| m.max(x.abs()))
        }
        fn peak(&mut self, blocks: usize) -> f32 {
            (0..blocks).fold(0.0, |m, _| self.block(&[]).max(m))
        }
        fn preset(&mut self, name: &str) {
            // (as the window's Browse does it)
            let given: std::collections::HashMap<u32, f32> = lg_synth::alchemy_presets::setting(name).unwrap().into_iter().collect();
            let set: Vec<(u32, f32)> = lg_synth::alchemy_presets::init_pairs(lg_synth::alchemy::all_params()).into_iter().map(|(id, v)| (id, given.get(&id).copied().unwrap_or(v))).collect();
            self.s.edit(|e| {
                e.set(&set);
                e.m.name = name.into();
            });
            let _ = self.s.flush();
        }
        /// Runs blocks until the preset sent last plays.
        fn arrive(&mut self) {
            let e = self.s.newest();
            let t = Instant::now();
            while self.e.cur.as_ref().unwrap().epoch < e {
                assert!(t.elapsed() < Duration::from_secs(20), "the new sound never came");
                self.block(&[]);
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        fn get(&self, id: u32) -> f32 {
            self.e.cur.as_ref().unwrap().a.get(id)
        }
    }
    fn on(key: u8) -> NoteEvent<()> {
        NoteEvent::NoteOn { timing: 0, voice_id: VoiceID::Wildcard, channel: Channel::Number(0), key: Key::Number(key), velocity: 0.8 }
    }
    fn off(key: u8) -> NoteEvent<()> {
        NoteEvent::NoteOff { timing: 0, voice_id: VoiceID::Wildcard, channel: Channel::Number(0), key: Key::Number(key), velocity: 0.0 }
    }

    /// Every preset, with chords, wheels, knobs and effect changes, while presets change: the
    /// audio thread allocates and frees nothing.
    #[test]
    fn the_audio_thread_never_allocates() {
        // (the counter does count)
        WATCH.with(|w| w.set(true));
        drop(std::hint::black_box(Box::new(1)));
        WATCH.with(|w| w.set(false));
        assert_eq!(COUNT.with(|c| c.get()), 2);
        let mut d = Daw::new();
        let mut quiet = Vec::new();
        COUNT.with(|c| c.set(0));
        for (k, name) in lg_synth::alchemy_presets::names().into_iter().enumerate() {
            d.preset(name);
            d.arrive();
            let n = 40 + (k % 24) as u8;
            d.block(&[on(n), on(n + 7), on(n + 12)]);
            if d.peak(40) < 1e-3 {
                quiet.push(name);
            }
            d.block(&[NoteEvent::MidiPitchBend { timing: 0, channel: 0, value: 0.8 }, NoteEvent::MidiCC { timing: 0, channel: 0, cc: 1, value: 0.6 }, NoteEvent::MidiChannelPressure { timing: 0, channel: 0, pressure: 0.5 }]);
            // knobs, an effect's type, its slot's switch
            let fx = lg_synth::alchemy_fx::id(k % lg_synth::alchemy_fx::RACKS, k % lg_synth::alchemy_fx::SLOTS, 0);
            d.s.edit(|e| e.set(&[(1 + (k % 16) as u32, 0.3), (99, 0.5), (fx, (1 + k % 12) as f32)]));
            let _ = d.s.flush();
            for _ in 0..12 {
                d.block(&[]);
                std::thread::sleep(Duration::from_micros(300));
            }
            d.block(&[off(n), off(n + 7)]);
            d.peak(6);
            let c = COUNT.with(|c| c.get());
            assert_eq!(c, 0, "{name}: {c} allocations on the audio thread");
        }
        assert!(quiet.is_empty(), "silent: {quiet:?}");
    }

    /// Keys held over preset changes, let go before, during and after: silence in the end, and the
    /// old sounds are gone.
    #[test]
    fn no_note_stays_over_a_preset_change() {
        let mut d = Daw::new();
        let names = lg_synth::alchemy_presets::names();
        for (k, name) in names.iter().enumerate().step_by(5) {
            d.block(&[on(50), on(57)]);
            d.preset(name);
            if k % 2 == 0 {
                d.block(&[off(50)]);
            }
            d.arrive();
            d.block(&[on(62), off(57), off(50)]);
            // quickly on through three more
            for j in 1..4 {
                d.preset(names[(k + j) % names.len()]);
                d.peak(3);
            }
            d.arrive();
            d.block(&[off(62), off(50), off(57)]);
        }
        d.preset(names[0]);
        d.arrive();
        d.peak(48000 / N);
        assert_eq!(d.e.fading(), 0);
        assert!(d.e.keys.iter().all(|k| *k == 0));
        let p = d.peak(400);
        assert!(p < 1e-3, "still sounding: {p}");
    }

    /// A knob in the window: heard by the engine, in the DAW's hands when it's one of its own.
    #[test]
    fn knobs_reach_the_engine() {
        let mut d = Daw::new();
        let cut = d.s.auto.iter().position(|a| a.id == 99).unwrap();
        let other = lg_synth::alchemy::all_params().iter().find(|p| d.s.auto.iter().all(|a| a.id != p.id) && !d.s.model().a.builds(p.id, p.max) && p.max != p.default && p.id > 100).unwrap();
        d.s.edit(|e| e.set(&[(99, 0.25), (other.id, other.max)]));
        let told = d.s.flush();
        assert_eq!(told.iter().map(|t| t.0).collect::<Vec<_>>(), [cut]);
        for _ in 0..100 {
            d.block(&[]);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(d.get(other.id), other.max);
        // told once, and the model keeps the wish while the DAW takes its time
        assert!(d.s.flush().is_empty());
        assert!((d.s.model().a.get(99) - 0.25).abs() < 1e-5);
    }

    /// The app's keyboards: keys, wheels, and a keyboard unplugged with a key down.
    #[test]
    fn midi_keyboards_play_the_app() {
        let mut d = Daw::new();
        let (mut tx, rx) = rtrb::RingBuffer::new(16);
        d.e.ends.midi = Some(rx);
        tx.push(([0x90, 60, 100], 3)).unwrap();
        tx.push(([0xe0, 0, 80], 3)).unwrap();
        assert!(d.peak(20) > 1e-3);
        assert_eq!(d.e.keys[0], 1 << 60);
        tx.push(([0x90, 60, 0], 3)).unwrap();
        d.peak(1);
        assert_eq!(d.e.keys[0], 0);
        tx.push(([0x91, 64, 100], 3)).unwrap();
        d.peak(4);
        tx.push(([0xb0, 123, 0], 3)).unwrap();
        d.peak(2000);
        assert!(d.peak(20) < 1e-3);
    }

    /// The project's state goes out and comes back whole, and a preset change with a state the
    /// DAW loads right after plays the state.
    #[test]
    fn projects_come_back() {
        let d = Daw::new();
        let mut e = Daw::new();
        let name = lg_synth::alchemy_presets::names()[3];
        d.s.edit(|x| {
            x.set(&lg_synth::alchemy_presets::setting(name).unwrap());
            x.m.name = name.into();
        });
        let f = d.s.serialize_fields();
        println!("{name}: {} bytes", f.values().map(String::len).sum::<usize>());
        e.preset(lg_synth::alchemy_presets::names()[8]);
        e.s.deserialize_fields(&f);
        e.block(&[]);
        assert_eq!(e.e.cur.as_ref().unwrap().a.changed(), d.s.model().a.changed());
        assert_eq!(e.s.model().name, name);
        // one it can't read is kept until something is edited
        let bad = std::collections::BTreeMap::from([("sound".to_string(), "????".to_string())]);
        e.s.deserialize_fields(&bad);
        assert_eq!(e.s.serialize_fields(), bad);
        e.s.edit(|x| x.set(&[(99, 0.4)]));
        assert_ne!(e.s.serialize_fields(), bad);
    }

    /// How long a preset takes to be ready (printed, for the record).
    #[test]
    fn preset_change_time() {
        let t = Instant::now();
        let mut a = lg_synth::alchemy::Alchemy::new(48000.0);
        let made = t.elapsed();
        let set = lg_synth::alchemy_presets::setting("Dark Cathedral").unwrap();
        let t = Instant::now();
        a.restore(&set, false);
        println!("new {made:?}, restore {:?}", t.elapsed());
        let mut d = Daw::new();
        let mut sent = Duration::ZERO;
        let mut all: Vec<(u128, &str)> = lg_synth::alchemy_presets::names().into_iter().map(|n| {
            let t = Instant::now();
            d.preset(n);
            sent += t.elapsed();
            d.arrive();
            (t.elapsed().as_millis(), n)
        }).collect();
        all.sort();
        println!("before the worker: {} ms on average", sent.as_millis() / all.len() as u128);
        println!("median {} ms, slowest {:?}", all[all.len() / 2].0, &all[all.len() - 3..]);
    }
}
