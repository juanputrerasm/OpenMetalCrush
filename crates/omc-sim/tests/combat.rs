//! Combat, Deathmatch and Wheels damage in the session (OpenMTM2 tests/combat.test.mjs, deathmatch.test.mjs and
//! loose-wheels.test.mjs's worker cases, tests/net-extension.test.mjs's Combat cases), on TPARK's recorded init
//! (fixtures/sim, from local game files; skipped without them). Two trucks: the grid's first and fifth slots.

mod common;

use omc_rules::extensions::combat::COMBAT_HP;
use omc_rules::extensions::race_loader::{extension_net_from_wire, extension_net_own_from_wire, extension_net_own_to_wire, extension_net_to_wire};
use omc_sim::extensions::combat_session::CombatRuntime;
use omc_sim::extensions::deathmatch_session::DeathmatchRuntime;
use omc_sim::extensions::loose_wheels_session::LooseWheelsRuntime;
use omc_sim::session::{Command, Session, StepInput};
use omc_sim::SessionInit;
use serde_json::{json, Value};

fn tpark(autopilot: [bool; 2]) -> Option<SessionInit> {
    if !common::cases().iter().any(|c| c == "TPARK-omtm2") {
        eprintln!("no TPARK-omtm2 fixture: skipped");
        return None;
    }
    let mut init = common::session_init(&common::load("TPARK-omtm2"));
    let trucks = std::mem::take(&mut init.trucks);
    init.trucks = [0, 4].iter().filter_map(|&k| trucks.get(k).cloned()).collect();
    for (t, a) in init.trucks.iter_mut().zip(autopilot) {
        t.autopilot = a;
    }
    Some(init)
}

fn ext(s: &Session) -> Value {
    s.race_view().and_then(|r| r.extension).expect("the mode's view")
}

fn run_to(s: &mut Session, seconds: f64) {
    let mut input = StepInput::default();
    while s.now() < seconds {
        s.step(&mut input);
    }
}

fn combat(s: &mut Session) -> &mut CombatRuntime {
    s.extension_debug().and_then(|a| a.downcast_mut::<CombatRuntime>()).expect("Combat's runtime")
}

/// Truck `i` struck hard from in front by nothing: its last velocity at rest, now 60 ft/s backwards.
fn kick(s: &mut Session, i: usize, back_ft_s: f64) {
    combat(s).core.per[i].rec.prev_vel = Some([0.0; 3]);
    combat(s).core.per[i].rec.met = None;
    let t = &mut s.trucks[i];
    t.state.bvel = [0.0, 0.0, -back_ft_s];
    t.state.matrix = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
}

// tests/combat.test.mjs "a Combat race in the worker: a hit takes a wheel off and throws it loose, a wreck leaves the
// race, the last truck wins"
#[test]
fn a_combat_race_in_the_session() {
    let Some(mut init) = tpark([true, true]) else { return };
    // No credits: a computer truck would buy its wheel straight back.
    init.extension = Some(json!({ "mode": "combat", "laps": 3, "toughness": "normal", "credits": true, "startCredits": 0, "aggression": "low" }));
    let mut s = Session::new(init).expect("a Combat session");
    assert!(s.extension().unwrap().keeps_race());
    run_to(&mut s, 5.0);
    assert!(s.race_view().unwrap().started);
    {
        let t1 = &mut combat(&mut s).core.c.trucks[1];
        t1.global = COMBAT_HP.global * 0.45;
        t1.wheels[0] = 0.0;
    }
    kick(&mut s, 1, 60.0);
    let mut input = StepInput::default();
    for _ in 0..4 {
        s.step(&mut input);
    }
    assert!(combat(&mut s).core.c.trucks[1].lost.iter().any(|x| *x), "a wheel off");
    let view = ext(&s);
    assert_eq!(view["loose"].as_array().unwrap().len(), 1);
    assert_eq!(s.loose_boxes().count(), 1, "every truck meets it");
    assert!(view["lost"][1].as_array().unwrap().iter().any(|x| x == true));
    assert!(view["log"].as_array().unwrap().iter().any(|e| e["kind"] == "wheel" && e["truck"] == 1));
    // A lost wheel gives no grip.
    s.step(&mut input);
    let w = view["loose"][0]["wheel"].as_u64().unwrap() as usize;
    assert_eq!(s.trucks[1].state.tires[w].grip, 0.0);
    // Wrecked: out of the race, and the last truck running wins it.
    combat(&mut s).core.c.trucks[1].global = 1.0;
    kick(&mut s, 1, 60.0);
    for _ in 0..4 {
        s.step(&mut input);
    }
    assert!(combat(&mut s).core.c.trucks[1].wrecked);
    assert!(s.out_of_race(1));
    let after = s.race_view().unwrap();
    let e = after.extension.as_ref().unwrap();
    assert_eq!(e["out"][1], json!(true));
    assert_eq!(e["over"], json!(true));
    assert_eq!(e["winner"], json!(0));
    assert_eq!(after.trucks[0].place, 1);
}

// tests/combat.test.mjs "the repair key in the worker: the player's credits buy its repair"
#[test]
fn the_repair_key_in_the_session() {
    let Some(mut init) = tpark([false, true]) else { return };
    init.extension = Some(json!({ "mode": "combat", "laps": 3, "toughness": "normal", "credits": true, "startCredits": 2000, "aggression": "low" }));
    let mut s = Session::new(init).expect("a Combat session");
    run_to(&mut s, 5.0);
    combat(&mut s).core.c.trucks[0].global = 400.0;
    s.step(&mut StepInput { mode_action: Some("repair".into()), ..Default::default() });
    let c = &combat(&mut s).core.c;
    assert_eq!(c.trucks[0].global, COMBAT_HP.global);
    assert!(c.trucks[0].credits < 2000.0);
    assert!(c.log.iter().any(|e| e.kind == "repair" && e.truck == 0));
    // Leaving the fight: out, and the other truck is the last standing.
    s.step(&mut StepInput { mode_action: Some("quit".into()), ..Default::default() });
    assert!(combat(&mut s).core.c.trucks[0].quit);
    s.step(&mut StepInput::default());
    assert_eq!(ext(&s)["winner"], json!(1));
}

/// A Combat machine of a room: its own truck first, the other machine's second (`remote`).
fn machine(authority: &str, rules: Value) -> Option<Session> {
    let mut init = tpark([false, false])?;
    init.trucks[1].remote = true;
    let mut payload = json!({ "mode": "combat", "laps": 3, "toughness": "normal", "credits": true, "startCredits": 500, "aggression": "low" });
    for (k, v) in rules.as_object().unwrap() {
        payload[k] = v.clone();
    }
    init.extension = Some(payload);
    init.net = Some(omc_sim::init::NetInit { policy: Some("smooth".into()), authority: Some(authority.into()), pass: false });
    Some(Session::new(init).expect("a Combat session"))
}

/// Machine A (the owner) has vehicles 1, 2 as its trucks 0, 1; machine B (a follower) has 2, 1.
fn to_a(data: &Value) -> Value {
    let wire = extension_net_own_to_wire("combat", data, &|i| [2, 1][i]).unwrap();
    let text: Value = serde_json::from_str(&wire.to_string()).unwrap();
    extension_net_own_from_wire("combat", &text, &|v| [1u32, 2].iter().position(|&x| x == v), 2).unwrap()
}

fn own(s: &mut Session) -> Value {
    s.extension().unwrap().net_own(s).unwrap()
}

// tests/net-extension.test.mjs "Combat online: each machine judges its own truck and sends it; the others take it, a
// wheel and a wreck told"
#[test]
fn combat_online_each_machine_judges_its_own_truck() {
    let (Some(mut a), Some(mut b)) = (machine("owner", json!({})), machine("follower", json!({}))) else { return };
    let first = own(&mut b);
    assert_eq!(first["trucks"][1], Value::Null, "B sends only the truck it drives");
    combat(&mut b).core.c.trucks[0].global = 400.0;
    combat(&mut b).core.c.trucks[0].lost[2] = true;
    assert_ne!(own(&mut b)["mark"], first["mark"], "a lost wheel is sent at once");
    a.command(Command::ModeOwn { state: to_a(&own(&mut b)), from: 1 });
    let seen = ext(&a);
    assert_eq!(seen["trucks"][1]["hp"], json!(0.4));
    assert_eq!(seen["trucks"][1]["wheels"][2], json!(-1.0));
    assert_eq!(seen["lost"][1], json!([false, false, true, false]), "its wheel is off here too");
    assert_eq!(seen["loose"].as_array().unwrap().len(), 1, "and flies off here as well");
    assert!(seen["log"].as_array().unwrap().iter().any(|e| e["kind"] == "wheel" && e["truck"] == 1));
    // A's own truck is not B's to judge.
    combat(&mut a).core.c.trucks[0].global = 900.0;
    let mut other = own(&mut b);
    other["trucks"] = json!([null, { "g": 0.1, "e": 1, "b": 1, "w": [1, 1, 1, 1], "l": [false, false, false, false], "cr": 0, "d": 0, "wk": 0, "rp": 0, "wr": false, "q": false, "by": -1 }]);
    a.command(Command::ModeOwn { state: to_a(&other), from: 1 });
    assert_eq!(combat(&mut a).core.c.trucks[0].global, 900.0);
    // B's truck wrecked by A's: A gets the credit B owes, once however often it is sent.
    combat(&mut b).core.c.trucks[0].wrecked = true;
    let mut owed = own(&mut b);
    owed["owed"] = json!([{ "hp": 0, "wrecks": 0 }, { "hp": 120, "wrecks": 1 }]);
    let credits = combat(&mut a).core.c.trucks[0].credits;
    a.command(Command::ModeOwn { state: to_a(&owed), from: 1 });
    a.command(Command::ModeOwn { state: to_a(&owed), from: 1 });
    assert_eq!(combat(&mut a).core.c.trucks[0].credits, credits + 120.0 + 1000.0);
    assert_eq!(combat(&mut a).core.c.trucks[0].wrecks, 1);
    assert_eq!(ext(&a)["out"][1], json!(true), "B's truck is out here");
    assert!(a.out_of_race(1));
}

// tests/net-extension.test.mjs "Combat online: the owner decides the end and its rules are everyone's"
#[test]
fn combat_online_the_owner_decides_the_end() {
    let (Some(mut a), Some(mut b)) = (machine("owner", json!({ "toughness": "tough", "credits": true, "startCredits": 800 })), machine("follower", json!({}))) else { return };
    let send = |a: &Session| {
        let state = a.extension().unwrap().net_state(a).unwrap();
        let wire = extension_net_to_wire("combat", &state, &|i| [1, 2][i]).unwrap();
        extension_net_from_wire("combat", &serde_json::from_str(&wire.to_string()).unwrap(), &|v| [2u32, 1].iter().position(|&x| x == v), 2).unwrap()
    };
    b.command(Command::Mode(send(&a)));
    assert_eq!(combat(&mut b).core.c.full.global, combat(&mut a).core.c.full.global, "the owner's toughness");
    assert_eq!(combat(&mut b).core.c.trucks[0].credits, 800.0, "the owner's credits at the start");
    run_to(&mut a, 5.0);
    run_to(&mut b, 5.0);
    // A wreck on B's machine: B decides nothing, the owner ends it.
    combat(&mut b).core.c.trucks[1].wrecked = true;
    b.step(&mut StepInput::default());
    assert!(!b.race_view().unwrap().over, "a follower waits for the owner");
    combat(&mut a).core.c.trucks[1].wrecked = true;
    combat(&mut a).core.c.order.push(1);
    a.step(&mut StepInput::default());
    assert!(a.race_view().unwrap().over);
    b.command(Command::Mode(send(&a)));
    assert!(b.race_view().unwrap().over);
    assert_eq!(ext(&b)["winner"], json!(1), "A's truck, B's truck 1, won");
}

fn dm(s: &mut Session) -> &mut DeathmatchRuntime {
    s.extension_debug().and_then(|a| a.downcast_mut::<DeathmatchRuntime>()).expect("Deathmatch's runtime")
}

fn dm_session(rules: Value) -> Option<Session> {
    let mut init = tpark([true, true])?;
    let mut payload = json!({ "mode": "deathmatch", "minutes": 1, "toughness": "normal", "respawn": true, "repairs": false, "cpuRepairs": false, "aggression": "normal", "helicopter": false, "spots": [] });
    for (k, v) in rules.as_object().unwrap() {
        payload[k] = v.clone();
    }
    init.extension = Some(payload);
    // A Deathmatch keeps no race of the track's (race.js `{ checkpoints: [], laps: 1, mode: "circuit" }`).
    if let Some(r) = init.race.as_mut() {
        r.checkpoints.clear();
        r.laps = Some(1.0);
    }
    Some(Session::new(init).expect("a Deathmatch session"))
}

// tests/deathmatch.test.mjs "Deathmatch in the worker: a wreck dealt scores, a wreck of its own costs one, the wreck
// comes back whole and protected"
#[test]
fn deathmatch_in_the_session_a_wreck_of_its_own_and_the_respawn() {
    let Some(mut s) = dm_session(json!({})) else { return };
    assert!(!s.extension().unwrap().keeps_race());
    run_to(&mut s, 5.0);
    dm(&mut s).core.c.trucks[1].global = 1.0;
    dm(&mut s).core.per[1].rec.prev_vel = Some([0.0; 3]);
    dm(&mut s).core.per[1].rec.met = None;
    s.trucks[1].state.bvel = [0.0, 0.0, -90.0];
    let mut input = StepInput::default();
    for _ in 0..4 {
        s.step(&mut input);
    }
    let v = ext(&s);
    assert_eq!(v["trucks"][1]["wrecked"], json!(true));
    assert_eq!(v["selfWrecks"][1], json!(1), "wrecked by nothing: its own");
    assert_eq!(v["scores"][1], json!(-1));
    let at = s.now();
    run_to(&mut s, at + omc_rules::extensions::deathmatch::RESPAWN_LIE_S + 0.1);
    let v = ext(&s);
    assert_eq!(v["trucks"][1]["wrecked"], json!(false), "back whole");
    assert_eq!(v["respawns"][1], json!(1));
    assert!(v["protected"][1].as_f64().unwrap() > 0.0, "protected");
    assert!(v["log"].as_array().unwrap().iter().any(|e| e["kind"] == "revive" && e["truck"] == 1));
}

// tests/deathmatch.test.mjs "Deathmatch in the worker: the round ends on time with places by score; without respawns
// the last truck ends it", and "the repair key works only with repairs on"
#[test]
fn deathmatch_in_the_session_the_round_and_the_repair_key() {
    let Some(mut s) = dm_session(json!({ "respawn": false })) else { return };
    run_to(&mut s, 5.0);
    dm(&mut s).core.c.trucks[0].wrecks = 2;
    dm(&mut s).core.c.trucks[1].quit = true;
    s.step(&mut StepInput::default());
    let v = ext(&s);
    assert_eq!(v["over"], json!(true), "the last truck running ends it");
    assert_eq!(v["winner"], json!(0));
    let Some(mut timed) = dm_session(json!({})) else { return };
    run_to(&mut timed, 5.0);
    dm(&mut timed).core.c.trucks[0].global = 400.0;
    dm(&mut timed).core.c.trucks[0].credits = 5000.0;
    timed.trucks[0].autopilot = true;
    timed.step(&mut StepInput { mode_action: Some("repair".into()), ..Default::default() });
    assert_eq!(dm(&mut timed).core.c.trucks[0].global, 400.0, "no repairs with repairs off");
    let start = timed.race.as_ref().unwrap().start_time;
    run_to(&mut timed, start + 60.5);
    assert_eq!(ext(&timed)["over"], json!(true), "the minute is up");
}

fn wheels(s: &mut Session) -> &mut LooseWheelsRuntime {
    s.mutator_debug().and_then(|a| a.downcast_mut::<LooseWheelsRuntime>()).expect("Loose Wheels' runtime")
}

// tests/loose-wheels.test.mjs "the runtime: a crash into a wall at speed, measured as Combat measures it, pops the
// struck wheel and throws it", "the pit crew holds the truck, then puts it back", and "online: a machine sends the
// wheels of the trucks it drives, and the others show them"
#[test]
fn wheels_damage_in_the_session() {
    let Some(mut init) = tpark([false, true]) else { return };
    init.loose_wheels = omc_sim::init::LooseWheels(Some(json!({ "mode": "loose-wheels", "repairS": 8 })));
    let mut s = Session::new(init.clone()).expect("a race with Wheels damage");
    assert!(s.mutator().is_some());
    run_to(&mut s, 5.0);
    let mut input = StepInput::default();
    // At 130 ft/s into a wall: stopped dead.
    let m = s.trucks[0].state.matrix;
    wheels(&mut s).per[0].rec.prev_vel = Some([m[2] * 130.0, m[5] * 130.0, m[8] * 130.0]);
    s.trucks[0].state.bvel = [0.0; 3];
    s.step(&mut input);
    s.step(&mut input);
    let v = s.advance(s.now(), &mut input, None).wheels.expect("its view");
    assert_eq!(v["trucks"][0]["wheels"][0], json!(-1.0), "the front right: struck head on");
    assert_eq!(v["loose"].as_array().unwrap().len(), 1);
    assert!(v["log"].as_array().unwrap().iter().any(|e| e["kind"] == "wheel" && e["truck"] == 0 && e["wheel"] == 0));
    assert_eq!(s.loose_boxes().count(), 1, "every truck meets it");
    // The pit crew: held still as long as the wheels take by themselves (`repairS`), then everything back.
    s.step(&mut StepInput { mode_action: Some("pit".into()), ..Default::default() });
    assert!(wheels(&mut s).wheels[0].pit_until.is_some());
    let at = s.now();
    run_to(&mut s, at + 7.9);
    assert!(wheels(&mut s).wheels[0].pit_until.is_some(), "still held");
    run_to(&mut s, at + 8.1);
    assert!(!wheels(&mut s).wheels[0].lost.iter().any(|x| *x), "back on");
    assert_eq!(wheels(&mut s).wheels[0].pits, 1);
    // Online: another machine shows this machine's wheels.
    let mut sent = s.mutator().unwrap().net_own(&s).unwrap();
    sent[0]["lost"] = json!(2);
    let mut init_b = init;
    init_b.trucks[0].remote = true;
    let mut b = Session::new(init_b).expect("the other machine");
    assert!(!b.mutator().unwrap().net_own(&b).unwrap().as_array().unwrap().iter().any(|u| u["truck"] == 0), "a remote truck is not this machine's to send");
    b.command(Command::WheelsOwn(json!([sent[0].clone()])));
    assert!(wheels(&mut b).wheels[0].lost[1], "thrown here too");
    assert_eq!(b.loose_boxes().count(), 1);
}
