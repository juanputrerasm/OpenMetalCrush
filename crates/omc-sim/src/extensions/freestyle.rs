//! Freestyle's runtime, ported from OpenMTM2 `src/game/extensions/freestyle-session.js` (docs/EXTENSIONS.md; the judge
//! is `omc_rules::extensions::freestyle`). One truck, the player's, judged every step from its own state: wheels down,
//! its axes, its turn rates, its gear, the objects it met and the helicopter. The clock runs from the end of the
//! countdown; when it runs out the run is over. A run left early (the pause menu) is judged on the time it used.

use super::party_common::since_start;
use super::ExtensionRuntime;
use crate::session::{ObjectHit, Session, Truck};
use omc_rules::extensions::freestyle::{
    category_json, create_freestyle, freestyle_end, freestyle_rules, freestyle_score, freestyle_step, judging_weights, Freestyle, Sample,
};
use openphotex_sim::mtm2::{gear, Mtm2Rules};
use serde_json::{json, Value};

/// The physics rules of a run (`freestyleSimRules`, freestyle.js `freestyleRules`): Trick physics unless the player
/// turned it off.
pub fn freestyle_sim_rules(payload: &Value, rules: Mtm2Rules) -> Mtm2Rules {
    freestyle_rules(payload, rules)
}

/// What the judge needs from a truck this step (`freestyleSample`); `hit` is the object met, if any.
pub fn freestyle_sample(truck: &Truck, hit: Option<(i64, f64)>) -> Sample {
    let s = &truck.state;
    let m = &s.matrix;
    Sample {
        pos: s.pos,
        up: m[4],
        forward_y: m[5],
        right_y: m[3],
        speed: (s.bvel[0] * s.bvel[0] + s.bvel[1] * s.bvel[1] + s.bvel[2] * s.bvel[2]).sqrt(),
        forward: s.bvel[2],
        rates: s.rates,
        wheels: s.tires.each_ref().map(|t| t.on_ground),
        reverse: s.controls.gear == gear::REVERSE,
        heli: s.heli_timer > 0.0 || truck.in_flight(),
        hit,
    }
}

pub struct FreestyleRuntime {
    round_seconds: f64,
    game: Freestyle,
    /// The last object contact seen: a different record is a new contact (`seenHit`).
    seen_hit: Option<ObjectHit>,
}

/// The runtime from its payload (`createFreestyleRuntime`).
pub fn create_freestyle_runtime(payload: &Value) -> FreestyleRuntime {
    let minutes = payload.get("minutes").and_then(Value::as_f64).filter(|m| *m != 0.0 && m.is_finite()).unwrap_or(2.0);
    let round_seconds = minutes.max(1.0) * 60.0;
    let mut game = create_freestyle(round_seconds);
    // The player's judging weights (Options, Extensions, Freestyle).
    game.weights = Some(judging_weights(payload));
    FreestyleRuntime { round_seconds, game, seen_hit: None }
}

impl FreestyleRuntime {
    fn end(&mut self, s: &mut Session) {
        freestyle_end(&mut self.game, since_start(s));
        super::party_common::end_race(s);
    }

    /// The judge, for a test.
    pub fn game(&self) -> &Freestyle {
        &self.game
    }
}

impl ExtensionRuntime for FreestyleRuntime {
    fn id(&self) -> &'static str {
        "freestyle"
    }

    fn start(&mut self, s: &mut Session) {
        if let Some(r) = s.race.as_mut() {
            r.round_seconds = self.round_seconds;
        }
    }

    fn tick(&mut self, s: &mut Session) {
        if self.game.done || s.trucks.is_empty() {
            return;
        }
        // The session keeps the hardest object contact of a reply (`snd.hit`): a new record is a new contact.
        let record = s.trucks[0].object_hit();
        let hit = record.filter(|r| Some(*r) != self.seen_hit).map(|r| (r.sit_index, r.force));
        self.seen_hit = record;
        let sample = freestyle_sample(&s.trucks[0], hit);
        freestyle_step(&mut self.game, s.world.step, &sample);
        if let Some(t) = s.race.as_mut().and_then(|r| r.trucks.first_mut()) {
            t.place = 1;
        }
        if since_start(s) >= self.round_seconds {
            self.end(s);
        }
    }

    fn view(&self, _s: &Session, since: f64) -> Value {
        let score = freestyle_score(&self.game, None);
        let moments = &self.game.moments;
        json!({
            "mode": "freestyle",
            "left": (self.round_seconds - since.max(0.0)).max(0.0),
            "done": self.game.done,
            "score": score.total,
            "categories": score.categories.iter().map(category_json).collect::<Vec<_>>(),
            "deductions": { "reverse": score.reverse, "crashes": score.crashes },
            "moments": moments[moments.len().saturating_sub(4)..].iter().map(|m| m.to_json()).collect::<Vec<_>>(),
            "events": self.game.events,
        })
    }

    fn score(&self, i: usize) -> f64 {
        if i == 0 {
            freestyle_score(&self.game, None).total
        } else {
            0.0
        }
    }

    fn finish(&mut self, s: &mut Session) {
        self.end(s);
    }
}
