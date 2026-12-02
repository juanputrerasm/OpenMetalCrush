//! Port of `src/sim/mtm2/world/terrain.ts`: the MTM2 terrain the simulation stands on (MTM2_PHYSICS.md §2.1, §2.2).
//!
//! - A 256 × 256 grid of 32 ft cells; the level's `.RAW` heightfield is the grid in file order: corner (row, col) is
//!   byte `row * 256 + col`, worth 2 ft per step. Rows follow z, columns x.
//! - Positions are truncated to 1/256 ft and wrap at 8192 ft.
//! - A track format version 6 world has N = 256 or 512 cells a side (`cells`, section 8.1): the cell mask is N - 1,
//!   the row stride N, a fine grid 4N, and the world wraps at 32 N ft. The 32 ft cell, the checkerboard split and
//!   the triangle rule do not change.
//! - Each cell is two triangles, split along a diagonal that alternates in a checkerboard: when `row + col` is even
//!   the split runs from (row, col) to (row + 1, col + 1), otherwise along the other diagonal. Height is linear
//!   inside the triangle; the normal is the triangle's.
//! - In Snow, ground below the water level is raised to it, flat, so frozen water is drivable.
//!
//! Ramps, ground boxes and object tops are layered on top of this by the world module.

use crate::mtm2::constants::{CELL_FT, HEIGHT_STEP_FT, TERRAIN_CELLS};
use crate::mtm2::math::{hypot3, js_round, to_int32, Vec3};
use crate::mtm2::RangeError;

/// A finer grid over the same world (4x4 Evolution 2's smoothed ground): `cells` per side, each `cell_ft` across,
/// heights in feet, rows along z.
#[derive(Debug, Clone)]
pub struct FineGrid {
    pub cells: usize,
    pub cell_ft: f64,
    pub heights_ft: Vec<f32>,
}

/// Community Patch 4's lakes (WORLD\<stem>.WTR): a 32 ft tile's lake id (0 none) and each id's surface in feet.
#[derive(Debug, Clone)]
pub struct Lakes {
    pub tile_map: Vec<u8>,
    pub level_ft: Vec<f32>,
}

#[derive(Debug, Clone)]
pub struct Mtm2Terrain {
    /// N, cells a side: 256, or 512 in a track format version 6 world.
    pub cells: usize,
    /// The level `.RAW`: N x N height steps, row-major, rows along z.
    pub heights: Vec<u8>,
    /// The water level in feet, or None when the level has no water.
    pub water_level_ft: Option<f64>,
    /// The corner heights in feet, in the same order, for a level whose heightfield is finer than MTM2's 2 ft steps
    /// (CART Precision Racing, 4x4 Evolution). When present it is used and `heights` is not.
    pub heights_ft: Option<Vec<f32>>,
    /// A finer grid that stands in for the coarse one (`FineGrid`).
    pub fine: Option<FineGrid>,
    /// Community Patch 4's lakes: on a lake tile the water level is the lake's, elsewhere the track's.
    pub lakes: Option<Lakes>,
}

const UNITS_PER_FT: f64 = 256.0;
const UNITS_PER_CELL: i32 = 32 * 256; // 0x2000

fn check_cells(cells: usize) -> Result<(), RangeError> {
    if !(cells >= 2 && cells.is_power_of_two()) {
        return Err(RangeError(format!("terrain cells {cells} is not a power of two")));
    }
    Ok(())
}

/// N, the terrain's cells a side.
pub fn terrain_cells(t: &Mtm2Terrain) -> usize {
    t.cells
}

/// W = 32 N, the terrain's world side in feet.
pub fn terrain_world_ft(t: &Mtm2Terrain) -> f64 {
    t.cells as f64 * CELL_FT
}

pub fn create_terrain(heights: Vec<u8>, water_level_ft: Option<f64>, cells: usize) -> Result<Mtm2Terrain, RangeError> {
    check_cells(cells)?;
    if heights.len() != cells * cells {
        return Err(RangeError(format!("terrain needs {} heights, got {}", cells * cells, heights.len())));
    }
    Ok(Mtm2Terrain { cells, heights, water_level_ft, heights_ft: None, fine: None, lakes: None })
}

/// A retail 256-cell terrain (`create_terrain` with the default cells).
pub fn create_terrain_256(heights: Vec<u8>, water_level_ft: Option<f64>) -> Result<Mtm2Terrain, RangeError> {
    create_terrain(heights, water_level_ft, TERRAIN_CELLS)
}

/// A terrain from corner heights in feet (see `Mtm2Terrain::heights_ft`): the same grid, cells and split. `fine_ft`,
/// a square grid of a multiple of N heights a side, is a finer grid over it. `cells` is N (256, or 512 in a track
/// format version 6 world).
pub fn create_terrain_ft(
    heights_ft: Vec<f32>, water_level_ft: Option<f64>, fine_ft: Option<Vec<f32>>, cells: usize,
) -> Result<Mtm2Terrain, RangeError> {
    check_cells(cells)?;
    if heights_ft.len() != cells * cells {
        return Err(RangeError(format!("terrain needs {} heights, got {}", cells * cells, heights_ft.len())));
    }
    let mut t = Mtm2Terrain {
        cells, heights: Vec::new(), water_level_ft, heights_ft: Some(heights_ft), fine: None, lakes: None,
    };
    if let Some(fine) = fine_ft {
        let side = js_round((fine.len() as f64).sqrt()) as usize;
        if side * side != fine.len() || side % cells != 0 {
            return Err(RangeError(format!(
                "a fine grid needs a square multiple of {cells} a side, got {}",
                fine.len()
            )));
        }
        t.fine = Some(FineGrid { cells: side, cell_ft: (CELL_FT * cells as f64) / side as f64, heights_ft: fine });
    }
    Ok(t)
}

/// Give a terrain Community Patch 4 lakes: the .WTR's tile map and each lake id's surface in feet (index 0 unused).
pub fn set_terrain_lakes(t: &mut Mtm2Terrain, tile_map: Vec<u8>, level_ft: Vec<f32>) -> Result<(), RangeError> {
    let n = t.cells;
    if tile_map.len() != n * n {
        return Err(RangeError(format!("a lake tile map has {} tiles", n * n)));
    }
    t.lakes = Some(Lakes { tile_map, level_ft });
    Ok(())
}

/// The lake id (0 none) of the 32 ft tile under (x, z).
pub fn terrain_lake_at(t: &Mtm2Terrain, x: f64, z: f64) -> usize {
    let Some(lakes) = &t.lakes else { return 0 };
    let n = t.cells;
    let m = (n - 1) as i32;
    let col = ((to_int32(x * UNITS_PER_FT) >> 13) & m) as usize;
    let row = ((to_int32(z * UNITS_PER_FT) >> 13) & m) as usize;
    lakes.tile_map[row * n + col] as usize
}

/// The water level at (x, z): a lake's surface on its tiles, else `track_level_ft` (the track's water, None for none).
pub fn terrain_water_level_at(t: &Mtm2Terrain, x: f64, z: f64, track_level_ft: Option<f64>) -> Option<f64> {
    let id = terrain_lake_at(t, x, z);
    if id == 0 {
        return track_level_ft;
    }
    match t.lakes.as_ref().and_then(|l| l.level_ft.get(id)) {
        Some(&v) => Some(v as f64),
        None => track_level_ft,
    }
}

struct Cell {
    h00: f64,
    h01: f64,
    h10: f64,
    h11: f64,
    fx: f64,
    fz: f64,
    main: bool,
}

/// The four corners and fractions of the fine cell under (x, z), and whether it splits along its main diagonal.
fn fine_cell(f: &FineGrid, x: f64, z: f64) -> Cell {
    let m = (f.cells - 1) as i64;
    let (gx, gz) = (x / f.cell_ft, z / f.cell_ft);
    let (c, r) = (gx.floor(), gz.floor());
    let (fx, fz) = (gx - c, gz - r);
    let (ci, ri) = (c as i64, r as i64);
    let h = |rr: i64, cc: i64| f.heights_ft[((rr & m) as usize) * f.cells + (cc & m) as usize] as f64;
    Cell { h00: h(ri, ci), h01: h(ri, ci + 1), h10: h(ri + 1, ci), h11: h(ri + 1, ci + 1), fx, fz, main: ((ri ^ ci) & 1) == 0 }
}

fn corner(t: &Mtm2Terrain, row: i32, col: i32) -> f64 {
    let n = t.cells;
    let m = (n - 1) as i32;
    let i = ((row & m) as usize) * n + (col & m) as usize;
    match &t.heights_ft {
        Some(hf) => hf[i] as f64,
        None => t.heights[i] as f64 * HEIGHT_STEP_FT,
    }
}

/// The cell and in-cell fractions of a position, as the game computes them.
fn locate(x: f64, z: f64, m: i32) -> (i32, i32, f64, f64) {
    let xi = to_int32(x * UNITS_PER_FT);
    let zi = to_int32(z * UNITS_PER_FT);
    (
        (zi >> 13) & m,
        (xi >> 13) & m,
        (xi & (UNITS_PER_CELL - 1)) as f64 / UNITS_PER_CELL as f64,
        (zi & (UNITS_PER_CELL - 1)) as f64 / UNITS_PER_CELL as f64,
    )
}

/// True when the cell at (row, col) splits along (row, col)-(row + 1, col + 1).
pub fn cell_splits_main_diagonal(row: i32, col: i32) -> bool {
    ((row ^ col) & 1) == 0
}

fn coarse_cell(t: &Mtm2Terrain, x: f64, z: f64) -> Cell {
    let (row, col, fx, fz) = locate(x, z, (t.cells - 1) as i32);
    Cell {
        h00: corner(t, row, col),
        h01: corner(t, row, col + 1),
        h10: corner(t, row + 1, col),
        h11: corner(t, row + 1, col + 1),
        fx,
        fz,
        main: cell_splits_main_diagonal(row, col),
    }
}

/// Bare terrain height in feet, without the Snow rule.
pub fn terrain_height_at(t: &Mtm2Terrain, x: f64, z: f64) -> f64 {
    let c = match &t.fine {
        Some(f) => fine_cell(f, x, z),
        None => coarse_cell(t, x, z),
    };
    triangle_at(c.h00, c.h01, c.h10, c.h11, c.fx, c.fz, c.main)
}

/// Height inside a cell's triangle: corners h(row, col), fractions across it, and its split.
fn triangle_at(h00: f64, h01: f64, h10: f64, h11: f64, fx: f64, fz: f64, main: bool) -> f64 {
    if main {
        return if fz < fx {
            h00 + (h01 - h00) * fx + (h11 - h01) * fz
        } else {
            h00 + (h11 - h10) * fx + (h10 - h00) * fz
        };
    }
    if fz < 1.0 - fx {
        h01 + (h00 - h01) * (1.0 - fx) + (h10 - h00) * fz
    } else {
        h01 + (h10 - h11) * (1.0 - fx) + (h11 - h01) * fz
    }
}

/// Ground height with the Snow rule: frozen water carries the trucks.
pub fn ground_height_at(t: &Mtm2Terrain, x: f64, z: f64, snow: bool) -> f64 {
    let h = terrain_height_at(t, x, z);
    if let (true, Some(w)) = (snow, t.water_level_ft) {
        if h < w {
            return w;
        }
    }
    h
}

/// The upward unit normal of the triangle under (x, z), into `out`. Flat over frozen water in Snow.
pub fn ground_normal_at(t: &Mtm2Terrain, x: f64, z: f64, out: &mut Vec3, snow: bool) {
    if let (true, Some(w)) = (snow, t.water_level_ft) {
        if terrain_height_at(t, x, z) < w {
            *out = [0.0, 1.0, 0.0];
            return;
        }
    }
    let (c, side) = match &t.fine {
        Some(f) => (fine_cell(f, x, z), f.cell_ft),
        None => (coarse_cell(t, x, z), CELL_FT),
    };
    let Cell { h00, h01, h10, h11, fx, fz, main } = c;
    // Slopes of the triangle's plane, dh/dx and dh/dz, per cell.
    let (sx, sz) = if main {
        if fz < fx { (h01 - h00, h11 - h01) } else { (h11 - h10, h10 - h00) }
    } else if fz < 1.0 - fx {
        (h01 - h00, h10 - h00)
    } else {
        (h11 - h10, h11 - h01)
    };
    let len = hypot3(sx, side, sz);
    out[0] = -sx / len;
    out[1] = side / len;
    out[2] = -sz / len;
}

/// The normal of `ground_normal_at`, returned.
pub fn ground_normal(t: &Mtm2Terrain, x: f64, z: f64, snow: bool) -> Vec3 {
    let mut out = [0.0, 1.0, 0.0];
    ground_normal_at(t, x, z, &mut out, snow);
    out
}
