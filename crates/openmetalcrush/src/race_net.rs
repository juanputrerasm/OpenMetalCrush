//! A network race's side of the race screen, ported from OpenMTM2 `src/ui/screens/race.js` (its `net` parts): the
//! net-race glue made for the race's entrants (`createNetRace`), the link's events fed to it and its commands sent to
//! the simulation thread with the next step (`netRace.receive`, `sim.call("tick", { net: netRace.commands() })`), this
//! machine's trucks sent after each step on the link's schedule (`netTick`: `netRace.collect`), the horn, YeeHaw and
//! headlights sent at once (`netSend`), what the others' packets show (`netRace.effects()`), a Parallel race's
//! penalties, the host ending the race (`hostEnded`), the results barrier (`exchangeResults`) and leaving.
//!
//! An extension race in a room (docs/EXTENSIONS.md, "Over the network") carries the mode's state through
//! race-loader.js's wire (`modeWire`): the owner's runtime state out, the follower's commands in, and the authority
//! taken over when the room's owner leaves during the race.
//!
//! The loading barrier (`await net.link.sync()`, then the host's `sendPositions`) is the loading board's
//! (`screens::Game`), before the race starts. The session is the app's (`crate::net::Net`), shared with the menus.

use crate::net::Net;
use crate::sim_thread::{NetReply, SimCommand, SimHandle};
use crossbeam_channel::Receiver;
use omc_net::game::{GameResult, RaceNews};
use omc_net::net_race::{Effect, LocalEvent, ModeWire, NetCommand, NetEntrant as RaceEntrant, NetEvent, NetRace};
use omc_rules::extensions::race_loader as rl;
use serde_json::Value;
use omc_sim::session::{Command, RaceView};
use omc_ui::bitmap::context::{NetEntrant, NetRaceParams};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

/// What a frame of the network race asks of the race screen.
#[derive(Debug, Default)]
pub struct NetFrame {
    /// What the others' packets show (horn, YeeHaw, lights, damage, a truck gone to the autopilot).
    pub effects: Vec<Effect>,
    /// The race must end now: the host ended it (0x0e).
    pub finish: bool,
    /// A CP4 host's End Race (0x0e 9, `MODE_RACECANCELLED`): no results, straight back to the lobby (race.js
    /// `netCancelled`, reply_to_kmaster_online_rooms_7.md 1c).
    pub cancel: bool,
    /// A barrier waits for these players (`"waiting"`).
    pub waiting: Option<Vec<String>>,
}

/// An extension's state over the room (race.js `modeWire`: race-loader.js's `extensionNetToWire` and the rest).
struct ExtensionWire(&'static str);

impl ModeWire for ExtensionWire {
    fn to_wire(&self, state: &Value, vehicle_of: &dyn Fn(usize) -> u32) -> Value {
        rl::extension_net_to_wire(self.0, state, vehicle_of).unwrap_or(Value::Null)
    }
    fn from_wire(&self, data: &Value, local_of: &dyn Fn(u32) -> Option<usize>, count: usize) -> Option<Value> {
        rl::extension_net_from_wire(self.0, data, local_of, count)
    }
    fn own_to_wire(&self, state: &Value, vehicle_of: &dyn Fn(usize) -> u32) -> Option<Value> {
        rl::extension_net_own_to_wire(self.0, state, vehicle_of)
    }
    fn own_from_wire(&self, data: &Value, local_of: &dyn Fn(u32) -> Option<usize>, count: usize) -> Option<Value> {
        rl::extension_net_own_from_wire(self.0, data, local_of, count)
    }
}

/// The network race.
pub struct RaceNet {
    pub net: Rc<RefCell<Net>>,
    pub params: NetRaceParams,
    /// The race's entrants in its order (the player first), who drives each in the session.
    pub entrants: Vec<NetEntrant>,
    race: NetRace,
    replies: Receiver<NetReply>,
    /// The host ended the race (`netHostEnded`), and a CP4 host cancelled it (`netCancelled`).
    host_ended: bool,
    cancelled: bool,
    /// Each truck's Parallel penalty total last sent (`sentPenalty`).
    sent_penalty: Vec<Option<u32>>,
    /// The results barrier: asked, and its answer once it came.
    pub results_asked: bool,
    pub reported: Option<BTreeMap<u32, GameResult>>,
    /// CP4 beta 0.54 hotfix 4 (CP4_EXE_ANALYSIS.md 21.6 in OpenMTM2): the host cancelled the game while the scores
    /// synchronized (the results' `cancelled`): no results, back to the lobby.
    pub results_cancelled: bool,
    /// The race's own clock for arriving states (`performance.now()`), and when the link was last pumped.
    clock: Instant,
    /// An extension race in a room (none in a classic game or a CP4 room), and whether this machine decides it.
    mode: Option<&'static str>,
    decides: bool,
    /// Whether this machine is the host now, for the CP4 room's departed trucks (`isHost()`).
    host_now: Arc<AtomicBool>,
}

impl RaceNet {
    /// `createNetRace({ entrants, rateHz })`, its link's listeners, and the replies of every step from now.
    /// `mode`: the extension the race plays, its state carried as race-loader.js's wire.
    pub fn new(net: Rc<RefCell<Net>>, params: NetRaceParams, entrants: Vec<NetEntrant>, sim: &SimHandle, mode: Option<&'static str>) -> RaceNet {
        let clock = Instant::now();
        // An online weekend's pace truck (vehicle 0) is this machine's alone: never sent.
        let list: Vec<RaceEntrant> = entrants.iter().map(|e| RaceEntrant { vehicle: e.vehicle, owned: e.owned && e.vehicle > 0 }).collect();
        let mode = mode.filter(|_| params.rooms && params.policy != "cp4");
        let wire: Option<Box<dyn ModeWire>> = mode.map(|m| Box::new(ExtensionWire(m)) as Box<dyn ModeWire>);
        let mut race = NetRace::new(&list, params.rate_hz, wire, Box::new(move || clock.elapsed().as_secs_f64() * 1000.0));
        if params.pass {
            race = race.a_pass();
        }
        // A CP4 room: a departed player's truck is the host's to drive, and a new host takes them over (race.js
        // `departed: cp4Room ? "host" : null`, `isHost: () => net.link.isHost()`). The flag follows the session each frame.
        let host_now = Arc::new(AtomicBool::new(params.host));
        if params.policy == "cp4" {
            let h = host_now.clone();
            race = race.departed_to_host(Box::new(move || h.load(Ordering::Relaxed)));
        }
        let decides = params.host;
        let (tx, replies) = crossbeam_channel::unbounded();
        sim.send(SimCommand::NetReplies(tx));
        // Another machine's damage is its owner's: its contacts here only make sparks.
        sim.send(SimCommand::CrashDamage(crate::truck_damage::CrashCommand::Remote(entrants.iter().map(|e| !e.owned).collect())));
        let n = entrants.len();
        net.borrow_mut().stats.races += 1;
        let mut me = RaceNet { net, params, entrants, race, replies, host_ended: false, cancelled: false, sent_penalty: vec![None; n], results_asked: false, reported: None, results_cancelled: false, clock, mode, decides, host_now };
        // The penalties heard before the race (`net.penalties.known()`).
        let known: Vec<(i32, u32)> = me.net.borrow().game.as_ref().map(|g| g.session.penalties().into_iter().collect()).unwrap_or_default();
        for (truck, total) in known {
            me.penalty(truck, total, sim);
        }
        me
    }

    fn now(&self) -> f64 {
        self.clock.elapsed().as_secs_f64() * 1000.0
    }

    /// A penalty total for a vehicle another machine owns (`take`): set, never added.
    fn penalty(&mut self, truck: i32, total_ms: u32, sim: &SimHandle) {
        if let Some(i) = self.entrants.iter().position(|e| e.vehicle as i32 == truck) {
            if !self.entrants[i].owned {
                sim.send(SimCommand::Command(Command::Penalty { truck: i, total_ms: f64::from(total_ms) }));
            }
        }
    }

    /// One frame: the link's news in, the steps' replies out (`netRace.receive`, `netTick`). `finishing` once the race
    /// is ending (nothing more is sent then).
    pub fn frame(&mut self, sim: &SimHandle, finishing: bool) -> NetFrame {
        let mut out = NetFrame::default();
        let now_wall = crate::net::now_ms();
        let (news, penalties) = {
            let mut n = self.net.borrow_mut();
            match n.game.as_mut() {
                Some(g) => (std::mem::take(&mut g.race_news), std::mem::take(&mut g.penalties)),
                None => (Vec::new(), Vec::new()),
            }
        };
        for (truck, total) in penalties {
            self.penalty(truck, total, sim);
        }
        let host = self.net.borrow().game.as_ref().is_some_and(|g| g.session.is_host());
        self.host_now.store(host, Ordering::Relaxed);
        for n in news {
            match n {
                RaceNews::Event(e) => {
                    let mut n = self.net.borrow_mut();
                    match &e {
                        NetEvent::State(s) => {
                            *n.stats.states_heard.entry(s.vehicle).or_default() += 1;
                            n.stats.last_heard.insert(s.vehicle, s.pos);
                        }
                        other => {
                            let k = other.kind().to_string();
                            if !n.stats.events_heard.contains(&k) {
                                n.stats.events_heard.push(k);
                            }
                        }
                    }
                    drop(n);
                    self.race.receive(&e);
                }
                RaceNews::HostEnded { code } => {
                    self.host_ended = true;
                    if self.params.policy == "cp4" && code == mtmnet::packets::EXIT_CANCELLED {
                        self.cancelled = true;
                    }
                }
                // A CP4 room: this machine now drives every departed truck (race.js `link.on("becameHost")`).
                RaceNews::BecameHost => self.race.became_host(),
                RaceNews::Waiting { left } => out.waiting = Some(left),
                RaceNews::Synced => {}
                RaceNews::Results { by_vehicle, cancelled } => {
                    self.reported = Some(by_vehicle);
                    self.results_cancelled = cancelled;
                }
            }
        }
        // The room's owner left during an extension race and this machine owns the room now: it decides from here on.
        if self.mode.is_some() && !self.decides && self.net.borrow().game.as_ref().is_some_and(|g| g.session.is_host()) {
            self.decides = true;
            self.race.authority(true);
        }
        for c in self.race.commands() {
            match c {
                NetCommand::Sim(c) => sim.send(SimCommand::Command(c)),
                // The owner's mode state, and this machine deciding (session `mode`, `modeAuthority`).
                NetCommand::Mode(v) => {
                    let mut n = self.net.borrow_mut();
                    n.stats.mode_states += 1;
                    n.stats.last_mode = Some(v.clone());
                    drop(n);
                    sim.send(SimCommand::Command(omc_sim::session::Command::Mode(v)));
                }
                NetCommand::ModeAuthority(on) => sim.send(SimCommand::Command(omc_sim::session::Command::ModeAuthority(on))),
                // A mode judged where each truck is driven (Combat, Deathmatch): another machine's trucks (`modeOwn`).
                NetCommand::ModeOwn { state, from } => {
                    let mut n = self.net.borrow_mut();
                    n.stats.own_states += 1;
                    n.stats.last_own = Some(state.clone());
                    drop(n);
                    sim.send(SimCommand::Command(omc_sim::session::Command::ModeOwn { state, from: from as i64 }));
                }
                // Wheels damage: another machine's trucks' wheels (loose-wheels-session.js `applyNetOwn`).
                NetCommand::WheelsOwn(list) => {
                    let list = Value::Array(list.iter().map(omc_net::net_race::Wheels::to_session).collect());
                    sim.send(SimCommand::Command(omc_sim::session::Command::WheelsOwn(list)));
                }
            }
        }
        let replies: Vec<NetReply> = self.replies.try_iter().collect();
        for r in replies {
            if self.host_ended && !finishing {
                out.finish = true;
            }
            if finishing {
                continue;
            }
            let now = self.now();
            let sent = self.race.collect(&r.reply, now, |i| r.codes.get(i).copied().unwrap_or(0));
            let mut n = self.net.borrow_mut();
            n.stats.states_sent += sent.iter().filter(|e| matches!(e, NetEvent::State(_))).count() as u32;
            if let Some(g) = n.game.as_mut() {
                for e in &sent {
                    g.session.race_outgoing(e, now_wall);
                }
            }
        }
        if self.host_ended && !finishing {
            out.finish = true;
        }
        out.cancel = self.cancelled && !finishing;
        out.effects = self.race.effects();
        out
    }

    /// Send our truck's horn, YeeHaw or headlights to the others at once (`netSend`).
    pub fn send_local(&mut self, e: LocalEvent, finishing: bool) {
        if finishing {
            return;
        }
        let ev = self.race.local(e);
        self.outgoing(&ev);
    }

    fn outgoing(&mut self, e: &NetEvent) {
        let mut n = self.net.borrow_mut();
        if let Some(g) = n.game.as_mut() {
            g.session.race_outgoing(e, crate::net::now_ms());
        }
    }

    /// A Parallel race's totals: each owner sends its own trucks' running totals when they change (`sendPenalties`).
    pub fn send_penalties(&mut self, totals: &[f64]) {
        if !self.params.penalties {
            return;
        }
        for (i, ms) in totals.iter().enumerate() {
            let ms = ms.max(0.0) as u32;
            let Some(e) = self.entrants.get(i) else { continue };
            if !e.owned || self.sent_penalty[i] == Some(ms) {
                continue;
            }
            self.sent_penalty[i] = Some(ms);
            let vehicle = e.vehicle;
            let mut n = self.net.borrow_mut();
            if let Some(g) = n.game.as_mut() {
                g.session.send_penalty(vehicle, ms);
            }
        }
    }

    /// The results barrier (`exchangeResults`): every machine's own times for its players (0x18).
    pub fn exchange_results(&mut self, view: &RaceView, summit: bool) {
        if self.results_asked {
            return;
        }
        self.results_asked = true;
        let Some(me) = view.trucks.first() else { return };
        let best = if summit { me.score } else if me.best.is_finite() { me.best } else { 0.0 };
        let mine = GameResult { laps: f64::from(me.laps), total: me.race_time, best, laps_led: f64::from(me.led) };
        let mut n = self.net.borrow_mut();
        match n.game.as_mut() {
            Some(g) => g.session.race_exchange_results(mine, crate::net::now_ms()),
            // No game any more: no one to wait for.
            None => {
                drop(n);
                self.reported = Some(BTreeMap::new());
            }
        }
    }

    /// The others' own times put into the results (race.js after `exchangeResults`): a remote human's laps, time and
    /// best (or score) from its machine; a Summit Rumble ranked again by the owners' scores.
    pub fn apply_results(&self, view: &mut RaceView, summit: bool) {
        let Some(reported) = &self.reported else { return };
        for (i, t) in view.trucks.iter_mut().enumerate() {
            let Some(e) = self.entrants.get(i).filter(|e| !e.owned) else { continue };
            let Some(r) = reported.get(&e.vehicle) else { continue };
            t.race_time = r.total;
            t.laps = r.laps.max(0.0) as u32;
            t.led = r.laps_led.max(0.0) as u32;
            t.finished = r.laps > 0.0 || summit;
            if summit {
                t.score = r.best;
            } else {
                t.best = r.best;
            }
        }
        if summit {
            rank_summit_by_score(view);
        }
    }

    /// The race is over here (`net.link.finish()`), back to the lobby.
    pub fn finish(&mut self) {
        let mut n = self.net.borrow_mut();
        if let Some(g) = n.game.as_mut() {
            g.session.race_finish();
        }
    }

    /// Leaving mid-race (`leave`: `net.link.leave(); net.link.finish()`): our truck goes to the autopilot everywhere.
    pub fn leave(&mut self) {
        let mut n = self.net.borrow_mut();
        if let Some(g) = n.game.as_mut() {
            g.session.race_leave();
            g.session.race_finish();
        }
    }

    /// The race's humans on other machines, by local index (race.js `remoteHumans`, for the race's end).
    pub fn remote_humans(&self) -> Vec<usize> {
        self.entrants.iter().enumerate().filter(|(_, e)| !e.owned && !e.computer).map(|(i, _)| i).collect()
    }

    /// More than one human raced: no instant replay of it (MONSTER_EXE_ANALYSIS.md 14.4).
    pub fn humans(&self) -> usize {
        self.entrants.iter().filter(|e| !e.computer).count()
    }
}

/// A Rumble's places by the owners' scores (game/race-setup.js `rankSummitByScore`): the higher score first, then the
/// place it had, then the order. Each truck's `(score, place)` in, its new place out.
pub fn summit_places(trucks: &[(f64, u32)]) -> Vec<u32> {
    let mut order: Vec<(usize, f64, u32)> = trucks.iter().enumerate().map(|(i, &(score, place))| (i, score.round(), if place > 0 { place } else { i as u32 + 1 })).collect();
    order.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.2.cmp(&b.2)).then(a.0.cmp(&b.0)));
    let mut places = vec![0; trucks.len()];
    for (k, (i, _, _)) in order.into_iter().enumerate() {
        places[i] = k as u32 + 1;
    }
    places
}

fn rank_summit_by_score(view: &mut RaceView) {
    let places = summit_places(&view.trucks.iter().map(|t| (t.score, t.place)).collect::<Vec<_>>());
    for (t, p) in view.trucks.iter_mut().zip(places) {
        t.place = p;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/net-extension.test.mjs "net-race: every machine sends its own trucks' Combat state as its vehicle, at once on
    // a change; another takes it"
    #[test]
    fn every_machine_sends_its_own_trucks_combat_state() {
        use omc_net::net_race::TickReply;
        let truck = |l: [bool; 4]| serde_json::json!({ "g": 1, "e": 1, "b": 1, "w": [1, 1, 1, 1], "l": l, "cr": 500, "d": 0, "wk": 0, "rp": 0, "wr": false, "q": false, "by": -1 });
        let own = |l: [bool; 4]| {
            let mark = format!("{}000,-", l.iter().map(|&x| if x { '1' } else { '0' }).collect::<String>());
            serde_json::json!({ "mark": mark + "00", "trucks": [truck(l), null], "owed": [{ "hp": 0, "wrecks": 0 }, { "hp": 0, "wrecks": 0 }] })
        };
        let entrants = |v: [u32; 2]| v.iter().enumerate().map(|(i, &vehicle)| RaceEntrant { vehicle, owned: i == 0 }).collect::<Vec<_>>();
        let mut sender = NetRace::new(&entrants([2, 1]), 20.0, Some(Box::new(ExtensionWire("combat"))), Box::new(|| 0.0));
        let mut sent = |state: Value, now: f64| {
            sender.collect(&TickReply { mode_own: Some(state), ..TickReply::default() }, now, |_| 0).into_iter().filter(|e| e.kind() == "modeTruck").collect::<Vec<_>>()
        };
        let first = sent(own([false; 4]), 0.0);
        assert_eq!(first.len(), 1);
        let NetEvent::ModeTruck { vehicle, .. } = &first[0] else { panic!() };
        assert_eq!(*vehicle, 2, "as this player's vehicle");
        assert!(sent(own([false; 4]), 50.0).is_empty());
        assert_eq!(sent(own([false, true, false, false]), 60.0).len(), 1, "a lost wheel goes at once");
        let mut receiver = NetRace::new(&entrants([1, 2]), 20.0, Some(Box::new(ExtensionWire("combat"))), Box::new(|| 0.0));
        let again = NetEvent::from_room(&first[0].to_room()).expect("the room's event");
        assert!(receiver.receive(&again));
        let cmds = receiver.commands();
        let Some(NetCommand::ModeOwn { state, from }) = cmds.first() else { panic!("{cmds:?}") };
        assert_eq!(*from, 1);
        assert_eq!(state["trucks"][1]["g"], serde_json::json!(1.0));
        assert_eq!(state["trucks"][0], Value::Null);
    }

    #[test]
    fn a_rumble_is_ranked_by_the_owners_scores() {
        assert_eq!(summit_places(&[(10.0, 1), (30.0, 2), (30.0, 3)]), vec![3, 1, 2]);
        assert_eq!(summit_places(&[(5.4, 2), (5.0, 1)]), vec![2, 1], "scores round first, then the place they had");
    }
}
