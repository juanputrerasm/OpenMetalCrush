//! Ports `src/evo/tex.ts`: the 4x4 Evolution .TEX terrain and shadow texture table. `ordinaryCount` records the
//! .CLR grid indexes, then `shadowCount` the .SDW grid references (by an index still offset by `ordinaryCount`).
//! Each record is `surfaceValue,vegClass,name`: the surface `type * 100 + depth` and the vegetation class 0..3.

use super::text::{evo_numbers, split_evo_lines};
use crate::js::parse_int;
use crate::text::js_trim;
use serde::Serialize;

/// One .TEX record. `EvoTexRecord`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EvoTexRecord {
    pub surface_value: f64,
    pub veg_class: f64,
    /// `surface_value` and `veg_class` under their old names.
    pub param0: f64,
    pub param1: f64,
    pub name: String,
}

/// Vegetation density classes (the game's names, 0x673038). `EVO_VEG_CLASS`.
pub mod evo_veg_class {
    pub const NONE: u8 = 0;
    pub const SPARSE: u8 = 1;
    pub const MEDIUM: u8 = 2;
    pub const DENSE: u8 = 3;
}

/// A parsed .TEX. `EvoTex`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EvoTex {
    pub version: f64,
    pub source_name: String,
    pub ordinary_count: f64,
    pub shadow_count: f64,
    pub ordinary: Vec<EvoTexRecord>,
    pub shadow: Vec<EvoTexRecord>,
    pub warnings: Vec<String>,
}

const TEX_RECORD_START: usize = 4;

/// `Array.prototype.slice(start, end)` bounds for a list of `len`.
fn slice_bounds(len: usize, start: f64, end: f64) -> (usize, usize) {
    let at = |x: f64| -> usize {
        let x = if x.is_nan() { 0.0 } else { x.trunc() };
        if x < 0.0 { (len as f64 + x).max(0.0) as usize } else { x.min(len as f64) as usize }
    };
    let (a, b) = (at(start), at(end));
    (a, b.max(a))
}

/// `parseInt(x, 10) || 0`.
fn int0(s: &str) -> f64 {
    let n = parse_int(s);
    if n.is_nan() || n == 0.0 { 0.0 } else { n }
}

/// Parse a .TEX; `Err` (the message) when its counts line is unreadable. `parseEvoTex`.
pub fn parse_evo_tex(bytes: &[u8], source_name: &str) -> Result<EvoTex, String> {
    let lines = split_evo_lines(bytes);
    let version = parse_int(js_trim(lines.get(1).map(String::as_str).unwrap_or("")));
    let counts = evo_numbers(lines.get(3).map(String::as_str).unwrap_or(""));
    let (Some(&ordinary_count), Some(&shadow_count)) = (counts.first(), counts.get(1)) else {
        return Err(format!("{source_name}: unreadable .TEX counts line"));
    };
    let mut records = Vec::new();
    for l in lines.iter().skip(TEX_RECORD_START) {
        let l = js_trim(l);
        if l.is_empty() {
            continue;
        }
        let Some(first) = l.find(',') else { continue };
        let Some(second) = l[first + 1..].find(',').map(|k| k + first + 1) else { continue };
        let surface_value = int0(&l[..first]);
        let veg_class = int0(&l[first + 1..second]);
        records.push(EvoTexRecord {
            surface_value,
            veg_class,
            param0: surface_value,
            param1: veg_class,
            name: js_trim(&l[second + 1..]).to_string(),
        });
    }
    let expected = ordinary_count + shadow_count;
    let mut warnings = Vec::new();
    if records.len() as f64 != expected {
        warnings.push(format!(
            "{source_name}: expected {} texture records, read {}",
            crate::js::number_to_string(expected),
            records.len()
        ));
    }
    let (a, b) = slice_bounds(records.len(), 0.0, ordinary_count);
    let (c, d) = slice_bounds(records.len(), ordinary_count, expected);
    Ok(EvoTex {
        version,
        source_name: source_name.into(),
        ordinary_count,
        shadow_count,
        ordinary: records[a..b].to_vec(),
        shadow: records[c..d].to_vec(),
        warnings,
    })
}
