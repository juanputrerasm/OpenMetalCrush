//! Port of `src/sim/mtm2/truck/controls.ts`: the player's keyboard controls (MONSTER_EXE_ANALYSIS.md §7, routine
//! 0x584490).
//!
//! - Keys ramp the pedals rather than switching them. The routine scales the frame time by 0x7fff / 0x10000 first,
//!   so every rate below runs at about half its stored value: the throttle and brakes rise at 3.5 × dt′ and fall at
//!   8 × dt′, dt′ ≈ dt / 2.
//! - With automatic shifting, braking while stopped or rolling backwards selects Reverse and the brake key then
//!   drives; accelerating in Reverse selects first gear again. In a drag race this waits until the truck has passed
//!   more than 3 course segments.
//! - Without automatic shifting the game leaves the throttle where it is when the accelerator is released (only braking
//!   clears it). Not kept (OpenMetalCrush PR, och-dx, 2026-12-14): the throttle falls on release with manual shifting
//!   too, as it does in automatic.
//! - Steering keeps the shaped angle s. Each frame the linear angle 0.45 · (|s| / 0.45)^(1/e) is recovered with the
//!   previous exponent, moved by dt′ while a turn key is held (and back towards 0 at 4 × dt′ when not), clamped to
//!   ±0.45, and shaped again: s = sign · 0.45 · (|lin| / 0.45)^e, e = (1 + 0.25 · response) · clamp(|v_fwd| · 0.025,
//!   1, 1.1).
//! - The rear wheels steer −0.33 × the front, and −0.4125 × in drag mode.
//!
//! A joystick or wheel (routine 0x5853b0) sets the controls directly, with no ramps, after the keyboard routine and
//! once per sub-step: see `apply_joystick`.
//!
//! Community Patch 3 (OpenMTM2's CP3_EXE_ANALYSIS.md, "Steering model") keeps that routine as its "Original (1998)"
//! steering model and adds an "Expo" one, with a steering range (the share of the stick's throw that reaches full
//! lock, 90 % in both) and, for Expo, a cubic blend and an ease-off with speed. Its steering response reaches 2,
//! where the game's INI stops at 1.

use crate::mtm2::constants::{difficulty, gear, CONTROLS};
use crate::mtm2::math::{max, min};

/// The routine's frame-time scale: a 16.16 multiply by 0x7fff.
pub const KEY_DT_SCALE: f64 = 32767.0 / 65536.0;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct KeyInput {
    pub accelerate: bool,
    pub brake: bool,
    pub left: bool,
    pub right: bool,
    /// Edge-triggered manual shift keys.
    pub shift_up: bool,
    pub shift_down: bool,
}

/// Opt-in MTM drivetrain options. Unconfigured controls always use disabled().
/// Saved selections are preselected for the first opt-in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MtmPhysicsOptions {
    /// V1: driven wheels can rotate against the truck's direction of movement.
    pub directional_wheelspin: bool,
    /// V2: improve torque delivery in a powered forward-to-reverse transition.
    pub reverse_traction_assist: bool,
    /// V3: retain the basic directional wheelspin through zero road speed.
    pub continuous_reversal_wheelspin: bool,
    /// V8: increase available torque at low speed.
    pub launch_torque_assist: bool,
    /// V8: allow traction-limited rear-wheel spin when launching.
    pub launch_wheelspin: bool,
    /// V9: retain wheel momentum during a powered direction change.
    pub reversal_wheelspin_momentum: bool,
    /// V9.1: sustain wheelspin near standstill, fading over the first 5 mph.
    pub reversal_wheelspin_floor: bool,
}

impl Default for MtmPhysicsOptions {
    fn default() -> Self {
        Self {
            directional_wheelspin: true,
            reverse_traction_assist: true,
            continuous_reversal_wheelspin: true,
            launch_torque_assist: true,
            launch_wheelspin: true,
            reversal_wheelspin_momentum: true,
            reversal_wheelspin_floor: true,
        }
    }
}

impl MtmPhysicsOptions {
    pub const fn disabled() -> Self {
        Self {
            directional_wheelspin: false,
            reverse_traction_assist: false,
            continuous_reversal_wheelspin: false,
            launch_torque_assist: false,
            launch_wheelspin: false,
            reversal_wheelspin_momentum: false,
            reversal_wheelspin_floor: false,
        }
    }

    /// Resolve the master switch and dependencies without changing saved selections.
    pub fn effective(mut self, master: bool) -> Self {
        if !master {
            return Self::disabled();
        }
        self.continuous_reversal_wheelspin &= self.directional_wheelspin;
        self.reversal_wheelspin_momentum &= self.continuous_reversal_wheelspin;
        self.reversal_wheelspin_floor &= self.continuous_reversal_wheelspin;
        self
    }
}

/// The controls; also the gearbox state of `drivetrain::step_gearbox` (the TS `GearboxState` is a subset of it).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ControlState {
    pub throttle: f64,
    pub brake_front: f64,
    pub brake_rear: f64,
    /// Optional MTM handbrake, independent of the service brake.
    pub handbrake: bool,
    pub mtm_physics_options: MtmPhysicsOptions,
    /// Front steering angle, rad (positive right).
    pub steer: f64,
    pub rear_steer: f64,
    pub gear: i32,
    pub shift_request: i32,
    /// Optional handling (not the game's): the automatic box takes shift requests too, then holds the gear.
    pub auto_override: bool,
    pub shift_hold: bool,
    /// The steering exponent from the previous frame.
    pub steer_exponent: f64,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ControlContext {
    pub dt: f64,
    pub auto_shift: bool,
    /// Body forward speed, ft/s.
    pub forward_speed: f64,
    pub drag_mode: bool,
    /// Course segments passed (the drag-race gate).
    pub segments: f64,
    /// MONSTER.INI steering response / 10 (1 when None; Community Patch 3 takes it to 2).
    pub steering_response: Option<f64>,
    /// Community Patch 3's `steerCurveMode`: 0 the game's power curve (the default), 1 "Expo".
    pub steer_curve_mode: Option<i32>,
    /// Community Patch 3's `steerRange`, 5 to 100: the percentage of the stick's throw that reaches full lock (90).
    pub steer_range: Option<f64>,
    /// Community Patch 3's `steerExpo`, 0 to 100: the Expo curve's share of x³ against x.
    pub steer_expo: Option<f64>,
    /// Community Patch 3's `steerSpeedSens`, 0 to 100: how much the Expo curve eases off up to 88 ft/s (35).
    pub steer_speed_sens: Option<f64>,
    /// Difficulty (the joystick's Rookie steering scale); Intermediate when None.
    pub difficulty: Option<i32>,
}

/// A joystick or wheel, each axis -1..1 from its calibrated centre.
#[derive(Debug, Clone, Copy, Default)]
pub struct JoystickInput {
    /// Steering, positive right.
    pub x: f64,
    /// Pedals: negative is the throttle, positive the brake.
    pub y: f64,
    /// The dead zone as a fraction of the throw (MONSTER.INI `nullZone` / 65536); 0 when None.
    pub dead_zone: Option<f64>,
    pub shift_up: bool,
    pub shift_down: bool,
}

/// The controls at rest in `gear` (gear::FIRST in the TS default).
pub fn create_control_state(gear: i32) -> ControlState {
    ControlState {
        throttle: 0.0,
        brake_front: 0.0,
        brake_rear: 0.0,
        handbrake: false,
        // Standalone simulation and unconfigured sessions retain stock behavior.
        mtm_physics_options: MtmPhysicsOptions::disabled(),
        steer: 0.0,
        rear_steer: 0.0,
        gear,
        shift_request: 0,
        auto_override: false,
        shift_hold: false,
        steer_exponent: 1.0 + 0.25,
    }
}

/// Apply one frame of keyboard input to the pedals, gear selection and steering.
pub fn apply_keyboard(c: &mut ControlState, keys: &KeyInput, ctx: &ControlContext) {
    let dt = ctx.dt * KEY_DT_SCALE;
    let up = CONTROLS.ramp_up_per_sec * dt;
    let down = CONTROLS.ramp_down_per_sec * dt;
    let drag_gate = ctx.drag_mode && ctx.segments < 4.0;

    if keys.accelerate {
        if ctx.auto_shift && !drag_gate && c.gear == gear::REVERSE {
            c.gear = gear::FIRST;
        }
        c.brake_front = 0.0;
        c.brake_rear = 0.0;
        c.throttle = min(1.0, c.throttle + up);
    } else if (!ctx.auto_shift || c.gear != gear::REVERSE) && c.throttle != 0.0 {
        c.throttle = max(0.0, c.throttle - down);
    }

    if !keys.brake {
        if c.brake_front != 0.0 || c.brake_rear != 0.0 {
            c.brake_front = max(0.0, c.brake_front - down);
            c.brake_rear = max(0.0, c.brake_rear - down);
        }
        if c.gear == gear::REVERSE && ctx.auto_shift && c.throttle != 0.0 {
            c.throttle = max(0.0, c.throttle - down);
        }
    } else if !ctx.auto_shift || c.gear == gear::PARK || drag_gate || ctx.forward_speed > 0.0 {
        c.throttle = 0.0;
        c.brake_front = min(1.0, c.brake_front + up);
        c.brake_rear = min(1.0, c.brake_rear + up);
    } else {
        c.gear = gear::REVERSE;
        c.brake_front = 0.0;
        c.brake_rear = 0.0;
        c.throttle = min(1.0, c.throttle + up);
    }

    steer_keys(c, keys.left, keys.right, dt, ctx);

    if keys.shift_down {
        c.shift_request = -1;
    }
    if keys.shift_up {
        c.shift_request = 1;
    }
}

fn steer_keys(c: &mut ControlState, left: bool, right: bool, dt: f64, ctx: &ControlContext) {
    let lock = CONTROLS.steer_lock;
    let sign = if c.steer < 0.0 { -1.0 } else { 1.0 };
    let mut lin = sign * lock * (c.steer.abs() / lock).powf(1.0 / c.steer_exponent);
    let back = dt * CONTROLS.steer_return_factor;
    if left {
        lin -= dt;
        if lin < -lock {
            lin = -lock;
        }
    } else if lin < 0.0 {
        lin += back;
        if lin > 0.0 {
            lin = 0.0;
        }
    }
    if right {
        lin += dt;
        if lin > lock {
            lin = lock;
        }
    } else if lin > 0.0 {
        lin -= back;
        if lin < 0.0 {
            lin = 0.0;
        }
    }
    let speed_factor = min(1.1, max(1.0, (ctx.forward_speed * 0.025).abs()));
    c.steer_exponent = (ctx.steering_response.unwrap_or(1.0) * 0.25 + 1.0) * speed_factor;
    c.steer = (if lin < 0.0 { -1.0 } else { 1.0 }) * lock * (lin.abs() / lock).powf(c.steer_exponent);
    c.rear_steer = rear_steer(c.steer, ctx.drag_mode);
}

/// An axis with the dead zone taken out and the rest stretched back to -1..1.
fn dead_zoned(v: f64, n: f64) -> f64 {
    let out = if v <= 0.0 {
        let o = v + n;
        if o > 0.0 { 0.0 } else { o }
    } else {
        let o = v - n;
        if o < 0.0 { 0.0 } else { o }
    };
    out / (1.0 - n)
}

/// Community Patch 3's steering defaults (its INI and its Reset Steering & Feedback).
pub struct Cp3Steer {
    pub range: f64,
    pub speed_sens: f64,
    pub ease_off: f64,
    pub ease_speed: f64,
}

pub const CP3_STEER: Cp3Steer = Cp3Steer { range: 90.0, speed_sens: 35.0, ease_off: 0.6, ease_speed: 88.0 };

/// The shaped steering of a stick at `x` (-1..1, dead zone already out), 0..1 of full lock: the game's power curve,
/// or Community Patch 3's Expo curve (`steer_curve_mode` 1).
pub fn joystick_steer(x: f64, ctx: &ControlContext) -> f64 {
    let speed_factor = min(1.1, max(1.0, (ctx.forward_speed * 0.025).abs()));
    let range = match ctx.steer_range {
        Some(r) if r > 4.0 && r < 101.0 => 100.0 / r,
        _ => 1.11,
    };
    let m = min(1.0, x.abs() * range);
    if ctx.steer_curve_mode == Some(1) {
        let expo = min(1.0, max(0.0, ctx.steer_expo.unwrap_or(0.0) / 100.0));
        let sens = min(1.0, max(0.0, ctx.steer_speed_sens.unwrap_or(CP3_STEER.speed_sens) / 100.0));
        let speed = min(1.0, ctx.forward_speed.abs() / CP3_STEER.ease_speed);
        return (1.0 - speed * sens * CP3_STEER.ease_off) * (m * m * m * expo + (1.0 - expo) * m);
    }
    let e = (ctx.steering_response.unwrap_or(1.0) * 2.0 + 1.0) * speed_factor;
    m.powf(e)
}

/// Apply one sub-step of joystick or wheel input (MONSTER_EXE_ANALYSIS.md §7). Steering follows the stick through a
/// steep power curve (`joystick_steer`); the pedal axis sets the throttle or the brakes directly, selecting Reverse
/// or first gear as the keyboard does with auto_shift.
pub fn apply_joystick(c: &mut ControlState, j: &JoystickInput, ctx: &ControlContext) {
    let n = j.dead_zone.unwrap_or(0.0);
    let mut x = dead_zoned(max(-1.0, min(1.0, j.x)), n);
    if ctx.difficulty.unwrap_or(difficulty::INTERMEDIATE) == difficulty::ROOKIE && !ctx.drag_mode {
        x *= 0.75;
    }
    let s = joystick_steer(x, ctx);
    c.steer = (if x < 0.0 { -s } else { s }) * CONTROLS.steer_lock;
    c.rear_steer = rear_steer(c.steer, ctx.drag_mode);

    if j.shift_up {
        c.shift_request = 1;
    }
    if j.shift_down {
        c.shift_request = -1;
    }

    let y = dead_zoned(max(-1.0, min(1.0, j.y)), n);
    let gate_open = !ctx.drag_mode || ctx.segments > 3.0;
    if y <= 0.0 {
        if ctx.auto_shift && gate_open && c.gear == gear::REVERSE {
            c.gear = gear::FIRST;
        }
        c.throttle = -y;
        c.brake_front = 0.0;
        c.brake_rear = 0.0;
        return;
    }
    if ctx.auto_shift && c.gear != gear::PARK && gate_open && y > 0.25 && ctx.forward_speed <= 0.0 {
        c.gear = gear::REVERSE;
        c.brake_front = 0.0;
        c.brake_rear = 0.0;
        c.throttle = y;
        return;
    }
    c.throttle = 0.0;
    c.brake_front = y;
    c.brake_rear = y;
}

/// The rear axle's steering angle for a front angle.
pub fn rear_steer(front: f64, drag_mode: bool) -> f64 {
    let rear = front * CONTROLS.rear_steer_factor;
    if drag_mode { rear * CONTROLS.rear_steer_drag_factor } else { rear }
}

#[cfg(test)]
mod mtm_physics_options_tests {
    use super::*;

    #[test]
    fn master_disables_every_optional_change_without_mutating_saved_choices() {
        let saved = MtmPhysicsOptions::default();
        assert_eq!(saved.effective(false), MtmPhysicsOptions::disabled());
        assert_eq!(saved.effective(true), saved);
    }

    #[test]
    fn reversal_dependencies_do_not_affect_independent_options() {
        let saved = MtmPhysicsOptions { directional_wheelspin: false, ..Default::default() };
        let effective = saved.effective(true);
        assert!(!effective.continuous_reversal_wheelspin);
        assert!(!effective.reversal_wheelspin_momentum);
        assert!(!effective.reversal_wheelspin_floor);
        assert!(effective.reverse_traction_assist);
        assert!(effective.launch_torque_assist && effective.launch_wheelspin);
        assert!(saved.continuous_reversal_wheelspin && saved.reversal_wheelspin_momentum);
        let saved = MtmPhysicsOptions { continuous_reversal_wheelspin: false, ..Default::default() };
        let effective = saved.effective(true);
        assert!(effective.directional_wheelspin);
        assert!(!effective.reversal_wheelspin_momentum && !effective.reversal_wheelspin_floor);
    }

    #[test]
    fn old_and_partial_physics_settings_get_compatible_defaults() {
        // serde's struct-level default supplies the unmentioned switches.
        let a = MtmPhysicsOptions { launch_torque_assist: false, ..Default::default() };
        assert!(!a.launch_torque_assist);
        assert!(a.launch_wheelspin);
        let b = MtmPhysicsOptions { reversal_wheelspin_momentum: false, ..Default::default() };
        assert!(!b.effective(true).reversal_wheelspin_momentum);
        assert!(b.effective(true).reversal_wheelspin_floor);
    }
}
