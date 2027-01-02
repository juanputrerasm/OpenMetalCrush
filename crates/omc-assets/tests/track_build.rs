//! The Rust track build and session init against OpenMTM2's (tools/sim-traces.mjs): for every case under
//! fixtures/sim, the track is built from the same game files and the init assembled as `sessionInit` does, then
//! compared with the case's init.json. Integers, strings, booleans and array lengths must be equal, other numbers
//! within 1e-5 relative or 1e-6 absolute; a missing key equals null. The first differing JSON path is reported.
//!
//! A second check runs the Rust session from the Rust-built init over a few cases and compares it with trace.json as
//! crates/omc-sim/tests/sim_traces.rs does (`OMC_TRACK_TRACES=TPARK-mtm2,...` picks them).
//!
//! `OMC_TRACK_ONLY=TPARK,QUARRY-evo2` limits the cases. Skips when the fixtures or the games are absent.

mod common;

use common::compare;

use omc_assets::pod_set::PodSet;
use omc_assets::session::{init_parts, session_init, InitOptions};
use omc_assets::track::{build_track, BuildOptions, TrackBuild};
use serde_json::{Map, Value};
use std::collections::HashMap;

/// The Rust init as JSON with its typed arrays in `side`.
fn rust_init(build: &TrackBuild, rules: &str, vehicles: Option<Vec<String>>) -> (Value, Vec<Vec<f64>>) {
    let opts = InitOptions { vehicles, ..Default::default() };
    let (mut light, heavy) = init_parts(build, rules, 2, &opts);
    let mut side: Vec<Vec<f64>> = Vec::new();
    let mut put = |v: Vec<f64>| -> Value {
        side.push(v);
        serde_json::json!({ "$rust": side.len() - 1 })
    };
    let f32s = |v: &[f32]| v.iter().map(|&x| x as f64).collect::<Vec<f64>>();
    let m = light.as_object_mut().unwrap();
    if let Some(h) = &heavy.heights {
        m.insert("heights".into(), put(h.iter().map(|&x| x as f64).collect()));
    }
    if let Some(h) = &heavy.heights_ft {
        m.insert("heightsFt".into(), put(f32s(h)));
    }
    if let Some(h) = &heavy.fine_ft {
        m.insert("fineFt".into(), put(f32s(h)));
    }
    if let Some((t, l)) = &heavy.lakes {
        m.insert("lakes".into(), serde_json::json!({ "tileMap": put(t.iter().map(|&x| x as f64).collect()), "levelFt": put(f32s(l)) }));
    }
    m.insert("clr".into(), put(heavy.clr.iter().map(|&x| x as f64).collect()));
    for (k, v) in [("ra0", &heavy.ra0), ("ra1", &heavy.ra1)] {
        if let Some(v) = v {
            m.insert(k.into(), put(v.iter().map(|&x| x as f64).collect()));
        }
    }
    for (k, t) in [("road", &heavy.road), ("meshGround", &heavy.mesh_ground)] {
        if let Some(t) = t {
            let o = serde_json::json!({ "positions": put(f32s(&t.positions)), "surfaceValues": put(t.surface_values.iter().map(|&x| x as f64).collect()) });
            m.insert(k.into(), o);
        }
    }
    if let Some(f) = &heavy.faces {
        m.insert("faces".into(), put(f32s(f)));
    }
    if let Some(Value::Object(soups)) = m.get_mut("collisionSoups") {
        let mut out = Map::new();
        for (k, s) in &heavy.soups {
            let types = s.surface_types.as_ref().map(|t| put(t.iter().map(|&x| x as f64).collect())).unwrap_or(Value::Null);
            out.insert(k.clone(), serde_json::json!({ "positions": put(f32s(&s.positions)), "surfaceTypes": types }));
        }
        *soups = out;
    }
    (light, side)
}

fn cases() -> Vec<(String, String, String)> {
    let Ok(text) = std::fs::read_to_string(common::fixtures().join("sim/index.json")) else { return Vec::new() };
    let index: Vec<Value> = serde_json::from_str(&text).unwrap();
    let only: Option<Vec<String>> = std::env::var("OMC_TRACK_ONLY").ok().map(|s| s.split(',').map(|x| x.trim().to_string()).collect());
    index
        .iter()
        .map(|c| (c["name"].as_str().unwrap().to_string(), c["track"].as_str().unwrap().to_string(), c["rules"].as_str().unwrap().to_string()))
        .filter(|(name, track, _)| only.as_ref().is_none_or(|o| o.iter().any(|w| w == name || w == track)))
        .collect()
}

#[test]
fn track_builds_match_openmtm2_inits() {
    let list = cases();
    if list.is_empty() || common::retail().is_none() {
        eprintln!("no fixtures or no MTM2 install: run `node tools/sim-traces.mjs`");
        return;
    }
    let mut builds: HashMap<String, Option<TrackBuild>> = HashMap::new();
    let mut failures = Vec::new();
    let mut checked = 0;
    for (name, track, rules) in &list {
        let t = common::ref_track(track).unwrap_or_else(|| panic!("{track}: not a reference track"));
        let build = builds.entry(track.clone()).or_insert_with(|| {
            let (vfs, sit) = common::mount_track(&t)?;
            let opts = BuildOptions { truck_files: common::truck_files(&t), ..Default::default() };
            let t0 = std::time::Instant::now();
            let b = build_track(&vfs, &sit, &opts).unwrap_or_else(|e| panic!("{track}: {e}"));
            eprintln!("{track:<10} built in {:.0} ms", t0.elapsed().as_secs_f64() * 1000.0);
            Some(b)
        });
        let Some(build) = build.as_ref() else {
            eprintln!("{name:<18} skipped: its files are not present");
            continue;
        };
        let (mut rust, side) = rust_init(build, rules, t.vehicles.clone());
        if t.game.is_some_and(|(g, _)| g.starts_with("EVO")) {
            // The sounds 4x4 Evolution objects name are OMC's own; OpenMTM2 plays their type's (`evo_object_sounds`).
            for b in rust["boxes"].as_array_mut().unwrap() {
                b["hitSound"] = Value::Null;
            }
        }
        let fixture: Value = serde_json::from_slice(&std::fs::read(common::fixtures().join("sim").join(name).join("init.json")).unwrap()).unwrap();
        if checked == 0 {
            // The comparison sees a change: a number of a box, and a value of a typed array.
            let mut bent = rust.clone();
            bent["trucks"][0]["start"]["heading"] = Value::from(bent["trucks"][0]["start"]["heading"].as_f64().unwrap() + 0.01);
            assert!(compare(&bent, &fixture, "$", "", &side).is_err());
            let mut bent_side = side.clone();
            bent_side[0][1] += 1.0;
            assert!(compare(&rust, &fixture, "$", "", &bent_side).is_err());
        }
        match compare(&rust, &fixture, "$", "", &side) {
            Ok(()) => eprintln!("{name:<18} init matches"),
            Err(e) => {
                eprintln!("{name:<18} DIFFERS at {e}");
                failures.push(format!("{name}: {e}"));
            }
        }
        // The init must read as a session's.
        session_init(build, rules, 2, &InitOptions { vehicles: t.vehicles.clone(), ..Default::default() }).unwrap_or_else(|e| panic!("{name}: {e}"));
        checked += 1;
    }
    eprintln!("{checked} cases checked");
    assert!(failures.is_empty(), "inits differ:\n{}", failures.join("\n"));
}

/// An object keeps the sound it names only where an archive has it; without one its type's sound plays, not silence.
#[test]
fn evo_object_sounds() {
    let t = common::ref_track("QUARRY").unwrap();
    let dir = common::games().join("evo2");
    if !dir.join("SOUND.POD").exists() || common::retail().is_none() {
        eprintln!("no 4x4 Evolution 2 or no MTM2 install");
        return;
    }
    for with in [true, false] {
        let mut mounts = common::retail().unwrap();
        mounts.extend(omc_assets::install::mount_game_folder(&dir, "EVO2").unwrap().into_iter().filter(|m| with || !m.name.to_uppercase().ends_with("SOUND.POD")));
        let build = build_track(&PodSet::new(mounts).scoped("EVO2"), t.sit.unwrap(), &BuildOptions::default()).unwrap();
        let named = build.sim.boxes.iter().filter(|b| b.hit_sound.as_deref() == Some("HIT-METAL3")).count();
        assert_eq!(named > 0, with, "{named} objects, the archive mounted: {with}");
    }
}

mod traces {
    use super::*;
    use omc_sim::session::Session;
    use omc_sim::trace::{first_divergence, race_differences_enveloped, RaceResult, Sample, Tolerance, Trace, TruckSample};
    use omc_sim::StepInput;

    fn r6(x: f64) -> f64 {
        (x * 1e6).round() / 1e6
    }

    /// The Rust session's trace, sampled as tools/sim-traces.mjs samples OpenMTM2's (crates/omc-sim/tests/sim_traces.rs).
    fn run(js: &Trace, init: omc_sim::SessionInit) -> Trace {
        let mut session = Session::new(init).unwrap();
        let step = session.world.step;
        let n = session.trucks.len();
        let mut samples = Vec::new();
        let mut input = StepInput::default();
        for k in 1..=js.steps {
            session.step(&mut input);
            if k % js.sample_every != 0 {
                continue;
            }
            let trucks = (0..n)
                .map(|i| {
                    let s = &session.trucks[i].state;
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
        let race = session.race.as_ref().map(|r| {
            r.trucks
                .iter()
                .take(n)
                .map(|rt| RaceResult {
                    laps: rt.laps as i64,
                    passed: rt.passed as i64,
                    fastest_lap: rt.fastest_lap.is_finite().then_some(rt.fastest_lap),
                    lap_times: Some(rt.lap_times.clone()),
                })
                .collect()
        });
        Trace { samples, race, run_ms: None, step, ..js.clone() }
    }

    #[test]
    fn sessions_from_rust_builds_follow_openmtm2() {
        let want = std::env::var("OMC_TRACK_TRACES").unwrap_or_else(|_| "TPARK-mtm2,CHICAGO-cp4,QUARRY-evo2,LAGUNA-cpr".into());
        if common::retail().is_none() {
            return;
        }
        let tol = Tolerance::default();
        let mut failures = Vec::new();
        for name in want.split(',').map(str::trim) {
            let dir = common::fixtures().join("sim").join(name);
            let Ok(text) = std::fs::read_to_string(dir.join("trace.json")) else { continue };
            let mut js: Trace = serde_json::from_str(&text).unwrap();
            let (track, rules) = name.split_once('-').unwrap();
            let t = common::ref_track(track).unwrap();
            let Some((vfs, sit)) = common::mount_track(&t) else { continue };
            let build = build_track(&vfs, &sit, &BuildOptions { truck_files: common::truck_files(&t), ..Default::default() }).unwrap();
            let init = session_init(&build, rules, 2, &InitOptions { vehicles: t.vehicles.clone(), ..Default::default() }).unwrap();
            let actual = run(&js, init);
            js.step = actual.step;
            let first = first_divergence(&js, &actual, &tol);
            let envelope: Option<Trace> = std::fs::read_to_string(dir.join("envelope.json")).ok().map(|text| {
                let mut p: Trace = serde_json::from_str(&text).unwrap();
                p.step = actual.step;
                p
            });
            let race = race_differences_enveloped(&js, envelope.as_ref(), &actual, &tol);
            eprintln!("{name:<16} {} | {}", first.as_ref().map_or("none".into(), |d| d.to_string()), if race.is_empty() { "race ok".into() } else { race.join("; ") });
            if let Some(d) = first {
                failures.push(format!("{name}: {d}"));
            }
            failures.extend(race.into_iter().map(|r| format!("{name}: {r}")));
        }
        assert!(failures.is_empty(), "outside the tolerances:\n{}", failures.join("\n"));
    }
}
