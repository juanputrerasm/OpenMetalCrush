//! The race session: OpenMTM2's `src/worker/sim-worker.js` (`createSession`) and the `src/game` modules it steps
//! (computer drivers, recovery, helicopter, course routes, drag and CPX races), over `openphotex-sim`.
//!
//! Pure and single threaded: the app runs it on its own thread at a fixed 1/60 s. Checked against OpenMTM2's own
//! session on the reference tracks (`tools/sim-traces.mjs`, `tests/sim_traces.rs`) within tolerances.

// The ports keep the JS's comparisons as written (`!(a < b)` is not `a >= b` with NaN), its index loops over parallel
// arrays and its long argument lists.
#![allow(
    clippy::neg_cmp_op_on_partial_ord,
    clippy::needless_range_loop,
    clippy::too_many_arguments,
    clippy::manual_range_contains,
    clippy::nonminimal_bool,
    clippy::collapsible_if,
    clippy::collapsible_else_if,
    clippy::type_complexity,
    clippy::unnecessary_map_or
)]

pub mod ai_speed;
pub mod box_pairs;
pub mod course_ground;
pub mod course_repair;
pub mod course_torus;
pub mod course_route;
pub mod cp4_limits;
pub mod cp4_shift;
pub mod cp4_sync;
pub mod cpr_anchors;
pub mod cpr_driver;
pub mod cpu_control;
pub mod cpu_pace;
pub mod cpx_rules;
pub mod cpx_walls;
pub mod drag_race;
pub mod evo_driver;
pub mod evo_paths;
pub mod extensions;
pub mod heli_flight;
pub mod imported_mutators;
pub mod init;
pub mod loading_bar;
pub mod miss_hold;
pub mod mesh_ground;
pub mod obstacle_avoid;
pub mod racer_recovery;
pub mod rumble_ai;
pub mod session;
pub mod truck_scale;
pub mod sound_model;
pub mod spawn_ground;
pub mod timing;
pub mod trace;
pub mod truck_parts;

pub use init::SessionInit;
pub use session::{Session, SessionError, StepInput};

/// The fixed step, seconds (sim-worker.js `STEP`).
pub const STEP: f64 = 1.0 / 60.0;
/// The most simulated time one tick catches up, seconds (sim-worker.js `MAX_CATCH_UP`).
pub const MAX_CATCH_UP: f64 = 0.25;
