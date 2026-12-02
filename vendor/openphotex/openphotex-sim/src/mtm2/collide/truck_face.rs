//! Port of `src/sim/mtm2/collide/truck-face.ts`: a truck against an immovable wall face: one triangle, solid for
//! `FACE_DEPTH_FT` behind it (the port's, for 4x4 Evolution's rocks, whose steep faces are walls: MTM2 has no such
//! thing).
//!
//! It is met as an immovable box's side is (collide/truck_box.rs): a hull point (1 to 12) or a tire contact point (13
//! to 16) behind the face, over the triangle, takes the face as its contact, its depth the point's distance behind it
//! and its normal the face's, and the post-step pushes the truck out. A point is behind the face when it is within
//! the depth there, or crossed the face's plane over the triangle since last step (so a fast truck cannot pass
//! through). Nothing reaches past the triangle's edges, as a box round a face would.
//!
//! A wall carries no wheel: a face steep enough to be a wall is never a wheel's ground.

use crate::mtm2::math::{cross, dot, hypot2, hypot3, max, sub, to_body, to_world};
use crate::mtm2::truck::params::Mtm2TruckParams;
use crate::mtm2::truck::recovery::truck_radius;
use crate::mtm2::truck::state::{set_contact_vel, Mtm2TruckState};

type V3 = [f64; 3];

/// How far behind a face it is solid, feet.
pub const FACE_DEPTH_FT: f64 = 2.0;

/// A wall face: its corners, its outward unit normal, and the sphere round it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SimFace {
    pub a: V3,
    pub b: V3,
    pub c: V3,
    pub normal: V3,
    pub centre: V3,
    pub radius: f64,
}

/// A wall face from its three corners (world feet), facing the way `outward` points (any vector on the open side),
/// or the corners' winding (a, b, c counter-clockwise seen from outside) without it. None for a face with no area.
pub fn create_face(a: &V3, b: &V3, c: &V3, outward: Option<&V3>) -> Option<SimFace> {
    let mut n = cross(&sub(b, a), &sub(c, a));
    let l = hypot3(n[0], n[1], n[2]);
    if !(l > 1e-9) {
        return None;
    }
    n = [n[0] / l, n[1] / l, n[2] / l];
    if let Some(o) = outward {
        if dot(&n, o) < 0.0 {
            n = [-n[0], -n[1], -n[2]];
        }
    }
    let centre = [(a[0] + b[0] + c[0]) / 3.0, (a[1] + b[1] + c[1]) / 3.0, (a[2] + b[2] + c[2]) / 3.0];
    let dist = |p: &V3| hypot3(p[0] - centre[0], p[1] - centre[1], p[2] - centre[2]);
    let radius = max(max(dist(a), dist(b)), dist(c));
    Some(SimFace { a: *a, b: *b, c: *c, normal: n, centre, radius })
}

/// Whether `p`, taken into the face's plane, is over the triangle: on the same side of its three edges, either winding.
fn over_face(f: &SimFace, p: &V3) -> bool {
    let n = &f.normal;
    let e = [sub(&f.b, &f.a), sub(&f.c, &f.b), sub(&f.a, &f.c)];
    let o = [f.a, f.b, f.c];
    let (mut above, mut below) = (false, false);
    for k in 0..3 {
        let d = dot(&cross(&e[k], &sub(p, &o[k])), n);
        if d > 0.0 {
            above = true;
        } else if d < 0.0 {
            below = true;
        }
    }
    !(above && below)
}

/// How deep a point that was at `from` and is now at `to` is behind the face, or -Infinity where it is not: behind it
/// now within its depth and over it, or crossed its plane over it since.
fn depth_behind(f: &SimFace, from: &V3, to: &V3) -> f64 {
    let d_to = dot(&sub(to, &f.a), &f.normal);
    if d_to >= 0.0 {
        return f64::NEG_INFINITY;
    }
    if d_to > -FACE_DEPTH_FT && over_face(f, to) {
        return -d_to;
    }
    let d_from = dot(&sub(from, &f.a), &f.normal);
    if d_from < 0.0 {
        return f64::NEG_INFINITY;
    }
    let t = d_from / (d_from - d_to);
    let hit = [from[0] + (to[0] - from[0]) * t, from[1] + (to[1] - from[1]) * t, from[2] + (to[2] - from[2]) * t];
    if over_face(f, &hit) { -d_to } else { f64::NEG_INFINITY }
}

/// A truck against a wall face, after the truck step and before the post-step, as `collide_truck_immovable_box`.
/// `s.prev_pos` and `s.prev_matrix` are the truck's pose before this step's move.
pub fn collide_truck_face(s: &mut Mtm2TruckState, p: &Mtm2TruckParams, f: &SimFace, dt: f64) {
    let r = truck_radius(p);
    let (dx, dy, dz) = (s.pos[0] - f.centre[0], s.pos[1] - f.centre[1], s.pos[2] - f.centre[2]);
    // The step's own move is in reach as well.
    let iv = to_world(&s.matrix, s.bvel[0], s.bvel[1], s.bvel[2]);
    let reach = r + f.radius + hypot3(iv[0], iv[1], iv[2]) * dt;
    if dx * dx + dy * dy + dz * dz >= reach * reach {
        return;
    }
    let plane = dot(&sub(&s.pos, &f.a), &f.normal);
    if plane > r + hypot3(iv[0], iv[1], iv[2]) * dt || plane < -r - FACE_DEPTH_FT {
        return;
    }
    let (m, pm, n) = (s.matrix, s.prev_matrix, f.normal);
    let at = |mat: &[f64; 9], pos: &V3, x: f64, y: f64, z: f64| -> V3 {
        let w = to_world(mat, x, y, z);
        [pos[0] + w[0], pos[1] + w[1], pos[2] + w[2]]
    };
    // Hull points 1 to 12.
    for j in 0..12 {
        let [x, y, z] = s.point(j);
        let depth = depth_behind(f, &at(&pm, &s.prev_pos, x, y, z), &at(&m, &s.pos, x, y, z));
        if !(depth > s.depths[j]) {
            continue;
        }
        s.depths[j] = depth;
        set_contact_vel(s, j, None);
        s.set_normal(j, &n);
    }
    // Tire contact points 13 to 16: the point of each tire toward the face, as for a box's side (truck_box.rs).
    let nt = to_body(&m, n[0], n[1], n[2]);
    let reach_r = p.tire_radius_ft * max(nt[2].atan2(nt[1]).sin().abs(), nt[0].atan2(nt[1]).sin().abs());
    let side = if -nt[0] > 0.0 { 1.0 } else { -1.0 };
    let l = hypot2(nt[1], nt[2]);
    let (ny, nz) = if l == 0.0 { (1.0, 0.0) } else { (-nt[1] / l, -nt[2] / l) };
    for i in 0..4 {
        let h = s.tires[i].hub;
        let point = [h[0] + p.tire_width_ft * side * 0.5, h[1] + ny * reach_r, h[2] + nz * reach_r];
        // From the hub's place last step to the contact point now, so a wheel driven at the face meets it.
        let depth =
            depth_behind(f, &at(&pm, &s.prev_pos, h[0], h[1], h[2]), &at(&m, &s.pos, point[0], point[1], point[2]));
        let j = 12 + i;
        if !(depth > s.depths[j]) {
            continue;
        }
        s.depths[j] = depth;
        set_contact_vel(s, j, None);
        s.set_normal(j, &n);
        s.set_point(j, &point);
    }
}
