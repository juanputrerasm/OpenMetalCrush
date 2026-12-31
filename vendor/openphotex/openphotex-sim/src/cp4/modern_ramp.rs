//! Port of `src/sim/cp4/modern-ramp.ts`: Community Patch 4's modern ramps (OpenMTM2 docs/CP4_EXE_ANALYSIS.md 25.2, read
//! from the beta 0.55 hotfix 3 executable, 0x14021c700, with the changes of beta 0.56 hotfix 2, 0x140301200,
//! docs/CP4_056_FEATURES.md 5.3; its author published no source code). A ramp whose SIT record
//! has an `M` block ("Mramp front,centre,rear") keeps the truck's nose from dropping at its lip and launches it as the
//! three values say:
//!
//! - while an axle on the ground stands on the ramp, the ramp holds the truck;
//! - held and driving up it, the truck's pitch rate turns its body to the slope under its axles, and to the ramp's own
//!   slope once the front axle is past the lip (only for a truck that came onto the ramp over its foot);
//! - when both axles are in the air and the rear one is past the lip, the ramp lets go, once: a nose that is dropping
//!   stops, then each axle's speed upward takes (value / 100 - 1) of the ramp's own launch speed (the speed up the ramp
//!   times its slope), front and rear, and the truck's own the centre's. 100, 100, 100 adds nothing.
//!
//! Beta 0.56: a rear axle still on something level with the lip (a box or another ramp behind it) is in the air too, but
//! only a ramp with values of its own then launches; a truck standing steeper than 60 degrees is neither turned nor
//! launched; and an axle off the ramp's plan is as high as its tires' bottom, when they stand on a thing the ground's
//! height does not know or the ramp's foot is off the ground.
//!
//! It runs once after the physics, on every truck. A truck's pitch is `rates[1]`, positive with the nose going down.

use crate::mtm2::collide::ramp::SimRamp;
use crate::mtm2::math::{body_to_world, hypot2, world_to_body};
use crate::mtm2::truck::params::Mtm2TruckParams;
use crate::mtm2::truck::state::Mtm2TruckState;
use crate::mtm2::world::wrap::wrap_delta;

/// The time the held truck's body takes to reach the slope, seconds.
pub const MODERN_RAMP_ALIGN_S: f64 = 0.08;
/// How much of what the physics did to the last pitch rate is taken off the next.
const ALIGN_LEAD: f64 = 0.5;
const ARM_MIN: f64 = 1e-4;
/// The least of the wheelbase the axles' arms are apart level, for the pitch to mean anything: 60 degrees.
const ARM_SHARE: f64 = 0.5;
/// A rear tire's bottom this far under the lip still leaves the ramp; a ramp's foot this far off the ground is raised.
const LIP_FT: f64 = 2.0;
const RAISED_FT: f64 = 2.0;
/// A tire's bottom this far over the ground stands on something else, feet.
const OFF_GROUND_FT: f64 = 0.6;

/// What a truck's ramps remember between two calls.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ModernRampState {
    /// The ramp holding the truck, its place in the level's list.
    pub held: Option<usize>,
    /// It came onto that ramp over its foot.
    pub over_foot: bool,
    /// The nose-up rate the last call set, None when it set none.
    pub rate: Option<f64>,
}

/// A point in the ramp's plan: across its middle line, and how far behind its middle (towards the foot).
fn on_plan(r: &SimRamp, x: f64, z: f64, world_ft: f64) -> (f64, f64) {
    let (dx, dz) = (wrap_delta(r.pos[0] - x, world_ft), wrap_delta(r.pos[2] - z, world_ft));
    (r.cos_psi * dx - r.sin_psi * dz, r.sin_psi * dx + r.cos_psi * dz)
}

/// Whether an axle at `p` stands on the ramp: over it, or up to a tire's radius past the lip at the lip's height.
fn stands_on(r: &SimRamp, p: &[f64; 3], tire_ft: f64, world_ft: f64) -> bool {
    let ((across, back), half) = (on_plan(r, p[0], p[2], world_ft), r.length * 0.5);
    across.abs() <= r.width * 0.5 && back <= half && (-half <= back || (-half - tire_ft <= back && r.pos[1] + r.height - tire_ft <= p[1]))
}

/// The height under an axle at `p`, for the slope the truck stands on: the ground's, or where its tires' bottom is.
fn height_under(r: &SimRamp, p: &[f64; 3], tire_ft: f64, down: bool, ground_ft: f64, world_ft: f64) -> f64 {
    let ((across, back), bottom) = (on_plan(r, p[0], p[2], world_ft), p[1] - tire_ft);
    if !(across.abs() > r.width * 0.5 || back.abs() > r.length * 0.5) || !(bottom - ground_ft > OFF_GROUND_FT) {
        return ground_ft;
    }
    if down {
        return bottom;
    }
    if r.pos[1] - ground_ft <= RAISED_FT { ground_ft } else { bottom.min(r.pos[1]) }
}

/// The launch: `v_f` and `v_r` the axles' speeds upward, `arm_f` and `arm_r` what one radian a second of pitch adds to
/// them, `ideal` the ramp's launch speed. The truck's new speed upward and pitch rate, or None when nothing changes.
pub fn modern_ramp_launch(values: &[f64; 3], v_f: f64, v_r: f64, arm_f: f64, arm_r: f64, ideal: f64) -> Option<(f64, f64)> {
    let [front, centre, rear] = *values;
    if front == 100.0 && centre == 100.0 && rear == 100.0 {
        return None;
    }
    if !(ideal > 0.0) || (arm_f - arm_r).abs() < ARM_MIN {
        return None;
    }
    let (f, r) = ((front / 100.0 - 1.0) * ideal + v_f, (rear / 100.0 - 1.0) * ideal + v_r);
    let pitch = (f - r) / (arm_f - arm_r);
    Some(((centre / 100.0 - 1.0) * ideal + (f - pitch * arm_f), pitch))
}

/// One call for one truck, after its step and its ground contacts. `ramps`: the level's (those with no `modern` are
/// passed over); `ground_at`: the ground's height with the ramps on it; `dt`: the time since the last call, seconds.
pub fn step_modern_ramps(m: &mut ModernRampState, s: &mut Mtm2TruckState, p: &Mtm2TruckParams, ramps: &[SimRamp], ground_at: impl Fn(f64, f64) -> f64, dt: f64, world_ft: f64) {
    let last = m.rate.take();
    let (mat, tire) = (s.matrix, p.tire_radius_ft);
    let (fz, rz, fy, ry) = (p.hubs[0][2], p.hubs[2][2], s.axles[0].travel, s.axles[1].travel);
    let mut front = body_to_world(&mat, &[0.0, fy, fz]);
    let mut rear = body_to_world(&mat, &[0.0, ry, rz]);
    let (arm_f, arm_r) = (body_to_world(&mat, &[0.0, -fz, fy])[1], body_to_world(&mat, &[0.0, -rz, ry])[1]);
    for k in 0..3 {
        front[k] += s.pos[k];
        rear[k] += s.pos[k];
    }
    let front_down = s.tires[0].compression > 0.0 || s.tires[1].compression > 0.0;
    let rear_down = s.tires[2].compression > 0.0 || s.tires[3].compression > 0.0;

    let before = m.held;
    let mut leaving = None;
    let under = ramps.iter().position(|r| r.modern.is_some() && ((front_down && stands_on(r, &front, tire, world_ft)) || (rear_down && stands_on(r, &rear, tire, world_ft))));
    if under.is_some() {
        m.held = under;
    } else if let Some((i, r)) = m.held.and_then(|i| Some((i, ramps.get(i)?))) {
        let half = r.length * 0.5;
        let (across, back) = on_plan(r, rear[0], rear[2], world_ft);
        let flying = !front_down && (!rear_down || rear[1] - tire >= r.pos[1] + r.height - LIP_FT);
        let in_air = flying && back <= half && across.abs() <= r.width * 0.5 + tire;
        // In the air over the ramp still: it holds on until the rear axle is a tire past the lip.
        if !in_air || !(-half - tire <= back || -half <= on_plan(r, front[0], front[2], world_ft).1) {
            m.held = None;
            leaving = (in_air && !(rear_down && r.modern == Some([100.0; 3]))).then_some(i);
        }
    } else {
        m.held = None;
    }
    match m.held {
        None => m.over_foot = false,
        Some(i) if m.held != before => m.over_foot = on_plan(&ramps[i], rear[0], rear[2], world_ft).1 > ramps[i].length * 0.5,
        _ => {}
    }

    let v = body_to_world(&mat, &s.bvel);
    let wheelbase = (fz - rz).abs();
    let upright = wheelbase > 0.0 && (arm_f - arm_r).abs() >= wheelbase * ARM_SHARE;
    if let Some(r) = leaving.map(|i| &ramps[i]) {
        if !upright {
            return;
        }
        // The nose would drop: it does not.
        if (arm_f - arm_r) * s.rates[1] < 0.0 {
            s.rates[1] = 0.0;
        }
        let along = v[0] * r.sin_psi + v[2] * r.cos_psi;
        let ideal = if along > 0.0 && r.length > 0.0 { (along * r.height) / r.length } else { 0.0 };
        let values = r.modern.unwrap_or([100.0; 3]);
        if let Some((up, pitch)) = modern_ramp_launch(&values, arm_f * s.rates[1] + v[1], arm_r * s.rates[1] + v[1], arm_f, arm_r, ideal) {
            s.bvel = world_to_body(&mat, &[v[0], up, v[2]]);
            s.rates[1] = pitch;
        }
        return;
    }
    let Some(r) = m.held.map(|i| &ramps[i]) else { return };
    if !m.over_foot || !upright || !(v[0] * r.sin_psi + v[2] * r.cos_psi > 0.0) {
        return;
    }
    let nose_up = if arm_f - arm_r > 0.0 { 1.0 } else { -1.0 };
    let nose = body_to_world(&mat, &[0.0, 0.0, if fz < rz { -1.0 } else { 1.0 }]);
    let level = hypot2(nose[0], nose[2]);
    let pitch = nose[1].atan2(level);
    let slope = if on_plan(r, front[0], front[2], world_ft).1 < -r.length * 0.5 {
        if level > 0.0 && r.length > 0.0 { (((nose[0] * r.sin_psi + nose[2] * r.cos_psi) / level) * (r.height / r.length)).atan() } else { 0.0 }
    } else {
        let under = |a: &[f64; 3], down| height_under(r, a, tire, down, ground_at(a[0], a[2]), world_ft);
        (under(&front, front_down) - under(&rear, rear_down)).atan2(hypot2(front[0] - rear[0], front[2] - rear[2]))
    };
    let err = slope - pitch;
    let mut rate = err / MODERN_RAMP_ALIGN_S;
    if dt > 0.0 && err.abs() < (rate * dt).abs() {
        rate = err / dt;
    }
    if let Some(last) = last {
        rate -= (s.rates[1] * nose_up - last) * ALIGN_LEAD;
    }
    m.rate = Some(rate);
    s.rates[1] = rate * nose_up;
}
