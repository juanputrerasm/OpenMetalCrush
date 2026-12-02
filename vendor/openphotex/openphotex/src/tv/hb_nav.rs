//! Ports `src/tv/hb-nav.ts`: .NAV navigation points (Hellbender).
//!
//! Referenced from LVL header line 13, the same slot Terminal Velocity and Fury3 use, but the record is not theirs.
//! Hellbender interleaves four named sections the TV form has no place for (a priority/time pair, a completion
//! sound and its briefing line, a proximity sound) and terminates every entry with a rule of dashes:
//!
//! ```text
//! <entryCount>
//!   <type>
//!   <x>,<y>,<z>
//!   !priority,time
//!   <priority>,<time>
//!   @Completion sound & completion text (39 chars max)
//!   <completion .wav, or null>
//!   null: line ignored
//!   ; Proximity Sound file
//!   <proximity .wav, or null>
//!   <objective text>
//!   <type-specific payload>
//!   -------------------------------------------------
//! ```
//!
//! Coordinates are the .DEF's 16.16 fixed point world units, not the TV scale (see `coords`).

use super::coords::{hb_placement_to_editor, parse_int_triple, to_data_lines};
use super::nav::table_name;
use crate::js::{number_to_string, or_zero, parse_int};
use crate::text::js_trim;
use serde::Serialize;

/// Ports `HBNAV_TARGET_LIST`.
pub const HBNAV_TARGET_LIST: f64 = 0.0;
/// Ports `HBNAV_TUNNEL_ENTRANCE`.
pub const HBNAV_TUNNEL_ENTRANCE: f64 = 1.0;
/// Ports `HBNAV_CHECKPOINT`.
pub const HBNAV_CHECKPOINT: f64 = 2.0;
/// Ports `HBNAV_JUMP_ZONE`.
pub const HBNAV_JUMP_ZONE: f64 = 3.0;
/// Ports `HBNAV_TUNNEL_EXIT`.
pub const HBNAV_TUNNEL_EXIT: f64 = 4.0;
/// Ports `HBNAV_BOSS`.
pub const HBNAV_BOSS: f64 = 5.0;
/// Ports `HBNAV_START_POINT`.
pub const HBNAV_START_POINT: f64 = 6.0;
/// Ports `HBNAV_SYNC_POINT`.
pub const HBNAV_SYNC_POINT: f64 = 7.0;
/// Ports `HBNAV_RESCUE_BEACON`.
pub const HBNAV_RESCUE_BEACON: f64 = 8.0;
/// Ports `HBNAV_END_OF_NAVS`.
pub const HBNAV_END_OF_NAVS: f64 = 9.0;
/// Ports `HBNAV_ORIENTATION`.
pub const HBNAV_ORIENTATION: f64 = 10.0;
/// Ports `HBNAV_RANDOM`.
pub const HBNAV_RANDOM: f64 = 11.0;
/// Ports `HBNAV_ESCORT`.
pub const HBNAV_ESCORT: f64 = 12.0;
/// Ports `HBNAV_RETRIEVE`.
pub const HBNAV_RETRIEVE: f64 = 13.0;
/// Ports `HBNAV_PURSUE`.
pub const HBNAV_PURSUE: f64 = 14.0;

/// The type names, indexed by type (0..=14). Types 0 to 6 are the TV/F3 seven; 7 to 14 are Hellbender's own, named
/// from what the shipped levels do with them. Ports `HBNAV_TYPE_NAMES`; see [`hb_nav_type_name`] for the lookup.
pub const HBNAV_TYPE_NAMES: [&str; 15] = [
    "Target list",
    "Tunnel entrance",
    "Checkpoint",
    "Jump zone",
    "Tunnel exit",
    "Boss",
    "Start point",
    "Sync point",
    "Rescue beacon",
    "End of navs",
    "Orientation (unused)",
    "Random (unused)",
    "Escort",
    "Retrieve",
    "Pursue",
];

/// `HBNAV_TYPE_NAMES[type]`: the name of a known type, else `None`.
pub fn hb_nav_type_name(nav_type: f64) -> Option<&'static str> {
    table_name(&HBNAV_TYPE_NAMES, nav_type)
}

/// The literal label lines, kept out of the objective text.
const LABEL_PRIORITY: &str = "!priority,time";
const LABEL_COMPLETION: &str = "@completion sound";
const LABEL_IGNORED: &str = "null: line ignored";
const LABEL_PROXIMITY: &str = "; proximity sound";
const ENTRY_TERMINATOR: &str = "---";

/// The three types whose stored position is not a map position: they follow a placement.
fn follows_an_object(nav_type: f64) -> bool {
    nav_type == HBNAV_ESCORT || nav_type == HBNAV_RETRIEVE || nav_type == HBNAV_PURSUE
}

/// "null" in these files means the field is empty, not that it names a file called null.
fn optional_name(line: Option<&str>) -> Option<String> {
    let value = js_trim(line.unwrap_or(""));
    (!value.is_empty() && value.to_lowercase() != "null").then(|| value.to_uppercase())
}

/// One Hellbender navigation point; `position` is editor space `[x, y, altitude]`. Ports `HbNavPoint`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HbNavPoint {
    pub index: usize,
    /// The entry type (`HBNAV_*`), a JavaScript number.
    #[serde(rename = "type")]
    pub r#type: f64,
    /// [`hb_nav_type_name`], or `Type <n>` for an unknown type.
    pub type_name: String,
    pub position: [f64; 3],
    /// The raw Y is below zero: an underground section.
    pub underground: bool,
    pub description: String,
    pub priority: f64,
    /// NaN where the TS's is undefined: a priority line without a comma.
    pub time: f64,
    pub completion_sound: Option<String>,
    pub proximity_sound: Option<String>,
    pub targets: Vec<f64>,
    pub secondary_targets: Vec<f64>,
    /// The placement an escort, retrieve or pursue objective follows; -1 otherwise.
    pub follows_placement: f64,
    pub boss_enemy: f64,
    pub music_name: Option<String>,
    pub heading: f64,
    /// An escort, retrieve or pursue objective whose stored X or Z is out of range (above 2^30 in magnitude): the
    /// editor's uninitialised field, not a position.
    pub position_is_placeholder: bool,
    /// A type 7 sync point labelled "Sync point: auto added" (the game inserted it, not the author).
    pub auto_added: bool,
}

/// Parses a Hellbender .NAV into ordered navigation points, positions on the Hellbender scale wrapped on
/// `grid_size` (see [`hb_placement_to_editor`]). Ports `parseHbNavPoints` (an empty slice stands for the TS's null).
///
/// Returns whatever it read rather than failing: reading stops at the first entry whose type, position or label
/// lines are not this format, or that runs to the end of the file without its terminator. A list count above
/// 2^32 - 1 (where the TS throws a RangeError) reads as an empty list.
pub fn parse_hb_nav_points(bytes: &[u8], grid_size: f64) -> Vec<HbNavPoint> {
    if bytes.is_empty() {
        return Vec::new();
    }
    let lines = to_data_lines(bytes);
    let line = |i: usize| lines.get(i).map(String::as_str);
    let lower = |i: usize| line(i).unwrap_or("").to_lowercase();
    let mut i = 0;
    while i < lines.len() && lines[i].is_empty() {
        i += 1;
    }
    let count = line(i).map_or(f64::NAN, parse_int);
    if !count.is_finite() || !(0.0..=4096.0).contains(&count) {
        return Vec::new();
    }
    i += 1;

    let mut points = Vec::new();
    let mut n = 0;
    while (n as f64) < count {
        let nav_type = line(i).map_or(f64::NAN, parse_int);
        if !nav_type.is_finite() {
            break;
        }
        i += 1;
        let Some(raw) = parse_int_triple(line(i)) else { break };
        i += 1;

        // The four label lines are fixed, so a file that does not have them is not this format and is abandoned
        // rather than read as if the labels were data.
        if lower(i) != LABEL_PRIORITY {
            break;
        }
        i += 1;
        let mut pair = line(i).unwrap_or("").split(',').map(|v| or_zero(parse_int(v)));
        let priority = pair.next().unwrap_or(0.0);
        let time = pair.next().unwrap_or(f64::NAN);
        i += 1;
        if !lower(i).starts_with(LABEL_COMPLETION) {
            break;
        }
        i += 1;
        let completion_sound = optional_name(line(i));
        i += 1;
        if lower(i) != LABEL_IGNORED {
            break;
        }
        i += 1;
        if !lower(i).starts_with(LABEL_PROXIMITY) {
            break;
        }
        i += 1;
        let proximity_sound = optional_name(line(i));
        i += 1;
        let description = line(i).unwrap_or("").to_string();
        i += 1;

        // Everything between the objective text and the rule of dashes is the payload.
        let mut payload: Vec<&str> = Vec::new();
        while i < lines.len() && !lines[i].starts_with(ENTRY_TERMINATOR) {
            payload.push(&lines[i]);
            i += 1;
        }
        if i >= lines.len() {
            break;
        }
        i += 1;
        let pay = |k: usize| payload.get(k).copied();
        let pay_int = |k: usize| or_zero(pay(k).map_or(f64::NAN, parse_int));
        let list = |first: usize, listed: f64| -> Vec<f64> {
            if listed > u32::MAX as f64 {
                return Vec::new();
            }
            let mut out = Vec::new();
            let mut k = 0.0;
            while k < listed {
                out.push(pay_int(first + k as usize));
                k += 1.0;
            }
            out
        };

        let auto_added = nav_type == HBNAV_SYNC_POINT && description.to_ascii_lowercase().contains("auto added");
        let mut point = HbNavPoint {
            index: n,
            r#type: nav_type,
            type_name: hb_nav_type_name(nav_type)
                .map_or_else(|| format!("Type {}", number_to_string(nav_type)), str::to_string),
            position: hb_placement_to_editor(raw[0], raw[1], raw[2], grid_size),
            // Hellbender authors its underground sections below zero.
            underground: raw[1] < 0.0,
            description,
            priority,
            time,
            completion_sound,
            proximity_sound,
            targets: Vec::new(),
            secondary_targets: Vec::new(),
            follows_placement: -1.0,
            boss_enemy: -1.0,
            music_name: None,
            heading: 0.0,
            position_is_placeholder: false,
            auto_added,
        };

        if nav_type == HBNAV_TARGET_LIST {
            point.targets = list(1, pay_int(0));
        } else if nav_type == HBNAV_BOSS {
            point.boss_enemy = pay_int(0);
            point.music_name = optional_name(pay(1));
            // payload[2] is the editor's ";place4" placeholder and payload[3] the "!NewH" marker.
            point.secondary_targets = list(5, pay_int(4));
        } else if nav_type == HBNAV_START_POINT {
            // Pitch and bank are stored but unused by the game; only the heading is real.
            if let Some(pbh) = parse_int_triple(pay(0)) {
                point.heading = pbh[2];
            }
        } else if follows_an_object(nav_type) {
            let follows = pay(0).map_or(f64::NAN, parse_int);
            point.follows_placement = if follows.is_finite() { follows } else { -1.0 };
            // Out-of-range coordinates are the editor's uninitialised field, not a position.
            point.position_is_placeholder = raw[0].abs() > 1_073_741_824.0 || raw[2].abs() > 1_073_741_824.0;
        }

        points.push(point);
        n += 1;
    }
    points
}
