//! Port of OpenMTM2's `src/game/cpu-control.js`: a computer truck keeping control (an addition, not the game's).
//!
//! The course autopilot steers for its line, weaves at speed and never catches a slide. This runs after the
//! autopilot, on its controls: it damps the weave, catches a slide (counter-steer and less throttle, never in the
//! air, never by braking), lets a drift be (in a corner, a slide toward the outside with the yaw rate no faster than
//! the path's), backs round a slow truck facing the wrong way, and steers clear of what is ahead (`cpu_avoid_step`).
//! The steering added is taken back before the next autopilot step.

use crate::cpu_pace::wrap_pi;
use crate::obstacle_avoid::{avoid_obstacles, Avoid, Circle, AVOID};
use openphotex_sim::mtm2::{gear, hypot2, js_sign, max, min, ControlState, Mtm2TruckState};

/// Steering lock, radians.
const LOCK: f64 = 0.45;

/// The figures (see the JS for each one's meaning).
pub struct CpuControlFigures {
    pub slip_ok: f64,
    pub slip_full: f64,
    pub slip_gain: f64,
    pub slip_ease: f64,
    pub yaw_damp: f64,
    pub min_speed: f64,
    pub min_wheels: usize,
    pub wrong_way: f64,
    pub wrong_speed: f64,
    pub turned: f64,
    pub turn_s: f64,
    pub oversteer: f64,
}

pub const CPU_CONTROL: CpuControlFigures = CpuControlFigures {
    slip_ok: 0.18,
    slip_full: 0.5,
    slip_gain: 1.3,
    slip_ease: 0.5,
    yaw_damp: 0.08,
    min_speed: 25.0,
    min_wheels: 3,
    wrong_way: 2.1,
    wrong_speed: 25.0,
    turned: 1.0,
    turn_s: 3.0,
    oversteer: 1.8,
};

fn clamp(v: f64, lo: f64, hi: f64) -> f64 {
    max(lo, min(hi, v))
}

/// A truck's memory: the steering added last step, and a three-point turn under way (its seconds).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CpuControl {
    pub bias: f64,
    pub turn: Option<f64>,
    pub slip_ok: f64,
    pub slip_full: f64,
    pub slip_gain: f64,
    pub slip_ease: f64,
    pub yaw_damp: f64,
    pub min_speed: f64,
    pub min_wheels: usize,
    pub wrong_way: f64,
    pub wrong_speed: f64,
    pub turned: f64,
    pub turn_s: f64,
    pub oversteer: f64,
    pub avoid: Avoid,
}

pub fn create_cpu_control() -> CpuControl {
    let t = &CPU_CONTROL;
    CpuControl {
        slip_ok: t.slip_ok,
        slip_full: t.slip_full,
        slip_gain: t.slip_gain,
        slip_ease: t.slip_ease,
        yaw_damp: t.yaw_damp,
        min_speed: t.min_speed,
        min_wheels: t.min_wheels,
        wrong_way: t.wrong_way,
        wrong_speed: t.wrong_speed,
        turned: t.turned,
        turn_s: t.turn_s,
        oversteer: t.oversteer,
        avoid: AVOID,
        ..Default::default()
    }
}

/// `create_cpu_control` with ai-lab tuning over the figures.
pub fn create_cpu_control_tuned(t: Option<&crate::cpu_pace::AiTuning>) -> CpuControl {
    let mut m = create_cpu_control();
    let Some(t) = t else { return m };
    if let Some(v) = t.slip_ok { m.slip_ok = v; }
    if let Some(v) = t.slip_full { m.slip_full = v; }
    if let Some(v) = t.slip_gain { m.slip_gain = v; }
    if let Some(v) = t.slip_ease { m.slip_ease = v; }
    if let Some(v) = t.yaw_damp { m.yaw_damp = v; }
    if let Some(v) = t.oversteer { m.oversteer = v; }
    if let Some(v) = t.avoid_steer { m.avoid.steer = v; }
    if let Some(v) = t.avoid_look_s { m.avoid.look_s = v; }
    if let Some(v) = t.avoid_margin_ft { m.avoid.margin_ft = v; }
    if let Some(v) = t.avoid_close_share { m.avoid.close_share = v; }
    if let Some(v) = t.avoid_ease { m.avoid.ease = v; }
    if let Some(v) = t.avoid_half_width_ft { m.avoid.half_width_ft = v; }
    m
}

/// Take back the steering added last step, before the autopilot runs.
pub fn cpu_control_before(m: &mut CpuControl, c: &mut ControlState) {
    if m.bias != 0.0 && !m.bias.is_nan() {
        c.steer -= m.bias;
    }
    m.bias = 0.0;
}

/// One step after the autopilot. `aim` a point down the course or None, `curvature` the signed curvature of the
/// truck's course segment. Returns true while it backs round.
pub fn cpu_control_step(m: &mut CpuControl, state: &mut Mtm2TruckState, dt: f64, aim: Option<&[f64; 3]>, curvature: f64) -> bool {
    let t = *m;
    let (vx, vz) = (state.bvel[0], state.bvel[2]);
    let speed = hypot2(vx, vz);
    // Facing the wrong way, slow: back round.
    if let Some(aim) = aim {
        let err = wrap_pi((aim[0] - state.pos[0]).atan2(aim[2] - state.pos[2]) - state.euler[2]);
        let c = &mut state.controls;
        if let Some(time) = m.turn.as_mut() {
            *time += dt;
            if err.abs() < t.turned || *time > t.turn_s {
                m.turn = None;
                c.gear = gear::FIRST;
            } else {
                c.gear = gear::REVERSE;
                c.throttle = 0.7;
                c.brake_front = 0.0;
                c.brake_rear = 0.0;
                // Backing with the wheel turned away from the course swings the nose toward it.
                let before = c.steer;
                let sign = if err == 0.0 || err.is_nan() { 1.0 } else { js_sign(err) };
                c.steer = -sign * LOCK;
                c.rear_steer = -c.steer * 0.33;
                m.bias = c.steer - before;
                return true;
            }
        } else if err.abs() > t.wrong_way && speed < t.wrong_speed && c.gear != gear::REVERSE {
            m.turn = Some(0.0);
            return true;
        }
    }
    if speed < t.min_speed || vz < 0.0 {
        return false;
    }
    // In the air, or on two wheels: the wheel does nothing, and a turned wheel on landing trips the truck.
    if state.tires.iter().filter(|w| w.on_ground).count() < t.min_wheels {
        return false;
    }
    let slip = vx.atan2(vz);
    let c = &mut state.controls;
    let before = c.steer;
    // The weave, damped (`rates[2]` is the yaw rate, positive turning right, as positive steering turns).
    let mut steer = c.steer - t.yaw_damp * state.rates[2] * (speed / 100.0);
    // A slide: toward the travel, off the throttle.
    let over = slip.abs() - t.slip_ok;
    if over > 0.0 {
        let w = min(1.0, over / (t.slip_full - t.slip_ok));
        // In a corner, travel toward the outside with the truck turning no faster than the path is a drift: the
        // autopilot's wheel stands.
        let drift = curvature != 0.0
            && js_sign(slip) == -js_sign(curvature)
            && state.rates[2].abs() < (speed * curvature).abs() * t.oversteer;
        if !drift {
            steer = steer * (1.0 - w) + clamp(slip * t.slip_gain, -LOCK, LOCK) * w;
        }
        c.throttle *= 1.0 - t.slip_ease * w;
        c.brake_front = min(c.brake_front, 0.2);
        c.brake_rear = min(c.brake_rear, 0.2);
    }
    c.steer = clamp(steer, -LOCK, LOCK);
    c.rear_steer = -c.steer * 0.33;
    m.bias = c.steer - before;
    false
}

/// Steer clear of what lies ahead (obstacle_avoid.rs), after `cpu_control_step`. Not while backing round.
pub fn cpu_avoid_step(m: &mut CpuControl, state: &mut Mtm2TruckState, obstacles: &[Circle], aim: Option<&[f64; 3]>) {
    if m.turn.is_some() || obstacles.is_empty() {
        return;
    }
    let (steer, ease) = avoid_obstacles(state, obstacles, aim, &m.avoid);
    if steer == 0.0 || steer.is_nan() {
        return;
    }
    let c = &mut state.controls;
    let before = c.steer;
    c.steer = clamp(c.steer + steer, -LOCK, LOCK);
    c.rear_steer = -c.steer * 0.33;
    m.bias += c.steer - before;
    c.throttle *= ease;
}
