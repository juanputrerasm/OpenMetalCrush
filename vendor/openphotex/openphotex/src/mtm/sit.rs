//! Ports `src/mtm/sit.ts`: the MTM-family scene script (`.SIT`, `.SI2`, `.SI3`) and its level file (`.LVL`).
//!
//! Monster Truck Madness 1 and 2, and CART Precision Racing, which forked the format. A `.SIT` is label/value text.
//! Its line 0 names the `.LVL`; after that come the header labels, then sections: `*** Ramps ***`, `*** Boxes ***`,
//! `*** Top Crush ***`, `*** Course ***` (with the MTM2 extended courses), `*** Stadium ***`, `*** Backdrop ***`,
//! and the vehicles. A `.LVL` is positional: terrain, colour grid, palette, texture list, sky, music, lighting.
//! Neither carries a version field or names its game; see `detect_sit_origin`.
//!
//! This is the reading half: it returns what the files say, and resolving names against an archive is the caller's.
//! Positions are converted as the engine stores them (see `sit_world_triplet`): editor space, 2 units per foot
//! horizontally and the 2 ft legacy height step vertically.
//!
//! The JavaScript number parsers the TypeScript leans on (`parseInt`, `parseFloat`, `Number()`, `String(n)`,
//! `toFixed`) are reproduced at the end of this file and shared with the other level modules.

use crate::pod::normalize_pod_path;
use crate::terrain::height::LEGACY_ALTITUDE_DIVISOR;
use crate::text::{decode_latin1, is_js_whitespace, js_trim};
use serde::Serialize;

/// Which game a SIT came from. `SitOrigin`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum SitOrigin {
    #[serde(rename = "MTM1")]
    Mtm1,
    #[serde(rename = "MTM2")]
    Mtm2,
    #[serde(rename = "CPR")]
    Cpr,
}

/// Top-crush part role.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CrushRole {
    Body,
    Cab,
}

/// A placement. `type` is the box type (99 for a ramp, 98 for a top-crush part). `SitBox`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SitBox {
    pub position: [f64; 3],
    pub theta: f64,
    pub phi: f64,
    pub psi: f64,
    pub length: f64,
    pub width: f64,
    pub height: f64,
    pub model_name: String,
    pub mass: f64,
    #[serde(rename = "type")]
    pub box_type: f64,
    pub flags: f64,
    /// Pass order among the checkpoints (type 6) of the Boxes section; -1 otherwise.
    pub checkpoint_sequence: f64,
    /// Velocity in ft/s as written, when the record carries one.
    pub bvel: Option<[f64; 3]>,
    /// The record's `p,q,r` line as written, when it has one.
    pub rates: Option<[f64; 3]>,
    /// The game loader's view (MONSTER.EXE 0x5495e0): feet, negative x and z wrapped by +8192 (+W in a version 6 world).
    pub position_ft: Option<[f64; 3]>,
    /// Full length, width and height in feet as written, unrounded (a model's extents replace them in game).
    pub size_ft: Option<[f64; 3]>,
    /// The box's `priority` line: drawn only when this is at most the MONSTER.INI detailLevel. Absent means 0.
    pub priority: Option<f64>,
    /// The two names under "@sound effect entries": the hit sound and the looping one. `None` for NULL.WAV. The outer
    /// `Option` is the TS field's presence (absent and null serialize alike).
    pub hit_sound: Option<Option<String>>,
    pub loop_sound: Option<Option<String>>,
    /// Community Patch 3 `BOX_LIGHT` (type 12): the `L` block, or its defaults. Absent on every other box.
    pub light: Option<SitLight>,
    /// The `L` block's data line as written, field by field, on any box that carries one.
    pub light_fields: Option<Vec<f64>>,
    /// Community Patch 4 `BOX_FOG` (type 14): the `F` block read as the engine reads it, or its defaults.
    pub fog: Option<SitFog>,
    /// The `F` block's data line as written, field by field, on any box that carries one.
    pub fog_fields: Option<Vec<f64>>,
    /// A modern ramp's `M` block (Community Patch 4, "Mramp front,centre,rear" right after `p,q,r`): the launch values
    /// in percent, as the engine reads them. Absent on a ramp without the block.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub modern_ramp: Option<[f64; 3]>,
    /// Top-crush parts: which record they came from, and which part they are.
    pub crush_group: Option<f64>,
    pub crush_role: Option<CrushRole>,
}

/// A Community Patch 3 track light (box type 12). `SitLight`; see the TS doc for each field.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SitLight {
    pub rad: f64,
    pub hgt: f64,
    pub color: [f64; 3],
    pub glow: f64,
    pub glow_rad: f64,
    pub cone_len: f64,
    pub cone_rim: f64,
    pub cone_base: f64,
    pub bright: f64,
    pub aim_off: f64,
    pub all_wx: f64,
}

/// The box types Community Patch 3 added: a static light, and a mover with no train sound, horn or light.
pub const BOX_LIGHT: f64 = 12.0;
pub const BOX_MOVING: f64 = 13.0;

const LIGHT_DEFAULTS: [f64; 13] = [64.0, 8.0, 1.0, 1.0, 1.0, 0.0, 6.0, 125.0, 10.0, 3.5, 1.0, 0.0, 0.0];

/// The `L` block's header line as hotfix 4 and Traxx 1.8 write it (13 fields), and the 12-field one before.
pub const SIT_LIGHT_HEADER: &str = "Llight rad,hgt,r,g,b,glow,glowRad,coneLen,coneRim,coneBase,bright,aimOff,allWx";
pub const SIT_LIGHT_HEADER_12: &str = "Llight rad,hgt,r,g,b,glow,glowRad,coneLen,coneRim,coneBase,bright,aimOff";

/// The `L` block's data line, read as the engine reads it: tolerantly, missing trailing fields keeping their defaults
/// and surplus ones ignored; `bright` snapped to 0.25 steps within 0.25..3.75 and `rad` clamped to 4095.
/// `parseSitLight`.
pub fn parse_sit_light(line: Option<&str>) -> SitLight {
    let mut values = LIGHT_DEFAULTS;
    if let Some(line) = line.filter(|l| !l.is_empty()) {
        for (i, part) in line.split(',').take(values.len()).enumerate() {
            let v = js_parse_float(part);
            if v.is_finite() {
                values[i] = v;
            }
        }
    }
    let [rad, hgt, r, g, b, glow, glow_rad, cone_len, cone_rim, cone_base, bright, aim_off, all_wx] = values;
    SitLight {
        rad: js_min(4095.0, js_max(0.0, rad)),
        hgt,
        color: [r, g, b],
        glow: glow.trunc(),
        glow_rad,
        cone_len,
        cone_rim,
        cone_base,
        bright: js_min(3.75, js_max(0.25, crate::js::round(bright * 4.0) / 4.0)),
        aim_off,
        all_wx: all_wx.trunc(),
    }
}

/// A Community Patch 4 fog volume (box type 14, never drawn as an object). `SitFog`; see the TS doc for each field.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SitFog {
    pub w: f64,
    pub l: f64,
    pub h: f64,
    pub base: f64,
    pub vis: f64,
    pub color: [f64; 3],
    pub half: f64,
    pub edge: f64,
    pub top: f64,
    pub max_op: f64,
    pub wmask: f64,
    pub round: f64,
    pub wisp: f64,
    pub wsize: f64,
    pub wspd: f64,
    pub bot: f64,
}

pub const BOX_FOG: f64 = 14.0;

/// The F block's header line, exactly as Traxx writes it (the engine reads it with an 80-character fgets).
pub const SIT_FOG_HEADER: &str = "Ffog w,l,h,base,vis,r,g,b,half,edge,top,maxOp,wmask,round,wisp,wsize,wspd,bot";

/// The engine's defaults for a missing field (Traxx FOGDEF_*); a new Traxx object differs only in round 1, wisp 0.5.
const FOG_DEFAULTS: [f64; 18] =
    [0.0, 0.0, 0.0, 0.0, 300.0, 0.75, 0.78, 0.82, 8.0, 20.0, 5.0, 1.0, 511.0, 0.0, 0.0, 40.0, 3.0, 0.0];
const FOG_RANGES: [Option<(f64, f64)>; 18] = [
    Some((0.0, 100000.0)),
    Some((0.0, 100000.0)),
    Some((0.0, 100000.0)),
    Some((-10000.0, 10000.0)),
    Some((1.0, 100000.0)),
    Some((0.0, 1.0)),
    Some((0.0, 1.0)),
    Some((0.0, 1.0)),
    Some((0.0, 100000.0)),
    Some((0.0, 100000.0)),
    Some((0.0, 100000.0)),
    Some((0.0, 1.0)),
    None,
    Some((0.0, 1.0)),
    Some((0.0, 1.0)),
    Some((1.0, 100000.0)),
    Some((0.0, 100000.0)),
    None,
];

/// The `F` block's data line, read tolerantly (missing trailing fields keep their defaults) and clamped as Traxx's
/// ClampFog. `parseSitFog`.
pub fn parse_sit_fog(line: Option<&str>) -> SitFog {
    let mut values = FOG_DEFAULTS;
    if let Some(line) = line.filter(|l| !l.is_empty()) {
        for (i, part) in line.split(',').take(values.len()).enumerate() {
            let v = if i == 12 { js_parse_int(part) } else { js_parse_float(part) };
            if v.is_finite() {
                values[i] = v;
            }
        }
    }
    for (v, r) in values.iter_mut().zip(FOG_RANGES) {
        if let Some((lo, hi)) = r {
            *v = if v.is_nan() || *v < lo {
                lo
            } else if *v > hi {
                hi
            } else {
                *v
            };
        }
    }
    let [w, l, h, base, vis, r, g, b, half, edge, top, max_op, wmask, round, wisp, wsize, wspd, bot] = values;
    SitFog { w, l, h, base, vis, color: [r, g, b], half, edge, top, max_op, wmask, round, wisp, wsize, wspd, bot }
}

/// The F block's data line as Traxx writes it: C's %f for every field but wmask (%d). `formatSitFogLine`.
pub fn format_sit_fog_line(fog: &SitFog) -> String {
    let f = |v: f64| js_to_fixed(crate::js::fround(v), 6);
    let head = [fog.w, fog.l, fog.h, fog.base, fog.vis, fog.color[0], fog.color[1], fog.color[2], fog.half, fog.edge, fog.top, fog.max_op];
    let tail = [fog.round, fog.wisp, fog.wsize, fog.wspd, fog.bot];
    let join = |v: &[f64]| v.iter().map(|&x| f(x)).collect::<Vec<_>>().join(",");
    format!("{},{},{}", join(&head), js_number_to_string(fog.wmask.trunc()), join(&tail))
}

/// A course segment. `SitCourseSegment`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SitCourseSegment {
    /// Editor space, as `sit_world_triplet` gives (2 units per foot horizontally, 2 ft height steps).
    pub start: [f64; 3],
    pub end: [f64; 3],
    pub speed_limit: f64,
    /// As stored; the parser's historical default when the `&` line is absent is 64.
    pub track_width: f64,
    /// The game loader's view (MONSTER.EXE 0x4e0970): feet, negative x and z wrapped by +8192 (+W in a v6 world).
    pub start_ft: [f64; 3],
    pub end_ft: [f64; 3],
    /// 1 in every stock SIT: the file holds straights only; the game builds the arcs between them.
    pub ctype: f64,
    pub cspeed_type: f64,
    pub cdec_point: f64,
    pub cspeed: f64,
    pub last_entry: f64,
    /// cTrackWidth in feet; the game defaults it to 32 when the `&` line is absent.
    pub track_width_ft: f64,
}

/// A course. `SitCourse`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SitCourse {
    pub segments: Vec<SitCourseSegment>,
    /// course_direction from the `c1Count,course_direction` line.
    pub direction: f64,
    /// Extended courses: which of the four `[Course N]` slots (0..3) this one is.
    pub slot: Option<f64>,
}

/// A vehicle record. `SitTruck`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SitTruck {
    pub position: [f64; 3],
    pub theta: f64,
    pub phi: f64,
    pub psi: f64,
    pub name: String,
    /// The "Your Truck (Not used anymore)" slot: a saved player slot, not a grid vehicle.
    pub player_slot: Option<bool>,
    /// The game loader's view of ipos: feet, negative x and z wrapped by +8192 (+W in a v6 world).
    pub position_ft: Option<[f64; 3]>,
    /// `!ap.courseToFollow`: the course this vehicle drives, 0 the primary and 1..4 the extended ones.
    pub course_to_follow: Option<f64>,
    /// The record's motion and race state (MONSTER.EXE 0x4c0360); `None` where the record has no `bvel` line.
    pub state: Option<SitTruckState>,
}

/// A SIT truck record's live lines (0x4c0360). `SitTruckState`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SitTruckState {
    pub bvel: [f64; 3],
    pub rates: [f64; 3],
    pub front_axle: [f64; 2],
    pub rear_axle: [f64; 2],
    pub front_on_ground: [f64; 2],
    pub rear_on_ground: [f64; 2],
    pub gear: f64,
    pub autopilot: f64,
    pub cnumber: f64,
    pub ap_control: [f64; 3],
    /// `None` when the record has no `@damageCode` line (a level's own SIT).
    pub damage_code: Option<f64>,
    pub heli: [f64; 4],
    pub heli_pos: [f64; 3],
    pub segments: f64,
    pub laps: f64,
    pub staged: f64,
    pub bonus_laps: f64,
    pub finished: f64,
    pub next_checkpoint: f64,
    pub total_race_time: f64,
    pub fastest_lap: f64,
    pub drag_timer: f64,
    /// 20 laps' times and each lap's 20 checkpoint times, as many as the record has.
    pub lap_times: Vec<f64>,
    pub checkpoint_times: Vec<Vec<f64>>,
}

/// The arena. `SitArena`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SitArena {
    pub model_name: String,
    pub x: f64,
    pub y: f64,
    pub sx: f64,
    pub sy: f64,
    /// The MTM2 `!stadiumFlag,x,z,sx,sz` form; false for the older `stadiumFlag,stadiumModelName`.
    pub placed: bool,
}

/// A top-crush car as MONSTER.EXE reads it (`0x551660`). `SitTopCrush`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SitTopCrush {
    pub position_ft: [f64; 3],
    pub position2_ft: [f64; 3],
    pub theta: f64,
    pub phi: f64,
    pub psi: f64,
    /// The model form: body and cab model names (normalized), else empty.
    pub model_name: String,
    pub cab_model_name: String,
    /// The size form: full `length, width, height` of the body and the cab (feet), else `None`.
    pub size_ft: Option<[f64; 3]>,
    pub size2_ft: Option<[f64; 3]>,
    pub mass: f64,
    pub bvel: [f64; 3],
    /// p, q, r.
    pub rates: [f64; 3],
}

/// `*** Cylinders ***`: the declared count and the section's lines as written.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SitCylinders {
    pub count: f64,
    pub lines: Vec<String>,
}

/// A parsed `.SIT`. `MtmSit`; see the TS doc for each field.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MtmSit {
    pub origin: SitOrigin,
    /// Line 0: the level file, normalized.
    pub lvl_name: String,
    pub line_count: usize,
    pub track_name: Option<String>,
    /// The `Track Fly-By .AVI file` line as written.
    pub fly_by: Option<String>,
    /// The engine's hidden hard-track switch: the Fly-By line reads `Sonic` (MONSTER.EXE 0x551f90).
    pub sonic_track: bool,
    /// `$racetime, raceStartTime, dragDebugTimer`.
    pub race_times: Option<[f64; 3]>,
    pub locale_name: Option<String>,
    pub logo_bmp: Option<String>,
    pub map_bmp: Option<String>,
    pub description_txt: Option<String>,
    pub announcer_wav: Option<String>,
    /// A drag strip's par time in seconds (MTM1 reads the fly-by line of a type 1 track as a number).
    pub drag_par_time: Option<f64>,
    /// "Track Race Type" as stored; see `sit_track_type_name`.
    pub track_type_code: Option<f64>,
    /// MTM1 and CPR: the CD audio track.
    pub redbook_track: Option<f64>,
    /// MTM2 only.
    pub ambient_sound: Option<f64>,
    /// MTM2 only: the track length, ft.
    pub track_length: Option<f64>,
    pub weather_mask: Option<f64>,
    /// Ramps, then boxes, then top-crush parts (body, cab) in file order.
    pub boxes: Vec<SitBox>,
    pub primary_course: Option<SitCourse>,
    pub extended_courses: Vec<SitCourse>,
    /// `*** Top Crush ***`: the cars as the engine reads them (the parts are also in `boxes`).
    pub top_crush: Vec<SitTopCrush>,
    pub arena: Option<SitArena>,
    /// `None` when the file has no *** Backdrop *** section.
    pub backdrop_model_names: Option<Vec<String>>,
    pub trucks: Vec<SitTruck>,
    pub cylinders: Option<SitCylinders>,
    /// The "Track Longtitude, Latitude" value as written.
    pub longitude_latitude: Option<String>,
    pub view_state: Option<String>,
    pub control_flags: Option<String>,
    pub stage_flags: Option<String>,
    /// `backdropType` from the `backdropType,backdropCount` line.
    pub backdrop_type: Option<f64>,
    /// What does not add up, such as a section declaring more records than it holds.
    pub warnings: Vec<String>,
}

/*
  Which game a SIT came from: told apart by record schema markers (see the TS file). MTM1 is the residual. The .SI2
  and .SI3 extensions settle MTM2 on their own.
*/
const CPR_SIT_MARKERS: [&str; 3] = ["^currentPitStop", "@ap.guy2follow,ap.lineOffset,ap.place,ap.pit", "*** VARLOW ***"];
const MTM2_SIT_MARKERS: [&str; 2] = ["!ambient sound,track length,weather mask", "!stadiumFlag,x,z,sx,sz,stadiumModelName"];

/// `/\.SI[23]$/i`-style test: `name` ends with `suffix`, ASCII case-insensitive.
fn ends_with_ci(name: &str, suffix: &str) -> bool {
    name.len() >= suffix.len()
        && name.is_char_boundary(name.len() - suffix.len())
        && name[name.len() - suffix.len()..].eq_ignore_ascii_case(suffix)
}

/// `detectSitOrigin`.
pub fn detect_sit_origin<S: AsRef<str>>(lines: &[S], sit_title: &str) -> SitOrigin {
    if ends_with_ci(sit_title, ".SI2") || ends_with_ci(sit_title, ".SI3") {
        return SitOrigin::Mtm2;
    }
    let set: std::collections::HashSet<&str> = lines.iter().map(|l| js_trim(l.as_ref())).collect();
    if CPR_SIT_MARKERS.iter().any(|m| set.contains(m)) {
        return SitOrigin::Cpr;
    }
    if MTM2_SIT_MARKERS.iter().any(|m| set.contains(m)) {
        return SitOrigin::Mtm2;
    }
    SitOrigin::Mtm1
}

/// "Track Race Type" by name: MTM 0 free roam .. 4 rumble, CPR 4 road .. 7 street. `sitTrackTypeName`.
pub fn sit_track_type_name(code: f64, origin: SitOrigin) -> &'static str {
    // A Record lookup by number: only the whole codes listed have a name.
    let whole = if code.fract() == 0.0 { Some(code as i64) } else { None };
    match (origin == SitOrigin::Cpr, whole) {
        (true, Some(4)) => "ROAD",
        (true, Some(5)) => "SPEEDWAY",
        (true, Some(6)) => "SHORT OVAL",
        (true, Some(7)) => "STREET",
        (false, Some(0)) => "FREE ROAM",
        (false, Some(1)) => "DRAG",
        (false, Some(2)) => "CIRCUIT",
        (false, Some(3)) => "RALLY",
        (false, Some(4)) => "RUMBLE",
        _ => "UNKNOWN",
    }
}

/// The triplet as the game's course loader keeps it (MONSTER.EXE 0x4e0970): feet, with a negative x or z wrapped
/// by `world_ft` (8192 ft, or W = 32 N in a track format version 6 world) and y untouched. `sitFeetTriplet`.
pub fn sit_feet_triplet(value: &str, world_ft: f64) -> [f64; 3] {
    let parts: Vec<&str> = value.split(',').collect();
    if parts.len() < 3 {
        return [0.0, 0.0, 0.0];
    }
    let num = |v: &str| {
        let n = js_parse_float(js_trim(v));
        if n.is_finite() { n } else { 0.0 }
    };
    let mut x = num(parts[0]);
    let y = num(parts[1]);
    let mut z = num(parts[2]);
    if x < 0.0 {
        x += world_ft;
    }
    if z < 0.0 {
        z += world_ft;
    }
    [x, y, z]
}

/// Editor space: 2 units per foot horizontally (negatives wrapped into 16384), feet / 2 vertically. `sitWorldTriplet`.
pub fn sit_world_triplet(value: &str) -> [f64; 3] {
    let parts: Vec<&str> = value.split(',').collect();
    if parts.len() < 3 {
        return [0.0, 0.0, 0.0];
    }
    let mut x = 2.0 * js_parse_float(js_trim(parts[0]));
    let mut y = 2.0 * js_parse_float(js_trim(parts[2]));
    let z = js_parse_float(js_trim(parts[1])) / LEGACY_ALTITUDE_DIVISOR;
    if !x.is_finite() {
        x = 0.0;
    }
    if !y.is_finite() {
        y = 0.0;
    }
    if x < 0.0 {
        x += 16384.0;
    }
    if y < 0.0 {
        y += 16384.0;
    }
    [x, y, if z.is_finite() { z } else { 0.0 }]
}

/// Parse a `.SIT` (MTM1, MTM2 or CPR). `sit_title` lets the `.SI2` or `.SI3` extension settle the origin. `world_ft`
/// is the world the loader's feet (`position_ft`, `start_ft`, `end_ft`) wrap a negative x or z into: 8192, or
/// 32 * worldCells for a `.SI3` track. `parseMtmSit` with `{ worldFt }`.
pub fn parse_mtm_sit(input: &[u8], sit_title: &str, world_ft: f64) -> MtmSit {
    parse_mtm_sit_text(&decode_latin1(input), sit_title, world_ft)
}

/// `parse_mtm_sit` for text already decoded.
pub fn parse_mtm_sit_text(text: &str, sit_title: &str, world_ft: f64) -> MtmSit {
    let lines = to_lines(text);
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let lines = &lines[..];
    let origin = detect_sit_origin(lines, sit_title);
    let value_after = |label: &str| -> Option<&str> {
        let at = index_of_line(lines, label)?;
        lines.get(at + 1).copied()
    };
    let trimmed = |label: &str| value_after(label).map(|v| js_trim(v).to_string());
    let non_empty = |label: &str| trimmed(label).filter(|v| !v.is_empty());

    let fly_by = trimmed("Track Fly-By .AVI file");
    let mut sit = MtmSit {
        origin,
        lvl_name: normalize_pod_path(lines[0]),
        line_count: lines.len(),
        track_name: trimmed("!Race Track Name"),
        sonic_track: fly_by.as_deref() == Some("Sonic"),
        fly_by,
        race_times: {
            let at = lines.iter().position(|l| js_trim(l).starts_with("$racetime"));
            at.and_then(|at| lines.get(at + 1)).map(|l| parse_float_triplet(l))
        },
        locale_name: trimmed("Race Track Locale"),
        logo_bmp: non_empty("Track Logo .BMP file"),
        map_bmp: non_empty("Track Map .BMP file"),
        description_txt: non_empty("Track Description .TXT file"),
        announcer_wav: non_empty("Track Announcer .WAV file"),
        drag_par_time: None,
        track_type_code: None,
        redbook_track: None,
        ambient_sound: None,
        track_length: None,
        weather_mask: None,
        boxes: Vec::new(),
        primary_course: None,
        extended_courses: Vec::new(),
        top_crush: Vec::new(),
        arena: parse_arena(lines),
        backdrop_model_names: parse_backdrop(lines),
        trucks: parse_trucks(lines, world_ft),
        cylinders: parse_cylinders(lines),
        longitude_latitude: trimmed("Track Longtitude, Latitude"),
        view_state: trimmed("viewmode,spotd,spotp,spoth,zoom"),
        control_flags: trimmed("controlflag, autoShift, autoStage, bothStaged, bothStagedPrev"),
        stage_flags: trimmed("stageComFlag, bonusLapFlag"),
        backdrop_type: index_of_line(lines, "*** Backdrop ***")
            .and_then(|at| lines.get(at + 2))
            .map(|l| parse_leading_int(Some(l))),
        warnings: Vec::new(),
    };
    if let Some(track_type) = value_after("Track Race Type") {
        sit.track_type_code = Some(parse_leading_int(Some(track_type)));
    }
    if sit.track_type_code == Some(1.0) {
        if let Some(fly_by) = sit.fly_by.as_deref().filter(|f| is_plain_decimal(f)) {
            sit.drag_par_time = Some(js_number(fly_by));
        }
    }
    // @Redbook Audio Track: the CD audio track (MTM1 and CPR, which have no ambient-sound field).
    if let Some(redbook) = value_after("@Redbook Audio Track") {
        sit.redbook_track = Some(parse_leading_int(Some(redbook)));
    }
    if let Some(ambient) = value_after("!ambient sound,track length,weather mask") {
        let parts: Vec<&str> = ambient.split(',').collect();
        if parts.len() >= 3 {
            sit.ambient_sound = Some(parse_leading_int(Some(parts[0])));
            let length = js_parse_float(parts[1]);
            sit.track_length = length.is_finite().then_some(length);
            sit.weather_mask = Some(parse_leading_int(Some(parts[2])));
        }
    }

    parse_box_section(lines, "*** Ramps ***", &mut sit.boxes, true, &mut sit.warnings, world_ft);
    parse_box_section(lines, "*** Boxes ***", &mut sit.boxes, false, &mut sit.warnings, world_ft);
    parse_top_crush_section(lines, &mut sit.boxes, &mut sit.top_crush, world_ft);
    parse_courses(lines, &mut sit, world_ft);
    sit
}

/// `/^\d+(\.\d+)?$/`.
fn is_plain_decimal(s: &str) -> bool {
    let (int, frac) = match s.split_once('.') {
        Some((a, b)) => (a, Some(b)),
        None => (s, None),
    };
    let digits = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
    digits(int) && frac.map_or(true, digits)
}

/// `/^\*\*\* \S/`.
fn is_section_header(line: &str) -> bool {
    line.strip_prefix("*** ").and_then(|r| r.chars().next()).is_some_and(|c| !is_js_whitespace(c))
}

/*
  The records are read up to the next "*** Name ***" header only. The engine and Traxx read as many records as the
  count line declares, so a file declaring more than it holds sends them into the next section. Such a file is
  reported, and only the records that are there are read.
*/
fn parse_box_section(lines: &[&str], header: &str, boxes: &mut Vec<SitBox>, is_ramp: bool, warnings: &mut Vec<String>, world_ft: f64) {
    let Some(section) = index_of_line(lines, header) else { return };
    if section + 1 >= lines.len() {
        return;
    }
    let count = parse_leading_int(Some(lines[section + 1]));
    let mut section_end = section + 2;
    while section_end < lines.len() && !is_section_header(lines[section_end]) {
        section_end += 1;
    }
    let present = (section + 2..section_end).filter(|&i| lines[i].starts_with("********")).count() as f64;
    if present != count {
        let (kind, real) = if is_ramp { ("Ramp", "ramp") } else { ("Box", "object") };
        warnings.push(format!(
            "{kind} count {} and real {real} count {} doesn't match",
            js_number_to_string(count),
            js_number_to_string(present)
        ));
    }
    let mut cursor = section + 2;
    let mut checkpoint_sequence = 0.0;
    let mut i = 0.0;
    while i < js_min(count, present) {
        let Some(at) = next_block_start(lines, cursor) else { return };
        cursor = at;
        let mut b = parse_box_block(lines, cursor, is_ramp, world_ft);
        if !is_ramp && b.box_type == 6.0 {
            b.checkpoint_sequence = checkpoint_sequence;
            checkpoint_sequence += 1.0;
        }
        boxes.push(b);
        cursor += 1;
        i += 1.0;
    }
}

fn parse_box_block(lines: &[&str], block_start: usize, is_ramp: bool, world_ft: f64) -> SitBox {
    // BOXTYPE_RAMP is 99 (Include/TrackPODBox.h:37). 8 is TYPE_NO_COLLIDE_FACING, the billboard.
    let mut b = SitBox {
        position: [0.0; 3],
        theta: 0.0,
        phi: 0.0,
        psi: 0.0,
        length: 64.0,
        width: 64.0,
        height: 64.0,
        model_name: String::new(),
        mass: 0.0,
        box_type: if is_ramp { 99.0 } else { 0.0 },
        flags: 0.0,
        checkpoint_sequence: -1.0,
        bvel: None,
        rates: None,
        position_ft: None,
        size_ft: None,
        priority: None,
        hit_sound: None,
        loop_sound: None,
        light: None,
        light_fields: None,
        fog: None,
        fog_fields: None,
        modern_ramp: None,
        crush_group: None,
        crush_role: None,
    };
    let end = next_block_start(lines, block_start + 1).unwrap_or(lines.len());
    let find = |prefix: &str| index_of_line_prefix(lines, prefix, block_start, end);
    let next = |at: usize| lines.get(at + 1).copied();

    if let Some(v) = find("ipos").and_then(next) {
        b.position = sit_world_triplet(v);
        b.position_ft = Some(sit_feet_triplet(v, world_ft));
    }
    if let Some(v) = find("theta,phi,psi").and_then(next) {
        let a = parse_float_triplet(v);
        (b.theta, b.phi, b.psi) = (a[0], a[1], a[2]);
    }
    if let Some(v) = find("model").and_then(next) {
        b.model_name = normalize_pod_path(v);
    }
    if let Some(v) = find("length,width,height").and_then(next) {
        let sz = parse_float_triplet(v);
        b.length = crate::js::round(sz[0]);
        b.width = crate::js::round(sz[1]);
        b.height = crate::js::round(sz[2]);
        b.size_ft = Some(sz);
    }
    if !is_ramp {
        if let Some(v) = find("!type,flags").and_then(next) {
            let parts: Vec<&str> = v.split(',').collect();
            b.box_type = parse_leading_int(Some(parts[0]));
            b.flags = parse_leading_int(Some(parts.get(1).copied().unwrap_or("0")));
        }
    }
    if let Some(v) = find("priority").and_then(next) {
        b.priority = Some(parse_leading_int(Some(v)));
    }
    if let Some(v) = find("mass").and_then(next) {
        b.mass = or_zero(js_parse_float(v));
    }
    if let Some(at) = find("@sound effect entries") {
        let name = |row: Option<&&str>| -> Option<String> {
            let v = js_trim(row.copied().unwrap_or(""));
            if v.is_empty() || v.eq_ignore_ascii_case("null.wav") { None } else { Some(v.to_string()) }
        };
        b.hit_sound = Some(name(lines.get(at + 1)));
        b.loop_sound = Some(name(lines.get(at + 2)));
    }
    // The header line starts with the block's letter, "Llight rad,hgt,..."; the values are the line after it.
    let light_at = find("Llight");
    if let Some(at) = light_at.filter(|&at| at + 1 < end) {
        b.light_fields = Some(lines[at + 1].split(',').map(|v| parse_leading_float(Some(v))).collect());
    }
    if b.box_type == BOX_LIGHT {
        b.light = Some(parse_sit_light(light_at.and_then(next)));
    }
    // Community Patch 4's fog block sits where a light block would: "Ffog w,l,h,..." then its values.
    let fog_at = find("Ffog");
    if let Some(at) = fog_at.filter(|&at| at + 1 < end) {
        b.fog_fields = Some(lines[at + 1].split(',').map(|v| parse_leading_float(Some(v))).collect());
    }
    if b.box_type == BOX_FOG {
        b.fog = Some(parse_sit_fog(fog_at.and_then(next)));
    }
    if let Some(at) = find("p,q,r").filter(|&at| at + 1 < end) {
        b.rates = Some(parse_float_triplet(lines[at + 1]));
        // The engine peeks one character after p,q,r: 'M' is a modern ramp's block, '*' the next record.
        if is_ramp && at + 2 < end && lines[at + 2].starts_with('M') {
            b.modern_ramp = Some(parse_sit_modern_ramp(if at + 3 < end { lines[at + 3] } else { "" }));
        }
    }
    // Type 10 objects ("moving - use bvel") travel along it: TPARK's train. Type 13 (Community Patch 3) too.
    if let Some(v) = find("bvel").and_then(next) {
        b.bvel = Some(parse_float_triplet(v));
    }
    b
}

/// The modern ramp block's header line (Community Patch 4). `SIT_MODERN_RAMP_HEADER`.
pub const SIT_MODERN_RAMP_HEADER: &str = "Mramp front,centre,rear";
/// A modern ramp's value: its range and what a missing or unreadable one means.
pub const SIT_MODERN_RAMP_MIN: f64 = 0.0;
pub const SIT_MODERN_RAMP_MAX: f64 = 300.0;
pub const SIT_MODERN_RAMP_DEFAULT: f64 = 100.0;

/// The line after "Mramp front,centre,rear": "150" is [150, 100, 100], "999,-5,50" is [300, 0, 50]. `parseSitModernRamp`.
pub fn parse_sit_modern_ramp(line: &str) -> [f64; 3] {
    let mut fields = line.split(',');
    [(); 3].map(|()| {
        let s = fields.next().unwrap_or("").trim_start_matches([' ', '\t']);
        let (sign, digits) = match s.as_bytes().first() {
            Some(b'-') => (-1.0, &s[1..]),
            Some(b'+') => (1.0, &s[1..]),
            _ => (1.0, s),
        };
        let n = digits.bytes().take_while(u8::is_ascii_digit).count();
        match digits[..n].parse::<f64>() {
            Ok(v) => (sign * v).clamp(SIT_MODERN_RAMP_MIN, SIT_MODERN_RAMP_MAX),
            Err(_) => SIT_MODERN_RAMP_DEFAULT,
        }
    })
}

/*
  *** Top Crush *** - the cars a truck flattens by driving over them. Each record is two objects: ipos / modelName,
  the part that never changes, and ipos2 / cabModelName, an animated BIN with two frames. Each part becomes a box of
  type BOXTYPE_CRUSH (98, Include/TrackPODBox.h).
*/
const BOXTYPE_CRUSH: f64 = 98.0;

fn parse_top_crush_section(lines: &[&str], boxes: &mut Vec<SitBox>, cars: &mut Vec<SitTopCrush>, world_ft: f64) {
    let Some(section) = index_of_line(lines, "*** Top Crush ***") else { return };
    if section + 1 >= lines.len() {
        return;
    }
    let count = parse_leading_int(Some(lines[section + 1]));
    let limit = match index_of_line(lines, "*** Course ***") {
        Some(end) if end > section => end,
        _ => lines.len(),
    };
    let mut cursor = section + 2;
    let mut i = 0.0;
    while i < count {
        let Some(at) = next_block_start(lines, cursor) else { return };
        if at >= limit {
            return;
        }
        cursor = at;
        let block_end = next_block_start(lines, cursor + 1).unwrap_or(limit).min(limit);
        let start = cursor;
        let value_after = |label: &str| -> Option<&str> {
            ((start + 1)..block_end.saturating_sub(1))
                .find(|&k| js_trim(lines[k]) == label)
                .map(|k| js_trim(lines[k + 1]))
        };
        let ipos = value_after("ipos");
        let ipos2 = value_after("ipos2").or(ipos);
        let angles = parse_float_triplet(value_after("theta,phi,psi").unwrap_or("0,0,0"));
        let model_of = |value: Option<&str>| -> String {
            let name = value.filter(|v| !v.is_empty()).map(normalize_pod_path).unwrap_or_default();
            if !name.is_empty() && !name.starts_with("NULL") { name } else { String::new() }
        };
        // The engine reads the record by position (0x551660): ipos, ipos2, the angles, then either modelName and
        // cabModelName (when the label reads exactly "modelName") or the two size lines, then mass, bvel and p,q,r.
        let value = |k: usize| -> Option<&str> {
            let at = start + 2 + 2 * k;
            (at < block_end).then(|| js_trim(lines[at]))
        };
        let label = |k: usize| -> Option<&str> {
            let at = start + 1 + 2 * k;
            (at < block_end).then(|| js_trim(lines[at]))
        };
        let model_form = label(3) == Some("modelName");
        let sizes = |k: usize| (!model_form).then(|| parse_float_triplet(value(k).unwrap_or("0,0,0")));
        if let Some(ipos) = ipos.filter(|v| !v.is_empty()) {
            let ipos2 = ipos2.unwrap_or(ipos);
            let car = SitTopCrush {
                position_ft: sit_feet_triplet(ipos, world_ft),
                position2_ft: sit_feet_triplet(ipos2, world_ft),
                theta: angles[0],
                phi: angles[1],
                psi: angles[2],
                model_name: if model_form { model_of(value(3)) } else { String::new() },
                cab_model_name: if model_form { model_of(value(4)) } else { String::new() },
                size_ft: sizes(3),
                size2_ft: sizes(4),
                mass: parse_leading_float(Some(value(5).unwrap_or("0"))),
                bvel: parse_float_triplet(value(6).unwrap_or("0,0,0")),
                rates: parse_float_triplet(value(7).unwrap_or("0,0,0")),
            };
            let part = |size: Option<[f64; 3]>, position: [f64; 3], position_ft: [f64; 3], model: String, role: CrushRole| {
                let (length, width, height) = size.map_or((64.0, 64.0, 64.0), |s| (s[0], s[1], s[2]));
                SitBox {
                    position,
                    theta: angles[0],
                    phi: angles[1],
                    psi: angles[2],
                    length,
                    width,
                    height,
                    model_name: model,
                    mass: car.mass,
                    box_type: BOXTYPE_CRUSH,
                    flags: 0.0,
                    checkpoint_sequence: -1.0,
                    bvel: None,
                    rates: None,
                    position_ft: Some(position_ft),
                    size_ft: size,
                    priority: None,
                    hit_sound: None,
                    loop_sound: None,
                    light: None,
                    light_fields: None,
                    fog: None,
                    fog_fields: None,
                    modern_ramp: None,
                    crush_group: Some(i),
                    crush_role: Some(role),
                }
            };
            boxes.push(part(car.size_ft, sit_world_triplet(ipos), car.position_ft, model_of(value_after("modelName")), CrushRole::Body));
            boxes.push(part(car.size2_ft, sit_world_triplet(ipos2), car.position2_ft, model_of(value_after("cabModelName")), CrushRole::Cab));
            cars.push(car);
        }
        cursor = block_end;
        i += 1.0;
    }
}

fn parse_courses(lines: &[&str], sit: &mut MtmSit, world_ft: f64) {
    let Some(course_section) = index_of_line(lines, "*** Course ***") else { return };
    if course_section + 2 >= lines.len() {
        return;
    }
    let mut primary = SitCourse {
        segments: Vec::new(),
        direction: parse_leading_int(lines[course_section + 2].split(',').nth(1)),
        slot: None,
    };
    let count = parse_leading_int(Some(lines[course_section + 2]));
    parse_course_blocks(lines, course_section + 3, count, &mut primary, world_ft);
    sit.primary_course = Some(primary);
    let Some(ext) = index_of_line(lines, "@*********** Extended Course Definitions *************") else { return };
    if ext + 1 >= lines.len() {
        return;
    }
    let ext_count = js_min(4.0, parse_leading_int(Some(lines[ext + 1])));
    let mut c = ext + 2;
    let mut i = 0.0;
    while i < ext_count && c < lines.len() {
        let mut course = SitCourse {
            segments: Vec::new(),
            direction: if c + 1 < lines.len() { parse_leading_int(lines[c + 1].split(',').nth(1)) } else { 0.0 },
            slot: None,
        };
        let seg_count = if c + 1 < lines.len() { parse_leading_int(Some(lines[c + 1])) } else { 0.0 };
        course.slot = Some(i);
        c = parse_course_blocks(lines, c + 2, seg_count, &mut course, world_ft);
        if !course.segments.is_empty() {
            sit.extended_courses.push(course);
        }
        i += 1.0;
    }
}

/*
  Each segment's lines are looked up within its own block (up to the next "****" line). The
  `&cSpeedLimit,cTrackWidth` line is optional: the game reads it only when the next character is `&` and otherwise
  uses 0 and 32 ft (MONSTER.EXE 0x4e0970), so a search that ran on into the next segment would borrow its values.
*/
fn parse_course_blocks(lines: &[&str], start_cursor: usize, count: f64, course: &mut SitCourse, world_ft: f64) -> usize {
    let mut cursor = start_cursor;
    let mut i = 0.0;
    while i < count {
        let Some(at) = next_block_start(lines, cursor) else { return lines.len() };
        cursor = at;
        let block_end = next_block_start(lines, cursor + 1).unwrap_or(lines.len());
        let mut seg = SitCourseSegment {
            start: [0.0; 3],
            end: [0.0; 3],
            speed_limit: 0.0,
            track_width: 64.0,
            start_ft: [0.0; 3],
            end_ft: [0.0; 3],
            ctype: 0.0,
            cspeed_type: 0.0,
            cdec_point: 0.0,
            cspeed: 0.0,
            last_entry: 0.0,
            track_width_ft: 32.0,
        };
        let value_line = |label: &str| -> Option<&str> {
            let at = index_of_line_prefix(lines, label, cursor, block_end)?;
            (at + 1 < block_end).then(|| lines[at + 1])
        };
        if let Some(types) = value_line("ctype,cspeed_type") {
            let parts: Vec<&str> = types.split(',').collect();
            seg.ctype = parse_leading_int(Some(parts[0]));
            seg.cspeed_type = parse_leading_int(parts.get(1).copied());
        }
        if let Some(v) = value_line("cstart") {
            seg.start = sit_world_triplet(v);
            seg.start_ft = sit_feet_triplet(v, world_ft);
        }
        if let Some(v) = value_line("cend") {
            seg.end = sit_world_triplet(v);
            seg.end_ft = sit_feet_triplet(v, world_ft);
        }
        if let Some(speeds) = value_line("cdec_point,cspeed,lastentry") {
            let parts: Vec<&str> = speeds.split(',').collect();
            seg.cdec_point = parse_leading_float(Some(parts[0]));
            seg.cspeed = parse_leading_float(parts.get(1).copied());
            seg.last_entry = parse_leading_int(parts.get(2).copied());
        }
        if let Some(limits) = value_line("&cSpeedLimit,cTrackWidth") {
            let parts: Vec<&str> = limits.split(',').collect();
            seg.speed_limit = parse_leading_float(Some(parts[0]));
            seg.track_width = parse_leading_float(Some(parts.get(1).copied().unwrap_or("64")));
            seg.track_width_ft = parse_leading_float(Some(parts.get(1).copied().unwrap_or("32")));
        }
        course.segments.push(seg);
        cursor += 1;
        i += 1.0;
    }
    // Extended-course callers need the next [Course N] header, not a position inside the final segment body.
    while cursor < lines.len() && !lines[cursor].starts_with("[Course ") {
        cursor += 1;
    }
    cursor
}

fn parse_cylinders(lines: &[&str]) -> Option<SitCylinders> {
    let section = index_of_line(lines, "*** Cylinders ***")?;
    if section + 1 >= lines.len() {
        return None;
    }
    let mut end = section + 2;
    while end < lines.len() && !lines[end].starts_with("*** ") {
        end += 1;
    }
    Some(SitCylinders {
        count: parse_leading_int(Some(lines[section + 1])),
        lines: lines[(section + 2).min(end)..end].iter().map(|s| s.to_string()).collect(),
    })
}

/*
  *** Stadium *** - the arena. Two line formats, discriminated by the leading '!':
    !stadiumFlag,x,z,sx,sz,stadiumModelName      MTM2: placed, with a grid footprint
    stadiumFlag,stadiumModelName                 older form: model only, placed at 0,0
  A leading flag of 0 means the block is present but the track is not an arena.
*/
fn parse_arena(lines: &[&str]) -> Option<SitArena> {
    let section = index_of_line(lines, "*** Stadium ***")?;
    if section + 2 >= lines.len() {
        return None;
    }
    let header = js_trim(lines[section + 1]);
    let fields: Vec<&str> = lines[section + 2].split(',').collect();
    if parse_leading_int(Some(fields[0])) == 0.0 {
        return None;
    }
    if header.starts_with("!stadiumFlag") {
        if fields.len() < 6 {
            return None;
        }
        let model_name = normalize_pod_path(fields[5]);
        if model_name.is_empty() {
            return None;
        }
        let int = |i: usize| parse_leading_int(Some(fields[i]));
        return Some(SitArena { model_name, x: int(1), y: int(2), sx: int(3), sy: int(4), placed: true });
    }
    if header.starts_with("stadiumFlag") {
        if fields.len() < 2 {
            return None;
        }
        let model_name = normalize_pod_path(fields[1]);
        if model_name.is_empty() {
            return None;
        }
        return Some(SitArena { model_name, x: 0.0, y: 0.0, sx: 0.0, sy: 0.0, placed: false });
    }
    None
}

fn parse_backdrop(lines: &[&str]) -> Option<Vec<String>> {
    let section = index_of_line(lines, "*** Backdrop ***")?;
    if section + 4 >= lines.len() {
        return None;
    }
    let count_line = lines[section + 2];
    let backdrop_count = match count_line.find(',') {
        Some(comma) => parse_leading_int(Some(&count_line[comma + 1..])),
        None => 0.0,
    };
    let mut names = Vec::new();
    let mut i = 0usize;
    while (i as f64) < js_min(backdrop_count, 64.0) {
        let line = lines.get(section + 4 + i).copied().unwrap_or("");
        if line.is_empty() || line.starts_with("***") {
            break;
        }
        let model_name = normalize_pod_path(line);
        if !model_name.is_empty() {
            names.push(model_name);
        }
        i += 1;
    }
    Some(names)
}

fn parse_trucks(lines: &[&str], world_ft: f64) -> Vec<SitTruck> {
    let mut trucks = Vec::new();
    // Slot 0, under "*** Your Truck (Not used anymore) ***" with no block delimiter, is a saved player slot.
    if let Some(player) = index_of_line(lines, "*** Your Truck (Not used anymore) ***") {
        let mut t = parse_truck_block(lines, player + 1, world_ft);
        t.player_slot = Some(true);
        trucks.push(t);
    }
    let Some(vehicles) = index_of_line(lines, "*** Vehicles ***") else { return trucks };
    if vehicles + 1 >= lines.len() {
        return trucks;
    }
    let count = parse_leading_int(Some(lines[vehicles + 1]));
    let mut cursor = vehicles + 2;
    let mut i = 0.0;
    while i < count {
        let Some(at) = next_block_start(lines, cursor) else { return trucks };
        cursor = at;
        trucks.push(parse_truck_block(lines, cursor + 1, world_ft));
        cursor += 1;
        i += 1.0;
    }
    trucks
}

fn parse_truck_block(lines: &[&str], start: usize, world_ft: f64) -> SitTruck {
    let mut t = SitTruck {
        position: [0.0; 3],
        theta: 0.0,
        phi: 0.0,
        psi: 0.0,
        name: String::new(),
        player_slot: None,
        position_ft: None,
        course_to_follow: None,
        state: None,
    };
    // These three search to the end of the file, as the TS does.
    let next = |at: usize| lines.get(at + 1).copied();
    if let Some(v) = index_of_line_prefix(lines, "truckFile", start, lines.len()).and_then(next) {
        t.name = js_trim(v).to_string();
    }
    if let Some(v) = index_of_line_prefix(lines, "ipos", start, lines.len()).and_then(next) {
        t.position = sit_world_triplet(v);
        t.position_ft = Some(sit_feet_triplet(v, world_ft));
    }
    if let Some(v) = index_of_line_prefix(lines, "theta,phi,psi", start, lines.len()).and_then(next) {
        let a = parse_float_triplet(v);
        (t.theta, t.phi, t.psi) = (a[0], a[1], a[2]);
    }
    // Within this record: the next one starts at a delimiter or a section header. The player slot's record opens on
    // its own delimiter (it follows the section header directly), which is not the end of it.
    let mut end = if lines.get(start).is_some_and(|l| l.starts_with("****")) { start + 1 } else { start };
    while end < lines.len() && !lines[end].starts_with("****") {
        end += 1;
    }
    if let Some(v) = index_of_line_prefix(lines, "!ap.courseToFollow", start, end).and_then(next) {
        t.course_to_follow = Some(parse_leading_int(Some(v)));
    }
    t.state = parse_truck_state(lines, start);
    t
}

/// The numbers on the line after `label` in [start, end), or `None`.
fn numbers_after(lines: &[&str], label: &str, start: usize, end: usize) -> Option<Vec<f64>> {
    let at = index_of_line_prefix(lines, label, start, end)?;
    let line = lines.get(at + 1)?;
    Some(line.split(',').map(|p| parse_leading_float(Some(p))).collect())
}

const TRUCK_DELIMITER: &str = "*********************************************";

/// A truck record's live lines, from its first line to the next record's delimiter or section header.
fn parse_truck_state(lines: &[&str], start: usize) -> Option<SitTruckState> {
    let mut end = if lines.get(start).is_some_and(|l| l.starts_with("****")) { start + 1 } else { start };
    while end < lines.len() && !(js_trim(lines[end]) == TRUCK_DELIMITER || is_section_header(js_trim(lines[end]))) {
        end += 1;
    }
    let bvel = numbers_after(lines, "bvel", start, end)?;
    let n = |label: &str, count: usize| -> Vec<f64> {
        let values = numbers_after(lines, label, start, end).unwrap_or_default();
        (0..count).map(|i| values.get(i).copied().unwrap_or(0.0)).collect()
    };
    let damage = numbers_after(lines, "@damageCode", start, end);
    let race = n("^segments", 6);
    let times = n("totalracetime", 3);
    let ap = n("ap.autopilot", 2);
    let mut lap_times = Vec::new();
    let mut checkpoint_times = Vec::new();
    for i in start..end {
        if js_trim(lines[i]) != "***Lap time***" {
            continue;
        }
        lap_times.push(parse_leading_float(lines.get(i + 1).copied()));
        let mut splits = Vec::new();
        if lines.get(i + 2).is_some_and(|l| js_trim(l) == "*****Checkpoint times*****") {
            let mut k = 0;
            while k < 20 && i + 3 + k < end {
                splits.push(parse_leading_float(Some(lines[i + 3 + k])));
                k += 1;
            }
        }
        checkpoint_times.push(splits);
    }
    let pair = |v: Vec<f64>| [v[0], v[1]];
    let three = |v: Vec<f64>| [v[0], v[1], v[2]];
    let heli = n("$heliTimer", 4);
    Some(SitTruckState {
        bvel: [bvel.first().copied().unwrap_or(0.0), bvel.get(1).copied().unwrap_or(0.0), bvel.get(2).copied().unwrap_or(0.0)],
        rates: three(n("p,q,r", 3)),
        front_axle: pair(n("faxle.angle", 2)),
        rear_axle: pair(n("raxle.angle", 2)),
        front_on_ground: pair(n("faxle.rtire", 2)),
        rear_on_ground: pair(n("raxle.rtire", 2)),
        gear: n("xm.gear", 1)[0],
        autopilot: ap[0],
        cnumber: ap[1],
        ap_control: three(n("ap.speed_control", 3)),
        damage_code: damage.map(|d| crate::js::to_uint32(d[0]) as f64),
        heli: [heli[0], heli[1], heli[2], heli[3]],
        heli_pos: three(n("heliPos", 3)),
        segments: race[0],
        laps: race[1],
        staged: race[2],
        bonus_laps: race[3],
        finished: race[4],
        next_checkpoint: race[5],
        total_race_time: times[0],
        fastest_lap: times[1],
        drag_timer: times[2],
        lap_times,
        checkpoint_times,
    })
}

/// An MTM-family `.LVL`: the level's asset references and environment, by line. `MtmLvl`; see the TS doc.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MtmLvl {
    pub line_count: usize,
    /// Line 1. MONSTER.EXE (0x4d4d70) treats 4 as an old MTM level.
    pub level_type: f64,
    /// Line 1: the track text file, as written.
    pub text_name: Option<String>,
    pub raw_name: String,
    pub clr_name: String,
    pub act_name: String,
    pub tex_name: String,
    pub zero_raw_name: Option<String>,
    pub pup_name: Option<String>,
    pub ani_name: Option<String>,
    pub tdf_name: Option<String>,
    /// Line 10: the sky .RAW, when the line is a .RAW that is not NULL.
    pub sky_raw_name: Option<String>,
    pub sky_act_name: Option<String>,
    pub def_name: Option<String>,
    pub nav_name: Option<String>,
    pub music_name: Option<String>,
    pub fog_name: Option<String>,
    pub lte_name: Option<String>,
    pub sun_vector: Option<[f64; 3]>,
    pub shadow_intensity: Option<f64>,
    pub sun_position: Option<[f64; 3]>,
    pub sun_intensity: Option<f64>,
    pub level_value: Option<f64>,
    /// MTM2 only: the raw value after the !waterHeight label.
    pub water_height: Option<f64>,
}

/// Parse an MTM-family `.LVL`. `None` when it has fewer than six lines. `parseMtmLvl`.
pub fn parse_mtm_lvl(input: &[u8]) -> Option<MtmLvl> {
    parse_mtm_lvl_text(&decode_latin1(input))
}

/// `parse_mtm_lvl` for text already decoded.
pub fn parse_mtm_lvl_text(text: &str) -> Option<MtmLvl> {
    let lines = to_lines(text);
    if lines.len() < 6 {
        return None;
    }
    let at = |i: usize| lines.get(i).cloned();
    let sky_raw = at(10).map(|l| normalize_pod_path(&l));
    let mut lvl = MtmLvl {
        line_count: lines.len(),
        level_type: parse_leading_int(Some(&lines[0])),
        text_name: at(1),
        raw_name: normalize_pod_path(&lines[2]),
        clr_name: normalize_pod_path(&lines[3]),
        act_name: normalize_pod_path(&lines[4]),
        tex_name: normalize_pod_path(&lines[5]),
        zero_raw_name: at(6),
        pup_name: at(7),
        ani_name: at(8),
        tdf_name: at(9),
        sky_raw_name: sky_raw.filter(|s| !s.is_empty() && !s.starts_with("NULL") && s.ends_with(".RAW")),
        sky_act_name: lines.get(11).map(|l| normalize_pod_path(l)),
        def_name: at(12),
        nav_name: at(13),
        music_name: at(14),
        fog_name: at(15),
        lte_name: lines.get(16).map(|l| normalize_pod_path(l)),
        sun_vector: lines.get(17).and_then(|l| parse_int_triplet(l)),
        shadow_intensity: lines.get(18).map(|l| parse_leading_int(Some(l))),
        sun_position: lines.get(19).and_then(|l| parse_int_triplet(l)),
        sun_intensity: lines.get(20).map(|l| parse_leading_int(Some(l))),
        level_value: lines.get(21).map(|l| parse_leading_int(Some(l))),
        water_height: None,
    };
    if let Some(i) = lines.iter().position(|l| l == "!waterHeight") {
        if let Some(v) = lines.get(i + 1) {
            lvl.water_height = Some(parse_leading_int(Some(v)));
        }
    }
    Some(lvl)
}

/// The names a `.TEX` terrain texture list declares, normalized, in slot order: a count, then one name per line.
/// `parseTexList`.
pub fn parse_tex_list(input: &[u8]) -> Vec<String> {
    let lines = to_non_empty_lines(&decode_latin1(input));
    let count = js_parse_int(lines.first().map_or("0", String::as_str));
    let mut names = Vec::new();
    let mut i = 0usize;
    while (i as f64) < count && i + 1 < lines.len() {
        names.push(normalize_pod_path(&lines[i + 1]));
        i += 1;
    }
    names
}

/// A `.TTY` entry: a texture's surface type (value / 100) and depth (value % 100). `TtyEntry`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TtyEntry {
    pub name: String,
    pub value: f64,
    #[serde(rename = "type")]
    pub surface_type: f64,
    pub depth: f64,
}

/// `parseTty`.
pub fn parse_tty(input: &[u8]) -> Vec<TtyEntry> {
    let lines = to_non_empty_lines(&decode_latin1(input));
    let count = js_parse_int(lines.first().map_or("0", String::as_str));
    let mut out = Vec::new();
    let mut i = 0usize;
    while (i as f64) < count && i + 1 < lines.len() {
        let line = lines[i + 1].to_uppercase();
        i += 1;
        let Some(comma) = line.find(',') else { continue };
        let value = or_zero(js_parse_int(&line[comma + 1..]));
        out.push(TtyEntry { name: line[..comma].to_string(), value, surface_type: (value / 100.0).floor(), depth: value % 100.0 });
    }
    out
}

fn index_of_line(lines: &[&str], value: &str) -> Option<usize> {
    lines.iter().position(|l| *l == value)
}

fn index_of_line_prefix(lines: &[&str], prefix: &str, start: usize, end: usize) -> Option<usize> {
    (start..end.min(lines.len())).find(|&i| lines[i].starts_with(prefix))
}

fn next_block_start(lines: &[&str], start: usize) -> Option<usize> {
    (start..lines.len()).find(|&i| lines[i].starts_with("********"))
}

fn parse_int_triplet(value: &str) -> Option<[f64; 3]> {
    let parts: Vec<&str> = value.split(',').collect();
    if parts.len() < 3 {
        return None;
    }
    Some([js_parse_int(js_trim(parts[0])), js_parse_int(js_trim(parts[1])), js_parse_int(js_trim(parts[2]))])
}

fn parse_float_triplet(value: &str) -> [f64; 3] {
    let parts: Vec<&str> = value.split(',').collect();
    let at = |i: usize| parse_leading_float(Some(parts.get(i).copied().unwrap_or("0")));
    [at(0), at(1), at(2)]
}

/// `x || 0`.
fn or_zero(x: f64) -> f64 {
    if x.is_nan() || x == 0.0 { 0.0 } else { x }
}

fn parse_leading_int(value: Option<&str>) -> f64 {
    or_zero(js_parse_int(js_trim(value.unwrap_or(""))))
}

fn parse_leading_float(value: Option<&str>) -> f64 {
    or_zero(js_parse_float(js_trim(value.unwrap_or(""))))
}

fn to_lines(text: &str) -> Vec<String> {
    text.replace("\r\n", "\n").replace('\r', "\n").split('\n').map(str::to_string).collect()
}

fn to_non_empty_lines(text: &str) -> Vec<String> {
    to_lines(text).iter().map(|l| js_trim(l)).filter(|l| !l.is_empty()).map(str::to_string).collect()
}

/// MTM2 situation file extensions, the ones a reader lists as tracks: `.SIT` (retail), `.SI2` (Community Patch 3
/// and 4) and `.SI3` (track format version 6). Each is its own track.
pub const MTM2_SITUATION_EXTENSIONS: [&str; 3] = ["SIT", "SI2", "SI3"];

/// The situation extension of an entry name (SIT, SI2 or SI3), or `None`. `mtm2SituationExtension`.
pub fn mtm2_situation_extension(name: &str) -> Option<&'static str> {
    MTM2_SITUATION_EXTENSIONS.into_iter().find(|ext| ends_with_ci(name, &format!(".{ext}")))
}

/// True for a track format version 6 situation file (WORLD\<stem>.SI3). `isMtm2V6Situation`.
pub fn is_mtm2_v6_situation(name: &str) -> bool {
    mtm2_situation_extension(name) == Some("SI3")
}

/* JavaScript text-number rules, shared crate-wide in `crate::js`. */
pub use crate::js::{
    max as js_max, min as js_min, number as js_number, number_to_string as js_number_to_string,
    parse_float as js_parse_float, parse_int as js_parse_int, to_fixed as js_to_fixed,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modern_ramp_values() {
        assert_eq!(parse_sit_modern_ramp("150"), [150.0, 100.0, 100.0]);
        assert_eq!(parse_sit_modern_ramp("999,-5,50"), [300.0, 0.0, 50.0]);
        assert_eq!(parse_sit_modern_ramp(" 7x, ,\t+8"), [7.0, 100.0, 8.0]);
        assert_eq!(parse_sit_modern_ramp(""), [100.0; 3]);
    }

    #[test]
    fn js_number_parsing() {
        assert_eq!(js_parse_int("  -12abc"), -12.0);
        assert!(js_parse_int("abc").is_nan());
        assert_eq!(js_parse_float(" 1.5e3x"), 1500.0);
        assert_eq!(js_parse_float(".5"), 0.5);
        assert_eq!(js_parse_float("1e"), 1.0);
        assert_eq!(js_parse_float("-Infinityx"), f64::NEG_INFINITY);
        assert!(js_parse_float(".").is_nan());
        assert_eq!(js_number(" 0x1F "), 31.0);
        assert!(js_number("1x").is_nan());
        assert!(js_number("-0x1").is_nan());
        assert_eq!(js_number(""), 0.0);
        assert_eq!(js_number("5."), 5.0);
    }

    #[test]
    fn js_number_formatting() {
        assert_eq!(js_number_to_string(1e21), "1e+21");
        assert_eq!(js_number_to_string(123.0), "123");
        assert_eq!(js_number_to_string(0.000001), "0.000001");
        assert_eq!(js_number_to_string(1e-7), "1e-7");
        assert_eq!(js_number_to_string(-1.5), "-1.5");
        assert_eq!(js_number_to_string(1.2345e-10), "1.2345e-10");
        assert_eq!(js_to_fixed(0.0078125, 6), "0.007813");
        assert_eq!(js_to_fixed(-1e-9, 6), "-0.000000");
        assert_eq!(js_to_fixed(-0.0, 6), "0.000000");
        assert_eq!(js_to_fixed(9.9999999, 6), "10.000000");
        assert_eq!(js_to_fixed(300.0, 6), "300.000000");
    }
}
