//! The window: Alchemist's own panel (crates/lg-alchemy-ui) under a slim bar with undo, Compare,
//! messages, the extended parameters and the zoom.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering::*;
use std::time::{Duration, Instant};

use egui::{Align2, Color32, Rect, Sense, pos2, vec2};
use lg_alchemy_ui::host::{AlchemistHost, Audition, Frame as Panel, FxValues, Meters, SourceAudio};
use lg_alchemy_ui::menuscroll::PopupFit as _;
use lg_alchemy_ui::pane::Pane;
use lg_alchemy_ui::{alchemywin, glyphs, look, params, settings};
use lg_dsp::{Param as Def, Plugin as _};
use lg_synth::alchemy::{Alchemy, all_params};
use lg_synth::alchemy_state::State;
use lg_synth::alchemy_zones::ZoneDoc;
use nice_plug::context::gui::GuiContext;
use nice_plug::editor::SizeConstraints;
use nice_plug::prelude::*;
use nice_plug_egui::baseview::dpi::LogicalSize;
use nice_plug_egui::{EguiEditor, EguiEditorState, EguiNiceSettings, KeyCapture, NiceEguiApp, RepaintNotifier, create_egui_editor};

use crate::core::Shared;

const BAR: f32 = 34.0;
pub const SIZE: egui::Vec2 = vec2(alchemywin::W, alchemywin::H + BAR);
const ZOOM_MIN: f32 = 0.5;
const ZOOM_MAX: f32 = 3.0;
const ZOOMS: &[f32] = &[0.75, 0.9, 1.0, 1.25, 1.5, 2.0];
/// How long a message stays.
const MESSAGE: Duration = Duration::from_secs(6);
const UNDO_STEPS: usize = 100;

pub struct Window {
    shared: Arc<Shared>,
    gui: Option<GuiContext>,
    keep: Keep,
}

/// What the window remembers from frame to frame.
struct Keep {
    key: u64,
    vals: Vec<f32>,
    texts: Vec<Option<String>>,
    meters: Meters,
    message: Option<(String, Instant)>,
    /// The zoom drawn last, the one asked for last, and the window's size in the DAW's units.
    zoom: f32,
    set_zoom: f32,
    px: Option<egui::Vec2>,
    /// A drag is going on: one undo step, and the DAW's parameters it holds.
    drag: bool,
    held: Vec<usize>,
    more: bool,
    /// The edited sound while Compare plays the one before the edits.
    compare: Option<State>,
    /// The sound as it was loaded, for Compare.
    clean: Option<State>,
    loads: u64,
    /// Musical typing in the app: the keys down (key, note) and the octave.
    typed: Vec<(egui::Key, u8)>,
    octave: i32,
}

impl Keep {
    fn new() -> Keep {
        static KEYS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Keep {
            key: KEYS.fetch_add(1, Relaxed),
            vals: Vec::new(),
            texts: Vec::new(),
            meters: Meters::default(),
            message: None,
            zoom: 1.0,
            set_zoom: 1.0,
            px: None,
            drag: false,
            held: Vec::new(),
            more: false,
            compare: None,
            clean: None,
            loads: 0,
            typed: Vec::new(),
            octave: 4,
        }
    }
}

impl Keep {
    /// The zoom (`Shared::zoom`: from the menu or a project), and the window's size that goes with
    /// it; dragging the window's corner zooms the panel to fit.
    fn zoom(&mut self, s: &Shared, ctx: &egui::Context) {
        let want = f32::from_bits(s.zoom.load(Relaxed));
        let z = ctx.zoom_factor();
        if want != z && want != self.set_zoom {
            ctx.set_zoom_factor(want);
        }
        self.set_zoom = want;
        let px = ctx.viewport_rect().size() * z;
        if z != self.zoom {
            self.zoom = z;
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(SIZE));
        } else if self.px.is_some_and(|p| (p - px).abs().max_elem() > 1.0) {
            let fit = (px / SIZE).min_elem().clamp(ZOOM_MIN, ZOOM_MAX);
            if (fit - z).abs() > 0.004 {
                s.zoom.store(fit.to_bits(), Relaxed);
            }
        }
        self.px = Some(px);
    }
}

pub fn editor(shared: Arc<Shared>) -> Option<EguiEditor<Window>> {
    // (the saved zoom comes with the first frame, as if chosen from the menu: the DAW is told
    // the size without it before that)
    let state = EguiEditorState::from_size(LogicalSize::new(SIZE.x as f64, SIZE.y as f64), 1.0);
    let keep = Keep::new();
    let size = |z: f32| Some(LogicalSize::new(SIZE.x * z, SIZE.y * z));
    let hint = ResizeHint {
        preserve_aspect_ratio: true,
        aspect_ratio_width: SIZE.x as u32,
        aspect_ratio_height: SIZE.y as u32,
        size_constraints: SizeConstraints::Logical { min_size: size(ZOOM_MIN), max_size: size(ZOOM_MAX) },
        ..ResizeHint::RESIZABLE
    };
    create_egui_editor(state, RepaintNotifier::new(), EguiNiceSettings::new().with_tile("Alchemist").with_resize_hint(hint), Window { shared, gui: None, keep })
}

impl NiceEguiApp for Window {
    fn build(&mut self, ctx: egui::Context, gui: GuiContext, _: &mut nice_plug_egui::Frame) -> Result<(), nice_plug_egui::baseview::HandlerError> {
        look::apply_style(&ctx, true);
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        self.keep.zoom = ctx.zoom_factor();
        self.keep.set_zoom = self.keep.zoom;
        self.keep.px = None;
        self.gui = Some(gui);
        Ok(())
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut nice_plug_egui::Frame) {
        let ctx = ui.ctx().clone();
        let app = self.gui.as_ref().is_some_and(|g| g.plugin_api() == PluginApi::Standalone);
        // the DAW keeps its key commands (Space, …) unless a text field is being typed in
        frame.set_key_capture(if app || ctx.egui_wants_keyboard_input() { KeyCapture::CaptureAll } else { KeyCapture::IgnoreAll });
        draw(&self.shared, self.gui.as_ref(), &mut self.keep, &ctx, app);
        self.keep.zoom(&self.shared, &ctx);
        // the displays move
        ctx.request_repaint_after(Duration::from_millis(16));
    }

    fn editor_closed(&mut self) {
        let mut h = Host::new(&self.shared, self.gui.as_ref(), &mut self.keep);
        h.let_go();
        h.keys_up();
        self.gui = None;
    }
}

fn draw(shared: &Shared, gui: Option<&GuiContext>, keep: &mut Keep, ctx: &egui::Context, app: bool) {
    let mut h = Host::new(shared, gui, keep);
    h.keys(ctx, app);
    alchemywin::window(&mut h, ctx);
    h.finish(ctx);
}

/// One frame's `AlchemistHost`.
struct Host<'a> {
    s: &'a Shared,
    gui: Option<&'a GuiContext>,
    k: &'a mut Keep,
}

impl<'a> Host<'a> {
    fn new(s: &'a Shared, gui: Option<&'a GuiContext>, k: &'a mut Keep) -> Host<'a> {
        let mut h = Host { s, gui, k };
        let loads = {
            let mut m = h.s.model();
            if let Some(t) = m.messages.pop_front() {
                h.k.message = Some((t, Instant::now()));
            }
            m.loads
        };
        if loads != h.k.loads {
            (h.k.loads, h.k.compare, h.k.clean) = (loads, None, None);
        }
        h.reread();
        h
    }

    /// The values and their texts, where they changed.
    fn reread(&mut self) {
        let m = self.s.model();
        let now = m.a.values();
        let first = self.k.vals.len() != now.len();
        if first {
            self.k.vals = now.to_vec();
            self.k.texts = all_params().iter().zip(now).map(|(p, v)| m.a.value_text(p.id, *v)).collect();
            return;
        }
        let mut kinds = false;
        for (i, p) in all_params().iter().enumerate() {
            if self.k.vals[i].to_bits() != now[i].to_bits() {
                self.k.vals[i] = now[i];
                self.k.texts[i] = m.a.value_text(p.id, now[i]);
                kinds |= is_fx(p.id);
            }
        }
        if kinds {
            // (an effect knob's text depends on the slot's type)
            for (i, p) in all_params().iter().enumerate().filter(|(_, p)| is_fx(p.id)) {
                self.k.texts[i] = m.a.value_text(p.id, now[i]);
            }
        }
    }

    /// Every change of this frame goes to the engine and the DAW.
    fn finish(&mut self, ctx: &egui::Context) {
        let told = self.s.flush();
        if let Some(g) = self.gui {
            let set = g.param_setter();
            for (i, v) in told {
                let p = &self.s.auto[i].param;
                if !self.k.held.contains(&i) {
                    set.begin_set_parameter(p);
                    self.k.held.push(i);
                }
                set.set_parameter(p, v);
            }
        }
        if !ctx.input(|i| i.pointer.any_down()) {
            self.let_go();
        }
    }

    /// The mouse is up: the gestures end.
    fn let_go(&mut self) {
        self.k.drag = false;
        for i in self.k.held.drain(..) {
            if let Some(g) = self.gui {
                g.param_setter().end_set_parameter(&self.s.auto[i].param);
            }
        }
    }

    fn turn(&mut self, redo: bool) -> bool {
        // (while Compare plays the old sound, the edited one is what the step leaves)
        let edited = self.k.compare.take();
        let was = self.s.model().name.clone();
        let said = self.s.edit(|e| {
            let now = edited.unwrap_or_else(|| e.m.state());
            let from = if redo { &mut e.m.redo } else { &mut e.m.undo };
            let (what, s) = from.pop()?;
            let to = if redo { &mut e.m.undo } else { &mut e.m.redo };
            to.push((what.clone(), now));
            e.go_to(s);
            Some(what)
        });
        self.reread();
        if self.s.model().name != was {
            self.k.clean = None;
        }
        let done = said.is_some();
        if let Some(w) = said {
            self.tell(format!("{} {w}", if redo { "Redo" } else { "Undo" }));
        }
        done
    }

    /// Undo keys, and the app's musical typing (A–K white keys, W–U black, Z / X octave).
    fn keys(&mut self, ctx: &egui::Context, app: bool) {
        if ctx.egui_wants_keyboard_input() {
            return self.keys_up();
        }
        let undo = |shift: bool| egui::KeyboardShortcut::new(if shift { egui::Modifiers::COMMAND | egui::Modifiers::SHIFT } else { egui::Modifiers::COMMAND }, egui::Key::Z);
        if ctx.input_mut(|i| i.consume_shortcut(&undo(true))) {
            self.turn(true);
        } else if ctx.input_mut(|i| i.consume_shortcut(&undo(false))) {
            self.turn(false);
        }
        if !app {
            return;
        }
        use egui::Key::*;
        const NOTES: [egui::Key; 16] = [A, W, S, E, D, F, T, G, Y, H, U, J, K, O, L, P];
        for e in ctx.input(|i| i.events.clone()) {
            let egui::Event::Key { key, pressed, repeat, modifiers, .. } = e else { continue };
            if pressed && (repeat || modifiers.command || modifiers.ctrl || modifiers.alt) {
                continue;
            }
            match (key, pressed) {
                (Z, true) => self.k.octave = (self.k.octave - 1).max(0),
                (X, true) => self.k.octave = (self.k.octave + 1).min(8),
                (_, true) => {
                    if let Some(k) = NOTES.iter().position(|n| *n == key).filter(|_| !self.k.typed.iter().any(|t| t.0 == key)) {
                        let note = (self.k.octave * 12 + 12 + k as i32).clamp(0, 127) as u8;
                        self.k.typed.push((key, note));
                        self.s.key(note, true);
                    }
                }
                (_, false) => {
                    if let Some(k) = self.k.typed.iter().position(|t| t.0 == key) {
                        self.s.key(self.k.typed.remove(k).1, false);
                    }
                }
            }
        }
        if !ctx.input(|i| i.focused) {
            self.keys_up();
        }
    }
    fn keys_up(&mut self) {
        for (_, n) in self.k.typed.drain(..) {
            self.s.key(n, false);
        }
    }

    /// The bar above the panel: what a DAW's own plug-in window may not have.
    fn bar(&mut self, ui: &mut egui::Ui, r: Rect, ext: bool) {
        let p = ui.painter().clone();
        p.rect_filled(r, 0.0, Color32::from_rgb(0x1c, 0x20, 0x26));
        let y = r.center().y;
        let button = |ui: &mut egui::Ui, x: f32, w: f32, icon: &str, text: &str, on: bool, enabled: bool, tip: &str| -> egui::Response {
            let b = Rect::from_center_size(pos2(x + w / 2.0, y), vec2(w, 22.0));
            let resp = ui.interact(b, egui::Id::unique(("alch-bar", tip)), if enabled { Sense::click() } else { Sense::hover() }).on_hover_text(tip);
            let bg = if on { look::accent() } else if resp.hovered() && enabled { Color32::from_rgb(0x3c, 0x44, 0x4e) } else { Color32::from_rgb(0x2c, 0x33, 0x3b) };
            let p = ui.painter();
            p.rect_filled(b, 5.0, bg);
            let col = if enabled { Color32::from_gray(0xe2) } else { Color32::from_gray(0x66) };
            if icon.is_empty() {
                p.text(b.center(), Align2::CENTER_CENTER, text, look::regular(12.0), col);
            } else {
                glyphs::paint(p, b, icon, 13.0, col);
            }
            resp
        };
        let mut x = r.min.x + 10.0;
        let (undo, redo) = {
            let m = self.s.model();
            (m.undo.last().map(|u| u.0.clone()), m.redo.last().map(|u| u.0.clone()))
        };
        if button(ui, x, 28.0, glyphs::ph::ARROW_U_UP_LEFT, "", false, undo.is_some(), "Undo").clicked() {
            self.turn(false);
        }
        x += 30.0;
        if button(ui, x, 28.0, glyphs::ph::ARROW_U_UP_RIGHT, "", false, redo.is_some(), "Redo").clicked() {
            self.turn(true);
        }
        x += 36.0;
        let can = self.k.compare.is_some() || self.k.clean.is_some();
        if button(ui, x, 72.0, "", "Compare", self.k.compare.is_some(), can, "Hear the sound as it was before your edits").clicked() {
            self.compare();
        }
        x += 80.0;
        let o = button(ui, x, 72.0, "", "Default", false, true, "The sound new instances start with");
        egui::Popup::menu(&o).show_fit(|ui| {
            let file = settings::user_default("Alchemy");
            if ui.button("Start new instances with this sound's settings").clicked() {
                let ok = {
                    let m = self.s.model();
                    settings::write_setting("Alchemy", settings::USER_DEFAULT, all_params(), m.a.values()).is_some()
                };
                self.tell(if ok { "New instances start with these settings".into() } else { "Couldn't save the default".into() });
            }
            if ui.add_enabled(file.is_some(), egui::Button::new("Back to the factory default")).clicked()
                && let Some(f) = file
            {
                let ok = std::fs::remove_file(f).is_ok();
                self.tell(if ok { "New instances start with the factory default".into() } else { "Couldn't remove the default".into() });
            }
        });
        x += 80.0;
        // right: zoom, the extended parameters
        let zoom = ui.ctx().zoom_factor();
        let z = button(ui, r.max.x - 66.0, 56.0, "", &format!("{:.0}%", zoom * 100.0), false, true, "Window size");
        egui::Popup::menu(&z).show_fit(|ui| {
            for s in ZOOMS {
                if ui.add(egui::Button::selectable((zoom - s).abs() < 0.01, format!("{:.0}%", s * 100.0))).clicked() {
                    self.s.zoom.store(s.to_bits(), Relaxed);
                }
            }
        });
        if ext && button(ui, r.max.x - 150.0, 78.0, "", "Extended", self.k.more, true, "Extended Parameters").clicked() {
            self.k.more = !self.k.more;
        }
        if let Some((t, at)) = &self.k.message {
            if at.elapsed() > MESSAGE {
                self.k.message = None;
            } else {
                let room = Rect::from_min_max(pos2(x, r.min.y), pos2(r.max.x - 156.0, r.max.y));
                let g = ui.fonts_mut(|f| f.layout_job(egui::text::LayoutJob { wrap: egui::text::TextWrapping::truncate_at_width(room.width()), ..egui::text::LayoutJob::simple_singleline(t.clone(), look::regular(12.0), Color32::from_gray(0xc4)) }));
                p.galley(pos2(room.min.x, y - g.size().y / 2.0), g, Color32::WHITE);
                ui.interact(room, egui::Id::unique("alch-message"), Sense::hover()).on_hover_text(t.as_str());
            }
        }
    }

    fn compare(&mut self) {
        let to = match self.k.compare.take() {
            Some(edited) => Some(edited),
            None => self.k.clean.clone().inspect(|_| self.k.compare = Some(self.s.model().state())),
        };
        if let Some(s) = to {
            self.s.edit(|e| e.go_to(s));
            self.reread();
        }
    }
}

fn is_fx(id: u32) -> bool {
    lg_synth::alchemy::live::fx_unit(id).is_some()
}

impl AlchemistHost for Host<'_> {
    fn key(&self) -> u64 {
        self.k.key
    }
    fn index(&self) -> usize {
        0
    }

    fn values(&self) -> (&[Def], &[f32]) {
        (all_params(), &self.k.vals)
    }
    fn set_params(&mut self, set: &[(u32, f32)]) {
        if !set.is_empty() {
            self.s.edit(|e| e.set(set));
            self.reread();
        }
    }
    fn meters(&mut self, src: usize) -> Meters {
        self.s.meter_src.store(src, Relaxed);
        if let Some(m) = self.s.meters() {
            self.k.meters = m;
        }
        self.k.meters.clone()
    }
    fn fx(&mut self) -> Vec<FxValues> {
        read_fx(&self.s.model().a)
    }

    fn zones(&self) -> ZoneDoc {
        (*self.s.model().zones).clone()
    }
    fn set_zones(&mut self, doc: ZoneDoc) {
        self.s.edit(|e| e.zones(doc));
    }
    fn audio(&self) -> Option<SourceAudio> {
        self.s.model().audio.clone()
    }
    fn set_audio(&mut self, audio: Option<SourceAudio>) {
        self.s.edit(|e| e.audio(audio));
    }
    fn reload(&mut self) {
        self.s.edit(|e| e.whole());
        self.reread();
    }

    fn preset_name(&self) -> String {
        self.s.model().name.clone()
    }
    fn set_preset_name(&mut self, name: &str) {
        // a preset came in or was saved: Compare starts from here
        (self.k.compare, self.k.clean) = (None, None);
        self.s.edit(|e| e.m.name = name.to_string());
    }

    fn checkpoint(&mut self, what: &str) {
        // (editing while Compare plays the old sound: the edits so far stay an undo step away)
        let edited = self.k.compare.take();
        let s = self.s.edit(|e| {
            if let Some(x) = edited {
                e.m.undo.push(("Compare".into(), x));
            }
            let s = e.m.state();
            e.m.undo.push((what.to_string(), s.clone()));
            if e.m.undo.len() > UNDO_STEPS {
                e.m.undo.remove(0);
            }
            e.m.redo.clear();
            s
        });
        self.k.clean.get_or_insert(s);
    }
    fn checkpoint_once(&mut self, ctx: &egui::Context, what: &str) {
        if !self.k.drag {
            self.checkpoint(what);
            self.k.drag = ctx.input(|i| i.pointer.any_down());
        }
    }
    fn undo(&mut self) -> bool {
        self.turn(false)
    }
    fn redo(&mut self) -> bool {
        self.turn(true)
    }
    fn history(&self) -> Vec<String> {
        self.s.model().undo.iter().map(|u| u.0.clone()).collect()
    }

    fn tell(&mut self, message: String) {
        self.k.message = Some((message, Instant::now()));
    }
    fn audition(&mut self, a: Audition) {
        self.s.audition(a);
    }
    fn preview_file(&mut self, file: &Path) {
        self.s.play_file(file.to_path_buf());
    }
    fn take_notes(&mut self) -> Vec<u8> {
        self.s.notes()
    }
    fn take_dropped(&mut self, ctx: &egui::Context) -> (Vec<PathBuf>, Option<egui::Pos2>) {
        ctx.input(|i| (i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect(), i.pointer.latest_pos()))
    }
    fn dragging_files(&self, ctx: &egui::Context) -> bool {
        ctx.input(|i| !i.raw.hovered_files.is_empty())
    }

    fn frame(&mut self, ctx: &egui::Context, f: &Panel, body: &mut dyn FnMut(&mut Pane)) -> Vec<String> {
        let mut actions = Vec::new();
        let mut set = Vec::new();
        egui::Area::new(egui::Id::unique("alch-window")).order(egui::Order::Background).fixed_pos(pos2(0.0, 0.0)).constrain(false).show(ctx, |ui| {
            let o = pos2(0.0, 0.0);
            ui.allocate_rect(Rect::from_min_size(o, SIZE), Sense::hover());
            ui.painter().rect_filled(Rect::from_min_size(o, SIZE), 0.0, f.skin.bg);
            self.bar(ui, Rect::from_min_size(o, vec2(SIZE.x, BAR)), !f.ext.is_empty());
            let at = Rect::from_min_size(o + vec2(0.0, BAR), f.size);
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(at));
            let mut pane = Pane { ui: &mut child, o: at.min, params: all_params(), vals: &self.k.vals, texts: &self.k.texts, set: Vec::new(), skin: f.skin, t: 0, actions: Vec::new() };
            body(&mut pane);
            set = std::mem::take(&mut pane.set);
            actions = std::mem::take(&mut pane.actions);
        });
        if self.k.more {
            let list: Vec<Def> = f.ext.iter().filter_map(|id| all_params().iter().find(|p| p.id == *id).cloned()).collect();
            let at = |id: u32| all_params().iter().position(|p| p.id == id);
            let vals: Vec<f32> = list.iter().map(|p| at(p.id).map_or(0.0, |i| self.k.vals[i])).collect();
            let texts: Vec<Option<String>> = list.iter().map(|p| at(p.id).and_then(|i| self.k.texts[i].clone())).collect();
            let mut open = true;
            egui::Window::new("Extended Parameters").open(&mut open).collapsible(false).resizable(false).default_pos(pos2(SIZE.x - 480.0, BAR + 8.0)).show(ctx, |ui| {
                ui.set_width(440.0);
                set.extend(params::control_rows(ui, &list, &vals, &texts, "alch-ext"));
            });
            self.k.more = open;
        }
        if !set.is_empty() {
            self.checkpoint_once(ctx, "Alchemist Setting");
            self.set_params(&set);
        }
        actions
    }
}

fn read_fx(a: &Alchemy) -> Vec<FxValues> {
    lg_alchemy_ui::host::read_fx(a)
}

#[cfg(test)]
mod tests {
    //! The real window without a screen: frames with a mouse and keys, and what they did.
    use super::*;
    use crate::core;

    struct Win {
        s: Arc<Shared>,
        _w: core::Worker,
        _ends: core::AudioEnds,
        k: Keep,
        ctx: egui::Context,
        texts: Vec<(String, egui::Pos2)>,
        time: f64,
    }
    impl Win {
        fn new() -> Win {
            lg_alchemy_ui::alchlib::without_seeding();
            let (s, ends, w) = core::new();
            let ctx = egui::Context::default();
            look::apply_style(&ctx, true);
            let mut w = Win { s, _w: w, _ends: ends, k: Keep::new(), ctx, texts: Vec::new(), time: 0.0 };
            w.frames(3);
            w
        }
        fn frame(&mut self, events: Vec<egui::Event>) {
            self.time += 1.0 / 60.0;
            let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), SIZE)), time: Some(self.time), events, ..Default::default() };
            let (s, k) = (&self.s, &mut self.k);
            let mut out = self.ctx.clone().run_ui(raw, |ui| draw(s, None, k, &ui.ctx().clone(), true));
            out.textures_delta.clear();
            self.texts.clear();
            for c in out.shapes {
                texts(&c.shape, &mut self.texts);
            }
        }
        fn frames(&mut self, n: usize) {
            (0..n).for_each(|_| self.frame(Vec::new()));
        }
        fn button(&mut self, at: egui::Pos2, pressed: bool) {
            self.frame(vec![egui::Event::PointerMoved(at), egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() }]);
        }
        fn click(&mut self, at: egui::Pos2) {
            self.frame(vec![egui::Event::PointerMoved(at)]);
            self.button(at, true);
            self.button(at, false);
            // (no double click with the next one)
            self.time += 1.0;
            self.frames(3);
        }
        fn at(&self, text: &str) -> egui::Pos2 {
            self.texts.iter().find(|t| t.0 == text).unwrap_or_else(|| panic!("no {text:?} in {:?}", self.texts.iter().map(|t| &t.0).collect::<Vec<_>>())).1
        }
        fn shows(&self, text: &str) -> bool {
            self.texts.iter().any(|t| t.0 == text)
        }
        fn drag(&mut self, from: egui::Pos2, by: egui::Vec2) {
            self.frame(vec![egui::Event::PointerMoved(from)]);
            self.button(from, true);
            for i in 1..=8 {
                self.frame(vec![egui::Event::PointerMoved(from + by * (i as f32 / 8.0))]);
            }
            self.button(from + by, false);
            self.time += 1.0;
            self.frames(2);
        }
        fn key(&mut self, key: egui::Key, pressed: bool, modifiers: egui::Modifiers) {
            self.frame(vec![egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }]);
        }
        fn values(&self) -> Vec<f32> {
            self.s.model().a.values().to_vec()
        }
        fn undos(&self) -> usize {
            self.s.model().undo.len()
        }
    }
    fn texts(s: &egui::Shape, out: &mut Vec<(String, egui::Pos2)>) {
        match s {
            egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect().center())),
            egui::Shape::Vec(v) => v.iter().for_each(|s| texts(s, out)),
            _ => {}
        }
    }
    /// The main filter's Cutoff knob, over its name.
    fn cutoff(w: &Win) -> egui::Pos2 {
        w.at("Cutoff") - vec2(0.0, 26.0)
    }

    #[test]
    fn a_knob_drag_is_one_undo_step() {
        let mut w = Win::new();
        let before = w.values();
        w.drag(cutoff(&w), vec2(0.0, 40.0));
        let after = w.values();
        let moved: Vec<u32> = all_params().iter().zip(before.iter().zip(&after)).filter(|(_, (a, b))| a != b).map(|(p, _)| p.id).collect();
        assert!(!moved.is_empty() && moved.len() <= 2, "{moved:?}");
        assert_eq!(w.undos(), 1);
        w.key(egui::Key::Z, true, egui::Modifiers::COMMAND);
        w.frames(2);
        assert_eq!(w.values(), before);
        w.key(egui::Key::Z, true, egui::Modifiers::COMMAND | egui::Modifiers::SHIFT);
        w.frames(2);
        assert_eq!(w.values(), after);
    }

    #[test]
    fn compare_plays_the_sound_before_the_edits() {
        let mut w = Win::new();
        let before = w.values();
        w.drag(cutoff(&w), vec2(0.0, 40.0));
        let edited = w.values();
        w.click(w.at("Compare"));
        assert_eq!(w.values(), before);
        w.click(w.at("Compare"));
        assert_eq!(w.values(), edited);
        // an edit while the old sound plays: the edited one is still an undo step away
        w.click(w.at("Compare"));
        w.drag(cutoff(&w), vec2(0.0, -30.0));
        w.key(egui::Key::Z, true, egui::Modifiers::COMMAND);
        w.key(egui::Key::Z, true, egui::Modifiers::COMMAND);
        w.frames(1);
        assert_eq!(w.values(), edited);
    }

    /// Two instances in one DAW, their windows drawn in turn.
    #[test]
    fn two_windows_keep_to_themselves() {
        let (mut a, mut b) = (Win::new(), Win::new());
        assert!(a.shows("SOURCES") && b.shows("SOURCES"));
        let first = b.values();
        a.click(a.at("SIMPLE"));
        b.frames(3);
        a.frames(3);
        assert!(!a.shows("SOURCES") && b.shows("SOURCES"));
        lg_alchemy_ui::alchlib::load(&mut Host::new(&a.s, None, &mut a.k), "Dark Cathedral");
        a.frames(2);
        b.frames(2);
        assert!(a.shows("Dark Cathedral") && !b.shows("Dark Cathedral"));
        assert_eq!(b.values(), first);
        assert_eq!((a.undos(), b.undos()), (1, 0));
        let sound = a.values();
        b.drag(cutoff(&b), vec2(0.0, 40.0));
        a.frames(2);
        assert_eq!(a.values(), sound);
        assert_ne!(b.values(), first);
    }

    /// Every page draws with every kind of preset loaded, and drawing alone changes nothing.
    #[test]
    fn looking_around_changes_nothing() {
        let mut w = Win::new();
        for n in lg_synth::alchemy_presets::names().into_iter().step_by(9) {
            lg_alchemy_ui::alchlib::load(&mut Host::new(&w.s, None, &mut w.k), n);
            w.frames(2);
            let v = w.values();
            for page in ["BROWSE", "SIMPLE", "ADVANCED", "MORPH", "GLOBAL", "AHDSR", "MSEG", "SEQUENCER", "MODMAP", "LFO", "ARP", "EFFECTS", "PERFORM"] {
                w.click(w.at(page));
                assert_eq!(w.values(), v, "{n}: {page}");
            }
        }
    }

    /// The window as the DAW's frame around it: the menu and a project's zoom resize it, and
    /// dragging its corner zooms the panel; nothing goes back and forth.
    #[test]
    fn the_zoom_and_the_size_agree() {
        let (s, _ends, _w) = core::new();
        let mut k = Keep::new();
        let ctx = egui::Context::default();
        let mut px = SIZE;
        let mut run = |px: &mut egui::Vec2, s: &Shared, n: usize| {
            for _ in 0..n {
                let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), *px / ctx.zoom_factor())), ..Default::default() };
                let mut out = ctx.run_ui(raw, |ui| k.zoom(s, &ui.ctx().clone()));
                out.textures_delta.clear();
                for c in out.viewport_output.values().flat_map(|v| &v.commands) {
                    if let egui::ViewportCommand::InnerSize(v) = c {
                        *px = (*v * ctx.zoom_factor()).round();
                    }
                }
            }
            ctx.zoom_factor()
        };
        assert_eq!(run(&mut px, &s, 3), 1.0);
        for z in [1.5f32, 0.75, 1.25] {
            s.zoom.store(z.to_bits(), Relaxed);
            assert_eq!(run(&mut px, &s, 5), z);
            assert!((px - SIZE * z).abs().max_elem() <= 1.0, "{px} at {z}");
        }
        // dragged wider than it's high: as large as fits
        px = SIZE * vec2(1.6, 1.4);
        assert!((run(&mut px, &s, 6) - 1.4).abs() < 0.005);
        assert!((px - SIZE * 1.4).abs().max_elem() <= 2.0, "{px}");
        let (z, p) = (f32::from_bits(s.zoom.load(Relaxed)), px);
        run(&mut px, &s, 10);
        assert_eq!((f32::from_bits(s.zoom.load(Relaxed)), px), (z, p));
    }

    #[test]
    fn the_computer_keyboard_plays() {
        let mut w = Win::new();
        let none = egui::Modifiers::default();
        w.key(egui::Key::A, true, none);
        w.key(egui::Key::W, true, none);
        assert_eq!(w.k.typed.iter().map(|t| t.1).collect::<Vec<_>>(), [60, 61]);
        // the octave changes under a held key: the key-up is still for the note it started
        w.key(egui::Key::X, true, none);
        w.key(egui::Key::A, false, none);
        w.key(egui::Key::A, true, none);
        assert_eq!(w.k.typed.iter().map(|t| t.1).collect::<Vec<_>>(), [61, 72]);
        w.key(egui::Key::A, false, none);
        w.key(egui::Key::W, false, none);
        assert!(w.k.typed.is_empty());
    }
}
