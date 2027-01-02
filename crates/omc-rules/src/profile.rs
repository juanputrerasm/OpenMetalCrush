//! Driver profiles, ported from OpenMTM2 `src/game/profile.js`: who is playing, with their Garage setup
//! (MONSTER_EXE_ANALYSIS.md 8.5) and a tally of races. Kept as the same JSON OpenMTM2 stores (`userdata/profiles.json`),
//! so a browser's file reads here as it is.
//!
//! The CART Precision Racing setup (`cpr`, `game/cpr-garage.js` `cleanCprSetup`) is kept as the JSON it was stored as:
//! its Garage panel is not ported yet (it waits for CPR's own model in OpenMTM2 too).

use crate::settings::Settings;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const MAX_NAME_LENGTH: usize = 16;
/// The name a new driver takes, as MTM2's Driver Check-in offers it.
pub const DEFAULT_DRIVER_NAME: &str = "DriverX";

/// A 4x4 Evolution vehicle's Garage (EVO2_PHYSICS.md 2.2): the tread (0 Shallow to 3 Studded) and the game's sliders,
/// each 0..1. `springs` and `torque_split` `None` keep the vehicle's own.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EvoGarage {
    pub tread: u8,
    pub springs: Option<f64>,
    pub axle_ratio: f64,
    pub brake_balance: f64,
    pub torque_split: Option<f64>,
    pub handling: f64,
}

pub const DEFAULT_EVO_GARAGE: EvoGarage = EvoGarage { tread: 1, springs: None, axle_ratio: 0.5, brake_balance: 0.5, torque_split: None, handling: 0.5 };

/// The Garage: suspension and tire cut 0..2, the transfer gear 600 to 2000 in steps of 100.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Garage {
    pub suspension: u8,
    pub transfer_setting: i32,
    pub tire_cut: u8,
    pub evo: EvoGarage,
    pub cpr: Option<Value>,
}

/// A new driver's Garage: Medium suspension and a Medium tire cut.
pub fn default_garage() -> Garage {
    Garage { suspension: 1, transfer_setting: 1500, tire_cut: 1, evo: DEFAULT_EVO_GARAGE, cpr: None }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Driver {
    pub name: String,
    pub garage: Garage,
    pub last_truck: Option<String>,
    pub races: u32,
    pub wins: u32,
    /// The player's own settings (skill, race choices, game options), kept as the JSON OpenMTM2 stores.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<Settings>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Profiles {
    pub version: u32,
    pub current: usize,
    pub drivers: Vec<Driver>,
}

fn num(v: Option<&Value>) -> Option<f64> {
    match v? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        Value::Bool(b) => Some(*b as u8 as f64),
        Value::Null => Some(0.0),
        _ => None,
    }
}

/// A finite number, as `typeof v === "number" && Number.isFinite(v)`.
fn finite(v: Option<&Value>) -> Option<f64> {
    v.and_then(Value::as_f64).filter(|x| x.is_finite())
}

/// `Number.isInteger(v)` on a JSON number.
fn integer(v: Option<&Value>) -> Option<i64> {
    let x = v.and_then(Value::as_f64)?;
    (x.fract() == 0.0 && x.is_finite()).then_some(x as i64)
}

/// `cleanEvoGarage`: out-of-range values brought back in.
pub fn clean_evo_garage(evo: Option<&Value>) -> EvoGarage {
    let unit = |k: &str| finite(evo.and_then(|e| e.get(k))).map(|v| ((v * 100.0).round() / 100.0).clamp(0.0, 1.0));
    let tread = num(evo.and_then(|e| e.get("tread"))).filter(|t| t.fract() == 0.0 && (0.0..=3.0).contains(t));
    EvoGarage {
        tread: tread.map(|t| t as u8).unwrap_or(DEFAULT_EVO_GARAGE.tread),
        springs: unit("springs"),
        axle_ratio: unit("axleRatio").unwrap_or(DEFAULT_EVO_GARAGE.axle_ratio),
        brake_balance: unit("brakeBalance").unwrap_or(DEFAULT_EVO_GARAGE.brake_balance),
        torque_split: unit("torqueSplit"),
        handling: unit("handling").unwrap_or(DEFAULT_EVO_GARAGE.handling),
    }
}

/// `cleanName`: whitespace runs made one space, trimmed, cut to the limit; "" when nothing is left.
pub fn clean_name(name: &str) -> String {
    let joined = name.split_whitespace().collect::<Vec<_>>().join(" ");
    joined.chars().take(MAX_NAME_LENGTH).collect()
}

/// `cleanGarage`: the setup with out-of-range values brought back in.
pub fn clean_garage(garage: Option<&Value>) -> Garage {
    let d = default_garage();
    let pick = |k: &str, fallback: u8| integer(garage.and_then(|g| g.get(k))).filter(|v| (0..=2).contains(v)).map(|v| v as u8).unwrap_or(fallback);
    let transfer = num(garage.and_then(|g| g.get("transferSetting"))).filter(|t| t.is_finite() && (600.0..=2000.0).contains(t));
    Garage {
        suspension: pick("suspension", d.suspension),
        tire_cut: pick("tireCut", d.tire_cut),
        transfer_setting: transfer.map(|t| ((t / 100.0).round() * 100.0) as i32).unwrap_or(d.transfer_setting),
        evo: clean_evo_garage(garage.and_then(|g| g.get("evo"))),
        cpr: garage.and_then(|g| g.get("cpr")).filter(|c| c.is_object()).cloned(),
    }
}

/// A garage already in this shape, cleaned again (a value changed by a screen).
pub fn clean(garage: &Garage) -> Garage {
    clean_garage(serde_json::to_value(garage).ok().as_ref())
}

pub fn new_driver(name: &str) -> Driver {
    let n = clean_name(name);
    Driver { name: if n.is_empty() { DEFAULT_DRIVER_NAME.into() } else { n }, garage: default_garage(), last_truck: None, races: 0, wins: 0, settings: None }
}

pub fn empty_profiles() -> Profiles {
    Profiles { version: 1, current: 0, drivers: vec![new_driver(DEFAULT_DRIVER_NAME)] }
}

/// `normalizeProfiles`: stored data brought into shape; anything unusable becomes the default profile.
pub fn normalize_profiles(raw: Option<&Value>) -> Profiles {
    let list = raw.and_then(|r| r.get("drivers")).and_then(Value::as_array);
    let drivers: Vec<Driver> = list
        .into_iter()
        .flatten()
        .filter(|d| !clean_name(d.get("name").and_then(Value::as_str).unwrap_or("")).is_empty())
        .map(|d| {
            let count = |k: &str| num(d.get(k)).map(|v| v.trunc().max(0.0)).filter(|v| v.is_finite()).unwrap_or(0.0) as u32;
            Driver {
                name: clean_name(d.get("name").and_then(Value::as_str).unwrap_or("")),
                garage: clean_garage(d.get("garage")),
                last_truck: d.get("lastTruck").and_then(Value::as_str).map(String::from),
                races: count("races"),
                wins: count("wins"),
                settings: d.get("settings").filter(|v| v.is_object()).map(|v| Settings::migrate(v.clone())),
            }
        })
        .collect();
    if drivers.is_empty() {
        return empty_profiles();
    }
    let current = integer(raw.and_then(|r| r.get("current"))).filter(|&c| c >= 0 && (c as usize) < drivers.len()).unwrap_or(0) as usize;
    Profiles { version: 1, current, drivers }
}

impl Profiles {
    pub fn current_driver(&self) -> &Driver {
        &self.drivers[self.current.min(self.drivers.len() - 1)]
    }

    pub fn current_driver_mut(&mut self) -> &mut Driver {
        let i = self.current.min(self.drivers.len() - 1);
        &mut self.drivers[i]
    }

    fn index_of_name(&self, name: &str) -> Option<usize> {
        let low = name.to_lowercase();
        self.drivers.iter().position(|d| d.name.to_lowercase() == low)
    }

    /// `addDriver`: add a driver and make them current; an error message, or `None`.
    pub fn add_driver(&mut self, name: &str) -> Option<String> {
        let clean = clean_name(name);
        if clean.is_empty() {
            return Some("Enter a name.".into());
        }
        if self.index_of_name(&clean).is_some() {
            return Some(format!("There is already a driver called {clean}."));
        }
        self.drivers.push(new_driver(&clean));
        self.current = self.drivers.len() - 1;
        None
    }

    /// `selectOrAddDriver`: an existing driver by name, or a new one (the editable combo box).
    pub fn select_or_add_driver(&mut self, name: &str) -> Option<String> {
        let clean = clean_name(name);
        if clean.is_empty() {
            return Some("Enter a name.".into());
        }
        if let Some(i) = self.index_of_name(&clean) {
            self.current = i;
            return None;
        }
        self.add_driver(&clean)
    }

    pub fn rename_driver(&mut self, index: usize, name: &str) -> Option<String> {
        let clean = clean_name(name);
        if clean.is_empty() {
            return Some("Enter a name.".into());
        }
        if self.index_of_name(&clean).is_some_and(|o| o != index) {
            return Some(format!("There is already a driver called {clean}."));
        }
        self.drivers[index].name = clean;
        None
    }

    /// `removeDriver`: the last one cannot be removed.
    pub fn remove_driver(&mut self, index: usize) -> Option<String> {
        if self.drivers.len() < 2 {
            return Some("At least one driver is needed.".into());
        }
        self.drivers.remove(index);
        let c = if self.current > index { self.current - 1 } else { self.current };
        self.current = c.min(self.drivers.len() - 1);
        None
    }
}

/// `recordRace`: a finished race counted, a win when the driver placed first.
pub fn record_race(driver: &mut Driver, place: u32) {
    driver.races += 1;
    if place == 1 {
        driver.wins += 1;
    }
}

#[cfg(test)]
mod tests {
    // OpenMTM2 tests/profile-hall.test.mjs.
    use super::*;
    use serde_json::json;

    #[test]
    fn add_rename_and_remove_drivers() {
        let mut p = empty_profiles();
        assert_eq!(p.current_driver().name, "DriverX");
        assert_eq!(p.add_driver("  Ana   Maria  "), None);
        assert_eq!(p.current_driver().name, "Ana Maria");
        assert!(p.add_driver("ana maria").unwrap().contains("already"));
        assert!(p.add_driver("   ").unwrap().contains("name"));
        assert_eq!(p.rename_driver(1, "Ana"), None);
        assert!(p.rename_driver(1, "driverx").unwrap().contains("already"));
        assert_eq!(p.remove_driver(1), None);
        assert_eq!(p.current, 0);
        assert!(p.remove_driver(0).unwrap().contains("At least one"));
    }

    #[test]
    fn the_combo_selects_or_creates() {
        let mut p = empty_profiles();
        p.add_driver("Ana");
        assert_eq!(p.select_or_add_driver("driverx"), None);
        assert_eq!(p.current, 0);
        assert_eq!(p.select_or_add_driver("Sam"), None);
        assert_eq!(p.current_driver().name, "Sam");
        assert_eq!(p.drivers.len(), 3);
    }

    #[test]
    fn stored_data_is_repaired() {
        assert_eq!(normalize_profiles(None), empty_profiles());
        let raw = json!({ "current": 9, "drivers": [{ "name": "Bo", "garage": { "suspension": 7, "transferSetting": 1234, "tireCut": 2 }, "races": 3.9, "wins": -1 }, { "name": "" }] });
        let mut p = normalize_profiles(Some(&raw));
        assert_eq!(p.drivers.len(), 1);
        assert_eq!(p.current, 0);
        assert_eq!(p.drivers[0].garage, Garage { suspension: 1, transfer_setting: 1200, tire_cut: 2, evo: DEFAULT_EVO_GARAGE, cpr: None });
        assert_eq!(p.drivers[0].races, 3);
        assert_eq!(p.drivers[0].wins, 0);
        record_race(&mut p.drivers[0], 1);
        record_race(&mut p.drivers[0], 4);
        assert_eq!((p.drivers[0].races, p.drivers[0].wins), (5, 1));
        assert_eq!(clean_garage(Some(&json!({ "transferSetting": 5000 }))).transfer_setting, 1500);
    }

    #[test]
    fn evo_garage() {
        let e = clean_evo_garage(Some(&json!({ "tread": 3, "springs": 1.4, "axleRatio": -2, "brakeBalance": 0.333, "torqueSplit": "x", "handling": 0.7 })));
        assert_eq!(e, EvoGarage { tread: 3, springs: Some(1.0), axle_ratio: 0.0, brake_balance: 0.33, torque_split: None, handling: 0.7 });
        assert_eq!(clean_evo_garage(Some(&json!({ "tread": 4 }))).tread, 1);
    }

    #[test]
    fn the_json_round_trips() {
        let mut p = empty_profiles();
        p.add_driver("Sam");
        let v = serde_json::to_value(&p).unwrap();
        assert_eq!(v["drivers"][1]["lastTruck"], Value::Null);
        assert_eq!(normalize_profiles(Some(&v)), p);
    }

    #[test]
    fn a_drivers_settings_round_trip() {
        let mut p = empty_profiles();
        let mut s = Settings::default();
        s.difficulty = 2;
        p.drivers[0].settings = Some(s.clone());
        let v = serde_json::to_value(&p).unwrap();
        assert_eq!(v["drivers"][0]["settings"]["difficulty"], 2);
        let back = normalize_profiles(Some(&v));
        assert_eq!(back.drivers[0].settings.as_ref().map(|s| s.difficulty), Some(2));
    }
}
