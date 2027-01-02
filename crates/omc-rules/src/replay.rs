//! Instant replay, ported from OpenMTM2 `src/game/replay.js` (MONSTER_EXE_ANALYSIS.md section 11, Demo.c): the
//! recorder that runs through a race and the playback that interpolates it. The file format (`.rpl`) is OpenPhotex's
//! (`openphotex::mtm::replay`, `parse_mtm_replay` and `write_mtm_replay`).
//!
//! The game records every 0x4000 ticks (a quarter second) into a ring of 2240 records: a record for each truck, and
//! one for each object that moved since the last frame. The port keeps the last hour (`REPLAY_KEEP_SECONDS`), each frame
//! packed in f32s as the JS packs them in typed arrays, and takes the trucks four times as often
//! (`REPLAY_SAMPLE_TICKS`, 16 Hz): every fourth frame is the game's record, the three between are samples, which a file
//! carries after its counted records where the games never read. `ring_replay` cuts a replay to the game's 2240
//! records, for a file MTM2 itself can play. How far each top-crush car is crushed is kept in OpenPhotex's crush block,
//! and which parts of a destructible truck are off or hanging in its parts block (the loose ones are not in a replay).
//! Playback runs a smooth curve through the frames (Catmull-Rom), so a jump is an arc, not straight chords.

use openphotex::mtm::replay::{
    MtmReplay, MtmReplayCrush, MtmReplayParts, MtmReplayPenalty, MtmReplayRecord, MtmReplaySample, MtmReplayVehicle, REPLAY_FRAME_TICKS,
    REPLAY_PENALTIES_MAX, REPLAY_RING_RECORDS, REPLAY_TICKS_PER_SECOND,
};
use crate::catalog::CatalogTruck;
use crate::truck_files::{is_tr2_file, listed_truck, trk_twin};
use crate::truck_parts::PartsState;
use openphotex_sim::mtm2::{euler_to_matrix, zone_level, DAMAGE_ZONES};
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::f64::consts::PI;

const TPS: f64 = REPLAY_TICKS_PER_SECOND as f64;
/// A record of the game's: a quarter second.
pub const FRAME_SECONDS: f64 = REPLAY_FRAME_TICKS as f64 / TPS;
/// The port's frame interval: 0x1000 ticks, 16 Hz, four frames to a record of the game's.
pub const REPLAY_SAMPLE_TICKS: u64 = REPLAY_FRAME_TICKS as u64 / 4;
/// How much of a race the recorder keeps, seconds.
pub const REPLAY_KEEP_SECONDS: f64 = 3600.0;
/// The playback speeds the VCR steps through: slow, normal, then fast, forward and back.
pub const RATES: [f64; 6] = [0.25, 0.5, 1.0, 2.0, 4.0, 8.0];
/// A damage the replay shows is pushed in this many times when it appears (the game pushes on every contact step).
pub const DENT_STEPS: u32 = 6;

/// A truck record packed: ipos 3, bvel 3, angles 3, rates 3, steering 2, tires 4, throttle, brakes 2, course, damage, gear.
const VEHICLE_FLOATS: usize = 24;
/// A moved object packed: its number, ipos 3, angles 3.
const OBJECT_FLOATS: usize = 7;
/// A sample packed: ipos 3, angles 3, steering 2, tires 4, throttle, speed.
const SAMPLE_FLOATS: usize = 14;

/// A truck as the recorder takes it (worker/sim-worker.js `snapshot`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TruckSnap {
    pub pos: [f64; 3],
    pub euler: [f64; 3],
    pub bvel: [f64; 3],
    pub rates: [f64; 3],
    pub steer: f64,
    pub rear_steer: f64,
    /// The four tires' angles.
    pub tires: [f64; 4],
    pub throttle: f64,
    pub brake_front: f64,
    pub brake_rear: f64,
    pub gear: i32,
    pub course: usize,
}

/// An object the simulation moved this reply.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MovedBox {
    pub sit_index: i64,
    pub pos: [f64; 3],
    pub euler: [f64; 3],
}

/// What a recording is of.
#[derive(Debug, Clone, PartialEq)]
pub struct RecorderConfig {
    /// The SIT's file name, lower case ("tpark.sit").
    pub level: String,
    pub weather: f64,
    pub detail_level: f64,
    pub vehicles: Vec<MtmReplayVehicle>,
    pub originals: Vec<[f64; 6]>,
    /// The game's box table as SIT box indexes (track-build.js `replayBoxes`): the file's object numbers count it; a box
    /// outside it is not recorded. None: an object's number is its SIT index.
    pub boxes: Option<Vec<usize>>,
    pub keep_seconds: f64,
}

impl Default for RecorderConfig {
    fn default() -> Self {
        RecorderConfig {
            level: String::new(),
            weather: 0.0,
            detail_level: 2.0,
            vehicles: Vec::new(),
            originals: Vec::new(),
            boxes: None,
            keep_seconds: REPLAY_KEEP_SECONDS,
        }
    }
}

struct Frame {
    time: u64,
    trucks: usize,
    full: bool,
    vehicles: Vec<f32>,
    objects: Vec<f32>,
}

#[derive(Debug, Clone, Copy)]
struct Change {
    time: u64,
    key: usize,
    value: f64,
}

/// The recorder: `update` on every simulation reply, `build` for the replay to play or save (`createReplayRecorder`).
pub struct ReplayRecorder {
    config: RecorderConfig,
    number_of: Option<HashMap<i64, usize>>,
    frames: VecDeque<Frame>,
    /// The objects moved since the last full frame, in the order first moved.
    moved: Vec<MovedBox>,
    crush_changes: Vec<Change>,
    crush_now: Vec<f64>,
    penalty_changes: Vec<Change>,
    penalty_now: Vec<f64>,
    /// Each change of a destructible truck's parts, and as they are.
    part_changes: Vec<MtmReplayParts>,
    parts_now: Vec<PartsState>,
    next: u64,
    next_full: u64,
}

fn put(out: &mut [f32], o: usize, v: &[f64]) {
    for (k, x) in v.iter().enumerate() {
        out[o + k] = *x as f32;
    }
}

fn take<const N: usize>(a: &[f32], o: usize) -> [f64; N] {
    std::array::from_fn(|k| a[o + k] as f64)
}

impl ReplayRecorder {
    pub fn new(config: RecorderConfig) -> ReplayRecorder {
        let number_of = config.boxes.as_ref().map(|b| b.iter().enumerate().map(|(n, &s)| (s as i64, n)).collect());
        ReplayRecorder {
            config,
            number_of,
            frames: VecDeque::new(),
            moved: Vec::new(),
            crush_changes: Vec::new(),
            crush_now: Vec::new(),
            penalty_changes: Vec::new(),
            penalty_now: Vec::new(),
            part_changes: Vec::new(),
            parts_now: Vec::new(),
            next: REPLAY_SAMPLE_TICKS,
            next_full: REPLAY_FRAME_TICKS as u64,
        }
    }

    pub fn config(&self) -> &RecorderConfig {
        &self.config
    }

    /// Frames kept (full and samples).
    pub fn frame_count(&self) -> usize {
        self.frames.len()
    }

    /// The destructible trucks' parts at `time` (`update`'s `parts`), each change kept.
    pub fn note_parts(&mut self, time: f64, parts: &[Option<PartsState>]) {
        let ticks = (time * TPS).round().max(0.0);
        for (number, state) in parts.iter().enumerate() {
            if self.parts_now.len() <= number {
                self.parts_now.resize(number + 1, PartsState::default());
            }
            let Some(state) = state.filter(|s| *s != self.parts_now[number]) else { continue };
            self.parts_now[number] = state;
            self.part_changes.push(MtmReplayParts { time: ticks, number: number as f64, off: state.off, hanging: state.hanging });
        }
    }

    /// `time` is the simulation's seconds; `poses` each truck's snapshot; `boxes` the objects that moved in this reply;
    /// `damage(i)` a truck's damage code; `crush` each top-crush car's share; `penalties` each truck's wall penalty total
    /// in ms (a Parallel race).
    pub fn update(&mut self, time: f64, poses: &[TruckSnap], boxes: &[MovedBox], damage: &dyn Fn(usize) -> u32, crush: Option<&[f64]>, penalties: Option<&[f64]>) {
        for b in boxes {
            if self.number_of.as_ref().is_some_and(|m| !m.contains_key(&b.sit_index)) {
                continue;
            }
            match self.moved.iter_mut().find(|m| m.sit_index == b.sit_index) {
                Some(m) => *m = *b,
                None => self.moved.push(*b),
            }
        }
        let ticks = (time * TPS).round().max(0.0) as u64;
        for (slot, &total) in penalties.unwrap_or(&[]).iter().enumerate() {
            if self.penalty_now.len() <= slot {
                self.penalty_now.resize(slot + 1, 0.0);
            }
            if total == self.penalty_now[slot] || self.penalty_changes.len() >= REPLAY_PENALTIES_MAX {
                continue;
            }
            self.penalty_now[slot] = total;
            self.penalty_changes.push(Change { time: ticks, key: slot, value: total });
        }
        // A crush only grows, step by step: kept when it has grown by a hundredth since the last kept, or reached the end.
        for (car, &share) in crush.unwrap_or(&[]).iter().enumerate() {
            if self.crush_now.len() <= car {
                self.crush_now.resize(car + 1, 0.0);
            }
            let was = self.crush_now[car];
            if share.is_nan() || share <= was || (share - was < 0.01 && share < 1.0) {
                continue;
            }
            self.crush_now[car] = share;
            self.crush_changes.push(Change { time: ticks, key: car, value: share });
        }
        if ticks < self.next {
            return;
        }
        self.next = ticks - ticks % REPLAY_SAMPLE_TICKS + REPLAY_SAMPLE_TICKS;
        if ticks < self.next_full {
            // A sample between the game's records: the trucks only.
            let mut v = vec![0f32; poses.len() * SAMPLE_FLOATS];
            for (i, c) in poses.iter().enumerate() {
                let o = i * SAMPLE_FLOATS;
                put(&mut v, o, &c.pos);
                put(&mut v, o + 3, &c.euler);
                put(&mut v, o + 6, &[c.steer, c.rear_steer]);
                put(&mut v, o + 8, &c.tires);
                put(&mut v, o + 12, &[c.throttle, (c.bvel[0] * c.bvel[0] + c.bvel[1] * c.bvel[1] + c.bvel[2] * c.bvel[2]).sqrt()]);
            }
            self.frames.push_back(Frame { time: ticks, trucks: poses.len(), full: false, vehicles: v, objects: Vec::new() });
            return;
        }
        self.next_full = ticks - ticks % REPLAY_FRAME_TICKS as u64 + REPLAY_FRAME_TICKS as u64;
        let mut v = vec![0f32; poses.len() * VEHICLE_FLOATS];
        for (i, c) in poses.iter().enumerate() {
            let o = i * VEHICLE_FLOATS;
            put(&mut v, o, &c.pos);
            put(&mut v, o + 3, &c.bvel);
            put(&mut v, o + 6, &c.euler);
            put(&mut v, o + 9, &c.rates);
            put(&mut v, o + 12, &[c.steer, c.rear_steer]);
            put(&mut v, o + 14, &c.tires);
            put(&mut v, o + 18, &[c.throttle, c.brake_front, c.brake_rear, c.course as f64, damage(i) as f64, c.gear as f64]);
        }
        let mut objects = vec![0f32; self.moved.len() * OBJECT_FLOATS];
        for (k, b) in self.moved.iter().enumerate() {
            let o = k * OBJECT_FLOATS;
            let number = match &self.number_of {
                Some(m) => m[&b.sit_index] as f64,
                None => b.sit_index as f64,
            };
            put(&mut objects, o, &[number]);
            put(&mut objects, o + 1, &b.pos);
            put(&mut objects, o + 4, &b.euler);
        }
        self.moved.clear();
        self.frames.push_back(Frame { time: ticks, trucks: poses.len(), full: true, vehicles: v, objects });
        // The oldest frames go once the recording is longer than it keeps.
        let keep = (self.config.keep_seconds * TPS) as u64;
        while self.frames.len() > 1 && ticks - self.frames[0].time > keep {
            self.frames.pop_front();
        }
    }

    /// The replay; `last_seconds` keeps only that much of its end (the pause menu's instant replay).
    pub fn build(&self, last_seconds: Option<f64>) -> MtmReplay {
        let from = match (last_seconds, self.frames.back()) {
            (Some(s), Some(last)) => last.time as f64 - s * TPS,
            _ => f64::NEG_INFINITY,
        };
        let mut records = Vec::new();
        let mut samples = Vec::new();
        for frame in self.frames.iter().filter(|f| f.time as f64 >= from) {
            let time = frame.time as f64;
            if !frame.full {
                for i in 0..frame.trucks {
                    let o = i * SAMPLE_FLOATS;
                    let a = &frame.vehicles;
                    samples.push(MtmReplaySample {
                        time,
                        number: i as f64,
                        ipos: take(a, o),
                        angles: take(a, o + 3),
                        steering: take(a, o + 6),
                        tires: take(a, o + 8),
                        throttle: a[o + 12] as f64,
                        speed: a[o + 13] as f64,
                    });
                }
                continue;
            }
            for i in 0..frame.trucks {
                let o = i * VEHICLE_FLOATS;
                let a = &frame.vehicles;
                records.push(MtmReplayRecord {
                    kind: 0,
                    time,
                    ipos: take(a, o),
                    bvel: take(a, o + 3),
                    angles: take(a, o + 6),
                    rates: take(a, o + 9),
                    number: i as f64,
                    steering: Some(take(a, o + 12)),
                    tires: Some(take(a, o + 14)),
                    throttle: Some(a[o + 18] as f64),
                    brake_front: Some(a[o + 19] as f64),
                    brake_rear: Some(a[o + 20] as f64),
                    course: Some(a[o + 21] as f64),
                    damage_code: Some(a[o + 22] as f64),
                    gear: Some(a[o + 23] as f64),
                });
            }
            for o in (0..frame.objects.len()).step_by(OBJECT_FLOATS) {
                let a = &frame.objects;
                records.push(MtmReplayRecord {
                    kind: 1,
                    time,
                    ipos: take(a, o + 1),
                    bvel: [0.0; 3],
                    angles: take(a, o + 4),
                    rates: [0.0; 3],
                    number: a[o] as f64,
                    steering: None,
                    tires: None,
                    throttle: None,
                    brake_front: None,
                    brake_rear: None,
                    course: None,
                    damage_code: None,
                    gear: None,
                });
            }
        }
        let first = records.first().map(|r| r.time).unwrap_or(if from.is_finite() { from } else { 0.0 });
        // The crush from where the replay starts: each car's share then, and every change after it.
        let (crush_before, crush_after) = split_changes(&self.crush_changes, first);
        let mut crush: Vec<MtmReplayCrush> = crush_before.into_iter().map(|(car, share)| MtmReplayCrush { time: first, car: car as f64, share }).collect();
        crush.extend(crush_after.iter().map(|c| MtmReplayCrush { time: c.time as f64, car: c.key as f64, share: c.value }));
        // The penalties: each truck's total where the replay starts, then the changes.
        let (pen_before, pen_after) = split_changes(&self.penalty_changes, first);
        let mut penalties: Vec<MtmReplayPenalty> =
            pen_before.into_iter().filter(|(_, ms)| *ms > 0.0).map(|(slot, total_ms)| MtmReplayPenalty { time: first, slot: slot as f64, total_ms }).collect();
        penalties.extend(pen_after.iter().map(|p| MtmReplayPenalty { time: p.time as f64, slot: p.key as f64, total_ms: p.value }));
        let parts = parts_from(&self.part_changes, first);
        MtmReplay {
            level: self.config.level.clone(),
            weather: self.config.weather,
            detail_level: self.config.detail_level,
            vehicles: self.config.vehicles.clone(),
            objects: self.config.originals.clone(),
            records,
            samples: (!samples.is_empty()).then_some(samples),
            crush: (!crush.is_empty()).then_some(crush),
            penalties: (!penalties.is_empty()).then_some(penalties),
            parts: (!parts.is_empty()).then_some(parts),
        }
    }
}

/// The changes of trucks' parts from `time` on, each truck's state as it stood then stamped at it, none when it was whole
/// (`partsFrom`).
fn parts_from(changes: &[MtmReplayParts], time: f64) -> Vec<MtmReplayParts> {
    let mut before: Vec<MtmReplayParts> = Vec::new();
    for c in changes.iter().filter(|c| c.time < time) {
        match before.iter_mut().find(|b| b.number == c.number) {
            Some(b) => *b = c.clone(),
            None => before.push(c.clone()),
        }
    }
    before.into_iter().filter(|c| c.off != 0 || c.hanging != 0).map(|c| MtmReplayParts { time, ..c }).chain(changes.iter().filter(|c| c.time >= time).cloned()).collect()
}

/// A replay for the game itself, which knows no `.TR2` (`classicTrucks`): each destructible truck by its `.TRK` twin.
/// None when one has none in the catalogue's `trucks`: the game could not load it.
pub fn classic_trucks(mut replay: MtmReplay, trucks: &[CatalogTruck]) -> Option<MtmReplay> {
    for v in &mut replay.vehicles {
        if is_tr2_file(&v.truck) {
            listed_truck(trucks, &v.truck).filter(|t| t.twin)?;
            v.truck = trk_twin(&v.truck);
        }
    }
    Some(replay)
}

/// The last value of each key before `first` (in the order each key first came), and the changes from `first` on.
fn split_changes(changes: &[Change], first: f64) -> (Vec<(usize, f64)>, Vec<Change>) {
    let mut before: Vec<(usize, f64)> = Vec::new();
    let mut after = Vec::new();
    for c in changes {
        if (c.time as f64) < first {
            match before.iter_mut().find(|(k, _)| *k == c.key) {
                Some(b) => b.1 = c.value,
                None => before.push((c.key, c.value)),
            }
        } else {
            after.push(*c);
        }
    }
    (before, after)
}

/// A replay cut to the game's ring (MONSTER_EXE_ANALYSIS.md section 11): its newest whole frames, no more than 2240
/// records, so Monster Truck Madness 2 and Community Patch 3 can play the file (`ringReplay`).
pub fn ring_replay(replay: &MtmReplay) -> MtmReplay {
    let mut counts: HashMap<u64, usize> = HashMap::new();
    for r in &replay.records {
        *counts.entry(r.time.to_bits()).or_default() += 1;
    }
    let times: BTreeSet<OrdF64> = replay.records.iter().map(|r| OrdF64(r.time)).collect();
    let mut kept = 0;
    let mut from = times.iter().next_back().map(|t| t.0).unwrap_or(0.0);
    for t in times.iter().rev() {
        let n = counts[&t.0.to_bits()];
        if kept + n > REPLAY_RING_RECORDS {
            break;
        }
        kept += n;
        from = t.0;
    }
    let mut out = replay.clone();
    out.records.retain(|r| r.time >= from);
    if let Some(s) = out.samples.as_mut() {
        s.retain(|p| p.time >= from);
    }
    if let Some(crush) = &replay.crush {
        let mut before: Vec<(f64, f64)> = Vec::new();
        for c in crush.iter().filter(|c| c.time < from) {
            match before.iter_mut().find(|(car, _)| *car == c.car) {
                Some(b) => b.1 = c.share,
                None => before.push((c.car, c.share)),
            }
        }
        let mut cut: Vec<MtmReplayCrush> = before.into_iter().map(|(car, share)| MtmReplayCrush { time: from, car, share }).collect();
        cut.extend(crush.iter().filter(|c| c.time >= from).cloned());
        out.crush = Some(cut);
    }
    if let Some(parts) = &replay.parts {
        out.parts = Some(parts_from(parts, from));
    }
    out
}

/// A copy of a race replay with only its human-driven truck (`slot`, 0 for the player's in a race recording) kept,
/// as the Hall of Fame stores one when Options' Save Hall of Fame replays is on: the truck is vehicle 0 of a
/// one-vehicle replay, and the moved track objects and top-crush states remain so the run plays on its own track.
/// Samples and Parallel penalties are filtered to that truck too; `None` when the replay has no such vehicle.
pub fn human_truck_replay(replay: &MtmReplay, slot: usize) -> Option<MtmReplay> {
    let vehicle = replay.vehicles.get(slot)?.clone();
    let mut out = replay.clone();
    out.vehicles = vec![vehicle];
    out.records = replay
        .records
        .iter()
        .filter_map(|r| {
            if r.kind != 0 {
                return Some(r.clone());
            }
            if r.number.max(0.0) as usize != slot {
                return None;
            }
            let mut truck = r.clone();
            truck.number = 0.0;
            Some(truck)
        })
        .collect();
    out.samples = replay.samples.as_ref().map(|samples| {
        samples
            .iter()
            .filter(|p| p.number.max(0.0) as usize == slot)
            .map(|p| MtmReplaySample { number: 0.0, ..p.clone() })
            .collect::<Vec<_>>()
    }).filter(|samples| !samples.is_empty());
    out.penalties = replay.penalties.as_ref().map(|penalties| {
        penalties
            .iter()
            .filter(|p| p.slot.max(0.0) as usize == slot)
            .map(|p| MtmReplayPenalty { slot: 0.0, ..p.clone() })
            .collect::<Vec<_>>()
    }).filter(|penalties| !penalties.is_empty());
    Some(out)
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct OrdF64(f64);
impl Eq for OrdF64 {}
impl PartialOrd for OrdF64 {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for OrdF64 {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        self.0.total_cmp(&o.0)
    }
}

fn lerp(a: f64, b: f64, k: f64) -> f64 {
    a + (b - a) * k
}
/// The shortest way round from `a` to `b`.
fn lerp_angle(a: f64, b: f64, k: f64) -> f64 {
    a + ((((b - a) % (2.0 * PI)) + 3.0 * PI) % (2.0 * PI) - PI) * k
}
/// The short way from `r` to `a`: `a` moved by whole turns to lie within half a turn of `r`.
fn near_angle(a: f64, r: f64) -> f64 {
    r + ((((a - r) % (2.0 * PI)) + 3.0 * PI) % (2.0 * PI) - PI)
}

/// The copy of `pos` nearest `to` in a world of `world_ft` that wraps (shared/scene-frame.js `nearestCopy`).
pub fn nearest_copy(pos: [f64; 3], to: [f64; 3], world_ft: f64) -> [f64; 3] {
    let shift = |v: f64, r: f64| {
        let d = ((v - r + world_ft / 2.0) % world_ft + world_ft) % world_ft - world_ft / 2.0;
        d - (v - r)
    };
    [pos[0] + shift(pos[0], to[0]), pos[1], pos[2] + shift(pos[2], to[2])]
}

/// The curve from `p1` (at `t1`) to `p2` (at `t2`) at the share `k`, a cubic Hermite whose slope at each end is taken
/// from the neighbours either side: Catmull-Rom for unevenly spaced frames. At an end of the recording the slope is the
/// straight line's, so two frames give a straight line.
#[allow(clippy::too_many_arguments)]
pub fn curve(p0: f64, t0: f64, p1: f64, t1: f64, p2: f64, t2: f64, p3: f64, t3: f64, k: f64) -> f64 {
    let h = t2 - t1;
    if h.is_nan() || h <= 0.0 {
        return p1;
    }
    let m1 = if t2 > t0 { (p2 - p0) / (t2 - t0) } else { (p2 - p1) / h };
    let m2 = if t3 > t1 { (p3 - p1) / (t3 - t1) } else { (p2 - p1) / h };
    let k2 = k * k;
    let k3 = k2 * k;
    (2.0 * k3 - 3.0 * k2 + 1.0) * p1 + (k3 - 2.0 * k2 + k) * h * m1 + (-2.0 * k3 + 3.0 * k2) * p2 + (k3 - k2) * h * m2
}

/// A record as playback reads it: a full record, or a sample with what it lacks from the record before it.
#[derive(Debug, Clone, Copy)]
struct Rec {
    ipos: [f64; 3],
    angles: [f64; 3],
    steering: [f64; 2],
    tires: [f64; 4],
    throttle: f64,
    bvel: [f64; 3],
    brake_front: f64,
    brake_rear: f64,
    course: f64,
    damage: f64,
    gear: f64,
}

#[derive(Debug, Clone, Copy)]
struct Entry {
    t: f64,
    rec: Rec,
}

/// A truck as playback gives it (the shape the renderer and the sound take).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayedTruck {
    pub pos: [f64; 3],
    pub matrix: [f64; 9],
    pub euler: [f64; 3],
    pub tires: [f64; 4],
    pub steer: f64,
    pub rear_steer: f64,
    pub gear: i32,
    pub course: usize,
    pub speed: f64,
    pub throttle: f64,
    /// Body-forward speed (ft/s) and the brakes, for the sound: the full records keep them, the samples do not.
    pub forward: f64,
    pub brake: f64,
}

/// A moved object at a moment of the film.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayedObject {
    pub sit_index: i64,
    pub pos: [f64; 3],
    pub matrix: [f64; 9],
}

/// A moment of the film.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PlayedFrame {
    pub trucks: Vec<Option<PlayedTruck>>,
    pub damage: Vec<u32>,
    pub objects: Vec<PlayedObject>,
    /// Each top-crush car's share, or None when the file has none.
    pub crush: Option<Vec<f64>>,
    /// Which of each truck's destructible parts are off and hanging; a truck the file says nothing of is whole.
    pub parts: Vec<PartsState>,
}

/// Playback of a parsed replay (`createPlayback`). `duration` is its length in seconds.
pub struct Playback {
    pub duration: f64,
    pub vehicle_count: usize,
    vehicles: Vec<Option<Vec<Entry>>>,
    objects: Vec<(i64, Vec<Entry>)>,
    crushes: Vec<MtmReplayCrush>,
    crush_cars: usize,
    part_changes: Vec<MtmReplayParts>,
    first_ticks: f64,
    world_ft: f64,
}

fn between(list: &[Entry], t: f64) -> (usize, usize, f64, usize, usize) {
    let n = list.len();
    if t <= list[0].t {
        return (0, 0, 0.0, 0, 0);
    }
    if t >= list[n - 1].t {
        return (n - 1, n - 1, 0.0, n - 1, n - 1);
    }
    let (mut lo, mut hi) = (0, n - 1);
    while hi - lo > 1 {
        let mid = (lo + hi) >> 1;
        if list[mid].t <= t {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    (lo, hi, (t - list[lo].t) / (list[hi].t - list[lo].t), lo.saturating_sub(1), (hi + 1).min(n - 1))
}

fn matrix_of(angles: [f64; 3]) -> [f64; 9] {
    let mut m = [0.0; 9];
    euler_to_matrix(angles[0], angles[1], angles[2], &mut m);
    m
}

impl Playback {
    /// The session time (seconds) of the recording's first frame: where playback's `t = 0` lies on the race's clock.
    pub fn start_time(&self) -> f64 {
        self.first_ticks / TPS
    }

    /// `boxes`: the game's box table as the recorder's (the file's object numbers count it); `world_ft` the world the
    /// film was made on, for the nearest copy.
    pub fn new(replay: &MtmReplay, boxes: Option<&[usize]>, world_ft: f64) -> Playback {
        let first = replay.records.iter().map(|r| r.time).fold(f64::INFINITY, f64::min);
        let first = if first.is_finite() { first } else { 0.0 };
        let mut vehicles: Vec<Option<Vec<(Entry, bool)>>> = Vec::new();
        let mut objects: Vec<(i64, Vec<(Entry, bool)>)> = Vec::new();
        for r in &replay.records {
            let rec = Rec {
                ipos: r.ipos,
                angles: r.angles,
                steering: r.steering.unwrap_or([0.0; 2]),
                tires: r.tires.unwrap_or([0.0; 4]),
                throttle: r.throttle.unwrap_or(0.0),
                bvel: r.bvel,
                brake_front: r.brake_front.unwrap_or(0.0),
                brake_rear: r.brake_rear.unwrap_or(0.0),
                course: r.course.unwrap_or(0.0),
                damage: r.damage_code.unwrap_or(0.0),
                gear: r.gear.unwrap_or(0.0),
            };
            let e = (Entry { t: (r.time - first) / TPS, rec }, true);
            if r.kind == 0 {
                let n = r.number.max(0.0) as usize;
                if vehicles.len() <= n {
                    vehicles.resize(n + 1, None);
                }
                vehicles[n].get_or_insert_with(Vec::new).push(e);
            } else {
                let n = r.number as i64;
                match objects.iter_mut().find(|(k, _)| *k == n) {
                    Some((_, l)) => l.push(e),
                    None => objects.push((n, vec![e])),
                }
            }
        }
        for p in replay.samples.iter().flatten() {
            let n = p.number.max(0.0) as usize;
            if p.time < first {
                continue;
            }
            let Some(Some(list)) = vehicles.get_mut(n) else { continue };
            let rec = Rec {
                ipos: p.ipos,
                angles: p.angles,
                steering: p.steering,
                tires: p.tires,
                throttle: p.throttle,
                bvel: [0.0, 0.0, p.speed],
                brake_front: 0.0,
                brake_rear: 0.0,
                course: 0.0,
                damage: 0.0,
                gear: 0.0,
            };
            list.push((Entry { t: (p.time - first) / TPS, rec }, false));
        }
        let sort = |l: &mut Vec<(Entry, bool)>| l.sort_by(|a, b| a.0.t.total_cmp(&b.0.t));
        for l in vehicles.iter_mut().flatten() {
            sort(l);
            // A sample takes what it does not carry (course, damage, gear) from the record before it.
            let mut full: Option<Rec> = None;
            for (e, is_full) in l.iter_mut() {
                if *is_full {
                    full = Some(e.rec);
                    continue;
                }
                let f = full.unwrap_or(Rec { course: 0.0, damage: 0.0, gear: 0.0, ..e.rec });
                e.rec.course = f.course;
                e.rec.damage = f.damage;
                e.rec.gear = f.gear;
            }
        }
        for (_, l) in objects.iter_mut() {
            sort(l);
        }
        let strip = |l: Vec<(Entry, bool)>| l.into_iter().map(|(e, _)| e).collect::<Vec<_>>();
        let vehicles: Vec<Option<Vec<Entry>>> = vehicles.into_iter().map(|l| l.map(strip)).collect();
        // The file's object numbers count the game's box table; the scene knows SIT indexes.
        let objects: Vec<(i64, Vec<Entry>)> = objects
            .into_iter()
            .filter_map(|(n, l)| {
                let sit = match boxes {
                    Some(b) => *b.get(usize::try_from(n).ok()?)? as i64,
                    None => n,
                };
                Some((sit, strip(l)))
            })
            .collect();
        let last = vehicles.iter().flatten().chain(objects.iter().map(|(_, l)| l)).map(|l| l.last().map(|e| e.t).unwrap_or(0.0)).fold(0.0, f64::max);
        let mut crushes = replay.crush.clone().unwrap_or_default();
        crushes.sort_by(|a, b| a.time.total_cmp(&b.time));
        let crush_cars = crushes.iter().map(|c| c.car as usize + 1).max().unwrap_or(0);
        let mut part_changes = replay.parts.clone().unwrap_or_default();
        part_changes.sort_by(|a, b| a.time.total_cmp(&b.time));
        Playback {
            duration: last,
            vehicle_count: replay.vehicles.len().max(vehicles.len()),
            vehicles,
            objects,
            crushes,
            crush_cars,
            part_changes,
            first_ticks: first,
            world_ft,
        }
    }

    /// The trucks' poses, their damage codes and the poses of the objects that have moved by `t` seconds.
    pub fn at(&self, t: f64) -> PlayedFrame {
        let w = self.world_ft;
        let mut out = PlayedFrame::default();
        for i in 0..self.vehicle_count {
            let Some(Some(list)) = self.vehicles.get(i) else {
                out.trucks.push(None);
                out.damage.push(0);
                continue;
            };
            let (a, b, k, before, after) = between(list, t);
            let (ea, eb, e0, e3) = (list[a], list[b], list[before], list[after]);
            let (ra, rb, r0, r3) = (ea.rec, eb.rec, e0.rec, e3.rec);
            // Either side of the world's seam two frames are a world apart: each is taken as the copy beside the later one.
            let p0 = nearest_copy(r0.ipos, rb.ipos, w);
            let p1 = nearest_copy(ra.ipos, rb.ipos, w);
            let p3 = nearest_copy(r3.ipos, rb.ipos, w);
            let pos: [f64; 3] = std::array::from_fn(|n| curve(p0[n], e0.t, p1[n], ea.t, rb.ipos[n], eb.t, p3[n], e3.t, k));
            // Angles the same way, each frame turned to lie the short way round from the next.
            let euler: [f64; 3] = std::array::from_fn(|n| {
                let a1 = near_angle(ra.angles[n], rb.angles[n]);
                curve(near_angle(r0.angles[n], a1), e0.t, a1, ea.t, rb.angles[n], eb.t, near_angle(r3.angles[n], rb.angles[n]), e3.t, k)
            });
            let bv: [f64; 3] = std::array::from_fn(|n| lerp(ra.bvel[n], rb.bvel[n], k));
            out.trucks.push(Some(PlayedTruck {
                pos,
                matrix: matrix_of(euler),
                euler,
                // The wheels turn the short way between frames.
                tires: std::array::from_fn(|n| lerp_angle(ra.tires[n], rb.tires[n], k)),
                steer: lerp(ra.steering[0], rb.steering[0], k),
                rear_steer: lerp(ra.steering[1], rb.steering[1], k),
                gear: ra.gear as i32,
                course: ra.course.max(0.0) as usize,
                speed: (bv[0] * bv[0] + bv[1] * bv[1] + bv[2] * bv[2]).sqrt(),
                throttle: lerp(ra.throttle, rb.throttle, k),
                forward: lerp(ra.bvel[2], rb.bvel[2], k),
                brake: ra.brake_front.max(ra.brake_rear),
            }));
            out.damage.push(ra.damage.max(0.0) as u32);
        }
        for (sit_index, list) in &self.objects {
            if t < list[0].t {
                continue;
            }
            let (a, b, k, _, _) = between(list, t);
            let (ea, eb) = (list[a], list[b]);
            // An object that stopped and was hit again much later waits, then moves over the last frame.
            let gap = eb.t - ea.t > FRAME_SECONDS * 1.5;
            let kk = if gap { (1.0 - (eb.t - t) / FRAME_SECONDS).max(0.0) } else { k };
            let angles: [f64; 3] = std::array::from_fn(|n| lerp_angle(ea.rec.angles[n], eb.rec.angles[n], kk));
            let pa = nearest_copy(ea.rec.ipos, eb.rec.ipos, w);
            out.objects.push(PlayedObject { sit_index: *sit_index, pos: std::array::from_fn(|n| lerp(pa[n], eb.rec.ipos[n], kk)), matrix: matrix_of(angles) });
        }
        // Each top-crush car's share at `t` (the last change at or before it).
        if !self.crushes.is_empty() {
            let now = self.first_ticks + t * TPS;
            let mut crush = vec![0.0; self.crush_cars];
            for c in &self.crushes {
                if c.time > now + 1e-6 {
                    break;
                }
                crush[c.car as usize] = c.share;
            }
            out.crush = Some(crush);
        }
        out.parts = vec![PartsState::default(); self.vehicle_count];
        for c in &self.part_changes {
            if c.time > self.first_ticks + t * TPS + 1e-6 {
                break;
            }
            if let Some(p) = out.parts.get_mut(c.number.max(0.0) as usize) {
                *p = PartsState { off: c.off, hanging: c.hanging };
            }
        }
        out
    }
}

/// The zones and levels in a damage code (two bits a zone, zones 1 to 12) as `(zone, level)` pairs.
pub fn damage_zones(code: u32) -> Vec<(u32, u32)> {
    (1..=DAMAGE_ZONES as u32).filter_map(|z| Some((z, zone_level(code, z))).filter(|(_, l)| *l > 0)).collect()
}

/// The track path a replay's `demoLevel` names.
pub fn level_path(level: &str) -> String {
    format!("WORLD\\{}", level.rsplit(['\\', '/']).next().unwrap_or("").to_uppercase())
}

#[cfg(test)]
mod tests {
    use super::*;
    use openphotex::mtm::replay::{parse_mtm_replay_text, write_mtm_replay};

    fn snap(x: f64, psi: f64) -> TruckSnap {
        TruckSnap { pos: [x, 10.0, 100.0], euler: [0.0, 0.0, psi], bvel: [0.0, 0.0, 20.0], steer: 0.1, tires: [x; 4], throttle: 1.0, gear: 5, course: 2, ..Default::default() }
    }
    fn veh(n: usize) -> Vec<MtmReplayVehicle> {
        (0..n).map(|_| MtmReplayVehicle { truck: "A.TRK".into(), driver: "A".into() }).collect()
    }
    fn rec(level: &str, vehicles: Vec<MtmReplayVehicle>) -> ReplayRecorder {
        ReplayRecorder::new(RecorderConfig { level: level.into(), vehicles, ..Default::default() })
    }
    const NO: &dyn Fn(usize) -> u32 = &|_| 0;

    fn record(seconds: f64) -> ReplayRecorder {
        let mut r = ReplayRecorder::new(RecorderConfig {
            level: "tpark.sit".into(),
            vehicles: vec![MtmReplayVehicle { truck: "DIGGER.TRK".into(), driver: "You".into() }],
            originals: vec![[1.0, 2.0, 3.0, 0.0, 0.0, 0.0], [4.0, 5.0, 6.0, 0.0, 0.0, 0.0]],
            ..Default::default()
        });
        let mut k = 0;
        loop {
            let t = k as f64 / 60.0;
            if t > seconds + 1e-9 {
                break;
            }
            let moved = if t > 1.0 && t < 1.2 { vec![MovedBox { sit_index: 1, pos: [4.0, 5.0 + t, 6.0], euler: [0.0, 0.0, t] }] } else { vec![] };
            let dmg = move |_| if t > 2.0 { 21 } else { 0 };
            r.update(t, &[snap(t * 10.0, 0.0)], &moved, &dmg, None, None);
            k += 1;
        }
        r
    }

    #[test]
    fn a_frame_every_quarter_second() {
        let replay = record(3.0).build(None);
        let trucks: Vec<_> = replay.records.iter().filter(|r| r.kind == 0).collect();
        let objects: Vec<_> = replay.records.iter().filter(|r| r.kind == 1).collect();
        assert_eq!(trucks.len(), 12);
        assert_eq!(trucks[0].time, 16384.0);
        assert_eq!(trucks[1].time - trucks[0].time, 16384.0);
        assert!(!objects.is_empty() && objects.len() <= 2);
        assert_eq!(objects[0].number, 1.0);
        assert_eq!(trucks.last().unwrap().damage_code, Some(21.0));
        assert_eq!(replay.objects[1], [4.0, 5.0, 6.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn keeps_the_last_hour_and_cuts_to_the_ring() {
        let mut r = rec("x.sit", veh(2));
        for f in 1..=2000 {
            r.update(f as f64 * FRAME_SECONDS, &[snap(f as f64, 0.0), snap(f as f64, 0.0)], &[], NO, None, None);
        }
        let whole = r.build(None);
        assert_eq!(whole.records.len(), 4000);
        let ring = ring_replay(&whole);
        assert_eq!(ring.records.len(), REPLAY_RING_RECORDS);
        assert_eq!(ring.records.last().unwrap().time, (2000 * 0x4000) as f64);
        assert_eq!(ring.records[0].time, ((2000 - 1119) * 0x4000) as f64);
    }

    #[test]
    fn an_hour_of_eight_plays_back() {
        let mut r = rec("x.sit", veh(8));
        let eight = [snap(1.0, 0.0); 8];
        let frames = 3600 * 4 + 40;
        for f in 1..=frames {
            r.update(f as f64 * FRAME_SECONDS, &eight, &[], NO, None, None);
        }
        let replay = r.build(None);
        assert_eq!(replay.records.len(), (3600 * 4 + 1) * 8);
        assert!((Playback::new(&replay, None, 8192.0).duration - 3600.0).abs() < 1e-6);
    }

    #[test]
    fn interpolates_short_way_and_holds_gear_and_damage() {
        let mut r = rec("x.sit", veh(1));
        r.update(0.25, &[TruckSnap { gear: 4, ..snap(0.0, 3.0) }], &[], NO, None, None);
        r.update(0.5, &[TruckSnap { gear: 5, ..snap(10.0, -3.0) }], &[], &|_| 21, None, None);
        let play = Playback::new(&r.build(None), None, 8192.0);
        assert!((play.duration - 0.25).abs() < 1e-9);
        let mid = play.at(0.125);
        let t = mid.trucks[0].unwrap();
        assert!((t.pos[0] - 5.0).abs() < 1e-9);
        assert!((t.euler[2].abs() - PI).abs() < 0.01);
        assert_eq!(t.gear, 4);
        assert_eq!(mid.damage[0], 0);
        assert_eq!(play.at(0.25).damage[0], 21);
        assert_eq!(play.at(99.0).trucks[0].unwrap().pos[0], 10.0);
        assert_eq!(play.at(-5.0).trucks[0].unwrap().pos[0], 0.0);
    }

    #[test]
    fn objects_appear_move_and_hold() {
        let mut r = rec("x.sit", veh(1));
        let b = |x: f64| vec![MovedBox { sit_index: 7, pos: [x, 0.0, 0.0], euler: [0.0; 3] }];
        r.update(0.25, &[snap(0.0, 0.0)], &[], NO, None, None);
        r.update(0.5, &[snap(0.0, 0.0)], &b(10.0), NO, None, None);
        r.update(0.75, &[snap(0.0, 0.0)], &b(20.0), NO, None, None);
        r.update(5.0, &[snap(0.0, 0.0)], &[], NO, None, None);
        r.update(5.25, &[snap(0.0, 0.0)], &b(100.0), NO, None, None);
        let play = Playback::new(&r.build(None), None, 8192.0);
        assert!(play.at(0.1).objects.is_empty());
        let mid = play.at(0.375).objects[0];
        assert_eq!(mid.sit_index, 7);
        assert!((mid.pos[0] - 15.0).abs() < 1e-9);
        assert!((play.at(3.0).objects[0].pos[0] - 20.0).abs() < 1e-9);
        assert!(play.at(5.25 - 0.01).objects[0].pos[0] > 90.0);
    }

    #[test]
    fn writes_and_reads_back_with_samples() {
        let replay = record(2.0).build(None);
        let back = parse_mtm_replay_text(&write_mtm_replay(&replay)).unwrap();
        assert_eq!(back.records.len(), replay.records.len());
        assert_eq!(back.vehicles[0].driver, "You");
        assert_eq!(Playback::new(&back, None, 8192.0).vehicle_count, 1);
        assert_eq!(REPLAY_SAMPLE_TICKS, 0x1000);
        assert_eq!(replay.records.iter().filter(|r| r.kind == 0).count(), 8);
        let samples = replay.samples.as_ref().unwrap();
        assert_eq!(samples.len(), 24);
        assert!(samples.iter().all(|p| p.time % 16384.0 != 0.0));
        assert_eq!(back.samples.as_ref().unwrap().len(), 24);
        let ring = ring_replay(&replay);
        assert!(ring.samples.unwrap().iter().all(|p| p.time >= ring.records[0].time));
    }

    #[test]
    fn damage_zones_level_path_rates() {
        let code = (3 << 2) | (1 << 8) | (2 << 24);
        assert_eq!(damage_zones(code), [(1, 3), (4, 1), (12, 2)]);
        assert!(damage_zones(0).is_empty());
        assert_eq!(level_path("tpark.sit"), "WORLD\\TPARK.SIT");
        assert_eq!(level_path("WORLD/JUNK.SIT"), "WORLD\\JUNK.SIT");
        assert_eq!(level_path("WORLD\\junk.sit"), "WORLD\\JUNK.SIT");
        assert_eq!(RATES, [0.25, 0.5, 1.0, 2.0, 4.0, 8.0]);
    }

    #[test]
    fn across_the_seam() {
        let mut r = rec("x.sit", veh(1));
        r.update(0.25, &[snap(8190.0, 0.0)], &[], NO, None, None);
        r.update(0.5, &[snap(6.0, 0.0)], &[], NO, None, None);
        let play = Playback::new(&r.build(None), None, 8192.0);
        let mid = play.at(0.125).trucks[0].unwrap().pos[0];
        assert!((mid - 2.0).abs() < 1e-6, "halfway at x {mid}");
        assert!((play.at(0.25).trucks[0].unwrap().pos[0] - 6.0).abs() < 1e-9);
    }

    #[test]
    fn a_jump_is_an_arc() {
        let mut r = rec("x.sit", veh(1));
        for t in [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 1.75] {
            r.update(t, &[TruckSnap { pos: [t * 20.0, 32.0 * t - 16.0 * t * t, 100.0], ..snap(t * 20.0, 0.0) }], &[], NO, None, None);
        }
        let play = Playback::new(&r.build(None), None, 8192.0);
        let t: f64 = 0.625;
        let truth = 32.0 * (t + 0.25) - 16.0 * (t + 0.25).powi(2);
        let y = play.at(t).trucks[0].unwrap().pos[1];
        let chord = (32.0 * 0.75 - 16.0 * 0.75f64.powi(2) + 32.0 - 16.0) / 2.0;
        assert!((y - truth).abs() < (chord - truth).abs() / 4.0);
        assert!((play.at(0.5).trucks[0].unwrap().pos[1] - (32.0 * 0.75 - 16.0 * 0.75f64.powi(2))).abs() < 1e-5);
    }

    #[test]
    fn a_wheel_turns_the_short_way() {
        let mut r = rec("x.sit", veh(1));
        r.update(0.25, &[TruckSnap { tires: [3.0; 4], ..snap(0.0, 0.0) }], &[], NO, None, None);
        r.update(0.5, &[TruckSnap { tires: [-3.0; 4], ..snap(0.0, 0.0) }], &[], NO, None, None);
        let mid = Playback::new(&r.build(None), None, 8192.0).at(0.125).trucks[0].unwrap().tires[0];
        assert!((mid.abs() - PI).abs() < 0.01, "{mid}");
    }

    #[test]
    fn object_numbers_count_the_box_table() {
        let boxes = vec![2, 3, 4, 5];
        let mut r = ReplayRecorder::new(RecorderConfig { level: "circ5.sit".into(), vehicles: veh(1), boxes: Some(boxes.clone()), ..Default::default() });
        for k in 0..=60 {
            let t = k as f64 / 60.0;
            let moved = if t > 0.3 && t < 0.6 {
                vec![MovedBox { sit_index: 5, pos: [1.0, 2.0, 3.0], euler: [0.0; 3] }, MovedBox { sit_index: 0, pos: [9.0; 3], euler: [0.0; 3] }]
            } else {
                vec![]
            };
            r.update(t, &[snap(t, 0.0)], &moved, NO, None, None);
        }
        let replay = r.build(None);
        let mut numbers: Vec<f64> = replay.records.iter().filter(|r| r.kind == 1).map(|r| r.number).collect();
        numbers.dedup();
        assert_eq!(numbers, [3.0]);
        assert_eq!(Playback::new(&replay, Some(&boxes), 8192.0).at(1.0).objects.iter().map(|o| o.sit_index).collect::<Vec<_>>(), [5]);
        assert_eq!(Playback::new(&replay, None, 8192.0).at(1.0).objects.iter().map(|o| o.sit_index).collect::<Vec<_>>(), [3]);
    }

    #[test]
    fn crush_is_kept_saved_and_played() {
        let mut r = rec("circ5.sit", veh(1));
        let crush_at = [[0.0, 0.0], [0.0, 0.0], [0.3, 0.0], [0.305, 0.0], [0.6, 1.0], [0.6, 1.0]];
        for (n, c) in crush_at.iter().enumerate() {
            r.update(n as f64 * 0.25, &[TruckSnap { pos: [n as f64, 0.0, 0.0], bvel: [0.0, 0.0, 10.0], ..Default::default() }], &[], NO, Some(c), None);
        }
        let replay = r.build(None);
        let pairs = |c: &Option<Vec<MtmReplayCrush>>| c.as_ref().unwrap().iter().map(|c| (c.car, c.share)).collect::<Vec<_>>();
        assert_eq!(pairs(&replay.crush), [(0.0, 0.3), (0.0, 0.6), (1.0, 1.0)]);
        let back = parse_mtm_replay_text(&write_mtm_replay(&replay)).unwrap();
        assert_eq!(pairs(&back.crush), [(0.0, 0.3), (0.0, 0.6), (1.0, 1.0)]);
        let play = Playback::new(&back, None, 8192.0);
        assert_eq!(play.at(0.0).crush, Some(vec![0.0, 0.0]));
        assert_eq!(play.at(0.5).crush, Some(vec![0.3, 0.0]));
        assert_eq!(play.at(1.25).crush, Some(vec![0.6, 1.0]));
    }

    #[test]
    fn ring_keeps_the_crush_before_the_cut() {
        let rec = |time: f64| MtmReplayRecord {
            kind: 0,
            time,
            ipos: [0.0; 3],
            bvel: [0.0; 3],
            angles: [0.0; 3],
            rates: [0.0; 3],
            number: 0.0,
            steering: None,
            tires: None,
            throttle: None,
            brake_front: None,
            brake_rear: None,
            course: None,
            damage_code: None,
            gear: None,
        };
        let replay = MtmReplay {
            level: "x.sit".into(),
            weather: 0.0,
            detail_level: 2.0,
            vehicles: vec![],
            objects: vec![],
            records: vec![rec(16384.0), rec(32768.0)],
            samples: None,
            crush: Some(vec![MtmReplayCrush { time: 0.0, car: 2.0, share: 0.5 }]),
            penalties: None,
            parts: None,
        };
        let cut = ring_replay(&replay);
        assert_eq!(cut.crush, Some(vec![MtmReplayCrush { time: 16384.0, car: 2.0, share: 0.5 }]));
        assert_eq!(Playback::new(&MtmReplay { crush: None, ..replay }, None, 8192.0).at(0.0).crush, None);
    }
    #[test]
    fn a_truck_s_parts_are_kept_and_played() {
        let mut r = rec("tpark.sit", veh(2));
        let hang = Some(PartsState { off: 0, hanging: 1 });
        let off = Some(PartsState { off: 1, hanging: 2 });
        for n in 1..=16 {
            let t = f64::from(n) * 0.25;
            r.note_parts(t, &[if n < 4 { Some(PartsState::default()) } else if n < 12 { hang } else { off }, None]);
            r.update(t, &[snap(0.0, 0.0), snap(1.0, 0.0)], &[], &|_| 0, None, None);
        }
        let whole = r.build(None);
        assert_eq!(whole.parts.as_ref().map(Vec::len), Some(2), "each change once");
        let text = write_mtm_replay(&whole);
        let back = parse_mtm_replay_text(&text).unwrap();
        assert_eq!(back.parts, whole.parts);
        let p = Playback::new(&back, None, 8192.0);
        assert_eq!((p.at(0.0).parts[0], p.at(1.0).parts[0], p.at(3.0).parts[0]), (PartsState::default(), hang.unwrap(), off.unwrap()));
        assert_eq!(p.at(3.0).parts[1], PartsState::default());
        // The end alone starts with the parts as they stood.
        let end = r.build(Some(2.0));
        let first = &end.parts.as_ref().unwrap()[0];
        assert_eq!((first.time, first.off, first.hanging), (end.records[0].time, 0, 1));
    }

    #[test]
    fn the_game_is_given_the_trk() {
        let truck = |f: &str| MtmReplayVehicle { truck: f.into(), driver: "A".into() };
        let of = |v: Vec<MtmReplayVehicle>| ReplayRecorder::new(RecorderConfig { vehicles: v, ..Default::default() }).build(None);
        let list = [CatalogTruck { file: "A.TR2".into(), twin: true, ..Default::default() }, CatalogTruck { file: "B.TR2".into(), ..Default::default() }];
        let out = classic_trucks(of(vec![truck("A.TR2"), truck("C.TRK")]), &list).unwrap();
        assert_eq!(out.vehicles, [truck("A.TRK"), truck("C.TRK")]);
        assert!(classic_trucks(of(vec![truck("B.TR2")]), &list).is_none());
    }

    #[test]
    fn the_human_truck_is_saved_alone_with_the_moved_objects_and_can_be_played() {
        let vehicles = vec![
            MtmReplayVehicle { truck: "YOU.TRK".into(), driver: "You".into() },
            MtmReplayVehicle { truck: "CPU.TRK".into(), driver: "Cpu".into() },
        ];
        let mut r = ReplayRecorder::new(RecorderConfig { level: "tpark.sit".into(), vehicles, ..Default::default() });
        let moved = vec![MovedBox { sit_index: 1, pos: [4.0, 5.0, 6.0], euler: [0.0; 3] }];
        for k in 0..=120 {
            let t = k as f64 / 60.0;
            let poses = [
                TruckSnap { pos: [t * 10.0, 0.0, 0.0], bvel: [0.0, 0.0, 10.0], ..Default::default() },
                TruckSnap { pos: [t * 5.0, 0.0, 5.0], bvel: [0.0, 0.0, 5.0], ..Default::default() },
            ];
            r.update(t, &poses, if k == 10 { &moved } else { &[] }, NO, None, Some(&[100.0, 250.0]));
        }
        let full = r.build(None);
        let one = human_truck_replay(&full, 0).unwrap();
        assert_eq!(one.vehicles, vec![MtmReplayVehicle { truck: "YOU.TRK".into(), driver: "You".into() }]);
        assert!(one.records.iter().filter(|r| r.kind == 0).all(|r| r.number == 0.0));
        assert!(one.samples.iter().flatten().all(|p| p.number == 0.0));
        assert_eq!(one.records.iter().filter(|r| r.kind == 0).count(), full.records.iter().filter(|r| r.kind == 0 && r.number == 0.0).count());
        assert!(one.records.iter().any(|r| r.kind == 1), "moved track objects stay");
        assert_eq!(one.penalties.as_ref().unwrap().iter().map(|p| (p.slot, p.total_ms)).collect::<Vec<_>>(), [(0.0, 100.0)]);
        assert!(human_truck_replay(&full, 2).is_none());
        // The saved text is a one-truck replay the playback screen reads again.
        let back = parse_mtm_replay_text(&write_mtm_replay(&one)).unwrap();
        assert_eq!(back.vehicles.len(), 1);
        let play = Playback::new(&back, None, 8192.0);
        assert_eq!(play.vehicle_count, 1);
        let truck = play.at(0.75).trucks[0].unwrap();
        assert!((truck.pos[0] - 10.0).abs() < 1.0, "{}", truck.pos[0]);
    }
}
