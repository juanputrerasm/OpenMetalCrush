//! Cops & Robbers' runtime, ported from OpenMTM2 `src/game/extensions/session-loader.js` `createCnrRuntime`: the
//! robber runs and hides as Tag's free trucks do from It, the cops chase it as Tag's It chases (tag.js
//! `tagDrivePoint`, on `chaseField`'s ground). The owner decides the captures and where the robber is set down after
//! one; the machine that drives the robber sets it down there when the capture count moves on. The rules are
//! `omc_rules::extensions::cops_robbers`.

use super::party_common::{
    chase_field, chase_ramps, chase_water, drive_by_point, end_race, following, party_drivers, place_truck, since_start, speed_of, world_velocity, ChaseField, PartyRandom,
    PATIENT_HEADWAY_S,
};
use super::tag::{index_of, minutes_of};
use super::ExtensionRuntime;
use crate::rumble_ai::{drive_to_point, DriveOptions, RumbleDriver};
use crate::session::Session;
use omc_rules::extensions::cops_robbers::{capture_value, cnr_heli_allowed, cnr_held, cnr_places, cnr_step, create_cnr, escape_spot, Cnr, COPS_HOLD_S};
use omc_rules::extensions::tag::{create_tag_driver, tag_drive_point, tag_speed, wander_point, DriveCtx, Quarry, TagDriver};
use openphotex_sim::mtm2::{weather, Mtm2Ground};
use serde_json::{json, Value};

/// A truck's body origin over the ground where the robber is set down.
const RIDE_FT: f64 = 6.0;

pub struct CnrRuntime {
    game: Cnr,
    round_seconds: f64,
    field: Option<ChaseField>,
    touches: Vec<(usize, usize)>,
    /// Captures so far, those this machine has acted on, where the robber was set down last, and until when it is held
    /// there.
    resets: i64,
    seen_resets: i64,
    spot: Option<([f64; 3], f64)>,
    settle_until: f64,
    drivers: Vec<RumbleDriver>,
    tag_drivers: Vec<TagDriver>,
    random: PartyRandom,
}

/// The runtime for `count` trucks from its payload (`createCnrRuntime`).
pub fn create_cnr_runtime(payload: &Value, count: usize) -> CnrRuntime {
    let mut random = PartyRandom::of_payload(payload);
    let mut game = create_cnr(count, &mut || random.next());
    if let Some(r) = index_of(payload, "robber", count) {
        game.robber = r;
    }
    CnrRuntime {
        game,
        round_seconds: minutes_of(payload, 20.0).max(1.0) * 60.0,
        field: None,
        touches: Vec::new(),
        resets: 0,
        seen_resets: 0,
        spot: None,
        settle_until: 0.0,
        drivers: party_drivers(count),
        tag_drivers: vec![create_tag_driver(); count],
        random,
    }
}

fn ground_spot(s: &Session, p: [f64; 3]) -> [f64; 3] {
    [p[0], s.world.ground.height(p[0], p[2]) + RIDE_FT, p[2]]
}

/// Out of the water: none, frozen in Snow, or the ground 1.5 ft over it (`dry`).
fn dry(s: &Session, p: &[f64; 3]) -> bool {
    let g = &s.world.ground;
    match g.water_level_ft() {
        None => true,
        Some(_) if g.weather() == weather::SNOW => true,
        Some(w) => g.height(p[0], p[2]) > w + 1.5,
    }
}

impl CnrRuntime {
    /// The robber set down at `pos` facing `heading`, held there a second (`setDown`).
    fn set_down(&mut self, s: &mut Session, pos: [f64; 3], heading: f64) {
        let robber = self.game.robber;
        place_truck(s, &mut self.drivers, robber, pos, heading);
        self.settle_until = since_start(s) + 1.0;
    }

    fn field(&mut self, s: &Session) -> &ChaseField {
        self.field.get_or_insert_with(|| chase_field(s))
    }
}

impl ExtensionRuntime for CnrRuntime {
    fn id(&self) -> &'static str {
        "cops-robbers"
    }

    fn start(&mut self, s: &mut Session) {
        self.field = Some(chase_field(s));
    }

    fn held(&self, s: &Session, i: usize) -> bool {
        let since = since_start(s);
        cnr_held(&self.game, i, since) || (i == self.game.robber && since < self.settle_until)
    }

    fn heli_allowed(&self, s: &Session, i: usize) -> Option<bool> {
        let pos = s.trucks[i].state.pos;
        let g = &s.world.ground;
        let deep = g.water_level_ft().is_some_and(|w| g.weather() != weather::SNOW && g.height(pos[0], pos[2]) < w - 3.0);
        Some(cnr_heli_allowed(&self.game, i, deep))
    }

    fn touch(&mut self, s: &Session, a: usize, b: usize) {
        if !following(s) {
            self.touches.push((a, b));
        }
    }

    fn tick(&mut self, s: &mut Session) {
        let since = since_start(s);
        if !following(s) {
            let robber = &s.trucks[self.game.robber].state;
            let (up, speed) = (robber.matrix[4], speed_of(robber));
            if cnr_step(&mut self.game, since, s.world.step, &self.touches, up, speed).is_some() {
                let cops: Vec<[f64; 3]> = s.trucks.iter().enumerate().filter(|&(i, _)| i != self.game.robber).map(|(_, t)| t.state.pos).collect();
                let rect = self.field(s).rect;
                let mut candidates = Vec::new();
                for _ in 0..24 {
                    let p = ground_spot(s, wander_point(&rect, &mut || self.random.next()));
                    if dry(s, &p) {
                        candidates.push(p);
                    }
                }
                if candidates.is_empty() {
                    candidates.push(ground_spot(s, wander_point(&rect, &mut || self.random.next())));
                }
                let pos = escape_spot(&candidates, &cops).unwrap_or(candidates[0]);
                let heading = self.random.next() * std::f64::consts::PI * 2.0;
                self.spot = Some((pos, heading));
                self.resets += 1;
                self.set_down(s, pos, heading);
            }
        }
        self.touches.clear();
        if since >= self.round_seconds {
            end_race(s);
        }
        if let Some(race) = s.race.as_mut() {
            for (i, p) in cnr_places(&self.game).into_iter().enumerate() {
                if let Some(t) = race.trucks.get_mut(i) {
                    t.place = p;
                }
            }
        }
    }

    fn drive(&mut self, s: &mut Session, i: usize) -> bool {
        let since = since_start(s);
        let robber = self.game.robber;
        let free = i == robber;
        // The robber minds the nearest cop; the cops chase the robber.
        let mut chaser = i;
        if free {
            let mut near = f64::INFINITY;
            let p = s.trucks[i].state.pos;
            for (k, o) in s.trucks.iter().enumerate() {
                if k == i {
                    continue;
                }
                let d = (o.state.pos[0] - p[0]).hypot(o.state.pos[2] - p[2]);
                if d < near {
                    near = d;
                    chaser = k;
                }
            }
        }
        let r = &s.trucks[robber].state;
        let quarry = if free { Vec::new() } else { vec![(r.heli_timer <= 0.0).then(|| Quarry { pos: r.pos, vel: world_velocity(r), place: 0 })] };
        self.field(s);
        let field = self.field.as_ref().expect("the field");
        let (covers, avoid) = field.now(s);
        let ramps = chase_ramps(s);
        let ground = &s.world.ground;
        let height = |x: f64, z: f64| ground.height(x, z);
        let random = &mut self.random;
        let mut draw = || random.next();
        let mut ctx = DriveCtx {
            clock: since,
            pos: s.trucks[i].state.pos,
            it_pos: if free { s.trucks[chaser].state.pos } else { r.pos },
            quarry: &quarry,
            rect: field.rect,
            covers: &covers,
            avoid: Some(&avoid),
            ramps: &ramps,
            height_at: Some(&height),
            water: chase_water(s),
            random: &mut draw,
            shy: free,
            shadow: None,
            break_ft: None,
        };
        let aimed = tag_drive_point(&mut self.tag_drivers[i], !free, &mut ctx);
        // A point that is not a place (a broken object's) is no aim: the truck waits a step rather than steer by NaN.
        let point = aimed.filter(|p| p.iter().all(|v| v.is_finite()));
        let dt = s.world.step;
        let td = self.tag_drivers[i];
        let t = &mut s.trucks[i];
        drive_by_point(t);
        let speed = if point.is_some() { tag_speed(&td, &t.state.pos, td.point) } else { 0.0 };
        let to = point.unwrap_or(t.state.pos);
        drive_to_point(&mut t.state, &mut self.drivers[i], &to, speed, 0.0, dt, DriveOptions { detour: true, ..Default::default() });
        if cnr_held(&self.game, i, since) {
            s.clear_headway(i);
        } else {
            s.watch_headway_of(i, PATIENT_HEADWAY_S);
        }
        true
    }

    fn view(&self, _s: &Session, since: f64) -> Value {
        let g = &self.game;
        let now = since.max(0.0);
        json!({
            "mode": "cops-robbers", "robber": g.robber, "points": g.points, "captures": g.captures,
            "safe": (g.safe_until - now).max(0.0), "hold": (COPS_HOLD_S - now).max(0.0),
            "left": (self.round_seconds - now).max(0.0), "event": capture_value(g.event), "events": g.events,
        })
    }

    fn score(&self, i: usize) -> f64 {
        self.game.points.get(i).copied().unwrap_or(0.0)
    }

    fn finish(&mut self, s: &mut Session) {
        end_race(s);
    }

    fn net_state(&self, s: &Session) -> Option<Value> {
        let g = &self.game;
        Some(json!({
            "robber": g.robber, "points": g.points, "captures": g.captures, "safeUntil": g.safe_until,
            "event": capture_value(g.event), "events": g.events, "resets": self.resets,
            "spot": self.spot.map(|(pos, heading)| json!({ "pos": pos, "heading": heading })), "over": s.race.as_ref().is_some_and(|r| r.over),
        }))
    }

    fn apply_net(&mut self, s: &mut Session, d: &Value) -> bool {
        let n = s.trucks.len();
        let nums = |k: &str| -> Vec<f64> {
            let mut v: Vec<f64> = d.get(k).and_then(Value::as_array).map(|a| a.iter().map(|x| x.as_f64().unwrap_or(0.0)).collect()).unwrap_or_default();
            v.resize(n, 0.0);
            v
        };
        let g = &mut self.game;
        g.robber = d.get("robber").and_then(Value::as_f64).map_or(g.robber, |r| (r.max(0.0) as usize).min(n.saturating_sub(1)));
        g.points = nums("points");
        g.captures = nums("captures");
        g.safe_until = d.get("safeUntil").and_then(Value::as_f64).unwrap_or(0.0);
        g.event = d.get("event").and_then(|e| e.get("by")).and_then(Value::as_f64).map(|b| b as i64);
        g.events = d.get("events").and_then(Value::as_f64).unwrap_or(0.0) as u32;
        let resets = d.get("resets").and_then(Value::as_f64).unwrap_or(0.0) as i64;
        self.resets = resets;
        // A capture: when this machine drives the robber, it sets its own truck down where the owner said.
        if resets != self.seen_resets {
            self.seen_resets = resets;
            let spot = d.get("spot").filter(|v| v.is_object()).and_then(|v| {
                let p = v.get("pos")?.as_array()?;
                Some(([p.first()?.as_f64()?, p.get(1)?.as_f64()?, p.get(2)?.as_f64()?], v.get("heading").and_then(Value::as_f64).unwrap_or(0.0)))
            });
            if let (Some((pos, heading)), false) = (spot, s.trucks[self.game.robber].remote) {
                self.set_down(s, pos, heading);
            }
        }
        if d.get("over").and_then(Value::as_bool) == Some(true) {
            end_race(s);
        }
        true
    }
}
