//! Port of `src/sim/mtm2/collide/box-step.ts`: a pushable box as a rigid body (MTM2_PHYSICS.md §14.16): its step
//! and its post-step.
//!
//! A box with mass is stepped only once something moves it (a pair force or a velocity), so the level's scenery stays
//! put until a truck touches it. The step is the truck's without tires: gravity, air drag over its faces, aero
//! damping, the shared hull-contact solver on its 8 corners, the sums and the same integration. The post-step probes
//! the corners against the terrain and pushes the box out, as a truck's post-step does with its hull points.

use crate::mtm2::collide::r#box::SimBox;
use crate::mtm2::constants::{AIR_DENSITY, G};
use crate::mtm2::math::{hypot3, max, to_world};
use crate::mtm2::truck::contacts::solve_hull_contacts;
use crate::mtm2::truck::dynamics::integrate_orientation;
use crate::mtm2::world::ground::Mtm2Ground;
use crate::mtm2::world::surface::surface_sink_ft;

const SKIN: f64 = 0.25;
const FORCE_LIMIT: f64 = 500000.0;
const RATE_LIMIT: f64 = 13.0;

/// The inertias I1, I2, I3 (about z, x, y) from the full sizes (§14.16).
pub fn box_inertia(b: &SimBox) -> [f64; 3] {
    let (w, h, l) = (b.half[0] * 2.0, b.half[1] * 2.0, b.half[2] * 2.0);
    [b.mass * (h * h + w * w) / 12.0, b.mass * (h * h + l * l) / 12.0, b.mass * (w * w + l * l) / 12.0]
}

fn clamp_rate(x: f64) -> f64 {
    // NaN stays NaN, as the TS's comparisons leave it.
    x.clamp(-RATE_LIMIT, RATE_LIMIT)
}

/// One step of a box (§14.16). Immovable boxes, and boxes at rest with nothing on them, stay.
pub fn step_box(b: &mut SimBox, ground: &dyn Mtm2Ground, dt: f64) {
    if !b.dynamic {
        return;
    }
    let (f, v) = (b.force, b.vel);
    if f[0] == 0.0 && f[1] == 0.0 && f[2] == 0.0 && v[0] == 0.0 && v[1] == 0.0 && v[2] == 0.0 {
        return;
    }
    let m = b.matrix;
    let mass = b.mass;
    let w_lb = mass * G;
    let (w, h, l) = (b.half[0] * 2.0, b.half[1] * 2.0, b.half[2] * 2.0);
    let area = [h * l, w * l, w * h];

    // Gravity and drag, body axes.
    let mut force = [-w_lb * m[3], -w_lb * m[4], -w_lb * m[5]];
    for k in 0..3 {
        let vk = b.bvel[k];
        force[k] += -(area[k] * AIR_DENSITY) * 0.5 * vk * vk.abs();
    }
    // Aero damping: coefficients -1, q_bar at least 0.11885.
    let speed = hypot3(b.bvel[0], b.bvel[1], b.bvel[2]);
    let qbar = max(0.11885, 0.0011885 * speed * speed);
    let [p, q, r] = b.rates;
    let mut moment = [-q * area[1] * l * qbar, -r * area[0] * l * qbar, -p * area[0] * l * qbar];

    let inertia = box_inertia(b);
    let contacts = solve_hull_contacts(b, &inertia, ground, &force, mass, w_lb, dt, None);

    // Sums: contacts and the pair forces, at most 500000; then the accumulators are cleared.
    for k in 0..3 {
        force[k] += contacts.force[k] + b.force[k];
    }
    let f_mag = hypot3(force[0], force[1], force[2]);
    if f_mag > FORCE_LIMIT {
        for fk in force.iter_mut() {
            *fk *= FORCE_LIMIT / f_mag;
        }
    }
    for k in 0..3 {
        moment[k] += contacts.moment[k] + b.moment[k];
    }
    b.force = [0.0; 3];
    b.moment = [0.0; 3];

    // Integration, as for a truck (§14.9).
    let [i1, i2, i3] = inertia;
    let q_dot = clamp_rate(((i3 - i1) / i2) * r * p + moment[0] / i2);
    let p_dot = clamp_rate(((i2 - i3) / i1) * r * q + moment[2] / i1);
    let r_dot = clamp_rate(((i1 - i2) / i3) * q * p + moment[1] / i3);
    let [vx, vy, vz] = b.bvel;
    let ax = p * vy - r * vz + force[0] / mass;
    let ay = q * vz - p * vx + force[1] / mass;
    let az = r * vx - q * vy + force[2] / mass;
    b.rates[0] += p_dot * dt;
    b.rates[1] += q_dot * dt;
    b.rates[2] += r_dot * dt;
    b.bvel[0] += ax * dt;
    b.bvel[1] += ay * dt;
    b.bvel[2] += az * dt;

    let mut ivel = to_world(&m, b.bvel[0], b.bvel[1], b.bvel[2]);
    let iv = hypot3(ivel[0], ivel[1], ivel[2]);
    // At rest: below 0.1 ft/s, or below 2 with three or more contacts.
    if iv < 0.1 || (iv < 2.0 && contacts.count >= 3) {
        b.bvel = [0.0; 3];
        b.rates = [0.0; 3];
        ivel = [0.0; 3];
    }
    b.vel = ivel;
    for k in 0..3 {
        b.pos[k] += ivel[k] * dt;
    }
    integrate_orientation(&b.rates, &mut b.euler, &mut b.matrix, dt);
    b.depths = [-9999.0; 8];
}

/// The box post-step (§14.16): each corner against the terrain, pushed out past the skin.
pub fn post_step_box(b: &mut SimBox, ground: &dyn Mtm2Ground) {
    if !b.dynamic {
        return;
    }
    b.contact_count = 0;
    let m = b.matrix;
    let mut n = [0.0, 1.0, 0.0];
    let at_point = ground.rules().is_some_and(|r| r.surface_at_point == Some(true));
    for i in 0..8 {
        let c = to_world(&m, b.points[i * 3], b.points[i * 3 + 1], b.points[i * 3 + 2]);
        let (x, y, z) = (b.pos[0] + c[0], b.pos[1] + c[1], b.pos[2] + c[2]);
        ground.normal(x, z, &mut n);
        let gh = ground.height(x, z);
        let d = gh - y - surface_sink_ft(ground.surface(x, if at_point { gh } else { gh + 100.0 }, z));
        let push;
        let (nx, ny, nz);
        if d * n[1] <= b.depths[i] {
            // The stored contact (from a pair test) is deeper.
            nx = b.normals[i * 3];
            ny = b.normals[i * 3 + 1];
            nz = b.normals[i * 3 + 2];
            let stored = b.depths[i];
            push = if stored > SKIN || stored < 0.0 { stored - ny * SKIN } else { 0.0 };
        } else {
            b.depths[i] = d * n[1];
            b.normals[i * 3..i * 3 + 3].copy_from_slice(&n);
            nx = n[0];
            ny = n[1];
            nz = n[2];
            push = if d > SKIN || d < 0.0 { (d - SKIN) * ny } else { 0.0 };
        }
        if !(push >= 0.0) || !(b.depths[i] >= 0.0) {
            continue;
        }
        let (px, py, pz) = (nx * push, ny * push, nz * push);
        for j in 0..8 {
            b.depths[j] -= b.normals[j * 3] * px + b.normals[j * 3 + 1] * py + b.normals[j * 3 + 2] * pz;
        }
        b.pos[0] += px;
        b.pos[1] += py;
        b.pos[2] += pz;
        b.contact_count += 1;
    }
}
