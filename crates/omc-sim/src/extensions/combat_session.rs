//! Combat's runtime, ported from OpenMTM2 `src/game/extensions/combat-session.js` (docs/EXTENSIONS.md; the rules are
//! `omc_rules::extensions::combat`). The damage is the shared combat core's (combat_core.rs: hits, wheels, stubs,
//! engine and gearbox, credits, the network); this adds the race: credits for checkpoints and laps, the lift back to a
//! missed checkpoint, the computer trucks' rams (`combat_ai`), the places and the last truck standing. A wrecked truck
//! stops where it is, out of the race.

use super::combat_core::{CombatCore, CoreEvent};
use super::loose_wheels_core::world_velocity;
use super::party_common::following;
use super::ExtensionRuntime;
use crate::rumble_ai::{create_rumble_driver, drive_to_point, DriveOptions, RumbleDriver};
use crate::session::Session;
use omc_rules::extensions::combat::{adopt_rules, combat_places, credit_progress, last_standing, running, wheels_on, CombatOptions, PlaceRow, CREDITS};
use omc_rules::extensions::combat_ai::{create_combat_driver, ram_point, ram_step, wants_repair, Attacker, CombatDriver, Target};
use openphotex_sim::mtm2::CourseSegment;
use serde_json::{json, Map, Value};

/// A truck one stretch past its next checkpoint and this far from its gate has missed it (feet).
const FAR_FROM_GATE_FT: f64 = 250.0;

/// The course's stretch nearest a point (x and z), by its index (`courseSegmentOf`).
pub fn course_segment_of(course: &[CourseSegment], pos: &[f64; 3]) -> usize {
    let (mut best, mut best_d) = (0, f64::INFINITY);
    for (i, seg) in course.iter().enumerate() {
        let (x, z) = match seg {
            CourseSegment::Arc(a) => {
                let span = (a.exit_angle - a.entry_angle).sin().atan2((a.exit_angle - a.entry_angle).cos());
                let rel = (pos[0] - a.centre[0]).atan2(pos[2] - a.centre[2]) - a.entry_angle;
                let u = if span.abs() < 1e-6 { 0.0 } else { (rel.sin().atan2(rel.cos()) / span).clamp(0.0, 1.0) };
                let angle = a.entry_angle + span * u;
                (a.centre[0] + angle.sin() * a.radius, a.centre[2] + angle.cos() * a.radius)
            }
            // The JS tells an arc by its ctype: a straight of ctype 2 reads an arc's fields it has not, and is never
            // the nearest.
            CourseSegment::Straight(s) if s.ctype == 2 => continue,
            CourseSegment::Straight(s) => {
                let (dx, dz) = (s.end[0] - s.start[0], s.end[2] - s.start[2]);
                let l2 = dx * dx + dz * dz;
                let l2 = if l2 == 0.0 { 1.0 } else { l2 };
                let u = (((pos[0] - s.start[0]) * dx + (pos[2] - s.start[2]) * dz) / l2).clamp(0.0, 1.0);
                (s.start[0] + dx * u, s.start[2] + dz * u)
            }
        };
        let d = (x - pos[0]).hypot(z - pos[2]);
        if d < best_d {
            best_d = d;
            best = i;
        }
    }
    best
}

/// Whether a truck on stretch `segment` has run past stretch `next` (where its next checkpoint is) on a course of
/// `count` stretches: within the half of the course ahead of it (`pastCheckpoint`).
pub fn past_checkpoint(segment: usize, next: usize, count: usize) -> bool {
    let ahead = (segment as i64 - next as i64).rem_euclid(count as i64);
    ahead > 0 && (ahead as f64) <= count as f64 / 2.0
}

/// Whether a truck has driven through checkpoint stretch `next` (of `count`) since it took its last checkpoint or
/// started: it was on segment `from` then and has passed `passed` segments since (`droveThrough`).
pub fn drove_through(from: usize, passed: i64, next: usize, count: usize) -> bool {
    passed > (next as i64 - from as i64).rem_euclid(count as i64)
}

/// Where a truck was when it took its last checkpoint (or when the race started), and its segment count then.
#[derive(Debug, Clone, Copy)]
struct Mark {
    checkpoint: usize,
    segment: usize,
    passed: i64,
}

pub struct CombatRuntime {
    mode: &'static str,
    aggression: String,
    toughness: String,
    start_credits: f64,
    cpu_repairs: bool,
    pub core: CombatCore,
    decided: Option<Vec<u32>>,
    winner: i64,
    rules_taken: bool,
    drivers: Vec<CombatDriver>,
    ext_drivers: Vec<RumbleDriver>,
    checkpoint_segments: Vec<usize>,
    marks: Vec<Option<Mark>>,
}

/// The runtime for `count` trucks from its payload (`createCombatRuntime`).
pub fn create_combat_runtime(payload: &Value, count: usize) -> CombatRuntime {
    let text = |k: &str, d: &str| payload.get(k).and_then(Value::as_str).unwrap_or(d).to_string();
    let toughness = text("toughness", "normal");
    let start_credits = payload.get("startCredits").and_then(Value::as_f64).unwrap_or(500.0);
    let credits = payload.get("credits") != Some(&Value::Bool(false));
    CombatRuntime {
        mode: "combat",
        aggression: text("aggression", "normal"),
        core: CombatCore::new(count, CombatOptions { toughness: &toughness, credits, start_credits, rewards: CREDITS }),
        toughness,
        start_credits,
        cpu_repairs: payload.get("cpuRepairs") != Some(&Value::Bool(false)),
        decided: None,
        winner: -1,
        rules_taken: false,
        drivers: (0..count).map(|_| create_combat_driver()).collect(),
        ext_drivers: (0..count).map(|_| create_rumble_driver(0.6)).collect(),
        checkpoint_segments: Vec::new(),
        marks: vec![None; count],
    }
}

fn place_rows(s: &Session) -> Vec<PlaceRow> {
    s.race.as_ref().map_or_else(Vec::new, |r| r.trucks.iter().map(|t| PlaceRow { place: Some(t.place), finished: t.finished }).collect())
}

fn set_places(s: &mut Session, places: &[u32]) {
    if let Some(r) = s.race.as_mut() {
        for (t, &p) in r.trucks.iter_mut().zip(places) {
            t.place = p;
        }
    }
}

/// The course the lift reads: the race's, else the session's.
fn course_of(s: &Session) -> &[CourseSegment] {
    match s.race.as_ref() {
        Some(r) if !r.course.is_empty() => &r.course,
        _ => &s.world.course,
    }
}

impl CombatRuntime {
    /// The wrecks and quits the core decided: each truck out stops where it is and leaves the race (`takeOut`).
    fn take_events(&mut self, s: &mut Session) {
        for e in std::mem::take(&mut self.core.events) {
            let (CoreEvent::Wrecked { i, .. } | CoreEvent::Quit(i)) = e;
            s.take_out_of_race(i);
        }
    }

    /// Credits for the checkpoints and laps made since the last step (`progress`).
    fn progress(&mut self, s: &Session) {
        let Some(race) = s.race.as_ref() else { return };
        let n = race.checkpoints.len() as f64;
        for (i, rt) in race.trucks.iter().enumerate() {
            if !running(&self.core.c.trucks[i]) || !self.core.judged_here(s, i) {
                continue;
            }
            let now = f64::from(rt.laps) * n + rt.checkpoint as f64;
            let p = &self.core.per[i];
            let (progress, laps) = (p.progress, p.laps);
            if now > progress {
                credit_progress(&mut self.core.c, i, now - progress - (f64::from(rt.laps) - f64::from(laps)), f64::from(rt.laps) - f64::from(laps));
            }
            let p = &mut self.core.per[i];
            p.progress = p.progress.max(now);
            p.laps = rt.laps;
        }
    }

    /// The lift back to a checkpoint a truck went by (`backToCheckpoint`): two stretches past it, or one and far from
    /// the gate, the helicopter sets it down on the checkpoint's stretch; only a truck that has driven through that
    /// stretch since its last checkpoint, never one at the start.
    fn back_to_checkpoint(&mut self, s: &mut Session) {
        let segments = course_of(s).len().max(1);
        if course_of(s).len() < 2 {
            return;
        }
        let n = s.race.as_ref().map_or(0, |r| r.trucks.len());
        for i in 0..n {
            let (checkpoint, finished) = {
                let rt = &s.race.as_ref().expect("a race").trucks[i];
                (rt.checkpoint, rt.finished)
            };
            let t = &s.trucks[i];
            let (segment, passed) = (t.state.ap.segment, t.state.ap.segments_passed);
            if self.marks[i].is_none_or(|m| m.checkpoint != checkpoint) {
                self.marks[i] = Some(Mark { checkpoint, segment, passed });
            }
            if finished || !t.autopilot || t.remote || t.state.heli_timer > 0.0 || !running(&self.core.c.trucks[i]) {
                continue;
            }
            let Some(&next) = self.checkpoint_segments.get(checkpoint) else { continue };
            let gate = s.race.as_ref().and_then(|r| r.checkpoints.get(checkpoint)).map(|c| c.gate.pos);
            if !past_checkpoint(segment, next, segments) {
                continue;
            }
            let mark = self.marks[i].expect("set above");
            if !drove_through(mark.segment, passed - mark.passed, next, segments) {
                continue;
            }
            let ahead = (segment as i64 - next as i64).rem_euclid(segments as i64);
            let pos = s.trucks[i].state.pos;
            if ahead >= 2 || gate.is_some_and(|g| (pos[0] - g[0]).hypot(pos[2] - g[2]) > FAR_FROM_GATE_FT) {
                s.lift_to(i, next);
            }
        }
    }

    fn decide(&mut self, s: &mut Session) {
        let places = combat_places(&self.core.c, &place_rows(s));
        set_places(s, &places);
        self.winner = places.iter().position(|&p| p == 1).map_or(-1, |w| w as i64);
        self.decided = Some(places);
    }

    /// The race is over: the places are fixed and every truck is done (`end`).
    fn end(&mut self, s: &mut Session) {
        if self.decided.is_none() {
            self.decide(s);
        }
        super::party_common::end_race(s);
    }

    /// Whether truck `j` is on truck `i`'s stretch of the course or the next one (`onLine`).
    fn on_line(s: &Session, segments: usize, i: usize, j: usize) -> bool {
        let (a, b) = (s.trucks[i].state.ap.segment as i64, s.trucks[j].state.ap.segment as i64);
        (b - a).rem_euclid(segments as i64) <= 1
    }

    fn others(&self, s: &Session, i: usize) -> Vec<Target> {
        let segments = course_of(s).len().max(1);
        let c = &self.core.c;
        s.trucks
            .iter()
            .enumerate()
            .map(|(j, o)| {
                let rt = s.race.as_ref().map(|r| &r.trucks[j]);
                Target {
                    index: j,
                    pos: o.state.pos,
                    hp: c.trucks[j].global / c.full.global,
                    wheels: wheels_on(&c.trucks[j]),
                    place: rt.map_or(0, |r| r.place),
                    running: j != i && running(&c.trucks[j]) && o.state.heli_timer <= 0.0 && !rt.is_some_and(|r| r.finished),
                    on_line: Self::on_line(s, segments, i, j),
                }
            })
            .collect()
    }
}

impl ExtensionRuntime for CombatRuntime {
    fn id(&self) -> &'static str {
        self.mode
    }

    fn debug(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }

    fn keeps_race(&self) -> bool {
        true
    }

    fn start(&mut self, s: &mut Session) {
        self.core.start(s);
        // The stretch of course each checkpoint stands on.
        let course = course_of(s).to_vec();
        self.checkpoint_segments = s.race.as_ref().map_or_else(Vec::new, |r| r.checkpoints.iter().map(|cp| course_segment_of(&course, &cp.gate.pos)).collect());
    }

    fn heli_allowed(&self, _s: &Session, i: usize) -> Option<bool> {
        Some(running(&self.core.c.trucks[i]))
    }

    /// A computer truck gets itself out of a jam (game/racer-recovery.js); the helicopter is its last resort.
    fn self_recovery(&self, _i: usize) -> bool {
        true
    }

    fn lost_wheels(&self, s: &Session, i: usize) -> Option<[bool; 4]> {
        self.core.lost_wheels(s, i)
    }

    fn touch(&mut self, s: &Session, a: usize, b: usize) {
        self.core.touch(s, a, b);
    }

    fn tick(&mut self, s: &mut Session) {
        if let Some(d) = self.decided.clone() {
            set_places(s, &d);
            return;
        }
        self.core.measure(s, &|_| true);
        self.take_events(s);
        self.progress(s);
        self.back_to_checkpoint(s);
        // The computer trucks repair when they need to and can, unless the settings say not.
        if self.cpu_repairs {
            self.core.cpu_repairs(s, wants_repair);
        }
        let places = combat_places(&self.core.c, &place_rows(s));
        set_places(s, &places);
        // Online, the owner decides the end; the others take it (`apply_net`).
        if !following(s) && last_standing(&self.core.c, &place_rows(s)).is_some() {
            self.end(s);
        }
    }

    /// A wrecked truck stops; a computer truck races, or rams one ahead when it pays (combat_ai.rs).
    fn drive(&mut self, s: &mut Session, i: usize) -> bool {
        if !running(&self.core.c.trucks[i]) {
            let c = &mut s.trucks[i].state.controls;
            c.throttle = 0.0;
            c.brake_front = 1.0;
            c.brake_rear = 1.0;
            return true;
        }
        if s.race.as_ref().is_some_and(|r| r.trucks[i].finished) {
            return false;
        }
        let c = &self.core.c;
        let st = &s.trucks[i].state;
        let me = Attacker { pos: st.pos, heading: st.euler[2], hp: c.trucks[i].global / c.full.global, engine: c.trucks[i].engine / c.full.engine };
        let others = self.others(s, i);
        let roll = self.core.per[i].rand.next();
        let target = ram_step(&mut self.drivers[i], &me, &others, CombatCore::clock(s), s.world.step, roll, &self.aggression);
        if target < 0 {
            return false;
        }
        let o = &s.trucks[target as usize].state;
        let point = ram_point(&s.trucks[i].state.pos, &o.pos, &world_velocity(o), o.euler[2]);
        // What the course's own driving added to the wheel is not carried into a ram (cpu-control.js, racer-recovery.js).
        s.clear_course_bias(i);
        let dt = s.world.step;
        drive_to_point(&mut s.trucks[i].state, &mut self.ext_drivers[i], &point, 110.0, 0.0, dt, DriveOptions { detour: true, ..Default::default() });
        s.watch_headway_default(i);
        true
    }

    fn after_truck_step(&mut self, s: &mut Session, i: usize) {
        self.core.after_truck_step(s, i);
    }

    /// The repair key and leaving the fight (the player's, truck 0).
    fn action(&mut self, s: &mut Session, name: &str, i: usize) {
        match name {
            "repair" => {
                let _ = self.core.repair(s, i);
            }
            "quit" => {
                self.core.quit(i);
                self.take_events(s);
            }
            _ => {}
        }
    }

    fn view(&self, s: &Session, _since: f64) -> Value {
        let mut m = Map::new();
        m.insert("mode".into(), json!(self.mode));
        m.extend(self.core.view(s));
        m.insert("over".into(), json!(self.decided.is_some()));
        m.insert("winner".into(), json!(if self.decided.is_some() { self.winner } else { -1 }));
        m.insert("places".into(), json!(self.decided));
        Value::Object(m)
    }

    /// The Points column: hit points dealt by tens, and 50 a wreck.
    fn score(&self, i: usize) -> f64 {
        let t = &self.core.c.trucks[i];
        (t.dealt / 10.0).round() + f64::from(t.wrecks) * 50.0
    }

    fn finish(&mut self, s: &mut Session) {
        self.end(s);
    }

    /// The owner's word: the end, the winner, the order the trucks went out in.
    fn net_state(&self, _s: &Session) -> Option<Value> {
        Some(json!({
            "over": self.decided.is_some(), "winner": if self.decided.is_some() { self.winner } else { -1 }, "order": self.core.c.order,
            "events": self.core.c.order.len(),
            "rules": { "toughness": self.toughness, "credits": self.core.c.credits, "startCredits": self.start_credits },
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
            let start = r.get("startCredits").and_then(Value::as_f64).unwrap_or(500.0);
            adopt_rules(&mut self.core.c, &toughness, r.get("credits").and_then(Value::as_bool).unwrap_or(true), start);
        }
        let n = s.trucks.len();
        let known: Vec<usize> = d.get("order").and_then(Value::as_array).map_or_else(Vec::new, |a| a.iter().filter_map(Value::as_f64).filter(|&i| i >= 0.0 && (i as usize) < n).map(|i| i as usize).collect());
        let rest: Vec<usize> = self.core.c.order.iter().copied().filter(|i| !known.contains(i)).collect();
        self.core.c.order = known.into_iter().chain(rest).collect();
        if d.get("over").and_then(Value::as_bool) == Some(true) && self.decided.is_none() {
            self.end(s);
            if let Some(w) = d.get("winner").and_then(Value::as_f64).filter(|w| *w >= 0.0) {
                self.winner = w as i64;
            }
        }
        true
    }

    fn net_own(&self, s: &Session) -> Option<Value> {
        Some(self.core.net_own(s, &|_| Map::new(), &|_| String::new()))
    }

    fn apply_net_own(&mut self, s: &mut Session, from: i64, state: &Value) -> bool {
        self.core.apply_net_own(s, from, state, &mut |_, _, _, _| {});
        self.take_events(s);
        true
    }
}
