//! Ports `src/mtm/cockpit.ts`: MTM2's cockpit layout (`DATA\POWERBIG.200`, `.400`, `.480` in COCKPIT.POD).
//!
//! One file per screen height. Positional: each value (or group of values) follows a `;` comment naming it, and the
//! three stock files carry the same 28 comments in the same order. Coordinates are pixels at that resolution.
//!
//! The fields, in order: background images (the main one, then by their names left, right and bottom parts), the 3D
//! window, speedometer and tachometer (centre, radius, needle model, zero angle in degrees, degrees per mph or rpm,
//! face redraw rectangle), steering wheel rectangle, erase window, steering wheel base name, mirror count, then per
//! mirror (location, angles, translation, zoom, bitmap rectangle, bitmap name), the shifter base name and rectangle,
//! and the shift light bitmap and rectangle. The stock mirror's angles (0, 0, 32768) and zoom (49152) suggest
//! 1/65536 turns and 16.16 fixed point; the game's reader is not traced yet.
//!
//! Numbers are read with JavaScript's `parseFloat` (NaN where it finds none, or where a value is missing).

use super::sun::{js_parse_float, js_parse_int, split_js_lines};
use crate::text::{decode_latin1, js_trim};
use serde::Serialize;

/// A comment and the lines under it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CockpitSection {
    pub label: String,
    pub values: Vec<String>,
}

pub type Rect = [f64; 4];

/// A gauge (speedometer or tachometer).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CockpitGauge {
    pub center: [f64; 2],
    pub radius: f64,
    pub needle_model: String,
    pub zero_angle: f64,
    /// Degrees per mph (speedometer) or per rpm (tachometer).
    pub degrees_per_unit: f64,
    pub face_redraw: Rect,
}

/// A mirror.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CockpitMirror {
    pub location: Rect,
    pub angles: [f64; 3],
    pub translation: [f64; 3],
    pub zoom: f64,
    pub bitmap_rect: Rect,
    pub bitmap: String,
}

/// A parsed POWERBIG layout.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MtmCockpitLayout {
    /// Every comment and the lines under it, as written.
    pub sections: Vec<CockpitSection>,
    pub backgrounds: Vec<String>,
    pub window3d: Rect,
    pub speedometer: CockpitGauge,
    pub tachometer: CockpitGauge,
    pub steering_wheel: Rect,
    pub erase_window: Rect,
    pub steering_wheel_base: String,
    pub mirrors: Vec<CockpitMirror>,
    pub shifter: String,
    pub shifter_rect: Rect,
    pub shift_light: String,
    pub shift_light_rect: Rect,
}

/// The comments and their values (bytes, latin1). `parseCockpitSections`.
pub fn parse_cockpit_sections(input: &[u8]) -> Vec<CockpitSection> {
    parse_cockpit_sections_text(&decode_latin1(input))
}

/// `parseCockpitSections` on a string.
pub fn parse_cockpit_sections_text(text: &str) -> Vec<CockpitSection> {
    let mut out: Vec<CockpitSection> = Vec::new();
    for raw in split_js_lines(text) {
        let line = js_trim(raw);
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix(';') {
            out.push(CockpitSection {
                label: js_trim(rest).to_string(),
                values: Vec::new(),
            });
        } else if let Some(last) = out.last_mut() {
            last.values.push(line.to_string());
        } else {
            out.push(CockpitSection {
                label: String::new(),
                values: vec![line.to_string()],
            });
        }
    }
    out
}

/// Read a POWERBIG layout (bytes, latin1); `None` when it ends early. `parseCockpitLayout`.
pub fn parse_cockpit_layout(input: &[u8]) -> Option<MtmCockpitLayout> {
    parse_cockpit_layout_text(&decode_latin1(input))
}

/// The values in order, read as the TS closures read them.
struct Reader<'a> {
    values: Vec<&'a str>,
    i: usize,
}

impl Reader<'_> {
    fn next(&mut self) -> Option<&str> {
        let v = self.values.get(self.i).copied();
        self.i += 1;
        v
    }
    fn nums(&mut self) -> Vec<f64> {
        self.next()
            .unwrap_or("")
            .split(',')
            .map(|s| js_parse_float(js_trim(s)))
            .collect()
    }
    fn take<const N: usize>(&mut self) -> [f64; N] {
        let n = self.nums();
        std::array::from_fn(|k| n.get(k).copied().unwrap_or(f64::NAN))
    }
    fn num(&mut self) -> f64 {
        js_parse_float(self.next().unwrap_or(""))
    }
    fn str(&mut self) -> String {
        self.next().unwrap_or("").to_string()
    }
    fn gauge(&mut self) -> CockpitGauge {
        CockpitGauge {
            center: self.take(),
            radius: self.num(),
            needle_model: self.str(),
            zero_angle: self.num(),
            degrees_per_unit: self.num(),
            face_redraw: self.take(),
        }
    }
}

/// `parseCockpitLayout` on a string.
pub fn parse_cockpit_layout_text(text: &str) -> Option<MtmCockpitLayout> {
    let sections = parse_cockpit_sections_text(text);
    let backgrounds = sections
        .first()
        .map(|s| s.values.clone())
        .unwrap_or_default();
    let mut r = Reader {
        values: sections
            .iter()
            .flat_map(|s| s.values.iter().map(String::as_str))
            .collect(),
        i: 0,
    };
    r.i = backgrounds.len();
    let window3d = r.take();
    let speedometer = r.gauge();
    let tachometer = r.gauge();
    let steering_wheel = r.take();
    let erase_window = r.take();
    let steering_wheel_base = r.str();
    let count = js_parse_int(r.next().unwrap_or("0"));
    let mirror_count = if count.is_nan() { 0.0 } else { count };
    let mut mirrors = Vec::new();
    let mut m = 0.0;
    while m < mirror_count {
        // Once past the end the result is None whatever follows, so a huge count stops here (TS would loop on).
        if r.i > r.values.len() {
            return None;
        }
        mirrors.push(CockpitMirror {
            location: r.take(),
            angles: r.take(),
            translation: r.take(),
            zoom: r.num(),
            bitmap_rect: r.take(),
            bitmap: r.str(),
        });
        m += 1.0;
    }
    let shifter = r.str();
    let shifter_rect = r.take();
    let shift_light = r.str();
    let shift_light_rect = r.take();
    if r.i > r.values.len() {
        return None;
    }
    Some(MtmCockpitLayout {
        sections,
        backgrounds,
        window3d,
        speedometer,
        tachometer,
        steering_wheel,
        erase_window,
        steering_wheel_base,
        mirrors,
        shifter,
        shifter_rect,
        shift_light,
        shift_light_rect,
    })
}
