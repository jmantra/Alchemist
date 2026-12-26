//! What the window, the DAW and the audio thread share.
//!
//! The audio thread owns the sounding `Alchemy` (audio.rs) and never waits. Everyone else works
//! on the `Model`: a silent second `Alchemy` that answers what the values are, with the zones,
//! the sample and the preset's name. Changes go to a worker thread, which builds what has to be
//! built and hands it over: single knobs, effects and zones through a queue (`Cmd`), a whole new
//! sound (a preset, a project's state) as a finished instrument through `next`. Each whole sound
//! has a number (`epoch`); what was meant for an older one is dropped on the way.

use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use lg_alchemy_ui::host::{Audition, Meters, SourceAudio};
use lg_dsp::Plugin as _;
use lg_synth::alchemy::live::{build_unit, fx_unit};
use lg_synth::alchemy::{Alchemy, all_params};
use lg_synth::alchemy_fx::Unit3;
use lg_synth::alchemy_state::{Pool, State};
use lg_synth::alchemy_zones::ZoneDoc;
use lg_synth::wav::Audio;
use nice_plug::prelude::*;

use crate::auto::{self, Auto};

/// More single changes than this at once are a whole new sound.
const MANY: usize = 64;
/// How many of the values the engine moves by itself (the Perform controls and the pad: ids 1–18).
pub const MOVED: usize = 18;

pub type Grain = Arc<(Vec<f32>, f32)>;

/// A finished instrument for the audio thread.
pub struct Sound {
    pub a: Alchemy,
    pub epoch: u64,
    pub rate: f32,
    /// The automatable parameters as they were when it was built: only what changes after that
    /// is the DAW's wish.
    pub seen: Vec<f32>,
}

pub enum What {
    Set(u32, f32),
    Unit(usize, Box<Unit3>, Vec<(u32, f32)>),
    Zones(Arc<ZoneDoc>),
    Sample(Option<Grain>),
    Audition(Audition),
    /// Plays a file as it is; none: stops.
    File(Option<Arc<Audio>>),
    Key(u8, bool),
}

pub struct Cmd {
    pub epoch: u64,
    pub what: What,
}

/// What the audio thread is done with: freed on the worker thread.
#[allow(dead_code)]
pub enum Junk {
    Sound(Box<Sound>),
    What(What),
    Held(Option<Arc<ZoneDoc>>, Option<Grain>),
}

/// The ends the audio thread holds.
pub struct AudioEnds {
    pub cmds: rtrb::Consumer<Cmd>,
    pub junk: rtrb::Producer<Junk>,
    pub meters: rtrb::Producer<Meters>,
    pub notes: rtrb::Producer<u8>,
    /// The app's keyboards.
    pub midi: Option<rtrb::Consumer<crate::app::Msg>>,
}

struct UiEnds {
    meters: rtrb::Consumer<Meters>,
    notes: rtrb::Consumer<u8>,
}

enum Job {
    Whole(u64, Snapshot),
    Set(u64, u32, f32),
    Unit(u64, usize, Vec<(u32, f32)>),
    Zones(u64, Arc<ZoneDoc>),
    Sample(u64, Option<SourceAudio>),
    Audition(Audition),
    File(PathBuf),
    Key(u8, bool),
    Quit,
}

/// Everything an instrument is built from.
struct Snapshot {
    values: Vec<(u32, f32)>,
    transform: bool,
    zones: Arc<ZoneDoc>,
    audio: Option<SourceAudio>,
    seen: Vec<f32>,
    rate: f32,
}

pub struct Shared {
    pub auto: Vec<Auto>,
    pub next: AtomicPtr<Sound>,
    epoch: AtomicU64,
    quit: AtomicBool,
    /// The values the engine moved by itself since the window last looked (a bit each), and
    /// whether the pad drives the Perform controls there.
    pub moved: AtomicU32,
    pub moved_to: [AtomicU32; MOVED],
    pub moved_pad: AtomicBool,
    /// The source whose zones the meters follow.
    pub meter_src: AtomicUsize,
    /// The window's zoom, saved with the project.
    pub zoom: AtomicU32,
    model: Mutex<Model>,
    ends: Mutex<UiEnds>,
    jobs: Mutex<Sender<Job>>,
    grain: Mutex<Option<(Arc<Audio>, f32, Grain)>>,
}

pub struct Model {
    /// The values (and what one knob does to another); it never sounds.
    pub a: Alchemy,
    pub name: String,
    pub zones: Arc<ZoneDoc>,
    pub audio: Option<SourceAudio>,
    /// For the user: shown in the window.
    pub messages: VecDeque<String>,
    pub undo: Vec<(String, State)>,
    pub redo: Vec<(String, State)>,
    /// The project's state was replaced (by the DAW): the window starts over.
    pub loads: u64,
    seen: Vec<f32>,
    /// Changes on their way through the DAW: (value, since).
    asked: Vec<Option<(f32, Instant)>>,
    rate: f32,
    active: bool,
    /// What the engine still has to hear about, in order; `whole`: everything.
    out: Vec<Job>,
    whole: bool,
    /// The sounds as they were last written.
    written: Option<(Pool, String)>,
    /// A state this version couldn't read, given back unchanged until something is edited.
    unread: Option<BTreeMap<String, String>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Drop for Shared {
    fn drop(&mut self) {
        drop_sound(self.next.swap(std::ptr::null_mut(), AcqRel));
    }
}

/// Takes back a sound that was put in `next`.
pub fn take_sound(next: &AtomicPtr<Sound>) -> Option<Box<Sound>> {
    let p = next.swap(std::ptr::null_mut(), AcqRel);
    // Safety: only `Box::into_raw` pointers go in, and the swap makes this the only owner.
    (!p.is_null()).then(|| unsafe { Box::from_raw(p) })
}

fn drop_sound(p: *mut Sound) {
    if !p.is_null() {
        // Safety: as in `take_sound`.
        drop(unsafe { Box::from_raw(p) });
    }
}

/// The worker thread, ended when the plug-in goes (its code may be unloaded right after).
pub struct Worker {
    shared: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.shared.quit.store(true, Release);
        let _ = lock(&self.shared.jobs).send(Job::Quit);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

pub fn new() -> (Arc<Shared>, AudioEnds, Worker) {
    let auto = auto::list();
    let (cmd_tx, cmds) = rtrb::RingBuffer::new(1024);
    let (junk, junk_rx) = rtrb::RingBuffer::new(1024 + 64);
    let (meters, meters_rx) = rtrb::RingBuffer::new(2);
    let (notes, notes_rx) = rtrb::RingBuffer::new(64);
    let (tx, rx) = channel();
    let seen: Vec<f32> = auto.iter().map(|a| a.param.unmodulated_plain_value()).collect();
    let model = Model {
        a: Alchemy::new(48000.0),
        name: String::new(),
        zones: Default::default(),
        audio: None,
        messages: VecDeque::new(),
        undo: Vec::new(),
        redo: Vec::new(),
        loads: 0,
        asked: vec![None; seen.len()],
        seen,
        rate: 48000.0,
        active: false,
        out: Vec::new(),
        whole: false,
        written: None,
        unread: None,
    };
    let shared = Arc::new(Shared {
        auto,
        next: AtomicPtr::new(std::ptr::null_mut()),
        epoch: AtomicU64::new(1),
        quit: AtomicBool::new(false),
        moved: AtomicU32::new(0),
        moved_to: std::array::from_fn(|_| AtomicU32::new(0)),
        moved_pad: AtomicBool::new(false),
        meter_src: AtomicUsize::new(0),
        zoom: AtomicU32::new(1.0f32.to_bits()),
        model: Mutex::new(model),
        ends: Mutex::new(UiEnds { meters: meters_rx, notes: notes_rx }),
        jobs: Mutex::new(tx),
        grain: Mutex::new(None),
    });
    let thread = {
        let shared = shared.clone();
        std::thread::Builder::new().name("alchemist".into()).spawn(move || work(&shared, rx, cmd_tx, junk_rx)).ok()
    };
    (shared.clone(), AudioEnds { cmds, junk, meters, notes, midi: None }, Worker { shared, thread })
}

fn work(shared: &Shared, rx: Receiver<Job>, mut cmds: rtrb::Producer<Cmd>, mut junk: rtrb::Consumer<Junk>) {
    // while the audio thread may still be handing things back, look now and then
    let mut busy_until = Instant::now();
    'jobs: loop {
        while junk.pop().is_ok() {}
        let job = if Instant::now() < busy_until {
            match rx.recv_timeout(Duration::from_millis(50)) {
                Err(RecvTimeoutError::Timeout) => continue,
                j => j.ok(),
            }
        } else {
            rx.recv().ok()
        };
        let Some(job) = job else { return };
        busy_until = Instant::now() + Duration::from_secs(2);
        let old = |e: u64| e < shared.epoch.load(Acquire);
        let (epoch, what) = match job {
            Job::Quit => return,
            Job::Whole(e, s) => {
                if !old(e) {
                    let b = Box::new(build(shared, e, s));
                    if !old(e) {
                        drop_sound(shared.next.swap(Box::into_raw(b), AcqRel));
                    }
                }
                continue;
            }
            Job::Set(e, ..) | Job::Unit(e, ..) | Job::Zones(e, ..) | Job::Sample(e, ..) if old(e) => continue,
            Job::Set(e, id, v) => (e, What::Set(id, v)),
            Job::Unit(e, u, v) => {
                let rate = lock(&shared.model).rate;
                (e, What::Unit(u, build_unit(rate, &v), v))
            }
            Job::Zones(e, z) => (e, What::Zones(z)),
            Job::Sample(e, a) => {
                let rate = lock(&shared.model).rate;
                (e, What::Sample(a.map(|a| grain(shared, &a.1, rate))))
            }
            Job::Audition(a) => (0, What::Audition(a)),
            Job::Key(n, down) => (0, What::Key(n, down)),
            Job::File(p) => (0, What::File(lg_synth::wav::read_audio(&p).ok().map(Arc::new))),
        };
        let mut cmd = Cmd { epoch, what };
        // the queue is full only while the DAW isn't running the audio
        while let Err(rtrb::PushError::Full(c)) = cmds.push(cmd) {
            cmd = c;
            std::thread::sleep(Duration::from_millis(5));
            while junk.pop().is_ok() {}
            if cmd.epoch == 0 || old(cmd.epoch) || shared.quit.load(Acquire) {
                continue 'jobs;
            }
        }
    }
}

fn grain(shared: &Shared, a: &Arc<Audio>, rate: f32) -> Grain {
    let mut g = lock(&shared.grain);
    match &*g {
        Some((b, r, g)) if Arc::ptr_eq(a, b) && *r == rate => g.clone(),
        _ => {
            let new = Arc::new(lg_alchemy_ui::alchemywin::grain(a, rate));
            *g = Some((a.clone(), rate, new.clone()));
            new
        }
    }
}

fn build(shared: &Shared, epoch: u64, s: Snapshot) -> Sound {
    let mut a = Alchemy::new(s.rate);
    a.restore(&s.values, s.transform);
    a.set_zones(s.zones);
    a.set_sample(s.audio.map(|x| grain(shared, &x.1, s.rate)));
    Sound { a, epoch, rate: s.rate, seen: s.seen }
}

impl Model {
    fn snapshot(&self) -> Snapshot {
        Snapshot { values: self.a.changed(), transform: self.a.transform_on(), zones: self.zones.clone(), audio: self.audio.clone(), seen: self.seen.clone(), rate: self.rate }
    }

    /// The sound as it is, for the project, the undo list and Copy.
    pub fn state(&self) -> State {
        State { name: self.name.clone(), values: self.a.changed(), transform: self.a.transform_on(), zones: (*self.zones).clone(), audio: self.audio.clone() }
    }

    /// One value, as the window's knob sets it: the copy here at once, the engine when `send`s go.
    fn set(&mut self, id: u32, v: f32, epoch: u64) {
        if !self.a.builds(id, v) {
            self.a.set(id, v);
            self.out.push(Job::Set(epoch, id, v));
            return;
        }
        // (the copy doesn't build the effect: it never sounds)
        self.a.note_value(id, v);
        match fx_unit(id) {
            Some(u) => {
                self.out.retain(|j| !matches!(j, Job::Unit(_, w, _) if *w == u));
                self.out.push(Job::Unit(epoch, u, self.a.unit_values(u)));
            }
            None => self.whole = true,
        }
    }
}

/// The automatable parameters a change in the window moved: the DAW is told (after the model is
/// let go: it may ask for the state at once).
pub type Told = Vec<(usize, f32)>;

// (sounds cross threads as raw pointers, which the compiler doesn't check)
const _: fn() = || {
    fn send<T: Send>() {}
    send::<Sound>();
};

impl Shared {
    /// The model, up to date with the DAW's automation and what the engine moved by itself.
    pub fn model(&self) -> MutexGuard<'_, Model> {
        let mut m = lock(&self.model);
        for (i, a) in self.auto.iter().enumerate() {
            let v = a.param.unmodulated_plain_value();
            if v == m.seen[i] {
                continue;
            }
            // a change made here is on its way through the DAW: older ones may still come by
            if let Some((want, since)) = m.asked[i]
                && !a.close(v, want)
                && since.elapsed() < Duration::from_millis(500)
            {
                continue;
            }
            m.seen[i] = v;
            m.asked[i] = None;
            if !a.close(m.a.get(a.id), v) {
                m.a.set(a.id, v);
                m.unread = None;
            }
        }
        let moved = self.moved.swap(0, AcqRel);
        for k in (0..MOVED).filter(|k| moved & (1 << k) != 0) {
            let v = f32::from_bits(self.moved_to[k].load(Relaxed));
            m.a.follow(k as u32 + 1, v, self.moved_pad.load(Relaxed));
        }
        m
    }

    /// Changes the sound: `f` works on the model through an `Edit`. The engine gets it with the
    /// next `flush`: what a preset load changes in several steps reaches it as one.
    pub fn edit<R>(&self, f: impl FnOnce(&mut Edit) -> R) -> R {
        let mut m = self.model();
        m.unread = None;
        f(&mut Edit { m: &mut m, epoch: self.epoch.load(Acquire) })
    }

    /// Sends the edits on their way; what the DAW has to be told now.
    #[must_use]
    pub fn flush(&self) -> Told {
        self.send(&mut self.model())
    }

    /// Hands what the model collected to the worker; what the DAW has to hear.
    fn send(&self, m: &mut Model) -> Told {
        let mut told = Vec::new();
        for (i, a) in self.auto.iter().enumerate() {
            let v = m.a.get(a.id);
            let known = m.asked[i].map_or(m.seen[i], |w| w.0);
            if !a.close(v, known) {
                m.asked[i] = Some((v, Instant::now()));
                told.push((i, v));
            }
        }
        let out = std::mem::take(&mut m.out);
        let jobs = lock(&self.jobs);
        if std::mem::take(&mut m.whole) {
            if m.active {
                let e = self.epoch.fetch_add(1, AcqRel) + 1;
                let _ = jobs.send(Job::Whole(e, m.snapshot()));
            }
        } else {
            for j in out {
                // the DAW brings its own parameters to the engine, in time with everything else
                let by_daw = matches!(&j, Job::Set(_, id, _) if self.auto.iter().any(|a| a.id == *id));
                if !by_daw && m.active {
                    let _ = jobs.send(j);
                }
            }
        }
        told
    }

    /// A key of the computer keyboard (the app).
    pub fn key(&self, note: u8, down: bool) {
        let _ = lock(&self.jobs).send(Job::Key(note, down));
    }
    pub fn audition(&self, a: Audition) {
        let _ = lock(&self.jobs).send(Job::Audition(a));
    }
    pub fn play_file(&self, p: PathBuf) {
        let _ = lock(&self.jobs).send(Job::File(p));
    }
    /// The number of the sound sent last.
    #[cfg(test)]
    pub fn newest(&self) -> u64 {
        self.epoch.load(Acquire)
    }

    /// The newest meters since the last call.
    pub fn meters(&self) -> Option<Meters> {
        let mut e = lock(&self.ends);
        let mut last = None;
        while let Ok(m) = e.meters.pop() {
            last = Some(m);
        }
        last
    }
    pub fn notes(&self) -> Vec<u8> {
        let mut e = lock(&self.ends);
        std::iter::from_fn(|| e.notes.pop().ok()).collect()
    }

    /// The audio starts (or its rate changed): the instrument for it. The audio thread isn't
    /// running.
    pub fn start(&self, rate: f32) -> Box<Sound> {
        let mut m = self.model();
        m.rate = rate;
        m.active = true;
        m.whole = false;
        m.out.clear();
        let e = self.epoch.fetch_add(1, AcqRel) + 1;
        let s = m.snapshot();
        drop(m);
        drop(take_sound(&self.next));
        Box::new(build(self, e, s))
    }
    pub fn stop(&self) {
        lock(&self.model).active = false;
    }

    /// Replaces the sound with a saved one, ready to play before this returns (a DAW may render
    /// right after loading a project).
    fn load(&self, s: State) {
        let mut m = self.model();
        m.a.restore(&s.values, s.transform);
        (m.name, m.zones, m.audio) = (s.name, Arc::new(s.zones), s.audio);
        m.undo.clear();
        m.redo.clear();
        m.loads += 1;
        m.written = None;
        m.unread = None;
        m.out.clear();
        m.whole = false;
        m.asked.fill(None);
        if m.active {
            let e = self.epoch.fetch_add(1, AcqRel) + 1;
            let b = Box::new(build(self, e, m.snapshot()));
            drop_sound(self.next.swap(Box::into_raw(b), AcqRel));
        }
    }
}

/// The model while it's being changed.
pub struct Edit<'a> {
    pub m: &'a mut Model,
    epoch: u64,
}

impl Edit<'_> {
    pub fn set(&mut self, set: &[(u32, f32)]) {
        let new: Vec<_> = set.iter().filter(|(id, v)| self.m.a.get(*id).to_bits() != v.to_bits()).copied().collect();
        if new.len() > MANY {
            self.m.whole = true;
        }
        if self.m.whole {
            // (what builds effects waits for the instrument that sounds)
            return self.m.a.note_all(set);
        }
        for (id, v) in new {
            self.m.set(id, v, self.epoch);
        }
    }
    pub fn zones(&mut self, doc: ZoneDoc) {
        self.m.zones = Arc::new(doc);
        self.m.out.retain(|j| !matches!(j, Job::Zones(..)));
        self.m.out.push(Job::Zones(self.epoch, self.m.zones.clone()));
    }
    pub fn audio(&mut self, a: Option<SourceAudio>) {
        self.m.audio = a;
        self.m.out.retain(|j| !matches!(j, Job::Sample(..)));
        self.m.out.push(Job::Sample(self.epoch, self.m.audio.clone()));
    }
    /// The engine starts over with everything.
    pub fn whole(&mut self) {
        self.m.whole = true;
    }
    /// Another sound (undo, redo, Compare). A few knobs are turned back while the notes go on.
    pub fn go_to(&mut self, s: State) {
        let same = |a: &State, b: &State| a.pool().same(&b.pool()) && format!("{:?}", outline(&a.zones)) == format!("{:?}", outline(&b.zones));
        let now = self.m.state();
        self.m.name = s.name.clone();
        if same(&now, &s) {
            let mut want: Vec<(u32, f32)> = s.values.clone();
            let set: std::collections::HashSet<u32> = want.iter().map(|v| v.0).collect();
            want.extend(all_params().iter().filter(|p| !set.contains(&p.id)).map(|p| (p.id, p.default)));
            want.retain(|(id, v)| self.m.a.get(*id).to_bits() != v.to_bits());
            if want.len() <= MANY {
                self.set(&want);
                if self.m.a.changed() == s.values && self.m.a.transform_on() == s.transform {
                    return;
                }
            }
        }
        self.m.a.restore(&s.values, s.transform);
        self.m.zones = Arc::new(s.zones);
        self.m.audio = s.audio;
        self.m.whole = true;
    }
}

/// The zones without their sounds (those are compared by identity).
fn outline(d: &ZoneDoc) -> ZoneDoc {
    let mut d = d.clone();
    for s in &mut d.src {
        (s.add, s.spec, s.formant) = (None, None, None);
        for z in s.groups.iter_mut().flat_map(|g| &mut g.zones) {
            z.audio = None;
        }
    }
    d
}

const SETTINGS: &str = "sound";
const SOUNDS: &str = "samples";
const ZOOM: &str = "zoom";

// Safety: the pointers are into `auto`, which nothing changes, and the wrapper keeps this Arc.
unsafe impl Params for Shared {
    fn param_map(&self) -> Vec<(String, ParamPtr, String)> {
        self.auto.iter().map(|a| (a.key.clone(), a.param.as_ptr(), a.group.to_string())).collect()
    }

    fn serialize_fields(&self) -> BTreeMap<String, String> {
        let mut m = self.model();
        if let Some(u) = &m.unread {
            return u.clone();
        }
        let s = m.state();
        let mut f = BTreeMap::from([(SETTINGS.to_string(), B64.encode(s.write())), (ZOOM.to_string(), f32::from_bits(self.zoom.load(Relaxed)).to_string())]);
        let pool = s.pool();
        if !pool.is_empty() {
            // the samples can be large and DAWs ask often: written again only when they changed
            if m.written.as_ref().is_none_or(|w| !w.0.same(&pool)) {
                let t = B64.encode(pool.write());
                m.written = Some((pool, t));
            }
            if let Some(w) = &m.written {
                f.insert(SOUNDS.into(), w.1.clone());
            }
        }
        f
    }

    fn deserialize_fields(&self, f: &BTreeMap<String, String>) {
        if let Some(z) = f.get(ZOOM).and_then(|z| z.parse::<f32>().ok()) {
            self.zoom.store(z.clamp(0.5, 3.0).to_bits(), Relaxed);
        }
        let Some(settings) = f.get(SETTINGS) else {
            // only the automatable parameters (a generic preset)
            let mut m = self.model();
            m.whole = true;
            let _ = self.send(&mut m);
            return;
        };
        let bytes = |t: &String| B64.decode(t).map_err(|_| "the saved sound is damaged".to_string());
        let read = bytes(settings).and_then(|s| {
            let sounds = f.get(SOUNDS).map(bytes).transpose()?;
            State::read(&s, sounds.as_deref())
        });
        match read {
            Ok(s) => self.load(s),
            Err(e) => {
                nice_error!("Alchemist: {e}");
                self.load(State::default());
                let mut m = lock(&self.model);
                m.messages.push_back(format!("Couldn't open this project's sound: {e}. It stays in the project until you edit something here."));
                m.unread = Some(f.clone());
            }
        }
    }
}
