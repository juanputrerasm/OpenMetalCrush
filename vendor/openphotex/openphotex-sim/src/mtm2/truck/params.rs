//! Port of `src/sim/mtm2/truck/params.ts`: a truck's physical parameters (MTM2_PHYSICS.md §3;
//! MONSTER_EXE_ANALYSIS.md §8.4, §8.5).
//!
//! Every MTM2 truck has the same mass, inertia, engine and gearing; the TRK supplies only the four wheel anchors and
//! the scrape points. The Garage settings pick the springs, the transfer ratio and the tire cut; the difficulty, the
//! driver and the track adjust grip and torque.

use crate::mtm2::constants::{
    difficulty, DAMPER_FACTOR, DEFAULT_TRANSFER_SETTING, INV_G, SPRING_SHARE, SUSPENSION_SAG_FT, TIRE_GRIP_K,
    TIRE_GRIP_K_SONIC_PRO, TRANSFER_DIFFICULTY, TRANSFER_TABLE, TRUCK,
};
use crate::mtm2::math::{max, min};
use serde::Deserialize;

pub type Triplet = [f64; 3];

/// Tire order everywhere in the simulation: front right, front left, rear right, rear left.
pub const TIRE_FR: usize = 0;
pub const TIRE_FL: usize = 1;
pub const TIRE_RR: usize = 2;
pub const TIRE_RL: usize = 3;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mtm2TruckGeometry {
    /// Wheel centres in body feet, FR, FL, RR, RL (the TRK `static_bpos` values).
    #[serde(default)]
    pub wheel_anchors: Option<Vec<Triplet>>,
    /// The 12 hull points in body feet (the TRK scrape points).
    #[serde(default)]
    pub scrape_points: Option<Vec<Triplet>>,
    /// The tires' radius and width in feet, for a vehicle of another game (a CPR car, a 4x4 Evolution truck) driven
    /// by this model. Every MTM truck has the game's fixed 3 ft by 4 ft, the default.
    #[serde(default)]
    pub tire_radius_ft: Option<f64>,
    #[serde(default)]
    pub tire_width_ft: Option<f64>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mtm2TruckSetup {
    /// Garage transfer slider, 0..2000 (600..2000 in the Garage).
    #[serde(default)]
    pub transfer_setting: Option<f64>,
    /// 0 soft, 1 medium, 2 hard.
    #[serde(default)]
    pub suspension: Option<i32>,
    /// 0 shallow, 1 medium, 2 deep.
    #[serde(default)]
    pub tire_cut: Option<i32>,
    #[serde(default)]
    pub difficulty: Option<i32>,
    /// A CPU truck (or a player on autopilot is still a player).
    #[serde(default)]
    pub cpu: Option<bool>,
    #[serde(default)]
    pub auto_shift: Option<bool>,
    /// The SIT names a `Sonic` track: CPU trucks on Professional get more grip and torque.
    #[serde(default)]
    pub sonic_track: Option<bool>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Mtm2TruckParams {
    pub independent:bool,
    pub body_weight_lb: f64,
    pub axle_weight_lb: f64,
    /// Body + both axles.
    pub weight_lb: f64,
    pub mass_slug: f64,
    /// Roll (about z), pitch (about x), yaw (about y), slug ft².
    pub inertia: Triplet,
    pub cg_offset: Triplet,
    pub tire_radius_ft: f64,
    pub tire_width_ft: f64,
    /// Wheel centres used by the simulation, after the wheelbase clamp. FR, FL, RR, RL.
    pub hubs: [Triplet; 4],
    /// Wheel centres as the TRK gives them, for drawing.
    pub draw_hubs: [Triplet; 4],
    pub front_axle_z: f64,
    pub rear_axle_z: f64,
    pub scrape_points: Vec<Triplet>,
    /// Static sag, ft.
    pub sag_ft: f64,
    /// Spring rate per wheel, lb/ft: front, rear.
    pub spring: [f64; 2],
    /// Damper per wheel, lb s/ft: front, rear.
    pub damper: [f64; 2],
    pub transfer_ratio: f64,
    pub tire_cut: i32,
    /// Tire grip factor K.
    pub grip_k: f64,
    /// Engine torque multiplier.
    pub torque_gain: f64,
    pub cpu: bool,
    pub auto_shift: bool,
    pub difficulty: i32,
    /// Another vehicle model's own suspension and body (4x4 Evolution): per axle (front, rear) the bump travel and
    /// the articulation limit, the spring arm of each tire and the aero areas facing x, y, z. MTM2's constants apply
    /// when absent.
    pub bump_travel_ft: Option<[f64; 2]>,
    pub articulation_limit: Option<[f64; 2]>,
    pub spring_arm_ft: Option<f64>,
    pub aero_area: Option<Triplet>,
}

/// `Math.fround`.
fn f32r(x: f64) -> f64 {
    x as f32 as f64
}

/// Wheel anchors used when a TRK gives none.
pub fn default_wheel_anchors() -> [Triplet; 4] {
    let (x, y, zf, zr) = (TRUCK.hub_half_track_x, TRUCK.hub_y, TRUCK.front_axle_z, TRUCK.rear_axle_z);
    [[x, y, zf], [-x, y, zf], [x, y, zr], [-x, y, zr]]
}

/// The game's wheelbase clamp, per side: when |front z| + |rear z| exceeds 11.6 ft, both move in by half the excess,
/// and neither may cross z = 0. Returns new anchors.
pub fn clamp_wheelbase(anchors: &[Triplet; 4]) -> [Triplet; 4] {
    let mut hubs = *anchors;
    for (front, rear) in [(TIRE_FR, TIRE_RR), (TIRE_FL, TIRE_RL)] {
        let (mut zf, mut zr) = (hubs[front][2], hubs[rear][2]);
        let excess = f32r(zf.abs() + zr.abs() - TRUCK.max_wheelbase_ft);
        if excess > 0.0 {
            let half = f32r(excess * 0.5);
            zf = f32r(zf - half);
            zr = f32r(zr + half);
            if zf < 0.0 {
                zf = 0.0;
            }
            if zr > 0.0 {
                zr = 0.0;
            }
            hubs[front][2] = zf;
            hubs[rear][2] = zr;
        }
    }
    hubs
}

/// Springs and dampers for a static sag (Garage suspension).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SuspensionRates {
    pub sag: f64,
    pub spring: [f64; 2],
    pub damper: [f64; 2],
}

pub fn suspension_rates(front_z: f64, rear_z: f64, weight_lb: f64, suspension: i32) -> SuspensionRates {
    let sag = match suspension {
        1 => SUSPENSION_SAG_FT[1],
        2 => SUSPENSION_SAG_FT[2],
        _ => SUSPENSION_SAG_FT[0],
    };
    let base = front_z - rear_z;
    let spring = [(-(rear_z / base) * weight_lb * SPRING_SHARE) / sag, ((front_z / base) * weight_lb * SPRING_SHARE) / sag];
    let damper = [spring[0].sqrt() * DAMPER_FACTOR, spring[1].sqrt() * DAMPER_FACTOR];
    SuspensionRates { sag, spring, damper }
}

/// The transfer ratio for a Garage setting and a difficulty.
pub fn transfer_ratio(setting: f64, difficulty: i32) -> f64 {
    let s = max(0.0, min(2000.0, setting.trunc()));
    let ratio = TRANSFER_TABLE.get((s / 100.0).trunc() as usize).copied().unwrap_or(f64::NAN);
    if difficulty == self::difficulty::ROOKIE {
        return ratio * TRANSFER_DIFFICULTY[0];
    }
    if difficulty == self::difficulty::PROFESSIONAL {
        return ratio * TRANSFER_DIFFICULTY[2];
    }
    ratio
}

pub fn create_truck_params(geometry: &Mtm2TruckGeometry, setup: &Mtm2TruckSetup) -> Mtm2TruckParams {
    let difficulty = setup.difficulty.unwrap_or(difficulty::INTERMEDIATE);
    let cpu = setup.cpu.unwrap_or(false);
    let auto_shift = setup.auto_shift.unwrap_or(true);
    let anchors: [Triplet; 4] = match &geometry.wheel_anchors {
        Some(a) if a.len() == 4 => [a[0], a[1], a[2], a[3]],
        _ => default_wheel_anchors(),
    };
    let hubs = clamp_wheelbase(&anchors);
    let (front_axle_z, rear_axle_z) = (hubs[TIRE_FR][2], hubs[TIRE_RR][2]);
    let weight_lb = TRUCK.axle_weight_lb + TRUCK.body_weight_lb + TRUCK.axle_weight_lb;
    let SuspensionRates { sag, spring, damper } =
        suspension_rates(front_axle_z, rear_axle_z, weight_lb, setup.suspension.unwrap_or(0));
    let pro_sonic_cpu = cpu && difficulty == difficulty::PROFESSIONAL && setup.sonic_track.unwrap_or(false);
    let positive = |v: Option<f64>, d: f64| match v {
        Some(v) if v > 0.0 => v,
        _ => d,
    };
    Mtm2TruckParams {
        independent:false,
        body_weight_lb: TRUCK.body_weight_lb,
        axle_weight_lb: TRUCK.axle_weight_lb,
        weight_lb,
        mass_slug: weight_lb * INV_G,
        inertia: TRUCK.inertia,
        cg_offset: TRUCK.cg_offset,
        tire_radius_ft: positive(geometry.tire_radius_ft, TRUCK.tire_radius_ft),
        tire_width_ft: positive(geometry.tire_width_ft, TRUCK.tire_width_ft),
        hubs,
        draw_hubs: anchors,
        front_axle_z,
        rear_axle_z,
        scrape_points: geometry.scrape_points.clone().unwrap_or_default(),
        sag_ft: sag,
        spring,
        damper,
        transfer_ratio: transfer_ratio(setup.transfer_setting.unwrap_or(DEFAULT_TRANSFER_SETTING), difficulty),
        tire_cut: setup.tire_cut.unwrap_or(0).clamp(0, 2),
        grip_k: if pro_sonic_cpu { TIRE_GRIP_K_SONIC_PRO } else { TIRE_GRIP_K },
        torque_gain: if pro_sonic_cpu {
            1.1
        } else if !cpu && auto_shift {
            0.9
        } else {
            1.0
        },
        cpu,
        auto_shift,
        difficulty,
        bump_travel_ft: None,
        articulation_limit: None,
        spring_arm_ft: None,
        aero_area: None,
    }
}

/// A tire size a vehicle of another game brings (the session's init `trucks[].truck.tire`).
#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TireSizeInput {
    #[serde(default)]
    pub radius_ft: Option<f64>,
    #[serde(default)]
    pub width_ft: Option<f64>,
}

/// A truck's figures as the session's init carries them (`trucks[].truck`): the TRK anchors and scrape points, a
/// foreign vehicle's tire size, and a CPR car's rest hubs (which the host turns into anchors for MTM2's sag). The
/// other members (`evo`, `cpr`) belong to other vehicle models.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TruckSpecInput {
    #[serde(default)]
    pub anchors: Option<Vec<Triplet>>,
    #[serde(default)]
    pub scrape_points: Option<Vec<Triplet>>,
    #[serde(default)]
    pub tire: Option<TireSizeInput>,
    #[serde(default)]
    pub rest_hubs: Option<Vec<Triplet>>,
}

impl TruckSpecInput {
    /// The geometry `create_truck_params` takes (the TS session's `figures`).
    pub fn geometry(&self) -> Mtm2TruckGeometry {
        Mtm2TruckGeometry {
            wheel_anchors: self.anchors.clone(),
            scrape_points: self.scrape_points.clone(),
            tire_radius_ft: self.tire.and_then(|t| t.radius_ft),
            tire_width_ft: self.tire.and_then(|t| t.width_ft),
        }
    }
}
