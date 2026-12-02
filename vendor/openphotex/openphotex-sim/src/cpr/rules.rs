//! Port of `src/sim/cpr/rules.ts`: CART Precision Racing's rules and tables (OpenMTM2 docs/CPR_PHYSICS.md): the
//! constants of the car model that every car shares, each with the address it was read from.

use crate::mtm2::constants::{Mtm2Rules, RulesId, MTM2_RULES};
use crate::mtm2::math::{js_sign, max, min};
use std::sync::LazyLock;

pub static CPR_RULES: LazyLock<Mtm2Rules> = LazyLock::new(|| Mtm2Rules { id: RulesId::Cpr, ..MTM2_RULES.clone() });

pub fn is_cpr_rules(id: Option<&str>) -> bool {
    id == Some("cpr")
}

/// The car as the constructor makes it (CART.EXE 0x4b2b00; CPR_PHYSICS.md 2.1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CprCar {
    /// Weight without fuel (+0x164c) and with 35 gallons (+0x1654), lb; fuel weighs 6.75 lb a gallon (+0x900 236.25
    /// lb).
    pub dry_weight_lb: f64,
    pub fuel_lb_per_gallon: f64,
    /// Roll, pitch, yaw inertia, slug ft² (+0x1660, +0x1664, +0x1668).
    pub inertia: [f64; 3],
    /// Drag reference area (+0x167c) and side area (+0x1678), ft².
    pub ref_area_ft2: f64,
    pub side_area_ft2: f64,
    /// Rev limit (+0x3dc, 0x466a6000) and upshift rpm (+0x7f0, 0x46629000).
    pub rev_limit: f64,
    pub upshift_rpm: f64,
}

pub const CPR_CAR: CprCar = CprCar {
    dry_weight_lb: 1675.0,
    fuel_lb_per_gallon: 6.75,
    inertia: [200.0, 400.0, 400.0],
    ref_area_ft2: 15.0,
    side_area_ft2: 150.0,
    rev_limit: 15000.0,
    upshift_rpm: 14500.0,
};

/// Air density at sea level, slug/ft³ (0x463810 with ambient temperature off).
pub const CPR_AIR_DENSITY: f64 = 0.002377;

/// Load sensitivity (0x5ec430 front, 0x5ec488 rear): mu every 100 lb from 0, held at the last entry; times 1.1875
/// (0x5b23d8).
pub const CPR_MU_FRONT: [f64; 14] =
    [2.3, 2.217, 2.13, 2.05, 1.97, 1.885, 1.8, 1.715, 1.63, 1.55, 1.47, 1.385, 1.3, 1.22];
pub const CPR_MU_REAR: [f64; 20] = [
    2.35, 2.3, 2.25, 2.2, 2.15, 2.1, 2.05, 2.0, 1.95, 1.9, 1.85, 1.8, 1.75, 1.7, 1.65, 1.6, 1.55, 1.5, 1.45, 1.4,
];
pub const CPR_MU_SCALE: f64 = 1.1875;

/// `table[i] + (table[i + 1] - table[i]) * (x - i)` at `x` (non-negative or NaN), held at the last entry; NaN for
/// NaN, as the TS's `table[NaN]` gives.
fn interpolate(table: &[f64], x: f64) -> f64 {
    let i = x.floor();
    if i >= (table.len() - 1) as f64 {
        return table[table.len() - 1];
    }
    if i.is_nan() {
        return f64::NAN;
    }
    let k = i as usize;
    table[k] + (table[k + 1] - table[k]) * (x - i)
}

/// The load-sensitive mu of a front (`front`) or rear tire under `load_lb`.
pub fn cpr_mu(load_lb: f64, front: bool) -> f64 {
    let table: &[f64] = if front { &CPR_MU_FRONT } else { &CPR_MU_REAR };
    let x = max(0.0, load_lb) / 100.0;
    let i = x.floor();
    if i >= (table.len() - 1) as f64 {
        return table[table.len() - 1] * CPR_MU_SCALE;
    }
    interpolate(table, x) * CPR_MU_SCALE
}

/// The force curve of the combined slip (0x475480, table 0x5ec4e0 in steps of 0.25 to 6, then 0x5ec548 in steps of
/// 10): 0 at no slip, 1 at 2.75, falling slowly past it.
const FORCE_CURVE: [f64; 12] = [0.0, 0.245, 0.465, 0.643, 0.774, 0.865, 0.924, 0.961, 0.983, 0.994, 0.999, 1.0];

pub fn cpr_force_factor(slip: f64) -> f64 {
    let s = slip.abs();
    let x = s / 0.25;
    if x < (FORCE_CURVE.len() - 1) as f64 {
        let i = x.floor();
        let k = i as usize;
        return FORCE_CURVE[k] + (FORCE_CURVE[k + 1] - FORCE_CURVE[k]) * (x - i);
    }
    // From 1.0 at 2.75 to 0.941 at 6, then on to 0.82 (held there).
    if s <= 6.0 {
        return 1.0 - (0.059 * (s - 2.75)) / 3.25;
    }
    max(0.82, 0.941 - (0.121 * (s - 6.0)) / 60.0)
}

/// Grip by compound and weather (tire +0x88, 0xa45244): [dry, rain] for compounds 0, 1 and the rain tire (4).
pub fn cpr_compound_grip(compound: f64, rain: bool) -> f64 {
    if compound == 4.0 {
        return if rain { 0.9 } else { 0.7 };
    }
    if compound == 1.0 {
        return if rain { 0.5 } else { 0.95 };
    }
    if rain { 0.6 } else { 1.0 }
}

/// Grip by surface (CPR_PHYSICS.md 6.2): Road 1.0, Curb 0.9, Grass 0.6, Dirt 0.7, Rocks 0.7. The port's ground
/// carries MTM2's types (a CPR track maps Road and Curb to 1, Grass to 6, Dirt to 2, Rocks to 12: worker/cpr-road.js),
/// so a curb reads as road. Another game's surfaces under CPR's car take the nearest of these (the port's rule).
pub fn cpr_surface_grip(mtm2_type: i32) -> f64 {
    match mtm2_type {
        1 | 3 | 4 => 1.0,
        6 | 7 => 0.6,
        2 | 8 | 9 | 10 => 0.7,
        12 => 0.7,
        13 => 0.2,
        14 | 11 => 0.4,
        _ => 0.8,
    }
}

/// Engine friction torque every 1,000 rpm from 0 to 15,000, lb-ft (0x5ec3f0).
pub const CPR_FRICTION: [f64; 16] =
    [8.0, 9.0, 10.0, 12.0, 16.0, 20.0, 28.0, 35.0, 42.0, 50.0, 62.0, 75.0, 87.4, 99.6, 112.8, 126.8];

/// Net torque at full throttle every 1,000 rpm, lb-ft: **the port's**. The game builds torque from a mixture table, a
/// boost table, the air density and the fuel flow (0x475580), whose composition is not traced; this curve gives a
/// 1998 CART engine's figure instead, about 850 hp at 14,000 rpm.
pub const CPR_TORQUE: [f64; 16] =
    [120.0, 140.0, 160.0, 180.0, 200.0, 220.0, 240.0, 258.0, 275.0, 290.0, 303.0, 313.0, 319.0, 322.0, 319.0, 300.0];

fn table_at(table: &[f64], rpm: f64, step: f64) -> f64 {
    interpolate(table, max(0.0, rpm) / step)
}

/// The engine's torque at the flywheel, lb-ft: the throttle's share of the curve less the friction (engine braking
/// shut).
pub fn cpr_engine_torque(rpm: f64, throttle: f64) -> f64 {
    let net = table_at(&CPR_TORQUE, rpm, 1000.0);
    let friction = table_at(&CPR_FRICTION, rpm, 1000.0);
    throttle * (net + friction) - friction
}

/// Dampers (CPR_PHYSICS.md 6.1): the force at damper speed `v` (ft/s) for a slow and a fast click.
pub fn cpr_damper_force(v: f64, slow: f64, fast: f64) -> f64 {
    let a = v.abs();
    let slow_line = 60.0 + 13.33 * slow + 175.0 * a;
    let fast_slope = 700.0 + (fast / 6.0) * ((60.0 + 13.33 * slow + 30.0) * 2.39981 - 700.0);
    js_sign(v) * min(slow_line, fast_slope * a)
}

/// The draft factor (0x470370): `gap` the time to the car ahead, s; `side` the lateral share.
pub fn cpr_draft(gap: f64, side: f64) -> f64 {
    let g = max(0.0, min(1.0, gap));
    let s = max(0.0, min(1.0, side));
    1.0 - 0.6 * (1.0 - g).powf(4.0) * (1.0 - s)
}
