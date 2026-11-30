//! The Garage's settings for a CART Precision Racing car, ported from OpenMTM2 `src/game/cpr-garage.js`
//! (docs/CPR_PHYSICS.md 14.1): the parts of the game's setup (`.gar`) that the CPR physics model uses, each as a slider
//! or a choice over the setup's own fields and units. A setting for a front or a rear pair writes both corners.
//!
//! The setup is OpenPhotex's `CprSetup`; the player's profile keeps it as the JSON OpenMTM2 stores (`Garage::cpr`).

use openphotex::cpr::garage::{cpr_default_setup, parse_cpr_garage, write_cpr_garage, CprSetup};
use openphotex_sim::cpr::CprSetupInput;
use serde_json::Value;

const DEG: f64 = std::f64::consts::PI / 180.0;

/// A slider, in the setup's own units (`CPR_GARAGE_SLIDERS`).
pub struct CprSlider {
    pub id: &'static str,
    pub label: &'static str,
    pub group: &'static str,
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub show: fn(f64) -> String,
    pub get: fn(&CprSetup) -> f64,
    pub set: fn(&mut CprSetup, f64),
}

fn deg1(v: f64) -> String {
    format!("{:.1}°", v)
}
fn rad1(v: f64) -> String {
    format!("{:.1}°", v / DEG)
}
fn rad2(v: f64) -> String {
    format!("{:.2}°", v / DEG)
}
fn inches(v: f64) -> String {
    format!("{v:.2} in")
}
fn lb_in(v: f64) -> String {
    format!("{} lb/in", (v / 12.0).round())
}
fn clicks(v: f64) -> String {
    v.round().to_string()
}

/// All four damper settings of an axle's corners `a` and `b` together.
fn set_dampers(s: &mut CprSetup, a: usize, b: usize, v: f64) {
    for k in [&mut s.damping_fast_bump, &mut s.damping_slow_bump, &mut s.damping_fast_rebound, &mut s.damping_slow_rebound] {
        k[a] = v;
        k[b] = v;
    }
}

/// The sliders, in the order the Garage lists them.
pub const CPR_GARAGE_SLIDERS: [CprSlider; 14] = [
    CprSlider { id: "frontWing", label: "Front wing", group: "Wings", min: 0.0, max: 30.0, step: 0.5, show: deg1, get: |s| s.wing_angle[0], set: |s, v| s.wing_angle[0] = v },
    CprSlider { id: "rearWing", label: "Rear wing", group: "Wings", min: 0.0, max: 30.0, step: 0.5, show: deg1, get: |s| s.wing_angle[1], set: |s, v| s.wing_angle[1] = v },
    CprSlider { id: "frontGurney", label: "Front Gurney flap", group: "Wings", min: 0.0, max: 1.5, step: 0.25, show: inches, get: |s| s.gurney_flap_size[0], set: |s, v| s.gurney_flap_size[0] = v },
    CprSlider { id: "rearGurney", label: "Rear Gurney flap", group: "Wings", min: 0.0, max: 1.5, step: 0.25, show: inches, get: |s| s.gurney_flap_size[1], set: |s, v| s.gurney_flap_size[1] = v },
    CprSlider { id: "frontSprings", label: "Front springs", group: "Suspension", min: 6000.0, max: 36000.0, step: 300.0, show: lb_in, get: |s| s.spring_rate[0], set: |s, v| { s.spring_rate[0] = v; s.spring_rate[1] = v } },
    CprSlider { id: "rearSprings", label: "Rear springs", group: "Suspension", min: 6000.0, max: 36000.0, step: 300.0, show: lb_in, get: |s| s.spring_rate[2], set: |s, v| { s.spring_rate[2] = v; s.spring_rate[3] = v } },
    CprSlider { id: "frontDampers", label: "Front dampers", group: "Suspension", min: 0.0, max: 10.0, step: 1.0, show: clicks, get: |s| s.damping_slow_bump[0], set: |s, v| set_dampers(s, 0, 1, v) },
    CprSlider { id: "rearDampers", label: "Rear dampers", group: "Suspension", min: 0.0, max: 10.0, step: 1.0, show: clicks, get: |s| s.damping_slow_bump[2], set: |s, v| set_dampers(s, 2, 3, v) },
    CprSlider { id: "frontCamber", label: "Front camber", group: "Suspension", min: -5.0 * DEG, max: 0.0, step: 0.25 * DEG, show: rad2, get: |s| s.camber[0], set: |s, v| { s.camber[0] = v; s.camber[1] = v } },
    CprSlider { id: "rearCamber", label: "Rear camber", group: "Suspension", min: -5.0 * DEG, max: 0.0, step: 0.25 * DEG, show: rad2, get: |s| s.camber[2], set: |s, v| { s.camber[2] = v; s.camber[3] = v } },
    CprSlider { id: "brakes", label: "Brake bias", group: "Car", min: 0.4, max: 0.8, step: 0.01, show: |v| format!("F{}/{}R", (v * 100.0).round(), ((1.0 - v) * 100.0).round()), get: |s| s.brake_proportioning, set: |s, v| s.brake_proportioning = v },
    CprSlider { id: "finalDrive", label: "Final drive", group: "Car", min: 0.8, max: 1.25, step: 0.01, show: |v| format!("x{v:.2}"), get: |s| s.final_drive_ratio, set: |s, v| s.final_drive_ratio = v },
    CprSlider { id: "steering", label: "Steering lock", group: "Car", min: 12.0 * DEG, max: 26.0 * DEG, step: 0.5 * DEG, show: rad1, get: |s| s.steering_lock, set: |s, v| s.steering_lock = v },
    CprSlider { id: "fuel", label: "Fuel", group: "Car", min: 5.0, max: 40.0, step: 1.0, show: |v| format!("{} gal", v.round()), get: |s| s.fuel_amount, set: |s, v| s.fuel_amount = v },
];

/// The differentials and the tire compounds: `(value, label)`.
pub const CPR_DIFFERENTIALS: [(f64, &str); 3] = [(1.0, "Limited slip"), (2.0, "Locked"), (3.0, "Open")];
pub const CPR_COMPOUNDS: [(f64, &str); 3] = [(0.0, "Primary"), (1.0, "Alternate"), (4.0, "Rain")];

/// The stock setup, to change (`stockCprSetup`).
pub fn stock_cpr_setup() -> CprSetup {
    cpr_default_setup()
}

/// A setup as the profile keeps it.
pub fn cpr_setup_value(s: &CprSetup) -> Value {
    serde_json::to_value(s).unwrap_or(Value::Null)
}

/// `cleanCprSetup`: a stored setup brought into shape: every field the setup has, each value a number (from the stock
/// setup where it is not), the sliders' values held to their ranges. None (the stock setup) stays none.
pub fn clean_cpr_setup(stored: Option<&Value>) -> Option<CprSetup> {
    let stored = stored.filter(|v| v.is_object())?;
    let mut merged = cpr_setup_value(&cpr_default_setup());
    if let (Some(m), Some(st)) = (merged.as_object_mut(), stored.as_object()) {
        for (key, stock) in m.iter_mut() {
            let Some(value) = st.get(key) else { continue };
            match stock {
                Value::Array(cells) if key != "pitStops" => {
                    if let Some(given) = value.as_array() {
                        for (i, c) in cells.iter_mut().enumerate() {
                            if let Some(n) = given.get(i).and_then(Value::as_f64).filter(|n| n.is_finite()) {
                                *c = n.into();
                            }
                        }
                    }
                }
                Value::Array(_) => {}
                _ => {
                    if let Some(n) = value.as_f64().filter(|n| n.is_finite()) {
                        *stock = n.into();
                    }
                }
            }
        }
    }
    let mut setup = serde_json::from_value::<CprSetupInput>(merged).ok()?.into_setup();
    for s in &CPR_GARAGE_SLIDERS {
        let v = (s.get)(&setup).clamp(s.min, s.max);
        (s.set)(&mut setup, v);
    }
    if !CPR_DIFFERENTIALS.iter().any(|d| d.0 == setup.differential_type) {
        setup.differential_type = cpr_default_setup().differential_type;
    }
    for c in setup.tire_compound.iter_mut() {
        if !CPR_COMPOUNDS.iter().any(|o| o.0 == *c) {
            *c = 0.0;
        }
    }
    Some(setup)
}

/// `cprSetupFromGar`: a setup from a `.gar` file, or none when it is not one.
pub fn cpr_setup_from_gar(bytes: &[u8]) -> Option<CprSetup> {
    let parsed = parse_cpr_garage(bytes)?;
    clean_cpr_setup(Some(&cpr_setup_value(&parsed)))
}

/// `cprSetupToGar`: a setup (the stock one for none) as a `.gar` file the game reads.
pub fn cpr_setup_to_gar(setup: Option<&CprSetup>) -> String {
    write_cpr_garage(setup.unwrap_or(&cpr_default_setup()))
}

#[cfg(test)]
mod tests {
    // OpenMTM2 tests/cpr-garage.test.mjs.
    use super::*;
    use serde_json::json;

    fn slider(id: &str) -> &'static CprSlider {
        CPR_GARAGE_SLIDERS.iter().find(|s| s.id == id).unwrap()
    }

    #[test]
    fn an_axle_slider_sets_both_corners_the_dampers_all_four_settings() {
        let mut s = stock_cpr_setup();
        (slider("frontSprings").set)(&mut s, 18000.0);
        assert_eq!(s.spring_rate[..2], [18000.0, 18000.0]);
        (slider("rearDampers").set)(&mut s, 7.0);
        for k in [s.damping_fast_bump, s.damping_slow_bump, s.damping_fast_rebound, s.damping_slow_rebound] {
            assert_eq!(k[2..], [7.0, 7.0]);
        }
        assert_eq!((slider("brakes").show)(0.6), "F60/40R");
    }

    #[test]
    fn every_stock_value_lies_within_its_slider() {
        let stock = stock_cpr_setup();
        for s in &CPR_GARAGE_SLIDERS {
            let v = (s.get)(&stock);
            assert!(v >= s.min - 1e-9 && v <= s.max + 1e-9, "{} {v}", s.id);
        }
    }

    #[test]
    fn a_stored_setup_is_brought_into_shape() {
        assert!(clean_cpr_setup(None).is_none());
        let cleaned = clean_cpr_setup(Some(&json!({ "wingAngle": [99, "x"], "fuelAmount": 3, "differentialType": 9, "tireCompound": [4, 4, 7, 4] }))).unwrap();
        assert_eq!(cleaned.wing_angle[0], 30.0);
        assert_eq!(cleaned.wing_angle[1], stock_cpr_setup().wing_angle[1]);
        assert_eq!(cleaned.fuel_amount, 5.0);
        assert_eq!(cleaned.differential_type, 1.0);
        assert_eq!(cleaned.tire_compound, [4.0, 4.0, 0.0, 4.0]);
    }

    #[test]
    fn gar_files_load_and_a_setup_saves_as_one() {
        let mut s = stock_cpr_setup();
        (slider("frontWing").set)(&mut s, 23.0);
        let back = cpr_setup_from_gar(cpr_setup_to_gar(Some(&s)).as_bytes()).unwrap();
        assert_eq!(back.wing_angle[0], 23.0);
        assert!(cpr_setup_from_gar(b"not a setup").is_none());
    }
}
