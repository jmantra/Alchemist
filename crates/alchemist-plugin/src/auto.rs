//! The parameters a DAW can automate: the 16 Perform controls, the Transform pad and the knobs
//! people reach for first. Everything else is edited in the window and saved with the project.
//! The string ids are in people's projects: never change or reuse one.

use std::sync::Arc;

use lg_alchemy_ui::params;
use lg_dsp::Param as Def;
use lg_synth::alchemy::{all_params, value_text};
use lg_synth::alchemy_arp as arp;
use nice_plug::prelude::*;

/// (group, parameter ids), in the order the DAW lists them.
const LIST: &[(&str, &[u32])] = &[
    ("Perform", &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16]),
    ("Transform", &[17, 18]),
    ("Output", &[99, 98]),
    ("Sources", &[19, 20, 21, 22, 23, 24, 25, 26, 35, 36, 37, 38, 75, 76]),
    ("Source Filters", &[51, 52, 53, 54, 55, 56, 57, 58]),
    ("Filters", &[85, 86, 87, 89, 90, 91]),
    ("Envelopes", &[128, 132, 134, 136, 129, 133, 135, 137]),
    ("LFOs", &[100, 101, 102, 103]),
    ("Arpeggiator", &[arp::MODE, arp::RATE, arp::OCTAVE, arp::LENGTH, arp::PATTERN, arp::SWING]),
];

pub struct Auto {
    /// Alchemist's own number for it.
    pub id: u32,
    pub key: String,
    pub group: &'static str,
    pub param: FloatParam,
}

impl Auto {
    /// Two values that are the same knob position (a DAW rounds on the way).
    pub fn close(&self, a: f32, b: f32) -> bool {
        let r = self.param.range();
        let (lo, hi) = (r.unnormalize(0.0), r.unnormalize(1.0));
        (a - b).abs() <= (hi - lo) * 1e-5
    }
}

pub fn list() -> Vec<Auto> {
    LIST.iter().flat_map(|(group, ids)| ids.iter().map(move |id| (*group, *id))).filter_map(|(group, id)| {
        let d: &'static Def = all_params().iter().find(|p| p.id == id)?;
        let mut param = FloatParam::new(d.name, d.default, FloatRange::Linear { min: d.min, max: d.max })
            .with_value_to_string(Arc::new(move |v| text(d, v)))
            .with_string_to_value(Arc::new(move |s| typed(d, s)));
        if whole(id) {
            param = param.with_step_size(1.0);
        }
        Some(Auto { id, key: format!("p{id}"), group, param })
    }).collect()
}

/// Values that are choices or counts.
fn whole(id: u32) -> bool {
    [arp::MODE, arp::RATE, arp::OCTAVE, arp::PATTERN].contains(&id)
}

/// A value as the DAW shows it in its automation lanes.
fn text(d: &Def, v: f32) -> String {
    use lg_dsp::Unit::{Ratio, Seconds};
    let t = match (value_text(d.id, v), d.unit) {
        (Some(t), _) => t,
        (None, Ratio) => format!("{:.1} %", v * 100.0),
        (None, Seconds) if v < 0.9995 => format!("{:.0} ms", v * 1000.0),
        _ => params::fmt(d, v),
    };
    // (no "-0")
    match t.strip_prefix('-') {
        Some(r) if number(r) == Some(0.0) && r.contains(char::is_whitespace) => r.to_string(),
        Some(r) if number(r) == Some(0.0) => format!("+{r}"),
        _ => t,
    }
}

/// The value whose text is `s`: a number as the window takes it, or a choice by its name.
fn typed(d: &'static Def, s: &str) -> Option<f32> {
    let text = |v: f32| text(d, v);
    let s = s.trim();
    if whole(d.id) {
        return (d.min as i32..=d.max as i32).map(|v| v as f32).find(|v| text(*v).eq_ignore_ascii_case(s));
    }
    // a text with a scale of its own (dB, seconds …): where the shown value meets it
    let want = if s.to_ascii_lowercase().starts_with("-inf") { f32::NEG_INFINITY } else { number(s)? };
    let at = |v: f32| number(&text(v)).unwrap_or(f32::NEG_INFINITY);
    if want <= at(d.min) {
        return Some(d.min);
    }
    if want >= at(d.max) {
        return Some(d.max);
    }
    // the middle of the values that show it: the edges are a rounding away from the next text
    let edge = |past: &dyn Fn(f32) -> bool| {
        let (mut lo, mut hi) = (d.min, d.max);
        for _ in 0..40 {
            let m = (lo + hi) / 2.0;
            if past(m) { hi = m } else { lo = m }
        }
        hi
    };
    Some((edge(&|v| at(v) >= want) + edge(&|v| at(v) > want)) / 2.0)
}

/// The number a text starts with, its kilo- and milli- units taken in.
fn number(s: &str) -> Option<f32> {
    let end = s.find(|c: char| !(c.is_ascii_digit() || "+-. ".contains(c))).unwrap_or(s.len());
    let v: f32 = s[..end].replace(' ', "").parse().ok()?;
    let unit = s[end..].trim();
    Some(match unit {
        "kHz" => v * 1000.0,
        "ms" => v / 1000.0,
        _ => v,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_is_what_projects_expect() {
        let l = list();
        assert_eq!(l.len(), LIST.iter().map(|g| g.1.len()).sum::<usize>(), "every id exists");
        assert!((60..=70).contains(&l.len()), "{}", l.len());
        assert_eq!(l[0].key, "p1");
        assert_eq!(l.iter().find(|a| a.id == arp::MODE).unwrap().key, "p15000");
        let mut k: Vec<_> = l.iter().map(|a| &a.key).collect();
        k.sort();
        k.dedup();
        assert_eq!(k.len(), l.len());
    }

    #[test]
    fn typed_values_come_back() {
        for a in list() {
            for k in 0..=600 {
                let v = a.param.preview_plain(k as f32 / 600.0);
                let t = a.param.normalized_value_to_string(a.param.preview_normalized(v), true);
                let n = a.param.string_to_normalized_value(&t).unwrap_or_else(|| panic!("{} {t}", a.param.name()));
                let u = a.param.normalized_value_to_string(n, true);
                assert_eq!(t, u, "{} {v}", a.param.name());
            }
        }
    }
}
