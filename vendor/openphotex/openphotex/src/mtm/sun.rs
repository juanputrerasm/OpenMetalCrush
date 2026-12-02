//! Ports `src/mtm/sun.ts`: MTM2's sun and lens flare (`DATA\SUN.TXT`).
//!
//! MONSTER.EXE 0x578a50 via weather.cpp, used only in Clear and Cloudy weather. Positional, a `//` comment line
//! before each value:
//!
//! ```text
//! type                0 point, 1 offset
//! initial position    x, y, z in 1/256 ft
//! master radius       a radius this size fills the screen
//! layer count, then per layer (no comment lines between them):
//!                     texture, axis position, radius, texX1, texY1, texX2, texY2
//! ray count, then per ray:  x, y, z in 1/256 ft (visibility-check offsets around the sun)
//! ```
//!
//! The axis position places a flare layer along the line from the sun through the screen centre (1 at the sun,
//! negative past the centre); the tex rectangle is the layer's part of its texture.
//!
//! This file also holds the JavaScript text-to-number helpers the `mtm` text parsers of this group share
//! (`parseFloat`, `parseInt(s, 10)`, `Number(s)`, line splitting, `Number.prototype.toString`).

use crate::text::{decode_latin1, is_js_whitespace, js_trim};
pub(crate) use crate::js::{
    number as js_number, number_to_string as js_number_string, parse_float as js_parse_float, parse_int as js_parse_int,
};
use serde::Serialize;

/// One flare layer.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SunFlareLayer {
    pub texture: String,
    pub axis_position: f64,
    pub radius: f64,
    /// Texture rectangle corners, in texels.
    pub tex: [f64; 4],
}

/// A parsed `SUN.TXT`. Numbers are JavaScript numbers (NaN where the TS has NaN or `undefined`).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MtmSun {
    #[serde(rename = "type")]
    pub kind: f64,
    /// In 1/256 ft, as stored.
    pub position: [f64; 3],
    pub master_radius: f64,
    pub layers: Vec<SunFlareLayer>,
    /// Visibility rays, in 1/256 ft.
    pub rays: Vec<[f64; 3]>,
}

/// `x || 0` for a number: NaN and -0 become 0.
fn or0(x: f64) -> f64 {
    if x.is_nan() || x == 0.0 {
        0.0
    } else {
        x
    }
}

/// `parseMtmSun` on bytes (decoded as latin1, which is windows-1252).
pub fn parse_mtm_sun(input: &[u8]) -> MtmSun {
    parse_mtm_sun_text(&decode_latin1(input))
}

/// `parseMtmSun` on a string.
pub fn parse_mtm_sun_text(text: &str) -> MtmSun {
    let rows: Vec<&str> = split_js_lines(text)
        .into_iter()
        .map(js_trim)
        .filter(|l| !l.is_empty() && !l.starts_with("//"))
        .collect();
    let mut i = 0usize;
    let next = |i: &mut usize| {
        let r = rows.get(*i).copied();
        *i += 1;
        r
    };
    let nums = |row: Option<&str>| -> Vec<f64> {
        row.unwrap_or("")
            .split(',')
            .map(|f| js_parse_float(js_trim(f)))
            .collect()
    };
    let at = |v: &[f64], k: usize| v.get(k).copied().unwrap_or(f64::NAN);
    let kind = or0(js_parse_int(next(&mut i).unwrap_or("0")));
    let p = nums(next(&mut i));
    let position = [or0(at(&p, 0)), or0(at(&p, 1)), or0(at(&p, 2))];
    let master_radius = or0(js_parse_float(next(&mut i).unwrap_or("0")));
    let layer_count = or0(js_parse_int(next(&mut i).unwrap_or("0")));
    let mut layers = Vec::new();
    let mut n = 0.0;
    while n < layer_count && i < rows.len() {
        let f: Vec<&str> = next(&mut i).unwrap_or("").split(',').map(js_trim).collect();
        // `parseFloat(undefined)` and `parseInt(undefined)` read "undefined": NaN either way.
        let float = |k: usize| f.get(k).map_or(f64::NAN, |s| js_parse_float(s));
        let int = |k: usize| f.get(k).map_or(f64::NAN, |s| js_parse_int(s));
        layers.push(SunFlareLayer {
            texture: f.first().copied().unwrap_or("").to_string(),
            axis_position: float(1),
            radius: float(2),
            tex: [int(3), int(4), int(5), int(6)],
        });
        n += 1.0;
    }
    let ray_count = or0(js_parse_int(next(&mut i).unwrap_or("0")));
    let mut rays = Vec::new();
    let mut n = 0.0;
    while n < ray_count && i < rows.len() {
        let r = nums(next(&mut i));
        rays.push([or0(at(&r, 0)), or0(at(&r, 1)), or0(at(&r, 2))]);
        n += 1.0;
    }
    MtmSun {
        kind,
        position,
        master_radius,
        layers,
        rays,
    }
}

// JavaScript text helpers shared by the scenery parsers.

/// `text.split(/\r?\n|\r/)` (the same as `/\r\n|\r|\n/`).
pub(crate) fn split_js_lines(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let b = text.as_bytes();
    let (mut start, mut i) = (0, 0);
    while i < b.len() {
        match b[i] {
            b'\r' => {
                out.push(&text[start..i]);
                i += if b.get(i + 1) == Some(&b'\n') { 2 } else { 1 };
                start = i;
            }
            b'\n' => {
                out.push(&text[start..i]);
                i += 1;
                start = i;
            }
            _ => i += 1,
        }
    }
    out.push(&text[start..]);
    out
}

/// `text.split(/\s+/)`: JavaScript's `\s` is the same set `trim` removes.
pub(crate) fn split_js_whitespace(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut in_ws = false;
    for (i, c) in text.char_indices() {
        if is_js_whitespace(c) {
            if !in_ws {
                out.push(&text[start..i]);
                in_ws = true;
            }
        } else if in_ws {
            start = i;
            in_ws = false;
        }
    }
    out.push(if in_ws { "" } else { &text[start..] });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn js_numbers() {
        assert!(js_parse_float("abc").is_nan());
        assert_eq!(js_parse_float(" \u{A0}-.5e3x"), -500.0);
        assert_eq!(js_parse_float("1e"), 1.0);
        assert_eq!(js_parse_float("1.e+2"), 100.0);
        assert!(js_parse_float(".").is_nan());
        assert_eq!(js_parse_float("-Infinityx"), f64::NEG_INFINITY);
        assert_eq!(js_parse_int("  12.9px"), 12.0);
        assert!(js_parse_int("0x10").is_finite());
        assert_eq!(js_number(" 0x1A "), 26.0);
        assert!(js_number("-0x1A").is_nan());
        assert!(js_number("1 2").is_nan());
        assert_eq!(js_number("5."), 5.0);
        assert_eq!(js_number_string(1e21), "1e+21");
        assert_eq!(js_number_string(123.5), "123.5");
        assert_eq!(js_number_string(0.000001), "0.000001");
        assert_eq!(js_number_string(1.5e-7), "1.5e-7");
        assert_eq!(js_number_string(-42.0), "-42");
        assert_eq!(split_js_whitespace("a  b\u{2028}c"), vec!["a", "b", "c"]);
        assert_eq!(split_js_lines("a\r\nb\rc\n"), vec!["a", "b", "c", ""]);
    }
}
