//! What the app does that a DAW would do for the plug-in: it listens to every MIDI keyboard,
//! also ones plugged in while it runs.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering::*};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// A MIDI message and its length.
pub type Msg = ([u8; 3], usize);

static LISTEN: AtomicBool = AtomicBool::new(false);

/// Runs Alchemist as an app of its own.
pub fn run() {
    #[cfg(windows)]
    {
        // (no console window of its own; started from a terminal, `--help` still answers there)
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn AttachConsole(process: u32) -> i32;
        }
        unsafe { AttachConsole(u32::MAX) };
    }
    // a MIDI input chosen on the command line is the wrapper's business
    LISTEN.store(!std::env::args().any(|a| a.starts_with("--midi-input") || a.starts_with("--connect-jack-midi-input")), Relaxed);
    nice_plug::prelude::nice_export_standalone::<crate::Alchemist>();
}

/// The keyboards, for as long as it's kept.
pub struct Keyboards {
    quit: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Keyboards {
    fn drop(&mut self) {
        self.quit.store(true, Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Starts listening when this is the app; the messages arrive in the queue.
pub fn keyboards() -> Option<(Keyboards, rtrb::Consumer<Msg>)> {
    if !LISTEN.load(Relaxed) {
        return None;
    }
    let (tx, rx) = rtrb::RingBuffer::new(1024);
    let quit = Arc::new(AtomicBool::new(false));
    let q = quit.clone();
    let thread = std::thread::Builder::new().name("alchemist midi".into()).spawn(move || listen(&q, Arc::new(Mutex::new(tx)))).ok();
    Some((Keyboards { quit, thread }, rx))
}

fn send(tx: &Mutex<rtrb::Producer<Msg>>, m: &[u8]) {
    // (no system exclusive, clock or active sensing)
    if (1..=3).contains(&m.len()) && m[0] < 0xf0 {
        let mut b = [0; 3];
        b[..m.len()].copy_from_slice(m);
        let _ = tx.lock().unwrap_or_else(PoisonError::into_inner).push((b, m.len()));
    }
}

fn listen(quit: &AtomicBool, tx: Arc<Mutex<rtrb::Producer<Msg>>>) {
    let Ok(probe) = midir::MidiInput::new("Alchemist ports") else { return };
    let mut open: HashMap<String, midir::MidiInputConnection<()>> = HashMap::new();
    while !quit.load(Relaxed) {
        let ports = probe.ports();
        let before = open.len();
        open.retain(|id, _| ports.iter().any(|p| p.id() == *id));
        if open.len() != before {
            // a keyboard went with its keys down
            send(&tx, &[0xb0, 123, 0]);
        }
        for p in &ports {
            let name = probe.port_name(p).unwrap_or_default();
            if open.contains_key(&p.id()) || name.contains("Midi Through") || name.contains("Alchemist") {
                continue;
            }
            let tx = tx.clone();
            if let Ok(input) = midir::MidiInput::new("Alchemist")
                && let Ok(c) = input.connect(p, "Alchemist keyboard", move |_, m, _| send(&tx, m), ())
            {
                open.insert(p.id(), c);
            }
        }
        for _ in 0..15 {
            if quit.load(Relaxed) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use midir::os::unix::VirtualOutput;

    /// A keyboard plugged in while the app runs, played and unplugged (needs ALSA's sequencer).
    #[test]
    fn a_keyboard_is_found_and_lost() {
        if !std::path::Path::new("/dev/snd/seq").exists() {
            eprintln!("skipped: no ALSA sequencer");
            return;
        }
        let (tx, mut rx) = rtrb::RingBuffer::new(1024);
        let quit = Arc::new(AtomicBool::new(false));
        let q = quit.clone();
        let t = std::thread::spawn(move || listen(&q, Arc::new(Mutex::new(tx))));
        let mut wait = |what: Msg, act: &mut dyn FnMut()| {
            (0..100).any(|_| {
                act();
                std::thread::sleep(Duration::from_millis(50));
                std::iter::from_fn(|| rx.pop().ok()).any(|m| m == what)
            })
        };
        std::thread::sleep(Duration::from_millis(300));
        let mut keys = midir::MidiOutput::new("Test Keyboard").unwrap().create_virtual("Test Keyboard").unwrap();
        // (sent again until the app has found it)
        assert!(wait(([0x93, 60, 99], 3), &mut || keys.send(&[0x93, 60, 99]).unwrap()));
        assert!(wait(([0xd0, 40, 0], 2), &mut || keys.send(&[0xd0, 40]).unwrap()));
        drop(keys);
        assert!(wait(([0xb0, 123, 0], 3), &mut || {}));
        quit.store(true, Relaxed);
        t.join().unwrap();
    }
}
