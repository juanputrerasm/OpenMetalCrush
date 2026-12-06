//! Headset mode rules, ported from OpenMTM2 `src/game/vr/` (docs/VR.md).
//!
//! Pure: no IO, no threads, no graphics; builds for wasm32. Everything here works in the game's
//! units (feet, seconds, radians) or tracking space metres where noted.

pub mod budget;
pub mod cab;
pub mod controls;
pub mod hud;
pub mod lobby;
pub mod menu;
pub mod pose;
pub mod seat;
pub mod settings;

/// Scene feet in one tracking metre (OpenMTM2 `shared/scene-frame.js` `FEET_PER_METRE`).
pub const FEET_PER_METRE: f64 = 1.0 / 0.3048;
