//! Port of `src/sim/mtm2/truck/dynamics.ts`: one truck step and the post-step (MTM2_PHYSICS.md §4-§10, detailed in
//! §14).
//!
//! `step_truck` runs §14.1 steps 2-8 (the controls and autopilot come before it, collisions and `post_step_truck`
//! after). Everything is in the game frame: feet, body x right, y up, z forward. The order of operations and every
//! constant follow the game; where the game does something surprising the comment says so, with the section that
//! records it.

use crate::mtm2::constants::{difficulty, ENGINE, INV_G, LATERAL_TABLE, MPH_10, TRUCK};
use crate::mtm2::math::{
    euler_to_matrix, hypot2, hypot3, matrix_to_euler, max, min, to_body, to_world, wrap_pi, wrap_two_pi,
};
use crate::mtm2::truck::contacts::{solve_hull_contacts, ContactResult};
use crate::mtm2::truck::controls::MtmPhysicsOptions;
use crate::mtm2::truck::drivetrain::{delivered_torque, gear_ratio, step_gearbox, GearboxContext, TorqueDriver};
use crate::mtm2::truck::object_support::{object_surface_value, tire_on_object};
use crate::mtm2::truck::params::Mtm2TruckParams;
use crate::mtm2::truck::recovery::{helicopter_step, update_stuck, RecoveryContext};
use crate::mtm2::truck::state::{set_contact_vel, set_support_vel, Mtm2TruckState, TireState};
use crate::mtm2::truck::trick::{trick_damping, trick_pitch_moment};
use crate::mtm2::truck::water_drag::fluid_areas;
use crate::mtm2::world::ground::{ground_weather_grip, Mtm2Ground};
use crate::mtm2::world::surface::{cut_factor, surface_mu, surface_sink_ft, surface_type};
use std::f64::consts::PI;

/// With directional wheelspin off, the stock road-speed rotation is returned.
fn directional_spin(
    options: MtmPhysicsOptions,
    direction: f64,
    road_spin: f64,
    driven_spin: f64,
    previous_spin: f64,
    dt: f64,
    reversal_floor: f64,
) -> f64 {
    if !options.directional_wheelspin {
        return road_spin;
    }
    let was_slipping = options.continuous_reversal_wheelspin
        && (previous_spin - road_spin) * direction > 0.01;
    if road_spin * direction >= 0.0 && !was_slipping {
        return road_spin;
    }
    let mut spin = (road_spin * direction).max(driven_spin * direction);
    if options.continuous_reversal_wheelspin {
        if options.reversal_wheelspin_momentum {
            spin = spin.max((previous_spin * direction).max(0.0) * (-2.0 * dt).exp());
        }
        if options.reversal_wheelspin_floor {
            spin = spin.max(reversal_floor);
        }
    }
    direction * spin
}

fn torque_input_rpm(options: MtmPhysicsOptions, powered_reversal: bool, rpm: f64) -> f64 {
    if options.reverse_traction_assist && powered_reversal { rpm.min(4000.0) } else { rpm }
}

fn launch_torque_multiplier(options: MtmPhysicsOptions, launch: f64, throttle: f64) -> f64 {
    if options.launch_torque_assist { 1.0 + 0.30 * launch * throttle } else { 1.0 }
}

/// What a truck step needs besides the truck.
#[derive(Clone, Copy)]
pub struct StepContext<'a> {
    pub ground: &'a dyn Mtm2Ground,
    /// A human driver (the torque gain and grip rules differ for computer trucks).
    pub human: bool,
    pub difficulty: i32,
    pub sonic_track: bool,
    pub drag_mode: bool,
    /// Community Patch 3's AI Speed for a computer truck (drivetrain.rs `delivered_torque`). None or 1: none.
    pub ai_speed: Option<f64>,
    /// The race's view of this truck, for the stuck checks (§10.3); None means no checks.
    pub recovery: Option<RecoveryContext>,
    /// A network game: Community Patch 4's computer-truck grip (`ai_grip`) applies only offline.
    pub online: bool,
    /// A track format version 6 (.SI3) world: in a drag race CP4's classic drag AI, and so its harder computer grip
    /// (`drag_cpu_grip`), runs there (beta 0.54).
    pub v6_world: bool,
    /// Not the game's (a host choice, OpenMTM2's): a tire held up by an object never stands on water or deep water
    /// from the terrain under it (truck/object_support.rs). Off, every tire reads the terrain as the game does.
    pub dry_on_objects: bool,
}

impl<'a> StepContext<'a> {
    /// A context with every option off.
    pub fn new(ground: &'a dyn Mtm2Ground, human: bool, difficulty: i32, sonic_track: bool) -> Self {
        StepContext {
            ground,
            human,
            difficulty,
            sonic_track,
            drag_mode: false,
            ai_speed: None,
            recovery: None,
            online: false,
            v6_world: false,
            dry_on_objects: false,
        }
    }
}

const SKIN: f64 = 0.25;
const TWO_PI: f64 = PI * 2.0;
const AREA: [f64; 3] = TRUCK.aero_area; // x, y, z
const CD: [f64; 3] = TRUCK.aero_cd; // x, y, z

fn dot(a: &[f64; 3], b: &[f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Total weight, lb: body, both axles and the (zero in stock trucks) +0x5a0 term (§14.1).
pub fn truck_weight(p: &Mtm2TruckParams) -> f64 {
    p.body_weight_lb + 2.0 * p.axle_weight_lb
}

/// C(alpha) from the stored table (§5.3), with the game's lookup.
pub fn lateral_coefficient(alpha: f64) -> f64 {
    let t = &LATERAL_TABLE;
    let mut i = 0;
    while i < t.len() - 1 && t[i + 1][0] < alpha {
        i += 1;
    }
    if i >= t.len() - 1 {
        i = t.len() - 2;
    }
    let ([a0, c0], [a1, c1]) = (t[i], t[i + 1]);
    (alpha - a0) * ((c1 - c0) / (a1 - a0)) + c0
}

/// Tire geometry (§14.2): hub, contact point and contact velocity, body axes.
pub fn tire_geometry(s: &mut Mtm2TruckState, p: &Mtm2TruckParams, i: usize) {
    let axle = s.axles[if i < 2 { 0 } else { 1 }];
    let (ca, sa) = (axle.articulation.cos(), axle.articulation.sin());
    let [ax, _, az] = p.hubs[i];
    let r = p.tire_radius_ft;
    let [roll, pitch, yaw] = s.rates; // p about z, q about x, r about y
    let bvel = s.bvel;
    let t = &mut s.tires[i];
    t.hub = [ax * ca, ax * sa + axle.travel, az];
    t.contact = [t.hub[0] + sa * r, t.hub[1] - ca * r, t.hub[2]];
    let [cx, cy, cz] = t.contact;
    let (mut vx, mut vy, mut vz) = (bvel[0] + yaw * cz, bvel[1], bvel[2] - yaw * cx);
    if !t.on_ground {
        // In the air the roll and pitch rates move the contact too (the axle's own rate is 0 here).
        vx -= roll * cy;
        vy += roll * cx - pitch * cz;
        vz += pitch * cy;
    }
    t.velocity = [vx, vy, vz];
}

/// The hold rule shared by both tire forces (§14.4).
pub fn hold_rule(current: f64, slope: f64, hold: f64) -> f64 {
    let f = slope + hold;
    if hold == 0.0 {
        return if f.abs() <= current.abs() && current != 0.0 { f } else { current };
    }
    if hold > 0.0 { min(current, f) } else { max(current, f) }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TireFrame {
    pub v_fwd: f64,
    pub v_lat: f64,
    pub nb: [f64; 3],
    pub cd: f64,
    pub sd: f64,
}

pub fn tire_frame(m: &[f64; 9], t: &mut TireState, steer: f64) -> TireFrame {
    let nb = to_body(m, t.normal[0], t.normal[1], t.normal[2]);
    t.pitch_g = nb[2].atan2(nb[1]);
    t.roll_g = nb[0].atan2(nb[1]);
    let v = t.velocity;
    let vz = t.pitch_g.cos() * v[2] - t.pitch_g.sin() * v[1];
    let vx = t.roll_g.cos() * v[0] - t.roll_g.sin() * v[1];
    let (cd, sd) = (steer.cos(), steer.sin());
    TireFrame { v_fwd: vz * cd + vx * sd, v_lat: vx * cd - vz * sd, nb, cd, sd }
}

/// Advance one truck by `dt` (§14.1 steps 2-8). The controls must already be set; collision forces and the
/// post-step come after.
pub fn step_truck(s: &mut Mtm2TruckState, p: &Mtm2TruckParams, ctx: &StepContext<'_>, dt: f64) -> ContactResult {
    // In helicopter flight the helicopter carries the truck instead (§10.3).
    if s.heli_timer > 0.0 {
        helicopter_step(s, ctx.ground, dt);
        s.splash = false;
        return ContactResult::default();
    }
    let e = s.euler;
    euler_to_matrix(e[0], e[1], e[2], &mut s.matrix);
    let m = s.matrix;
    s.prev_matrix = m;
    for i in 0..4 {
        tire_geometry(s, p, i);
    }
    let gctx = GearboxContext { rpm: s.rpm, auto_shift: p.auto_shift, forward_speed: s.bvel[2], drag_staging: false };
    step_gearbox(&mut s.controls, &gctx);
    let c = s.controls;

    let w_lb = truck_weight(p);
    let mass = w_lb * INV_G;
    // The host's optional handling and another game's rules; none of them set is MTM2, to the bit.
    let rules = ctx.ground.rules();
    let grip_k = if !ctx.human && ctx.difficulty == difficulty::PROFESSIONAL && ctx.sonic_track {
        rules.and_then(|r| r.sonic_tire_cf).unwrap_or(2.0)
    } else {
        1.75
    };
    // Community Patch 4: computer trucks grip harder offline outside drag races (10.4). In drag races only its classic
    // drag AI grips harder: since beta 0.54 an offline drag on a classic world uses the new drag AI, with the player's
    // grip; online and on a version 6 world the classic one still runs.
    let ai_grip = if !ctx.human && !ctx.drag_mode && !ctx.online { rules.and_then(|r| r.ai_grip).unwrap_or(1.0) } else { 1.0 };
    let drag_grip = if !ctx.human && ctx.drag_mode && (ctx.online || ctx.v6_world) { rules.and_then(|r| r.drag_cpu_grip).unwrap_or(1.0) } else { 1.0 };
    let speed = hypot3(s.bvel[0], s.bvel[1], s.bvel[2]);
    let surface_at_point = rules.is_some_and(|r| r.surface_at_point == Some(true));

    // Gravity and drag, body axes (§14.7).
    let mut force = [-w_lb * m[3], -w_lb * m[4], -w_lb * m[5]];
    let mut drag = [0.0; 3];
    let fluid = fluid_areas(s, p, ctx.ground);
    s.splash = fluid.splash;
    for k in 0..3 {
        let v = s.bvel[k];
        drag[k] = -fluid.rho_a[k] * (v * v.abs() * CD[k] * 0.5);
        force[k] += drag[k];
    }

    // Tires (§14.3-§14.6).
    let weather = ground_weather_grip(ctx.ground);
    let pos = s.pos;
    for i in 0..4 {
        let axle_idx = if i < 2 { 0 } else { 1 };
        let (k, damper) = (p.spring[axle_idx], p.damper[axle_idx]);
        let t = &mut s.tires[i];
        t.load = k * t.compression;
        if t.on_ground {
            let n_load = t.load * (t.normal[0] * m[1] + t.normal[1] * m[4] + t.normal[2] * m[7]);
            let w = to_world(&m, t.hub[0], t.hub[1], t.hub[2]);
            // CP4 reads the surface at the tire's bottom, so a lake under a tire on a prop is not water (10.3).
            let y = if surface_at_point { pos[1] + w[1] - p.tire_radius_ft } else { pos[1] + w[1] + 100.0 };
            let g = ctx.ground;
            let (x, z) = (pos[0] + w[0], pos[2] + w[2]);
            t.surface = g.tire_surface(x, y, z).unwrap_or_else(|| g.surface(x, y, z));
            if ctx.dry_on_objects && tire_on_object(t.support_source, g.ramps(), x, z) {
                t.surface = object_surface_value(t.surface);
            }
            let ty = surface_type(t.surface);
            t.mu = grip_k * surface_mu(ty) * weather * cut_factor(ty, p.tire_cut) * ai_grip;
            t.grip = t.mu * n_load * drag_grip;
        } else {
            t.grip = 0.0;
            t.surface = -1;
        }
        t.lateral = 0.0;
        t.load = max(0.0, t.load - damper * t.extension_rate);
    }

    let driver = TorqueDriver {
        human: ctx.human,
        auto_shift: p.auto_shift,
        difficulty: ctx.difficulty,
        sonic_track: ctx.sonic_track,
        ai_speed: ctx.ai_speed,
    };
    let ratio = gear_ratio(c.gear);
    let r = p.tire_radius_ft;
    let mut frames: [Option<TireFrame>; 4] = [None; 4];
    let mut ground_f = [[0.0f64; 3]; 4];
    let mut total_grip = s.tires.iter().fold(0.0, |a, t| a + t.grip);

    for i in 0..4 {
        let front = i < 2;
        let locked = !front && c.handbrake && ctx.human;
        let brake = if locked { 1.0 } else if front { c.brake_front } else { c.brake_rear };
        if !s.tires[i].on_ground {
            // In the air the engine winds towards the wheel's spin or the throttle (§5.2).
            let t = &mut s.tires[i];
            let mut target = ratio * t.spin * p.transfer_ratio * 60.0 / TWO_PI;
            if target < c.throttle * ENGINE.max_rpm {
                target = c.throttle * ENGINE.max_rpm;
            }
            if target > ENGINE.max_rpm {
                target = ENGINE.max_rpm;
            }
            let wind = (brake * 16000.0 + 3200.0) * dt;
            target = if target >= 0.0 { max(0.0, target - wind) } else { min(0.0, target + wind) };
            s.rpm += (target - s.rpm) * dt;
            if ratio != 0.0 {
                t.spin = s.rpm * TWO_PI / (ratio * p.transfer_ratio * 60.0);
            }
            t.angle = wrap_pi(t.angle + t.spin * dt);
            continue;
        }
        let steer = if front { c.steer } else { c.rear_steer };
        let f = tire_frame(&m, &mut s.tires[i], steer);
        frames[i] = Some(f);
        let grip = s.tires[i].grip;
        let mut dd = (brake * 0.8 + 0.02) * grip;
        if f.v_fwd > 0.0 {
            dd = -dd;
        }
        // Engine and drive (four-wheel drive, §5.2).
        let mut target = if ratio == 0.0 {
            c.throttle * ENGINE.max_rpm
        } else {
            ((p.transfer_ratio * ratio * f.v_fwd * 60.0) / (r * TWO_PI)).abs()
        };
        if target < ENGINE.idle_rpm {
            target = ENGINE.idle_rpm;
        }
        s.rpm += (target - s.rpm) * dt;
        if s.rpm > ENGINE.max_rpm {
            s.rpm = ENGINE.max_rpm;
        }
        // During a powered manual reversal, the wheels slip instead of
        // coupling engine rpm to road speed. Apply available reverse traction
        // immediately, without changing normal reverse driving or handbraking.
        let reverse_slip = ctx.human && !p.auto_shift && !c.handbrake
            && brake == 0.0 && c.throttle > 0.0 && ratio < 0.0 && f.v_fwd > 0.0;
        let torque_rpm = torque_input_rpm(c.mtm_physics_options, reverse_slip, s.rpm);
        // Human launch assist: fade smoothly to zero at 15 mph, without
        // affecting powered reversals, braking, or AI trucks.
        let launch = if (c.mtm_physics_options.launch_torque_assist || c.mtm_physics_options.launch_wheelspin)
            && ctx.human && !c.handbrake && brake == 0.0
            && ratio != 0.0 && ratio * f.v_fwd >= 0.0
        {
            (1.0 - speed / (1.5 * MPH_10)).clamp(0.0, 1.0)
        } else { 0.0 };
        let torque = delivered_torque(torque_rpm, c.throttle, &driver)
            * launch_torque_multiplier(c.mtm_physics_options, launch, c.throttle);
        let split = if front { TRUCK.torque_split_front } else { TRUCK.torque_split_rear };
        let mut drive = p.transfer_ratio * ratio * (torque / r) * split * 0.5;
        // Static hold below 10 mph (§14.4).
        if speed < MPH_10 {
            let share = if total_grip != 0.0 { grip / total_grip } else { 1.0 };
            let t_f = to_world(&m, f.nb[0], -f.nb[2], f.nb[1]);
            let slope = t_f[1] * w_lb * share;
            let hold = -(f.v_fwd / dt) * mass * share;
            dd = hold_rule(dd, slope, hold);
        }
        let lim = 0.8 * grip;
        // Excess requested drive above the contact limit accelerates the
        // rear wheel rather than adding fictitious body thrust.
        let launch_excess = if c.mtm_physics_options.launch_wheelspin && !front && launch > 0.0 && c.throttle > 0.0 {
            ((drive + dd) * ratio.signum() - lim).max(0.0)
        } else { 0.0 };
        if drive + dd > lim {
            drive -= drive + dd - lim;
        }
        if drive + dd < -lim {
            drive -= drive + dd + lim;
        }
        // A locked rear wheel receives no engine drive; sliding friction opposes motion.
        let ff = if locked { dd.clamp(-lim, lim) } else { drive + dd };
        ground_f[i] = [f.sd * ff, 0.0, f.cd * ff];
        let t = &mut s.tires[i];
        // Manual direction changes: the driven wheels can spin against the
        // truck's momentum. Keep the original traction-limited body force.
        // The existing handbrake takes priority and is unchanged.
        let previous_spin = t.spin;
        t.spin = if locked {
            0.0
        } else if c.mtm_physics_options.directional_wheelspin && ctx.human && !p.auto_shift && !c.handbrake && brake == 0.0
            && c.throttle > 0.0 && ratio != 0.0
        {
            let driven_spin = s.rpm * TWO_PI / (ratio * p.transfer_ratio * 60.0)
                * c.throttle;
            let road_spin = f.v_fwd / r;
            let direction = ratio.signum();
            // The floor is strongest against the selected direction, then fades to zero
            // over the first 5 mph. It changes wheel rotation only, not contact forces.
            let reversal_fade = (1.0 - (s.bvel[2] * direction).max(0.0)
                / (0.5 * MPH_10)).clamp(0.0, 1.0);
            let reversal_floor = 4000.0 * TWO_PI
                / (ratio.abs() * p.transfer_ratio * 60.0)
                * c.throttle * reversal_fade;
            directional_spin(c.mtm_physics_options, direction, road_spin, driven_spin,
                previous_spin, dt, reversal_floor)
        } else {
            f.v_fwd / r
        };
        if c.mtm_physics_options.launch_wheelspin && !front && launch > 0.0 && c.throttle > 0.0 && !locked {
            let direction = ratio.signum();
            let road_spin = f.v_fwd / r;
            // Approximate wheel inertia and slip relaxation; cap overspeed
            // for a short launch chirp rather than an unlimited burnout.
            let previous_slip = ((previous_spin - road_spin) * direction).max(0.0);
            let slip = (previous_slip + launch_excess * r / 80.0 * dt)
                * (-5.0 * dt).exp();
            let slip = slip.min(12.0 * launch * c.throttle);
            t.spin = direction * (t.spin * direction).max(road_spin * direction + slip);
        }
        t.angle = wrap_pi(t.angle + t.spin * dt);
        if ctx.difficulty != difficulty::ROOKIE {
            t.grip = max(0.0, t.grip * t.grip - ff * ff).sqrt();
        }
        // Keep only 15% of the remaining lateral grip on the locked rear axle.
        if locked { t.grip *= 0.15; }
    }

    total_grip = s.tires.iter().fold(0.0, |a, t| a + t.grip);
    for i in 0..4 {
        let t = &mut s.tires[i];
        // An airborne tire has no lateral force (the routine returns at once, §14.5).
        let Some(f) = frames[i] else { continue };
        if !t.on_ground {
            continue;
        }
        let alpha = if f.v_fwd.abs() <= 10.0 {
            if f.v_fwd >= 0.0 {
                if f.v_lat == 0.0 { 0.0 } else { f.v_lat.atan2(10.0) }
            } else if f.v_lat == 0.0 {
                PI
            } else {
                f.v_lat.atan2(-10.0)
            }
        } else {
            f.v_lat.atan2(f.v_fwd)
        };
        let cc = lateral_coefficient(alpha);
        t.lateral = cc;
        let share = if total_grip != 0.0 { t.grip / total_grip } else { 1.0 };
        let t_l = to_world(&m, f.nb[1], -f.nb[0], f.nb[2]);
        let slope = t_l[1] * w_lb * share;
        let mut ff = t.grip * cc + slope;
        if speed < MPH_10 {
            if ff.abs() > t.grip {
                ff = (t.grip / ff.abs()) * ff;
            }
            let hold = -(f.v_lat / dt) * mass * share;
            ff = hold_rule(ff, slope, hold);
        }
        ground_f[i][0] += ff * f.cd;
        ground_f[i][2] += -ff * f.sd;
    }

    // Tire forces into body axes (§14.6).
    let mut tire_sum = [0.0; 3];
    for i in 0..4 {
        let t = &mut s.tires[i];
        let [fx, _, fz] = ground_f[i];
        let fb = [t.roll_g.cos() * fx, t.roll_g.sin() * fx + t.pitch_g.sin() * fz, t.pitch_g.cos() * fz];
        let n = t.normal;
        // CP4 beta 0.54 hotfix 4 (meshFullSupport): on a surface model the whole load, so a loop's wall and roof hold the tire.
        let full_support = rules.and_then(|r| r.triangles.as_ref()).is_some_and(|tr| tr.mesh_full_support)
            && t.support_source == Some(3)
            && t.support_surface;
        let lw = to_world(&m, 0.0, t.load * if full_support { 1.0 } else { n[1] }, 0.0);
        let s1 = dot(&n, &lw);
        let nb = to_body(&m, n[0] * s1, n[1] * s1, n[2] * s1);
        t.force = [fb[0] + nb[0], fb[1] + nb[1], fb[2] + nb[2]];
        for k in 0..3 {
            tire_sum[k] += t.force[k];
        }
    }

    // Aero damping (§14.7).
    let mut qbar = speed * speed * 0.0011885;
    if qbar < 26.74125 {
        qbar = 26.74125;
    }
    let l = p.hubs[0][2] * 2.0;
    let [p_roll, q_pitch, r_yaw] = s.rates;
    let aloft = s.tires.iter().all(|t| !t.on_ground);
    let trick = rules.map(|r| r.trick());
    let [rot_damp, yaw_damp] = trick_damping(trick.as_ref(), aloft);
    let mut moment = [
        -0.2 * q_pitch * AREA[1] * l * qbar * rot_damp,
        -0.4 * r_yaw * AREA[0] * l * qbar * yaw_damp,
        -0.2 * p_roll * AREA[0] * l * qbar * rot_damp,
    ];

    // Hull contacts (§14.12), from gravity and drag so far.
    let contacts = solve_hull_contacts(s, &p.inertia, ctx.ground, &force, mass, w_lb, dt, None);

    // Sums (§14.8), with the pair forces of the last pair tests (§14.17).
    for k in 0..3 {
        force[k] += contacts.force[k] + tire_sum[k] + s.ext_force[k];
    }
    let f_mag = hypot3(force[0], force[1], force[2]);
    if f_mag > 500000.0 {
        let sc = 500000.0 / f_mag;
        for fk in force.iter_mut() {
            *fk *= sc;
        }
    }
    let cg = p.cg_offset;
    // Drag at the body origin, about the CG.
    moment[0] += cg[2] * drag[1] - cg[1] * drag[2];
    moment[1] += cg[0] * drag[2] - cg[2] * drag[0];
    moment[2] += cg[1] * drag[0] - cg[0] * drag[1];
    for k in 0..3 {
        moment[k] += contacts.moment[k] + s.ext_moment[k];
    }
    s.ext_force = [0.0; 3];
    s.ext_moment = [0.0; 3];
    for i in 0..4 {
        let t = &s.tires[i];
        let [fx, fy, fz] = t.force;
        let [hx, hy, hz] = t.hub;
        let travel = s.axles[if i < 2 { 0 } else { 1 }].travel;
        moment[0] += (hy - cg[1]) * fz - fy * (hz - cg[2]);
        moment[1] += fx * (hz - cg[2]) - fz * (hx - cg[0]);
        moment[2] += fy * (hx - cg[0]) - fx * (travel - cg[1]);
    }
    moment[0] += s.impulse_moment / dt;
    s.impulse_moment = 0.0;
    // Optional: the pedals pitch the truck in the air, throttle nose up (a negative pitch moment), brakes nose down.
    moment[0] += trick_pitch_moment(trick.as_ref(), aloft, c.throttle, c.brake_front, c.brake_rear, p.inertia[1]);

    // Integration (§14.9): rates and velocity first, then position and orientation.
    let [i1, i2, i3] = p.inertia; // roll (z), pitch (x), yaw (y)
    let clamp13 = |v: f64| v.clamp(-13.0, 13.0);
    let q_dot = clamp13(((i3 - i1) / i2) * r_yaw * p_roll + moment[0] / i2);
    let p_dot = clamp13(((i2 - i3) / i1) * r_yaw * q_pitch + moment[2] / i1);
    let r_dot = clamp13(((i1 - i2) / i3) * q_pitch * p_roll + moment[1] / i3);
    let [vx, vy, vz] = s.bvel;
    let ax = p_roll * vy - r_yaw * vz + force[0] / mass;
    let ay = q_pitch * vz - p_roll * vx + force[1] / mass;
    let az = r_yaw * vx - q_pitch * vy + force[2] / mass;
    s.rates[0] += p_dot * dt;
    s.rates[1] += q_dot * dt;
    s.rates[2] += r_dot * dt;
    s.bvel[0] += ax * dt;
    s.bvel[1] += ay * dt;
    s.bvel[2] += az * dt;
    // The forward acceleration the autopilot's time estimate counts on (+0x8c4, §14.24).
    s.ap.accel = az;

    let mut ivel = to_world(&m, s.bvel[0], s.bvel[1], s.bvel[2]);
    let iv = hypot3(ivel[0], ivel[1], ivel[2]);
    // Collision rays start from here (§14.14); kept before the stuck checks, as in the game.
    s.prev_pos = s.pos;
    let mut at_rest = iv < 0.1 || (iv < 0.5 && contacts.count >= 3);
    // CP4 freezes a truck at rest only with enough ground contacts, wheels down plus hull contacts (+0x890, 10.3).
    if let (true, Some(need)) = (at_rest, rules.and_then(|r| r.rest_needs_contacts)) {
        let down = s.tires.iter().filter(|t| t.on_ground).count() as f64;
        at_rest = down + s.contact_count as f64 >= need;
    }
    if at_rest {
        s.bvel = [0.0; 3];
        s.rates = [0.0; 3];
        ivel = [0.0; 3];
    }
    // The stuck checks (§10.3); a reset or lift-off keeps this step's move, as in the game.
    if let Some(rc) = &ctx.recovery {
        update_stuck(s, p, ctx.ground, rc, iv, contacts.count, at_rest, dt);
    }
    for k in 0..3 {
        s.pos[k] += ivel[k] * dt;
    }
    integrate_orientation(&s.rates, &mut s.euler, &mut s.matrix, dt);

    for i in 0..4 {
        tire_geometry(s, p, i);
    }
    probe_contacts(s, p, ctx.ground);
    contacts
}

/// Euler angle rates and the gimbal guard (§9.4); a box uses it too (§14.16).
pub fn integrate_orientation(rates: &[f64; 3], euler: &mut [f64; 3], matrix: &mut [f64; 9], dt: f64) {
    let [p, q, r] = *rates;
    let [mut theta, mut phi, mut psi] = *euler;
    let mut guard: Option<[f64; 9]> = None;
    if theta > 1.05 || theta < -1.05 {
        guard = Some(*matrix);
        theta = 0.0;
        phi = 0.0;
        psi = 0.0;
    }
    let (st, ct, sp, cp) = (theta.sin(), theta.cos(), phi.sin(), phi.cos());
    let theta_dot = q * cp - r * sp;
    let phi_dot = (r / ct) * cp * st + (q / ct) * sp * st + p;
    let psi_dot = (r * cp + q * sp) / ct;
    theta = wrap_pi(theta + theta_dot * dt);
    phi = wrap_pi(phi + phi_dot * dt);
    psi = wrap_two_pi(psi + psi_dot * dt);
    euler_to_matrix(theta, phi, psi, matrix);
    if let Some(g) = guard {
        // Combine the old orientation with this step's small rotation and read the angles back.
        let d = *matrix;
        for row in 0..3 {
            for col in 0..3 {
                matrix[row * 3 + col] = g[row * 3] * d[col] + g[row * 3 + 1] * d[3 + col] + g[row * 3 + 2] * d[6 + col];
            }
        }
        let e = matrix_to_euler(matrix);
        theta = e[0];
        phi = e[1];
        psi = wrap_two_pi(e[2]);
    }
    *euler = [theta, phi, psi];
}

/// A ground probe's result (§14.10).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GroundProbe {
    /// Vertical depth, less the sink.
    pub depth: f64,
    pub normal: [f64; 3],
    /// Water depth (positive in water).
    pub water: f64,
    /// The world point probed.
    pub point: [f64; 3],
}

/// The ground probe of a body point (§14.10): depth (vertical, less the sink) and normal.
pub fn probe_ground(s: &Mtm2TruckState, ground: &dyn Mtm2Ground, px: f64, py: f64, pz: f64, offset: f64) -> GroundProbe {
    // A ground that follows its truck reads the pose the probe is made at (`Mtm2Ground::at_pose`).
    ground.at_pose(&s.pos, &s.matrix);
    let m = &s.matrix;
    let w = to_world(m, px, py, pz);
    let (mut x, mut y, mut z) = (s.pos[0] + w[0], s.pos[1] + w[1], s.pos[2] + w[2]);
    let mut normal = [0.0, 1.0, 0.0];
    ground.normal(x, z, &mut normal);
    if offset != 0.0 {
        let nb = to_body(m, normal[0], normal[1], normal[2]);
        let len = hypot2(nb[1], nb[2]);
        let (ny, nz) = if len == 0.0 { (1.0, 0.0) } else { (nb[1] / len, nb[2] / len) };
        let o = to_world(m, 0.0, offset * ny, offset * nz);
        x -= o[0];
        y -= o[1];
        z -= o[2];
    }
    let h = ground.height(x, z);
    let mut depth = h - y;
    let mut water = depth;
    // Community Patch 4's ground reads the queried height (10.3); the probe asks at the ground, which keeps its lake
    // test.
    let at_point = ground.rules().is_some_and(|r| r.surface_at_point == Some(true));
    let value = ground.surface(x, if at_point { h } else { h + 100.0 }, z);
    let level = ground.water_level_at(x, z);
    if let (13, Some(level)) = (surface_type(value), level) {
        water += level - h;
    }
    depth -= surface_sink_ft(value);
    GroundProbe { depth, normal, water, point: [x, y, z] }
}

/// Contact probing at the end of the step (§14.10): tire contact points 13-16.
pub fn probe_contacts(s: &mut Mtm2TruckState, p: &Mtm2TruckParams, ground: &dyn Mtm2Ground) {
    let m = s.matrix;
    let mut sign = 1.0;
    for i in 0..4 {
        let axle = s.axles[if i < 2 { 0 } else { 1 }];
        set_support_vel(s, i, None);
        let t = &mut s.tires[i];
        t.penetration = -9999.0;
        t.lever = 0.0;
        t.prop_height = 0.0;
        t.support_source = Some(0);
        let half = p.tire_width_ft * sign * 0.5;
        let px = axle.articulation.cos() * half + t.hub[0];
        let py = axle.articulation.sin() * half + t.hub[1];
        let offset = p.tire_radius_ft * max(t.pitch_g.sin().abs(), t.roll_g.sin().abs());
        let hz = t.hub[2];
        // The point the probe reached becomes the tire's contact point, in body axes.
        let point = probe_ground(s, ground, px, py, hz, offset).point;
        let b = to_body(&m, point[0] - s.pos[0], point[1] - s.pos[1], point[2] - s.pos[2]);
        s.set_point(12 + i, &b);
        sign = -sign;
    }
    // Every point into its contact-point slot (+0x670), where edge contacts may replace it (§14.26.6).
    s.contact_points = s.points;
    // A new physics frame for Community Patch 4's entry trackers (CP4_EXE_ANALYSIS.md 20.6); no surface moves under a
    // contact until a keyframed box's contact says so (20.5).
    s.collision_frame += 1.0;
    for j in 0..16 {
        s.depths[j] = -9999.0;
        set_contact_vel(s, j, None);
        if j < 12 {
            continue;
        }
        let pt = s.point(j);
        let pr = probe_ground(s, ground, pt[0], pt[1], pt[2], 0.0);
        s.water_depths[j] = pr.water;
        s.depths[j] = pr.depth * pr.normal[1];
        s.set_normal(j, &pr.normal);
    }
}

/// The post-step (§14.11): axle reset, push-out, wheels and solid axles, bottoming.
pub fn post_step_truck(s: &mut Mtm2TruckState, p: &Mtm2TruckParams, ground: &dyn Mtm2Ground, dt: f64) {
    // Skipped in helicopter flight (§10.3).
    if s.heli_timer > 0.0 {
        return;
    }
    let e = s.euler;
    euler_to_matrix(e[0], e[1], e[2], &mut s.matrix);
    let m = s.matrix;
    s.axles[0].articulation = 0.0;
    s.axles[0].travel = p.hubs[0][1];
    s.axles[1].articulation = 0.0;
    s.axles[1].travel = p.hubs[2][1];

    // Push-out (§14.11.2).
    s.contact_count = 0;
    let cp = s.contact_points;
    for j in 0..16 {
        let pr = probe_ground(s, ground, cp[j * 3], cp[j * 3 + 1], cp[j * 3 + 2], 0.0);
        s.water_depths[j] = pr.water;
        let push = if pr.depth * pr.normal[1] <= s.depths[j] || j >= 12 {
            let (st, ny) = (s.depths[j], s.normals[j * 3 + 1]);
            if st > SKIN || st < 0.0 { st - ny * SKIN } else { 0.0 }
        } else {
            s.depths[j] = pr.depth * pr.normal[1];
            set_contact_vel(s, j, None);
            s.set_normal(j, &pr.normal);
            if pr.depth > SKIN || pr.depth < 0.0 { (pr.depth - SKIN) * pr.normal[1] } else { 0.0 }
        };
        if push >= 0.0 && s.depths[j] >= 0.0 {
            let n = [s.normals[j * 3], s.normals[j * 3 + 1], s.normals[j * 3 + 2]];
            let mv = [n[0] * push, n[1] * push, n[2] * push];
            for k in 0..16 {
                let d = s.normals[k * 3] * mv[0] + s.normals[k * 3 + 1] * mv[1] + s.normals[k * 3 + 2] * mv[2];
                s.depths[k] -= d;
                s.water_depths[k] -= d;
            }
            s.pos[0] += mv[0];
            s.pos[1] += mv[1];
            s.pos[2] += mv[2];
            s.contact_count += 1;
        }
    }

    // Wheels (§14.11.3): probe at the static anchor, half the width inward, offset r.
    let rules = ground.rules();
    let tc = rules.and_then(|r| r.terrain_compr_max_ft).unwrap_or(0.0);
    let compr_max = if tc <= 0.0 { 0.0 } else { min(500.0, max(1.0, tc)) };
    let body_y = [m[1], m[4], m[7]];
    let mut sign = -1.0;
    for i in 0..4 {
        if s.tires[i].penetration < 0.0 {
            s.tires[i].on_ground = false;
        }
        let [ax, ay, az] = p.hubs[i];
        let px = p.tire_width_ft * sign * 0.5 + ax;
        let pr = probe_ground(s, ground, px, ay, az, p.tire_radius_ft);
        let t = &mut s.tires[i];
        t.water_depth = pr.water;
        t.water_point = pr.point;
        let d = pr.depth * pr.normal[1];
        let vec = [pr.normal[0] * d, pr.normal[1] * d, pr.normal[2] * d];
        let along = dot(&body_y, &vec);
        let mut pen = if along == 0.0 { 0.0 } else { dot(&vec, &vec) / along };
        if pr.depth != 0.0 && pen / pr.depth < 0.0 && pr.depth < 0.0 {
            pen = -pen;
        }
        // CP4 caps the terrain's penetration (terrainComprMaxFt, 10.3).
        if compr_max > 0.0 && pen > compr_max {
            pen = compr_max;
        }
        if t.penetration < pen {
            if pen > 0.0 {
                t.normal = pr.normal;
                t.on_ground = true;
                // The terrain holds the wheel up now, not a prop (INFERRED: CP4 never shares bottoming on terrain,
                // 11.7).
                t.prop_height = 0.0;
                t.support_source = Some(1);
            }
            t.penetration = pen;
            t.lever = hypot2(p.tire_radius_ft, px);
            set_support_vel(s, i, None);
        }
        sign = -sign;
    }

    // Solid axles, the deeper first (§14.11.4).
    let deeper = |s: &Mtm2TruckState, a: usize| max(s.tires[a].penetration, s.tires[a + 1].penetration);
    let order = if deeper(s, 0) > deeper(s, 2) { [0, 1] } else { [1, 0] };
    let vel_max = rules.and_then(|r| r.susp_vel_max_ft_per_sec).unwrap_or(0.0);
    let mut carry = 0.0;
    for axle_idx in order {
        carry = solve_axle(s, p, axle_idx, carry, dt, vel_max);
    }

    // Bottoming (§14.11.5).
    let iv = to_world(&m, s.bvel[0], s.bvel[1], s.bvel[2]);
    let mut corr = [0.0; 3];
    for i in [1, 0, 3, 2] {
        let t = &s.tires[i];
        let bump = p.bump_travel_ft.map_or(TRUCK.bump_travel_ft, |b| b[if i < 2 { 0 } else { 1 }]);
        if bump > t.compression {
            continue;
        }
        // Community Patch 4 beta 0.54 hotfix 2: against a moving (keyframed) support, the speed relative to it (20.5).
        let vn = match &s.support_vel {
            Some(sv) => dot(&t.normal, &[iv[0] - sv[i * 3], iv[1] - sv[i * 3 + 1], iv[2] - sv[i * 3 + 2]]),
            None => dot(&t.normal, &iv),
        };
        // CP4 cancels less on a small prop (bottomPropPct, 11.7).
        let ph = t.prop_height;
        let share = match rules.and_then(|r| r.bottom_prop_share.map(|b| (b, r.small_prop_ratio))) {
            Some((b, ratio)) if ph > 0.0 && ph < ratio.unwrap_or(2.0) * p.tire_radius_ft => b,
            _ => 1.0,
        };
        if vn < 0.0 {
            for k in 0..3 {
                corr[k] += t.normal[k] * vn * 0.25 * share;
            }
        }
    }
    s.bottoming = hypot3(corr[0], corr[1], corr[2]);
    if corr[0] != 0.0 || corr[1] != 0.0 || corr[2] != 0.0 {
        let b = to_body(&m, -corr[0], -corr[1], -corr[2]);
        for k in 0..3 {
            s.bvel[k] += b[k];
        }
    }
}

/// One solid axle (§14.11.4). Returns the lift left over for the other axle.
fn solve_axle(s: &mut Mtm2TruckState, p: &Mtm2TruckParams, axle_idx: usize, carry: f64, dt: f64, vel_max: f64) -> f64 {
    let anchor_y = p.hubs[axle_idx * 2][1];
    let bump = p.bump_travel_ft.map_or(TRUCK.bump_travel_ft, |b| b[axle_idx]);
    let limit = p.articulation_limit.map_or(TRUCK.articulation_limit, |b| b[axle_idx]);
    let arm = p.spring_arm_ft.unwrap_or(5.0);
    let (ri, li) = (axle_idx * 2, axle_idx * 2 + 1);
    let m = s.matrix;
    // The right and left tires, and the axle, as locals; written back at the end.
    let mut rt = s.tires[ri];
    let mut lt = s.tires[li];
    let mut axle = s.axles[axle_idx];
    rt.penetration -= carry;
    lt.penetration -= carry;
    let (old_r, old_l) = (rt.compression, lt.compression);

    let mut art = axle.articulation;
    if rt.penetration > 0.0 || lt.penetration > 0.0 {
        let ratio = if rt.penetration + lt.penetration <= 0.0 {
            if rt.penetration > 0.0 { rt.penetration / rt.lever } else { -(lt.penetration / lt.lever) }
        } else {
            (rt.penetration - lt.penetration) / (lt.lever + rt.lever)
        };
        art = ratio.atan();
    }
    if art > limit {
        art = limit;
    }
    if art < -limit {
        art = -limit;
    }
    if rt.penetration > 0.0 || lt.penetration > 0.0 {
        let delta = axle.articulation.sin() - art.sin();
        rt.penetration += rt.lever * delta;
        lt.penetration -= delta * lt.lever;
        axle.articulation = art;
    }
    let sa = axle.articulation.sin();
    // Each tire's lateral offset for the compression is +arm (right) and -arm (left): 5 ft in MTM2 (§14.13).
    rt.compression = arm * sa - anchor_y + axle.travel;
    lt.compression = -arm * sa - anchor_y + axle.travel;

    // `overBump(t, other)`: the right tire first, then the left.
    for right_first in [true, false] {
        let (t, other) = if right_first { (&mut rt, &mut lt) } else { (&mut lt, &mut rt) };
        if t.compression <= bump {
            continue;
        }
        let over = t.compression - bump;
        t.compression = bump;
        axle.travel -= over;
        other.compression -= over;
        if t.penetration > 0.0 || other.penetration > 0.0 {
            t.penetration += over;
            other.penetration += over;
        }
    }
    if axle.travel < anchor_y {
        let d = anchor_y - axle.travel;
        axle.travel = anchor_y;
        rt.compression += d;
        lt.compression += d;
        if rt.penetration > 0.0 || lt.penetration > 0.0 {
            rt.penetration -= d;
            lt.penetration -= d;
        }
    }

    let right_deeper = rt.penetration >= lt.penetration;
    let mut pen = if right_deeper { rt.penetration } else { lt.penetration };
    if pen <= 0.0 {
        pen = 0.0;
    } else {
        let room = min(bump - rt.compression, bump - lt.compression);
        let raise = if room <= pen { room } else { pen };
        rt.compression += raise;
        lt.compression += raise;
        axle.travel += raise;
        pen -= raise;
        // What the axle cannot take lifts the truck along that wheel's normal.
        let dn = if right_deeper { rt.normal } else { lt.normal };
        let lift = pen * (dn[0] * m[1] + dn[1] * m[4] + dn[2] * m[7]);
        for k in 0..3 {
            s.pos[k] += dn[k] * lift;
        }
        for d in s.depths.iter_mut() {
            *d -= lift;
        }
        rt.water_depth -= lift;
        lt.water_depth -= lift;
    }
    if rt.compression < 0.0 {
        rt.compression = 0.0;
    }
    if lt.compression < 0.0 {
        lt.compression = 0.0;
    }
    rt.extension_rate = (old_r - rt.compression) / dt;
    lt.extension_rate = (old_l - lt.compression) / dt;
    // CP4 clamps the rate the damper reads (suspVelMaxFtPerSec, 10.3); 0 is off.
    if vel_max > 0.0 {
        rt.extension_rate = max(-vel_max, min(vel_max, rt.extension_rate));
        lt.extension_rate = max(-vel_max, min(vel_max, lt.extension_rate));
    }
    s.tires[ri] = rt;
    s.tires[li] = lt;
    s.axles[axle_idx] = axle;
    pen
}

#[cfg(test)]
mod physics_switch_tests {
    use super::*;

    #[test]
    fn a_powered_reversal_uses_stock_rpm_unless_explicitly_enabled() {
        let saved = MtmPhysicsOptions::default();
        assert_eq!(torque_input_rpm(saved.effective(false), true, 6500.0), 6500.0);
        assert_eq!(torque_input_rpm(saved.effective(true), true, 6500.0), 4000.0);
        assert_eq!(torque_input_rpm(saved.effective(true), false, 6500.0), 6500.0);
        let off = MtmPhysicsOptions { reverse_traction_assist: false, ..saved };
        assert_eq!(torque_input_rpm(off.effective(true), true, 6500.0), 6500.0);
    }

    #[test]
    fn v1_and_v3_are_independent_stages_of_directional_spin() {
        let mut options = MtmPhysicsOptions::disabled();
        assert_eq!(directional_spin(options, -1.0, 8.0, -12.0, -16.0, 0.02, 20.0), 8.0);
        options.directional_wheelspin = true;
        assert_eq!(directional_spin(options, -1.0, 8.0, -12.0, -16.0, 0.02, 20.0), -12.0);
        assert_eq!(directional_spin(options, -1.0, 0.0, -3.0, -16.0, 0.02, 20.0), 0.0);
        options.continuous_reversal_wheelspin = true;
        assert_eq!(directional_spin(options, -1.0, 0.0, -3.0, -16.0, 0.02, 20.0), -3.0);
        assert_eq!(directional_spin(options, 1.0, -8.0, 12.0, 16.0, 0.02, 20.0), 12.0);
    }

    #[test]
    fn v9_and_v91_each_affect_reversal_spin_independently() {
        let mut options = MtmPhysicsOptions {
            directional_wheelspin: true, continuous_reversal_wheelspin: true,
            ..MtmPhysicsOptions::disabled()
        };
        options.reversal_wheelspin_momentum = true;
        let momentum = directional_spin(options, 1.0, 0.0, 3.0, 16.0, 0.02, 20.0);
        assert!((momentum - 16.0 * (-0.04_f64).exp()).abs() < 1e-10);
        options.reversal_wheelspin_momentum = false;
        options.reversal_wheelspin_floor = true;
        assert_eq!(directional_spin(options, 1.0, 0.0, 3.0, 16.0, 0.02, 20.0), 20.0);
        assert_eq!(directional_spin(options, 1.0, 10.0, 3.0, 16.0, 0.02, 0.0), 10.0);
    }

    #[test]
    fn v8_torque_assist_does_not_depend_on_launch_wheelspin() {
        let mut options = MtmPhysicsOptions::disabled();
        options.launch_wheelspin = true;
        assert_eq!(launch_torque_multiplier(options, 1.0, 1.0), 1.0);
        options.launch_torque_assist = true;
        options.launch_wheelspin = false;
        assert!((launch_torque_multiplier(options, 1.0, 1.0) - 1.3).abs() < 1e-10);
        assert_eq!(launch_torque_multiplier(options, 0.0, 1.0), 1.0);
    }
}
