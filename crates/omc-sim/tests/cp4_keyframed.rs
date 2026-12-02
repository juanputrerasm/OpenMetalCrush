//! Community Patch 4 beta 0.54 hotfix 2's keyframed collision in the session (OpenMTM2 tests/cp4-keyframed.test.mjs;
//! docs/CP4_EXE_ANALYSIS.md 20, whose author provided no source code): one shape a model under the CommPatch4 physics
//! with CP4 collisions only, posed once a tick on the race clock, drawn on the same clock (`Advance::keyframe_clock`).
//! The test's first case, the soups of an animated model, is in omc-assets (`model::keyframed_collision_soup`).

use omc_sim::session::{Session, StepInput};
use omc_sim::SessionInit;
use openphotex_sim::mtm2::Mtm2Ground;
use serde_json::{json, Value};

/// A closed 40 x 4 x 40 ft slab's triangles centred on `y`, in the game frame (the soups' frame).
fn slab(y: f32) -> Vec<f32> {
    let c = |x: f32, yy: f32, z: f32| [x * 20.0, yy * 2.0 + y, -(z * 20.0)];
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

fn session(rules: &str, cp4_collision: &str, keyframed: bool, race: Value) -> Session {
    // keyframedCollisionSoup of a two-frame model, the second 4 ft higher, half a second a frame.
    let kf = json!({ "frames": [slab(0.0), slab(4.0)], "frameTicks": 32768 });
    let init = json!({
        "heights": vec![50u8; 65536], "clr": vec![0u16; 65536], "textureValues": vec![0i32; 64],
        "boxes": [{
            "positionFt": [1000, 120, 1000], "theta": 0, "phi": 0, "psi": 0, "sizeFt": null, "mass": 0, "type": 0, "priority": 0,
            "bounds": { "min": [-20, -2, -20], "max": [20, 2, 20] }, "sitIndex": 0, "modelName": "REX.BIN", "bvel": null, "hitSound": null,
        }],
        "waterLevelFt": 0, "weather": 0, "difficulty": 1, "rules": rules, "cp4Collision": cp4_collision,
        "collisionSoups": { "REX.BIN": { "positions": slab(0.0), "surfaceTypes": vec![800i16; 12] } },
        "keyframedSoups": if keyframed { json!({ "REX.BIN": kf }) } else { Value::Null },
        "trucks": [{ "truck": {}, "start": { "pos": [500, 110, 500], "heading": 0 }, "autopilot": false }],
        "race": race,
    });
    let init: SessionInit = serde_json::from_value(init).expect("the init");
    Session::new(init).expect("the session")
}

fn cp4(keyframed: bool) -> Session {
    session("cp4", "triangles", keyframed, Value::Null)
}

#[test]
fn under_the_commpatch4_physics_an_animated_box_collides_by_its_moving_triangles_and_is_no_surface() {
    let s = cp4(true);
    let shape = s.level_boxes[0].shape.as_ref().expect("a shape");
    let kf = shape.kf.as_ref().expect("keyframed");
    assert_eq!(kf.posed().clock, Some(0.0));
    // The deck's surface type does not count: a moving shape is no .SRF surface.
    assert_eq!(s.world.ground.tire_surface(1000.0, 123.0, 1000.0), None);
    assert_eq!(cp4(false).world.ground.tire_surface(1000.0, 123.0, 1000.0), Some(800));
}

#[test]
fn classic_boxes_the_openmtm2_physics_and_no_key_frames_keep_the_old_shapes() {
    assert!(session("cp4", "classic", true, Value::Null).level_boxes[0].shape.is_none());
    assert!(cp4(false).level_boxes[0].shape.as_ref().is_some_and(|s| s.kf.is_none()));
    assert!(session("omtm2", "triangles", true, Value::Null).level_boxes[0].shape.is_none());
}

#[test]
fn the_pose_moves_one_tick_before_each_ticks_physics_and_the_reply_draws_it_on_that_clock() {
    let mut s = cp4(true);
    let shape = s.level_boxes[0].shape.clone().expect("a shape");
    let top = || {
        let p = shape.kf.as_ref().unwrap().posed();
        p.tris.iter().skip(1).step_by(3).copied().fold(f64::NEG_INFINITY, f64::max)
    };
    let mut input = StepInput::default();
    let mut r = None;
    // At most four ticks a frame (CP4_EXE_ANALYSIS.md 10.2).
    for at in [0.16, 0.32, 0.42] {
        r = Some(s.advance(at, &mut input, None));
    }
    assert_eq!(shape.kf.as_ref().unwrap().posed().clock, Some(10.0 * 2621.0));
    assert!(top() > 2.0, "the deck has risen: {}", top());
    // Drawn between the last two ticks: the clock less a tick, plus the time past the last one.
    let tick = 2621.0 / 65536.0;
    let clock = r.unwrap().keyframe_clock.expect("a clock");
    assert!((clock - (9.0 * tick + (0.42 - 10.0 * tick))).abs() < 1e-9, "{clock}");
    assert_eq!(session("cp4", "classic", true, Value::Null).advance(0.1, &mut input, None).keyframe_clock, None);
}
