//! A computer truck's helicopter sets it down on top of a ground box, not on the terrain under it: the flight ground
//! reads the `.RA0`/`.RA1` box tops as well as the terrain and mesh surfaces (`heliGround`).

use omc_sim::{Session, StepInput};

fn straight(start: [f64; 3], end: [f64; 3]) -> serde_json::Value {
    serde_json::json!({ "ctype": 1, "startFt": start, "endFt": end })
}

#[test]
fn a_computer_trucks_helicopter_sets_it_down_on_top_of_a_ground_box() {
    let mut ra0 = vec![0u8; 65536];
    let mut ra1 = vec![0u8; 65536];
    let cell = 15 * 256 + 15; // the 32 ft cell over the target, x and z 480..512
    ra0[cell] = 55;
    ra1[cell] = 60; // top 120 ft over 100 ft terrain
    let init = serde_json::json!({
        "heights": vec![50u8; 65536], "clr": vec![0u16; 65536], "textureValues": vec![0i32; 64],
        "ra0": ra0, "ra1": ra1, "weather": 0, "difficulty": 1,
        "course": [
            straight([500.0, 100.0, 500.0], [500.0, 100.0, 800.0]),
            straight([500.0, 100.0, 800.0], [800.0, 100.0, 800.0]),
            straight([800.0, 100.0, 800.0], [800.0, 100.0, 500.0]),
            straight([800.0, 100.0, 500.0], [500.0, 100.0, 500.0]),
        ],
        "trucks": [
            { "truck": {}, "start": { "pos": [300.0, 110.0, 300.0], "heading": 0.0 }, "autopilot": false },
            { "truck": {}, "start": { "pos": [500.0, 108.0, 700.0], "heading": 0.0 }, "autopilot": false },
        ],
    });
    let mut s = Session::new(serde_json::from_value(init).unwrap()).unwrap();
    s.trucks[1].recovery.segment = Some(s.world.course[0].clone());
    let mut input = StepInput::default();
    for _ in 0..10 {
        s.step(&mut input);
    }
    s.trucks[1].state.heli_timer = -6.0;
    let (mut flying, mut landed) = (false, None);
    for _ in 0..1200 {
        s.step(&mut input);
        let t = &s.trucks[1];
        if t.state.heli_timer > 0.0 {
            flying = true;
        } else if flying {
            landed = Some(t.state.pos);
            break;
        }
    }
    let landed = landed.expect("the helicopter landed");
    assert!((landed[0] - 500.0).abs() < 1.0 && (landed[2] - 500.0).abs() < 1.0, "{landed:?}");
    assert!(landed[1] >= 120.0, "dropped at {} below the 120 ft ground box top", landed[1]);
    for _ in 0..300 {
        s.step(&mut input);
    }
    assert!(s.trucks[1].state.pos[1] > 120.0, "rests at {} above the box top", s.trucks[1].state.pos[1]);
}
