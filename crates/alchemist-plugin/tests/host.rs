//! Alchemist loaded the way a DAW does it, through Echoes Pro Studio's plug-in host (lg-host): both formats.
//! The window checks need LG_HOST_GUI_TEST=1 and DISPLAY on a headless X.

use std::path::{Path, PathBuf};

use lg_dsp::{Instrument, Plugin};
use lg_host::Backend;

fn bundles(name: &str) -> (PathBuf, PathBuf) {
    let deps = std::env::current_exe().unwrap().parent().unwrap().to_path_buf();
    let so = [deps.join("libalchemist.so"), deps.parent().unwrap().join("libalchemist.so")].into_iter().find(|p| p.exists()).expect("the plug-in library");
    let d = deps.parent().unwrap().join("alchemist-tests").join(name);
    let _ = std::fs::remove_dir_all(&d);
    let v = d.join("Alchemist.vst3");
    let inner = v.join("Contents").join(format!("{}-linux", std::env::consts::ARCH));
    std::fs::create_dir_all(&inner).unwrap();
    let c = d.join("Alchemist.clap");
    std::fs::copy(&so, &c).unwrap();
    std::fs::copy(&so, inner.join("Alchemist.so")).unwrap();
    (c, v)
}

fn peak(s: &mut lg_host::Instance, blocks: usize) -> f32 {
    let mut m = 0f32;
    for _ in 0..blocks {
        let (mut l, mut r) = (vec![0f32; 256], vec![0f32; 256]);
        s.render(&mut l, &mut r);
        m = l.iter().chain(&r).fold(m, |a, x| a.max(x.abs()));
    }
    m
}

fn play(list: Vec<lg_host::PluginInfo>) {
    let i = &list[0];
    println!("{} | {} | {:?} | in {} out {} | {} params | editor {}", i.name, i.vendor, i.kind, i.inputs, i.outputs, i.params, i.has_editor);
    let mut s = lg_host::open(i, 48000.0).unwrap();
    assert_eq!(peak(&mut s, 8), 0.0);
    s.note_on(48, 100);
    let p = peak(&mut s, 200);
    s.note_off(48);
    peak(&mut s, 2000);
    let tail = peak(&mut s, 50);
    println!("peak {p} tail {tail}");
    assert!(p > 0.02 && p < 2.0 && tail < 0.001);
    let id = s.params()[0].id;
    s.set(id, 0.25);
    peak(&mut s, 2);
    let state = s.save_state().unwrap();
    let mut t = lg_host::open(i, 48000.0).unwrap();
    assert!(t.load_state(&state));
    peak(&mut t, 2);
    assert!((t.get(id) - 0.25).abs() < 1e-4, "{}", t.get(id));
}

#[test]
fn clap_plays_and_saves() {
    play(lg_host::clap::describe(&bundles("clap").0).unwrap());
}

#[test]
fn vst3_plays_and_saves() {
    play(lg_host::vst3::describe(&bundles("vst3").1).unwrap());
}

fn shot(p: &mut dyn Backend, win: u32, out: &Path) {
    let start = std::time::Instant::now();
    while start.elapsed().as_millis() < 1500 {
        p.idle();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let ok = std::process::Command::new("import").args(["-window", &win.to_string()]).arg(out).status();
    println!("{} {ok:?}", out.display());
}

#[test]
fn windows_open_inside_the_host() {
    if std::env::var_os("LG_HOST_GUI_TEST").is_none() || !lg_host::editor::x11_available() {
        eprintln!("window check skipped: set LG_HOST_GUI_TEST=1 and DISPLAY to a headless X");
        return;
    }
    let (c, v) = bundles("window");
    let i = lg_host::clap::describe(&c).unwrap().remove(0);
    let mut a = lg_host::clap::ClapPlugin::open(&c, &i.id, 48000.0).unwrap();
    a.open_editor("Alchemist CLAP").unwrap();
    let w = a.editor_window().unwrap();
    let (id, kids, size) = (w.id(), w.children().len(), w.size);
    println!("clap {size:?} {kids}");
    shot(&mut a, id, &c.with_file_name("clap.png"));
    assert_eq!(kids, 1);
    let i = lg_host::vst3::describe(&v).unwrap().remove(0);
    let mut b = lg_host::vst3::Vst3Plugin::open(&v, &i.id, 48000.0).unwrap();
    b.open_editor("Alchemist VST3").unwrap();
    let w = b.editor_window().unwrap();
    let (id, kids, size) = (w.id(), w.children().len(), w.size);
    println!("vst3 {size:?} {kids}");
    shot(&mut b, id, &c.with_file_name("vst3.png"));
    assert_eq!(kids, 1);
    // a project saved with a larger window: it grows, and the host's frame with it
    let state = b.save_state().unwrap();
    let t = String::from_utf8_lossy(&state).into_owned();
    assert!(t.contains("\"zoom\":\"1\""), "{t}");
    let one = t.find("\"zoom\":\"1\"").unwrap() + 8;
    let mut big = state.clone();
    big[one] = b'2';
    assert!(b.load_state(&big));
    shot(&mut b, id, &c.with_file_name("vst3-2.png"));
    let size = b.editor_window().unwrap().size;
    assert_eq!(size, (1146 * 2, 772 * 2));
    b.close_editor();
    b.open_editor("Alchemist VST3").unwrap();
    let id = b.editor_window().unwrap().id();
    shot(&mut b, id, &c.with_file_name("vst3-3.png"));
    assert_eq!(b.editor_window().unwrap().size, size);
    b.close_editor();
    // the first one is still alive after the second closed, and opens again
    a.close_editor();
    a.open_editor("Alchemist CLAP").unwrap();
    a.close_editor();
}
