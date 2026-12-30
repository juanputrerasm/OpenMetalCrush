//! Port of `src/sim/evo/spec.ts`: a vehicle's figures for the 4x4 Evolution model (OpenMTM2 docs/EVO2_PHYSICS.md
//! §2).
//!
//! An Evo vehicle brings them in its .TRK (`evo_spec_from_trk`). A vehicle of another game (an MTM truck, a CPR car)
//! has none, so `evo_spec_from_mtm2` expresses the monster truck that MTM2's model makes of it in Evo's terms: MTM2's
//! weight, inertia, CG, aero, engine curve, gears and transfer, springs and grip, unchanged, run through Evo's tires
//! and driveline. That is the port's rule, not either game's.
//!
//! Gear numbers are MTM2's in both games: 1 Park, 2 Reverse, 3 Neutral, 4 first. A .TRK's `xm.gear_ratio[i]` is gear
//! i + 1 (the constructor fills the table from gear 1, 0x5e9c80).

use crate::mtm2::constants::{DAMPER_FACTOR, DEFAULT_TRANSFER_SETTING, ENGINE, GEAR_RATIOS, TIRE_GRIP_K, TRUCK};
use crate::mtm2::math::{max, min};
use crate::mtm2::truck::params::{clamp_wheelbase, default_wheel_anchors, suspension_rates, transfer_ratio, Triplet};
use openphotex::evo::parts::EvoPart;
use openphotex::evo::trk::{EvoTrk, EvoTrkSpec};
use openphotex::text::js_trim;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// The figures; a session's init carries them as JSON (`trucks[].truck.evo`, camelCase).
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EvoVehicleSpec {
    /// 1 or 2 for an Evo vehicle, 0 for one translated from MTM2's model.
    pub game: u8,
    pub dry_weight_lb: f64,
    pub fuel_weight_lb: f64,
    /// Front, rear axle weight (the .TRK has none: the constructor's 500 each).
    pub axle_weight_lb: [f64; 2],
    /// Roll, pitch, yaw inertia, slug ft² (the .TRK's `ixx,iyy,izz`).
    pub inertia: Triplet,
    /// Side, top and front reference areas, ft².
    pub ref_area: Triplet,
    /// Drag coefficients facing x (CY), y (CL) and z (CD).
    pub cy: f64,
    pub cl: f64,
    pub cd: f64,
    /// Damping derivatives: roll, pitch, yaw.
    pub clp: f64,
    pub cmq: f64,
    /// The rest sag setSprings gave (feet), which places the CG over the wheels (`create_evo_params`); None before it
    /// ran.
    #[serde(default)]
    pub sag_ft: Option<f64>,
    pub cnr: f64,
    pub cg_modifier: Triplet,
    /// When set, the CG itself (translated vehicles keep MTM2's); otherwise the rules' default plus `cg_modifier`.
    #[serde(default)]
    pub cg_offset: Option<Triplet>,
    pub max_brake_pct: f64,
    /// 0..1, 0.5 when the garage leaves it (the constructor's; every stock .TRK says 0).
    pub brake_balance: f64,
    /// 0 two-wheel drive, 1 four-wheel drive, 2 four-wheel drive with an adaptive centre split.
    #[serde(default)]
    pub rated_hp: f64,
    #[serde(default)]
    pub missing_diff: [bool;2],
    #[serde(default)]
    pub missing_split: bool,
    #[serde(default)]
    pub independent_crossover: bool,
    #[serde(default)]
    pub correctable_2wd: bool,
    pub drive_type: f64,
    pub torque_pct: [f64; 2],
    pub axle_bias: [f64; 2],
    pub slip_diff_type: [f64; 2],
    /// Spring per wheel, lb/ft, and damper, lb s/ft (3.5 * sqrt(k) when the .TRK has none).
    pub spring_rate: [f64; 2],
    pub damping: [f64; 2],
    pub max_compr: [f64; 2],
    pub max_angle: [f64; 2],
    pub spring_arm_ft: f64,
    /// CF per tire: FR, FL, RR, RL.
    #[serde(rename = "tireCF")]
    pub tire_cf: [f64; 4],
    /// Ratio of gear g at index g - 1.
    pub gear_ratios: Vec<f64>,
    pub gear_inertia: Vec<f64>,
    pub max_gear: f64,
    pub final_drive: f64,
    pub axle_ratio: f64,
    pub xfr_low_ratio: f64,
    pub redline: f64,
    pub upshift_rpm: f64,
    pub dnshift_rpm: f64,
    /// Torque at 0, 500, 1000 ... rpm, lb ft.
    pub torque_table: Vec<f64>,
    /// The rear wheels steer (MTM2's monster trucks); Evo vehicles do not.
    pub rear_steer: bool,
    /// Wheel centres FR, FL, RR, RL and the 12 hull points, body feet.
    pub wheel_anchors: [Triplet; 4],
    pub scrape_points: Vec<Triplet>,
}

fn num(v: Option<&EvoTrkSpec>, d: f64) -> f64 {
    match v {
        Some(EvoTrkSpec::Number(n)) if n.is_finite() => *n,
        _ => d,
    }
}

fn list(v: Option<&EvoTrkSpec>) -> Vec<f64> {
    match v {
        Some(EvoTrkSpec::Numbers(a)) => a.iter().copied().filter(|x| x.is_finite()).collect(),
        _ => Vec::new(),
    }
}

fn triplet(v: Option<&EvoTrkSpec>, d: Triplet) -> Triplet {
    let a = list(v);
    if a.len() >= 3 { [a[0], a[1], a[2]] } else { d }
}

/// `x || d` for a number: 0 and NaN read `d`.
fn or(x: f64, d: f64) -> f64 {
    if x == 0.0 || x.is_nan() { d } else { x }
}

const WHEEL_KEYS: [&str; 4] = ["faxle.rtire", "faxle.ltire", "raxle.rtire", "raxle.ltire"];

/// The figures of an Evo 1 or Evo 2 .TRK (`parse_evo_trk`).
pub fn evo_spec_from_trk(trk: &EvoTrk) -> EvoVehicleSpec {
    let s = &trk.specs;
    let g = |k: &str| s.get(k);
    let anchors: Vec<Option<Triplet>> =
        WHEEL_KEYS.iter().map(|k| trk.wheel_anchors.get(&format!("{k}.static_bpos")).map(|a| [a.x, a.y, a.z])).collect();
    let spring_rate = [num(g("faxle.spring_rate"), 1000.0), num(g("raxle.spring_rate"), 1000.0)];
    let [clp, cmq, cnr] = triplet(g("clp,cmq,cnr"), [-0.2, -0.2, -0.4]);
    let gear_ratios = list(g("xm.gear_ratio[]"));
    EvoVehicleSpec {
        game: trk.game,
        dry_weight_lb: num(g("dry_weight"), 3000.0),
        fuel_weight_lb: num(g("fuel.weight"), 0.0),
        axle_weight_lb: [500.0, 500.0],
        inertia: triplet(g("ixx,iyy,izz"), [2500.0, 2500.0, 3750.0]),
        ref_area: triplet(g("refArea"), [125.0, 150.0, 75.0]),
        cy: num(g("CY"), 5.0),
        cl: num(g("CL"), 0.1),
        cd: num(g("CD"), 0.4),
        clp,
        cmq,
        sag_ft: None,
        cnr,
        cg_modifier: triplet(g("cgModifier"), [0.0, 0.0, 0.0]),
        cg_offset: None,
        max_brake_pct: num(g("max_brake_force_pct"), 1.0),
        brake_balance: 0.5,
        independent_crossover: trk.truck_name.starts_with("Lexus RX300 ") || trk.truck_name.starts_with("Toyota RAV4 "),
        correctable_2wd: matches!(trk.truck_name.as_str(),"Lexus RX300 2WD"|"Toyota RAV4 4-Door 2WD")
            && num(g("drive_type"),-1.)==0. && num(g("faxle.torque_pct"),-1.)==0. && num(g("raxle.torque_pct"),-1.)==1.,
        missing_diff: ["faxle.slipDiffType","raxle.slipDiffType"].map(|k|!num(g(k),f64::NAN).is_finite()),
        missing_split: ["faxle.torque_pct","raxle.torque_pct"].iter().all(|k|!num(g(k),f64::NAN).is_finite()),
        rated_hp: num(g("eng.maxHP"), 0.),
        drive_type: num(g("drive_type"), 1.0),
        torque_pct: [num(g("faxle.torque_pct"), 0.5), num(g("raxle.torque_pct"), 0.5)],
        axle_bias: [num(g("faxle.axleBias"), 1.0), num(g("raxle.axleBias"), 1.0)],
        slip_diff_type: [num(g("faxle.slipDiffType"), 0.0), num(g("raxle.slipDiffType"), 0.0)],
        spring_rate,
        damping: [spring_rate[0].sqrt() * DAMPER_FACTOR, spring_rate[1].sqrt() * DAMPER_FACTOR],
        max_compr: [num(g("faxle.maxcompr"), 2.0), num(g("raxle.maxcompr"), 2.0)],
        max_angle: [num(g("faxle.maxangle"), 0.5), num(g("raxle.maxangle"), 0.5)],
        spring_arm_ft: or(num(g("faxle.rtire.spring_arm"), 5.0).abs(), 5.0),
        tire_cf: WHEEL_KEYS.map(|k| num(g(&format!("{k}.CF")), 1.75)),
        gear_inertia: list(g("xm.gearInertia[]")),
        max_gear: num(g("xm.maxGear"), gear_ratios.len() as f64),
        gear_ratios,
        final_drive: num(g("xm.final_drive"), 3.73),
        axle_ratio: or(num(g("xm.axle_ratio"), 1.0), 1.0),
        xfr_low_ratio: or(num(g("xm.xfrLowRatio"), 1.0), 1.0),
        redline: num(g("eng.redline"), 5600.0),
        upshift_rpm: num(g("eng.upshift_rpm"), 4500.0),
        dnshift_rpm: num(g("eng.dnshift_rpm"), 2000.0),
        torque_table: list(g("eng.torqueTable[]")),
        rear_steer: false,
        wheel_anchors: match anchors[..] {
            [Some(a), Some(b), Some(c), Some(d)] => [a, b, c, d],
            _ => default_wheel_anchors(),
        },
        scrape_points: trk.scrape_points.iter().map(|p| [p.x, p.y, p.z]).collect(),
    }
}

/// The garage's settings for an Evo vehicle (OpenMTM2 EVO2_PHYSICS.md 2.2), each 0..1 as the game's sliders give them
/// (its "Default Settings" are 0.5 each); None leaves the vehicle's own figure. A session's init carries them as
/// `trucks[].setup.evo` (whose `tread` this ignores: `EvoSetup` takes it).
#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EvoGarage {
    /// Suspension, soft 0 to hard 1: the springs from the sag (`0x5ecba0`).
    #[serde(default)]
    pub springs: Option<f64>,
    /// Axle ratio: the final drive times `(1 - s) * 1.5 + 0.25` (`0x5eca90`), 0.5 the vehicle's own.
    #[serde(default)]
    pub axle_ratio: Option<f64>,
    /// Brake balance, front 0 to rear 1 (`0x5ecf90`).
    #[serde(default)]
    pub brake_balance: Option<f64>,
    /// Torque split, the rear axle's share (`0x5ed020`).
    #[serde(default)]
    pub torque_split: Option<f64>,
    /// Handling balance: the front tires' CF times `1 + 0.75 s` (`0x5ecdd0`).
    #[serde(default)]
    pub handling: Option<f64>,
}

fn unit(v: Option<f64>) -> Option<f64> {
    match v {
        Some(x) if x.is_finite() => Some(max(0.0, min(1.0, x))),
        _ => None,
    }
}

/// What `evo_springs` gives.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EvoSprings {
    pub spring_rate: [f64; 2],
    pub damping: [f64; 2],
    pub sag_ft: f64,
}

/// The springs `CVehicle::setSprings` (`0x5ecba0`) gives for setting `s`: per axle rate and damping (EVO2_PHYSICS.md
/// 2).
pub fn evo_springs(spec: &EvoVehicleSpec, s: f64, default_cg_z: f64) -> EvoSprings {
    // The slider's soft-to-hard is turned round first (p = 1 - s): a harder setting sags less (EVO2_PHYSICS.md 2).
    let p = 1.0 - s;
    let sag = min(spec.max_compr[0], spec.max_compr[1]) * (0.5 - 0.4 * (0.5 - p));
    let sprung = spec.dry_weight_lb + spec.axle_weight_lb[0] + spec.axle_weight_lb[1];
    let (z_front, z_rear) = (spec.wheel_anchors[0][2], spec.wheel_anchors[2][2]);
    let z_cg = match spec.cg_offset {
        Some(cg) => cg[2],
        None => default_cg_z + spec.cg_modifier[2],
    };
    let base = z_front - z_rear;
    if !(sag > 0.0) || !(base.abs() > 1e-6) {
        return EvoSprings { spring_rate: spec.spring_rate, damping: spec.damping, sag_ft: spec.sag_ft.unwrap_or(0.0) };
    }
    let front = (sprung * (z_cg - z_rear)) / base * 0.5 / sag;
    let rear = (sprung * (z_front - z_cg)) / base * 0.5 / sag;
    let spring_rate = [max(1.0, front), max(1.0, rear)];
    EvoSprings {
        spring_rate,
        damping: [DAMPER_FACTOR * spring_rate[0].sqrt(), DAMPER_FACTOR * spring_rate[1].sqrt()],
        sag_ft: sag,
    }
}

/// A vehicle's figures with the garage's settings applied, as the game's setters change them (EVO2_PHYSICS.md 2.2).
pub fn apply_evo_garage(spec: &EvoVehicleSpec, garage: Option<&EvoGarage>, default_cg_z: f64) -> EvoVehicleSpec {
    let mut out = spec.clone();
    // setSprings runs for every vehicle at the start (0x508cd0), the computer's too, at the default 0.5 unless the
    // garage says otherwise: the .TRK's spring_rate is always replaced, and the rest sits at half the travel.
    let springs = evo_springs(spec, unit(garage.and_then(|g| g.springs)).unwrap_or(0.5), default_cg_z);
    out.spring_rate = springs.spring_rate;
    out.damping = springs.damping;
    out.sag_ft = Some(springs.sag_ft);
    let Some(garage) = garage else { return out };
    if let Some(axle) = unit(garage.axle_ratio) {
        out.final_drive = spec.final_drive * ((1.0 - axle) * 1.5 + 0.25);
    }
    if let Some(brakes) = unit(garage.brake_balance) {
        out.brake_balance = brakes;
    }
    if let Some(split) = unit(garage.torque_split) {
        out.torque_pct = [1.0 - split, split];
    }
    if let Some(handling) = unit(garage.handling) {
        out.tire_cf[0] *= 1.0 + 0.75 * handling;
        out.tire_cf[1] *= 1.0 + 0.75 * handling;
    }
    out
}

/// Lift kits by code, inches (§2.1).
fn lift_in(code: &str) -> Option<f64> {
    Some(match code {
        "DropKit" => -4.0,
        "2LiftKit" => 2.0,
        "4LiftKit" => 4.0,
        "6LiftKit" => 6.0,
        "8LiftKit" => 8.0,
        "10LiftKit" => 10.0,
        "12LiftKit" => 12.0,
        "14LiftKit" => 14.0,
        _ => return None,
    })
}

/// Race springs by code: the suspension travel, inches.
fn springs_in(code: &str) -> Option<f64> {
    Some(match code {
        "12RaceSprings" => 12.0,
        "18RaceSprings" => 18.0,
        "24RaceSprings" => 24.0,
        "30RaceSprings" => 30.0,
        "36RaceSprings" => 36.0,
        _ => return None,
    })
}

/// Tires by code: the tire models' base name (`<base>16l.smf`...).
fn tire_model(code: &str) -> Option<&'static str> {
    Some(match code {
        "31Tire" | "31RaceTire" | "SS31Tire" => "31x10_",
        "33Tire" | "33RaceTire" | "SS33Tire" => "33x12_",
        "35Tire" | "35RaceTire" | "SS35Tire" => "35x12_",
        "37Tire" | "37RaceTire" | "SS37Tire" => "37x12_",
        "38Tire" | "SS38Tire" => "38x15_",
        "44Tire" => "44x15_",
        _ => return None,
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct EvoPartsResult {
    pub spec: EvoVehicleSpec,
    /// How far the wheels' anchors were lowered (the body raised), feet: 0 without a lift or drop kit.
    pub lift_ft: f64,
    /// The tire models' base name a tire part asks for, or None.
    pub tire_model_base: Option<String>,
}

/// A vehicle's figures with parts fitted, as `0x5eaa40` fits them (§2.1): `codes` are the part codes (a .TRK's
/// `stock_parts`), `parts` the parts list (`parse_evo_parts`). Codes not in the list are left out.
pub fn apply_evo_parts(spec: &EvoVehicleSpec, codes: &[impl AsRef<str>], parts: &[EvoPart]) -> EvoPartsResult {
    // A later part of the same code replaces an earlier one, as the TS's Map does.
    let by_code: HashMap<String, &EvoPart> = parts.iter().map(|p| (p.code.to_lowercase(), p)).collect();
    let fitted: Vec<&EvoPart> =
        codes.iter().filter_map(|c| by_code.get(&js_trim(c.as_ref()).to_lowercase()).copied()).collect();
    if fitted.is_empty() {
        return EvoPartsResult { spec: spec.clone(), lift_ft: 0.0, tire_model_base: None };
    }
    let clamp = |v: f64, lo: f64, hi: f64| max(lo, min(hi, v));
    let (mut aero, mut brake, mut torque, mut share, mut pounds) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for p in &fitted {
        aero += p.aero_mod;
        brake += p.brake_mod;
        torque += p.torque_mod;
        if p.weight_mod < -1.0 || p.weight_mod > 1.0 {
            pounds += p.weight_mod;
        } else {
            share += p.weight_mod;
        }
    }
    aero = clamp(aero, -1.0, 1.0);
    brake = clamp(brake, -1.0, 1.0);
    torque = clamp(torque, -1.0, 2.0);
    share = clamp(share, -1.0, 1.0);
    let (mut lift, mut springs, mut tire_model_base) = (0.0, 0.0, None);
    // Later parts of a kind replace earlier ones, as the game's chain of tests does. The kinds are looked up by the
    // code as the parts list spells it (the fitting itself ignores case).
    for p in &fitted {
        if let Some(v) = lift_in(&p.code) {
            lift = v;
        }
        if let Some(v) = springs_in(&p.code) {
            springs = v;
        }
        if let Some(v) = tire_model(&p.code) {
            tire_model_base = Some(v.to_string());
        }
    }
    let lift_ft = lift / 12.0;
    let mut out = spec.clone();
    out.cd = spec.cd * (1.0 + aero);
    out.max_brake_pct = spec.max_brake_pct * (1.0 + brake);
    out.torque_table = spec.torque_table.iter().map(|t| t * (1.0 + torque)).collect();
    out.dry_weight_lb =
        spec.dry_weight_lb + (spec.dry_weight_lb + spec.axle_weight_lb[0] + spec.axle_weight_lb[1]) * share + pounds;
    if springs > 0.0 {
        out.max_compr = [springs / 12.0, springs / 12.0];
    }
    if lift_ft != 0.0 {
        out.wheel_anchors = spec.wheel_anchors.map(|[x, y, z]| [x, y - lift_ft, z]);
    }
    EvoPartsResult { spec: out, lift_ft, tire_model_base }
}

/// What `evo_spec_from_mtm2` takes: an MTM truck's TRK geometry and Garage settings.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mtm2SpecInput {
    #[serde(default)]
    pub wheel_anchors: Option<Vec<Triplet>>,
    #[serde(default)]
    pub scrape_points: Option<Vec<Triplet>>,
    /// The Garage's suspension (0 soft, 1 medium, 2 hard), transfer slider and the difficulty.
    #[serde(default)]
    pub suspension: Option<i32>,
    #[serde(default)]
    pub transfer_setting: Option<f64>,
    #[serde(default)]
    pub difficulty: Option<i32>,
    /// The grip factor K the MTM2 model would give this truck (1.75, or 2.0 for a Sonic professional).
    #[serde(default)]
    pub grip_k: Option<f64>,
}

/// MTM2's monster truck, as the Evo model's figures (the port's rule for a non-Evo vehicle).
pub fn evo_spec_from_mtm2(input: &Mtm2SpecInput) -> EvoVehicleSpec {
    let given = match &input.wheel_anchors {
        Some(a) if a.len() == 4 => [a[0], a[1], a[2], a[3]],
        _ => default_wheel_anchors(),
    };
    let anchors = clamp_wheelbase(&given);
    let weight = TRUCK.body_weight_lb + 2.0 * TRUCK.axle_weight_lb;
    let rates = suspension_rates(anchors[0][2], anchors[2][2], weight, input.suspension.unwrap_or(0));
    // MTM2's curve, sampled every 500 rpm to its limit (MONSTER_EXE_ANALYSIS.md 8.4).
    let mut torque_table = Vec::new();
    let mut rpm = 0.0;
    while rpm <= ENGINE.max_rpm {
        torque_table.push(ENGINE.torque_scale * ((ENGINE.a * rpm + ENGINE.b) * rpm + ENGINE.c));
        rpm += 500.0;
    }
    let k = input.grip_k.unwrap_or(TIRE_GRIP_K);
    EvoVehicleSpec {
        game: 0,
        dry_weight_lb: TRUCK.body_weight_lb,
        fuel_weight_lb: 0.0,
        axle_weight_lb: [TRUCK.axle_weight_lb, TRUCK.axle_weight_lb],
        inertia: TRUCK.inertia,
        ref_area: TRUCK.aero_area,
        cy: TRUCK.aero_cd[0],
        cl: TRUCK.aero_cd[1],
        cd: TRUCK.aero_cd[2],
        // MTM2's aero damping (§14.7) is Evo's with these derivatives.
        clp: -0.2,
        cmq: -0.2,
        sag_ft: None,
        cnr: -0.4,
        cg_modifier: [0.0, 0.0, 0.0],
        cg_offset: Some(TRUCK.cg_offset),
        max_brake_pct: 1.0,
        brake_balance: 0.5,
        independent_crossover:false, correctable_2wd:false, missing_diff:[false;2], missing_split:false, rated_hp: 0.,
        drive_type: 1.0,
        torque_pct: [TRUCK.torque_split_front, TRUCK.torque_split_rear],
        axle_bias: [1.0, 1.0],
        // MTM2 halves each axle's share between its tires: an open differential.
        slip_diff_type: [0.0, 0.0],
        spring_rate: rates.spring,
        damping: rates.damper,
        max_compr: [TRUCK.bump_travel_ft, TRUCK.bump_travel_ft],
        max_angle: [TRUCK.articulation_limit, TRUCK.articulation_limit],
        spring_arm_ft: 5.0,
        tire_cf: [k, k, k, k],
        gear_ratios: GEAR_RATIOS[1..].to_vec(),
        gear_inertia: vec![0.0; GEAR_RATIOS.len() - 1],
        max_gear: (GEAR_RATIOS.len() - 1) as f64,
        final_drive: transfer_ratio(input.transfer_setting.unwrap_or(DEFAULT_TRANSFER_SETTING), input.difficulty.unwrap_or(1)),
        axle_ratio: 1.0,
        xfr_low_ratio: 1.0,
        redline: ENGINE.max_rpm,
        upshift_rpm: ENGINE.upshift_rpm,
        dnshift_rpm: ENGINE.downshift_rpm,
        torque_table,
        rear_steer: true,
        wheel_anchors: anchors,
        scrape_points: input.scrape_points.clone().unwrap_or_default(),
    }
}
