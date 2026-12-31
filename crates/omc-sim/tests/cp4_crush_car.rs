//! Vehicles that crush by their model's MCRU record in the session (OpenMTM2 tests/model-crush.test.mjs;
//! docs/CP4_056_FEATURES.md 5.1, read from Community Patch 4's executable, whose author provided no source code).

use omc_sim::session::{crush_share, Session};
use omc_sim::SessionInit;
use serde_json::{json, Value};

fn car(x: f64, number: usize) -> Value {
    json!({
        "positionFt": [x, 100, 500], "theta": 0, "phi": 0, "psi": 0, "sizeFt": null, "mass": 0, "type": 5, "priority": 0,
        "bounds": { "min": [-7, 0, -15], "max": [7, 6, 15] }, "sitIndex": number, "modelName": "CAR.BIN", "bvel": null, "hitSound": null,
        "crush": { "car": number, "sinkFt": 2.5 },
    })
}

fn session(rules: &str, collision: &str, boxes: Vec<Value>) -> Session {
    let init: SessionInit = serde_json::from_value(json!({
        "heights": vec![50u8; 65536], "boxes": boxes, "waterLevelFt": 0, "weather": 0, "difficulty": 1, "rules": rules, "cp4Collision": collision,
        "trucks": [{ "truck": {}, "start": { "pos": [500, 114, 500], "heading": 0 }, "autopilot": false }],
    }))
    .expect("the init");
    Session::new(init).expect("the session")
}

#[test]
fn a_crush_car_under_the_commpatch4_and_openmtm2_physics_and_a_solid_box_elsewhere() {
    for rules in ["omtm2", "cp4"] {
        let mut s = session(rules, "triangles", vec![car(500.0, 0)]);
        assert_eq!((s.crush_cars.len(), s.level_boxes.len()), (1, 0));
        for _ in 0..300 {
            s.step(&mut Default::default());
        }
        assert!(crush_share(&s.crush_cars[0]) > 0.3, "{rules}: crushed {}", crush_share(&s.crush_cars[0]));
    }
    let solid = session("mtm2", "triangles", vec![car(500.0, 0)]);
    assert_eq!((solid.crush_cars.len(), solid.level_boxes.len()), (0, 1));
}

#[test]
fn a_row_is_joined_but_with_classic_collision() {
    let joined = |rules, collision| session(rules, collision, vec![car(500.0, 1), car(516.0, 0)]).crush_cars.iter().map(|c| c.joined).collect::<Vec<_>>();
    // In the build's order, not the list's.
    assert_eq!(joined("omtm2", "triangles"), [1, 2]);
    assert_eq!(joined("cp4", "triangles"), [1, 2]);
    assert_eq!(joined("cp4", "classic"), [0, 0]);
}
