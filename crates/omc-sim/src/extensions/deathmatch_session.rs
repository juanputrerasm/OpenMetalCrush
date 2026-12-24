//! Deathmatch's runtime, ported from OpenMTM2 `src/game/extensions/deathmatch-session.js` (docs/EXTENSIONS.md; the
//! rules are `omc_rules::extensions::deathmatch`). The damage is the shared combat core's (combat_core.rs); this adds
//! the round: the clock, the score (a wreck dealt, a wreck of its own), the respawn at a spawn spot with its hold and
//! protection, the computer hunters (`deathmatch_ai`), and the places.
//!
//! The JS draws the respawn's spot and the hunters' wandering from `Math.random`; here the runtime's own generator
//! (party_common.rs `PartyRandom`, the payload's `seed`).

use super::combat_core::{CombatCore, CoreEvent};
use super::loose_wheels_core::world_velocity;
use super::party_common::{chase_field, chase_ramps, chase_water, drive_by_point, end_race, following, party_drivers, place_truck, ChaseField, PartyRandom, PATIENT_HEADWAY_S};
use super::ExtensionRuntime;
use crate::heli_flight::{course_spot_behind, RESCUE_BEHIND_FT};
use crate::rumble_ai::{drive_to_point, DriveOptions, RumbleDriver};
use crate::session::Session;
use omc_rules::extensions::combat::{adopt_rules, revive, running, wheels_on, CombatOptions};
use omc_rules::extensions::combat_ai::{ram_point, wants_repair};
use omc_rules::extensions::deathmatch::{
    deathmatch_places, heli_refusal, pick_spawn, score_of, HeliMe, Spot, Tally, DM_REWARDS, HELI_OVER_UP, HELI_SLOW_FT_S, RESPAWN_HOLD_S, RESPAWN_LIE_S, RESPAWN_PROTECT_S,
    SPAWN_RIDE_FT,
};
use omc_rules::extensions::deathmatch_ai::{back_point, create_hunter, hunter_hit, hunter_step, HuntMode, Hunter, Prey, CHASE_FT_S, RAM_FT_S};
use omc_rules::extensions::tag::{create_tag_driver, tag_drive_point, tag_speed, DriveCtx, Quarry, TagDriver};
use openphotex_sim::mtm2::{oriented_course, Mtm2Ground, RecoveryContext};
use serde_json::{json, Map, Value};

/// The round's rules, the owner's once a room has said them.
#[derive(Debug, Clone)]
struct Rules {
    toughness: String,
    respawn: bool,
    repairs: bool,
    helicopter: bool,
}

pub struct DeathmatchRuntime {
    minutes: f64,
    rules: Rules,
    cpu_repairs: bool,
    aggression: String,
    spots: Vec<Spot>,
    pub core: CombatCore,
    self_wrecks: Vec<i64>,
    deaths: Vec<i64>,
    respawns: Vec<i64>,
    down_at: Vec<Option<f64>>,
    hold_until: Vec<f64>,
    protect_until: Vec<f64>,
    still_for: Vec<f64>,
    over_for: Vec<f64>,
    decided: Option<Vec<u32>>,
    winner: i64,
    rules_taken: bool,
    recovery_at_start: Vec<(bool, bool, bool)>,
    hunters: Vec<Hunter>,
    tag_drivers: Vec<TagDriver>,
    drivers: Vec<RumbleDriver>,
    field: Option<ChaseField>,
    random: PartyRandom,
}

/// The runtime for `count` trucks from its payload (`createDeathmatchRuntime`).
pub fn create_deathmatch_runtime(payload: &Value, count: usize) -> DeathmatchRuntime {
    let text = |k: &str, d: &str| payload.get(k).and_then(Value::as_str).unwrap_or(d).to_string();
    let minutes = payload.get("minutes").and_then(Value::as_f64).filter(|m| *m != 0.0 && m.is_finite()).unwrap_or(5.0);
    let rules = Rules {
        toughness: text("toughness", "normal"),
        respawn: payload.get("respawn") != Some(&Value::Bool(false)),
        repairs: payload.get("repairs").and_then(Value::as_bool).unwrap_or(false),
        helicopter: payload.get("helicopter").and_then(Value::as_bool).unwrap_or(false),
    };
    let spots = payload.get("spots").and_then(Value::as_array).map_or_else(Vec::new, |a| a.iter().filter_map(Spot::of_value).collect());
    DeathmatchRuntime {
        minutes,
        core: CombatCore::new(count, CombatOptions { toughness: &rules.toughness, credits: true, start_credits: 0.0, rewards: DM_REWARDS }),
        rules,
        cpu_repairs: payload.get("cpuRepairs") != Some(&Value::Bool(false)),
        aggression: text("aggression", "normal"),
        spots,
        self_wrecks: vec![0; count],
        deaths: vec![0; count],
        respawns: vec![0; count],
        down_at: vec![None; count],
        hold_until: vec![f64::NEG_INFINITY; count],
        protect_until: vec![f64::NEG_INFINITY; count],
        still_for: vec![0.0; count],
        over_for: vec![0.0; count],
        decided: None,
        winner: -1,
        rules_taken: false,
        recovery_at_start: vec![(false, false, false); count],
        hunters: vec![create_hunter(); count],
        tag_drivers: vec![create_tag_driver(); count],
        drivers: party_drivers(count),
        field: None,
        random: PartyRandom::of_payload(payload),
    }
}

impl DeathmatchRuntime {
    fn places(&self) -> Vec<u32> {
        let c = &self.core.c;
        deathmatch_places(&(0..c.trucks.len()).map(|i| Tally { score: score_of(i64::from(c.trucks[i].wrecks), self.self_wrecks[i]) as f64, dealt: c.trucks[i].dealt, deaths: self.deaths[i] as f64 }).collect::<Vec<_>>())
    }

    fn set_places(s: &mut Session, places: &[u32]) {
        if let Some(r) = s.race.as_mut() {
            for (t, &p) in r.trucks.iter_mut().zip(places) {
                t.place = p;
            }
        }
    }

    fn end(&mut self, s: &mut Session) {
        if self.decided.is_none() {
            let places = self.places();
            self.winner = places.iter().position(|&p| p == 1).map_or(-1, |w| w as i64);
            self.decided = Some(places);
        }
        Self::set_places(s, self.decided.as_ref().expect("decided"));
        end_race(s);
    }

    /// The core's wrecks (`onWrecked`): the time it went down; its own machine counts it.
    fn take_events(&mut self, s: &Session) {
        let now = CombatCore::clock(s);
        for e in std::mem::take(&mut self.core.events) {
            if let CoreEvent::Wrecked { i, by, remote } = e {
                self.down_at[i] = Some(now);
                if remote {
                    continue;
                }
                self.deaths[i] += 1;
                if by < 0 {
                    self.self_wrecks[i] += 1;
                }
            }
        }
    }

    fn can_damage(protect_until: &[f64], now: f64) -> impl Fn(usize) -> bool + '_ {
        move |i| now >= protect_until[i]
    }

    /// Where truck `i` comes back: a spawn spot away from the others, on the ground (`spawnFor`).
    fn spawn_for(&mut self, s: &Session, i: usize) -> Option<Spot> {
        let others: Vec<[f64; 3]> = s.trucks.iter().enumerate().filter(|&(j, _)| j != i && running(&self.core.c.trucks[j])).map(|(_, t)| t.state.pos).collect();
        let roll = self.random.next();
        let spot = pick_spawn(&self.spots, &others, roll)?;
        // The spot is already set over its drivable surface; the session's ground is only the terrain and road there, so
        // it can only raise the spot (frozen water in Snow), never sink it into the terrain.
        let y = s.world.ground.height(spot.pos[0], spot.pos[2]);
        let top = if y.is_finite() { spot.pos[1].max(y + SPAWN_RIDE_FT) } else { spot.pos[1] };
        Some(Spot { pos: [spot.pos[0], top, spot.pos[2]], heading: spot.heading })
    }

    /// Truck `i` back in the fight: set down whole at a spawn spot, held a moment and protected (`respawn`).
    fn respawn(&mut self, s: &mut Session, i: usize) {
        if let Some(spot) = self.spawn_for(s, i) {
            place_truck(s, &mut self.drivers, i, spot.pos, spot.heading);
        }
        revive(&mut self.core.c, i);
        self.core.restore(s, i);
        self.respawns[i] += 1;
        self.down_at[i] = None;
        let now = CombatCore::clock(s);
        self.hold_until[i] = now + RESPAWN_HOLD_S;
        self.protect_until[i] = now + RESPAWN_HOLD_S + RESPAWN_PROTECT_S;
        let (autopilot, player, racing) = self.recovery_at_start[i];
        let r: &mut RecoveryContext = &mut s.trucks[i].recovery;
        r.autopilot = autopilot;
        r.player = player;
        r.racing = racing;
        self.hunters[i] = create_hunter();
        self.tag_drivers[i] = create_tag_driver();
    }

    /// Why truck `i` may not call the helicopter now, or none (`heliWhyNot`).
    fn heli_why_not(&self, s: &Session, i: usize) -> Option<&'static str> {
        let st = &s.trucks[i].state;
        let mut nearest_ft = f64::INFINITY;
        for (j, o) in s.trucks.iter().enumerate() {
            if j == i || !running(&self.core.c.trucks[j]) || o.state.heli_timer > 0.0 {
                continue;
            }
            nearest_ft = nearest_ft.min((o.state.pos[0] - st.pos[0]).hypot(o.state.pos[2] - st.pos[2]));
        }
        let met = self.core.per[i].rec.met;
        heli_refusal(
            self.rules.helicopter,
            &HeliMe {
                running: running(&self.core.c.trucks[i]),
                still_s: self.still_for[i],
                over_s: self.over_for[i],
                last_touch_s: met.map_or(f64::INFINITY, |m| CombatCore::clock(s) - m.at),
                nearest_ft,
            },
        )
    }

    fn others(&self, s: &Session, i: usize) -> Vec<Prey> {
        let c = &self.core.c;
        let now = CombatCore::clock(s);
        s.trucks
            .iter()
            .enumerate()
            .map(|(j, o)| Prey {
                index: j,
                pos: o.state.pos,
                vel: world_velocity(&o.state),
                hp: c.trucks[j].global / c.full.global,
                wheels: wheels_on(&c.trucks[j]),
                leader: s.race.as_ref().is_some_and(|r| r.trucks[j].place == 1),
                running: j != i && running(&c.trucks[j]) && o.state.heli_timer <= 0.0,
                protected: now < self.protect_until[j],
            })
            .collect()
    }
}

impl ExtensionRuntime for DeathmatchRuntime {
    fn id(&self) -> &'static str {
        "deathmatch"
    }

    fn debug(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }

    fn start(&mut self, s: &mut Session) {
        self.core.start(s);
        if let Some(r) = s.race.as_mut() {
            r.round_seconds = self.minutes.max(1.0) * 60.0;
        }
        // How each truck recovers when it is driving (a wreck turns it off; a respawn turns it back on).
        self.recovery_at_start = s.trucks.iter().map(|t| (t.recovery.autopilot, t.recovery.player, t.recovery.racing)).collect();
        self.field = Some(chase_field(s));
    }

    fn held(&self, s: &Session, i: usize) -> bool {
        CombatCore::clock(s) < self.hold_until[i]
    }

    /// The Helicopter key (off by default): only stuck, with no one attacking.
    fn heli_allowed(&self, s: &Session, i: usize) -> Option<bool> {
        Some(self.heli_why_not(s, i).is_none())
    }

    /// It sets the truck down 200 ft back along the nearest stretch of course, or upright where it is on a track without one.
    fn heli_spot(&self, s: &Session, i: usize) -> Option<([f64; 3], f64)> {
        let st = &s.trucks[i].state;
        let ground = &s.world.ground;
        let driven = oriented_course(&s.world.course, false);
        Some(
            course_spot_behind(&driven, &st.pos, RESCUE_BEHIND_FT, |x, z, _| ground.height(x, z), None)
                .map(|c| (c.pos, c.heading))
                .unwrap_or(([st.pos[0], ground.height(st.pos[0], st.pos[2]), st.pos[2]], st.euler[2])),
        )
    }

    fn lost_wheels(&self, s: &Session, i: usize) -> Option<[bool; 4]> {
        self.core.lost_wheels(s, i)
    }

    fn touch(&mut self, s: &Session, a: usize, b: usize) {
        self.core.touch(s, a, b);
        // A hunter that met its prey backs off before it comes again.
        let now = CombatCore::clock(s);
        if self.hunters[a].prey == b as i64 {
            hunter_hit(&mut self.hunters[a], now, &self.aggression);
        }
        if self.hunters[b].prey == a as i64 {
            hunter_hit(&mut self.hunters[b], now, &self.aggression);
        }
    }

    fn tick(&mut self, s: &mut Session) {
        if let Some(d) = self.decided.clone() {
            Self::set_places(s, &d);
            return;
        }
        let now = CombatCore::clock(s);
        let protect = self.protect_until.clone();
        self.core.measure(s, &Self::can_damage(&protect, now));
        self.take_events(s);
        let step = s.world.step;
        for (i, t) in s.trucks.iter().enumerate() {
            let st = &t.state;
            self.still_for[i] = if (st.bvel[0] * st.bvel[0] + st.bvel[1] * st.bvel[1] + st.bvel[2] * st.bvel[2]).sqrt() < HELI_SLOW_FT_S { self.still_for[i] + step } else { 0.0 };
            self.over_for[i] = if st.matrix[4] < HELI_OVER_UP { self.over_for[i] + step } else { 0.0 };
        }
        // A wreck lies a while, then comes back (the trucks judged here; the others come back on their own machine).
        if self.rules.respawn {
            for i in 0..s.trucks.len() {
                let Some(at) = self.down_at[i] else { continue };
                if self.core.c.trucks[i].quit || !self.core.judged_here(s, i) {
                    continue;
                }
                if now - at >= RESPAWN_LIE_S {
                    self.respawn(s, i);
                }
            }
        }
        if self.rules.repairs && self.cpu_repairs {
            self.core.cpu_repairs(s, wants_repair);
        }
        let places = self.places();
        Self::set_places(s, &places);
        let round = s.race.as_ref().map_or(f64::INFINITY, |r| r.round_seconds);
        if now >= round {
            self.end(s);
            return;
        }
        // Without respawns the last truck running ends it early; online the owner decides that (`apply_net`).
        if !self.rules.respawn && !following(s) && s.trucks.len() >= 2 && self.core.c.trucks.iter().filter(|t| running(t)).count() <= 1 {
            self.end(s);
        }
    }

    /// A wreck stays put; a computer truck hunts (deathmatch_ai.rs).
    fn drive(&mut self, s: &mut Session, i: usize) -> bool {
        if !running(&self.core.c.trucks[i]) {
            let c = &mut s.trucks[i].state.controls;
            c.throttle = 0.0;
            c.brake_front = 1.0;
            c.brake_rear = 1.0;
            return true;
        }
        let now = CombatCore::clock(s);
        let (pos, hp) = (s.trucks[i].state.pos, self.core.c.trucks[i].global / self.core.c.full.global);
        let field2 = self.others(s, i);
        let roll = self.core.per[i].rand.next();
        let (mode, target) = hunter_step(&mut self.hunters[i], &pos, hp, &field2, now, roll, &self.aggression);
        let o = (target >= 0).then(|| field2[target as usize]);
        drive_by_point(&mut s.trucks[i]);
        let (point, speed) = match (mode, o) {
            (HuntMode::Ram, Some(o)) => (Some(ram_point(&pos, &o.pos, &o.vel, s.trucks[target as usize].state.euler[2])), RAM_FT_S),
            (HuntMode::Back, Some(o)) => (Some(back_point(&pos, &o.pos)), CHASE_FT_S * 0.6),
            _ => {
                let chase = mode == HuntMode::Chase && o.is_some();
                let field = self.field.get_or_insert_with(|| chase_field(s));
                let (covers, avoid) = field.now(s);
                let ramps = chase_ramps(s);
                let ground = &s.world.ground;
                let height = |x: f64, z: f64| ground.height(x, z);
                let quarry: Vec<Option<Quarry>> = match (chase, o) {
                    (true, Some(o)) => vec![Some(Quarry { pos: o.pos, vel: o.vel, place: 0 })],
                    _ => Vec::new(),
                };
                let random = &mut self.random;
                let mut draw = || random.next();
                let mut ctx = DriveCtx {
                    clock: now,
                    pos,
                    it_pos: o.map_or(pos, |o| o.pos),
                    quarry: &quarry,
                    rect: field.rect,
                    covers: &covers,
                    avoid: Some(&avoid),
                    ramps: &ramps,
                    height_at: Some(&height),
                    water: chase_water(s),
                    random: &mut draw,
                    shy: mode == HuntMode::Flee,
                    shadow: None,
                    break_ft: None,
                };
                let aimed = tag_drive_point(&mut self.tag_drivers[i], chase, &mut ctx);
                let point = aimed.filter(|p| p.iter().all(|v| v.is_finite()));
                let td = self.tag_drivers[i];
                let speed = match point {
                    Some(_) if chase => CHASE_FT_S,
                    Some(_) => tag_speed(&td, &pos, td.point),
                    None => 0.0,
                };
                (point, speed)
            }
        };
        let dt = s.world.step;
        let to = point.unwrap_or(pos);
        drive_to_point(&mut s.trucks[i].state, &mut self.drivers[i], &to, if point.is_some() { speed } else { 0.0 }, 0.0, dt, DriveOptions { detour: true, ..Default::default() });
        if CombatCore::clock(s) < self.hold_until[i] {
            s.clear_headway(i);
        } else {
            s.watch_headway_of(i, PATIENT_HEADWAY_S);
        }
        true
    }

    fn after_truck_step(&mut self, s: &mut Session, i: usize) {
        self.core.after_truck_step(s, i);
    }

    /// The repair key, when repairs are on, and leaving the fight (the player's, truck 0).
    fn action(&mut self, s: &mut Session, name: &str, i: usize) {
        match name {
            "repair" if self.rules.repairs => {
                let _ = self.core.repair(s, i);
            }
            "quit" => {
                self.core.quit(i);
                self.take_events(s);
            }
            _ => {}
        }
    }

    fn view(&self, s: &Session, since: f64) -> Value {
        let clock = CombatCore::clock(s);
        let now = since.max(0.0);
        let round = s.race.as_ref().map_or(0.0, |r| r.round_seconds);
        let c = &self.core.c;
        let mut m = Map::new();
        m.insert("mode".into(), json!("deathmatch"));
        m.extend(self.core.view(s));
        // The credits are always earned; whether X spends them is the rule.
        m.insert("repairs".into(), json!(self.rules.repairs));
        m.insert("respawn".into(), json!(self.rules.respawn));
        m.insert("helicopter".into(), json!(self.rules.helicopter));
        // The Helicopter key's state for each truck: null when it may call it, else why not.
        m.insert("heli".into(), json!((0..s.trucks.len()).map(|i| self.heli_why_not(s, i)).collect::<Vec<_>>()));
        m.insert("left".into(), json!((round - now).max(0.0)));
        m.insert("scores".into(), json!((0..c.trucks.len()).map(|i| score_of(i64::from(c.trucks[i].wrecks), self.self_wrecks[i])).collect::<Vec<_>>()));
        m.insert("selfWrecks".into(), json!(self.self_wrecks));
        m.insert("deaths".into(), json!(self.deaths));
        m.insert("respawns".into(), json!(self.respawns));
        m.insert(
            "respawnIn".into(),
            json!(self.down_at.iter().enumerate().map(|(i, at)| at.filter(|_| self.rules.respawn && !c.trucks[i].quit).map(|a| (RESPAWN_LIE_S - (clock - a)).max(0.0))).collect::<Vec<_>>()),
        );
        m.insert("protected".into(), json!(self.protect_until.iter().map(|u| (u - clock).max(0.0)).collect::<Vec<_>>()));
        m.insert("over".into(), json!(self.decided.is_some()));
        m.insert("winner".into(), json!(if self.decided.is_some() { self.winner } else { -1 }));
        m.insert("places".into(), json!(self.decided));
        Value::Object(m)
    }

    /// The Points column: the score (wrecks less the times it wrecked itself).
    fn score(&self, i: usize) -> f64 {
        score_of(i64::from(self.core.c.trucks[i].wrecks), self.self_wrecks[i]) as f64
    }

    fn finish(&mut self, s: &mut Session) {
        self.end(s);
    }

    /// The owner's word: the end, the winner and the rules.
    fn net_state(&self, _s: &Session) -> Option<Value> {
        let r = &self.rules;
        Some(json!({
            "over": self.decided.is_some(), "winner": if self.decided.is_some() { self.winner } else { -1 },
            "rules": { "toughness": r.toughness, "respawn": r.respawn, "repairs": r.repairs, "helicopter": r.helicopter },
        }))
    }

    fn apply_net(&mut self, s: &mut Session, d: &Value) -> bool {
        if d.is_null() {
            return false;
        }
        // The owner's rules, once: everyone plays by the same.
        if let (Some(r), false) = (d.get("rules").filter(|r| r.is_object()), self.rules_taken) {
            self.rules_taken = true;
            let toughness = r.get("toughness").and_then(Value::as_str).unwrap_or("normal").to_string();
            adopt_rules(&mut self.core.c, &toughness, true, 0.0);
            let flag = |k: &str| r.get(k).and_then(Value::as_bool).unwrap_or(false);
            self.rules = Rules { toughness, respawn: flag("respawn"), repairs: flag("repairs"), helicopter: flag("helicopter") };
        }
        if d.get("over").and_then(Value::as_bool) == Some(true) && self.decided.is_none() {
            self.end(s);
            if let Some(w) = d.get("winner").and_then(Value::as_f64).filter(|w| *w >= 0.0) {
                self.winner = w as i64;
            }
        }
        true
    }

    fn net_own(&self, s: &Session) -> Option<Value> {
        let (sw, dt, rs) = (&self.self_wrecks, &self.deaths, &self.respawns);
        let extra = |i: usize| {
            let mut m = Map::new();
            m.insert("sw".into(), json!(sw[i]));
            m.insert("dt".into(), json!(dt[i]));
            m.insert("rs".into(), json!(rs[i]));
            m
        };
        Some(self.core.net_own(s, &extra, &|i| format!("r{}", rs[i])))
    }

    fn apply_net_own(&mut self, s: &mut Session, from: i64, state: &Value) -> bool {
        let DeathmatchRuntime { core, respawns, self_wrecks, deaths, down_at, protect_until, .. } = self;
        core.apply_net_own(s, from, state, &mut |core, s, j, e| {
            // Set down again on its own machine: whole here too, and protected as there.
            let rs = e.get("rs").and_then(Value::as_f64).unwrap_or(0.0) as i64;
            if rs > respawns[j] {
                respawns[j] = rs;
                revive(&mut core.c, j);
                core.restore(s, j);
                down_at[j] = None;
                protect_until[j] = CombatCore::clock(s) + RESPAWN_PROTECT_S;
            }
            self_wrecks[j] = e.get("sw").and_then(Value::as_f64).unwrap_or(0.0) as i64;
            deaths[j] = e.get("dt").and_then(Value::as_f64).unwrap_or(0.0) as i64;
        });
        self.take_events(s);
        true
    }
}
