//! Ports `src/mtm/txv.ts`: DATA\<stem>.TXV, the MTM2 track version record Community Patch 3 and 4 tools write.
//!
//! Plain text, CRLF, `key=value` lines and `#` comments. The engine loads a track whatever its record says, so the
//! record is mostly a diagnostic; Community Patch 4 reads `terrainGrid` and `terrainHeights`, and track format
//! version 6 (`.SI3`) its own keys. Unknown keys are the forward-compatibility mechanism: the reader keeps every line
//! in order and the writer puts them back. Errors are the TypeScript `RangeError` messages.

use super::sit::{js_max, js_min, js_number, js_number_to_string, js_parse_int};
use crate::text::{decode_latin1, js_trim};
use serde::Serialize;

/// A `key=value` line, or any other line (a comment) kept as written. Blank lines are dropped. `TxvLine`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum TxvLine {
    Key { key: String, value: String },
    Text { text: String },
}

/// Split as `/\r\n|\r|\n/`.
fn split_lines(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\r' || b[i] == b'\n' {
            out.push(&text[start..i]);
            i += if b[i] == b'\r' && b.get(i + 1) == Some(&b'\n') { 2 } else { 1 };
            start = i;
        } else {
            i += 1;
        }
    }
    out.push(&text[start..]);
    out
}

/// `parseTxv` of bytes (latin1).
pub fn parse_txv(input: &[u8]) -> Vec<TxvLine> {
    parse_txv_text(&decode_latin1(input))
}

/// `parseTxv` of text.
pub fn parse_txv_text(text: &str) -> Vec<TxvLine> {
    let mut out = Vec::new();
    for line in split_lines(text) {
        let clean = line.replace('\x1a', "");
        if js_trim(&clean).is_empty() {
            continue;
        }
        match clean.find('=') {
            Some(eq) if !clean.starts_with('#') => out.push(TxvLine::Key {
                key: js_trim(&clean[..eq]).to_string(),
                value: js_trim(&clean[eq + 1..]).to_string(),
            }),
            _ => out.push(TxvLine::Text { text: clean }),
        }
    }
    out
}

/// The value of a key, compared without case, or `None`. A repeated key: the last one wins. `txvValue`.
pub fn txv_value<'a>(lines: &'a [TxvLine], key: &str) -> Option<&'a str> {
    let wanted = key.to_lowercase();
    let mut value = None;
    for line in lines {
        if let TxvLine::Key { key, value: v } = line {
            if key.to_lowercase() == wanted {
                value = Some(v.as_str());
            }
        }
    }
    value
}

/// Community Patch 4's limits on a .TXV: a line of at most 255 characters, a file of at most 64 KB.
pub const TXV_MAX_LINE: usize = 255;
pub const TXV_MAX_BYTES: usize = 65536;

/// A .TXV as the engine reads it (Community Patch 4 2.0.52.4, F1): a file over 64 KB is no record, and a line over
/// 255 characters is left out. `parseTxvAsEngine` of bytes.
pub fn parse_txv_as_engine(input: &[u8]) -> Vec<TxvLine> {
    if input.len() > TXV_MAX_BYTES {
        return Vec::new();
    }
    parse_txv_as_engine_text(&decode_latin1(input))
}

/// `parseTxvAsEngine` of text (its length and the lines' lengths in UTF-16 units, as JavaScript counts them).
pub fn parse_txv_as_engine_text(text: &str) -> Vec<TxvLine> {
    if text.encode_utf16().count() > TXV_MAX_BYTES {
        return Vec::new();
    }
    let kept: Vec<&str> = split_lines(text).into_iter().filter(|l| l.encode_utf16().count() <= TXV_MAX_LINE).collect();
    parse_txv_text(&kept.join("\n"))
}

/// `situation.replace(/^.*\./, "")`: everything up to the last dot of the first line (`.` stops at a line break).
fn extension_of(situation: &str) -> &str {
    let first_line_end = situation.find(['\n', '\r', '\u{2028}', '\u{2029}']).unwrap_or(situation.len());
    match situation[..first_line_end].rfind('.') {
        Some(dot) => &situation[dot + 1..],
        None => situation,
    }
}

/// The bytes of a .TXV. With `situation`, the track's situation file extension, the version 6 keys are checked
/// first: a .SIT or .SI2 track must not carry them, and a .SI3 track must pass `read_txv_v6`. `writeTxv`.
pub fn write_txv(lines: &[TxvLine], situation: Option<&str>) -> Result<Vec<u8>, String> {
    if let Some(situation) = situation {
        let ext = extension_of(situation).to_uppercase();
        if ext == "SI3" {
            read_txv_v6(Some(lines))?;
        } else if ext == "SIT" || ext == "SI2" {
            if let Some(used) = TXV_V6_ONLY_KEYS.iter().find(|k| txv_value(lines, k).is_some()) {
                return Err(format!("TXV: {used} belongs to a .SI3 track (track format version 6), not a .{ext}"));
            }
        } else {
            return Err(format!("TXV: unknown situation file extension .{ext}"));
        }
    }
    let mut out = Vec::new();
    for line in lines {
        let text = match line {
            TxvLine::Key { key, value } => format!("{key}={value}\r\n"),
            TxvLine::Text { text } => format!("{text}\r\n"),
        };
        // Uint8Array.from(text, (c) => c.charCodeAt(0) & 0xff): per code point, its first UTF-16 unit's low byte.
        out.extend(text.chars().map(|c| {
            let mut units = [0u16; 2];
            (c.encode_utf16(&mut units)[0] & 0xff) as u8
        }));
    }
    Ok(out)
}

/// A value for `set_txv_values`: a string, a number (written as JavaScript's `String(n)`), or `Null` to remove.
#[derive(Clone, Debug, PartialEq)]
pub enum TxvSetValue {
    Str(String),
    Num(f64),
    Null,
}

/// An array index key, which a JavaScript object lists first, ascending.
fn array_index(key: &str) -> Option<u32> {
    let n: u32 = key.parse().ok()?;
    (n != u32::MAX && n.to_string() == key).then_some(n)
}

/// Set keys in a .TXV, keeping every other line and the order: a present key keeps its place and spelling and takes
/// the new value; a new key is appended; `Null` removes the key. `values` are the object's entries as given: they are
/// put in a JavaScript object's order first (a repeated key keeps its first place and last value; array index keys
/// come first, ascending). `setTxvValues`.
pub fn set_txv_values(lines: &[TxvLine], values: &[(String, TxvSetValue)]) -> Vec<TxvLine> {
    let mut object: Vec<(String, TxvSetValue)> = Vec::new();
    for (k, v) in values {
        match object.iter_mut().find(|(ok, _)| ok == k) {
            Some(slot) => slot.1 = v.clone(),
            None => object.push((k.clone(), v.clone())),
        }
    }
    let (mut index, rest): (Vec<_>, Vec<_>) = object.into_iter().partition(|(k, _)| array_index(k).is_some());
    index.sort_by_key(|(k, _)| array_index(k));
    // new Map(entries by lower case): a repeated lower-case key keeps its first place and takes the later entry.
    let mut pending: Vec<(String, String, TxvSetValue)> = Vec::new();
    for (k, v) in index.into_iter().chain(rest) {
        let lower = k.to_lowercase();
        match pending.iter_mut().find(|(l, _, _)| *l == lower) {
            Some(slot) => (slot.1, slot.2) = (k, v),
            None => pending.push((lower, k, v)),
        }
    }
    let string = |v: &TxvSetValue| match v {
        TxvSetValue::Str(s) => s.clone(),
        TxvSetValue::Num(n) => js_number_to_string(*n),
        TxvSetValue::Null => "null".into(),
    };
    let mut out = Vec::new();
    let mut done: Vec<String> = Vec::new();
    for line in lines {
        let TxvLine::Key { key, .. } = line else {
            out.push(line.clone());
            continue;
        };
        let lower = key.to_lowercase();
        let Some((_, _, value)) = pending.iter().find(|(l, _, _)| *l == lower) else {
            out.push(line.clone());
            continue;
        };
        if done.contains(&lower) || *value == TxvSetValue::Null {
            continue;
        }
        done.push(lower);
        out.push(TxvLine::Key { key: key.clone(), value: string(value) });
    }
    for (lower, key, value) in &pending {
        if !done.contains(lower) && *value != TxvSetValue::Null {
            out.push(TxvLine::Key { key: key.clone(), value: string(value) });
        }
    }
    out
}

/// The keys Community Patch 4 and Traxx 1.7 give a meaning to. `TxvInfo`; see the TS doc for each field.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TxvInfo {
    pub format_version: Option<f64>,
    pub tool: Option<String>,
    pub tool_version: Option<String>,
    pub built: Option<String>,
    pub legacy_fallback: Option<bool>,
    pub hd_textures: Option<bool>,
    pub fog_volumes: Option<f64>,
    pub vegetation: Option<bool>,
    pub veg_trees: Option<f64>,
    pub veg_clumps: Option<f64>,
    pub terrain_grid: Option<String>,
    pub terrain_heights: Option<String>,
    pub waterfalls: Option<f64>,
    pub race_rules: Option<String>,
    pub ui_small: Option<String>,
    pub ui_large: Option<String>,
    pub logo: Option<String>,
    pub world_cells: Option<f64>,
    pub terrain_height_map: Option<String>,
    pub terrain_height_step: Option<f64>,
    pub terrain_height_base: Option<f64>,
}

/// `readTxvInfo` of parsed lines (`parse_txv` first for bytes).
pub fn read_txv_info(lines: &[TxvLine]) -> TxvInfo {
    let str_ = |k: &str| txv_value(lines, k).map(str::to_string);
    let int = |k: &str| txv_value(lines, k).map(js_parse_int).filter(|n| n.is_finite());
    let bool_ = |k: &str| int(k).map(|n| n != 0.0);
    let non_empty = |k: &str| str_(k).filter(|v| !v.is_empty());
    TxvInfo {
        format_version: int("formatVersion"),
        tool: str_("tool"),
        tool_version: str_("toolVersion"),
        built: str_("built"),
        legacy_fallback: bool_("legacyFallback"),
        hd_textures: bool_("hdTextures"),
        fog_volumes: int("fogVolumes"),
        vegetation: bool_("vegetation"),
        veg_trees: int("vegTrees"),
        veg_clumps: int("vegClumps"),
        terrain_grid: str_("terrainGrid"),
        terrain_heights: str_("terrainHeights"),
        waterfalls: int("waterfalls"),
        race_rules: str_("raceRules").map(|v| v.to_lowercase()).filter(|v| !v.is_empty()),
        ui_small: non_empty("uiSmall"),
        ui_large: non_empty("uiLarge"),
        logo: non_empty("logo"),
        world_cells: int("worldCells"),
        terrain_height_map: str_("terrainHeightMap"),
        terrain_height_step: int("terrainHeightStep"),
        terrain_height_base: int("terrainHeightBase"),
    }
}

/// The track format version 6 keys (section 6).
pub const TXV_V6_KEYS: [&str; 6] = ["formatVersion", "worldCells", "terrainHeightMap", "terrainHeightStep", "terrainHeightBase", "terrainGrid"];
/// The keys only a .SI3 track may use (terrainGrid is Community Patch 4's own, carried by .SI2 tracks too).
pub const TXV_V6_ONLY_KEYS: [&str; 4] = ["worldCells", "terrainHeightMap", "terrainHeightStep", "terrainHeightBase"];
pub const TXV_FORMAT_VERSION_V6: f64 = 6.0;
pub const MTM2_WORLD_CELLS: [u32; 2] = [256, 512];
pub const MTM2_HEIGHT_STEPS: [u32; 8] = [1, 2, 4, 8, 16, 32, 64, 128];

/// The validated version 6 keys of a .SI3 track, defaults filled in. `TxvV6`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TxvV6 {
    pub format_version: f64,
    /// N, cells a side: 256 or 512.
    pub world_cells: u32,
    /// W = 32 N, the world's side in feet.
    pub world_ft: f64,
    /// The heights' entry as written, or `None` for CP4's rules.
    pub terrain_height_map: Option<String>,
    pub terrain_height_step: f64,
    pub terrain_height_base: f64,
    /// classic, spline or fine; `None` when absent.
    pub terrain_grid: Option<String>,
    /// formatVersion above 6, or an unknown terrainGrid.
    pub warnings: Vec<String>,
}

/// `/^[+-]?\d+$/`.
fn is_whole(v: &str) -> bool {
    let digits = v.strip_prefix(['+', '-']).unwrap_or(v);
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

/// Read and check the version 6 keys of a .SI3 track's .TXV (section 6); `None` is a missing file. `readTxvV6`.
pub fn read_txv_v6(lines: Option<&[TxvLine]>) -> Result<TxvV6, String> {
    let Some(lines) = lines else { return Err("TXV: a .SI3 track needs DATA\\<stem>.TXV with formatVersion=6".into()) };
    let n = js_number_to_string;
    let whole = |key: &str| -> Result<Option<f64>, String> {
        match txv_value(lines, key) {
            None => Ok(None),
            Some(v) if is_whole(v) => Ok(Some(js_parse_int(v))),
            Some(v) => Err(format!("TXV: {key}={v} is not a whole number")),
        }
    };
    let mut warnings = Vec::new();
    let Some(format_version) = whole("formatVersion")? else {
        return Err("TXV: formatVersion is missing; a .SI3 track needs formatVersion=6".into());
    };
    if format_version < TXV_FORMAT_VERSION_V6 {
        return Err(format!("TXV: formatVersion={}; a .SI3 track needs formatVersion=6", n(format_version)));
    }
    if format_version > TXV_FORMAT_VERSION_V6 {
        warnings.push(format!("formatVersion={}: this track may need a newer build", n(format_version)));
    }
    let cells = whole("worldCells")?.unwrap_or(256.0);
    if cells != 256.0 && cells != 512.0 {
        return Err(format!("TXV: worldCells={}; allowed: 256 or 512", n(cells)));
    }
    let step = whole("terrainHeightStep")?.unwrap_or(128.0);
    if !MTM2_HEIGHT_STEPS.iter().any(|&s| s as f64 == step) {
        return Err(format!("TXV: terrainHeightStep={}; allowed: 1, 2, 4, 8, 16, 32, 64 or 128", n(step)));
    }
    let base = whole("terrainHeightBase")?.unwrap_or(0.0);
    if !(0.0..=32767.0).contains(&base) {
        return Err(format!("TXV: terrainHeightBase={}; allowed: 0 to 32767", n(base)));
    }
    let mut terrain_grid = None;
    if let Some(raw) = txv_value(lines, "terrainGrid") {
        let g = raw.to_lowercase();
        if matches!(g.as_str(), "classic" | "spline" | "fine") {
            terrain_grid = Some(g);
        } else {
            warnings.push(format!("terrainGrid={raw}: this track may need a newer build (read as classic)"));
        }
    }
    let map = txv_value(lines, "terrainHeightMap");
    if let Some(map) = map {
        let lower = map.to_ascii_lowercase();
        if !(lower.ends_with(".png") || lower.ends_with(".raw")) {
            return Err(format!("TXV: terrainHeightMap={map}; it must name a .PNG or a .RAW"));
        }
    }
    // As in the TS, an empty value never gets here: the extension check above refuses it first.
    if map == Some("") {
        return Err("TXV: terrainHeightMap is empty".into());
    }
    if cells == 512.0 && map.is_none() {
        return Err("TXV: terrainHeightMap is required with worldCells=512".into());
    }
    Ok(TxvV6 {
        format_version,
        world_cells: cells as u32,
        world_ft: cells * 32.0,
        terrain_height_map: map.map(str::to_string),
        terrain_height_step: step,
        terrain_height_base: base,
        terrain_grid,
        warnings,
    })
}

/// True when a .TXV uses a key of section 6 other than formatVersion: such a track must be a .SI3. `txvUsesV6Keys`.
pub fn txv_uses_v6_keys(lines: &[TxvLine]) -> bool {
    TXV_V6_ONLY_KEYS.iter().any(|k| txv_value(lines, k).is_some())
}

/// The track ambience keys (track format version 6, "Ambience").
pub const TXV_AMBIENCE_KEYS: [&str; 8] = ["skyTopColor", "skyBottomColor", "skyHorizon", "skyImage", "fogColor", "fogStartFt", "fogEndFt", "lightTint"];

/// A track's own sky, haze and light in Clear weather. `TxvAmbience`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TxvAmbience {
    pub sky_top: Option<[f64; 3]>,
    pub sky_bottom: Option<[f64; 3]>,
    /// 0.01 to 1.
    pub sky_horizon: f64,
    /// The picture's entry as written (`ART\X.PNG`), or `None`.
    pub sky_image: Option<String>,
    pub fog_color: Option<[f64; 3]>,
    pub fog_start_ft: Option<f64>,
    pub fog_end_ft: Option<f64>,
    /// Scaled to a mean of 1, or `None`.
    pub light_tint: Option<[f64; 3]>,
    /// Whether the track gives a sky of its own (a colour or a picture).
    pub sky: bool,
}

/// Three numbers separated by whitespace or commas, all finite.
fn triple(v: Option<&str>) -> Option<[f64; 3]> {
    let parts: Vec<f64> = v?
        .split(|c: char| c == ',' || crate::text::is_js_whitespace(c))
        .filter(|p| !p.is_empty())
        .map(js_number)
        .collect();
    (parts.len() == 3 && parts.iter().all(|p| p.is_finite())).then(|| [parts[0], parts[1], parts[2]])
}

fn ranged(v: Option<&str>, lo: f64, hi: f64) -> Option<f64> {
    let v = v?;
    if js_trim(v).is_empty() {
        return None;
    }
    let n = js_number(v);
    n.is_finite().then(|| js_min(hi, js_max(lo, n)))
}

/// The ambience keys of a .TXV, or `None` when it has none of them (or no .TXV). `readTxvAmbience`.
pub fn read_txv_ambience(lines: Option<&[TxvLine]>) -> Option<TxvAmbience> {
    let lines = lines?;
    let get = |k: &str| txv_value(lines, k);
    let colour = |k: &str| triple(get(k)).map(|t| t.map(|x| js_min(255.0, js_max(0.0, crate::js::round(x)))));
    let raw_tint = triple(get("lightTint")).map(|t| t.map(|x| js_min(4.0, js_max(0.0, x))));
    let mean = raw_tint.map_or(0.0, |t| (t[0] + t[1] + t[2]) / 3.0);
    let light_tint = raw_tint.filter(|_| mean > 0.0).map(|t| t.map(|x| x / mean));
    let sky_top = colour("skyTopColor");
    let sky_bottom = colour("skyBottomColor");
    let sky_image = get("skyImage").map(|v| js_trim(v).to_string()).filter(|v| !v.is_empty());
    let fog_color = colour("fogColor");
    let sky = sky_top.is_some() || sky_bottom.is_some() || sky_image.is_some();
    if !sky && fog_color.is_none() && light_tint.is_none() {
        return None;
    }
    Some(TxvAmbience {
        sky_top,
        sky_bottom,
        sky_horizon: ranged(get("skyHorizon"), 0.01, 1.0).unwrap_or(0.25),
        sky_image,
        fog_color,
        fog_start_ft: ranged(get("fogStartFt"), 0.0, 1e6),
        fog_end_ft: ranged(get("fogEndFt"), 1.0, 1e6),
        light_tint,
        sky,
    })
}
