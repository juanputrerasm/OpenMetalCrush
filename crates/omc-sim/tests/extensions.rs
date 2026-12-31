//! The extension modes in the session (OpenMTM2 tests/net-extension.test.mjs and docs/EXTENSIONS.md's integration
//! test: a session started through the generic `extension` payload, its public `race.extension` state and its finish
//! condition), on TPARK's recorded init (fixtures/sim, from local game files; skipped without them).

mod common;

use omc_rules::extensions::race_loader::{extension_net_from_wire, extension_net_to_wire};
use omc_sim::session::{Command, Session, StepInput};
use omc_sim::SessionInit;
use serde_json::{json, Value};

fn tpark() -> Option<SessionInit> {
    if !common::cases().iter().any(|c| c == "TPARK-omtm2") {
        eprintln!("no TPARK-omtm2 fixture: skipped");
        return None;
    }
    Some(common::session_init(&common::load("TPARK-omtm2")))
}

fn session(mut init: SessionInit, payload: Value, authority: Option<&str>) -> Session {
    init.extension = Some(payload);
    if let Some(a) = authority {
        init.net = Some(omc_sim::init::NetInit { policy: Some("smooth".into()), authority: Some(a.into()), pass: false });
    }
    Session::new(init).expect("a Race & Rumble session")
}

fn ext(s: &Session) -> Value {
    s.race_view().and_then(|r| r.extension).expect("the mode's view")
}

/// Steps until the countdown is over.
fn start(s: &mut Session) {
    let mut input = StepInput::default();
    while !s.race_view().unwrap().started {
        s.step(&mut input);
    }
}

// tests/net-extension.test.mjs "Chase in the session: busts by distance on the owner, sent to a follower; the clock
// gives it to the cops"
#[test]
fn chase_in_the_session() {
    let Some(init) = tpark() else { return };
    let n = init.trucks.len();
    let mut roles = vec![1; n];
    roles[0] = 0;
    let payload = json!({ "mode": "race-rumble", "variant": "chase", "teams": roles, "roles": roles, "laps": 2, "minutes": 1 });
    let mut owner = session(init.clone(), payload.clone(), Some("owner"));
    let mut follower = session(init, payload, Some("follower"));
    assert!(owner.extension().unwrap().keeps_race());
    // Every cop is out of the race: no checkpoint, no lap.
    assert!((1..n).all(|i| owner.out_of_race(i)) && !owner.out_of_race(0));
    start(&mut owner);
    start(&mut follower);
    // Cop 1 drives up beside the suspect; every other cop is far off.
    let mut input = StepInput::default();
    for s in [&mut owner, &mut follower] {
        let p = s.trucks[0].state.pos;
        for (i, t) in s.trucks.iter_mut().enumerate().skip(1) {
            t.state.pos = [p[0] + if i == 1 { 20.0 } else { 300.0 + 50.0 * i as f64 }, p[1], p[2]];
        }
        s.step(&mut input);
    }
    let busts = |s: &Session| ext(s)["busts"].as_array().unwrap().iter().map(|b| b.as_f64().unwrap()).collect::<Vec<_>>();
    assert_eq!(busts(&owner)[..3], [0.0, 1.0, 0.0]);
    assert_eq!(ext(&owner)["event"]["kind"], json!("bust"));
    assert_eq!(owner.race_view().unwrap().trucks[1].score, 1.0);
    assert!(busts(&follower).iter().all(|&b| b == 0.0), "the follower waits for the owner");
    // The owner's state reaches the follower through the room's wire (both number their trucks alike here).
    let net = owner.advance(owner.now(), &mut input, None).mode_net.expect("the owner sends its state");
    assert!(follower.advance(follower.now(), &mut input, None).mode_net.is_none(), "a follower sends none");
    let wire = extension_net_to_wire("race-rumble", &net, &|i| i as u32 + 1).unwrap();
    let back = extension_net_from_wire("race-rumble", &wire, &|v| v.checked_sub(1).map(|i| i as usize), n).unwrap();
    follower.command(Command::Mode(back));
    assert_eq!(busts(&follower)[..3], [0.0, 1.0, 0.0]);
    // No bust in the 3 s after one.
    owner.step(&mut input);
    assert_eq!(busts(&owner)[1], 1.0);
    // The minute runs out: the cops win, the cops first by busts.
    while !owner.race_view().unwrap().over {
        owner.step(&mut input);
        assert!(owner.race_view().unwrap().clock < 70.0, "the clock ends the chase");
    }
    let view = owner.race_view().unwrap();
    assert_eq!(ext(&owner)["winner"], json!(1), "time up: the cops");
    assert_eq!(view.trucks[0].place as usize, n, "the suspect last");
    // The cops by their busts: which of them has the most is the minute's own race.
    let score = busts(&owner);
    let mut cops: Vec<usize> = (1..n).collect();
    cops.sort_by_key(|&i| view.trucks[i].place);
    assert_eq!(view.trucks[cops[0]].place, 1);
    assert!(cops.windows(2).all(|w| score[w[0]] >= score[w[1]]), "the cops by their busts: {score:?}");
}

// docs/EXTENSIONS.md: a session through the generic payload, its public state and its finish; Race & Rumble's classic
// teams of a racer and a blocker.
#[test]
fn classic_race_rumble_keeps_the_race_and_ends_with_the_first_racer_home() {
    let Some(init) = tpark() else { return };
    let n = init.trucks.len();
    let (teams, roles) = omc_rules::extensions::race_rumble::rnr_teams(n, false, "classic", &[]);
    let payload = json!({ "mode": "race-rumble", "variant": "classic", "teams": teams, "roles": roles, "laps": 1, "minutes": null });
    let mut s = session(init, payload, None);
    for (i, &r) in roles.iter().enumerate() {
        assert_eq!(s.out_of_race(i), r == 1, "truck {i}");
    }
    start(&mut s);
    let mut input = StepInput::default();
    let racers = roles.iter().filter(|&&r| r == 0).count() as u32;
    for _ in 0..600 {
        s.step(&mut input);
    }
    let view = s.race_view().unwrap();
    // While it runs only the racers are placed, among themselves; a blocker has no place and no checkpoint.
    for (i, t) in view.trucks.iter().enumerate() {
        if roles[i] == 1 {
            assert_eq!((t.place, t.checkpoint, t.out_of_race), (0, 0, true), "blocker {i}");
        } else {
            assert!(t.place >= 1 && t.place <= racers, "racer {i}: {}", t.place);
        }
    }
    assert_eq!(ext(&s)["over"], json!(false));
    // Ended early: decided at once, every truck placed, the winning team 10 points a truck.
    let done = s.finish_race(|_| {}).unwrap();
    let e = done.extension.unwrap();
    assert_eq!(e["over"], json!(true));
    let winner = e["winner"].as_u64().unwrap() as u32;
    let mut places: Vec<u32> = done.trucks.iter().map(|t| t.place).collect();
    places.sort();
    assert_eq!(places, (1..=n as u32).collect::<Vec<_>>());
    for (i, t) in done.trucks.iter().enumerate() {
        assert_eq!(t.score, if teams[i] == winner { 10.0 } else { 4.0 });
    }
}

// A mode whose runtime is not ported yet is refused by name, never raced as something else.
#[test]
fn an_unported_mode_is_refused_by_name() {
    let Some(mut init) = tpark() else { return };
    init.extension = Some(json!({ "mode": "no-such-mode", "minutes": 5 }));
    let err = Session::new(init).err().expect("refused").to_string();
    assert!(err.contains("an unknown mode"), "{err}");
}

// tests/freestyle.test.mjs "Freestyle in the simulation worker: the clock runs out and the run is judged"
#[test]
fn freestyle_in_the_session() {
    let Some(mut init) = tpark() else { return };
    init.trucks.truncate(1);
    init.trucks[0].autopilot = false;
    if let Some(r) = init.race.as_mut() {
        r.checkpoints.clear();
        r.laps = Some(1.0);
        r.mode = Some("circuit".into());
    }
    let mut s = session(init, json!({ "mode": "freestyle", "minutes": 1 }), None);
    // Trick physics reaches the ground the trucks drive on.
    assert_eq!(s.world.ground.terrain_ground().rules.air_pitch_control, Some(omc_rules::extensions::freestyle::TRICK_AIR_PITCH_CONTROL));
    let mut input = StepInput { keys: Some(omc_sim::session::Keys { accelerate: true, ..Default::default() }), ..Default::default() };
    let mut time = 0.0;
    while time < 30.0 {
        time += 0.25;
        s.advance(time, &mut input, None);
    }
    let r = s.race_view().unwrap();
    let e = r.extension.clone().unwrap();
    assert_eq!(e["mode"], json!("freestyle"));
    let left = e["left"].as_f64().unwrap();
    assert!(left < 60.0 && left > 0.0, "left {left}");
    assert!(!r.over);
    while time < 70.0 {
        time += 0.25;
        let accelerate = time % 8.0 < 6.0;
        input.keys = Some(omc_sim::session::Keys { accelerate, ..Default::default() });
        s.advance(time, &mut input, None);
    }
    let r = s.race_view().unwrap();
    let e = r.extension.clone().unwrap();
    assert!(r.over && r.trucks.iter().all(|t| t.finished));
    assert_eq!(e["done"], json!(true));
    let score = e["score"].as_f64().unwrap();
    assert!(score > 0.0 && score <= 10.0, "score {score}");
    assert_eq!(r.trucks[0].score, score);
}
