//! The system's file dialogs without stopping the window: the dialog runs on its own, the window
//! goes on drawing, and the file chosen comes back on a later frame. (In a plug-in the window's
//! thread is often the DAW's own: a dialog that waits there would freeze the DAW.)

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};

struct Open {
    /// What the file is for, in the window's own words.
    tag: String,
    rx: Receiver<Option<PathBuf>>,
}

type Slot = Arc<Mutex<Option<Open>>>;

fn slot(ctx: &egui::Context, key: u64) -> Slot {
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Slot>(egui::Id::unique(("alch-dialog", key))).clone())
}

/// Asks for a file. One dialog at a time for each instance: asking again while one is open does
/// nothing.
pub fn ask(ctx: &egui::Context, key: u64, tag: &str, title: &str, kind: &str, extensions: &[&str]) {
    let exts: Vec<String> = extensions.iter().flat_map(|e| [e.to_lowercase(), e.to_uppercase()]).collect();
    let (title, kind) = (title.to_string(), kind.to_string());
    ask_with(ctx, key, tag, move || pick(title, kind, exts));
}

/// The same with the dialog given (tests answer it themselves). `start` runs here and returns
/// the wait, which runs on a thread of its own.
fn ask_with<W: FnOnce() -> Option<PathBuf> + Send + 'static>(ctx: &egui::Context, key: u64, tag: &str, start: impl FnOnce() -> W) {
    let slot = slot(ctx, key);
    let Ok(mut s) = slot.lock() else { return };
    if s.is_some() {
        return;
    }
    let (tx, rx) = channel();
    let wait = start();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let _ = tx.send(wait());
        ctx.request_repaint();
    });
    *s = Some(Open { tag: tag.to_string(), rx });
}

/// The file chosen since the last frame, with what it's for. (Cancel: nothing.)
pub fn answer(ctx: &egui::Context, key: u64) -> Option<(String, PathBuf)> {
    let slot = slot(ctx, key);
    let mut s = slot.lock().ok()?;
    match s.as_ref()?.rx.try_recv() {
        Ok(file) => {
            let open = s.take()?;
            file.map(|f| (open.tag, f))
        }
        Err(TryRecvError::Disconnected) => {
            *s = None;
            None
        }
        Err(TryRecvError::Empty) => None,
    }
}

/// Linux and Windows: the whole dialog runs on the waiting thread.
#[cfg(not(target_os = "macos"))]
fn pick(title: String, kind: String, exts: Vec<String>) -> impl FnOnce() -> Option<PathBuf> + Send + 'static {
    move || rfd::FileDialog::new().set_title(title).add_filter(kind, &exts).pick_file()
}

/// macOS: panels must be opened from the main thread, where the window draws; only the wait for
/// the answer goes elsewhere.
#[cfg(target_os = "macos")]
fn pick(title: String, kind: String, exts: Vec<String>) -> impl FnOnce() -> Option<PathBuf> + Send + 'static {
    let file = rfd::AsyncFileDialog::new().set_title(title).add_filter(kind, &exts).pick_file();
    move || block_on(file).map(|f| f.path().to_path_buf())
}

#[cfg(target_os = "macos")]
fn block_on<F: Future>(f: F) -> F::Output {
    struct Unpark(std::thread::Thread);
    impl std::task::Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = Arc::new(Unpark(std::thread::current())).into();
    let mut cx = std::task::Context::from_waker(&waker);
    let mut f = std::pin::pin!(f);
    loop {
        match f.as_mut().poll(&mut cx) {
            std::task::Poll::Ready(v) => return v,
            std::task::Poll::Pending => std::thread::park(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wait(ctx: &egui::Context, key: u64) -> Option<(String, PathBuf)> {
        for _ in 0..200 {
            if let Some(a) = answer(ctx, key) {
                return Some(a);
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        None
    }

    #[test]
    fn the_window_goes_on_while_a_dialog_is_open() {
        let ctx = egui::Context::default();
        let (tx, rx) = channel::<Option<PathBuf>>();
        ask_with(&ctx, 1, "image:2", || move || rx.recv().ok().flatten());
        assert_eq!(answer(&ctx, 1), None, "still open: nothing waits for it");
        // a second question while the first is open isn't asked, another instance's is
        ask_with(&ctx, 1, "midi", || || Some("no.mid".into()));
        ask_with(&ctx, 2, "midi", || || Some("other.mid".into()));
        assert_eq!(wait(&ctx, 2), Some(("midi".into(), "other.mid".into())));
        tx.send(Some("a.png".into())).unwrap();
        assert_eq!(wait(&ctx, 1), Some(("image:2".into(), "a.png".into())));
        assert_eq!(answer(&ctx, 1), None, "taken once");
        // cancelled: nothing comes back and the next question is asked
        ask_with(&ctx, 1, "x", || || None);
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert_eq!(answer(&ctx, 1), None);
        ask_with(&ctx, 1, "y", || || Some("b".into()));
        assert_eq!(wait(&ctx, 1), Some(("y".into(), "b".into())));
    }
}
