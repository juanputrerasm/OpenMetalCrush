//! Ports `src/tv/nav.ts`: .NAV navigation points (Terminal Velocity / Fury3 / F!Zone).
//!
//! Referenced from LVL header line 13. Plain ASCII, CRLF, count-prefixed:
//!
//! ```text
//! <entryCount>
//!   <type>
//!   <x>,<y>,<z>
//!   <description>
//!   <type-specific payload>
//! ```
//!
//! The seven types are the F!Zone editor's own menu, in menu order. The `;place1` style lines in the tunnel and boss
//! payloads are literal editor placeholders, not data, so they are read past and dropped. Hellbender's .NAV is a
//! different record; see `hb_nav`.

use super::coords::{parse_int_triple, to_data_lines, tv_placement_to_editor};
use crate::js::{number_to_string, or_zero, parse_int};
use serde::Serialize;

/// Ports `NAV_TARGET_LIST`.
pub const NAV_TARGET_LIST: f64 = 0.0;
/// Ports `NAV_TUNNEL_ENTRANCE`.
pub const NAV_TUNNEL_ENTRANCE: f64 = 1.0;
/// Ports `NAV_CHECKPOINT`.
pub const NAV_CHECKPOINT: f64 = 2.0;
/// Ports `NAV_JUMP_ZONE`.
pub const NAV_JUMP_ZONE: f64 = 3.0;
/// Ports `NAV_TUNNEL_EXIT`.
pub const NAV_TUNNEL_EXIT: f64 = 4.0;
/// Ports `NAV_BOSS`.
pub const NAV_BOSS: f64 = 5.0;
/// Ports `NAV_START_POINT`.
pub const NAV_START_POINT: f64 = 6.0;

/// The type names, indexed by type (0..=6). Ports `NAV_TYPE_NAMES`; see [`nav_type_name`] for the lookup.
pub const NAV_TYPE_NAMES: [&str; 7] =
    ["Target list", "Tunnel entrance", "Checkpoint", "Jump zone", "Tunnel exit", "Boss", "Start point"];

/// `NAV_TYPE_NAMES[type]`: the name of a known type, else `None`.
pub fn nav_type_name(nav_type: f64) -> Option<&'static str> {
    table_name(&NAV_TYPE_NAMES, nav_type)
}

/// A JavaScript record lookup by a number key: only the integers 0..len name an entry.
pub(crate) fn table_name(table: &[&'static str], key: f64) -> Option<&'static str> {
    (key >= 0.0 && key.fract() == 0.0 && key < table.len() as f64).then(|| table[key as usize])
}

/// The editor writes this into every entry it creates; it carries no information.
const PLACEHOLDER_DESCRIPTION: &str = "put descr here";

/// One TV-family navigation point; `position` is editor space `[x, y, altitude]`. Ports `NavPoint`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NavPoint {
    pub index: usize,
    /// The entry type (`NAV_*`), a JavaScript number.
    #[serde(rename = "type")]
    pub r#type: f64,
    /// [`nav_type_name`], or `Type <n>` for an unknown type.
    pub type_name: String,
    pub position: [f64; 3],
    /// Empty when the file holds the editor's placeholder text.
    pub description: String,
    pub targets: Vec<f64>,
    pub secondary_targets: Vec<f64>,
    pub tunnel_level: Option<String>,
    pub boss_enemy: f64,
    pub music_name: Option<String>,
    pub heading: f64,
}

/// Parses a .NAV file into ordered navigation points, positions on the TV scale wrapped on `grid_size` (see
/// [`tv_placement_to_editor`]). Ports `parseNavPoints` (an empty slice stands for the TS's null).
///
/// Returns an empty list rather than failing on malformed input (a count that is not a number, negative or above
/// 4096), and stops at the first entry whose type or position cannot be read.
pub fn parse_nav_points(bytes: &[u8], grid_size: f64) -> Vec<NavPoint> {
    if bytes.is_empty() {
        return Vec::new();
    }
    let lines = to_data_lines(bytes);
    let line = |i: usize| lines.get(i).map(String::as_str);
    let int_at = |i: usize| line(i).map_or(f64::NAN, parse_int);
    let mut i = 0;
    while i < lines.len() && lines[i].is_empty() {
        i += 1;
    }
    let count = int_at(i);
    if !count.is_finite() || !(0.0..=4096.0).contains(&count) {
        return Vec::new();
    }
    i += 1;

    let mut points = Vec::new();
    let mut n = 0;
    while (n as f64) < count {
        let nav_type = int_at(i);
        if !nav_type.is_finite() {
            break;
        }
        i += 1;
        let Some(raw) = parse_int_triple(line(i)) else { break };
        i += 1;
        let description = line(i).unwrap_or("").to_string();
        i += 1;

        let mut point = NavPoint {
            index: n,
            r#type: nav_type,
            type_name: nav_type_name(nav_type)
                .map_or_else(|| format!("Type {}", number_to_string(nav_type)), str::to_string),
            position: tv_placement_to_editor(raw[0], raw[1], raw[2], grid_size),
            description: if description.to_lowercase() == PLACEHOLDER_DESCRIPTION { String::new() } else { description },
            targets: Vec::new(),
            secondary_targets: Vec::new(),
            tunnel_level: None,
            boss_enemy: -1.0,
            music_name: None,
            heading: 0.0,
        };

        if nav_type == NAV_TARGET_LIST {
            let t = or_zero(int_at(i));
            i += 1;
            if !read_list(&mut point.targets, t, &mut i, &int_at) {
                return points;
            }
        } else if nav_type == NAV_TUNNEL_ENTRANCE {
            point.tunnel_level = Some(line(i).unwrap_or("").to_uppercase());
            i += 2; // filename, then one placeholder line
        } else if nav_type == NAV_TUNNEL_EXIT {
            i += 2; // two placeholder lines
        } else if nav_type == NAV_BOSS {
            point.boss_enemy = or_zero(int_at(i));
            i += 1;
            point.music_name = Some(line(i).unwrap_or("").to_uppercase());
            i += 3; // music, placeholder, "!NewH" marker
            let s = or_zero(int_at(i));
            i += 1;
            if !read_list(&mut point.secondary_targets, s, &mut i, &int_at) {
                return points;
            }
        } else if nav_type == NAV_START_POINT {
            // Pitch and bank are stored but unused by the game; only the heading is real.
            let pbh = parse_int_triple(line(i));
            i += 1;
            if let Some(pbh) = pbh {
                point.heading = pbh[2];
            }
        }
        points.push(point);
        n += 1;
    }
    points
}

/// `for (let k = 0; k < count; k++, i++) list.push(parseInt(lines[i], 10) || 0)`. False where the TS would throw
/// (and its catch return the points read so far): a JavaScript array cannot hold more than 2^32 - 1 elements.
fn read_list(list: &mut Vec<f64>, count: f64, i: &mut usize, int_at: &impl Fn(usize) -> f64) -> bool {
    if count > u32::MAX as f64 {
        return false;
    }
    let mut k = 0.0;
    while k < count {
        list.push(or_zero(int_at(*i)));
        k += 1.0;
        *i += 1;
    }
    true
}

/// The level's start point (the first point of type [`NAV_START_POINT`]), or `None`. Multiplayer maps carry several,
/// in which case the first is the one to open on. Ports `findStartPoint`.
pub fn find_start_point(nav_points: &[NavPoint]) -> Option<&NavPoint> {
    nav_points.iter().find(|p| p.r#type == NAV_START_POINT)
}
