//! Port of OpenMTM2's `src/game/racer-recovery.js`: a computer racer's own way out of trouble on a circuit (an
//! addition, not the game's): the helicopter only as a last resort, and never on a clock that runs while the truck is
//! getting somewhere.
//!
//! - A missed checkpoint (`returns`): the truck weighs, at once and again every `REPLAN_S`, the quickest way back
//!   through the gate: reversing to the gate's approach side, turning round and driving back round, or the
//!   helicopter (weighed at `HELI_COST_S`). A gate once given up to the helicopter is not planned for again.
//! - Stuck (`unsticks`): a truck that wants to go and cannot first shoves a truck in front of it, then backs out
//!   turning, then drives round to one side and back onto the course, the other side on the next try.
//! - No way through: the helicopter after `ESCAPE_TRIES` manoeuvres, or `ESCAPE_LIMIT_S` seconds without getting
//!   clear, or once it has lain over for `OVER_S`.
//! - Seeing a threat coming (`threats`, Race & Rumble's enemy blockers): the racer steers off the line a blocker is
//!   closing on and keeps its foot down.
//!
//! The course autopilot writes the controls first; `racer_recovery_step` then leaves them, nudges the steering, or
//! writes its own.

use crate::cpu_pace::wrap_pi;
use crate::rumble_ai::{create_rumble_driver, drive_to_point, DriveOptions, RumbleDriver};
use openphotex_sim::mtm2::{gear, hypot2, max, min, ControlState, Mtm2TruckState};

pub const RETURN_BACK_FT: f64 = 70.0;
pub const RETURN_PAST_FT: f64 = 60.0;
pub const RETURN_SPEED: f64 = 75.0;
pub const THROUGH_SPEED: f64 = 60.0;
pub const REVERSE_SPEED: f64 = 28.0;
pub const REVERSE_FT: f64 = 110.0;
pub const REVERSE_ACROSS_FT: f64 = 30.0;
pub const REVERSE_TURN: f64 = 0.9;
pub const TURN_COST_S: f64 = 3.0;
pub const HELI_COST_S: f64 = 6.0;
pub const REPLAN_S: f64 = 2.0;
pub const RETURN_STALL_S: f64 = 4.0;
pub const RETURN_PROGRESS_FT: f64 = 8.0;
pub const STUCK_FT_S: f64 = 4.0;
pub const STUCK_S: f64 = 1.2;
pub const STALL_FT: f64 = 12.0;
pub const STALL_S: f64 = 4.0;
pub const PUSH_FT: f64 = 28.0;
pub const PUSH_S: f64 = 1.2;
pub const BACK_S: f64 = 1.5;
pub const ROUND_S: f64 = 2.6;
pub const ROUND_FT: f64 = 55.0;
pub const ROUND_TURN: f64 = 0.9;
pub const CLEAR_FT: f64 = 70.0;
pub const ESCAPE_TRIES: u32 = 4;
pub const ESCAPE_LIMIT_S: f64 = 15.0;
pub const EVADE_FT: f64 = 150.0;
pub const EVADE_CLOSING: f64 = 10.0;
pub const EVADE_MISS_FT: f64 = 24.0;
pub const EVADE_LOOK_S: f64 = 2.2;
pub const EVADE_STEER: f64 = 0.22;
pub const OVER_UP: f64 = 0.3;
pub const OVER_S: f64 = 3.0;

const STEER_LOCK: f64 = 0.45;

fn clamp(v: f64, lo: f64, hi: f64) -> f64 {
    max(lo, min(hi, v))
}
fn flat(a: &[f64; 3], b: &[f64; 3]) -> f64 {
    hypot2(a[0] - b[0], a[2] - b[2])
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Course,
    Return,
    Push,
    Back,
    Round,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Approach,
    Through,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plan {
    Reverse,
    Turn,
    Heli,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stall {
    pub pos: [f64; 2],
    pub time: f64,
}

/// A racer's recovery memory.
#[derive(Debug, Clone, PartialEq)]
pub struct RacerRecovery {
    pub returns: bool,
    pub unsticks: bool,
    pub mode: Mode,
    pub timer: f64,
    pub phase: Option<Phase>,
    pub plan: Option<Plan>,
    pub replan: f64,
    pub return_time: f64,
    pub slow: f64,
    pub stall: Option<Stall>,
    pub tries: u32,
    pub stuck_time: f64,
    pub anchor: Option<[f64; 3]>,
    pub side: f64,
    pub bias: f64,
    pub over: f64,
    pub closest: f64,
    pub since: f64,
    pub driver: RumbleDriver,
    /// The gate (its position) given up to the helicopter, not driven back to again.
    pub gave_up: Option<[f64; 3]>,
    pub heading: f64,
    pub push_at: [f64; 3],
}

pub fn create_racer_recovery(returns: bool, unsticks: bool) -> RacerRecovery {
    RacerRecovery {
        returns,
        unsticks,
        mode: Mode::Course,
        timer: 0.0,
        phase: None,
        plan: None,
        replan: 0.0,
        return_time: 0.0,
        slow: 0.0,
        stall: None,
        tries: 0,
        stuck_time: 0.0,
        anchor: None,
        side: 1.0,
        bias: 0.0,
        over: 0.0,
        closest: f64::INFINITY,
        since: 0.0,
        driver: create_rumble_driver(0.5),
        gave_up: None,
        heading: 0.0,
        push_at: [0.0; 3],
    }
}

/// A missed gate: its position, the way it is driven through, its half size.
#[derive(Debug, Clone, Copy)]
pub struct MissedGate {
    pub pos: [f64; 3],
    pub psi: f64,
    pub half: [f64; 3],
}

/// The quickest way back through a missed gate, with each way's cost in seconds (reverse, turn, heli).
pub fn return_plan(state: &Mtm2TruckState, gate: &MissedGate) -> (Plan, [f64; 3]) {
    let dir = [gate.psi.sin(), gate.psi.cos()];
    let approach = [gate.pos[0] - dir[0] * RETURN_BACK_FT, gate.pos[2] - dir[1] * RETURN_BACK_FT];
    let to_approach = hypot2(approach[0] - state.pos[0], approach[1] - state.pos[2]);
    let toward = (approach[0] - state.pos[0]).atan2(approach[1] - state.pos[2]);
    // The gate in the truck's frame: ahead (+) or behind (-), and to the side.
    let heading = state.euler[2];
    let (sin, cos) = (heading.sin(), heading.cos());
    let (rx, rz) = (gate.pos[0] - state.pos[0], gate.pos[2] - state.pos[2]);
    let (ahead, across) = (rx * sin + rz * cos, rx * cos - rz * sin);
    let facing = wrap_pi(heading - gate.psi).abs();
    let reverse = if ahead < 0.0 && -ahead < REVERSE_FT && across.abs() < REVERSE_ACROSS_FT && facing < REVERSE_TURN {
        to_approach / REVERSE_SPEED
    } else {
        f64::INFINITY
    };
    // Driving round costs the distance and both turns.
    let turn = to_approach / RETURN_SPEED
        + TURN_COST_S * (wrap_pi(toward - heading).abs() + wrap_pi(gate.psi - toward).abs()) / std::f64::consts::PI;
    let heli = HELI_COST_S;
    let kind = if reverse <= turn && reverse <= heli {
        Plan::Reverse
    } else if turn <= heli {
        Plan::Turn
    } else {
        Plan::Heli
    };
    (kind, [reverse, turn, heli])
}

/// Whether a manoeuvre out of a jam (shove, back out, go round) is under way.
fn escaping(r: &RacerRecovery) -> bool {
    matches!(r.mode, Mode::Push | Mode::Back | Mode::Round)
}

/// Whether the truck is in its own hands now (the course autopilot's stuck timer must not run).
pub fn racer_recovering(r: Option<&RacerRecovery>) -> bool {
    r.is_some_and(|r| r.mode != Mode::Course)
}

/// Take back the last step's dodge from the steering before the autopilot runs.
pub fn racer_recovery_before(r: &mut RacerRecovery, c: &mut ControlState) {
    if r.bias != 0.0 && !r.bias.is_nan() {
        c.steer -= r.bias;
    }
    r.bias = 0.0;
}

/// A threat to dodge: its position and world velocity.
#[derive(Debug, Clone, Copy)]
pub struct Threat {
    pub pos: [f64; 3],
    pub vel: [f64; 3],
}

/// One step's view: the gate missed, a point down the course, the other trucks' positions and the threats.
pub struct RecoveryView<'a> {
    pub dt: f64,
    pub missed: Option<MissedGate>,
    pub aim: Option<[f64; 3]>,
    pub trucks: Option<&'a [[f64; 3]]>,
    pub threats: Option<&'a [Threat]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// The autopilot's controls stand.
    Course,
    /// Written here.
    Own,
    /// Call the helicopter.
    Heli,
}

/// One step, after the course autopilot.
pub fn racer_recovery_step(r: &mut RacerRecovery, s: &mut Mtm2TruckState, ctx: &RecoveryView<'_>) -> Verdict {
    let dt = ctx.dt;
    // Lying over: nothing to drive with.
    r.over = if s.matrix[4] < OVER_UP { r.over + dt } else { 0.0 };
    if r.over > OVER_S && (r.unsticks || (r.returns && ctx.missed.is_some())) {
        r.over = 0.0;
        return give_up(r, &mut s.controls);
    }
    // A gate given up to the helicopter stays given up until it is passed.
    if ctx.missed.is_none() {
        r.gave_up = None;
    }
    let gave_up = match (ctx.missed, r.gave_up) {
        (Some(m), Some(g)) => g[0] == m.pos[0] && g[2] == m.pos[2],
        _ => false,
    };
    // Stuck on the way back to a gate: the manoeuvres below, then back to the gate.
    if r.returns && ctx.missed.is_some() && !escaping(r) && !gave_up {
        return return_step(r, s, ctx);
    }
    if r.mode == Mode::Return {
        leave(r, &mut s.controls);
    }
    if !r.unsticks && !escaping(r) {
        return Verdict::Course;
    }

    if r.mode != Mode::Course {
        r.stuck_time += dt;
        if r.anchor.is_some_and(|a| flat(&s.pos, &a) > CLEAR_FT) {
            leave(r, &mut s.controls);
            r.tries = 0;
            r.stuck_time = 0.0;
            r.anchor = None;
            return Verdict::Course;
        }
        if r.stuck_time > ESCAPE_LIMIT_S {
            return give_up(r, &mut s.controls);
        }
        r.timer -= dt;
        if r.timer <= 0.0 {
            // Each manoeuvre leads to the next: a shove, then backing out, then round; round ends back on the course.
            match r.mode {
                Mode::Push => start_back(r),
                Mode::Back => {
                    r.mode = Mode::Round;
                    r.timer = ROUND_S;
                    r.heading = s.euler[2] + r.side * ROUND_TURN;
                }
                _ => {
                    r.mode = Mode::Course;
                    r.slow = 0.0;
                    r.stall = None;
                    s.controls.gear = gear::FIRST;
                    return Verdict::Course;
                }
            }
        }
        match r.mode {
            Mode::Push => {
                // Full throttle at the truck in the way, aimed past its side toward the open road.
                let target = r.push_at;
                let heading = (target[0] - s.pos[0]).atan2(target[2] - s.pos[2]);
                let c = &mut s.controls;
                c.gear = gear::FIRST;
                c.throttle = 1.0;
                c.brake_front = 0.0;
                c.brake_rear = 0.0;
                steer(c, wrap_pi(heading - s.euler[2]) * 1.4, dt);
            }
            Mode::Back => {
                let c = &mut s.controls;
                c.gear = gear::REVERSE;
                c.throttle = 0.8;
                c.brake_front = 0.0;
                c.brake_rear = 0.0;
                steer(c, -r.side * STEER_LOCK, dt);
            }
            _ => {
                let point = [s.pos[0] + r.heading.sin() * ROUND_FT, s.pos[1], s.pos[2] + r.heading.cos() * ROUND_FT];
                s.controls.gear = gear::FIRST;
                drive_to_point(s, &mut r.driver, &point, 30.0, 0.0, dt, DriveOptions::default());
            }
        }
        return Verdict::Own;
    }

    // On the course: watch for being stuck.
    let forward = s.bvel[2];
    let c = &s.controls;
    let wants = c.throttle > 0.3 && c.gear != gear::REVERSE;
    r.slow = if wants && forward.abs() < STUCK_FT_S { r.slow + dt } else { 0.0 };
    let w = r.stall.get_or_insert(Stall { pos: [s.pos[0], s.pos[2]], time: 0.0 });
    if hypot2(s.pos[0] - w.pos[0], s.pos[2] - w.pos[1]) > STALL_FT {
        w.pos = [s.pos[0], s.pos[2]];
        w.time = 0.0;
    } else {
        w.time += dt;
    }
    let stall_time = w.time;
    if r.anchor.is_some_and(|a| flat(&s.pos, &a) > CLEAR_FT) {
        r.tries = 0;
        r.anchor = None;
        r.stuck_time = 0.0;
    }
    if r.slow > STUCK_S || stall_time > STALL_S {
        return start_escape(r, s, ctx);
    }

    dodge(r, s, ctx);
    Verdict::Course
}

fn steer(c: &mut ControlState, cmd: f64, dt: f64) {
    c.steer += (clamp(cmd, -STEER_LOCK, STEER_LOCK) - c.steer) * min(1.0, 6.66 * dt);
    c.steer = clamp(c.steer, -STEER_LOCK, STEER_LOCK);
    c.rear_steer = -c.steer * 0.33;
}

fn leave(r: &mut RacerRecovery, c: &mut ControlState) {
    r.mode = Mode::Course;
    r.phase = None;
    r.slow = 0.0;
    r.stall = None;
    r.driver = create_rumble_driver(0.5);
    if c.gear == gear::REVERSE {
        c.gear = gear::FIRST;
    }
}

fn give_up(r: &mut RacerRecovery, c: &mut ControlState) -> Verdict {
    leave(r, c);
    r.tries = 0;
    r.anchor = None;
    r.stuck_time = 0.0;
    Verdict::Heli
}

fn start_back(r: &mut RacerRecovery) {
    r.mode = Mode::Back;
    r.timer = BACK_S;
}

/// Stuck: a new try, the side alternating; a truck right in front is shoved first.
fn start_escape(r: &mut RacerRecovery, s: &mut Mtm2TruckState, ctx: &RecoveryView<'_>) -> Verdict {
    r.slow = 0.0;
    r.stall = None;
    if r.anchor.is_none() {
        r.anchor = Some(s.pos);
        r.stuck_time = 0.0;
    }
    r.tries += 1;
    if r.tries > ESCAPE_TRIES {
        return give_up(r, &mut s.controls);
    }
    // The side toward the course first, then the other.
    let to_aim = match ctx.aim {
        Some(aim) => wrap_pi((aim[0] - s.pos[0]).atan2(aim[2] - s.pos[2]) - s.euler[2]),
        None => 0.0,
    };
    r.side = if r.tries == 1 {
        if to_aim >= 0.0 { 1.0 } else { -1.0 }
    } else {
        -r.side
    };
    let heading = s.euler[2];
    let blocker = ctx.trucks.unwrap_or(&[]).iter().find(|p| {
        let (dx, dz) = (p[0] - s.pos[0], p[2] - s.pos[2]);
        hypot2(dx, dz) < PUSH_FT && (dx * heading.sin() + dz * heading.cos()) > 0.0
    });
    match blocker {
        Some(b) if r.tries % 2 == 1 => {
            // Fight back: drive at the side of the truck in the way, toward the course.
            let (px, pz) = (heading.cos(), -heading.sin());
            r.push_at = [b[0] + px * r.side * 12.0, b[1], b[2] + pz * r.side * 12.0];
            r.mode = Mode::Push;
            r.timer = PUSH_S;
        }
        _ => start_back(r),
    }
    Verdict::Own
}

/// Steer off the line of a threat closing in, the dodge kept to be taken back next step.
fn dodge(r: &mut RacerRecovery, s: &mut Mtm2TruckState, ctx: &RecoveryView<'_>) {
    let mine = world_vel(s);
    let mut best = 0.0;
    let mut best_urgency = 0.0;
    for t in ctx.threats.unwrap_or(&[]) {
        let (rx, rz) = (t.pos[0] - s.pos[0], t.pos[2] - s.pos[2]);
        let d = hypot2(rx, rz);
        if d > EVADE_FT || d < 1.0 {
            continue;
        }
        let (vx, vz) = (t.vel[0] - mine[0], t.vel[2] - mine[2]);
        let closing = -(rx * vx + rz * vz) / d;
        if closing < EVADE_CLOSING {
            continue;
        }
        // Its nearest pass, if both hold their course.
        let v2 = vx * vx + vz * vz;
        let when = clamp(-(rx * vx + rz * vz) / (if v2 == 0.0 || v2.is_nan() { 1.0 } else { v2 }), 0.0, EVADE_LOOK_S);
        let miss = hypot2(rx + vx * when, rz + vz * when);
        if miss > EVADE_MISS_FT {
            continue;
        }
        let urgency = 1.0 - when / EVADE_LOOK_S;
        if urgency <= best_urgency {
            continue;
        }
        best_urgency = urgency;
        // Away from the side it comes from.
        let bearing = wrap_pi(rx.atan2(rz) - s.euler[2]);
        best = -(if bearing >= 0.0 { 1.0 } else { -1.0 }) * EVADE_STEER * (0.4 + 0.6 * urgency);
    }
    if best == 0.0 || f64::is_nan(best) {
        return;
    }
    let c = &mut s.controls;
    let before = c.steer;
    c.steer = clamp(c.steer + best, -STEER_LOCK, STEER_LOCK);
    c.rear_steer = -c.steer * 0.33;
    r.bias = c.steer - before;
    // Foot down: a racer outruns a blocker rather than braking into it.
    c.throttle = max(c.throttle, 0.9);
    c.brake_front = 0.0;
    c.brake_rear = 0.0;
}

fn world_vel(s: &Mtm2TruckState) -> [f64; 3] {
    let (m, [x, y, z]) = (&s.matrix, s.bvel);
    [m[0] * x + m[1] * y + m[2] * z, m[3] * x + m[4] * y + m[5] * z, m[6] * x + m[7] * y + m[8] * z]
}

/// Driving back through a missed gate: backing up to its approach side, or round to it; then through it.
fn return_step(r: &mut RacerRecovery, s: &mut Mtm2TruckState, ctx: &RecoveryView<'_>) -> Verdict {
    let dt = ctx.dt;
    let gate = ctx.missed.expect("a missed gate");
    if r.mode != Mode::Return {
        leave(r, &mut s.controls);
        r.mode = Mode::Return;
        r.phase = Some(Phase::Approach);
        r.return_time = 0.0;
        r.replan = 0.0;
        r.plan = None;
        r.closest = f64::INFINITY;
        r.since = 0.0;
    }
    r.return_time += dt;
    r.replan -= dt;
    // Since the first jam on the way back: clear of it, or the helicopter after `ESCAPE_LIMIT_S` in all.
    if let Some(a) = r.anchor {
        r.stuck_time += dt;
        if flat(&s.pos, &a) > CLEAR_FT {
            r.anchor = None;
            r.tries = 0;
            r.stuck_time = 0.0;
        } else if r.stuck_time > ESCAPE_LIMIT_S {
            return give_up(r, &mut s.controls);
        }
    }
    if r.phase == Some(Phase::Approach) && (r.plan.is_none() || r.replan <= 0.0) {
        let (plan, _) = return_plan(s, &gate);
        if plan == Plan::Heli {
            r.gave_up = Some(gate.pos);
            return give_up(r, &mut s.controls);
        }
        // A new way: its own progress to watch.
        if Some(plan) != r.plan {
            r.closest = f64::INFINITY;
            r.since = 0.0;
        }
        r.plan = Some(plan);
        r.replan = REPLAN_S;
    }
    let dir = [gate.psi.sin(), gate.psi.cos()];
    let rel = [s.pos[0] - gate.pos[0], s.pos[2] - gate.pos[2]];
    let along = rel[0] * dir[0] + rel[1] * dir[1];
    let across = (rel[0] * dir[1] - rel[1] * dir[0]).abs();
    let approach = [gate.pos[0] - dir[0] * RETURN_BACK_FT, gate.pos[1], gate.pos[2] - dir[1] * RETURN_BACK_FT];
    let width = max(15.0, gate.half[0]);
    if r.phase == Some(Phase::Approach) && (flat(&s.pos, &approach) < 25.0 || (along < -30.0 && across < width)) {
        r.phase = Some(Phase::Through);
        r.closest = f64::INFINITY;
        r.since = 0.0;
        if s.controls.gear == gear::REVERSE {
            s.controls.gear = gear::FIRST;
        }
    } else if r.phase == Some(Phase::Through) && along > 30.0 {
        // Past the gate and still not through it: round again.
        r.phase = Some(Phase::Approach);
        r.plan = None;
    }
    let point = if r.phase == Some(Phase::Approach) {
        approach
    } else {
        [gate.pos[0] + dir[0] * RETURN_PAST_FT, gate.pos[1], gate.pos[2] + dir[1] * RETURN_PAST_FT]
    };
    // Headway toward where it is going; none for a while is a jam, got out of as any other.
    let left = flat(&s.pos, &point);
    if left < r.closest - RETURN_PROGRESS_FT {
        r.closest = left;
        r.since = 0.0;
    } else {
        r.since += dt;
    }
    if r.since > RETURN_STALL_S {
        r.since = 0.0;
        r.closest = f64::INFINITY;
        r.plan = None;
        return start_escape(r, s, ctx);
    }
    if r.phase == Some(Phase::Approach) && r.plan == Some(Plan::Reverse) {
        // Backing straight to the approach point, the nose still the course's way.
        let back = wrap_pi((s.pos[0] - point[0]).atan2(s.pos[2] - point[2]) - s.euler[2]);
        let fwd = s.bvel[2];
        let c = &mut s.controls;
        c.gear = gear::REVERSE;
        c.throttle = clamp((REVERSE_SPEED + fwd) * 0.05, 0.2, 1.0);
        c.brake_front = 0.0;
        c.brake_rear = 0.0;
        steer(c, clamp(-back * 1.6, -STEER_LOCK, STEER_LOCK), dt);
        return Verdict::Own;
    }
    let speed = if r.phase == Some(Phase::Approach) { RETURN_SPEED } else { THROUGH_SPEED };
    drive_to_point(s, &mut r.driver, &point, speed, 0.0, dt, DriveOptions { detour: true, ..DriveOptions::default() });
    Verdict::Own
}
