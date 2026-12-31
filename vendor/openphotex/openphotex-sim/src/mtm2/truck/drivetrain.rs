//! Port of `src/sim/mtm2/truck/drivetrain.ts`: engine, gearbox and drive force (MTM2_PHYSICS.md §5.2;
//! MONSTER_EXE_ANALYSIS.md §8.4, §8.5).
//!
//! - The engine rpm is updated inside each tire's longitudinal step, so it chases four targets per step, one per tire
//!   in FR, FL, RR, RL order. On the ground the target comes from that tire's forward speed (at least 800 rpm); in the
//!   air from the wheel's spin, at least throttle × limit, wound down by the brake.
//! - Torque follows the curve, times the throttle, times 1.1 for computer trucks on Professional on a Sonic track or
//!   0.9 for a human driver with automatic shifting. Community Patch 3's AI Speed multiplies computer trucks' torque
//!   too (OpenMTM2 docs/CP3_EXE_ANALYSIS.md 5).
//! - The gearbox shifts instantly: automatically between first and third gear at 7000 and 3500 rpm, or on request
//!   with manual shifting.

use crate::mtm2::constants::{difficulty, gear, ENGINE, GEAR_RATIOS, MPH_10};
use crate::mtm2::math::max;
use crate::mtm2::truck::controls::ControlState;
use std::f64::consts::PI;

const RPM_PER_RAD_S: f64 = 60.0 / (2.0 * PI);

/// Torque curve at full throttle, lb ft.
pub fn engine_torque(rpm: f64) -> f64 {
    ENGINE.torque_scale * ((ENGINE.a * rpm + ENGINE.b) * rpm + ENGINE.c)
}

/// The overall ratio of a gear number (0 in Park and Neutral).
pub fn gear_ratio(gear: i32) -> f64 {
    if gear < 0 { 0.0 } else { GEAR_RATIOS.get(gear as usize).copied().unwrap_or(0.0) }
}

/// The rpm a tire on the ground asks of the engine.
pub fn ground_target_rpm(transfer: f64, gear: i32, forward_speed: f64, tire_radius: f64, throttle: f64) -> f64 {
    let ratio = gear_ratio(gear);
    let target = if ratio == 0.0 {
        throttle * ENGINE.max_rpm
    } else {
        ((transfer * ratio * forward_speed * 60.0) / (tire_radius * 2.0 * PI)).abs()
    };
    if target < ENGINE.idle_rpm { ENGINE.idle_rpm } else { target }
}

/// The rpm a tire in the air asks of the engine: the wheel's spin, at least throttle × limit, no more than the limit,
/// then wound towards 0 by (16000 · brake + 3200) · dt.
pub fn air_target_rpm(transfer: f64, gear: i32, wheel_spin: f64, throttle: f64, brake: f64, dt: f64) -> f64 {
    let mut target = gear_ratio(gear) * wheel_spin * transfer * RPM_PER_RAD_S;
    let floor = throttle * ENGINE.max_rpm;
    if target < floor {
        target = floor;
    }
    if target > ENGINE.max_rpm {
        target = ENGINE.max_rpm;
    }
    let wind = (brake * 16000.0 + 3200.0) * dt;
    if target >= 0.0 {
        target -= wind;
        if target < 0.0 {
            target = 0.0;
        }
    } else {
        target += wind;
        if target > 0.0 {
            target = 0.0;
        }
    }
    target
}

/// The wheel spin (rad/s) a free wheel takes from the engine rpm, or None in Park and Neutral.
pub fn wheel_spin_from_rpm(rpm: f64, transfer: f64, gear: i32) -> Option<f64> {
    let ratio = gear_ratio(gear);
    if ratio == 0.0 { None } else { Some(rpm / (ratio * transfer * RPM_PER_RAD_S)) }
}

/// One tire's pull on the rpm: a first-order lag with rate 1/s. Capped at the limit on the ground.
pub fn chase_rpm(rpm: f64, target: f64, dt: f64, cap_at_limit: bool) -> f64 {
    let next = rpm + (target - rpm) * dt;
    if cap_at_limit && next > ENGINE.max_rpm { ENGINE.max_rpm } else { next }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct TorqueDriver {
    pub human: bool,
    pub auto_shift: bool,
    pub difficulty: i32,
    pub sonic_track: bool,
    /// Community Patch 3's AI Speed: computer trucks' torque times it. None or 1: none.
    pub ai_speed: Option<f64>,
    /// `Mtm2Rules::auto_shift_torque`. None: 0.9.
    pub auto_shift_torque: Option<f64>,
    /// The least torque is the engine's at this rpm (`Mtm2Rules::reverse_torque_rpm`, for a wheel it applies to).
    pub floor_rpm: Option<f64>,
}

/// Engine torque delivered at this rpm and throttle, with the driver gains, lb ft.
pub fn delivered_torque(rpm: f64, throttle: f64, driver: &TorqueDriver) -> f64 {
    let mut curve = engine_torque(rpm);
    if let Some(floor) = driver.floor_rpm {
        curve = max(curve, engine_torque(floor));
    }
    let mut torque = throttle * curve;
    if !driver.human && driver.difficulty == difficulty::PROFESSIONAL && driver.sonic_track {
        torque *= 1.1;
    }
    if let (false, Some(ai)) = (driver.human, driver.ai_speed) {
        if ai != 1.0 {
            torque *= ai;
        }
    }
    if driver.human && driver.auto_shift {
        torque *= driver.auto_shift_torque.unwrap_or(0.9);
    }
    torque
}

/// Drive force at one tire, lbf: half of its axle's share of the torque at the contact.
pub fn drive_force(transfer: f64, gear: i32, torque: f64, tire_radius: f64, axle_split: f64) -> f64 {
    transfer * gear_ratio(gear) * (torque / tire_radius) * axle_split * 0.5
}

#[derive(Debug, Clone, Copy, Default)]
pub struct GearboxContext {
    pub rpm: f64,
    pub auto_shift: bool,
    /// Body forward speed, ft/s.
    pub forward_speed: f64,
    /// A drag race whose truck has passed fewer than 3 course segments: P and N are adjacent.
    pub drag_staging: bool,
}

/// The gearbox step (0x477520). Automatic: up above 7000 rpm from first or second, down below 3500 rpm from second
/// or third; requests are ignored. Manual: up to third, and down to any gear at any speed but Park, which only a stopped
/// truck (under 0.1 ft/s either way) takes (OpenMetalCrush PR, och-dx, 2026-12-14; the game's own takes Neutral and
/// Reverse only when not rolling forward). Park holds both brakes on. With `auto_override` (optional handling, not the
/// game's) a request in automatic is taken as the manual box would, then the gear holds (`shift_hold`) until the
/// engine reaches its redline (up) or falls under the downshift rpm (down).
pub fn step_gearbox(b: &mut ControlState, ctx: &GearboxContext) {
    let rpm = ctx.rpm;
    let taken = ctx.auto_shift && b.auto_override && b.shift_request != 0;
    let auto_shift = ctx.auto_shift && !taken;
    let gear_before = b.gear;
    // Held: up only at the rev limit (the rpm is held to max_rpm on the ground, so just under it).
    let up_rpm = if b.shift_hold { ENGINE.max_rpm - 1.0 } else { ENGINE.upshift_rpm };
    let up = if auto_shift {
        rpm > up_rpm && b.gear >= gear::FIRST && b.gear <= gear::SECOND
    } else {
        b.shift_request > 0 && b.gear < gear::THIRD
    };
    if up {
        b.gear = if ctx.drag_staging && b.gear == gear::PARK { gear::NEUTRAL } else { b.gear + 1 };
    }
    let down = if auto_shift {
        rpm < ENGINE.downshift_rpm && b.gear >= gear::SECOND
    } else {
        b.shift_request < 0 && if ctx.auto_shift {
            // A request in automatic keeps the game's rule.
            b.gear > gear::FIRST || (b.gear > gear::PARK && ctx.forward_speed <= 0.0)
        } else {
            let next = if ctx.drag_staging && b.gear == gear::NEUTRAL { gear::PARK } else { b.gear - 1 };
            next > gear::PARK || (next == gear::PARK && ctx.forward_speed.abs() < 0.1)
        }
    };
    if down {
        b.gear = if ctx.drag_staging && b.gear == gear::NEUTRAL { gear::PARK } else { b.gear - 1 };
    }
    hold_after_shift(b, taken, auto_shift, gear_before);
    b.shift_request = 0;
    if b.gear == gear::PARK {
        b.brake_front = 1.0;
        b.brake_rear = 1.0;
    }
}

/// Below this speed a tire holds the truck still (static hold, §5.2).
pub const STATIC_HOLD_SPEED: f64 = MPH_10;

/// `auto_override`'s hold: set by a taken request, ended by the automatic box's own next shift.
pub fn hold_after_shift(b: &mut ControlState, taken: bool, auto_shift: bool, gear_before: i32) {
    if taken {
        b.shift_hold = true;
    } else if auto_shift && b.gear != gear_before {
        b.shift_hold = false;
    }
}
