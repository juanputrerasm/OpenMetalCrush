//! Port of `src/sim/mtm2/` (its public API is `index.ts`): the Monster Truck Madness 2 simulation, as specified in
//! OpenMTM2's docs/MTM2_PHYSICS.md; see OpenPhotex docs/SIM_MTM2.md.
//!
//! One module per TS file; this root re-exports what `index.ts` exports, with the names in snake_case. State and
//! math are f64 (JavaScript numbers); data the TS keeps in a Float32Array (heights) stays f32. A few JavaScript
//! number rules the TS relies on are kept (`math::max`, `math::min`, `math::js_round`, `math::to_int32`): NaN
//! propagates through min and max, halves round up, positions truncate to 32-bit integers.

// The port keeps the TS's comparisons as written (`!(a < b)` is not `a >= b` with NaN), its long argument lists and
// its index loops over parallel arrays.
#![allow(
    clippy::neg_cmp_op_on_partial_ord,
    clippy::too_many_arguments,
    clippy::needless_range_loop,
    clippy::excessive_precision,
    clippy::approx_constant,
    clippy::manual_range_contains,
    clippy::collapsible_else_if,
    clippy::collapsible_if,
    clippy::nonminimal_bool,
    clippy::type_complexity,
    clippy::module_inception
)]

pub mod collide;
pub mod constants;
pub mod math;
pub mod race;
pub mod time;
pub mod truck;
pub mod world;

/// A TS `RangeError`: an input of the wrong size or shape.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RangeError(pub String);

impl std::fmt::Display for RangeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for RangeError {}

pub use constants::*;
pub use math::*;
pub use time::*;
pub use world::checkpoints::{
    build_checkpoints, checkpoint_crossing_time, checkpoint_footprint_type, in_checkpoint_footprint,
    point_in_checkpoint_box, speed_through_checkpoint, within_checkpoint_reach, CheckpointBox, CheckpointBoxInput,
    ModelExtentsFn, Mtm2Checkpoint, CHECKPOINT_FOOTPRINT_TYPE, CHECKPOINT_TYPE, DETECTOR_HEIGHT_SCALE,
    DETECTOR_WIDTH_SCALE, SPHERE_PRETEST_FACTOR,
};
pub use world::course::*;
pub use world::ground::*;
pub use world::road::*;
pub use world::surface::*;
pub use world::terrain::*;
pub use world::water::*;
pub use world::wrap::*;

pub use truck::autopilot::*;
pub use truck::contacts::{solve_hull_contacts, ContactBody, ContactResult, HullFriction};
pub use truck::controls::*;
pub use truck::damage::*;
pub use truck::drivetrain::*;
pub use truck::dynamics::{
    integrate_orientation, lateral_coefficient, post_step_truck, probe_ground, step_truck, tire_geometry,
    truck_weight, GroundProbe, StepContext,
};
pub use truck::object_support::{in_water_for_sound, object_surface_value, tire_on_object, OBJECT_DRY_SURFACE};
pub use truck::params::*;
pub use truck::recovery::*;
pub use truck::state::*;
pub use truck::traffic::*;
pub use truck::trick::*;
pub use truck::driveline_hook::{DrivelineHook, DrivelineWheel, TruckDriveline};
pub use truck::wheel_hook::{WheelDrive, WheelForce, WheelHook};
pub use truck::water_drag::{fluid_areas, hull_face_water_area, wheel_water_areas, FluidAreas, SPLASH_SPEED};

pub use collide::box_box::collide_boxes;
pub use collide::box_step::{box_inertia, post_step_box, step_box};
pub use collide::edges::{create_edge_state, edge_against_truck, line_distance, EdgeContext, EdgeForces, EdgeObstacle, EdgeState};
pub use collide::moving_object::{ground_box_height_at, step_moving_object, GroundBoxScale};
pub use collide::r#box::*;
pub use collide::ramp::{
    collide_truck_ramp, create_ramp, inside_ramp, ramp_edges, ramp_height_at, ramp_slope_normal, RampSource, SimRamp,
};
pub use collide::top_crush::{
    collide_truck_top_crush, create_top_crush, crush_corners, CrushPart, SimTopCrush, TopCrushContext, TopCrushSource,
};
pub use collide::truck_box::{collide_truck_box, collide_truck_immovable_box, truck_box_separated, BoxTouch};
pub use collide::truck_face::{collide_truck_face, create_face, SimFace, FACE_DEPTH_FT};
pub use collide::truck_pair::ForceMoment;
pub use collide::truck_truck::{collide_trucks, contact_trucks, impact_velocity, TruckBody, TruckContact, TruckContactPoint};

pub use race::race::*;
pub use race::summit::*;
