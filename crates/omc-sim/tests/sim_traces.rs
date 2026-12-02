//! The Rust session against OpenMTM2's on the reference tracks (tools/sim-traces.mjs): each case's init builds a
//! `Session`, which runs the same steps and is sampled the same way as the JS session was; the two traces are then
//! compared with `omc_sim::trace` (closely over the opening seconds, as a race over the whole run).
//!
//! `OMC_SIM_ONLY=TPARK-omtm2,...` runs only those cases; `OMC_SIM_DUMP=dir` writes each Rust trace there as JSON;
//! Where a case has `envelope.json` (OpenMTM2 with every start moved 1e-9 ft), its row is printed too: the chaos the
//! tolerances are measured against.
//!
//! The samples are compared in simulated seconds: a CP4 session steps 40 ms, not 1/60 s.

mod common;

use common::{cases, fixtures, Case};
use omc_sim::session::Session;
use omc_sim::trace::{agreement_seconds, first_divergence, race_differences, race_differences_enveloped, RaceResult, Sample, Tolerance, Trace, TruckSample};
use omc_sim::{SessionInit, StepInput};
use std::time::Instant;

fn r6(x: f64) -> f64 {
    (x * 1e6).round() / 1e6
}

/// The Rust session's trace of a case, as tools/sim-traces.mjs samples OpenMTM2's.
fn run(case: &Case, init: SessionInit) -> (Trace, f64) {
    let js = &case.trace;
    let mut session = Session::new(init).unwrap_or_else(|e| panic!("{}: {e}", case.name));
    let step = session.world.step;
    let n = session.trucks.len();
    let mut samples = Vec::new();
    let mut input = StepInput::default();
    let t0 = Instant::now();
    for k in 1..=js.steps {
        session.step(&mut input);
        if k % js.sample_every != 0 {
            continue;
        }
        let trucks = (0..n)
            .map(|i| {
                let t = &session.trucks[i];
                let s = &t.state;
                let rt = session.race.as_ref().and_then(|r| r.trucks.get(i));
                TruckSample {
                    pos: s.pos.map(r6),
                    euler: s.euler.map(r6),
                    bvel: s.bvel.map(r6),
                    segment: Some(s.ap.segment as i64),
                    heli: s.heli_timer > 0.0,
                    wheels_down: s.tires.iter().filter(|w| w.on_ground).count() as u32,
                    checkpoint: rt.map(|r| r.checkpoint as i64),
                    passed: rt.map(|r| r.passed as i64),
                    laps: rt.map(|r| r.laps as i64),
                    race_state: rt.map(|r| r.state as i64),
                }
            })
            .collect();
        samples.push(Sample { step: k, trucks });
    }
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    let race = session.race.as_ref().map(|r| {
        r.trucks
            .iter()
            .take(n)
            .map(|rt| RaceResult {
                laps: rt.laps as i64,
                passed: rt.passed as i64,
                fastest_lap: if rt.fastest_lap.is_finite() { Some(rt.fastest_lap) } else { None },
                lap_times: Some(rt.lap_times.clone()),
            })
            .collect()
    });
    let trace = Trace { samples, race, run_ms: None, step, ..js.clone() };
    (trace, ms)
}

#[test]
fn sessions_agree_with_openmtm2() {
    let mut names = cases();
    if names.is_empty() {
        eprintln!("no fixtures under {}: run `node tools/sim-traces.mjs`", fixtures().display());
        return;
    }
    if let Ok(only) = std::env::var("OMC_SIM_ONLY") {
        let want: Vec<String> = only.split(',').map(|s| s.trim().to_string()).collect();
        names.retain(|n| want.iter().any(|w| n == w || n.starts_with(&format!("{w}-"))));
    }
    let tol = Tolerance::default();
    let dump = std::env::var_os("OMC_SIM_DUMP").map(std::path::PathBuf::from);
    let mut failures = Vec::new();
    eprintln!("{:<16} {:>8} {:>9} {:>9}  {:<60} race", "case", "agree s", "rust ms", "js ms", "first divergence (tight window)");
    for name in &names {
        let mut case = common::load(name);
        let init: SessionInit = common::session_init(&case);
        let (actual, ms) = run(&case, init);
        // The recorded `step` is the module's 1/60 s; the session's own is CP4's tick under its rules.
        case.trace.step = actual.step;
        if let Some(dir) = &dump {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join(format!("{name}.json")), common::trace_json(&actual)).unwrap();
        }
        let js = &case.trace;
        let agree = agreement_seconds(js, &actual, &tol);
        let first = first_divergence(js, &actual, &tol);
        let envelope: Option<Trace> = std::fs::read_to_string(common::fixtures().join(name).join("envelope.json")).ok().map(|text| {
            let mut p: Trace = serde_json::from_str(&text).unwrap();
            p.step = actual.step;
            p
        });
        let race = race_differences_enveloped(js, envelope.as_ref(), &actual, &tol);
        let totals = |t: &Trace| {
            let r = t.race.as_deref().unwrap_or(&[]);
            let passed: i64 = r.iter().map(|x| x.passed).sum();
            let best = r.iter().filter_map(|x| x.fastest_lap).filter(|&l| l > 0.0).fold(f64::INFINITY, f64::min);
            format!("{passed} cp, best {}", if best.is_finite() { format!("{best:.2} s") } else { "-".into() })
        };
        eprintln!(
            "{:<16} {:>8.1} {:>9.0} {:>9}  {:<60} {} | js {} | rust {}",
            name,
            agree,
            ms,
            js.run_ms.map_or("?".into(), |v| format!("{v:.0}")),
            first.as_ref().map_or("none".into(), |d| d.to_string()),
            if race.is_empty() { "ok".into() } else { race.join("; ") },
            totals(js),
            totals(&actual)
        );
        if let Some(d) = first {
            failures.push(format!("{name}: {d}"));
        }
        for r in race {
            failures.push(format!("{name}: {r}"));
        }
        {
            if let Some(p) = &envelope {
                let pr = race_differences(&case.trace, p, &tol);
                eprintln!("{:<16} {:>8.1}  (OpenMTM2 perturbed by 1e-9 ft) {} | {}", "", agreement_seconds(&case.trace, p, &tol), pr.join("; "), totals(p));
            }
        }
    }
    assert!(failures.is_empty(), "outside the tolerances:\n{}", failures.join("\n"));
}
