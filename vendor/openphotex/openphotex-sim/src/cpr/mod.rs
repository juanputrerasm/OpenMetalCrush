//! Port of `src/sim/cpr/index.ts`: CART Precision Racing's car model (OpenMTM2 docs/CPR_PHYSICS.md 16.2): CPR's
//! forces on MTM2's world, contacts, integration and post-step, as `evo` is. See step.rs for what is the game's and
//! what is the port's.
//!
//! As in `evo`, `CprTruckParams` and `CprTruckState` hold MTM2's params and state as `base` (and deref to them)
//! beside their `cpr` part.

// The port keeps the TS's comparisons as written, its long argument lists and its index loops, as mtm2 does.
#![allow(
    clippy::neg_cmp_op_on_partial_ord,
    clippy::too_many_arguments,
    clippy::needless_range_loop,
    clippy::excessive_precision,
    clippy::manual_range_contains,
    clippy::collapsible_else_if,
    clippy::collapsible_if,
    clippy::nonminimal_bool
)]

pub mod rules;
pub mod step;

pub use rules::*;
pub use step::*;

pub use crate::mtm2::truck::dynamics::post_step_truck as post_step_cpr_truck;
