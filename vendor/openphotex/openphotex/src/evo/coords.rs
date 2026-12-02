//! Ports `src/evo/coords.ts`: 4x4 Evolution world space. Y up; a cell is 32 units (feet), heights are
//! `uint16LE / 32`, the grid is indexed `x + z * 256`, and the .LVL water height is in half units.

pub const EVO_CELL_SIZE: f64 = 32.0;
pub const EVO_HEIGHT_DIVISOR: f64 = 32.0;
pub const EVO_WATER_HEIGHT_DIVISOR: f64 = 2.0;
pub const EVO_GRID_SIZE: usize = 256;
pub const EVO_WORLD_SIZE: f64 = EVO_GRID_SIZE as f64 * EVO_CELL_SIZE;

/// Terrain height at a grid cell, clamped to the grid. `evoHeightAtCell`.
pub fn evo_height_at_cell(raw: Option<&[u8]>, grid_x: f64, grid_z: f64) -> f64 {
    let Some(raw) = raw else { return 0.0 };
    let last = (EVO_GRID_SIZE - 1) as i32;
    let x = crate::js::to_int32(grid_x).clamp(0, last) as usize;
    let z = crate::js::to_int32(grid_z).clamp(0, last) as usize;
    let at = (x + z * EVO_GRID_SIZE) * 2;
    let lo = *raw.get(at).unwrap_or(&0) as u32;
    let hi = *raw.get(at + 1).unwrap_or(&0) as u32;
    (lo | (hi << 8)) as f64 / EVO_HEIGHT_DIVISOR
}

/// Terrain height under a world (x, z), bilinearly sampled. `evoHeightAt`.
pub fn evo_height_at(raw: Option<&[u8]>, world_x: f64, world_z: f64) -> f64 {
    let gx = world_x / EVO_CELL_SIZE;
    let gz = world_z / EVO_CELL_SIZE;
    let (x0, z0) = (gx.floor(), gz.floor());
    let (fx, fz) = (gx - x0, gz - z0);
    let h00 = evo_height_at_cell(raw, x0, z0);
    let h10 = evo_height_at_cell(raw, x0 + 1.0, z0);
    let h01 = evo_height_at_cell(raw, x0, z0 + 1.0);
    let h11 = evo_height_at_cell(raw, x0 + 1.0, z0 + 1.0);
    h00 * (1.0 - fx) * (1.0 - fz) + h10 * fx * (1.0 - fz) + h01 * (1.0 - fx) * fz + h11 * fx * fz
}
