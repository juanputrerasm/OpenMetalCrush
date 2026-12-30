//! The truck: parameters, state, controls, drivetrain, the step and post-step, hull contacts, water drag, recovery,
//! damage, the autopilot and traffic (`src/sim/mtm2/truck/`).

pub mod autopilot;
pub mod contacts;
pub mod controls;
pub mod damage;
pub mod drivetrain;
pub mod dynamics;
pub mod object_support;
pub mod params;
pub mod recovery;
pub mod state;
pub mod traffic;
pub mod trick;
pub mod water_drag;

pub mod simulation_step;
pub mod simulation;
