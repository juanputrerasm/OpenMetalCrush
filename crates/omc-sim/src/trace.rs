//! Session traces and the divergence finder (docs/PARITY.md, "Sim port and conformance").
//!
//! A trace is every truck sampled at 10 Hz plus the race's figures at the end, as `tools/sim-traces.mjs` records
//! OpenMTM2's own session. The Rust session records the same shape, and the two are compared within tolerances:
//! closely over the opening seconds (`Tolerance::tight_seconds`), then as a race (checkpoints, laps, lap times),
//! because trucks in a pack are chaotic and any rounding difference grows once they touch.

use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Trace {
    pub track: String,
    pub sit: String,
    pub rules: String,
    pub difficulty: i32,
    pub seconds: f64,
    pub steps: u32,
    pub sample_every: u32,
    pub step: f64,
    pub samples: Vec<Sample>,
    pub race: Option<Vec<RaceResult>>,
    /// The JS session's run time for the case, ms (tools/sim-traces.mjs `runMs`).
    #[serde(default)]
    pub run_ms: Option<f64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Sample {
    /// Steps taken when sampled (1-based: the state after `step` steps).
    pub step: u32,
    pub trucks: Vec<TruckSample>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TruckSample {
    pub pos: [f64; 3],
    pub euler: [f64; 3],
    pub bvel: [f64; 3],
    pub segment: Option<i64>,
    pub heli: bool,
    pub wheels_down: u32,
    pub checkpoint: Option<i64>,
    pub passed: Option<i64>,
    pub laps: Option<i64>,
    pub race_state: Option<i64>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RaceResult {
    pub laps: i64,
    pub passed: i64,
    pub fastest_lap: Option<f64>,
    pub lap_times: Option<Vec<f64>>,
}

/// How far the Rust session may drift from OpenMTM2's.
#[derive(Debug, Clone, Copy)]
pub struct Tolerance {
    /// Seconds from the start compared sample by sample.
    pub tight_seconds: f64,
    /// Position, feet.
    pub pos_ft: f64,
    /// Each Euler angle, radians (wrapped).
    pub euler_rad: f64,
    /// Body-frame velocity, ft/s.
    pub bvel_ft_s: f64,
    /// Checkpoints passed over the whole run, total over all trucks, as a share of OpenMTM2's, and at least this many.
    pub passed_share: f64,
    pub passed_min: f64,
    /// The race's fastest lap, as a share of OpenMTM2's.
    pub fastest_lap_share: f64,
}

impl Default for Tolerance {
    fn default() -> Self {
        // Measured (docs/PARITY.md, "Sim port and conformance"; tests/sim_traces.rs): OpenMTM2's own session with
        // every start moved 1e-9 ft leaves itself after 3.8 to 60 s and its checkpoint totals differ by up to 6 or 32
        // percent; the Rust session's last-bit differences (the platform libm against V8's fdlibm) do the same.
        Tolerance {
            tight_seconds: 2.5,
            pos_ft: 0.25,
            euler_rad: 0.01,
            bvel_ft_s: 0.5,
            passed_share: 0.35,
            passed_min: 6.0,
            fastest_lap_share: 0.1,
        }
    }
}

/// The first sample where one truck's quantity left its bound.
#[derive(Debug, Clone, PartialEq)]
pub struct Divergence {
    pub step: u32,
    pub seconds: f64,
    pub truck: usize,
    pub quantity: &'static str,
    pub expected: f64,
    pub actual: f64,
}

impl std::fmt::Display for Divergence {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "step {} ({:.2} s), truck {}: {} expected {:.6} got {:.6} (off by {:.6})",
            self.step,
            self.seconds,
            self.truck,
            self.quantity,
            self.expected,
            self.actual,
            (self.actual - self.expected).abs()
        )
    }
}

fn wrap_angle(a: f64) -> f64 {
    let two_pi = std::f64::consts::TAU;
    let w = a - (a / two_pi).round() * two_pi;
    if w > std::f64::consts::PI {
        w - two_pi
    } else if w < -std::f64::consts::PI {
        w + two_pi
    } else {
        w
    }
}

/// A difference beyond its bound; NaN on either side always is.
fn out_of(diff: f64, bound: f64) -> bool {
    diff.is_nan() || diff.abs() > bound
}

/// Compares two trucks' samples; the first quantity out of bounds.
pub fn compare_truck(e: &TruckSample, a: &TruckSample, tol: &Tolerance) -> Option<(&'static str, f64, f64)> {
    const POS: [&str; 3] = ["pos.x", "pos.y", "pos.z"];
    const EULER: [&str; 3] = ["euler.x", "euler.y", "euler.z"];
    const BVEL: [&str; 3] = ["bvel.x", "bvel.y", "bvel.z"];
    for k in 0..3 {
        if out_of(a.pos[k] - e.pos[k], tol.pos_ft) {
            return Some((POS[k], e.pos[k], a.pos[k]));
        }
    }
    for k in 0..3 {
        if out_of(wrap_angle(a.euler[k] - e.euler[k]), tol.euler_rad) {
            return Some((EULER[k], e.euler[k], a.euler[k]));
        }
    }
    for k in 0..3 {
        if out_of(a.bvel[k] - e.bvel[k], tol.bvel_ft_s) {
            return Some((BVEL[k], e.bvel[k], a.bvel[k]));
        }
    }
    let ints: [(&'static str, Option<i64>, Option<i64>); 4] = [
        ("segment", e.segment, a.segment),
        ("checkpoint", e.checkpoint, a.checkpoint),
        ("laps", e.laps, a.laps),
        ("raceState", e.race_state, a.race_state),
    ];
    for (name, x, y) in ints {
        if x != y {
            return Some((name, x.unwrap_or(-1) as f64, y.unwrap_or(-1) as f64));
        }
    }
    if e.heli != a.heli {
        return Some(("heli", e.heli as u8 as f64, a.heli as u8 as f64));
    }
    None
}

/// The first divergence within the tight window, comparing samples taken at the same step.
pub fn first_divergence(expected: &Trace, actual: &Trace, tol: &Tolerance) -> Option<Divergence> {
    for (se, sa) in expected.samples.iter().zip(&actual.samples) {
        let seconds = se.step as f64 * expected.step;
        if seconds > tol.tight_seconds {
            break;
        }
        assert_eq!(se.step, sa.step, "samples taken at different steps");
        for (i, (e, a)) in se.trucks.iter().zip(&sa.trucks).enumerate() {
            if let Some((quantity, x, y)) = compare_truck(e, a, tol) {
                return Some(Divergence { step: se.step, seconds, truck: i, quantity, expected: x, actual: y });
            }
        }
    }
    None
}

/// How long the two sessions agree sample by sample, whatever the tight window: the seconds before the first divergence.
pub fn agreement_seconds(expected: &Trace, actual: &Trace, tol: &Tolerance) -> f64 {
    let open = Tolerance { tight_seconds: f64::INFINITY, ..*tol };
    match first_divergence(expected, actual, &open) {
        Some(d) => d.seconds,
        None => expected.samples.last().map_or(0.0, |s| s.step as f64 * expected.step),
    }
}

/// `race_differences` that OpenMTM2 itself also shows: a race quantity counts as out of bounds only when the Rust run
/// is outside them against both OpenMTM2's run and its run with every start moved 1e-9 ft (`envelope`). Where the two
/// OpenMTM2 runs are further apart than a bound (a chaotic fastest lap), either is a fair reference.
pub fn race_differences_enveloped(expected: &Trace, envelope: Option<&Trace>, actual: &Trace, tol: &Tolerance) -> Vec<String> {
    let out = race_differences(expected, actual, tol);
    let Some(env) = envelope else { return out };
    let also = race_differences(env, actual, tol);
    let what = |line: &str| line.split(':').next().unwrap_or(line).to_string();
    out.into_iter().filter(|line| also.iter().any(|a| what(a) == what(line))).collect()
}

/// The race over the whole run: what differs beyond the bounds, as readable lines (empty when within them).
pub fn race_differences(expected: &Trace, actual: &Trace, tol: &Tolerance) -> Vec<String> {
    let mut out = Vec::new();
    let (Some(re), Some(ra)) = (&expected.race, &actual.race) else {
        if expected.race.is_some() != actual.race.is_some() {
            out.push("one session has a race, the other none".to_string());
        }
        return out;
    };
    if re.len() != ra.len() {
        out.push(format!("{} trucks expected, {} raced", re.len(), ra.len()));
        return out;
    }
    let pe: i64 = re.iter().map(|r| r.passed).sum();
    let pa: i64 = ra.iter().map(|r| r.passed).sum();
    let bound = (pe as f64 * tol.passed_share).max(tol.passed_min);
    if ((pa - pe) as f64).abs() > bound {
        out.push(format!("checkpoints passed: expected {pe} in all, got {pa} (bound {bound:.1})"));
    }
    // A truck that has closed no lap has a fastest lap of 0 (the race's "none").
    let best = |r: &[RaceResult]| r.iter().filter_map(|x| x.fastest_lap).filter(|&l| l > 0.0).fold(f64::INFINITY, f64::min);
    let (be, ba) = (best(re), best(ra));
    if be.is_finite() != ba.is_finite() || be.is_finite() && ((ba - be) / be).abs() > tol.fastest_lap_share {
        out.push(format!("fastest lap: expected {be:.3} s, got {ba:.3} s"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trace(xs: &[f64]) -> Trace {
        Trace {
            track: "T".into(),
            sit: "T.SIT".into(),
            rules: "omtm2".into(),
            difficulty: 2,
            seconds: 1.0,
            steps: 60,
            sample_every: 6,
            step: 1.0 / 60.0,
            samples: xs
                .iter()
                .enumerate()
                .map(|(i, &x)| Sample { step: (i as u32 + 1) * 6, trucks: vec![TruckSample { pos: [x, 0.0, 0.0], ..Default::default() }] })
                .collect(),
            race: None,
            run_ms: None,
        }
    }

    #[test]
    fn finds_the_first_sample_out_of_bounds() {
        let tol = Tolerance::default();
        let e = trace(&[0.0, 1.0, 2.0, 3.0]);
        assert_eq!(first_divergence(&e, &trace(&[0.0, 1.1, 2.0, 3.0]), &tol), None);
        let d = first_divergence(&e, &trace(&[0.0, 1.0, 2.5, 9.0]), &tol).unwrap();
        assert_eq!((d.step, d.truck, d.quantity), (18, 0, "pos.x"));
        assert!((agreement_seconds(&e, &trace(&[0.0, 1.0, 2.5, 9.0]), &tol) - 0.3).abs() < 1e-9);
    }

    #[test]
    fn angles_compare_across_the_wrap() {
        let tol = Tolerance::default();
        let mut e = TruckSample::default();
        let mut a = TruckSample::default();
        e.euler[2] = std::f64::consts::PI - 0.001;
        a.euler[2] = -std::f64::consts::PI + 0.001;
        assert_eq!(compare_truck(&e, &a, &tol), None);
    }
}
