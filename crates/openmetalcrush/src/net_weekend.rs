//! The drag weekend of an online room, ported from OpenMTM2 `src/app/net-weekend.js` (`omc_rules::net_weekend` holds its
//! rules): what the room's owner does to run it, each player's way to its screen (`WeekendView::follow`), and the race's
//! request for a pass. The state is in the room's settings, so a new owner goes on where the old one stopped.

use crate::net::{Env, GameCtx};
use omc_net::game::GameState;
use omc_net::room_session::{Pass, RoundComputer};
use omc_rules::catalog::{Catalog, CatalogTrack};
use omc_rules::drag_event::{Phase, Strip};
use omc_rules::drag_weekend::{DragPass, PassEntrant, PassKind, PassResult};
use omc_rules::net_weekend::{arm_round, create_net_weekend, next_racers, open_pairings, round_entrants, take_round, NetWeekend, RoundPass, WeekendPlayer};
use omc_rules::truck_files::listed_truck;
use omc_ui::bitmap::context::{NetEntrant, NetRaceParams, RaceRequest};
use omc_ui::bitmap::net::WeekendView;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// This player's side of the room's weekend (`net.watch`, `net.weekendSeen`).
#[derive(Debug, Default)]
pub(crate) struct Following {
    /// The pairing chosen to watch: `None` not chosen, `Some(None)` nothing.
    pub watch: Option<Option<usize>>,
    /// The weekend is done and its final order was looked at.
    pub seen: bool,
    /// A round is over, its passes not taken in yet.
    pub over: Option<(u32, Vec<Pass>)>,
    /// This player neither races in the round being run nor watches it.
    pub idle: bool,
}

fn room_track<'a>(st: &GameState, catalog: &'a Catalog) -> Option<&'a CatalogTrack> {
    st.game.track.as_ref().and_then(|(sit, name)| omc_rules::catalog::track_by_title(&catalog.tracks, sit, name))
}

/// Whether the room's track is a drag strip, where a drag weekend can be held (`roomDragStrip`).
pub(crate) fn drag_strip(st: &GameState, catalog: &Catalog) -> bool {
    room_track(st, catalog).is_some_and(|t| t.race_type == "drag")
}

fn present(st: &GameState) -> HashSet<u32> {
    st.players.iter().map(|p| p.dpid).collect()
}

fn weekend_of(st: &GameState) -> Option<NetWeekend> {
    st.weekend.as_ref().and_then(NetWeekend::from_value)
}

/// GO with a weekend chosen (the owner's): its field drawn, and everybody goes to its screen (`beginWeekend`).
pub(crate) fn begin(g: &mut GameCtx, env: &mut Env) -> Result<(), String> {
    let st = g.session.state();
    let (Some(chosen), Some(track)) = (weekend_of(&st), room_track(&st, env.catalog)) else { return Ok(()) };
    let players: Vec<WeekendPlayer> = st.players.iter().map(|p| WeekendPlayer { id: p.dpid, name: p.name.clone(), truck: p.truck.clone() }).collect();
    let trucks: Vec<String> = env.catalog.trucks.iter().filter(|t| !t.hidden).map(|t| t.file.clone()).collect();
    let names = omc_rules::race_setup::cpu_names(&env.settings.ai_names.iter().map(|n| Some(n.clone())).collect::<Vec<_>>());
    let strip = Strip { file: track.key().to_string(), name: track.name.clone() };
    let w = create_net_weekend(strip, &players, chosen.fill, st.game.laps.max(1) as u32, &trucks, &names, env.random)?;
    g.session.set_weekend(Some(w.to_value()))
}

/// The names of those who race next and are not ready; the owner is asked nothing (`waitingFor`).
fn waiting_for(st: &GameState, w: &NetWeekend) -> Vec<String> {
    let racers: HashSet<u32> = next_racers(w).into_iter().filter_map(|i| w.members[i]).collect();
    st.players.iter().filter(|p| racers.contains(&p.dpid) && !p.ready && !p.is_host).map(|p| p.name.clone()).collect()
}

/// Run the next round (the owner's; `startWeekendRound`).
pub(crate) fn start_round(g: &mut GameCtx, env: &mut Env) {
    let st = g.session.state();
    let Some(w) = weekend_of(&st).filter(NetWeekend::running) else { return };
    if !st.is_host || st.racing || st.round.is_some() || !waiting_for(&st, &w).is_empty() {
        return;
    }
    let lanes: HashMap<u32, i32> = st.players.iter().map(|p| (p.dpid, p.lane)).collect();
    let (armed, start) = arm_round(&w, &present(&st), &lanes, env.random);
    let Some(start) = start else {
        let _ = g.session.set_weekend(Some(armed.to_value()));
        return;
    };
    let track = room_track(&st, env.catalog);
    let weather = if st.game.weather >= 0 {
        st.game.weather
    } else {
        let allowed = omc_rules::weather::allowed_weathers(track.and_then(|t| t.weather_mask));
        allowed[(((env.random)() * allowed.len() as f64).floor() as usize).min(allowed.len() - 1)]
    };
    let rules = Value::Object(omc_rules::host_rules::host_rules(env.settings, None, track.map(|t| (t.key(), t.race_type.as_str()))));
    let computers: Vec<RoundComputer> = start.computers.into_iter().map(|c| RoundComputer { name: c.name, truck: c.truck, owner: c.owner }).collect();
    let _ = g.session.start_round(armed.to_value(), &start.racers, &computers, weather, Some(rules));
}

/// What a player who does not race looks at: their choice, else the round's first pairing; `None` for nothing.
fn watched(f: &Following, w: &NetWeekend) -> Option<usize> {
    let open: Vec<usize> = open_pairings(w).iter().map(|p| p.pair).collect();
    match f.watch {
        Some(None) => None,
        Some(Some(p)) if open.contains(&p) => Some(p),
        _ => open.first().copied(),
    }
}

/// Follow the room's weekend, each frame (`followWeekend`): the round's passes into the bracket, by whoever owns the room
/// now. A round nobody finished is run again.
pub(crate) fn follow(g: &mut GameCtx, env: &mut Env) {
    let f = &g.weekend;
    if f.over.is_none() && f.watch.is_none() && !f.seen {
        return;
    }
    let st = g.session.state();
    let Some(w) = weekend_of(&st).filter(NetWeekend::running) else {
        g.weekend = Following { idle: g.weekend.idle, ..Default::default() };
        return;
    };
    if w.event.as_ref().is_some_and(|e| e.phase != Phase::Done) {
        g.weekend.seen = false;
    }
    if !st.is_host || w.heat.as_ref().map(|h| h.id) != g.weekend.over.as_ref().map(|o| o.0) {
        return;
    }
    let Some((_, passes)) = g.weekend.over.take() else { return };
    let passes = passes.iter().map(|p| (p.vehicle, RoundPass { et: p.et, code: p.code, lane: p.lane.map(|l| l as usize), pace: p.pace })).collect();
    let _ = g.session.set_weekend(Some(take_round(&w, &passes, &present(&st), env.random).to_value()));
}

/// The weekend as the lobby and its screen show it.
pub(crate) fn view(g: &GameCtx, st: &GameState) -> Option<WeekendView> {
    let weekend = weekend_of(st)?;
    let done = weekend.event.as_ref().is_some_and(|e| e.phase == Phase::Done);
    Some(WeekendView {
        me: st.self_id,
        round: st.round.clone().or_else(|| st.racing.then(Vec::new)),
        waiting: waiting_for(st, &weekend),
        watch: watched(&g.weekend, &weekend),
        follow: weekend.running() && !(g.weekend.seen && done),
        weekend,
    })
}

/// The race's request for this machine's part in the round that starts, or `None` when it has none (`weekendRace`).
pub(crate) fn race(g: &GameCtx, weekend: &Value, weather: i32, track: &CatalogTrack, env: &Env) -> Option<RaceRequest> {
    let st = g.session.state();
    let w = NetWeekend::from_value(weekend)?;
    let lane = usize::from(st.players.iter().any(|p| p.local && p.lane == 1));
    let view = round_entrants(&w, st.self_id, lane, watched(&g.weekend, &w))?;
    let known = |f: &str| listed_truck(env.catalog.trucks.iter().filter(|t| !t.hidden), f).map(|t| t.file.clone());
    let own = w.driver_of(st.self_id).and_then(|i| Some(w.event.as_ref()?.drivers[i].truck.clone()));
    let mine = own.and_then(|t| known(&t)).or_else(|| env.catalog.trucks.iter().find(|t| !t.hidden).map(|t| t.file.clone())).unwrap_or_default();
    // A truck this install lacks is drawn as the player's own, as in any network race.
    let file = |truck: &str| known(truck).unwrap_or_else(|| mine.clone());
    let entrants: Vec<NetEntrant> = view
        .entrants
        .iter()
        .map(|e| NetEntrant { dpid: e.member.unwrap_or_else(|| omc_net::room_session::computer_id(e.vehicle)), vehicle: e.vehicle, name: e.name.clone(), file: file(&e.truck), local: e.player, computer: e.computer, owned: !e.remote })
        .collect();
    let pass = DragPass {
        kind: if view.qualifying { PassKind::Qualify } else { PassKind::Pairing },
        number: w.n,
        entrants: view.entrants.iter().map(|e| PassEntrant { name: e.name.clone(), file: file(&e.truck), player: e.player, slot: e.slot, driver: e.driver, launch: e.launch, stage_depth: e.stage_depth }).collect(),
    };
    let rules = st.game.rules.clone();
    let difficulty = rules.as_ref().and_then(|r| r.get("difficulty")).and_then(Value::as_u64).map_or(env.settings.difficulty, |d| d as u32);
    Some(RaceRequest {
        track: track.key().to_string(),
        mode: "drag".into(),
        laps: if view.qualifying { 1 } else { w.laps.max(1) },
        difficulty,
        opponents: Vec::new(),
        weather: Some(weather.max(0) as u32),
        free_roam: false,
        truck: pass.entrants[0].file.clone(),
        setup: Some(env.driver.garage.clone()),
        demo: false,
        spectator: !view.racing,
        tournament: false,
        ai_speed: None,
        drag: Some(pass),
        net: Some(NetRaceParams {
            entrants,
            host: false,
            policy: "smooth".into(),
            rate_hz: 20.0,
            wheels: Some((st.game.wheels, st.game.wheels_repair_s as f64)),
            rules,
            penalties: false,
            rooms: true,
            pass: true,
        }),
        game_mode: String::new(),
        ghost: None,
    })
}

/// What each truck this machine drove made of its pass, for the room (`link.passes`).
pub(crate) fn passes(params: &NetRaceParams, pass: &DragPass, got: &[PassResult]) -> Vec<Pass> {
    let entrant = |r: &PassResult| pass.entrants.iter().position(|e| e.slot == r.lane).and_then(|i| params.entrants.get(i));
    let pace = got.iter().find(|r| entrant(r).is_some_and(|e| e.vehicle == 0)).and_then(|r| r.et);
    got.iter()
        .filter_map(|r| {
            let e = entrant(r).filter(|e| e.owned && e.vehicle > 0)?;
            Some(Pass { vehicle: e.vehicle, et: r.et, code: r.code, lane: Some(r.lane as u32), pace })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_this_machines_trucks_are_told_with_the_pace_trucks_time() {
        let e = |vehicle, owned| NetEntrant { dpid: 1, vehicle, name: String::new(), file: String::new(), local: vehicle == 2, computer: vehicle == 0, owned };
        let p = |slot, driver| PassEntrant { name: String::new(), file: String::new(), player: false, slot, driver, launch: None, stage_depth: None };
        let params = |entrants| NetRaceParams { entrants, host: false, policy: "smooth".into(), rate_hz: 20.0, wheels: None, rules: None, penalties: false, rooms: true, pass: true };
        let got = [PassResult { driver: Some(1), lane: 1, et: Some(8.5), code: None }, PassResult { driver: None, lane: 0, et: Some(9.0), code: None }];
        let pass = DragPass { kind: PassKind::Qualify, number: 1, entrants: vec![p(1, Some(1)), p(0, None)] };
        assert_eq!(passes(&params(vec![e(2, true), e(0, true)]), &pass, &got), [Pass { vehicle: 2, et: Some(8.5), code: None, lane: Some(1), pace: Some(9.0) }]);
        // A person's rival is theirs to tell.
        assert_eq!(passes(&params(vec![e(2, true), e(3, false)]), &pass, &got).iter().map(|p| (p.vehicle, p.pace)).collect::<Vec<_>>(), [(2, None)]);
    }
}
