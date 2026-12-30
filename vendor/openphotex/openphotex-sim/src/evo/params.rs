//! Port of `src/sim/evo/params.ts`: a vehicle's parameters under the 4x4 Evolution model: MTM2's params (`base`, so
//! collisions, the post-step, recovery and the autopilot work unchanged) with the Evo figures beside it (`evo`).

use crate::evo::rules::EvoRules;
use crate::evo::spec::EvoVehicleSpec;
use crate::mtm2::constants::G;
use crate::mtm2::math::{max, min};
use crate::mtm2::truck::params::{Mtm2TruckParams, Triplet};
use serde::Deserialize;

/// The setup a session gives a vehicle (camelCase in its init).
#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EvoSetup {
    #[serde(default)]
    pub difficulty: Option<i32>,
    #[serde(default)]
    pub cpu: Option<bool>,
    #[serde(default)]
    pub auto_shift: Option<bool>,
    /// Tire tread 0..3 (shallow, medium, deep, studded).
    #[serde(default)]
    pub tread: Option<f64>,
    /// Parts modifiers (1 = stock).
    #[serde(default)]
    pub torque_modifier: Option<f64>,
    #[serde(default, rename = "tireCFModifier")]
    pub tire_cf_modifier: Option<f64>,
    #[serde(default)]
    pub brake_balance: Option<f64>,
}

/// The Evo figures beside MTM2's params (the TS `params.evo`).
#[derive(Debug, Clone, PartialEq)]
pub struct EvoParams {
    pub spec: EvoVehicleSpec,
    pub rules: EvoRules,
    /// 0..3, a whole number (NaN when the setup's tread was NaN, which reads a tread factor of 1).
    pub tread: f64,
    pub torque_modifier: f64,
    pub tire_cf_modifier: f64,
    pub brake_balance: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EvoTruckParams {
    pub base: Mtm2TruckParams,
    pub evo: EvoParams,
}

impl std::ops::Deref for EvoTruckParams {
    type Target = Mtm2TruckParams;
    fn deref(&self) -> &Mtm2TruckParams {
        &self.base
    }
}

/// The tires' radius and width, ft (the tire model's bounds).
#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EvoGeometry {
    #[serde(default)]
    pub tire_radius_ft: Option<f64>,
    #[serde(default)]
    pub tire_width_ft: Option<f64>,
}

pub fn create_evo_params(spec: &EvoVehicleSpec, rules: &EvoRules, geometry: &EvoGeometry, setup: &EvoSetup) -> EvoTruckParams {
    let hubs = spec.wheel_anchors;
    let axle_weight = (spec.axle_weight_lb[0] + spec.axle_weight_lb[1]) / 2.0;
    let body = spec.dry_weight_lb + spec.fuel_weight_lb;
    let weight_lb = body + 2.0 * axle_weight;
    let cg: Triplet = match spec.cg_offset {
        Some(cg) => cg,
        // The CG's height (setSprings, 0x5ecba0): the front right wheel's full-droop height, the rest sag, the
        // modifier and a quarter foot (EVO2_PHYSICS.md 2). Without a sag (setSprings not run) the earlier half foot
        // over the origin.
        None => [
            spec.cg_modifier[0],
            match spec.sag_ft {
                Some(sag) => hubs[0][1] + sag + spec.cg_modifier[1] + 0.25,
                None => 0.5 + spec.cg_modifier[1],
            },
            rules.default_cg_z + spec.cg_modifier[2],
        ],
    };
    let front_share = if hubs[0][2] != hubs[2][2] { (cg[2] - hubs[2][2]) / (hubs[0][2] - hubs[2][2]) } else { 0.5 };
    let positive = |v: Option<f64>, d: f64| match v {
        Some(v) if v > 0.0 => v,
        _ => d,
    };
    let tread = setup.tread.unwrap_or(1.0);
    EvoTruckParams {
        base: Mtm2TruckParams {
            independent:false,
            body_weight_lb: body,
            axle_weight_lb: axle_weight,
            weight_lb,
            mass_slug: weight_lb / G,
            inertia: spec.inertia,
            cg_offset: cg,
            tire_radius_ft: positive(geometry.tire_radius_ft, 1.5),
            tire_width_ft: positive(geometry.tire_width_ft, 1.0),
            hubs,
            draw_hubs: hubs,
            front_axle_z: hubs[0][2],
            rear_axle_z: hubs[2][2],
            scrape_points: spec.scrape_points.clone(),
            // The front axle's static sag under its share of the weight (informational).
            sag_ft: if spec.spring_rate[0] > 0.0 { (weight_lb * front_share * 0.5) / spec.spring_rate[0] } else { 0.0 },
            spring: spec.spring_rate,
            damper: spec.damping,
            transfer_ratio: 1.0,
            // `Math.min(2, tread)` in an integer field (a fraction truncates, NaN reads 0).
            tire_cut: min(2.0, tread) as i32,
            grip_k: spec.tire_cf[0],
            torque_gain: 1.0,
            cpu: setup.cpu.unwrap_or(false),
            auto_shift: setup.auto_shift.unwrap_or(true),
            difficulty: setup.difficulty.unwrap_or(1),
            bump_travel_ft: Some(spec.max_compr),
            articulation_limit: Some(spec.max_angle),
            spring_arm_ft: Some(spec.spring_arm_ft),
            aero_area: Some(spec.ref_area),
        },
        evo: EvoParams {
            spec: spec.clone(),
            rules: rules.clone(),
            tread: max(0.0, min(3.0, tread.trunc())),
            torque_modifier: setup.torque_modifier.unwrap_or(1.0),
            tire_cf_modifier: setup.tire_cf_modifier.unwrap_or(1.0),
            brake_balance: setup.brake_balance.unwrap_or(spec.brake_balance),
        },
    }
}
