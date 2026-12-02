//! Ports `src/cpr/garage.ts`: CART Precision Racing car setups (`.gar`, CART.EXE `Garage.cpp`, writer 0x4ab7f0;
//! OpenMTM2 docs/CPR_PHYSICS.md 14.1).
//!
//! Plain text, each label on its own line and its values comma-separated on the next. Four-value rows are one value
//! per corner, FL, FR, RL, RR; two-value rows front, rear. Units as the game keeps them: tire pressure psi, stagger
//! and ride height feet, spring and anti-roll rates lb/ft, damper settings in clicks, camber, toe and steering lock
//! radians, wing angles degrees, Gurney flaps inches, fuel gallons, gear ratios overall (the final drive multiplies
//! them).

use crate::js;
use crate::text::{decode_latin1, js_trim};

/// One pit stop. `CprPitStop`.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CprPitStop {
    pub lap_min: f64,
    pub lap_max: f64,
    pub fuel: f64,
    #[serde(rename = "type")]
    pub stop_type: f64,
}

/// `CprSetup`.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CprSetup {
    pub tire_compound: [f64; 4],
    pub tire_pressure: [f64; 4],
    pub tire_stagger: [f64; 2],
    pub brake_proportioning: f64,
    pub spring_rate: [f64; 4],
    pub damping_fast_bump: [f64; 4],
    pub damping_slow_bump: [f64; 4],
    pub damping_fast_rebound: [f64; 4],
    pub damping_slow_rebound: [f64; 4],
    pub camber: [f64; 4],
    pub installation_ratio: [f64; 4],
    pub third_spring_rate: [f64; 4],
    pub third_spring_free_play: [f64; 4],
    pub anti_roll_bar: [f64; 2],
    pub steering_lock: f64,
    pub toe_in: [f64; 2],
    pub wing_type: [f64; 2],
    pub wing_angle: [f64; 2],
    pub gurney_flap_size: [f64; 2],
    pub static_ride_height: [f64; 2],
    pub fuel_amount: f64,
    pub ballast_position: f64,
    pub gear_ratio: [f64; 6],
    pub final_drive_ratio: f64,
    /// 1 limited slip, 2 locked, 3 open (CPR_PHYSICS.md 5).
    pub differential_type: f64,
    pub pit_stops: Vec<CprPitStop>,
    pub mirror_angles: [f64; 2],
}

/// The stock setup. From the car's constructor (CART.EXE 0x4b2b00, which `CGarage::defaultSettings` 0x4abf20
/// copies): the gears 19.0, 12.4, 9.3, 7.6, 6.4, 5.5 and a final drive of 1, springs of 14,723 lb/ft front and 20,870
/// rear, wing type 3 at 12 and 15 degrees, three clicks on every damper, the limited slip differential, 35 gallons.
/// The rest is not traced and is the port's: a road course setup of the shape the game's own sample files have.
/// `CPR_DEFAULT_SETUP`.
pub fn cpr_default_setup() -> CprSetup {
    CprSetup {
        tire_compound: [0.0, 0.0, 0.0, 0.0],
        tire_pressure: [26.0, 26.0, 22.0, 22.0],
        tire_stagger: [0.0, 0.0],
        brake_proportioning: 0.6,
        spring_rate: [14723.37, 14723.37, 20870.38, 20870.38],
        damping_fast_bump: [3.0; 4],
        damping_slow_bump: [3.0; 4],
        damping_fast_rebound: [3.0; 4],
        damping_slow_rebound: [3.0; 4],
        camber: [-0.0524, -0.0524, -0.0349, -0.0349],
        installation_ratio: [0.75; 4],
        third_spring_rate: [0.0; 4],
        third_spring_free_play: [0.0; 4],
        anti_roll_bar: [4800.0, 0.0],
        steering_lock: 0.31416,
        toe_in: [0.0, 0.0],
        wing_type: [3.0, 3.0],
        wing_angle: [12.0, 15.0],
        gurney_flap_size: [0.25, 1.0],
        static_ride_height: [0.125, 0.208],
        fuel_amount: 35.0,
        ballast_position: 0.5,
        gear_ratio: [19.0, 12.4, 9.3, 7.6, 6.4, 5.5],
        final_drive_ratio: 1.0,
        differential_type: 1.0,
        pit_stops: Vec::new(),
        mirror_angles: [20.0, -20.0],
    }
}

/// The file's order of labels (0x4ab7f0).
const ORDER: [&str; 25] = [
    "tireCompound", "tirePressure", "tireStagger", "brakeProportioning", "springRate", "dampingFastBump",
    "dampingSlowBump", "dampingFastRebound", "dampingSlowRebound", "camber", "installationRatio", "thirdSpringRate",
    "thirdSpringFreePlay", "antiRollBar", "steeringLock", "toeIn", "wingType", "wingAngle", "gurneyFlapSize",
    "staticRideHeight", "fuelAmount", "ballastPosition", "gearRatio", "finalDriveRatio", "differentialType",
];
/// Rows the game writes as integers.
const INTEGERS: [&str; 7] = [
    "tireCompound", "dampingFastBump", "dampingSlowBump", "dampingFastRebound", "dampingSlowRebound", "wingType",
    "differentialType",
];
const PIT_LABEL: &str = "pitLapMin,pitLapMax,pitFuelAmount,pitStopType";
const MIRROR_LABEL: &str = "leftMirrorAngle,rightMirrorAngle";

/// A row of the setup by its label: a scalar or a fixed-length row.
enum Row<'a> {
    Scalar(&'a mut f64),
    Values(&'a mut [f64]),
}

fn row<'a>(s: &'a mut CprSetup, key: &str) -> Row<'a> {
    use Row::{Scalar, Values};
    match key {
        "tireCompound" => Values(&mut s.tire_compound),
        "tirePressure" => Values(&mut s.tire_pressure),
        "tireStagger" => Values(&mut s.tire_stagger),
        "brakeProportioning" => Scalar(&mut s.brake_proportioning),
        "springRate" => Values(&mut s.spring_rate),
        "dampingFastBump" => Values(&mut s.damping_fast_bump),
        "dampingSlowBump" => Values(&mut s.damping_slow_bump),
        "dampingFastRebound" => Values(&mut s.damping_fast_rebound),
        "dampingSlowRebound" => Values(&mut s.damping_slow_rebound),
        "camber" => Values(&mut s.camber),
        "installationRatio" => Values(&mut s.installation_ratio),
        "thirdSpringRate" => Values(&mut s.third_spring_rate),
        "thirdSpringFreePlay" => Values(&mut s.third_spring_free_play),
        "antiRollBar" => Values(&mut s.anti_roll_bar),
        "steeringLock" => Scalar(&mut s.steering_lock),
        "toeIn" => Values(&mut s.toe_in),
        "wingType" => Values(&mut s.wing_type),
        "wingAngle" => Values(&mut s.wing_angle),
        "gurneyFlapSize" => Values(&mut s.gurney_flap_size),
        "staticRideHeight" => Values(&mut s.static_ride_height),
        "fuelAmount" => Scalar(&mut s.fuel_amount),
        "ballastPosition" => Scalar(&mut s.ballast_position),
        "gearRatio" => Values(&mut s.gear_ratio),
        "finalDriveRatio" => Scalar(&mut s.final_drive_ratio),
        _ => Scalar(&mut s.differential_type),
    }
}

/// The finite numbers of a comma-separated line (empty fields skipped).
fn numbers(line: Option<&str>) -> Vec<f64> {
    line.unwrap_or("")
        .split(',')
        .map(js_trim)
        .filter(|v| !v.is_empty())
        .map(js::number)
        .filter(|v| v.is_finite())
        .collect()
}

/// Read a setup; whatever the file lacks keeps the stock value. `None` when nothing in it is a setup label.
/// `parseCprGarage` for bytes (windows-1252, as `TextDecoder("latin1")` reads them).
pub fn parse_cpr_garage(bytes: &[u8]) -> Option<CprSetup> {
    parse_cpr_garage_text(&decode_latin1(bytes))
}

/// `parseCprGarage` for text.
pub fn parse_cpr_garage_text(text: &str) -> Option<CprSetup> {
    let text = text.replace("\r\n", "\n");
    let lines: Vec<&str> = text.split(['\r', '\n']).map(js_trim).collect();
    let mut setup = cpr_default_setup();
    let mut found = 0;
    let mut i = 0;
    while i < lines.len() {
        let label = lines[i];
        if ORDER.contains(&label) {
            i += 1;
            let values = numbers(lines.get(i).copied());
            match row(&mut setup, label) {
                Row::Values(r) => {
                    for (slot, v) in r.iter_mut().zip(&values) {
                        *slot = *v;
                    }
                }
                Row::Scalar(s) => {
                    if let Some(v) = values.first() {
                        *s = *v;
                    }
                }
            }
            found += 1;
        } else if label == PIT_LABEL {
            i += 1;
            let v = numbers(lines.get(i).copied());
            let at = |k: usize| v.get(k).copied().unwrap_or(0.0);
            setup.pit_stops.push(CprPitStop { lap_min: at(0), lap_max: at(1), fuel: at(2), stop_type: at(3) });
        } else if label == MIRROR_LABEL {
            i += 1;
            let v = numbers(lines.get(i).copied());
            setup.mirror_angles = [v.first().copied().unwrap_or(20.0), v.get(1).copied().unwrap_or(-20.0)];
        }
        i += 1;
    }
    (found > 0).then_some(setup)
}

/// The file's text for a setup, CRLF lines as the game writes them. `writeCprGarage`.
pub fn write_cpr_garage(setup: &CprSetup) -> String {
    let mut setup = setup.clone();
    let mut out: Vec<String> = Vec::new();
    let f = |key: &str, v: f64| {
        if INTEGERS.contains(&key) { js::number_to_string(js::round(v)) } else { js::to_fixed(v, 6) }
    };
    for key in ORDER {
        out.push(key.to_string());
        out.push(match row(&mut setup, key) {
            Row::Values(r) => r.iter().map(|&v| f(key, v)).collect::<Vec<_>>().join(","),
            Row::Scalar(s) => f(key, *s),
        });
    }
    out.push("pitStopCount".into());
    out.push(setup.pit_stops.len().to_string());
    for stop in &setup.pit_stops {
        out.push(PIT_LABEL.into());
        out.push(format!(
            "{},{},{},{}",
            js::number_to_string(js::round(stop.lap_min)),
            js::number_to_string(js::round(stop.lap_max)),
            js::to_fixed(stop.fuel, 6),
            js::number_to_string(js::round(stop.stop_type)),
        ));
    }
    out.push(MIRROR_LABEL.into());
    out.push(setup.mirror_angles.iter().map(|&v| js::to_fixed(v, 6)).collect::<Vec<_>>().join(","));
    format!("{}\r\n", out.join("\r\n"))
}
