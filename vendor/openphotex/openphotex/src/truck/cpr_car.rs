//! Ports `src/truck/cpr-car.ts`: CART Precision Racing car manifests (VEHICLE\<car>.CAR).
//!
//! The same label/value text as an MTM1 truck manifest, which is why detection needs more than the first line: a
//! CAR opens with "truckName" (or "gtruckName") exactly as an MTM1 TRK does, and is told apart by carrying a
//! "Helmet name" or "paceCarFlag" label, which no truck has.
//!
//! Differences from a TRK:
//! - "tireModelName" is followed by FOUR model names, one per wheel, in the file order front left, front right,
//!   rear left, rear right (the TRK wheel keys' left-first order).
//! - A helmet model and its position; the pace car flag and its tire radius.
//! - "Wave File" is followed directly by its run of names, with no first value of its own.

use super::common::{axis_label, js_parse_float, js_parse_int, or_zero, set_axis, Record, Vec3};

/// `CprCar`.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CprCar {
    /// "truckName" or "gtruckName", as written.
    pub header_label: String,
    pub truck_name: String,
    /// The body model: "truckModelName".
    pub truck_model_name: Option<String>,
    /// The four wheel models, in file order (front left, front right, rear left, rear right).
    pub tire_model_names: Vec<String>,
    /// The same models keyed by wheel anchor key.
    pub wheel_model_names: Record<String>,
    pub helmet_model_name: Option<String>,
    pub helmet_position: Option<Vec3>,
    pub pace_car_flag: Option<f64>,
    pub pace_car_tire_radius: Option<f64>,
    pub wheel_anchors: Record<Vec3>,
    pub scrape_points: Vec<Vec3>,
    pub instrument_cluster: Option<String>,
    pub wave_files: Vec<String>,
    pub unknown_fields: Record<String>,
}

/// The order a CAR lists its four wheel models in. `CPR_WHEEL_KEYS_IN_FILE_ORDER`.
pub const CPR_WHEEL_KEYS_IN_FILE_ORDER: [&str; 4] =
    ["faxle.ltire.static_bpos", "faxle.rtire.static_bpos", "raxle.ltire.static_bpos", "raxle.rtire.static_bpos"];

/// True when these manifest lines are a CPR car rather than an MTM1 truck. `isCprCarLines`.
pub fn is_cpr_car_lines<S: AsRef<str>>(lines: &[S]) -> bool {
    let first = lines.first().map(AsRef::as_ref);
    (first == Some("truckName") || first == Some("gtruckName"))
        && lines.iter().any(|l| matches!(l.as_ref(), "Helmet name" | "paceCarFlag"))
}

/// Parse a CPR CAR already split by `truck_manifest_lines`. `parseCprCarLines`.
///
/// Fails, with the TS error's message, when the first line is not "truckName" or "gtruckName".
pub fn parse_cpr_car_lines<S: AsRef<str>>(lines: &[S]) -> Result<CprCar, String> {
    let lines: Vec<&str> = lines.iter().map(AsRef::as_ref).collect();
    let line = |i: usize| lines.get(i).copied();
    let mut index = 0;
    let header_label = line(index).unwrap_or("").to_string();
    index += 1;
    if header_label != "truckName" && header_label != "gtruckName" {
        let shown = if header_label.is_empty() { "<empty>" } else { &header_label };
        return Err(format!("Unsupported CPR CAR header: {shown}"));
    }
    let mut car = CprCar {
        header_label,
        truck_name: line(index).unwrap_or("").to_string(),
        truck_model_name: None,
        tire_model_names: Vec::new(),
        wheel_model_names: Record::default(),
        helmet_model_name: None,
        helmet_position: None,
        pace_car_flag: None,
        pace_car_tire_radius: None,
        wheel_anchors: Record::default(),
        scrape_points: Vec::new(),
        instrument_cluster: None,
        wave_files: Vec::new(),
        unknown_fields: Record::default(),
    };
    index += 1;

    let mut partial: Record<Vec3> = Record::default();
    while index < lines.len() {
        let label = lines[index];
        index += 1;
        // `lines[index++] ?? ""`.
        let mut take = || {
            let v = line(index);
            index += 1;
            v
        };
        match label {
            "truckModelName" => car.truck_model_name = Some(take().unwrap_or("").to_string()),
            "tireModelName" => {
                let end = (index + 4).min(lines.len());
                car.tire_model_names = lines[index.min(end)..end].iter().map(|s| s.to_string()).collect();
                index += car.tire_model_names.len();
                for (i, name) in car.tire_model_names.iter().enumerate() {
                    car.wheel_model_names.set(CPR_WHEEL_KEYS_IN_FILE_ORDER[i], name.clone());
                }
            }
            _ if label.starts_with("Scrape point ") => car.scrape_points.push(vec3(take())),
            "Instrument Cluster" => car.instrument_cluster = Some(take().unwrap_or("").to_string()),
            "Wave File" => {
                while index < lines.len() && !is_car_label(lines[index]) {
                    car.wave_files.push(lines[index].to_string());
                    index += 1;
                }
            }
            "Helmet name" => car.helmet_model_name = Some(take().unwrap_or("").to_string()),
            "Helmet pos" => car.helmet_position = Some(vec3(take())),
            "paceCarFlag" => car.pace_car_flag = Some(or_zero(js_parse_int(take().unwrap_or("0")))),
            "paceCarTireRadius" => car.pace_car_tire_radius = Some(or_zero(js_parse_float(take().unwrap_or("0")))),
            _ => {
                if let Some((key, axis)) = axis_label(label) {
                    let mut current = partial.get(key).copied().unwrap_or_default();
                    set_axis(&mut current, axis, or_zero(js_parse_float(take().unwrap_or("0"))));
                    partial.set(key, current);
                } else {
                    car.unknown_fields.set(label, take().unwrap_or("").to_string());
                }
            }
        }
    }
    for (key, value) in partial.0 {
        car.wheel_anchors.set(&key, value);
    }
    Ok(car)
}

fn is_car_label(line: &str) -> bool {
    matches!(
        line,
        "truckModelName"
            | "tireModelName"
            | "Instrument Cluster"
            | "Wave File"
            | "Helmet name"
            | "Helmet pos"
            | "paceCarFlag"
            | "paceCarTireRadius"
    ) || line.starts_with("Scrape point ")
        || axis_label(line).is_some()
}

fn vec3(value: Option<&str>) -> Vec3 {
    let value = value.unwrap_or("");
    let parts: Vec<&str> = value.split(',').collect();
    let at = |k: usize| or_zero(js_parse_float(parts.get(k).copied().unwrap_or("0")));
    Vec3 { x: at(0), y: at(1), z: at(2) }
}
