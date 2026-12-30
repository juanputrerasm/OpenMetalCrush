//! Port of `src/sim/mtm2/truck/state.ts`: a truck's dynamic state (MTM2_PHYSICS.md §1, §14), plain arrays and
//! numbers.
//!
//! Position `pos` is world feet, `bvel` body-axis velocity (z forward), `euler` the angles (theta pitch, phi roll,
//! psi yaw) and `rates` the body rates (p roll, q pitch, r yaw), as the game names them. `matrix` is the
//! body-to-world rotation the step keeps in step with `euler`.
//!
//! Tires are in the order FR, FL, RR, RL; axles front, rear. The 16 contact points are the 12 hull (scrape) points
//! followed by the 4 tire contact points, all in body feet.

use crate::mtm2::constants::{gear, ENGINE};
use crate::mtm2::math::euler_matrix;
use crate::mtm2::truck::controls::{create_control_state, ControlState};
use crate::mtm2::truck::params::Mtm2TruckParams;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TireState {
    /// Suspension compression (ft) and its extension rate (ft/s).
    pub compression: f64,
    pub extension_rate: f64,
    /// Penetration along body y found by the wheel probe; -9999 when none.
    pub penetration: f64,
    /// Lever from the axle centre to the probe point.
    pub lever: f64,
    /// Ground normal under the wheel (world).
    pub normal: [f64; 3],
    pub on_ground: bool,
    /// Wheel spin (rad/s) and roll angle (rad).
    pub spin: f64,
    pub angle: f64,
    /// Ground tilt under the tire in body axes, pitch about x and roll about z.
    pub pitch_g: f64,
    pub roll_g: f64,
    /// Spring load and grip limit this step.
    pub load: f64,
    pub grip: f64,
    /// The grip factor `K mu weather cut` (tire +0x8c); kept from the last contact in the air.
    pub mu: f64,
    /// The surface value under the hub (`type * 100 + depth`, tire +0xbc's high word), -1 in the air.
    pub surface: i32,
    /// The lateral coefficient C(alpha) of this step (tire +0x88), 0 in the air; the corner skid sound reads it.
    pub lateral: f64,
    /// Hub and contact point, body feet; contact velocity, body ft/s.
    pub hub: [f64; 3],
    pub contact: [f64; 3],
    pub velocity: [f64; 3],
    /// Tire force in body axes this step.
    pub force: [f64; 3],
    /// Water depth at the last wheel probe (positive in water) and that probe's world point.
    pub water_depth: f64,
    pub water_point: [f64; 3],
    /// Community Patch 4: the height of the prop holding the wheel up (0 for none).
    pub prop_height: f64,
    /// What supports the wheel: 0 none, 1 terrain, 2 box or ramp, 3 triangle prop, 4 top-crush
    /// (CP4_EXE_ANALYSIS.md 11.5). None (the TS's undefined) until the first contact probe; read as the terrain.
    pub support_source: Option<i32>,
    /// With `support_source` 3: whether that triangle prop is a surface box (`SimBox::surface_box`; CP4 beta 0.54
    /// hotfix 4, 21).
    pub support_surface: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AxleState {
    /// Articulation (rad) and the hub height in body y.
    pub articulation: f64,
    pub travel: f64,
}

/// The helicopter's carry rates (per second) at lift-off, subtracted while carrying (§10.3).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CarryRates {
    pub pitch: f64,
    pub roll: f64,
    pub heading: f64,
    pub x: f64,
    pub z: f64,
}

/// The autopilot's course state (§14.22, §14.23).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AutopilotState {
    /// The course segment being followed, 0-based (the game's ap.cnumber - 1).
    pub segment: usize,
    /// The course integrator (+0x8ac), built up in the air, cleared on each new segment.
    pub integral: f64,
    /// The difficulty gain G (+0x8b8): 0.5, 0.75, 1.0, less any rubber-band bonus.
    pub gain: f64,
    /// Segments passed (+0x8f0).
    pub segments_passed: i64,
    /// The last target speed (+0x89c), ft/s.
    pub target: f64,
    /// Progress in the segment (+0x8c8, §14.24) and the time to its end (+0x8dc), seconds.
    pub progress: f64,
    pub eta: f64,
    /// The cross-track error e (+0x8e8) and the unclamped correction c (+0x8d0) of §14.22.
    pub cross_track: f64,
    pub correction: f64,
    /// The braking deceleration (+0x8bc, §14.22) and the last forward acceleration (+0x8c4).
    pub decel: f64,
    pub accel: f64,
    /// Traffic (§14.25): the side (+0x8d8, -1, 0, 1), the truck to pass (+0x8e0) and to follow (+0x8e4), None for
    /// none (the TS's -1).
    pub side: f64,
    pub pass_target: Option<usize>,
    pub follow: Option<usize>,
    /// The candidate count (+0x8ec).
    pub candidates: u32,
}

/// CP4 beta 0.55's stuck-test anchor (`Mtm2TruckState::stuck_anchor`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StuckAnchor {
    pub x: f64,
    pub z: f64,
    pub time: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Mtm2TruckState {
    pub pos: [f64; 3],
    /// The position before this step's move (collision rays start there, §14.14).
    pub prev_pos: [f64; 3],
    pub bvel: [f64; 3],
    /// theta, phi, psi.
    pub euler: [f64; 3],
    /// p, q, r.
    pub rates: [f64; 3],
    /// Body-to-world rotation, row-major.
    pub matrix: [f64; 9],
    /// The rotation at the start of this step (collision rays, §14.17).
    pub prev_matrix: [f64; 9],
    /// Forces and moments from the pair tests (body axes), applied and cleared next step (§14.17).
    pub ext_force: [f64; 3],
    pub ext_moment: [f64; 3],
    pub rpm: f64,
    pub controls: ControlState,
    /// Last coupled step, FR FL RR RL. Signed drive and tractive torque in lb-ft.
    pub shift_seconds: f64,
    /// Simulation transmission input speed in rad/s, independent of gear.
    pub turbine_spin: f64,
    pub wheel_torque: Option<[[f64; 2]; 4]>,
    pub tires: [TireState; 4],
    pub axles: [AxleState; 2],
    /// The 16 contact points in body feet (12 hull, 4 tire contacts) (+0x5a4).
    pub points: [f64; 48],
    /// The contact-point slots (+0x670) the push-out and the contact solver read: a copy of `points` made by the
    /// contact probe at the end of each step, which edge contacts then overwrite (§14.26.4, §14.26.6).
    pub contact_points: [f64; 48],
    /// Per point: stored depth along its normal, the normal (world), the water depth.
    pub depths: [f64; 16],
    pub normals: [f64; 48],
    pub water_depths: [f64; 16],
    /// Points touching the ground after the last post-step.
    pub contact_count: u32,
    /// Seconds left of a helicopter lift (positive), or the stuck count-down (negative).
    pub heli_timer: f64,
    /// The helicopter's carry rates (per second) and hover height above the ground (§10.3).
    pub carry: CarryRates,
    pub hover: f64,
    /// Impulse moment accumulated by collisions this step.
    pub impulse_moment: f64,
    /// This step's hull contact force magnitude, 0 without contact (crash-damage input).
    pub impact_force: f64,
    /// The speed (ft/s) the bump stops took off the truck in the last post-step, 25% of each bottomed wheel's
    /// (§14.11.5).
    pub bottoming: f64,
    /// Water was met fast enough to splash this step (§14.7.1).
    pub splash: bool,
    /// The autopilot's course state (§14.22, §14.23).
    pub ap: AutopilotState,
    /// Community Patch 4 beta 0.54 hotfix 2 (OpenMTM2 CP4_EXE_ANALYSIS.md 20.6): the physics frame the entry trackers
    /// count, one more at each contact probe (the TS's `collisionFrame`, absent until then).
    pub collision_frame: f64,
    /// Community Patch 4 beta 0.55's stuck test (recovery.rs `cpu_self_right`, OpenMTM2 CP4_EXE_ANALYSIS.md 24.3):
    /// where the truck was last anchored (x, z) and how long it has stayed within `ANCHOR_FT` of it; None until the
    /// test runs (the TS's `stuckAnchor`).
    pub stuck_anchor: Option<StuckAnchor>,
    /// The moving surface's velocity (world, ft/s) at each contact point (20.5), None until a keyframed box's contact
    /// first sets one (the TS's `contactVel`); see `set_contact_vel`.
    pub contact_vel: Option<[f64; 48]>,
    /// The same at each tire's support (the TS's `supportVel`); see `set_support_vel`.
    pub support_vel: Option<[f64; 12]>,
}

impl Mtm2TruckState {
    /// Hull or tire contact point `j` (0..16), body feet.
    pub fn point(&self, j: usize) -> [f64; 3] {
        [self.points[j * 3], self.points[j * 3 + 1], self.points[j * 3 + 2]]
    }
    pub(crate) fn set_point(&mut self, j: usize, v: &[f64; 3]) {
        self.points[j * 3..j * 3 + 3].copy_from_slice(v);
    }
    pub(crate) fn set_normal(&mut self, j: usize, v: &[f64; 3]) {
        self.normals[j * 3..j * 3 + 3].copy_from_slice(v);
    }
}

/// The difficulty gain for a difficulty (0 Rookie, 1 Intermediate, 2 Professional).
pub fn autopilot_gain(difficulty: i32) -> f64 {
    match difficulty {
        0 => 0.5,
        2 => 1.0,
        _ => 0.75,
    }
}

fn tire() -> TireState {
    TireState {
        compression: 0.0,
        extension_rate: 0.0,
        penetration: -9999.0,
        lever: 0.0,
        normal: [0.0, 1.0, 0.0],
        on_ground: false,
        spin: 0.0,
        angle: 0.0,
        pitch_g: 0.0,
        roll_g: 0.0,
        load: 0.0,
        grip: 0.0,
        mu: 0.0,
        surface: -1,
        lateral: 0.0,
        hub: [0.0; 3],
        contact: [0.0; 3],
        velocity: [0.0; 3],
        force: [0.0; 3],
        water_depth: 0.0,
        water_point: [0.0; 3],
        prop_height: 0.0,
        support_source: None,
        support_surface: false,
    }
}

/// A truck at `pos`, facing `heading` (psi, 0 = +z). With `params` the axles start at rest on their static anchors
/// and the contact points are the truck's hull and tire points. `gear`: gear::FIRST in the TS default.
pub fn create_truck_state(pos: &[f64; 3], heading: f64, gear: i32, params: Option<&Mtm2TruckParams>) -> Mtm2TruckState {
    let mut points = [0.0; 48];
    if let Some(p) = params {
        for (i, sp) in p.scrape_points.iter().take(12).enumerate() {
            points[i * 3..i * 3 + 3].copy_from_slice(sp);
        }
    }
    let travel = |t: usize| params.map_or(-4.0, |p| p.hubs[t][1]);
    let mut normals = [0.0; 48];
    for i in 0..16 {
        normals[i * 3 + 1] = 1.0;
    }
    let matrix = euler_matrix(0.0, 0.0, heading);
    Mtm2TruckState {
        pos: *pos,
        prev_pos: *pos,
        bvel: [0.0; 3],
        euler: [0.0, 0.0, heading],
        rates: [0.0; 3],
        matrix,
        prev_matrix: matrix,
        ext_force: [0.0; 3],
        ext_moment: [0.0; 3],
        rpm: ENGINE.idle_rpm,
        controls: create_control_state(gear),
        shift_seconds: 0.,
        turbine_spin: 0.,
        wheel_torque: None,
        tires: [tire(), tire(), tire(), tire()],
        axles: [AxleState { articulation: 0.0, travel: travel(0) }, AxleState { articulation: 0.0, travel: travel(2) }],
        points,
        contact_points: points,
        depths: [-9999.0; 16],
        normals,
        water_depths: [0.0; 16],
        contact_count: 0,
        heli_timer: 0.0,
        carry: CarryRates::default(),
        hover: 0.0,
        impulse_moment: 0.0,
        impact_force: 0.0,
        bottoming: 0.0,
        splash: false,
        ap: AutopilotState {
            segment: 0,
            integral: 0.0,
            gain: autopilot_gain(params.map_or(1, |p| p.difficulty)),
            segments_passed: 0,
            target: 0.0,
            progress: 0.0,
            eta: 0.0,
            cross_track: 0.0,
            correction: 0.0,
            decel: 0.0,
            accel: 0.0,
            side: 0.0,
            pass_target: None,
            follow: None,
            candidates: 0,
        },
        collision_frame: 0.0,
        stuck_anchor: None,
        contact_vel: None,
        support_vel: None,
    }
}

/// Community Patch 4 beta 0.54 hotfix 2 (OpenMTM2 CP4_EXE_ANALYSIS.md 20.5): the moving surface's velocity (world,
/// ft/s) at contact point `j` (0..15); None clears it. Set by a keyframed box's contacts, read by the contact solver,
/// the bottoming and the push; every other contact leaves none. The array is made by the first velocity and kept, as
/// the TS's.
pub fn set_contact_vel(s: &mut Mtm2TruckState, j: usize, v: Option<&[f64; 3]>) {
    if v.is_none() && s.contact_vel.is_none() {
        return;
    }
    let a = s.contact_vel.get_or_insert([0.0; 48]);
    a[j * 3..j * 3 + 3].copy_from_slice(v.unwrap_or(&[0.0; 3]));
}

/// The same at tire `i`'s support (0..3).
pub fn set_support_vel(s: &mut Mtm2TruckState, i: usize, v: Option<&[f64; 3]>) {
    if v.is_none() && s.support_vel.is_none() {
        return;
    }
    let a = s.support_vel.get_or_insert([0.0; 12]);
    a[i * 3..i * 3 + 3].copy_from_slice(v.unwrap_or(&[0.0; 3]));
}

/// `create_truck_state` in first gear.
pub fn create_truck_state_first(pos: &[f64; 3], heading: f64, params: Option<&Mtm2TruckParams>) -> Mtm2TruckState {
    create_truck_state(pos, heading, gear::FIRST, params)
}
