//! Deathmatch's rules, ported from OpenMTM2 `src/game/extensions/deathmatch.js` (docs/EXTENSIONS.md), an addition, not
//! in the game: Combat's damage with no race. Wreck as many trucks as you can before the time runs out; the truck with
//! the most wrecks wins.
//!
//! - **Damage** is Combat's (`super::combat`; the runtime's combat core): hit points, engine, gearbox, wheels.
//! - **Score.** A truck credited with the hit that wrecks another scores a wreck; a truck wrecked with no truck credited
//!   (a landing, a wall, a roll) wrecked itself: it loses one. Places by score, then damage dealt, then the fewest
//!   times wrecked, then entry order.
//! - **Respawn** (on by default): a wreck lies where it is for `RESPAWN_LIE_S`, then the truck is set down whole at a
//!   spawn spot, held `RESPAWN_HOLD_S` and protected `RESPAWN_PROTECT_S`. Off, a wreck is out for good and the round
//!   also ends when one truck is left.
//! - **Credits** only for attacking (`DM_REWARDS`); the Crash Damage key (X) spends them on Combat's repair, when
//!   repairs are on (off by default).
//! - **Spawn spots** are spread over the track: along its course, on its start slots (Summit Rumbles), or at random over
//!   the level.

// The JS's comparisons are kept as written: `!(a > b)` is not `a <= b` with NaN.
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use super::combat::{int, num, own_truck_from_wire, owed_from_wire, toughness, truthy, Rewards};
use super::combat_debris::Seeded;
use super::net_wire::{from_vehicles, local_index, vehicle_index};
use super::tag::{wander_point, Rect};
use serde_json::{json, Map, Value};

/// The round's length by default, minutes.
pub const DEFAULT_DM_MINUTES: u32 = 5;
/// What earns credits: only damage dealt and wrecks.
pub const DM_REWARDS: Rewards = Rewards { checkpoint: 0.0, lap: 0.0, per_hp: 1.0, wreck: 250.0 };
/// A wreck lies this long, then is set down, held, and protected (seconds); a spot this far from every truck is far
/// enough (ft) (`RESPAWN`).
pub const RESPAWN_LIE_S: f64 = 5.0;
pub const RESPAWN_HOLD_S: f64 = 1.0;
pub const RESPAWN_PROTECT_S: f64 = 3.0;
pub const RESPAWN_FAR_FT: f64 = 400.0;
/// The Helicopter key, when Options allow it (`HELI`): only for a truck stuck (under `HELI_SLOW_FT_S` for
/// `HELI_STUCK_S`, or its up axis under `HELI_OVER_UP` for `HELI_OVER_S`) that no one is attacking (no other truck has
/// touched it for `HELI_PEACE_S`, and none still in the fight is within `HELI_NEAR_FT`).
pub const HELI_SLOW_FT_S: f64 = 3.0;
pub const HELI_STUCK_S: f64 = 3.0;
pub const HELI_OVER_UP: f64 = 0.5;
pub const HELI_OVER_S: f64 = 2.0;
pub const HELI_PEACE_S: f64 = 5.0;
pub const HELI_NEAR_FT: f64 = 80.0;

/// What the Helicopter key reads of a truck (`heliRefusal`'s `me`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeliMe {
    pub running: bool,
    pub still_s: f64,
    pub over_s: f64,
    pub last_touch_s: f64,
    pub nearest_ft: f64,
}

/// Why truck `me` may not call the helicopter, or none when it may (`heliRefusal`): "off" (Options), "out", "moving"
/// (not stuck) or "attacked".
pub fn heli_refusal(allowed: bool, me: &HeliMe) -> Option<&'static str> {
    if !allowed {
        return Some("off");
    }
    if !me.running {
        return Some("out");
    }
    if me.still_s < HELI_STUCK_S && me.over_s < HELI_OVER_S {
        return Some("moving");
    }
    if me.last_touch_s < HELI_PEACE_S || me.nearest_ft < HELI_NEAR_FT {
        return Some("attacked");
    }
    None
}

/// The spawn spots (`SPAWN`): every `STEP_FT` along a course; `RANDOM_COUNT` tried at random on a level with none, each
/// on ground no steeper than `MAX_SLOPE`, dry (`WET_FT` over the water) and `BOX_CLEAR_FT` clear of an object; set down
/// `RIDE_FT` over the ground; at most `MOST`.
pub const SPAWN_STEP_FT: f64 = 120.0;
pub const SPAWN_RANDOM_COUNT: usize = 48;
pub const SPAWN_MAX_SLOPE: f64 = 0.6;
pub const SPAWN_WET_FT: f64 = 1.5;
pub const SPAWN_BOX_CLEAR_FT: f64 = 15.0;
pub const SPAWN_RIDE_FT: f64 = 6.0;
pub const SPAWN_MOST: usize = 64;
pub const SPAWN_MARGIN_FT: f64 = 300.0;
/// The retail terrain's side, and the margin kept from its edge.
pub const WORLD_FT: f64 = 256.0 * 32.0;
pub const EDGE_FT: f64 = 64.0;

/// A truck's score: its wrecks less the times it wrecked itself (`scoreOf`).
pub fn score_of(wrecks: i64, self_wrecks: i64) -> i64 {
    wrecks - self_wrecks
}

/// A truck's tally for the places.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tally {
    pub score: f64,
    pub dealt: f64,
    pub deaths: f64,
}

/// The places (`deathmatchPlaces`): the highest score first, then the most damage dealt, then the fewest times
/// wrecked, then entry order.
pub fn deathmatch_places(rows: &[Tally]) -> Vec<u32> {
    let mut order: Vec<usize> = (0..rows.len()).collect();
    order.sort_by(|&a, &b| {
        let (x, y) = (&rows[a], &rows[b]);
        (y.score - x.score)
            .partial_cmp(&0.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then((y.dealt - x.dealt).partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal))
            .then((x.deaths - y.deaths).partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal))
            .then(a.cmp(&b))
    });
    let mut places = vec![0; rows.len()];
    for (k, &i) in order.iter().enumerate() {
        places[i] = k as u32 + 1;
    }
    places
}

/// A spawn spot: where (set down over the ground) and the way it faces.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spot {
    pub pos: [f64; 3],
    pub heading: f64,
}

impl Spot {
    pub fn to_value(&self) -> Value {
        json!({ "pos": self.pos, "heading": self.heading })
    }
    /// A spot of the payload's `spots`.
    pub fn of_value(v: &Value) -> Option<Spot> {
        let p = v.get("pos")?.as_array()?;
        let at = |k: usize| p.get(k).and_then(Value::as_f64);
        Some(Spot { pos: [at(0)?, at(1)?, at(2)?], heading: v.get("heading").and_then(Value::as_f64).unwrap_or(0.0) })
    }
}

/// Points every `step_ft` along a course's straights (`start`, `end`, world ft), each with the straight's heading
/// (`coursePoints`).
pub fn course_points(course: &[([f64; 3], [f64; 3])], step_ft: f64) -> Vec<Spot> {
    let mut out = Vec::new();
    for &(a, b) in course {
        let (dx, dz) = (b[0] - a[0], b[2] - a[2]);
        let length = dx.hypot(dz);
        if !(length > 0.0) {
            continue;
        }
        let heading = dx.atan2(dz);
        let n = (length / step_ft).floor().max(1.0) as usize;
        for k in 0..n {
            let u = (k as f64 + 0.5) / n as f64;
            out.push(Spot { pos: [a[0] + dx * u, a[1] + (b[1] - a[1]) * u, a[2] + dz * u], heading });
        }
    }
    out
}

/// A keep-out circle round a level object (`keepOut`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KeepOut {
    pub pos: [f64; 3],
    pub reach: f64,
}

/// A level box as the spots read it: its position, its SIT sizes (`sizeFt`) or its model's bounds (`bounds`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LevelObject {
    pub pos: Option<[f64; 3]>,
    pub size_ft: Option<[f64; 3]>,
    pub bounds: Option<([f64; 3], [f64; 3])>,
}

/// A level box as a keep-out circle, or none for one too small (`keepOut`).
pub fn keep_out(b: &LevelObject) -> Option<KeepOut> {
    let pos = b.pos?;
    let size = b.size_ft.or(b.bounds.map(|(min, max)| [max[0] - min[0], max[1] - min[1], max[2] - min[2]]));
    let reach = size.map_or(0.0, |s| s[0].hypot(s[2]) / 2.0);
    (reach > 0.0).then_some(KeepOut { pos, reach })
}

/// The rectangle a level without a course is played on (`levelRect`): its objects and start slots with a margin, at
/// least 1200 ft; the whole terrain without them.
pub fn level_rect(points: &[[f64; 3]], world_ft: f64) -> Rect {
    let inside: Vec<&[f64; 3]> = points.iter().filter(|p| p[0].is_finite() && p[2].is_finite()).collect();
    let clamp = |v: f64| v.min(world_ft - EDGE_FT).max(EDGE_FT);
    if inside.len() < 2 {
        return Rect { min_x: EDGE_FT, max_x: world_ft - EDGE_FT, min_z: EDGE_FT, max_z: world_ft - EDGE_FT };
    }
    let lo = |k: usize| inside.iter().map(|p| p[k]).fold(f64::INFINITY, f64::min);
    let hi = |k: usize| inside.iter().map(|p| p[k]).fold(f64::NEG_INFINITY, f64::max);
    let mut r = Rect {
        min_x: clamp(lo(0) - SPAWN_MARGIN_FT),
        max_x: clamp(hi(0) + SPAWN_MARGIN_FT),
        min_z: clamp(lo(2) - SPAWN_MARGIN_FT),
        max_z: clamp(hi(2) + SPAWN_MARGIN_FT),
    };
    // A level whose objects stand close together is played on at least 1200 ft of it.
    if r.max_x - r.min_x < 1200.0 {
        let mid = (r.min_x + r.max_x) / 2.0;
        r.min_x = clamp(mid - 600.0);
        r.max_x = clamp(mid + 600.0);
    }
    if r.max_z - r.min_z < 1200.0 {
        let mid = (r.min_z + r.max_z) / 2.0;
        r.min_z = clamp(mid - 600.0);
        r.max_z = clamp(mid + 600.0);
    }
    r
}

/// Whether a spot suits a truck (`goodSpot`): ground no steeper than `SPAWN_MAX_SLOPE` across 16 ft, dry, and clear of
/// every object. `height_at(x, z)` the ground, `water_ft` the water level.
pub fn good_spot(p: &[f64; 3], height_at: &dyn Fn(f64, f64) -> f64, water_ft: Option<f64>, keep_outs: &[KeepOut]) -> bool {
    let h = height_at(p[0], p[2]);
    if !h.is_finite() {
        return false;
    }
    if water_ft.is_some_and(|w| w.is_finite() && h < w + SPAWN_WET_FT) {
        return false;
    }
    let sx = (height_at(p[0] + 8.0, p[2]) - height_at(p[0] - 8.0, p[2])) / 16.0;
    let sz = (height_at(p[0], p[2] + 8.0) - height_at(p[0], p[2] - 8.0)) / 16.0;
    if !(sx.hypot(sz) <= SPAWN_MAX_SLOPE) {
        return false;
    }
    keep_outs.iter().all(|k| (k.pos[0] - p[0]).hypot(k.pos[2] - p[2]) > k.reach + SPAWN_BOX_CLEAR_FT)
}

/// How a track's spots are spread: along its course, on its start slots, or at random over the level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpawnKind {
    Course,
    Slots,
    Random,
}

/// What `spawn_spots` reads of a track.
pub struct SpawnTrack<'a> {
    pub kind: SpawnKind,
    pub course: &'a [([f64; 3], [f64; 3])],
    pub slots: &'a [Spot],
    pub boxes: &'a [LevelObject],
    /// The drivable ground (game/spawn-ground.js): `(x, z, ref_y)`, `ref_y` the height a course point runs at.
    pub height_at: &'a dyn Fn(f64, f64, Option<f64>) -> f64,
    pub water_ft: Option<f64>,
    pub seed: u32,
    pub world_ft: f64,
}

/// The spawn spots of a track (`spawnSpots`), set down `SPAWN_RIDE_FT` over the ground, at most `SPAWN_MOST`, the same
/// on every machine for the same track.
pub fn spawn_spots(t: &SpawnTrack<'_>) -> Vec<Spot> {
    let keep_outs: Vec<KeepOut> = t.boxes.iter().filter_map(keep_out).collect();
    // A course point's height picks the surface it runs on; a random point has none, so it takes the highest.
    let ride = |p: &[f64; 3], heading: f64, r: Option<f64>| Spot { pos: [p[0], (t.height_at)(p[0], p[2], r) + SPAWN_RIDE_FT, p[2]], heading };
    let good = |p: &[f64; 3], r: Option<f64>| good_spot(p, &|x, z| (t.height_at)(x, z, r), t.water_ft, &keep_outs);
    let mut spots: Vec<Spot> = Vec::new();
    match t.kind {
        SpawnKind::Course => {
            let along = course_points(t.course, SPAWN_STEP_FT);
            spots = along.iter().filter(|s| good(&s.pos, Some(s.pos[1]))).map(|s| ride(&s.pos, s.heading, Some(s.pos[1]))).collect();
            if spots.len() < 2 {
                spots = along.iter().map(|s| ride(&s.pos, s.heading, Some(s.pos[1]))).collect();
            }
        }
        SpawnKind::Slots => spots = t.slots.to_vec(),
        SpawnKind::Random => {}
    }
    if spots.len() < 2 {
        let mut random = Seeded::new(if t.seed == 0 { 1 } else { t.seed });
        let mut points: Vec<[f64; 3]> = t.slots.iter().map(|s| s.pos).collect();
        points.extend(keep_outs.iter().map(|k| k.pos));
        let rect = level_rect(&points, t.world_ft);
        let mut tried = Vec::new();
        for _ in 0..SPAWN_RANDOM_COUNT {
            let p = wander_point(&rect, &mut || random.next());
            tried.push(p);
            if good(&p, None) {
                let heading = random.next() * std::f64::consts::PI * 2.0;
                spots.push(ride(&p, heading, None));
            }
        }
        if spots.len() < 2 {
            spots = tried.iter().map(|p| ride(p, random.next() * std::f64::consts::PI * 2.0, None)).collect();
        }
    }
    thin(spots, SPAWN_MOST)
}

/// At most `most` of `spots`, spread as far apart as they go, farthest first from the first (`thin`).
pub fn thin(spots: Vec<Spot>, most: usize) -> Vec<Spot> {
    if spots.len() <= most {
        return spots;
    }
    let mut out = vec![spots[0]];
    let d = |a: &[f64; 3], b: &[f64; 3]| (a[0] - b[0]).hypot(a[2] - b[2]);
    let mut near: Vec<f64> = spots.iter().map(|s| d(&s.pos, &spots[0].pos)).collect();
    while out.len() < most {
        let mut best: Option<usize> = None;
        for (i, &x) in near.iter().enumerate() {
            if best.is_none_or(|b| x > near[b]) {
                best = Some(i);
            }
        }
        let best = best.expect("spots");
        out.push(spots[best]);
        let p = spots[best].pos;
        for (i, s) in spots.iter().enumerate() {
            near[i] = near[i].min(d(&s.pos, &p));
        }
    }
    out
}

/// The start (`startSpots`): one spot for each of `count` grid slots, as far apart as they go (from the spot nearest
/// `first`), each turned to face the middle of the field.
pub fn start_spots(spots: &[Spot], count: usize, first: Option<[f64; 3]>) -> Vec<Spot> {
    if spots.is_empty() || count < 1 {
        return Vec::new();
    }
    let dist = |a: &[f64; 3], b: &[f64; 3]| (a[0] - b[0]).hypot(a[2] - b[2]);
    let mut start = 0;
    if let Some(f) = first {
        for (i, s) in spots.iter().enumerate() {
            if dist(&s.pos, &f) < dist(&spots[start].pos, &f) {
                start = i;
            }
        }
    }
    let mut chosen = vec![spots[start]];
    let mut used = vec![start];
    while chosen.len() < count.min(spots.len()) {
        let (mut best, mut best_d) = (0, -1.0);
        for (i, s) in spots.iter().enumerate() {
            if used.contains(&i) {
                continue;
            }
            let d = chosen.iter().map(|c| dist(&c.pos, &s.pos)).fold(f64::INFINITY, f64::min);
            if d > best_d {
                best_d = d;
                best = i;
            }
        }
        used.push(best);
        chosen.push(spots[best]);
    }
    // More slots than spots: the rest stand beside the spots already taken, 30 ft over; farther, to either side, where
    // that is on another's.
    let mut k = 0;
    while chosen.len() < count {
        let s = chosen[k % spots.len()];
        let beside = |n: i32| {
            let d = f64::from(30 * if n % 2 != 0 { -(n + 1) / 2 } else { n / 2 + 1 });
            [s.pos[0] + d * s.heading.cos(), s.pos[1], s.pos[2] - d * s.heading.sin()]
        };
        let clear = (0..16).find(|&n| chosen.iter().all(|c| dist(&c.pos, &beside(n)) >= 18.0)).unwrap_or(0);
        chosen.push(Spot { pos: beside(clear), heading: s.heading });
        k += 1;
    }
    let n = chosen.len() as f64;
    let mid = [chosen.iter().map(|s| s.pos[0]).sum::<f64>() / n, 0.0, chosen.iter().map(|s| s.pos[2]).sum::<f64>() / n];
    chosen.into_iter().map(|s| if dist(&s.pos, &mid) > 1.0 { Spot { heading: (mid[0] - s.pos[0]).atan2(mid[2] - s.pos[2]), ..s } } else { s }).collect()
}

/// Where a wrecked truck comes back (`pickSpawn`): of `spots`, looked through from a random one (`roll` in [0, 1)),
/// the first at least `RESPAWN_FAR_FT` from every truck in `others`, else the one farthest from its nearest; turned
/// toward the nearest truck.
pub fn pick_spawn(spots: &[Spot], others: &[[f64; 3]], roll: f64) -> Option<Spot> {
    if spots.is_empty() {
        return None;
    }
    let from = (roll.clamp(0.0, 0.999_999) * spots.len() as f64).floor() as usize;
    let nearest_of = |p: &[f64; 3]| {
        let (mut best, mut best_d) = (None, f64::INFINITY);
        for o in others {
            let d = (o[0] - p[0]).hypot(o[2] - p[2]);
            if d < best_d {
                best_d = d;
                best = Some(*o);
            }
        }
        (best, best_d)
    };
    let (mut pick, mut pick_d) = (None, -1.0);
    for k in 0..spots.len() {
        let s = spots[(from + k) % spots.len()];
        let (_, d) = nearest_of(&s.pos);
        if d >= RESPAWN_FAR_FT {
            pick = Some(s);
            break;
        }
        if d > pick_d {
            pick_d = d;
            pick = Some(s);
        }
    }
    let pick = pick?;
    let heading = match nearest_of(&pick.pos).0 {
        Some(b) => (b[0] - pick.pos[0]).atan2(b[2] - pick.pos[2]),
        None => pick.heading,
    };
    Some(Spot { pos: pick.pos, heading })
}

/*
  Online (docs/EXTENSIONS.md, "Over the network"). Each machine judges the trucks it drives as in Combat (their pools,
  credits, wrecks and, here, the times each wrecked itself `sw`, was wrecked `dt` and came back `rs`); the owner's
  `mode` state is the end, the winner and its rules.
*/

fn rules_to_wire(r: &Value) -> Value {
    json!({
        "toughness": r.get("toughness").and_then(Value::as_str).unwrap_or("undefined"), "respawn": truthy(r.get("respawn")),
        "repairs": truthy(r.get("repairs")), "helicopter": truthy(r.get("helicopter")),
    })
}

/// The owner's state as sent (`deathmatchToWire`).
pub fn deathmatch_to_wire(s: &Value, vehicle_of: &dyn Fn(usize) -> u32) -> Value {
    json!({
        "over": truthy(s.get("over")), "winner": vehicle_index(s.get("winner").and_then(Value::as_f64).unwrap_or(-1.0) as i64, vehicle_of),
        "rules": s.get("rules").filter(|r| truthy(Some(r))).map(rules_to_wire),
    })
}

/// The owner's state back in this machine's order (`deathmatchFromWire`).
pub fn deathmatch_from_wire(d: &Value, local_of: &dyn Fn(u32) -> Option<usize>) -> Value {
    let rules = d.get("rules").filter(|r| r.is_object() && r.get("toughness").and_then(Value::as_str).and_then(toughness).is_some()).map(|r| {
        json!({ "toughness": r["toughness"], "respawn": truthy(r.get("respawn")), "repairs": truthy(r.get("repairs")), "helicopter": truthy(r.get("helicopter")) })
    });
    json!({ "over": truthy(d.get("over")), "winner": local_index(num(d.get("winner")) as u32, local_of), "rules": rules })
}

/// The trucks one machine judges, as sent (`deathmatchOwnToWire`): Combat's.
pub fn deathmatch_own_to_wire(s: &Value, vehicle_of: &dyn Fn(usize) -> u32) -> Value {
    super::combat::combat_own_to_wire(s, vehicle_of)
}

/// Another machine's trucks back in this machine's order (`deathmatchOwnFromWire`), with their `sw`, `dt` and `rs`.
pub fn deathmatch_own_from_wire(d: &Value, local_of: &dyn Fn(u32) -> Option<usize>, count: usize) -> Value {
    let trucks: Vec<Value> = from_vehicles(d.get("trucks"), local_of, count, Value::Null)
        .into_iter()
        .map(|e| {
            if !e.is_object() {
                return Value::Null;
            }
            let mut m: Map<String, Value> = own_truck_from_wire(&e, local_of);
            m.insert("sw".into(), json!(int(e.get("sw")).max(0)));
            m.insert("dt".into(), json!(int(e.get("dt")).max(0)));
            m.insert("rs".into(), json!(int(e.get("rs")).max(0)));
            Value::Object(m)
        })
        .collect();
    json!({ "trucks": trucks, "owed": owed_from_wire(d, local_of, count) })
}

#[cfg(test)]
mod tests {
    // OpenMTM2 tests/deathmatch.test.mjs (the rules' cases).
    use super::*;
    use crate::extensions::combat::{combat_truck_view, create_combat, credit_damage, credit_progress, revive, wreck, CombatOptions, COMBAT_HP};
    use crate::extensions::{extension_by_id, tests::track, uses_combat_damage};
    use std::f64::consts::PI;

    fn flat(_: f64, _: f64, _: Option<f64>) -> f64 {
        20.0
    }

    #[test]
    fn deathmatch_is_an_extension_on_any_track() {
        let e = extension_by_id("deathmatch").unwrap();
        for race_type in ["circuit", "rally", "summit", "drag", "freeroam"] {
            assert!((e.accepts_track)(&track("X.SIT", race_type, "MTM2", false)), "{race_type}");
        }
        assert!((e.accepts_track)(&track("X.SIT", "circuit", "MTM2", true)));
        assert!(!e.keeps_race);
        assert_eq!(e.length.unwrap().key, "minutes");
        assert_eq!(e.length.unwrap().default, 5);
        assert_eq!(e.min_entrants, Some(2));
        assert_eq!(e.damage_key, Some("repair"));
        assert!(e.watch_when_out);
        assert!(uses_combat_damage("deathmatch"));
        assert!(uses_combat_damage("combat"));
        assert!(!uses_combat_damage("tag"));
        let defaults = crate::extension_settings::settings_for_extension(&Map::new(), "deathmatch");
        assert_eq!(defaults.get("respawn"), Some(&json!(true)));
        assert_eq!(defaults.get("repairs"), Some(&json!(false)));
        assert_eq!(defaults.get("minutes").and_then(Value::as_f64), Some(5.0));
        assert_eq!(defaults.get("toughness"), Some(&json!("normal")));
        assert_eq!(defaults.get("helicopter"), Some(&json!(false)), "the Helicopter key is off by default");
    }

    #[test]
    fn the_helicopter_key() {
        let stuck = HeliMe { running: true, still_s: HELI_STUCK_S, over_s: 0.0, last_touch_s: f64::INFINITY, nearest_ft: f64::INFINITY };
        assert_eq!(heli_refusal(false, &stuck), Some("off"));
        assert_eq!(heli_refusal(true, &stuck), None);
        assert_eq!(heli_refusal(true, &HeliMe { still_s: 1.0, ..stuck }), Some("moving"));
        assert_eq!(heli_refusal(true, &HeliMe { still_s: 0.0, over_s: HELI_OVER_S, ..stuck }), None, "on its roof is stuck");
        assert_eq!(heli_refusal(true, &HeliMe { last_touch_s: 2.0, ..stuck }), Some("attacked"));
        assert_eq!(heli_refusal(true, &HeliMe { nearest_ft: 50.0, ..stuck }), Some("attacked"));
        assert_eq!(heli_refusal(true, &HeliMe { running: false, ..stuck }), Some("out"));
    }

    #[test]
    fn the_score_and_the_places() {
        assert_eq!(score_of(3, 1), 2);
        assert_eq!(score_of(0, 2), -2, "a score can go under nothing");
        let t = |score: f64, dealt: f64, deaths: f64| Tally { score, dealt, deaths };
        let places = deathmatch_places(&[t(1.0, 900.0, 2.0), t(2.0, 100.0, 5.0), t(1.0, 900.0, 1.0), t(1.0, 1200.0, 4.0), t(1.0, 900.0, 1.0)]);
        assert_eq!(places, vec![5, 1, 3, 2, 4]);
    }

    #[test]
    fn credits_only_for_attacking_and_a_truck_comes_back_whole() {
        let mut c = create_combat(2, CombatOptions { credits: true, start_credits: 0.0, rewards: DM_REWARDS, ..Default::default() });
        credit_progress(&mut c, 0, 5.0, 1.0);
        assert_eq!(c.trucks[0].credits, 0.0);
        credit_damage(&mut c, 0, 120.0, true);
        assert_eq!(c.trucks[0].credits, 120.0 + 250.0);
        assert_eq!(c.trucks[0].wrecks, 1);
        let mut combat = create_combat(1, CombatOptions { start_credits: 0.0, ..Default::default() });
        credit_progress(&mut combat, 0, 1.0, 1.0);
        assert_eq!(combat.trucks[0].credits, 250.0);
        {
            let v = &mut c.trucks[1];
            v.global = 0.0;
            v.engine = 10.0;
            v.gearbox = 0.0;
            v.wheels = [0.0, 0.0, 5.0, 5.0];
            v.lost = [true, true, false, false];
            v.credits = 40.0;
            v.dealt = 70.0;
            v.wrecks = 2;
        }
        wreck(&mut c, 1, 0);
        revive(&mut c, 1);
        let v = &c.trucks[1];
        assert!(!v.wrecked);
        assert_eq!(v.global, COMBAT_HP.global);
        assert_eq!(v.lost, [false; 4]);
        assert_eq!(v.wheels, [COMBAT_HP.wheel; 4]);
        assert_eq!((v.credits, v.dealt, v.wrecks), (40.0, 70.0, 2));
        assert!(!c.order.contains(&1));
        assert_eq!(c.log.last().unwrap().kind, "revive");
        let _ = combat_truck_view(&c, 1);
    }

    #[test]
    fn spawn_spots_along_a_course_on_start_slots_at_random() {
        let course = [([1000.0, 20.0, 1000.0], [1000.0, 20.0, 1600.0]), ([1000.0, 20.0, 1600.0], [1600.0, 20.0, 1600.0])];
        let along = course_points(&course, SPAWN_STEP_FT);
        assert_eq!(along.len(), 10);
        assert!(along[0].heading.abs() < 1e-9);
        assert!((along[9].heading - PI / 2.0).abs() < 1e-9);
        let base = |kind, course: &'static [([f64; 3], [f64; 3])], slots: &'static [Spot], seed| SpawnTrack { kind, course, slots, boxes: &[], height_at: &flat, water_ft: None, seed, world_ft: WORLD_FT };
        static COURSE: [([f64; 3], [f64; 3]); 2] = [([1000.0, 20.0, 1000.0], [1000.0, 20.0, 1600.0]), ([1000.0, 20.0, 1600.0], [1600.0, 20.0, 1600.0])];
        let on_course = spawn_spots(&base(SpawnKind::Course, &COURSE, &[], 1));
        assert_eq!(on_course.len(), 10);
        assert!(on_course.iter().all(|s| s.pos[1] == 20.0 + SPAWN_RIDE_FT));
        static SLOTS: [Spot; 2] = [Spot { pos: [100.0, 30.0, 100.0], heading: 1.0 }, Spot { pos: [300.0, 30.0, 100.0], heading: 2.0 }];
        assert_eq!(spawn_spots(&base(SpawnKind::Slots, &[], &SLOTS, 1)).iter().map(|s| s.heading).collect::<Vec<_>>(), vec![1.0, 2.0]);
        static ONE: [Spot; 1] = [Spot { pos: [4000.0, 0.0, 4000.0], heading: 0.0 }];
        let a = spawn_spots(&base(SpawnKind::Random, &[], &ONE, 7));
        let b = spawn_spots(&base(SpawnKind::Random, &[], &ONE, 7));
        assert_eq!(a.len(), SPAWN_RANDOM_COUNT);
        assert_eq!(a, b);
        assert_eq!(spawn_spots(&base(SpawnKind::Course, &[], &[], 3)).len(), SPAWN_RANDOM_COUNT);
        assert_eq!(thin(a, 10).len(), 10);
    }

    #[test]
    fn a_spawn_spot_is_flat_dry_and_clear() {
        let flat2 = |_: f64, _: f64| 20.0;
        assert!(good_spot(&[500.0, 0.0, 500.0], &flat2, None, &[]));
        assert!(!good_spot(&[500.0, 0.0, 500.0], &|x, _| x * 0.8, None, &[]), "too steep");
        assert!(!good_spot(&[500.0, 0.0, 500.0], &flat2, Some(20.0), &[]), "under water");
        assert!(good_spot(&[500.0, 0.0, 500.0], &flat2, Some(10.0), &[]));
        assert!(!good_spot(&[500.0, 0.0, 500.0], &flat2, None, &[KeepOut { pos: [510.0, 0.0, 500.0], reach: 10.0 }]));
        assert!(good_spot(&[500.0, 0.0, 500.0], &flat2, None, &[KeepOut { pos: [560.0, 0.0, 500.0], reach: 10.0 }]));
        let r = level_rect(&[[1000.0, 0.0, 1000.0], [1100.0, 0.0, 1100.0]], WORLD_FT);
        assert!(r.max_x - r.min_x >= 1200.0 && r.max_z - r.min_z >= 1200.0);
        assert_eq!(level_rect(&[], WORLD_FT), Rect { min_x: 64.0, max_x: 8128.0, min_z: 64.0, max_z: 8128.0 });
    }

    #[test]
    fn the_start_spread_out_facing_the_middle() {
        let spots: Vec<Spot> = (0..20).map(|k| Spot { pos: [k as f64 * 100.0, 0.0, 0.0], heading: 0.0 }).collect();
        let starts = start_spots(&spots, 4, Some([0.0; 3]));
        assert_eq!(starts.iter().map(|s| s.pos[0]).collect::<Vec<_>>(), vec![0.0, 1900.0, 900.0, 1400.0]);
        assert!((starts[0].heading - PI / 2.0).abs() < 1e-9);
        assert_eq!(start_spots(&spots, 4, Some([0.0; 3])), starts);
        assert_eq!(start_spots(&spots[..2], 3, None).len(), 3);
    }

    #[test]
    fn a_respawn_takes_a_spot_far_from_every_truck() {
        let spots = [Spot { pos: [0.0; 3], heading: 0.0 }, Spot { pos: [300.0, 0.0, 0.0], heading: 0.0 }, Spot { pos: [1000.0, 0.0, 0.0], heading: 0.0 }];
        let far = pick_spawn(&spots, &[[100.0, 0.0, 0.0]], 0.0).unwrap();
        assert_eq!(far.pos, [1000.0, 0.0, 0.0]);
        assert!((far.heading + PI / 2.0).abs() < 1e-9);
        assert_eq!(pick_spawn(&spots, &[[0.0; 3], [1000.0, 0.0, 0.0]], 0.0).unwrap().pos, [300.0, 0.0, 0.0]);
        assert_eq!(pick_spawn(&[], &[], 0.0), None);
        assert_eq!([RESPAWN_LIE_S, RESPAWN_HOLD_S, RESPAWN_PROTECT_S, RESPAWN_FAR_FT], [5.0, 1.0, 3.0, 400.0]);
    }

    #[test]
    fn over_the_network() {
        let vof = |i: usize| i as u32 + 1;
        let lof = |v: u32| v.checked_sub(1).map(|i| i as usize);
        let wire = deathmatch_to_wire(&json!({ "over": true, "winner": 1, "rules": { "toughness": "tough", "respawn": false, "repairs": true, "helicopter": true } }), &vof);
        assert_eq!(deathmatch_from_wire(&wire, &lof), json!({ "over": true, "winner": 1, "rules": { "toughness": "tough", "respawn": false, "repairs": true, "helicopter": true } }));
        let own = json!({
            "trucks": [{ "g": 0.5, "e": 1, "b": 1, "w": [1, 1, 1, 1], "l": [false, false, false, false], "cr": 300, "d": 120, "wk": 2, "rp": 0, "wr": false, "q": false, "by": -1, "sw": 1, "dt": 3, "rs": 2 }, null],
            "owed": [null, { "hp": 40, "wrecks": 1 }],
        });
        let back = deathmatch_own_from_wire(&deathmatch_own_to_wire(&own, &vof), &lof, 2);
        assert_eq!((back["trucks"][0]["sw"].clone(), back["trucks"][0]["dt"].clone(), back["trucks"][0]["rs"].clone()), (json!(1), json!(3), json!(2)));
        assert_eq!(back["trucks"][1], Value::Null);
        assert_eq!(back["owed"][1], json!({ "hp": 40.0, "wrecks": 1 }));
    }
}
