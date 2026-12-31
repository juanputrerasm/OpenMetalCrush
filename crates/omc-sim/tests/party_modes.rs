//! Tag and Cops & Robbers in the session (OpenMTM2 tests/extensions.test.mjs "Tag on Farm Road 29",
//! tests/net-extension.test.mjs's follower and MTM64 cases), on TPARK's recorded init (fixtures/sim, from local game
//! files; skipped without them). Hockey's and Soccer's rink and pitch need the track build (hidden runs on Breakneck
//! Ridge and Highlands Rally, `--game-mode hockey`, `--game-mode soccer`).

mod common;

use omc_rules::extensions::race_loader::{extension_net_from_wire, extension_net_to_wire};
use omc_rules::extensions::tag::IT_START_HOLD_S;
use omc_sim::session::{Command, Session, StepInput};
use omc_sim::SessionInit;
use openphotex_sim::mtm2::gear;
use serde_json::{json, Value};

fn tpark() -> Option<SessionInit> {
    if !common::cases().iter().any(|c| c == "TPARK-omtm2") {
        eprintln!("no TPARK-omtm2 fixture: skipped");
        return None;
    }
    Some(common::session_init(&common::load("TPARK-omtm2")))
}

/// A party mode's session: its own race (`{ checkpoints: [], laps: 1 }`), the trucks `keep` of the grid.
fn session(mut init: SessionInit, payload: Value, keep: &[usize], authority: Option<&str>) -> Session {
    init.trucks = keep.iter().map(|&i| init.trucks[i].clone()).collect();
    for (k, t) in init.trucks.iter_mut().enumerate() {
        t.autopilot = k > 0;
    }
    if let Some(r) = init.race.as_mut() {
        r.checkpoints.clear();
        r.laps = Some(1.0);
        r.mode = Some("circuit".into());
    }
    init.extension = Some(payload);
    if let Some(a) = authority {
        init.net = Some(omc_sim::init::NetInit { policy: Some("smooth".into()), authority: Some(a.into()), pass: false });
    }
    Session::new(init).expect("a party mode's session")
}

fn ext(s: &Session) -> Value {
    s.race_view().and_then(|r| r.extension).expect("the mode's view")
}

fn run_for(s: &mut Session, seconds: f64) {
    let mut input = StepInput::default();
    let steps = (seconds / s.world.step).round() as usize;
    for _ in 0..steps {
        s.step(&mut input);
    }
}

/// Steps until the countdown is over.
fn start(s: &mut Session) {
    let mut input = StepInput::default();
    while !s.race_view().unwrap().started {
        s.step(&mut input);
    }
}

// tests/extensions.test.mjs "Tag on Farm Road 29: It sits in Park through its hold, and a touch makes the other truck
// It"
#[test]
fn tag_on_farm_road_29() {
    let Some(init) = tpark() else { return };
    let mut s = session(init, json!({ "mode": "tag", "minutes": 1, "it": 0, "byCourse": true }), &[0, 7], None);
    let start_pos = s.trucks[1].state.pos;
    start(&mut s);
    let held = (IT_START_HOLD_S - 1.0) / s.world.step;
    let mut input = StepInput::default();
    for _ in 0..held as usize {
        s.step(&mut input);
        assert_eq!(s.trucks[0].state.controls.gear, gear::PARK, "It is held");
    }
    assert_eq!(ext(&s)["it"], json!(0));
    // byCourse is set, and ignored: the free truck drives at a point on the ground around the course, not the lap.
    assert!(s.trucks[1].recovery.player && !s.trucks[1].recovery.autopilot);
    let roam = (s.trucks[1].state.pos[0] - start_pos[0]).hypot(s.trucks[1].state.pos[2] - start_pos[2]);
    assert!(roam > 30.0, "the free truck roamed {roam} ft");
    run_for(&mut s, 2.0);
    // Free now: put the other truck against It's side.
    let it = s.trucks[0].state.clone();
    let other = &mut s.trucks[1].state;
    other.pos = [it.pos[0] + it.euler[2].cos() * 9.0, it.pos[1], it.pos[2] - it.euler[2].sin() * 9.0];
    other.prev_pos = other.pos;
    other.bvel = [0.0; 3];
    run_for(&mut s, 2.0);
    assert_eq!(ext(&s)["it"], json!(1), "the touch made truck 1 It");
    assert_eq!(ext(&s)["event"], json!({ "kind": "tag", "from": 0, "to": 1, "points": 28.0 }));
    // The game ends at its minute.
    run_for(&mut s, 60.0);
    let view = s.race_view().unwrap();
    assert!(view.over && view.trucks.iter().all(|t| t.finished));
}

// tests/net-extension.test.mjs "a follower's Tag decides nothing itself and shows the owner's game"
#[test]
fn a_follower_s_tag_decides_nothing_itself() {
    let Some(init) = tpark() else { return };
    let payload = json!({ "mode": "tag", "minutes": 5, "it": 0 });
    let mut owner = session(init.clone(), payload.clone(), &[0, 1, 2], Some("owner"));
    let mut follower = session(init, payload, &[0, 1, 2], Some("follower"));
    for s in [&mut owner, &mut follower] {
        start(s);
        run_for(s, IT_START_HOLD_S + 1.0);
        // Truck 1 against It; truck 2 far off.
        let it = s.trucks[0].state.clone();
        let t1 = &mut s.trucks[1].state;
        t1.pos = [it.pos[0] + it.euler[2].cos() * 9.0, it.pos[1], it.pos[2] - it.euler[2].sin() * 9.0];
        t1.prev_pos = t1.pos;
        t1.bvel = [0.0; 3];
        s.trucks[2].state.pos[0] += 400.0;
        s.trucks[2].state.prev_pos = s.trucks[2].state.pos;
        run_for(s, 1.5);
    }
    assert_eq!(ext(&owner)["it"], json!(1));
    assert_eq!(ext(&follower)["it"], json!(0), "the follower waits for the owner");
    // Same truck order here, so the state goes straight across.
    let mut input = StepInput::default();
    let net = owner.advance(owner.now(), &mut input, None).mode_net.expect("the owner sends its state");
    let wire = extension_net_to_wire("tag", &net, &|i| i as u32 + 1).unwrap();
    let back = extension_net_from_wire("tag", &wire, &|v| v.checked_sub(1).map(|i| i as usize), 3).unwrap();
    follower.command(Command::Mode(back));
    assert_eq!(ext(&follower)["it"], json!(1));
    assert_eq!(ext(&follower)["points"], ext(&owner)["points"]);
    // The owner leaves: the follower takes over and tags from now on.
    follower.command(Command::ModeAuthority(true));
    run_for(&mut follower, 10.0);
    let it = follower.trucks[1].state.clone();
    let t2 = &mut follower.trucks[2].state;
    t2.pos = [it.pos[0] + it.euler[2].cos() * 9.0, it.pos[1], it.pos[2] - it.euler[2].sin() * 9.0];
    t2.prev_pos = t2.pos;
    t2.bvel = [0.0; 3];
    follower.trucks[0].state.pos[0] += 600.0;
    follower.trucks[0].state.prev_pos = follower.trucks[0].state.pos;
    run_for(&mut follower, 1.5);
    assert_eq!(ext(&follower)["it"], json!(2));
}

// tests/net-extension.test.mjs "Tag with MTM64's rules in the session: a 300 s round, It passed by nearness, and the
// cooldown sent"
#[test]
fn mtm64_tag_in_the_session() {
    let Some(init) = tpark() else { return };
    let mut s = session(init, json!({ "mode": "tag", "minutes": 9, "it": 0, "scoring": { "rules": "mtm64" } }), &[0, 1, 2], Some("owner"));
    assert_eq!(ext(&s)["left"], json!(300.0));
    start(&mut s);
    // Truck 1 20 ft from It, truck 2 500 ft off; nobody moves this step.
    let p = s.trucks[0].state.pos;
    s.trucks[1].state.pos = [p[0] + 20.0, p[1], p[2]];
    s.trucks[2].state.pos = [p[0] + 500.0, p[1], p[2]];
    s.step(&mut StepInput::default());
    let view = ext(&s);
    assert_eq!(view["it"], json!(1), "20 ft is within the catch radius");
    assert_eq!(view["rules"], json!("mtm64"));
    assert!(view["pass"].as_f64().unwrap() > 2.9);
    let mut input = StepInput::default();
    let net = s.advance(s.now(), &mut input, None).mode_net.unwrap();
    let clock = s.race_view().unwrap().clock;
    assert!((net["passUntil"].as_f64().unwrap() - 3.0 - clock).abs() < 0.1, "passed now, 3 s on");
    assert_eq!(s.race_view().unwrap().trucks[0].score.floor(), 50.0);
    run_for(&mut s, 301.0);
    assert!(s.race_view().unwrap().over, "the round ends at 300 s");
}

// Cops & Robbers in the session: the cops held at the start, the robber driven away, a capture of the robber turned
// over and touched sets it down far from every cop, safe; the state reaches a follower, which sets its robber down
// where the owner said.
#[test]
fn cops_and_robbers_in_the_session() {
    let Some(init) = tpark() else { return };
    let payload = json!({ "mode": "cops-robbers", "minutes": 2, "robber": 1 });
    let mut s = session(init.clone(), payload.clone(), &[0, 1, 2], Some("owner"));
    start(&mut s);
    run_for(&mut s, 1.0);
    assert_eq!(s.trucks[2].state.controls.gear, gear::PARK, "a cop waits at the start");
    run_for(&mut s, 5.0);
    // The robber on its roof beside cop 0.
    let p = s.trucks[0].state.pos;
    let r = &mut s.trucks[1].state;
    r.pos = [p[0] + 9.0, p[1] + 2.0, p[2]];
    r.prev_pos = r.pos;
    r.euler = [std::f64::consts::PI, 0.0, 0.0];
    openphotex_sim::mtm2::euler_to_matrix(r.euler[0], r.euler[1], r.euler[2], &mut r.matrix);
    r.bvel = [0.0; 3];
    let mut got = false;
    for _ in 0..120 {
        s.step(&mut StepInput::default());
        if ext(&s)["events"] == json!(1) {
            got = true;
            break;
        }
    }
    assert!(got, "captured");
    let v = ext(&s);
    assert_eq!(v["event"]["kind"], json!("capture"));
    assert!(v["safe"].as_f64().unwrap() > 4.0, "safe after a capture");
    let rp = s.trucks[1].state.pos;
    let far = [0usize, 2].iter().map(|&i| (s.trucks[i].state.pos[0] - rp[0]).hypot(s.trucks[i].state.pos[2] - rp[2])).fold(f64::INFINITY, f64::min);
    assert!(far > 100.0, "set down far off ({far} ft)");
    let mut input = StepInput::default();
    let net = s.advance(s.now(), &mut input, None).mode_net.unwrap();
    assert_eq!(net["resets"], json!(1));
    let mut f = session(init, payload, &[0, 1, 2], Some("follower"));
    start(&mut f);
    let wire = extension_net_to_wire("cops-robbers", &net, &|i| i as u32 + 1).unwrap();
    f.command(Command::Mode(extension_net_from_wire("cops-robbers", &wire, &|v| v.checked_sub(1).map(|i| i as usize), 3).unwrap()));
    let fp = f.trucks[1].state.pos;
    assert!((fp[0] - net["spot"]["pos"][0].as_f64().unwrap()).abs() < 1e-6, "the follower sets its robber down where the owner said");
    assert_eq!(ext(&f)["captures"], ext(&s)["captures"]);
}
