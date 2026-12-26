//! The panel a synthesizer's controls are laid out on, and the controls: knobs, faders, range
//! sliders, segmented buttons, pop-up menus, value fields and XY pads. Logic's gestures: drag up
//! or down, Shift for fine steps, Option-click (or double-click) for the default value.

#[allow(unused_imports)]
use crate::menuscroll::{PopupFit as _, ResponseFit as _, UiFit as _};
use egui::{pos2, vec2, Align2, Color32, Pos2, Rect, Sense, Stroke};
use lg_dsp::Param;

use crate::look;

/// A panel's colours.
#[derive(Clone, Copy)]
pub struct Skin {
    pub bg: Color32,
    pub panel: Color32,
    pub accent: Color32,
    pub text: Color32,
    pub dim: Color32,
    /// Logic's silver knobs (a dark skirt with tick marks, a brushed cap, a dot pointer)
    /// instead of the ring knobs.
    pub silver: bool,
}

impl Skin {
    pub const fn new(bg: u32, panel: u32, accent: u32) -> Skin {
        Skin { bg: rgb(bg), panel: rgb(panel), accent: rgb(accent), text: Color32::from_rgb(0xe6, 0xe6, 0xe8), dim: Color32::from_rgb(0x9c, 0x9c, 0xa2), silver: false }
    }
    pub const fn silver(mut self) -> Skin {
        self.silver = true;
        self
    }
    pub const fn texts(mut self, text: u32, dim: u32) -> Skin {
        self.text = rgb(text);
        self.dim = rgb(dim);
        self
    }
}

/// Draws a silver knob (no interaction): the skirt of diameter `d` at `c`, the ticks around it
/// when `ticks`, the pointer dot at angle `pointer` (radians, clockwise from the right).
pub fn silver_body(p: &egui::Painter, c: Pos2, d: f32, hot: bool, pointer: Option<f32>, ticks: bool) {
    let start = std::f32::consts::PI * (0.5 + 1.0 / 6.0);
    let sweep = std::f32::consts::PI * 5.0 / 3.0;
    let r = d / 2.0;
    if ticks {
        for k in 0..=10 {
            let a = start + sweep * k as f32 / 10.0;
            let u = vec2(a.cos(), a.sin());
            p.line_segment([c + u * (r + 2.5), c + u * (r + 5.0)], Stroke::new(1.0, Color32::from_gray(0x6a)));
        }
    }
    // the skirt and its shadow
    p.circle_filled(c + vec2(0.0, 1.5), r, Color32::from_black_alpha(90));
    p.circle_filled(c, r, Color32::from_gray(0x16));
    p.circle_stroke(c, r - 0.5, Stroke::new(1.0, Color32::from_gray(0x34)));
    // the brushed silver cap: light from the top left
    let cr = r * 0.74;
    for k in 0..6 {
        let t = k as f32 / 5.0;
        let g = (0x8c as f32 + (0xd6 - 0x8c) as f32 * t) as u8;
        p.circle_filled(c - vec2(0.6, 0.9) * (cr * 0.22 * t), cr * (1.0 - 0.55 * t), Color32::from_gray(g));
    }
    p.circle_stroke(c, cr, Stroke::new(0.8, Color32::from_gray(0x5c)));
    if hot {
        p.circle_filled(c, cr, Color32::from_white_alpha(18));
    }
    if let Some(a) = pointer {
        p.circle_filled(c + vec2(a.cos(), a.sin()) * (r * 0.87), (d * 0.035).max(1.6), Color32::from_gray(0xf2));
    }
}

/// A knob's value after a drag of (`dx`, `dy`) points: up / down is coarse (Shift: finer),
/// left / right fine.
pub fn knob_drag(value: f32, dx: f32, dy: f32, min: f32, max: f32, fine: bool) -> f32 {
    (value - dy / if fine { 600.0 } else { 150.0 } * (max - min) + dx / 1200.0 * (max - min)).clamp(min, max)
}

#[cfg(test)]
mod knob_tests {
    use super::knob_drag;

    #[test]
    fn vertical_drags_are_coarse_and_horizontal_fine() {
        let up = knob_drag(0.5, 0.0, -15.0, 0.0, 1.0, false) - 0.5;
        let side = knob_drag(0.5, 15.0, 0.0, 0.0, 1.0, false) - 0.5;
        assert!(up > 0.09 && up < 0.11, "{up}");
        assert!(side > 0.0 && side < up / 5.0, "{side}");
        assert_eq!(knob_drag(0.99, 0.0, -1000.0, 0.0, 1.0, false), 1.0);
    }
}

/// Logic's silver knob centred at `c` (diameter `d` is the dark skirt; the ticks sit just
/// outside it). Drag up or down (Shift: fine), Option-click or double-click for the default.
#[allow(clippy::too_many_arguments)]
pub fn silver_knob(ui: &mut egui::Ui, c: Pos2, d: f32, id: egui::Id, value: &mut f32, min: f32, max: f32, default: f32, name: &str, shown: &dyn Fn(f32) -> String) -> bool {
    let kr = Rect::from_center_size(c, vec2(d + 6.0, d + 6.0));
    let resp = ui.interact(kr, id, Sense::click_and_drag()).on_hover_text(format!("{name}: {}", shown(*value)));
    let mut changed = false;
    if resp.dragged() {
        let fine = ui.input(|i| i.modifiers.shift);
        // (up / down: coarse; sideways: fine, like Sculpture's Strength knob)
        let d = resp.drag_delta();
        let v = knob_drag(*value, d.x, d.y, min, max, fine);
        if v != *value {
            *value = v;
            changed = true;
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
    }
    // (a two-finger trackpad swipe: finer, finescroll.rs)
    changed |= crate::finescroll::apply(ui, &resp, value, min, max);
    if resp.double_clicked() || (resp.clicked() && ui.input(|i| i.modifiers.alt)) {
        *value = default;
        changed = true;
    } else if let (true, Some(pp)) = (crate::gesture::command_click(ui, &resp), resp.interact_pointer_pos()) {
        // Command-click on the ring: the value at that point (gesture.rs)
        *value = crate::gesture::ring_value(c, pp, min, max);
        changed = true;
    }
    if resp.dragged() {
        egui::Tooltip::always_open(ui.ctx().clone(), ui.layer_id(), id.with("tip"), egui::PopupAnchor::Pointer).show(|ui| {
            ui.label(shown(*value));
        });
    }
    let frac = if max > min { (*value - min) / (max - min) } else { 0.0 };
    let start = std::f32::consts::PI * (0.5 + 1.0 / 6.0);
    let sweep = std::f32::consts::PI * 5.0 / 3.0;
    silver_body(ui.painter(), c, d, resp.hovered() || resp.dragged(), Some(start + sweep * frac), true);
    changed
}

pub const fn rgb(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// The panel being drawn: positions are in the panel's own points from its top left.
pub struct Pane<'a> {
    pub ui: &'a mut egui::Ui,
    pub o: Pos2,
    pub params: &'a [Param],
    pub vals: &'a [f32],
    pub texts: &'a [Option<String>],
    pub set: Vec<(u32, f32)>,
    pub skin: Skin,
    pub t: usize,
    /// Actions the body asks the frame for (by name; the windows define their own).
    pub actions: Vec<String>,
}

impl Pane<'_> {
    pub fn idx(&self, id: u32) -> Option<usize> {
        self.params.iter().position(|p| p.id == id)
    }
    /// The value now (a change made this frame counts).
    pub fn get(&self, id: u32) -> f32 {
        if let Some(x) = self.set.iter().rev().find(|x| x.0 == id) {
            return x.1;
        }
        self.idx(id).map(|i| self.vals[i]).unwrap_or(0.0)
    }
    pub fn geti(&self, id: u32) -> usize {
        self.get(id).round().max(0.0) as usize
    }
    pub fn on(&self, id: u32) -> bool {
        self.get(id) >= 0.5
    }
    pub fn put(&mut self, id: u32, v: f32) {
        self.set.push((id, v));
    }
    pub fn prm(&self, id: u32) -> Param {
        self.idx(id).map(|i| self.params[i].clone()).unwrap_or(Param::new(id, "", 0.0, 1.0, 0.0, lg_dsp::Unit::None))
    }
    /// The value as text (the instrument's own wording when it has one).
    pub fn shown(&self, id: u32, v: f32) -> String {
        shown_of(self.params, self.vals, self.texts, id, v)
    }
    pub fn rect(&self, x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::from_min_size(self.o + vec2(x, y), vec2(w, h))
    }
    /// Records a control's rectangle when a window asks for them (Ultrabeat's Step mode marks
    /// the automatable controls): see `record_controls` / `recorded_controls`.
    pub fn note(&self, id: u32, r: Rect) {
        let on = egui::Id::new("synth-ctl-rec");
        self.ui.ctx().data_mut(|d| {
            if d.get_temp::<bool>(on).unwrap_or(false) {
                d.get_temp_mut_or_default::<Vec<(u32, Rect)>>(on.with(1)).push((id, r));
            }
        });
    }
    pub fn id(&self, what: &str, id: u32) -> egui::Id {
        egui::Id::unique(("synth", self.t, what, id))
    }
    pub fn painter(&self) -> egui::Painter {
        self.ui.painter().clone()
    }
    pub fn text(&self, x: f32, y: f32, align: Align2, s: &str, size: f32, col: Color32) {
        self.ui.painter().text(self.o + vec2(x, y), align, s, look::regular(size), col);
    }
    pub fn label(&self, x: f32, y: f32, s: &str) {
        self.text(x, y, Align2::CENTER_CENTER, s, 10.5, self.skin.dim);
    }
    /// A section: a rounded box with its name at the top left.
    pub fn group(&self, x: f32, y: f32, w: f32, h: f32, title: &str) {
        let r = self.rect(x, y, w, h);
        self.ui.painter().rect_filled(r, 7.0, self.skin.panel);
        if !title.is_empty() {
            self.ui.painter().text(r.min + vec2(9.0, 10.0), Align2::LEFT_CENTER, title, look::semibold(10.5), self.skin.dim);
        }
    }
    /// A knob of diameter `d` centred at x, with its label under it.
    pub fn knob(&mut self, x: f32, y: f32, d: f32, id: u32, label: &str) -> bool {
        let p = self.prm(id);
        let mut v = self.get(id);
        let r = Rect::from_min_size(self.o + vec2(x - d / 2.0 - 2.0, y), vec2(d + 4.0, d + 18.0));
        self.note(id, r);
        let (ps, vs, ts) = (self.params, self.vals, self.texts);
        let kid = self.id("knob", id);
        if self.skin.silver {
            let (ps, vs, ts) = (self.params, self.vals, self.texts);
            let ch = silver_knob(self.ui, self.o + vec2(x, y + d / 2.0 + 2.0), d - 6.0, kid, &mut v, p.min, p.max, p.default, if label.is_empty() { p.name } else { label }, &|v| shown_of(ps, vs, ts, id, v));
            if !label.is_empty() {
                self.ui.painter().with_clip_rect(r.expand2(vec2(14.0, 2.0))).text(pos2(r.center().x, r.max.y - 6.0), Align2::CENTER_CENTER, label, look::regular(11.0), self.skin.dim);
            }
            if ch {
                let v = if matches!(p.unit, lg_dsp::Unit::Menu | lg_dsp::Unit::OnOff) { v.round() } else { v };
                self.put(id, v);
            }
            return ch;
        }
        let ch = crate::widgets::knob_ex(self.ui, r, kid, &mut v, p.min, p.max, p.default, label, &|v| shown_of(ps, vs, ts, id, v), 16.0);
        if ch {
            let v = if matches!(p.unit, lg_dsp::Unit::Menu | lg_dsp::Unit::OnOff) { v.round() } else { v };
            self.put(id, v);
        }
        ch
    }
    /// A silver knob centred at (cx, cy) with skirt diameter `d` and no label of its own (the
    /// window draws the label where Logic has it).
    pub fn knob_at(&mut self, cx: f32, cy: f32, d: f32, id: u32) -> bool {
        let p = self.prm(id);
        let mut v = self.get(id);
        let (ps, vs, ts) = (self.params, self.vals, self.texts);
        let kid = self.id("knob", id);
        let ch = silver_knob(self.ui, self.o + vec2(cx, cy), d, kid, &mut v, p.min, p.max, p.default, p.name, &|v| shown_of(ps, vs, ts, id, v));
        if ch {
            let v = if matches!(p.unit, lg_dsp::Unit::Menu | lg_dsp::Unit::OnOff) { v.round() } else { v };
            self.put(id, v);
        }
        ch
    }
    /// A knob that clicks through a menu parameter's choices (the choice shown under it).
    pub fn knob_menu(&mut self, x: f32, y: f32, d: f32, id: u32, label: &str) {
        let p = self.prm(id);
        let cur = self.geti(id);
        let r = Rect::from_min_size(self.o + vec2(x - d / 2.0 - 2.0, y), vec2(d + 4.0, d + 18.0));
        let acc_id = self.id("knobacc", id);
        let mut acc: f32 = self.ui.data(|dd| dd.get_temp(acc_id)).unwrap_or(cur as f32);
        let resp = self.ui.interact(r, self.id("knobm", id), Sense::click_and_drag());
        if resp.drag_started() {
            acc = cur as f32;
        }
        if resp.dragged() {
            acc = (acc - resp.drag_delta().y / 14.0).clamp(p.min, p.max);
            if acc.round() as usize != cur {
                self.put(id, acc.round());
            }
        }
        self.ui.data_mut(|dd| dd.insert_temp(acc_id, acc));
        if resp.double_clicked() || (resp.clicked() && self.ui.input(|i| i.modifiers.alt)) {
            self.put(id, p.default);
        }
        let c = pos2(r.center().x, r.min.y + d / 2.0 + 2.0);
        let pt = self.ui.painter();
        let n = (p.max - p.min).max(1.0);
        let start = std::f32::consts::PI * (0.5 + 1.0 / 6.0);
        let sweep = std::f32::consts::PI * 5.0 / 3.0;
        for k in 0..=(n as usize) {
            let a = start + sweep * k as f32 / n;
            pt.circle_filled(c + vec2(a.cos(), a.sin()) * (d / 2.0 - 1.0), 1.5, if k == cur { self.skin.accent } else { Color32::from_gray(0x60) });
        }
        pt.circle_filled(c, d / 2.0 - 5.0, Color32::from_gray(if resp.hovered() || resp.dragged() { 0x5a } else { 0x4a }));
        let a = start + sweep * (cur as f32 - p.min) / n;
        pt.line_segment([c + vec2(a.cos(), a.sin()) * (d / 2.0 - 12.0).max(2.0), c + vec2(a.cos(), a.sin()) * (d / 2.0 - 6.0)], Stroke::new(2.0, Color32::WHITE));
        let text = if resp.hovered() || resp.dragged() { p.choices.get(cur).copied().unwrap_or("").to_string() } else { label.to_string() };
        pt.text(pos2(r.center().x, r.max.y - 8.0), Align2::CENTER_CENTER, text, look::regular(10.5), self.skin.dim);
    }
    fn drag_to(&mut self, resp: &egui::Response, id: u32, p: &Param, frac: Option<f32>) {
        if resp.double_clicked() || (resp.clicked() && self.ui.input(|i| i.modifiers.alt)) {
            self.put(id, p.default);
        } else if let (true, Some(f)) = (resp.dragged() || resp.clicked(), frac) {
            self.put(id, p.min + f.clamp(0.0, 1.0) * (p.max - p.min));
        } else {
            // (a two-finger trackpad swipe: finer, finescroll.rs)
            let mut v = self.get(id);
            if crate::finescroll::apply(self.ui, resp, &mut v, p.min, p.max) {
                self.put(id, v);
            }
        }
    }
    /// A vertical fader (the value rises upward), its label under it.
    pub fn vfader(&mut self, x: f32, y: f32, w: f32, h: f32, id: u32, label: &str) {
        let p = self.prm(id);
        let v = self.get(id);
        let r = self.rect(x, y, w, h);
        self.note(id, r);
        let resp = self.ui.interact(r, self.id("vf", id), Sense::click_and_drag()).on_hover_text(format!("{}: {}", p.name, self.shown(id, v)));
        let f = (v - p.min) / (p.max - p.min).max(1e-9);
        let pt = self.ui.painter();
        let track = Rect::from_center_size(r.center(), vec2(4.0, r.height() - 8.0));
        pt.rect_filled(track, 2.0, Color32::from_gray(0x18));
        let cy = track.max.y - track.height() * f;
        // lit from the bottom, or from zero for values that go both ways
        let zy = if p.min < 0.0 && p.max > 0.0 { track.max.y - track.height() * (-p.min / (p.max - p.min)) } else { track.max.y };
        pt.rect_filled(Rect::from_min_max(pos2(track.min.x, cy.min(zy)), pos2(track.max.x, cy.max(zy))), 2.0, self.skin.accent.gamma_multiply(0.7));
        pt.rect_filled(Rect::from_center_size(pos2(r.center().x, cy), vec2(w.min(18.0), 8.0)), 2.0, Color32::from_gray(0xd8));
        if !label.is_empty() {
            pt.text(pos2(r.center().x, r.max.y + 8.0), Align2::CENTER_CENTER, label, look::regular(10.5), self.skin.dim);
        }
        let frac = resp.interact_pointer_pos().map(|pp| (track.max.y - pp.y) / track.height());
        self.drag_to(&resp, id, &p, frac);
    }
    /// A horizontal fader, its label at the left when given.
    pub fn hfader(&mut self, x: f32, y: f32, w: f32, h: f32, id: u32) {
        let p = self.prm(id);
        let v = self.get(id);
        let r = self.rect(x, y, w, h);
        self.note(id, r);
        let resp = self.ui.interact(r, self.id("hf", id), Sense::click_and_drag()).on_hover_text(format!("{}: {}", p.name, self.shown(id, v)));
        let f = (v - p.min) / (p.max - p.min).max(1e-9);
        let pt = self.ui.painter();
        let track = Rect::from_center_size(r.center(), vec2(r.width() - 8.0, 4.0));
        pt.rect_filled(track, 2.0, Color32::from_gray(0x18));
        let cx = track.min.x + track.width() * f;
        let zero = if p.min < 0.0 && p.max > 0.0 { track.min.x + track.width() * (-p.min / (p.max - p.min)) } else { track.min.x };
        pt.rect_filled(Rect::from_min_max(pos2(zero.min(cx), track.min.y), pos2(zero.max(cx), track.max.y)), 2.0, self.skin.accent.gamma_multiply(0.7));
        pt.rect_filled(Rect::from_center_size(pos2(cx, r.center().y), vec2(8.0, h.min(16.0))), 2.0, Color32::from_gray(0xd8));
        let frac = resp.interact_pointer_pos().map(|pp| (pp.x - track.min.x) / track.width());
        self.drag_to(&resp, id, &p, frac);
    }
    /// Two arrows on one slider (a range: the value at the least and at the most of its
    /// source); the bar between them drags both and keeps their distance.
    pub fn range(&mut self, x: f32, y: f32, w: f32, h: f32, lo: u32, hi: u32, label: &str, col: Color32) {
        let p = self.prm(lo);
        let (a, b) = (self.get(lo), self.get(hi));
        let r = self.rect(x, y, w, h);
        let vertical = h > w;
        let span = (p.max - p.min).max(1e-9);
        let (t0, len) = if vertical { (r.max.y - 5.0, -(r.height() - 10.0)) } else { (r.min.x + 5.0, r.width() - 10.0) };
        let at = |v: f32| t0 + len * (v - p.min) / span;
        let (pa, pb) = (at(a), at(b));
        let resp = self.ui.interact(r, self.id("range", lo), Sense::click_and_drag()).on_hover_text(format!("{label}: {} … {}", self.shown(lo, a), self.shown(hi, b)));
        // which part the drag took: 0 the lower arrow, 1 the upper, 2 the bar
        let part_id = self.id("rangepart", lo);
        let mut part: u8 = self.ui.data(|d| d.get_temp(part_id)).unwrap_or(2);
        if resp.drag_started()
            && let Some(pp) = resp.interact_pointer_pos()
        {
            let q = if vertical { pp.y } else { pp.x };
            let (da, db) = ((q - pa).abs(), (q - pb).abs());
            let between = (q - pa) * (q - pb) < 0.0;
            // the lower arrow is drawn on the left / under, the upper on the right / over
            let side = if vertical { pp.x - r.center().x } else { r.center().y - pp.y };
            part = if between && da > 6.0 && db > 6.0 {
                2
            } else if (da - db).abs() < 3.0 {
                if side < 0.0 { 0 } else { 1 }
            } else if da < db {
                0
            } else {
                1
            };
            self.ui.data_mut(|d| d.insert_temp(part_id, part));
        }
        if resp.dragged() {
            let d = resp.drag_delta();
            let dv = (if vertical { d.y } else { d.x }) / len * span * if self.ui.input(|i| i.modifiers.shift) { 0.25 } else { 1.0 };
            if dv != 0.0 {
                match part {
                    0 => self.put(lo, (a + dv).clamp(p.min, p.max)),
                    1 => self.put(hi, (b + dv).clamp(p.min, p.max)),
                    _ => {
                        let dv = dv.clamp(p.min - a.min(b), p.max - a.max(b));
                        self.put(lo, a + dv);
                        self.put(hi, b + dv);
                    }
                }
            }
        }
        if resp.double_clicked() || (resp.clicked() && self.ui.input(|i| i.modifiers.alt)) {
            let d = self.prm(hi).default;
            self.put(lo, p.default);
            self.put(hi, d);
        }
        let pt = self.ui.painter();
        let tri = |c: Pos2, dir: egui::Vec2, colr: Color32| {
            let n = vec2(-dir.y, dir.x);
            pt.add(egui::Shape::convex_polygon(vec![c, c + dir * 8.0 + n * 5.0, c + dir * 8.0 - n * 5.0], colr, Stroke::NONE));
        };
        if vertical {
            let track = Rect::from_center_size(r.center(), vec2(4.0, r.height() - 10.0));
            pt.rect_filled(track, 2.0, Color32::from_gray(0x18));
            pt.rect_filled(Rect::from_min_max(pos2(track.min.x - 1.0, pa.min(pb)), pos2(track.max.x + 1.0, pa.max(pb))), 2.0, col);
            tri(pos2(track.min.x - 1.0, pa), vec2(-1.0, 0.0), Color32::from_gray(0xd8));
            tri(pos2(track.max.x + 1.0, pb), vec2(1.0, 0.0), Color32::from_gray(0xd8));
            pt.text(pos2(r.center().x, r.max.y + 8.0), Align2::CENTER_CENTER, label, look::regular(10.5), self.skin.dim);
        } else {
            let track = Rect::from_center_size(r.center(), vec2(r.width() - 10.0, 4.0));
            pt.rect_filled(track, 2.0, Color32::from_gray(0x18));
            pt.rect_filled(Rect::from_min_max(pos2(pa.min(pb), track.min.y - 1.0), pos2(pa.max(pb), track.max.y + 1.0)), 2.0, col);
            tri(pos2(pa, track.max.y + 1.0), vec2(0.0, 1.0), Color32::from_gray(0xd8));
            tri(pos2(pb, track.min.y - 1.0), vec2(0.0, -1.0), Color32::from_gray(0xd8));
            pt.text(pos2(r.min.x, r.min.y - 7.0), Align2::LEFT_CENTER, label, look::regular(10.5), self.skin.dim);
        }
    }
    /// Segmented buttons for a choice (one lit); `labels` in the order of the values.
    pub fn seg(&mut self, x: f32, y: f32, w: f32, h: f32, id: u32, labels: &[&str], vertical: bool) {
        let cur = self.geti(id);
        self.note(id, self.rect(x, y, w, h));
        let n = labels.len().max(1) as f32;
        for (k, l) in labels.iter().enumerate() {
            let r = if vertical { self.rect(x, y + h / n * k as f32, w, h / n - 2.0) } else { self.rect(x + w / n * k as f32, y, w / n - 2.0, h) };
            if self.button(r, l, k == cur, ("seg", id, k)) && k != cur {
                self.put(id, k as f32);
            }
        }
    }
    /// A lit / unlit button; true when clicked.
    pub fn button(&mut self, r: Rect, label: &str, lit: bool, salt: impl std::hash::Hash + std::fmt::Debug) -> bool {
        let resp = self.ui.interact(r, egui::Id::unique(("synthbtn", self.t, salt)), Sense::click());
        let pt = self.ui.painter();
        let fill = if lit { self.skin.accent } else if resp.hovered() { Color32::from_gray(0x52) } else { Color32::from_gray(0x3c) };
        pt.rect_filled(r, 4.0, fill);
        pt.text(r.center(), Align2::CENTER_CENTER, label, look::regular(10.5), if lit { Color32::from_gray(0x10) } else { self.skin.text });
        resp.clicked()
    }
    /// An on / off button for a switch parameter.
    pub fn toggle(&mut self, x: f32, y: f32, w: f32, h: f32, id: u32, label: &str) {
        let on = self.on(id);
        let r = self.rect(x, y, w, h);
        self.note(id, r);
        if self.button(r, label, on, ("tog", id)) {
            self.put(id, if on { 0.0 } else { 1.0 });
        }
    }
    /// A pop-up menu showing the parameter's choice.
    pub fn menu(&mut self, x: f32, y: f32, w: f32, h: f32, id: u32) {
        let _ = self.menu_resp(x, y, w, h, id);
    }
    /// The pop-up menu, returning its response (for a shortcut menu of its own).
    pub fn menu_resp(&mut self, x: f32, y: f32, w: f32, h: f32, id: u32) -> egui::Response {
        let p = self.prm(id);
        let cur = self.geti(id);
        let r = self.rect(x, y, w, h);
        self.note(id, r);
        let resp = self.ui.interact(r, self.id("menu", id), Sense::click());
        let pt = self.ui.painter();
        pt.rect_filled(r, 4.0, if resp.hovered() { Color32::from_gray(0x30) } else { Color32::from_gray(0x22) });
        pt.with_clip_rect(r).text(pos2(r.min.x + 6.0, r.center().y), Align2::LEFT_CENTER, p.choices.get(cur).copied().unwrap_or(""), look::regular(10.5), self.skin.text);
        crate::glyphs::paint(pt, Rect::from_center_size(pos2(r.max.x - 8.0, r.center().y), vec2(10.0, 10.0)), crate::glyphs::ph::CARET_DOWN, 9.0, self.skin.dim);
        let mut pick = None;
        egui::Popup::menu(&resp).show_fit(|ui| {
            egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                for (i, c) in p.choices.iter().enumerate() {
                    if *c == "---" {
                        ui.separator();
                    } else if ui.add(egui::Button::selectable(i == cur, *c)).clicked() {
                        pick = Some(i);
                        ui.close();
                    }
                }
            });
        });
        if let Some(i) = pick {
            self.put(id, i as f32);
        }
        resp
    }
    /// A value field: drag up or down, double-click to type.
    pub fn field(&mut self, x: f32, y: f32, w: f32, h: f32, id: u32, step: f32) {
        let p = self.prm(id);
        let mut v = self.get(id);
        let r = self.rect(x, y, w, h);
        self.note(id, r);
        self.ui.painter().rect_filled(r, 4.0, Color32::from_gray(0x22));
        let (ps, vs, ts) = (self.params, self.vals, self.texts);
        let fid = self.id("field", id);
        if crate::widgets::value_slot(self.ui, r, fid, &mut v, p.min, p.max, p.default, step, &|v| shown_of(ps, vs, ts, id, v)) {
            self.put(id, v);
        }
    }
    /// A pitch field in semitones: dragging steps semitones, Shift-dragging cents (shown as
    /// "+3 st +12 c" once off a whole semitone).
    pub fn pitch_field(&mut self, x: f32, y: f32, w: f32, h: f32, id: u32) {
        let p = self.prm(id);
        let mut v = self.get(id);
        let r = self.rect(x, y, w, h);
        self.ui.painter().rect_filled(r, 4.0, Color32::from_gray(0x22));
        // (value_slot takes ten steps with Shift: a tenth of a cent each makes it one cent)
        let step = if self.ui.input(|i| i.modifiers.shift && !i.modifiers.alt) { 0.001 } else { 1.0 };
        let fid = self.id("field", id);
        let shown = |v: f32| {
            let st = v.round();
            let c = ((v - st) * 100.0).round();
            if c == 0.0 { format!("{st:+.0} st") } else { format!("{st:+.0} st {c:+.0} c") }
        };
        if crate::widgets::value_slot(self.ui, r, fid, &mut v, p.min, p.max, p.default, step, &shown) {
            // whole cents
            self.put(id, (v * 100.0).round() / 100.0);
        }
    }
    /// A square pad for two parameters (x to the right, y upward); returns its rectangle.
    pub fn xy(&mut self, x: f32, y: f32, w: f32, h: f32, idx: u32, idy: u32) -> Rect {
        let (px, py) = (self.prm(idx), self.prm(idy));
        let r = self.rect(x, y, w, h);
        let resp = self.ui.interact(r, self.id("xy", idx), Sense::click_and_drag());
        if (resp.dragged() || resp.clicked())
            && let Some(pp) = resp.interact_pointer_pos()
        {
            let fx = ((pp.x - r.min.x) / r.width()).clamp(0.0, 1.0);
            let fy = ((r.max.y - pp.y) / r.height()).clamp(0.0, 1.0);
            self.put(idx, px.min + fx * (px.max - px.min));
            self.put(idy, py.min + fy * (py.max - py.min));
        }
        let pt = self.ui.painter();
        pt.rect_filled(r, 5.0, Color32::from_gray(0x16));
        pt.line_segment([r.center_top(), r.center_bottom()], Stroke::new(1.0, Color32::from_gray(0x30)));
        pt.line_segment([r.left_center(), r.right_center()], Stroke::new(1.0, Color32::from_gray(0x30)));
        let fx = (self.get(idx) - px.min) / (px.max - px.min).max(1e-9);
        let fy = (self.get(idy) - py.min) / (py.max - py.min).max(1e-9);
        pt.circle_filled(pos2(r.min.x + fx * r.width(), r.max.y - fy * r.height()), 5.0, self.skin.accent);
        r
    }
    /// A dark display area; returns its rectangle.
    pub fn display(&self, x: f32, y: f32, w: f32, h: f32) -> Rect {
        let r = self.rect(x, y, w, h);
        self.ui.painter().rect_filled(r, 5.0, Color32::from_gray(0x12));
        r
    }
    /// A curve through points given as fractions of the display (x right, y up).
    pub fn curve(&self, r: Rect, pts: &[(f32, f32)], col: Color32) {
        let v: Vec<Pos2> = pts.iter().map(|&(x, y)| pos2(r.min.x + x * r.width(), r.max.y - y.clamp(0.0, 1.0) * r.height())).collect();
        self.ui.painter().with_clip_rect(r).add(egui::Shape::line(v, Stroke::new(1.5, col)));
    }
}

/// A parameter's value as text: the instrument's own wording for the current value when it
/// has one, percent for plain 0…1 amounts, else by the parameter's unit.
pub fn shown_of(params: &[Param], vals: &[f32], texts: &[Option<String>], id: u32, v: f32) -> String {
    let Some(i) = params.iter().position(|p| p.id == id) else { return String::new() };
    if (v - vals[i]).abs() < 1e-6
        && let Some(Some(t)) = texts.get(i)
    {
        return t.clone();
    }
    let p = &params[i];
    if p.unit == lg_dsp::Unit::None && p.min >= -1.0 && p.max <= 1.0 {
        return format!("{:.0} %", v * 100.0);
    }
    crate::params::fmt(p, v)
}

/// Starts (or, with `false`, stops) recording the rectangles of the controls drawn from now on.
pub fn record_controls(ctx: &egui::Context, on: bool) {
    let k = egui::Id::new("synth-ctl-rec");
    ctx.data_mut(|d| {
        d.insert_temp(k, on);
        d.insert_temp(k.with(1), Vec::<(u32, Rect)>::new());
    });
}

/// The controls (parameter id, rectangle) recorded since `record_controls(ctx, true)`.
pub fn recorded_controls(ctx: &egui::Context) -> Vec<(u32, Rect)> {
    let k = egui::Id::new("synth-ctl-rec");
    ctx.data(|d| d.get_temp::<Vec<(u32, Rect)>>(k.with(1)).unwrap_or_default())
}
