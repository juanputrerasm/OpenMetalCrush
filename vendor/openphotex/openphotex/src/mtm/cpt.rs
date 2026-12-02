//! Ports `src/mtm/cpt.ts`: `DATA\<name>_CP.CPT`, Community Patch 4's 3D cockpit layout (VERSION 1).
//!
//! Written by the MTM2 BIN exporter for Blender and by BinEdit 2.4.2's Cockpit Editor. CRLF text, `;` comments,
//! `KEY = value, value, ...` lines. The models it names live in MODELS\ of the same pod; the game's own default is
//! cockpit.pod's DATA\_DEFAULT_CP.CPT. Example:
//!
//! ```text
//! VERSION = 1
//! CAB = _DEFAULT_CP.BIN
//! EYE = 0, 4, 1
//! SPEEDO = _DEFAULT_CPN1.BIN, -1.206169, 3.198295, 2.728, 0, 0, 1, 304.5, 2.65
//! TACH = _DEFAULT_CPN2.BIN, 0.830596, 3.284966, 2.728, 0, 0, 1, 153, 0.0261
//! WHEEL = _DEFAULT_CPW.BIN, 0, 2.937722, 1.85, 0, 0, 1, 7
//! SHIFTER = _DEFAULT_CPS.BIN, 1.252, 2.595936, 2.542021, 1, 0, 0, -5.42, 5.38, 17.74, 30.26, 42.62, 53.42
//! GEARLAMP_P = _DEFAULT_CPLP.BIN          (also _R, _N, _1, _2, _3)
//! SHIFTLIGHT = _DEFAULT_CPLS.BIN, 6500
//! MIRROR = 1.023919, 4.46813, 2.75, 0, 0, -1, 1.152038, 0.351097, 65536
//! ```
//!
//! A moving part is a model, then a pivot point and a rotation axis (three numbers each, truck feet), then
//! part-specific numbers (`values`): two for a gauge needle, one for the wheel, six for the shifter (one per gear
//! P R N 1 2 3), one for the shift light. The mirror has no model: nine numbers. The meaning of the part-specific
//! numbers is to be confirmed against the engine; this parser keeps them as written. Unknown keys are kept, so a
//! later VERSION does not lose data. Numbers are read as JavaScript's `Number()` reads them (NaN when not one).

use super::sun::{js_number, split_js_lines};
use crate::text::{decode_latin1, js_trim};
use serde::Serialize;
use std::collections::BTreeMap;

/// A moving part: model, pivot, axis and its own numbers.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CptPart {
    pub model: String,
    pub pivot: [f64; 3],
    pub axis: [f64; 3],
    pub values: Vec<f64>,
}

/// The shift light: a model and its numbers.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CptShiftLight {
    pub model: String,
    pub values: Vec<f64>,
}

/// One `KEY = value, ...` line.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CptEntry {
    pub key: String,
    pub values: Vec<String>,
}

/// A parsed .CPT.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Cpt {
    pub version: Option<f64>,
    pub cab: Option<String>,
    pub eye: Option<[f64; 3]>,
    pub speedo: Option<CptPart>,
    pub tach: Option<CptPart>,
    pub wheel: Option<CptPart>,
    pub shifter: Option<CptPart>,
    /// Gear lamp models by gear letter: P, R, N, 1, 2, 3.
    pub gear_lamps: BTreeMap<String, String>,
    pub shift_light: Option<CptShiftLight>,
    pub mirror: Option<Vec<f64>>,
    /// Every KEY = value line, upper-cased keys, in file order.
    pub entries: Vec<CptEntry>,
}

fn part(values: &[String]) -> Option<CptPart> {
    if values.len() < 7 {
        return None;
    }
    let n: Vec<f64> = values[1..].iter().map(|v| js_number(v)).collect();
    Some(CptPart {
        model: values[0].clone(),
        pivot: [n[0], n[1], n[2]],
        axis: [n[3], n[4], n[5]],
        values: n[6..].to_vec(),
    })
}

/// `parseCpt` on bytes (latin1).
pub fn parse_cpt(input: &[u8]) -> Cpt {
    parse_cpt_text(&decode_latin1(input))
}

/// `parseCpt` on a string.
pub fn parse_cpt_text(text: &str) -> Cpt {
    let mut out = Cpt {
        version: None,
        cab: None,
        eye: None,
        speedo: None,
        tach: None,
        wheel: None,
        shifter: None,
        gear_lamps: BTreeMap::new(),
        shift_light: None,
        mirror: None,
        entries: Vec::new(),
    };
    for raw in split_js_lines(text) {
        let cleaned = raw.replace('\x1a', "");
        let line = js_trim(&cleaned);
        if line.is_empty() || line.starts_with(';') {
            continue;
        }
        let Some(eq) = line.find('=') else { continue };
        let key = js_trim(&line[..eq]).to_uppercase();
        let values: Vec<String> = line[eq + 1..]
            .split(',')
            .map(|v| js_trim(v).to_string())
            .filter(|v| !v.is_empty())
            .collect();
        out.entries.push(CptEntry {
            key: key.clone(),
            values: values.clone(),
        });
        let nums: Vec<f64> = values.iter().map(|v| js_number(v)).collect();
        match key.as_str() {
            "VERSION" => out.version = nums.first().copied(),
            "CAB" => out.cab = values.first().cloned(),
            "EYE" if nums.len() >= 3 => out.eye = Some([nums[0], nums[1], nums[2]]),
            "EYE" => {}
            "SPEEDO" => out.speedo = part(&values),
            "TACH" => out.tach = part(&values),
            "WHEEL" => out.wheel = part(&values),
            "SHIFTER" => out.shifter = part(&values),
            _ if key.starts_with("GEARLAMP_") && !values.is_empty() => {
                out.gear_lamps
                    .insert(key[9..].to_string(), values[0].clone());
            }
            "SHIFTLIGHT" if !values.is_empty() => {
                out.shift_light = Some(CptShiftLight {
                    model: values[0].clone(),
                    values: nums[1..].to_vec(),
                })
            }
            "MIRROR" => out.mirror = Some(nums),
            _ => {}
        }
    }
    out
}
