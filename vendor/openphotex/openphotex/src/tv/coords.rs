//! Ports `src/tv/coords.ts`: TV-family world coordinates, and `toDataLines`, the line splitter the TV-family text
//! side files share.
//!
//! Terminal Velocity, Fury3 and F!Zone store every map position the same way, in .DEF object placements, .NAV
//! navigation points, .PUP powerup drops and .TDF tunnel mouths alike:
//!
//! ```text
//! X, Z  horizontal, 2^20 units per terrain cell, signed, wrapping on the 256-cell map
//! Y     height, 2^15 units per altitude step (the 0..255 range of the .RAW heightfield)
//! ```
//!
//! Hellbender reuses the side files but not their units: its placements are 16.16 fixed point world units with 8
//! world units per terrain cell, and one heightfield step is half a world unit (see [`hb_placement_to_editor`]).
//!
//! Numbers are JavaScript numbers (`f64`) throughout, as the TS computes them.

use crate::js::{max, parse_int};
use crate::text::{decode_latin1, js_trim};

/// Horizontal units per terrain cell (`1 << 20`). Ports `TV_UNITS_PER_CELL`.
pub const TV_UNITS_PER_CELL: f64 = 1_048_576.0;

/// Vertical units per heightfield altitude step (`1 << 15`). Ports `TV_UNITS_PER_HEIGHT_STEP`.
pub const TV_UNITS_PER_HEIGHT_STEP: f64 = 32_768.0;

/// Editor world units per terrain cell, matching CELL_SIZE in terrain-builder.
const EDITOR_CELL_SIZE: f64 = 64.0;

const HB_FIXED_POINT: f64 = 65536.0;
const HB_WORLD_UNITS_PER_CELL: f64 = 8.0;
const HB_HEIGHT_STEPS_PER_WORLD_UNIT: f64 = 2.0;

/// Converts a raw TV-family (x, y, z) triple to editor space `[x, y, altitude]`: 64 editor units per cell, the
/// horizontal position wrapped on a `grid_size` map (256 when `grid_size` is not positive) and kept exact (not
/// snapped to a cell), the altitude from [`tv_height_to_altitude`]. Ports `tvPlacementToEditor`.
pub fn tv_placement_to_editor(x: f64, y: f64, z: f64, grid_size: f64) -> [f64; 3] {
    let g = if grid_size > 0.0 { grid_size } else { 256.0 };
    let gx = ((x / TV_UNITS_PER_CELL) % g + g) % g;
    let gz = ((z / TV_UNITS_PER_CELL) % g + g) % g;
    [gx * EDITOR_CELL_SIZE, gz * EDITOR_CELL_SIZE, tv_height_to_altitude(y)]
}

/// Converts a raw TV-family Y to a (fractional) heightfield altitude step, clamped at 0. Ports
/// `tvHeightToAltitude`.
pub fn tv_height_to_altitude(y: f64) -> f64 {
    max(0.0, y / TV_UNITS_PER_HEIGHT_STEP)
}

/// Splits a comma-separated integer triple (`parseInt` of each of the first three trimmed parts), or `None` when
/// the line has fewer than three parts or one of them is not a number. `None` input reads as an empty line. Ports
/// `parseIntTriple`.
pub fn parse_int_triple(line: Option<&str>) -> Option<[f64; 3]> {
    let parts: Vec<&str> = line.unwrap_or("").split(',').collect();
    if parts.len() < 3 {
        return None;
    }
    let mut out = [0.0; 3];
    for (slot, part) in out.iter_mut().zip(&parts) {
        let v = parse_int(js_trim(part));
        if v.is_nan() {
            return None;
        }
        *slot = v;
    }
    Some(out)
}

/// The lines of a TV-family text file: decoded as `latin1` (windows-1252), CRLF, LF and lone CR all line breaks,
/// every 0x1A (DOS end of file) removed, each line trimmed as JavaScript's `trim` does. Ports `toDataLines`.
pub fn to_data_lines(bytes: &[u8]) -> Vec<String> {
    let text = decode_latin1(bytes).replace("\r\n", "\n").replace('\r', "\n");
    text.split('\n').map(|line| js_trim(&line.replace('\u{1a}', "")).to_string()).collect()
}

/// Converts a raw Hellbender (x, y, z) triple to editor space `[x, y, altitude]`: 16.16 fixed point world units, 8
/// per cell, wrapped on a `grid_size` map (128 when `grid_size` is not positive); the altitude is not clamped,
/// since Hellbender authors its underground sections below zero. Ports `hbPlacementToEditor`.
pub fn hb_placement_to_editor(x: f64, y: f64, z: f64, grid_size: f64) -> [f64; 3] {
    let g = if grid_size > 0.0 { grid_size } else { 128.0 };
    let cells = HB_FIXED_POINT * HB_WORLD_UNITS_PER_CELL;
    let gx = ((x / cells) % g + g) % g;
    let gz = ((z / cells) % g + g) % g;
    [gx * EDITOR_CELL_SIZE, gz * EDITOR_CELL_SIZE, (y / HB_FIXED_POINT) * HB_HEIGHT_STEPS_PER_WORLD_UNIT]
}

/// Converts a side-file placement for whichever game wrote it: `origin` `"HB"` reads the Hellbender scale, anything
/// else the TV/F3 one. Picked by origin, never sniffed from the values. Ports `placementToEditor`.
pub fn placement_to_editor(x: f64, y: f64, z: f64, grid_size: f64, origin: &str) -> [f64; 3] {
    if origin == "HB" {
        hb_placement_to_editor(x, y, z, grid_size)
    } else {
        tv_placement_to_editor(x, y, z, grid_size)
    }
}
