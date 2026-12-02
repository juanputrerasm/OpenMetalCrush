//! Port of `src/sim/evo/index.ts`: the 4x4 Evolution 1 and 2 vehicle model, as specified in OpenMTM2's
//! docs/EVO2_PHYSICS.md. It runs on the MTM2 simulation's world, collisions and post-step (`mtm2`); see OpenPhotex
//! docs/SIM_EVO.md.
//!
//! One module per TS file; this root re-exports what `index.ts` exports, with the names in snake_case. The TS
//! extends MTM2's params and state objects with an `evo` member; here `EvoTruckParams` and `EvoTruckState` hold
//! MTM2's as `base` (and deref to it) beside their `evo` part, so every `mtm2` function takes `&p.base` and
//! `&mut s.base`.

// The port keeps the TS's comparisons as written (`!(a < b)` is not `a >= b` with NaN), its long argument lists and
// its index loops over parallel arrays, as mtm2 does.
#![allow(
    clippy::neg_cmp_op_on_partial_ord,
    clippy::too_many_arguments,
    clippy::needless_range_loop,
    clippy::excessive_precision,
    clippy::manual_range_contains,
    clippy::collapsible_else_if,
    clippy::collapsible_if,
    clippy::nonminimal_bool,
    clippy::type_complexity
)]

pub mod driveline;
pub mod ground;
pub mod params;
pub mod rules;
pub mod spec;
pub mod step;

pub use driveline::*;
pub use ground::*;
pub use params::*;
pub use rules::*;
pub use spec::*;
pub use step::*;

pub use crate::mtm2::truck::dynamics::post_step_truck as post_step_evo_truck;
