//! Port of `src/sim/mtm2/collide/moving-object.ts`: moving objects (MTM2_PHYSICS.md §14.18): type 10 boxes that
//! slide along their SIT `bvel` every frame, riding on the terrain or on the deck of a ground box they are above,
//! wrapping round the world. TPARK's train is one; any type 10 box moves the same way. For a truck a moving object is
//! an immovable box that stands still where it is each frame.

use crate::mtm2::collide::r#box::SimBox;
use crate::mtm2::math::to_int32;
use crate::mtm2::world::terrain::{ground_height_at, Mtm2Terrain};

/// How a level's ground box grids count height: `step_ft` feet a step (2, MTM2's bytes) over `base_ft`. A track
/// format version 6 world (section 8.3) gives its terrainHeightBase, and a 16-bit layer 1 / terrainHeightStep.
#[derive(Debug, Clone, Copy)]
pub struct GroundBoxScale {
    pub step_ft: f64,
    pub base_ft: f64,
}

impl Default for GroundBoxScale {
    fn default() -> Self {
        GroundBoxScale { step_ft: 2.0, base_ft: 0.0 }
    }
}

/// The height under (x, z) for a body whose centre is at `y` (`0x502350`): a ground box's top when the cell has one
/// whose lower height is below `y`, else the terrain (Snow-aware). `ra0` / `ra1` are the level's lower and upper
/// ground-box heights (2 ft steps; see GroundBoxScale for others). The cell mask and row stride are the terrain's N.
pub fn ground_box_height_at<T: Copy + Into<f64>>(
    terrain: &Mtm2Terrain, ra: Option<(&[T], &[T])>, x: f64, z: f64, y: f64, snow: bool, scale: GroundBoxScale,
) -> f64 {
    if let Some((ra0, ra1)) = ra {
        let n = terrain.cells;
        let m = (n - 1) as i32;
        let GroundBoxScale { step_ft, base_ft } = scale;
        // The game works in 1/256 ft integers, cells 8192 units wide: the cell is (pos >> 13) & (N - 1).
        let (xi, zi, yi) = (to_int32(x * 256.0), to_int32(z * 256.0), to_int32(y * 256.0));
        let (mut col, mut row) = ((xi >> 13) & m, (zi >> 13) & m);
        let at = |g: &[T], r: i32, c: i32| -> f64 { g[r as usize * n + c as usize].into() };
        // On a cell's west (north) edge, a higher neighbouring box top wins.
        if col.wrapping_shl(13) == xi {
            let west = (col - 1) & m;
            if at(ra1, row, col) < at(ra1, row, west) {
                col = west;
            }
        }
        if row.wrapping_shl(13) == zi {
            let north = (row - 1) & m;
            if at(ra1, row, col) < at(ra1, north, col) {
                row = north;
            }
        }
        let (lo, hi) = (at(ra0, row, col), at(ra1, row, col));
        // Lower and upper in the grid's 1/64 ft, against the centre's y in the same units.
        if (base_ft + lo * step_ft) * 64.0 < (yi as f64 / 4.0).trunc() && lo != hi {
            return base_ft + hi * step_ft;
        }
    }
    ground_height_at(terrain, x, z, snow)
}

/// One frame of a moving object (§14.18): along `bvel` on x and z, at half its height above the ground.
pub fn step_moving_object<T: Copy + Into<f64>>(
    b: &mut SimBox, bvel: &[f64; 3], terrain: &Mtm2Terrain, ra: Option<(&[T], &[T])>, dt: f64, snow: bool,
    scale: GroundBoxScale,
) {
    // The world wraps at W = 32 N ft (8192 in retail).
    let world_ft = terrain.cells as f64 * 32.0;
    let mut x = b.pos[0] + bvel[0] * dt;
    let mut z = b.pos[2] + bvel[2] * dt;
    b.pos[1] = ground_box_height_at(terrain, ra, x, z, b.pos[1], snow, scale) + b.half[1];
    if x > world_ft {
        x -= world_ft;
    }
    if x < 0.0 {
        x += world_ft;
    }
    if z > world_ft {
        z -= world_ft;
    }
    if z < 0.0 {
        z += world_ft;
    }
    b.pos[0] = x;
    b.pos[2] = z;
}
