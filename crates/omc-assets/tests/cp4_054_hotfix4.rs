//! Community Patch 4 beta 0.54 hotfix 4 (docs/CP4_EXE_ANALYSIS.md 21 in OpenMTM2; its author published no source
//! code), OpenMTM2 tests/cp4-054-hotfix4.test.mjs: the session reports its surface boxes, the chase cameras keep their
//! line of sight out of the surface models, and the racing line lies on them. The cases on the loop view, the chase
//! camera and the racing line without a mesh are omc-rules tests (`surface_models`, `cameras`, `race_line`); the CP4
//! room's cancel is an omc-net `legacy_session` test.

use omc_assets::render_data::Bounds;
use omc_assets::sim_data::{CollisionBox, Soup};
use omc_assets::surface_models::surface_models_from_build;
use omc_rules::race_line::{race_line_points, LineStraight};
use omc_rules::surface_models::{clear_sight, LineHeights, SURFACE_SIGHT};
use omc_sim::mesh_ground::MeshGround;
use omc_sim::session::Session;
use omc_sim::SessionInit;
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// A closed box's triangles, half sizes `h`, centred on the origin.
fn box_soup(h: [f32; 3]) -> Vec<f32> {
    let c = |x: f32, y: f32, z: f32| [x * h[0], y * h[1], z * h[2]];
    let quads = [
        [c(-1.0, 1.0, -1.0), c(-1.0, 1.0, 1.0), c(1.0, 1.0, 1.0), c(1.0, 1.0, -1.0)],
        [c(-1.0, -1.0, -1.0), c(1.0, -1.0, -1.0), c(1.0, -1.0, 1.0), c(-1.0, -1.0, 1.0)],
        [c(-1.0, -1.0, -1.0), c(-1.0, 1.0, -1.0), c(1.0, 1.0, -1.0), c(1.0, -1.0, -1.0)],
        [c(-1.0, -1.0, 1.0), c(1.0, -1.0, 1.0), c(1.0, 1.0, 1.0), c(-1.0, 1.0, 1.0)],
        [c(-1.0, -1.0, -1.0), c(-1.0, -1.0, 1.0), c(-1.0, 1.0, 1.0), c(-1.0, 1.0, -1.0)],
        [c(1.0, -1.0, -1.0), c(1.0, 1.0, -1.0), c(1.0, 1.0, 1.0), c(1.0, -1.0, 1.0)],
    ];
    quads.iter().flat_map(|[a, b, d, e]| [*a, *b, *d, *a, *d, *e]).flatten().collect()
}

/// A model: its name, position, half sizes, mass and whether its faces are typed (a .SRF).
type Model = (&'static str, [f64; 3], [f64; 3], f64, bool);

/// A deck with a .SRF (typed faces), one without, and a pushable crate with one: only the first is a surface box.
const MODELS: [Model; 3] = [
    ("DECK", [1000.0, 120.0, 1000.0], [20.0, 2.0, 20.0], 0.0, true),
    ("PLAIN", [2000.0, 120.0, 1000.0], [20.0, 2.0, 20.0], 0.0, false),
    ("CRATE", [3000.0, 102.0, 1000.0], [2.0, 2.0, 2.0], 5.0, true),
];

fn soup(half: [f64; 3], typed: bool) -> (Vec<f32>, Option<Vec<i16>>) {
    (box_soup(half.map(|v| v as f32)), typed.then(|| vec![100i16; 12]))
}

fn build_boxes() -> (Vec<CollisionBox>, BTreeMap<String, Soup>) {
    let boxes = MODELS
        .iter()
        .enumerate()
        .map(|(i, &(name, pos, half, mass, _))| CollisionBox {
            position_ft: pos,
            mass,
            bounds: Some(Bounds { min: half.map(|v| -v), max: half }),
            sit_index: i,
            model_name: name.into(),
            ..CollisionBox::default()
        })
        .collect();
    let soups = MODELS
        .iter()
        .map(|&(name, _, half, _, typed)| {
            let (positions, surface_types) = soup(half, typed);
            (name.to_string(), Soup { positions, surface_types })
        })
        .collect();
    (boxes, soups)
}

fn session(rules: &str, cp4_collision: &str, flags: Value) -> Session {
    let boxes: Vec<Value> = MODELS
        .iter()
        .enumerate()
        .map(|(i, &(name, pos, half, mass, _))| {
            json!({
                "positionFt": pos, "theta": 0, "phi": 0, "psi": 0, "sizeFt": null, "mass": mass, "type": 0, "priority": 0,
                "bounds": { "min": half.map(|v| -v), "max": half }, "sitIndex": i, "modelName": name, "bvel": null, "hitSound": null,
            })
        })
        .collect();
    let soups: serde_json::Map<String, Value> = MODELS
        .iter()
        .map(|&(name, _, half, _, typed)| {
            let (positions, types) = soup(half, typed);
            (name.to_string(), json!({ "positions": positions, "surfaceTypes": types }))
        })
        .collect();
    let mut init = json!({
        "heights": vec![50u8; 65536], "clr": vec![0u16; 65536], "textureValues": vec![0i32; 64],
        "boxes": boxes, "waterLevelFt": 0, "weather": 0, "difficulty": 1, "rules": rules, "cp4Collision": cp4_collision,
        "collisionSoups": soups,
        "trucks": [{ "truck": {}, "start": { "pos": [500, 110, 500], "heading": 0 }, "autopilot": false }],
        "race": null,
    });
    if let (Some(m), Value::Object(f)) = (init.as_object_mut(), flags) {
        m.extend(f);
    }
    let init: SessionInit = serde_json::from_value(init).expect("the init");
    Session::new(init).expect("the session")
}

fn track_flag() -> Value {
    json!({ "cp4TrackTriangles": true })
}

#[test]
fn the_session_reports_the_static_srf_models_it_registered_as_surface_boxes() {
    assert_eq!(session("cp4", "triangles", track_flag()).surface_box_sources(), [0]);
    assert_eq!(session("omtm2", "triangles", track_flag()).surface_box_sources(), [0]);
    // No triangles, no surfaces: the MTM2 physics, and CP4 collisions as Classic boxes.
    assert!(session("mtm2", "triangles", track_flag()).surface_box_sources().is_empty());
    assert!(session("cp4", "classic", track_flag()).surface_box_sources().is_empty());
    // The surface box is marked for meshFullSupport, on the level's own box.
    let s = session("cp4", "triangles", track_flag());
    assert!(s.level_boxes[0].surface_box && !s.level_boxes[1].surface_box && !s.level_boxes[2].surface_box);
}

#[test]
fn the_openmtm2_physics_on_any_track_its_surface_models_collide_by_their_triangles() {
    let s = session("omtm2", "triangles", json!({ "surfaceTriangles": true }));
    assert_eq!(s.surface_box_sources(), [0]);
    // Only the surface models take their triangles; the other props keep the game's boxes.
    assert!(s.level_boxes[0].shape.is_some());
    assert!(s.level_boxes[1].shape.is_none() && s.level_boxes[2].shape.is_none());
    // Neither flag (MTM2 or MTM1 physics, Classic boxes): the game's boxes.
    assert!(session("omtm2", "triangles", json!({})).surface_box_sources().is_empty());
    // The flag is the OpenMTM2 physics' own.
    assert!(session("mtm2", "triangles", json!({ "surfaceTriangles": true })).surface_box_sources().is_empty());
}

fn mesh() -> MeshGround {
    let (boxes, soups) = build_boxes();
    surface_models_from_build(&boxes, &soups, &[0], 0.0).expect("a mesh")
}

#[test]
fn the_surface_models_the_boxes_the_session_named_met_either_side() {
    let (boxes, soups) = build_boxes();
    let mesh = mesh();
    assert_eq!(mesh.boxes.len(), 1);
    assert!(surface_models_from_build(&boxes, &soups, &[], 0.0).is_none());
    // Down onto the deck's top (122 ft) and up into its underside (118 ft).
    assert!((mesh.segment_hit(&[1000.0, 130.0, 1000.0], &[1000.0, 110.0, 1000.0]).unwrap() - 8.0 / 20.0).abs() < 1e-6);
    assert!((mesh.segment_hit(&[1000.0, 110.0, 1000.0], &[1000.0, 130.0, 1000.0]).unwrap() - 8.0 / 20.0).abs() < 1e-6);
    assert_eq!(mesh.segment_hit(&[2000.0, 130.0, 1000.0], &[2000.0, 110.0, 1000.0]), None, "no .SRF, no surface model");
}

#[test]
fn the_line_of_sight_from_1_ft_over_the_truck_to_1_5_ft_short_of_the_first_surface_face() {
    assert_eq!(SURFACE_SIGHT.lift_ft, 1.0);
    assert_eq!(SURFACE_SIGHT.margin_ft, 1.5);
    let mesh = mesh();
    let blocked = |a: [f64; 3], b: [f64; 3]| mesh.segment_hit(&a, &b);
    // A truck under the deck, the camera above it: the camera stops 1.5 ft under the deck's underside (118 ft).
    let cam = clear_sight(Some(&blocked), [1000.0, 100.0, 1000.0], [1000.0, 140.0, 1000.0]);
    assert!((cam[1] - 116.5).abs() < 1e-6, "{cam:?}");
    // Nothing in the way, or no surface models: the camera as placed.
    assert_eq!(clear_sight(Some(&blocked), [1500.0, 100.0, 1000.0], [1500.0, 140.0, 1000.0]), [1500.0, 140.0, 1000.0]);
    assert_eq!(clear_sight(None, [1000.0, 100.0, 1000.0], [1000.0, 140.0, 1000.0]), [1000.0, 140.0, 1000.0]);
}

#[test]
fn the_racing_lines_heights_the_surface_under_the_line_kept_near_the_last_the_grounds_when_it_jumps() {
    let mesh = mesh();
    let blocked = |a: [f64; 3], b: [f64; 3]| mesh.segment_hit(&a, &b);
    let terrain = |_: f64, _: f64| 100.0;
    // On the deck (top 122) with the course's height 121: the deck.
    let mut h = LineHeights::new(&terrain, Some(&blocked));
    assert!((h.height(1000.0, 1000.0, 121.0) - 122.0).abs() < 1e-6);
    // The course's height far above the deck (130 - 24 > 122): the deck is not looked for there; with no last, the ground.
    let mut h = LineHeights::new(&terrain, Some(&blocked));
    assert_eq!(h.height(1000.0, 1000.0, 160.0), 100.0);
    // With a last height on the deck, the deck is found again near it (122 within 12 up, 30 down of 122).
    assert!((h.height(1000.0, 1000.0, 121.0) - 122.0).abs() < 1e-6);
    assert!((h.height(1000.0, 1000.0, 160.0) - 122.0).abs() < 1e-6, "kept near the last");
    // Off the deck, the ground 22 ft under the last: under 30, the ground.
    assert_eq!(h.height(2000.0, 1000.0, 160.0), 100.0);
    // Without surface models: the ground, always.
    assert_eq!(LineHeights::new(&terrain, None).height(1000.0, 1000.0, 121.0), 100.0);
}

#[test]
fn the_racing_line_lies_on_the_deck_it_crosses() {
    // Not in the JS test: the line and its heights together, across the deck and back (the course 121 ft high).
    let mesh = mesh();
    let blocked = |a: [f64; 3], b: [f64; 3]| mesh.segment_hit(&a, &b);
    let terrain = |_: f64, _: f64| 100.0;
    let mut h = LineHeights::new(&terrain, Some(&blocked));
    let line = [LineStraight { start_ft: [990.0, 121.0, 1000.0], end_ft: [1010.0, 121.0, 1000.0], ctype: Some(1) }];
    let pts = race_line_points(&line, &mut |x, z, c, d| h.sample(x, z, c, d));
    assert!(!pts.is_empty() && pts.iter().all(|p| (p[1] - 122.35).abs() < 1e-6), "{pts:?}");
}

/// A 400 ft square deck (top at 122 ft, the terrain about 16 ft under it) with a course round it, the player's truck
/// on the terrain beside it.
fn deck_session(rules: &str, flags: Value) -> Session {
    let half = [200.0, 2.0, 200.0];
    let (positions, types) = soup(half, true);
    let mut init = json!({
        "heights": vec![50u8; 65536], "clr": vec![0u16; 65536], "textureValues": vec![0i32; 64],
        "boxes": [{
            "positionFt": [1000, 120, 1000], "theta": 0, "phi": 0, "psi": 0, "sizeFt": null, "mass": 0, "type": 0, "priority": 0,
            "bounds": { "min": half.map(|v| -v), "max": half }, "sitIndex": 0, "modelName": "DECK", "bvel": null, "hitSound": null,
        }],
        "waterLevelFt": 0, "weather": 0, "difficulty": 1, "rules": rules, "cp4Collision": "triangles",
        "collisionSoups": { "DECK": { "positions": positions, "surfaceTypes": types } },
        "course": [
            { "startFt": [900, 122, 850], "endFt": [1100, 122, 850], "ctype": 1 },
            { "startFt": [1150, 122, 900], "endFt": [1150, 122, 1100], "ctype": 1 },
            { "startFt": [1100, 122, 1150], "endFt": [900, 122, 1150], "ctype": 1 },
            { "startFt": [850, 122, 1100], "endFt": [850, 122, 900], "ctype": 1 },
        ],
        "trucks": [{ "truck": {}, "start": { "pos": [1300, 110, 1000], "heading": 0 }, "autopilot": false }],
        "race": null,
    });
    if let (Some(m), Value::Object(f)) = (init.as_object_mut(), flags) {
        m.extend(f);
    }
    Session::new(serde_json::from_value::<SessionInit>(init).expect("the init")).expect("the session")
}

/// The truck's height once the helicopter has set it down and it has come to rest.
fn heli_rest_height(mut s: Session) -> f64 {
    use omc_sim::session::StepInput;
    for _ in 0..60 {
        s.step(&mut StepInput::default());
    }
    let terrain = s.trucks[0].state.pos[1];
    assert!(terrain < 112.0, "the truck starts on the terrain beside the deck: {terrain}");
    s.step(&mut StepInput { helicopter: true, ..StepInput::default() });
    for _ in 0..900 {
        s.step(&mut StepInput::default());
    }
    s.trucks[0].state.pos[1]
}

// OpenMTM2 629cb0c (the helicopter sets a truck down on the course's surface: sim-worker.js `courseGround`,
// `flightGround`) with 7b6a923 (under the OpenMTM2 physics any track's surface models collide by their triangles, so
// they are the meshes the helicopter asks): the Helicopter key sets the truck down on a surface model's deck, not on
// the terrain under it.
#[test]
fn the_helicopter_sets_the_truck_down_on_a_surface_models_deck() {
    let on_deck = |y: f64| (122.0..132.0).contains(&y);
    let y = heli_rest_height(deck_session("omtm2", json!({ "surfaceTriangles": true })));
    assert!(on_deck(y), "OpenMTM2 physics, any track: {y}");
    let y = heli_rest_height(deck_session("omtm2", json!({ "cp4TrackTriangles": true })));
    assert!(on_deck(y), "OpenMTM2 physics, a CP4 track: {y}");
    let y = heli_rest_height(deck_session("cp4", json!({})));
    assert!(on_deck(y), "CommPatch4 physics: {y}");
    // MTM2 Classic uses the deck's solid collision box to set the drop height.
    let y = heli_rest_height(deck_session("mtm2", json!({})));
    assert!(on_deck(y), "MTM2 physics: {y}");
}
