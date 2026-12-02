//! Ports `src/evo/parts.ts`: 4x4 Evolution 2's parts list, PARTS.POD PARTS\PARTS.TXT (OpenMTM2 docs/EVO2_PHYSICS.md
//! 2.1).
//!
//! `partCount`, then one block per part opened by `--- Part n ---`: each field's label on one line and its value on
//! the next (`Name`, `Code`, `Type`, `Cost`, the six modifiers, `Models`, `Prerequisite`, `Incompatible`,
//! `Incompatible Trucks`, `Team Requirement`, `Notes`). The file ends with its signature line. Text is Latin-1.

use crate::js;
use crate::text::js_trim;
use crate::truck::common::Record;

/// One part. `EvoPart`.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EvoPart {
    pub name: String,
    pub code: String,
    #[serde(rename = "type")]
    pub part_type: String,
    pub cost: f64,
    pub aero_mod: f64,
    pub brake_mod: f64,
    pub cg_mod: f64,
    pub tire_cf_mod: f64,
    pub torque_mod: f64,
    /// Between -1 and 1 a share of the weight, otherwise pounds (2.1).
    pub weight_mod: f64,
    pub models: String,
    /// Every field as written, by label.
    pub fields: Record<String>,
}

/// The parts of a PARTS.TXT, in file order. `parseEvoParts` for bytes: each byte is one character (ISO-8859-1, as
/// `String.fromCharCode` reads it, not windows-1252).
pub fn parse_evo_parts(bytes: &[u8]) -> Vec<EvoPart> {
    let text: String = bytes.iter().map(|&b| b as char).collect();
    parse_evo_parts_text(&text)
}

/// `parseEvoParts` for text.
pub fn parse_evo_parts_text(input: &str) -> Vec<EvoPart> {
    let text = input.replace('\r', "");
    split_blocks(&text).into_iter().map(part).collect()
}

/// `text.split(/^--- Part \d+ ---$/m).slice(1)`: with \r gone, the multiline anchors match at \n, U+2028 and U+2029.
fn split_blocks(text: &str) -> Vec<&str> {
    // Every line's byte range, the terminators excluded.
    let mut lines = Vec::new();
    let mut line_start = 0;
    for (i, c) in text.char_indices() {
        if matches!(c, '\n' | '\u{2028}' | '\u{2029}') {
            lines.push((line_start, i));
            line_start = i + c.len_utf8();
        }
    }
    lines.push((line_start, text.len()));
    let mut blocks = Vec::new();
    let mut block_start: Option<usize> = None;
    for (start, end) in lines {
        if is_separator(&text[start..end]) {
            if let Some(b) = block_start {
                blocks.push(&text[b..start]);
            }
            block_start = Some(end);
        }
    }
    if let Some(b) = block_start {
        blocks.push(&text[b..]);
    }
    blocks
}

/// `--- Part \d+ ---`, the whole line.
fn is_separator(line: &str) -> bool {
    let Some(rest) = line.strip_prefix("--- Part ") else { return false };
    let Some(digits) = rest.strip_suffix(" ---") else { return false };
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

fn part(block: &str) -> EvoPart {
    let lines: Vec<&str> = block.split('\n').collect();
    let mut fields: Record<String> = Record::default();
    // Labels and values alternate; the first line is the rest of the separator's line.
    let mut i = 1;
    while i + 1 < lines.len() {
        let label = js_trim(lines[i]);
        if label.is_empty() || label.starts_with("signature") {
            break;
        }
        fields.set(label, js_trim(lines[i + 1]).to_string());
        i += 2;
    }
    let n = |label: &str| -> f64 {
        // `Number(undefined)` is NaN, so an absent field reads as 0 like a bad one.
        let v = fields.get(label).map_or(f64::NAN, |s| js::number(s));
        if v.is_finite() { v } else { 0.0 }
    };
    let text = |label: &str| fields.get(label).cloned().unwrap_or_default();
    EvoPart {
        name: text("Name"),
        code: text("Code"),
        part_type: text("Type"),
        cost: n("Cost"),
        aero_mod: n("Aero Mod"),
        brake_mod: n("Brake Mod"),
        cg_mod: n("CG Mod"),
        tire_cf_mod: n("Tire CF Mod"),
        torque_mod: n("Torque Mod"),
        weight_mod: n("Weight Mod"),
        models: text("Models"),
        fields,
    }
}
