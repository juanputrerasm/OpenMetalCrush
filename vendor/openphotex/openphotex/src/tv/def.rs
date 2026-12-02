//! Ports `src/tv/def.ts`: .DEF object definitions and placements (Terminal Velocity, Fury3, Hellbender).
//!
//! A .DEF is a count of definitions, the definitions, then a count of placements and the placements (one line
//! each: definition index, strength, x, y, z, pitch, roll, yaw).
//!
//! A definition is a header line (`<6 ints>,<complex>.bin,<simple>.bin`) followed by a body carrying the named
//! separator lines `;NewHit`, `!NewAtakRet`, `#New2ndweapon` and `%SFX` at fixed offsets 4, 6, 9 and 11. Terminal
//! Velocity and Fury3 records are 14 lines; Hellbender extends the same record to 25. The fixed offsets only
//! locate the description (header + 8); a body scan decides where each record ends, which is what copes with
//! Hellbender's longer tail. Shorter records without separators have their description recovered by a scan for the
//! first body line that is neither a numeric CSV row nor an asset name.
//!
//! Numbers are JavaScript numbers (`f64`), as the TS reads them with `parseInt`.

use super::coords::{tv_placement_to_editor, TV_UNITS_PER_HEIGHT_STEP};
use crate::js::{max, parse_int, round};
use crate::text::{decode_latin1, is_js_whitespace, js_trim};
use serde::Serialize;

/// Engine angles are 16-bit fractions of a turn: radians per angle unit. Ports `TR_ANGLE_TO_RAD`.
pub const TR_ANGLE_TO_RAD: f64 = std::f64::consts::PI * 2.0 / 65536.0;

const DEF_BODY_LINES_AFTER_HEADER: usize = 13;
const DEF_DESCRIPTION_OFFSET: usize = 8;
const DEF_SEPARATORS: [&str; 4] = [";NewHit", "!NewAtakRet", "#New2ndweapon", "%SFX"];
const DEF_SEPARATOR_OFFSETS: [usize; 4] = [4, 6, 9, 11];

/// One enemy/object definition. Ports `DefDefinition`; the TS's optional fields are `Option` (`None` where the TS
/// leaves them undefined).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DefDefinition {
    pub complex_asset: Option<String>,
    pub simple_asset: Option<String>,
    /// The model to draw, upper-cased: the complex asset when it is a .BIN, else the simple one when it is, else the
    /// complex one.
    pub bin_for_hydration: String,
    /// The header's leading integers (0 where one is not a number); six in every shipped definition.
    pub prefix: Option<Vec<f64>>,
    /// World units; slot 2 of the six-integer header (0 for any other shape). The editor's copy: every game
    /// recomputes it at load from the simple model.
    pub hit_radius: Option<f64>,
    /// TVCAD `[Logic]` index; slot 0. -1 when the header is not the six-integer shape.
    pub logic: Option<f64>,
    /// The placement offset's Y (slot 4), in world units. Terminal Velocity and Fury3 add it to every placement;
    /// Hellbender does not.
    pub ground_offset_y: f64,
    /// The placement offset's X (slot 3), added to every placement by all three games.
    pub ground_offset_x: f64,
    /// The placement offset's Z (slot 5).
    pub ground_offset_z: f64,
    pub description: String,
    /// Body line 1, slot 4 (TVCAD `[Weapons]`).
    pub weapon: Option<f64>,
    /// Body line 2: powerup drop chance (0-100).
    pub drop_chance: Option<f64>,
    /// Body line 2: powerup drop type (-1 random).
    pub drop_type: Option<f64>,
}

/// One placement, raw. Ports `DefPlacement`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DefPlacement {
    pub def_index: f64,
    pub strength: f64,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub pitch: f64,
    pub roll: f64,
    pub yaw: f64,
}

/// A parsed .DEF. Ports `DefFile`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DefFile {
    pub definitions: Vec<DefDefinition>,
    pub placements: Vec<DefPlacement>,
}

/// Parses a .DEF, or `None` when its structure cannot be followed. Ports `parseDef` (bytes form; the TS also takes
/// a string).
pub fn parse_def(bytes: &[u8]) -> Option<DefFile> {
    let text = decode_latin1(bytes).replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = text.split('\n').collect();
    parse_def_structure(&lines)
}

/// A placement's position in editor space `[x, y, altitude]`. Ports `defPlacementToEditor`.
///
/// `origin` `"HB"`: 16.16 fixed point world units, 8 per cell, wrapped on `grid_size` (no default here) and rounded
/// to editor units (`Math.round`). Otherwise TV/F3: [`tv_placement_to_editor`], then the altitude lifted by the
/// definition's `ground_offset_y` (in height steps) and clamped at 0.
pub fn def_placement_to_editor(pl: &DefPlacement, def: &DefDefinition, grid_size: f64, origin: &str) -> [f64; 3] {
    let g = grid_size;
    if origin == "HB" {
        let world_x = pl.x / 65536.0;
        let world_z = pl.z / 65536.0;
        let gx = ((world_x / 8.0) % g + g) % g;
        let gz = ((world_z / 8.0) % g + g) % g;
        return [round(gx * 64.0), round(gz * 64.0), round((pl.y / 65536.0) * 2.0)];
    }
    let [px, py, pz] = tv_placement_to_editor(pl.x, pl.y, pl.z, g);
    [px, py, max(0.0, pz + def.ground_offset_y / TV_UNITS_PER_HEIGHT_STEP)]
}

fn parse_def_structure(lines: &[&str]) -> Option<DefFile> {
    let mut idx = skip_empty(lines, 0);
    if idx >= lines.len() {
        return None;
    }
    let num_def = parse_int(js_trim(lines[idx]));
    idx += 1;
    if num_def.is_nan() || num_def < 0.0 {
        return None;
    }

    let mut definitions = Vec::new();
    let mut d = 0.0;
    while d < num_def {
        idx = find_next_enemy_definition_header_line(lines, idx);
        if idx >= lines.len() {
            return None;
        }
        let header_idx = idx;
        let fixed = is_fixed_definition_record(lines, header_idx);
        let description = if fixed {
            js_trim(lines[header_idx + DEF_DESCRIPTION_OFFSET]).to_string()
        } else {
            scan_definition_description(lines, header_idx)
        };
        let mut def = parse_enemy_definition(lines[header_idx], description);
        read_definition_body(&mut def, lines, header_idx);
        definitions.push(def);
        // Skip past the shared prefix when the separators confirm it, then let the scan find the real end of the
        // record.
        let body_start = if fixed { header_idx + 1 + DEF_BODY_LINES_AFTER_HEADER } else { header_idx + 1 };
        idx = skip_definition_body(lines, body_start, d == num_def - 1.0);
        d += 1.0;
    }

    idx = skip_empty(lines, idx);
    if idx >= lines.len() {
        return None;
    }
    let num_pl = parse_int(js_trim(lines[idx]));
    idx += 1;
    if num_pl.is_nan() || num_pl < 0.0 {
        return None;
    }

    let mut placements = Vec::new();
    let mut p = 0.0;
    while p < num_pl {
        p += 1.0;
        idx = skip_empty(lines, idx);
        if idx >= lines.len() {
            break;
        }
        let line = lines[idx];
        idx += 1;
        if let Some(pl) = parse_placement_line(line) {
            placements.push(pl);
        }
    }
    Some(DefFile { definitions, placements })
}

fn skip_empty(lines: &[&str], mut idx: usize) -> usize {
    while idx < lines.len() && js_trim(lines[idx]).is_empty() {
        idx += 1;
    }
    idx
}

fn is_enemy_definition_header_line(line: &str) -> bool {
    if !line.to_lowercase().contains(".bin") {
        return false;
    }
    let p: Vec<&str> = line.split(',').collect();
    if p.len() < 2 {
        return false;
    }
    let complex = js_trim(p[p.len() - 2]).to_lowercase();
    let simple = js_trim(p[p.len() - 1]).to_lowercase();
    simple.ends_with(".bin") && (complex.ends_with(".bin") || complex.ends_with(".txt"))
}

fn find_next_enemy_definition_header_line(lines: &[&str], start: usize) -> usize {
    (start..lines.len()).find(|&i| is_enemy_definition_header_line(lines[i])).unwrap_or(lines.len())
}

/// `parseEnemyDefinition`: N leading integers, then the complex and simple asset names.
fn parse_enemy_definition(line: &str, description: String) -> DefDefinition {
    let p: Vec<&str> = line.split(',').collect();
    if p.len() < 2 {
        return DefDefinition {
            complex_asset: None,
            simple_asset: None,
            bin_for_hydration: String::new(),
            prefix: None,
            hit_radius: None,
            logic: None,
            ground_offset_y: 0.0,
            ground_offset_x: 0.0,
            ground_offset_z: 0.0,
            description: String::new(),
            weapon: None,
            drop_chance: None,
            drop_type: None,
        };
    }
    let complex_asset = js_trim(p[p.len() - 2]).to_string();
    let simple_asset = js_trim(p[p.len() - 1]).to_string();
    let cu = complex_asset.to_uppercase();
    let su = simple_asset.to_uppercase();
    let bin_for_hydration = if cu.ends_with(".BIN") {
        cu
    } else if su.ends_with(".BIN") {
        su
    } else {
        cu
    };

    let prefix: Vec<f64> = p[..p.len() - 2]
        .iter()
        .map(|s| {
            let v = parse_int(js_trim(s));
            if v.is_finite() { v } else { 0.0 }
        })
        .collect();
    // Only the canonical six-integer shape is trusted to carry the offset in a known slot.
    let canonical = prefix.len() == 6;
    let slot = |i: usize, other: f64| if canonical { prefix[i] } else { other };
    DefDefinition {
        complex_asset: Some(complex_asset),
        simple_asset: Some(simple_asset),
        bin_for_hydration,
        hit_radius: Some(slot(2, 0.0)),
        logic: Some(slot(0, -1.0)),
        ground_offset_y: slot(4, 0.0),
        ground_offset_x: slot(3, 0.0),
        ground_offset_z: slot(5, 0.0),
        prefix: Some(prefix),
        description,
        weapon: None,
        drop_chance: None,
        drop_type: None,
    }
}

/// `readDefinitionBody`: body lines 1 (motion, weapon in slot 4) and 2 (drop chance and type in slots 2 and 3),
/// only when each is a numeric CSV row of exactly the expected length.
fn read_definition_body(def: &mut DefDefinition, lines: &[&str], header_idx: usize) {
    let row = |i: usize, n: usize| -> Option<Vec<f64>> {
        let t = js_trim(lines.get(header_idx + i).copied().unwrap_or(""));
        if !is_int_csv(t) {
            return None;
        }
        let v: Vec<f64> = t.split(',').map(|x| parse_int(js_trim(x))).collect();
        (v.len() == n).then_some(v)
    };
    if let Some(motion) = row(1, 5) {
        def.weapon = Some(motion[4]);
    }
    if let Some(drop) = row(2, 4) {
        def.drop_chance = Some(drop[2]);
        def.drop_type = Some(drop[3]);
    }
}

/// `scanDefinitionDescription`: the first body line within the 13 after the header that is not empty, `null`, a
/// separator, a numeric CSV row or an asset name (`.BIN`, `.TXT`, `.WAV`, `.RAW`, any case).
fn scan_definition_description(lines: &[&str], header_idx: usize) -> String {
    let limit = lines.len().min(header_idx + 1 + DEF_BODY_LINES_AFTER_HEADER);
    for line in lines.iter().take(limit).skip(header_idx + 1) {
        let t = js_trim(line);
        if t.is_empty() || t.to_lowercase() == "null" {
            continue;
        }
        if DEF_SEPARATORS.contains(&t) {
            continue;
        }
        if is_int_csv(t) {
            continue;
        }
        if is_asset_name(t) {
            continue;
        }
        return t.to_string();
    }
    String::new()
}

/// `/\.(BIN|TXT|WAV|RAW)$/i`. ASCII case folding only: a non-ASCII character never folds to ASCII under `/i`
/// without the `u` flag.
fn is_asset_name(t: &str) -> bool {
    let b = t.as_bytes();
    b.len() >= 4 && {
        let tail = &b[b.len() - 4..];
        [".bin", ".txt", ".wav", ".raw"].iter().any(|ext| tail.eq_ignore_ascii_case(ext.as_bytes()))
    }
}

/// `isFixedDefinitionRecord`: the four named separators sit at their fixed offsets from this header.
fn is_fixed_definition_record(lines: &[&str], header_idx: usize) -> bool {
    if header_idx + DEF_BODY_LINES_AFTER_HEADER >= lines.len() {
        return false;
    }
    DEF_SEPARATORS
        .iter()
        .zip(DEF_SEPARATOR_OFFSETS)
        .all(|(sep, off)| js_trim(lines[header_idx + off]) == *sep)
}

fn skip_definition_body(lines: &[&str], mut idx: usize, last_definition: bool) -> usize {
    while idx < lines.len() {
        let t = js_trim(lines[idx]);
        if t.is_empty() {
            idx += 1;
            continue;
        }
        if !last_definition && is_enemy_definition_header_line(t) {
            return idx;
        }
        if last_definition && is_probable_num_placements_line(lines, idx) {
            return idx;
        }
        idx += 1;
    }
    idx
}

/// `/^-?\d+$/` on a non-empty string.
fn is_solitary_int(t: &str) -> bool {
    let digits = t.strip_prefix('-').unwrap_or(t);
    !digits.is_empty() && digits.bytes().all(|c| c.is_ascii_digit())
}

/// `/^-?\d+(\s*,\s*-?\d+)*$/`, with `\s` the JavaScript whitespace set.
fn is_int_csv(t: &str) -> bool {
    let c: Vec<char> = t.chars().collect();
    let mut i = 0;
    let int = |i: &mut usize| {
        if c.get(*i) == Some(&'-') {
            *i += 1;
        }
        let start = *i;
        while c.get(*i).is_some_and(char::is_ascii_digit) {
            *i += 1;
        }
        *i > start
    };
    let ws = |i: &mut usize| {
        while c.get(*i).is_some_and(|&ch| is_js_whitespace(ch)) {
            *i += 1;
        }
    };
    if !int(&mut i) {
        return false;
    }
    loop {
        if i == c.len() {
            return true;
        }
        ws(&mut i);
        if c.get(i) != Some(&',') {
            return false;
        }
        i += 1;
        ws(&mut i);
        if !int(&mut i) {
            return false;
        }
    }
}

fn is_probable_num_placements_line(lines: &[&str], idx: usize) -> bool {
    let t0 = js_trim(lines[idx]);
    if !is_solitary_int(t0) {
        return false;
    }
    let n = parse_int(t0);
    if !(0.0..=500000.0).contains(&n) {
        return false;
    }
    if idx + 1 >= lines.len() {
        return n == 0.0;
    }
    is_placement_line(lines[idx + 1]) || (n == 0.0 && js_trim(lines[idx + 1]).is_empty())
}

fn is_placement_line(raw: &str) -> bool {
    if raw.to_lowercase().contains(".bin") {
        return false;
    }
    let p: Vec<&str> = raw.split(',').collect();
    p.len() >= 8 && p[..8].iter().all(|s| !parse_int(js_trim(s)).is_nan())
}

fn parse_placement_line(line: &str) -> Option<DefPlacement> {
    if !is_placement_line(line) {
        return None;
    }
    let p: Vec<f64> = line.split(',').take(8).map(|s| parse_int(js_trim(s))).collect();
    Some(DefPlacement {
        def_index: p[0],
        strength: p[1],
        x: p[2],
        y: p[3],
        z: p[4],
        pitch: p[5],
        roll: p[6],
        yaw: p[7],
    })
}
