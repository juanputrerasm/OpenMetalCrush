//! Tag, ported from OpenMTM2 `src/game/extensions/tag.js` (docs/EXTENSIONS.md): one truck is It and hands that on by
//! touching another, on any track in any weather, for a set number of minutes. An addition, not in the game.
//!
//! It is picked at random and held where it stands for 5 s after the countdown; a truck made It is not held, and may
//! not tag back the truck that tagged it for 10 s. Each truck starts with the same points; once the start hold is
//! over, each whole second a free truck inside the proximity zone round It gains points (by default 1 alongside It up
//! to 5 at the zone's edge, 400 ft), and nothing farther off, while It loses 1. A tag moves points from the truck
//! tagged to the one that tagged it, more when the victim is higher in the standings. Places go by points.
//!
//! Computer trucks do not drive the course. It chases a truck it may tag, going around a solid object and up a slope,
//! and taking a ramp that faces its quarry. The others shadow It, keeping inside the zone where its points are best
//! (`tag_shadow_band`), and break away (a run, or the far side of an object) when It comes within 45 ft.
//!
//! Options can switch to Monster Truck Madness 64's rules instead (`tag64_step`): no touches, It passes to the
//! nearest truck within 25 ft for a 50 point bonus, free trucks score more the closer they stay.

#![allow(clippy::neg_cmp_op_on_partial_ord)]

use super::net_wire::{by_vehicle, from_vehicles, local_index, vehicle_index};
use serde_json::{json, Map, Value};

pub const DEFAULT_TAG_MINUTES: u32 = 5;
pub const IT_START_HOLD_S: f64 = 5.0;
/// No tag-backs: the truck that made It is safe from it this long.
pub const TAG_BACK_S: f64 = 10.0;
/// The arrow's colour over the It truck.
pub const IT_COLOUR: &str = "#ffa21f";
/// The It arrow's outline in its own plane, feet, tip first: the tip the lowest point, wound counter-clockwise seen
/// from the marker's +Z, the side turned toward the camera.
pub const IT_ARROW: [[f64; 2]; 7] = [[0.0, -3.4], [2.35, -0.35], [0.85, -0.35], [0.85, 3.05], [-0.85, 3.05], [-0.85, -0.35], [-2.35, -0.35]];
/// A chaser aims ahead of its quarry by the distance over this speed, at most `LEAD_MAX_S`.
const LEAD_SPEED_FT: f64 = 80.0;
const LEAD_MAX_S: f64 = 1.5;
/// Each truck starts here; tags move points between trucks.
pub const TAG_START_POINTS: f64 = 100.0;
/// Points moved on a tag: at least this much, up to `TAG_TRANSFER_MAX` for the leader.
pub const TAG_TRANSFER_MIN: f64 = 8.0;
pub const TAG_TRANSFER_MAX: f64 = 28.0;
/// It treats a leader as this many feet closer when picking a quarry.
pub const CHASE_RANK_FT: f64 = 55.0;
pub const TAG_IT_DRAIN_PS: f64 = 1.0;
pub const TAG_ZONE_FT: f64 = 400.0;
pub const TAG_NEAR_PS: f64 = 1.0;
pub const TAG_FAR_PS: f64 = 5.0;
/// The two rule sets Options offers: OpenMTM2's own and Monster Truck Madness 64's.
pub const TAG_OPENMTM2: &str = "openmtm2";
pub const TAG_MTM64: &str = "mtm64";
/// Monster Truck Madness 64's Tag (from mtm64conversion/docs/MINIGAME_RULES.md).
pub const TAG64_CATCH_FT: f64 = 25.0;
pub const TAG64_BONUS: f64 = 50.0;
pub const TAG64_COOLDOWN_S: f64 = 3.0;
pub const TAG64_NEAR_FT: f64 = 100.0;
pub const TAG64_NEAR_MAX_PS: f64 = 10.0;
pub const TAG64_FAR_PS: f64 = 1.0;
pub const TAG64_EDGE_FT: f64 = 32.0;
pub const TAG64_ROUND_S: f64 = 300.0;
/// A computer shadow keeps this band from It under MTM64's rules, and breaks away nearer than `TAG64_BREAK_FT`.
pub const TAG64_SHADOW_FT: [f64; 2] = [35.0, 70.0];
pub const TAG64_BREAK_FT: f64 = 32.0;
/// A shadowing computer truck keeps this far from It with the default zone, and breaks away nearer than `BREAK_FT`.
pub const SHADOW_MIN_FT: f64 = 240.0;
pub const SHADOW_MAX_FT: f64 = 368.0;
pub const BREAK_FT: f64 = 45.0;
/// With the proximity points off, the shadow keeps clear of It in this band, feet.
pub const SHADOW_OFF_FT: [f64; 2] = [150.0, 300.0];
/// A shy truck (Cops & Robbers' robber) runs once the chaser is this near, and hides otherwise.
pub const SHY_PRESS_FT: f64 = 220.0;
const FLEE_FT: f64 = 150.0;
pub const HOME_FT: f64 = 500.0;
const WANDER_RATE: f64 = 0.8;
const WANDER_MAX: f64 = 0.8;
/// How far a truck roams from the start when the course covers no ground, and how far past a real course.
pub const ROAM_FT: f64 = 1400.0;
pub const ROAM_MARGIN_FT: f64 = 700.0;
/// A new aim lasts about this long, and is dropped once the truck arrives.
pub const AIM_MIN_S: f64 = 4.0;
pub const AIM_MAX_S: f64 = 8.0;
pub const ARRIVE_FT: f64 = 48.0;
/// When It comes within `BREAK_FT`, this share of the computer trucks look for cover. The rest run.
pub const PRESSED_COVER_SHARE: f64 = 0.55;
/// A box counts as cover once it reaches this far and stands this tall, feet.
pub const COVER_REACH_FT: f64 = 8.0;
pub const COVER_TALL_FT: f64 = 8.0;
/// How far past a cover a truck aims when it hides, and how far wide of one it aims when it goes round.
pub const HIDE_STANDOFF_FT: f64 = 36.0;
pub const FLANK_FT: f64 = 40.0;
/// A ramp is worth taking when it is at least this big and the quarry is still this far off.
pub const RAMP_MIN_HEIGHT: f64 = 6.0;
pub const RAMP_MIN_LENGTH: f64 = 16.0;
pub const RAMP_CHASE_FT: f64 = 140.0;
pub const RAMP_REACH_FT: f64 = 300.0;
/// Half a truck's width, the room kept round a movable object, feet.
pub const TRUCK_HALF_WIDTH_FT: f64 = 5.0;
/// The steepest rise a truck is sent up, feet per foot, judged every `PROBE_STEP_FT` along the way.
pub const CLIMB_GRADE: f64 = 0.6;
pub const PROBE_STEP_FT: f64 = 14.0;
/// How far ahead the way is looked over, and the turns either side tried when it is too steep or wet, radians.
pub const PROBE_FT: f64 = 140.0;
pub const DETOUR_TURNS: [f64; 8] = [0.35, -0.35, 0.7, -0.7, 1.05, -1.05, 1.4, -1.4];
const MAP_MARGIN: f64 = 96.0;
/// An MTM2 level's size, feet: 256 terrain cells of 32 ft.
pub const DEFAULT_LEVEL_EDGE_FT: f64 = 256.0 * 32.0;

/// Tag's scoring from its Options (`tagScoring`): the rules, the zone on or off, its size, its points and It's drain.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TagScoring {
    pub rules: &'static str,
    pub proximity: bool,
    pub zone_ft: f64,
    pub near_points: f64,
    pub far_points: f64,
    pub it_drain: f64,
}

/// `TAG_SCORING`.
pub const TAG_SCORING: TagScoring = TagScoring { rules: TAG_OPENMTM2, proximity: true, zone_ft: TAG_ZONE_FT, near_points: TAG_NEAR_PS, far_points: TAG_FAR_PS, it_drain: TAG_IT_DRAIN_PS };

impl TagScoring {
    pub fn to_value(&self) -> Value {
        json!({ "rules": self.rules, "proximity": self.proximity, "zoneFt": self.zone_ft, "nearPoints": self.near_points, "farPoints": self.far_points, "itDrain": self.it_drain })
    }
}

/// Tag's scoring from its Options, each value held to its range; missing ones take the defaults (`tagScoring`).
pub fn tag_scoring(settings: Option<&Value>) -> TagScoring {
    let get = |k: &str| settings.and_then(|s| s.get(k));
    // `Number(v)`: a number, a numeric string, a boolean; else NaN, the default.
    let num = |k: &str, min: f64, max: f64, d: f64| {
        let v = match get(k) {
            Some(Value::Number(n)) => n.as_f64(),
            Some(Value::String(s)) => {
                let t = s.trim();
                if t.is_empty() {
                    Some(0.0)
                } else {
                    t.parse::<f64>().ok()
                }
            }
            Some(Value::Bool(b)) => Some(if *b { 1.0 } else { 0.0 }),
            Some(Value::Null) => Some(0.0),
            _ => None,
        };
        v.filter(|x| x.is_finite()).map_or(d, |x| x.clamp(min, max))
    };
    let truthy = |v: &Value| match v {
        Value::Bool(b) => *b,
        Value::Null => false,
        Value::Number(n) => n.as_f64().is_some_and(|x| x != 0.0 && !x.is_nan()),
        Value::String(s) => !s.is_empty(),
        _ => true,
    };
    TagScoring {
        rules: if get("rules").and_then(Value::as_str) == Some(TAG_MTM64) { TAG_MTM64 } else { TAG_OPENMTM2 },
        proximity: get("proximity").map_or(TAG_SCORING.proximity, truthy),
        zone_ft: num("zoneFt", 50.0, 2000.0, TAG_SCORING.zone_ft),
        near_points: num("nearPoints", 0.0, 20.0, TAG_SCORING.near_points),
        far_points: num("farPoints", 0.0, 20.0, TAG_SCORING.far_points),
        it_drain: num("itDrain", 0.0, 20.0, TAG_SCORING.it_drain),
    }
}

/// `tag_scoring` of a settings map.
pub fn tag_scoring_of(settings: &Map<String, Value>) -> TagScoring {
    tag_scoring(Some(&Value::Object(settings.clone())))
}

fn js_round(x: f64) -> f64 {
    (x + 0.5).floor()
}

/// The distances a shadowing computer truck keeps from It, feet: where the zone pays best (`tagShadowBand`).
pub fn tag_shadow_band(s: &TagScoring) -> [f64; 2] {
    if s.rules == TAG_MTM64 {
        return TAG64_SHADOW_FT;
    }
    if !s.proximity {
        return SHADOW_OFF_FT;
    }
    let z = s.zone_ft;
    if s.far_points >= s.near_points {
        [js_round(z * 0.6), js_round(z * 0.92)]
    } else {
        [js_round(z * 0.4), js_round(z * 0.87)]
    }
}

/// The last tag: from It to the truck tagged and the points moved; `out` under MTM64's rules for a truck out of bounds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TagEvent {
    pub kind: &'static str,
    pub from: i64,
    pub to: i64,
    pub points: f64,
}

impl TagEvent {
    pub fn to_value(self) -> Value {
        json!({ "kind": self.kind, "from": self.from, "to": self.to, "points": self.points })
    }
    pub fn from_value(v: &Value) -> Option<TagEvent> {
        let n = |k: &str, d: f64| v.get(k).and_then(Value::as_f64).unwrap_or(d);
        let kind = match v.get("kind").and_then(Value::as_str) {
            Some("out") => "out",
            _ => "tag",
        };
        v.is_object().then(|| TagEvent { kind, from: n("from", -1.0) as i64, to: n("to", -1.0) as i64, points: n("points", 0.0) })
    }
}

/// A game of Tag (`createTag`).
#[derive(Debug, Clone, PartialEq)]
pub struct Tag {
    pub scoring: TagScoring,
    pub it: usize,
    pub it_time: Vec<f64>,
    pub points: Vec<f64>,
    /// Whole-second accumulator for per-second scoring once the opening hold has ended.
    pub second: f64,
    /// It is held until this time (seconds since the countdown ended); MTM64's rules hold nobody.
    pub hold_until: f64,
    /// The truck It may not tag back (-1 none), and until when.
    pub safe: i64,
    pub safe_until: f64,
    /// MTM64's rules: It cannot be passed on until this time.
    pub pass_until: f64,
    pub event: Option<TagEvent>,
    pub events: u32,
}

/// A game among `count` trucks, It picked by `random`, scored by `scoring` (`createTag`).
pub fn create_tag(count: usize, random: &mut dyn FnMut() -> f64, scoring: TagScoring) -> Tag {
    let mtm64 = scoring.rules == TAG_MTM64;
    let it = ((random() * count as f64).floor() as usize).min(count.saturating_sub(1));
    Tag {
        scoring,
        it,
        it_time: vec![0.0; count],
        points: vec![if mtm64 { 0.0 } else { TAG_START_POINTS }; count],
        second: 0.0,
        hold_until: if mtm64 { 0.0 } else { IT_START_HOLD_S },
        safe: -1,
        safe_until: 0.0,
        pass_until: 0.0,
        event: None,
        events: 0,
    }
}

/// Points drained from It over `seconds` whole seconds (`tagItDrain`).
pub fn tag_it_drain(seconds: f64, s: &TagScoring) -> f64 {
    s.it_drain * seconds
}

/// Points per whole second for a free truck `distance` feet from It (`tagZoneRate`).
pub fn tag_zone_rate(distance: f64, s: &TagScoring) -> f64 {
    if !s.proximity || !(distance < s.zone_ft) {
        return 0.0;
    }
    let k = distance.max(0.0) / s.zone_ft;
    js_round(s.near_points + (s.far_points - s.near_points) * k)
}

/// Truck `i`'s distance from It on the ground, feet; infinity without the positions (`itDistance`).
pub fn it_distance(tag: &Tag, positions: Option<&[[f64; 3]]>, i: usize) -> f64 {
    match positions.and_then(|p| Some((p.get(i)?, p.get(tag.it)?))) {
        Some((p, q)) => (p[0] - q[0]).hypot(p[2] - q[2]),
        None => f64::INFINITY,
    }
}

/// One step once the countdown has ended (`tagStep`): `clock` the seconds since, `touches` the pairs of trucks whose
/// hulls met in the step before. Returns the tag, if any.
pub fn tag_step(tag: &mut Tag, clock: f64, dt: f64, touches: &[(usize, usize)], positions: Option<&[[f64; 3]]>, edge_ft: f64) -> Option<TagEvent> {
    if tag.scoring.rules == TAG_MTM64 {
        return tag64_step(tag, clock, dt, positions, edge_ft);
    }
    tag.it_time[tag.it] += dt;
    if clock < tag.hold_until {
        return None;
    }
    tag.second += dt;
    let ticks = (tag.second + 1e-9).floor();
    if ticks > 0.0 {
        tag.second = (tag.second - ticks).max(0.0);
        let scoring = tag.scoring;
        let drain = tag_it_drain(ticks, &scoring);
        for i in 0..tag.points.len() {
            tag.points[i] = if i == tag.it { (tag.points[i] - drain).max(0.0) } else { tag.points[i] + tag_zone_rate(it_distance(tag, positions, i), &scoring) * ticks };
        }
    }
    for &(a, b) in touches {
        let other = if a == tag.it {
            b
        } else if b == tag.it {
            a
        } else {
            continue;
        };
        if other == tag.it || tag_safe(tag, other, clock) {
            continue;
        }
        let n = tag.points.len();
        let victim_place = tag_ranks(tag)[other];
        let moved = tag.points[other].min(tag_transfer(n, victim_place));
        tag.points[other] -= moved;
        tag.points[tag.it] += moved;
        let event = TagEvent { kind: "tag", from: tag.it as i64, to: other as i64, points: js_round(moved) };
        tag.event = Some(event);
        tag.events += 1;
        tag.safe = tag.it as i64;
        tag.safe_until = clock + TAG_BACK_S;
        tag.it = other;
        return Some(event);
    }
    None
}

/// MTM64's points a second for a free truck `distance` feet from It (`tag64Rate`).
pub fn tag64_rate(distance: f64) -> f64 {
    if !(distance < TAG64_NEAR_FT) {
        return TAG64_FAR_PS;
    }
    let d = distance.max(0.0);
    TAG64_NEAR_MAX_PS * (1.0 - (d * d) / (TAG64_NEAR_FT * TAG64_NEAR_FT))
}

/// Whether a point is out of an MTM64 Tag arena: within `TAG64_EDGE_FT` of the level's edge (`tag64Outside`).
pub fn tag64_outside(pos: &[f64; 3], edge_ft: f64) -> bool {
    pos[0] < TAG64_EDGE_FT || pos[2] < TAG64_EDGE_FT || pos[0] > edge_ft - TAG64_EDGE_FT || pos[2] > edge_ft - TAG64_EDGE_FT
}

/// One step of MTM64's Tag (`tag64Step`).
pub fn tag64_step(tag: &mut Tag, clock: f64, dt: f64, positions: Option<&[[f64; 3]]>, edge_ft: f64) -> Option<TagEvent> {
    tag.it_time[tag.it] += dt;
    let n = tag.points.len();
    for i in 0..n {
        if i != tag.it {
            tag.points[i] += tag64_rate(it_distance(tag, positions, i)) * dt;
        }
    }
    let positions_list = positions?;
    if clock < tag.pass_until {
        return None;
    }
    let (mut to, mut best) = (None, f64::INFINITY);
    for i in 0..n {
        if i == tag.it {
            continue;
        }
        let d = it_distance(tag, positions, i);
        if d < TAG64_CATCH_FT && d < best {
            best = d;
            to = Some(i);
        }
    }
    let event = match to {
        Some(to) => {
            tag.points[tag.it] += TAG64_BONUS;
            TagEvent { kind: "tag", from: tag.it as i64, to: to as i64, points: TAG64_BONUS }
        }
        None => {
            let to = positions_list.iter().enumerate().position(|(i, p)| i != tag.it && tag64_outside(p, edge_ft))?;
            TagEvent { kind: "out", from: tag.it as i64, to: to as i64, points: 0.0 }
        }
    };
    tag.event = Some(event);
    tag.events += 1;
    tag.it = event.to as usize;
    tag.pass_until = clock + TAG64_COOLDOWN_S;
    Some(event)
}

/// Whether truck `i` is held at `clock`: It, while its hold lasts (`tagHeld`).
pub fn tag_held(tag: &Tag, i: usize, clock: f64) -> bool {
    i == tag.it && clock < tag.hold_until
}

/// Whether It may not tag truck `i` at `clock` (`tagSafe`).
pub fn tag_safe(tag: &Tag, i: usize, clock: f64) -> bool {
    i as i64 == tag.safe && clock < tag.safe_until
}

/// Points moved when It tags the truck in `place` (1 the leader) among `count` trucks (`tagTransfer`).
pub fn tag_transfer(count: usize, place: u32) -> f64 {
    if count <= 1 {
        return TAG_TRANSFER_MAX;
    }
    let t = (count as f64 - place as f64) / (count as f64 - 1.0);
    js_round(TAG_TRANSFER_MIN + (TAG_TRANSFER_MAX - TAG_TRANSFER_MIN) * t)
}

/// Each truck's shared place by points: 1 plus the count of trucks with strictly more (`tagRanks`).
pub fn tag_ranks(tag: &Tag) -> Vec<u32> {
    tag.points.iter().map(|&p| 1 + tag.points.iter().filter(|&&o| o > p).count() as u32).collect()
}

/// Each truck's place: the most points first, ties by entry order (`tagPlaces`; Cops & Robbers' `cnrPlaces`).
pub fn points_places(points: &[f64]) -> Vec<u32> {
    let mut order: Vec<usize> = (0..points.len()).collect();
    order.sort_by(|&i, &j| points[j].partial_cmp(&points[i]).unwrap_or(std::cmp::Ordering::Equal).then(i.cmp(&j)));
    let mut places = vec![0; points.len()];
    for (k, &i) in order.iter().enumerate() {
        places[i] = k as u32 + 1;
    }
    places
}

/// `tagPlaces`.
pub fn tag_places(tag: &Tag) -> Vec<u32> {
    points_places(&tag.points)
}

/// A truck It may chase: where it is, its velocity, and its place (0: none).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Quarry {
    pub pos: [f64; 3],
    pub vel: [f64; 3],
    pub place: u32,
}

/// Where It at `pos` drives: at one of `quarry`, nearer first but a leader counting closer, ahead of it by the
/// distance over 80 ft/s, at most 1.5 s (`chasePoint`).
pub fn chase_point(pos: &[f64; 3], quarry: &[Option<Quarry>]) -> Option<[f64; 3]> {
    let (mut best, mut best_cost, mut best_d) = (None, f64::INFINITY, 0.0);
    for q in quarry.iter().flatten() {
        let d = (q.pos[0] - pos[0]).hypot(q.pos[2] - pos[2]);
        let bias = if q.place > 0 { CHASE_RANK_FT / q.place as f64 } else { 0.0 };
        let cost = d - bias;
        if cost < best_cost {
            best_cost = cost;
            best_d = d;
            best = Some(q);
        }
    }
    let best = best?;
    let lead = LEAD_MAX_S.min(best_d / LEAD_SPEED_FT);
    Some([best.pos[0] + best.vel[0] * lead, best.pos[1], best.pos[2] + best.vel[2] * lead])
}

/// A slow wander for a fleeing truck's way, radians (`wander`).
pub fn wander(angle: f64, dt: f64, random: &mut dyn FnMut() -> f64) -> f64 {
    (angle + (random() - 0.5) * WANDER_RATE * dt * 2.0).clamp(-WANDER_MAX, WANDER_MAX)
}

/// Where a truck at `pos` runs from It at `it_pos`, its way turned by `angle`, kept within `HOME_FT` of `home`
/// (`fleePoint`).
pub fn flee_point(pos: &[f64; 3], it_pos: &[f64; 3], angle: f64, home: Option<[f64; 2]>) -> [f64; 3] {
    let (mut dx, mut dz) = (pos[0] - it_pos[0], pos[2] - it_pos[2]);
    let d = match dx.hypot(dz) {
        d if d != 0.0 => d,
        _ => 1.0,
    };
    dx /= d;
    dz /= d;
    let (c, s) = (angle.cos(), angle.sin());
    let (mut x, mut z) = (pos[0] + (dx * c - dz * s) * FLEE_FT, pos[2] + (dx * s + dz * c) * FLEE_FT);
    if let Some(home) = home {
        let (hx, hz) = (x - home[0], z - home[1]);
        let far = hx.hypot(hz);
        if far > HOME_FT {
            x = home[0] + (hx * HOME_FT) / far;
            z = home[1] + (hz * HOME_FT) / far;
        }
    }
    [x, pos[1], z]
}

/// A driver's kind of aim.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AimKind {
    Wander,
    Shadow,
    Cover,
    Flee,
    Chase,
    Ramp,
}

/// A driver's memory: the point it is making for, until when, which kind of aim it is (`createTagDriver`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TagDriver {
    pub point: Option<[f64; 3]>,
    pub until: f64,
    pub kind: AimKind,
    pub was_pressed: bool,
    pub angle: f64,
    pub shadow: Option<f64>,
}

pub fn create_tag_driver() -> TagDriver {
    TagDriver { point: None, until: 0.0, kind: AimKind::Wander, was_pressed: false, angle: 0.0, shadow: None }
}

/// Something to hide behind or drive round: where, how far it reaches and how tall it is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cover {
    pub pos: [f64; 3],
    pub reach: f64,
    pub tall: f64,
}

/// A cover from a level box (its position, half sizes and type) or a wall measured (`coverOf`): none when too small
/// to hide a truck, or a kind that never stops one (checkpoint, goal, billboard).
pub fn cover_of_box(pos: [f64; 3], half: [f64; 3], box_type: i32) -> Option<Cover> {
    if matches!(box_type, 6..=8) {
        return None;
    }
    cover_of(pos, half[0].hypot(half[2]), half[1] * 2.0)
}

/// `coverOf` of a wall already measured (`{ pos, reach, tall }`).
pub fn cover_of(pos: [f64; 3], reach: f64, tall: f64) -> Option<Cover> {
    if reach < COVER_REACH_FT || tall < COVER_TALL_FT {
        return None;
    }
    Some(Cover { pos, reach, tall })
}

/// A movable object as something to drive round, its reach grown by half a truck's width (`movableOf`).
pub fn movable_of(pos: [f64; 3], half: [f64; 3], mass: f64, box_type: i32) -> Option<Cover> {
    if !(mass > 0.0) || matches!(box_type, 6..=8) {
        return None;
    }
    let reach = half[0].hypot(half[2]);
    if reach < 1.0 {
        return None;
    }
    Some(Cover { pos, reach: reach + TRUCK_HALF_WIDTH_FT, tall: half[1] * 2.0 })
}

/// The rectangle trucks roam, game feet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub min_x: f64,
    pub max_x: f64,
    pub min_z: f64,
    pub max_z: f64,
}

/// The rectangle trucks roam (`roamRect`): a course that covers ground grown by `ROAM_MARGIN_FT`, else `ROAM_FT`
/// round `home`; on the map either way.
pub fn roam_rect(points: &[[f64; 2]], home: [f64; 2], world_ft: f64) -> Rect {
    let (mut min_x, mut max_x, mut min_z, mut max_z, mut n) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY, 0);
    let mut take = |x: f64, z: f64| {
        if !x.is_finite() || !z.is_finite() {
            return;
        }
        n += 1;
        min_x = min_x.min(x);
        max_x = max_x.max(x);
        min_z = min_z.min(z);
        max_z = max_z.max(z);
    };
    take(home[0], home[1]);
    for p in points {
        take(p[0], p[1]);
    }
    let wide = n > 1 && (max_x - min_x > 160.0 || max_z - min_z > 160.0);
    let margin = if wide { ROAM_MARGIN_FT } else { ROAM_FT };
    if !wide {
        (min_x, max_x, min_z, max_z) = (home[0], home[0], home[1], home[1]);
    }
    clamp_rect(Rect { min_x: min_x - margin, max_x: max_x + margin, min_z: min_z - margin, max_z: max_z + margin }, world_ft)
}

fn clamp_rect(r: Rect, world_ft: f64) -> Rect {
    let limit = world_ft - MAP_MARGIN;
    let fit = |a: f64, b: f64| {
        let mut min = MAP_MARGIN.max(a.min(b));
        let mut max = limit.min(a.max(b));
        if max - min < 200.0 {
            let mid = (min + max) / 2.0;
            min = MAP_MARGIN.max(mid - 100.0);
            max = limit.min(min + 200.0);
            min = max - 200.0;
        }
        (min, max)
    };
    let (min_x, max_x) = fit(r.min_x, r.max_x);
    let (min_z, max_z) = fit(r.min_z, r.max_z);
    Rect { min_x, max_x, min_z, max_z }
}

/// A point kept inside `rect` (`clampToRect`).
pub fn clamp_to_rect(p: [f64; 3], r: &Rect) -> [f64; 3] {
    [r.min_x.max(r.max_x.min(p[0])), p[1], r.min_z.max(r.max_z.min(p[2]))]
}

/// A random point inside `rect` (`wanderPoint`).
pub fn wander_point(r: &Rect, random: &mut dyn FnMut() -> f64) -> [f64; 3] {
    let x = r.min_x + random() * (r.max_x - r.min_x);
    let z = r.min_z + random() * (r.max_z - r.min_z);
    [x, 0.0, z]
}

/// Where `x, z` falls on the segment from A to B: `t` along it, and the distance off it.
fn along(ax: f64, az: f64, bx: f64, bz: f64, x: f64, z: f64) -> (f64, f64) {
    let (dx, dz) = (bx - ax, bz - az);
    let len2 = dx * dx + dz * dz;
    if len2 < 1.0 {
        return (0.0, (x - ax).hypot(z - az));
    }
    let t = ((x - ax) * dx + (z - az) * dz) / len2;
    let u = t.clamp(0.0, 1.0);
    (t, (x - (ax + dx * u)).hypot(z - (az + dz * u)))
}

/// The tallest cover standing on the way from `from` to `to`, on the span, not at either end (`coverBetween`).
pub fn cover_between<'a>(covers: &'a [Cover], from: &[f64; 3], to: &[f64; 3]) -> Option<&'a Cover> {
    let (mut best, mut best_tall) = (None, -1.0);
    for c in covers {
        let (t, dist) = along(from[0], from[2], to[0], to[2], c.pos[0], c.pos[2]);
        if t < 0.08 || t > 0.96 || dist > c.reach {
            continue;
        }
        if c.tall > best_tall {
            best = Some(c);
            best_tall = c.tall;
        }
    }
    best
}

/// A point just past `cover`, on the side away from It (`hideBehind`).
pub fn hide_behind(cover: &Cover, it_pos: &[f64; 3]) -> [f64; 3] {
    let (mut dx, mut dz) = (cover.pos[0] - it_pos[0], cover.pos[2] - it_pos[2]);
    let d = match dx.hypot(dz) {
        d if d != 0.0 => d,
        _ => 1.0,
    };
    dx /= d;
    dz /= d;
    let dist = cover.reach + HIDE_STANDOFF_FT;
    [cover.pos[0] + dx * dist, it_pos[1], cover.pos[2] + dz * dist]
}

/// The side of `cover` nearer `from`, wide of it, on the way to `to` (`flankPoint`).
pub fn flank_point(from: &[f64; 3], to: &[f64; 3], cover: &Cover) -> [f64; 3] {
    let (dx, dz) = (to[0] - from[0], to[2] - from[2]);
    let len = match dx.hypot(dz) {
        l if l != 0.0 => l,
        _ => 1.0,
    };
    let (px, pz) = (-dz / len, dx / len);
    let off = cover.reach + FLANK_FT;
    let y = to[1];
    let a = [cover.pos[0] + px * off, y, cover.pos[2] + pz * off];
    let b = [cover.pos[0] - px * off, y, cover.pos[2] - pz * off];
    if (a[0] - from[0]).hypot(a[2] - from[2]) <= (b[0] - from[0]).hypot(b[2] - from[2]) {
        a
    } else {
        b
    }
}

/// How good a hiding spot `point` is from It at `it_pos` (`hideScore`): high ground, a ridge between and a cover on the
/// line add; water, a cliff down from `from`, and a point on top of It take away.
pub fn hide_score(point: &[f64; 3], it_pos: &[f64; 3], height_at: &dyn Fn(f64, f64) -> f64, covers: &[Cover], from: Option<&[f64; 3]>, water: Option<f64>) -> f64 {
    let h = height_at(point[0], point[2]);
    let ih = height_at(it_pos[0], it_pos[2]);
    let mut score = 0.0;
    let rise = h - ih;
    if rise > 6.0 {
        score += rise.min(36.0);
    }
    let mid = height_at((point[0] + it_pos[0]) / 2.0, (point[2] + it_pos[2]) / 2.0);
    let ridge = mid - h.max(ih);
    if ridge > 5.0 {
        score += (ridge * 1.5).min(28.0);
    }
    if let Some(cover) = cover_between(covers, it_pos, point) {
        score += 22.0 + cover.tall.min(18.0);
    }
    let away = (point[0] - it_pos[0]).hypot(point[2] - it_pos[2]);
    if away < 90.0 {
        score -= 40.0;
    } else {
        score += (away / 80.0).min(16.0);
    }
    if let Some(w) = water {
        if h < w + 1.5 {
            score -= 70.0;
        }
    }
    if let Some(from) = from {
        let drop = height_at(from[0], from[2]) - h;
        if drop > 28.0 {
            score -= drop * 0.5;
        }
    }
    score
}

/// What lies along a way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Probe {
    Steep,
    Wet,
    Clear,
}

/// The ground from `from` along `heading` for `length` feet (`probeLine`).
pub fn probe_line(from: &[f64; 3], heading: f64, length: f64, height_at: &dyn Fn(f64, f64) -> f64, water: Option<f64>) -> Probe {
    let (sx, sz) = (heading.sin(), heading.cos());
    let mut last = height_at(from[0], from[2]);
    let mut wet = false;
    let mut d = PROBE_STEP_FT;
    while d <= length + 1e-6 {
        let h = height_at(from[0] + sx * d, from[2] + sz * d);
        if (h - last) / PROBE_STEP_FT > CLIMB_GRADE {
            return Probe::Steep;
        }
        if water.is_some_and(|w| h < w + 1.5) {
            wet = true;
        }
        last = h;
        d += PROBE_STEP_FT;
    }
    if wet {
        Probe::Wet
    } else {
        Probe::Clear
    }
}

fn ahead(pos: &[f64; 3], heading: f64, d: f64, y: f64) -> [f64; 3] {
    [pos[0] + heading.sin() * d, y, pos[2] + heading.cos() * d]
}

/// The immediate point to steer at (`routePoint`): round a cover on the line, round a slope too steep or water, a step
/// up a long slope, else `point` itself.
pub fn route_point(pos: &[f64; 3], point: Option<[f64; 3]>, covers: &[Cover], height_at: Option<&dyn Fn(f64, f64) -> f64>, water: Option<f64>) -> Option<[f64; 3]> {
    let point = point?;
    if let Some(blocked) = cover_between(covers, pos, &point) {
        return Some(flank_point(pos, &point, blocked));
    }
    let Some(height_at) = height_at else { return Some(point) };
    let dist = (point[0] - pos[0]).hypot(point[2] - pos[2]);
    if dist < 40.0 {
        return Some(point);
    }
    let heading = (point[0] - pos[0]).atan2(point[2] - pos[2]);
    let straight = probe_line(pos, heading, PROBE_FT.min(dist), height_at, water);
    let into_water = water.is_some_and(|w| height_at(point[0], point[2]) < w + 1.5);
    if straight == Probe::Steep || (straight == Probe::Wet && !into_water) {
        let mut wet = None;
        for turn in DETOUR_TURNS {
            let h = heading + turn;
            let probe = probe_line(pos, h, PROBE_FT * 0.8, height_at, water);
            if probe == Probe::Clear {
                return Some(ahead(pos, h, PROBE_FT * 0.8, point[1]));
            }
            if probe == Probe::Wet && wet.is_none() {
                wet = Some(h);
            }
        }
        // No dry way round: the water rather than a wall.
        if let (Probe::Steep, Some(w)) = (straight, wet) {
            return Some(ahead(pos, w, PROBE_FT * 0.8, point[1]));
        }
        return Some(point);
    }
    if dist < 80.0 {
        return Some(point);
    }
    let from_h = height_at(pos[0], pos[2]);
    let to_h = height_at(point[0], point[2]);
    if !(to_h > from_h + 14.0) {
        return Some(point);
    }
    let step = [pos[0] + (point[0] - pos[0]) * 0.4, point[1], pos[2] + (point[2] - pos[2]) * 0.4];
    let step_h = height_at(step[0], step[2]);
    if step_h > from_h + 3.0 && step_h < to_h + 8.0 {
        return Some(step);
    }
    Some(point)
}

/// A ramp as the chase reads it: where, its body +z's world x and z (`matrix[2]`, `matrix[8]`), its length and height.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RampInfo {
    pub pos: [f64; 3],
    pub fx: f64,
    pub fz: f64,
    pub length: f64,
    pub height: f64,
}

/// The ramp's nose (the high end, body +z) and tail (`rampEnds`).
fn ramp_ends(r: &RampInfo) -> ([f64; 3], [f64; 3]) {
    let half = r.length * 0.5;
    ([r.pos[0] + r.fx * half, r.pos[1], r.pos[2] + r.fz * half], [r.pos[0] - r.fx * half, r.pos[1], r.pos[2] - r.fz * half])
}

fn ramp_useful(r: &RampInfo) -> bool {
    r.height >= RAMP_MIN_HEIGHT && r.length >= RAMP_MIN_LENGTH
}

/// The tail of a ramp It should run up: facing the quarry, on the way, the quarry still far enough (`rampLaunch`).
pub fn ramp_launch(pos: &[f64; 3], quarry: &[f64; 3], ramps: &[RampInfo]) -> Option<[f64; 3]> {
    if ramps.is_empty() {
        return None;
    }
    let chase = (quarry[0] - pos[0]).hypot(quarry[2] - pos[2]);
    if chase < RAMP_CHASE_FT {
        return None;
    }
    let (mut best, mut best_d) = (None, RAMP_REACH_FT);
    for r in ramps.iter().filter(|r| ramp_useful(r)) {
        let (nose, tail) = ramp_ends(r);
        let (qx, qz) = (quarry[0] - nose[0], quarry[2] - nose[2]);
        let ql = match qx.hypot(qz) {
            l if l != 0.0 => l,
            _ => 1.0,
        };
        if (r.fx * qx + r.fz * qz) / ql < 0.5 {
            continue;
        }
        let (tx, tz) = (tail[0] - pos[0], tail[2] - pos[2]);
        if tx * (quarry[0] - pos[0]) + tz * (quarry[2] - pos[2]) <= 0.0 {
            continue;
        }
        let d = tx.hypot(tz);
        if d < best_d && d < chase {
            best_d = d;
            best = Some(tail);
        }
    }
    best
}

/// The tail of a ramp whose nose points away from It, when the truck is near enough to take it (`rampAway`).
pub fn ramp_away(pos: &[f64; 3], it_pos: &[f64; 3], ramps: &[RampInfo]) -> Option<[f64; 3]> {
    let (mut best, mut best_d) = (None, 340.0);
    for r in ramps.iter().filter(|r| ramp_useful(r)) {
        let (nose, tail) = ramp_ends(r);
        let (ax, az) = (nose[0] - it_pos[0], nose[2] - it_pos[2]);
        let al = match ax.hypot(az) {
            l if l != 0.0 => l,
            _ => 1.0,
        };
        if (r.fx * ax + r.fz * az) / al < 0.4 {
            continue;
        }
        let d = (pos[0] - tail[0]).hypot(pos[2] - tail[2]);
        if d < best_d {
            best_d = d;
            best = Some(tail);
        }
    }
    best
}

/// What a computer truck's aim is chosen from (`tagDrivePoint`'s `ctx`).
pub struct DriveCtx<'a> {
    pub clock: f64,
    pub pos: [f64; 3],
    pub it_pos: [f64; 3],
    pub quarry: &'a [Option<Quarry>],
    pub rect: Rect,
    pub covers: &'a [Cover],
    /// The objects a truck would rather not hit (`ctx.avoid`), else the covers.
    pub avoid: Option<&'a [Cover]>,
    pub ramps: &'a [RampInfo],
    pub height_at: Option<&'a dyn Fn(f64, f64) -> f64>,
    pub water: Option<f64>,
    pub random: &'a mut dyn FnMut() -> f64,
    /// A truck that wants no company (Cops & Robbers' robber) runs and hides instead of shadowing.
    pub shy: bool,
    pub shadow: Option<[f64; 2]>,
    pub break_ft: Option<f64>,
}

fn best_hide(ctx: &mut DriveCtx<'_>) -> [f64; 3] {
    let flat = |_: f64, _: f64| 0.0;
    let height_at: &dyn Fn(f64, f64) -> f64 = ctx.height_at.unwrap_or(&flat);
    let (mut best, mut best_s) = (None, f64::NEG_INFINITY);
    let mut consider = |p: [f64; 3], bonus: f64, ctx: &DriveCtx<'_>| {
        let q = clamp_to_rect(p, &ctx.rect);
        let s = hide_score(&q, &ctx.it_pos, height_at, ctx.covers, Some(&ctx.pos), ctx.water) + bonus;
        if s > best_s {
            best_s = s;
            best = Some(q);
        }
    };
    for c in ctx.covers {
        if (c.pos[0] - ctx.pos[0]).hypot(c.pos[2] - ctx.pos[2]) > 520.0 {
            continue;
        }
        consider(hide_behind(c, &ctx.it_pos), (c.tall * 0.25).min(10.0), ctx);
    }
    if let Some(jump) = ramp_away(&ctx.pos, &ctx.it_pos, ctx.ramps) {
        consider(jump, 24.0, ctx);
    }
    for _ in 0..8 {
        let p = wander_point(&ctx.rect, ctx.random);
        consider(p, 0.0, ctx);
    }
    match best {
        Some(b) => b,
        None => wander_point(&ctx.rect, ctx.random),
    }
}

/// A point `distance` feet from It, on the side the truck is on, turned by `angle` (`shadowPoint`).
pub fn shadow_point(pos: &[f64; 3], it_pos: &[f64; 3], angle: f64, distance: f64) -> [f64; 3] {
    let base = (pos[0] - it_pos[0]).atan2(pos[2] - it_pos[2]) + angle;
    [it_pos[0] + base.sin() * distance, it_pos[1], it_pos[2] + base.cos() * distance]
}

fn pick_free(driver: &mut TagDriver, ctx: &mut DriveCtx<'_>, pressed: bool) {
    if !pressed && ctx.shy {
        // A truck that wants no company (Cops & Robbers' robber) hides while the chaser is away.
        driver.point = Some(best_hide(ctx));
        driver.kind = AimKind::Cover;
    } else if !pressed {
        // The points are near It: keep a distance from it, on the truck's own side, moving round it now and then.
        let [near, far] = ctx.shadow.unwrap_or([SHADOW_MIN_FT, SHADOW_MAX_FT]);
        driver.angle = ((ctx.random)() - 0.5) * 1.6;
        driver.shadow = Some(near + (ctx.random)() * (far - near));
        driver.point = Some(clamp_to_rect(shadow_point(&ctx.pos, &ctx.it_pos, driver.angle, driver.shadow.unwrap()), &ctx.rect));
        driver.kind = AimKind::Shadow;
    } else if (ctx.random)() < PRESSED_COVER_SHARE {
        driver.point = Some(best_hide(ctx));
        driver.kind = AimKind::Cover;
    } else {
        driver.angle = wander(driver.angle, 1.0, ctx.random);
        driver.point = Some(clamp_to_rect(flee_point(&ctx.pos, &ctx.it_pos, driver.angle, None), &ctx.rect));
        driver.kind = AimKind::Flee;
    }
    driver.until = ctx.clock + AIM_MIN_S + (ctx.random)() * (AIM_MAX_S - AIM_MIN_S);
}

/// Cruise, a run for cover, a flat-out run, the chase, and a ramp taken on the way (`TAG_SPEED`).
pub fn tag_speed_of(kind: AimKind) -> f64 {
    match kind {
        AimKind::Wander => 64.0,
        AimKind::Shadow => 80.0,
        AimKind::Cover => 82.0,
        AimKind::Flee => 92.0,
        AimKind::Chase => 90.0,
        AimKind::Ramp => 90.0,
    }
}

/// How fast a computer truck drives for its aim, ft/s: a shadow slows as it reaches its place beside It (`tagSpeed`).
pub fn tag_speed(driver: &TagDriver, pos: &[f64; 3], point: Option<[f64; 3]>) -> f64 {
    let top = tag_speed_of(driver.kind);
    match (driver.kind, point) {
        (AimKind::Shadow, Some(p)) => top.min((p[0] - pos[0]).hypot(p[2] - pos[2]) * 0.8),
        _ => top,
    }
}

/// The point this computer truck steers toward, and the kind of aim on `driver` (`tagDrivePoint`). `it` is It's role;
/// otherwise the truck is free. The point may be a step around a cover or up a slope; `driver.point` stays the place it
/// means to reach.
pub fn tag_drive_point(driver: &mut TagDriver, it: bool, ctx: &mut DriveCtx<'_>) -> Option<[f64; 3]> {
    let avoid = ctx.avoid.unwrap_or(ctx.covers);
    if it {
        if let Some(lead) = chase_point(&ctx.pos, ctx.quarry) {
            let launch = ramp_launch(&ctx.pos, &lead, ctx.ramps);
            let aim = launch.unwrap_or(lead);
            driver.point = Some(aim);
            driver.kind = if launch.is_some() { AimKind::Ramp } else { AimKind::Chase };
            driver.until = ctx.clock + AIM_MAX_S;
            return route_point(&ctx.pos, Some(aim), avoid, ctx.height_at, ctx.water);
        }
    }
    let it_near = (ctx.pos[0] - ctx.it_pos[0]).hypot(ctx.pos[2] - ctx.it_pos[2]);
    let pressed = it_near < if ctx.shy { SHY_PRESS_FT } else { ctx.break_ft.unwrap_or(BREAK_FT) };
    let arrived = driver.point.is_some_and(|p| (p[0] - ctx.pos[0]).hypot(p[2] - ctx.pos[2]) < ARRIVE_FT);
    let press_edge = pressed && !driver.was_pressed;
    let stale = matches!(driver.kind, AimKind::Chase | AimKind::Ramp);
    driver.was_pressed = pressed;
    // A run is over once It is left behind past the shadow's distance; a shadow breaks away when It comes close.
    let clear = !ctx.shy && matches!(driver.kind, AimKind::Flee | AimKind::Cover) && it_near > ctx.shadow.map_or(SHADOW_MAX_FT, |s| s[1]);
    // A shadow's place moves with It, so reaching it does not end it; its time does.
    let done = arrived && driver.kind != AimKind::Shadow;
    if driver.point.is_none() || stale || ctx.clock >= driver.until || done || clear || (press_edge && driver.kind == AimKind::Shadow) {
        pick_free(driver, ctx, pressed);
    }
    // A shadow follows It as it moves.
    if driver.kind == AimKind::Shadow {
        driver.point = Some(clamp_to_rect(shadow_point(&ctx.pos, &ctx.it_pos, driver.angle, driver.shadow.unwrap_or((SHADOW_MIN_FT + SHADOW_MAX_FT) / 2.0)), &ctx.rect));
    }
    route_point(&ctx.pos, driver.point, avoid, ctx.height_at, ctx.water)
}

// ---- Over the network (docs/EXTENSIONS.md) ----

fn num(v: Option<&Value>) -> f64 {
    v.and_then(Value::as_f64).filter(|x| x.is_finite()).unwrap_or(0.0)
}

fn list(v: Option<&Value>) -> Vec<Value> {
    v.and_then(Value::as_array).cloned().unwrap_or_default()
}

/// Tag's state as the room owner's machine sends it: truck indexes as vehicle numbers (`tagToWire`).
pub fn tag_to_wire(s: &Value, vehicle_of: &dyn Fn(usize) -> u32) -> Value {
    let v = |k: Option<&Value>| vehicle_index(num(k) as i64, vehicle_of);
    let event = match s.get("event").filter(|e| e.is_object()) {
        Some(e) => {
            let mut o = e.as_object().cloned().unwrap_or_default();
            o.insert("from".into(), Value::from(v(e.get("from"))));
            o.insert("to".into(), Value::from(v(e.get("to"))));
            Value::Object(o)
        }
        None => Value::Null,
    };
    let mut out = json!({
        "it": v(s.get("it")), "itTime": by_vehicle(&list(s.get("itTime")), vehicle_of), "points": by_vehicle(&list(s.get("points")), vehicle_of),
        "holdUntil": s.get("holdUntil").cloned().unwrap_or(Value::Null), "safe": v(s.get("safe").filter(|x| !x.is_null()).or(Some(&Value::from(-1)))),
        "safeUntil": s.get("safeUntil").cloned().unwrap_or(Value::Null), "passUntil": num(s.get("passUntil")), "events": s.get("events").cloned().unwrap_or(Value::Null),
        "over": s.get("over").and_then(Value::as_bool).unwrap_or(false), "event": event,
    });
    if let Some(sc) = s.get("scoring").filter(|x| x.is_object()) {
        out["scoring"] = sc.clone();
    }
    out
}

/// The owner's Tag state in this machine's truck order (`tagFromWire`).
pub fn tag_from_wire(d: &Value, local_of: &dyn Fn(u32) -> Option<usize>, count: usize) -> Value {
    let i = |k: Option<&Value>| {
        let v = num(k) as i64;
        if v <= 0 {
            -1
        } else {
            local_index(v as u32, local_of)
        }
    };
    let event = match d.get("event").filter(|e| e.is_object()) {
        Some(e) => {
            let mut o = e.as_object().cloned().unwrap_or_default();
            o.insert("from".into(), Value::from(i(e.get("from"))));
            o.insert("to".into(), Value::from(i(e.get("to"))));
            Value::Object(o)
        }
        None => Value::Null,
    };
    let mut out = json!({
        "it": i(d.get("it")).max(0), "itTime": from_vehicles(d.get("itTime"), local_of, count, Value::from(0)),
        "points": from_vehicles(d.get("points"), local_of, count, Value::from(TAG_START_POINTS)),
        "holdUntil": num(d.get("holdUntil")), "safe": i(d.get("safe")), "safeUntil": num(d.get("safeUntil")), "passUntil": num(d.get("passUntil")),
        "events": num(d.get("events")).trunc() as i64, "over": d.get("over").and_then(Value::as_bool).unwrap_or(false), "event": event,
    });
    if let Some(sc) = d.get("scoring").filter(|x| x.is_object()) {
        out["scoring"] = tag_scoring(Some(sc)).to_value();
    }
    out
}

/// Take the owner's state into a game of this machine: its `second` accumulator stays its own; the owner's scoring
/// rules (`tagAdopt`).
pub fn tag_adopt(tag: &mut Tag, d: &Value) {
    let n = tag.points.len();
    let nums = |k: &str| -> Vec<f64> {
        let mut v: Vec<f64> = d.get(k).and_then(Value::as_array).map(|a| a.iter().map(|x| x.as_f64().unwrap_or(0.0)).collect()).unwrap_or_default();
        v.resize(n, 0.0);
        v
    };
    tag.it = (num(d.get("it")) as usize).min(n.saturating_sub(1));
    tag.it_time = nums("itTime");
    tag.points = nums("points");
    tag.hold_until = num(d.get("holdUntil"));
    tag.safe = d.get("safe").and_then(Value::as_f64).map_or(-1, |x| x as i64);
    tag.safe_until = num(d.get("safeUntil"));
    tag.pass_until = num(d.get("passUntil"));
    tag.event = d.get("event").and_then(TagEvent::from_value);
    tag.events = num(d.get("events")) as u32;
    if let Some(sc) = d.get("scoring").filter(|x| x.is_object()) {
        tag.scoring = tag_scoring(Some(sc));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixed(v: f64) -> impl FnMut() -> f64 {
        move || v
    }

    fn eq_pts(a: &[f64], b: &[f64]) {
        assert_eq!(a, b);
    }

    // tests/extensions.test.mjs "Tag: It is held 5 s at the start without draining, a touch hands it on with no
    // post-tag hold, and may not tag back for 10 s"
    #[test]
    fn it_is_held_a_touch_hands_it_on_no_tag_backs() {
        let mut tag = create_tag(3, &mut fixed(0.5), TAG_SCORING);
        let p = [[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [5.0, 0.0, 10.0 * 3f64.sqrt() / 2.0]];
        let e = DEFAULT_LEVEL_EDGE_FT;
        assert_eq!(tag.it, 1);
        assert!(tag_held(&tag, 1, IT_START_HOLD_S - 0.1) && !tag_held(&tag, 0, IT_START_HOLD_S - 0.1));
        assert_eq!(tag_step(&mut tag, IT_START_HOLD_S - 0.1, 1.0, &[(0, 1)], Some(&p), e), None);
        eq_pts(&tag.points, &[100.0, 100.0, 100.0]);
        assert_eq!(tag_step(&mut tag, IT_START_HOLD_S, 1.0, &[(2, 0), (1, 2)], Some(&p), e), Some(TagEvent { kind: "tag", from: 1, to: 2, points: 28.0 }));
        assert_eq!(tag.it, 2);
        eq_pts(&tag.points, &[101.0, 127.0, 73.0]);
        assert_eq!(tag_ranks(&tag), [2, 1, 3]);
        assert!(!tag_held(&tag, 2, IT_START_HOLD_S + 0.1));
        assert!(tag_safe(&tag, 1, IT_START_HOLD_S + TAG_BACK_S - 0.1));
        assert_eq!(tag_step(&mut tag, IT_START_HOLD_S + 5.0, 1.0, &[(2, 1)], Some(&p), e), None, "no tag-backs");
        assert_eq!(tag_step(&mut tag, IT_START_HOLD_S + 5.0, 1.0, &[(2, 0)], Some(&p), e), Some(TagEvent { kind: "tag", from: 2, to: 0, points: 18.0 }));
        eq_pts(&tag.it_time, &[0.0, 2.0, 2.0]);
        eq_pts(&tag.points, &[85.0, 129.0, 89.0]);
        assert_eq!(tag_places(&tag), [3, 1, 2]);
    }

    // tests/extensions.test.mjs "Tag scores a free truck by its distance from It (1 beside It to 5 at the zone's 400 ft
    // edge, nothing beyond) and -1/s for It"
    #[test]
    fn tag_scores_by_distance_from_it() {
        let s = TAG_SCORING;
        assert_eq!(TAG_ZONE_FT, 400.0);
        assert_eq!([0.0, 100.0, 200.0, 399.0, 400.0, f64::INFINITY].map(|d| tag_zone_rate(d, &s)), [1.0, 2.0, 3.0, 5.0, 0.0, 0.0]);
        let mut tag = create_tag(3, &mut fixed(0.0), s);
        assert_eq!(tag.it, 0);
        let p = [[0.0, 0.0, 0.0], [390.0, 0.0, 0.0], [900.0, 0.0, 0.0]];
        let e = DEFAULT_LEVEL_EDGE_FT;
        tag_step(&mut tag, 0.0, 5.0, &[], Some(&p), e);
        eq_pts(&tag.points, &[100.0, 100.0, 100.0]);
        tag_step(&mut tag, IT_START_HOLD_S, 0.4, &[], Some(&p), e);
        tag_step(&mut tag, IT_START_HOLD_S + 0.4, 0.4, &[], Some(&p), e);
        eq_pts(&tag.points, &[100.0, 100.0, 100.0]);
        tag_step(&mut tag, IT_START_HOLD_S + 0.8, 0.4, &[], Some(&p), e);
        eq_pts(&tag.points, &[99.0, 105.0, 100.0]);
        tag_step(&mut tag, IT_START_HOLD_S + 1.2, 4.0, &[], Some(&p), e);
        assert_eq!(tag_it_drain(5.0, &s), 5.0);
        eq_pts(&tag.points, &[95.0, 125.0, 100.0]);
    }

    // tests/extensions.test.mjs "Tag's proximity scoring comes from Options: off, its zone, its points either end and
    // It's drain"
    #[test]
    fn proximity_scoring_from_options() {
        assert_eq!(tag_scoring(Some(&json!({}))), TAG_SCORING);
        assert_eq!(
            tag_scoring(Some(&json!({ "zoneFt": 10, "farPoints": 50, "itDrain": -3 }))),
            TagScoring { rules: TAG_OPENMTM2, proximity: true, zone_ft: 50.0, near_points: 1.0, far_points: 20.0, it_drain: 0.0 },
        );
        let off = tag_scoring(Some(&json!({ "proximity": false })));
        assert_eq!(tag_zone_rate(10.0, &off), 0.0);
        let close = tag_scoring(Some(&json!({ "zoneFt": 150, "nearPoints": 5, "farPoints": 1, "itDrain": 2 })));
        assert_eq!(tag_zone_rate(0.0, &close), 5.0);
        assert_eq!(tag_zone_rate(149.0, &close), 1.0);
        let mut tag = create_tag(2, &mut fixed(0.0), close);
        tag_step(&mut tag, IT_START_HOLD_S, 1.0, &[], Some(&[[0.0; 3], [0.0; 3]]), DEFAULT_LEVEL_EDGE_FT);
        eq_pts(&tag.points, &[98.0, 105.0]);
        assert_eq!(tag_shadow_band(&tag_scoring(Some(&json!({})))), [240.0, 368.0]);
        assert_eq!(tag_shadow_band(&close), [60.0, 131.0]);
        assert_eq!(tag_shadow_band(&off), [150.0, 300.0]);
    }

    // tests/extensions.test.mjs "Tag's point transfer scales with the victim's place and takes at most what the victim
    // has left"
    #[test]
    fn the_transfer_scales_with_the_victim_s_place() {
        assert_eq!([tag_transfer(4, 1), tag_transfer(4, 4), tag_transfer(2, 1), tag_transfer(2, 2)], [28.0, 8.0, 28.0, 8.0]);
        let mut tag = create_tag(2, &mut fixed(0.0), TAG_SCORING);
        tag.points = vec![50.0, 5.0];
        assert_eq!(tag_step(&mut tag, IT_START_HOLD_S, 0.0, &[(0, 1)], None, DEFAULT_LEVEL_EDGE_FT), Some(TagEvent { kind: "tag", from: 0, to: 1, points: 5.0 }));
        eq_pts(&tag.points, &[55.0, 0.0]);
    }

    fn q(pos: [f64; 3], vel: [f64; 3], place: u32) -> Option<Quarry> {
        Some(Quarry { pos, vel, place })
    }

    // tests/extensions.test.mjs "Tag's computer trucks: It leads the nearest quarry; the others run from It and keep
    // near home"
    #[test]
    fn it_leads_the_nearest_quarry_the_others_run() {
        let o = [0.0; 3];
        assert_eq!(chase_point(&o, &[None, q([160.0, 0.0, 0.0], [0.0, 0.0, 50.0], 0), q([400.0, 0.0, 0.0], [0.0; 3], 0)]), Some([160.0, 0.0, 75.0]));
        assert_eq!(chase_point(&o, &[None, None]), None);
        assert_eq!(chase_point(&o, &[None, q([100.0, 0.0, 0.0], [0.0; 3], 4), q([130.0, 0.0, 0.0], [0.0; 3], 1)]), Some([130.0, 0.0, 0.0]));
        assert_eq!(chase_point(&o, &[None, q([50.0, 0.0, 0.0], [0.0; 3], 4), q([200.0, 0.0, 0.0], [0.0; 3], 1)]), Some([50.0, 0.0, 0.0]));
        assert_eq!(chase_point(&o, &[q([20.0, 0.0, 0.0], [0.0, 0.0, 80.0], 1)]), Some([20.0, 0.0, 20.0]));
        assert!(flee_point(&[100.0, 0.0, 0.0], &o, 0.0, None)[0] > 200.0);
        let kept = flee_point(&[480.0, 0.0, 0.0], &[380.0, 0.0, 0.0], 0.0, Some([0.0, 0.0]));
        assert!(kept[0].hypot(kept[2]) <= 500.0 + 1e-9);
    }

    /// A repeatable roll in [0, 1) (the JS test's `mulberry`).
    fn mulberry(seed: u32) -> impl FnMut() -> f64 {
        let mut s = seed;
        move || {
            s = s.wrapping_mul(1664525).wrapping_add(1013904223);
            s as f64 / 4294967296.0
        }
    }
    const ROAM: Rect = Rect { min_x: 0.0, max_x: 2000.0, min_z: 0.0, max_z: 1600.0 };
    fn flat(_: f64, _: f64) -> f64 {
        20.0
    }
    fn scripted(values: Vec<f64>) -> impl FnMut() -> f64 {
        let mut i = 0;
        move || {
            let v = values[i.min(values.len() - 1)];
            i += 1;
            v
        }
    }
    fn never() -> f64 {
        panic!("repicked")
    }

    // tests/extensions.test.mjs "Tag's trucks roam the ground around the course, not a lap, and stay on the map"
    #[test]
    fn trucks_roam_the_ground_around_the_course() {
        let w = DEFAULT_LEVEL_EDGE_FT;
        let around = roam_rect(&[[2000.0, 2000.0], [2800.0, 2000.0], [2800.0, 2600.0], [2000.0, 2600.0]], [2100.0, 2100.0], w);
        assert!((around.min_x - (2000.0 - ROAM_MARGIN_FT)).abs() < 1.0 && (around.max_x - (2800.0 + ROAM_MARGIN_FT)).abs() < 1.0);
        assert!((around.min_z - (2000.0 - ROAM_MARGIN_FT)).abs() < 1.0 && (around.max_z - (2600.0 + ROAM_MARGIN_FT)).abs() < 1.0);
        let home = roam_rect(&[], [1000.0, 2000.0], w);
        assert_eq!(home.min_x, 96.0);
        assert!((home.max_x - (1000.0 + ROAM_FT)).abs() < 1.0);
        assert!((home.min_z - (2000.0 - ROAM_FT)).abs() < 1.0 && (home.max_z - (2000.0 + ROAM_FT)).abs() < 1.0);
        let edge = roam_rect(&[[100.0, 100.0], [w - 50.0, 4000.0]], [200.0, 200.0], w);
        assert!(edge.min_x >= 96.0 && edge.max_x <= w - 96.0 && edge.min_z >= 96.0 && edge.max_z <= w - 96.0);
        let p = wander_point(&ROAM, &mut fixed(0.25));
        assert_eq!((p[0], p[2]), (500.0, 400.0));
        assert_eq!(clamp_to_rect([-10.0, 3.0, 9000.0], &ROAM), [0.0, 3.0, 1600.0]);
    }

    // tests/extensions.test.mjs "Tag's trucks treat high ground, a ridge and a solid object as an advantage, and avoid
    // water and a drop"
    #[test]
    fn high_ground_ridges_and_objects_are_an_advantage() {
        let (it, spot) = ([0.0; 3], [0.0, 0.0, 300.0]);
        let open = hide_score(&spot, &it, &flat, &[], None, None);
        assert!(hide_score(&spot, &it, &|_, z| if z > 150.0 { 28.0 } else { 0.0 }, &[], None, None) > open);
        assert!(hide_score(&spot, &it, &|_, z| if z > 100.0 && z < 200.0 { 24.0 } else { 4.0 }, &[], None, None) > open);
        let barn = [Cover { pos: [0.0, 8.0, 150.0], reach: 24.0, tall: 18.0 }];
        assert_eq!(cover_between(&barn, &it, &spot).map(|c| c.tall), Some(18.0));
        assert!(cover_between(&[Cover { pos: [80.0, 0.0, 0.0], reach: 10.0, tall: 20.0 }], &it, &spot).is_none());
        assert!(hide_score(&spot, &it, &flat, &barn, None, None) > open);
        assert!(hide_score(&spot, &it, &flat, &[], None, Some(30.0)) < open - 50.0);
        let cliff = hide_score(&spot, &it, &|_, z| if z > 50.0 { -30.0 } else { 10.0 }, &[], Some(&[0.0; 3]), None);
        let level = hide_score(&spot, &it, &|_, _| 10.0, &[], Some(&[0.0; 3]), None);
        assert!(cliff < level);
        assert!(cover_of_box([0.0; 3], [2.0, 2.0, 2.0], 0).is_none());
        assert!(cover_of_box([0.0; 3], [20.0, 10.0, 20.0], 7).is_none());
        let building = cover_of_box([5.0, 6.0, 7.0], [12.0, 8.0, 10.0], 0).unwrap();
        assert!(building.reach >= COVER_REACH_FT && building.tall >= 8.0 && building.pos[0] == 5.0);
    }

    fn ctx<'a>(random: &'a mut dyn FnMut() -> f64, covers: &'a [Cover], clock: f64, pos: [f64; 3], it_pos: [f64; 3]) -> DriveCtx<'a> {
        DriveCtx { clock, pos, it_pos, quarry: &[], rect: ROAM, covers, avoid: None, ramps: &[], height_at: Some(&flat), water: None, random, shy: false, shadow: None, break_ft: None }
    }

    // tests/extensions.test.mjs "a free truck shadows It where the points are; close to It it hides or runs, and a
    // cover pulls the hiding spot behind it"
    #[test]
    fn a_free_truck_shadows_it_hides_or_runs() {
        let mut random = mulberry(3);
        for _ in 0..40 {
            let mut d = create_tag_driver();
            tag_drive_point(&mut d, false, &mut ctx(&mut random, &[], 0.0, [800.0, 0.0, 700.0], [500.0, 0.0, 500.0]));
            assert_eq!(d.kind, AimKind::Shadow);
            let p = d.point.unwrap();
            let dist = (p[0] - 500.0).hypot(p[2] - 500.0);
            assert!((SHADOW_MIN_FT - 1e-6..=SHADOW_MAX_FT + 1e-6).contains(&dist) && dist < TAG_ZONE_FT, "{dist}");
        }
        let mut follower = create_tag_driver();
        tag_drive_point(&mut follower, false, &mut ctx(&mut mulberry(4), &[], 0.0, [800.0, 0.0, 700.0], [500.0, 0.0, 500.0]));
        tag_drive_point(&mut follower, false, &mut ctx(&mut never, &[], 1.0, [800.0, 0.0, 700.0], [600.0, 0.0, 500.0]));
        let p = follower.point.unwrap();
        assert!((p[0] - 600.0).hypot(p[2] - 500.0) <= SHADOW_MAX_FT + 1e-6);
        for i in 0..30 {
            let mut d = create_tag_driver();
            tag_drive_point(&mut d, false, &mut ctx(&mut mulberry(10 + i), &[], 0.0, [40.0, 0.0, 0.0], [0.0; 3]));
            assert!(matches!(d.kind, AimKind::Cover | AimKind::Flee));
        }
        // A shy truck (Cops & Robbers' robber) hides while the chaser is away.
        let barn = [Cover { pos: [500.0, 6.0, 500.0], reach: 30.0, tall: 24.0 }];
        let mut d = create_tag_driver();
        let mut r = scripted(vec![0.7]);
        let mut c = ctx(&mut r, &barn, 0.0, [400.0, 0.0, 400.0], [100.0, 0.0, 100.0]);
        c.shy = true;
        let point = tag_drive_point(&mut d, false, &mut c).unwrap();
        assert_eq!(d.kind, AimKind::Cover);
        let behind = hide_behind(&barn[0], &[100.0, 0.0, 100.0]);
        let dp = d.point.unwrap();
        assert!((dp[0] - behind[0]).hypot(dp[2] - behind[2]) < 1.0);
        assert!(behind[0] > barn[0].pos[0] && behind[2] > barn[0].pos[2]);
        assert!((behind[0] - barn[0].pos[0]).hypot(behind[2] - barn[0].pos[2]) >= barn[0].reach + HIDE_STANDOFF_FT - 1e-6);
        assert!((point[0] - dp[0]).hypot(point[2] - dp[2]) > 5.0, "the barn is on the way");
        let mut nv = never;
        let mut c = ctx(&mut nv, &barn, 1.0, [400.0, 0.0, 400.0], [100.0, 0.0, 100.0]);
        c.shy = true;
        let held = tag_drive_point(&mut d, false, &mut c).unwrap();
        assert!((held[0] - point[0]).hypot(held[2] - point[2]) < 1e-6);
        assert!(d.until >= AIM_MIN_S && d.until <= AIM_MAX_S);
        let mut runner = create_tag_driver();
        let mut r = scripted(vec![0.8, 0.5, 0.0]);
        let fled = tag_drive_point(&mut runner, false, &mut ctx(&mut r, &[], 0.0, [400.0, 0.0, 400.0], [430.0, 0.0, 400.0])).unwrap();
        assert_eq!(runner.kind, AimKind::Flee);
        assert!(fled[0] < 400.0);
    }

    // tests/extensions.test.mjs "It goes around an object, up a slope, and up a ramp that faces its quarry"
    #[test]
    fn it_goes_around_up_a_slope_and_up_a_ramp() {
        let barn = Cover { pos: [100.0, 5.0, 0.0], reach: 20.0, tall: 16.0 };
        let (from, to) = ([0.0; 3], [200.0, 0.0, 0.0]);
        let around = flank_point(&from, &to, &barn);
        assert!((around[0] - 100.0).abs() < 1e-6 && (around[2].abs() - (barn.reach + FLANK_FT)).abs() < 1e-6);
        let steered = route_point(&from, Some(to), &[barn], Some(&flat), None).unwrap();
        assert!(steered[2].abs() > barn.reach);
        let climb = route_point(&from, Some([200.0, 0.0, 0.0]), &[], Some(&|x, _| ((x - 40.0) * 0.3).clamp(0.0, 40.0)), None).unwrap();
        assert!((climb[0] - 80.0).abs() < 1e-6);
        let ramp = RampInfo { pos: [150.0, 0.0, 0.0], fx: 1.0, fz: 0.0, length: 40.0, height: 12.0 };
        let tail = ramp_launch(&from, &[400.0, 0.0, 0.0], &[ramp]).unwrap();
        assert!((tail[0] - 130.0).abs() < 1e-6 && tail[2].abs() < 1e-6);
        assert!(ramp_launch(&from, &[400.0, 0.0, 0.0], &[RampInfo { fx: -1.0, ..ramp }]).is_none());
        assert!(ramp_launch(&from, &[80.0, 0.0, 0.0], &[ramp]).is_none());
        let away = ramp_away(&[100.0, 0.0, 0.0], &[0.0; 3], &[ramp]).unwrap();
        assert!((away[0] - 130.0).abs() < 1e-6);
        let mut d = create_tag_driver();
        let quarry = [q([400.0, 4.0, 0.0], [0.0; 3], 0)];
        let ramps = [ramp];
        let mut nv = never;
        let mut c = DriveCtx { clock: 0.0, pos: from, it_pos: from, quarry: &quarry, rect: ROAM, covers: &[], avoid: None, ramps: &ramps, height_at: Some(&flat), water: None, random: &mut nv, shy: false, shadow: None, break_ft: None };
        let chased = tag_drive_point(&mut d, true, &mut c).unwrap();
        assert_eq!(d.kind, AimKind::Ramp);
        assert!((chased[0] - 130.0).abs() < 1e-6);
        let quarry = [q([200.0, 0.0, 0.0], [0.0; 3], 0)];
        let covers = [barn];
        let mut nv = never;
        let mut c = DriveCtx { clock: 0.0, pos: from, it_pos: from, quarry: &quarry, rect: ROAM, covers: &covers, avoid: None, ramps: &[], height_at: Some(&flat), water: None, random: &mut nv, shy: false, shadow: None, break_ft: None };
        let blocked = tag_drive_point(&mut create_tag_driver(), true, &mut c).unwrap();
        assert!(blocked[2].abs() > 1.0);
    }

    // tests/extensions.test.mjs "the It marker is an arrow pointing down, wound so its +Z face is the front"
    #[test]
    fn the_it_marker_is_an_arrow_pointing_down() {
        let tip = IT_ARROW[0];
        assert!(IT_ARROW.iter().all(|p| p[1] >= tip[1]));
        assert_eq!(IT_ARROW.iter().filter(|p| p[1] == tip[1]).count(), 1);
        assert!(IT_ARROW.iter().any(|p| p[0] < -2.0) && IT_ARROW.iter().any(|p| p[0] > 2.0));
        assert!(IT_ARROW.iter().any(|p| p[0].abs() < 1.0 && p[1] > 2.0));
        let area: f64 = (0..IT_ARROW.len()).map(|i| {
            let (a, b) = (IT_ARROW[i], IT_ARROW[(i + 1) % IT_ARROW.len()]);
            a[0] * b[1] - b[0] * a[1]
        }).sum();
        assert!(area > 0.0);
    }

    // tests/party-modes.test.mjs "Tag with MTM64's rules: free trucks score by closeness, 1 a second from 100 ft, 10
    // beside It"
    #[test]
    fn mtm64_free_trucks_score_by_closeness() {
        assert_eq!(tag64_rate(0.0), 10.0);
        assert_eq!(tag64_rate(50.0), 7.5);
        assert!((tag64_rate(99.0) - 0.199).abs() < 1e-9);
        assert_eq!([tag64_rate(100.0), tag64_rate(150.0), tag64_rate(f64::INFINITY)], [1.0; 3]);
        let s = tag_scoring(Some(&json!({ "rules": "mtm64" })));
        assert_eq!(s.rules, TAG_MTM64);
        assert_eq!(tag_scoring(Some(&json!({}))).rules, TAG_OPENMTM2);
        let mut tag = create_tag(3, &mut fixed(0.0), s);
        eq_pts(&tag.points, &[0.0; 3]);
        assert_eq!(tag.hold_until, 0.0);
        assert!(!tag_held(&tag, 0, 0.1));
        let p = [[1000.0, 0.0, 1000.0], [1050.0, 0.0, 1000.0], [1200.0, 0.0, 1000.0]];
        assert_eq!(tag_step(&mut tag, 0.0, 2.0, &[(0, 1)], Some(&p), DEFAULT_LEVEL_EDGE_FT), None);
        eq_pts(&tag.points, &[0.0, 15.0, 2.0]);
        assert_eq!(tag_shadow_band(&s), [35.0, 70.0]);
    }

    // tests/party-modes.test.mjs "Tag with MTM64's rules: the nearest truck within 25 ft takes It, +50 to the old It, no
    // pass for 3 s; out of bounds is It"
    #[test]
    fn mtm64_the_nearest_truck_takes_it() {
        let e = DEFAULT_LEVEL_EDGE_FT;
        let mut tag = create_tag(4, &mut fixed(0.0), tag_scoring(Some(&json!({ "rules": "mtm64" }))));
        let p = [[1000.0, 0.0, 1000.0], [1020.0, 0.0, 1000.0], [1010.0, 0.0, 1000.0], [1300.0, 0.0, 1000.0]];
        assert_eq!(tag_step(&mut tag, 1.0, 0.0, &[], Some(&p), e), Some(TagEvent { kind: "tag", from: 0, to: 2, points: TAG64_BONUS }));
        assert_eq!(tag.it, 2);
        assert_eq!(tag.points[0], 50.0);
        assert_eq!(tag_step(&mut tag, 1.0 + TAG64_COOLDOWN_S - 0.01, 0.0, &[], Some(&p), e), None);
        assert_eq!(tag_step(&mut tag, 1.0 + TAG64_COOLDOWN_S, 0.0, &[], Some(&p), e).map(|x| x.to), Some(0));
        let out = [[1000.0, 0.0, 1000.0], [2000.0, 0.0, 2000.0], [3000.0, 0.0, 3000.0], [20.0, 0.0, 4000.0]];
        let before = tag.points.clone();
        assert_eq!(tag_step(&mut tag, 10.0, 0.0, &[], Some(&out), e), Some(TagEvent { kind: "out", from: 0, to: 3, points: 0.0 }));
        eq_pts(&tag.points, &before);
        assert!(tag64_outside(&[4000.0, 0.0, 8170.0], e) && !tag64_outside(&[4000.0, 0.0, 8150.0], e));
        let mut tagged = create_tag(2, &mut fixed(0.0), tag_scoring(Some(&json!({ "rules": "mtm64" }))));
        tag_step(&mut tagged, 1.0, 0.0, &[], Some(&[[1000.0, 0.0, 1000.0], [1024.0, 0.0, 1000.0]]), e);
        let state = json!({ "it": tagged.it, "itTime": tagged.it_time, "points": tagged.points, "holdUntil": tagged.hold_until, "safe": tagged.safe, "safeUntil": tagged.safe_until, "passUntil": tagged.pass_until, "events": tagged.events, "over": false, "event": tagged.event.map(TagEvent::to_value), "scoring": tagged.scoring.to_value() });
        let wire = tag_from_wire(&tag_to_wire(&state, &|i| i as u32 + 1), &|v| v.checked_sub(1).map(|i| i as usize), 2);
        assert_eq!(wire["passUntil"], json!(1.0 + TAG64_COOLDOWN_S));
        assert_eq!(wire["scoring"]["rules"], json!(TAG_MTM64));
    }

    // tests/net-extension.test.mjs "Tag's state reaches another machine in its own truck order"
    #[test]
    fn tag_state_reaches_another_machine_in_its_order() {
        let (owner, follower) = ([3u32, 1, 2], [1u32, 2, 3]);
        let mut tag = create_tag(3, &mut fixed(0.0), TAG_SCORING);
        tag_step(&mut tag, 6.0, 1.0, &[(0, 2)], None, DEFAULT_LEVEL_EDGE_FT);
        let state = json!({ "it": tag.it, "itTime": tag.it_time, "points": tag.points, "holdUntil": tag.hold_until, "safe": tag.safe, "safeUntil": tag.safe_until, "passUntil": tag.pass_until, "events": tag.events, "over": false, "event": tag.event.map(TagEvent::to_value), "scoring": tag.scoring.to_value() });
        let wire: Value = serde_json::from_str(&tag_to_wire(&state, &|i| owner[i]).to_string()).unwrap();
        let got = tag_from_wire(&wire, &|v| follower.iter().position(|&x| x == v), 3);
        let at = |v: u32| follower.iter().position(|&x| x == v).unwrap();
        assert_eq!(got["it"], json!(at(2)));
        assert_eq!(got["safe"], json!(at(3)));
        assert_eq!((got["event"]["from"].clone(), got["event"]["to"].clone()), (json!(at(3)), json!(at(2))));
        assert_eq!(got["points"][at(3)].as_f64(), Some(tag.points[0]));
        assert_eq!(got["points"][at(1)].as_f64(), Some(tag.points[1]));
    }
}
