//! Either kind of network game as one: the classic session ([`LegacySession`], MTM2's own protocol over DirectPlay, CP3's
//! direct connect or a relay room) and the room session ([`RoomSession`]). OpenMTM2's screens and race serve both
//! through one duck-typed object (`net.session`, `net.session.raceLink()`, docs/MULTIPLAYER.md "The pieces": the room
//! session "offering what legacy-session.js offers, so the screens serve both"); in Rust their types differ (the
//! classic link's `RaceEvent` / `RaceOut` and `mtmnet::packets::TruckState`, the room link's [`NetEvent`] and
//! [`net_race::TruckState`]), so this adapter gives the app (`openmetalcrush::net`, the port of `src/app/net.js`) the
//! one face: [`NetGame::update`] turns either session's events into [`GameEvent`]s, the race's in [`NetEvent`]s as
//! net-race.js takes them, and the race link's calls take [`NetEvent`]s back.
//!
//! Nothing here is new behaviour: each call is the session's own, its arguments converted.

use crate::legacy_session::{self, LegacyEvent, LegacySession, RaceEvent, RaceOut};
use crate::net_race::{self, NetEvent};
use crate::room_session::{self, RaceLinkEvent, RoomSession, SessionEvent};
use omc_sim::cp4_sync::OldPose;
use serde_json::Value;
use std::collections::BTreeMap;

/// The session of a network game (`net.session`).
pub enum NetGame {
    /// An online room (`createRoomSession`).
    Rooms(Box<RoomSession>),
    /// A classic game, or a CP4 relay room (`createLegacySession`).
    Classic(Box<LegacySession>),
}

/// A player as the screens show it (`state().players[i]`), from either session.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GamePlayer {
    pub dpid: u32,
    pub name: String,
    pub truck: String,
    pub skill: i32,
    pub location: i32,
    pub ready: bool,
    pub version: u16,
    pub latency: Option<f64>,
    pub local: bool,
    pub computer: bool,
    pub is_host: bool,
    pub missing_track: bool,
    pub other_version: bool,
    /// The lane picked for the next pass of a drag weekend, -1 none (rooms).
    pub lane: i32,
    /// Playing the original game through the server's gateway (rooms).
    pub classic_client: bool,
}

/// An online room's own (`state().room`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GameRoom {
    pub code: String,
    pub name: String,
    pub locked: bool,
    pub classic: bool,
}

/// What the host set and the screens read (`state().game`), from either session.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GameSettings {
    /// The track's SIT and name.
    pub track: Option<(String, String)>,
    pub laps: i32,
    /// -1 is Random.
    pub weather: i32,
    /// The room's extension mode, "" for the track's race (rooms only).
    pub mode: String,
    pub computers: i32,
    /// The room's Wheels damage rule.
    pub wheels: bool,
    pub wheels_repair_s: i64,
    /// The owner's game rules (game/host-rules.js); rooms only.
    pub rules: Option<Value>,
    /// The host's CP4 Original Physics (packet 0x2a); classic only.
    pub original_physics: bool,
    /// The host's checksum of the archive that holds its track, once it has said it (`hostTrackCrc`).
    pub host_track_crc: Option<u32>,
}

/// `state()` of either session.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GameState {
    /// "rooms" or "classic" (the room session's `kind`; the classic session has none).
    pub rooms: bool,
    pub self_id: u32,
    pub is_host: bool,
    pub game: GameSettings,
    pub room: Option<GameRoom>,
    pub players: Vec<GamePlayer>,
    /// The room's drag weekend, whether the server knows them, and the vehicles done with the round being run.
    pub weekend: Option<Value>,
    pub can_weekend: bool,
    pub round: Option<Vec<u32>>,
    pub racing: bool,
    pub can_start: bool,
}

/// A chat line heard or sent (`"chat"`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GameChat {
    pub from: u32,
    pub name: String,
    pub text: String,
    pub private: bool,
    pub team: bool,
    pub priority: bool,
    pub quick: bool,
    pub own: bool,
}

/// One truck of a starting race (`start`'s `entrants`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GameEntrant {
    pub dpid: u32,
    pub vehicle: u32,
    pub name: String,
    pub truck: String,
    pub computer: bool,
    pub local: bool,
}

/// `"start"`: the race the host started.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GameStart {
    pub sit: String,
    pub track_name: Option<String>,
    pub laps: i32,
    pub weather: i32,
    pub mode: String,
    pub entrants: Vec<GameEntrant>,
    pub host: bool,
    /// A drag weekend's round: the weekend it is run from.
    pub weekend: Option<Value>,
}

/// One machine's results (`exchangeResults`' answer by vehicle number).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GameResult {
    pub laps: f64,
    pub total: f64,
    pub best: f64,
    pub laps_led: f64,
}

/// What the race link says (its `"event"`, `"waiting"`, `"hostEnded"`, and what `sync()` and `exchangeResults()` resolve
/// to).
#[derive(Clone, Debug, PartialEq)]
pub enum RaceNews {
    Event(NetEvent),
    /// Who a barrier still waits for.
    Waiting { left: Vec<String> },
    /// `sync()` resolved.
    Synced,
    /// The host ended the race (0x0e), with its code ([`mtmnet::packets::EXIT_CANCELLED`] for a CP4 host's End Race).
    HostEnded { code: u32 },
    /// This machine became the host mid-race (the legacy link's `"becameHost"`).
    BecameHost,
    /// `exchangeResults()` resolved: the results by vehicle number, empty when none came, and in a CP4 session whether
    /// the host cancelled the game while it ran (CP4 beta 0.54 hotfix 4: no results; the map's `cancelled`).
    Results { by_vehicle: BTreeMap<u32, GameResult>, cancelled: bool },
}

/// What [`NetGame::update`] reports, oldest first.
#[derive(Clone, Debug, PartialEq)]
pub enum GameEvent {
    /// `"change"`: read [`NetGame::state`].
    Change,
    Chat(GameChat),
    /// `"notice" { code, text, name }`.
    Notice { code: &'static str, text: String, name: Option<String> },
    Start(GameStart),
    /// `"left" { reason }`: the session is over.
    Left { reason: String },
    /// `"penalty"`: a Parallel race's running total for a vehicle (0x2b).
    Penalty { truck: i32, total_ms: u32 },
    Race(RaceNews),
    /// `"roundOver"`: a drag weekend's round is over for everybody.
    RoundOver { id: u32, passes: Vec<room_session::Pass> },
}

impl NetGame {
    /// Each frame: every event since the last call (`update()` and the sessions' listeners). `now` in ms on the room
    /// client's clock; the classic session keeps its own.
    pub fn update(&mut self, now: f64) -> Vec<GameEvent> {
        match self {
            NetGame::Rooms(s) => s.update(now).into_iter().filter_map(room_event).collect(),
            NetGame::Classic(s) => s.update().into_iter().filter_map(classic_event).collect(),
        }
    }

    /// The archives changed: a guest who lacked the track says when it is here now (`recheckTrack`).
    pub fn recheck_track(&mut self) {
        match self {
            NetGame::Rooms(s) => s.recheck_track(),
            NetGame::Classic(s) => s.recheck_track(),
        }
    }

    pub fn is_host(&self) -> bool {
        match self {
            NetGame::Rooms(s) => s.is_host(),
            NetGame::Classic(s) => s.is_host(),
        }
    }

    /// `state()`.
    pub fn state(&self) -> GameState {
        match self {
            NetGame::Rooms(s) => {
                let st = s.state();
                GameState {
                    rooms: true,
                    self_id: st.self_id,
                    is_host: st.is_host,
                    game: GameSettings {
                        track: st.game.track.map(|t| (t.sit, t.name)),
                        laps: st.game.laps,
                        weather: st.game.weather,
                        mode: st.game.mode,
                        computers: st.game.computers,
                        wheels: st.game.wheels,
                        wheels_repair_s: st.game.wheels_repair_s,
                        rules: st.game.rules,
                        original_physics: false,
                        host_track_crc: st.game.crc.and_then(|c| u32::try_from(c).ok()),
                    },
                    room: Some(GameRoom { code: st.room.code, name: st.room.name, locked: st.room.locked, classic: st.room.classic }),
                    players: st
                        .players
                        .into_iter()
                        .map(|p| GamePlayer {
                            dpid: p.dpid,
                            name: p.name,
                            truck: p.truck.unwrap_or_default(),
                            skill: p.skill.unwrap_or(1),
                            location: p.location.unwrap_or(0),
                            ready: p.ready,
                            version: p.version,
                            latency: p.latency,
                            local: p.local,
                            computer: p.computer,
                            is_host: p.is_host,
                            missing_track: p.missing_track,
                            other_version: p.other_version,
                            lane: p.lane,
                            classic_client: p.classic_client,
                        })
                        .collect(),
                    weekend: st.weekend,
                    can_weekend: st.can_weekend,
                    round: st.round,
                    racing: st.racing,
                    can_start: st.can_start,
                }
            }
            NetGame::Classic(s) => {
                let st = s.state();
                GameState {
                    rooms: false,
                    self_id: st.self_id,
                    is_host: st.is_host,
                    game: GameSettings {
                        track: st.game.track.map(|t| (t.sit, t.name)),
                        laps: i32::from(st.game.laps),
                        weather: st.game.weather,
                        mode: String::new(),
                        computers: 0,
                        wheels: false,
                        wheels_repair_s: 8,
                        rules: None,
                        original_physics: st.game.original_physics,
                        host_track_crc: st.players.iter().find(|p| p.is_host && !p.local).and_then(|p| p.track_crc).filter(|c| *c != u32::MAX),
                    },
                    room: None,
                    players: st
                        .players
                        .into_iter()
                        .map(|p| GamePlayer {
                            dpid: p.dpid,
                            name: p.name,
                            truck: p.truck,
                            skill: p.skill as i32,
                            location: p.location as i32,
                            ready: p.ready,
                            version: p.version,
                            latency: p.latency,
                            local: p.local,
                            computer: p.computer,
                            is_host: p.is_host,
                            missing_track: p.missing_track,
                            // The classic session marks no other version of the track (its 0x25 checksum is shown by the
                            // host's check alone).
                            other_version: false,
                            lane: -1,
                            classic_client: false,
                        })
                        .collect(),
                    weekend: None,
                    can_weekend: false,
                    round: None,
                    racing: st.racing,
                    can_start: st.can_start,
                }
            }
        }
    }

    pub fn set_location(&mut self, location: i32) {
        match self {
            NetGame::Rooms(s) => s.set_location(location),
            NetGame::Classic(s) => s.set_location(location.max(0) as u32),
        }
    }
    pub fn set_ready(&mut self, ready: bool) {
        self.set_ready_in(ready, -1);
    }
    /// `setReady(ready, lane)`: with the lane picked for the next pass of a drag weekend (rooms).
    pub fn set_ready_in(&mut self, ready: bool, lane: i32) {
        match self {
            NetGame::Rooms(s) => s.set_ready(ready, lane),
            NetGame::Classic(s) => s.set_ready(ready),
        }
    }
    pub fn set_truck(&mut self, truck: &str) {
        match self {
            NetGame::Rooms(s) => s.set_truck(truck),
            NetGame::Classic(s) => s.set_truck(truck),
        }
    }
    pub fn chat(&mut self, text: &str, to: Option<u32>) {
        match self {
            NetGame::Rooms(s) => s.chat(text, to),
            NetGame::Classic(s) => s.chat(text, to),
        }
    }
    pub fn priority_chat(&mut self, text: &str, to: Option<u32>) {
        match self {
            // Room protocol v1 carries plain text and recipients only.
            NetGame::Rooms(s) => s.chat(text, to),
            NetGame::Classic(s) => s.chat_priority(text, to, true),
        }
    }
    pub fn quick(&mut self, text: &str) {
        match self {
            NetGame::Rooms(s) => s.quick(text),
            NetGame::Classic(s) => s.quick(text),
        }
    }
    /// `teamChat(text, teammates)`: rooms only (`canTeamChat()`).
    pub fn team_chat(&mut self, text: &str, teammates: &[u32]) {
        if let NetGame::Rooms(s) = self {
            s.team_chat(text, teammates);
        }
    }
    pub fn can_team_chat(&self) -> bool {
        match self {
            NetGame::Rooms(s) => s.can_team_chat(),
            NetGame::Classic(s) => s.can_team_chat(),
        }
    }
    /// `kick(dpid)` (the host).
    pub fn kick(&mut self, dpid: u32) -> Result<(), String> {
        match self {
            NetGame::Rooms(s) => s.kick(dpid).map_err(|e| e.to_string()),
            NetGame::Classic(s) => s.kick(dpid),
        }
    }
    /// `setTrack({ sit, name })` (the host).
    pub fn set_track(&mut self, sit: &str, name: &str) -> Result<(), String> {
        match self {
            NetGame::Rooms(s) => s.set_track(room_session::TrackChoice { sit: sit.into(), name: Some(name.into()) }).map_err(|e| e.to_string()),
            NetGame::Classic(s) => s.set_track(sit, name),
        }
    }
    pub fn set_laps(&mut self, laps: i32) -> Result<(), String> {
        match self {
            NetGame::Rooms(s) => s.set_laps(laps).map_err(|e| e.to_string()),
            NetGame::Classic(s) => s.set_laps(laps.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16),
        }
    }
    pub fn set_weather(&mut self, weather: i32) -> Result<(), String> {
        match self {
            NetGame::Rooms(s) => s.set_weather(weather).map_err(|e| e.to_string()),
            NetGame::Classic(s) => s.set_weather(weather),
        }
    }
    /// `setMode(mode)`: rooms only.
    pub fn set_mode(&mut self, mode: &str) -> Result<(), String> {
        match self {
            NetGame::Rooms(s) => s.set_mode(mode).map_err(|e| e.to_string()),
            NetGame::Classic(_) => Ok(()),
        }
    }
    /// `setComputers(n)`: rooms only.
    pub fn set_computers(&mut self, n: i32) -> Result<(), String> {
        match self {
            NetGame::Rooms(s) => s.set_computers(n).map_err(|e| e.to_string()),
            NetGame::Classic(_) => Ok(()),
        }
    }
    /// `setWeekend(weekend)`: rooms only.
    pub fn set_weekend(&mut self, weekend: Option<Value>) -> Result<(), String> {
        match self {
            NetGame::Rooms(s) => s.set_weekend(weekend).map_err(|e| e.to_string()),
            NetGame::Classic(_) => Ok(()),
        }
    }
    /// `startRound(weekend, ...)`: rooms only.
    pub fn start_round(&mut self, weekend: Value, racers: &[u32], computers: &[room_session::RoundComputer], weather: i32, rules: Option<Value>) -> Result<(), String> {
        match self {
            NetGame::Rooms(s) => s.start_round(weekend, racers, computers, weather, rules).map_err(|e| e.to_string()),
            NetGame::Classic(_) => Ok(()),
        }
    }
    /// `link.passes(list)`: a drag weekend's pass is over here (rooms).
    pub fn race_passes(&mut self, list: &[room_session::Pass]) {
        if let NetGame::Rooms(s) = self {
            if let Some(mut l) = s.race_link() {
                l.passes(list);
            }
        }
    }
    /// `setOriginalPhysics?.(on)`: a session that speaks CP4's layouts (the classic one).
    pub fn set_original_physics(&mut self, on: bool) {
        if let NetGame::Classic(s) = self {
            let _ = s.set_original_physics(on);
        }
    }
    /// `sendPenalty`: the classic session only.
    pub fn send_penalty(&mut self, vehicle: u32, total_ms: u32) {
        if let NetGame::Classic(s) = self {
            s.send_penalty(vehicle as i32, total_ms);
        }
    }
    /// Whether this session carries Parallel penalties (`net.session.sendPenalty` exists).
    pub fn has_penalties(&self) -> bool {
        matches!(self, NetGame::Classic(_))
    }
    /// `penalties()`: every total heard, by vehicle number.
    pub fn penalties(&self) -> BTreeMap<i32, u32> {
        match self {
            NetGame::Classic(s) => s.penalties(),
            NetGame::Rooms(_) => BTreeMap::new(),
        }
    }
    /// `start({ resolveWeather, computers, wheels, rules })` (the host). The classic session takes no computers, Wheels
    /// rule or game rules.
    pub fn start(&mut self, resolve_weather: impl FnOnce() -> i32, computers: &[room_session::Computer], wheels: Option<room_session::WheelsRule>, rules: Option<Value>) -> Result<(), String> {
        match self {
            NetGame::Rooms(s) => s.start(resolve_weather, computers, wheels, rules).map_err(|e| e.to_string()),
            NetGame::Classic(s) => s.start(None, resolve_weather),
        }
    }
    /// `leave()`.
    pub fn leave(&mut self) {
        match self {
            NetGame::Rooms(s) => s.leave(),
            NetGame::Classic(s) => s.leave(),
        }
    }
    /// Whether a race runs (`!!raceLink()`).
    pub fn racing(&self) -> bool {
        match self {
            NetGame::Rooms(s) => s.racing(),
            NetGame::Classic(s) => s.state().racing,
        }
    }

    // ---- The race link (`raceLink()`) ----

    /// `link.sync()`: the loading barrier; ends with [`RaceNews::Synced`].
    pub fn race_sync(&mut self, now: f64) {
        match self {
            NetGame::Rooms(s) => {
                if let Some(mut l) = s.race_link() {
                    l.sync(now);
                }
            }
            NetGame::Classic(s) => {
                if let Some(mut l) = s.race_link() {
                    l.sync();
                }
            }
        }
    }
    /// `link.sendPositions(positions)`: by vehicle number, index 0 unused (the classic packet holds 9).
    pub fn race_send_positions(&mut self, positions: &[Option<[f64; 3]>]) {
        match self {
            NetGame::Rooms(s) => {
                if let Some(mut l) = s.race_link() {
                    l.send_positions(positions);
                }
            }
            NetGame::Classic(s) => {
                if let Some(mut l) = s.race_link() {
                    let mut p = [[0.0; 3]; 9];
                    for (i, v) in positions.iter().enumerate().take(9) {
                        p[i] = v.unwrap_or([0.0; 3]);
                    }
                    l.send_positions(p);
                }
            }
        }
    }
    /// `link.outgoing(e)`: one of this machine's race events. The classic game's packets carry no extension state,
    /// Wheels damage or start positions (those go by `race_send_positions`).
    pub fn race_outgoing(&mut self, e: &NetEvent, now: f64) {
        match self {
            NetGame::Rooms(s) => {
                if let Some(mut l) = s.race_link() {
                    l.outgoing(e, now);
                }
            }
            NetGame::Classic(s) => {
                if let (Some(mut l), Some(out)) = (s.race_link(), race_out(e)) {
                    l.outgoing(out);
                }
            }
        }
    }
    /// `link.exchangeResults({ lapsLed, laps, total, best })`: ends with [`RaceNews::Results`].
    pub fn race_exchange_results(&mut self, mine: GameResult, now: f64) {
        match self {
            NetGame::Rooms(s) => {
                if let Some(mut l) = s.race_link() {
                    l.exchange_results(room_session::OwnResult { laps: mine.laps as i64, total: mine.total, best: mine.best, laps_led: mine.laps_led as i64 }, now);
                }
            }
            NetGame::Classic(s) => {
                if let Some(mut l) = s.race_link() {
                    l.exchange_results(legacy_session::MyResult { laps_led: mine.laps_led.max(0.0) as u32, laps: mine.laps.max(0.0) as u32, total: mine.total as f32, best: mine.best as f32 });
                }
            }
        }
    }
    /// `link.leave()`: leave the race early; our truck goes to the autopilot everywhere.
    pub fn race_leave(&mut self) {
        match self {
            NetGame::Rooms(s) => {
                if let Some(mut l) = s.race_link() {
                    l.leave();
                }
            }
            NetGame::Classic(s) => {
                if let Some(mut l) = s.race_link() {
                    l.leave();
                }
            }
        }
    }
    /// `link.finish()`: the race is over for this machine, back to the lobby.
    pub fn race_finish(&mut self) {
        match self {
            NetGame::Rooms(s) => {
                if let Some(l) = s.race_link() {
                    l.finish();
                }
            }
            NetGame::Classic(s) => {
                if let Some(l) = s.race_link() {
                    l.finish(0);
                }
            }
        }
    }
}

fn room_event(e: SessionEvent) -> Option<GameEvent> {
    Some(match e {
        SessionEvent::Change(_) => GameEvent::Change,
        SessionEvent::Chat(c) => GameEvent::Chat(GameChat { from: c.from, name: c.name, priority: false, text: c.text, private: c.private, team: c.team, quick: false, own: c.own }),
        SessionEvent::Notice(n) => GameEvent::Notice { code: n.code, text: n.text, name: n.name },
        SessionEvent::Start(s) => GameEvent::Start(GameStart {
            sit: s.sit,
            track_name: s.track.map(|t| t.name),
            laps: s.laps,
            weather: s.weather,
            mode: s.mode,
            entrants: s.entrants.into_iter().map(|e| GameEntrant { dpid: e.dpid, vehicle: e.vehicle, name: e.name, truck: e.truck, computer: e.computer, local: e.local }).collect(),
            host: s.host,
            weekend: s.weekend,
        }),
        SessionEvent::RoundOver { id, passes } => GameEvent::RoundOver { id, passes },
        SessionEvent::Left { reason } => GameEvent::Left { reason },
        SessionEvent::Race(r) => GameEvent::Race(match r {
            RaceLinkEvent::Waiting { left } => RaceNews::Waiting { left },
            RaceLinkEvent::Event(e) => RaceNews::Event(e),
            RaceLinkEvent::Synced { .. } => RaceNews::Synced,
            RaceLinkEvent::Results(m) => RaceNews::Results {
                by_vehicle: m.into_iter().map(|(v, r)| (v, GameResult { laps: r.laps, total: r.total, best: r.best, laps_led: r.laps_led })).collect(),
                cancelled: false,
            },
        }),
    })
}

fn classic_event(e: LegacyEvent) -> Option<GameEvent> {
    Some(match e {
        LegacyEvent::Change => GameEvent::Change,
        LegacyEvent::Chat(c) => GameEvent::Chat(GameChat { from: c.from, name: c.name, text: c.text, private: c.private, team: false, priority: c.priority, quick: c.quick, own: c.own }),
        LegacyEvent::Notice(n) => GameEvent::Notice { code: n.code, text: n.text, name: n.name },
        LegacyEvent::Start(s) => GameEvent::Start(GameStart {
            track_name: s.track.as_ref().map(|t| t.name.clone()),
            sit: s.sit,
            laps: i32::from(s.laps),
            weather: s.weather,
            mode: String::new(),
            entrants: s.entrants.into_iter().map(|e| GameEntrant { dpid: e.dpid, vehicle: e.vehicle, name: e.name, truck: e.truck, computer: e.computer, local: e.local }).collect(),
            host: s.host,
            weekend: None,
        }),
        // Sounds outside a race are not played by OpenMTM2's app either.
        LegacyEvent::Sound(_) => return None,
        LegacyEvent::Penalty { truck, total_ms } => GameEvent::Penalty { truck, total_ms },
        LegacyEvent::Left { reason } => GameEvent::Left { reason },
        LegacyEvent::Race(r) => GameEvent::Race(RaceNews::Event(net_event(r))),
        LegacyEvent::Waiting { left, .. } => GameEvent::Race(RaceNews::Waiting { left }),
        LegacyEvent::HostEnded { code } => GameEvent::Race(RaceNews::HostEnded { code }),
        LegacyEvent::BecameHost => GameEvent::Race(RaceNews::BecameHost),
        LegacyEvent::Synced(_) => GameEvent::Race(RaceNews::Synced),
        LegacyEvent::Results { by_vehicle, cancelled } => GameEvent::Race(RaceNews::Results {
            by_vehicle: by_vehicle
                .into_iter()
                .map(|(v, r)| (v, GameResult { laps: f64::from(r.laps), total: f64::from(r.total), best: f64::from(r.best), laps_led: f64::from(r.laps_led) }))
                .collect(),
            cancelled,
        }),
    })
}

/// A classic race event as net-race.js takes it (the legacy link emits the same `{ kind, ... }` objects).
pub fn net_event(e: RaceEvent) -> NetEvent {
    match e {
        RaceEvent::Positions(p) => NetEvent::Positions(p.iter().map(|v| Some(*v)).collect()),
        RaceEvent::Go => NetEvent::Go,
        RaceEvent::State { state, sender } => NetEvent::State(net_race::TruckState {
            vehicle: u32::from(state.vehicle),
            pos: state.pos,
            bvel: state.bvel,
            euler: state.euler,
            steer: state.steer,
            throttle: state.throttle,
            brake_rear: state.brake_rear,
            brake_front: None,
            gear: i32::from(state.gear),
            auto_shift: state.auto_shift,
            score: state.score,
            seq: None,
            time: None,
            tick: state.tick.map_or(0, i64::from),
            poses: state.poses.unwrap_or_default().into_iter().map(|p| OldPose { age: i64::from(p.age), pos: p.pos, euler: p.euler }).collect(),
            sender: Some(i64::from(sender)),
            at: None,
        }),
        RaceEvent::Progress { vehicle, segments, total } => NetEvent::Progress { vehicle, segments, total },
        RaceEvent::Collision { vehicle, target, linear, angular, rtt } => NetEvent::Collision { vehicle, target, linear, angular, rtt: Some(rtt) },
        RaceEvent::Split { vehicle, crossed, split } => NetEvent::Split { vehicle, next: None, crossed: Some(i64::from(crossed)), split },
        RaceEvent::Damage { vehicle, code } => NetEvent::Damage { vehicle, code, parts: None },
        RaceEvent::Lights { vehicle, lamps } => NetEvent::Lights { vehicle, lamps },
        RaceEvent::Gone { vehicle } => NetEvent::Gone { vehicle },
        RaceEvent::Horn { vehicle } => NetEvent::Horn { vehicle: vehicle.max(0) as u32 },
        RaceEvent::Yeehaw { vehicle } => NetEvent::Yeehaw { vehicle: vehicle.max(0) as u32 },
    }
}

/// One of net-race.js's events as the classic link's `outgoing(e)` takes it; `None` for what the game's packets do
/// not carry.
pub fn race_out(e: &NetEvent) -> Option<RaceOut> {
    let f3 = |v: [f64; 3]| v.map(|x| x as f32);
    Some(match e {
        NetEvent::State(s) => RaceOut::State(mtmnet::packets::TruckState {
            vehicle: s.vehicle as u8,
            pos: s.pos,
            bvel: s.bvel,
            euler: s.euler,
            steer: s.steer,
            throttle: s.throttle,
            brake_rear: s.brake_rear,
            // A byte on the wire, as the JavaScript's setUint8 writes it (reverse wraps).
            gear: s.gear as u8,
            auto_shift: s.auto_shift,
            score: s.score,
            tick: (s.tick > 0).then_some(s.tick as u32),
            poses: None,
        }),
        NetEvent::Split { vehicle, crossed, split, .. } => RaceOut::Split { vehicle: *vehicle, crossed: crossed.unwrap_or(0).max(0) as u32, split: *split as f32 },
        NetEvent::Damage { vehicle, code, .. } => RaceOut::Damage { vehicle: *vehicle, code: *code },
        NetEvent::Lights { vehicle, lamps } => RaceOut::Lights { vehicle: *vehicle, lamps: *lamps },
        NetEvent::Horn { vehicle } => RaceOut::Horn { vehicle: *vehicle as i32 },
        NetEvent::Yeehaw { vehicle } => RaceOut::Yeehaw { vehicle: *vehicle as i32 },
        NetEvent::Go => RaceOut::Go,
        NetEvent::Gone { .. } => RaceOut::Gone,
        NetEvent::Progress { vehicle, segments, total } => RaceOut::Progress { vehicle: *vehicle, segments: *segments, total: *total as f32 },
        NetEvent::Collision { vehicle, target, linear, angular, .. } => RaceOut::Collision { vehicle: *vehicle, target: *target, linear: f3(*linear), angular: f3(*angular) },
        NetEvent::Positions(_) | NetEvent::Mode { .. } | NetEvent::ModeTruck { .. } | NetEvent::Wheels(_) => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_chat_keeps_literal_prefixes() {
        let event = SessionEvent::Chat(crate::room_session::ChatEvent {
            from: 2, name: "Ben".into(), text: "[!] hello".into(), private: true, team: false, own: false,
        });
        let Some(GameEvent::Chat(line)) = room_event(event) else { panic!("expected chat") };
        assert_eq!(line.text, "[!] hello");
        assert!(line.private && !line.priority);
    }

    #[test]
    fn a_classic_state_reads_as_net_race_s_and_goes_back_as_the_game_s() {
        let st = mtmnet::packets::TruckState { vehicle: 3, pos: [1.0, 2.0, 3.0], gear: 4, auto_shift: true, tick: Some(77), ..Default::default() };
        let NetEvent::State(s) = net_event(RaceEvent::State { state: st.clone(), sender: 9 }) else { panic!("a state") };
        assert_eq!((s.vehicle, s.gear, s.tick, s.sender), (3, 4, 77, Some(9)));
        let Some(RaceOut::State(back)) = race_out(&NetEvent::State(s)) else { panic!("a state") };
        assert_eq!((back.vehicle, back.pos, back.gear, back.tick), (3, [1.0, 2.0, 3.0], 4, Some(77)));
        // Reverse is a byte on the wire.
        let rev = net_race::TruckState { gear: -1, ..Default::default() };
        let Some(RaceOut::State(r)) = race_out(&NetEvent::State(rev)) else { panic!("a state") };
        assert_eq!(r.gear, 255);
        assert!(race_out(&NetEvent::Mode { data: Value::Null }).is_none());
        assert_eq!(net_event(RaceEvent::Horn { vehicle: 2 }), NetEvent::Horn { vehicle: 2 });
    }
}
