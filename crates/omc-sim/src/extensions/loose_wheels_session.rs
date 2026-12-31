//! Loose Wheels in the simulation ("Wheels damage"), ported from OpenMTM2 `src/game/extensions/loose-wheels-session.js`
//! (the rules are `omc_rules::extensions::loose_wheels`; docs/EXTENSIONS.md, "Mutator: Loose Wheels"). It measures each
//! truck's hits as Combat does (loose_wheels_core.rs), wears and throws the wheels, lets a truck limp on its stubs, and
//! puts everything back after the wait or the pit crew's hold. A mutator: it rides on any race beside the mode
//! (`Session`'s `mutator`), at the hooks it has.

use super::loose_wheels_core::{hit_step, record_touch, stub_step, stubs_of, two, world_velocity, Fights, HitRecord, LooseWheels, OWNER_MUTATOR};
use super::ExtensionRuntime;
use crate::session::{Session, TruckModel};
use omc_rules::extensions::combat::{closing_speed, engage_share, impact_of, ram_shares, roll_cost, truck_share, Impact, IMPACT, TOUCH_MEMORY_S};
use omc_rules::extensions::combat_debris::Seeded;
use omc_rules::extensions::loose_wheels::{call_pit, create_wheel_state, dents_of, pit_hold_s, repair_due, restore_wheels, wheel_hit, wheel_view, WheelState, WheelsOff, CPU_REPAIR_S, DEFAULT_REPAIR_S, WHEEL};
use serde_json::{json, Value};

/// The impacts kept for the drawing's debris.
const HITS_KEPT: usize = 24;
/// How fast a truck's "fastest lately" eases down (ft/s a second), for the cost of a flip (as Combat).
const ROLL_EASE_FT_S2: f64 = 40.0;

pub struct Per {
    pub rec: HitRecord,
    rand: Seeded,
    fast: f64,
    over: bool,
}

pub struct LooseWheelsRuntime {
    repair_s: f64,
    pub wheels: Vec<WheelState>,
    pub per: Vec<Per>,
    fights: Fights,
    hits: Vec<Value>,
    log: Vec<Value>,
    /// The body's dents from counted hits (`dents_of`), for the race screen's crash damage.
    dents: Vec<Value>,
    next_id: u64,
    loose: LooseWheels,
    step: f64,
}

/// The runtime from its payload (`{ mode: "loose-wheels", repairS }`) for `count` trucks (`createLooseWheelsRuntime`).
pub fn create_loose_wheels_runtime(payload: &Value, count: usize) -> LooseWheelsRuntime {
    let repair_s = payload.get("repairS").and_then(Value::as_f64).filter(|r| r.is_finite()).map_or(DEFAULT_REPAIR_S, |r| r.max(0.0));
    LooseWheelsRuntime {
        repair_s,
        wheels: (0..count).map(|_| create_wheel_state(WHEEL)).collect(),
        per: (0..count).map(|i| Per { rec: HitRecord::default(), rand: Seeded::new(0x0051_ed27 ^ (i as u32).wrapping_mul(7919).wrapping_add(3)), fast: 0.0, over: false }).collect(),
        fights: Fights::new(),
        hits: Vec::new(),
        log: Vec::new(),
        dents: Vec::new(),
        next_id: 1,
        loose: LooseWheels::new(OWNER_MUTATOR),
        step: 1.0 / 60.0,
    }
}

/// The clock: the race's, or the session's time in free roam.
fn clock(s: &Session) -> f64 {
    s.race.as_ref().map_or_else(|| s.now(), |r| r.clock - r.start_time)
}

impl LooseWheelsRuntime {
    fn judged(s: &Session, i: usize) -> bool {
        s.trucks.get(i).is_some_and(|t| !t.remote)
    }

    fn wait_of(&self, s: &Session, i: usize) -> f64 {
        if s.trucks[i].autopilot && self.repair_s == 0.0 {
            CPU_REPAIR_S
        } else {
            self.repair_s
        }
    }

    fn lose(&mut self, s: &mut Session, i: usize, result: &WheelsOff) {
        for &w in &result.off {
            let mut rand = self.per[i].rand;
            self.loose.throw(s, i, w, &mut rand, &mut self.next_id);
            self.per[i].rand = rand;
            self.log.push(json!({ "id": self.next_id, "kind": "wheel", "truck": i, "wheel": w, "axle": result.axle }));
            self.next_id += 1;
        }
        if self.log.len() > HITS_KEPT {
            let extra = self.log.len() - HITS_KEPT;
            self.log.drain(..extra);
        }
    }

    fn settle(&mut self, s: &mut Session, i: usize, h: super::loose_wheels_core::HitUnderWay) {
        let now = clock(s);
        let met = self.per[i].rec.met.filter(|m| now - m.at <= TOUCH_MEMORY_S);
        let mut impact = impact_of(h.dv, h.excess, met.map(|m| m.toward));
        if let Some(m) = met {
            impact.amount *= ram_shares(m.close, m.theirs).a * truck_share(closing_speed(m.close, m.theirs)) * engage_share(h.start - m.since);
        }
        if !(impact.amount >= IMPACT.least) {
            return;
        }
        let result = wheel_hit(&mut self.wheels[i], &impact, now, pit_hold_s(self.repair_s));
        // The truck's destructible parts (truck_parts.rs), worn as the wheel at their corner is.
        s.wear_parts(i, &impact);
        for d in dents_of(&s.trucks[i].params.scrape_points, &impact) {
            self.dents.push(json!({ "id": self.next_id, "truck": i, "zone": d.zone, "steps": d.steps, "force": d.force }));
            self.next_id += 1;
        }
        if self.dents.len() > HITS_KEPT * 2 {
            let extra = self.dents.len() - HITS_KEPT * 2;
            self.dents.drain(..extra);
        }
        if !result.off.is_empty() {
            let st = &s.trucks[i].state;
            self.hits.push(json!({
                "id": self.next_id, "truck": i, "kind": impact.kind, "by": met.map_or(-1, |m| m.other as i64), "pos": [st.pos[0], st.pos[1] + 1.0, st.pos[2]],
                "normal": [0, 1, 0], "force": impact.amount, "vel": world_velocity(st),
            }));
            self.next_id += 1;
            if self.hits.len() > HITS_KEPT {
                self.hits.remove(0);
            }
        }
        self.lose(s, i, &result);
    }

    fn rolled(&mut self, s: &mut Session, i: usize, speed: f64) {
        let p = &mut self.per[i];
        p.fast = speed.max(p.fast - ROLL_EASE_FT_S2 * self.step);
        let over = s.trucks[i].state.matrix[4] < 0.0;
        if over && !p.over && Self::judged(s, i) {
            let fast = p.fast;
            let roll = Impact { kind: "roll", amount: roll_cost(fast), side: 1.0, end: 1.0 };
            let result = wheel_hit(&mut self.wheels[i], &roll, clock(s), pit_hold_s(self.repair_s));
            self.lose(s, i, &result);
            s.wear_parts(i, &roll);
        }
        self.per[i].over = over;
    }
}

impl ExtensionRuntime for LooseWheelsRuntime {
    fn id(&self) -> &'static str {
        "loose-wheels"
    }

    fn debug(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }

    fn start(&mut self, s: &mut Session) {
        self.step = s.world.step;
        s.parts.use_hit_points();
    }

    /// A truck that has lost a wheel drives on the ground that hides it (combat_ground.rs); MTM2's model only.
    fn lost_wheels(&self, s: &Session, i: usize) -> Option<[bool; 4]> {
        let t = s.trucks.get(i)?;
        (matches!(t.model, TruckModel::Mtm2) && t.params.tire_radius_ft > 0.0).then_some(self.wheels[i].lost)
    }

    fn touch(&mut self, s: &Session, a: usize, b: usize) {
        let (pa, pb) = two(&mut self.per, a, b);
        record_touch(&mut self.fights, &s.trucks[a].state, &s.trucks[b].state, &mut pa.rec, &mut pb.rec, a, b, clock(s));
    }

    fn tick(&mut self, s: &mut Session) {
        let now = clock(s);
        for i in 0..s.trucks.len() {
            let v = world_velocity(&s.trucks[i].state);
            self.rolled(s, i, (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt());
            let active = !(s.trucks[i].state.heli_timer > 0.0 || s.in_flight(i) || !Self::judged(s, i));
            if let Some(h) = hit_step(&mut self.per[i].rec, &s.trucks[i].state, v, now, active) {
                self.settle(s, i, h);
            }
            let wait = self.wait_of(s, i);
            if Self::judged(s, i) && repair_due(&self.wheels[i], now, wait) {
                let pit = self.wheels[i].pit_until.is_some();
                restore_wheels(&mut self.wheels[i], WHEEL, pit);
                // The pit crew puts the body right, its parts too; the wait does not.
                if pit {
                    s.parts.restore(i);
                }
            }
        }
    }

    /// Before each truck's step: a lost wheel has no grip and a stub drags; the pit crew holds the truck still.
    fn after_truck_step(&mut self, s: &mut Session, i: usize) {
        if s.trucks[i].remote {
            return;
        }
        let step = s.world.step;
        let st = &mut s.trucks[i].state;
        if self.wheels[i].pit_until.is_some() {
            st.controls.throttle = 0.0;
            st.controls.brake_front = 1.0;
            st.controls.brake_rear = 1.0;
        }
        stub_step(st, &self.wheels[i].lost, step);
    }

    /// The pit crew (the Crash Damage key).
    fn action(&mut self, s: &mut Session, name: &str, i: usize) {
        if name == "pit" && Self::judged(s, i) {
            call_pit(&mut self.wheels[i], clock(s), pit_hold_s(self.repair_s), s.parts.missing(i));
        }
    }

    fn view(&self, s: &Session, _since: f64) -> Value {
        let now = clock(s);
        json!({
            "mode": "loose-wheels",
            "trucks": (0..s.trucks.len()).map(|i| wheel_view(&self.wheels[i], now, self.wait_of(s, i), WHEEL)).collect::<Vec<_>>(),
            "log": self.log, "hits": self.hits, "dents": self.dents,
            "loose": self.loose.view(s),
            "stubs": stubs_of(&s.trucks, &|i| self.wheels[i].lost),
        })
    }

    /// Online: the wheels of the trucks this machine judges, `[{ truck, lost, axles, wear, repairs, pits }]` (`lost` and
    /// `axles` bit masks, `wear` each wheel's share left).
    fn net_own(&self, s: &Session) -> Option<Value> {
        let mut out = Vec::new();
        for (i, w) in self.wheels.iter().enumerate() {
            if !Self::judged(s, i) {
                continue;
            }
            let mask = |b: &[bool]| b.iter().enumerate().fold(0u32, |m, (k, &on)| if on { m | (1 << k) } else { m });
            out.push(json!({
                "truck": i, "lost": mask(&w.lost), "axles": mask(&w.axles),
                "wear": w.wheels.iter().map(|v| ((v / WHEEL).clamp(0.0, 1.0) * 100.0).round() / 100.0).collect::<Vec<_>>(),
                "repairs": w.repairs, "pits": w.pits,
            }));
        }
        Some(Value::Array(out))
    }

    /// Online: another machine's trucks' wheels (`net_own`'s shape): a wheel it lost is thrown here too, a repair puts
    /// them back.
    fn apply_net_own(&mut self, s: &mut Session, _from: i64, list: &Value) -> bool {
        let int = |v: Option<&Value>| v.and_then(Value::as_f64).filter(|x| x.fract() == 0.0);
        for u in list.as_array().map_or(&[][..], |a| a.as_slice()) {
            let Some(i) = int(u.get("truck")).filter(|&i| i >= 0.0).map(|i| i as usize) else { continue };
            if i >= s.trucks.len() || Self::judged(s, i) {
                continue;
            }
            let (repairs, pits) = (int(u.get("repairs")), int(u.get("pits")));
            let w = &mut self.wheels[i];
            if let Some(r) = repairs.filter(|&r| r > f64::from(w.repairs)) {
                let pit = pits.is_some_and(|p| p > f64::from(w.pits));
                restore_wheels(w, WHEEL, pit);
                w.repairs = r as u32;
            }
            if let Some(p) = pits {
                w.pits = p.max(0.0) as u32;
            }
            let lost_bits = u.get("lost").and_then(Value::as_f64).unwrap_or(0.0) as i64;
            let axle_bits = u.get("axles").and_then(Value::as_f64).unwrap_or(0.0) as i64;
            let mut off = Vec::new();
            for k in 0..4 {
                let lost = lost_bits & (1 << k) != 0;
                if lost && !w.lost[k] {
                    off.push(k);
                }
                w.lost[k] = lost;
            }
            for k in 0..2 {
                w.axles[k] = axle_bits & (1 << k) != 0;
            }
            if let Some(wear) = u.get("wear").and_then(Value::as_array) {
                for (k, share) in wear.iter().enumerate().take(4) {
                    if let Some(x) = share.as_f64().filter(|x| x.is_finite()) {
                        w.wheels[k] = x * WHEEL;
                    }
                }
            }
            if !off.is_empty() {
                if w.down_since.is_none() {
                    w.down_since = Some(clock(s));
                }
                self.lose(s, i, &WheelsOff { off, axle: -1 });
            }
            let w = &mut self.wheels[i];
            if !w.lost.iter().any(|x| *x) {
                w.down_since = None;
            }
        }
        true
    }
}
