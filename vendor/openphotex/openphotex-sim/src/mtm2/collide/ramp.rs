//! Port of `src/sim/mtm2/collide/ramp.ts`: ramps (MTM2_PHYSICS.md §14.19), wedges standing on their position, rising
//! from the back (-z) to the front (+z). Their tops are ground through the height query; the probes keep the
//! terrain's normal on them. Their sides and front end push wheels and hull points out; their edges go to the edge
//! system (§14.19).

use crate::mtm2::collide::edges::{edge_against_truck, EdgeContext, EdgeObstacle, EdgeState};
use crate::mtm2::collide::r#box::ModelBounds;
use crate::mtm2::math::{euler_matrix, hypot2, hypot3, js_sign, to_body, to_world};
use crate::mtm2::truck::params::Mtm2TruckParams;
use crate::mtm2::truck::state::Mtm2TruckState;
use serde::Deserialize;

type V3 = [f64; 3];

#[derive(Debug, Clone, PartialEq)]
pub struct SimRamp {
    pub pos: V3,
    /// Full width (x), length (z) and height (y), feet.
    pub width: f64,
    pub length: f64,
    pub height: f64,
    pub radius: f64,
    pub sin_psi: f64,
    pub cos_psi: f64,
    /// Body-to-world rotation, row-major.
    pub matrix: [f64; 9],
    /// Community Patch 4: a modern ramp's front, centre and rear values, percent (cp4/modern_ramp.rs); None on a plain one.
    pub modern: Option<[f64; 3]>,
}

/// A ramp's SIT record (the TS `Omit<LevelBoxSource, "type">`; the session's init `ramps` entries, whose `bounds`
/// the caller passes separately).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RampSource {
    #[serde(default)]
    pub position_ft: Option<[f64; 3]>,
    #[serde(default)]
    pub theta: f64,
    #[serde(default)]
    pub phi: f64,
    #[serde(default)]
    pub psi: f64,
    /// Length (z), width (x), height (y), feet.
    #[serde(default)]
    pub size_ft: Option<[f64; 3]>,
    #[serde(default)]
    pub mass: f64,
    #[serde(default)]
    pub priority: Option<f64>,
    /// The record's `M` block (Community Patch 4).
    #[serde(default)]
    pub modern_ramp: Option<[f64; 3]>,
}

/// A ramp from its SIT record, sized by its model's bounds when it has one. None without a position.
pub fn create_ramp(src: &RampSource, bounds: Option<&ModelBounds>) -> Option<SimRamp> {
    let pos = src.position_ft?;
    let (length, width, height);
    if let Some(b) = bounds {
        width = b.max[0] - b.min[0];
        height = b.max[1] - b.min[1];
        length = b.max[2] - b.min[2];
    } else {
        let s = src.size_ft.unwrap_or([0.0; 3]);
        length = s[0];
        width = s[1];
        height = s[2];
    }
    let matrix = euler_matrix(src.theta, src.phi, src.psi);
    Some(SimRamp {
        pos,
        width,
        length,
        height,
        radius: (height * height + (width / 2.0) * (width / 2.0) + (length / 2.0) * (length / 2.0)).sqrt(),
        sin_psi: src.psi.sin(),
        cos_psi: src.psi.cos(),
        matrix,
        modern: src.modern_ramp,
    })
}

/// The ramp's top under (x, z), or None when the point is outside its footprint (`0x54feb0`).
pub fn ramp_height_at(r: &SimRamp, x: f64, z: f64) -> Option<f64> {
    let (dx, dz) = (r.pos[0] - x, r.pos[2] - z);
    if !(dx.abs() <= r.radius && dz.abs() <= r.radius) {
        return None;
    }
    let u = r.cos_psi * dx - r.sin_psi * dz;
    let v = r.cos_psi * dz + r.sin_psi * dx;
    if !(-r.width * 0.5 <= u && u <= r.width * 0.5 && -r.length * 0.5 <= v && v <= r.length * 0.5) {
        return None;
    }
    Some(((r.length - (r.length * 0.5 + v)) * r.height) / r.length + r.pos[1])
}

/// The wedge's top over a point in ramp axes, and whether the wedge holds it (`0x48c230`, §14.19). Returns
/// (inside, top).
pub fn inside_ramp(r: &SimRamp, p: &V3) -> (bool, f64) {
    let (a, b) = (r.width * 0.5, r.length * 0.5);
    let top = ((p[2] + b) / (2.0 * b)) * r.height;
    (-b <= p[2] && p[2] <= b && -a <= p[0] && p[0] <= a && 0.0 <= p[1] && p[1] <= top, top)
}

/// A body point's velocity, `bvel + omega x r` with omega = (q, r, p) on (x, y, z).
fn point_velocity(s: &Mtm2TruckState, r: &V3) -> V3 {
    let [p, q, w] = s.rates;
    [s.bvel[0] + (w * r[2] - p * r[1]), s.bvel[1] + (p * r[0] - q * r[2]), s.bvel[2] + (q * r[1] - w * r[0])]
}

/// Push a truck point (body `pb`, ramp axes `pr`) out of the ramp's sides or front end (`0x4b2950`, `0x4b3540`,
/// §14.19). Returns whether it moved the truck.
fn push_out(r: &SimRamp, s: &mut Mtm2TruckState, pb: &V3, pr: &V3) -> bool {
    let (inside, top) = inside_ramp(r, pr);
    if !inside {
        return false;
    }
    // The ramp does not move: w is minus the truck point's velocity, in ramp axes.
    let pv = point_velocity(s, pb);
    let vw = to_world(&s.matrix, pv[0], pv[1], pv[2]);
    let vr = to_body(&r.matrix, vw[0], vw[1], vw[2]);
    let w = [-vr[0], -vr[1], -vr[2]];
    let (a, b) = (r.width * 0.5, r.length * 0.5);
    let dx = ((if w[0] <= 0.0 { -a } else { a }) - pr[0]).abs();
    let dy = (top - pr[1]).abs();
    let dz = ((if w[2] <= 0.0 { -b } else { b }) - pr[2]).abs();
    let tx = if w[0] == 0.0 { 100.0 } else { dx / w[0] };
    let ty = if w[1] == 0.0 { 1e6 } else { dy / w[1] };
    let tz = if w[2] == 0.0 { 100.0 } else { dz / w[2] };
    let (n, t): (V3, f64);
    if ty.abs() <= tx.abs() {
        if !(tz.abs() < ty.abs() && tz > 0.0) {
            return false;
        }
        n = [0.0, 0.0, 1.0];
        t = tz;
    } else if tz.abs() <= tx.abs() {
        if !(tz > 0.0) {
            return false;
        }
        n = [0.0, 0.0, 1.0];
        t = tz;
    } else {
        if tx == 0.0 {
            return false;
        }
        n = [js_sign(tx), 0.0, 0.0];
        t = tx;
    }
    let k = t.abs();
    let push = to_world(&r.matrix, w[0] * k + n[0] * 0.2, w[1] * k + n[1] * 0.2, w[2] * k + n[2] * 0.2);
    for i in 0..3 {
        s.pos[i] += push[i];
    }
    true
}

/// The slope's outward normal, world (`+0xf8`, §14.19): `unit(0, 2b, -H)` turned with the ramp.
pub fn ramp_slope_normal(r: &SimRamp) -> V3 {
    let l = hypot2(r.length, r.height);
    if l == 0.0 { [0.0, 1.0, 0.0] } else { to_world(&r.matrix, 0.0, r.length / l, -r.height / l) }
}

/// The five edges the edge system tests, world (`0x4b17c0`, §14.19): c0 c2, c1 c3, c2 c4, c3 c5, c2 c3.
pub fn ramp_edges(r: &SimRamp) -> [[V3; 2]; 5] {
    let (a, b, h) = (r.width * 0.5, r.length * 0.5, r.height);
    let local: [V3; 6] = [[-a, 0.0, b], [a, 0.0, b], [-a, h, b], [a, h, b], [-a, 0.0, -b], [a, 0.0, -b]];
    let c = local.map(|v| {
        let w = to_world(&r.matrix, v[0], v[1], v[2]);
        [r.pos[0] + w[0], r.pos[1] + w[1], r.pos[2] + w[2]]
    });
    [[c[0], c[2]], [c[1], c[3]], [c[2], c[4]], [c[3], c[5]], [c[2], c[3]]]
}

/// The ramp's sides and front end as walls for a truck's wheels, then its hull points (`0x4b2580`, §14.19); then,
/// given the edge state, its edges (`0x4b17c0`, §14.26). The edge contacts' forces are discarded, as the game's ramp
/// pair does.
pub fn collide_truck_ramp(
    r: &SimRamp, s: &mut Mtm2TruckState, p: &Mtm2TruckParams, edges: Option<(&EdgeState, &EdgeContext<'_>)>,
) {
    let rho = hypot2(p.tire_width_ft * 0.5, p.tire_radius_ft);
    let to_ramp = |s: &Mtm2TruckState, b: &V3| -> V3 {
        let w = to_world(&s.matrix, b[0], b[1], b[2]);
        to_body(&r.matrix, s.pos[0] + w[0] - r.pos[0], s.pos[1] + w[1] - r.pos[1], s.pos[2] + w[2] - r.pos[2])
    };
    for ti in 0..4 {
        let hub = s.tires[ti].hub;
        let hw = to_world(&s.matrix, hub[0], hub[1], hub[2]);
        let d = [s.pos[0] + hw[0] - r.pos[0], s.pos[1] + hw[1] - r.pos[1], s.pos[2] + hw[2] - r.pos[2]];
        if !(hypot3(d[0], d[1], d[2]) < r.radius + rho) {
            continue;
        }
        let dr = to_body(&r.matrix, d[0], d[1], d[2]);
        let (fx, fz) = (dr[0] / r.width, dr[2] / r.length);
        let sgn = |v: f64| if v == 0.0 { 1.0 } else { js_sign(v) };
        let toward: V3 = if fx.abs() <= fz.abs() { [0.0, 0.0, -sgn(fz)] } else { [-sgn(fx), 0.0, 0.0] };
        let tw = to_world(&r.matrix, toward[0], toward[1], toward[2]);
        let g = to_body(&s.matrix, tw[0], tw[1], tw[2]);
        let side = if g[0] > 0.0 { 1.0 } else { -1.0 };
        let gl = hypot2(g[1], g[2]);
        let (gy, gz) = if gl == 0.0 { (1.0, 0.0) } else { (g[1] / gl, g[2] / gl) };
        let pb = [
            hub[0] + side * p.tire_width_ft * 0.5,
            hub[1] + p.tire_radius_ft * gy,
            hub[2] + p.tire_radius_ft * gz,
        ];
        let pr = to_ramp(s, &pb);
        push_out(r, s, &pb, &pr);
    }
    for j in 0..12 {
        let pb = s.point(j);
        let pr = to_ramp(s, &pb);
        push_out(r, s, &pb, &pr);
    }
    let Some((state, ctx)) = edges else { return };
    let obstacle = EdgeObstacle { pos: r.pos, matrix: r.matrix, vel: [0.0; 3], rates: [0.0; 3] };
    for [w0, w1] in ramp_edges(r) {
        edge_against_truck(&w0, &w1, &obstacle, s, p, state, ctx);
    }
}
