//! Port of `src/sim/mtm2/truck/recovery.ts`: stuck trucks, the reset, the helicopter and its flight
//! (MTM2_PHYSICS.md §10.3).
//!
//! `heli_timer` is both the stuck count-down (negative) and the flight time (positive).
//! - `update_stuck` is the check the game runs inside the position integrator; `step_truck` calls it when the step
//!   context carries a `recovery` context.
//! - `reset_truck` lifts the truck 10 ft, levels it and faces it down the course (the player).
//! - `lift_off` starts the helicopter; `helicopter_step` replaces the truck step while it flies.
//! - `press_helicopter_key` is the player's Helicopter key.

use crate::mtm2::constants::difficulty;
use crate::mtm2::math::{euler_to_matrix, hypot2, wrap_pi};
use crate::mtm2::truck::params::Mtm2TruckParams;
use crate::mtm2::truck::state::{CarryRates, Mtm2TruckState};
use crate::mtm2::world::course::{CourseArc, CourseSegment, Point3};
use crate::mtm2::world::ground::Mtm2Ground;

pub const STUCK_LIMIT_S: f64 = -5.0;
pub const STUCK_SPEED: f64 = 15.0;
pub const RESET_LIFT_FT: f64 = 10.0;
pub const FLIGHT_S: f64 = 15.0;
pub const FLIGHT_QUEUE_S: f64 = 5.0;
pub const CARRY_S: f64 = 10.0;
pub const HOVER_RATE: f64 = 5.0;
pub const HOVER_DESCENT_S: f64 = 4.0;
pub const HELI_KEY_TIMER: f64 = -15.0;
pub const HELI_IDLE_RPM: f64 = 800.0;

/// What the race tells the stuck checks about one truck (§10.3).
#[derive(Debug, Clone, Copy, Default)]
pub struct RecoveryContext {
    /// The race clock runs and the game is not paused.
    pub racing: bool,
    /// The player's own truck (the reset applies to it).
    pub player: bool,
    /// Driven by the autopilot (CPU trucks, or the player on Full Autopilot).
    pub autopilot: bool,
    pub difficulty: i32,
    /// Summit Rumble: no course, so the reset and lift keep the heading and position.
    pub summit: bool,
    /// A drag race before 3 course segments: the checks wait.
    pub drag_gated: bool,
    /// The truck's current course segment and the one before it, when there is a course.
    pub segment: Option<CourseSegment>,
    pub previous: Option<CourseSegment>,
    /// Other trucks in flight on the same segment (each adds 5 s to a lift).
    pub others_in_flight: f64,
    /// +0x17a8: a Professional CPU truck lifts off instead of being reset in place.
    pub pro_lift: bool,
    /// MTM1's rule (MTM1_MONSTER_EXE_ANALYSIS.md 11.2): a CPU truck that misses a checkpoint is lifted on every
    /// difficulty.
    pub missed_lift: bool,
}

/// What the stuck checks did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryAction {
    Reset,
    Lift,
    CpuReset,
}

fn no_wheel_down(s: &Mtm2TruckState) -> bool {
    s.tires.iter().all(|t| !t.on_ground)
}

/// The truck's radius (+0xfb8): to the outer edge of the front right tire.
pub fn truck_radius(p: &Mtm2TruckParams) -> f64 {
    let hub = p.hubs[0];
    hypot2(hub[0].abs() + p.tire_width_ft * 0.5, hub[2] + p.tire_radius_ft)
}

fn zero_motion(s: &mut Mtm2TruckState) {
    s.bvel = [0.0; 3];
    s.rates = [0.0; 3];
}

fn heading_to(dx: f64, dz: f64) -> f64 {
    dx.atan2(dz)
}

/// The point an arc reaches at a heading from its centre.
fn arc_point(seg: &CourseArc, angle: f64) -> Point3 {
    [seg.centre[0] + angle.sin() * seg.radius, seg.centre[1], seg.centre[2] + angle.cos() * seg.radius]
}

fn update_matrix(s: &mut Mtm2TruckState) {
    let e = s.euler;
    euler_to_matrix(e[0], e[1], e[2], &mut s.matrix);
}

/// The reset (0x46fd30): only while racing, with hull contacts and no wheel down. Returns whether it happened.
/// `contacts` is this step's hull contact count.
pub fn reset_truck(s: &mut Mtm2TruckState, rc: &RecoveryContext, contacts: u32) -> bool {
    if !rc.racing || contacts == 0 || !no_wheel_down(s) {
        return false;
    }
    s.heli_timer = 0.0;
    zero_motion(s);
    s.euler[0] = 0.0;
    s.euler[1] = 0.0;
    s.pos[1] += RESET_LIFT_FT;
    if let (false, Some(seg)) = (rc.summit, &rc.segment) {
        let target = match seg {
            CourseSegment::Arc(a) => arc_point(a, a.exit_angle),
            CourseSegment::Straight(st) => st.end,
        };
        s.euler[2] = heading_to(target[0] - s.pos[0], target[2] - s.pos[2]);
    }
    update_matrix(s);
    true
}

/// The lift-off (0x470190): while racing with hull contacts and no wheel down, or whenever the stuck timer is below
/// -5 s. Returns whether it happened.
pub fn lift_off(
    s: &mut Mtm2TruckState, p: &Mtm2TruckParams, ground: &dyn Mtm2Ground, rc: &RecoveryContext, contacts: u32,
) -> bool {
    let stuck = s.heli_timer < STUCK_LIMIT_S;
    if !stuck && (!rc.racing || contacts == 0 || !no_wheel_down(s)) {
        return false;
    }
    s.heli_timer = FLIGHT_S + FLIGHT_QUEUE_S * rc.others_in_flight;
    let mut carry = CarryRates { pitch: s.euler[0] * 0.1, roll: s.euler[1] * 0.1, heading: 0.0, x: 0.0, z: 0.0 };
    if let (false, Some(seg)) = (rc.summit, &rc.segment) {
        let (target, dir) = match seg {
            CourseSegment::Arc(a) => {
                let prev = match &rc.previous {
                    Some(CourseSegment::Straight(st)) => Some(st),
                    _ => None,
                };
                let dir = match prev {
                    Some(pv) => heading_to(pv.end[0] - pv.start[0], pv.end[2] - pv.start[2]),
                    None => s.euler[2],
                };
                (arc_point(a, a.entry_angle), dir)
            }
            CourseSegment::Straight(st) => (st.start, heading_to(st.end[0] - st.start[0], st.end[2] - st.start[2])),
        };
        carry.x = (s.pos[0] - target[0]) * 0.1;
        carry.z = (s.pos[2] - target[2]) * 0.1;
        carry.heading = wrap_pi(s.euler[2] - dir) * 0.1;
    }
    s.carry = carry;
    let mut hover = s.pos[1] - ground.height(s.pos[0], s.pos[2]);
    if hover < 0.0 {
        hover = truck_radius(p) * 2.0;
    }
    s.hover = hover;
    zero_motion(s);
    true
}

/// The Professional CPU reset (0x46f7b0): onto its segment's start, 10 ft up, facing along it.
pub fn cpu_reset_truck(s: &mut Mtm2TruckState, rc: &RecoveryContext) {
    zero_motion(s);
    s.heli_timer = 0.0;
    s.euler[0] = 0.0;
    s.euler[1] = 0.0;
    if let Some(CourseSegment::Straight(seg)) = &rc.segment {
        s.pos[0] = seg.start[0];
        s.pos[1] = seg.start[1] + RESET_LIFT_FT;
        s.pos[2] = seg.start[2];
        s.euler[2] = heading_to(seg.end[0] - seg.start[0], seg.end[2] - seg.start[2]);
    } else {
        s.pos[1] += RESET_LIFT_FT;
    }
    update_matrix(s);
}

/// The stuck checks of the position integrator (§10.3), after the velocity update. `speed` is the world speed,
/// `contacts` this step's hull contact count, `at_rest` whether the step zeroed the velocity. Performs the reset or
/// lift-off it decides on and returns which.
pub fn update_stuck(
    s: &mut Mtm2TruckState, p: &Mtm2TruckParams, ground: &dyn Mtm2Ground, rc: &RecoveryContext, speed: f64,
    contacts: u32, at_rest: bool, dt: f64,
) -> Option<RecoveryAction> {
    if rc.autopilot && rc.racing && !rc.drag_gated {
        if s.heli_timer <= 0.0 && speed < STUCK_SPEED {
            s.heli_timer -= dt;
        } else if s.heli_timer < 0.0 {
            s.heli_timer += dt;
            if s.heli_timer > 0.0 {
                s.heli_timer = 0.0;
            }
        }
    }
    if rc.player {
        if s.heli_timer <= 0.0 && contacts > 0 && no_wheel_down(s) {
            if s.heli_timer > STUCK_LIMIT_S {
                s.heli_timer -= dt;
                if s.heli_timer >= STUCK_LIMIT_S {
                    return if at_rest { at_rest_action(s, p, ground, rc, contacts) } else { None };
                }
                if reset_truck(s, rc, contacts) {
                    return Some(RecoveryAction::Reset);
                }
            }
        } else {
            s.heli_timer += dt;
            if s.heli_timer > 0.0 {
                s.heli_timer = 0.0;
            }
        }
    }
    if s.heli_timer < STUCK_LIMIT_S && lift_off(s, p, ground, rc, contacts) {
        return Some(RecoveryAction::Lift);
    }
    if at_rest { at_rest_action(s, p, ground, rc, contacts) } else { None }
}

fn at_rest_action(
    s: &mut Mtm2TruckState, p: &Mtm2TruckParams, ground: &dyn Mtm2Ground, rc: &RecoveryContext, contacts: u32,
) -> Option<RecoveryAction> {
    // The caller (0x46da30) acts only in the racing state (4), not through the countdown.
    if !rc.racing {
        return None;
    }
    if rc.player {
        return if reset_truck(s, rc, contacts) { Some(RecoveryAction::Reset) } else { None };
    }
    if rc.difficulty < difficulty::PROFESSIONAL || rc.pro_lift {
        return if lift_off(s, p, ground, rc, contacts) { Some(RecoveryAction::Lift) } else { None };
    }
    cpu_reset_truck(s, rc);
    Some(RecoveryAction::CpuReset)
}

/// One step of helicopter flight (0x46ed90), in place of the truck step while `heli_timer` is positive.
pub fn helicopter_step(s: &mut Mtm2TruckState, ground: &dyn Mtm2Ground, dt: f64) {
    s.rpm += (HELI_IDLE_RPM - s.rpm) * dt;
    if s.heli_timer == FLIGHT_S {
        for t in s.tires.iter_mut() {
            t.on_ground = false;
        }
    }
    let t = s.heli_timer;
    if t < CARRY_S {
        let c = s.carry;
        s.euler[0] -= c.pitch * dt;
        s.euler[1] -= c.roll * dt;
        s.euler[2] -= c.heading * dt;
        s.pos[0] -= c.x * dt;
        s.pos[2] -= c.z * dt;
        s.hover += (if t <= HOVER_DESCENT_S { -HOVER_RATE } else { HOVER_RATE }) * dt;
        s.pos[1] = ground.height(s.pos[0], s.pos[2]) + s.hover;
        update_matrix(s);
    }
    s.heli_timer -= dt;
    if s.heli_timer <= 0.0 {
        s.heli_timer = 0.0;
        s.hover = 0.0;
        s.depths = [-9999.0; 16];
    }
}

/// The player's Helicopter key: call the helicopter, or drop the truck from it.
pub fn press_helicopter_key(s: &mut Mtm2TruckState, drag_race: bool, summit: bool) {
    if drag_race || summit {
        return;
    }
    if s.heli_timer == 0.0 {
        s.heli_timer = HELI_KEY_TIMER;
    } else {
        s.heli_timer = 0.0;
        s.carry.heading = 0.0;
        s.carry.x = 0.0;
        s.carry.z = 0.0;
    }
}
