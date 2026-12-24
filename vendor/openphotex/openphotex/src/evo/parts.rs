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

/// The groups of a vehicle's body (its `.SMF`) that are drawn whatever parts it has: 4x42.exe's list (`0x67d198`), and
/// the two it adds at full detail (`0x5d43f0`). Its axles and lamps are taken out of the body and drawn apart
/// (`0x5d3ad0`, `0x5d6f50`), so they belong to the list as well. `EVO_BASE_GROUPS`.
pub const EVO_BASE_GROUPS: [&str; 36] = [
    "BEDCOVR", "BODY", "BUMPERF", "BUMPERR", "CLADFR", "CLADLT", "CLADRR", "CLADRT", "GLASSE", "MIRRORL", "MIRRORR", "UNDBODY",
    "WIPERLT", "WIPERRR", "WIPERRT", "XHAUST", "RFRACK", "SPARE", "SPARE2", "STEPS", "SUPPORT",
    "COCKPIT", "GLASSI",
    "AXLEF", "AXLEFL", "AXLER", "AXLERL",
    "LIGHTBC", "LIGHTBL", "LIGHTBR", "LIGHTFL", "LIGHTFR", "LIGHTHL", "LIGHTHR", "LIGHTRL", "LIGHTRR",
];

/// The body groups that the parts fitted (`codes`, a `.TRK`'s `stock_parts`) add: their `Models` (`0x5ea8e0`), upper
/// case, in the order fitted. `evoFittedGroups`.
pub fn evo_fitted_groups(codes: &[impl AsRef<str>], parts: &[EvoPart]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for code in codes {
        let code = js_trim(code.as_ref()).to_lowercase();
        // The last part of a code, as the TS's Map keeps it.
        let Some(part) = parts.iter().rev().find(|p| p.code.to_lowercase() == code) else { continue };
        for group in part.models.to_uppercase().split_whitespace() {
            if !out.iter().any(|g| g == group) {
                out.push(group.to_string());
            }
        }
    }
    out
}

/// Whether a body's group is drawn with those parts on (`evo_fitted_groups`). A group the game does not know never is.
/// `evoGroupDrawn`.
pub fn evo_group_drawn(group: &str, fitted: &[String]) -> bool {
    let group = group.to_uppercase();
    EVO_BASE_GROUPS.contains(&group.as_str()) || fitted.contains(&group)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bodys_groups_with_and_without_the_part_that_names_them() {
        let parts = parse_evo_parts_text(
            "partCount\n2\n--- Part 1 ---\nName\nBush guard\nCode\nBushguard\nModels\nBUSHBAR\nNotes\n\n--- Part 2 ---\nName\nFog lights\nCode\nFogLights\nModels\nFOGB1 FOGB2\nNotes\n\nsignature: 0 0",
        );
        let fitted = evo_fitted_groups(&["bushguard ", "FogLights", "NoSuchPart"], &parts);
        assert_eq!(fitted, ["BUSHBAR", "FOGB1", "FOGB2"]);
        assert!(["Body", "GLASSI", "AXLER", "LIGHTHL", "BushBar", "FOGB2"].iter().all(|g| evo_group_drawn(g, &fitted)));
        assert!(!["SNORKEL", "WINCH", "FOGR1", "DRIVER", "MyGroup"].iter().any(|g| evo_group_drawn(g, &fitted)));
        assert!(!evo_group_drawn("BUSHBAR", &evo_fitted_groups(&[] as &[&str], &parts)));
    }
}
