//! Port of `src/sim/mtm2/collide/box.ts`: box objects for collisions (MTM2_PHYSICS.md §7.3, §14.14).
//!
//! A box is centred on its position, with half extents along its own x, y and z, a rotation (body to world,
//! row-major, like the truck's) and a world velocity. A mass of 0 is immovable. Ground boxes are rebuilt around each
//! truck every frame from the level's .RA0 / .RA1 layers.

use crate::cp4::coll_shape::CollShape;
use crate::cp4::kf_shape::KfTracker;
use crate::mtm2::math::{euler_matrix, hypot3, max, min, to_int32};
use crate::mtm2::world::wrap::wrap_coord;
use crate::mtm2::RangeError;
use serde::Deserialize;
use std::sync::Arc;

/// Community Patch 4's support-cylinder hold (CP4_EXE_ANALYSIS.md 11.5) a box keeps for one tire.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hold {
    pub normal: [f64; 3],
    pub penetration: f64,
    pub pos: [f64; 3],
    pub ticks: f64,
}

#[derive(Debug, Clone)]
pub struct SimBox {
    pub pos: [f64; 3],
    /// Body-to-world rotation, row-major.
    pub matrix: [f64; 9],
    /// World velocity (the game's ivel).
    pub vel: [f64; 3],
    /// Half extents along the box's x, y, z.
    pub half: [f64; 3],
    /// Slugs; 0 = immovable.
    pub mass: f64,
    /// Bounding sphere radius.
    pub radius: f64,
    /// The SIT box type, for a level box (-1 for a ground box).
    pub box_type: i32,
    /// Stepped as a rigid body once something moves it: any mass above 0 (§14.15, §14.16).
    pub dynamic: bool,
    /// Body velocity, rates (p, q, r) and angles (theta, phi, psi).
    pub bvel: [f64; 3],
    pub rates: [f64; 3],
    pub euler: [f64; 3],
    /// The pair tests' force and moment on the box, box axes; used and cleared by its step.
    pub force: [f64; 3],
    pub moment: [f64; 3],
    /// The 8 corners (body feet, the game's order) and their stored contacts (§14.16).
    pub points: [f64; 24],
    pub depths: [f64; 8],
    pub normals: [f64; 24],
    /// Corners the last post-step pushed out (the contact solver runs only when it is not 0).
    pub contact_count: u32,
    pub impact_force: f64,
    /// Community Patch 4 (CP4_EXE_ANALYSIS.md 11.2): the model's triangles in the box frame, shared between the boxes
    /// of one model. Read only under rules with `collision_mode` 1.
    pub shape: Option<Arc<CollShape>>,
    /// A ground box (RA0/RA1), which always stays classic.
    pub ground: bool,
    /// Community Patch 4: one of the level's surface boxes (a static model with a .SRF, CP4_EXE_ANALYSIS.md 5), as
    /// `cp4::surface_mesh::register_surface_boxes` marks them. A tire on one gets beta 0.54 hotfix 4's full support (21).
    pub surface_box: bool,
    /// Under `Mtm2Rules::box_loops`: the sides of a flat box that face into a loop it is part of (`mark_box_loops`).
    pub loop_sides: Option<crate::cp4::box_loops::LoopSides>,
    /// Under `Mtm2Rules::sunk_props`: what of each corner's depth in the ground is left alone.
    pub sunk: Sunk,
    /// Under `Mtm2Rules::hit_spin`: where the model puts the prop's weight; whether a push has it turn about that point
    /// in its next step; and how fast it still turns about the vertical, rad/s.
    pub mass_point: Option<MassPoint>,
    pub cog_on: bool,
    pub spin: f64,
    /// The support cylinder's hold slots (11.5), by tire. The TS keeps them in a WeakMap keyed by the box and the
    /// tire object; here the box keeps them, keyed by the tire's address (see `cp4::truck_tri`).
    pub holds: Vec<(usize, Hold)>,
    /// Community Patch 4 beta 0.54 hotfix 2's entry trackers on a keyframed shape (CP4_EXE_ANALYSIS.md 20.6), by truck
    /// and then by probe (0 the reference point, 1..12 the hull points, 13..16 the hubs) in the order first tracked.
    /// The TS keeps them in WeakMaps keyed by the truck state and the box; here the box keeps them, keyed by the truck
    /// state's address, as `holds`.
    pub kf_trackers: Vec<(usize, Vec<(u32, KfTracker)>)>,
}

/// A prop's centre of gravity (box axes, ft from the centre) and the factor on its inertias.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MassPoint {
    pub at: [f64; 3],
    pub spin: f64,
}

/// A sunk prop's state (`Mtm2Rules::sunk_props`; the TS keeps `sunk` undefined, an object or null).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Sunk {
    /// Not looked at yet: the box has had no post-step.
    #[default]
    Unknown,
    /// How deep each corner may still stay in the ground, ft, and where it was after the last post-step (world).
    Corners { allow: [f64; 8], at: [f64; 24] },
    /// No corner is sunk.
    Free,
}

/// The corner order of the game's box setup (§14.15).
const CORNERS: [[f64; 3]; 8] = [
    [-1.0, -1.0, 1.0], [1.0, -1.0, 1.0], [-1.0, 1.0, 1.0], [1.0, 1.0, 1.0],
    [-1.0, 1.0, -1.0], [1.0, 1.0, -1.0], [-1.0, -1.0, -1.0], [1.0, -1.0, -1.0],
];

/// A box from its centre, full sizes (x, y, z), mass (0 in the TS default) and angles (theta, phi, psi).
pub fn create_box(pos: &[f64; 3], size: &[f64; 3], mass: f64, angles: &[f64; 3]) -> SimBox {
    let half = [size[0] * 0.5, size[1] * 0.5, size[2] * 0.5];
    let matrix = euler_matrix(angles[0], angles[1], angles[2]);
    let mut points = [0.0; 24];
    for (i, c) in CORNERS.iter().enumerate() {
        points[i * 3..i * 3 + 3].copy_from_slice(&[c[0] * half[0], c[1] * half[1], c[2] * half[2]]);
    }
    let mut normals = [0.0; 24];
    for i in 0..8 {
        normals[i * 3 + 1] = 1.0;
    }
    SimBox {
        pos: *pos,
        matrix,
        vel: [0.0; 3],
        half,
        mass,
        radius: hypot3(half[0], half[1], half[2]),
        box_type: -1,
        dynamic: mass > 0.0,
        bvel: [0.0; 3],
        rates: [0.0; 3],
        euler: *angles,
        force: [0.0; 3],
        moment: [0.0; 3],
        points,
        depths: [-9999.0; 8],
        normals,
        contact_count: 0,
        impact_force: 0.0,
        shape: None,
        ground: false,
        surface_box: false,
        loop_sides: None,
        sunk: Sunk::Unknown,
        mass_point: None,
        cog_on: false,
        spin: 0.0,
        holds: Vec::new(),
        kf_trackers: Vec::new(),
    }
}

/// The level box fields this module reads (a parsed SIT box, or the session's init `boxes` entry, has them all).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LevelBoxSource {
    #[serde(default)]
    pub position_ft: Option<[f64; 3]>,
    #[serde(default)]
    pub theta: f64,
    #[serde(default)]
    pub phi: f64,
    #[serde(default)]
    pub psi: f64,
    /// Length (z), width (x), height (y), feet.
    #[serde(default)]
    pub size_ft: Option<[f64; 3]>,
    #[serde(default)]
    pub mass: f64,
    #[serde(rename = "type", default)]
    pub box_type: i32,
    #[serde(default)]
    pub priority: Option<f64>,
    /// The model's MPHY record (`BinModel::physics`), if it has one.
    #[serde(default)]
    pub physics: Option<LevelBoxPhysics>,
}

/// A model's MPHY record: its centre of gravity in feet from the model's origin, and the factor on its inertias.
#[derive(Debug, Clone, Copy, PartialEq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LevelBoxPhysics {
    #[serde(default)]
    pub center_ft: Option<[f64; 3]>,
    #[serde(default)]
    pub spin: Option<f64>,
}

/// A model's vertex bounds in feet, game frame.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct ModelBounds {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

/// Checkpoints (6), type 7 and camera-facing billboards (8) never collide (§14.15).
const NON_COLLIDING_TYPES: [i32; 3] = [6, 7, 8];

/// Whether a level box is a collision object at a MONSTER.INI detail level (§14.15; 2 in the TS default).
pub fn level_box_collides(box_type: i32, priority: Option<f64>, detail_level: f64) -> bool {
    !NON_COLLIDING_TYPES.contains(&box_type) && priority.unwrap_or(0.0) <= detail_level
}

/// Whether a truck that is not the player's own brings a box into the frame's object list by being near it (§14.15;
/// retail 0x554802..0x554844, CP4 0x1403b39c0..0x1403b3a10, the same rule): not a box in a checkpoint's footprint
/// (type 11) nor a box with no model, unless the count at `[0x646c40] + 0xc` (believed to be a network game's other
/// drivers) is at least 1. The player's truck, ramps and listed boxes bring in every box; once listed, a box meets
/// every truck.
pub fn listed_by_computer_truck(box_type: i32, has_model: bool, network_drivers: f64) -> bool {
    network_drivers >= 1.0 || (box_type != 11 && has_model)
}

/// How much of the box's half size its centre of gravity may be off the centre.
const MASS_POINT_REACH: f64 = 0.95;

/// Where a pushable box's model puts its weight (Community Patch 4 beta 0.56, 0x14031ad20): from the middle of the
/// model's bounds, inside the box. None without a record or a model, for a box with no mass, and for types 10, 13
/// and 14.
fn mass_point_of(b: &LevelBoxSource, bounds: Option<&ModelBounds>, half: &[f64; 3]) -> Option<MassPoint> {
    let (physics, bd) = (b.physics?, bounds?);
    if !(b.mass > 0.0) || matches!(b.box_type, 10 | 13 | 14) {
        return None;
    }
    let mut at = [0.0; 3];
    if let Some(c) = physics.center_ft {
        for k in 0..3 {
            let reach = half[k] * MASS_POINT_REACH;
            at[k] = max(-reach, min(c[k] - (bd.min[k] + bd.max[k]) * 0.5, reach));
        }
    }
    Some(MassPoint { at, spin: physics.spin.unwrap_or(1.0) })
}

/// A level box as a collision object (§14.15): centred on its position, rotated by its angles, sized by its model's
/// vertex bounds when it has a model (else the SIT's sizes). Camera-facing types 8 and 9 take the larger of length
/// and width for both, halved. None without a position.
pub fn create_level_box(b: &LevelBoxSource, bounds: Option<&ModelBounds>) -> Option<SimBox> {
    let pos = b.position_ft?;
    let (mut width, height, mut length);
    if let Some(bd) = bounds {
        width = bd.max[0] - bd.min[0];
        height = bd.max[1] - bd.min[1];
        length = bd.max[2] - bd.min[2];
    } else {
        let s = b.size_ft.unwrap_or([0.0; 3]);
        length = s[0];
        width = s[1];
        height = s[2];
    }
    if b.box_type == 8 || b.box_type == 9 {
        let side = max(length, width) * 0.5;
        length = side;
        width = side;
    }
    let mut out = create_box(&pos, &[width, height, length], b.mass, &[b.theta, b.phi, b.psi]);
    out.box_type = b.box_type;
    out.mass_point = mass_point_of(b, bounds, &out.half);
    Some(out)
}

/// For a truck of `truck_mass` slugs, a box is pushable only when 0 < mass < truck_mass (§7.3).
pub fn box_is_immovable_for(box_mass: f64, truck_mass: f64) -> bool {
    !(box_mass > 0.0 && box_mass < truck_mass)
}

pub const GROUND_BOX_CELL_FT: f64 = 32.0;
pub const MAX_GROUND_BOXES: usize = 600;

/// The ground boxes around a point (§14.14): every cell of the 3 x 3 around it whose lower (`ra0`) and upper (`ra1`)
/// heights differ, appended to `out`. Heights are 2 ft steps; neighbours wrap at the map edge. Each box is placed
/// beside the point, whichever side of the edge its cell is on (the port's: the game places it by its own cell, a
/// world away from a truck at the other edge). Every face is solid, as in the game: a wheel climbs onto a box only
/// when its hub was above the top the step before (§14.14 step 3), so a step taller than the hub is a wall.
/// `step_ft` is the feet to a height step (2 in MTM2; Hellbender's are 1.5). A track format version 6 world passes its
/// cells (N, 256 or 512) and its terrain base in feet; a 16-bit layer passes its u16 grids with `step_ft` 1 / step
/// (section 8.3: base + 2 * byte, or base + value / step). Fails ("Too many ground boxes.") past MAX_GROUND_BOXES.
pub fn ground_boxes_around<T: Copy + Into<f64>>(
    ra0: &[T], ra1: &[T], x: f64, z: f64, out: &mut Vec<SimBox>, step_ft: f64, cells: usize, base_ft: f64,
) -> Result<(), RangeError> {
    let m = (cells - 1) as i32;
    let col = (to_int32(x * 256.0) >> 13) & m;
    let row = (to_int32(z * 256.0) >> 13) & m;
    // Where the point's own copy of the world begins. A neighbouring cell across the map's edge is read wrapped, as in
    // the game, but its box is placed beside the point.
    let world_ft = cells as f64 * GROUND_BOX_CELL_FT;
    let base_x = x - wrap_coord(x, world_ft);
    let base_z = z - wrap_coord(z, world_ft);
    for dc in -1..=1 {
        for dr in -1..=1 {
            let (c, r) = ((col + dc) & m, (row + dr) & m);
            let i = r as usize * cells + c as usize;
            let lo = base_ft + ra0[i].into() * step_ft;
            let hi = base_ft + ra1[i].into() * step_ft;
            if lo == hi {
                continue;
            }
            let h = hi - lo;
            // The game's centre is in whole feet (its steps are 2 ft); a level of another step keeps the true middle.
            let b = create_box(
                &[
                    base_x + (col + dc) as f64 * GROUND_BOX_CELL_FT + 16.0,
                    lo + if step_ft == 2.0 { (h / 2.0).trunc() } else { h / 2.0 },
                    base_z + (row + dr) as f64 * GROUND_BOX_CELL_FT + 16.0,
                ],
                &[GROUND_BOX_CELL_FT, h, GROUND_BOX_CELL_FT],
                0.0,
                &[0.0; 3],
            );
            out.push(b);
            if out.len() > MAX_GROUND_BOXES {
                return Err(RangeError("Too many ground boxes.".into()));
            }
        }
    }
    Ok(())
}
