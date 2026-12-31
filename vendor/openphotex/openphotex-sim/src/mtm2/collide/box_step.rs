//! Port of `src/sim/mtm2/collide/box-step.ts`: a pushable box as a rigid body (MTM2_PHYSICS.md §14.16): its step
//! and its post-step.
//!
//! A box with mass is stepped only once something moves it (a pair force or a velocity), so the level's scenery stays
//! put until a truck touches it. The step is the truck's without tires: gravity, air drag over its faces, aero
//! damping, the shared hull-contact solver on its 8 corners, the sums and the same integration. The post-step probes
//! the corners against the terrain and pushes the box out, as a truck's post-step does with its hull points.

use crate::cp4::hit_spin::{limit_turn, HIT_SPIN_MIN_INERTIA};
use crate::mtm2::collide::r#box::{SimBox, Sunk};
use crate::mtm2::constants::{AIR_DENSITY, G};
use crate::mtm2::math::{cross, dot, hypot2, hypot3, max, min, to_body, to_world};
use crate::mtm2::truck::contacts::{solve_hull_contacts, ContactResult};
use crate::mtm2::truck::dynamics::integrate_orientation;
use crate::mtm2::world::ground::{ground_weather_grip, Mtm2Ground};
use crate::mtm2::world::surface::surface_sink_ft;

const SKIN: f64 = 0.25;
/// A sunk corner's allowance (`Mtm2Rules::sunk_props`): its depth less this, ft, and what each foot it travels takes of it.
const SUNK_LESS: f64 = 0.2;
const SUNK_PER_FT: f64 = 0.5;
const FORCE_LIMIT: f64 = 500000.0;
const RATE_LIMIT: f64 = 13.0;
/// `Mtm2Rules::hit_spin`: the fastest turn a push gives, rad/s; the push that moves a weight off the centre, lb.
const SPIN_LIMIT: f64 = 8.0;
const SPIN_PUSH: f64 = 1.0;
/// A prop whose edge still turns this fast, ft/s, is not at rest; nor is one on two contacts or fewer turning faster
/// than this, (rad/s) squared.
const SPIN_REST_EDGE: f64 = 2.0;
const SPIN_REST_RATE2: f64 = 0.0025;
/// A prop on its own centre of gravity whose place, speed or turn (squared) gets here goes back to where it was.
const SANE: f64 = 1e6;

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

    // Accurate Hit Spin (`Mtm2Rules::hit_spin`; Community Patch 4 0x1408cd2c0): with a push off the centre, or while
    // the prop still turns from one, the turn about the vertical (`up`) has its own limits and the speed is kept in
    // the world.
    let spins = ground.rules().is_some_and(|r| r.hit_spin == Some(true));
    let up = [m[3], m[4], m[5]];
    let turned = spins && dot(&b.moment, &b.moment) != 0.0;
    let point = if spins && b.cog_on { b.mass_point } else { None };
    let off_centre = point.is_some() && hypot3(f[0], f[1], f[2]) > SPIN_PUSH;
    let free = point.is_some() || turned || (spins && b.spin > 0.0);
    // What the push at the weight's height tips the prop by, kept out of the turn's limits.
    let mut tip = [0.0; 3];
    let was = (b.pos, b.matrix, b.euler, b.points);
    if let Some(point) = point {
        // About its weight, for this step.
        let c = to_world(&m, point.at[0], point.at[1], point.at[2]);
        let vc = cross(&[b.rates[1], b.rates[2], b.rates[0]], &point.at);
        for k in 0..3 {
            b.pos[k] += c[k];
            b.bvel[k] += vc[k];
        }
        for i in 0..24 {
            b.points[i] -= point.at[i % 3];
        }
        if off_centre {
            let lm = cross(&point.at, &f);
            let lu = dot(&lm, &up);
            for k in 0..3 {
                b.moment[k] -= lm[k];
                tip[k] = -(lm[k] - up[k] * lu);
            }
        }
    }
    let before = b.bvel;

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

    let mut inertia = box_inertia(b);
    if let Some(point) = point {
        for i in inertia.iter_mut() {
            *i *= point.spin;
        }
    }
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
    let mut q_dot = ((i3 - i1) / i2) * r * p + moment[0] / i2;
    let mut p_dot = ((i2 - i3) / i1) * r * q + moment[2] / i1;
    let mut r_dot = ((i1 - i2) / i3) * q * p + moment[1] / i3;
    if (turned || off_centre) && inertia.iter().all(|i| *i > HIT_SPIN_MIN_INERTIA) {
        let most = SPIN_LIMIT / dt;
        let lift = [tip[0] / i2, tip[1] / i3, tip[2] / i1];
        let mut a = [q_dot - lift[0], r_dot - lift[1], p_dot - lift[2]];
        let au = dot(&a, &up);
        let keep = max(-most, min(au, most));
        for k in 0..3 {
            a[k] = clamp_rate(a[k] - up[k] * au) + up[k] * keep;
        }
        if point.is_some() {
            for k in 0..3 {
                a[k] += lift[k];
            }
            a = limit_turn(&a, &up, most);
        }
        [q_dot, r_dot, p_dot] = a;
    } else {
        q_dot = clamp_rate(q_dot);
        p_dot = clamp_rate(p_dot);
        r_dot = clamp_rate(r_dot);
    }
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
    // The speed stays the world's while the prop turns under it.
    if free {
        for k in 0..3 {
            b.bvel[k] = before[k] + (force[k] / mass) * dt;
        }
    }
    if spins {
        turn_about_up(b, &up, turned || off_centre, point.is_some(), &contacts, &inertia, ground, dt);
    }

    let mut ivel = to_world(&m, b.bvel[0], b.bvel[1], b.bvel[2]);
    let iv = hypot3(ivel[0], ivel[1], ivel[2]);
    // At rest: below 0.1 ft/s, or below 2 with three or more contacts.
    let omega = [b.rates[1], b.rates[2], b.rates[0]];
    let still_turns = spins
        && ((b.spin > 0.0 && dot(&up, &omega).abs() * 0.5 * hypot2(w, l) >= SPIN_REST_EDGE)
            || (point.is_some() && contacts.count < 3 && dot(&omega, &omega) > SPIN_REST_RATE2));
    if !still_turns && (iv < 0.1 || (iv < 2.0 && contacts.count >= 3)) {
        b.bvel = [0.0; 3];
        b.rates = [0.0; 3];
        ivel = [0.0; 3];
    }
    b.vel = ivel;
    for k in 0..3 {
        b.pos[k] += ivel[k] * dt;
    }
    integrate_orientation(&b.rates, &mut b.euler, &mut b.matrix, dt);
    if free {
        b.bvel = to_body(&b.matrix, ivel[0], ivel[1], ivel[2]);
    }
    if let Some(point) = point {
        // Back to the centre.
        let c = to_world(&b.matrix, point.at[0], point.at[1], point.at[2]);
        for k in 0..3 {
            b.pos[k] -= c[k];
        }
        b.points = was.3;
        let o = [b.rates[1], b.rates[2], b.rates[0]];
        let sane = hypot3(b.pos[0], b.pos[1], b.pos[2]) < SANE
            && hypot3(b.vel[0], b.vel[1], b.vel[2]) < SANE
            && dot(&o, &o) < SANE;
        if !sane {
            (b.pos, b.matrix, b.euler) = (was.0, was.1, was.2);
            b.vel = [0.0; 3];
            b.bvel = [0.0; 3];
            b.rates = [0.0; 3];
        } else if dot(&b.vel, &b.vel) != 0.0 || dot(&o, &o) != 0.0 {
            let vc = cross(&o, &point.at);
            for k in 0..3 {
                b.bvel[k] -= vc[k];
            }
            b.vel = to_world(&b.matrix, b.bvel[0], b.bvel[1], b.bvel[2]);
        }
    }
    b.cog_on = false;
    b.depths = [-9999.0; 8];
}

/// A hit prop's turn about the vertical (`Mtm2Rules::hit_spin`): held to SPIN_LIMIT when a push sets it (`pushed`),
/// then slowed by the friction of the ground under it once it stands on three contacts.
fn turn_about_up(
    b: &mut SimBox, up: &[f64; 3], pushed: bool, on_point: bool, contacts: &ContactResult, inertia: &[f64; 3],
    ground: &dyn Mtm2Ground, dt: f64,
) {
    let mut o = [b.rates[1], b.rates[2], b.rates[0]];
    if pushed {
        if on_point {
            o = limit_turn(&o, up, SPIN_LIMIT);
        } else {
            let t = dot(&o, up);
            let more = max(-SPIN_LIMIT, min(t, SPIN_LIMIT)) - t;
            for k in 0..3 {
                o[k] += up[k] * more;
            }
        }
        b.spin = dot(&o, up).abs();
    }
    if b.spin > 0.0 && contacts.count > 2 {
        let factor = if on_point { b.mass_point.map_or(1.0, |q| q.spin) } else { 1.0 };
        let about = (inertia[1] * (up[0] * up[0]) + inertia[2] * (up[1] * up[1]) + inertia[0] * (up[2] * up[2])) / factor;
        let grip = contacts.mu * 0.5 * ground_weather_grip(ground);
        let mut less = SPIN_LIMIT;
        if grip > 0.0 && inertia.iter().all(|i| i / factor > HIT_SPIN_MIN_INERTIA) {
            less = ((12.0 / (about / b.mass)).sqrt() * grip * 0.5 * G * dt) / factor;
            let t = dot(&o, up);
            let left = min(max(t.abs() - less, 0.0), SPIN_LIMIT);
            let more = (if t < 0.0 { -left } else { left }) - t;
            for k in 0..3 {
                o[k] += up[k] * more;
            }
        }
        b.spin = max(0.0, b.spin - less);
    }
    [b.rates[1], b.rates[2], b.rates[0]] = o;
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
    // Community Patch 4 beta 0.56 (0x1400ee020): what of each corner's depth is left alone. Taken at the box's first
    // post-step, and less by half of what the corner travels since.
    let on = ground.rules().is_some_and(|r| r.sunk_props == Some(true));
    let first = on && b.sunk == Sunk::Unknown;
    let mut sunk = match b.sunk {
        Sunk::Corners { allow, at } if on => Some((allow, at)),
        Sunk::Unknown if on => Some(([0.0; 8], [0.0; 24])),
        _ => None,
    };
    for i in 0..8 {
        let c = to_world(&m, b.points[i * 3], b.points[i * 3 + 1], b.points[i * 3 + 2]);
        let (x, y, z) = (b.pos[0] + c[0], b.pos[1] + c[1], b.pos[2] + c[2]);
        ground.normal(x, z, &mut n);
        let gh = ground.height(x, z);
        let mut d = gh - y - surface_sink_ft(ground.surface(x, if at_point { gh } else { gh + 100.0 }, z));
        if let Some((allow, at)) = sunk.as_mut() {
            if first {
                allow[i] = if d > SKIN { d - SUNK_LESS } else { 0.0 };
            } else if allow[i] > 0.0 {
                let far = hypot3(x - at[i * 3], y - at[i * 3 + 1], z - at[i * 3 + 2]);
                allow[i] = max(0.0, allow[i] - far * SUNK_PER_FT);
            }
            d -= allow[i];
        }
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
    let Some((allow, mut at)) = sunk else { return };
    if !allow.iter().any(|a| *a > 0.0) {
        b.sunk = Sunk::Free;
        return;
    }
    for i in 0..8 {
        let c = to_world(&m, b.points[i * 3], b.points[i * 3 + 1], b.points[i * 3 + 2]);
        for k in 0..3 {
            at[i * 3 + k] = b.pos[k] + c[k];
        }
    }
    b.sunk = Sunk::Corners { allow, at };
}
