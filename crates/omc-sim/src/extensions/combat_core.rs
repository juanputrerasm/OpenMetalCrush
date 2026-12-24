//! Combat's damage in the simulation, shared by the modes that fight with it (Combat, Deathmatch), ported from OpenMTM2
//! `src/game/extensions/combat-core.js` (docs/EXTENSIONS.md). It measures each truck's hits from its change of
//! velocity step by step, with who it met (`touch`), and applies them (`omc_rules::extensions::combat`); takes a lost
//! wheel off the ground (combat_ground.rs) and throws it as a loose object every truck can hit; drags the bare axle
//! ends; holds a hurt engine's throttle and a hurt gearbox's gears; credits the trucks that dealt the damage; and
//! carries each machine's trucks over the network. What a wreck does to the race is the mode's.
//!
//! The JS's hooks are the mode's here: `can_damage` is passed in where it is asked, the mode's own fields in a truck's
//! network state are closures, and the wrecks and quits the core decides are queued (`events`) for the mode to act on
//! right after the call (the JS calls `onWrecked` and `onQuit` inline; neither changes what the rest of the call reads).

use super::loose_wheels_core::{hit_step, record_touch, stub_step, stubs_of, to_world, two, world_velocity, Fights, HitRecord, HitUnderWay, LooseWheels, OWNER_MODE};
use super::party_common::{following, since_start};
use crate::session::{Session, TruckModel};
use omc_rules::extensions::combat::{
    apply_hit, closing_speed, combat_truck_view, crawling, create_combat, credit_damage, engage_share, engine_power, gearbox_step, impact_of, quit, ram_shares, repair,
    roll_cost, running, say, truck_share, wreck, Combat, CombatEvent, CombatOptions, GearMemory, Impact, Repaired, CRAWL_THROTTLE, CRAWL_TOP_FT_S, IMPACT,
    TOUCH_MEMORY_S,
};
use omc_rules::extensions::combat_debris::Seeded;
use serde_json::{json, Map, Value};
use std::collections::HashMap;

/// The impacts kept for the drawing's debris.
pub const HITS_KEPT: usize = 24;
/// How fast a truck's "fastest lately" eases down (ft/s a second), for the cost of a flip.
pub const ROLL_EASE_FT_S2: f64 = 40.0;

/// Each truck's own: its lost wheels (the ground reads them), its hits, its gearbox, its dice, the progress credited,
/// its fastest lately and whether it is over on its back or side.
#[derive(Debug, Clone)]
pub struct Per {
    pub lost: [bool; 4],
    pub rec: HitRecord,
    pub gearbox: GearMemory,
    pub rand: Seeded,
    pub progress: f64,
    pub laps: u32,
    pub fast: f64,
    pub over: bool,
}

/// An impact kept for the drawing's debris (`hits`).
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub id: u64,
    pub truck: usize,
    pub kind: &'static str,
    pub by: i64,
    pub pos: [f64; 3],
    pub normal: [f64; 3],
    pub force: f64,
    pub vel: [f64; 3],
}

impl Hit {
    pub fn to_value(&self) -> Value {
        json!({ "id": self.id, "truck": self.truck, "kind": self.kind, "by": self.by, "pos": self.pos, "normal": self.normal, "force": self.force, "vel": self.vel })
    }
}

/// What the core decided that the mode acts on (`onWrecked`, `onQuit`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CoreEvent {
    /// Truck `i` was wrecked by truck `by` (-1 none), here or (`remote`) on its own machine.
    Wrecked { i: usize, by: i64, remote: bool },
    Quit(usize),
}

/// Credits owed to a truck judged elsewhere: running totals.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Owed {
    pub hp: f64,
    pub wrecks: u32,
}

/// The damage of a fight (`createCombatCore`).
pub struct CombatCore {
    pub c: Combat,
    pub per: Vec<Per>,
    pub hits: Vec<Hit>,
    fights: Fights,
    next_id: u64,
    pub wheels_loose: LooseWheels,
    remote_at_start: Vec<bool>,
    owed: Vec<Owed>,
    /// What each other machine has owed this machine's trucks so far, by its sender truck.
    owed_seen: HashMap<i64, HashMap<usize, Owed>>,
    /// Who wrecked each truck last (-1 nobody).
    pub wrecked_by: Vec<i64>,
    /// The wrecks and quits decided since the mode last took them.
    pub events: Vec<CoreEvent>,
    step: f64,
}

impl CombatCore {
    /// The core for `count` trucks; the trucks driven remotely at the start are read at `start`.
    pub fn new(count: usize, options: CombatOptions<'_>) -> CombatCore {
        CombatCore {
            c: create_combat(count, options),
            per: (0..count)
                .map(|i| Per {
                    lost: [false; 4],
                    rec: HitRecord::default(),
                    gearbox: GearMemory::default(),
                    rand: Seeded::new(0x9e37_79b9 ^ (i as u32).wrapping_mul(7919).wrapping_add(1)),
                    progress: 0.0,
                    laps: 0,
                    fast: 0.0,
                    over: false,
                })
                .collect(),
            hits: Vec::new(),
            fights: Fights::new(),
            next_id: 1,
            wheels_loose: LooseWheels::new(OWNER_MODE),
            remote_at_start: vec![false; count],
            owed: vec![Owed::default(); count],
            owed_seen: HashMap::new(),
            wrecked_by: vec![-1; count],
            events: Vec::new(),
            step: 1.0 / 60.0,
        }
    }

    /// Once the session is built: who is driven remotely, and the step.
    pub fn start(&mut self, s: &mut Session) {
        s.parts.use_hit_points();
        self.remote_at_start = s.trucks.iter().map(|t| t.remote).collect();
        self.step = s.world.step;
    }

    /// The clock (`race.clock - race.startTime`).
    pub fn clock(s: &Session) -> f64 {
        since_start(s)
    }

    /// Whether truck `i` is judged on this machine (`judgedHere`): only the machine that drives a truck sees its own
    /// crashes; the owner's also judges its computer trucks and any left by a player.
    pub fn judged_here(&self, s: &Session, i: usize) -> bool {
        s.trucks.get(i).is_some_and(|t| !t.remote) && (!self.remote_at_start[i] || !following(s))
    }

    /// Credit `by` for a hit: here when it is judged here, else owed to its machine.
    fn credit(&mut self, s: &Session, by: i64, hp: f64, wrecked: bool) {
        if by < 0 || by as usize >= s.trucks.len() {
            return;
        }
        if self.judged_here(s, by as usize) {
            credit_damage(&mut self.c, by, hp, wrecked);
            return;
        }
        let o = &mut self.owed[by as usize];
        o.hp += hp;
        if wrecked {
            o.wrecks += 1;
        }
    }

    /// Truck `i` is wrecked, by truck `by` or by nothing (-1).
    fn wrecked(&mut self, i: usize, by: i64, remote: bool) {
        self.wrecked_by[i] = by;
        wreck(&mut self.c, i, by);
        self.events.push(CoreEvent::Wrecked { i, by, remote });
    }

    /// Throw truck `i`'s wheel off (loose-wheels-core.js).
    fn throw_wheel(&mut self, s: &mut Session, i: usize, wheel: usize) {
        self.per[i].lost[wheel] = true;
        let mut rand = self.per[i].rand;
        self.wheels_loose.throw(s, i, wheel, &mut rand, &mut self.next_id);
        self.per[i].rand = rand;
    }

    fn keep_hit(&mut self, mut h: Hit) {
        h.id = self.next_id;
        self.next_id += 1;
        self.hits.push(h);
        if self.hits.len() > HITS_KEPT {
            self.hits.remove(0);
        }
    }

    /// Count truck `i`'s hit `h` now that it is over (`settle`).
    fn settle(&mut self, s: &mut Session, i: usize, h: HitUnderWay, can_damage: &dyn Fn(usize) -> bool) {
        if !running(&self.c.trucks[i]) || !can_damage(i) {
            return;
        }
        let now = Self::clock(s);
        let met = self.per[i].rec.met.filter(|m| now - m.at <= TOUCH_MEMORY_S);
        // A truck that cannot deal damage (just set down) does none.
        if met.is_some_and(|m| !can_damage(m.other)) {
            return;
        }
        let mut impact = impact_of(h.dv, h.excess, met.map(|m| m.toward));
        let mut credit_to = -1;
        if let Some(m) = met {
            let shares = ram_shares(m.close, m.theirs);
            // Trucks leaning on each other or tangled cost little, a hit at speed all of it, and a fight pushed on past
            // its first blow less and less (ENGAGE).
            impact.amount *= shares.a * truck_share(closing_speed(m.close, m.theirs)) * engage_share(h.start - m.since);
            if shares.credit_b {
                credit_to = m.other as i64;
            }
        }
        if impact.amount <= 0.0 {
            return;
        }
        let result = apply_hit(&mut self.c, i, &impact);
        if result.taken == 0.0 {
            return;
        }
        // A destructible truck's parts (truck_parts.rs), worn as the wheel at their corner is; it costs the truck nothing.
        s.wear_parts(i, &Impact { amount: result.taken, ..impact });
        let st = &s.trucks[i].state;
        let (pos, normal) = match met {
            Some(m) => {
                let tw = m.toward_world;
                let d = (tw[0] * tw[0] + tw[1] * tw[1] + tw[2] * tw[2]).sqrt();
                let d = if d == 0.0 { 1.0 } else { d };
                ([st.pos[0] + tw[0] / d * 4.0, st.pos[1] + 1.0, st.pos[2] + tw[2] / d * 4.0], tw)
            }
            None => {
                // Where a corner of the truck is in the world, and the way out from it.
                let w = to_world(&st.matrix, &[impact.side * 3.5, 0.5, impact.end * 6.0]);
                ([st.pos[0] + w[0], st.pos[1] + w[1], st.pos[2] + w[2]], w)
            }
        };
        let vel = world_velocity(st);
        self.keep_hit(Hit { id: 0, truck: i, kind: impact.kind, by: met.map_or(-1, |m| m.other as i64), pos, normal, force: result.taken, vel });
        for &wheel in &result.wheels_off {
            self.throw_wheel(s, i, wheel);
            say(&mut self.c, CombatEvent { wheel: Some(wheel), by: Some(credit_to), ..CombatEvent::new("wheel", i) });
        }
        self.credit(s, credit_to, result.taken, result.wrecked);
        if result.wrecked {
            self.wrecked(i, credit_to, false);
        }
    }

    /// A truck going over at speed: a small cost, once a flip (`rolled`).
    fn rolled(&mut self, s: &mut Session, i: usize, speed: f64, can_damage: &dyn Fn(usize) -> bool) {
        let p = &mut self.per[i];
        p.fast = speed.max(p.fast - ROLL_EASE_FT_S2 * self.step);
        // The body's up past level (row-major: its y is element 4).
        let over = s.trucks[i].state.matrix[4] < 0.0;
        let was = p.over;
        let fast = p.fast;
        if over && !was && running(&self.c.trucks[i]) && self.judged_here(s, i) && can_damage(i) {
            let amount = roll_cost(fast);
            if amount > 0.0 {
                let roll = Impact { kind: "roll", amount, side: 1.0, end: 1.0 };
                let result = apply_hit(&mut self.c, i, &roll);
                s.wear_parts(i, &Impact { amount: result.taken, ..roll });
                for &wheel in &result.wheels_off {
                    self.throw_wheel(s, i, wheel);
                    say(&mut self.c, CombatEvent { wheel: Some(wheel), by: Some(-1), ..CombatEvent::new("wheel", i) });
                }
                if result.wrecked {
                    self.wrecked(i, -1, false);
                }
            }
        }
        self.per[i].over = over;
    }

    /// Each step: how much each truck's velocity changed, and the hits that are over (`measure`).
    pub fn measure(&mut self, s: &mut Session, can_damage: &dyn Fn(usize) -> bool) {
        let now = Self::clock(s);
        for i in 0..s.trucks.len() {
            let v = world_velocity(&s.trucks[i].state);
            self.rolled(s, i, (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt(), can_damage);
            // Another machine's truck is judged there: its copy here only follows it.
            let active = !(s.trucks[i].state.heli_timer > 0.0 || s.in_flight(i) || !self.judged_here(s, i));
            let done = hit_step(&mut self.per[i].rec, &s.trucks[i].state, v, now, active);
            if let Some(h) = done {
                self.settle(s, i, h, can_damage);
            }
        }
    }

    /// Truck `j`'s state as its own machine judged it (`adopt`): its pools, wheels, credits, and what changed, told and
    /// shown here. `adopt_extra` takes the mode's own fields first (a respawn there brings the truck back here before
    /// its pools are read).
    fn adopt(&mut self, s: &mut Session, j: usize, e: &Value, adopt_extra: &mut dyn FnMut(&mut CombatCore, &mut Session, usize, &Value)) {
        adopt_extra(self, s, j, e);
        let full = self.c.full;
        let num = |k: &str| e.get(k).and_then(Value::as_f64).filter(|x| !x.is_nan()).unwrap_or(0.0);
        let share = |x: f64, max: f64| x.clamp(0.0, 1.0) * max;
        let (before_global, before_repairs) = (self.c.trucks[j].global, self.c.trucks[j].repairs);
        {
            let t = &mut self.c.trucks[j];
            t.global = share(num("g"), full.global);
            t.engine = share(num("e"), full.engine);
            t.gearbox = share(num("b"), full.gearbox);
            for w in 0..4 {
                t.wheels[w] = share(e.get("w").and_then(|a| a.get(w)).and_then(Value::as_f64).unwrap_or(0.0), full.wheel);
            }
            t.credits = num("cr");
            t.dealt = num("d");
            t.wrecks = num("wk").max(0.0) as u32;
            t.repairs = num("rp").max(0.0) as u32;
        }
        let taken = before_global - self.c.trucks[j].global;
        if taken >= IMPACT.least && running(&self.c.trucks[j]) {
            let st = &s.trucks[j].state;
            let h = Hit { id: 0, truck: j, kind: "remote", by: -1, pos: [st.pos[0], st.pos[1] + 2.0, st.pos[2]], normal: [0.0, 1.0, 0.0], force: taken, vel: world_velocity(st) };
            self.keep_hit(h);
        }
        for w in 0..4 {
            let lost = e.get("l").and_then(|a| a.get(w)).and_then(Value::as_bool).unwrap_or(false);
            if lost && !self.c.trucks[j].lost[w] {
                self.c.trucks[j].lost[w] = true;
                self.throw_wheel(s, j, w);
                say(&mut self.c, CombatEvent { wheel: Some(w), by: Some(-1), ..CombatEvent::new("wheel", j) });
            } else if !lost {
                self.c.trucks[j].lost[w] = false;
                self.per[j].lost[w] = false;
            }
        }
        if self.c.trucks[j].repairs > before_repairs {
            say(&mut self.c, CombatEvent { spent: Some(0.0), wheels_back: Some(Vec::new()), ..CombatEvent::new("repair", j) });
        }
        if e.get("wr").and_then(Value::as_bool) == Some(true) && !self.c.trucks[j].wrecked {
            let by = e.get("by").and_then(Value::as_f64).unwrap_or(-1.0) as i64;
            self.wrecked(j, by, true);
        }
        if e.get("q").and_then(Value::as_bool) == Some(true) && !self.c.trucks[j].quit && quit(&mut self.c, j) {
            self.events.push(CoreEvent::Quit(j));
        }
    }

    /// The computer trucks judged here repair when `wants` says so (`cpuRepairs`).
    pub fn cpu_repairs(&mut self, s: &mut Session, wants: fn(&Value) -> bool) {
        let now = Self::clock(s);
        for i in 0..s.trucks.len() {
            if !s.trucks[i].autopilot || !self.judged_here(s, i) || !self.c.credits {
                continue;
            }
            if wants(&combat_truck_view(&self.c, i)) {
                if let Ok(done) = repair(&mut self.c, i, now, false) {
                    s.parts.restore(i);
                    for w in done.wheels_back {
                        self.per[i].lost[w] = false;
                    }
                }
            }
        }
    }

    /// Truck `i` whole again (`restore`): its wheels back under it, its parts on and its fights forgotten.
    pub fn restore(&mut self, s: &mut Session, i: usize) {
        s.parts.restore(i);
        let p = &mut self.per[i];
        p.lost = [false; 4];
        p.rec = HitRecord::default();
        p.fast = 0.0;
        p.over = false;
        self.fights.retain(|&(a, b), _| a != i && b != i);
    }

    /// The lost wheels the truck's ground hides (`groundFor`): MTM2's model only.
    pub fn lost_wheels(&self, s: &Session, i: usize) -> Option<[bool; 4]> {
        let t = s.trucks.get(i)?;
        (matches!(t.model, TruckModel::Mtm2) && t.params.tire_radius_ft > 0.0).then_some(self.per[i].lost)
    }

    /// Two trucks met (`touch`).
    pub fn touch(&mut self, s: &Session, a: usize, b: usize) {
        let (pa, pb) = two(&mut self.per, a, b);
        record_touch(&mut self.fights, &s.trucks[a].state, &s.trucks[b].state, &mut pa.rec, &mut pb.rec, a, b, Self::clock(s));
    }

    /// Before each truck's step (`afterTruckStep`): a lost wheel has no grip, a stub drags, a hurt engine and gearbox
    /// hold the truck back; a wreck stays where it lies.
    pub fn after_truck_step(&mut self, s: &mut Session, i: usize) {
        if s.trucks[i].remote {
            return;
        }
        let now = Self::clock(s);
        let step = s.world.step;
        if !running(&self.c.trucks[i]) {
            let t = &mut s.trucks[i];
            let ctl = &mut t.state.controls;
            ctl.throttle = 0.0;
            ctl.brake_front = 1.0;
            ctl.brake_rear = 1.0;
            // A wreck stays where it lies: no helicopter, no turning it back over.
            t.recovery.autopilot = false;
            t.recovery.player = false;
            t.recovery.racing = false;
            return;
        }
        let p = &mut self.per[i];
        let st = &mut s.trucks[i].state;
        stub_step(st, &p.lost, step);
        st.controls.throttle = st.controls.throttle.min(engine_power(&self.c, i));
        let roll = p.rand.next();
        gearbox_step(&self.c, i, &mut st.controls.gear, &mut p.gearbox, now, roll);
        // A dead engine or gearbox: a crawl, held under its top speed.
        if crawling(&self.c, i) {
            st.controls.throttle = st.controls.throttle.min(CRAWL_THROTTLE);
            if st.bvel[0].hypot(st.bvel[2]) > CRAWL_TOP_FT_S {
                st.controls.throttle = 0.0;
            }
        }
    }

    /// The repair key: as far as the credits go (`repair`). The body's dents and parts are put right with any repair, at
    /// no cost.
    pub fn repair(&mut self, s: &mut Session, i: usize) -> Result<Repaired, &'static str> {
        let done = repair(&mut self.c, i, Self::clock(s), s.parts.missing(i));
        if let Ok(d) = &done {
            s.parts.restore(i);
            for &w in &d.wheels_back {
                self.per[i].lost[w] = false;
            }
        }
        done
    }

    /// Leaving the fight (`quit`).
    pub fn quit(&mut self, i: usize) -> bool {
        if !quit(&mut self.c, i) {
            return false;
        }
        self.events.push(CoreEvent::Quit(i));
        true
    }

    /// The state of the trucks judged here, for the others (`netOwn`); `mark` changes when something they must hear at
    /// once does. `own_extra` and `mark_extra` are the mode's own fields.
    pub fn net_own(&self, s: &Session, own_extra: &dyn Fn(usize) -> Map<String, Value>, mark_extra: &dyn Fn(usize) -> String) -> Value {
        let full = self.c.full;
        let list: Vec<Value> = (0..s.trucks.len())
            .map(|i| {
                if !self.judged_here(s, i) {
                    return Value::Null;
                }
                let t = &self.c.trucks[i];
                let mut m = Map::new();
                m.insert("g".into(), json!(t.global / full.global));
                m.insert("e".into(), json!(t.engine / full.engine));
                m.insert("b".into(), json!(t.gearbox / full.gearbox));
                m.insert("w".into(), json!(t.wheels.iter().map(|x| x / full.wheel).collect::<Vec<_>>()));
                m.insert("l".into(), json!(t.lost));
                m.insert("cr".into(), json!(t.credits.floor()));
                m.insert("d".into(), json!(t.dealt.round()));
                m.insert("wk".into(), json!(t.wrecks));
                m.insert("rp".into(), json!(t.repairs));
                m.insert("wr".into(), json!(t.wrecked));
                m.insert("q".into(), json!(t.quit));
                m.insert("by".into(), json!(self.wrecked_by[i]));
                m.extend(own_extra(i));
                Value::Object(m)
            })
            .collect();
        let marks: Vec<String> = list
            .iter()
            .enumerate()
            .map(|(i, x)| {
                if x.is_null() {
                    return "-".to_string();
                }
                let t = &self.c.trucks[i];
                let lost: String = t.lost.iter().map(|&l| if l { '1' } else { '0' }).collect();
                format!("{lost}{}{}{}{}", u8::from(t.wrecked), u8::from(t.quit), t.repairs, mark_extra(i))
            })
            .collect();
        let mark = marks.join(",") + &self.owed.iter().map(|o| o.wrecks.to_string()).collect::<String>();
        json!({ "mark": mark, "trucks": list, "owed": self.owed.iter().map(|o| json!({ "hp": o.hp, "wrecks": o.wrecks })).collect::<Vec<_>>() })
    }

    /// Another machine's trucks (`trucks[i]`, null for the others) and what it owes this machine's (`owed`); `from` its
    /// truck (`applyNetOwn`).
    pub fn apply_net_own(&mut self, s: &mut Session, from: i64, d: &Value, adopt_extra: &mut dyn FnMut(&mut CombatCore, &mut Session, usize, &Value)) {
        if let Some(list) = d.get("trucks").and_then(Value::as_array) {
            for (j, e) in list.iter().enumerate() {
                if e.is_object() && j < s.trucks.len() && !self.judged_here(s, j) {
                    self.adopt(s, j, e, adopt_extra);
                }
            }
        }
        let Some(theirs) = d.get("owed").and_then(Value::as_array) else {
            self.owed_seen.entry(from).or_default();
            return;
        };
        for (j, o) in theirs.iter().enumerate() {
            if !o.is_object() || j >= s.trucks.len() || !self.judged_here(s, j) {
                continue;
            }
            let o = Owed { hp: o.get("hp").and_then(Value::as_f64).unwrap_or(0.0), wrecks: o.get("wrecks").and_then(Value::as_f64).unwrap_or(0.0).max(0.0) as u32 };
            let seen = self.owed_seen.entry(from).or_default();
            let before = seen.get(&j).copied().unwrap_or_default();
            let (hp, wrecks) = (o.hp - before.hp, o.wrecks as i64 - before.wrecks as i64);
            seen.insert(j, Owed { hp: before.hp.max(o.hp), wrecks: before.wrecks.max(o.wrecks) });
            if hp > 0.0 {
                credit_damage(&mut self.c, j as i64, hp, false);
            }
            for _ in 0..wrecks.max(0) {
                credit_damage(&mut self.c, j as i64, 0.0, true);
            }
        }
    }

    /// What every fighting mode's view has (`view`): the trucks' pools, the lost wheels, the events, the debris, the
    /// stubs, who is out.
    pub fn view(&self, s: &Session) -> Map<String, Value> {
        let mut m = Map::new();
        m.insert("credits".into(), json!(self.c.credits));
        m.insert("trucks".into(), Value::Array((0..s.trucks.len()).map(|i| {
            let mut v = combat_truck_view(&self.c, i);
            // A part of a destructible truck's is off or hanging, which a repair puts right for nothing.
            if let (true, Some(o)) = (s.parts.missing(i), v.as_object_mut()) {
                o.insert("partsOff".into(), json!(true));
            }
            v
        }).collect()));
        m.insert("lost".into(), json!(self.per.iter().map(|p| p.lost).collect::<Vec<_>>()));
        m.insert("log".into(), Value::Array(self.c.log.iter().map(CombatEvent::to_value).collect()));
        m.insert("events".into(), json!(self.c.events));
        m.insert("hits".into(), Value::Array(self.hits.iter().map(Hit::to_value).collect()));
        m.insert("loose".into(), Value::Array(self.wheels_loose.view(s)));
        m.insert("stubs".into(), Value::Array(stubs_of(&s.trucks, &|i| self.per[i].lost)));
        m.insert("out".into(), json!(self.c.trucks.iter().map(|t| !running(t)).collect::<Vec<_>>()));
        m
    }
}
