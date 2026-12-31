//! Accurate hit spin in the session (OpenMTM2 tests/physics-models.test.mjs; docs/CP4_056_FEATURES.md 5.2, read from
//! Community Patch 4's executable, whose author provided no source code): a choice for the CommPatch4 and OpenMTM2
//! physics, and a prop that takes its model's centre of gravity.

use omc_sim::session::Session;
use omc_sim::SessionInit;
use openphotex_sim::mtm2::world::ground::Mtm2Ground;
use serde_json::json;

fn session(rules: &str, collision: &str, on: bool) -> Session {
    let init: SessionInit = serde_json::from_value(json!({
        "heights": vec![50u8; 65536], "clr": vec![0u16; 65536], "textureValues": vec![0i32; 64],
        "boxes": [{
            "positionFt": [1000, 105, 1100], "theta": 0, "phi": 0, "psi": 0, "sizeFt": null, "mass": 20, "type": 0, "priority": 0,
            "bounds": { "min": [-20, -5, -20], "max": [20, 5, 20] }, "sitIndex": 0, "modelName": "DECK.BIN", "bvel": null, "hitSound": null,
            "physics": { "centerFt": [5.0, 0.0, 0.0], "spin": 2.0 },
        }],
        "waterLevelFt": 0, "weather": 0, "difficulty": 1, "rules": rules, "cp4Collision": collision, "cp4HitSpin": on,
        "trucks": [{ "truck": {}, "start": { "pos": [1000, 106, 1000], "heading": 0 }, "autopilot": false }],
    }))
    .expect("the init");
    Session::new(init).expect("the session")
}

#[test]
fn a_choice_for_the_commpatch4_and_openmtm2_physics() {
    let on = |rules, collision, on| session(rules, collision, on).world.ground.rules().is_some_and(|r| r.hit_spin == Some(true));
    assert!(on("cp4", "triangles", true));
    assert!(on("omtm2", "triangles", true));
    assert!(!on("cp4", "classic", true));
    assert!(!on("mtm2", "triangles", true));
    assert!(!on("mtm1", "triangles", true));
    assert!(!on("omtm2", "triangles", false));
}

#[test]
fn a_prop_takes_its_models_weight() {
    let s = session("cp4", "triangles", true);
    let point = s.level_boxes[0].mass_point.expect("the record");
    assert_eq!((point.at, point.spin), ([5.0, 0.0, 0.0], 2.0));
}
