//! Port of `src/sim/cpr/step.ts`: CART Precision Racing's car model (OpenMTM2 docs/CPR_PHYSICS.md), shaped like
//! `evo`: MTM2's tire geometry, probes, hull contacts, Euler integration and post-step, with CPR's own forces: the
//! car's weight and inertia, a six speed box on overall ratios, springs and four-way dampers from the setup,
//! load-sensitive grip by compound, weather and surface, slip-based tire forces on the game's force curve with a
//! friction circle, camber, brakes by the proportioning, and drag and downforce from the wings; and the driving aids
//! the car carries (14.3: ABS, traction control, the Skill Level's grip).
//!
//! Built from the documented facts where there are some, the port's where there are none, and said so:
//! - the torque curve (rules.rs `CPR_TORQUE`): the game's mixture and boost composition is not traced, so no boost,
//!   pop-off valve or fuel use;
//! - the wing coefficients (`cpr_aero`): the game's per-type slopes are not traced;
//! - the slip stiffnesses: the slips are scaled so the force curve peaks at 6 degrees of slip angle and 12% slip
//!   ratio;
//! - the anti-roll bars and third springs are not applied; the four tires share MTM2's solid-axle post-step;
//! - drafting needs the car ahead (`cpr_draft` is there; the step takes a factor, 1 by default).

use crate::cpr::rules::{
    cpr_compound_grip, cpr_damper_force, cpr_engine_torque, cpr_force_factor, cpr_mu, cpr_surface_grip,
    CPR_AIR_DENSITY, CPR_CAR,
};
use crate::mtm2::constants::{gear, DAMPER_FACTOR, G, MPH_10};
use crate::mtm2::math::{euler_to_matrix, hypot3, js_sign, max, min, to_body, to_world, wrap_pi};
use crate::mtm2::truck::contacts::{solve_hull_contacts, ContactResult};
use crate::mtm2::truck::drivetrain::hold_after_shift;
use crate::mtm2::truck::dynamics::{
    hold_rule, integrate_orientation, probe_contacts, tire_frame, tire_geometry, StepContext, TireFrame,
};
use crate::mtm2::truck::params::{Mtm2TruckParams, TireSizeInput, Triplet};
use crate::mtm2::truck::recovery::{helicopter_step, update_stuck};
use crate::mtm2::truck::state::{create_truck_state, Mtm2TruckState};
use crate::mtm2::truck::trick::{trick_damping, trick_pitch_moment};
use crate::mtm2::world::surface::surface_type;
use openphotex::cpr::garage::{cpr_default_setup, CprPitStop, CprSetup};
use serde::Deserialize;

const RPM_PER_RAD_S: f64 = 9.5493;
/// Slip angle and slip ratio at the force curve's peak (2.75): the port's stiffnesses.
const PEAK_ANGLE: f64 = 0.105;
const PEAK_RATIO: f64 = 0.12;
const CURVE_PEAK: f64 = 2.75;
/// Below this ground speed the slips read it as this (CPR_PHYSICS.md 6.3).
const MIN_SPEED_RATIO: f64 = 10.0;
const MIN_SPEED_ANGLE: f64 = 20.0;
/// The engine's speed with the clutch slipping at a standstill, and how fast it follows, the port's.
const CLUTCH_RPM: f64 = 4000.0;
const IDLE_RPM: f64 = 2500.0;
/// The downshift rpm: the port's (the game's +0x800 is not traced).
const DOWNSHIFT_RPM: f64 = 9500.0;

#[derive(Debug, Clone, PartialEq)]
pub struct CprSpec {
    pub setup: CprSetup,
    pub weight_lb: f64,
    pub inertia: Triplet,
    /// Wheel centres FR, FL, RR, RL and the 12 hull points, body feet (the `.CAR`).
    pub wheel_anchors: [Triplet; 4],
    pub scrape_points: Vec<Triplet>,
}

/// The car's figures: the constructor's, its anchors and hull points, and a setup (the stock one when none).
pub fn cpr_spec(anchors: &[Triplet; 4], scrape_points: &[Triplet], setup: Option<CprSetup>) -> CprSpec {
    let s = setup.unwrap_or_else(cpr_default_setup);
    CprSpec {
        weight_lb: CPR_CAR.dry_weight_lb + max(0.0, s.fuel_amount) * CPR_CAR.fuel_lb_per_gallon,
        setup: s,
        inertia: CPR_CAR.inertia,
        wheel_anchors: *anchors,
        scrape_points: scrape_points.to_vec(),
    }
}

/// A pit stop as a session's init carries it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CprPitStopInput {
    #[serde(default)]
    pub lap_min: f64,
    #[serde(default)]
    pub lap_max: f64,
    #[serde(default)]
    pub fuel: f64,
    #[serde(default, rename = "type")]
    pub stop_type: f64,
}

/// A `CprSetup` as a session's init carries it (`trucks[].setup.cpr`, camelCase): what it lacks stays stock
/// (`into_setup`). The TS passes the object through; openphotex's `CprSetup` has no Deserialize, so this is its
/// reading.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CprSetupInput {
    pub tire_compound: Option<[f64; 4]>,
    pub tire_pressure: Option<[f64; 4]>,
    pub tire_stagger: Option<[f64; 2]>,
    pub brake_proportioning: Option<f64>,
    pub spring_rate: Option<[f64; 4]>,
    pub damping_fast_bump: Option<[f64; 4]>,
    pub damping_slow_bump: Option<[f64; 4]>,
    pub damping_fast_rebound: Option<[f64; 4]>,
    pub damping_slow_rebound: Option<[f64; 4]>,
    pub camber: Option<[f64; 4]>,
    pub installation_ratio: Option<[f64; 4]>,
    pub third_spring_rate: Option<[f64; 4]>,
    pub third_spring_free_play: Option<[f64; 4]>,
    pub anti_roll_bar: Option<[f64; 2]>,
    pub steering_lock: Option<f64>,
    pub toe_in: Option<[f64; 2]>,
    pub wing_type: Option<[f64; 2]>,
    pub wing_angle: Option<[f64; 2]>,
    pub gurney_flap_size: Option<[f64; 2]>,
    pub static_ride_height: Option<[f64; 2]>,
    pub fuel_amount: Option<f64>,
    pub ballast_position: Option<f64>,
    pub gear_ratio: Option<[f64; 6]>,
    pub final_drive_ratio: Option<f64>,
    pub differential_type: Option<f64>,
    pub pit_stops: Option<Vec<CprPitStopInput>>,
    pub mirror_angles: Option<[f64; 2]>,
}

impl CprSetupInput {
    /// The setup: each member given, else the stock one's.
    pub fn into_setup(self) -> CprSetup {
        let d = cpr_default_setup();
        CprSetup {
            tire_compound: self.tire_compound.unwrap_or(d.tire_compound),
            tire_pressure: self.tire_pressure.unwrap_or(d.tire_pressure),
            tire_stagger: self.tire_stagger.unwrap_or(d.tire_stagger),
            brake_proportioning: self.brake_proportioning.unwrap_or(d.brake_proportioning),
            spring_rate: self.spring_rate.unwrap_or(d.spring_rate),
            damping_fast_bump: self.damping_fast_bump.unwrap_or(d.damping_fast_bump),
            damping_slow_bump: self.damping_slow_bump.unwrap_or(d.damping_slow_bump),
            damping_fast_rebound: self.damping_fast_rebound.unwrap_or(d.damping_fast_rebound),
            damping_slow_rebound: self.damping_slow_rebound.unwrap_or(d.damping_slow_rebound),
            camber: self.camber.unwrap_or(d.camber),
            installation_ratio: self.installation_ratio.unwrap_or(d.installation_ratio),
            third_spring_rate: self.third_spring_rate.unwrap_or(d.third_spring_rate),
            third_spring_free_play: self.third_spring_free_play.unwrap_or(d.third_spring_free_play),
            anti_roll_bar: self.anti_roll_bar.unwrap_or(d.anti_roll_bar),
            steering_lock: self.steering_lock.unwrap_or(d.steering_lock),
            toe_in: self.toe_in.unwrap_or(d.toe_in),
            wing_type: self.wing_type.unwrap_or(d.wing_type),
            wing_angle: self.wing_angle.unwrap_or(d.wing_angle),
            gurney_flap_size: self.gurney_flap_size.unwrap_or(d.gurney_flap_size),
            static_ride_height: self.static_ride_height.unwrap_or(d.static_ride_height),
            fuel_amount: self.fuel_amount.unwrap_or(d.fuel_amount),
            ballast_position: self.ballast_position.unwrap_or(d.ballast_position),
            gear_ratio: self.gear_ratio.unwrap_or(d.gear_ratio),
            final_drive_ratio: self.final_drive_ratio.unwrap_or(d.final_drive_ratio),
            differential_type: self.differential_type.unwrap_or(d.differential_type),
            pit_stops: match self.pit_stops {
                Some(p) => p
                    .into_iter()
                    .map(|p| CprPitStop { lap_min: p.lap_min, lap_max: p.lap_max, fuel: p.fuel, stop_type: p.stop_type })
                    .collect(),
                None => d.pit_stops,
            },
            mirror_angles: self.mirror_angles.unwrap_or(d.mirror_angles),
        }
    }
}

/// The driving aids the car model carries (CPR_PHYSICS.md 14.3): anti-lock brakes (always on for a computer car,
/// 0x477ae0), traction control (0x475580), and the player's grip by the Skill Level (0x5e7334: 1 on Rookie, 0.8
/// above) with the Professional off-road grip (x0.4 on grass, dirt and rocks, 6.2).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CprAids {
    pub abs: bool,
    pub traction_control: bool,
    pub grip_scale: f64,
    pub offroad_grip: Option<f64>,
}

/// Some of the aids (the TS `Partial<CprAids>`); what is None takes its default in `create_cpr_params`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CprAidsInput {
    pub abs: Option<bool>,
    pub traction_control: Option<bool>,
    pub grip_scale: Option<f64>,
    pub offroad_grip: Option<f64>,
}

/// What `create_cpr_params` takes besides the figures and tires.
#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CprCarSetup {
    pub cpu: Option<bool>,
    pub auto_shift: Option<bool>,
    pub difficulty: Option<i32>,
    pub aids: Option<CprAidsInput>,
}

/// ABS holds a braked wheel at no less than 80% of its rolling speed above 10 ft/s (0x5b2500, 0x5b24f0).
pub const CPR_ABS_SLIP: f64 = 0.2;
pub const CPR_ABS_MIN_SPEED: f64 = 10.0;
/// Traction control: past 15% rear slip the rev limit falls to the rear wheels' rpm at 15% slip (0x5b20f8,
/// 0x5b2108).
pub const CPR_TC_SLIP: f64 = 0.15;

/// The CPR figures beside MTM2's params (the TS `params.cpr`).
#[derive(Debug, Clone, PartialEq)]
pub struct CprParams {
    pub spec: CprSpec,
    /// Spring per wheel at the wheel (rate x installation ratio), FR, FL, RR, RL, lb/ft.
    pub wheel_rate: [f64; 4],
    /// Overall ratio of each forward gear, first to sixth.
    pub gears: Vec<f64>,
    pub aids: CprAids,
}

/// MTM2's params (`base`, so collisions, the post-step, recovery and the autopilot work as they are) with CPR's
/// figures beside them.
#[derive(Debug, Clone, PartialEq)]
pub struct CprTruckParams {
    pub base: Mtm2TruckParams,
    pub cpr: CprParams,
}

impl std::ops::Deref for CprTruckParams {
    type Target = Mtm2TruckParams;
    fn deref(&self) -> &Mtm2TruckParams {
        &self.base
    }
}

/// The setup's corner (FL, FR, RL, RR) of a simulation tire (FR, FL, RR, RL).
const fn corner_of(i: usize) -> usize {
    [1, 0, 3, 2][i]
}

pub fn create_cpr_params(spec: &CprSpec, tire: &TireSizeInput, setup: &CprCarSetup) -> CprTruckParams {
    let s = &spec.setup;
    let hubs = spec.wheel_anchors;
    let w_lb = spec.weight_lb;
    let wheel_rate: [f64; 4] = std::array::from_fn(|i| s.spring_rate[corner_of(i)] * s.installation_ratio[corner_of(i)]);
    let spring = [(wheel_rate[0] + wheel_rate[1]) / 2.0, (wheel_rate[2] + wheel_rate[3]) / 2.0];
    // The weight sits 45% on the front (the port's: the CG is not traced), the CG at the floor.
    let (front_z, rear_z) = (hubs[0][2], hubs[2][2]);
    let cg_z = rear_z + (front_z - rear_z) * 0.45;
    let positive = |v: Option<f64>, d: f64| match v {
        Some(v) if v > 0.0 => v,
        _ => d,
    };
    let arm = hubs[0][0].abs();
    let aids = setup.aids.unwrap_or_default();
    CprTruckParams {
        base: Mtm2TruckParams {
            independent:false,
            body_weight_lb: w_lb,
            axle_weight_lb: 0.0,
            weight_lb: w_lb,
            mass_slug: w_lb / G,
            inertia: spec.inertia,
            cg_offset: [0.0, 0.5, cg_z],
            tire_radius_ft: positive(tire.radius_ft, 1.1),
            tire_width_ft: positive(tire.width_ft, 1.2),
            hubs,
            draw_hubs: hubs,
            front_axle_z: front_z,
            rear_axle_z: rear_z,
            scrape_points: spec.scrape_points.clone(),
            sag_ft: if spring[0] > 0.0 { (w_lb * 0.45 * 0.5) / spring[0] } else { 0.0 },
            spring,
            damper: [spring[0].sqrt() * DAMPER_FACTOR / 3.0, spring[1].sqrt() * DAMPER_FACTOR / 3.0],
            transfer_ratio: 1.0,
            tire_cut: 0,
            grip_k: 1.0,
            torque_gain: 1.0,
            cpu: setup.cpu.unwrap_or(false),
            auto_shift: setup.auto_shift.unwrap_or(true),
            difficulty: setup.difficulty.unwrap_or(1),
            // A racing car's suspension: a few inches of travel, next to no articulation.
            bump_travel_ft: Some([0.35, 0.35]),
            articulation_limit: Some([0.06, 0.06]),
            spring_arm_ft: Some(if arm == 0.0 || arm.is_nan() { 2.8 } else { arm }),
            aero_area: Some([CPR_CAR.side_area_ft2, 40.0, CPR_CAR.ref_area_ft2]),
        },
        cpr: CprParams {
            spec: spec.clone(),
            wheel_rate,
            gears: s.gear_ratio.iter().map(|g| g * s.final_drive_ratio).collect(),
            aids: CprAids {
                abs: aids.abs.unwrap_or(setup.cpu.unwrap_or(false)),
                traction_control: aids.traction_control.unwrap_or(false),
                grip_scale: aids.grip_scale.unwrap_or(1.0),
                offroad_grip: aids.offroad_grip,
            },
        },
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CprState {
    /// Each tire's slip ratio and combined slip, for the gauges and the effects.
    pub slip_ratio: [f64; 4],
    pub combined_slip: [f64; 4],
    /// Tire temperatures, degrees above ambient (0..400, CPR_PHYSICS.md 6.3).
    pub temperature: [f64; 4],
    /// Drag and downforce of the last step, lb.
    pub drag: f64,
    pub downforce: f64,
    /// The draft factor (1 alone; the caller sets it from the car ahead with `cpr_draft`).
    pub draft: f64,
}

/// MTM2's truck state (`base`) with the CPR state beside it.
#[derive(Debug, Clone, PartialEq)]
pub struct CprTruckState {
    pub base: Mtm2TruckState,
    pub cpr: CprState,
}

impl std::ops::Deref for CprTruckState {
    type Target = Mtm2TruckState;
    fn deref(&self) -> &Mtm2TruckState {
        &self.base
    }
}

impl std::ops::DerefMut for CprTruckState {
    fn deref_mut(&mut self) -> &mut Mtm2TruckState {
        &mut self.base
    }
}

pub fn create_cpr_truck_state(pos: &[f64; 3], heading: f64, gear: i32, p: &CprTruckParams) -> CprTruckState {
    CprTruckState {
        base: create_truck_state(pos, heading, gear, Some(&p.base)),
        cpr: CprState {
            slip_ratio: [0.0; 4],
            combined_slip: [0.0; 4],
            temperature: [0.0; 4],
            drag: 0.0,
            downforce: 0.0,
            draft: 1.0,
        },
    }
}

/// The overall ratio of an MTM2 gear number (1 Park, 2 Reverse, 3 Neutral, 4 first...): six forward gears, reverse
/// the game's -20.
pub fn cpr_gear_ratio(p: &CprTruckParams, g: i32) -> f64 {
    if g == gear::REVERSE {
        return -20.0 * p.cpr.spec.setup.final_drive_ratio;
    }
    if g >= gear::FIRST { p.cpr.gears.get((g - gear::FIRST) as usize).copied().unwrap_or(0.0) } else { 0.0 }
}

/// Drag and downforce coefficients (`cpr_aero`) and the front axle's share of the downforce.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CprAero {
    pub cd: f64,
    pub cl: f64,
    pub front_share: f64,
}

/// Drag and downforce coefficients from the wings (CPR_PHYSICS.md 7: a body term plus each wing's angle x 0.05 x its
/// slope, plus the Gurney flaps), and the front axle's share of the downforce. The slopes and body terms are the
/// port's, set for about 3,000 lb of downforce and 225 mph flat out with the stock setup.
pub fn cpr_aero(setup: &CprSetup) -> CprAero {
    let slope = |t: f64| 0.6 + 0.15 * max(0.0, min(4.0, t));
    let ([fa, ra], [ft, rt], [fg, rg]) = (setup.wing_angle, setup.wing_type, setup.gurney_flap_size);
    let front = 0.25 + fa * 0.05 * slope(ft) + fg * 0.2;
    let rear = 0.3 + ra * 0.05 * slope(rt) + rg * 0.2;
    let cl = front + rear;
    let cd = 0.3 + (fa * slope(ft) + ra * slope(rt)) * 0.012 + (fg + rg) * 0.05;
    CprAero { cd, cl, front_share: front / cl }
}

fn dot(a: &[f64; 3], b: &[f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The automatic box (CPR_PHYSICS.md 5): up above the upshift rpm, down below the downshift rpm. Manual: one gear a
/// request.
fn step_gearbox(s: &mut CprTruckState, p: &CprTruckParams) {
    let rpm = s.base.rpm;
    let c = &mut s.base.controls;
    let top = gear::FIRST + p.cpr.gears.len() as i32 - 1;
    // A request in automatic (`auto_override`, the port's): taken as the manual box would, then held to the limiter.
    let taken = p.base.auto_shift && c.auto_override && c.shift_request != 0;
    let gear_before = c.gear;
    if p.base.auto_shift && !taken {
        let up_rpm = if c.shift_hold { max(CPR_CAR.upshift_rpm, CPR_CAR.rev_limit - 250.0) } else { CPR_CAR.upshift_rpm };
        if c.gear >= gear::FIRST && c.gear < top && rpm >= up_rpm {
            c.gear += 1;
        } else if c.gear > gear::FIRST && rpm < DOWNSHIFT_RPM {
            // Down only where the lower gear stays under the limit.
            let lower = cpr_gear_ratio(p, c.gear - 1);
            let now = cpr_gear_ratio(p, c.gear);
            if now > 0.0 && (rpm * lower) / now < CPR_CAR.upshift_rpm - 500.0 {
                c.gear -= 1;
            }
        }
    } else {
        if c.shift_request > 0 && c.gear < top {
            c.gear += 1;
        }
        if c.shift_request < 0 && c.gear > gear::PARK {
            c.gear -= 1;
        }
    }
    hold_after_shift(c, taken, p.base.auto_shift && !taken, gear_before);
    c.shift_request = 0;
    if c.gear == gear::PARK {
        c.brake_front = 1.0;
        c.brake_rear = 1.0;
    }
}

/// Advance one car by `dt`. The controls must already be set; collisions and the post-step (`post_step_cpr_truck`
/// on `base`) come after, as MTM2's.
pub fn step_cpr_truck(s: &mut CprTruckState, p: &CprTruckParams, ctx: &StepContext<'_>, dt: f64) -> ContactResult {
    if s.base.heli_timer > 0.0 {
        helicopter_step(&mut s.base, ctx.ground, dt);
        s.base.splash = false;
        return ContactResult::default();
    }
    let setup = &p.cpr.spec.setup;
    let aids = p.cpr.aids;
    {
        let b = &mut s.base;
        let e = b.euler;
        euler_to_matrix(e[0], e[1], e[2], &mut b.matrix);
        b.prev_matrix = b.matrix;
        b.controls.rear_steer = 0.0;
        // The steering lock of the setup.
        b.controls.steer = max(-setup.steering_lock, min(setup.steering_lock, b.controls.steer));
        for i in 0..4 {
            tire_geometry(b, &p.base, i);
        }
    }
    step_gearbox(s, p);
    let (b, e) = (&mut s.base, &mut s.cpr);
    let m = b.matrix;
    let c = b.controls;

    let w_lb = p.base.weight_lb;
    let mass = w_lb / G;
    let speed = hypot3(b.bvel[0], b.bvel[1], b.bvel[2]);
    let mut force = [-w_lb * m[3], -w_lb * m[4], -w_lb * m[5]];
    b.splash = false;

    // Aerodynamics (CPR_PHYSICS.md 7): drag and downforce on the forward speed, the side force on the lateral, each
    // by the draft.
    let aero = cpr_aero(setup);
    let (vz, vx) = (b.bvel[2], b.bvel[0]);
    let q = 0.5 * CPR_AIR_DENSITY * vz * vz * CPR_CAR.ref_area_ft2 * e.draft;
    let drag = -js_sign(vz) * q * aero.cd;
    let downforce = q * aero.cl;
    let mut side = -js_sign(vx) * 0.5 * CPR_AIR_DENSITY * vx * vx * CPR_CAR.side_area_ft2 * e.draft;
    let side_cap = 0.8 * vx.abs() * mass / dt;
    if side.abs() > side_cap {
        side = js_sign(side) * side_cap;
    }
    force[0] += side;
    force[1] -= downforce;
    force[2] += drag;
    e.drag = -drag;
    e.downforce = downforce;
    let mut moment = [0.0; 3];
    // The downforce loads each axle by its share: as forces at the axles, about the CG.
    let cg = p.base.cg_offset;
    let f_down = downforce * aero.front_share;
    let r_down = downforce - f_down;
    // As an upward force fy at z gives -fy (z - cg z) about x (the tires' sum below), a downward one gives +.
    moment[0] += f_down * (p.base.front_axle_z - cg[2]) + r_down * (p.base.rear_axle_z - cg[2]);

    // Each tire's load: its spring at the wheel and its damper (6.1), then grip (6.2).
    let rain = ctx.ground.weather() == 4;
    let mut grip = [0.0; 4];
    let mut mu = [0.0; 4];
    let pos = b.pos;
    for i in 0..4 {
        let t = &mut b.tires[i];
        let k = corner_of(i);
        let extending = t.extension_rate > 0.0;
        let damper = cpr_damper_force(
            t.extension_rate,
            if extending { setup.damping_slow_rebound[k] } else { setup.damping_slow_bump[k] },
            if extending { setup.damping_fast_rebound[k] } else { setup.damping_fast_bump[k] },
        );
        t.load = p.cpr.wheel_rate[i] * t.compression;
        if t.on_ground {
            let n_load = max(1.0, t.load - damper * setup.installation_ratio[k])
                * (t.normal[0] * m[1] + t.normal[1] * m[4] + t.normal[2] * m[7]);
            let w = to_world(&m, t.hub[0], t.hub[1], t.hub[2]);
            t.surface = ctx.ground.surface(pos[0] + w[0], pos[1] + w[1] + 100.0, pos[2] + w[2]);
            let ty = surface_type(t.surface);
            let offroad = match aids.offroad_grip {
                Some(g) if ty == 2 || ty == 6 || ty == 7 || ty == 12 => Some(g),
                _ => None,
            };
            mu[i] = cpr_mu(n_load, i < 2)
                * cpr_compound_grip(setup.tire_compound[k], rain)
                * offroad.unwrap_or_else(|| cpr_surface_grip(ty))
                * aids.grip_scale;
            t.mu = mu[i];
            grip[i] = max(0.0, mu[i] * n_load);
            t.grip = grip[i];
        } else {
            t.grip = 0.0;
            t.surface = -1;
        }
        t.lateral = 0.0;
        t.load = max(0.0, t.load - damper);
    }

    // The engine and the rear wheels (4, 5): the rpm from the rear wheels' speed through the gear, a slipping clutch
    // at a crawl.
    let ratio = cpr_gear_ratio(p, c.gear);
    let r = p.base.tire_radius_ft;
    let rear_speed = ((b.tires[2].spin + b.tires[3].spin) / 2.0) * r;
    let mut rpm = ((rear_speed / r) * ratio * RPM_PER_RAD_S).abs();
    if ratio != 0.0 && rpm < CLUTCH_RPM && c.throttle > 0.05 {
        rpm = CLUTCH_RPM;
    }
    if ratio == 0.0 {
        rpm = IDLE_RPM + c.throttle * (CPR_CAR.rev_limit - IDLE_RPM);
    }
    if rpm < IDLE_RPM {
        rpm = IDLE_RPM;
    }
    b.rpm = min(rpm, CPR_CAR.rev_limit + 100.0);
    let limiter = b.rpm >= CPR_CAR.rev_limit;
    // The throttle's torque drives; the engine's friction only ever holds the wheels back, fading out at a crawl (the
    // port's: shut, a car in gear must not creep).
    let net = if limiter || ratio == 0.0 { 0.0 } else { cpr_engine_torque(b.rpm, 1.0) * c.throttle };
    let friction = -cpr_engine_torque(b.rpm, 0.0) * (1.0 - c.throttle);
    let rolling = b.bvel[2];
    let hold_back =
        if ratio == 0.0 { 0.0 } else { -js_sign(rolling) * friction * ratio.abs() * min(1.0, rolling.abs() / 10.0) };
    // At the rear wheels, shared by the differential: open and locked half each; limited slip by the wheels' speeds,
    // 0.3..0.7.
    let wheel_torque = net * ratio + hold_back;
    let mut left_share = 0.5;
    if setup.differential_type == 1.0 {
        let a = b.tires[3].spin.abs();
        let bb = b.tires[2].spin.abs();
        left_share = if a + bb > 0.1 { max(0.3, min(0.7, bb / (a + bb))) } else { 0.5 };
    }

    let mut frames: [Option<TireFrame>; 4] = [None; 4];
    let mut ground_f = [[0.0f64; 3]; 4];
    let total_grip = grip.iter().fold(0.0, |a, g| a + g);
    // The brakes: the proportioning's share to the front, a full brake able to lock every tire.
    let bp = setup.brake_proportioning;
    let brake_share = [bp, bp, 1.0 - bp, 1.0 - bp];
    for i in 0..4 {
        let front = i < 2;
        let wheel_share = if i == 3 { left_share } else { 1.0 - left_share };
        if !b.tires[i].on_ground {
            // In the air a rear wheel runs up with the engine, a front one coasts.
            let t = &mut b.tires[i];
            if !front && ratio != 0.0 {
                t.spin += ((wheel_torque * wheel_share) / 20.0) * dt;
            }
            t.spin *= 0.995;
            t.angle = wrap_pi(t.angle + t.spin * dt);
            continue;
        }
        let f = tire_frame(&m, &mut b.tires[i], if front { c.steer } else { 0.0 });
        frames[i] = Some(f);
        let k = corner_of(i);
        let camber = (setup.camber[k].abs() + 0.0698).cos().powf(5.0) / 0.0698f64.cos().powf(5.0);
        // Lateral: the slip angle, normalised so the curve peaks at PEAK_ANGLE.
        let v_long = max(f.v_fwd.abs(), MIN_SPEED_ANGLE);
        let alpha = f.v_lat.atan2(v_long);
        let lat_slip = (alpha / PEAK_ANGLE) * CURVE_PEAK;
        // Longitudinal: what the engine and brakes ask of the tire, as a slip ratio on the same curve.
        let brake_cap = 2.2 * w_lb * brake_share[i] * 0.5;
        let mut brake = (if front { c.brake_front } else { c.brake_rear }) * brake_cap;
        brake = if f.v_fwd > 0.0 { -brake } else { brake };
        // Traction control: in a forward gear the rear wheels' drive no more than turns them 15% past the ground (the
        // game lowers the rev limit to that and its governor cuts the torque; the port limits the drive at the tire).
        let mut drive = if front { 0.0 } else { (wheel_torque * wheel_share) / r };
        if aids.traction_control && !front && ratio > 0.0 && drive > 0.0 {
            drive = min(drive, grip[i] * (CPR_TC_SLIP / PEAK_RATIO));
        }
        let mut want = drive + brake;
        let capacity = grip[i];
        // ABS: the brake no harder than holds the wheel at 80% of its rolling speed.
        if aids.abs && brake != 0.0 && f.v_fwd.abs() > CPR_ABS_MIN_SPEED {
            let limit = capacity * (CPR_ABS_SLIP / PEAK_RATIO);
            if want * js_sign(brake) > limit {
                want = js_sign(brake) * limit;
            }
        }
        // The demand as a share of the capacity, on the curve's scale: at the capacity it reaches the peak.
        let long_slip = if capacity > 0.0 { (want / capacity) * CURVE_PEAK } else { 0.0 };
        let combined = lat_slip.hypot(long_slip);
        let factor = cpr_force_factor(combined);
        let share = if combined > 0.0 { factor / combined } else { 0.0 };
        // The friction circle: both forces on the curve in proportion to their slips.
        let mut fx =
            if long_slip.abs() <= CURVE_PEAK && combined <= CURVE_PEAK { want } else { long_slip * share * capacity };
        let mut fy = -lat_slip * share * capacity * camber;
        // Slow, the tire holds the car where it stands (MTM2's static hold, §5.2).
        if speed < MPH_10 {
            let sh = if total_grip != 0.0 { grip[i] / total_grip } else { 1.0 };
            let t_f = to_world(&m, f.nb[0], -f.nb[2], f.nb[1]);
            fx = hold_rule(fx, t_f[1] * w_lb * sh, -(f.v_fwd / dt) * mass * sh);
            let t_l = to_world(&m, f.nb[1], -f.nb[0], f.nb[2]);
            fy = hold_rule(max(-capacity, min(capacity, fy)), t_l[1] * w_lb * sh, -(f.v_lat / dt) * mass * sh);
        }
        ground_f[i] = [f.sd * fx + fy * f.cd, 0.0, f.cd * fx - fy * f.sd];
        // The wheel: rolling, plus what the slip ratio says it turns past the ground.
        let ratio_slip = max(-1.0, min(2.0, (long_slip / CURVE_PEAK) * PEAK_RATIO));
        e.slip_ratio[i] = ratio_slip;
        e.combined_slip[i] = combined;
        let t = &mut b.tires[i];
        t.spin = (f.v_fwd / r) * (1.0 + ratio_slip * if f.v_fwd.abs() > MIN_SPEED_RATIO { 1.0 } else { 0.0 });
        t.angle = wrap_pi(t.angle + t.spin * dt);
        t.lateral = factor;
        // Temperature (6.3): up with the slip, down with the speed.
        e.temperature[i] =
            max(0.0, min(400.0, e.temperature[i] + combined * 30.0 * dt - max(50.0, speed) * 0.225 * dt));
    }

    // Tire forces into body axes, as MTM2's.
    let mut tire_sum = [0.0; 3];
    for i in 0..4 {
        let t = &mut b.tires[i];
        let [fx, _, fz] = ground_f[i];
        let fb = [t.roll_g.cos() * fx, t.roll_g.sin() * fx + t.pitch_g.sin() * fz, t.pitch_g.cos() * fz];
        let n = t.normal;
        let lw = to_world(&m, 0.0, t.load * n[1], 0.0);
        let s1 = dot(&n, &lw);
        let nb = to_body(&m, n[0] * s1, n[1] * s1, n[2] * s1);
        t.force = [fb[0] + nb[0], fb[1] + nb[1], fb[2] + nb[2]];
        for k in 0..3 {
            tire_sum[k] += t.force[k];
        }
    }

    // Aerodynamic damping (7, 0x4707e0): the player's factors on the rates (which rate is which axis is a hypothesis
    // there).
    let qbar = max(26.74, speed * speed * 0.0011885);
    // The host's trick handling (mtm2/truck/trick.rs), on the session's rules; none set is CART's.
    let aloft = b.tires.iter().all(|t| !t.on_ground);
    let trick = ctx.ground.rules().map(|r| r.trick());
    let [rot_damp, yaw_damp] = trick_damping(trick.as_ref(), aloft);
    moment[0] += -0.05 * b.rates[1] * qbar * 10.0 * rot_damp;
    moment[1] += -0.05 * b.rates[2] * qbar * 10.0 * yaw_damp;
    moment[2] += -0.0025 * b.rates[0] * qbar * 10.0 * rot_damp;

    let contacts = solve_hull_contacts(b, &p.base.inertia, ctx.ground, &force, mass, w_lb, dt, None);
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
    moment[0] += b.impulse_moment / dt;
    b.impulse_moment = 0.0;
    moment[0] += trick_pitch_moment(trick.as_ref(), aloft, c.throttle, c.brake_front, c.brake_rear, p.base.inertia[1]);

    // Euler's equations, each angular acceleration held to 13 rad/s² (10, 0x4654c0), and explicit Euler (8).
    let [i1, i2, i3] = p.base.inertia;
    let [p_roll, q_pitch, r_yaw] = b.rates;
    let clamp13 = |v: f64| v.clamp(-13.0, 13.0);
    let q_dot = clamp13(((i3 - i1) / i2) * r_yaw * p_roll + moment[0] / i2);
    let p_dot = clamp13(((i2 - i3) / i1) * r_yaw * q_pitch + moment[2] / i1);
    let r_dot = clamp13(((i1 - i2) / i3) * q_pitch * p_roll + moment[1] / i3);
    let [bx, by, bz] = b.bvel;
    let ax = p_roll * by - r_yaw * bz + force[0] / mass;
    let ay = q_pitch * bz - p_roll * bx + force[1] / mass;
    let az = r_yaw * bx - q_pitch * by + force[2] / mass;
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
    let at_rest = (iv < 0.1 && c.throttle < 0.05) || (iv < 0.5 && contacts.count >= 3);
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
pub fn cpr_forward_gear(g: i32) -> i32 {
    if g >= gear::FIRST { g - gear::FIRST + 1 } else { 0 }
}
