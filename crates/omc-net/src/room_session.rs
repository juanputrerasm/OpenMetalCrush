//! An online room's session, ported from OpenMTM2 `src/net/room-session.js` (docs/MULTIPLAYER.md; the protocol is
//! OpenMTM2 Server's docs/PROTOCOL.md): the lobby and race over a room server. It offers what the classic session
//! offers, so the Multiplayer screen, the Races screen and the race share one code path; ids are the server's member
//! ids.
//!
//! `createRoomSession({ server, room, me, hasTrack, trackCrc, now })` is [`RoomSession::new`]. Where the JS emits
//! "change", "chat", "notice", "start" and "left" (and the race link "waiting" and "event"), [`RoomSession::update`]
//! returns [`SessionEvent`]s; where it awaits (the track's checksum, the loading barrier, the results), the answer
//! comes in a later update. Extra over the classic session: [`LobbyState::room`], [`RoomSession::set_computers`],
//! the computers in [`RoomSession::start`], and team lines ([`RoomSession::team_chat`], where the server says it
//! routes them: [`RoomSession::can_team_chat`]).

use crate::net_race::{NetEvent, TruckState};
use crate::room_transport::{
    Member, RaceResult, RaceStart, Room, RoomClient, ServerEvent, ServerMessage, Settings, Subscription, TrackRef, TrackSetting,
};
use mtmnet::packets::MTM2_NET_VERSION;
use mtmnet::room::StateFrame;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashSet};
use std::fmt;

/// The lobby measures its round trip every 5 s (`ROOM_PING_MS`).
pub const ROOM_PING_MS: f64 = 5000.0;
/// The Latency column changes when the round trip moves by more than this (`LATENCY_STEP_MS`).
pub const LATENCY_STEP_MS: i64 = 40;
/// The server's feature for drag weekends in its rooms (room-messages.js `WEEKEND_FEATURE`).
pub const WEEKEND_FEATURE: &str = "dragWeekend/1";
/// How long the race waits for the server's results before going on without them (`RESULTS_WAIT_MS`).
pub const RESULTS_WAIT_MS: f64 = 35000.0;

/// The classic game's locations (legacy-session.js `LOCATION`) this session sets.
pub mod location {
    pub const MULTIPLAYER: i32 = 5;
    pub const RESULTS: i32 = 7;
    pub const RACING: i32 = 9;
}

/// Computer drivers' ids in a race: they are not members, so they get ids no member has (`computerId`).
pub fn computer_id(vehicle: u32) -> u32 {
    0x7f00_0000 + vehicle
}

/// The track's checksum as the assets give it (`trackCrc`'s promise): known, still being worked out (asked again
/// next update), or failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CrcAnswer {
    Ready(i64),
    Pending,
    Failed,
}

/// Which tracks this install has (`hasTrack`) and their checksums (`trackCrc`: the classic game's CRC-32 over the POD
/// that holds the track, mtmnet `track_crc`).
pub trait TrackLibrary: Send {
    fn has_track(&self, sit: &str) -> bool;
    /// Asked again each update while it answers `Pending`, so a long checksum can be worked out on another thread.
    fn track_crc(&mut self, sit: &str) -> CrcAnswer;
}

/// The JS defaults: every track, checksum unknown (-1).
pub struct AnyTrack;

impl TrackLibrary for AnyTrack {
    fn has_track(&self, _: &str) -> bool {
        true
    }
    fn track_crc(&mut self, _: &str) -> CrcAnswer {
        CrcAnswer::Ready(-1)
    }
}

/// The player (`me`: `{ name, truck, skill }`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RoomMe {
    pub name: String,
    pub truck: Option<String>,
    pub skill: Option<i32>,
}

/// Only the room's owner may do that (`requireHost` throws).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotOwner;

impl fmt::Display for NotOwner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Only the room's owner can do that.")
    }
}

impl std::error::Error for NotOwner {}

/// A notice for the lobby's line (`"notice" { code, text, ...extra }`): `code` one of joined, left, host, noTrack,
/// theyLackTrack, trackVersion, shutdown, error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub code: &'static str,
    pub text: String,
    /// `left`'s `name`.
    pub name: Option<String>,
}

/// A chat line (`"chat"`): heard, or our own (`own`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChatEvent {
    pub from: u32,
    pub name: String,
    pub text: String,
    pub private: bool,
    pub team: bool,
    pub own: bool,
}

/// One truck of a starting race (`start`'s `entrants`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RaceEntrant {
    /// The member id, or [`computer_id`] for a computer truck.
    pub dpid: u32,
    pub vehicle: u32,
    pub name: String,
    pub truck: String,
    pub computer: bool,
    /// This player's truck.
    pub local: bool,
}

/// A weather as a server and the classic game know it: the game's own numbers, a pair's weather without its time.
pub(crate) fn sent_weather(weather: i32) -> i32 {
    if weather >= omc_rules::weather::FIRST_PAIR { omc_rules::weather::plain_weather(weather) } else { weather }
}

/// `"start" { sit, track, laps, weather, mode, entrants, host }`.
#[derive(Clone, Debug, PartialEq)]
pub struct StartEvent {
    pub sit: String,
    pub track: Option<TrackRef>,
    pub laps: i32,
    pub weather: i32,
    pub mode: String,
    pub entrants: Vec<RaceEntrant>,
    /// This player owns the room.
    pub host: bool,
    /// A drag weekend's round: the room's `settings.weekend` it is run from.
    pub weekend: Option<Value>,
}

/// What a vehicle made of its pass of a drag weekend (the race event `pass`): its elapsed time, its code from 95 up, its
/// lane, and the pace truck's time beside it in qualifying.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pass {
    pub vehicle: u32,
    pub et: Option<f64>,
    pub code: Option<u32>,
    pub lane: Option<u32>,
    pub pace: Option<f64>,
}

/// A computer truck of a round, driven by the machine of `owner` (`startRound`'s `computers`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RoundComputer {
    pub name: String,
    pub truck: String,
    pub owner: u32,
}

/// What the race link says (its "waiting" and "event", and the answers of `sync()` and `exchangeResults()`).
#[derive(Clone, Debug, PartialEq)]
pub enum RaceLinkEvent {
    /// "waiting" `{ left }`: those still loading (or, after our result, none).
    Waiting { left: Vec<String> },
    /// "event": another machine's race event or truck state.
    Event(NetEvent),
    /// `sync()` resolved: the start time came (`{ complete: true, missing: [] }`).
    Synced { complete: bool, missing: Vec<u32> },
    /// `exchangeResults()` resolved: the results by vehicle number, empty when the server's never came.
    Results(BTreeMap<u32, RaceResult>),
}

/// What [`RoomSession::update`] reports.
#[derive(Clone, Debug, PartialEq)]
pub enum SessionEvent {
    /// "change": the lobby as the screens show it now.
    Change(Box<LobbyState>),
    Chat(ChatEvent),
    Notice(Notice),
    Start(StartEvent),
    /// "left" `{ reason }`: left, removed, closed or lost. The session is over.
    Left { reason: String },
    Race(RaceLinkEvent),
    /// "roundOver" `{ id, passes }`: a drag weekend's round is over for everybody.
    RoundOver { id: u32, passes: Vec<Pass> },
}

/// One row of the lobby (`state().players`).
#[derive(Clone, Debug, PartialEq)]
pub struct LobbyPlayer {
    pub dpid: u32,
    pub name: String,
    pub truck: Option<String>,
    pub skill: Option<i32>,
    pub location: Option<i32>,
    pub ready: bool,
    pub team: Option<i32>,
    /// The lane picked for the next pass of a drag weekend, -1 none.
    pub lane: i32,
    pub version: u16,
    pub latency: Option<f64>,
    pub local: bool,
    pub computer: bool,
    pub is_host: bool,
    pub missing_track: bool,
    pub other_version: bool,
    pub client: String,
    pub classic_client: bool,
}

/// `state().game`.
#[derive(Clone, Debug, PartialEq)]
pub struct LobbyGame {
    pub track: Option<TrackRef>,
    pub laps: i32,
    pub weather: i32,
    pub team_play: bool,
    pub crc: Option<i64>,
    pub computers: i32,
    pub mode: String,
    /// Wheels damage, the owner's rule for the room (set as the race starts).
    pub wheels: bool,
    pub wheels_repair_s: i64,
    /// The owner's game rules (game/host-rules.js); a server before 0.4.0 keeps none.
    pub rules: Option<Value>,
}

/// `state().room`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LobbyRoom {
    pub code: String,
    pub name: String,
    pub locked: bool,
    pub max_players: u32,
    pub public: bool,
    pub classic: bool,
}

/// `state()`: what the Multiplayer and Races screens read.
#[derive(Clone, Debug, PartialEq)]
pub struct LobbyState {
    /// "rooms".
    pub kind: &'static str,
    pub self_id: u32,
    pub host_id: u32,
    pub is_host: bool,
    pub game: LobbyGame,
    pub room: LobbyRoom,
    pub players: Vec<LobbyPlayer>,
    /// The room's drag weekend (`omc_rules::net_weekend`), whether the server knows them, and the vehicles done with the
    /// round being run.
    pub weekend: Option<Value>,
    pub can_weekend: bool,
    pub round: Option<Vec<u32>>,
    pub racing: bool,
    pub can_start: bool,
}

/// A computer driver the owner brings (`start({ computers })`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Computer {
    pub name: String,
    pub truck: String,
    pub truck_crc: Option<i64>,
}

/// The owner's Wheels damage rule (`start({ wheels: { on, repairS } })`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WheelsRule {
    pub on: bool,
    pub repair_s: Option<f64>,
}

/// A track to set (`setTrack({ sit, name })`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrackChoice {
    pub sit: String,
    pub name: Option<String>,
}

/// Our result for the race (`exchangeResults({ laps, total, best, lapsLed })`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct OwnResult {
    pub laps: i64,
    pub total: f64,
    /// The best lap in s, or the score in Summit.
    pub best: f64,
    pub laps_led: i64,
}

struct Local {
    truck: String,
    skill: i32,
    location: i32,
    ready: bool,
    lane: i32,
}

/// A drag weekend's round being run: its vehicles, each one's pass and those that left.
struct Round {
    id: u32,
    vehicles: Vec<u32>,
    mine: Option<u32>,
    passes: Vec<Pass>,
    gone: Vec<u32>,
    told: bool,
}

impl Round {
    fn done(&self, v: u32) -> bool {
        self.gone.contains(&v) || self.passes.iter().any(|p| p.vehicle == v)
    }
}

enum CrcJob {
    /// `checkTrack`'s: the room's track (its key `sit:crc`), to report our copy of.
    Check { key: (String, i64), track: TrackSetting },
    /// `setTrack`'s.
    Set { sit: String, name: String },
}

/// The race's link (`createRaceLink`), while a race runs.
struct Link {
    entrants: Vec<RaceEntrant>,
    syncing: bool,
    start_at: Option<f64>,
    release_at: Option<f64>,
    results_until: Option<f64>,
    seq: u32,
}

/// `createRoomSession(...)`.
pub struct RoomSession {
    server: RoomClient,
    events: Subscription,
    me: u32,
    my_name: String,
    snapshot: Room,
    local: Local,
    tracks: Box<dyn TrackLibrary>,
    closed: bool,
    race: Option<Link>,
    round: Option<Round>,
    /// A round's start, sent once the server has taken its settings: that request's id, and the start.
    starting: Option<(u32, Value)>,
    last_ping: f64,
    ping_id: Option<u32>,
    sent_latency: Option<i64>,
    /// This player's last measured round trip to the server, ms.
    own_latency: Option<i64>,
    /// The track we last reported having (`sit:crc`), so a change is answered once.
    checked_track: Option<(String, i64)>,
    jobs: Vec<CrcJob>,
    /// Requests whose failure is a notice (`.catch((err) => notice("error", err.message))`).
    noticed: HashSet<u32>,
    out: Vec<SessionEvent>,
}

impl RoomSession {
    /// `createRoomSession({ server, room, me, hasTrack, trackCrc })`: `server` connected, `events` a subscription
    /// made before the `create` or `join` request (and drained up to its answer, as waiting for the answer on it
    /// does), `room` the room as that request answered it.
    pub fn new(server: RoomClient, events: Subscription, room: Room, me: RoomMe, tracks: Box<dyn TrackLibrary>) -> RoomSession {
        let mut s = RoomSession {
            me: server.you().unwrap_or(0),
            server,
            events,
            my_name: me.name.clone(),
            snapshot: Room::default(),
            local: Local { truck: me.truck.unwrap_or_default(), skill: me.skill.unwrap_or(1), location: location::MULTIPLAYER, ready: false, lane: -1 },
            tracks,
            closed: false,
            race: None,
            round: None,
            starting: None,
            last_ping: 0.0,
            ping_id: None,
            sent_latency: None,
            own_latency: None,
            checked_track: None,
            jobs: Vec::new(),
            noticed: HashSet::new(),
            out: Vec::new(),
        };
        s.adopt(room);
        // Our own profile, as the room should show it.
        let (truck, skill) = (s.local.truck.clone(), s.local.skill);
        s.profile(json!({ "truck": truck, "skill": skill, "location": s.local.location, "ready": false }));
        // Nobody listens to the JS session before it is returned: what it said while being made is not heard.
        s.out.clear();
        s
    }

    fn changed(&mut self) {
        let st = self.state();
        self.out.push(SessionEvent::Change(Box::new(st)));
    }
    fn notice(&mut self, code: &'static str, text: String, name: Option<String>) {
        self.out.push(SessionEvent::Notice(Notice { code, text, name }));
    }
    /// Whether this player owns the room (`isHost()`).
    pub fn is_host(&self) -> bool {
        self.snapshot.owner == self.me
    }
    fn settings(&self) -> &Settings {
        &self.snapshot.settings
    }
    fn member(&self, id: u32) -> Option<&Member> {
        self.snapshot.members.iter().find(|m| m.id == id)
    }
    fn name_of(&self, id: u32) -> String {
        self.member(id).map_or_else(|| "A player".to_string(), |m| m.name.clone())
    }
    fn profile(&self, fields: Value) {
        self.server.send("profile", fields);
    }
    fn request_noticed(&mut self, ty: &str, fields: Value) {
        let id = self.server.request(ty, fields);
        self.noticed.insert(id);
    }

    fn adopt(&mut self, next: Room) {
        self.snapshot = next;
        self.check_track();
    }

    /// When the room's track changes: tell the room whether we have it, and which version (its checksum).
    fn check_track(&mut self) {
        let t = self.settings().track.clone();
        let key = t.as_ref().map(|t| (t.sit.clone(), t.crc));
        if key == self.checked_track {
            return;
        }
        self.checked_track = key.clone();
        let (Some(t), Some(key)) = (t, key) else { return };
        if !self.tracks.has_track(&t.sit) {
            self.profile(json!({ "content": { "sit": t.sit, "crc": -1 } }));
            let text = format!("You do not have this track: {}.", shown(&t));
            self.notice("noTrack", text, None);
            return;
        }
        self.jobs.push(CrcJob::Check { key, track: t });
    }

    /// Archives changed: say so when we have the room's track now (`recheckTrack`).
    pub fn recheck_track(&mut self) {
        if !self.closed && self.settings().track.as_ref().is_some_and(|t| self.tracks.has_track(&t.sit)) {
            self.checked_track = None;
            self.check_track();
        }
    }

    /// What another member's track report says, once.
    fn content_notice(&mut self, before: Option<&Member>, m: &Member) {
        let Some(t) = self.settings().track.clone() else { return };
        let Some(c) = &m.content else { return };
        if m.id == self.me || c.sit != t.sit {
            return;
        }
        if before.and_then(|b| b.content.as_ref()).is_some_and(|b| b.sit == c.sit && b.crc == c.crc) {
            return;
        }
        if c.crc == -1 {
            self.notice("theyLackTrack", format!("{} does not have the track {}.", m.name, shown(&t)), None);
        } else if t.crc != -1 && c.crc != t.crc {
            self.notice("trackVersion", format!("{} has a different version of {}.", m.name, shown(&t)), None);
        }
    }

    fn poll_jobs(&mut self) {
        let jobs = std::mem::take(&mut self.jobs);
        for job in jobs {
            let sit = match &job {
                CrcJob::Check { track, .. } => track.sit.clone(),
                CrcJob::Set { sit, .. } => sit.clone(),
            };
            let answer = self.tracks.track_crc(&sit);
            if answer == CrcAnswer::Pending {
                self.jobs.push(job);
                continue;
            }
            match job {
                CrcJob::Check { key, track } => {
                    let CrcAnswer::Ready(crc) = answer else { continue };
                    if self.checked_track.as_ref() != Some(&key) || self.closed {
                        continue;
                    }
                    let kept = if (0..=i64::from(u32::MAX)).contains(&crc) { crc } else { -1 };
                    self.profile(json!({ "content": { "sit": track.sit, "crc": kept } }));
                    if track.crc != -1 && crc != -1 && crc != track.crc {
                        self.notice("trackVersion", format!("Your copy of {} is a different version from the owner's.", shown(&track)), None);
                    }
                }
                CrcJob::Set { sit, name } => {
                    let crc = match answer {
                        CrcAnswer::Ready(c) if c >= 0 => c & 0xffff_ffff,
                        _ => -1,
                    };
                    self.request_noticed("settings", json!({ "track": { "sit": sit, "name": name, "crc": crc } }));
                }
            }
        }
    }

    // ---- The server's messages ----

    fn take(&mut self, e: ServerEvent, now: f64) {
        match e {
            ServerEvent::Reply { id, result } => {
                if let Some((_, start)) = self.starting.take_if(|(at, _)| *at == id) {
                    if result.is_ok() {
                        self.request_noticed("start", start);
                    }
                }
                if self.noticed.remove(&id) {
                    if let Err(err) = result {
                        self.notice("error", err.message, None);
                    }
                }
                if self.ping_id == Some(id) {
                    self.ping_id = None;
                }
            }
            ServerEvent::Pinged { id, trip_ms } if self.ping_id == Some(id) => {
                self.ping_id = None;
                let v = trip_ms.round() as i64;
                self.own_latency = Some(v);
                if self.sent_latency.is_none_or(|s| (v - s).abs() > LATENCY_STEP_MS) {
                    self.sent_latency = Some(v);
                    self.profile(json!({ "latency": v }));
                }
            }
            ServerEvent::Message(m) => self.message(m, now),
            ServerEvent::State(s) => {
                if self.race.is_some() {
                    self.out.push(SessionEvent::Race(RaceLinkEvent::Event(NetEvent::State(state_event(&s)))));
                }
            }
            ServerEvent::Closed { .. } => self.end("lost"),
            _ => {}
        }
    }

    fn message(&mut self, m: ServerMessage, now: f64) {
        match m {
            ServerMessage::Member(member) => {
                let before = self.member(member.id).cloned();
                match self.snapshot.members.iter_mut().find(|x| x.id == member.id) {
                    Some(slot) => *slot = member.clone(),
                    None => self.snapshot.members.push(member.clone()),
                }
                if before.is_none() {
                    self.notice("joined", format!("{} has joined the room.", member.name), None);
                }
                self.content_notice(before.as_ref(), &member);
                self.changed();
            }
            ServerMessage::Left { member, reason } => {
                let name = self.name_of(member);
                self.snapshot.members.retain(|m| m.id != member);
                let text = if reason == "removed" { format!("{name} was removed from the room.") } else { format!("{name} has left the room.") };
                self.notice("left", text, Some(name));
                self.changed();
            }
            ServerMessage::Owner { member } => {
                self.snapshot.owner = member;
                let text = if member == self.me { "You now own the room.".to_string() } else { format!("{} now owns the room.", self.name_of(member)) };
                self.notice("host", text, None);
                self.changed();
            }
            ServerMessage::Room(next) => {
                self.adopt(next);
                self.changed();
            }
            ServerMessage::Chat(c) => self.out.push(SessionEvent::Chat(ChatEvent { from: c.from, name: c.name, text: c.text, private: c.private, team: c.team, own: false })),
            ServerMessage::Kicked { reason } => self.end(if reason == "removed" { "removed" } else { "closed" }),
            ServerMessage::Shutdown { text, .. } => {
                let text = if text.is_empty() { "The server is shutting down.".to_string() } else { text };
                self.notice("shutdown", text, None);
            }
            ServerMessage::Starting(r) => self.start_race(r),
            ServerMessage::Waiting { left } => {
                if self.race.is_some() {
                    self.out.push(SessionEvent::Race(RaceLinkEvent::Waiting { left }));
                }
            }
            ServerMessage::Synced { start_at, .. } => {
                if let Some(link) = &mut self.race {
                    link.start_at = Some(start_at);
                    if link.syncing {
                        self.release(now);
                    }
                }
            }
            ServerMessage::Race { e, .. } => {
                self.round_event(&e);
                if self.race.is_some() {
                    if let Some(e) = NetEvent::from_room(&e) {
                        self.out.push(SessionEvent::Race(RaceLinkEvent::Event(e)));
                    }
                }
            }
            ServerMessage::Results { results, .. } => {
                if let Some(link) = &mut self.race {
                    if link.results_until.take().is_some() {
                        let map = results.into_iter().filter_map(|(v, x)| Some((v.parse::<u32>().ok()?, x))).collect();
                        self.out.push(SessionEvent::Race(RaceLinkEvent::Results(map)));
                    }
                }
                // The race is over for those who only watched it, or did not, too.
                if let Some(over) = self.round.take() {
                    self.race = None;
                    self.out.push(SessionEvent::RoundOver { id: over.id, passes: over.passes });
                    self.changed();
                }
            }
            _ => {}
        }
    }

    // ---- What this player does ----

    /// `setLocation(location)`.
    pub fn set_location(&mut self, location: i32) {
        self.local.location = location;
        self.profile(json!({ "location": location }));
        self.changed();
    }
    /// `setReady(ready, lane)`: `lane` is what this player picks for their next pass of a drag weekend (0 left, 1 right),
    /// -1 none.
    pub fn set_ready(&mut self, ready: bool, lane: i32) {
        self.local.ready = ready;
        self.local.lane = lane;
        self.profile(if self.can_weekend() { json!({ "ready": ready, "lane": lane }) } else { json!({ "ready": ready }) });
        self.changed();
    }
    /// `setTruck(truck)`.
    pub fn set_truck(&mut self, truck: &str) {
        self.local.truck = truck.to_string();
        self.profile(json!({ "truck": truck }));
        self.changed();
    }
    /// `setSkill(skill)`.
    pub fn set_skill(&mut self, skill: i32) {
        self.local.skill = skill;
        self.profile(json!({ "skill": skill }));
        self.changed();
    }
    fn own_name(&self) -> String {
        self.member(self.me).map_or_else(|| self.my_name.clone(), |m| m.name.clone())
    }
    /// `chat(text, to)`: a line to the room, or privately to member `to`.
    pub fn chat(&mut self, text: &str, to: Option<u32>) {
        let t = crate::room_transport::utf16_prefix(text, 160);
        let fields = match to {
            Some(to) => json!({ "text": t, "to": to }),
            None => json!({ "text": t }),
        };
        self.request_noticed("chat", fields);
        let name = self.own_name();
        self.out.push(SessionEvent::Chat(ChatEvent { from: self.me, name, text: t, private: to.is_some(), team: false, own: true }));
    }
    /// `teamChat(text, teammates)`: a team line to `teammates` (member ids), where the server routes them.
    pub fn team_chat(&mut self, text: &str, teammates: &[u32]) {
        let t = crate::room_transport::utf16_prefix(text, 160);
        let mut ids: Vec<u32> = Vec::new();
        for &id in teammates {
            if !ids.contains(&id) && id > 0 && id != self.me && self.member(id).is_some() {
                ids.push(id);
            }
        }
        if !ids.is_empty() {
            self.request_noticed("chat", json!({ "text": t, "team": ids }));
        }
        let name = self.own_name();
        self.out.push(SessionEvent::Chat(ChatEvent { from: self.me, name, text: t, private: false, team: true, own: true }));
    }
    /// `canTeamChat()`: whether the server routes team lines.
    pub fn can_team_chat(&self) -> bool {
        self.server.info().is_some_and(|i| i.has_feature("teamChat"))
    }
    /// `quick(text)`: a quick chat line.
    pub fn quick(&mut self, text: &str) {
        self.chat(text, None);
    }
    /// `joinTeam(team)`.
    pub fn join_team(&mut self, team: i32) {
        self.profile(json!({ "team": team }));
        self.changed();
    }
    /// `ridicule()`, `horn()`, `yeehaw()`: the classic lobby's, nothing in a room.
    pub fn ridicule(&mut self) {}
    pub fn horn(&mut self) {}
    pub fn yeehaw(&mut self) {}

    // ---- The owner's settings ----

    fn require_host(&self) -> Result<(), NotOwner> {
        if self.is_host() { Ok(()) } else { Err(NotOwner) }
    }
    fn put_settings(&mut self, fields: Value) {
        self.request_noticed("settings", fields);
    }
    /// `setTrack(track)`: the room's track with our copy's checksum (sent once the checksum is known).
    pub fn set_track(&mut self, track: TrackChoice) -> Result<(), NotOwner> {
        self.require_host()?;
        let name = track.name.unwrap_or_default();
        if self.tracks.has_track(&track.sit) {
            self.jobs.push(CrcJob::Set { sit: track.sit, name });
        } else {
            self.put_settings(json!({ "track": { "sit": track.sit, "name": name, "crc": -1 } }));
        }
        Ok(())
    }
    /// `setLaps(laps)`.
    pub fn set_laps(&mut self, laps: i32) -> Result<(), NotOwner> {
        self.require_host()?;
        self.put_settings(json!({ "laps": laps }));
        Ok(())
    }
    /// `setWeather(weather)`, -1 Random.
    pub fn set_weather(&mut self, weather: i32) -> Result<(), NotOwner> {
        self.require_host()?;
        let mut fields = Map::new();
        fields.insert("weather".into(), json!(sent_weather(weather)));
        self.time_rule(weather, None, &mut fields);
        self.put_settings(Value::Object(fields));
        Ok(())
    }
    /// The room's weather. A server knows the game's own numbers: a weather at a time of day (omc-rules `weather`) goes
    /// as the weather, and its time among the owner's rules, which the server keeps as they are.
    fn room_weather(&self, weather: i32) -> i32 {
        use omc_rules::weather::{weather_code, SKY_COUNT};
        let time = self.settings().rules.as_ref().and_then(|r| r.get("weatherTime")).and_then(Value::as_i64).unwrap_or(0);
        if (1..SKY_COUNT).contains(&weather) && (1..=3).contains(&time) { weather_code(weather, time as i32) } else { weather }
    }
    /// The rules with this weather's time in them, or nothing where nothing changes.
    fn time_rule(&self, weather: i32, rules: Option<Value>, fields: &mut Map<String, Value>) {
        use omc_rules::weather::{time_of, FIRST_PAIR};
        let time = if weather >= FIRST_PAIR && !self.snapshot.classic { time_of(weather) } else { 0 };
        let given = rules.is_some();
        let mut held = rules.or_else(|| self.settings().rules.clone()).and_then(|r| r.as_object().cloned()).unwrap_or_default();
        if given || held.get("weatherTime").and_then(Value::as_i64).unwrap_or(0) != i64::from(time) {
            held.insert("weatherTime".into(), json!(time));
            fields.insert("rules".into(), Value::Object(held));
        }
    }
    /// `setComputers(n)`.
    pub fn set_computers(&mut self, computers: i32) -> Result<(), NotOwner> {
        self.require_host()?;
        self.put_settings(json!({ "computers": computers }));
        Ok(())
    }
    /// `setMode(mode)`: an extension mode by its id, or "" for a plain race.
    pub fn set_mode(&mut self, mode: &str) -> Result<(), NotOwner> {
        self.require_host()?;
        self.put_settings(json!({ "mode": mode }));
        Ok(())
    }
    /// `canWeekend()`: whether the server runs drag weekends (OpenMTM2 Server's `dragWeekend/1`), in a room of OpenMTM2's
    /// own races.
    pub fn can_weekend(&self) -> bool {
        !self.snapshot.classic && self.server.info().is_some_and(|i| i.has_feature(WEEKEND_FEATURE))
    }
    /// `setWeekend(weekend)`: the room's drag weekend, or `None` for none.
    pub fn set_weekend(&mut self, weekend: Option<Value>) -> Result<(), NotOwner> {
        self.require_host()?;
        self.put_settings(json!({ "weekend": weekend.unwrap_or_else(|| json!({})) }));
        Ok(())
    }
    /// `startRound(weekend, { racers, computers, weather, rules })`: run a weekend's round: its state with the round in
    /// it, then the room's start with those who race.
    pub fn start_round(&mut self, weekend: Value, racers: &[u32], computers: &[RoundComputer], weather: i32, rules: Option<Value>) -> Result<(), NotOwner> {
        self.require_host()?;
        let mut fields = Map::new();
        fields.insert("weekend".into(), weekend);
        self.time_rule(weather, rules, &mut fields);
        let id = self.server.request("settings", Value::Object(fields));
        self.noticed.insert(id);
        let list: Vec<Value> = computers.iter().map(|c| json!({ "name": c.name, "truck": c.truck, "owner": c.owner })).collect();
        self.starting = Some((id, json!({ "weather": sent_weather(weather), "racers": racers, "computers": list })));
        Ok(())
    }
    /// What the round's vehicles made of it (`roundEvent`). Once all are in (or gone), a racer tells the server the race
    /// is over for them.
    fn round_event(&mut self, e: &Value) {
        let Some(round) = &mut self.round else { return };
        let u = |k: &str| e.get(k).and_then(Value::as_u64).map(|v| v as u32);
        let Some(vehicle) = u("vehicle") else { return };
        match e.get("kind").and_then(Value::as_str) {
            Some("pass") => {
                let f = |k: &str| e.get(k).and_then(Value::as_f64);
                round.passes.retain(|p| p.vehicle != vehicle);
                round.passes.push(Pass { vehicle, et: f("et"), code: u("code"), lane: u("lane"), pace: f("pace") });
            }
            Some("gone") => round.gone.push(vehicle),
            _ => return,
        }
        if !round.told && round.mine.is_some_and(|m| round.done(m)) && round.vehicles.iter().all(|&v| round.done(v)) {
            round.told = true;
            self.server.send("result", json!({ "laps": 0, "total": 0, "best": 0, "lapsLed": 0 }));
        }
        self.changed();
    }
    /// `setTeamPlay()`, `removeComputer()`: the classic lobby's, nothing in a room; `addComputer()` adds none.
    pub fn set_team_play(&mut self, _on: bool) {}
    pub fn add_computer(&mut self) -> Option<u32> {
        None
    }
    pub fn remove_computer(&mut self, _id: u32) {}
    /// `kick(id)`.
    pub fn kick(&mut self, id: u32) -> Result<(), NotOwner> {
        self.require_host()?;
        self.request_noticed("kick", json!({ "member": id }));
        Ok(())
    }
    /// `canStart()`: whether the owner may start: a track every member has (none reported lacking it), and everyone
    /// else ready.
    pub fn can_start(&self) -> bool {
        let Some(t) = &self.settings().track else { return false };
        self.is_host()
            && self.snapshot.members.iter().all(|m| m.id == self.me || (m.ready && !m.content.as_ref().is_some_and(|c| c.sit == t.sit && c.crc == -1)))
    }
    /// `start({ resolveWeather, computers, wheels, rules })` (owner): the server seats everyone. Random weather is
    /// drawn here (`resolve_weather`), from what the track allows. `wheels` and `rules`, the owner's Wheels damage
    /// rule and game rules, are put into the room's settings first so every player races by them.
    pub fn start(&mut self, resolve_weather: impl FnOnce() -> i32, computers: &[Computer], wheels: Option<WheelsRule>, rules: Option<Value>) -> Result<(), NotOwner> {
        self.require_host()?;
        let w = self.room_weather(self.settings().weather);
        let weather = if w < 0 { resolve_weather() } else { w };
        let mut fields = Map::new();
        if let Some(wh) = wheels {
            fields.insert("wheels".into(), json!(wh.on));
            fields.insert("wheelsRepairS".into(), json!(wh.repair_s.unwrap_or(8.0).trunc().clamp(0.0, 600.0) as i64));
        }
        self.time_rule(weather, rules, &mut fields);
        if !fields.is_empty() {
            self.put_settings(Value::Object(fields));
        }
        let n = usize::try_from(self.settings().computers).unwrap_or(0);
        let list: Vec<Value> = computers
            .iter()
            .take(n)
            .map(|c| match c.truck_crc {
                Some(crc) => json!({ "name": c.name, "truck": c.truck, "truckCrc": crc }),
                None => json!({ "name": c.name, "truck": c.truck }),
            })
            .collect();
        self.request_noticed("start", json!({ "weather": sent_weather(weather), "computers": list }));
        Ok(())
    }

    // ---- The race ----

    fn start_race(&mut self, r: RaceStart) {
        let me = self.me;
        let weekend = self.settings().weekend.clone().filter(|w| w.get("heat").is_some_and(Value::is_object));
        let seat = r.entrants.iter().find(|e| e.member == Some(me)).map(|e| e.vehicle);
        self.round = weekend.as_ref().map(|w| Round {
            id: w["heat"]["id"].as_u64().unwrap_or(0) as u32,
            vehicles: r.entrants.iter().map(|e| e.vehicle).collect(),
            mine: seat,
            passes: Vec::new(),
            gone: Vec::new(),
            told: false,
        });
        // Who does not race in a weekend's round stays where they are, or watches.
        if weekend.is_none() || seat.is_some() {
            self.local.location = location::RACING;
        }
        self.local.ready = false;
        let entrants: Vec<RaceEntrant> = r
            .entrants
            .iter()
            .map(|e| RaceEntrant {
                dpid: if e.computer { computer_id(e.vehicle) } else { e.member.unwrap_or(0) },
                vehicle: e.vehicle,
                name: e.name.clone(),
                truck: e.truck.clone(),
                computer: e.computer,
                local: e.member == Some(me),
            })
            .collect();
        self.race = Some(Link { entrants: entrants.clone(), syncing: false, start_at: None, release_at: None, results_until: None, seq: 0 });
        let host = self.is_host();
        self.out.push(SessionEvent::Start(StartEvent { sit: r.sit, track: r.track, laps: r.laps, weather: self.room_weather(r.weather), mode: r.mode, entrants, host, weekend }));
        self.changed();
    }

    /// The start time is known and we are waiting: release at it, 5 s at most from now (`release`).
    fn release(&mut self, now: f64) {
        let clock = self.server.clock();
        if let Some(link) = &mut self.race {
            let wait = (link.start_at.unwrap_or(0.0) - clock).clamp(0.0, 5000.0);
            link.release_at = Some(now + wait);
        }
    }

    /// The race's link while a race runs (`raceLink()`).
    pub fn race_link(&mut self) -> Option<RaceLink<'_>> {
        if self.race.is_some() { Some(RaceLink { s: self }) } else { None }
    }
    /// Whether a race runs (`!!raceLink()`).
    pub fn racing(&self) -> bool {
        self.race.is_some()
    }

    // ---- Upkeep ----

    /// Each frame (OpenMTM2 calls `update()` every second or so; here it also brings what the server said, the
    /// track checksums and the race link's timers): measures the round trip for the Latency column every 5 s.
    /// `now` in ms, on the same clock as the room client's.
    pub fn update(&mut self, now: f64) -> Vec<SessionEvent> {
        for e in self.events.drain() {
            if self.closed {
                break;
            }
            self.take(e, now);
        }
        if !self.closed {
            self.poll_jobs();
            let mut synced = false;
            let mut timed_out = false;
            if let Some(link) = &mut self.race {
                if link.release_at.is_some_and(|at| now >= at) {
                    link.release_at = None;
                    if link.syncing {
                        link.syncing = false;
                        synced = true;
                    }
                }
                if link.results_until.is_some_and(|at| now >= at) {
                    link.results_until = None;
                    timed_out = true;
                }
            }
            if synced {
                self.out.push(SessionEvent::Race(RaceLinkEvent::Synced { complete: true, missing: Vec::new() }));
            }
            if timed_out {
                self.out.push(SessionEvent::Race(RaceLinkEvent::Results(BTreeMap::new())));
            }
            if now - self.last_ping >= ROOM_PING_MS {
                self.last_ping = now;
                self.ping_id = Some(self.server.ping());
            }
        }
        std::mem::take(&mut self.out)
    }

    fn end(&mut self, reason: &str) {
        if self.closed {
            return;
        }
        self.closed = true;
        self.race = None;
        self.out.push(SessionEvent::Left { reason: reason.to_string() });
    }
    /// `leave()`: out of the race (if one runs) and the room. The "left" event comes with the next update.
    pub fn leave(&mut self) {
        if self.closed {
            return;
        }
        if let Some(mut link) = self.race_link() {
            link.leave();
        }
        self.server.request("leave", json!({}));
        self.end("left");
    }
    /// Whether the session is over.
    pub fn closed(&self) -> bool {
        self.closed
    }

    /// `state()`: the lobby as the screens show it.
    pub fn state(&self) -> LobbyState {
        let s = self.settings();
        let t = s.track.as_ref();
        let players = self
            .snapshot
            .members
            .iter()
            .map(|m| {
                let mine = m.id == self.me;
                let content = m.content.as_ref().filter(|c| t.is_some_and(|t| c.sit == t.sit));
                LobbyPlayer {
                    dpid: m.id,
                    name: m.name.clone(),
                    truck: if mine { Some(self.local.truck.clone()) } else { m.truck.clone() },
                    skill: if mine { Some(self.local.skill) } else { m.skill },
                    location: if mine { Some(self.local.location) } else { m.location },
                    ready: if mine { self.local.ready } else { m.ready },
                    team: m.team,
                    lane: if mine { self.local.lane } else { m.lane.unwrap_or(-1) },
                    version: MTM2_NET_VERSION,
                    latency: if mine { Some(self.own_latency.unwrap_or(0) as f64) } else { m.latency },
                    local: mine,
                    computer: false,
                    is_host: m.id == self.snapshot.owner,
                    missing_track: content.is_some_and(|c| c.crc == -1),
                    other_version: t.is_some_and(|t| t.crc != -1) && content.is_some_and(|c| c.crc != -1 && Some(c.crc) != t.map(|t| t.crc)),
                    client: m.client.clone().unwrap_or_default(),
                    classic_client: m.classic,
                }
            })
            .collect();
        let repair = s.wheels_repair_s.as_ref().and_then(Value::as_f64).filter(|v| v.fract() == 0.0).map_or(8, |v| v as i64);
        LobbyState {
            kind: "rooms",
            self_id: self.me,
            host_id: self.snapshot.owner,
            is_host: self.is_host(),
            game: LobbyGame {
                track: t.map(|t| TrackRef { sit: t.sit.clone(), name: shown(t) }),
                laps: s.laps,
                weather: self.room_weather(s.weather),
                team_play: false,
                crc: t.map(|t| t.crc),
                computers: s.computers,
                mode: s.mode.clone(),
                wheels: s.wheels,
                wheels_repair_s: repair,
                rules: s.rules.clone().filter(|r| r.is_object() || r.is_array()),
            },
            room: LobbyRoom {
                code: self.snapshot.code.clone(),
                name: self.snapshot.name.clone(),
                locked: self.snapshot.locked,
                max_players: self.snapshot.max_players,
                public: self.snapshot.public,
                classic: self.snapshot.classic,
            },
            players,
            weekend: s.weekend.clone().filter(|w| w.get("fill").is_some_and(Value::is_u64)),
            can_weekend: self.can_weekend(),
            round: self.round.as_ref().map(|r| r.passes.iter().map(|p| p.vehicle).chain(r.gone.iter().copied()).collect()),
            racing: self.race.is_some(),
            can_start: self.can_start(),
        }
    }
}

/// A track's name as the lobby shows it (`t.name || t.sit`).
fn shown(t: &TrackSetting) -> String {
    if t.name.is_empty() { t.sit.clone() } else { t.name.clone() }
}

/// A state frame as the race's event (`{ kind: "state", ...s }`).
fn state_event(s: &StateFrame) -> TruckState {
    let v = |a: [f32; 3]| a.map(f64::from);
    TruckState {
        vehicle: u32::from(s.vehicle),
        pos: v(s.pos),
        bvel: v(s.bvel),
        euler: v(s.euler),
        steer: f64::from(s.steer),
        throttle: f64::from(s.throttle),
        brake_rear: f64::from(s.brake_rear),
        brake_front: Some(f64::from(s.brake_front)),
        gear: i32::from(s.gear),
        auto_shift: s.auto_shift,
        score: f64::from(s.score),
        seq: Some(u32::from(s.seq)),
        time: Some(s.time),
        ..TruckState::default()
    }
}

/// The race's link (`createRaceLink`'s object), borrowed from its session.
pub struct RaceLink<'a> {
    s: &'a mut RoomSession,
}

impl RaceLink<'_> {
    fn link(&mut self) -> &mut Link {
        self.s.race.as_mut().expect("a race link only while racing")
    }
    /// The race's trucks (`entrants`).
    pub fn entrants(&self) -> &[RaceEntrant] {
        &self.s.race.as_ref().expect("racing").entrants
    }
    /// `sync()`: tell the server we have loaded; [`RaceLinkEvent::Synced`] comes at the start time it gives once
    /// everyone has.
    pub fn sync(&mut self, now: f64) {
        self.s.server.send("loaded", json!({}));
        self.link().syncing = true;
        // The server gave up waiting for us (a very slow load) and started already.
        if self.link().start_at.is_some() {
            self.s.release(now);
        }
    }
    /// `sendPositions(positions)` (owner): the start positions by vehicle number, index 0 unused.
    pub fn send_positions(&mut self, positions: &[Option<[f64; 3]>]) {
        if self.s.is_host() {
            self.s.server.send("race", json!({ "e": NetEvent::positions_to_room(positions) }));
        }
    }
    /// `outgoing(e)`: one of this machine's events; a truck's state as a binary frame stamped `now` (ms).
    pub fn outgoing(&mut self, e: &NetEvent, now: f64) {
        if let NetEvent::State(st) = e {
            let link = self.link();
            link.seq = (link.seq + 1) & 0xffff;
            let seq = st.seq.unwrap_or(link.seq);
            let f = |a: [f64; 3]| a.map(|x| x as f32);
            self.s.server.send_state(&StateFrame {
                vehicle: (st.vehicle & 0xff) as u8,
                seq: (seq & 0xffff) as u16,
                time: now.trunc() as i64 as u32,
                pos: f(st.pos),
                bvel: f(st.bvel),
                euler: f(st.euler),
                steer: st.steer as f32,
                throttle: st.throttle as f32,
                brake_rear: st.brake_rear as f32,
                brake_front: st.brake_front.unwrap_or(0.0) as f32,
                gear: st.gear.clamp(-128, 127) as i8,
                auto_shift: st.auto_shift,
                score: st.score as f32,
            });
            return;
        }
        self.s.server.send("race", json!({ "e": e.to_room() }));
    }
    /// `exchangeResults(result)`: send our result and wait for everyone's (or the server's timeout):
    /// [`RaceLinkEvent::Results`] by vehicle number comes in a later update.
    pub fn exchange_results(&mut self, result: OwnResult, now: f64) {
        self.s.out.push(SessionEvent::Race(RaceLinkEvent::Waiting { left: Vec::new() }));
        self.link().results_until = Some(now + RESULTS_WAIT_MS);
        self.s.server.send("result", json!({ "laps": result.laps, "total": result.total.max(0.0), "best": result.best, "lapsLed": result.laps_led }));
    }
    /// `passes(list)`: a drag weekend's pass is over here: each truck this machine drove.
    pub fn passes(&mut self, list: &[Pass]) {
        for p in list {
            let mut e = Map::new();
            e.insert("kind".into(), json!("pass"));
            e.insert("vehicle".into(), json!(p.vehicle));
            for (k, v) in [("et", p.et.map(|v| json!(v))), ("code", p.code.map(|v| json!(v))), ("lane", p.lane.map(|v| json!(v))), ("pace", p.pace.map(|v| json!(v)))] {
                if let Some(v) = v {
                    e.insert(k.into(), v);
                }
            }
            let e = Value::Object(e);
            self.s.server.send("race", json!({ "e": e }));
            self.s.round_event(&e);
        }
    }
    /// `leave()`: our truck is gone from the race.
    pub fn leave(&mut self) {
        if let Some(mine) = self.entrants().iter().find(|e| e.local).map(|e| e.vehicle) {
            self.s.server.send("race", json!({ "e": { "kind": "gone", "vehicle": mine } }));
        }
    }
    /// `finish()`: the race is over here; back to the lobby, viewing the results.
    pub fn finish(self) {
        let s = self.s;
        s.race = None;
        s.local.location = location::RESULTS;
        s.local.ready = false;
        s.profile(json!({ "location": s.local.location, "ready": false }));
        s.changed();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::room_transport::{FakeServer, RoomClient};
    use std::sync::{Arc, Mutex};

    fn room(over: Value) -> Room {
        let mut v = json!({
            "code": "ABC234", "name": "Mud Pit", "owner": 1, "locked": false, "public": true, "maxPlayers": 8, "state": "lobby",
            "settings": { "track": null, "laps": 3, "weather": 0, "mode": "", "computers": 0, "damage": true, "collisions": true },
            "members": [{ "id": 1, "name": "Ann", "truck": "", "skill": 1, "location": 5, "ready": false, "team": 0, "latency": null, "content": null }],
            "race": null,
        });
        for (k, x) in over.as_object().unwrap() {
            v[k] = x.clone();
        }
        serde_json::from_value(v).unwrap()
    }
    struct Clock(Arc<Mutex<f64>>);
    impl Clock {
        fn set(&self, t: f64) {
            *self.0.lock().unwrap() = t;
        }
    }
    fn server(you: u32) -> (RoomClient, FakeServer, Clock) {
        server_with(you, &[])
    }
    fn server_with(you: u32, features: &[&str]) -> (RoomClient, FakeServer, Clock) {
        let t = Arc::new(Mutex::new(1000.0));
        let c = t.clone();
        let (client, fake) = RoomClient::fake(json!({ "you": { "id": you }, "server": { "name": "Test", "motd": "" }, "limits": { "maxPlayers": 8 }, "features": features }), &[], Arc::new(move || *c.lock().unwrap()));
        (client, fake, Clock(t))
    }
    fn session(client: &RoomClient, room: Room, me: RoomMe, tracks: Box<dyn TrackLibrary>) -> RoomSession {
        RoomSession::new(client.clone(), client.subscribe(), room, me, tracks)
    }
    fn me(name: &str) -> RoomMe {
        RoomMe { name: name.into(), ..RoomMe::default() }
    }
    fn notices(ev: &[SessionEvent]) -> Vec<&'static str> {
        ev.iter().filter_map(|e| if let SessionEvent::Notice(n) = e { Some(n.code) } else { None }).collect()
    }
    /// Requests come with ids; the stand-in compares without them.
    fn no_id(mut v: Value) -> Value {
        v.as_object_mut().unwrap().remove("id");
        v
    }
    struct Library {
        sit: &'static str,
        crc: i64,
    }
    impl TrackLibrary for Library {
        fn has_track(&self, sit: &str) -> bool {
            sit == self.sit
        }
        fn track_crc(&mut self, _: &str) -> CrcAnswer {
            CrcAnswer::Ready(self.crc)
        }
    }

    #[test]
    fn the_lobby_as_the_multiplayer_screen_reads_it_owner_members_ready_own_profile_sent() {
        let (client, mut fake, _) = server(1);
        let mut s = session(&client, room(json!({})), RoomMe { name: "Ann".into(), truck: Some("BIGFOOT.TRK".into()), skill: Some(2) }, Box::new(AnyTrack));
        assert_eq!(fake.last_text().unwrap(), json!({ "type": "profile", "truck": "BIGFOOT.TRK", "skill": 2, "location": location::MULTIPLAYER, "ready": false }));
        fake.emit("member", json!({ "member": { "id": 2, "name": "Ben", "truck": "GRAVE.TRK", "skill": 0, "location": 4, "ready": true, "team": 0, "latency": 120, "content": null } }));
        let ev = s.update(1000.0);
        let st = s.state();
        assert_eq!(st.kind, "rooms");
        assert!(st.is_host);
        assert_eq!(st.room.code, "ABC234");
        let ben = st.players.iter().find(|p| p.dpid == 2).unwrap();
        assert!(ben.ready, "Ready in the Status column");
        assert_eq!(ben.latency, Some(120.0));
        assert_eq!(st.players.iter().find(|p| p.local).unwrap().truck.as_deref(), Some("BIGFOOT.TRK"));
        assert_eq!(notices(&ev), vec!["joined"]);
        assert!(!s.can_start(), "no track yet");
        fake.emit("owner", json!({ "member": 2 }));
        s.update(1000.0);
        assert!(!s.is_host());
        assert_eq!(s.set_laps(4), Err(NotOwner));
    }

    #[test]
    fn track_checks_we_report_our_copy_others_missing_or_different_copies_are_noticed() {
        let (client, mut fake, _) = server(2);
        let members = json!([{ "id": 1, "name": "Ann" }, { "id": 2, "name": "Ben", "content": null }]);
        let mut s = session(&client, room(json!({ "members": members })), me("Ben"), Box::new(Library { sit: "TPARK.SIT", crc: 0xdead_beef }));
        let track = json!({ "track": { "sit": "TPARK.SIT", "name": "Farm Road 29", "crc": 0x1234 }, "laps": 3 });
        fake.emit("room", json!({ "room": room(json!({ "settings": track, "members": [{ "id": 1, "name": "Ann" }, { "id": 2, "name": "Ben" }] })) }));
        let mut seen = notices(&s.update(1000.0));
        assert_eq!(fake.last_text().unwrap(), json!({ "type": "profile", "content": { "sit": "TPARK.SIT", "crc": 0xdead_beef_u32 } }));
        assert!(seen.contains(&"trackVersion"), "our copy differs from the owner's");
        fake.emit("member", json!({ "member": { "id": 1, "name": "Ann", "content": { "sit": "TPARK.SIT", "crc": -1 } } }));
        seen = notices(&s.update(1000.0));
        assert!(seen.contains(&"theyLackTrack"));
        assert!(s.state().players.iter().find(|p| p.dpid == 1).unwrap().missing_track);
    }

    #[test]
    fn a_race_seating_the_loading_barrier_state_frames_events_results_back_to_the_lobby() {
        let (client, mut fake, clock) = server(1);
        let mut s = session(&client, room(json!({})), RoomMe { name: "Ann".into(), truck: Some("BIGFOOT.TRK".into()), skill: None }, Box::new(AnyTrack));
        fake.emit("starting", json!({ "race": { "id": 1, "sit": "TPARK.SIT", "track": { "sit": "TPARK.SIT", "name": "Farm Road 29" }, "laps": 2, "weather": 3, "mode": "", "entrants": [
            { "vehicle": 1, "member": 2, "computer": false, "name": "Ben", "truck": "GRAVE.TRK", "owner": 2 },
            { "vehicle": 2, "member": null, "computer": true, "name": "Bot", "truck": "X.TRK", "owner": 1 },
            { "vehicle": 3, "member": 1, "computer": false, "name": "Ann", "truck": "BIGFOOT.TRK", "owner": 1 },
        ] } }));
        let ev = s.update(1000.0);
        let starts: Vec<&StartEvent> = ev.iter().filter_map(|e| if let SessionEvent::Start(x) = e { Some(x) } else { None }).collect();
        assert_eq!(starts.len(), 1);
        assert!(starts[0].host);
        assert_eq!(starts[0].weather, 3);
        assert_eq!(starts[0].entrants.iter().map(|e| (e.vehicle, e.local, e.computer)).collect::<Vec<_>>(), vec![(1, false, false), (2, false, true), (3, true, false)]);
        assert_eq!(starts[0].entrants[1].dpid, computer_id(2));

        s.race_link().unwrap().sync(1000.0);
        assert_eq!(fake.last_text().unwrap()["type"], "loaded");
        assert!(!s.update(1000.0).iter().any(|e| matches!(e, SessionEvent::Race(RaceLinkEvent::Synced { .. }))));
        fake.emit("synced", json!({ "startAt": 1000.0, "serverTime": 1000.0 }));
        assert!(s.update(1000.0).contains(&SessionEvent::Race(RaceLinkEvent::Synced { complete: true, missing: vec![] })));

        let mut link = s.race_link().unwrap();
        let st = TruckState { vehicle: 3, pos: [1.0, 2.0, 3.0], bvel: [0.0, 0.0, 1.0], euler: [0.0, 0.0, 1.0], steer: 0.1, throttle: 1.0, gear: 2, auto_shift: true, seq: Some(70000), ..TruckState::default() };
        link.outgoing(&NetEvent::State(st), 1000.0);
        let frames = fake.states();
        assert_eq!(frames[0].vehicle, 3);
        assert_eq!(u32::from(frames[0].seq), 70000 & 0xffff);
        link.outgoing(&NetEvent::Split { vehicle: 3, next: Some(1), crossed: Some(0), split: 12.5 }, 1000.0);
        assert_eq!(fake.last_text().unwrap(), json!({ "type": "race", "e": { "kind": "split", "vehicle": 3, "next": 1, "split": 12.5 } }));
        link.send_positions(&[None, Some([1.0, 2.0, 3.0])]);
        assert_eq!(fake.last_text().unwrap()["e"]["kind"], "positions");

        fake.emit("race", json!({ "from": 2, "e": { "kind": "horn", "vehicle": 1 } }));
        let frame = mtmnet::room::StateFrame { vehicle: 1, seq: 4, time: 0, pos: [0.0; 3], bvel: [0.0; 3], euler: [0.0; 3], steer: 0.0, throttle: 0.0, brake_rear: 0.0, brake_front: 0.0, gear: 0, auto_shift: false, score: 0.0 };
        fake.binary(&mtmnet::room::encode_state(&frame));
        let got: Vec<&'static str> = s.update(1000.0).iter().filter_map(|e| if let SessionEvent::Race(RaceLinkEvent::Event(e)) = e { Some(e.kind()) } else { None }).collect();
        assert_eq!(got, vec!["horn", "state"]);

        s.race_link().unwrap().exchange_results(OwnResult { laps: 2, total: 100.0, best: 49.0, laps_led: 0 }, 1000.0);
        assert_eq!(fake.last_text().unwrap(), json!({ "type": "result", "laps": 2, "total": 100.0, "best": 49.0, "lapsLed": 0 }));
        fake.emit("results", json!({ "race": 1, "results": { "1": { "laps": 2, "total": 110, "best": 52, "lapsLed": 0 }, "3": { "laps": 2, "total": 100, "best": 49, "lapsLed": 2 } } }));
        clock.set(2000.0);
        let ev = s.update(2000.0);
        assert!(ev.contains(&SessionEvent::Race(RaceLinkEvent::Waiting { left: vec![] })));
        let results = ev.iter().find_map(|e| if let SessionEvent::Race(RaceLinkEvent::Results(m)) = e { Some(m.clone()) } else { None }).unwrap();
        assert_eq!(results[&1].total, 110.0);
        s.race_link().unwrap().finish();
        assert!(s.race_link().is_none());
        assert_eq!(s.state().players.iter().find(|p| p.local).unwrap().location, Some(location::RESULTS));
    }

    #[test]
    fn the_start_waits_for_the_servers_clock_and_the_results_wait_ends() {
        let (client, mut fake, _) = server(1);
        let mut s = session(&client, room(json!({})), me("Ann"), Box::new(AnyTrack));
        fake.emit("starting", json!({ "race": { "id": 1, "sit": "TPARK.SIT", "laps": 1, "weather": 0, "mode": "", "entrants": [{ "vehicle": 1, "member": 1, "name": "Ann", "truck": "A.TRK" }] } }));
        // The server's start time came before we loaded: the release is at it, from the server's clock (1000 ms
        // here, the offset 0).
        fake.emit("synced", json!({ "startAt": 2500.0, "serverTime": 1000.0 }));
        s.update(1000.0);
        s.race_link().unwrap().sync(1000.0);
        assert!(s.update(2400.0).is_empty());
        assert_eq!(s.update(2500.0), vec![SessionEvent::Race(RaceLinkEvent::Synced { complete: true, missing: vec![] })]);
        s.race_link().unwrap().exchange_results(OwnResult::default(), 3000.0);
        s.update(3000.0);
        assert!(s.update(3000.0 + RESULTS_WAIT_MS - 1.0).is_empty());
        assert_eq!(s.update(3000.0 + RESULTS_WAIT_MS), vec![SessionEvent::Race(RaceLinkEvent::Results(BTreeMap::new()))]);
    }

    #[test]
    fn kicked_or_disconnected_the_session_ends_with_the_reason() {
        let (client, mut fake, _) = server(2);
        let mut s = session(&client, room(json!({})), me("Ben"), Box::new(AnyTrack));
        fake.emit("kicked", json!({ "reason": "removed" }));
        fake.close(1006);
        let reasons: Vec<String> = s.update(1000.0).into_iter().filter_map(|e| if let SessionEvent::Left { reason } = e { Some(reason) } else { None }).collect();
        assert_eq!(reasons, vec!["removed"], "once");
    }

    #[test]
    fn team_lines_sent_to_the_teammates_in_the_room_where_the_server_routes_them_and_marked_when_heard() {
        let t = Arc::new(Mutex::new(0.0));
        let (client, mut fake) = RoomClient::fake(json!({ "you": { "id": 1 } }), &[], Arc::new(move || *t.lock().unwrap()));
        let members = json!([{ "id": 1, "name": "Ann" }, { "id": 2, "name": "Ben" }, { "id": 3, "name": "Cal" }]);
        let mut s = session(&client, room(json!({ "members": members })), me("Ann"), Box::new(AnyTrack));
        assert!(!s.can_team_chat(), "an older server: no team channel");
        let (client2, _fake2) = RoomClient::fake(json!({ "you": { "id": 1 }, "features": ["teamChat"] }), &[], Arc::new(|| 0.0));
        assert!(RoomSession::new(client2.clone(), client2.subscribe(), room(json!({})), me("Ann"), Box::new(AnyTrack)).can_team_chat());
        // Self, a stranger and a repeat are left out.
        s.team_chat("cover the goal", &[2, 1, 9, 2]);
        assert_eq!(no_id(fake.last_text().unwrap()), json!({ "type": "chat", "text": "cover the goal", "team": [2] }));
        let heard = s.update(0.0);
        assert!(matches!(&heard[0], SessionEvent::Chat(c) if c.team && c.own));
        fake.emit("chat", json!({ "from": 2, "name": "Ben", "text": "on it", "private": false, "team": true }));
        let heard = s.update(0.0);
        assert!(matches!(&heard[0], SessionEvent::Chat(c) if c.name == "Ben" && c.team && !c.private));
    }

    #[test]
    fn a_track_installed_during_the_lobby_is_told_to_the_room() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;
        struct Later(Arc<AtomicBool>);
        impl TrackLibrary for Later {
            fn has_track(&self, _: &str) -> bool {
                self.0.load(Ordering::Relaxed)
            }
            fn track_crc(&mut self, _: &str) -> CrcAnswer {
                CrcAnswer::Ready(0x1234)
            }
        }
        let here = Arc::new(AtomicBool::new(false));
        let (client, mut fake, _) = server(2);
        let mut settings = room(json!({}));
        settings.settings.track = serde_json::from_value(json!({ "sit": "TPARK.SIT", "name": "Farm Road 29", "crc": 0x1234 })).unwrap();
        let mut s = session(&client, settings, RoomMe { name: "Ben".into(), truck: None, skill: None }, Box::new(Later(here.clone())));
        s.update(1000.0);
        let reported = |v: Option<Value>| v.is_some_and(|v| v["content"]["crc"] == json!(0x1234));
        s.recheck_track();
        s.update(1016.0);
        assert!(!reported(fake.last_text()), "still not here");
        here.store(true, Ordering::Relaxed);
        s.recheck_track();
        s.update(1032.0);
        assert!(reported(fake.last_text()));
    }

    #[test]
    fn the_owner_cannot_start_while_a_member_reported_not_having_the_track() {
        let (client, mut fake, _) = server(1);
        let settings = json!({ "track": { "sit": "TPARK.SIT", "name": "Farm Road 29", "crc": 5 }, "laps": 3 });
        let members = json!([{ "id": 1, "name": "Ann" }, { "id": 2, "name": "Ben", "ready": true, "content": { "sit": "TPARK.SIT", "crc": -1 } }]);
        let mut s = session(&client, room(json!({ "members": members, "settings": settings })), me("Ann"), Box::new(Library { sit: "TPARK.SIT", crc: 5 }));
        assert!(!s.can_start());
        assert!(s.state().players.iter().find(|p| p.dpid == 2).unwrap().missing_track);
        fake.emit("member", json!({ "member": { "id": 2, "name": "Ben", "ready": true, "content": { "sit": "TPARK.SIT", "crc": 5 } } }));
        s.update(1000.0);
        assert!(s.can_start());
    }

    #[test]
    fn the_latency_is_measured_every_5_s_and_reported_when_it_moves() {
        let (client, mut fake, clock) = server(1);
        let mut s = session(&client, room(json!({})), me("Ann"), Box::new(AnyTrack));
        s.update(10_000.0);
        let ping = fake.last_text().unwrap();
        assert_eq!(ping["type"], "ping");
        clock.set(1080.0);
        fake.pong(ping["id"].as_u64().unwrap() as u32, 0.0);
        s.update(10_000.0);
        assert_eq!(fake.last_text().unwrap(), json!({ "type": "profile", "latency": 80 }));
        assert_eq!(s.state().players[0].latency, Some(80.0));
        s.update(14_000.0);
        assert_eq!(fake.last_text().unwrap()["type"], "profile", "not yet 5 s");
        // The owner's start: the wheels rule and the computers it allows.
        s.start(|| 7, &[Computer { name: "Bot".into(), truck: "X.TRK".into(), truck_crc: None }], Some(WheelsRule { on: true, repair_s: Some(900.0) }), None).unwrap();
        let texts = fake.texts();
        assert_eq!(no_id(texts[texts.len() - 2].clone()), json!({ "type": "settings", "wheels": true, "wheelsRepairS": 600 }));
        assert_eq!(no_id(texts[texts.len() - 1].clone()), json!({ "type": "start", "weather": 0, "computers": [] }));
    }

    // tests/net-weekend.test.mjs, "the session: a round's passes gathered, the race over when all are in, and the owner told"
    #[test]
    fn a_drag_weekends_round_is_started_its_passes_gathered_and_over_when_all_are_in() {
        let (client, mut fake, _) = server_with(1, &[WEEKEND_FEATURE]);
        let weekend = json!({ "fill": 4, "laps": 1, "n": 3, "event": {}, "members": [1, 2, null], "heat": { "id": 3, "kind": "pairing", "seats": [0, 1, 2], "pairs": [0, 1] } });
        let members = json!([{ "id": 1, "name": "Ann" }, { "id": 2, "name": "Ben", "lane": 1 }]);
        let mut s = session(&client, room(json!({ "members": members })), me("Ann"), Box::new(AnyTrack));
        assert!(s.can_weekend());
        s.set_ready(true, 1);
        assert_eq!(fake.last_text().unwrap(), json!({ "type": "profile", "ready": true, "lane": 1 }));
        // The start waits for the server to take the settings.
        s.start_round(weekend.clone(), &[1, 2], &[RoundComputer { name: "Bob".into(), truck: "X.TRK".into(), owner: 2 }], 0, None).unwrap();
        let sent = fake.last_text().unwrap();
        assert_eq!(sent["type"], "settings");
        fake.emit("room", json!({ "room": room(json!({ "members": members, "settings": { "track": null, "laps": 1, "weekend": weekend } })) }));
        fake.text(&json!({ "type": "result", "id": sent["id"] }).to_string());
        s.update(1000.0);
        assert_eq!(no_id(fake.last_text().unwrap()), json!({ "type": "start", "weather": 0, "racers": [1, 2], "computers": [{ "name": "Bob", "truck": "X.TRK", "owner": 2 }] }));
        assert_eq!(s.state().players[1].lane, 1);

        fake.emit("starting", json!({ "race": { "id": 1, "sit": "DRAG.SIT", "laps": 1, "weather": 0, "mode": "", "entrants": [
            { "vehicle": 1, "member": 1, "computer": false, "name": "Ann", "truck": "A.TRK", "owner": 1 },
            { "vehicle": 2, "member": 2, "computer": false, "name": "Ben", "truck": "B.TRK", "owner": 2 },
            { "vehicle": 3, "member": null, "computer": true, "name": "Bob", "truck": "X.TRK", "owner": 2 },
        ] } }));
        let ev = s.update(1000.0);
        assert!(ev.iter().any(|e| matches!(e, SessionEvent::Start(x) if x.weekend.is_some())));
        s.race_link().unwrap().passes(&[Pass { vehicle: 1, et: Some(8.5), lane: Some(0), ..Default::default() }]);
        assert_eq!(fake.last_text().unwrap(), json!({ "type": "race", "e": { "kind": "pass", "vehicle": 1, "et": 8.5, "lane": 0 } }));
        s.race_link().unwrap().finish();
        fake.emit("race", json!({ "from": 2, "e": { "kind": "pass", "vehicle": 3, "et": 9 } }));
        s.update(1000.0);
        assert_eq!(s.state().round, Some(vec![1, 3]));
        assert_ne!(fake.last_text().unwrap()["type"], "result", "Ben is still on the strip");
        fake.emit("race", json!({ "from": 2, "e": { "kind": "gone", "vehicle": 2 } }));
        s.update(1000.0);
        assert_eq!(fake.last_text().unwrap()["type"], "result");
        fake.emit("results", json!({ "results": {} }));
        let ev = s.update(1000.0);
        let over = ev.iter().find_map(|e| if let SessionEvent::RoundOver { id, passes } = e { Some((*id, passes.len())) } else { None });
        assert_eq!(over, Some((3, 2)));
        assert!(!s.state().racing && s.state().round.is_none());
    }
}
