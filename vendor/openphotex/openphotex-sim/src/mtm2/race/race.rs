//! Port of `src/sim/mtm2/race/race.ts`: a race (MTM2_PHYSICS.md §14.24, MONSTER_EXE_ANALYSIS.md §6): the countdown,
//! each truck's checkpoints and laps, the finish, and the race order.
//!
//! The race tick runs once per step, after the trucks' post-steps: for each truck the checkpoint test, the time to
//! the segment's end, the segment advance (§14.23) and the progress in the segment; then the order; then the clock.
//! Circuit and Rally share it; Summit Rumble scores by `summit.rs`.
//!
//! The TS race truck holds its truck (`s`, `p`); here `Race::trucks[i]` is the race's record of truck `i` and the
//! trucks themselves are passed alongside, in the same order (any `TrafficTruck`, or a state and parameters).

use crate::mtm2::collide::faces::{depth_inside, face_normal, nearest_face, HULL_ORDER};
use crate::mtm2::collide::r#box::{create_box, SimBox};
use crate::mtm2::math::{hypot3, to_body, to_world};
use crate::mtm2::race::summit::{create_summit, summit_tick, Summit, SUMMIT_TICKS_PER_SECOND};
use crate::mtm2::truck::autopilot::{advance_autopilot_segment, heading_of, segment_eta, wrap_game, AutopilotContext};
use crate::mtm2::truck::params::Mtm2TruckParams;
use crate::mtm2::truck::recovery::{lift_off, truck_radius, RecoveryContext};
use crate::mtm2::truck::state::{autopilot_gain, Mtm2TruckState};
use crate::mtm2::truck::traffic::TrafficTruck;
use crate::mtm2::world::checkpoints::Mtm2Checkpoint;
use crate::mtm2::world::course::{next_segment_index, oriented_course, CourseSegment};
use crate::mtm2::world::ground::Mtm2Ground;
use serde::Deserialize;

type V3 = [f64; 3];

/// The countdown before the start (§6.1), seconds.
pub const COUNTDOWN_S: f64 = 3.0;
/// The checkpoint pretest radius factor and the segment-counter cap (§14.24).
const PRETEST: f64 = 2.0;
const SEGMENT_CAP: u32 = 90;

/// The race's record of one truck.
#[derive(Debug, Clone, PartialEq)]
pub struct RaceTruck {
    /// The player's truck (missed checkpoints are announced, not recovered).
    pub player: bool,
    /// The next checkpoint, an index into the race's checkpoints (+0xfa8).
    pub checkpoint: usize,
    /// Checkpoints passed in all (+0xfac) and course segments counted on passes (+0x8fc).
    pub passed: usize,
    pub pass_count: u32,
    /// Laps completed (+0x8f4); each lap's time (+0xf50); the race time over them (+0xfa4); the fastest (+0xfa0, 0
    /// none).
    pub laps: u32,
    pub lap_times: Vec<f64>,
    pub race_time: f64,
    pub fastest_lap: f64,
    /// This lap's splits, each the time since the last checkpoint.
    pub splits: Vec<f64>,
    /// The lap the truck finishes on (the race's laps, or less once the race is over).
    pub finish_lap: u32,
    pub finished: bool,
    /// The last checkpoint result: 0 none, 2 pass, 3 miss (+0x908).
    pub state: u32,
    /// Progress in the current segment, 0..1 (+0x8c8), and the place (+0x8f8).
    pub progress: f64,
    pub place: u32,
    /// A .CPX race's lane (1 or 2) for per-lane checkpoint copies; 0: none.
    pub lane: u32,
    /// A miss against a copy of a split slot, held while the truck is still near any copy (CPX rule).
    pub miss_held: bool,
    /// A network truck whose passes its own machine counts and reports (Community Patch 4's rule): its gates are
    /// still tested here for the pass or miss state, but a pass is not counted.
    pub passes_from_owner: bool,
}

/// One box of a split checkpoint slot: its gate and detector, its heading, and its lane (per-lane copies).
#[derive(Debug, Clone)]
pub struct RaceCheckpointCopy {
    pub gate: SimBox,
    pub detector: SimBox,
    pub psi: f64,
    pub lane: u32,
}

#[derive(Debug, Clone)]
pub struct RaceCheckpoint {
    pub gate: SimBox,
    pub detector: SimBox,
    pub psi: f64,
    /// Community Patch 4 2.0.52.4's split checkpoints (.CPX, OpenMTM2 docs/CP4_ENGINE_UPDATES.md 8.2): 1 "any copy",
    /// the first copy crossed credits the slot; 2 "per lane", a truck is tested against its own lane's copy only.
    /// `copies` then lists every box of the slot (the first is `gate`/`detector`). 0 and None: one box.
    pub split: u8,
    pub copies: Option<Vec<RaceCheckpointCopy>>,
}

/// The race mode `create_race` sets up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RaceKind {
    Circuit,
    Summit,
}

#[derive(Debug, Clone)]
pub struct Race {
    pub trucks: Vec<RaceTruck>,
    pub checkpoints: Vec<RaceCheckpoint>,
    pub course: Vec<CourseSegment>,
    pub laps: u32,
    /// The race clock (0x6f61d8) and the moment of the start (raceStartTime).
    pub clock: f64,
    pub start_time: f64,
    /// The first truck has completed the laps (a Summit Rumble: the round has run out).
    pub over: bool,
    pub difficulty: i32,
    /// Summit Rumble: the scoring state, and the round's length in seconds (§6.3); else None.
    pub summit: Option<Summit>,
    pub round_seconds: f64,
    /// 4x4 Evolution 2's checkpoint rule (EVO2_PHYSICS.md 12, 0x53a150): a gate counts driven through either way, any
    /// speed through it but 0. MTM2 and Evo 1 count it only forwards. Set by the caller from the physics rules.
    pub two_way: bool,
    /// Every truck runs all its laps and the caller ends the race (a .CPX Parallel race); else the first home ends it.
    pub all_finish: bool,
}

fn checkpoint_box(c: &crate::mtm2::world::checkpoints::CheckpointBox) -> SimBox {
    create_box(&c.position, &c.size, 0.0, &c.angles)
}

/// The checkpoints as boxes: gate and detector (§6.2), with the checkpoint's heading.
pub fn race_checkpoints(cps: &[Mtm2Checkpoint]) -> Vec<RaceCheckpoint> {
    cps.iter()
        .map(|c| RaceCheckpoint {
            gate: checkpoint_box(&c.gate),
            detector: checkpoint_box(&c.detector),
            psi: c.gate.angles[2],
            split: 0,
            copies: None,
        })
        .collect()
}

/// A .CPX box's place: its slot, its split mode and its lane.
#[derive(Debug, Clone, Copy, Default, Deserialize)]
pub struct CpxSlot {
    pub slot: usize,
    pub split: u8,
    pub lane: u32,
}

/// The checkpoints of a .CPX race (CP4 2.0.52.4): `cps` the situation's checkpoint boxes in order, `map[i]` box i's
/// slot, split and lane. One checkpoint a slot, in slot order; a slot of several boxes holds them as `copies`.
pub fn race_slot_checkpoints(cps: &[Mtm2Checkpoint], map: &[CpxSlot]) -> Vec<RaceCheckpoint> {
    let boxes = race_checkpoints(cps);
    let mut slots: Vec<Option<RaceCheckpoint>> = Vec::new();
    for (i, b) in boxes.into_iter().enumerate() {
        let Some(m) = map.get(i) else { continue };
        let copy = RaceCheckpointCopy { gate: b.gate.clone(), detector: b.detector.clone(), psi: b.psi, lane: m.lane };
        if slots.len() <= m.slot {
            slots.resize(m.slot + 1, None);
        }
        match &mut slots[m.slot] {
            None => {
                let mut cp = b;
                if m.split != 0 {
                    cp.split = m.split;
                    cp.copies = Some(vec![copy]);
                }
                slots[m.slot] = Some(cp);
            }
            Some(slot) => {
                if let Some(copies) = &mut slot.copies {
                    copies.push(copy);
                }
            }
        }
    }
    slots.into_iter().flatten().collect()
}

/// A box no truck is ever inside: the zone or summit of a Rumble whose level has too few checkpoints.
fn no_box() -> SimBox {
    create_box(&[0.0, -1e9, 0.0], &[0.0; 3], 0.0, &[0.0; 3])
}

/// A race of `players.len()` trucks (`players[i]`: truck i is the player's). `tick_clock` and `calls_per_tick` are
/// the Summit's CP4 tick clock (false and 1 in the TS defaults).
pub fn create_race(
    players: &[bool], checkpoints: Vec<RaceCheckpoint>, course: &[CourseSegment], laps: u32, difficulty: i32,
    kind: RaceKind, tick_clock: bool, calls_per_tick: f64,
) -> Race {
    let trucks = players
        .iter()
        .enumerate()
        .map(|(i, &player)| RaceTruck {
            player,
            checkpoint: 0,
            passed: 0,
            pass_count: 0,
            laps: 0,
            lap_times: Vec::new(),
            race_time: 0.0,
            fastest_lap: 0.0,
            splits: Vec::new(),
            finish_lap: laps,
            finished: false,
            state: 0,
            progress: 0.0,
            place: i as u32 + 1,
            lane: 0,
            miss_held: false,
            passes_from_owner: false,
        })
        .collect();
    // A Rumble's zone and summit are the first two checkpoints' gates; its laps are minutes. Mode 4 never tests
    // checkpoints (§6.3), so a Rumble always scores: a level with one box has a zone and no summit, and one with none
    // neither (an empty box holds nothing).
    let summit = (kind == RaceKind::Summit).then(|| {
        let zone = checkpoints.first().map_or_else(no_box, |c| c.gate.clone());
        let top = checkpoints.get(1).map_or_else(no_box, |c| c.gate.clone());
        create_summit(players.len(), zone, top, tick_clock, calls_per_tick)
    });
    Race {
        trucks,
        checkpoints,
        course: course.to_vec(),
        laps,
        clock: 0.0,
        start_time: COUNTDOWN_S,
        over: false,
        difficulty,
        summit,
        round_seconds: if kind == RaceKind::Summit { laps as f64 * 60.0 } else { 0.0 },
        two_way: false,
        all_finish: false,
    }
}

/// Whether the countdown has run out.
pub fn race_started(race: &Race) -> bool {
    race.clock >= race.start_time
}

/// The checkpoint-mode hull test (§14.24 step 2): the deepest hull point that crossed the box's back face (-z), with
/// its depth and body point; None when none.
pub fn back_face_crossing(s: &Mtm2TruckState, b: &SimBox, dt: f64, two_way: bool) -> Option<(f64, V3)> {
    let (m, bm, half) = (&s.matrix, &b.matrix, &b.half);
    let iv = to_world(m, s.bvel[0], s.bvel[1], s.bvel[2]);
    let lift = to_world(m, 0.0, s.points[2 * 3 + 1] * 0.5, 0.0);
    let rel = [s.pos[0] - b.pos[0], s.pos[1] - b.pos[1], s.pos[2] - b.pos[2]];
    let prev_ref = to_body(
        bm,
        rel[0] - (iv[0] - b.vel[0]) * dt + lift[0],
        rel[1] - (iv[1] - b.vel[1]) * dt + lift[1],
        rel[2] - (iv[2] - b.vel[2]) * dt + lift[2],
    );
    let mut best: Option<(f64, V3)> = None;
    let mut deepest = -9999.0;
    for j in 0..12 {
        let body = s.point(j);
        let w = to_world(m, body[0], body[1], body[2]);
        let cur = to_body(bm, rel[0] + w[0], rel[1] + w[1], rel[2] + w[2]);
        let d = [cur[0] - prev_ref[0], cur[1] - prev_ref[1], cur[2] - prev_ref[2]];
        let l = hypot3(d[0], d[1], d[2]);
        let dir = if l == 0.0 { [0.0, 1.0, 0.0] } else { [d[0] / l, d[1] / l, d[2] / l] };
        let face = nearest_face(half, &prev_ref, &dir, true, &HULL_ORDER);
        // Two-way (Evo 2): the front face (+z) as well as the back.
        let nz = face.map_or(0.0, |f| face_normal(f)[2]);
        if if two_way { nz == 0.0 } else { nz != -1.0 } {
            continue;
        }
        let depth = depth_inside(half, &cur, face.expect("a face"));
        if deepest < depth {
            deepest = depth;
            best = Some((depth, body));
        }
    }
    best.filter(|b| b.0 > 0.0)
}

/// A point's velocity through a box along its axis (+z), box axes.
fn speed_through(s: &Mtm2TruckState, b: &SimBox, pp: &V3) -> f64 {
    let [pr, q, r] = s.rates;
    let v = [
        s.bvel[0] + (r * pp[2] - pr * pp[1]),
        s.bvel[1] + (pr * pp[0] - q * pp[2]),
        s.bvel[2] + (q * pp[1] - r * pp[0]),
    ];
    let w = to_world(&s.matrix, v[0], v[1], v[2]);
    to_body(&b.matrix, w[0], w[1], w[2])[2]
}

/// The ground and the truck's recovery context, for a computer truck that misses a checkpoint.
#[derive(Clone, Copy)]
pub struct Recover<'a> {
    pub ground: &'a dyn Mtm2Ground,
    pub rc: RecoveryContext,
}

/// Truck `i`'s checkpoint test (§14.24); returns 2 on a pass, 3 on a miss, 0 otherwise. `s` and `p` are truck `i`.
pub fn test_checkpoint(
    race: &mut Race, i: usize, s: &mut Mtm2TruckState, p: &Mtm2TruckParams, dt: f64, recover: Option<&Recover<'_>>,
) -> u32 {
    let t = &race.trucks[i];
    let Some(cp) = race.checkpoints.get(t.checkpoint) else { return 0 };
    if t.finished {
        return 0;
    }
    if cp.copies.is_some() && cp.split != 0 {
        return test_split_checkpoint(race, i, s, p, dt, recover);
    }
    let det = &cp.detector;
    let d = hypot3(s.pos[0] - det.pos[0], s.pos[1] - det.pos[1], s.pos[2] - det.pos[2]);
    if !(d < (det.radius + truck_radius(p)) * PRETEST) {
        return 0;
    }
    let two_way = race.two_way;
    let Some((depth, point)) = back_face_crossing(s, det, dt, two_way) else { return 0 };
    let vz = speed_through(s, det, &point);
    if if two_way { vz == 0.0 } else { !(vz > 0.0) } {
        return 0;
    }
    let result = if back_face_crossing(s, &cp.gate, dt, two_way).is_some() { 2 } else { 3 };
    let (gate_pos, psi) = (cp.gate.pos, cp.psi);
    let t = &race.trucks[i];
    if result == 2 && !t.passes_from_owner {
        pass(race, i, depth, vz.abs());
    } else if t.state != 3 && !t.player {
        // As the TS: a pass by a truck whose passes come from its owner falls through to here too.
        if let Some(rec) = recover {
            missed_checkpoint(race.difficulty, s, p, gate_pos, psi, rec);
        }
    }
    race.trucks[i].state = result;
    result
}

/// A split slot (CPX): per lane, the truck's own lane's copy is the checkpoint; any copy, each copy is tested and the
/// first crossed credits the slot. A miss is held while the truck is near any copy, and reported once it is near
/// none.
fn test_split_checkpoint(
    race: &mut Race, i: usize, s: &mut Mtm2TruckState, p: &Mtm2TruckParams, dt: f64, recover: Option<&Recover<'_>>,
) -> u32 {
    let t = &race.trucks[i];
    let cp = &race.checkpoints[t.checkpoint];
    let lane = t.lane;
    let all = cp.copies.as_deref().unwrap_or(&[]);
    let two_way = race.two_way;
    let (mut near, mut missed) = (false, false);
    let mut first: Option<(V3, f64)> = None;
    let mut crossed: Option<(f64, f64)> = None;
    for c in all.iter().filter(|c| cp.split != 2 || c.lane == lane) {
        if first.is_none() {
            first = Some((c.gate.pos, c.psi));
        }
        let det = &c.detector;
        let d = hypot3(s.pos[0] - det.pos[0], s.pos[1] - det.pos[1], s.pos[2] - det.pos[2]);
        if !(d < (det.radius + truck_radius(p)) * PRETEST) {
            continue;
        }
        near = true;
        let Some((depth, point)) = back_face_crossing(s, det, dt, two_way) else { continue };
        let vz = speed_through(s, det, &point);
        if if two_way { vz == 0.0 } else { !(vz > 0.0) } {
            continue;
        }
        if back_face_crossing(s, &c.gate, dt, two_way).is_some() {
            crossed = Some((depth, vz));
            break;
        }
        missed = true;
    }
    if let Some((depth, vz)) = crossed {
        race.trucks[i].miss_held = false;
        if !race.trucks[i].passes_from_owner {
            pass(race, i, depth, vz.abs());
        }
        race.trucks[i].state = 2;
        return 2;
    }
    let t = &mut race.trucks[i];
    if missed {
        t.miss_held = true;
    }
    if t.miss_held && !near {
        t.miss_held = false;
        if let (Some((gate_pos, psi)), true, false, Some(rec)) = (first, t.state != 3, t.player, recover) {
            missed_checkpoint(race.difficulty, s, p, gate_pos, psi, rec);
        }
        race.trucks[i].state = 3;
        return 3;
    }
    0
}

fn pass(race: &mut Race, i: usize, depth: f64, vz: f64) {
    let n_cp = race.checkpoints.len();
    let crossed = race.clock - race.start_time - depth / vz;
    let t = &mut race.trucks[i];
    if t.pass_count < SEGMENT_CAP {
        t.pass_count += 1;
    }
    let before = t.splits.iter().fold(0.0, |a, x| a + x);
    t.splits.push(crossed - before - t.race_time);
    t.checkpoint += 1;
    t.passed = t.laps as usize * n_cp + t.checkpoint;
    if t.checkpoint < n_cp {
        return;
    }
    // The lap closes.
    let lap = t.splits.iter().fold(0.0, |a, x| a + x);
    t.race_time += lap;
    t.lap_times.push(lap);
    if lap != 0.0 && (t.fastest_lap == 0.0 || lap < t.fastest_lap) {
        t.fastest_lap = lap;
    }
    t.laps += 1;
    t.splits.clear();
    t.checkpoint = 0;
    finish_lap(race, i);
}

/// After a lap closes (`0x52ee50`): the first to complete the laps ends the race (§14.24).
fn finish_lap(race: &mut Race, i: usize) {
    // A Parallel race (CP4 2.0.52.4): every truck runs its laps; the caller ends the race.
    if race.all_finish {
        if race.trucks[i].laps >= race.laps {
            race.trucks[i].finished = true;
        }
        return;
    }
    if !race.over && race.trucks[i].laps >= race.laps {
        race.over = true;
        let laps = race.laps;
        for o in race.trucks.iter_mut() {
            o.finish_lap = (o.laps + 1).min(laps);
        }
        race.trucks[i].finish_lap = race.trucks[i].laps;
    }
    let t = &mut race.trucks[i];
    if t.laps >= t.finish_lap {
        t.finished = true;
    }
}

/// A CPU truck that missed its checkpoint (§14.24): put back on it (Professional) or lifted.
fn missed_checkpoint(
    difficulty: i32, s: &mut Mtm2TruckState, p: &Mtm2TruckParams, gate_pos: V3, psi: f64, recover: &Recover<'_>,
) {
    // `pro_lift` (a port's choice, not the game's) sends the helicopter on Professional too.
    if difficulty == 2 && !recover.rc.pro_lift && !recover.rc.missed_lift {
        s.pos[0] = gate_pos[0];
        s.pos[1] += 10.0;
        s.pos[2] = gate_pos[2];
        s.bvel = [0.0; 3];
        s.rates = [0.0; 3];
        s.euler = [0.0, 0.0, psi];
        // 20 ft back along the checkpoint's axis.
        s.pos[0] -= psi.sin() * 20.0;
        s.pos[2] -= psi.cos() * 20.0;
    } else {
        s.heli_timer = -6.0;
        let contacts = s.contact_count;
        lift_off(s, p, recover.ground, &recover.rc, contacts);
    }
}

/// Progress in the current segment (+0x8c8, §14.24): 1 minus the share left, measured from the hull's front point,
/// or its rear point while passing.
pub fn segment_progress(s: &Mtm2TruckState, p: &Mtm2TruckParams, course: &[CourseSegment], difficulty: i32) -> f64 {
    let Some(seg) = course.get(s.ap.segment) else { return 0.0 };
    let z1 = p.scrape_points.get(if s.ap.side != 0.0 { 10 } else { 0 }).map_or(0.0, |sp| sp[2]);
    let pos = s.pos;
    let f = match seg {
        CourseSegment::Arc(a) => {
            let theta = heading_of(pos[0] - a.centre[0], pos[2] - a.centre[2]);
            (a.radius * wrap_game(a.exit_angle - theta) - z1) / (a.radius * wrap_game(a.exit_angle - a.entry_angle))
        }
        CourseSegment::Straight(st) => {
            let to_end = hypot3(st.end[0] - pos[0], st.end[1] - pos[1], st.end[2] - pos[2]);
            let length = hypot3(st.end[0] - st.start[0], st.end[1] - st.start[1], st.end[2] - st.start[2]);
            if length == 0.0 { 0.0 } else { (to_end - z1 / autopilot_gain(difficulty)) / length }
        }
    };
    1.0 - f
}

/// How far from its segment's line a truck may stray, feet, and how far past its end, as a share of it
/// (`0x486630`).
pub const OFF_COURSE_FT: f64 = 160.0;
pub const OFF_COURSE_PAST: f64 = 1.1;

/// The off-course re-pick (§14.24, `0x486630`): a truck more than 160 ft from its segment's line, or more than 10%
/// past its end, is put on the arc whose centre is nearest it (x, z), then on the straight before or after that arc
/// when its progress there is below 0 or above 1. The segments it moves by count as passed. Returns whether the
/// segment changed.
pub fn off_course_repick(
    s: &mut Mtm2TruckState, p: &Mtm2TruckParams, course: &[CourseSegment], difficulty: i32, reversed: bool,
) -> bool {
    let Some(seg) = course.get(s.ap.segment) else { return false };
    let (sp, ep): (V3, V3) = match seg {
        CourseSegment::Arc(a) => (
            [a.centre[0] + a.entry_angle.sin() * a.radius, 0.0, a.centre[2] + a.entry_angle.cos() * a.radius],
            [a.centre[0] + a.exit_angle.sin() * a.radius, 0.0, a.centre[2] + a.exit_angle.cos() * a.radius],
        ),
        CourseSegment::Straight(st) => (st.start, st.end),
    };
    let (dx, dz) = (ep[0] - sp[0], ep[2] - sp[2]);
    let len = dx.hypot(dz);
    let (px, pz) = (s.pos[0] - sp[0], s.pos[2] - sp[2]);
    let off = if len == 0.0 { 999999.0 } else { (px * dz - pz * dx).abs() / len };
    let along = if len == 0.0 { 0.0 } else { (px * dx + pz * dz) / (len * len) };
    if !(off > OFF_COURSE_FT || along > OFF_COURSE_PAST) {
        return false;
    }
    let mut pick = s.ap.segment;
    let mut best = 999999.0;
    for (i, c) in course.iter().enumerate() {
        let CourseSegment::Arc(a) = c else { continue };
        let d = (s.pos[0] - a.centre[0]).hypot(s.pos[2] - a.centre[2]);
        if d < best {
            best = d;
            pick = i;
        }
    }
    let before = s.ap.segment;
    if pick != before {
        s.ap.segment = pick;
        let progress = segment_progress(s, p, course, difficulty);
        let n = course.len();
        if progress < 0.0 {
            pick = if reversed { (pick + 1) % n } else { (pick + n - 1) % n };
        } else if progress > 1.0 {
            pick = next_segment_index(course, pick, reversed);
        }
        s.ap.segment = pick;
        s.ap.segments_passed += pick as i64 - before as i64;
    }
    s.ap.segment != before
}

/// Whether `b` is ahead of `a` in the race order (§14.24); `sa`, `sb` their segments passed.
fn ahead(race: &Race, a: &RaceTruck, b: &RaceTruck, sa: i64, sb: i64) -> bool {
    if a.laps >= race.laps {
        return b.laps >= race.laps && b.race_time < a.race_time;
    }
    if b.laps >= race.laps || a.passed < b.passed {
        return true;
    }
    if a.passed != b.passed {
        return false;
    }
    sa < sb || (sa == sb && a.progress < b.progress)
}

/// The places of every truck (+0x8f8). `trucks` are the race's trucks, in its order.
pub fn race_order<T: TrafficTruck>(race: &mut Race, trucks: &[T]) {
    let n = race.trucks.len();
    let mut places = vec![0u32; n];
    for (i, place) in places.iter_mut().enumerate() {
        let mut pl = 1;
        for j in 0..n {
            let (sa, sb) = (trucks[i].state().ap.segments_passed, trucks[j].state().ap.segments_passed);
            if j != i && ahead(race, &race.trucks[i], &race.trucks[j], sa, sb) {
                pl += 1;
            }
        }
        *place = pl;
    }
    for (t, pl) in race.trucks.iter_mut().zip(places) {
        t.place = pl;
    }
}

/// The ground and each truck's recovery context, for the race tick's missed checkpoints.
pub struct RaceRecover<'a> {
    pub ground: &'a dyn Mtm2Ground,
    pub rc: &'a dyn Fn(usize, &RaceTruck) -> RecoveryContext,
}

/// The race tick (§14.24), after the trucks have stepped: checkpoints, segments and progress for each truck, then
/// the order and the clock. `ap` is the trucks' autopilot context (its course). `trucks` are the race's trucks, in
/// its order.
pub fn race_tick<T: TrafficTruck>(
    race: &mut Race, trucks: &mut [T], dt: f64, ap: &AutopilotContext<'_>, recover: Option<&RaceRecover<'_>>,
) {
    if race_started(race) {
        let ap_course = oriented_course(ap.course, ap.reversed).into_owned();
        let race_course = oriented_course(&race.course, ap.reversed).into_owned();
        for i in 0..race.trucks.len() {
            let (s, p) = trucks[i].parts_mut();
            if race.summit.is_none() {
                let rec = recover.map(|r| Recover { ground: r.ground, rc: (r.rc)(i, &race.trucks[i]) });
                test_checkpoint(race, i, s, p, dt, rec.as_ref());
            }
            off_course_repick(s, p, &ap_course, race.difficulty, ap.reversed);
            if let Some(seg) = race_course.get(s.ap.segment) {
                let eta = segment_eta(s, p, seg, ap.height);
                s.ap.eta += (eta - s.ap.eta) * dt * 0.75;
            }
            let t = &race.trucks[i];
            let any_player = race.trucks.iter().any(|o| o.player);
            let player_first = race.trucks.iter().any(|o| o.player && o.place == 1);
            let ctx = AutopilotContext {
                place: Some(t.place as f64),
                rubber_band: !t.player && !player_first && any_player,
                ..*ap
            };
            advance_autopilot_segment(s, &ctx, Some(p));
            let progress = segment_progress(s, p, &race_course, race.difficulty);
            s.ap.progress = progress;
            race.trucks[i].progress = progress;
        }
        if race.summit.is_some() {
            summit_round(race, trucks, dt);
        } else {
            race_order(race, trucks);
        }
    }
    race.clock += dt;
}

/// A Summit Rumble tick (§6.3): the scores, the places by score, and the end of the round.
fn summit_round<T: TrafficTruck>(race: &mut Race, trucks: &[T], dt: f64) {
    let positions: Vec<[f64; 3]> = trucks.iter().take(race.trucks.len()).map(|t| t.state().pos).collect();
    let summit = race.summit.as_mut().expect("a Rumble");
    summit_tick(summit, &positions, dt);
    let n = race.trucks.len();
    for i in 0..n {
        let mut place = 1;
        for j in 0..n {
            let (sa, sb) = (summit.trucks[i].score, summit.trucks[j].score);
            if sb > sa || (sb == sa && j < i) {
                place += 1;
            }
        }
        race.trucks[i].place = place;
    }
    let over = if summit.ticks {
        summit.elapsed_ticks >= race.round_seconds * SUMMIT_TICKS_PER_SECOND
    } else {
        race.clock + dt - race.start_time >= race.round_seconds
    };
    if over {
        race.over = true;
        for t in race.trucks.iter_mut() {
            t.finished = true;
        }
    }
}
