//! Port of `src/sim/mtm2/truck/object-support.ts`: water under a tire, and a tire held up by an object.
//!
//! `in_water_for_sound` is the game's own rule (MONSTER_EXE_ANALYSIS.md 12, "Water"; retail 0x41bbd0, kept by
//! Community Patch 4): a truck is in water, for its splash and its in-water loop, when a tire's hub is under the water
//! level, or a tire on the ground stands on water (300) or deep water (1300). Never in Snow. The water level is the
//! one at the hub (a Community Patch 4 lake's, else the track's).
//!
//! `object_surface_value` is NOT the game's: an opt-in host choice (StepContext `dry_on_objects`, OpenMTM2's). The
//! game and both Community Patches read a tire's surface from the terrain under it whatever holds the tire up, so a
//! tire on a bridge over terrain below the water stands on deep water. With the choice on, a tire held up by an object
//! (a box or ground box, a ramp, a Community Patch 4 triangle prop, a top-crush car, an edge) never takes water or
//! deep water from the terrain: it reads 0, Default, the value the game gives the ground it sets apart: full grip, no
//! tire-cut change, no sinking and no water drag. A .SRF face's own type is never water, so it is kept.

use crate::mtm2::collide::ramp::{ramp_height_at, SimRamp};
use crate::mtm2::constants::is_water_type;
use crate::mtm2::truck::state::Mtm2TruckState;
use crate::mtm2::world::ground::Mtm2Ground;
use crate::mtm2::world::surface::surface_type;

/// The surface value a tire held up by an object reads in place of water (Default).
pub const OBJECT_DRY_SURFACE: i32 = 0;

/// Whether a tire on the ground is held up by an object rather than the terrain: its support source (state.rs) is
/// not the terrain's (None reads as the terrain), or a ramp covers the point (ramps raise the ground's height).
pub fn tire_on_object(support_source: Option<i32>, ramps: &[SimRamp], x: f64, z: f64) -> bool {
    if support_source.unwrap_or(1) != 1 {
        return true;
    }
    ramps.iter().any(|r| ramp_height_at(r, x, z).is_some())
}

/// A surface value for a tire held up by an object: water and deep water become Default, the rest is kept.
pub fn object_surface_value(value: i32) -> i32 {
    if value >= 0 && is_water_type(surface_type(value)) { OBJECT_DRY_SURFACE } else { value }
}

/// Whether a truck is in water for its sounds (retail 0x41bbd0, above); `weather` 5 is Snow (0 in the TS default).
pub fn in_water_for_sound(s: &Mtm2TruckState, ground: &dyn Mtm2Ground, weather: i32) -> bool {
    if weather == 5 {
        return false;
    }
    let m = &s.matrix;
    for t in &s.tires {
        if t.on_ground && t.surface >= 0 && is_water_type(surface_type(t.surface)) {
            return true;
        }
        let h = t.hub;
        let x = s.pos[0] + m[0] * h[0] + m[1] * h[1] + m[2] * h[2];
        let y = s.pos[1] + m[3] * h[0] + m[4] * h[1] + m[5] * h[2];
        let z = s.pos[2] + m[6] * h[0] + m[7] * h[1] + m[8] * h[2];
        if let Some(level) = ground.water_level_at(x, z) {
            if y < level {
                return true;
            }
        }
    }
    false
}
