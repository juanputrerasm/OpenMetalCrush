//! Imported extensions from their POD into a race (OpenMTM2 tests/imported-extensions.test.mjs), with MTM Drivetrain
//! (openmtm2.github.io proposals/examples) as the real one, and the same race as OpenMTM2 drove with it
//! (`tools/extension-trace.mjs`).

use omc_assets::extension_store::*;
use omc_assets::install::mount_file_as;
use omc_assets::pod_set::{Mount, PodSet};
use omc_rules::extensions::format::{manifest_with_defaults, Affects, ExtensionPod};
use omc_rules::extensions::mutators::{field_mutator, set_extension_enabled, RaceMutator};
use omc_rules::race_setup::GridSlot;
use omc_rules::settings::Settings;
use omc_sim::imported_mutators::{more_start_places, HudShape};
use omc_sim::session::{Keys, StepInput, TruckModel};
use omc_sim::{Session, SessionInit};
use openphotex::pod::{write_pod1, Pod1Entry};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
}

fn sample() -> Mount {
    mounted("MTMDRIVE.POD")
}

fn mounted(name: &str) -> Mount {
    mount_file_as(&fixture(name), name, "MTM2").expect("the sample")
}

fn trace(name: &str) -> Value {
    serde_json::from_slice(&std::fs::read(fixture(name)).unwrap()).unwrap()
}

/// Both within a millionth.
fn same(ours: &[Vec<f64>], theirs: &Value, what: &str) {
    assert_eq!(ours.len(), theirs.as_array().unwrap().len(), "{what}");
    for (row, (a, b)) in ours.iter().zip(theirs.as_array().unwrap()).enumerate() {
        for (i, (a, b)) in a.iter().zip(b.as_array().unwrap()).enumerate() {
            let b = b.as_f64().unwrap();
            assert!((a - b).abs() <= 1e-6 * b.abs().max(1.0), "{what}, row {row}, figure {i}: {a} here, {b} in OpenMTM2");
        }
    }
}

fn pod(name: &str) -> ExtensionPod {
    ExtensionPod { key: name.into(), name: name.into(), removable: true }
}

/// An archive written to a file of its own and mounted from it.
fn written(name: &str, bytes: &[u8]) -> Mount {
    let path = std::env::temp_dir().join(format!("omc-ext-{}-{name}", std::process::id()));
    std::fs::write(&path, bytes).unwrap();
    let m = mount_file_as(&path, name, "MTM2").unwrap();
    let _ = std::fs::remove_file(&path);
    m
}

fn session(rules: &str, mutators: Vec<RaceMutator>) -> Session {
    let scrape: Vec<[f64; 3]> = [9.2, -9.2].iter().flat_map(|&z| [-3.67, 3.67].into_iter().flat_map(move |x| [0.0, 2.56, -1.0].map(|y| [x, y, z]))).collect();
    let mut init: SessionInit = serde_json::from_value(json!({
        "heights": vec![20u8; 65536], "weather": 0, "difficulty": 1, "rules": rules,
        "trucks": [{ "truck": { "scrapePoints": scrape }, "start": { "pos": [4000, 46, 4000], "heading": 0 }, "autopilot": false }],
    }))
    .expect("the init");
    init.mutators = mutators;
    init.mutator_seed = 1;
    Session::new(init).expect("the session")
}

/// The race of `tools/extension-trace.mjs`: a row a second.
fn drive(s: &mut Session) -> Vec<Vec<f64>> {
    let mut rows = Vec::new();
    for i in 1..=240 {
        let t = i as f64 / 30.0;
        let keys = Keys { accelerate: t < 4.0 || t > 5.5, left: t > 2.5 && t < 5.0, handbrake: t > 4.0 && t < 5.0, brake: t > 5.0 && t < 5.5, extra: t > 6.5, ..Default::default() };
        s.advance(t, &mut StepInput { keys: Some(keys), ..Default::default() }, None);
        if i % 30 == 0 {
            let st = &s.trucks[0].state;
            rows.push(st.pos.iter().chain(&st.bvel).copied().chain(st.tires.iter().map(|w| w.spin)).chain([st.rpm]).collect());
        }
    }
    rows
}

fn script(name: &str, source: &str) -> RaceMutator {
    RaceMutator { api: 1, id: name.into(), name: name.into(), affects: Affects::All, max_trucks: 8, rules: Vec::new(), settings: Default::default(), truck_settings: Vec::new(), trucks: Vec::new(), files: Vec::new(), words: Vec::new(), sounds: Vec::new(), source: Some(source.into()) }
}

#[test]
fn a_race_with_mtm_drivetrain_goes_as_in_openmtm2() {
    let theirs = trace("mtmdrive-trace.json");
    for rules in ["mtm1", "mtm2", "omtm2", "cp4"] {
        let chosen = race_mutators(&PodSet::new(vec![sample()]), &Settings::default(), "0.8.2", rules);
        assert_eq!(chosen.len(), 1);
        let mut s = session(rules, chosen);
        let ours = drive(&mut s);
        assert!(s.take_extension_messages().is_empty());
        same(&ours, &theirs[rules], rules);
        assert_ne!(drive(&mut session(rules, Vec::new())), ours, "{rules}: it changes the race");
    }
}

#[test]
fn a_race_with_simulation_drivetrain_goes_as_in_openmtm2() {
    let theirs = trace("simdrive-trace.json");
    let changed = json!({ "frontDiff": "open", "centerDiff": "limited", "rearDiff": "locked", "frontShare": 35, "diesel": true, "fiveSpeed": true, "supercharger": true, "nitrous": true, "powerShare": 130 });
    for rules in ["mtm2", "cp4"] {
        let mut settings = Settings::default();
        if rules == "cp4" {
            settings.extensions.insert("simulation-drivetrain".into(), changed.clone());
        }
        let mut s = session(rules, race_mutators(&PodSet::new(vec![mounted("SIMDRIVE.POD")]), &settings, "0.9.0", rules));
        assert_eq!((s.trucks[0].params.weight_lb.round(), s.trucks[0].forward_gears), (12000.0, if rules == "cp4" { 5 } else { 3 }));
        let ours = drive(&mut s);
        assert!(s.take_extension_messages().is_empty());
        same(&ours, &theirs[rules], rules);
    }
}

/// A 4x4 Evolution vehicle on its own physics, and what the script draws of it.
#[test]
fn an_evolution_vehicle_with_simulation_drivetrain_and_its_readout_are_openmtm2s() {
    let theirs = trace("simdrive-evo-trace.json");
    for (rules, drive_type) in [("evo1", 1), ("evo2", 2)] {
        let mut settings = Settings::default();
        if rules == "evo2" {
            settings.extensions.insert("simulation-drivetrain".into(), json!({ "supercharger": true, "nitrous": true }));
        }
        let mut evo = theirs["evo"].clone();
        evo["driveType"] = json!(drive_type);
        let mut init: SessionInit = serde_json::from_value(json!({
            "heights": vec![20u8; 65536], "weather": 0, "difficulty": 1, "rules": rules,
            "trucks": [{ "truck": { "scrapePoints": evo["scrapePoints"], "anchors": evo["wheelAnchors"], "tire": { "radiusFt": 1.35, "widthFt": 0.85 }, "evo": evo },
                "start": { "pos": [4000, 44, 4000], "heading": 0 }, "autopilot": false }],
        }))
        .expect("the init");
        init.mutators = race_mutators(&PodSet::new(vec![mounted("SIMDRIVE.POD")]), &settings, "0.9.0", rules);
        init.mutator_seed = 1;
        let mut s = Session::new(init).expect("the session");
        let (mut rows, mut hud) = (Vec::new(), Vec::new());
        for i in 1..=360 {
            let t = f64::from(i) / 30.0;
            let keys = Keys { accelerate: t < 7.0 || t > 8.0, left: t > 5.0 && t < 6.0, handbrake: t > 7.0 && t < 7.5, brake: t > 7.5 && t < 8.0, extra: t > 10.0, drive_mode: i == 100 || i == 270, ..Default::default() };
            hud = s.advance(t, &mut StepInput { keys: Some(keys), ..Default::default() }, None).hud.unwrap_or(hud);
            if i % 30 == 0 {
                let st = &s.trucks[0].state;
                let TruckModel::Evo(own) = &s.trucks[0].model else { panic!("not on its own physics") };
                rows.push(st.pos.iter().chain(&st.bvel).copied().chain(st.tires.iter().map(|w| w.spin)).chain([st.rpm, f64::from(st.controls.gear), f64::from(own.state.transfer)]).collect());
            }
        }
        assert!(s.take_extension_messages().is_empty());
        same(&rows, &theirs[rules], rules);
        let mut texts = Vec::new();
        let drawn: Vec<Vec<f64>> = hud.iter().map(|m| {
            let mut row: Vec<f64> = m.from.iter().map(|&v| f64::from(v)).chain(m.color).chain([m.opacity]).collect();
            match &m.shape {
                HudShape::Rect { at, size } => row.extend(at.iter().chain(size)),
                HudShape::Line { from, to, width } => row.extend(from.iter().chain(to).chain([width])),
                HudShape::Circle { at, radius, width } => row.extend(at.iter().chain([radius, width])),
                HudShape::Text { at, size, align, text } => {
                    texts.push(text.clone());
                    row.extend(at.iter().copied().chain([*size, f64::from(*align)]));
                }
            }
            row
        }).collect();
        same(&drawn, &theirs[format!("{rules} hud")], "the readout");
        assert_eq!(json!(texts), theirs[format!("{rules} text")]);
        assert!(texts.contains(&"WHEEL TORQUE".to_string()));
    }
}

#[test]
fn a_text_a_script_draws_is_in_the_players_language() {
    let words = vec![("SPEED".to_string(), "VELOCIDAD".to_string())];
    let source = "export default { hud(screen) { const p = screen.panel({ side: 'right', level: 'bottom', x: 10, y: 10, width: 100, height: 20 }); p.text('SPEED', 0, 10); p.text('12', 100, 10, { align: 'right' }); p.circle(5, 5, 3) } }";
    let mut s = session("mtm2", vec![RaceMutator { words, ..script("X", source) }]);
    s.advance(0.1, &mut StepInput::default(), None);
    let hud = s.advance(0.2, &mut StepInput::default(), None).hud.expect("it draws");
    assert_eq!(hud[0].from, [2, 2]);
    assert_eq!(hud[0].shape, HudShape::Text { at: [-110.0, -20.0], size: 12.0, align: 0, text: "VELOCIDAD".into() });
    assert!(matches!(&hud[1].shape, HudShape::Text { text, align: 2, .. } if text == "12"));
    assert_eq!(hud[2].shape, HudShape::Circle { at: [-105.0, -25.0], radius: 3.0, width: 0.0 });
}

/// A truck's hull in its .TRK's order, as the trucks meet by it.
const HULL: [[f64; 3]; 12] = [
    [-3.67, 0.0, 9.2], [3.67, 0.0, 9.2], [-3.67, 2.56, 9.2], [3.67, 2.56, 9.2], [-2.61, 5.23, 1.89], [2.61, 5.23, 1.89], [-2.14, 5.23, -0.8], [2.1, 5.23, -0.8],
    [-3.67, 2.82, -9.2], [3.67, 2.82, -9.2], [-3.67, 0.0, -9.2], [3.67, 0.0, -9.2],
];

/// Two trucks in a line, 100 ft apart.
fn two_trucks(mutators: Vec<RaceMutator>) -> Session {
    let truck = |z: f64| json!({ "truck": { "scrapePoints": HULL }, "start": { "pos": [4000, 46, z], "heading": 0 } });
    let mut init: SessionInit = serde_json::from_value(json!({ "heights": vec![20u8; 65536], "weather": 0, "difficulty": 1, "rules": "mtm2", "trucks": [truck(4000.0), truck(4100.0)] })).expect("the init");
    init.mutators = mutators;
    init.mutator_seed = 1;
    Session::new(init).expect("the session")
}

#[test]
fn a_crash_the_sounds_and_the_exhaust_of_simulation_drivetrain_are_openmtm2s() {
    let loud = json!({ "frontDiff": "open", "centerDiff": "limited", "rearDiff": "locked", "frontShare": 35, "diesel": true, "fiveSpeed": true, "supercharger": true, "nitrous": true, "powerShare": 130, "flames": true, "smoke": true });
    let mut settings = Settings::default();
    settings.extension_trucks.insert("simulation-drivetrain".into(), json!({ "BIGFOOT.TRK": loud }));
    let pods = PodSet::new(vec![mounted("SIMDRIVE.POD")]);
    let mut chosen = race_mutators(&pods, &settings, "0.9.0", "mtm2");
    chosen[0].settings_by_truck(["bigfoot.trk", "OTHER.TRK"]);
    let mut s = two_trucks(chosen);
    let mut rows = Vec::new();
    for i in 1..=180 {
        let keys = Keys { accelerate: true, extra: i > 60, ..Default::default() };
        let out = s.advance(f64::from(i) / 30.0, &mut StepInput { keys: Some(keys), ..Default::default() }, None);
        if i % 15 != 0 {
            continue;
        }
        assert!(out.effects[1].is_none(), "the other truck is not the player's");
        let mine = out.effects[0].as_ref().unwrap();
        let mut row: Vec<f64> = s.trucks.iter().flat_map(|t| t.state.pos.into_iter().chain(t.state.bvel)).chain([mine.engine]).collect();
        for sound in mine.loops.iter().chain(&mine.shots) {
            assert!(extension_sound(&pods, &sound.name).is_some_and(|b| b.starts_with(b"RIFF")), "{}", sound.name);
            row.extend([sound.volume, sound.rate]);
        }
        for p in &mine.puffs {
            row.extend(p.pos.iter().chain(&p.velocity).chain(&p.color).chain(&[p.size, p.grow, p.life, p.opacity, p.rise, p.drag]));
        }
        rows.push(row);
    }
    assert!(s.take_extension_messages().is_empty());
    same(&rows, &trace("crash-trace.json"), "the crash");
}

#[test]
fn a_script_deals_with_a_crash_and_one_that_fails_leaves_it_to_the_game() {
    let run = |source: Option<&str>| {
        let mut s = two_trucks(source.map(|x| script("X", x)).into_iter().collect());
        s.advance(0.25, &mut StepInput::default(), None);
        s.advance(0.5, &mut StepInput::default(), None);
        s.trucks[0].state.bvel[2] = 60.0;
        s.trucks[0].state.pos[2] = 4060.0;
        for i in 6..12 {
            s.advance(f64::from(i) / 10.0, &mut StepInput::default(), None);
        }
        (s.trucks[1].state.bvel[2], s.take_extension_messages().len())
    };
    let (even, _) = run(Some("export default { contact() {} }"));
    let (heavy, _) = run(Some("export default { contact(hit) { hit.trucks[1].weight = 60000; } }"));
    let (through, _) = run(Some("export default { contact(hit) { hit.strength = hit.push = 0; } }"));
    assert!(even > 10.0 && heavy < even && through.abs() < 1.0, "{even} {heavy} {through}");
    assert_eq!(run(Some("export default { contact() { throw 1 } }")).1, 1);
}

#[test]
fn a_driveline_that_fails_leaves_the_truck_to_the_games_own() {
    let mut s = session("mtm2", vec![script("X", "let n = 0; export default { setupTruck(t) { t.gears = 5 }, driveline(t) { t.gear = 5; if (++n > 60) throw new Error('worn out') } }")]);
    let rows = drive(&mut s);
    assert_eq!(s.take_extension_messages()[0].english(), "X was turned off for this race: worn out (MAIN.JS, line 1)");
    assert!(rows[0][5].abs() < 1.0 && rows[3][5] > 10.0, "it coasts, then drives: {rows:?}");
    assert!(s.trucks[0].state.controls.gear <= 6);
}

#[test]
fn the_places_of_32_trucks_are_openmtm2s_and_apart() {
    let t = trace("trucks32-trace.json");
    let grid: Vec<GridSlot> = serde_json::from_value::<Vec<[f64; 4]>>(t["grid"].clone()).unwrap().into_iter().map(|[x, y, z, heading]| GridSlot { pos: [x, y, z], heading, filled: false }).collect();
    let course: Vec<([f64; 3], [f64; 3])> = serde_json::from_value(t["course"].clone()).unwrap();
    let chosen = race_mutators(&PodSet::new(vec![mounted("TRUCKS32.POD")]), &Settings::default(), "0.9.0", "mtm2");
    let m = field_mutator(&chosen).expect("it makes room");
    assert_eq!(m.max_trucks, 32);
    let (places, problem) = more_start_places(m, 1, &grid, 32, &course, true, 8192.0, &|_, z, _| 20.0 + (z - 4000.0) / 100.0);
    assert_eq!(problem, None);
    same(&places.iter().map(|(p, _)| vec![p.pos[0], p.pos[1], p.pos[2], p.heading]).collect::<Vec<_>>(), &t["places"], "places");
    for (i, (a, _)) in places.iter().enumerate() {
        assert!(places[..i].iter().all(|(b, _)| (a.pos[0] - b.pos[0]).hypot(a.pos[2] - b.pos[2]) >= 17.9), "place {i} on another");
    }
    // A script that cannot: the grid as far as it got, and why.
    let (places, problem) = more_start_places(&script("Y", "export default {}"), 1, &grid, 32, &course, true, 8192.0, &|_, _, _| 20.0);
    assert_eq!((places.len(), problem.unwrap().english()), (8, "Y could not place more trucks: it has no startPlace".to_string()));
}

#[test]
fn it_runs_for_the_physics_it_names_and_while_it_is_on() {
    let pods = PodSet::new(vec![sample()]);
    let mut s = Settings::default();
    assert!(race_mutators(&pods, &s, "0.8.2", "evo2").is_empty());
    set_extension_enabled(&mut s, "mtm-drivetrain", false);
    assert!(race_mutators(&pods, &s, "0.8.2", "mtm2").is_empty());
}

#[test]
fn a_script_that_fails_is_off_its_call_undone_the_player_told_and_the_next_runs_on() {
    let stock = drive(&mut session("mtm2", Vec::new()));
    for (body, reason) in [("throw new Error('no gear')", "no gear (MAIN.JS, line 1)"), ("w.brake = NaN", "number"), ("for (;;);", "finish")] {
        let mut s = session("mtm2", vec![script("X", &format!("export default {{ beforeDrive(w) {{ w.torqueScale = 3; {body} }} }}"))]);
        assert_eq!(drive(&mut s), stock, "{body}");
        let said = s.take_extension_messages();
        assert_eq!(said.len(), 1, "{body}");
        assert!(said[0].english().starts_with("X was turned off for this race") && said[0].english().contains(reason), "{}", said[0].english());
        assert!(s.take_extension_messages().is_empty());
    }
    let mut s = session("mtm2", vec![script("A", "export default { afterDrive() { throw 1 } }"), script("B", "export default { beforeDrive(w) { w.torqueScale *= 2 } }")]);
    assert_ne!(drive(&mut s), stock);
    assert_eq!(s.take_extension_messages().len(), 1);
    let mut s = session("mtm2", vec![script("C", "export default {")]);
    assert!(s.take_extension_messages()[0].english().starts_with("C could not start"));
}

#[test]
fn a_computer_truck_is_left_alone_by_a_players_mutator_and_a_players_by_a_computers() {
    let stock = drive(&mut session("mtm2", Vec::new()));
    let only = |affects| RaceMutator { affects, ..script("X", "export default { beforeDrive(w) { w.torqueScale = 3 } }") };
    assert_eq!(drive(&mut session("mtm2", vec![only(Affects::Computers)])), stock);
    assert_ne!(drive(&mut session("mtm2", vec![only(Affects::Player)])), stock);
}

#[test]
fn the_archives_are_read_the_second_copy_hidden_and_an_export_is_the_same_extension() {
    let base = json!({ "format": 1, "api": 1, "id": "old-thing", "name": "Old Thing", "version": "1.2.0", "author": "Ann", "description": "A thing.", "kind": "mutator" });
    let mut copy = base.clone();
    copy["id"] = json!("mtm-drivetrain");
    let (base, copy) = (base.to_string(), copy.to_string());
    let files: Vec<(&str, &[u8])> = vec![("EXT\\COPY\\EXT.JSON", copy.as_bytes()), ("EXT\\OLD\\EXT.JSON", base.as_bytes()), ("EXT\\OLD\\MAIN.JS", b"export default {}"), ("WORLD\\A.SIT", b"x")];
    let entries: Vec<Pod1Entry> = files.iter().map(|(name, data)| Pod1Entry { name, data, palette_name: None }).collect();
    let mounts = [sample(), written("MORE.POD", &write_pod1("more", &entries).unwrap())];
    let records = installed_extensions([(&mounts[0], pod("MTMDRIVE.POD")), (&mounts[1], pod("MORE.POD"))]);
    let seen: Vec<_> = records.iter().map(|r| (r.folder.as_str(), r.hidden_by.as_deref(), r.has_code, r.other_files)).collect();
    assert_eq!(seen, [("mtmdrive", None, true, 0), ("copy", Some("MTMDRIVE.POD"), false, 3), ("old", None, true, 2)]);

    let m = records[0].manifest.clone().unwrap();
    let mine = json!({ "handbrake": false });
    let bytes = export_extension(&mounts[0], "mtmdrive", &m, |source| manifest_with_defaults(source, &m.settings, Some(&mine))).unwrap();
    let out = written("OUT.POD", &bytes);
    let again = installed_extensions([(&out, pod("OUT.POD"))]);
    let mut theirs = again[0].manifest.clone().unwrap();
    assert_ne!(theirs.settings, m.settings);
    theirs.settings = m.settings.clone();
    assert_eq!(theirs, m);
    assert_eq!(extension_code(&out, "mtmdrive"), extension_code(&mounts[0], "mtmdrive"));
    let old = export_extension(&mounts[1], "old", records[2].manifest.as_ref().unwrap(), |_| None).unwrap();
    assert_eq!(installed_extensions([(&written("OLD.POD", &old), pod("OLD.POD"))])[0].other_files, 0);
}

#[test]
fn attitude_requires_api_two_and_a_stock_driveline() {
    let mut assist = script("assist", r#"export default {
        attitudeAssist(t) {
            if (!Number.isFinite(t.centerOfGravity[1]) || !Number.isFinite(t.wheels[0].y)) throw Error("geometry");
            t.angularAcceleration[1] = 3;
        }
    }"#);
    let baseline = drive(&mut session("mtm2", vec![]));
    assert_eq!(drive(&mut session("mtm2", vec![assist.clone()])), baseline);
    assist.api = 2;
    let mut active = session("mtm2", vec![assist.clone()]);
    assert_ne!(drive(&mut active), baseline);
    assert!(active.take_extension_messages().is_empty());
    let mut replacement = race_mutators(&PodSet::new(vec![mounted("SIMDRIVE.POD")]), &Settings::default(), "0.9.0", "mtm2");
    assert_eq!(replacement.len(), 1);
    let expected = drive(&mut session("mtm2", replacement.clone()));
    replacement.push(assist);
    assert_eq!(drive(&mut session("mtm2", replacement)), expected);
}
