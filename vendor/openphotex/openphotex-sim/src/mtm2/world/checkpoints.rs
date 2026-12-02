//! Port of `src/sim/mtm2/world/checkpoints.ts`: checkpoints (MONSTER_EXE_ANALYSIS.md §6.2; set up with the level,
//! tested by 0x485af0).
//!
//! - The checkpoints are the SIT's type 6 boxes, in file order. Each has two copies: the gate itself, and a detector
//!   three times as wide and twice as tall (same depth along its axis).
//! - Each tick only the truck's next checkpoint is tested: a sphere pretest |truck - detector| < (detector radius +
//!   truck radius) · 2, then the truck's hull points are swept against the detector box (the truck-against-box test
//!   of §7.3, without the wheels), then the truck's velocity must point along the checkpoint's +z axis.
//! - Crossing the detector forwards counts when the truck also overlaps the gate; otherwise it is a missed checkpoint
//!   (reported once until the next pass).
//! - The split time is the race time minus penetration depth / speed along the axis: the moment the truck actually
//!   crossed.
//!
//! Box geometry: length runs along the box's z axis, width along x, height along y; the stored sizes are full
//! extents. A box with a model (stock checkpoints use ckboxn.bin) takes its size from the model's extents instead of
//! the SIT values (0x5495e0); the caller supplies them. The bounding radius is the half diagonal.

use crate::mtm2::math::{euler_matrix, hypot3};
use crate::mtm2::world::course::Point3;
use serde::Deserialize;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckpointBox {
    /// Centre, world feet.
    pub position: Point3,
    /// theta, phi, psi.
    pub angles: Point3,
    /// Full width (x), height (y), length (z), feet.
    pub size: Point3,
    /// Body-to-world rotation, row-major.
    pub matrix: [f64; 9],
    /// Half diagonal, feet.
    pub radius: f64,
}

/// A checkpoint, as `build_checkpoints` makes it and as the session's init carries it (`checkpointGates`,
/// `race.checkpoints`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mtm2Checkpoint {
    pub index: usize,
    pub gate: CheckpointBox,
    pub detector: CheckpointBox,
}

/// The SIT box fields the checkpoints use (OpenPhotex `SitBox`).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckpointBoxInput {
    #[serde(rename = "type")]
    pub box_type: i32,
    #[serde(default)]
    pub position_ft: Option<[f64; 3]>,
    #[serde(default)]
    pub size_ft: Option<[f64; 3]>,
    #[serde(default)]
    pub theta: f64,
    #[serde(default)]
    pub phi: f64,
    #[serde(default)]
    pub psi: f64,
    #[serde(default)]
    pub model_name: Option<String>,
}

/// A model's full extents in feet, width (x), height (y), length (z), or None if unknown.
pub type ModelExtentsFn<'a> = &'a dyn Fn(&str) -> Option<[f64; 3]>;

pub const CHECKPOINT_TYPE: i32 = 6;
pub const DETECTOR_WIDTH_SCALE: f64 = 3.0;
pub const DETECTOR_HEIGHT_SCALE: f64 = 2.0;
pub const SPHERE_PRETEST_FACTOR: f64 = 2.0;

fn make_box(position: Point3, angles: Point3, size: Point3) -> CheckpointBox {
    let matrix = euler_matrix(angles[0], angles[1], angles[2]);
    let radius = hypot3(size[0] * 0.5, size[1] * 0.5, size[2] * 0.5);
    CheckpointBox { position, angles, size, matrix, radius }
}

/// The checkpoints of a level, from its boxes in file order.
pub fn build_checkpoints(boxes: &[CheckpointBoxInput], model_extents: Option<ModelExtentsFn<'_>>) -> Vec<Mtm2Checkpoint> {
    let mut out = Vec::new();
    for b in boxes {
        if b.box_type != CHECKPOINT_TYPE {
            continue;
        }
        let position = b.position_ft.unwrap_or([0.0; 3]);
        let angles = [b.theta, b.phi, b.psi];
        // SIT order is length, width, height.
        let [mut length, mut width, mut height] = b.size_ft.unwrap_or([64.0; 3]);
        let from_model = match (&b.model_name, model_extents) {
            (Some(name), Some(f)) if !name.is_empty() => f(name),
            _ => None,
        };
        if let Some([w, h, l]) = from_model {
            width = w;
            height = h;
            length = l;
        }
        out.push(Mtm2Checkpoint {
            index: out.len(),
            gate: make_box(position, angles, [width, height, length]),
            detector: make_box(position, angles, [width * DETECTOR_WIDTH_SCALE, height * DETECTOR_HEIGHT_SCALE, length]),
        });
    }
    out
}

/// The sphere pretest against a checkpoint box.
pub fn within_checkpoint_reach(b: &CheckpointBox, truck_pos: &[f64; 3], truck_radius: f64) -> bool {
    let d = hypot3(truck_pos[0] - b.position[0], truck_pos[1] - b.position[1], truck_pos[2] - b.position[2]);
    d < (b.radius + truck_radius) * SPHERE_PRETEST_FACTOR
}

/// A world-frame velocity's component along the checkpoint's axis (+z): positive is forwards.
pub fn speed_through_checkpoint(b: &CheckpointBox, world_velocity: &[f64; 3]) -> f64 {
    let m = &b.matrix;
    m[2] * world_velocity[0] + m[5] * world_velocity[1] + m[8] * world_velocity[2]
}

/// The race time at which the truck crossed, from the penetration depth found this tick.
pub fn checkpoint_crossing_time(race_time: f64, depth: f64, speed_through: f64) -> f64 {
    race_time - depth / speed_through
}

/// Whether a point lies inside a checkpoint box (helper for tests and tools).
pub fn point_in_checkpoint_box(b: &CheckpointBox, p: &[f64; 3]) -> bool {
    let m = &b.matrix;
    let (dx, dy, dz) = (p[0] - b.position[0], p[1] - b.position[1], p[2] - b.position[2]);
    let lx = m[0] * dx + m[3] * dy + m[6] * dz;
    let ly = m[1] * dx + m[4] * dy + m[7] * dz;
    let lz = m[2] * dx + m[5] * dy + m[8] * dz;
    lx.abs() <= b.size[0] / 2.0 && ly.abs() <= b.size[1] / 2.0 && lz.abs() <= b.size[2] / 2.0
}

// Boxes in a checkpoint's footprint (MTM2_PHYSICS.md §14.15; retail 0x552a93..0x552b5e, CP4 0x1403ba223..0x1403ba2dc,
// the same rule). Once the level's boxes and checkpoints are loaded, every box of type 0 whose centre lies in some
// checkpoint gate's footprint becomes type 11. The offset box - gate is turned into the gate's frame (Mᵀ · d) and
// tested against the gate's FULL width on x and FULL length on z, strictly; the height is not tested. Skipped in Summit
// Rumble (race mode 4). A type 11 box is otherwise an ordinary box; only a computer truck's listing reads it
// (`listed_by_computer_truck` in collide/box.rs), and CP4 leaves it out of the .SRF surfaces.
pub const CHECKPOINT_FOOTPRINT_TYPE: i32 = 11;

/// Whether a point lies in a checkpoint gate's footprint, by the game's test above.
pub fn in_checkpoint_footprint(gate: &CheckpointBox, p: &[f64; 3]) -> bool {
    let m = &gate.matrix;
    let (dx, dy, dz) = (p[0] - gate.position[0], p[1] - gate.position[1], p[2] - gate.position[2]);
    let lx = m[0] * dx + m[3] * dy + m[6] * dz;
    let lz = m[2] * dx + m[5] * dy + m[8] * dz;
    lx.abs() < gate.size[0] && lz.abs() < gate.size[2]
}

/// A level box's type after the footprint rule: 11 for a type 0 box whose position lies in any checkpoint's
/// footprint, else its own. The caller skips it in Summit Rumble.
pub fn checkpoint_footprint_type(box_type: i32, position_ft: Option<&[f64; 3]>, checkpoints: &[Mtm2Checkpoint]) -> i32 {
    let Some(p) = position_ft else { return box_type };
    if box_type != 0 {
        return box_type;
    }
    if checkpoints.iter().any(|cp| in_checkpoint_footprint(&cp.gate, p)) { CHECKPOINT_FOOTPRINT_TYPE } else { box_type }
}
