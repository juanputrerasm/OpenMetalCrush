//! Ports `src/evo/lvl.ts`: the 4x4 Evolution .LVL terrain manifest and environment record, and Evo 2's .WAT
//! animated-water material. Not the MTM-family .LVL: Evo has no track-wide palette.

use super::text::{evo_label, evo_numbers, split_evo_lines};
use crate::js::{parse_float, parse_int};
use crate::text::js_trim;
use serde::Serialize;

/// The .LVL water record: height (half units), tide and colour. `EvoLvl.water`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EvoWater {
    pub height: f64,
    pub tide_height: f64,
    pub tide_period: f64,
    pub color: Vec<f64>,
}

/// A parsed Evo .LVL. `EvoLvl`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EvoLvl {
    pub version: f64,
    pub source_name: String,
    /// The 16-bit height grid (.RAW).
    pub height_name: String,
    /// The 16-bit terrain tile-index grid (.CLR).
    pub clr_name: String,
    /// The terrain and shadow texture table (.TEX).
    pub tex_name: String,
    pub sky_name: String,
    pub ambient_wav: String,
    pub water: EvoWater,
    pub detail_texture: Option<String>,
    pub light_vector: Option<Vec<f64>>,
    pub veg_texture: Option<String>,
    /// Lines after the head that match no known label, kept verbatim (trimmed).
    pub trailing: Vec<String>,
}

/// A parsed Evo 2 .WAT. `EvoWat`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EvoWat {
    pub source_name: String,
    pub version: f64,
    pub base_name: Option<String>,
    pub cycle_speed: [f64; 2],
    pub scale: [f64; 2],
    pub specular_alpha: f64,
}

const LVL_HEAD_LINES: usize = 3;

fn line(lines: &[String], i: usize) -> &str {
    lines.get(i).map(String::as_str).unwrap_or("")
}

/// Parse a .LVL; `Err` (the message) when its version line is unreadable. `parseEvoLvl`.
pub fn parse_evo_lvl(bytes: &[u8], source_name: &str) -> Result<EvoLvl, String> {
    let lines = split_evo_lines(bytes);
    let version = parse_int(js_trim(line(&lines, 1)));
    if !version.is_finite() {
        return Err(format!("{source_name}: unreadable .LVL version line"));
    }
    let head = |k: usize| js_trim(line(&lines, LVL_HEAD_LINES + k)).to_string();
    let mut lvl = EvoLvl {
        version,
        source_name: source_name.into(),
        height_name: head(0),
        clr_name: head(1),
        tex_name: head(2),
        sky_name: head(3),
        ambient_wav: head(4),
        water: EvoWater { height: 0.0, tide_height: 0.0, tide_period: 0.0, color: vec![255.0, 255.0, 255.0, 0.0] },
        detail_texture: None,
        light_vector: None,
        veg_texture: None,
        trailing: Vec::new(),
    };
    let mut i = LVL_HEAD_LINES + 5;
    while i < lines.len() {
        let label = evo_label(&lines[i]);
        if label.is_empty() {
            i += 1;
            continue;
        }
        let value = line(&lines, i + 1);
        let named = |v: &str| Some(js_trim(v).to_string()).filter(|s| !s.is_empty());
        match label {
            "waterHeight,waterTideHeight,waterTidePeriod" => {
                let n = evo_numbers(value);
                lvl.water.height = n.first().copied().unwrap_or(0.0);
                lvl.water.tide_height = n.get(1).copied().unwrap_or(0.0);
                lvl.water.tide_period = n.get(2).copied().unwrap_or(0.0);
                i += 1;
            }
            "waterR,waterG,waterB,waterOpacity" => {
                let rgba = evo_numbers(value);
                if rgba.len() == 4 {
                    lvl.water.color = rgba;
                }
                i += 1;
            }
            "detailTexture" => {
                lvl.detail_texture = named(value);
                i += 1;
            }
            "lightSourceVector" => {
                let v = evo_numbers(value);
                if v.len() == 3 {
                    lvl.light_vector = Some(v);
                }
                i += 1;
            }
            "vegTexture" => {
                lvl.veg_texture = named(value);
                i += 1;
            }
            _ => lvl.trailing.push(js_trim(&lines[i]).to_string()),
        }
        i += 1;
    }
    Ok(lvl)
}

fn num(value: Option<&String>) -> f64 {
    let n = parse_float(js_trim(value.map(String::as_str).unwrap_or("")));
    if n.is_finite() { n } else { 0.0 }
}

/// `x || fallback` for a number.
fn or(x: f64, fallback: f64) -> f64 {
    if x == 0.0 || x.is_nan() { fallback } else { x }
}

/// Parse a .WAT. `parseEvoWat`.
pub fn parse_evo_wat(bytes: &[u8], source_name: &str) -> EvoWat {
    let lines: Vec<String> = split_evo_lines(bytes).iter().map(|l| js_trim(l).to_string()).collect();
    let mut wat = EvoWat {
        source_name: source_name.into(),
        version: 1.0,
        base_name: None,
        cycle_speed: [0.0, 0.0],
        scale: [64.0, 64.0],
        specular_alpha: 0.0,
    };
    for i in 0..lines.len() {
        let label = lines[i].to_uppercase();
        let at = |k: usize| lines.get(i + k);
        match label.as_str() {
            "VERSION" => wat.version = or(parse_int(at(1).map(String::as_str).unwrap_or("1")), 1.0),
            "BASE NAME" => wat.base_name = at(1).filter(|s| !s.is_empty()).cloned(),
            "CYCLE SPEED" => wat.cycle_speed = [num(at(1)), num(at(2))],
            "SCALE" => wat.scale = [or(num(at(1)), 64.0), or(num(at(2)), 64.0)],
            "SPEC ALPHA" => wat.specular_alpha = num(at(1)),
            _ => {}
        }
    }
    wat
}
