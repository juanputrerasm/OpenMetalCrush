//! Hockey's and Soccer's runtime, ported from OpenMTM2 `src/game/extensions/session-loader.js` `createHockeyRuntime`
//! (Soccer plays Hockey's rules on its own pitch): the puck is the mode's special box, met by every truck whatever its
//! distance (`special_box`, the last truck to move it noted), with the walls about it and Soccer's walls only the ball
//! meets in the box pairs (`special_walls`). The owner decides goals, face-offs and the end; a follower places its own
//! trucks when the owner's face-off count moves on, and takes the puck's pose. Hockey's trucks feel the rink's ground
//! (`RinkGround`, `extensionSessionGround`). The rules are `omc_rules::extensions::hockey`.

use super::party_common::{drive_by_point, end_race, following, party_drivers, place_truck};
use super::ExtensionRuntime;
use crate::rumble_ai::{drive_to_point, DriveOptions, RumbleDriver};
use crate::session::Session;
use omc_rules::extensions::hockey::{
    create_hockey, hockey_aim, hockey_heli_spot, hockey_held, hockey_places, hockey_roles, hockey_spot, hockey_step, hockey_time_left, hockey_winner,
    outside_rink, phase_of, rink_surface, Driving, Hockey, HockeyAction, HockeyEvent, Rink, Role, Tune, ESCAPE_FT, ESCAPE_S, HOCKEY_DRIVE, HOCKEY_TUNE,
    NUDGE_AFTER_S, NUDGE_FT_S, OVER,
};
use omc_rules::extensions::soccer::{SOCCER_DRIVE, SOCCER_TUNE};
use openphotex_sim::mtm2::{create_box, euler_to_matrix, gear, Mtm2Ground, Mtm2Rules, SimBox, SimRamp};
use serde_json::{json, Value};

/// The ground as the trucks feel it on the rink (hockey.js `rinkGround`): the frozen water as gravel, the rest the
/// ground's own, the weather read through. As the JS's object it has no `rules`, no `tireSurface`, no `waterLevelAt`
/// and no `worldFt`, so a truck on the rink runs by MTM2's rules (docs/OPENMTM2_BUGS.md, "Hockey's rink drops the
/// race's physics rules").
///
/// On a level with CP4's surface meshes the JS lays them over the rink's ground as over the race's
/// (sim-worker.js `C4.withSurfaceMeshes(g, ...)` for both): a tire's surface is a mesh's where one is under it, else
/// the rink's (frozen water as gravel). `meshes` are those boxes (the session ground's).
pub struct RinkGround<'a> {
    pub base: &'a dyn Mtm2Ground,
    pub meshes: Option<&'a [SimBox]>,
}

impl Mtm2Ground for RinkGround<'_> {
    fn height(&self, x: f64, z: f64) -> f64 {
        self.base.height(x, z)
    }
    fn normal(&self, x: f64, z: f64, out: &mut [f64; 3]) {
        self.base.normal(x, z, out)
    }
    fn surface(&self, x: f64, y: f64, z: f64) -> i32 {
        rink_surface(self.base.surface(x, y, z))
    }
    /// OpenPhotex cp4/surface-mesh.ts `withSurfaceMeshes`'s `tireSurface`, over the rink's height and surface.
    fn tire_surface(&self, x: f64, y: f64, z: f64) -> Option<i32> {
        let boxes = self.meshes.filter(|b| !b.is_empty())?;
        let Some((value, hy)) = openphotex_sim::cp4::surface_mesh::surface_mesh_hit(boxes, x, y, z) else { return Some(self.surface(x, y, z)) };
        let h = self.height(x, z);
        if hy < h - 0.25 && (h - y).abs() < (hy - y).abs() {
            return Some(self.surface(x, y, z));
        }
        Some(value)
    }
    fn water_level_ft(&self) -> Option<f64> {
        self.base.water_level_ft()
    }
    fn weather(&self) -> i32 {
        self.base.weather()
    }
    fn ramps(&self) -> &[SimRamp] {
        self.base.ramps()
    }
    fn rules(&self) -> Option<&Mtm2Rules> {
        None
    }
}

pub struct HockeyRuntime {
    mode: &'static str,
    rink: Rink,
    game: Hockey,
    /// Soccer's walls that only the ball meets (soccer.js `ballWalls`).
    ball_walls: Vec<SimBox>,
    /// A rink with boards puts back a truck that leaves it; a pitch the trucks may leave has no escape rule.
    escape: bool,
    /// Face-offs so far (the owner counts them; a follower places its own trucks when the count moves on).
    resets: i64,
    seen_resets: i64,
    puck: Option<usize>,
    roles: Option<Vec<(Role, f64)>>,
    tune: Tune,
    driving: Driving,
    drivers: Vec<RumbleDriver>,
    /// Each truck's `hockeyAim` memo (kept on its driver in the JS, so a fresh driver forgets it).
    through: Vec<bool>,
    /// How long each truck has been outside the boards, and still under throttle.
    outside: Vec<f64>,
    still: Vec<f64>,
}

fn u32s(v: Option<&Value>, n: usize) -> Vec<u32> {
    let a = v.and_then(Value::as_array);
    (0..n).map(|i| a.and_then(|a| a.get(i)).and_then(Value::as_f64).map_or(0, |x| x as u32)).collect()
}

/// The runtime for `count` trucks from its payload (`createHockeyRuntime`).
pub fn create_hockey_runtime(payload: &Value, count: usize) -> HockeyRuntime {
    let rink = payload.get("rink").and_then(Rink::from_value).unwrap_or_default();
    let teams = u32s(payload.get("teams"), count);
    let goals = payload.get("goals").and_then(Value::as_f64).unwrap_or(f64::NAN);
    let minutes = payload.get("minutes").and_then(Value::as_f64).unwrap_or(0.0);
    let sudden = payload.get("suddenDeath") != Some(&Value::Bool(false));
    let game = create_hockey(&rink, &teams, goals, minutes, sudden);
    let ball_walls = rink.ball_walls.iter().flatten().map(|w| create_box(&w.pos, &w.size, 0.0, &[0.0, 0.0, w.psi])).collect();
    // Soccer plays on grass: its own way of playing and driving (soccer.js); Hockey slides on the ice.
    let soccer = payload.get("mode").and_then(Value::as_str) == Some("soccer");
    HockeyRuntime {
        mode: if soccer { "soccer" } else { "hockey" },
        escape: !rink.boards.is_empty(),
        rink,
        game,
        ball_walls,
        resets: 0,
        seen_resets: -1,
        puck: None,
        roles: None,
        tune: if soccer { SOCCER_TUNE } else { HOCKEY_TUNE },
        driving: if soccer { SOCCER_DRIVE } else { HOCKEY_DRIVE },
        drivers: party_drivers(count),
        through: vec![false; count],
        outside: vec![0.0; count],
        still: vec![0.0; count],
    }
}

impl HockeyRuntime {
    fn puck_pos(&self, s: &Session) -> Option<[f64; 3]> {
        self.puck.map(|k| s.level_boxes[k].pos)
    }

    /// The puck back at the centre, at rest (`setPuck`).
    fn set_puck(&self, s: &mut Session) {
        let Some(k) = self.puck else { return };
        let (start, psi) = (self.rink.puck.start, self.rink.puck.psi);
        let b = &mut s.level_boxes[k];
        b.pos = start;
        b.vel = [0.0; 3];
        b.bvel = [0.0; 3];
        b.rates = [0.0; 3];
        b.force = [0.0; 3];
        b.moment = [0.0; 3];
        b.euler = [0.0, 0.0, psi];
        euler_to_matrix(0.0, 0.0, psi, &mut b.matrix);
        b.depths = [-9999.0; 8];
        s.mark_box_dirty(k);
    }

    fn place(&mut self, s: &mut Session, i: usize) {
        let spot = hockey_spot(&self.rink, &self.game.teams, i);
        place_truck(s, &mut self.drivers, i, spot.pos, spot.heading);
        self.through[i] = false;
    }
}

impl ExtensionRuntime for HockeyRuntime {
    fn id(&self) -> &'static str {
        self.mode
    }

    fn start(&mut self, s: &mut Session) {
        let sit = self.rink.puck.sit_index;
        self.puck = sit.and_then(|sit| s.level_box_of_sit(sit));
        for t in s.trucks.iter_mut() {
            drive_by_point(t);
        }
        self.set_puck(s);
    }

    fn special_box(&self) -> Option<usize> {
        self.puck
    }

    fn special_touched(&mut self, i: usize) {
        self.game.last_touch = i as i64;
    }

    fn special_walls(&self) -> &[SimBox] {
        &self.ball_walls
    }

    fn held(&self, _s: &Session, _i: usize) -> bool {
        hockey_held(&self.game)
    }

    /// The Helicopter key sets a truck down at the rink's centre, where the puck faces off.
    fn heli_spot(&self, s: &Session, i: usize) -> Option<([f64; 3], f64)> {
        let spot = hockey_heli_spot(&self.rink, &self.game.teams, i, self.puck_pos(s));
        Some((spot.pos, spot.heading))
    }

    fn tick(&mut self, s: &mut Session) {
        let step = s.world.step;
        let at = self.puck_pos(s).unwrap_or(self.rink.puck.start);
        let action = if following(s) { None } else { hockey_step(&mut self.game, at, step) };
        match action {
            Some(HockeyAction::Reset) => {
                self.resets += 1;
                for i in 0..s.trucks.len() {
                    self.place(s, i);
                }
                self.set_puck(s);
            }
            Some(HockeyAction::Over) => end_race(s),
            None => {}
        }
        if let Some(p) = self.puck_pos(s) {
            let positions: Vec<[f64; 3]> = s.trucks.iter().map(|t| t.state.pos).collect();
            let cpu: Vec<bool> = s.trucks.iter().map(|t| t.autopilot).collect();
            self.roles = Some(hockey_roles(&mut self.game, &positions, &cpu, p));
        }
        if self.escape {
            for i in 0..s.trucks.len() {
                self.outside[i] = if s.in_flight(i) || !outside_rink(&self.rink, &s.trucks[i].state.pos, ESCAPE_FT) { 0.0 } else { self.outside[i] + step };
                if self.outside[i] >= ESCAPE_S {
                    self.place(s, i);
                    self.outside[i] = 0.0;
                }
            }
        }
        if let Some(race) = s.race.as_mut() {
            for (i, p) in hockey_places(&self.game).into_iter().enumerate() {
                if let Some(t) = race.trucks.get_mut(i) {
                    t.place = p;
                }
            }
        }
    }

    fn drive(&mut self, s: &mut Session, i: usize) -> bool {
        let (role, side) = self.roles.as_ref().and_then(|r| r.get(i).copied()).unwrap_or((Role::Attack, 1.0));
        let dt = s.world.step;
        let puck = self.puck_pos(s);
        let t = &mut s.trucks[i];
        let (point, speed) = match puck {
            Some(p) => hockey_aim(&self.rink, self.game.teams[i], role, t.state.pos, t.state.euler[2], p, side, &mut self.through[i], &self.tune),
            None => (t.state.pos, 0.0),
        };
        let opts = DriveOptions { back: self.driving.back, turn_floor: self.driving.turn_floor, orbit_break: self.driving.orbit_break, detour: false };
        drive_to_point(&mut t.state, &mut self.drivers[i], &point, speed, 0.0, dt, opts);
        true
    }

    /// A truck still under throttle on the rink gets a nudge the way its gear drives.
    fn after_truck_step(&mut self, s: &mut Session, i: usize) {
        let dt = s.world.step;
        let state = &mut s.trucks[i].state;
        let c = &state.controls;
        let driving = c.throttle > 0.5 && c.gear != gear::PARK && c.gear != gear::NEUTRAL;
        let v = state.bvel;
        self.still[i] = if driving && (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt() < 0.05 { self.still[i] + dt } else { 0.0 };
        if self.still[i] >= NUDGE_AFTER_S {
            state.bvel[2] += if c.gear == gear::REVERSE { -NUDGE_FT_S } else { NUDGE_FT_S };
        }
    }

    fn view(&self, s: &Session, _since: f64) -> Value {
        let g = &self.game;
        json!({
            "mode": self.mode, "score": g.score, "target": g.target, "teams": g.teams, "phase": g.phase, "timer": g.timer.max(0.0),
            "event": g.event.map(HockeyEvent::to_value), "events": g.events, "ball": self.puck_pos(s), "left": hockey_time_left(g),
            "suddenDeath": g.sudden_death, "winner": (g.phase == OVER).then(|| hockey_winner(g)),
        })
    }

    fn score(&self, i: usize) -> f64 {
        self.game.goals.get(i).copied().unwrap_or(0) as f64
    }

    fn finish(&mut self, s: &mut Session) {
        end_race(s);
    }

    fn net_state(&self, s: &Session) -> Option<Value> {
        let g = &self.game;
        let puck = self.puck.map(|k| {
            let b = &s.level_boxes[k];
            json!({ "pos": b.pos, "vel": b.vel, "bvel": b.bvel, "rates": b.rates, "euler": b.euler })
        });
        Some(json!({
            "teams": g.teams, "goals": g.goals, "score": g.score, "phase": g.phase, "timer": g.timer, "lastTouch": g.last_touch,
            "event": g.event.map(HockeyEvent::to_value), "events": g.events, "resets": self.resets, "over": s.race.as_ref().is_some_and(|r| r.over),
            "elapsed": g.elapsed, "suddenDeath": g.sudden_death, "puck": puck,
        }))
    }

    fn apply_net(&mut self, s: &mut Session, d: &Value) -> bool {
        let n = s.trucks.len();
        let g = &mut self.game;
        g.teams = u32s(d.get("teams"), n);
        g.goals = u32s(d.get("goals"), n);
        let score = u32s(d.get("score"), 2);
        g.score = [score[0], score[1]];
        g.phase = phase_of(d.get("phase").and_then(Value::as_str).unwrap_or(""));
        g.timer = d.get("timer").and_then(Value::as_f64).unwrap_or(0.0);
        g.last_touch = d.get("lastTouch").and_then(Value::as_f64).map_or(-1, |x| x as i64);
        g.event = d.get("event").and_then(HockeyEvent::from_value);
        g.events = d.get("events").and_then(Value::as_f64).unwrap_or(0.0) as u32;
        if let Some(e) = d.get("elapsed").and_then(Value::as_f64).filter(|e| e.is_finite()) {
            g.elapsed = e;
        }
        g.sudden_death = d.get("suddenDeath").and_then(Value::as_bool).unwrap_or(false);
        g.prev = None;
        let resets = d.get("resets").and_then(Value::as_f64).unwrap_or(0.0) as i64;
        self.resets = resets;
        // The first state, and every face-off after: this machine's own trucks go to their spots (the others follow
        // their owners).
        if resets != self.seen_resets {
            self.seen_resets = resets;
            for i in 0..n {
                if !s.trucks[i].remote {
                    self.place(s, i);
                }
            }
        }
        if let (Some(k), Some(p)) = (self.puck, d.get("puck").filter(|p| p.is_object())) {
            let three = |key: &str| -> Option<[f64; 3]> {
                let a = p.get(key)?.as_array()?;
                Some([a.first()?.as_f64()?, a.get(1)?.as_f64()?, a.get(2)?.as_f64()?])
            };
            let b = &mut s.level_boxes[k];
            for (key, out) in [("pos", &mut b.pos), ("vel", &mut b.vel), ("bvel", &mut b.bvel), ("rates", &mut b.rates), ("euler", &mut b.euler)] {
                if let Some(v) = three(key) {
                    *out = v;
                }
            }
            let e = b.euler;
            euler_to_matrix(e[0], e[1], e[2], &mut b.matrix);
            s.mark_box_dirty(k);
        }
        if d.get("over").and_then(Value::as_bool) == Some(true) {
            end_race(s);
        }
        true
    }
}
