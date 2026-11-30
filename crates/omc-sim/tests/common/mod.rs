//! The reference traces `tools/sim-traces.mjs` writes under fixtures/sim/ (git-ignored, from local game files).
#![allow(dead_code)]

use omc_sim::trace::Trace;
use omc_sim::SessionInit;
use serde_json::Value;
use std::path::PathBuf;

/// fixtures/sim at the workspace root, or OMC_SIM_FIXTURES.
pub fn fixtures() -> PathBuf {
    std::env::var_os("OMC_SIM_FIXTURES")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/sim"))
}

/// The cases present, by name (`TPARK-omtm2`...), sorted. Empty when the fixtures were never generated.
pub fn cases() -> Vec<String> {
    let Ok(dir) = std::fs::read_dir(fixtures()) else { return Vec::new() };
    let mut out: Vec<String> = dir
        .filter_map(|e| e.ok())
        .filter(|e| e.path().join("trace.json").is_file())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    out.sort();
    out
}

pub struct Case {
    pub name: String,
    pub trace: Trace,
}

pub fn load(name: &str) -> Case {
    let dir = fixtures().join(name);
    let read = |f: &str| std::fs::read(dir.join(f)).unwrap_or_else(|e| panic!("{name}/{f}: {e}"));
    let trace: Trace = serde_json::from_slice(&read("trace.json")).unwrap_or_else(|e| panic!("{name}/trace.json: {e}"));
    Case { name: name.to_string(), trace }
}

/// The case's init as the session's payload (its typed arrays decoded by omc-sim's `fixtures` feature).
pub fn session_init(case: &Case) -> SessionInit {
    let dir = fixtures().join(&case.name);
    let bytes = std::fs::read(dir.join("init.json")).unwrap_or_else(|e| panic!("{}/init.json: {e}", case.name));
    serde_json::from_slice(&bytes).unwrap_or_else(|e| panic!("{}/init.json as a SessionInit: {e}", case.name))
}

/// A trace as JSON, for looking at a run by hand.
pub fn trace_json(t: &Trace) -> String {
    let samples: Vec<Value> = t
        .samples
        .iter()
        .map(|s| {
            serde_json::json!({
                "step": s.step,
                "trucks": s.trucks.iter().map(|x| serde_json::json!({
                    "pos": x.pos, "euler": x.euler, "bvel": x.bvel, "segment": x.segment, "heli": x.heli,
                    "wheelsDown": x.wheels_down, "checkpoint": x.checkpoint, "passed": x.passed, "laps": x.laps,
                    "raceState": x.race_state,
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    serde_json::json!({ "track": t.track, "rules": t.rules, "steps": t.steps, "samples": samples }).to_string()
}
