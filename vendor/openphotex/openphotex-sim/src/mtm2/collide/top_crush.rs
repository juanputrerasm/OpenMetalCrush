//! Port of `src/sim/mtm2/collide/top-crush.ts`: top-crush cars (MTM2_PHYSICS.md §7.6, §14.27), two boxes sharing one
//! rotation, the body and the cab. Neither moves. A truck's hull points, tire points and wheels against their faces
//! make ground contacts, as boxes do (§14.14); their 24 edges go to the edge system (§14.26). A contact more than
//! 0.625 ft into the cab's roof lowers the roof by 15% of the excess, never below the body's top plus 0.25 ft, and the
//! crushed fraction drives the cab's keyframed model. The body's own crush limit is 0, so it never crushes. No stock
//! SIT has a top-crush car.

use crate::mtm2::collide::edges::{edge_against_truck, EdgeContext, EdgeForces, EdgeObstacle, EdgeState};
use crate::mtm2::collide::r#box::ModelBounds;
use crate::mtm2::math::{add, euler_matrix, hypot2, hypot3, max, min, scale, sub, to_body_v, to_world_v, unit};
use crate::mtm2::truck::dynamics::truck_weight;
use crate::mtm2::truck::params::Mtm2TruckParams;
use crate::mtm2::truck::recovery::truck_radius;
use crate::mtm2::truck::state::{set_contact_vel, set_support_vel, Mtm2TruckState};
use serde::Deserialize;

type V3 = [f64; 3];

/// One part: half extents x (a), z (b) and its bottom and top in y, car axes about the part's centre.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CrushPart {
    pub a: f64,
    pub b: f64,
    pub bottom: f64,
    pub top: f64,
    /// Full height (y).
    pub height: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SimTopCrush {
    /// The body's centre and the cab's (its y on the body's bottom, §14.27.2).
    pub pos: V3,
    pub pos2: V3,
    pub matrix: [f64; 9],
    pub body: CrushPart,
    pub cab: CrushPart,
    pub mass: f64,
    /// From the SIT, never integrated; the edge tests see them as the car's motion.
    pub bvel: V3,
    /// p, q, r.
    pub rates: V3,
    pub radius: f64,
    /// The crushed fraction (+0x84): 0 intact.
    pub crush: f64,
    /// Community Patch 4: the faces that stand against another car's or box's, a bit each by face number
    /// (`cp4::crush_car::join_crush_cars`). Nothing meets them.
    pub joined: u8,
}

/// A top-crush car's SIT record (the session's init `topCrush` entries; their `bodyBounds` / `cabBounds` are passed
/// separately).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TopCrushSource {
    pub position_ft: [f64; 3],
    pub position2_ft: [f64; 3],
    #[serde(default)]
    pub theta: f64,
    #[serde(default)]
    pub phi: f64,
    #[serde(default)]
    pub psi: f64,
    #[serde(default)]
    pub size_ft: Option<[f64; 3]>,
    #[serde(default)]
    pub size2_ft: Option<[f64; 3]>,
    #[serde(default)]
    pub mass: f64,
    #[serde(default)]
    pub bvel: [f64; 3],
    #[serde(default)]
    pub rates: [f64; 3],
}

/// A car at load (`0x54a000`): a model's bounds replace that part's sizes (length z, width x, height y). `world_ft`:
/// a negative position at load gets a world added (8192 ft, W in a track format version 6 world).
pub fn create_top_crush(
    src: &TopCrushSource, body_bounds: Option<&ModelBounds>, cab_bounds: Option<&ModelBounds>, world_ft: f64,
) -> SimTopCrush {
    let sizes = |bounds: Option<&ModelBounds>, size: Option<[f64; 3]>| -> [f64; 3] {
        match bounds {
            Some(b) => [b.max[2] - b.min[2], b.max[0] - b.min[0], b.max[1] - b.min[1]],
            None => size.unwrap_or([0.0; 3]),
        }
    };
    let [l, w, h] = sizes(body_bounds, src.size_ft);
    let [l2, w2, h2] = sizes(cab_bounds, src.size2_ft);
    let wrap = |v: f64| if v < 0.0 { v + world_ft } else { v };
    let pos = [wrap(src.position_ft[0]), src.position_ft[1], wrap(src.position_ft[2])];
    let pos2 = [wrap(src.position2_ft[0]), pos[1] - h / 2.0 + h2 / 2.0, wrap(src.position2_ft[2])];
    SimTopCrush {
        pos,
        pos2,
        matrix: euler_matrix(src.theta, src.phi, src.psi),
        body: CrushPart { a: w / 2.0, b: l / 2.0, bottom: -h / 2.0, top: h / 2.0, height: h },
        cab: CrushPart { a: w2 / 2.0, b: l2 / 2.0, bottom: -h2 / 2.0, top: h2 / 2.0, height: h2 },
        mass: src.mass,
        bvel: src.bvel,
        rates: src.rates,
        radius: (h2 * h2 + l * l + w * w).sqrt(),
        crush: 0.0,
        joined: 0,
    }
}

/// The part's eight corners in the box order of §14.15, car axes about its centre.
pub fn crush_corners(part: &CrushPart) -> [V3; 8] {
    let CrushPart { a, b, bottom: lo, top: hi, .. } = *part;
    [[-a, lo, b], [a, lo, b], [-a, hi, b], [a, hi, b], [-a, hi, -b], [a, hi, -b], [-a, lo, -b], [a, lo, -b]]
}

/// How far over the body's top the cab's roof stops (§14.27.5).
pub const ROOF_GAP: f64 = 0.25;

// Faces: 0 left (-x), 1 right (+x), 2 bottom, 3 top, 4 front (+z), 5 back (-z).
const HULL_ORDER: [usize; 6] = [2, 3, 4, 5, 0, 1];
const WHEEL_ORDER: [usize; 6] = [0, 1, 2, 3, 4, 5];
const AXIS: [usize; 6] = [0, 0, 1, 1, 2, 2];
const OUT: [V3; 6] =
    [[-1.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0, -1.0]];
const TOP: usize = 3;

fn bounds(part: &CrushPart) -> (V3, V3) {
    ([-part.a, part.bottom, -part.b], [part.a, part.top, part.b])
}

/// The face a ray crosses first (at most two crossings counted; later faces win ties), or None.
fn nearest_face(part: &CrushPart, origin: &V3, dir: &V3, directional: bool, order: &[usize], joined: u8) -> Option<usize> {
    let (lo, hi) = bounds(part);
    let (mut best, mut face, mut crossings) = (999999.0, None, 0);
    for &f in order {
        let axis = AXIS[f];
        let sign = OUT[f][axis];
        if dir[axis] == 0.0 || crossings >= 2 || joined & (1 << f) != 0 {
            continue;
        }
        let plane = if sign > 0.0 { hi[axis] } else { lo[axis] };
        let t = (plane - origin[axis]) / dir[axis];
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        let (pu, pv) = (origin[u] + dir[u] * t, origin[v] + dir[v] * t);
        if !(lo[u] < pu && pu < hi[u] && lo[v] < pv && pv < hi[v]) {
            continue;
        }
        crossings += 1;
        let at = t.abs();
        if if directional { !(at <= best && t > 0.0 && dir[axis] * sign < 0.0) } else { !(at <= best) } {
            continue;
        }
        best = at;
        face = Some(f);
    }
    face
}

/// A point's depth inside a face (positive inside), car axes about the part's centre.
fn depth_inside(part: &CrushPart, p: &V3, face: usize) -> f64 {
    let (lo, hi) = bounds(part);
    let axis = AXIS[face];
    if OUT[face][axis] > 0.0 { hi[axis] - p[axis] } else { p[axis] - lo[axis] }
}

/// What a top-crush pair needs: the edge context and the edge system's pair state, kept across pairs (§14.26).
pub struct TopCrushContext<'a> {
    pub edge: EdgeContext<'a>,
    pub edges: EdgeState,
}

/// The crush rule for a contact `depth` into a part's top (§14.27.5). Returns the depth, lowered by whatever the roof
/// came down.
fn crush(car: &mut SimTopCrush, cab: bool, depth: f64, s: &mut Mtm2TruckState, ctx: &TopCrushContext<'_>) -> f64 {
    if depth <= 0.25 {
        return depth;
    }
    let excess = depth - 0.25 - 0.375;
    if excess <= 0.0 {
        return depth;
    }
    let mut e = 0.15 * excess;
    if !cab {
        // The body's floor is its top minus half its height: 0, so it never crushes.
        e = min(e, car.body.top - 0.5 * car.body.height);
        if e <= 0.0 {
            return depth;
        }
        car.body.top -= e;
        car.cab.top -= e;
    } else {
        let n = (ctx.edge.ground_normal)(car.pos[0], car.pos[2]);
        let floor = (car.body.top - car.pos2[1] + car.pos[1] + 0.25) / n[1];
        if car.cab.top - e < floor {
            e = car.cab.top - floor;
        }
        if e <= 0.0 {
            return depth;
        }
        car.cab.top -= e;
    }
    car.crush = 1.0 - (car.cab.top - car.cab.bottom) / car.cab.height;
    for d in s.depths.iter_mut() {
        *d -= e;
    }
    depth - e
}

/// The face normals the edge system gets with each of a part's 12 edges (§14.27.4): (ends, B, A).
const EDGES: [(usize, usize, V3, V3); 12] = [
    (0, 1, [0.0, 0.0, 1.0], [0.0, -1.0, 0.0]), (0, 2, [0.0, 0.0, 1.0], [0.0, 0.0, -1.0]),
    (0, 6, [0.0, -1.0, 0.0], [-1.0, 0.0, 0.0]),
    (4, 2, [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]), (4, 5, [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]),
    (4, 6, [0.0, 0.0, -1.0], [-1.0, 0.0, 0.0]),
    (3, 1, [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]), (3, 2, [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
    (3, 5, [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]),
    (7, 1, [0.0, -1.0, 0.0], [1.0, 0.0, 0.0]), (7, 5, [0.0, 0.0, -1.0], [1.0, 0.0, 0.0]),
    (7, 6, [0.0, 0.0, -1.0], [0.0, -1.0, 0.0]),
];

/// A truck against a top-crush car (`0x489f90`, §14.27.4): the mass class, hull points, wheels and tire points
/// against both parts, then the edges; the edge contacts' last force goes to the truck.
pub fn collide_truck_top_crush(
    car: &mut SimTopCrush, s: &mut Mtm2TruckState, p: &Mtm2TruckParams, ctx: &mut TopCrushContext<'_>,
) {
    // The broadphase: bounding spheres (§14.27.4).
    let dpos = sub(&s.pos, &car.pos);
    if !(hypot3(dpos[0], dpos[1], dpos[2]) < car.radius + truck_radius(p)) {
        return;
    }
    let m_truck = truck_weight(p) * 0.031081;
    if car.mass != 0.0 && car.mass < m_truck {
        ctx.edges.mover = 1;
        ctx.edges.m_eff = max(car.mass, 1.0);
    } else {
        ctx.edges.mover = 2;
        ctx.edges.m_eff = m_truck;
    }
    let (mm, mt) = (car.matrix, s.matrix);
    let dt = ctx.edge.dt;

    // Hull points: one reference, the same for both boxes (both centred on the body, §14.27.4).
    let d = sub(&s.pos, &car.pos);
    let iv = to_world_v(&mt, &s.bvel);
    let rf = to_body_v(&mm, &sub(&d, &scale(&iv, dt)));
    for j in 0..12 {
        let pj = s.point(j);
        let q = to_body_v(&mm, &add(&d, &to_world_v(&mt, &pj)));
        let u = unit(&sub(&q, &rf));
        for cab in [false, true] {
            let part = if cab { car.cab } else { car.body };
            let Some(face) = nearest_face(&part, &rf, &u, true, &HULL_ORDER, car.joined) else { continue };
            let mut depth = depth_inside(&part, &q, face);
            if !(depth > s.depths[j]) {
                continue;
            }
            if face == TOP {
                depth = crush(car, cab, depth, s, ctx);
            }
            s.depths[j] = depth;
            set_contact_vel(s, j, None);
            s.set_normal(j, &to_world_v(&mm, &OUT[face]));
        }
    }

    // Wheels: the suspension test, then the tire contact point, body then cab.
    for i in 0..4 {
        let side = if i % 2 == 0 { -1.0 } else { 1.0 };
        for cab in [false, true] {
            wheel_on_part(car, cab, s, p, i, side, ctx);
            tire_point_on_part(car, cab, s, p, i, ctx);
        }
    }

    // The edges, body then cab; the pair applies the last edge force record (§14.27.4 step 3).
    let mut forces: Option<EdgeForces> = None;
    let obstacle_rates = [car.rates[1], car.rates[2], car.rates[0]];
    for cab in [false, true] {
        let part = if cab { car.cab } else { car.body };
        let c = if cab { car.pos2 } else { car.pos };
        let w = crush_corners(&part).map(|k| add(&c, &to_world_v(&mm, &k)));
        let obstacle = EdgeObstacle { pos: c, matrix: mm, vel: car.bvel, rates: obstacle_rates };
        for &(k0, k1, b, a) in &EDGES {
            ctx.edges.face_a = a;
            ctx.edges.face_b = b;
            if let Some(f) = edge_against_truck(&w[k0], &w[k1], &obstacle, s, p, &ctx.edges, &ctx.edge) {
                forces = Some(f);
            }
        }
    }
    if let Some(f) = forces {
        for k in 0..3 {
            s.ext_force[k] += f.truck.f[k];
            s.ext_moment[k] += f.truck.m[k];
        }
    }
}

/// The suspension test against a part (`0x4b46f0`, `0x4b80c0`) and its apply step.
fn wheel_on_part(
    car: &mut SimTopCrush, cab: bool, s: &mut Mtm2TruckState, p: &Mtm2TruckParams, i: usize, side: f64,
    ctx: &TopCrushContext<'_>,
) {
    let part = if cab { car.cab } else { car.body };
    let c = if cab { car.pos2 } else { car.pos };
    let (mm, mt) = (car.matrix, s.matrix);
    let a = p.hubs[i];
    let (r, w) = (p.tire_radius_ft, p.tire_width_ft);
    let sp = s.prev_pos;
    let wb = add(&s.pos, &to_world_v(&mt, &[a[0], a[1] - r, a[2]]));
    let u = unit(&to_body_v(&mm, &sub(&wb, &sp)));
    let art = s.axles[if i < 2 { 0 } else { 1 }].articulation;
    let (ca, sa) = (art.sin(), art.cos());
    let o = to_world_v(&mt, &[ca * r + sa * side * w / 2.0, ca * side * w / 2.0 - sa * r, 0.0]);
    let rf = to_body_v(&mm, &add(&sub(&sp, &c), &o));
    let Some(face) = nearest_face(&part, &rf, &u, false, &WHEEL_ORDER, car.joined) else { return };
    let n_in = scale(&OUT[face], -1.0);
    let nt = to_body_v(&mt, &to_world_v(&mm, &n_in));
    if !(nt[1].abs() > 0.5) || !(nt[1] < -0.5) {
        return;
    }
    let l = hypot2(nt[1], nt[2]);
    let (cy, cz) = if l == 0.0 { (1.0, 0.0) } else { (nt[1] / l, nt[2] / l) };
    let pc = [a[0] + side * w / 2.0, a[1] + r * cy, a[2] + r * cz];
    let q = to_body_v(&mm, &sub(&add(&s.pos, &to_world_v(&mt, &pc)), &c));
    let mut pen = -depth_inside(&part, &q, face) / nt[1];
    if !(pen > s.tires[i].penetration) {
        return;
    }
    if pen > 0.0 {
        pen = crush(car, cab, pen, s, ctx);
        let t = &mut s.tires[i];
        t.normal = to_world_v(&mm, &OUT[face]);
        t.on_ground = true;
    }
    let t = &mut s.tires[i];
    t.penetration = pen;
    set_support_vel(s, i, None);
    s.tires[i].lever = hypot2(r, a[0] + side * w / 2.0);
}

/// The tire contact point against a part (`0x4b6350`, `0x4b9d20`): slots 13 to 16.
fn tire_point_on_part(
    car: &mut SimTopCrush, cab: bool, s: &mut Mtm2TruckState, p: &Mtm2TruckParams, i: usize,
    ctx: &TopCrushContext<'_>,
) {
    let part = if cab { car.cab } else { car.body };
    let c = if cab { car.pos2 } else { car.pos };
    let (mm, mt) = (car.matrix, s.matrix);
    let (r, w) = (p.tire_radius_ft, p.tire_width_ft);
    let sp = s.prev_pos;
    let hub = s.tires[i].hub;
    let h = to_world_v(&mt, &hub);
    let rf = to_body_v(&mm, &sub(&sp, &c));
    let ray = to_body_v(&mm, &sub(&add(&s.pos, &h), &sp));
    if ray[0] == 0.0 && ray[1] == 0.0 && ray[2] == 0.0 {
        return;
    }
    let Some(face) = nearest_face(&part, &rf, &unit(&ray), false, &WHEEL_ORDER, car.joined) else { return };
    let nw = to_world_v(&mm, &scale(&OUT[face], -1.0));
    let nt = to_body_v(&mt, &nw);
    let (a1, a2) = ((-nt[2]).atan2(-nt[1]), (-nt[0]).atan2(-nt[1]));
    let k = r * max(a1.sin().abs(), a2.sin().abs());
    let sx = if nt[0] > 0.0 { 1.0 } else { -1.0 };
    let l = hypot2(nt[1], nt[2]);
    let (ey, ez) = if l == 0.0 { (1.0, 0.0) } else { (nt[1] / l, nt[2] / l) };
    let pt = [hub[0] + w * sx / 2.0, hub[1] + k * ey, hub[2] + k * ez];
    let q = to_body_v(&mm, &sub(&add(&s.pos, &to_world_v(&mt, &pt)), &c));
    let mut depth = depth_inside(&part, &q, face);
    let j = 12 + i;
    if !(depth > s.depths[j]) {
        return;
    }
    if face == TOP {
        depth = crush(car, cab, depth, s, ctx);
    }
    s.depths[j] = depth;
    set_contact_vel(s, j, None);
    s.set_normal(j, &scale(&nw, -1.0));
    s.set_point(j, &pt);
}
