//! Rust port of OpenPhotex's simulations (`src/sim/`): `mtm2` first, then `cp4`, MTM1, 4x4 Evolution and CPR.
//!
//! The reference is the behaviour retail MTM2 has (OpenMTM2's `MTM2_PHYSICS.md`) plus OpenMTM2's documented
//! additions (CP4 surface meshes and the rest), not JavaScript's numbers bit for bit. Conformance is checked as
//! behaviour within tolerances: the same scripted drive gives trajectories, lap times and contacts that agree.

pub mod cp4;
pub mod cpr;
pub mod evo;
pub mod mtm2;
