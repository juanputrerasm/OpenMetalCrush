//! Port of `src/sim/mtm2/collide/edges.ts`: the edge system (MTM2_PHYSICS.md §14.26): an obstacle's straight edges
//! (a ramp's, or a top-crush car's) against a truck. For each edge near the truck: the edge against each wheel (as
//! ground for the wheel, then against its side and tread), then against the truck's hull box, whose crossings become
//! hull contacts at the nearest hull corner.
//!
//! The game keeps some inputs in globals that only some pairs set; they are carried here in an EdgeState the caller
//! keeps across pairs and frames: the edge's two face normals (only top-crush cars set them, so ramps reuse the last
//! car edge's, or zero) and the effective mass and mover class (set by box, top-crush and truck pairs).

use crate::mtm2::collide::truck_pair::ForceMoment;
use crate::mtm2::math::{add, cross, dot, hypot2, hypot3, max, min, scale, sub, to_body_v, to_world_v, unit};
use crate::mtm2::truck::params::Mtm2TruckParams;
use crate::mtm2::truck::recovery::truck_radius;
use crate::mtm2::truck::state::{set_contact_vel, set_support_vel, Mtm2TruckState};

type V3 = [f64; 3];

fn len(a: &V3) -> f64 {
    hypot3(a[0], a[1], a[2])
}

/// The distance from Q to the infinite line through P1 and P2, 999999 when they coincide (`0x48e9d0`).
pub fn line_distance(p1: &V3, p2: &V3, q: &V3) -> f64 {
    let d = sub(p2, p1);
    let l = len(&d);
    if l == 0.0 { 999999.0 } else { len(&cross(&d, &sub(q, p1))) / l }
}

/// The obstacle an edge belongs to: position, rotation, velocity and rates (its own axes).
#[derive(Debug, Clone, Copy)]
pub struct EdgeObstacle {
    pub pos: V3,
    pub matrix: [f64; 9],
    pub vel: V3,
    /// Rates on (x, y, z), obstacle axes.
    pub rates: V3,
}

/// The game's pair globals the edge system reads but only some pairs write (§14.26.1, §14.26.9).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct EdgeState {
    /// The edge's two face normals, obstacle axes (`0x6cef60`, `0x6cef50`).
    pub face_a: V3,
    pub face_b: V3,
    /// The pair's effective mass (`0x6f1bf0`) and class (`0x6f5168`: 1 the other moves, 2 the truck).
    pub m_eff: f64,
    pub mover: i32,
}

pub fn create_edge_state() -> EdgeState {
    EdgeState::default()
}

/// The last force record of the edge contacts (§14.26.9): truck force and moment (body), the obstacle's (its axes).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EdgeForces {
    pub truck: ForceMoment,
    pub other: ForceMoment,
}

/// What the edge system asks of the world.
pub struct EdgeContext<'a> {
    /// The ground normal under (x, z) for an edge acting as ground (`0x550460`).
    pub ground_normal: &'a dyn Fn(f64, f64) -> V3,
    pub dt: f64,
    /// `Mtm2Rules::edge_depth_radii`: the most an edge moves a wheel in one step, tire radii; no limit when None.
    pub max_depth_radii: Option<f64>,
}

/// A truck body point's velocity, `bvel + omega x r` with omega = (q, r, p) on (x, y, z).
fn point_velocity(s: &Mtm2TruckState, r: &V3) -> V3 {
    let [p, q, w] = s.rates;
    [s.bvel[0] + (w * r[2] - p * r[1]), s.bvel[1] + (p * r[0] - q * r[2]), s.bvel[2] + (q * r[1] - w * r[0])]
}

/// The obstacle's point velocity at `r` (its axes), in world axes.
fn obstacle_velocity(o: &EdgeObstacle, r: &V3) -> V3 {
    to_world_v(&o.matrix, &add(&o.vel, &cross(&o.rates, r)))
}

/// One edge, from `w0` to `w1` (world), against a truck (§14.26.1): the pretest, the wheels (§14.26.9), then the hull
/// box (§14.26.2). Returns the last force record the wheel contacts made, or None; a ramp pair discards it, a
/// top-crush pair applies it.
pub fn edge_against_truck(
    w0: &V3, w1: &V3, o: &EdgeObstacle, s: &mut Mtm2TruckState, p: &Mtm2TruckParams, es: &EdgeState,
    ctx: &EdgeContext<'_>,
) -> Option<EdgeForces> {
    if !(line_distance(w0, w1, &s.pos) < truck_radius(p)) {
        return None;
    }
    let e0 = to_body_v(&s.matrix, &sub(w0, &s.pos));
    let e1 = to_body_v(&s.matrix, &sub(w1, &s.pos));
    let mut forces: Option<EdgeForces> = None;
    for i in 0..4 {
        if es.m_eff >= 1.0 {
            edge_as_ground(&e0, &e1, s, p, i, ctx);
        }
        if s.tires[i].penetration == -9999.0 {
            if let Some(f) = edge_against_tire(&e0, &e1, o, s, p, i, es, ctx) {
                forces = Some(f);
            }
        }
    }
    edge_against_hull(&e0, &e1, o, s, es);
    forces
}

/// Test A (`0x49d630`): the edge as ground for a wheel at its static anchor.
fn edge_as_ground(e0: &V3, e1: &V3, s: &mut Mtm2TruckState, p: &Mtm2TruckParams, i: usize, ctx: &EdgeContext<'_>) {
    let a = p.hubs[i];
    let (w, r) = (p.tire_width_ft, p.tire_radius_ft);
    let d = sub(e1, e0);
    let l = len(&d);
    let u = unit(&d);
    let dd: V3 = if w > 0.0 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
    if !(u[1].abs() < 0.866) {
        return;
    }
    let tt = dot(&u, &sub(&a, e0));
    if !(-w < tt && tt < w + l) {
        return;
    }
    let pp = add(e0, &scale(&u, tt));
    let q = sub(&pp, &a);
    let k = dot(&q, &dd);
    let rad = sub(&q, &scale(&dd, k));
    if !(k.abs() < w / 2.0) {
        return;
    }
    if !(dot(&rad, &rad) <= r * r) {
        return;
    }
    let hz = hypot2(rad[0], rad[2]);
    let pen = max(0.0, r * r - hz * hz).sqrt() + rad[1];
    if !(pen > s.tires[i].penetration) {
        return;
    }
    let pw = add(&s.pos, &to_world_v(&s.matrix, &pp));
    let n = (ctx.ground_normal)(pw[0], pw[2]);
    set_support_vel(s, i, None);
    let t = &mut s.tires[i];
    t.penetration = pen;
    t.on_ground = true;
    t.normal = n;
    t.lever = max(0.0, r * r + (a[0] + k) * (a[0] + k)).sqrt();
}

/// Test B (`0x49df20`): the edge against a tire's side and tread, then the response (`0x49c620`).
fn edge_against_tire(
    e0: &V3, e1: &V3, o: &EdgeObstacle, s: &mut Mtm2TruckState, p: &Mtm2TruckParams, i: usize, es: &EdgeState,
    ctx: &EdgeContext<'_>,
) -> Option<EdgeForces> {
    let c = s.tires[i].hub;
    let (w, r) = (p.tire_width_ft, p.tire_radius_ft);
    let hw = w / 2.0;
    let rho = hypot2(hw, r);
    if !(line_distance(e0, e1, &c) < rho) {
        return None;
    }
    let a = s.axles[if i < 2 { 0 } else { 1 }].articulation;
    let h: V3 = [hw * a.cos(), hw * a.sin(), 0.0];
    let (fp, fm) = (add(&c, &h), sub(&c, &h));
    let d = sub(e1, e0);
    let l = len(&d);
    let u = unit(&d);
    let dd = unit(&sub(&fp, &fm));
    // Cap discs pierced.
    let mut n = 0;
    for f in [fp, fm] {
        let tc = dot(&dd, &sub(&f, e0)).abs() / dot(&u, &dd).abs();
        let x = add(e0, &scale(&u, tc));
        let xf = sub(&x, &f);
        if dot(&xf, &xf) < r * r {
            n += 1;
        }
    }
    let tt = dot(&u, &sub(&c, e0));
    if !(n < 2 && tt > 0.0 && tt < l) {
        return None;
    }
    let pp = add(e0, &scale(&u, tt));
    let q = sub(&pp, &c);
    let k = dot(&q, &dd);
    let rad = sub(&q, &scale(&dd, k));
    let pw = add(&s.pos, &to_world_v(&s.matrix, &pp));
    let rr = to_body_v(&o.matrix, &sub(&pw, &o.pos));
    let vo = to_body_v(&s.matrix, &obstacle_velocity(o, &rr));
    let vrel = sub(&point_velocity(s, &pp), &vo);
    let vperp = sub(&vrel, &scale(&u, dot(&u, &vrel)));
    let v_d = dot(&vperp, &dd);
    // Depths.
    let u_d = dot(&u, &dd);
    let uperp = sub(&u, &scale(&dd, u_d));
    let cm = sub(&pp, &scale(&dd, k));
    let delta = line_distance(&cm, &add(&cm, &uperp), &c);
    let mut sx = if delta >= r {
        max(0.0, delta * delta - r * r).sqrt()
    } else {
        max(0.0, r * r - delta * delta).sqrt()
    };
    let f = dot(&q, &uperp);
    let mut kk;
    if k / v_d >= 0.0 {
        kk = hw - k.abs();
        sx -= f.abs();
    } else {
        kk = hw + k.abs();
        sx += f.abs();
    }
    let g = dot(&u, &uperp).abs();
    sx /= g;
    kk += (sx * u_d).abs();
    if !((kk - hw).abs() <= hw) {
        return None;
    }
    if !(dot(&rad, &rad) <= r * r) {
        return None;
    }
    let vrad = sub(&vperp, &scale(&dd, v_d));
    let d_r = r - len(&rad);
    let t_r = d_r / len(&vrad);
    let nn_dir = unit(&vperp);
    let mut depth = if kk / v_d.abs() > t_r { d_r / dot(&unit(&rad), &nn_dir) } else { kk / dot(&nn_dir, &dd).abs() };
    // An edge crossed at a glancing angle asks for a push of any length.
    if let Some(most) = ctx.max_depth_radii {
        depth = max(-most * r, min(depth, most * r));
    }
    // The response: back along the motion across the edge.
    let nn = scale(&nn_dir, -1.0);
    let cc = sub(&pp, &scale(&nn, depth));
    let mv = to_world_v(&s.matrix, &scale(&nn, depth + 0.2));
    if es.mover != 1 {
        for i2 in 0..3 {
            s.pos[i2] += mv[i2];
        }
        for j in 0..16 {
            let nj = [s.normals[j * 3], s.normals[j * 3 + 1], s.normals[j * 3 + 2]];
            s.depths[j] -= dot(&nj, &mv);
        }
    }
    let force = (len(&vperp) / ctx.dt) * es.m_eff;
    let ft = scale(&nn, force);
    let fo = to_body_v(&o.matrix, &to_world_v(&s.matrix, &scale(&ft, -1.0)));
    Some(EdgeForces { truck: ForceMoment { f: ft, m: cross(&cc, &ft) }, other: ForceMoment { f: fo, m: cross(&rr, &fo) } })
}

/// Hull corner slots by octant (`0x496da0`), 1-based.
fn corner_slot(c: &V3) -> usize {
    let (right, front, top) = (c[0] > 0.0, c[2] > 0.0, c[1] > 1.0);
    if front {
        return if top {
            if right { 4 } else { 3 }
        } else if right {
            2
        } else {
            1
        };
    }
    if top {
        if right { 10 } else { 9 }
    } else if right {
        12
    } else {
        11
    }
}

/// The edge against the hull box (`0x49b190`) and the face responses (`0x497be0`, `0x496e30`, `0x498980`).
fn edge_against_hull(e0: &V3, e1: &V3, o: &EdgeObstacle, s: &mut Mtm2TruckState, es: &EdgeState) {
    let pt = |s: &Mtm2TruckState, k: usize| s.point(k - 1);
    let (p1, p2, p3, p4, p9, p10, p11, p12) =
        (pt(s, 1), pt(s, 2), pt(s, 3), pt(s, 4), pt(s, 9), pt(s, 10), pt(s, 11), pt(s, 12));
    let d = sub(e1, e0);
    let l = len(&d);
    let u = unit(&d);
    let mut count = 0;

    let respond = |s: &mut Mtm2TruckState, hh: &V3, dropped: usize| {
        let pw = add(&s.pos, &to_world_v(&s.matrix, hh));
        let r = to_body_v(&o.matrix, &sub(&pw, &o.pos));
        let mut vrel = sub(&to_body_v(&s.matrix, &obstacle_velocity(o, &r)), &point_velocity(s, hh));
        let aw = to_world_v(&o.matrix, &es.face_a);
        let bw = to_world_v(&o.matrix, &es.face_b);
        let blend = |v: &V3| add(&scale(&aw, max(0.0, dot(&aw, v))), &scale(&bw, max(0.0, dot(&bw, v))));
        let flat = |v: &V3| {
            let mut f = *v;
            f[dropped] = 0.0;
            f
        };
        let position_case = |s: &Mtm2TruckState| -> (V3, V3) {
            (blend(&sub(&pw, &o.pos)), unit(&flat(&to_body_v(&s.matrix, &sub(&o.pos, &pw)))))
        };
        let (nraw, e) = if len(&vrel) == 0.0 {
            position_case(s)
        } else {
            vrel = sub(&vrel, &scale(&u, dot(&u, &vrel)));
            let nraw = blend(&to_world_v(&s.matrix, &vrel));
            let e = scale(&unit(&flat(&vrel)), -1.0);
            if nraw[0] == 0.0 && nraw[1] == 0.0 && nraw[2] == 0.0 { position_case(s) } else { (nraw, e) }
        };
        let n = unit(&nraw);
        let side = [
            (if e[0] > 0.0 { p2[0] } else { p1[0] }) - hh[0],
            (if e[1] > 0.0 { p3[1] } else { p1[1] }) - hh[1],
            (if e[2] > 0.0 { p1[2] } else { p11[2] }) - hh[2],
        ];
        let (a1, a2) = match dropped {
            1 => (0, 2),
            2 => (0, 1),
            _ => (1, 2),
        };
        let (t1, t2) = ((side[a1] / e[a1]).abs(), (side[a2] / e[a2]).abs());
        let depth = if t1 <= t2 || t1.is_nan() || t2.is_nan() { (n[a1] * side[a1]).abs() } else { (n[a2] * side[a2]).abs() };
        let cpt = add(hh, &scale(&e, depth));
        let j = corner_slot(&cpt) - 1;
        if !(depth > s.depths[j]) {
            return;
        }
        s.contact_points[j * 3..j * 3 + 3].copy_from_slice(&cpt);
        s.depths[j] = depth;
        set_contact_vel(s, j, None);
        s.set_normal(j, &n);
    };
    // axis: 0 x, 1 y, 2 z; bounds on the other two axes as (axis, lo, hi).
    let face = |s: &mut Mtm2TruckState, count: &mut i32, axis: usize, c: f64, b1: (usize, f64, f64), b2: (usize, f64, f64)| {
        let t = (c - e0[axis]) / u[axis];
        if !(*count < 2 && t > 0.0 && t < l) {
            return;
        }
        let hh = add(e0, &scale(&u, t));
        if !(b1.1 < hh[b1.0] && hh[b1.0] < b1.2 && b2.1 < hh[b2.0] && hh[b2.0] < b2.2) {
            return;
        }
        *count += 1;
        respond(s, &hh, axis);
    };
    if u[1] != 0.0 {
        face(s, &mut count, 1, p1[1], (0, p1[0], p2[0]), (2, p11[2], p1[2]));
        face(s, &mut count, 1, p3[1], (0, p3[0], p4[0]), (2, p10[2], p3[2]));
    }
    if u[2] != 0.0 && count < 2 {
        face(s, &mut count, 2, p1[2], (0, p1[0], p2[0]), (1, p1[1], p3[1]));
        face(s, &mut count, 2, p11[2], (0, p11[0], p12[0]), (1, p11[1], p9[1]));
    }
    if u[0] != 0.0 && count < 2 {
        face(s, &mut count, 0, p1[0], (1, p1[1], p3[1]), (2, p11[2], p1[2]));
        face(s, &mut count, 0, p2[0], (1, p2[1], p4[1]), (2, p12[2], p2[2]));
    }
}
