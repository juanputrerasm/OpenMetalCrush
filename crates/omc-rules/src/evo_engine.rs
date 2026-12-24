//! The engine counters of a 4x4 Evolution vehicle: oil pressure, water temperature, fuel and boost, over the drive mode on
//! the race screen (OpenMTM2's `src/game/evo-engine.js`; Options, Advanced, EVO: "Evo engine counters").
//!
//! Neither Evolution game works any of them out (OpenMTM2's docs/EVO2_EXE_ANALYSIS.md 6.8), so what moves the figures is
//! the port's own, made to read as a real truck's gauges do. Nothing in it reaches the simulation.

use crate::settings::Units;
use openphotex_sim::evo::driveline::evo_torque_at;

/// The vehicle's intake: the `.TRK`'s `eng.aspiration`, or the part fitted (4x42.exe `0x5eaa40` +0x680).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Induction {
    #[default]
    Natural,
    Turbo,
    Supercharger,
}

/// What the counters go by.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Engine {
    pub redline: f64,
    pub torque_table: Vec<f64>,
    pub induction: Induction,
}

// The port's figures (evo-engine.js `EVO_ENGINE`, which says what each is).
const VACUUM_INHG: f64 = 20.0;
const TURBO_PSI: f64 = 14.0;
const SUPER_PSI: f64 = 8.0;
const TURBO_FROM: f64 = 0.3;
const TURBO_FULL: f64 = 0.65;
const TURBO_LAG: f64 = 0.6;
const INTAKE_LAG: f64 = 0.12;
const OIL_IDLE: f64 = 15.0;
const OIL_GAIN: f64 = 45.0;
const OIL_HOT_LOSS: f64 = 0.15;
const OIL_LAG: f64 = 0.4;
const WATER_START: f64 = 160.0;
const WATER_OPEN: f64 = 185.0;
const WATER_LOAD: f64 = 40.0;
const WATER_AIR: f64 = 0.4;
const WATER_LAG: f64 = 35.0;
const TANK_GAL: f64 = 20.0;
const BSFC: f64 = 0.5;
const LB_PER_GAL: f64 = 6.1;
const IDLE_HP: f64 = 8.0;

/// A `.TRK`'s intake with its parts': the game's two codes alone set it, the later one winning. `inductionOf`.
pub fn induction_of(aspiration: f64, codes: &[impl AsRef<str>]) -> Induction {
    let own = match aspiration {
        1.0 => Induction::Turbo,
        2.0 => Induction::Supercharger,
        _ => Induction::Natural,
    };
    codes.iter().fold(own, |out, code| match code.as_ref().trim().to_lowercase().as_str() {
        "supercharger" => Induction::Supercharger,
        "turbocharger" => Induction::Turbo,
        _ => out,
    })
}

/// The counters (`createEvoEngine`). `boost` is inHg under 0 (vacuum) and psi over it, as a boost gauge is marked.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Counters {
    pub oil_psi: f64,
    pub water_f: f64,
    pub fuel: f64,
    pub boost: f64,
}

impl Default for Counters {
    fn default() -> Self {
        Counters { oil_psi: 0.0, water_f: WATER_START, fuel: 1.0, boost: 0.0 }
    }
}

/// The four figures as text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Figures {
    pub oil: String,
    pub water: String,
    pub fuel: String,
    pub boost: String,
}

impl Counters {
    /// One frame of `dt` seconds (`stepEvoEngine`); `speed` in feet a second.
    pub fn step(&mut self, engine: &Engine, rpm: f64, throttle: f64, speed: f64, dt: f64) {
        if dt.is_nan() || dt <= 0.0 {
            return;
        }
        let turn = (rpm / if engine.redline > 0.0 { engine.redline } else { 5600.0 }).clamp(0.0, 1.2);
        let gas = throttle.clamp(0.0, 1.0);
        let ease = |from: f64, to: f64, lag: f64| from + (to - from) * (1.0 - (-dt / lag).exp());
        let turbo = engine.induction == Induction::Turbo;
        let blown = match engine.induction {
            Induction::Turbo => TURBO_PSI * ((turn - TURBO_FROM) / (TURBO_FULL - TURBO_FROM)).clamp(0.0, 1.0),
            Induction::Supercharger => SUPER_PSI * turn.min(1.0),
            Induction::Natural => 0.0,
        };
        let boost = gas * blown - (1.0 - gas) * VACUUM_INHG;
        // Off the throttle the pressure goes at once, a turbo's valve too.
        self.boost = ease(self.boost, boost, if turbo && boost > self.boost && boost > 0.0 { TURBO_LAG } else { INTAKE_LAG });
        self.water_f = ease(self.water_f, WATER_OPEN + WATER_LOAD * gas * turn.min(1.0) * (1.0 - WATER_AIR * (speed.abs() / 88.0).clamp(0.0, 1.0)), WATER_LAG);
        let oil = if rpm > 0.0 { OIL_IDLE + OIL_GAIN * (turn * 2.0).min(1.0) - OIL_HOT_LOSS * (self.water_f - 180.0).max(0.0) } else { 0.0 };
        self.oil_psi = ease(self.oil_psi, oil.max(0.0), OIL_LAG);
        let hp = if rpm > 0.0 { IDLE_HP + gas * evo_torque_at(&engine.torque_table, rpm).max(0.0) * rpm / 5252.0 } else { 0.0 };
        self.fuel = (self.fuel - hp * BSFC * dt / (3600.0 * LB_PER_GAL * TANK_GAL)).max(0.0);
    }

    /// psi and Fahrenheit, or bar and Celsius where the speed is in kph (`evoEngineFigures`). The boost under 0 is a
    /// vacuum: inches of mercury, or bar.
    pub fn figures(&self, units: Units) -> Figures {
        // Without a "-0", which `+ 0.0` turns to 0.
        let whole = |v: f64| format!("{}", v.round() + 0.0);
        let tenth = |v: f64| format!("{:.1}", (v * 10.0).round() / 10.0 + 0.0);
        let (metric, vacuum) = (units == Units::Kph, self.boost < 0.0);
        Figures {
            oil: if metric { format!("{} bar", tenth(self.oil_psi * 0.0689476)) } else { format!("{} psi", whole(self.oil_psi)) },
            water: if metric { format!("{} C", whole((self.water_f - 32.0) * 5.0 / 9.0)) } else { format!("{} F", whole(self.water_f)) },
            fuel: format!("{}%", whole(self.fuel * 100.0)),
            boost: if metric {
                format!("{} bar", tenth(self.boost * if vacuum { 0.0338639 } else { 0.0689476 }))
            } else {
                format!("{} {}", whole(self.boost), if vacuum && self.boost.round() != 0.0 { "inHg" } else { "psi" })
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(induction: Induction, rpm: f64, throttle: f64, speed: f64, seconds: f64) -> Counters {
        let engine = Engine { redline: 5600.0, torque_table: vec![190.0, 200.0, 210.0, 220.0, 220.0, 250.0, 245.0, 245.0, 240.0, 220.0, 200.0, 180.0, 150.0], induction };
        let mut c = Counters::default();
        for _ in 0..(seconds * 60.0) as usize {
            c.step(&engine, rpm, throttle, speed, 1.0 / 60.0);
        }
        c
    }

    #[test]
    fn the_intake_is_the_trks_or_the_parts() {
        assert_eq!(induction_of(0.0, &["RingGearSet", "TurboCharger"]), Induction::Turbo);
        assert_eq!(induction_of(1.0, &["Supercharger"]), Induction::Supercharger);
        assert_eq!(induction_of(2.0, &[] as &[&str]), Induction::Supercharger);
        assert_eq!(induction_of(0.0, &["RaceEcu"]), Induction::Natural);
    }

    #[test]
    fn boost_oil_water_and_fuel_as_evo_engine_js_has_them() {
        assert!((run(Induction::Natural, 800.0, 0.0, 0.0, 3.0).boost + 20.0).abs() < 0.1);
        assert!((run(Induction::Supercharger, 5000.0, 1.0, 60.0, 3.0).boost - 8.0 * 5000.0 / 5600.0).abs() < 0.1);
        assert!((run(Induction::Turbo, 5000.0, 1.0, 60.0, 5.0).boost - 14.0).abs() < 0.1);
        assert!(run(Induction::Turbo, 5000.0, 1.0, 60.0, 0.3).boost < 8.0);
        let hard = run(Induction::Natural, 5000.0, 1.0, 60.0, 300.0);
        assert!(hard.oil_psi > 50.0 && hard.oil_psi <= 60.0 && hard.water_f > 200.0 && hard.water_f < 225.0, "{hard:?}");
        assert!(hard.fuel < 0.96 && hard.fuel > 0.9, "{hard:?}");
        assert_eq!(run(Induction::Natural, 0.0, 0.0, 0.0, 5.0).oil_psi, 0.0);
    }

    #[test]
    fn the_figures_in_both_sets_of_units() {
        let c = Counters { oil_psi: 42.4, water_f: 212.0, fuel: 0.876, boost: -19.6 };
        let f = c.figures(Units::Mph);
        assert_eq!([&*f.oil, &*f.water, &*f.fuel, &*f.boost], ["42 psi", "212 F", "88%", "-20 inHg"]);
        let f = Counters { boost: 13.8, ..c }.figures(Units::Kph);
        assert_eq!([&*f.oil, &*f.water, &*f.fuel, &*f.boost], ["2.9 bar", "100 C", "88%", "1.0 bar"]);
        assert_eq!(Counters { boost: -0.2, ..c }.figures(Units::Mph).boost, "0 psi");
    }
}
