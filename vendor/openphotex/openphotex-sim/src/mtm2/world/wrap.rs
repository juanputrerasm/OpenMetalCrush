//! Port of `src/sim/mtm2/world/wrap.ts`: the world as a torus (OpenMTM2 docs/MONSTER_EXE_ANALYSIS.md, "The wrapping
//! world"): 8192 ft a side, or W = 32 N ft in a track format version 6 world of N cells (section 8.1). Every function
//! takes the world's side, `world_ft` (WORLD_FT, 8192, in retail).
//!
//! The game keeps a truck inside the one world by wrapping its x and z every frame (`0x5559c0`): above 8192 it takes
//! 8192 off, below zero it adds 8192. `wrap_truck` is that. The game takes no distance the short way round, so two
//! things either side of the seam do not meet until one is wrapped across; the pair tests here do take the short way
//! (`wrap_delta`, `with_nearest`), which is the port's: a truck meets the same box from either side of the seam.

use crate::mtm2::truck::state::Mtm2TruckState;

/// A coordinate brought into the world, [0, W).
pub fn wrap_coord(v: f64, world_ft: f64) -> f64 {
    let w = v % world_ft;
    if w < 0.0 { w + world_ft } else { w }
}

/// A difference of two coordinates taken the short way round: in [-W / 2, W / 2).
pub fn wrap_delta(d: f64, world_ft: f64) -> f64 {
    let half = world_ft / 2.0;
    let w = (d + half) % world_ft;
    (if w < 0.0 { w + world_ft } else { w }) - half
}

/// The whole worlds to add to `v` so that it is the copy nearest `to`.
pub fn nearest_shift(v: f64, to: f64, world_ft: f64) -> f64 {
    wrap_delta(v - to, world_ft) - (v - to)
}

/// A negative load position brought into the world (objects, ramps, top-crush cars, course ends): + W, as the game
/// adds 8192.
pub fn wrap_load_coord(v: f64, world_ft: f64) -> f64 {
    if v < 0.0 { v + world_ft } else { v }
}

/// Wrap a truck's position as the game does each frame: x and z alone, a world at a time. Its last position goes with
/// it (the game keeps none; the pair tests here cast rays from it). Returns the `[dx, dz]` added, zeros when it stayed.
pub fn wrap_truck(s: &mut Mtm2TruckState, world_ft: f64) -> [f64; 2] {
    let mut shift = [0.0, 0.0];
    for (k, axis) in [(0usize, 0usize), (1, 2)] {
        if s.pos[axis] > world_ft {
            shift[k] = -world_ft;
        } else if s.pos[axis] < 0.0 {
            shift[k] = world_ft;
        }
        if shift[k] != 0.0 {
            s.pos[axis] += shift[k];
            s.prev_pos[axis] += shift[k];
        }
    }
    shift
}

/// Run `test` with the truck moved by whole worlds to the copy nearest (x, z), then move it back by the same, keeping
/// whatever the test did to it. For a pair test against something that stands across the seam.
pub fn with_nearest<T>(
    s: &mut Mtm2TruckState, x: f64, z: f64, world_ft: f64, test: impl FnOnce(&mut Mtm2TruckState) -> T,
) -> T {
    let dx = nearest_shift(s.pos[0], x, world_ft);
    let dz = nearest_shift(s.pos[2], z, world_ft);
    // `!dx && !dz`: NaN counts as no shift too.
    if (dx == 0.0 || dx.is_nan()) && (dz == 0.0 || dz.is_nan()) {
        return test(s);
    }
    s.pos[0] += dx;
    s.pos[2] += dz;
    s.prev_pos[0] += dx;
    s.prev_pos[2] += dz;
    let out = test(s);
    s.pos[0] -= dx;
    s.pos[2] -= dz;
    s.prev_pos[0] -= dx;
    s.prev_pos[2] -= dz;
    out
}
