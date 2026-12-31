//! Port of `src/sim/cp4/hit-spin.ts`: Community Patch 4 beta 0.56's Accurate Hit Spin (OpenMTM2
//! docs/CP4_056_FEATURES.md; read from the executable, its author published no source code), `Mtm2Rules::hit_spin`.
//! The retail force law gives a pushed prop the whole push at its centre and the turn on top of it, wherever it was
//! hit. Here a push that turns the prop about the vertical moves it that much less, and so does what the truck gets
//! back. A prop whose model says where its weight is (`SimBox::mass_point`, the model's MPHY record) turns about that
//! point. The prop's own step (mtm2/collide/box_step.rs) lets the turn run and slows it by the ground's friction.

use crate::mtm2::collide::r#box::SimBox;
use crate::mtm2::collide::truck_pair::{Pair, V3};
use crate::mtm2::math::{cross, dot, hypot3, max, min, to_body, to_world};
use crate::mtm2::truck::params::Mtm2TruckParams;
use crate::mtm2::truck::state::Mtm2TruckState;

/// Inertias at or below this are not divided by.
pub const HIT_SPIN_MIN_INERTIA: f64 = 0.001;
/// Points this close to the truck's farthest along the push, ft, may be where it pushes.
const PATCH_FT: f64 = 1.0;
/// Above this speed along the push, ft/s (40 mph), the speed a push gives is cut by this share of what is over.
const FAST_FT_PER_SEC: f64 = 58.7;
const FAST_SHARE: f64 = 0.4;

fn clamp(x: f64, lo: f64, hi: f64) -> f64 {
    max(lo, min(x, hi))
}

/// Shares out a pair's push on a pushable box between moving it and turning it, before the push is added to box and
/// truck.
pub fn share_hit_spin(s: &Mtm2TruckState, p: &Mtm2TruckParams, b: &mut SimBox, pair: &mut Pair, dt: f64) {
    let Some(mut push) = pair.on_box else { return };
    let f = push.f;
    let f2 = dot(&f, &f);
    if !pair.pushable || !(f2 > 0.0) {
        return;
    }
    let point = b.mass_point;
    if point.is_some() {
        b.cog_on = true;
    }
    // Up, in the box's axes.
    let u = [b.matrix[3], b.matrix[4], b.matrix[5]];
    let (w, h, l) = (b.half[0] * 2.0, b.half[1] * 2.0, b.half[2] * 2.0);
    let k = (b.mass / 12.0) * point.map_or(1.0, |q| q.spin);
    // About x, y and z.
    let i = [(l * l + h * h) * k, (l * l + w * w) * k, (w * w + h * h) * k];
    let solid = i.iter().all(|v| *v > HIT_SPIN_MIN_INERTIA);

    let mut turn = 0.0;
    if let Some(point) = point {
        let len = f2.sqrt();
        let lm = cross(&point.at, &f);
        let lu = dot(&u, &lm);
        // The push acts where the truck reaches the prop, as near the line through its weight as the truck's front
        // allows.
        let lever = dot(&u, &push.m) / len;
        let (lo, hi) = lever_range(s, p, b, &[f[0] / len, f[1] / len, f[2] / len], &u, lever);
        let add = (clamp(lu / len, lo, hi) - lever) * len;
        for a in 0..3 {
            push.m[a] += u[a] * add;
        }
        if solid {
            let about = [push.m[0] - lm[0], push.m[1] - lm[1], push.m[2] - lm[2]];
            turn = dot(&u, &[about[0] / i[0], about[1] / i[1], about[2] / i[2]]) * dot(&u, &about);
            for a in 0..3 {
                turn -= ((lm[a] - u[a] * lu) / i[a]) * about[a];
            }
        }
    } else if solid {
        let m = push.m;
        turn = dot(&u, &[m[0] / i[0], m[1] / i[1], m[2] / i[2]]) * dot(&u, &m);
    }
    let against = (turn * b.mass) / f2;
    let mut share = if against > 0.0 { 1.0 / (1.0 + against) } else { 1.0 };

    let fw = to_world(&b.matrix, f[0], f[1], f[2]);
    let fl = hypot3(fw[0], fw[1], fw[2]);
    if fl > 0.0 {
        let v = to_world(&s.matrix, s.bvel[0], s.bvel[1], s.bvel[2]);
        let over = (dot(&fw, &v) / fl - FAST_FT_PER_SEC) * FAST_SHARE;
        let gain = (fl * dt) / pair.m_eff;
        if over > 0.0 && gain > 0.0 {
            share *= if over < gain { (gain - over) / gain } else { 0.0 };
        }
    }
    pair.on_box = Some(push);
    if !(share < 1.0) {
        return;
    }
    for side in [&mut pair.on_box, &mut pair.on_truck].into_iter().flatten() {
        for a in 0..3 {
            side.f[a] *= share;
            side.m[a] *= share;
        }
    }
}

/// The levers about the vertical that a push along `dir` can have: those of the truck's hull points and tire edges
/// within a foot of the farthest along it, kept to the box, and the push's own (`lever`).
fn lever_range(s: &Mtm2TruckState, p: &Mtm2TruckParams, b: &SimBox, dir: &V3, u: &V3, lever: f64) -> (f64, f64) {
    let mut points = [([0.0f64; 3], 0.0f64); 20];
    let place = |x: f64, y: f64, z: f64, radius: f64| {
        let c = to_world(&s.matrix, x, y, z);
        let at = to_body(&b.matrix, c[0] + s.pos[0] - b.pos[0], c[1] + s.pos[1] - b.pos[1], c[2] + s.pos[2] - b.pos[2]);
        (at, dot(&at, dir) + radius)
    };
    for j in 0..12 {
        points[j] = place(s.points[j * 3], s.points[j * 3 + 1], s.points[j * 3 + 2], 0.0);
    }
    for (t, tire) in s.tires.iter().enumerate() {
        for (n, side) in [1.0, -1.0].into_iter().enumerate() {
            let h = tire.hub;
            points[12 + t * 2 + n] = place(h[0] + side * p.tire_width_ft * 0.5, h[1], h[2], p.tire_radius_ft);
        }
    }
    let near = points.iter().fold(f64::NEG_INFINITY, |m, q| max(m, q.1)) - PATCH_FT;
    let (mut lo, mut hi) = (lever, lever);
    for (at, reach) in points {
        if !(reach >= near) {
            continue;
        }
        let kept = [
            clamp(at[0], -b.half[0], b.half[0]),
            clamp(at[1], -b.half[1], b.half[1]),
            clamp(at[2], -b.half[2], b.half[2]),
        ];
        let t = dot(u, &cross(&kept, dir));
        lo = min(lo, t);
        hi = max(hi, t);
    }
    (lo, hi)
}

/// `v` with its part along `u` (unit) and its part across it each at most `limit`.
pub fn limit_turn(v: &V3, u: &V3, limit: f64) -> V3 {
    let up = dot(v, u);
    let across = [v[0] - u[0] * up, v[1] - u[1] * up, v[2] - u[2] * up];
    let l = hypot3(across[0], across[1], across[2]);
    let k = if l > limit { limit / l } else { 1.0 };
    let keep = clamp(up, -limit, limit);
    [u[0] * keep + across[0] * k, u[1] * keep + across[1] * k, u[2] * keep + across[2] * k]
}
