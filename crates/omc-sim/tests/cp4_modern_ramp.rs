//! Community Patch 4 beta 0.55's modern ramps in the session (OpenMTM2 tests/cp4-modern-ramp.test.mjs;
//! docs/CP4_EXE_ANALYSIS.md 25.2, whose author provided no source code): the level's `modernRamp` values reach the truck,
//! under every MTM2 physics model, and a ramp without them flies as before.

use omc_sim::session::{Session, StepInput};
use omc_sim::SessionInit;
use serde_json::{json, Value};

/// The truck's highest speed upward after it has gone up a 64 ft long, 16 ft high ramp at 60 ft/s.
fn launch(rules: &str, substeps: bool, modern: Value) -> f64 {
    let init: SessionInit = serde_json::from_value(json!({
        "heights": vec![50u8; 65536], "clr": vec![0u16; 65536], "textureValues": vec![0i32; 64], "boxes": [],
        "ramps": [{ "positionFt": [1000, 100, 1100], "theta": 0, "phi": 0, "psi": 0, "sizeFt": [64, 40, 16], "mass": 0, "modernRamp": modern, "bounds": null }],
        "waterLevelFt": 0, "weather": 0, "difficulty": 1, "rules": rules, "cp4SubstepsOffline": substeps,
        "trucks": [{ "truck": {}, "start": { "pos": [1000, 106, 1000], "heading": 0 }, "autopilot": false }],
    }))
    .expect("the init");
    let mut s = Session::new(init).expect("the session");
    let mut input = StepInput::default();
    for i in 0..60 {
        s.advance((i + 1) as f64 / 30.0, &mut input, None);
    }
    s.trucks[0].state.bvel[2] = 60.0;
    let mut top = 0.0f64;
    for i in 60..150 {
        s.advance((i + 1) as f64 / 30.0, &mut input, None);
        let st = &s.trucks[0].state;
        if st.tires.iter().all(|t| !(t.compression > 0.0)) {
            top = top.max(openphotex_sim::mtm2::body_to_world(&st.matrix, &st.bvel)[1]);
        }
    }
    top
}

#[test]
fn a_modern_ramps_values_launch_the_truck() {
    for (rules, substeps) in [("cp4", false), ("cp4", true), ("mtm2", false), ("openmtm2", false)] {
        let (plain, high) = (launch(rules, substeps, Value::Null), launch(rules, substeps, json!([100, 150, 100])));
        assert!(plain > 1.0, "{rules}: the truck jumps ({plain})");
        assert!(high > plain + 3.0, "{rules} {substeps}: {high} against {plain}");
    }
}
