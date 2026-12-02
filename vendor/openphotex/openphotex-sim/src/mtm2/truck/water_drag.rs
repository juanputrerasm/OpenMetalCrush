//! Port of `src/sim/mtm2/truck/water-drag.ts`: the fluid areas behind the drag (MTM2_PHYSICS.md §14.7.1).
//!
//! Each body axis gets `rho_a`: the density times the area facing that axis. Submerged wheels and hull faces count at
//! their surface's density (water 0.15); what is left of the aero area counts at the air's. The game also sums water
//! moments about the CG, but never applies them, so they are not computed here.

use crate::mtm2::constants::{AIR_DENSITY, TRUCK, WATER_DRAG_DENSITY};
use crate::mtm2::math::{hypot3, max, min, to_world};
use crate::mtm2::truck::params::Mtm2TruckParams;
use crate::mtm2::truck::state::Mtm2TruckState;
use crate::mtm2::world::ground::Mtm2Ground;
use crate::mtm2::world::surface::{surface_drag_density, surface_type};
use std::f64::consts::PI;

/// Speed above which entering water splashes, ft/s.
pub const SPLASH_SPEED: f64 = 14.67;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FluidAreas {
    /// Density times area, per body axis.
    pub rho_a: [f64; 3],
    /// Water was met fast enough to splash.
    pub splash: bool,
}

/// A wheel's areas in water `depth` deep, `[side (x), under (y), front (z)]`; zero when dry. The depth counts up to
/// the wheel's diameter.
pub fn wheel_water_areas(depth: f64, radius: f64, width: f64) -> [f64; 3] {
    if !(depth > 0.0) {
        return [0.0; 3];
    }
    let d = min(depth, radius * 2.0);
    let off = radius - d;
    let a = min(1.0, off.abs() / radius).acos();
    let chord = a.sin() * radius * 2.0;
    let mut side = a * 0.5 * radius * radius * 2.0 - chord * off.abs() * 0.5;
    let mut under = chord * width;
    if off < 0.0 {
        under = width * radius * 2.0;
        side = radius * radius * PI - side;
    }
    [side, under, d * width]
}

/// The density of the surface at a world point (§14.7.1).
fn density_at(ground: &dyn Mtm2Ground, x: f64, y: f64, z: f64) -> f64 {
    surface_drag_density(surface_type(ground.surface(x, y, z)), ground.rules().map(|r| r.water_drag_density))
}

/// The submerged area of one hull face. `corners` are hull point numbers (1-12) in the game's order, `axis` the body
/// axis the face faces. Returns the area and the density at its first wet corner (0 when dry).
pub fn hull_face_water_area(s: &Mtm2TruckState, ground: &dyn Mtm2Ground, corners: &[usize; 4], axis: usize) -> (f64, f64) {
    let idx = corners.map(|n| n - 1);
    let wet = idx.map(|j| s.water_depths[j] > 0.0);
    if !wet.iter().any(|&w| w) {
        return (0.0, 0.0);
    }
    let (pp, nn, ww) = (&s.points, &s.normals, &s.water_depths);
    let (u, v) = match axis {
        0 => (1, 2),
        1 => (0, 2),
        _ => (0, 1),
    };
    // The sign pointing from a corner back toward the body centre along an axis.
    let inward = |j: usize, k: usize| if pp[j * 3 + k] > 0.0 { -1.0 } else { 1.0 };
    let leg = |j: usize, k: usize| ww[j] * nn[j * 3 + k] * inward(j, k);
    let triangle = |j: usize| 0.5 * leg(j, u) * leg(j, v);
    let trapezoid = |j1: usize, j2: usize| {
        // The axis the two corners differ in is the edge; the legs run across it.
        let (along, across) = if pp[j1 * 3 + u] == pp[j2 * 3 + u] { (v, u) } else { (u, v) };
        let l = (pp[j1 * 3 + along] - pp[j2 * 3 + along]).abs();
        let sign = inward(j1, across);
        0.5 * l * (ww[j1] * nn[j1 * 3 + across] * sign + ww[j2] * nn[j2 * 3 + across] * sign)
    };
    let (a, d) = (idx[0], idx[3]);
    let full = (pp[d * 3 + u] - pp[a * 3 + u]) * (pp[d * 3 + v] - pp[a * 3 + v]);
    let mut wet_idx = [0usize; 4];
    let mut dry_idx = [0usize; 4];
    let (mut nw, mut nd) = (0, 0);
    for i in 0..4 {
        if wet[i] {
            wet_idx[nw] = idx[i];
            nw += 1;
        } else {
            dry_idx[nd] = idx[i];
            nd += 1;
        }
    }
    let area = match nw {
        1 => triangle(wet_idx[0]),
        2 => trapezoid(wet_idx[0], wet_idx[1]),
        3 => full - triangle(dry_idx[0]),
        _ => full,
    };
    let j = wet_idx[0];
    let w = to_world(&s.matrix, pp[j * 3], pp[j * 3 + 1], pp[j * 3 + 2]);
    (area.abs(), density_at(ground, s.pos[0] + w[0], s.pos[1] + w[1], s.pos[2] + w[2]))
}

const FACE_Z_BACK: [usize; 4] = [11, 12, 7, 8];
const FACE_Z_FRONT: [usize; 4] = [1, 2, 7, 8];
const FACE_Y_DOWN: [usize; 4] = [1, 2, 11, 12];
const FACES_Y_UP: [[usize; 4]; 3] = [[3, 4, 5, 6], [5, 6, 7, 8], [7, 8, 9, 10]];

/// `rho_a` per body axis for this step (§14.7.1). Tires are FR, FL, RR, RL.
pub fn fluid_areas(s: &Mtm2TruckState, p: &Mtm2TruckParams, ground: &dyn Mtm2Ground) -> FluidAreas {
    let area = p.aero_area.unwrap_or(TRUCK.aero_area);
    let mut dry = area;
    let mut rho_a = [0.0; 3];
    let tires = &s.tires;

    if tires.iter().any(|t| t.water_depth > 0.0) {
        let areas = [0, 1, 2, 3].map(|i| wheel_water_areas(tires[i].water_depth, p.tire_radius_ft, p.tire_width_ft));
        let dens = [0, 1, 2, 3].map(|i| {
            let t = &tires[i];
            if t.water_depth > 0.0 { density_at(ground, t.water_point[0], t.water_point[1], t.water_point[2]) } else { 0.0 }
        });
        // x: the deeper wheel of each axle (the second on a tie).
        for (i0, i1) in [(0, 1), (2, 3)] {
            let i = if tires[i0].water_depth <= tires[i1].water_depth { i1 } else { i0 };
            if tires[i].water_depth > 0.0 {
                dry[0] -= areas[i][0];
                rho_a[0] += dens[i] * areas[i][0];
            }
        }
        // y: every wet wheel.
        for i in 0..4 {
            if tires[i].water_depth > 0.0 {
                dry[1] -= areas[i][1];
                rho_a[1] += dens[i] * areas[i][1];
            }
        }
        // z: the deeper of front and rear on each side (the rear on a tie).
        for (i0, i1) in [(0, 2), (1, 3)] {
            let i = if tires[i0].water_depth <= tires[i1].water_depth { i1 } else { i0 };
            if tires[i].water_depth > 0.0 {
                dry[2] -= areas[i][2];
                rho_a[2] += dens[i] * areas[i][2];
            }
        }
        for dk in dry.iter_mut() {
            if *dk < 0.0 {
                *dk = 0.0;
            }
        }
    }

    // Hull faces.
    let (z_area, z_density) = hull_face_water_area(s, ground, if s.bvel[2] > 0.0 { &FACE_Z_FRONT } else { &FACE_Z_BACK }, 2);
    let (mut y_area, mut y_density) = (0.0, 0.0);
    let faces: &[[usize; 4]] = if s.bvel[1] > 0.0 { &FACES_Y_UP } else { std::slice::from_ref(&FACE_Y_DOWN) };
    for face in faces {
        let (a, d) = hull_face_water_area(s, ground, face, 1);
        y_area += a;
        y_density = d;
    }
    dry[1] -= y_area;
    dry[2] -= z_area;
    rho_a[1] += y_density * y_area;
    rho_a[2] += z_density * z_area;
    let wet = ground.rules().map_or(WATER_DRAG_DENSITY, |r| r.water_drag_density);
    let splash = (y_density == wet || z_density == wet) && hypot3(s.bvel[0], s.bvel[1], s.bvel[2]) > SPLASH_SPEED;

    for k in 0..3 {
        rho_a[k] += max(0.0, dry[k]) * AIR_DENSITY;
    }
    FluidAreas { rho_a, splash }
}
