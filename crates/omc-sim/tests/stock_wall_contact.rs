//! Controlled low-speed contact with a static wall or broad post through every public race physics mode.
use omc_sim::{Session, StepInput};
use serde_json::json;

fn scene(rules: &str, pole: bool, angle: f64) -> Session {
    let cpr = rules == "cpr";
    let scale: f64 = if cpr { 0.45 } else { 1.0 };
    let scrape: Vec<[f64; 3]> = [9.2, -9.2]
        .iter()
        .flat_map(|&z| {
            [-3.67, 3.67]
                .into_iter()
                .flat_map(move |x| [0., 2.56, -1.].map(|y| [x * scale, y * scale, z * scale]))
        })
        .collect();
    let anchors = [
        [3.67, -4., 5.67],
        [-3.67, -4., 5.67],
        [3.67, -4., -5.67],
        [-3.67, -4., -5.67],
    ]
    .map(|p| p.map(|v| v * scale));
    let half = if pole { 5.0 } else { 50.0 }; // narrow posts are exercised in stock_post.rs
    let init = json!({
        "heights": vec![50u8;65536], "clr":vec![0u16;65536], "textureValues":vec![0i32;64],
        "weather":0,"difficulty":1,"rules":rules,
        "boxes":[{"positionFt":[1000,110,1040],"theta":0,"phi":0,"psi":0,"sizeFt":null,"bounds":{"min":[-half,-10.,-1.5],"max":[half,10.,1.5]},"mass":0,"type":1,"priority":0,"sitIndex":0,"modelName":"TEST.BIN"}],
        "trucks":[{"truck":{"scrapePoints":scrape,"anchors":anchors,"cpr":cpr,"tire":{"radiusFt":3.*scale,"widthFt":4.*scale}},
            "start":{"pos":[1000.-angle.sin()*12.,110.,1018.],"heading":angle},"autopilot":false}]
    });
    Session::new(serde_json::from_value(init).unwrap()).unwrap()
}

#[test]
fn creep_against_wall_or_pole() {
    for rules in ["mtm1", "mtm2", "omtm2", "cp4", "evo1", "evo2", "cpr"] {
        for pole in [false, true] {
            for angle in [0_f64, 0.18] {
                let mut s = scene(rules, pole, angle);
                let mut input = StepInput::default();
                for _ in 0..240 {
                    s.step(&mut input);
                }
                let start = s.trucks[0].state.pos[2];
                let initial_y = s.trucks[0].state.pos[1];
                let mut max_back: f64 = 0.;
                let mut touched = 0;
                let mut max_depth: f64 = 0.;
                for _ in 0..2000 {
                    let before = s.trucks[0].state.pos[2];
                    s.trucks[0].state.bvel[2] = 1.5;
                    s.step(&mut input);
                    let t = &s.trucks[0].state;
                    max_back = max_back.max(before - t.pos[2]);
                    for i in 0..16 {
                        if t.normals[i * 3 + 2] < -0.999 && t.normals[i * 3 + 1].abs() < 1e-8 {
                            if t.depths[i] >= -0.05 {
                                touched += 1;
                            }
                            max_depth = max_depth.max(t.depths[i]);
                        }
                    }
                    assert!(t.pos.iter().chain(t.bvel.iter()).all(|v| v.is_finite()));
                }
                let end = s.trucks[0].state.pos[2];
                println!("{rules:6} pole={pole} angle={angle}: backward {:.4} in, start {start:.2} end {end:.2} contact samples {touched} y={initial_y:.2} max depth {:.4} in", max_back*12.,max_depth*12.);
                assert!(
                    touched > 100,
                    "{rules} {pole} {angle}: never reached contact"
                );
                assert!(end < 1039., "{rules} {pole} {angle}: passed the obstacle");
                if rules == "omtm2" {
                    assert!(max_depth < 1e-5, "OMTM2 retained {max_depth} ft");
                } else {
                    // The ported rules keep the original delayed correction.
                    assert!(max_depth > 1e-5 && max_depth <= 0.25 + 1e-5,
                        "{rules} pole={pole} angle={angle}: unexpected overlap {max_depth} ft");
                }
            }
        }
    }
}

#[test]
fn a_fast_approach_still_hits_the_wall() {
    for rules in ["mtm1", "mtm2", "omtm2", "cp4", "evo1", "evo2", "cpr"] {
        let mut s = scene(rules, false, 0.0);
        let mut input = StepInput::default();
        for _ in 0..240 {
            s.step(&mut input);
        }
        s.trucks[0].state.bvel[2] = 88.0; // 60 mph
        let mut contact = false;
        let mut furthest = f64::NEG_INFINITY;
        let mut speed_after_contact: f64 = 88.0;
        for _ in 0..180 {
            s.step(&mut input);
            let t = &s.trucks[0].state;
            furthest = furthest.max(t.pos[2]);
            contact |= (0..16).any(|i| t.normals[i * 3 + 2] < -0.999 && t.depths[i] >= -0.05);
            if contact {
                speed_after_contact = speed_after_contact.min(t.bvel[2]);
            }
            assert!(t.pos.iter().chain(t.bvel.iter()).all(|v| v.is_finite()));
        }
        println!("{rules}: contact={contact}, furthest={furthest:.3}, speed after contact={speed_after_contact:.3}");
        assert!(contact, "{rules}: did not reach the wall");
        assert!(furthest < 1039., "{rules}: tunnelled through the wall");
        assert!(
            speed_after_contact < 44.,
            "{rules}: lost no appreciable speed on impact"
        );
    }
}

#[test]
fn projection_follows_the_resolved_mode() {
    use omc_rules::settings::{resolve_physics, Physics};
    for (setting, vehicle, track, expected) in [
        (Physics::Auto, "BIGFOOT.TRK", "MTM2", Physics::Omtm2),
        (Physics::Auto, "MTM1:BIGFOOT.TRK", "MTM2", Physics::Mtm1),
        (Physics::Auto, "BIGFOOT.TRK", "MTM1", Physics::Mtm2),
        (Physics::Omtm2, "BIGFOOT.TRK", "EVO2", Physics::Evo2),
        (Physics::Track, "EVO1:TRUCK.TRK", "MTM2", Physics::Omtm2),
    ] {
        let resolved = resolve_physics(setting, Some(vehicle), Some(track));
        assert_eq!(resolved, expected);
        let race = scene(resolved.as_str(), false, 0.);
        assert_eq!(race.world.rules.projected_obstacle_skin, expected == Physics::Omtm2);
        assert_eq!(race.world.rules.swept_posts, expected == Physics::Omtm2);
    }
}
