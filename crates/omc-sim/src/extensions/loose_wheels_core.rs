//! What Combat and Loose Wheels share in the simulation, ported from OpenMTM2
//! `src/game/extensions/loose-wheels-core.js` (docs/EXTENSIONS.md): measuring a truck's hit from its change of velocity
//! step by step, throwing a lost wheel as a loose box every truck can hit, and the bare axle end that drags on the
//! ground. The rules for what a hit does live in each mode (`omc_rules::extensions::combat`, `loose_wheels`).
//!
//! The loose boxes are the session's (`Session::loose_boxes`): it lists, steps and collides them as the JS lists a
//! mode's `movableBoxes`; each runtime keeps what it knows of its own (`LooseWheels`).

use crate::session::{Session, Truck};
use omc_rules::extensions::combat::{closing_speed, ENGAGE, IMPACT, STUB_DRAG_FT_S2, TOUCH_MEMORY_S};
use omc_rules::extensions::combat_debris::Seeded;
use openphotex_sim::mtm2::{create_box, Mtm2TruckState};
use serde_json::{json, Value};
use std::collections::HashMap;

/// A loose wheel's mass (slugs, about 400 lb), and the most kept, loose parts included (`Session::add_loose_box`); the
/// oldest goes first.
pub const LOOSE_WHEEL_SLUGS: f64 = 12.0;
pub const MOST_LOOSE: usize = 12;
/// A hit lasts at most this many steps before it is counted.
pub const HIT_STEPS: u32 = 8;

/// `toBody`: a world vector in the body's axes.
pub fn to_body(m: &[f64; 9], v: &[f64; 3]) -> [f64; 3] {
    [m[0] * v[0] + m[3] * v[1] + m[6] * v[2], m[1] * v[0] + m[4] * v[1] + m[7] * v[2], m[2] * v[0] + m[5] * v[1] + m[8] * v[2]]
}

/// `toWorld`: a body vector in the world's axes.
pub fn to_world(m: &[f64; 9], v: &[f64; 3]) -> [f64; 3] {
    [m[0] * v[0] + m[1] * v[1] + m[2] * v[2], m[3] * v[0] + m[4] * v[1] + m[5] * v[2], m[6] * v[0] + m[7] * v[1] + m[8] * v[2]]
}

/// `worldVelocity`.
pub fn world_velocity(s: &Mtm2TruckState) -> [f64; 3] {
    to_world(&s.matrix, &s.bvel)
}

/// Where a truck's wheel hub is in the world (`hubPosition`).
pub fn hub_position(t: &Truck, wheel: usize) -> [f64; 3] {
    let s = &t.state;
    let w = to_world(&s.matrix, &t.params.hubs[wheel]);
    [s.pos[0] + w[0], s.pos[1] + w[1], s.pos[2] + w[2]]
}

/// The session's list a runtime's loose boxes are in: the mode's first, then the mutator's (the JS's `extraBoxes`).
pub const OWNER_MODE: u8 = 0;
pub const OWNER_MUTATOR: u8 = 1;

/// One loose wheel as its runtime knows it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Loose {
    pub id: u64,
    pub truck: usize,
    pub wheel: usize,
    pub seed: u64,
}

/// The loose wheels of one runtime (`createLooseWheels`); one whose box the session let go of is dropped at the next
/// throw.
#[derive(Debug, Clone, Default)]
pub struct LooseWheels {
    pub owner: u8,
    pub loose: Vec<Loose>,
}

impl LooseWheels {
    pub fn new(owner: u8) -> LooseWheels {
        LooseWheels { owner, loose: Vec::new() }
    }

    /// Truck `i`'s wheel thrown off (`throw`): a box with the hub's velocity, kicked out and up. `next_id` numbers it
    /// (in the mode's own series, after the dice).
    pub fn throw(&mut self, s: &mut Session, i: usize, wheel: usize, rand: &mut Seeded, next_id: &mut u64) {
        let t = &s.trucks[i];
        let (st, p) = (&t.state, &t.params);
        let pos = hub_position(t, wheel);
        let side = if wheel.is_multiple_of(2) { 1.0 } else { -1.0 };
        let out = to_world(&st.matrix, &[side * 14.0, 10.0, 0.0]);
        let v = world_velocity(st);
        let mut b = create_box(&pos, &[p.tire_width_ft, p.tire_radius_ft * 2.0, p.tire_radius_ft * 2.0], LOOSE_WHEEL_SLUGS, &[st.euler[0], st.euler[1], st.euler[2]]);
        for k in 0..3 {
            b.vel[k] = v[k] + out[k];
        }
        b.bvel = to_body(&b.matrix, &b.vel);
        let r0 = (rand.next() - 0.5) * 6.0;
        let r2 = (rand.next() - 0.5) * 6.0;
        b.rates = [r0, side * 4.0, r2];
        let id = *next_id;
        *next_id += 1;
        self.loose.push(Loose { id, truck: i, wheel, seed: id * 7919 });
        s.add_loose_box(self.owner, id, b);
        self.loose.retain(|l| s.loose_box(self.owner, l.id).is_some());
    }

    /// The loose wheels for the drawing (`view`): `{ id, truck, wheel, seed, pos, matrix }`.
    pub fn view(&self, s: &Session) -> Vec<Value> {
        self.loose
            .iter()
            .filter_map(|l| {
                let b = s.loose_box(self.owner, l.id)?;
                Some(json!({ "id": l.id, "truck": l.truck, "wheel": l.wheel, "seed": l.seed, "pos": b.pos, "matrix": b.matrix }))
            })
            .collect()
    }
}

/// A hit under way, in body axes (`{ dv, excess, steps, start }`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct HitUnderWay {
    pub dv: [f64; 3],
    pub excess: f64,
    pub steps: u32,
    pub start: f64,
}

/// A truck's last meeting with another (`met`): who, when, when their fight began, how fast each closed on the
/// other, and where the other was (body axes and world).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Met {
    pub other: usize,
    pub at: f64,
    pub since: f64,
    pub close: f64,
    pub theirs: f64,
    pub toward: [f64; 3],
    pub toward_world: [f64; 3],
}

/// A truck's record of its hits: its last velocity, the hit under way, its last meeting.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct HitRecord {
    pub prev_vel: Option<[f64; 3]>,
    pub hit: Option<HitUnderWay>,
    pub met: Option<Met>,
}

/// One step of a truck's hit under way (`hitStep`): `v` its world velocity now. The hit when it is over (and cleared),
/// else none. `active` false (in the helicopter, judged on another machine) drops any hit.
pub fn hit_step(rec: &mut HitRecord, s: &Mtm2TruckState, v: [f64; 3], now: f64, active: bool) -> Option<HitUnderWay> {
    let before = rec.prev_vel.replace(v);
    let Some(before) = before.filter(|_| active) else {
        rec.hit = None;
        return None;
    };
    let d = [v[0] - before[0], v[1] - before[1], v[2] - before[2]];
    let size = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    if size > IMPACT.step_ft_s {
        let h = rec.hit.get_or_insert(HitUnderWay { start: now, ..Default::default() });
        let b = to_body(&s.matrix, &d);
        for k in 0..3 {
            h.dv[k] += b[k];
        }
        h.excess += size - IMPACT.step_ft_s;
        h.steps += 1;
        if h.steps >= HIT_STEPS {
            return rec.hit.take();
        }
    } else if rec.hit.is_some() {
        return rec.hit.take();
    }
    None
}

/// Before a truck's step (`stubStep`): a lost wheel has no grip and never touches; each stub on the ground drags the
/// truck. Returns the stubs on the ground.
pub fn stub_step(state: &mut Mtm2TruckState, lost: &[bool; 4], step: f64) -> usize {
    let mut stubs = 0;
    for w in 0..4 {
        if !lost[w] {
            continue;
        }
        let tire = &mut state.tires[w];
        if tire.penetration > -0.1 {
            stubs += 1;
        }
        tire.on_ground = false;
        tire.grip = 0.0;
    }
    if stubs > 0 {
        let speed = state.bvel[0].hypot(state.bvel[2]);
        if speed > 0.0 {
            let keep = (speed - STUB_DRAG_FT_S2 * stubs as f64 * step).max(0.0) / speed;
            state.bvel[0] *= keep;
            state.bvel[2] *= keep;
        }
    }
    stubs
}

/// The bare axle ends on the ground, for the drawing's sparks (`stubsOf`): `{ truck, wheel, pos, speed }`.
pub fn stubs_of(trucks: &[Truck], lost_of: &dyn Fn(usize) -> [bool; 4]) -> Vec<Value> {
    let mut out = Vec::new();
    for (i, t) in trucks.iter().enumerate() {
        for (w, &lost) in lost_of(i).iter().enumerate() {
            if !lost || t.state.tires[w].penetration <= -0.1 {
                continue;
            }
            out.push(json!({ "truck": i, "wheel": w, "pos": hub_position(t, w), "speed": t.state.bvel[0].hypot(t.state.bvel[2]) }));
        }
    }
    out
}

/// A pair of trucks' fight (`ENGAGE`): when it began, when they last touched.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fight {
    pub since: f64,
    pub at: f64,
}

/// The pairs' fights, keyed by the lower truck then the higher.
pub type Fights = HashMap<(usize, usize), Fight>;

/// Trucks `a` and `b` touched at `now` (`recordTouch`): each one's record gets who it met, how fast each closed on the
/// other, where the other was and when their fight began. The pair's fight goes on while they touch or stay apart for
/// less than `apart_s`; a hard new blow after a short gap starts a new one. A blow keeps the closing speeds of its first
/// step for `TOUCH_MEMORY_S`.
#[allow(clippy::too_many_arguments)]
pub fn record_touch(fights: &mut Fights, sa: &Mtm2TruckState, sb: &Mtm2TruckState, pa: &mut HitRecord, pb: &mut HitRecord, a: usize, b: usize, now: f64) {
    let (va, vb) = (world_velocity(sa), world_velocity(sb));
    let d = [sb.pos[0] - sa.pos[0], sb.pos[1] - sa.pos[1], sb.pos[2] - sa.pos[2]];
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    let len = if len == 0.0 || len.is_nan() { 1.0 } else { len };
    let u = [d[0] / len, d[1] / len, d[2] / len];
    // How fast each was going into the other, along the line between them.
    let close_a = va[0] * u[0] + va[1] * u[1] + va[2] * u[2];
    let close_b = -(vb[0] * u[0] + vb[1] * u[1] + vb[2] * u[2]);
    let key = if a < b { (a, b) } else { (b, a) };
    let was = fights.get(&key).copied();
    let gap = was.map_or(f64::INFINITY, |w| now - w.at);
    let fresh = gap > ENGAGE.apart_s || (gap >= ENGAGE.rehit_gap_s && closing_speed(close_a, close_b) >= IMPACT.truck_full_ft_s);
    let mut fight = if fresh { Fight { since: now, at: now } } else { was.expect("a fight under way") };
    fight.at = now;
    fights.insert(key, fight);
    let first = now - fight.since <= TOUCH_MEMORY_S;
    let fa = pa.met.filter(|m| first && m.other == b && m.since == fight.since);
    let fb = pb.met.filter(|m| first && m.other == a && m.since == fight.since);
    let back = [-d[0], -d[1], -d[2]];
    pa.met = Some(Met { other: b, at: now, since: fight.since, close: fa.map_or(close_a, |m| m.close), theirs: fa.map_or(close_b, |m| m.theirs), toward: to_body(&sa.matrix, &d), toward_world: d });
    pb.met = Some(Met { other: a, at: now, since: fight.since, close: fb.map_or(close_b, |m| m.close), theirs: fb.map_or(close_a, |m| m.theirs), toward: to_body(&sb.matrix, &back), toward_world: back });
}

/// Records `a` and `b` of a per-truck list, both mutable.
pub fn two<T>(v: &mut [T], a: usize, b: usize) -> (&mut T, &mut T) {
    assert!(a != b, "a pair of one");
    if a < b {
        let (x, y) = v.split_at_mut(b);
        (&mut x[a], &mut y[0])
    } else {
        let (x, y) = v.split_at_mut(a);
        (&mut y[0], &mut x[b])
    }
}
