//! Port of OpenMTM2's `src/game/drag-race.js`: one drag pass (MONSTER_EXE_ANALYSIS.md 6.4): prestaging, staging, the
//! tree, the launch, the disqualifications and the timing. The rules are from the CP3 author's written description of
//! drag racing; he provided no source code.
//!
//! A drag strip's SIT has eight checkpoints: the prestage, stage and start beams across both lanes, the finish beam,
//! then each lane's centre line and outer edge (lane 0: 4 and 5, lane 1: 6 and 7), which count only when crossed
//! outward. The beams are broken by the front tyre alone, and only where the tyre passes through the beam itself.
//! `rules` "mtm1" runs the pass by the 1996 game's code where it differs in rules: no backing-up rule, and the
//! Disqualify lamp for a red light only. A new-style drag (Community Patch 4 2.0.52.4, a track's `.CPX` mode 1) takes
//! its beams from the rules instead, each lane its own, with a height band and laps; a wall touched puts the truck
//! out (`drag_wall_touch`).

use crate::cpx_rules::CpxRules;
use openphotex_sim::mtm2::{max, min, Mtm2Checkpoint, SitStraightInput};
use std::collections::HashMap;

/// Seconds: the prestage and stage phases' limits, the wait after the last truck stages, the tree, the pass's limit.
pub const PRESTAGE_TIMEOUT_S: f64 = 30.0;
pub const STAGE_TIMEOUT_S: f64 = 30.0;
pub const TREE_DELAY_S: f64 = 2.0;
pub const TREE_S: f64 = 0.5;
pub const DRAG_MAX_S: f64 = 33.0;
/// CP4 2.0.52.4's run time for a disqualified truck, seconds.
pub const DQ_RUN_TIME_S: f64 = 3600.0;
/// The fastest a truck is staged at, ft/s.
pub const MAX_STAGE_SPEED: f64 = 2.0;
/// Backing up faster than this (ft/s) for this long (s) after the green, a wheel on the ground, disqualifies.
pub const REVERSE_SPEED: f64 = 2.0;
pub const REVERSE_S: f64 = 0.5;
/// How far into the gap between the stage and start beams an auto-staged truck rolls, as a share of it.
pub const STAGE_DEPTH: f64 = 0.25;
const PRESTAGE_PAST_FT: f64 = 0.25;
const STAGE_DECEL_K: f64 = 1.0;

/// A truck's state in the pass (the game's `ap.staged`).
pub mod staged {
    pub const NONE: u8 = 0;
    pub const PRESTAGED: u8 = 1;
    pub const STAGED: u8 = 2;
    pub const LAUNCHED: u8 = 3;
}
/// What puts a truck out (the game's `ap.staged` codes from 95 up). 95 is not a disqualification: the pass is run again.
pub mod out_code {
    pub const RERUN: u32 = 95;
    pub const TIMEOUT: u32 = 96;
    pub const LANE: u32 = 97;
    pub const NOT_STAGED: u32 = 98;
    pub const RED_LIGHT: u32 = 99;
}

/// A disqualification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dq {
    Timeout,
    OutOfLane,
    Reversing,
    NotStaged,
    RedLight,
    Wall,
}

impl Dq {
    /// Its name, as the lanes carry it in the JS (`dq`).
    pub fn name(self) -> &'static str {
        match self {
            Dq::Timeout => "timeout",
            Dq::OutOfLane => "out of lane",
            Dq::Reversing => "reversing",
            Dq::NotStaged => "not staged",
            Dq::RedLight => "red light",
            Dq::Wall => "wall",
        }
    }
    /// The disqualification's code (`DQ_CODE`).
    pub fn code(self) -> u32 {
        match self {
            Dq::Timeout => out_code::TIMEOUT,
            Dq::OutOfLane | Dq::Reversing | Dq::Wall => out_code::LANE,
            Dq::NotStaged => out_code::NOT_STAGED,
            Dq::RedLight => out_code::RED_LIGHT,
        }
    }
    /// The first disqualification of a code (`Object.keys(DQ_CODE).find`).
    pub fn of_code(code: u32) -> Option<Dq> {
        [Dq::Timeout, Dq::OutOfLane, Dq::Reversing, Dq::NotStaged, Dq::RedLight, Dq::Wall].into_iter().find(|d| d.code() == code)
    }
}

/// The tree's lamp bits (0x548cb0).
pub mod lamp {
    pub const PRESTAGE: u32 = 1;
    pub const STAGE: u32 = 2;
    pub const AMBER1: u32 = 4;
    pub const AMBER2: u32 = 8;
    pub const AMBER3: u32 = 16;
    pub const GO: u32 = 32;
    pub const DQ: u32 = 64;
}

/// A checkpoint gate as a heading frame: position, forward and right on the ground, half width, depth, height band.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GateFrame {
    pub pos: [f64; 3],
    pub heading: f64,
    pub f: [f64; 2],
    pub r: [f64; 2],
    pub half: f64,
    pub depth: f64,
    pub y: f64,
    pub half_height: f64,
}

fn gate_frame(cp: &Mtm2Checkpoint) -> GateFrame {
    let g = &cp.gate;
    let psi = g.angles[2];
    GateFrame {
        pos: g.position,
        heading: psi,
        f: [psi.sin(), psi.cos()],
        r: [psi.cos(), -psi.sin()],
        half: g.size[0] / 2.0,
        depth: g.size[2],
        y: g.position[1],
        half_height: g.size[1] / 2.0,
    }
}

/// Whether a front hub at height `y` is inside a beam's height band (CP4 2.0.52.4's new-style drags).
fn in_band(gate: &GateFrame, y: Option<f64>) -> bool {
    y.map_or(true, |y| (y - gate.y).abs() <= gate.half_height)
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Local {
    z: f64,
    x: f64,
}

/// A point in a gate's frame: `z` along its forward axis, `x` across it.
fn local(gate: &GateFrame, p: &[f64; 3]) -> Local {
    let (dx, dz) = (p[0] - gate.pos[0], p[2] - gate.pos[2]);
    Local { z: dx * gate.f[0] + dz * gate.f[1], x: dx * gate.r[0] + dz * gate.r[1] }
}

/// A beam's key in a lane's memory of where the front tyre was (`seen`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SeenKey {
    Prestage,
    Stage,
    Start,
    Gate(usize, usize),
    Finish(usize),
}

/// Whether a point broke a beam this step, and when: the share of the step that had gone by, or None.
fn breaks(gate: &GateFrame, seen: &mut HashMap<SeenKey, Local>, key: SeenKey, p: &[f64; 3]) -> Option<f64> {
    let now = local(gate, p);
    let was = seen.insert(key, now);
    if now.x.abs() > gate.half {
        return None;
    }
    let Some(was) = was else { return if now.z.abs() <= gate.depth / 2.0 { Some(0.0) } else { None } };
    if was.x.abs() > gate.half {
        return None;
    }
    if was.z < 0.0 && now.z >= 0.0 { Some(was.z / (was.z - now.z)) } else { None }
}

/// One of the strip's lines on the ground: its two ends and the unit vector across it (x, z feet).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StripLine {
    pub a: [f64; 2],
    pub b: [f64; 2],
    pub across: [f64; 2],
}

/// `dragStripLines`: the strip's lines as MTM1 draws them in a drag race (MTM1_MONSTER_EXE_ANALYSIS.md 5.6, `0x438b50`):
/// every checkpoint a line through its centre, along its local x when its x size is the larger, else along its local
/// z, half the size each way. The beams (0 to 3) lie across the strip, the lane checkpoints (4 to 7) run down it.
pub fn drag_strip_lines(checkpoints: &[Mtm2Checkpoint]) -> Vec<StripLine> {
    checkpoints
        .iter()
        .filter_map(|cp| {
            let g = gate_frame(cp);
            let (sx, sz) = (cp.gate.size[0], cp.gate.size[2]);
            let along = if sx > sz { g.r } else { g.f };
            let half = sx.max(sz) / 2.0;
            if half.is_nan() || half <= 0.0 {
                return None;
            }
            let end = |side: f64| [g.pos[0] + along[0] * half * side, g.pos[2] + along[1] * half * side];
            Some(StripLine { a: end(-1.0), b: end(1.0), across: if sx > sz { g.f } else { g.r } })
        })
        .collect()
}

#[cfg(test)]
mod strip_line_tests {
    use super::*;
    use openphotex_sim::mtm2::world::checkpoints::CheckpointBox;

    fn cp(position: [f64; 3], size: [f64; 3]) -> Mtm2Checkpoint {
        let b = CheckpointBox { position, angles: [0.0; 3], size, matrix: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0], radius: 1.0 };
        Mtm2Checkpoint { index: 0, gate: b.clone(), detector: b }
    }

    // tests/drag-race.test.mjs, "the strip's lines as MTM1 draws them".
    #[test]
    fn every_checkpoint_along_its_longer_side() {
        let beam = |z: f64| cp([10.0, 0.0, z], [40.0, 10.0, 1.0]);
        let lane = |x: f64| cp([x, 0.0, 150.0], [1.0, 10.0, 300.0]);
        let lines = drag_strip_lines(&[beam(0.0), beam(1.5), beam(4.0), beam(300.0), lane(10.0), lane(-10.0), lane(10.0), lane(30.0)]);
        assert_eq!(lines.len(), 8);
        assert_eq!((lines[2].a, lines[2].b, lines[2].across), ([-10.0, 4.0], [30.0, 4.0], [0.0, 1.0]));
        assert_eq!((lines[5].a, lines[5].b, lines[5].across.map(|v| v + 0.0)), ([-10.0, 0.0], [-10.0, 300.0], [1.0, 0.0]));
    }

    // tests/drag-race.test.mjs, "online a re-run is the wronged truck's owner's to call: a remote lane waits for its
    // owner's 0x26 (CP4 Q4)". The JS disqualifies lane 0 by holding the trucks out of their lanes; here it is set.
    #[test]
    fn online_a_rerun_is_the_wronged_trucks_owners_to_call() {
        let beam = |z: f64| cp([0.0, 0.0, z], [40.0, 10.0, 1.0]);
        let mut drag = create_drag(&[beam(0.0), beam(1.5), beam(4.0), beam(300.0)], [true, true], DragRules::Mtm1, None, 1.0);
        drag.lanes[0].dq = Some(Dq::OutOfLane);
        drag.lanes[1].remote = true;
        drag_collision(&mut drag, 1, 0);
        assert!(!drag.lanes[1].rerun);
        drag.lanes[1].remote = false;
        drag_collision(&mut drag, 1, 0);
        assert!(drag.lanes[1].rerun, "this machine's own lane is judged here");
    }
}

/// Whether a SIT's checkpoints make a drag strip this module can run.
pub fn is_drag_strip(checkpoints: &[Mtm2Checkpoint]) -> bool {
    checkpoints.len() >= 4
}

/// A lane's beams: one each to stage and start, the gates of a lap (each a slot of copies) and the finish's copies.
#[derive(Debug, Clone, PartialEq)]
pub struct Beams {
    pub prestage: GateFrame,
    pub stage: GateFrame,
    pub start: GateFrame,
    pub gates: Vec<Vec<GateFrame>>,
    pub finish: Vec<GateFrame>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Line {
    Centre,
    Edge,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Lane {
    pub empty: bool,
    pub state: u8,
    pub staged_at: Option<f64>,
    pub dq: Option<Dq>,
    pub line: Option<Line>,
    pub rerun: bool,
    pub reaction: Option<f64>,
    pub et: Option<f64>,
    seen: HashMap<SeenKey, Local>,
    side: [Option<f64>; 2],
    pub reverse: f64,
    pub beams: Beams,
    pub gap: f64,
    /// The next gate of this lap (gates.len(): the finish), the laps done, the lap's start and the lap times.
    pub next: usize,
    pub laps_done: u32,
    pub lap_start: Option<f64>,
    pub lap_times: Vec<f64>,
    pub best: Option<f64>,
    /// A lane another machine judges (a CP4 room).
    pub remote: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragPhase {
    Prestage,
    Stage,
    Tree,
    Go,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragRules {
    Mtm1,
    Cp3,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Drag {
    pub rules: DragRules,
    pub phase: DragPhase,
    pub clock: f64,
    pub phase_time: f64,
    pub tree: f64,
    pub green_at: Option<f64>,
    pub prestage: GateFrame,
    pub stage: GateFrame,
    pub start: GateFrame,
    pub finish: GateFrame,
    pub gap: f64,
    /// Each lane's centre line and edge (the old rules only).
    pub bounds: [Vec<GateFrame>; 2],
    pub cpx: bool,
    pub laps: u32,
    pub max_s: f64,
    pub lanes: Vec<Lane>,
}

fn cpx_laps_of(cpx: &CpxRules, laps: f64) -> u32 {
    if cpx.one_run { 1 } else { openphotex_sim::mtm2::to_int32(laps).max(1) as u32 }
}

/// A drag pass over the strip's checkpoints. `used` says which of the two lanes has a truck; an empty lane is left
/// out of every rule.
pub fn create_drag(checkpoints: &[Mtm2Checkpoint], used: [bool; 2], rules: DragRules, cpx: Option<&CpxRules>, laps: f64) -> Drag {
    let frames: Vec<GateFrame> = checkpoints.iter().map(gate_frame).collect();
    let shared = Beams { prestage: frames[0], stage: frames[1], start: frames[2], finish: vec![frames[3]], gates: Vec::new() };
    let beams = |lane: usize| -> Beams {
        let Some(cpx) = cpx else { return shared.clone() };
        let pick = |slot: &crate::cpx_rules::CpxSlotRule| -> Vec<GateFrame> {
            slot.copies
                .iter()
                .enumerate()
                .filter(|(k, _)| slot.split != 2 || slot.lanes.get(*k) == Some(&(lane as u32 + 1)))
                .map(|(_, &i)| frames[i])
                .collect()
        };
        let slots = &cpx.slots;
        Beams {
            prestage: pick(&slots[0])[0],
            stage: pick(&slots[1])[0],
            start: pick(&slots[2])[0],
            gates: slots[3..slots.len() - 1].iter().map(pick).collect(),
            finish: pick(&slots[slots.len() - 1]),
        }
    };
    let laps_n = cpx.map_or(1, |c| cpx_laps_of(c, laps));
    Drag {
        rules,
        phase: DragPhase::Prestage,
        clock: 0.0,
        phase_time: 0.0,
        tree: 0.0,
        green_at: None,
        prestage: frames[0],
        stage: frames[1],
        start: frames[2],
        finish: frames[3],
        gap: max(0.0, local(&frames[1], &frames[2].pos).z),
        bounds: if cpx.is_some() {
            [Vec::new(), Vec::new()]
        } else {
            [frames.get(4..6).map_or_else(Vec::new, |s| s.to_vec()), frames.get(6..8).map_or_else(Vec::new, |s| s.to_vec())]
        },
        cpx: cpx.is_some(),
        laps: laps_n,
        max_s: match cpx {
            Some(c) if c.timeout_ms != 0.0 => c.timeout_ms / 1000.0,
            Some(_) => laps_n as f64 * 90.0,
            None => DRAG_MAX_S,
        },
        lanes: used
            .iter()
            .enumerate()
            .map(|(i, &u)| {
                let b = beams(i);
                Lane {
                    empty: !u,
                    state: staged::NONE,
                    staged_at: None,
                    dq: None,
                    line: None,
                    rerun: false,
                    reaction: None,
                    et: None,
                    seen: HashMap::new(),
                    side: [None, None],
                    reverse: 0.0,
                    gap: max(0.0, local(&b.stage, &b.start.pos).z),
                    beams: b,
                    next: 0,
                    laps_done: 0,
                    lap_start: None,
                    lap_times: Vec::new(),
                    best: None,
                    remote: false,
                }
            })
            .collect(),
    }
}

fn out(lane: &Lane) -> bool {
    lane.dq.is_some() || lane.rerun
}
/// Whether a lane's truck has nothing left to do: no truck, out, or timed.
fn settled(lane: &Lane) -> bool {
    lane.empty || out(lane) || lane.et.is_some()
}

/// Whether the pass has ended: every truck is finished or out.
pub fn drag_over(drag: &Drag) -> bool {
    drag.lanes.iter().all(settled)
}

/// A lane's truck as the pass sees it: its front tyre's leading point, its centre, whether it backs up faster than
/// REVERSE_SPEED with a wheel down, and its front hub's height.
#[derive(Debug, Clone, Copy)]
pub struct DragTruck {
    pub front: [f64; 3],
    pub centre: [f64; 3],
    pub reversing: bool,
    pub hub_y: f64,
}

/// One step. `trucks[i]` is lane i's truck, or None. Returns true on the step the tree turns green.
pub fn drag_tick(drag: &mut Drag, trucks: &[Option<DragTruck>], dt: f64) -> bool {
    let before = drag.clock;
    drag.clock += dt;
    drag.phase_time += dt;
    let green = drag.phase == DragPhase::Go;
    let mut event = false;
    let (cpx, clock, green_at, rules, max_s, laps) = (drag.cpx, drag.clock, drag.green_at, drag.rules, drag.max_s, drag.laps);
    for (i, lane) in drag.lanes.iter_mut().enumerate() {
        let Some(truck) = trucks.get(i).copied().flatten() else { continue };
        if lane.empty || lane.remote {
            continue;
        }
        // A truck that is out is judged no more; its beams are still followed, so nothing is re-read later.
        let band = if cpx { Some(truck.hub_y) } else { None };
        let at = |seen: &mut HashMap<SeenKey, Local>, key: SeenKey, gate: &GateFrame| -> Option<f64> {
            let share = breaks(gate, seen, key, &truck.front)?;
            if !in_band(gate, band) {
                return None;
            }
            Some(before + share * dt)
        };
        let b = &lane.beams;
        let pre = at(&mut lane.seen, SeenKey::Prestage, &b.prestage);
        let stage = at(&mut lane.seen, SeenKey::Stage, &b.stage);
        let start = at(&mut lane.seen, SeenKey::Start, &b.start);
        // Gates and the finish in order, every lap (new-style); the old pass has its one finish beam.
        let gate = if lane.next < b.gates.len() {
            let mut hit = None;
            for (k, g) in b.gates[lane.next].iter().enumerate() {
                let h = at(&mut lane.seen, SeenKey::Gate(lane.next, k), g);
                hit = hit.or(h);
            }
            hit
        } else {
            None
        };
        let finish = if lane.next >= b.gates.len() {
            let mut hit = None;
            for (k, g) in b.finish.iter().enumerate() {
                let h = at(&mut lane.seen, SeenKey::Finish(k), g);
                hit = hit.or(h);
            }
            hit
        } else {
            None
        };
        if settled(lane) {
            continue;
        }
        if pre.is_some() && lane.state < staged::PRESTAGED {
            lane.state = staged::PRESTAGED;
        }
        if stage.is_some() && lane.state < staged::STAGED {
            lane.state = staged::STAGED;
            lane.staged_at = Some(clock);
        }
        if let (Some(start), true) = (start, lane.state < staged::LAUNCHED) {
            // The start beam before the green is the red light; after it, the reaction time.
            let ga = green_at.unwrap_or(f64::NAN);
            if !green || start < ga {
                lane.dq = Some(Dq::RedLight);
                continue;
            }
            lane.state = staged::LAUNCHED;
            lane.reaction = Some(start - ga);
        }
        if !green {
            continue;
        }
        let ga = green_at.unwrap_or(f64::NAN);
        if gate.is_some() && lane.state == staged::LAUNCHED {
            lane.next += 1;
        }
        if let (Some(finish), true) = (finish, lane.state == staged::LAUNCHED) {
            let lap_start = lane.lap_start.unwrap_or(ga);
            let lap = finish - lap_start;
            lane.lap_times.push(lap);
            lane.best = Some(lane.best.map_or(lap, |b| min(b, lap)));
            lane.laps_done += 1;
            lane.lap_start = Some(finish);
            lane.next = 0;
            lane.seen.retain(|k, _| !matches!(k, SeenKey::Gate(..) | SeenKey::Finish(_)));
            if lane.laps_done >= laps {
                lane.et = Some(finish - ga);
                continue;
            }
        }
        // Outward over the lane's own centre line (the first bound) or edge (the second).
        for (k, gate) in drag.bounds.get(i).map_or(&[][..], |v| v.as_slice()).iter().enumerate() {
            let l = local(gate, &truck.centre);
            let inside = l.x.abs() <= gate.half;
            if inside && lane.side[k].is_some_and(|s| s < 0.0) && l.z >= 0.0 {
                lane.dq = Some(Dq::OutOfLane);
                lane.line = Some(if k == 0 { Line::Centre } else { Line::Edge });
            }
            lane.side[k] = if inside { Some(l.z) } else { None };
        }
        lane.reverse = if truck.reversing && rules != DragRules::Mtm1 { lane.reverse + dt } else { 0.0 };
        if lane.reverse >= REVERSE_S {
            lane.dq = Some(Dq::Reversing);
        }
        if lane.dq.is_none() && clock - ga >= max_s {
            lane.dq = Some(Dq::Timeout);
        }
    }

    let running: Vec<usize> = (0..drag.lanes.len()).filter(|&i| !drag.lanes[i].empty && !out(&drag.lanes[i])).collect();
    // Leave a staging phase: every truck there, or one there and the phase's limit gone by. Those not there are out.
    let advance = |drag: &mut Drag, state: u8, limit: f64, next: DragPhase, wait: f64| {
        let there: Vec<usize> = running.iter().copied().filter(|&i| drag.lanes[i].state >= state).collect();
        if there.is_empty() {
            return;
        }
        let all = there.len() == running.len();
        let hold = if all {
            wait > 0.0 && drag.clock - there.iter().map(|&i| drag.lanes[i].staged_at.unwrap_or(0.0)).fold(f64::NEG_INFINITY, max) < wait
        } else {
            drag.phase_time < limit
        };
        if hold {
            return;
        }
        for &i in &running {
            let l = &mut drag.lanes[i];
            if l.state < state && !l.remote {
                l.dq = Some(Dq::NotStaged);
            }
        }
        drag.phase = next;
        drag.phase_time = 0.0;
    };
    match drag.phase {
        DragPhase::Prestage => advance(drag, staged::PRESTAGED, PRESTAGE_TIMEOUT_S, DragPhase::Stage, 0.0),
        DragPhase::Stage => advance(drag, staged::STAGED, STAGE_TIMEOUT_S, DragPhase::Tree, TREE_DELAY_S),
        DragPhase::Tree => {
            drag.tree += dt;
            if drag.tree >= TREE_S {
                drag.phase = DragPhase::Go;
                drag.phase_time = 0.0;
                drag.green_at = Some(drag.clock);
                event = true;
            }
        }
        DragPhase::Go => {}
    }
    event
}

/// Two trucks touched. A truck already disqualified that runs into a clean one before it has finished spoils that
/// truck's pass: the clean truck is out with a re-run to come (code 95). Online only the wronged truck's owner judges
/// it and sends it in 0x26 (CP4 bc41d126, reply_to_kmaster_online_rooms_5.md Q4); a remote lane takes it from its
/// owner's 0x26 (drag-race.js `dragCollision`).
pub fn drag_collision(drag: &mut Drag, a: usize, b: usize) {
    for (guilty, wronged) in [(a, b), (b, a)] {
        let g = drag.lanes.get(guilty).is_some_and(|l| l.dq.is_some());
        if let Some(w) = drag.lanes.get_mut(wronged) {
            if g && !w.remote && !settled(w) {
                w.rerun = true;
            }
        }
    }
}

/// CP4 2.0.52.4: a computer truck coasts this long after its finish (or would-be finish), then brakes and holds.
pub const CPU_FINISH_COAST_S: f64 = 1.5;

/// Whether lane `i`'s front tyre is past its finish beam's line (a disqualified truck's would-be finish).
pub fn past_finish(drag: &Drag, i: usize, front: &[f64; 3]) -> bool {
    drag.lanes.get(i).and_then(|l| l.beams.finish.first()).is_some_and(|f| local(f, front).z >= 0.0)
}

/// A new-style drag's wall touched by lane `i`'s truck: it is out, staging included.
pub fn drag_wall_touch(drag: &mut Drag, i: usize) {
    if let Some(lane) = drag.lanes.get_mut(i) {
        if !lane.empty && !settled(lane) {
            lane.dq = Some(Dq::Wall);
        }
    }
}

/// A lane's lamp bits for the tree. The Disqualify lamp stands alone; a truck that never staged gets none.
pub fn drag_lamps(drag: &Drag, i: usize) -> u32 {
    let Some(lane) = drag.lanes.get(i) else { return 0 };
    if lane.empty {
        return 0;
    }
    if let (Some(dq), DragRules::Mtm1) = (lane.dq, drag.rules) {
        return if dq == Dq::RedLight { lamp::DQ } else { 0 };
    }
    if let Some(dq) = lane.dq {
        return if dq == Dq::NotStaged { 0 } else { lamp::DQ };
    }
    let mut bits = (if lane.state >= staged::PRESTAGED { lamp::PRESTAGE } else { 0 }) | (if lane.state >= staged::STAGED { lamp::STAGE } else { 0 });
    // The game's `1 << (int(timer * 8) + 1)`: the Stage lamp's own bit for the first eighth, then the three ambers.
    if drag.phase == DragPhase::Tree {
        bits |= 1 << (min(3.0, (drag.tree * 8.0).floor()) as u32 + 1);
    }
    if drag.phase == DragPhase::Go {
        bits |= lamp::GO;
    }
    bits
}

/// How far (ft) a staging truck's front tyre still has to roll, or None when it is to hold.
pub fn staging_distance(drag: &Drag, i: usize, front: &[f64; 3], depth: f64) -> Option<f64> {
    let lane = drag.lanes.get(i)?;
    if settled(lane) {
        return None;
    }
    if drag.phase == DragPhase::Prestage && lane.state < staged::PRESTAGED {
        return Some(PRESTAGE_PAST_FT - local(&lane.beams.prestage, front).z);
    }
    if drag.phase == DragPhase::Stage && lane.state < staged::STAGED {
        return Some(min(0.85, max(0.0, depth)) * lane.gap - local(&lane.beams.stage, front).z);
    }
    None
}

/// The speed (ft/s) a staging truck is driven at, `distance` feet short of where it stops.
pub fn stage_speed(distance: f64) -> f64 {
    if !(distance > 0.0) {
        return 0.0;
    }
    min(MAX_STAGE_SPEED, (distance * 2.0 * STAGE_DECEL_K).powf(0.25))
}

/// Whether a lane's truck is still on its way to a staging beam.
pub fn still_staging(drag: &Drag, i: usize) -> bool {
    drag.lanes.get(i).is_some_and(|lane| {
        !settled(lane)
            && ((drag.phase == DragPhase::Prestage && lane.state < staged::PRESTAGED)
                || (drag.phase == DragPhase::Stage && lane.state < staged::STAGED))
    })
}

/// A computer truck's pedals through its pass, once launched and until the finish beam: flat out on the straight,
/// eased past `WHEELIE_PITCH`.
pub const WHEELIE_PITCH: f64 = 0.35;
pub const WHEELIE_THROTTLE: f64 = 0.5;
pub const DRAG_STRAIGHT: f64 = 0.08;
pub const DRAG_SLIP: f64 = 0.12;
pub fn drag_pedals(c: &mut openphotex_sim::mtm2::ControlState, pitch: f64, slip: f64) {
    if c.steer.abs() > DRAG_STRAIGHT || slip.abs() > DRAG_SLIP {
        return;
    }
    c.throttle = if pitch > WHEELIE_PITCH { WHEELIE_THROTTLE } else { 1.0 };
    c.brake_front = 0.0;
    c.brake_rear = 0.0;
}

/// A row for the places: whether the truck finished, its race time and whether it is out.
#[derive(Debug, Clone, Copy)]
pub struct PlaceRow {
    pub finished: bool,
    pub race_time: f64,
    pub dq: bool,
}

/// The places: finishers by time, then trucks still running, then those that are out.
pub fn drag_places(rows: &[PlaceRow]) -> Vec<u32> {
    let mut order: Vec<usize> = (0..rows.len()).collect();
    order.sort_by(|&a, &b| {
        let (ra, rb) = (&rows[a], &rows[b]);
        let key = if ra.dq != rb.dq {
            if ra.dq { 1.0 } else { -1.0 }
        } else if ra.finished != rb.finished {
            if ra.finished { -1.0 } else { 1.0 }
        } else if ra.finished {
            ra.race_time - rb.race_time
        } else {
            0.0
        };
        key.partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut places = vec![0; rows.len()];
    for (k, &i) in order.iter().enumerate() {
        places[i] = k as u32 + 1;
    }
    places
}

/// The mirror of a course for the other lane: reflected across the strip's centre line.
pub fn mirror_course(course: &[SitStraightInput], centre: &[f64; 3], heading: f64) -> Vec<SitStraightInput> {
    let d = [heading.sin(), heading.cos()];
    let flip = |p: [f64; 3]| -> [f64; 3] {
        let (rx, rz) = (p[0] - centre[0], p[2] - centre[2]);
        let along = rx * d[0] + rz * d[1];
        [2.0 * (centre[0] + d[0] * along) - p[0], p[1], 2.0 * (centre[2] + d[1] * along) - p[2]]
    };
    course.iter().map(|s| SitStraightInput { start_ft: flip(s.start_ft), end_ft: flip(s.end_ft), ..s.clone() }).collect()
}
