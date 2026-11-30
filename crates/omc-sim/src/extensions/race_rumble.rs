//! Race & Rumble's runtime, ported from OpenMTM2 `src/game/extensions/session-loader.js` `createRnrRuntime`: the race
//! is the track's own (`keeps_race`); the blockers are driven here and recover as the player does, the racers keep the
//! course's autopilot and its racer recovery, minding the blockers against them (`threats`). The owner decides the
//! blocks, the chase's busts and the end, and sends them with the mode's state. The rules are
//! `omc_rules::extensions::race_rumble`.

use super::party_common::{drive_by_point, end_race, following, party_drivers, since_start, speed_of, world_velocity, PATIENT_HEADWAY_S};
use super::ExtensionRuntime;
use crate::racer_recovery::Threat;
use crate::rumble_ai::{drive_to_point, DriveOptions, RumbleDriver};
use crate::session::Session;
use omc_rules::extensions::race_rumble::{
    block_outcome, blocker_target, blocks_racer, chase_bust, create_chase, intercept_point, racer_home, racer_places, rnr_places, rnr_sided, rnr_variant,
    rnr_winner, timing_truck, Chase, FieldTruck, Hit, RaceRow, RnrEvent, BLOCKER, CHEER_GAP_S, RACER, RNR_CHASE,
};
use serde_json::{json, Value};

pub struct RnrRuntime {
    teams: Vec<u32>,
    roles: Vec<u32>,
    variant: &'static str,
    /// The timed block's and the chase's limit, seconds after the countdown.
    limit: Option<f64>,
    /// The chase's busts, none in the other variants.
    chase: Option<Chase>,
    /// The places once the race is decided, and the winning team.
    decided: Option<Vec<u32>>,
    winner: Option<u32>,
    /// Blockers' hits on racers still to tell, `(blocker, racer)` in the order they came, and each blocker's last cheer.
    hits: Vec<((usize, usize), Hit)>,
    cheered: Vec<f64>,
    event: Option<RnrEvent>,
    events: u32,
    drivers: Vec<RumbleDriver>,
}

fn u32s(v: Option<&Value>, n: usize, fill: u32) -> Vec<u32> {
    let a = v.and_then(Value::as_array);
    (0..n).map(|i| a.and_then(|a| a.get(i)).and_then(Value::as_f64).map_or(fill, |x| x as u32)).collect()
}

/// The runtime for `count` trucks from its payload (`createRnrRuntime`).
pub fn create_rnr_runtime(payload: &Value, count: usize) -> RnrRuntime {
    let variant = rnr_variant(payload.get("variant").and_then(Value::as_str));
    let minutes = payload.get("minutes").and_then(Value::as_f64).filter(|m| *m != 0.0 && m.is_finite()).unwrap_or(5.0);
    RnrRuntime {
        teams: u32s(payload.get("teams"), count, 0),
        roles: u32s(payload.get("roles"), count, BLOCKER),
        variant,
        limit: rnr_sided(variant).then(|| minutes.max(1.0) * 60.0),
        chase: (variant == RNR_CHASE).then(|| create_chase(count)),
        decided: None,
        winner: None,
        hits: Vec::new(),
        cheered: vec![f64::NEG_INFINITY; count],
        event: None,
        events: 0,
        drivers: party_drivers(count),
    }
}

fn rows(s: &Session) -> Vec<RaceRow> {
    s.race.as_ref().map_or_else(Vec::new, |r| r.trucks.iter().map(|t| RaceRow { finished: t.finished, race_time: t.race_time, place: t.place as f64 }).collect())
}

impl RnrRuntime {
    /// While the race runs only the racers have places, among themselves (`livePlaces`); a blocker's is 0 (none).
    fn live_places(&self, s: &mut Session) {
        let Some(race) = s.race.as_mut() else { return };
        let places: Vec<f64> = race.trucks.iter().map(|t| t.place as f64).collect();
        for (i, p) in racer_places(&self.roles, &places).into_iter().enumerate() {
            if let Some(t) = race.trucks.get_mut(i) {
                t.place = p.unwrap_or(0);
            }
        }
    }

    fn set_places(&self, s: &mut Session) {
        if let (Some(d), Some(race)) = (&self.decided, s.race.as_mut()) {
            for (i, &p) in d.iter().enumerate() {
                if let Some(t) = race.trucks.get_mut(i) {
                    t.place = p;
                }
            }
        }
    }

    fn decide(&mut self, s: &mut Session) {
        let rows = rows(s);
        self.winner = Some(rnr_winner(&self.roles, &rows, &self.teams, self.variant));
        self.decided = Some(rnr_places(&self.teams, &self.roles, &rows, self.variant, self.chase.as_ref().map(|c| c.busts.as_slice())));
        self.set_places(s);
    }

    /// The trucks as the blockers see them (`field`).
    fn field(&self, s: &Session) -> Vec<FieldTruck> {
        let race = s.race.as_ref();
        s.trucks
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let rt = race.and_then(|r| r.trucks.get(i));
                FieldTruck {
                    index: i,
                    team: self.teams[i],
                    role: self.roles[i],
                    pos: t.state.pos,
                    vel: world_velocity(&t.state),
                    speed: speed_of(&t.state),
                    place: rt.map_or(f64::INFINITY, |r| if r.place == 0 { f64::INFINITY } else { r.place as f64 }),
                    finished: rt.is_some_and(|r| r.finished) || t.state.heli_timer > 0.0,
                }
            })
            .collect()
    }

    /// A blocker's block or roll-over: the event and its cheer (`cheer`).
    fn cheer(&mut self, now: f64, blocker: usize, racer: usize, kind: &'static str) {
        if now - self.cheered[blocker] < CHEER_GAP_S {
            return;
        }
        self.cheered[blocker] = now;
        self.event = Some(RnrEvent { kind, by: blocker as i64, racer: racer as i64 });
        self.events += 1;
    }

    fn tell_hits(&mut self, s: &Session) {
        let now = since_start(s);
        let hits = std::mem::take(&mut self.hits);
        for ((blocker, racer), hit) in hits {
            let state = &s.trucks[racer].state;
            match block_outcome(&hit, speed_of(state), state.matrix[4], now) {
                None => self.hits.push(((blocker, racer), hit)),
                Some("expired") => {}
                Some(kind) => self.cheer(now, blocker, racer, kind),
            }
        }
    }
}

impl ExtensionRuntime for RnrRuntime {
    fn id(&self) -> &'static str {
        "race-rumble"
    }

    fn keeps_race(&self) -> bool {
        true
    }

    fn start(&mut self, s: &mut Session) {
        // The blockers are driven here, and recover as the player does; the racers keep the course's autopilot.
        for (i, t) in s.trucks.iter_mut().enumerate() {
            if self.roles[i] == BLOCKER {
                drive_by_point(t);
            }
        }
        self.live_places(s);
    }

    fn out_of_race(&self, i: usize) -> Option<bool> {
        Some(self.roles.get(i) == Some(&BLOCKER))
    }

    fn self_recovery(&self, i: usize) -> bool {
        self.roles.get(i) == Some(&RACER)
    }

    fn threats(&self, s: &Session, i: usize) -> Option<Vec<Threat>> {
        if self.roles[i] != RACER {
            return None;
        }
        Some(
            s.trucks
                .iter()
                .enumerate()
                .filter(|&(k, o)| self.roles[k] == BLOCKER && self.teams[k] != self.teams[i] && o.state.heli_timer <= 0.0)
                .map(|(_, o)| Threat { pos: o.state.pos, vel: world_velocity(&o.state) })
                .collect(),
        )
    }

    fn timing_truck(&self, i: usize) -> usize {
        timing_truck(i, &self.teams, &self.roles, self.variant)
    }

    fn touch(&mut self, s: &Session, a: usize, b: usize) {
        // A chase scores busts by distance, not blocks.
        if following(s) || self.decided.is_some() || self.chase.is_some() {
            return;
        }
        let now = since_start(s);
        for (blocker, racer) in [(a, b), (b, a)] {
            if !blocks_racer(blocker, racer, &self.teams, &self.roles) {
                continue;
            }
            match self.hits.iter_mut().find(|(k, _)| *k == (blocker, racer)) {
                Some((_, h)) => h.at = now,
                None => self.hits.push(((blocker, racer), Hit { at: now, speed: speed_of(&s.trucks[racer].state) })),
            }
        }
    }

    fn tick(&mut self, s: &mut Session) {
        if self.decided.is_some() {
            self.set_places(s);
            return;
        }
        self.live_places(s);
        if following(s) {
            return;
        }
        self.tell_hits(s);
        let since = since_start(s);
        let home = racer_home(&self.roles, &rows(s));
        if let (Some(chase), true) = (self.chase.as_mut(), since >= 0.0) {
            let positions: Vec<Option<[f64; 3]>> = s.trucks.iter().map(|t| Some(t.state.pos)).collect();
            if let Some(bust) = chase_bust(chase, since, &self.roles, &positions, home) {
                self.event = Some(bust);
                self.events += 1;
            }
        }
        // The first racer home ends it for everyone; in the timed block and the chase so does the clock.
        if home || self.limit.is_some_and(|l| since >= l) {
            self.decide(s);
            end_race(s);
        }
    }

    fn drive(&mut self, s: &mut Session, i: usize) -> bool {
        if self.roles[i] == RACER {
            return false;
        }
        let field = self.field(s);
        let target = blocker_target(i, &field).copied();
        let dt = s.world.step;
        let t = &mut s.trucks[i];
        drive_by_point(t);
        let point = target.map_or(t.state.pos, |g| intercept_point(&t.state.pos, &g));
        drive_to_point(&mut t.state, &mut self.drivers[i], &point, if target.is_some() { 95.0 } else { 0.0 }, 0.0, dt, DriveOptions { detour: true, ..Default::default() });
        s.watch_headway_of(i, PATIENT_HEADWAY_S);
        true
    }

    fn view(&self, _s: &Session, since: f64) -> Value {
        let mut v = json!({
            "mode": "race-rumble", "variant": self.variant, "teams": self.teams, "roles": self.roles, "over": self.decided.is_some(),
            "places": self.decided, "winner": self.winner,
            "left": self.limit.map(|l| (l - since.max(0.0)).max(0.0)),
            "event": self.event.map(RnrEvent::to_value), "events": self.events,
        });
        if let Some(c) = &self.chase {
            v["busts"] = json!(c.busts);
            v["cool"] = json!((c.cool_until - since.max(0.0)).max(0.0));
        }
        v
    }

    /// The winning team 10 points a truck, the others 4; a chase's cops their busts (the suspect none).
    fn score(&self, i: usize) -> f64 {
        match (&self.chase, &self.decided) {
            (Some(c), _) => c.busts.get(i).copied().unwrap_or(0.0),
            (None, Some(_)) => {
                if Some(self.teams[i]) == self.winner {
                    10.0
                } else {
                    4.0
                }
            }
            _ => 0.0,
        }
    }

    fn finish(&mut self, s: &mut Session) {
        if self.decided.is_none() {
            self.decide(s);
        }
        end_race(s);
    }

    fn net_state(&self, _s: &Session) -> Option<Value> {
        let mut v = json!({
            "teams": self.teams, "roles": self.roles, "over": self.decided.is_some(), "variant": self.variant,
            "event": self.event.map(RnrEvent::to_value), "events": self.events,
        });
        if let Some(c) = &self.chase {
            v["busts"] = json!(c.busts);
            v["coolUntil"] = json!(c.cool_until);
        }
        Some(v)
    }

    fn apply_net(&mut self, s: &mut Session, d: &Value) -> bool {
        if let Some(n) = d.get("events").and_then(Value::as_f64) {
            if n as u32 != self.events {
                self.event = d.get("event").filter(|e| e.is_object()).map(|e| RnrEvent {
                    kind: match e.get("kind").and_then(Value::as_str) {
                        Some("roll") => "roll",
                        Some("bust") => "bust",
                        Some("cheer") => "cheer",
                        _ => "block",
                    },
                    by: e.get("by").and_then(Value::as_f64).unwrap_or(-1.0) as i64,
                    racer: e.get("racer").and_then(Value::as_f64).unwrap_or(-1.0) as i64,
                });
                self.events = n as u32;
            }
        }
        if let (Some(c), Some(b)) = (self.chase.as_mut(), d.get("busts").and_then(Value::as_array)) {
            c.busts = b.iter().map(|x| x.as_f64().unwrap_or(0.0)).collect();
            c.busts.resize(self.roles.len(), 0.0);
            c.cool_until = d.get("coolUntil").and_then(Value::as_f64).unwrap_or(0.0);
        }
        if d.get("over").and_then(Value::as_bool) == Some(true) && self.decided.is_none() {
            self.decide(s);
            end_race(s);
        }
        true
    }
}
