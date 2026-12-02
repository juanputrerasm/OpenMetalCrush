//! Ports `src/cpr/track.ts`: CART Precision Racing's track layer, the .TRK road records, the .TTX texture list and
//! the schema naming every slot, wall and texture reference (CPREDIT.EXE's string tables, checked against
//! DATA\LAGUNA.TRK).
//!
//! A CPR track is a fixed 20 point cross section extruded along its records: a Main band each side of a Pit grass
//! median, mirrored about points 9 and 10. Positions are `[x, altitude, along]` in feet.

use crate::js::{parse_float, parse_int, to_int32};
use crate::pod::normalize_pod_path;
use crate::text::{decode_latin1, js_trim};
use serde::Serialize;

pub const CPR_POINT_NAMES: [&str; 20] = [
    "Left unused 1",
    "Left unused 2",
    "Left tree",
    "Left shoulder",
    "Left shoulder/Curb",
    "Curb/Main",
    "Main",
    "Main/Pit curb",
    "Pit curb/Pit grass",
    "Pit grass",
    "Pit grass",
    "Pit grass/Pit curb",
    "Pit curb/Main",
    "Main",
    "Main/Curb",
    "Curb/Right shoulder",
    "Right shoulder",
    "Right tree",
    "Right unused 1",
    "Right unused 2",
];

/// Section slot roles (the per-record `type` array).
pub const CPR_SLOT_OFF_TRACK: i32 = 0;
pub const CPR_SLOT_CURB: i32 = 1;
pub const CPR_SLOT_ROAD: i32 = 2;
pub const CPR_SLOT_NAMES: [&str; 3] = ["Off track", "Curb", "Road"];
/// The mirror axis of the cross section: points 0..9 are the left half.
pub const CPR_CROSS_SECTION_MIDPOINT: usize = 10;
/// Painted surface types (the .TTX's second column).
pub const CPR_SURFACE_TYPES: [&str; 5] = ["Road", "Curb", "Grass", "Dirt", "Rocks"];
pub const CPR_WALL_TYPE_NAMES: [&str; 8] = [
    "None.",
    "Short wall",
    "Tall wall",
    "Short wall with catch fencing",
    "Very tall",
    "Wall-catch-wall",
    "Wall med",
    "Tree",
];
pub const CPR_TEXTURE_INDEX_MASK: i32 = 0x0fff;
pub const CPR_TEXTURE_SLICE_COUNT: i32 = 4;

/// The .TTX index of a packed texture reference (bits 0..11). `cprTextureIndex`.
pub fn cpr_texture_index(value: f64) -> i32 {
    to_int32(value) & CPR_TEXTURE_INDEX_MASK
}

/// Which of the four stacked strips of the RAW (bits 12..13). `cprTextureSlice`.
pub fn cpr_texture_slice(value: f64) -> i32 {
    (to_int32(value) >> 12) & (CPR_TEXTURE_SLICE_COUNT - 1)
}

/// A section U (16.16 over 0..256) as 0..1. `cprTextureU`.
pub fn cpr_texture_u(fixed: f64) -> f64 {
    fixed / 65536.0 / 256.0
}

/// One stacked layer of a wall: one of the four wallTexture parts, or the implied catch fence. `CprWallLayer`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct CprWallLayer {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub part: Option<usize>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub fence: bool,
    /// Height in wall panels.
    pub units: f64,
}

/// The tree wall type: a 60 ft card, never solid.
pub const CPR_TREE_WALL: f64 = 7.0;

const fn part(p: usize, units: f64) -> CprWallLayer {
    CprWallLayer { part: Some(p), fence: false, units }
}
const FENCE: CprWallLayer = CprWallLayer { part: None, fence: true, units: 2.0 };

/// How a wall of each type is stacked; `None` for no wall. `CPR_WALL_LAYERS`.
pub fn cpr_wall_layers(wall_type: f64) -> Option<&'static [CprWallLayer]> {
    const L1: [CprWallLayer; 1] = [part(0, 1.0)];
    const L2: [CprWallLayer; 3] = [part(0, 1.0), part(1, 1.0), part(2, 1.0)];
    const L3: [CprWallLayer; 2] = [part(0, 1.0), FENCE];
    const L4: [CprWallLayer; 4] = [part(0, 1.0), part(1, 1.0), part(2, 1.0), part(3, 1.0)];
    const L5: [CprWallLayer; 3] = [part(0, 1.0), FENCE, part(1, 1.0)];
    const L6: [CprWallLayer; 2] = [part(0, 1.0), part(1, 1.0)];
    const L7: [CprWallLayer; 1] = [part(0, 15.0)];
    if wall_type.fract() != 0.0 {
        return None;
    }
    Some(match wall_type as i64 {
        1 => &L1,
        2 => &L2,
        3 => &L3,
        4 => &L4,
        5 => &L5,
        6 => &L6,
        7 => &L7,
        _ => return None,
    })
}

/// The catch fence texture, in preference order (STARTUP.POD).
pub const CPR_CATCH_FENCE_NAMES: [&str; 2] = ["ART/CATCH3D.RAW", "ART/CATCH.RAW"];

/// One track record. `CprTrackSurface`.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CprTrackSurface {
    pub curve_flag: f64,
    pub anchor: Vec<f64>,
    /// Per section slot role (CPR_SLOT_*).
    pub segment_types: Vec<f64>,
    /// Cross section points [x, altitude, along], feet.
    pub points: Vec<Vec<f64>>,
    /// Per section packed texture reference.
    pub texture_indexes: Vec<f64>,
    /// Per section `index,u1,u2,u3,u4` as written.
    pub texture_coordinates: Vec<Vec<f64>>,
    /// Per point wall type.
    pub wall_types: Vec<f64>,
    /// Per point, four packed texture references, one per wall part.
    pub wall_textures: Vec<Vec<f64>>,
    pub normal: Vec<f64>,
    /// Lateral offset of each point from the centreline, feet.
    pub point_offsets: Vec<f64>,
    pub altitude: f64,
    pub grade: f64,
    pub interpolated_grade: f64,
    pub width: f64,
    pub interpolated_width: f64,
    pub height_offsets: Vec<f64>,
}

/// A .TTX entry: a texture RAW (normalized archive path) and its painted surface type. `CprTtxEntry`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CprTtxEntry {
    pub name: String,
    pub flags: f64,
}

/// A parsed .TRK. `CprTrk`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CprTrk {
    pub track_count: f64,
    pub background: Option<String>,
    pub scale: Option<f64>,
    /// The lap length, feet.
    pub length: Option<f64>,
    pub surfaces: Vec<CprTrackSurface>,
}

fn to_lines(text: &str) -> Vec<String> {
    text.replace("\r\n", "\n")
        .replace('\r', "\n")
        .split('\n')
        .map(|l| js_trim(l).to_string())
        .filter(|l| !l.is_empty())
        .collect()
}

fn int_value(value: Option<&String>, fallback: f64) -> f64 {
    let n = parse_int(js_trim(value.map(String::as_str).unwrap_or("")));
    if n.is_finite() { n } else { fallback }
}

fn float_value(value: Option<&str>, fallback: f64) -> f64 {
    let n = parse_float(js_trim(value.unwrap_or("")));
    if n.is_finite() { n } else { fallback }
}

fn index_of(lines: &[String], value: &str, start: usize) -> Option<usize> {
    (start..lines.len()).find(|&i| lines[i] == value)
}

fn int_list(value: Option<&String>) -> Vec<f64> {
    value.map(String::as_str).unwrap_or("").split(',').map(|p| float_int(p, 0.0)).collect()
}

fn float_int(s: &str, fallback: f64) -> f64 {
    let n = parse_int(js_trim(s));
    if n.is_finite() { n } else { fallback }
}

fn float_list(value: Option<&String>, max: usize) -> Vec<f64> {
    value.map(String::as_str).unwrap_or("").split(',').take(max).map(|p| float_value(Some(p), 0.0)).collect()
}

/// Parse a .TRK (bytes as `TextDecoder("latin1")` reads them). `None` without a track count. `parseCprTrk`.
pub fn parse_cpr_trk(input: &[u8]) -> Option<CprTrk> {
    parse_cpr_trk_text(&decode_latin1(input))
}

/// `parseCprTrk` for text.
pub fn parse_cpr_trk_text(text: &str) -> Option<CprTrk> {
    let lines = to_lines(text);
    let count_label = index_of(&lines, "CRaceTrack.trackCount", 0)?;
    if count_label + 1 >= lines.len() {
        return None;
    }
    let track_count = int_value(lines.get(count_label + 1), 0.0);
    let mut cursor = index_of(&lines, "pointCount", count_label + 2);
    let header_end = cursor.unwrap_or(lines.len());
    let header = |label: &str| {
        index_of(&lines, &format!("CRaceTrack.{label}"), 0).filter(|&at| at + 1 < header_end).map(|at| lines[at + 1].clone())
    };
    let mut surfaces = Vec::new();
    let mut i = 0.0;
    while i < track_count {
        let Some(c) = cursor.filter(|&c| c < lines.len()) else { break };
        let Some((surface, next)) = parse_surface(&lines, c) else { break };
        surfaces.push(surface);
        cursor = Some(next);
        i += 1.0;
    }
    Some(CprTrk {
        track_count,
        background: header("trackBackground"),
        scale: header("scale").map(|v| float_value(Some(&v), 0.0)),
        length: header("length").map(|v| float_value(Some(&v), 0.0)),
        surfaces,
    })
}

/// Parse a .TTX: a count line, then `name,surfaceType` per texture; empty names skipped. `parseCprTtx`.
pub fn parse_cpr_ttx(input: &[u8]) -> Vec<CprTtxEntry> {
    parse_cpr_ttx_text(&decode_latin1(input))
}

/// `parseCprTtx` for text.
pub fn parse_cpr_ttx_text(text: &str) -> Vec<CprTtxEntry> {
    let lines = to_lines(text);
    let count = float_int(lines.first().map(String::as_str).unwrap_or("0"), 0.0);
    let mut out = Vec::new();
    let mut i = 0usize;
    while (i as f64) < count && i + 1 < lines.len() {
        let parts: Vec<&str> = lines[i + 1].split(',').collect();
        let name = normalize_pod_path(parts[0]);
        if !name.is_empty() {
            out.push(CprTtxEntry { name, flags: if parts.len() > 1 { float_int(parts[1], 0.0) } else { 0.0 } });
        }
        i += 1;
    }
    out
}

/// Whether a slot is collapsed to zero width on this record. `isDegenerateSlot`.
pub fn is_degenerate_slot(surface: &CprTrackSurface, lane: usize) -> bool {
    let offsets = &surface.point_offsets;
    if offsets.len() > lane + 1 {
        return offsets[lane] == offsets[lane + 1];
    }
    match (surface.points.get(lane), surface.points.get(lane + 1)) {
        (Some(a), Some(b)) => (0..3).all(|k| a.get(k).copied().unwrap_or(f64::NAN) == b.get(k).copied().unwrap_or(f64::NAN)),
        _ => true,
    }
}

fn section_centre(surface: &CprTrackSurface) -> Option<[f64; 2]> {
    let points = &surface.points;
    let a = points.get(CPR_CROSS_SECTION_MIDPOINT - 1).or(points.first())?;
    let b = points.get(CPR_CROSS_SECTION_MIDPOINT).unwrap_or(a);
    let g = |p: &Vec<f64>, k: usize| p.get(k).copied().unwrap_or(f64::NAN);
    Some([(g(a, 0) + g(b, 0)) / 2.0, (g(a, 2) + g(b, 2)) / 2.0])
}

/// Whether the track is a closed circuit: the gap from its last section to its first is at most 1.5 times its
/// longest segment and runs the track's way. `cprTrackIsClosed`.
pub fn cpr_track_is_closed(surfaces: &[CprTrackSurface]) -> bool {
    let n = surfaces.len();
    if n < 3 {
        return false;
    }
    let Some(c) = surfaces.iter().map(section_centre).collect::<Option<Vec<_>>>() else { return false };
    let mut longest = 0.0;
    for i in 0..n - 1 {
        let l = (c[i + 1][0] - c[i][0]).hypot(c[i + 1][1] - c[i][1]);
        if l > longest {
            longest = l;
        }
    }
    let last = c[n - 1];
    let (gx, gz) = (c[0][0] - last[0], c[0][1] - last[1]);
    let gap = gx.hypot(gz);
    if gap < 1.0 || gap > longest * 1.5 {
        return false;
    }
    let (dx, dz) = (last[0] - c[n - 2][0], last[1] - c[n - 2][1]);
    dx * gx + dz * gz > 0.0
}

/// The [from, to] record pairs whose stretch exists. `cprSegmentPairs`.
pub fn cpr_segment_pairs(surfaces: &[CprTrackSurface]) -> Vec<[usize; 2]> {
    let n = surfaces.len();
    let mut pairs: Vec<[usize; 2]> = (0..n.saturating_sub(1)).map(|i| [i, i + 1]).collect();
    if cpr_track_is_closed(surfaces) {
        pairs.push([n - 1, 0]);
    }
    pairs
}

/// The slots drawn, between the outermost wall each side; inclusive, empty when `first > last`.
/// `cprVisibleSlots`.
pub fn cpr_visible_slots(surface: &CprTrackSurface) -> (i64, i64) {
    let count = surface.points.len();
    let wall = |p: usize| cpr_wall_layers(surface.wall_types.get(p).copied().unwrap_or(0.0)).is_some();
    let mut first = 0i64;
    let mut last = count as i64 - 2;
    for p in 0..CPR_CROSS_SECTION_MIDPOINT.min(count) {
        if wall(p) {
            first = p as i64;
            break;
        }
    }
    for p in (CPR_CROSS_SECTION_MIDPOINT..count).rev() {
        if wall(p) {
            last = p as i64 - 1;
            break;
        }
    }
    (first, last)
}

/// What each of a CPR track's five courses is for. `CPR_COURSE_PURPOSES`: (name, detail, lap).
pub const CPR_COURSE_PURPOSES: [(&str, &str, bool); 5] = [
    ("AI line 1", "racing line, full lap", true),
    ("AI line 2", "racing line, full lap", true),
    ("AI line 3", "racing line, full lap", true),
    ("Pit road", "full lap through pit entry and exit, right of pit row", true),
    ("Pit row", "pit stalls only, not a lap, left of pit row", false),
];

pub const CPR_CHECKPOINT_ROLES: [&str; 4] = ["pitEntry", "pitSpeedLimit", "pitSpeedLimitEnd", "startFinish"];

/// The role of a checkpoint from its place in the file. `cprCheckpointRole`.
pub fn cpr_checkpoint_role(sequence: usize, count: usize) -> &'static str {
    if count < CPR_CHECKPOINT_ROLES.len() {
        return "gate";
    }
    CPR_CHECKPOINT_ROLES.get(sequence).copied().unwrap_or("gate")
}

/// Whether a role is one of the three pit gates. `isCprPitCheckpoint`.
pub fn is_cpr_pit_checkpoint(role: Option<&str>) -> bool {
    matches!(role, Some("pitEntry" | "pitSpeedLimit" | "pitSpeedLimitEnd"))
}

fn parse_surface(lines: &[String], cursor: usize) -> Option<(CprTrackSurface, usize)> {
    if cursor + 8 >= lines.len() || lines[cursor] != "pointCount" {
        return None;
    }
    let after = |index: usize, label: &str, fallback: f64| {
        if lines.get(index).map(String::as_str) == Some(label) { int_value(lines.get(index + 1), fallback) } else { fallback }
    };
    let after_float = |index: usize, label: &str, fallback: f64| {
        if lines.get(index).map(String::as_str) == Some(label) {
            float_value(lines.get(index + 1).map(String::as_str), fallback)
        } else {
            fallback
        }
    };
    let point_count = int_value(lines.get(cursor + 1), -1.0);
    let segment_count = after(cursor + 2, "segmentCount", -1.0);
    let curve_flag = after(cursor + 4, "curveFlag", 0.0);
    if point_count <= 0.0 || segment_count <= 0.0 {
        return None;
    }
    let (pc, sc) = (point_count as usize, segment_count as usize);
    let is = |i: usize, label: &str| lines.get(i).map(String::as_str) == Some(label);
    let mut s = CprTrackSurface { curve_flag, anchor: float_list(lines.get(cursor + 7), 3), normal: vec![0.0; 3], ..Default::default() };
    let mut index = cursor + 8;
    if !is(index, "type") {
        return None;
    }
    s.segment_types = (0..sc).map(|i| int_value(lines.get(index + 1 + i), 0.0)).collect();
    index += 1 + sc;
    if !is(index, "plist") {
        return None;
    }
    s.points = (0..pc).map(|i| float_list(lines.get(index + 1 + i), 3)).collect();
    index += 1 + pc;
    if !is(index, "!texture") {
        return None;
    }
    for i in 0..sc {
        let values = int_list(lines.get(index + 1 + i));
        s.texture_indexes.push(values.first().copied().unwrap_or(0.0));
        s.texture_coordinates.push(values);
    }
    index += 1 + sc;
    if !is(index, "wallType") {
        return None;
    }
    s.wall_types = (0..pc).map(|i| int_value(lines.get(index + 1 + i), 0.0)).collect();
    // CART.EXE 0x4473b0 keeps only a tree on the two tree points (2 and pointCount - 3).
    for tree in [2i64, pc as i64 - 3] {
        if tree >= 0 && (tree as usize) < s.wall_types.len() && s.wall_types[tree as usize] != CPR_TREE_WALL {
            s.wall_types[tree as usize] = 0.0;
        }
    }
    index += 1 + pc;
    if !is(index, "wallTexture") {
        return None;
    }
    s.wall_textures = (0..pc).map(|i| int_list(lines.get(index + 1 + i))).collect();
    index += 1 + pc;
    if !is(index, "h") {
        return None;
    }
    s.normal = float_list(lines.get(index + 1), 3);
    index += 2;
    if !is(index, "pointOffset") {
        return None;
    }
    s.point_offsets = (0..pc).map(|i| float_value(lines.get(index + 1 + i).map(String::as_str), 0.0)).collect();
    index += 1 + pc;
    if !is(index, "!altitude") {
        return None;
    }
    s.altitude = float_value(lines.get(index + 1).map(String::as_str), 0.0);
    s.grade = after_float(index + 2, "grade", 0.0);
    s.interpolated_grade = after_float(index + 4, "%interpGrade", 0.0);
    let widths = float_list(lines.get(index + 7), 2);
    s.width = widths.first().copied().unwrap_or(0.0);
    s.interpolated_width = widths.get(1).copied().unwrap_or(s.width);
    index += 8;
    if !is(index, "^heightOffset") {
        return None;
    }
    s.height_offsets = (0..pc).map(|i| float_value(lines.get(index + 1 + i).map(String::as_str), 0.0)).collect();
    Some((s, index + 1 + pc))
}
