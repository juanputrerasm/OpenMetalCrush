//! Freestyle's judge, ported from OpenMTM2 `src/game/extensions/freestyle.js` (docs/EXTENSIONS.md, "Shipped extension:
//! Freestyle"), after the freestyle runs of monster truck shows: one truck alone on any track for a set time, judged on
//! what it does with it. An addition, not in the game; every threshold here is OpenMTM2's own.
//!
//! The judge watches the truck step by step (`omc-sim` `extensions::freestyle`, freestyle-session.js) and keeps seven
//! categories, each worth a share of the 10 points a run can score, less the deductions: time used 1, speed and
//! momentum 1.5, aggression 1.5, air 2, tricks 2, saves 1, spectacular moments 1; deductions for reversing without
//! purpose and for crashes. A category's raw points fill it up to a ceiling that grows with the run's length.
//!
//! Body axes: x right, y up, z forward; `matrix` row-major body to world, so the world y of the right, up and forward
//! axes are matrix[3], matrix[4] and matrix[5]. Tires are FR, FL, RR, RL.

use openphotex_sim::mtm2::Mtm2Rules;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::f64::consts::PI;

/// `DEFAULT_FREESTYLE_MINUTES`.
pub const DEFAULT_FREESTYLE_MINUTES: u32 = 2;

/// Trick physics (`TRICK_PHYSICS`): in the air the pedals pitch the truck (rad/s² a full pedal) and spins are damped a
/// quarter as hard; with the wheels down the yaw is damped half as hard.
pub const TRICK_AIR_PITCH_CONTROL: f64 = 5.0;
pub const TRICK_AIR_ROTATION_DAMPING: f64 = 0.25;
pub const TRICK_GROUND_YAW_DAMPING: f64 = 0.5;
/// `TRICK_LIMITS`: the range the player may set each strength in, `(key, lo, hi, tuned)`.
pub const TRICK_LIMITS: [(&str, f64, f64, f64); 3] = [
    ("airPitchControl", 0.0, 10.0, TRICK_AIR_PITCH_CONTROL),
    ("airRotationDamping", 0.05, 1.0, TRICK_AIR_ROTATION_DAMPING),
    ("groundYawDamping", 0.1, 1.0, TRICK_GROUND_YAW_DAMPING),
];

fn number(payload: &Value, key: &str) -> Option<f64> {
    let v = payload.get(key)?;
    let x = match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        _ => None,
    }?;
    x.is_finite().then_some(x)
}

/// The run's Trick physics strengths, `[airPitchControl, airRotationDamping, groundYawDamping]`: the player's, held
/// to `TRICK_LIMITS`, else the tuned ones (`trickStrengths`).
pub fn trick_strengths(payload: &Value) -> [f64; 3] {
    TRICK_LIMITS.map(|(key, lo, hi, tuned)| number(payload, key).map_or(tuned, |v| v.clamp(lo, hi)))
}

/// The race's physics rules with Trick physics on them unless the run turned it off (`freestyleRules`); every physics
/// model takes them (4x4 Evolution's and CART's read the session's `Mtm2Rules` too).
pub fn freestyle_rules(payload: &Value, rules: Mtm2Rules) -> Mtm2Rules {
    if payload.get("trickPhysics") == Some(&Value::Bool(false)) {
        return rules;
    }
    let [p, r, y] = trick_strengths(payload);
    Mtm2Rules { air_pitch_control: Some(p), air_rotation_damping: Some(r), ground_yaw_damping: Some(y), ..rules }
}

/// A judged category (`CATEGORIES`): its share of the 10 points and its raw ceiling per minute (none: a share).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Category {
    pub key: &'static str,
    pub label: &'static str,
    pub weight: f64,
    pub per_minute: Option<f64>,
}

/// The categories in the order they are shown.
pub const CATEGORIES: [Category; 7] = [
    Category { key: "time", label: "Time used", weight: 1.0, per_minute: None },
    Category { key: "momentum", label: "Speed and momentum", weight: 1.5, per_minute: None },
    Category { key: "aggression", label: "Aggression", weight: 1.5, per_minute: Some(12.0) },
    Category { key: "air", label: "Air", weight: 2.0, per_minute: Some(40.0) },
    Category { key: "tricks", label: "Tricks", weight: 2.0, per_minute: Some(40.0) },
    Category { key: "saves", label: "Saves", weight: 1.0, per_minute: Some(1.5) },
    Category { key: "spectacular", label: "Spectacular moments", weight: 1.0, per_minute: Some(1.0) },
];

/// Each category's multiplier from the run's settings (`weight_<key>`, 0 to 2), 1 when unset (`judgingWeights`).
pub fn judging_weights(payload: &Value) -> [f64; 7] {
    CATEGORIES.map(|c| number(payload, &format!("weight_{}", c.key)).map_or(1.0, |v| v.clamp(0.0, 2.0)))
}

/// What the judge looks for (`JUDGE`); feet, seconds, radians.
pub mod judge {
    pub const FLOW_FT_S: f64 = 25.0;
    pub const STALL_FT_S: f64 = 5.0;
    pub const STALL_S: f64 = 3.0;
    pub const STALL_COST: f64 = 0.1;
    pub const JUMP_MIN_S: f64 = 0.5;
    pub const AIR_PER_S: f64 = 4.0;
    pub const AIR_PER_HEIGHT_FT: f64 = 0.15;
    pub const AIR_PER_LENGTH_FT: f64 = 0.05;
    pub const AIR_VERTICAL: f64 = 12.0;
    pub const HUGE_HEIGHT_FT: f64 = 40.0;
    pub const HUGE_LENGTH_FT: f64 = 150.0;
    pub const HUGE_AIR_S: f64 = 3.0;
    pub const WHEELIE_Y: f64 = 0.35;
    pub const START_Y: f64 = 0.17;
    pub const SKY_Y: f64 = 0.77;
    pub const SKY_MIN_S: f64 = 0.3;
    pub const WHEELIE_MIN_S: f64 = 0.75;
    pub const STOPPIE_MIN_S: f64 = 0.75;
    pub const WHEELIE_POINTS: f64 = 3.0;
    pub const WHEELIE_PER_S: f64 = 3.0;
    pub const WHEELIE_MOST: f64 = 15.0;
    pub const STOPPIE_POINTS: f64 = 4.0;
    pub const STOPPIE_PER_S: f64 = 4.0;
    pub const SKY_BONUS: f64 = 6.0;
    pub const SLAP_S: f64 = 0.6;
    pub const SLAP_BONUS: f64 = 3.0;
    pub const MOONWALK_FT_S: f64 = 5.0;
    pub const MOONWALK_FACTOR: f64 = 1.5;
    pub const DONUT_WINDOW_S: f64 = 4.5;
    pub const DONUT_FT_S: f64 = 8.0;
    pub const DONUT_GAP_S: f64 = 0.5;
    pub const DONUT_POINTS: f64 = 4.0;
    pub const DONUT_MOST: u32 = 5;
    pub const DONUT_TURN_BACK: f64 = 0.2;
    pub const TURN_SHARE: f64 = 0.85;
    pub const FLIP_POINTS: f64 = 25.0;
    pub const ROLL_POINTS: f64 = 20.0;
    pub const ATTEMPT_POINTS: f64 = 5.0;
    pub const LAND_S: f64 = 1.5;
    pub const LANDED_UP: f64 = 0.6;
    pub const DANGER_UP: f64 = 0.35;
    pub const UPRIGHT_UP: f64 = 0.85;
    pub const SAVE_S: f64 = 4.0;
    pub const BIG_SAVE_UP: f64 = 0.15;
    pub const HIT_FT_S: f64 = 10.0;
    pub const HIT_MOST_FT_S: f64 = 60.0;
    pub const HIT_GAP_S: f64 = 1.5;
    pub const COMBO_S: f64 = 2.0;
    pub const COMBO_MOMENT: u32 = 3;
    pub const REVERSE_FT_S: f64 = 4.0;
    pub const REVERSE_GRACE_S: f64 = 3.0;
    pub const REVERSE_PER_S: f64 = 0.05;
    pub const REVERSE_MOST: f64 = 1.0;
    pub const CRASH_UP: f64 = -0.2;
    pub const CRASH_S: f64 = 1.0;
    pub const CRASH_COST: f64 = 0.4;
    pub const CRASH_MOST: f64 = 1.6;
}
use judge as J;

/// The names a judged moment is announced by (`MOMENT_NAMES`).
pub fn moment_name(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "jump" => "Big air!",
        "hugeAir" => "Huge air!",
        "wheelie" => "Wheelie!",
        "skyWheelie" => "Sky wheelie!",
        "slapWheelie" => "Slap wheelie!",
        "stoppie" => "Nose wheelie!",
        "moonwalk" => "Moonwalk!",
        "donut" => "Donut!",
        "donuts" => "Donuts x<<1>>!",
        "backFlip" => "Back flip!",
        "frontFlip" => "Front flip!",
        "roll" => "Barrel roll!",
        "flipAttempt" => "Flip attempt",
        "save" => "Save!",
        "bigSave" => "What a save!",
        "hit" => "Hit!",
        "combo" => "Combo x<<1>>!",
        "crash" => "Crash!",
        _ => return None,
    })
}

const FULL_TURN: f64 = PI * 2.0;

/// A judged moment, kept for the HUD (`{ kind, at, ... }`); the figures a kind has are set.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Moment {
    pub kind: &'static str,
    pub at: f64,
    pub time: Option<f64>,
    pub height: Option<f64>,
    pub length: Option<f64>,
    pub points: Option<f64>,
    pub held: Option<f64>,
    pub turns: Option<u32>,
    pub count: Option<u32>,
    pub force: Option<f64>,
}

impl Moment {
    /// As the view's JSON (the JS's plain object).
    pub fn to_json(&self) -> Value {
        let mut v = json!({ "kind": self.kind, "at": self.at });
        let o = v.as_object_mut().expect("an object");
        for (k, x) in [("time", self.time), ("height", self.height), ("length", self.length), ("points", self.points), ("held", self.held), ("force", self.force)] {
            if let Some(x) = x {
                o.insert(k.into(), json!(x));
            }
        }
        for (k, x) in [("turns", self.turns), ("count", self.count)] {
            if let Some(x) = x {
                o.insert(k.into(), json!(x));
            }
        }
        v
    }

    /// From the view's JSON.
    pub fn from_json(v: &Value) -> Option<Moment> {
        let kind = v.get("kind")?.as_str()?;
        let kind = KINDS.iter().copied().find(|k| *k == kind)?;
        let f = |k: &str| v.get(k).and_then(Value::as_f64);
        Some(Moment {
            kind,
            at: f("at").unwrap_or(0.0),
            time: f("time"),
            height: f("height"),
            length: f("length"),
            points: f("points"),
            held: f("held"),
            turns: f("turns").map(|x| x as u32),
            count: f("count").map(|x| x as u32),
            force: f("force"),
        })
    }
}

const KINDS: [&str; 17] = [
    "jump", "hugeAir", "wheelie", "skyWheelie", "slapWheelie", "stoppie", "moonwalk", "donut", "backFlip", "frontFlip", "roll", "flipAttempt", "save", "bigSave", "hit", "combo", "crash",
];

/// The raw points of the categories that fill (`raw`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Raw {
    pub aggression: f64,
    pub air: f64,
    pub tricks: f64,
    pub saves: f64,
    pub spectacular: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Jump {
    pub start: f64,
    pub from: [f64; 3],
    pub peak: f64,
    pub vertical: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wheelie {
    pub kind: &'static str,
    pub start: f64,
    pub slap: bool,
    pub sky: f64,
    pub back: f64,
    pub peak: f64,
}

/// A donut set: its turns, the yaw since it began, the yaw over the last `DONUT_WINDOW_S` and the way it turns.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Donut {
    pub angle: f64,
    pub turns: u32,
    pub idle: f64,
    pub sign: f64,
    pub trail: std::collections::VecDeque<(f64, f64)>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Spin {
    pub pitch: f64,
    pub roll: f64,
    pub done: Option<(&'static str, f64)>,
    pub all_down: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Danger {
    pub start: f64,
    pub least: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reverse {
    pub pending: f64,
    pub since: f64,
    pub total: f64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CrashWatch {
    pub over: f64,
    pub counted: bool,
    pub upright: f64,
}

/// What the truck is doing this step (`freestyleStep`'s `t`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sample {
    pub pos: [f64; 3],
    pub up: f64,
    pub forward_y: f64,
    pub right_y: f64,
    pub speed: f64,
    /// Body z speed, ft/s.
    pub forward: f64,
    pub rates: [f64; 3],
    pub wheels: [bool; 4],
    /// In reverse gear.
    pub reverse: bool,
    /// The helicopter has it.
    pub heli: bool,
    /// An object met: its id and closing speed.
    pub hit: Option<(i64, f64)>,
}

/// A run (`createFreestyle`).
#[derive(Debug, Clone, PartialEq)]
pub struct Freestyle {
    pub round_seconds: f64,
    pub raw: Raw,
    pub clock: f64,
    pub flow_time: f64,
    pub slow_for: f64,
    pub stalls: u32,
    pub stalled: bool,
    pub jump: Option<Jump>,
    pub landed_at: f64,
    pub wheelie: Option<Wheelie>,
    pub donut: Donut,
    pub spin: Spin,
    pub danger: Option<Danger>,
    pub reverse: Reverse,
    pub crash: CrashWatch,
    pub crashes: u32,
    pub heli: bool,
    pub hits: HashMap<i64, f64>,
    /// The combo: its count and when its last trick was.
    pub combo: (u32, f64),
    pub moments: Vec<Moment>,
    pub events: u32,
    pub used: f64,
    pub done: bool,
    /// The player's judging weights (`weights`), none for the standard ones.
    pub weights: Option<[f64; 7]>,
}

/// A run of `round_seconds` (`createFreestyle`).
pub fn create_freestyle(round_seconds: f64) -> Freestyle {
    Freestyle {
        round_seconds,
        raw: Raw::default(),
        clock: 0.0,
        flow_time: 0.0,
        slow_for: 0.0,
        stalls: 0,
        stalled: false,
        jump: None,
        landed_at: f64::NEG_INFINITY,
        wheelie: None,
        donut: Donut::default(),
        spin: Spin::default(),
        danger: None,
        reverse: Reverse { pending: 0.0, since: f64::NEG_INFINITY, total: 0.0 },
        crash: CrashWatch::default(),
        crashes: 0,
        heli: false,
        hits: HashMap::new(),
        combo: (0, f64::NEG_INFINITY),
        moments: Vec::new(),
        events: 0,
        used: 0.0,
        done: false,
        weights: None,
    }
}

/// Announce a moment: kept for the HUD (the last few), counted for the combo when it is a trick (`moment`).
fn moment(g: &mut Freestyle, m: Moment, trick: bool) {
    g.moments.push(Moment { at: g.clock, ..m });
    if g.moments.len() > 8 {
        g.moments.remove(0);
    }
    g.events += 1;
    if trick {
        g.combo.0 = if g.clock - g.combo.1 <= J::COMBO_S { g.combo.0 + 1 } else { 1 };
        g.combo.1 = g.clock;
        if g.combo.0 == J::COMBO_MOMENT {
            g.raw.spectacular += 1.0;
            let count = g.combo.0;
            moment(g, Moment { kind: "combo", count: Some(count), ..Default::default() }, false);
        }
    }
}

fn kind(kind: &'static str) -> Moment {
    Moment { kind, ..Default::default() }
}

fn forgive_reverse(g: &mut Freestyle) {
    g.reverse.pending = 0.0;
}

fn sign(x: f64) -> f64 {
    if x > 0.0 {
        1.0
    } else if x < 0.0 {
        -1.0
    } else {
        0.0
    }
}

/// One step of `dt` seconds (`freestyleStep`).
pub fn freestyle_step(g: &mut Freestyle, dt: f64, t: &Sample) {
    if g.done {
        return;
    }
    g.clock += dt;
    let down = t.wheels.iter().filter(|w| **w).count();
    let airborne = down == 0;
    let fronts = t.wheels[0] as u32 + t.wheels[1] as u32;
    let rears = t.wheels[2] as u32 + t.wheels[3] as u32;

    // Crashes: upside down for a moment, or the helicopter called. The combo breaks and every trick in progress is lost.
    if t.heli && !g.heli {
        crashed(g);
    }
    g.heli = t.heli;
    if t.heli {
        g.jump = None;
        g.wheelie = None;
        g.danger = None;
        g.spin = Spin::default();
        return;
    }
    if t.up < J::CRASH_UP {
        g.crash.over += dt;
        g.crash.upright = 0.0;
        if g.crash.over >= J::CRASH_S && !g.crash.counted {
            g.crash.counted = true;
            crashed(g);
        }
    } else {
        g.crash.over = 0.0;
        if t.up > J::UPRIGHT_UP {
            g.crash.upright += dt;
            if g.crash.upright > 2.0 {
                g.crash.counted = false;
            }
        }
    }

    // Speed and momentum.
    if t.speed >= J::FLOW_FT_S || airborne {
        g.flow_time += dt;
    }
    if t.speed < J::STALL_FT_S && !airborne {
        g.slow_for += dt;
        if g.slow_for >= J::STALL_S && !g.stalled {
            g.stalled = true;
            g.stalls += 1;
        }
    } else {
        g.slow_for = 0.0;
        g.stalled = false;
    }

    // Aggression: objects met hard, each one again only after a while.
    if let Some((id, force)) = t.hit.filter(|h| h.1 >= J::HIT_FT_S) {
        let last = g.hits.get(&id).copied().unwrap_or(f64::NEG_INFINITY);
        if g.clock - last >= J::HIT_GAP_S {
            g.raw.aggression += force.min(J::HIT_MOST_FT_S) / 10.0;
            moment(g, Moment { force: Some(force), ..kind("hit") }, false);
            // Backing into an obstacle, or over it backwards, is a reason to reverse.
            if t.forward < 0.0 {
                forgive_reverse(g);
            }
        }
        g.hits.insert(id, g.clock);
    }

    // Jumps.
    if airborne {
        if g.jump.is_none() {
            g.jump = Some(Jump { start: g.clock, from: t.pos, peak: t.pos[1], vertical: 0.0 });
            // Reversing to gain room for a jump is fine.
            if g.clock - g.reverse.since <= J::REVERSE_GRACE_S || t.reverse {
                forgive_reverse(g);
            }
        }
        let j = g.jump.as_mut().expect("set");
        j.peak = j.peak.max(t.pos[1]);
        j.vertical = j.vertical.max(t.forward_y.abs());
    } else if let Some(j) = g.jump.take() {
        let time = g.clock - j.start;
        if time >= J::JUMP_MIN_S {
            let height = (j.peak - j.from[1]).max(0.0);
            let length = (t.pos[0] - j.from[0]).hypot(t.pos[2] - j.from[2]);
            let points = J::AIR_PER_S * time + J::AIR_PER_HEIGHT_FT * height + J::AIR_PER_LENGTH_FT * length + J::AIR_VERTICAL * (j.vertical - 0.5).max(0.0);
            g.raw.air += points;
            g.landed_at = g.clock;
            let huge = height >= J::HUGE_HEIGHT_FT || length >= J::HUGE_LENGTH_FT || time >= J::HUGE_AIR_S;
            moment(g, Moment { time: Some(time), height: Some(height), length: Some(length), points: Some(points), ..kind(if huge { "hugeAir" } else { "jump" }) }, true);
            if huge {
                g.raw.spectacular += 1.0;
            }
        }
    }

    // Wheelies, stoppies and moonwalks.
    let wheelie_now = fronts == 0 && rears > 0 && t.forward_y >= J::START_Y;
    let stoppie_now = rears == 0 && fronts > 0 && t.forward_y <= -J::START_Y;
    if wheelie_now || stoppie_now {
        let k = if wheelie_now { "wheelie" } else { "stoppie" };
        if g.wheelie.is_none_or(|w| w.kind != k) {
            end_wheelie(g);
            g.wheelie = Some(Wheelie { kind: k, start: g.clock, slap: k == "wheelie" && g.clock - g.landed_at <= J::SLAP_S, sky: 0.0, back: 0.0, peak: 0.0 });
        }
        let w = g.wheelie.as_mut().expect("set");
        w.peak = w.peak.max(t.forward_y.abs());
        if t.forward_y.abs() >= J::SKY_Y {
            w.sky += dt;
        }
        if t.forward <= -J::MOONWALK_FT_S {
            w.back += dt;
        }
    } else {
        end_wheelie(g);
    }

    // Donuts: a whole turn of yaw one way within `DONUT_WINDOW_S`, wheels down and moving, whatever the rate step by step.
    let r = t.rates[2];
    if down >= 2 && t.speed >= J::DONUT_FT_S {
        g.donut.idle = 0.0;
        // Turning the other way starts a new set.
        if g.donut.sign != 0.0 && r.abs() > J::DONUT_TURN_BACK && sign(r) != g.donut.sign {
            g.donut = Donut::default();
        }
        let e = &mut g.donut;
        if r.abs() > J::DONUT_TURN_BACK {
            e.sign = sign(r);
        }
        e.angle += r * dt;
        e.trail.push_back((g.clock, e.angle));
        while e.trail.front().is_some_and(|f| g.clock - f.0 > J::DONUT_WINDOW_S) {
            e.trail.pop_front();
        }
        let first = e.trail.front().map_or(e.angle, |f| f.1);
        if (e.angle - first).abs() >= FULL_TURN {
            e.turns += 1;
            e.trail.clear();
            e.trail.push_back((g.clock, e.angle));
            let turns = e.turns;
            // Circling on cannot fill the category on its own.
            if turns <= J::DONUT_MOST {
                g.raw.tricks += J::DONUT_POINTS;
                moment(g, Moment { turns: Some(turns), ..kind("donut") }, true);
            }
        }
    } else {
        g.donut.idle += dt;
        if g.donut.idle >= J::DONUT_GAP_S {
            g.donut = Donut::default();
        }
    }

    // Flips and barrel rolls: the turn about the pitch and roll axes while not on all four.
    if down < 4 {
        let s = &mut g.spin;
        s.all_down = 0.0;
        s.pitch += t.rates[1] * dt;
        s.roll += t.rates[0] * dt;
        // The way it turned names the flip (q < 0 is nose up: back). Not the way the nose went first: off a ramp lip the
        // nose always goes up first, front flip or back.
        if s.done.is_none() && s.pitch.abs() >= J::TURN_SHARE * FULL_TURN {
            s.done = Some((if s.pitch < 0.0 { "backFlip" } else { "frontFlip" }, g.clock));
        } else if s.done.is_none() && s.roll.abs() >= J::TURN_SHARE * FULL_TURN {
            s.done = Some(("roll", g.clock));
        }
    }
    if let Some((k, at)) = g.spin.done {
        let landed = down >= 3 && t.up >= J::LANDED_UP;
        if landed {
            g.raw.tricks += if k == "roll" { J::ROLL_POINTS } else { J::FLIP_POINTS };
            moment(g, kind(k), true);
            g.raw.spectacular += 1.0;
            g.spin = Spin::default();
        } else if g.clock - at > J::LAND_S && down >= 2 {
            g.raw.tricks += J::ATTEMPT_POINTS;
            moment(g, kind("flipAttempt"), true);
            g.spin = Spin::default();
        }
    } else if down == 4 {
        g.spin.all_down += dt;
        if g.spin.all_down >= 0.3 {
            g.spin = Spin { all_down: g.spin.all_down, ..Spin::default() };
        }
    }

    // Saves: past the danger line on two wheels or fewer, back on four and upright without crashing.
    if t.up < J::DANGER_UP && down <= 2 && t.up > J::CRASH_UP {
        let d = g.danger.get_or_insert(Danger { start: g.clock, least: t.up });
        d.least = d.least.min(t.up);
    } else if let Some(d) = g.danger {
        if t.up <= J::CRASH_UP || g.clock - d.start > J::SAVE_S {
            g.danger = None;
        } else if down == 4 && t.up >= J::UPRIGHT_UP {
            let big = d.least < J::BIG_SAVE_UP;
            g.raw.saves += if big { 1.5 } else { 1.0 };
            moment(g, kind(if big { "bigSave" } else { "save" }), true);
            if big {
                g.raw.spectacular += 1.0;
            }
            g.danger = None;
        }
    }

    // Reversing without purpose: counted once it is clear no jump or hit came of it.
    let backing = t.reverse && t.forward <= -J::REVERSE_FT_S && !g.wheelie.is_some_and(|w| w.back > 0.0);
    if backing {
        g.reverse.pending += dt;
        g.reverse.since = g.clock;
    } else if g.reverse.pending > 0.0 && g.clock - g.reverse.since > J::REVERSE_GRACE_S {
        g.reverse.total += g.reverse.pending;
        g.reverse.pending = 0.0;
    }
}

fn end_wheelie(g: &mut Freestyle) {
    let Some(w) = g.wheelie.take() else { return };
    let held = g.clock - w.start;
    // Too shallow at its steepest is no wheelie, however long.
    if w.peak < J::WHEELIE_Y {
        return;
    }
    if w.kind == "wheelie" && held >= J::WHEELIE_MIN_S {
        let moon = w.back >= held * 0.5;
        let sky = w.sky >= J::SKY_MIN_S;
        let mut points = J::WHEELIE_MOST.min(J::WHEELIE_POINTS + J::WHEELIE_PER_S * held);
        if moon {
            points *= J::MOONWALK_FACTOR;
        }
        if w.slap {
            points += J::SLAP_BONUS;
        }
        if sky {
            points += J::SKY_BONUS;
        }
        g.raw.tricks += points;
        let k = if moon {
            "moonwalk"
        } else if sky {
            "skyWheelie"
        } else if w.slap {
            "slapWheelie"
        } else {
            "wheelie"
        };
        moment(g, Moment { held: Some(held), ..kind(k) }, true);
    } else if w.kind == "stoppie" && held >= J::STOPPIE_MIN_S {
        g.raw.tricks += J::WHEELIE_MOST.min(J::STOPPIE_POINTS + J::STOPPIE_PER_S * held);
        moment(g, Moment { held: Some(held), ..kind("stoppie") }, true);
    }
}

fn crashed(g: &mut Freestyle) {
    g.crashes += 1;
    g.combo = (0, f64::NEG_INFINITY);
    g.wheelie = None;
    moment(g, kind("crash"), false);
}

/// The run is over after `used` seconds, the whole run when it ran out of time (`freestyleEnd`).
pub fn freestyle_end(g: &mut Freestyle, used: f64) {
    if g.done {
        return;
    }
    end_wheelie(g);
    g.reverse.total += g.reverse.pending;
    g.reverse.pending = 0.0;
    g.used = used.clamp(0.0, g.round_seconds.max(0.0));
    g.done = true;
}

/// A category's score as judged (`{ key, label, score, weight }`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CategoryScore {
    pub key: &'static str,
    pub label: &'static str,
    pub weight: f64,
    pub score: f64,
}

/// The score (`freestyleScore`): the total and each category's score in points out of 10, to one decimal, and the
/// deductions for reversing and crashes.
#[derive(Debug, Clone, PartialEq)]
pub struct Score {
    pub total: f64,
    pub categories: Vec<CategoryScore>,
    pub reverse: f64,
    pub crashes: f64,
}

fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

/// The score (`freestyleScore`); while the run is on, `used` is the time so far: the ceilings then follow the time
/// gone, so the live score reads fairly. `None` is the JS's default: the time used once done, else the clock.
pub fn freestyle_score(g: &Freestyle, used: Option<f64>) -> Score {
    let used = used.unwrap_or(if g.done { g.used } else { g.clock });
    let minutes = used.max(1.0) / 60.0;
    // Time used only counts at the end: while the run is on, it is on track.
    let time = if !g.done { 1.0 } else if g.round_seconds > 0.0 { (used / g.round_seconds).min(1.0) } else { 0.0 };
    let momentum = ((if used > 0.0 { g.flow_time / used } else { 0.0 }).clamp(0.0, 1.0) - g.stalls as f64 * J::STALL_COST).max(0.0);
    let categories: Vec<CategoryScore> = CATEGORIES
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let raw = match c.key {
                "aggression" => g.raw.aggression,
                "air" => g.raw.air,
                "tricks" => g.raw.tricks,
                "saves" => g.raw.saves,
                _ => g.raw.spectacular,
            };
            let s = match c.per_minute {
                None if c.key == "time" => time,
                None => momentum,
                Some(per) => (raw / (per * minutes)).min(1.0),
            };
            let weight = c.weight * g.weights.map_or(1.0, |w| w[i]);
            CategoryScore { key: c.key, label: c.label, weight, score: round1(s * weight) }
        })
        .collect();
    let reverse = round1(J::REVERSE_MOST.min(g.reverse.total * J::REVERSE_PER_S));
    let crashes = round1(J::CRASH_MOST.min(g.crashes as f64 * J::CRASH_COST));
    let sum: f64 = categories.iter().map(|c| c.score).sum();
    Score { total: round1((sum - reverse - crashes).clamp(0.0, 10.0)), categories, reverse, crashes }
}

/// The text of a moment for the HUD (`momentText`).
pub fn moment_text(t: &dyn Fn(&str, &[&str]) -> String, m: &Moment) -> Option<String> {
    if m.kind == "donut" && m.turns.unwrap_or(0) > 1 {
        return Some(t("Donuts x<<1>>!", &[&m.turns.unwrap_or(0).to_string()]));
    }
    if m.kind == "combo" {
        return Some(t("Combo x<<1>>!", &[&m.count.unwrap_or(0).to_string()]));
    }
    moment_name(m.kind).map(|n| t(n, &[]))
}

/// A category score as the view's JSON.
pub fn category_json(c: &CategoryScore) -> Value {
    json!({ "key": c.key, "label": c.label, "weight": c.weight, "score": c.score })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extensions::{extension_by_id, opponents_for, solo_extension};

    const DT: f64 = 1.0 / 60.0;
    const ALL: [bool; 4] = [true; 4];
    const NONE: [bool; 4] = [false; 4];

    fn tr(tag: &str, args: &[&str]) -> String {
        crate::strings::fill(tag, args)
    }

    /// A truck driving level at 40 ft/s: the base of every sample.
    fn sample() -> Sample {
        Sample { pos: [0.0; 3], up: 1.0, forward_y: 0.0, right_y: 0.0, speed: 40.0, forward: 40.0, rates: [0.0; 3], wheels: ALL, reverse: false, heli: false, hit: None }
    }

    fn run(g: &mut Freestyle, seconds: f64, make: impl Fn(f64) -> Sample) {
        let n = (seconds / DT).round() as usize;
        for i in 0..n {
            freestyle_step(g, DT, &make(i as f64 * DT));
        }
    }

    fn kinds(g: &Freestyle) -> Vec<&'static str> {
        g.moments.iter().map(|m| m.kind).collect()
    }

    fn last_trick(g: &Freestyle) -> Option<&'static str> {
        g.moments.iter().rev().find(|m| m.kind != "combo").map(|m| m.kind)
    }

    // tests/freestyle.test.mjs "freestyle: the manifest is a solo mode on any track, minutes long"
    #[test]
    fn the_manifest_is_a_solo_mode_on_any_track() {
        let e = extension_by_id("freestyle").unwrap();
        assert!(solo_extension(Some(e)));
        assert!(!solo_extension(extension_by_id("tag")));
        assert!(opponents_for(Some(e), &["A.TRK".into(), "B.TRK".into()]).is_empty());
        assert_eq!(opponents_for(extension_by_id("tag"), &["A.TRK".into()]), ["A.TRK"]);
        assert_eq!(e.length.unwrap().default, 2);
    }

    // "freestyle: the seven categories share the 10 points"
    #[test]
    fn the_seven_categories_share_the_ten_points() {
        assert_eq!(CATEGORIES.iter().map(|c| c.weight).sum::<f64>(), 10.0);
        assert_eq!(CATEGORIES.map(|c| c.key), ["time", "momentum", "aggression", "air", "tricks", "saves", "spectacular"]);
    }

    // "freestyle: a jump scores by airtime, height, length and verticality; a huge one is spectacular"
    #[test]
    fn a_jump_scores() {
        let mut g = create_freestyle(120.0);
        run(&mut g, 1.0, |time| Sample { wheels: NONE, pos: [0.0, 10.0 * (PI * time).sin(), 60.0 * time], ..sample() });
        freestyle_step(&mut g, DT, &Sample { pos: [0.0, 0.0, 60.0], ..sample() });
        assert_eq!(kinds(&g), ["jump"]);
        let j = &g.moments[0];
        let (time, height, length) = (j.time.unwrap(), j.height.unwrap(), j.length.unwrap());
        assert!(time >= 0.99 && height > 9.9 && length > 59.0, "{j:?}");
        assert!((g.raw.air - (J::AIR_PER_S * time + J::AIR_PER_HEIGHT_FT * height + J::AIR_PER_LENGTH_FT * length)).abs() < 1e-9);
        assert_eq!(g.raw.spectacular, 0.0);
        run(&mut g, 0.3, |_| Sample { wheels: NONE, ..sample() });
        freestyle_step(&mut g, DT, &sample());
        assert_eq!(g.moments.len(), 1);
        run(&mut g, 2.0, |time| Sample { wheels: NONE, pos: [0.0, 50.0 * (PI * time / 2.0).sin(), 0.0], ..sample() });
        freestyle_step(&mut g, DT, &sample());
        assert_eq!(g.moments.last().unwrap().kind, "hugeAir");
        assert_eq!(g.raw.spectacular, 1.0);
    }

    // "freestyle: a wheelie held long enough scores, a short one does not; a slap wheelie follows a landing"
    #[test]
    fn wheelies_and_slap_wheelies() {
        let mut g = create_freestyle(120.0);
        let up = [false, false, true, true];
        run(&mut g, 0.5, |_| Sample { wheels: up, forward_y: 0.5, ..sample() });
        freestyle_step(&mut g, DT, &sample());
        assert_eq!(g.raw.tricks, 0.0);
        run(&mut g, 1.5, |_| Sample { wheels: up, forward_y: 0.5, ..sample() });
        freestyle_step(&mut g, DT, &sample());
        assert_eq!(last_trick(&g), Some("wheelie"));
        assert!(g.raw.tricks > J::WHEELIE_POINTS);
        run(&mut g, 0.6, |_| Sample { wheels: NONE, ..sample() });
        run(&mut g, 1.2, |_| Sample { wheels: up, forward_y: 0.5, ..sample() });
        freestyle_step(&mut g, DT, &sample());
        assert_eq!(last_trick(&g), Some("slapWheelie"));
    }

    // "freestyle: a wheelie counts from 10 degrees up once it reaches 20, held three quarters of a second"
    #[test]
    fn a_wheelie_counts_from_ten_degrees() {
        let up = [false, false, true, true];
        let mut g = create_freestyle(120.0);
        run(&mut g, 0.8, |time| Sample { wheels: up, forward_y: if time < 0.4 { 0.2 } else { 0.5 }, ..sample() });
        freestyle_step(&mut g, DT, &sample());
        assert_eq!(last_trick(&g), Some("wheelie"));
        assert!(g.moments.last().unwrap().held.unwrap() >= J::WHEELIE_MIN_S);
        let mut shallow = create_freestyle(120.0);
        run(&mut shallow, 2.0, |_| Sample { wheels: up, forward_y: 0.3, ..sample() });
        freestyle_step(&mut shallow, DT, &sample());
        assert_eq!(shallow.raw.tricks, 0.0);
        let mut late = create_freestyle(120.0);
        run(&mut late, 0.6, |_| Sample { wheels: up, forward_y: 0.15, ..sample() });
        run(&mut late, 0.5, |_| Sample { wheels: up, forward_y: 0.5, ..sample() });
        freestyle_step(&mut late, DT, &sample());
        assert_eq!(late.raw.tricks, 0.0);
        let mut sky = create_freestyle(120.0);
        run(&mut sky, 0.5, |_| Sample { wheels: up, forward_y: 0.5, ..sample() });
        run(&mut sky, 0.35, |_| Sample { wheels: up, forward_y: 0.8, ..sample() });
        freestyle_step(&mut sky, DT, &sample());
        assert_eq!(last_trick(&sky), Some("skyWheelie"));
    }

    // "freestyle: a nose wheelie, a sky wheelie and a moonwalk"
    #[test]
    fn a_nose_wheelie_a_sky_wheelie_and_a_moonwalk() {
        let mut g = create_freestyle(120.0);
        run(&mut g, 1.0, |_| Sample { wheels: [true, true, false, false], forward_y: -0.5, ..sample() });
        freestyle_step(&mut g, DT, &sample());
        assert_eq!(last_trick(&g), Some("stoppie"));
        run(&mut g, 1.2, |_| Sample { wheels: [false, false, true, true], forward_y: 0.9, ..sample() });
        freestyle_step(&mut g, DT, &sample());
        assert_eq!(last_trick(&g), Some("skyWheelie"));
        run(&mut g, 1.2, |_| Sample { wheels: [false, false, true, true], forward_y: 0.5, forward: -8.0, reverse: true, ..sample() });
        freestyle_step(&mut g, DT, &sample());
        assert_eq!(last_trick(&g), Some("moonwalk"));
        freestyle_end(&mut g, 120.0);
        assert_eq!(freestyle_score(&g, None).reverse, 0.0);
    }

    // "freestyle: donuts count whole turns"
    #[test]
    fn donuts_count_whole_turns() {
        let mut g = create_freestyle(120.0);
        run(&mut g, 6.0, |_| Sample { speed: 15.0, rates: [0.0, 0.0, 2.5], ..sample() });
        assert_eq!(g.donut.turns, 2);
        assert_eq!(g.raw.tricks, 2.0 * J::DONUT_POINTS);
        assert_eq!(moment_text(&tr, g.moments.last().unwrap()).as_deref(), Some("Donuts x2!"));
        let mut slow = create_freestyle(120.0);
        run(&mut slow, 12.0, |_| Sample { speed: 15.0, rates: [0.0, 0.0, 1.0], ..sample() });
        assert_eq!(slow.raw.tricks, 0.0);
        let mut wobble = create_freestyle(120.0);
        run(&mut wobble, 4.3, |time| Sample { speed: 25.0, rates: [0.0, 0.0, 1.5 + 0.6 * (5.0 * time).sin()], ..sample() });
        assert_eq!(wobble.donut.turns, 1);
    }

    // "freestyle: a donut set scores at most five turns, and turning back starts a new one"
    #[test]
    fn a_donut_set_scores_at_most_five_turns() {
        let mut g = create_freestyle(120.0);
        run(&mut g, 20.0, |_| Sample { speed: 25.0, rates: [0.0, 0.0, -2.5], ..sample() });
        assert!(g.donut.turns >= 7);
        assert_eq!(g.raw.tricks, J::DONUT_MOST as f64 * J::DONUT_POINTS);
        let mut s = create_freestyle(120.0);
        run(&mut s, 1.5, |_| Sample { speed: 25.0, rates: [0.0, 0.0, 2.5], ..sample() });
        run(&mut s, 1.5, |_| Sample { speed: 25.0, rates: [0.0, 0.0, -2.5], ..sample() });
        assert_eq!(s.raw.tricks, 0.0);
        run(&mut g, 1.0, |_| Sample { speed: 0.0, rates: [0.0; 3], ..sample() });
        run(&mut g, 3.0, |_| Sample { speed: 25.0, rates: [0.0, 0.0, 2.5], ..sample() });
        assert_eq!(g.raw.tricks, (J::DONUT_MOST + 1) as f64 * J::DONUT_POINTS);
    }

    // "freestyle: Trick physics is on by default, under every physics model, and can be turned off"
    #[test]
    fn trick_physics_is_on_by_default() {
        let setting = crate::extension_settings::extension_by_id("freestyle").unwrap().settings.iter().find(|s| s.key == "trickPhysics").unwrap();
        assert_eq!(setting.default_value(), json!(true));
        let base = openphotex_sim::mtm2::sim_rules(Some("mtm2")).clone();
        let on = freestyle_rules(&json!({ "mode": "freestyle" }), base.clone());
        assert_eq!(on.air_pitch_control, Some(TRICK_AIR_PITCH_CONTROL));
        assert_eq!(on.air_rotation_damping, Some(TRICK_AIR_ROTATION_DAMPING));
        assert_eq!(on.ground_yaw_damping, Some(TRICK_GROUND_YAW_DAMPING));
        assert_eq!(on.water_drag_density, base.water_drag_density);
        assert_eq!(freestyle_rules(&json!({ "mode": "freestyle", "trickPhysics": false }), base.clone()), base);
        let mtm1 = openphotex_sim::mtm2::sim_rules(Some("mtm1")).clone();
        assert_eq!(freestyle_rules(&json!({ "mode": "freestyle" }), mtm1).air_pitch_control, Some(TRICK_AIR_PITCH_CONTROL));
        // The setup screen's setting goes to the simulation.
        let sim = |settings: Value| {
            let settings = settings.as_object().cloned().unwrap_or_default();
            crate::extensions::race_loader::prepare_extension_race(extension_by_id("freestyle"), &crate::extensions::race_loader::PrepareCtx { entrants: 1, length: 2, settings: &settings, picks: None }).unwrap().simulation
        };
        assert_eq!(sim(json!({}))["trickPhysics"], json!(true));
        assert_eq!(sim(json!({ "trickPhysics": false }))["trickPhysics"], json!(false));
    }

    // "freestyle: a back flip landed on the wheels scores and is spectacular; one landed on the roof is a crash"
    #[test]
    fn a_back_flip_landed_scores() {
        let mut g = create_freestyle(120.0);
        let w = 2.0 * PI / 1.2;
        run(&mut g, 1.2, |time| Sample { wheels: NONE, rates: [0.0, -w, 0.0], forward_y: (w * time).sin(), up: (w * time).cos(), ..sample() });
        freestyle_step(&mut g, DT, &sample());
        assert!(kinds(&g).contains(&"backFlip"), "{:?}", kinds(&g));
        assert_eq!(g.raw.tricks, J::FLIP_POINTS);
        assert!(g.raw.spectacular >= 1.0);
        let mut c = create_freestyle(120.0);
        run(&mut c, 1.2, |time| Sample { wheels: NONE, rates: [0.0, -w, 0.0], forward_y: (w * time).sin(), ..sample() });
        run(&mut c, 2.0, |_| Sample { wheels: NONE, up: -1.0, ..sample() });
        assert_eq!(c.crashes, 1);
        assert!(!kinds(&c).contains(&"backFlip"));
    }

    // "freestyle: a flip is named by the way it turned, not by where the nose went first"
    #[test]
    fn a_flip_is_named_by_the_way_it_turned() {
        let mut g = create_freestyle(120.0);
        let w = 2.0 * PI / 1.2;
        run(&mut g, 1.2, |time| Sample { wheels: NONE, rates: [0.0, w, 0.0], forward_y: (w * time + 0.6).cos() * 0.8 + 0.2, ..sample() });
        freestyle_step(&mut g, DT, &sample());
        assert_eq!(last_trick(&g), Some("frontFlip"));
    }

    // "freestyle: a save is getting back on four wheels from the edge without going over"
    #[test]
    fn a_save() {
        let mut g = create_freestyle(120.0);
        run(&mut g, 0.5, |_| Sample { wheels: [true, false, true, false], up: 0.25, right_y: 0.9, ..sample() });
        freestyle_step(&mut g, DT, &sample());
        assert_eq!(kinds(&g).last(), Some(&"save"));
        assert_eq!(g.raw.saves, 1.0);
        run(&mut g, 0.5, |_| Sample { wheels: [true, false, true, false], up: 0.1, right_y: 0.99, ..sample() });
        freestyle_step(&mut g, DT, &sample());
        assert_eq!(kinds(&g).last(), Some(&"bigSave"));
        assert_eq!(g.raw.saves, 2.5);
    }

    // "freestyle: hits score by speed, one object again only after a while"
    #[test]
    fn hits_score_by_speed() {
        let mut g = create_freestyle(120.0);
        freestyle_step(&mut g, DT, &Sample { hit: Some((7, 30.0)), ..sample() });
        freestyle_step(&mut g, DT, &Sample { hit: Some((7, 30.0)), ..sample() });
        assert_eq!(g.raw.aggression, 3.0);
        freestyle_step(&mut g, DT, &Sample { hit: Some((8, 5.0)), ..sample() });
        assert_eq!(g.raw.aggression, 3.0, "a touch is no hit");
        run(&mut g, J::HIT_GAP_S, |_| sample());
        freestyle_step(&mut g, DT, &Sample { hit: Some((7, 100.0)), ..sample() });
        assert_eq!(g.raw.aggression, 3.0 + J::HIT_MOST_FT_S / 10.0);
    }

    // "freestyle: reversing costs points, unless a jump follows"
    #[test]
    fn reversing_costs_points_unless_a_jump_follows() {
        let mut g = create_freestyle(120.0);
        run(&mut g, 4.0, |_| Sample { reverse: true, forward: -10.0, speed: 10.0, ..sample() });
        run(&mut g, 4.0, |_| sample());
        freestyle_end(&mut g, 120.0);
        assert_eq!(freestyle_score(&g, None).reverse, 0.2);
        let mut jumped = create_freestyle(120.0);
        run(&mut jumped, 4.0, |_| Sample { reverse: true, forward: -10.0, speed: 10.0, ..sample() });
        run(&mut jumped, 1.0, |_| sample());
        run(&mut jumped, 1.0, |_| Sample { wheels: NONE, ..sample() });
        run(&mut jumped, 3.0, |_| sample());
        freestyle_end(&mut jumped, 120.0);
        assert_eq!(freestyle_score(&jumped, None).reverse, 0.0);
    }

    // "freestyle: the helicopter is a crash, and the combo breaks"
    #[test]
    fn the_helicopter_is_a_crash() {
        let mut g = create_freestyle(120.0);
        freestyle_step(&mut g, DT, &Sample { heli: true, ..sample() });
        freestyle_step(&mut g, DT, &Sample { heli: true, ..sample() });
        assert_eq!(g.crashes, 1);
        freestyle_end(&mut g, 120.0);
        assert_eq!(freestyle_score(&g, None).crashes, J::CRASH_COST);
    }

    // "freestyle: the score is out of 10, using all the time counts, a stopped truck scores little"
    #[test]
    fn the_score_is_out_of_ten() {
        let mut cruise = create_freestyle(60.0);
        run(&mut cruise, 60.0, |_| sample());
        freestyle_end(&mut cruise, 60.0);
        assert_eq!(freestyle_score(&cruise, None).total, 2.5);
        let mut quit = create_freestyle(60.0);
        run(&mut quit, 30.0, |_| sample());
        freestyle_end(&mut quit, 30.0);
        assert_eq!(freestyle_score(&quit, None).categories.iter().find(|c| c.key == "time").unwrap().score, 0.5);
        let mut parked = create_freestyle(60.0);
        run(&mut parked, 60.0, |_| Sample { speed: 0.0, forward: 0.0, ..sample() });
        freestyle_end(&mut parked, 60.0);
        assert_eq!(freestyle_score(&parked, None).total, 1.0);
        let mut best = create_freestyle(60.0);
        best.raw = Raw { aggression: 99.0, air: 999.0, tricks: 999.0, saves: 9.0, spectacular: 9.0 };
        run(&mut best, 60.0, |_| sample());
        freestyle_end(&mut best, 60.0);
        assert_eq!(freestyle_score(&best, None).total, 10.0);
    }

    // "Freestyle options: trick strengths held to their range, every physics model, judging weights"
    #[test]
    fn trick_strengths_held_to_their_range_and_judging_weights() {
        let base = openphotex_sim::mtm2::sim_rules(Some("mtm2")).clone();
        assert_eq!(freestyle_rules(&json!({}), base.clone()).air_pitch_control, Some(TRICK_AIR_PITCH_CONTROL));
        assert_eq!(freestyle_rules(&json!({ "airPitchControl": 50 }), base.clone()).air_pitch_control, Some(10.0));
        assert_eq!(freestyle_rules(&json!({}), base.clone()).ground_yaw_damping, Some(0.5));
        let w = judging_weights(&json!({ "weight_air": 2, "weight_saves": -1 }));
        assert_eq!(w[3], 2.0);
        assert_eq!(w[5], 0.0);
        assert_eq!(w[0], 1.0);
    }
}
