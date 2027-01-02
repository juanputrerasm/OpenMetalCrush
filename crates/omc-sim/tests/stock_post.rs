//! OMTM2 static pillar contacts on flat ground with a synthetic truck.
use omc_sim::{Session, StepInput};
use serde_json::json;

fn scene(rules: &str, half: f64, offset: f64, yaw: f64, psi: f64) -> Session {
    let cpr = rules == "cpr";
    let scale: f64 = if cpr { 0.45 } else { 1.0 };
    let scrape = [
        [-3.7, 0., 9.2], [3.7, 0., 9.2], [-3.7, 2.6, 9.2], [3.7, 2.6, 9.2],
        [-2.6, 5.2, 2.], [2.6, 5.2, 2.], [-2.1, 5.2, -1.], [2.1, 5.2, -1.],
        [-3.7, 2.8, -10.], [3.7, 2.8, -10.], [-3.7, 0., -10.], [3.7, 0., -10.],
    ];
    let anchors = [
        [4.3, -3.8, 6.3], [-4.3, -3.8, 6.3],
        [4.3, -3.8, -6.3], [-4.3, -3.8, -6.3],
    ];
    let init = json!({
        "heights": vec![50u8;65536], "clr":vec![0u16;65536], "textureValues":vec![0i32;64],
        "weather":0,"difficulty":1,"rules":rules,
        "boxes":[{"positionFt":[1000.+offset,110,1040],"theta":0,"phi":0,"psi":psi,"sizeFt":null,"bounds":{"min":[-half,-13.,-half.min(1.5)],"max":[half,13.,half.min(1.5)]},"mass":0,"type":1,"priority":0,"sitIndex":0,"modelName":"TEST.BIN"}],
        "trucks":[{"truck":{"scrapePoints":scrape,"anchors":anchors,"cpr":cpr,"tire":{"radiusFt":3.*scale,"widthFt":4.*scale}},
            "start":{"pos":[1000.-yaw.tan()*22.,110.,1018.],"heading":yaw},"autopilot":false}]
    });
    Session::new(serde_json::from_value(init).unwrap()).unwrap()
}

#[test]
fn sustained_throttle_at_posts() {
    for psi in [0., -2.408638] {
        for yaw in [0_f64, 0.2, -0.2, 0.5, -0.5] {
            for half in [0.25, 0.5, 1.] {
                for offset in [0., 1.5, 2.5, 3.67, 4.5, 5.5] {
                    let mut s = scene("omtm2", half, offset, yaw, psi);
                    let mut input = StepInput::default();
                    for _ in 0..240 {
                        s.step(&mut input);
                    }
                    input.keys = Some(Default::default());
                    input.keys.as_mut().unwrap().accelerate = true;
                    let mut back = 0_f64;
                    let mut hit = false;
                    for _ in 0..600 {
                        let z = s.trucks[0].state.pos[2];
                        s.step(&mut input);
                        let t = &s.trucks[0].state;
                        assert!(t.pos.iter().chain(t.bvel.iter()).all(|x| x.is_finite()));
                        back = back.max(z - t.pos[2]);
                        hit |= (0..16).any(|i| t.normals[i*3+2] < -0.1 && t.depths[i] >= -0.05);
                        if offset == 0. {
                            assert!(t.pos[2] < 1033.);
                        }
                        if t.pos[2] > 1041. {
                            break;
                        }
                    }
                    assert!(back < 0.25, "snap {back} ft at {psi}, {yaw}, {half}, {offset}");
                    assert!(offset != 0. || hit);
                }
            }
        }
    }
}

#[test]
fn only_resolved_omtm2() {
    for mode in ["mtm1", "mtm2", "omtm2", "cp4", "cpr", "evo1", "evo2"] {
        let s = scene(mode, 0.5, 0., 0., 0.);
        assert_eq!(s.world.rules.swept_posts, mode == "omtm2");
    }
}

#[test]
fn direct_impact_and_separation() {
    for speed in [12., 44., 88.] {
        for half in [0.25, 0.5, 1., 50.] {
            let mut s = scene("omtm2", half, 0., 0., 0.);
            let mut input = StepInput::default();
            for _ in 0..240 {
                s.step(&mut input);
            }
            s.trucks[0].state.bvel[2] = speed;
            let mut contact = false;
            for _ in 0..300 {
                s.step(&mut input);
                let t = &s.trucks[0].state;
                assert!(t.pos[2] < 1032., "passed post at {speed}");
                if (0..16).any(|i| t.normals[3*i+2] < -0.99 && t.depths[i] >= -0.05) {
                    contact = true;
                    break;
                }
            }
            assert!(contact, "no hit at {speed} half {half}");
            let z = s.trucks[0].state.pos[2];
            // Prescribe one separating velocity, then let the solver run freely.
            s.trucks[0].state.bvel[2] = -6.;
            for _ in 0..12 {
                s.step(&mut input);
            }
            assert!(s.trucks[0].state.pos[2] < z - 0.2, "held after release at {speed}");
        }
    }
}

#[test]
fn light_tap_does_not_launch_the_truck() {
    for half in [0.25_f64, 0.5, 1., 5., 50.] {
        for speed in [0.75, 1.5, 3.] {
            let mut s = scene("omtm2", half, 0., 0., 0.);
            let mut input = StepInput::default();
            for _ in 0..240 {
                s.step(&mut input);
            }
            // Start an inch away, coast freely after contact.
            let state = &mut s.trucks[0].state;
            state.pos[2] = 1040. - half.min(1.5) - 9.2 - 1. / 12.;
            state.prev_pos = state.pos;
            let mut hit = false;
            let mut reverse = 0_f64;
            let mut back = 0_f64;
            for _ in 0..120 {
                let state = &mut s.trucks[0].state;
                if !hit {
                    state.bvel[2] = speed;
                }
                let z = state.pos[2];
                s.step(&mut input);
                let state = &s.trucks[0].state;
                hit |= (0..16).any(|i| state.normals[i*3+2] < -0.99 && state.depths[i] >= -1e-6);
                reverse = reverse.max(-state.bvel[2]);
                back = back.max(z - state.pos[2]);
            }
            println!("half={half} speed={speed} hit={hit} reverse={reverse:.4} back={back:.5}");
            assert!(hit && reverse < 0.05 && back < 0.01);
        }
    }
}
