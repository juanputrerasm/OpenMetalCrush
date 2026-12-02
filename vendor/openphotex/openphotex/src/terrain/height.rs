//! Ports `src/terrain/height.ts`: one terrain RAW sample as a legacy height, and heights inside a cell.
//!
//! Every heightfield reader goes through here, so the grid's encoding is decided once. MTM1, MTM2, TV, Fury3 and
//! Hellbender store one unsigned byte per cell, a whole legacy height step. CART Precision Racing stores uint16 LE
//! 10.6 fixed point (raw16 / 64); 4x4 Evolution uint16 LE 11.5 (raw16 / 32). Both 16-bit formats are the same size,
//! so a loader that knows its format sets `height_divisor`; `height_unit_scale` is canonical (MTM, 2 ft) steps per
//! native step (CPR 2). See the TS file for the evidence behind each number.

use serde::Serialize;

/// CPR terrain: uint16LE / 64.0, 10.6 fixed point, giving CPR native steps.
pub const CPR_HEIGHT_DIVISOR: f64 = 64.0;
/// CPR SIT/TRK altitude (feet) per CPR native step: trkAltitude / 4 == raw16 / 64.
pub const CPR_ALTITUDE_DIVISOR: f64 = 4.0;
/// Canonical (MTM, 2 ft) legacy steps per CPR native (4 ft) step.
pub const CPR_HEIGHT_UNIT_SCALE: f64 = 2.0;
/// Feet of SIT or TRK altitude per canonical legacy step, for every SIT-family game.
pub const LEGACY_ALTITUDE_DIVISOR: f64 = CPR_ALTITUDE_DIVISOR / CPR_HEIGHT_UNIT_SCALE;

/// `raw[off] ?? 0`.
fn byte_at(raw: &[u8], off: f64) -> f64 {
    if off >= 0.0 && off.fract() == 0.0 && off < raw.len() as f64 { raw[off as usize] as f64 } else { 0.0 }
}

/// One RAW sample at byte offset `off`, as a legacy height. `decodeHeightSample`.
pub fn decode_height_sample(raw: &[u8], off: f64, bytes_per_cell: f64, height_divisor: Option<f64>, height_unit_scale: f64) -> f64 {
    if bytes_per_cell == 1.0 {
        return byte_at(raw, off);
    }
    let raw16 = byte_at(raw, off) + byte_at(raw, off + 1.0) * 256.0;
    match height_divisor {
        Some(d) if d != 0.0 && !d.is_nan() => {
            let scale = if height_unit_scale == 0.0 || height_unit_scale.is_nan() { 1.0 } else { height_unit_scale };
            (raw16 / d) * scale
        }
        _ => legacy_whole_height16(raw16),
    }
}

/// Compatibility reading for a 16-bit grid whose loader declared no encoding (JTraxx `sampleLegacyHeightWhole`): a
/// zero high byte is an 8-bit height stored two bytes wide, anything else 10.6 fixed point floored to a whole step.
/// `legacyWholeHeight16`.
pub fn legacy_whole_height16(raw16: f64) -> f64 {
    if raw16 < 256.0 {
        return raw16;
    }
    (crate::js::to_uint32(raw16) >> 6) as f64
}

/// How a heightfield grid encodes its samples. `HeightGrid`; each field defaults as the TS does (256, 1, none, 1).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HeightGrid {
    pub grid_size: Option<f64>,
    pub raw_bytes_per_cell: Option<f64>,
    pub height_divisor: Option<f64>,
    pub height_unit_scale: Option<f64>,
}

/// The legacy height at grid corner (cx, cz), clamped to the grid; 0 without `raw`. `heightAtCell`.
pub fn height_at_cell(terrain: Option<&HeightGrid>, raw: Option<&[u8]>, cx: f64, cz: f64) -> f64 {
    let Some(raw) = raw else { return 0.0 };
    let grid_size = terrain.and_then(|t| t.grid_size).unwrap_or(256.0);
    let clamp = |c: f64| if c < 0.0 { 0.0 } else if c > grid_size - 1.0 { grid_size - 1.0 } else { c };
    let (x, z) = (clamp(cx), clamp(cz));
    let bytes_per_cell = terrain.and_then(|t| t.raw_bytes_per_cell).unwrap_or(1.0);
    decode_height_sample(
        raw,
        (x + z * grid_size) * bytes_per_cell,
        bytes_per_cell,
        terrain.and_then(|t| t.height_divisor),
        terrain.and_then(|t| t.height_unit_scale).unwrap_or(1.0),
    )
}

/// Which diagonal splits each terrain cell. `CellSplit`: "fixed" (every cell from (cx, cz) to (cx + 1, cz + 1)) or
/// "checkerboard" (the other diagonal where cx + cz is odd: CPR, TV, Fury3, Hellbender).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum CellSplit {
    #[default]
    Fixed,
    Checkerboard,
}

/// The height at fractions (fx, fz) of a cell with corner heights h00 (cx, cz), h10 (cx + 1, cz), h11 and h01, on
/// its triangle. `other_diagonal` is true for a cell split from (cx + 1, cz) to (cx, cz + 1). `cellTriangleHeight`.
pub fn cell_triangle_height(h00: f64, h10: f64, h11: f64, h01: f64, fx: f64, fz: f64, other_diagonal: bool) -> f64 {
    if !other_diagonal {
        return if fx >= fz {
            h00 + fx * (h10 - h00) + fz * (h11 - h10)
        } else {
            h00 + fz * (h01 - h00) + fx * (h11 - h01)
        };
    }
    if fx + fz <= 1.0 {
        h00 + fx * (h10 - h00) + fz * (h01 - h00)
    } else {
        h11 + (1.0 - fx) * (h01 - h11) + (1.0 - fz) * (h10 - h11)
    }
}

/// True when cell (cx, cz) is split along (cx + 1, cz) to (cx, cz + 1) under `split`. `cellUsesOtherDiagonal`.
pub fn cell_uses_other_diagonal(cx: f64, cz: f64, split: CellSplit) -> bool {
    split == CellSplit::Checkerboard && crate::js::to_int32(cx + cz) & 1 == 1
}

/// The legacy height at a point (x, z) in cells, on the triangles of its cell; corners clamped. `heightAtPoint`.
pub fn height_at_point(terrain: Option<&HeightGrid>, raw: Option<&[u8]>, x: f64, z: f64, split: CellSplit) -> f64 {
    if raw.is_none() {
        return 0.0;
    }
    let (cx, cz) = (x.floor(), z.floor());
    let h00 = height_at_cell(terrain, raw, cx, cz);
    let h10 = height_at_cell(terrain, raw, cx + 1.0, cz);
    let h11 = height_at_cell(terrain, raw, cx + 1.0, cz + 1.0);
    let h01 = height_at_cell(terrain, raw, cx, cz + 1.0);
    cell_triangle_height(h00, h10, h11, h01, x - cx, z - cz, cell_uses_other_diagonal(cx, cz, split))
}
