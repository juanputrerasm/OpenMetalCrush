//! A Community Patch 4 room's session (OpenMTM2 tests/net-remote-truck.test.mjs's "cp4" cases), on TPARK's recorded
//! init (fixtures/sim, from local game files; skipped without them). Two trucks: the grid's first slot, ours, and its
//! fifth, another machine's (`remote`).

mod common;

use omc_sim::init::NetInit;
use omc_sim::session::{NetProgress, Session, StepInput};
use openphotex_sim::mtm2::race::race::race_started;

/// `cp4Trucks({ race: true })`: a 3-lap circuit in a CP4 room.
fn cp4_race() -> Option<Session> {
    if !common::cases().iter().any(|c| c == "TPARK-omtm2") {
        eprintln!("no TPARK-omtm2 fixture: skipped");
        return None;
    }
    let mut init = common::session_init(&common::load("TPARK-omtm2"));
    let trucks = std::mem::take(&mut init.trucks);
    init.trucks = [0, 4].iter().filter_map(|&k| trucks.get(k).cloned()).collect();
    for t in init.trucks.iter_mut() {
        t.autopilot = false;
    }
    init.trucks[1].remote = true;
    init.extension = None;
    init.net = Some(NetInit { policy: Some("cp4".into()), authority: None, pass: false });
    if let Some(r) = init.race.as_mut() {
        r.laps = Some(3.0);
        r.mode = Some("circuit".into());
    }
    Some(Session::new(init).expect("a CP4 session"))
}

// "cp4: our truck's progress goes at each pass with the total before the lap it closed, then again with it"
#[test]
fn cp4_progress_goes_at_each_pass_with_the_total_before_the_lap_it_closed_then_again_with_it() {
    let Some(mut session) = cp4_race() else { return };
    let (mut sim, mut wall) = (0.0, 5.0);
    let mut tick = |s: &mut Session| {
        sim += 0.1;
        wall += 0.1;
        s.advance(sim, &mut StepInput::default(), Some(wall)).net_progress
    };
    for _ in 0..60 {
        if session.race.as_ref().is_some_and(race_started) {
            break;
        }
        tick(&mut session);
    }
    tick(&mut session);
    // A pass that closes lap 1 (as the race rules leave the row).
    {
        let me = &mut session.race.as_mut().unwrap().trucks[0];
        me.pass_count = 6;
        me.laps = 1;
        me.lap_times = vec![40.5];
        me.race_time = 40.5;
    }
    let p = |segments: u32, total: f64| NetProgress { truck: 0, segments, total };
    // CP4 24f00f80 (reply_to_kmaster_online_rooms_5.md Q2): the pass's 0x26, then one after the lap closes.
    assert_eq!(tick(&mut session), Some(vec![p(6, 0.0), p(6, 40.5)]), "lap 1's own time left out, then in");
    assert_eq!(tick(&mut session), None, "once");
    session.race.as_mut().unwrap().trucks[0].pass_count = 7;
    assert_eq!(tick(&mut session), Some(vec![p(7, 40.5)]));
}

// "a weekend's pass: the rival's lane is judged by their machine, and a rival who leaves is out"
#[test]
fn in_a_weekend_pass_a_rival_who_leaves_is_out() {
    use omc_sim::session::{Command, CommandResult};
    let make = || {
        let mut init = common::session_init(&common::load("TPARK-omtm2"));
        let trucks = std::mem::take(&mut init.trucks);
        init.trucks = [0, 4].iter().filter_map(|&k| trucks.get(k).cloned()).collect();
        for (i, t) in init.trucks.iter_mut().enumerate() {
            t.autopilot = false;
            t.lane = Some(1 - i);
        }
        init.trucks[1].remote = true;
        init.extension = None;
        init.net = Some(NetInit { policy: Some("smooth".into()), authority: None, pass: true });
        let r = init.race.as_mut().unwrap();
        r.laps = Some(1.0);
        r.mode = Some("drag".into());
        Session::new(init).expect("a session")
    };
    if !common::cases().iter().any(|c| c == "TPARK-omtm2") {
        return;
    }
    let mut s = make();
    let lanes: Vec<bool> = s.drag.as_ref().expect("a drag race").lanes.iter().map(|l| l.remote).collect();
    assert_eq!(lanes, [true, false], "the rival's lane is their machine's to judge");
    assert!(matches!(s.command(Command::Progress { truck: 1, segments: 2.0, total: 0.0 }), CommandResult::Bool(true)));
    assert!(matches!(s.command(Command::HandOver(1)), CommandResult::Bool(true)));
    s.advance(0.2, &mut StepInput::default(), Some(5.1));
    assert_eq!(s.race_view().unwrap().trucks[1].dq.map(|d| d.name()), Some("timeout"));
}
