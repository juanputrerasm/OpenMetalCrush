//! Tag's runtime, ported from OpenMTM2 `src/game/extensions/session-loader.js` `createTagRuntime`: the computer trucks
//! roam the ground round the course (`chaseField`), It chasing and the others shadowing or breaking away (tag.js
//! `tagDrivePoint`); the owner decides the tags from the hull touches of the step before, and the round's end.
//! The rules are `omc_rules::extensions::tag`.

use super::party_common::{chase_field, chase_ramps, chase_water, drive_by_point, end_race, following, party_drivers, since_start, world_velocity, ChaseField, PartyRandom, PATIENT_HEADWAY_S};
use super::ExtensionRuntime;
use crate::rumble_ai::{drive_to_point, DriveOptions, RumbleDriver};
use crate::session::Session;
use omc_rules::extensions::tag::{
    create_tag, create_tag_driver, it_distance, tag64_rate, tag_adopt, tag_drive_point, tag_held, tag_places, tag_ranks, tag_safe, tag_scoring, tag_shadow_band, tag_speed,
    tag_step, tag_zone_rate, DriveCtx, Quarry, Tag, TagDriver, TagEvent, TAG64_BREAK_FT, TAG64_ROUND_S, TAG_MTM64,
};
use openphotex_sim::mtm2::{Mtm2Ground, CELL_FT, TERRAIN_CELLS};
use serde_json::{json, Value};

pub struct TagRuntime {
    game: Tag,
    shadow: [f64; 2],
    mtm64: bool,
    /// MTM64's rules: the level's edge is out of bounds (the terrain's 256 cells of 32 ft).
    edge_ft: f64,
    /// The round's length, seconds after the countdown (`race.roundSeconds`).
    round_seconds: f64,
    field: Option<ChaseField>,
    touches: Vec<(usize, usize)>,
    drivers: Vec<RumbleDriver>,
    tag_drivers: Vec<TagDriver>,
    random: PartyRandom,
}

/// `Number(payload.minutes) || fallback`.
pub(crate) fn minutes_of(payload: &Value, fallback: f64) -> f64 {
    payload.get("minutes").and_then(Value::as_f64).filter(|m| *m != 0.0 && m.is_finite()).unwrap_or(fallback)
}

/// A truck index from the payload (`Number.isInteger(payload.it) && 0 <= it < count`).
pub(crate) fn index_of(payload: &Value, key: &str, count: usize) -> Option<usize> {
    payload.get(key).and_then(Value::as_f64).filter(|x| x.fract() == 0.0 && *x >= 0.0 && (*x as usize) < count).map(|x| x as usize)
}

/// The runtime for `count` trucks from its payload (`createTagRuntime`).
pub fn create_tag_runtime(payload: &Value, count: usize) -> TagRuntime {
    let mut random = PartyRandom::of_payload(payload);
    let mut game = create_tag(count, &mut || random.next(), tag_scoring(payload.get("scoring")));
    if let Some(it) = index_of(payload, "it", count) {
        game.it = it;
    }
    let mtm64 = game.scoring.rules == TAG_MTM64;
    TagRuntime {
        shadow: tag_shadow_band(&game.scoring),
        mtm64,
        edge_ft: TERRAIN_CELLS as f64 * CELL_FT,
        round_seconds: if mtm64 { TAG64_ROUND_S } else { minutes_of(payload, 5.0).max(1.0) * 60.0 },
        game,
        field: None,
        touches: Vec::new(),
        drivers: party_drivers(count),
        tag_drivers: vec![create_tag_driver(); count],
        random,
    }
}

impl ExtensionRuntime for TagRuntime {
    fn id(&self) -> &'static str {
        "tag"
    }

    fn start(&mut self, s: &mut Session) {
        self.field = Some(chase_field(s));
    }

    fn held(&self, s: &Session, i: usize) -> bool {
        tag_held(&self.game, i, since_start(s))
    }

    fn touch(&mut self, s: &Session, a: usize, b: usize) {
        if !following(s) {
            self.touches.push((a, b));
        }
    }

    fn tick(&mut self, s: &mut Session) {
        let since = since_start(s);
        if !following(s) {
            let positions: Vec<[f64; 3]> = s.trucks.iter().map(|t| t.state.pos).collect();
            tag_step(&mut self.game, since, s.world.step, &self.touches, Some(&positions), self.edge_ft);
        }
        self.touches.clear();
        if since >= self.round_seconds {
            end_race(s);
        }
        if let Some(race) = s.race.as_mut() {
            for (i, p) in tag_places(&self.game).into_iter().enumerate() {
                if let Some(t) = race.trucks.get_mut(i) {
                    t.place = p;
                }
            }
        }
    }

    fn drive(&mut self, s: &mut Session, i: usize) -> bool {
        let since = since_start(s);
        let it = i == self.game.it;
        let standings = tag_ranks(&self.game);
        let quarry: Vec<Option<Quarry>> = if it {
            s.trucks
                .iter()
                .enumerate()
                .map(|(k, o)| (k != i && o.state.heli_timer <= 0.0 && !tag_safe(&self.game, k, since)).then(|| Quarry { pos: o.state.pos, vel: world_velocity(&o.state), place: standings[k] }))
                .collect()
        } else {
            Vec::new()
        };
        let field = self.field.get_or_insert_with(|| chase_field(s));
        let (covers, avoid) = field.now(s);
        let ramps = chase_ramps(s);
        let ground = &s.world.ground;
        let height = |x: f64, z: f64| ground.height(x, z);
        let random = &mut self.random;
        let mut draw = || random.next();
        let mut ctx = DriveCtx {
            clock: since,
            pos: s.trucks[i].state.pos,
            it_pos: s.trucks[self.game.it].state.pos,
            quarry: if it { &quarry } else { &[] },
            rect: field.rect,
            covers: &covers,
            avoid: Some(&avoid),
            ramps: &ramps,
            height_at: Some(&height),
            water: chase_water(s),
            random: &mut draw,
            shy: false,
            shadow: Some(self.shadow),
            break_ft: self.mtm64.then_some(TAG64_BREAK_FT),
        };
        let aimed = tag_drive_point(&mut self.tag_drivers[i], it, &mut ctx);
        // A point that is not a place (a broken object's) is no aim: the truck waits a step rather than steer by NaN.
        let point = aimed.filter(|p| p.iter().all(|v| v.is_finite()));
        let dt = s.world.step;
        let td = self.tag_drivers[i];
        let t = &mut s.trucks[i];
        drive_by_point(t);
        let speed = if point.is_some() { tag_speed(&td, &t.state.pos, td.point) } else { 0.0 };
        let to = point.unwrap_or(t.state.pos);
        drive_to_point(&mut t.state, &mut self.drivers[i], &to, speed, 0.0, dt, DriveOptions { detour: true, ..Default::default() });
        if it && tag_held(&self.game, i, since) {
            s.clear_headway(i);
        } else {
            s.watch_headway_of(i, PATIENT_HEADWAY_S);
        }
        true
    }

    fn view(&self, s: &Session, since: f64) -> Value {
        let g = &self.game;
        let now = since.max(0.0);
        let positions: Vec<[f64; 3]> = s.trucks.iter().map(|t| t.state.pos).collect();
        // Each truck's points a second now, for the HUD, inside the proximity zone round It.
        let rates: Vec<f64> = (0..s.trucks.len())
            .map(|i| {
                if i == g.it || since < g.hold_until {
                    return 0.0;
                }
                let d = it_distance(g, Some(&positions), i);
                if self.mtm64 {
                    tag64_rate(d)
                } else {
                    tag_zone_rate(d, &g.scoring)
                }
            })
            .collect();
        json!({
            "mode": "tag", "it": g.it, "itTime": g.it_time, "points": g.points, "rates": rates,
            "proximity": g.scoring.proximity, "rules": g.scoring.rules,
            "pass": (g.pass_until - now).max(0.0),
            "safe": if g.safe >= 0 && now < g.safe_until { g.safe } else { -1 },
            "hold": (g.hold_until - now).max(0.0),
            "left": (self.round_seconds - now).max(0.0), "event": g.event.map(TagEvent::to_value), "events": g.events,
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
            "it": g.it, "itTime": g.it_time, "points": g.points, "holdUntil": g.hold_until, "safe": g.safe, "safeUntil": g.safe_until,
            "passUntil": g.pass_until, "event": g.event.map(TagEvent::to_value), "events": g.events, "over": s.race.as_ref().is_some_and(|r| r.over),
            "scoring": g.scoring.to_value(),
        }))
    }

    fn apply_net(&mut self, s: &mut Session, d: &Value) -> bool {
        tag_adopt(&mut self.game, d);
        if d.get("over").and_then(Value::as_bool) == Some(true) {
            end_race(s);
        }
        true
    }
}
