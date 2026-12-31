//! Community Patch 4 beta 0.56's loops built of flat boxes (docs/CP4_056_FEATURES.md 5.3 in OpenMTM2; its author
//! published no source code), OpenMTM2 tests/cp4-056-box-loops.test.mjs: the session finds them under the OpenMTM2 and
//! CommPatch4 physics, and the chase cameras meet them.

use omc_assets::render_data::Bounds;
use omc_assets::sim_data::CollisionBox;
use omc_assets::surface_models::{camera_hit, loop_plates_from_build};
use omc_sim::session::Session;
use omc_sim::SessionInit;
use serde_json::{json, Value};

const R: f64 = 45.0;
const CY: f64 = 100.0 + R;
const CZ: f64 = 1000.0;

/// A crate with a model, a flat slab, then a ring of 24 flat boxes facing in.
fn boxes() -> Vec<CollisionBox> {
    let mut list = vec![
        CollisionBox { position_ft: [3000.0, 102.0, 1000.0], bounds: Some(Bounds { min: [-2.0; 3], max: [2.0; 3] }), model_name: "CRATE".into(), ..CollisionBox::default() },
        CollisionBox { position_ft: [3000.0, 100.0, 2000.0], size_ft: Some([40.0, 40.0, 1.0]), ..CollisionBox::default() },
    ];
    let long = 2.0 * (R + 1.0) * (std::f64::consts::PI / 24.0).tan() + 0.4;
    list.extend((0..24).map(|i| {
        let a = (i as f64 * 15.0).to_radians();
        CollisionBox { position_ft: [1000.0, CY - a.cos() * (R + 0.5), CZ + a.sin() * (R + 0.5)], theta: -a, size_ft: Some([long, 60.0, 1.0]), ..CollisionBox::default() }
    }));
    list
}

fn loops(rules: &str, collision: &str, bvel: Option<[f64; 3]>) -> Vec<usize> {
    let list: Vec<Value> = boxes()
        .iter()
        .map(|b| {
            json!({
                "positionFt": b.position_ft, "theta": b.theta, "phi": 0, "psi": 0, "sizeFt": b.size_ft, "mass": 0, "type": 0, "priority": 0,
                "bounds": b.bounds.as_ref().map(|x| json!({ "min": x.min, "max": x.max })), "sitIndex": 0,
                "modelName": (!b.model_name.is_empty()).then_some(&b.model_name), "bvel": bvel, "hitSound": null,
            })
        })
        .collect();
    let init: SessionInit = serde_json::from_value(json!({
        "heights": vec![50u8; 65536], "clr": vec![0u16; 65536], "textureValues": vec![0i32; 64],
        "boxes": list, "waterLevelFt": 0, "weather": 0, "difficulty": 1, "rules": rules, "cp4Collision": collision,
        "trucks": [{ "truck": {}, "start": { "pos": [500, 110, 500], "heading": 0 }, "autopilot": false }], "race": null,
    }))
    .expect("the init");
    let s = Session::new(init).expect("the session");
    let found = s.loop_box_sources().to_vec();
    assert_eq!(s.level_boxes.iter().filter(|b| b.loop_sides.is_some()).count(), found.len());
    found
}

#[test]
fn the_session_finds_the_loop_under_the_openmtm2_and_commpatch4_physics_only() {
    let ring: Vec<usize> = (2..26).collect();
    assert_eq!(loops("omtm2", "triangles", None), ring);
    assert_eq!(loops("cp4", "triangles", None), ring);
    assert!(loops("cp4", "classic", None).is_empty());
    assert!(loops("mtm2", "triangles", None).is_empty());
    assert!(loops("mtm1", "triangles", None).is_empty());
    assert!(loops("omtm2", "triangles", Some([0.0, 0.0, 10.0])).is_empty(), "moving boxes");
}

#[test]
fn the_chase_cameras_line_of_sight_stops_at_the_loops_boxes() {
    let all: Vec<usize> = (0..26).collect();
    let plates = loop_plates_from_build(&boxes(), &all);
    assert_eq!(plates.len(), 25, "every one with no model");
    let (from, to) = ([1000.0, CY, CZ], [1000.0, CY - 2.0 * R, CZ]);
    assert!((camera_hit(None, &plates, 8192.0, from, to).unwrap() - 0.5).abs() < 1e-9);
    assert_eq!(camera_hit(None, &plates, 8192.0, from, [1000.0, CY - R / 2.0, CZ]), None);
    assert_eq!(camera_hit(None, &[], 8192.0, from, to), None);
}
