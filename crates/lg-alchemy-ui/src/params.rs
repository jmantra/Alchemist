//! A parameter's value as text, a typed value read back, the Controls view's rows, and what the
//! controls tell the app around them (help tags, the last clicked parameter).

use egui::{pos2, vec2, Align2, Color32, Rect, Sense};

use crate::look;

pub fn fmt(p: &lg_dsp::Param, v: f32) -> String {
    use lg_dsp::Unit::*;
    match p.unit {
        Menu => p.choices.get(v.round().max(0.0) as usize).copied().unwrap_or("").to_string(),
        OnOff => if v >= 0.5 { "On".into() } else { "Off".into() },
        Db => format!("{v:.1} dB"),
        Hz => if v >= 1000.0 { format!("{:.2} kHz", v / 1000.0) } else if v < 10.0 { format!("{v:.2} Hz") } else if v < 100.0 { format!("{v:.1} Hz") } else { format!("{v:.0} Hz") },
        Ms => if v < 10.0 { format!("{v:.1} ms") } else { format!("{v:.0} ms") },
        Seconds => format!("{v:.2} s"),
        Percent => format!("{v:.0} %"),
        Ratio => format!("{v:.1} : 1"),
        Semitones => format!("{v:+.0} st"),
        Cents => format!("{v:+.0} ct"),
        Octaves => format!("{v:.2} oct"),
        Pan => format!("{:+.0}", v * 64.0),
        // (a delay's note value: 4 = a quarter note, shown as Logic does, "1/4")
        // (an LFO rate: negative values are tempo-synced notes, the rest free, in Hz)
        None if p.name.ends_with("LFO Rate") && v < 0.0 => lg_fx::util::sync_index_name(v),
        None if p.name.ends_with("LFO Rate") => format!("{v:.2} Hz"),
        None if p.name.ends_with("Note") && v > 0.0 => if v >= 1.0 { format!("1/{}", v.round()) } else { format!("{}/1", (1.0 / v).round()) },
        None => format!("{v:.2}"),
    }
}

/// A value typed into a Controls row ("22 kHz", "-3 dB", "+12"), in the parameter's own
/// units and clamped to its range; None when it holds no number.
pub fn typed_value(p: &lg_dsp::Param, text: &str) -> Option<f32> {
    let t = text.trim();
    let end = t.char_indices().find(|(i, c)| !(c.is_ascii_digit() || *c == '.' || ((*c == '-' || *c == '+') && *i == 0))).map_or(t.len(), |(i, _)| i);
    let mut v: f32 = t[..end].parse().ok()?;
    let rest = t[end..].trim_start();
    if rest.starts_with('k') || rest.starts_with('K') {
        v *= 1000.0;
    }
    if matches!(p.unit, lg_dsp::Unit::Pan) {
        v /= 64.0;
    }
    Some(v.clamp(p.min, p.max))
}

/// The Controls view's rows without the scroll area (custom views embed them).
pub fn control_rows(ui: &mut egui::Ui, params: &[lg_dsp::Param], values: &[f32], texts: &[Option<String>], salt: &str) -> Vec<(u32, f32)> {
    let mut set = Vec::new();
    {
        ui.spacing_mut().item_spacing.y = 2.0;
        for (n, (prm, &v)) in params.iter().zip(values.iter()).enumerate() {
            if prm.hidden {
                continue;
            }
            let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
            let p = ui.painter().clone();
            let name_w = (row.width() * 0.34).min(200.0);
            p.text(pos2(row.min.x + name_w, row.center().y), Align2::RIGHT_CENTER, prm.name, look::regular(12.0), look::text_dim());
            let ctl = Rect::from_min_max(pos2(row.min.x + name_w + 12.0, row.min.y + 3.0), pos2(row.max.x - 96.0, row.max.y - 3.0));
            let id = ui.scope_id().with((salt, "pw-param", prm.id));
            match prm.unit {
                lg_dsp::Unit::Menu => {
                    let cur = v.round().max(0.0) as usize;
                    if let Some(k) = crate::widgets::choice_slot(ui, ctl, id, cur, prm.choices) {
                        set.push((prm.id, k as f32));
                    }
                }
                lg_dsp::Unit::OnOff => {
                    let mut on = v >= 0.5;
                    if crate::widgets::check_slot(ui, Rect::from_min_size(ctl.min, vec2(24.0, ctl.height())), id, &mut on) {
                        set.push((prm.id, if on { 1.0 } else { 0.0 }));
                    }
                }
                _ => {
                    let f = ((v - prm.min) / (prm.max - prm.min).max(1e-9)).clamp(0.0, 1.0);
                    let track = Rect::from_center_size(ctl.center(), vec2(ctl.width(), 4.0));
                    p.rect_filled(track, 2.0, look::group_bg());
                    p.rect_filled(Rect::from_min_size(track.min, vec2(track.width() * f, 4.0)), 2.0, look::accent());
                    p.circle_filled(pos2(track.min.x + track.width() * f, track.center().y), 6.5, Color32::from_gray(0xe0));
                    let resp = ui.interact(ctl, id, Sense::click_and_drag());
                    // (Logic's gestures, gesture.rs: a drag moves from where it is; Command-click
                    // sets the clicked value; Option-click / double-click resets)
                    if resp.double_clicked() || (resp.clicked() && ui.input(|i| i.modifiers.alt)) {
                        set.push((prm.id, prm.default));
                    } else if let (true, Some(pp)) = (crate::gesture::command_click(ui, &resp), resp.interact_pointer_pos()) {
                        let nf = crate::gesture::slider_at(pp.x, track.min.x, track.width());
                        set.push((prm.id, prm.min + nf * (prm.max - prm.min)));
                    } else if resp.dragged() && resp.drag_delta().x != 0.0 {
                        let nf = crate::gesture::slider_drag(f, resp.drag_delta().x, track.width());
                        set.push((prm.id, prm.min + nf * (prm.max - prm.min)));
                    }
                }
            }
            // (a pop-up or a checkbox shows its own state: no second copy of it at the right)
            if matches!(prm.unit, lg_dsp::Unit::Menu | lg_dsp::Unit::OnOff) && texts.get(n).cloned().flatten().is_none() {
                continue;
            }
            let shown = texts.get(n).cloned().flatten().unwrap_or_else(|| fmt(prm, v));
            // double-click the value to type one (it may go beyond what the slider's drag reaches)
            let vr = Rect::from_min_max(pos2(ctl.max.x + 4.0, row.min.y + 2.0), pos2(row.max.x, row.max.y - 2.0));
            let type_id = id.with("type-in");
            let editing = ui.ctx().data(|d| d.get_temp::<String>(type_id));
            if let Some(mut text) = editing {
                let te = ui.put(vr, egui::TextEdit::singleline(&mut text).font(look::regular(12.0)));
                if !te.has_focus() && !te.lost_focus() {
                    te.request_focus();
                }
                if te.lost_focus() {
                    if !ui.input(|i| i.key_pressed(egui::Key::Escape))
                        && let Some(nv) = typed_value(prm, &text)
                    {
                        set.push((prm.id, nv));
                    }
                    ui.ctx().data_mut(|d| d.remove::<String>(type_id));
                } else {
                    ui.ctx().data_mut(|d| d.insert_temp(type_id, text));
                }
                continue;
            }
            if !matches!(prm.unit, lg_dsp::Unit::Menu | lg_dsp::Unit::OnOff) && ui.interact(vr, id.with("value"), Sense::click()).double_clicked() {
                ui.ctx().data_mut(|d| d.insert_temp(type_id, shown.clone()));
            }
            p.text(pos2(row.max.x - 4.0, row.center().y), Align2::RIGHT_CENTER, shown, look::regular(12.0), look::text());
        }
    }
    set
}

/// "Show default values" (help tags on).
static SHOW_DEFAULTS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn show_defaults(on: bool) {
    SHOW_DEFAULTS.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// A control's help tag ("Cutoff: 1200 Hz"), with its default value after it when Show default
/// values is on.
pub fn param_tag(label: &str, value: &str, default: &str) -> String {
    param_tag_with(SHOW_DEFAULTS.load(std::sync::atomic::Ordering::Relaxed), label, value, default)
}

pub fn param_tag_with(defaults: bool, label: &str, value: &str, default: &str) -> String {
    if defaults && !default.is_empty() {
        format!("{label}: {value}\nDefault: {default}")
    } else {
        format!("{label}: {value}")
    }
}

thread_local! {
    /// The value control clicked last (knob or value slot) and steps waiting for it.
    static LAST_PARAM: std::cell::Cell<Option<egui::Id>> = const { std::cell::Cell::new(None) };
    static PARAM_STEPS: std::cell::Cell<Option<(egui::Id, f32)>> = const { std::cell::Cell::new(None) };
}

pub fn clicked_param(id: egui::Id) {
    LAST_PARAM.with(|c| c.set(Some(id)));
}

/// Steps waiting for control `id` (taken).
pub fn param_steps(id: egui::Id) -> Option<f32> {
    PARAM_STEPS.with(|c| match c.get() {
        Some((i, n)) if i == id => {
            c.set(None);
            Some(n)
        }
        _ => None,
    })
}

/// The value control clicked last goes `n` steps up or down; false when none was clicked.
pub fn step_last_param(n: f32) -> bool {
    let Some(id) = LAST_PARAM.with(|c| c.get()) else { return false };
    PARAM_STEPS.with(|c| c.set(Some((id, n))));
    true
}
