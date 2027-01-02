use super::*;

fn script(source: &str) -> Script {
    Script::new(source, 1).unwrap()
}

#[test]
fn a_hook_reads_the_block_and_its_settings_and_changes_its_results() {
    let mut s = script(
        "let n = 0;
         export default {
           beforeDrive(wheel, truck, game) { n++; if (!wheel.front && truck.handbrake && game.settings.on) wheel.brake = 1; wheel.torqueScale = n; wheel.force = 9; },
           afterDrive(wheel, truck) { wheel.force = wheel.drive * 0.5; wheel.spin = truck.gearRatio; },
         };",
    );
    assert!(s.has(Stage::BeforeDrive) && s.has(Stage::AfterDrive));
    s.set_settings(r#"{"game":{"on":true}}"#).unwrap();
    s.block()[slot::WHEEL] = 2.0;
    s.block()[slot::HANDBRAKE] = 1.0;
    s.block()[slot::GEAR_RATIO] = -3.0;
    s.call(Stage::BeforeDrive).unwrap();
    assert_eq!((s.block()[slot::BRAKE], s.block()[slot::TORQUE_SCALE], s.block()[slot::FORCE]), (1.0, 1.0, 0.0));
    s.block()[slot::DRIVE] = 400.0;
    s.block()[slot::GRIP_SCALE] = 1.0;
    s.call(Stage::AfterDrive).unwrap();
    assert_eq!((s.block()[slot::FORCE], s.block()[slot::SPIN], s.block()[slot::GRIP_SCALE]), (200.0, -3.0, 1.0));
    // Its variables keep their values.
    s.call(Stage::BeforeDrive).unwrap();
    assert_eq!(s.block()[slot::TORQUE_SCALE], 2.0);
}

#[test]
fn after_drive_alone_still_knows_its_wheel() {
    let mut s = script("export default { afterDrive(wheel, truck) { wheel.spin = wheel.index + truck.throttle; } }");
    assert!(!s.has(Stage::BeforeDrive));
    s.block()[slot::WHEEL] = 3.0;
    s.block()[slot::THROTTLE] = 0.5;
    s.call(Stage::AfterDrive).unwrap();
    assert_eq!(s.block()[slot::SPIN], 3.5);
}

#[test]
fn a_failed_call_gives_the_results_back_as_they_were() {
    for (body, said) in [
        ("wheel.brake = 7; throw new Error('no such gear')", "no such gear (MAIN.JS, line 1)"),
        ("wheel.brake = NaN", "it gave a number that cannot be used"),
        ("wheel.brake = 1e300", "it gave a number that cannot be used"),
        ("wheel.brake = 7; for (;;);", "it did not finish in the time it has"),
        ("try { for (;;); } finally { for (;;); }", "it did not finish in the time it has"),
        ("/(a+)+b/.test('a'.repeat(40))", "it did not finish in the time it has"),
        ("const f = () => f() + 1; f()", "Maximum call stack size exceeded (MAIN.JS, line 1)"),
    ] {
        let mut s = script(&format!("export default {{ beforeDrive(wheel) {{ {body} }} }}"));
        s.block()[slot::BRAKE] = 0.25;
        assert_eq!(s.call(Stage::BeforeDrive).unwrap_err(), said, "{body}");
        assert_eq!(s.block()[slot::BRAKE], 0.25, "{body}");
    }
    let mut hog = script("export default { beforeDrive() { const a = []; for (;;) a.push(new Array(1000).fill(1)); } }");
    assert!(hog.call(Stage::BeforeDrive).is_err());
}

#[test]
fn the_box_has_the_language_and_nothing_else() {
    let mut s = script(
        "const gone = ['Date', 'performance', 'fetch', 'setTimeout', 'process', 'require', 'std', 'os', 'print', 'console'].filter((n) => n in globalThis);
         export default { beforeDrive(wheel) { wheel.brake = gone.length; wheel.torqueRpm = Math.random(); } };",
    );
    s.call(Stage::BeforeDrive).unwrap();
    assert_eq!(s.block()[slot::BRAKE], 0.0);
    // The host's own start, so two machines draw the same numbers.
    let first = s.block()[slot::TORQUE_RPM];
    assert!((0.0..1.0).contains(&first) && first == 0.6270739405881613);
}

#[test]
fn code_that_cannot_start_says_why() {
    let why = |source: &str| Script::new(source, 1).err().expect("it started");
    assert!(why("export default {").contains("MAIN.JS, line 1"));
    assert_eq!(why("throw new Error('bad day')"), "bad day (MAIN.JS, line 1)");
    assert_eq!(why("const a = 1;"), "MAIN.JS has no default export");
    assert_eq!(why("export default 4;"), "MAIN.JS has no default export");
    assert_eq!(why("export default { beforeDrive: 4 };"), "beforeDrive is not a function");
    assert_eq!(why("export default { tick() {} };"), "this version of the game cannot run tick");
    assert_eq!(why("await new Promise(() => {}); export default {};"), "MAIN.JS must not wait at its top level");
    assert_eq!(why("for (;;); export default {};"), "it did not finish in the time it has");
    assert!(!why("import x from 'fs'; export default {};").is_empty());
    // A chain of small jobs that never ends: none is run.
    assert!(Script::new("const f = () => Promise.resolve().then(f); f(); export default {};", 1).is_ok());
}

#[test]
fn a_script_runs_on_another_thread_than_the_one_that_made_it() {
    // QuickJS limits native stack bytes, not JavaScript recursion depth. Keep this well below the
    // limit on every platform: this test is about moving the runtime, not how deep it can recurse.
    let mut s = script(
        "let calls = 0; const deep = (n) => n ? deep(n - 1) + 1 : 0;
         export default { beforeDrive(w) { w.brake = deep(16) + ++calls; } };",
    );
    s.call(Stage::BeforeDrive).unwrap();
    assert_eq!(s.block()[slot::BRAKE], 17.0);
    let mut s = std::thread::spawn(move || {
        s.block()[slot::BRAKE] = 0.0;
        s.call(Stage::BeforeDrive).unwrap();
        s
    })
    .join()
    .unwrap();
    assert_eq!(s.block()[slot::BRAKE], 18.0);
    s.block()[slot::BRAKE] = 0.0;
    s.call(Stage::BeforeDrive).unwrap();
    assert_eq!(s.block()[slot::BRAKE], 19.0);
}

#[test]
fn the_stack_limit_still_applies_after_moving_a_script_to_another_thread() {
    let mut s = script("const f = () => f() + 1; export default { beforeDrive(wheel, truck) { wheel.brake = 7; if (truck.handbrake) f(); } };");
    std::thread::spawn(move || {
        s.call(Stage::BeforeDrive).unwrap();
        assert_eq!(s.block()[slot::BRAKE], 7.0);
        s.block()[slot::BRAKE] = 0.25;
        s.block()[slot::HANDBRAKE] = 1.0;
        assert_eq!(
            s.call(Stage::BeforeDrive).unwrap_err(),
            "Maximum call stack size exceeded (MAIN.JS, line 1)"
        );
        assert_eq!(s.block()[slot::BRAKE], 0.25);
    })
    .join()
    .unwrap();
}

#[test]
fn a_driveline_is_given_the_truck_and_its_wheels_and_keeps_its_own_data() {
    let mut s = script(
        "export default { driveline(truck, game) {
           truck.data.n = (truck.data.n ?? 0) + 1;
           truck.gear += 1; truck.rpm = truck.data.n; truck.pitchMoment = truck.mass * game.dt; truck.driving = truck.action;
           for (const w of truck.wheels) { w.force = w.grip * w.steerCos; w.sideForce = w.x; w.spin += 1; }
         } }",
    );
    assert!(s.has(Stage::Driveline) && !s.has(Stage::BeforeDrive) && !s.has(Stage::SetupTruck));
    let wheel = |i: usize, place: usize| slot::WHEELS + i * slot::WHEEL_SIZE + place;
    let mut run = |truck: f64| {
        let b = s.block();
        (b[slot::TRUCK], b[slot::ACTION], b[slot::DT], b[slot::MASS_SLUG], b[slot::GEAR]) = (truck, 1.0, 0.5, 300.0, 4.0);
        for i in 0..4 {
            (b[wheel(i, slot::WHEEL_GRIP)], b[wheel(i, slot::WHEEL_STEER_COS)], b[wheel(i, slot::WHEEL_HUB_X)], b[wheel(i, slot::WHEEL_SPIN)]) = (100.0 * i as f64, 0.5, -4.0, i as f64);
        }
        s.call(Stage::Driveline).unwrap();
        *s.block()
    };
    let b = run(0.0);
    assert_eq!((b[slot::GEAR], b[slot::ENGINE_RPM], b[slot::PITCH_MOMENT], b[slot::DRIVING]), (5.0, 1.0, 150.0, 1.0));
    assert_eq!((b[wheel(3, slot::WHEEL_FORCE)], b[wheel(3, slot::WHEEL_SIDE_FORCE)], b[wheel(3, slot::WHEEL_SPIN)]), (150.0, -4.0, 4.0));
    assert_eq!((run(1.0)[slot::ENGINE_RPM], run(0.0)[slot::ENGINE_RPM]), (1.0, 2.0));
    let mut bad = script("export default { driveline(truck) { truck.wheels[3].sideForce = NaN; } }");
    assert_eq!(bad.call(Stage::Driveline).unwrap_err(), "it gave a number that cannot be used");
}

#[test]
fn a_truck_is_set_up_and_a_start_place_put_down() {
    let mut s = script(
        "export default {
           setupTruck(truck) { truck.weight = 12000; truck.damperScale = 0.8; },
           startPlace(place) { const p = place.grid[place.index - place.grid.length]; place.x = p.x; place.z = place.trail.at(-1).z; },
         }",
    );
    (s.block()[slot::WEIGHT_LB], s.block()[slot::GEARS]) = (9000.0, 3.0);
    s.call(Stage::SetupTruck).unwrap();
    assert_eq!(s.block()[slot::WEIGHT_LB..=slot::GEARS], [12000.0, 1.0, 0.8, 3.0]);
    let b = s.block();
    (b[slot::PLACE], b[slot::PLACE_HEADING], b[slot::GRID_COUNT], b[slot::TRAIL_COUNT]) = (3.0, 0.25, 2.0, slot::TRAIL_MOST as f64);
    (b[slot::GRID + 3], b[slot::TRAIL + slot::TRAIL_MOST * 3 - 2]) = (70.0, 80.0);
    s.call(Stage::StartPlace).unwrap();
    assert_eq!(s.block()[slot::PLACE_X..=slot::PLACE_HEADING], [70.0, 80.0, 0.25]);
}

#[test]
fn a_truck_has_settings_of_its_own_or_the_general_ones() {
    let mut s = script("export default { setupTruck(truck, game) { truck.weight = truck.settings.lb; truck.gears = game.settings.lb; truck.springScale = truck.vehicle === 'evo' ? 2 : 1; } }");
    s.set_settings(r#"{"game":{"lb":9000},"trucks":[null,{"lb":7000}]}"#).unwrap();
    for (truck, lb) in [(0.0, 9000.0), (1.0, 7000.0), (2.0, 9000.0)] {
        (s.block()[slot::TRUCK], s.block()[slot::VEHICLE]) = (truck, 1.0);
        s.call(Stage::SetupTruck).unwrap();
        assert_eq!(s.block()[slot::WEIGHT_LB..=slot::GEARS], [lb, 2.0, 1.0, 9000.0]);
    }
}

#[test]
fn effects_set_the_sounds_and_the_puffs_of_a_frame() {
    let mut s = script(
        "export default {
           driveline(truck) { truck.data.gear = truck.gear; if (truck.puff || truck.sound) throw new Error('not here'); },
           effects(truck, game) {
             truck.engineVolume = 0.5;
             truck.sound('low', truck.throttle, 1.5);
             if (truck.data.gear !== truck.gear) truck.play('shift');
             if (truck.hit > 100) for (let i = 0; i < 60; i++) truck.puff({ x: truck.hull.side, z: truck.hull.back, vz: -i, color: [9, 4, 0] });
             if (truck.carried) truck.sound('none');
           },
         }",
    );
    assert!(s.has(Stage::Effects) && !s.has(Stage::Contact));
    s.set_settings(r#"{"game":{},"sounds":["shift","low"]}"#).unwrap();
    s.block()[slot::GEAR] = 4.0;
    s.call(Stage::Driveline).unwrap();
    let b = s.block();
    (b[slot::GEAR], b[slot::THROTTLE], b[slot::HIT], b[slot::HULL_SIDE], b[slot::HULL_BACK]) = (5.0, 0.7, 200.0, 3.5, -9.0);
    s.call(Stage::Effects).unwrap();
    let b = s.block();
    assert_eq!(b[slot::ENGINE_VOLUME..slot::SOUNDS + 8], [0.5, 48.0, 0.0, 0.0, 1.0, 1.0, 0.7, 1.5, 0.0, 0.0]);
    let last = slot::PUFFS + 47 * slot::PUFF_SIZE;
    assert_eq!(b[last..last + 15], [3.5, 0.0, -9.0, 0.0, 0.0, -47.0, 9.0, 4.0, 0.0, 1.0, 1.0, 1.0, 1.0, 0.0, 0.0]);
    // Nothing of a frame is left for the next.
    (b[slot::GEAR], b[slot::HIT]) = (4.0, 0.0);
    s.call(Stage::Effects).unwrap();
    assert_eq!((s.block()[slot::PUFF_COUNT], s.block()[slot::SOUNDS + 2]), (0.0, 0.0));
    s.block()[slot::CARRIED] = 1.0;
    assert_eq!(s.call(Stage::Effects).unwrap_err(), "the extension has no sound \"none\" (MAIN.JS, line 8)");
    let mut bad = script("export default { effects(truck) { truck.puff({ size: 'big' }); } }");
    assert_eq!(bad.call(Stage::Effects).unwrap_err(), "it gave a number that cannot be used");
}

#[test]
fn a_contact_is_told_of_both_trucks_and_says_what_comes_of_it() {
    let mut s = script(
        "export default { contact(hit) {
           const [a, b] = hit.trucks;
           a.data.hits = (a.data.hits ?? 0) + 1;
           a.weight = 12000; b.weight *= 2; hit.bounce = hit.kind === 'wheelOnHull' ? 0.25 : 0; hit.strength = a.data.hits / 4;
           if (b.vehicle !== 'evo' || !b.action || b.index !== 3) throw new Error('not told');
         } }",
    );
    let b = s.block();
    (b[slot::KIND], b[slot::OTHER], b[slot::OTHER_VEHICLE], b[slot::OTHER_ACTION]) = (2.0, 3.0, 1.0, 1.0);
    b[slot::BOUNCE..=slot::WEIGHT_B].copy_from_slice(&[0.0, 1.0, 1.0, 9000.0, 4000.0]);
    s.call(Stage::Contact).unwrap();
    assert_eq!(s.block()[slot::BOUNCE..=slot::WEIGHT_B], [0.25, 0.25, 1.0, 12000.0, 8000.0]);
}

#[test]
fn a_truck_is_told_its_own_springs_and_its_evo_figures() {
    let mut s = script(
        "export default {
           setupTruck(truck) { truck.springScale = [1200 / truck.springs[0], 2]; truck.damperScale = truck.evo ? 3 : truck.file === 'BIGFOOT.TRK' ? 4 : 5; },
           driveline(truck) { truck.gear = truck.evo.gears.length; truck.transfer = truck.transfer === '4low' ? '2wd' : 'up'; },
         }",
    );
    s.set_settings(r#"{"game":{},"files":["BIGFOOT.TRK","EVO1:A.TRK"]}"#).unwrap();
    s.set_vehicle(0, r#"{"springs":[600,500],"dampers":[1,1]}"#).unwrap();
    s.set_vehicle(1, r#"{"springs":[400,500],"dampers":[1,1],"evo":{"gears":[3,2,1,0.7]}}"#).unwrap();
    for (truck, front, damper) in [(0.0, 2.0, 4.0), (1.0, 3.0, 3.0)] {
        s.block()[slot::TRUCK] = truck;
        s.call(Stage::SetupTruck).unwrap();
        let b = s.block();
        assert_eq!([slot::SPRING_SCALE, slot::SPRING_SCALE_REAR, slot::DAMPER_SCALE, slot::DAMPER_SCALE_REAR].map(|k| b[k]), [front, 2.0, damper, damper]);
    }
    s.block()[slot::TRANSFER] = 2.0;
    s.call(Stage::Driveline).unwrap();
    assert_eq!((s.block()[slot::GEAR], s.block()[slot::TRANSFER]), (7.0, 0.0));
    assert!(s.call(Stage::Driveline).unwrap_err().starts_with("\"up\" is not one of 2wd, 4high, 4low"));
}

#[test]
fn a_hud_is_drawn_with_shapes_measured_from_the_screens_edges() {
    let mut s = script(
        "export default { hud(screen, truck) {
           const p = screen.panel({ side: 'right', level: 'middle', x: 10, y: 5, width: 100, height: 40 });
           p.rect(0, 0, 100, 40, { color: [0, 0, 0], opacity: 0.5 });
           p.line(0, 1, 2, 3, { width: 2 });
           p.circle(50, 20, 6);
           p.text(truck.rpm > 9000 ? truck.nothing.x : Math.round(truck.rpm), 90, 20, { align: 'right', size: 14 });
           if (truck.gear === 2) for (let i = 0; i < 200; i++) p.text('0123456789', 0, 0);
           if (truck.gear === 3) p.rect(0, 0, NaN, 1);
         } }",
    );
    assert!(s.has(Stage::Hud) && !s.has(Stage::Effects));
    (s.block()[slot::ENGINE_RPM], s.block()[slot::GEAR]) = (4200.4, 4.0);
    s.call(Stage::Hud).unwrap();
    let b = s.block();
    assert_eq!((b[slot::SHAPE_COUNT], b[slot::LETTER_COUNT]), (4.0, 4.0));
    let at = |n: usize| slot::SHAPES + n * slot::SHAPE_SIZE;
    assert_eq!(b[at(0)..at(0) + 12], [0.0, 2.0, 1.0, -110.0, -15.0, 100.0, 40.0, 0.0, 0.0, 0.0, 0.0, 0.5]);
    assert_eq!(b[at(1)..at(1) + 8], [1.0, 2.0, 1.0, -110.0, -14.0, -108.0, -12.0, 2.0]);
    assert_eq!(b[at(2)..at(2) + 8], [2.0, 2.0, 1.0, -60.0, 5.0, 6.0, 0.0, 0.0]);
    assert_eq!(b[at(3)..at(3) + 15], [3.0, 2.0, 1.0, -20.0, 5.0, 0.0, 0.0, 14.0, 1.0, 1.0, 1.0, 1.0, 2.0, 0.0, 4.0]);
    assert_eq!(b[slot::LETTERS..slot::LETTERS + 4], [52.0, 50.0, 48.0, 48.0]);
    // What is over the limits is left out.
    s.block()[slot::GEAR] = 5.0;
    s.call(Stage::Hud).unwrap();
    assert_eq!((s.block()[slot::SHAPE_COUNT], s.block()[slot::LETTER_COUNT]), (54.0, 504.0));
    s.block()[slot::GEAR] = 6.0;
    assert_eq!(s.call(Stage::Hud).unwrap_err(), "it gave a number that cannot be used");
}

#[test]
fn attitude_stage_is_optional_and_checks_outputs() {
    use crate::{Script, Stage, slot};
    let mut s = Script::new("export default { attitudeAssist(t) { t.angularAcceleration[1] = t.attitudeInput.stickY * 3; } }", 1).unwrap();
    assert!(s.has(Stage::Attitude));
    s.block()[slot::ATTITUDE + 9] = 0.5;
    s.call(Stage::Attitude).unwrap();
    assert_eq!(s.block()[slot::ATTITUDE_PITCH_ACCEL], 1.5);
    let mut bad = Script::new("export default { attitudeAssist(t) { t.angularAcceleration[0] = NaN; } }", 1).unwrap();
    bad.block()[slot::ATTITUDE_ROLL_ACCEL] = 0.25;
    assert!(bad.call(Stage::Attitude).is_err());
    assert_eq!(bad.block()[slot::ATTITUDE_ROLL_ACCEL], 0.25);
}
