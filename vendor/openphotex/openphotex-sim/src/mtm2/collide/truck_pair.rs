//! Port of `src/sim/mtm2/collide/truck-pair.ts`: what a truck-box pair test shares (MTM2_PHYSICS.md §14.14,
//! §14.17): the pair's contact record, its force law against a pushable box, and where the hubs were last step. Used
//! by the box faces (truck_box.rs) and by Community Patch 4's triangles (cp4/truck_tri.rs).

use crate::mtm2::collide::r#box::SimBox;
use crate::mtm2::constants::INV_G;
use crate::mtm2::math::{cross, to_body, to_world};
use crate::mtm2::truck::dynamics::truck_weight;
use crate::mtm2::truck::params::Mtm2TruckParams;
use crate::mtm2::truck::state::Mtm2TruckState;

pub type V3 = [f64; 3];

/// The truck's mass in slugs.
pub fn truck_mass(p: &Mtm2TruckParams) -> f64 {
    truck_weight(p) * INV_G
}

/// A contact of the truck with the box, as MONSTER.EXE plays the box's sound for one (`0x428bc0`,
/// MONSTER_EXE_ANALYSIS.md "Object sounds"): a hull point that goes deeper into it, a wheel or tire contact point
/// inside it, or one of its corners against a wheel. `speed` is the hardest closing speed of those contacts, ft/s (0
/// when none closes).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoxTouch {
    pub speed: f64,
}

/// The contact a pair test found, for the object's sound (None: none).
pub type Touch = Option<BoxTouch>;

/// Records a contact along `normal_world` (outward from the box), at the truck's speed against the box.
pub fn touched(touch: &mut Touch, s: &Mtm2TruckState, b: &SimBox, normal_world: &[f64; 3]) {
    let iv = to_world(&s.matrix, s.bvel[0], s.bvel[1], s.bvel[2]);
    let closing = -((iv[0] - b.vel[0]) * normal_world[0]
        + (iv[1] - b.vel[1]) * normal_world[1]
        + (iv[2] - b.vel[2]) * normal_world[2]);
    let speed = if closing > 0.0 { closing } else { 0.0 };
    match touch {
        None => *touch = Some(BoxTouch { speed }),
        Some(t) => {
            if speed > t.speed {
                t.speed = speed;
            }
        }
    }
}

/// A force and its moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ForceMoment {
    pub f: V3,
    pub m: V3,
}

/// How the pair works (§14.17): pushable when the box has a mass below the truck's (the box's mass is then the
/// effective mass), else immovable with the truck's mass.
#[derive(Debug, Clone, Copy)]
pub struct Pair {
    pub pushable: bool,
    /// The contact this pair test found, for the object's sound.
    pub touch: Touch,
    pub m_eff: f64,
    /// The pair's force and moment on the box (box axes) and on the truck (body axes). Every contact replaces them;
    /// they are applied once, after the whole pair test (§14.17).
    pub on_box: Option<ForceMoment>,
    pub on_truck: Option<ForceMoment>,
}

/// The pushable force law (§14.17) at a truck point `body` (truck axes) that is `depth` inside the face with outward
/// normal `n`, at `cur` (both box axes). `surface`: a keyframed prop's own surface velocity there (box axes), if any.
/// Returns whether the box was pushed.
pub fn push_point(
    s: &Mtm2TruckState, b: &mut SimBox, body: &V3, cur: &V3, n: &V3, depth: f64, pair: &mut Pair, dt: f64,
    surface: Option<&V3>,
) -> bool {
    let (m, bm) = (&s.matrix, b.matrix);
    let [p, q, r] = s.rates;
    let vt = [
        s.bvel[0] + (r * body[2] - p * body[1]),
        s.bvel[1] + (p * body[0] - q * body[2]),
        s.bvel[2] + (q * body[1] - r * body[0]),
    ];
    let vw = to_world(m, vt[0], vt[1], vt[2]);
    let vtb = to_body(&bm, vw[0], vw[1], vw[2]);
    let [pb, qb, rb] = b.rates;
    let mut vb = [
        b.bvel[0] + (rb * cur[2] - pb * cur[1]),
        b.bvel[1] + (pb * cur[0] - qb * cur[2]),
        b.bvel[2] + (qb * cur[1] - rb * cur[0]),
    ];
    // Community Patch 4 beta 0.54 hotfix 2: a keyframed prop's own surface moves too (box axes; CP4_EXE_ANALYSIS.md 20.5).
    if let Some(sf) = surface {
        for k in 0..3 {
            vb[k] += sf[k];
        }
    }
    let closing = -(n[0] * (vtb[0] - vb[0]) + n[1] * (vtb[1] - vb[1]) + n[2] * (vtb[2] - vb[2]));
    if !(closing >= 0.0) {
        return false;
    }
    let f = (closing / dt) * pair.m_eff;
    set_box_force(pair, cur, &[-f * n[0], -f * n[1], -f * n[2]]);
    let fw = to_world(&bm, f * n[0], f * n[1], f * n[2]);
    set_truck_force(pair, body, &to_body(m, fw[0], fw[1], fw[2]));
    let nw = to_world(&bm, n[0], n[1], n[2]);
    b.pos[0] -= depth * nw[0];
    b.pos[1] -= depth * nw[1];
    b.pos[2] -= depth * nw[2];
    true
}

/// The pair's force on the box, `f` at `at` (box axes), replacing the last one.
pub fn set_box_force(pair: &mut Pair, at: &V3, f: &V3) {
    pair.on_box = Some(ForceMoment { f: *f, m: cross(at, f) });
}

/// The pair's force on the truck, `f` at `at` (body axes), replacing the last one.
pub fn set_truck_force(pair: &mut Pair, at: &V3, f: &V3) {
    pair.on_truck = Some(ForceMoment { f: *f, m: cross(at, f) });
}

/// Where tire `i`'s hub was last step, world feet (tire +0x24, §14.14 step 3): the truck's last position and
/// rotation, and the hub as the step began. The wheels' rays start here, not at the truck's centre.
pub fn last_hub(s: &Mtm2TruckState, i: usize) -> V3 {
    let h = s.tires[i].hub;
    let w = to_world(&s.prev_matrix, h[0], h[1], h[2]);
    [s.prev_pos[0] + w[0], s.prev_pos[1] + w[1], s.prev_pos[2] + w[2]]
}
