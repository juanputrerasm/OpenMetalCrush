//! Port of `src/sim/evo/step.ts`: one vehicle step under the 4x4 Evolution model (OpenMTM2 docs/EVO2_PHYSICS.md
//! §3-§9).
//!
//! Evo's step descends from MTM2's: the same tire geometry, probes, hull contacts, sums, Euler integration and
//! post-step, which this module reuses from `mtm2`. What differs is here: the grip setup (§3.1), gravity (§4), drag
//! with the vehicle's own areas and coefficients (§8), the tires' grip with the tread table (§5.1), the driveline and
//! wheelspin (§5.3, §6) and the hull friction (§7). Not reproduced: Evo's catch-up for computer vehicles (the port's
//! autopilot has its own), the misfire and the crash timer (not traced), independent suspension (the solid-axle
//! post-step serves every vehicle).

use crate::evo::driveline::{
    evo_centre_split, evo_differential, evo_drive_inertia, evo_gear_ratio, evo_step_slip, evo_torque_at,
    step_evo_gearbox,
};
use crate::evo::params::EvoTruckParams;
use crate::evo::rules::{evo_surface_mu, evo_tread_factor};
use crate::mtm2::constants::{gear, G, MPH_10};
use crate::mtm2::math::{euler_to_matrix, hypot3, max, min, to_body, to_world, wrap_pi};
use crate::mtm2::truck::contacts::{solve_hull_contacts, ContactResult, HullFriction};
use crate::mtm2::truck::dynamics::{
    hold_rule, integrate_orientation, lateral_coefficient, probe_contacts, run_driveline, tire_frame, tire_geometry, StepContext,
    TireFrame,
};
use crate::mtm2::truck::recovery::{helicopter_step, update_stuck};
use crate::mtm2::truck::state::{create_truck_state, Mtm2TruckState};
use crate::mtm2::truck::trick::{trick_damping, trick_pitch_moment};
use crate::mtm2::truck::water_drag::fluid_areas;
use crate::mtm2::world::ground::ground_weather_grip;
use crate::mtm2::world::surface::surface_type;
use std::f64::consts::PI;

#[derive(Debug, Clone, PartialEq)]
pub struct EvoState {
    /// Wheelspin per tire, FR, FL, RR, RL (tire +0x11c).
    pub slip: [f64; 4],
    /// Centre split offsets and the live split, front and rear.
    pub split_offset: [f64; 2],
    pub split: [f64; 2],
    /// Differential shares per axle, [left, right].
    pub shares: [[f64; 2]; 2],
    /// The rpm the engine takes in Neutral (+0x688) and the live torque (+0x5d4).
    pub neutral_rpm: f64,
    pub torque: f64,
    /// Transfer case: 0 two-wheel drive, 1 4WD High, 2 4WD Low (+0x1240).
    pub transfer: i32,
    /// The handbrake (+0x1244).
    pub handbrake: bool,
    /// The effective final ratio of this step (+0x6c8).
    pub final_ratio: f64,
}

/// MTM2's truck state (`base`, which collisions, the post-step and the autopilot take) with the Evo state beside it.
#[derive(Debug, Clone, PartialEq)]
pub struct EvoTruckState {
    pub base: Mtm2TruckState,
    pub evo: EvoState,
}

impl std::ops::Deref for EvoTruckState {
    type Target = Mtm2TruckState;
    fn deref(&self) -> &Mtm2TruckState {
        &self.base
    }
}

impl std::ops::DerefMut for EvoTruckState {
    fn deref_mut(&mut self) -> &mut Mtm2TruckState {
        &mut self.base
    }
}

/// A vehicle at `pos` facing `heading`, in `gear`, with its Evo state.
pub fn create_evo_truck_state(pos: &[f64; 3], heading: f64, gear: i32, p: &EvoTruckParams) -> EvoTruckState {
    let spec = &p.evo.spec;
    EvoTruckState {
        base: create_truck_state(pos, heading, gear, Some(&p.base)),
        evo: EvoState {
            slip: [0.0; 4],
            split_offset: [0.0; 2],
            split: spec.torque_pct,
            shares: [[0.5, 0.5], [0.5, 0.5]],
            neutral_rpm: 0.0,
            torque: 0.0,
            // The reader starts in 4WD High when the vehicle has four-wheel drive (0x5ed4b0).
            transfer: if spec.drive_type != 0.0 { 1 } else { 0 },
            handbrake: false,
            final_ratio: spec.final_drive * spec.axle_ratio,
        },
    }
}

const TWO_PI: f64 = PI * 2.0;

fn dot(a: &[f64; 3], b: &[f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The grip setup (§3.1): each tire's CF this step, FR, FL, RR, RL.
pub fn evo_tire_cf(s: &EvoTruckState, p: &EvoTruckParams) -> [f64; 4] {
    let (spec, rules) = (&p.evo.spec, &p.evo.rules);
    let (cf_mod, brake_balance) = (p.evo.tire_cf_modifier, p.evo.brake_balance);
    let base = spec.tire_cf;
    let mut cf = base.map(|v| v * cf_mod);
    let c = &s.base.controls;
    let steer = c.steer;
    if steer < -0.0025 || steer > 0.0025 {
        if rules.steer_rear_grip_cut && s.base.bvel[2] * 0.681818 > 20.0 {
            let yaw = s.base.rates[2];
            if (yaw > 0.35 && steer > 0.0) || (yaw < -0.35 && steer < 0.0) {
                let k = max(0.0, (0.45 - steer.abs()) / 0.45);
                cf[2] = base[2] * k;
                cf[3] = base[3] * k;
            } else {
                cf[2] = base[2];
                cf[3] = base[3];
            }
        }
    } else {
        cf[0] = cf[2];
        cf[1] = cf[3];
    }
    if c.brake_front > 0.35 {
        if brake_balance < 0.5 {
            let k = 1.0 - brake_balance / 0.5;
            cf[0] = base[0] - k * base[0] * c.brake_front;
            cf[1] = base[1] - k * base[1] * c.brake_front;
        } else if brake_balance > 0.5 {
            let k = (brake_balance - 0.5) * 2.0;
            cf[2] = base[2] - k * base[2] * c.brake_rear;
            cf[3] = base[3] - k * base[3] * c.brake_rear;
        }
    }
    if s.evo.handbrake {
        cf[2] = base[2] * 0.1;
        cf[3] = base[3] * 0.1;
    }
    cf
}

/// Advance one vehicle by `dt`. The controls must already be set; collisions and the post-step
/// (`post_step_evo_truck` on `base`) come after.
pub fn step_evo_truck(s: &mut EvoTruckState, p: &EvoTruckParams, ctx: &StepContext<'_>, dt: f64) -> ContactResult {
    if s.base.heli_timer > 0.0 {
        helicopter_step(&mut s.base, ctx.ground, dt);
        s.base.splash = false;
        return ContactResult::default();
    }
    let (spec, rules) = (&p.evo.spec, &p.evo.rules);
    {
        let b = &mut s.base;
        let e = b.euler;
        euler_to_matrix(e[0], e[1], e[2], &mut b.matrix);
        b.prev_matrix = b.matrix;
        if !spec.rear_steer {
            b.controls.rear_steer = 0.0;
        }
        for i in 0..4 {
            tire_geometry(b, &p.base, i);
        }
        // Grip setup, effective final ratio, gearbox (§3). A host's own driveline (mtm2/truck/driveline_hook.rs), when
        // given, is instead of the gearbox and all of §5.2 to §6.
        if s.evo.handbrake && ctx.driveline.is_none() {
            b.controls.brake_rear = 1.0;
        }
    }
    let cf = if ctx.driveline.is_some() { spec.tire_cf.map(|v| v * p.evo.tire_cf_modifier) } else { evo_tire_cf(s, p) };
    let (b, e) = (&mut s.base, &mut s.evo);
    let m = b.matrix;
    e.final_ratio = spec.final_drive * spec.axle_ratio * if e.transfer == 2 { spec.xfr_low_ratio } else { 1.0 };
    let fr = e.final_ratio;
    let r = p.base.tire_radius_ft;
    if ctx.driveline.is_none() {
        step_evo_gearbox(&mut b.controls, spec, b.rpm, b.bvel[2], fr, r, p.base.auto_shift);
    }
    let c = b.controls;

    // Gravity (§4): Evo 2 pulls a vehicle with every tire off the ground at 1.75 g.
    let w_lb = p.base.weight_lb;
    let airborne = b.tires.iter().all(|t| !t.on_ground);
    let mass = w_lb / if airborne { rules.airborne_g } else { G };
    let speed = hypot3(b.bvel[0], b.bvel[1], b.bvel[2]);
    let mut force = [-w_lb * m[3], -w_lb * m[4], -w_lb * m[5]];

    // Drag (§8.1): the areas wetted and dry, the vehicle's own coefficients facing x, y, z.
    let mut drag = [0.0; 3];
    let fluid = fluid_areas(b, &p.base, ctx.ground);
    b.splash = fluid.splash;
    let coef = [spec.cy, spec.cl, spec.cd];
    for k in 0..3 {
        let v = b.bvel[k];
        drag[k] = -fluid.rho_a[k] * (v * v.abs() * coef[k] * 0.5);
        force[k] += drag[k];
    }

    // Spring load and grip (§5.1).
    let weather = ground_weather_grip(ctx.ground);
    let mut grip_coef = [0.0; 4];
    let pos = b.pos;
    for i in 0..4 {
        let axle_idx = if i < 2 { 0 } else { 1 };
        let t = &mut b.tires[i];
        t.load = p.base.spring[axle_idx] * t.compression;
        if t.on_ground {
            let carried = if ctx.driveline.is_some() { max(0.0, t.load - p.base.damper[axle_idx] * t.extension_rate) } else { t.load };
            let n_load = carried * (t.normal[0] * m[1] + t.normal[1] * m[4] + t.normal[2] * m[7]);
            let w = to_world(&m, t.hub[0], t.hub[1], t.hub[2]);
            t.surface = ctx.ground.surface(pos[0] + w[0], pos[1] + w[1] + 100.0, pos[2] + w[2]);
            let ty = surface_type(t.surface);
            grip_coef[i] = cf[i] * evo_surface_mu(ty) * weather * evo_tread_factor(ty, p.evo.tread);
            t.mu = grip_coef[i];
            t.grip = t.mu * n_load;
        } else {
            t.grip = 0.0;
            t.surface = -1;
        }
        t.lateral = 0.0;
        t.load = max(0.0, t.load - p.base.damper[axle_idx] * t.extension_rate);
    }

    // The driveline (§5.3, §6): centre split, then each tire, each axle's differential after its tires.
    if ctx.driveline.is_none() {
        evo_centre_split(spec, &mut e.split_offset, &mut e.split, &e.slip);
    }
    let ratio = evo_gear_ratio(spec, c.gear);
    let inertia = evo_drive_inertia(spec, c.gear, fr);
    let mut frames: [Option<TireFrame>; 4] = [None; 4];
    let mut ground_f = [[0.0f64; 3]; 4];
    let total_grip = b.tires.iter().fold(0.0, |a, t| a + t.grip);
    let rpm_per_spin = (60.0 * ratio * fr) / TWO_PI;
    let own = ctx.driveline.map(|h| run_driveline(h, b, &p.base, ctx.ground, &force, mass, w_lb, speed, dt, &mut ground_f, e.transfer));
    if let Some(own) = &own {
        e.transfer = own.transfer;
        // The game's own driveline begins afresh if it is given the vehicle back.
        e.slip = [0.0; 4];
        e.torque = 0.0;
        e.neutral_rpm = 0.0;
    }
    for i in if own.is_some() { 0..0 } else { 0..4 } {
        let front = i < 2;
        let axle_idx = if front { 0 } else { 1 };
        let brake = if front { c.brake_front } else { c.brake_rear };
        // In Neutral the engine follows the throttle; in gear that share decays.
        e.neutral_rpm = if ratio == 0.0 {
            e.neutral_rpm + (c.throttle * spec.redline - e.neutral_rpm) * 0.1
        } else {
            e.neutral_rpm * 0.97
        };
        let mean_slip = (e.slip[0] + e.slip[1] + e.slip[2] + e.slip[3]) * 0.25;
        // The tire's drive share: none at the front in 2WD and half each at the rear; else split by the diff.
        let side = if (i & 1) == 1 { 0 } else { 1 }; // shares are [left, right]; FR and RR are right
        let share = if e.transfer == 0 {
            if front { 0.0 } else { 0.5 }
        } else {
            e.split[axle_idx] * e.shares[axle_idx][side]
        };
        if !b.tires[i].on_ground {
            // In the air (§6.1): the engine winds towards the wheels or the throttle, braked down; no ground force.
            let drive = ratio * fr * (e.torque / r) * share;
            e.slip[i] = evo_step_slip(e.slip[i], drive, speed, grip_coef[i], 0.0, false, inertia, dt);
            let mut target = (mean_slip * rpm_per_spin).abs() + (b.bvel[2] * 60.0 * ratio * fr) / (r * TWO_PI);
            if target < c.throttle * spec.redline {
                target = c.throttle * spec.redline;
            }
            if target > spec.redline {
                target = spec.redline - 250.0;
            }
            let wind = (brake * 16000.0 + 3200.0) * dt;
            target = if target >= 0.0 { max(0.0, target - wind) } else { min(0.0, target + wind) };
            b.rpm += (target - b.rpm) * dt;
            if b.rpm < 800.0 {
                b.rpm = 800.0;
            }
            let rpm = b.rpm;
            let t = &mut b.tires[i];
            t.spin = if ratio == 0.0 || rpm <= 800.0 { t.spin * 0.9 } else { (rpm * TWO_PI) / (ratio * 60.0 * fr) };
            t.angle = wrap_pi(t.angle + t.spin * dt);
        } else {
            let f = tire_frame(&m, &mut b.tires[i], if front { c.steer } else { c.rear_steer });
            frames[i] = Some(f);
            let grip = b.tires[i].grip;
            let mut dd = (brake * spec.max_brake_pct * 0.8 + 0.02) * grip;
            if f.v_fwd > 0.0 {
                dd = -dd;
            }
            // Engine (§6.1).
            let mut target =
                if ratio != 0.0 { (b.bvel[2] * 60.0 * ratio * fr) / (r * TWO_PI) + mean_slip * rpm_per_spin } else { 0.0 };
            target = (target + e.neutral_rpm).abs();
            if target < 800.0 {
                target = 800.0;
            }
            if target > spec.redline {
                target = spec.redline + 100000.0;
            }
            b.rpm += (target - b.rpm) * dt;
            let torque_now = |rpm: f64| evo_torque_at(&spec.torque_table, rpm) * c.throttle * p.evo.torque_modifier;
            if b.rpm < spec.redline {
                e.torque = torque_now(b.rpm);
            } else {
                b.rpm = spec.redline - 250.0;
                e.torque = if ratio != 0.0 && b.bvel[2] / ratio <= 0.0 { torque_now(b.rpm) } else { 0.0 };
            }
            let mut drive = ratio * fr * (e.torque / r) * share;
            e.slip[i] = evo_step_slip(e.slip[i], drive, speed, grip_coef[i], grip, true, inertia, dt);
            // Static hold below 10 mph (§5.2), as MTM2's.
            if speed < MPH_10 {
                let sh = if total_grip != 0.0 { grip / total_grip } else { 1.0 };
                let t_f = to_world(&m, f.nb[0], -f.nb[2], f.nb[1]);
                dd = hold_rule(dd, t_f[1] * w_lb * sh, -(f.v_fwd / dt) * mass * sh);
            }
            let lim = 0.8 * grip;
            if drive + dd > lim {
                drive -= drive + dd - lim;
            }
            if drive + dd < -lim {
                drive -= drive + dd + lim;
            }
            let ff = drive + dd;
            ground_f[i] = [f.sd * ff, 0.0, f.cd * ff];
            let t = &mut b.tires[i];
            t.spin = f.v_fwd / r + e.slip[i] * 0.3;
            t.angle = wrap_pi(t.angle + t.spin * dt);
        }
        // After both tires of an axle, its differential (the longitudinal forces of this step).
        if i == 1 || i == 3 {
            let (right, left) = (i - 1, i);
            evo_differential(
                spec.slip_diff_type[axle_idx],
                &mut e.shares[axle_idx],
                ground_f[left][2],
                ground_f[right][2],
                e.slip[left],
                e.slip[right],
            );
        }
    }

    // Lateral force (§5.2): the slip angle and the shared table; a zero longitudinal speed reads 10 ft/s.
    for i in 0..4 {
        let t = &mut b.tires[i];
        let Some(f) = frames[i] else { continue };
        if !t.on_ground {
            continue;
        }
        let alpha = if f.v_fwd == 0.0 { f.v_lat.atan2(10.0) } else { f.v_lat.atan2(f.v_fwd) };
        let cc = lateral_coefficient(alpha);
        t.lateral = cc;
        let sh = if total_grip != 0.0 { t.grip / total_grip } else { 1.0 };
        let t_l = to_world(&m, f.nb[1], -f.nb[0], f.nb[2]);
        let slope = t_l[1] * w_lb * sh;
        let mut ff = t.grip * cc + slope;
        if speed < MPH_10 {
            if ff.abs() > t.grip {
                ff = (t.grip / ff.abs()) * ff;
            }
            ff = hold_rule(ff, slope, -(f.v_lat / dt) * mass * sh);
        }
        ground_f[i][0] += ff * f.cd;
        ground_f[i][2] += -ff * f.sd;
    }

    // Tire forces into body axes (§5.3, 0x55aaf0), as MTM2's.
    let mut tire_sum = [0.0; 3];
    for i in 0..4 {
        let t = &mut b.tires[i];
        let [fx, _, fz] = ground_f[i];
        let up = t.roll_g.sin() * fx + t.pitch_g.sin() * fz;
        let fb = [t.roll_g.cos() * fx, if own.is_some() { -up } else { up }, t.pitch_g.cos() * fz];
        let n = t.normal;
        let lw = to_world(&m, 0.0, t.load * n[1], 0.0);
        let s1 = dot(&n, &lw);
        let nb = to_body(&m, n[0] * s1, n[1] * s1, n[2] * s1);
        t.force = [fb[0] + nb[0], fb[1] + nb[1], fb[2] + nb[2]];
        for k in 0..3 {
            tire_sum[k] += t.force[k];
        }
    }

    // Aero damping (§8.2): the vehicle's derivatives.
    let mut qbar = speed * speed * 0.0011885;
    if qbar < 26.74125 {
        qbar = 26.74125;
    }
    let l = p.base.hubs[0][2] * 2.0;
    let [p_roll, q_pitch, r_yaw] = b.rates;
    let a = spec.ref_area;
    // Evo 2 forces clp and cmq to -0.05 (`roll_pitch_damping`); Evo 1 keeps the .TRK's.
    let cmq = rules.roll_pitch_damping.unwrap_or(spec.cmq);
    let clp = rules.roll_pitch_damping.unwrap_or(spec.clp);
    // The host's trick handling (mtm2/truck/trick.rs), on the session's rules; none set is Evo's.
    let trick = ctx.ground.rules().map(|r| r.trick());
    let [rot_damp, yaw_damp] = trick_damping(trick.as_ref(), airborne);
    let mut moment = [
        cmq * q_pitch * a[1] * l * qbar * rot_damp,
        spec.cnr * r_yaw * a[0] * l * if own.is_some() { speed * speed * 0.0011885 } else { qbar } * yaw_damp,
        clp * p_roll * a[0] * l * qbar * rot_damp,
    ];

    // Hull contacts (§7) with Evo's friction.
    let friction = HullFriction { factor: rules.hull_friction_factor, mu: &evo_surface_mu };
    let contacts = solve_hull_contacts(b, &p.base.inertia, ctx.ground, &force, mass, w_lb, dt, Some(&friction));

    // Sums and integration (§9), as MTM2's.
    for k in 0..3 {
        force[k] += contacts.force[k] + tire_sum[k] + b.ext_force[k];
    }
    let f_mag = hypot3(force[0], force[1], force[2]);
    if f_mag > 500000.0 {
        let sc = 500000.0 / f_mag;
        for fk in force.iter_mut() {
            *fk *= sc;
        }
    }
    let cg = p.base.cg_offset;
    moment[0] += cg[2] * drag[1] - cg[1] * drag[2];
    moment[1] += cg[0] * drag[2] - cg[2] * drag[0];
    moment[2] += cg[1] * drag[0] - cg[0] * drag[1];
    for k in 0..3 {
        moment[k] += contacts.moment[k] + b.ext_moment[k];
    }
    b.ext_force = [0.0; 3];
    b.ext_moment = [0.0; 3];
    for i in 0..4 {
        let t = &b.tires[i];
        let [fx, fy, fz] = t.force;
        let [hx, hy, hz] = t.hub;
        let travel = b.axles[if i < 2 { 0 } else { 1 }].travel;
        moment[0] += (hy - cg[1]) * fz - fy * (hz - cg[2]);
        moment[1] += fx * (hz - cg[2]) - fz * (hx - cg[0]);
        moment[2] += fy * (hx - cg[0]) - fx * (travel - cg[1]);
    }
    if let Some(own) = &own {
        moment[0] += own.pitch_moment;
    }
    moment[0] += b.impulse_moment / dt;
    b.impulse_moment = 0.0;
    moment[0] += trick_pitch_moment(trick.as_ref(), airborne, c.throttle, c.brake_front, c.brake_rear, p.base.inertia[1]);

    let [i1, i2, i3] = p.base.inertia;
    let clamp13 = |v: f64| v.clamp(-13.0, 13.0);
    let q_dot = clamp13(((i3 - i1) / i2) * r_yaw * p_roll + moment[0] / i2);
    let p_dot = clamp13(((i2 - i3) / i1) * r_yaw * q_pitch + moment[2] / i1);
    let r_dot = clamp13(((i1 - i2) / i3) * q_pitch * p_roll + moment[1] / i3);
    let [vx, vy, vz] = b.bvel;
    let ax = p_roll * vy - r_yaw * vz + force[0] / mass;
    let ay = q_pitch * vz - p_roll * vx + force[1] / mass;
    let az = r_yaw * vx - q_pitch * vy + force[2] / mass;
    b.rates[0] += p_dot * dt;
    b.rates[1] += q_dot * dt;
    b.rates[2] += r_dot * dt;
    b.bvel[0] += ax * dt;
    b.bvel[1] += ay * dt;
    b.bvel[2] += az * dt;
    b.ap.accel = az;

    let mut ivel = to_world(&m, b.bvel[0], b.bvel[1], b.bvel[2]);
    let iv = hypot3(ivel[0], ivel[1], ivel[2]);
    b.prev_pos = b.pos;
    let driving = own.as_ref().is_some_and(|o| o.driving);
    let at_rest = !driving && (iv < 0.1 || (iv < 0.5 && contacts.count >= 3));
    if at_rest {
        b.bvel = [0.0; 3];
        b.rates = [0.0; 3];
        ivel = [0.0; 3];
    }
    if let Some(rc) = &ctx.recovery {
        update_stuck(b, &p.base, ctx.ground, rc, iv, contacts.count, at_rest, dt);
    }
    for k in 0..3 {
        b.pos[k] += ivel[k] * dt;
    }
    integrate_orientation(&b.rates, &mut b.euler, &mut b.matrix, dt);

    for i in 0..4 {
        tire_geometry(b, &p.base, i);
    }
    probe_contacts(b, &p.base, ctx.ground);
    contacts
}

/// The forward gear (1 = first) the gauges show, or 0 in Park, Reverse and Neutral.
pub fn evo_forward_gear(g: i32) -> i32 {
    if g >= gear::FIRST { g - gear::FIRST + 1 } else { 0 }
}
