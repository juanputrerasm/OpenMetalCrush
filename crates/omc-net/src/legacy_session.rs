//! A classic network game: Monster Truck Madness 2's own lobby and race protocol over a [`Transport`] whose ids are
//! DPIDs (DirectPlay's, CP3's direct connect ids, or room member ids in a relay room), so OpenMetalCrush plays with
//! the retail game (OpenMTM2 docs/MONSTER_EXE_ANALYSIS.md 14). Ports OpenMTM2 `src/net/legacy-session.js`
//! (`createLegacySession`).
//!
//! The host's player list (14.2): the host announces every player with 0x81 and 0x82, which is all a Community Patch
//! 3 direct connect client hears of the others (14.5).
//!
//! Packet profiles (docs/MULTIPLAYER.md "Packet profiles", CP4_EXE_ANALYSIS.md 9): each player's packets are read in
//! the layout its 0x03 version names; before its 0x03 arrives, in the session's. This machine sends retail's, or the
//! host's when it joins a CP3 or CP4 host. In a CP4 session the race start carries a raceId and the post-load barrier
//! (0x28, 0x29) stands in for the sync barrier.
//!
//! Poll-driven where the JavaScript is event-driven: [`LegacySession::update`] drains the transport, runs the lobby's
//! pings and the race's barriers (the JavaScript's `setInterval`s) and returns every event since the last call, in
//! order: the screens' `on("change" | "chat" | "notice" | "start" | "sound" | "penalty" | "left")` and the race link's
//! `on("event" | "waiting" | "hostEnded")`, plus the barriers' results where the JavaScript resolves a promise. The
//! clock and the random numbers are injected ([`LegacyOptions`]). The race link is [`LegacySession::race_link`].
//!
//! Departures: `trackCrc` is a plain call (the app's checksum is synchronous), its effects applied right after the
//! packet that asked for it, where the JavaScript applies them a microtask later. A result from a machine that has
//! no vehicle in the race is left out of the results (the JavaScript keys it `undefined`).

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use mtmnet::packets::{
    self, decode_packet, known_version, ping_ms, ping_time, profile_for_version, state_fields, state_from_packet, InfoPacket, OlderPose,
    Packet, Profile, Rejection, TruckState, BARRIER_RESULTS, BARRIER_SYNC, CP4_MAX_POSES, CP_TICK_S, EXIT_CANCELLED, MTM2_NET_VERSION,
};

use crate::classic::random_unit;
use crate::transport::{PeerId, Transport, TransportEvent};

/// Locations, the Status column (0x514175). JS: `LOCATION`.
pub mod location {
    pub const START: u32 = 1;
    pub const DRIVERS: u32 = 2;
    pub const RACES: u32 = 3;
    pub const GARAGE: u32 = 4;
    pub const MULTIPLAYER: u32 = 5;
    pub const HALL: u32 = 6;
    pub const RESULTS: u32 = 7;
    pub const REPLAY: u32 = 8;
    pub const RACING: u32 = 9;
}

/// The words of the Status column, by location (`LOCATION_TEXT`); tags the screens translate.
fn location_text(location: u32) -> Option<&'static str> {
    Some(match location {
        1 => "Start Screen",
        2 => "Driver Check-in",
        3 => "Race Screen",
        4 => "Garage",
        5 => "Multiplayer Screen",
        6 => "Hall Of Fame",
        7 => "Viewing Results",
        8 => "Instant Replay",
        9 => "Racing!",
        _ => return None,
    })
}

/// The Status column for a player. JS: `statusText`.
pub fn status_text(ready: bool, location: u32) -> &'static str {
    if ready {
        return if location == location::RACING { "Racing!" } else { "Ready" };
    }
    location_text(location).unwrap_or("Unknown")
}

/// The Latency column: local, unknown, or Low / Normal / High by the round trip. JS: `latencyText`.
pub fn latency_text(local: bool, latency: Option<f64>) -> &'static str {
    if local {
        return "Local";
    }
    match latency {
        None => "Unknown",
        Some(l) if l < 500.0 => "Low",
        Some(l) if l < 1501.0 => "Normal",
        Some(_) => "High",
    }
}

/// A player's round trip in ms for a figure beside the Latency word; `None` when none is measured. JS: `latencyMs`.
pub fn latency_ms(local: bool, latency: Option<f64>) -> Option<f64> {
    latency.filter(|l| l.is_finite() && (*l > 0.0 || !local)).map(f64::round)
}

/// The Level column. JS: `skillText`.
pub fn skill_text(skill: u32) -> &'static str {
    ["Rookie", "Intermediate", "Professional"].get(skill as usize).copied().unwrap_or("")
}

/// The Player column's suffix for a version other than 2.00.42's (`" (Version 2.04)"`). JS: `versionText`.
pub fn version_text(version: u16) -> String {
    if version == 0 || version == MTM2_NET_VERSION {
        return String::new();
    }
    let minor = version & 0xff;
    format!(" (Version {}.{}{minor})", version >> 8, if minor < 10 { "0" } else { "" })
}

/// The sync barrier waits up to 120 s, the results barrier 30 s; both resend every second. JS: `SYNC_WAIT_S`,
/// `RESULTS_WAIT_S`.
pub const SYNC_WAIT_S: f64 = 120.0;
pub const RESULTS_WAIT_S: f64 = 30.0;
/// A CP4 client waits up to 300 s for the host's 0x29 after loading. JS: `RELEASE_WAIT_S`.
pub const RELEASE_WAIT_S: f64 = 300.0;
/// CP4 sends older poses less than 256 ticks old; we keep the last 16 we sent per truck, as its ring. JS:
/// `POSE_RING`, `POSE_MAX_AGE`.
const POSE_RING: usize = 16;
const POSE_MAX_AGE: u32 = 256;
/// The lobby pings the next human every 5 s for the Latency column. JS: `PING_EVERY_MS`.
pub const PING_EVERY_MS: f64 = 5000.0;
/// How often the barriers look again: the sync and results barriers each second, CP4's load barriers each 250 ms.
const BARRIER_EVERY_MS: f64 = 1000.0;
const LOAD_EVERY_MS: f64 = 250.0;

/// This player. JS: `me` (`{ name, truck, skill }`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Me {
    pub name: String,
    pub truck: String,
    pub skill: u32,
}

/// `hasTrack(sit)`.
pub type HasTrack = Box<dyn FnMut(&str) -> bool + Send>;
/// `trackCrc(sit)`: `None` where the JavaScript's promise rejects.
pub type TrackCrc = Box<dyn FnMut(&str) -> Option<u32> + Send>;

/// What a session is made with. JS: `createLegacySession`'s options.
pub struct LegacyOptions {
    pub me: Me,
    /// `hasTrack(sit)`: whether the track is installed.
    pub has_track: HasTrack,
    /// `trackCrc(sit)`: its checksum (packet 0x25); `None` where the JavaScript's promise rejects.
    pub track_crc: TrackCrc,
    /// `now()`: milliseconds.
    pub now: Box<dyn Fn() -> f64 + Send>,
    /// `random()`: [0, 1).
    pub random: Box<dyn FnMut() -> f64 + Send>,
    /// `profile`: a fixed packet profile (CP4's in a relay room): announced and sent whether hosting or joining.
    pub profile: Option<Profile>,
}

impl LegacyOptions {
    /// The JavaScript's defaults: every track installed, checksum -1 (0xFFFFFFFF), `Date.now()` (wall-clock
    /// milliseconds), a random source.
    pub fn new(me: Me) -> LegacyOptions {
        LegacyOptions {
            me,
            has_track: Box::new(|_| true),
            track_crc: Box::new(|_| Some(u32::MAX)),
            now: Box::new(|| std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64() * 1000.0)),
            random: Box::new(random_unit),
            profile: None,
        }
    }
}

/// A player of the session, this machine's included. JS: the objects in `players`.
#[derive(Clone, Debug, PartialEq)]
pub struct LegacyPlayer {
    pub dpid: u32,
    pub name: String,
    pub truck: String,
    pub skill: u32,
    pub location: u32,
    pub ready: bool,
    pub team: u32,
    pub version: u16,
    /// The round trip in ms; this machine's is 0, another's `None` until measured.
    pub latency: Option<f64>,
    pub local: bool,
    pub computer: bool,
    /// The race's vehicle number, from the host's 0x87.
    pub slot: Option<u16>,
    /// The last barrier code it reached (0x15, 0x18).
    pub barrier: u32,
    pub setup: Option<[u32; 5]>,
    /// Its 0x03 named a version this build cannot read: its packets are dropped.
    pub unreadable: bool,
    /// It said it lacks the host's track (0x1a).
    pub missing_track: bool,
    /// Its checksum of the host's track (0x25).
    pub track_crc: Option<u32>,
    /// In [`LegacyState`]: whether it is the host.
    pub is_host: bool,
}

/// A track as the host sets it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Track {
    pub sit: String,
    pub name: String,
}

/// What the host set. JS: `game`.
#[derive(Clone, Debug, PartialEq)]
pub struct Game {
    pub track: Option<Track>,
    pub laps: i16,
    /// -1 is Random.
    pub weather: i32,
    pub team_play: bool,
    /// The track's checksum here.
    pub crc: Option<u32>,
    /// Whether the player list is open (0x8a).
    pub open: bool,
    /// The host's CP4 Original Physics (0x2a).
    pub original_physics: bool,
}

/// What the screens read. JS: `state()`.
#[derive(Clone, Debug, PartialEq)]
pub struct LegacyState {
    pub self_id: u32,
    pub host_id: Option<u32>,
    pub is_host: bool,
    pub game: Game,
    pub players: Vec<LegacyPlayer>,
    pub racing: bool,
    pub can_start: bool,
}

/// A racer, by vehicle number. JS: the `entrants` of the race start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entrant {
    pub dpid: u32,
    pub vehicle: u32,
    pub name: String,
    pub truck: String,
    pub computer: bool,
    pub local: bool,
}

/// The race starts. JS: the `"start"` event.
#[derive(Clone, Debug, PartialEq)]
pub struct StartInfo {
    pub sit: String,
    pub track: Option<Track>,
    pub laps: i16,
    pub weather: i32,
    pub entrants: Vec<Entrant>,
    /// Whether this machine hosts.
    pub host: bool,
}

/// A chat line. JS: the `"chat"` event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chat {
    pub from: u32,
    pub name: String,
    pub text: String,
    pub private: bool,
    pub priority: bool,
    /// A quick message (0x0d).
    pub quick: bool,
    /// Ours, shown here as sent.
    pub own: bool,
}

/// A notice for the screens. JS: the `"notice"` event (`{ code, text, ...extra }`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub code: &'static str,
    pub text: String,
    /// The leaver's name, for `"left"`.
    pub name: Option<String>,
}

/// A sound another machine asked for outside a race (or a ridicule). JS: the `"sound"` event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sound {
    Ridicule { n: u32, from: u32, name: String },
    Horn { from: u32 },
    Yeehaw { from: u32 },
}

/// A race event from another machine, as net-race.js takes them. JS: the race link's `"event"`.
#[derive(Clone, Debug, PartialEq)]
pub enum RaceEvent {
    /// The host's start positions, by vehicle number (index 0 unused).
    Positions([[f64; 3]; 9]),
    Go,
    /// A truck's state; `sender` is the machine whose clock its tick is.
    State { state: TruckState, sender: u32 },
    /// CP3 and CP4: the owner's progress.
    Progress { vehicle: u32, segments: u32, total: f64 },
    /// CP3 and CP4: a hit on one of our trucks, with the sender's latency in seconds.
    Collision { vehicle: u32, target: u32, linear: [f64; 3], angular: [f64; 3], rtt: f64 },
    /// A truck's checkpoint pass (0x0b): `crossed`, the checkpoint just crossed (the packet's field is still `next`).
    Split { vehicle: u32, crossed: u32, split: f64 },
    Damage { vehicle: u32, code: u32 },
    Lights { vehicle: u32, lamps: u32 },
    /// The truck went to the autopilot (its machine left, or sent 0x1c).
    Gone { vehicle: u32 },
    Horn { vehicle: i32 },
    Yeehaw { vehicle: i32 },
}

/// What a barrier waits for. JS: the `"waiting"` event's `code`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaitCode {
    /// [`BARRIER_SYNC`] or [`BARRIER_RESULTS`].
    Barrier(u32),
    /// CP4's host waits for every 0x28 (`"loaded"`).
    Loaded,
    /// A CP4 client waits for the host's 0x29 (`"release"`).
    Release,
}

/// How a barrier ended. JS: what `sync()` resolves to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BarrierOutcome {
    pub complete: bool,
    pub missing: Vec<String>,
}

/// A machine's race result (0x18).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RaceResult {
    pub code: u32,
    pub laps_led: u32,
    pub laps: u32,
    pub total: f32,
    pub best: f32,
}

/// This machine's result for the results barrier. JS: `exchangeResults`' `mine`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MyResult {
    pub laps_led: u32,
    pub laps: u32,
    pub total: f32,
    pub best: f32,
}

/// Everything a session reports, oldest first.
#[derive(Clone, Debug, PartialEq)]
pub enum LegacyEvent {
    /// `"change"`: read [`LegacySession::state`].
    Change,
    Chat(Chat),
    Notice(Notice),
    Start(StartInfo),
    Sound(Sound),
    /// `"penalty"`: a Parallel race's running total for a vehicle (0x2b).
    Penalty { truck: i32, total_ms: u32 },
    /// `"left"`: the session is over (`"left"`, `"removed"`, `"version"`, or the transport's reason).
    Left { reason: String },
    /// The race link's `"event"`.
    Race(RaceEvent),
    /// The race link's `"waiting"`: who a barrier still waits for.
    Waiting { code: WaitCode, left: Vec<String> },
    /// The race link's `"hostEnded"`: the host ended the race (0x0e).
    HostEnded { code: u32 },
    /// The race link's `"becameHost"`: this machine became the host mid-race.
    BecameHost,
    /// `sync()` resolved.
    Synced(BarrierOutcome),
    /// `exchangeResults()` resolved: every result by vehicle number, in the order they came. In a CP4 session
    /// `cancelled` is true when the host cancelled the game (0x0e 9) while it ran, which CP4 beta 0.54 hotfix 4 takes as
    /// no results (CP4_EXE_ANALYSIS.md 21.6 in OpenMTM2).
    Results { by_vehicle: Vec<(u32, RaceResult)>, cancelled: bool },
}

/// One state the race link sent, for CP4's older poses.
#[derive(Clone, Debug)]
struct SentPose {
    tick: u32,
    pos: [f64; 3],
    euler: [f64; 3],
}

enum Barrier {
    /// `waitBarrier(code, seconds)`.
    Wait { code: u32, deadline: f64, next: f64 },
    /// `hostLoadBarrier()`.
    HostLoad { deadline: f64, next: f64 },
    /// `loadBarrier()`.
    ClientLoad { deadline: f64, next: f64 },
    /// `exchangeResults(mine)`'s wait.
    Results { result: RaceResult, deadline: f64, next: f64 },
}

/// One race's network side. JS: `createRaceLink`'s state.
struct RaceLink {
    entrants: Vec<Entrant>,
    race_id: Option<u32>,
    results: Vec<(u32, RaceResult)>,
    tick_start: f64,
    sent_poses: HashMap<u32, VecDeque<SentPose>>,
    released: Option<u32>,
    loaded_from: HashSet<u32>,
    barrier: Option<Barrier>,
    /// CP4 beta 0.54 hotfix 4 (CP4_EXE_ANALYSIS.md 21.6): the host's 0x0e 9 cancels the race, during it or while the
    /// results barrier runs: no results (reply_to_kmaster_online_rooms_7.md 1c). Set by the 0x0e, read by the results
    /// barrier.
    results_cancelled: bool,
}

impl RaceLink {
    fn vehicle_of(&self, dpid: u32) -> Option<u32> {
        self.entrants.iter().find(|e| e.dpid == dpid).map(|e| e.vehicle)
    }
    fn has(&self, dpid: u32) -> bool {
        self.entrants.iter().any(|e| e.dpid == dpid)
    }
    /// A CP4 race id the JavaScript would take as one (`raceId &&`: neither null nor 0).
    fn id(&self) -> Option<u32> {
        self.race_id.filter(|&r| r != 0)
    }
}

/// What this machine does to the race (net-race.js's events out). JS: `outgoing(e)`'s `e`.
#[derive(Clone, Debug, PartialEq)]
pub enum RaceOut {
    /// Our truck's state; `tick` is the simulation's own in a CP4 room, else the session counts it.
    State(TruckState),
    /// Our truck's checkpoint pass: `crossed`, the checkpoint just crossed, as MONSTER.EXE's 0x0b names it.
    Split { vehicle: u32, crossed: u32, split: f32 },
    Damage { vehicle: u32, code: u32 },
    Lights { vehicle: u32, lamps: u32 },
    Horn { vehicle: i32 },
    Yeehaw { vehicle: i32 },
    Go,
    Gone,
    /// CP4: our progress, the vehicle number (sent as its 0-based index).
    Progress { vehicle: u32, segments: u32, total: f32 },
    /// CP4: our hit on another machine's truck.
    Collision { vehicle: u32, target: u32, linear: [f32; 3], angular: [f32; 3] },
}

/// The classic session. JS: the object `createLegacySession` returns.
pub struct LegacySession {
    t: Box<dyn Transport>,
    has_track: HasTrack,
    track_crc: TrackCrc,
    now: Box<dyn Fn() -> f64 + Send>,
    random: Box<dyn FnMut() -> f64 + Send>,
    profile: Option<Profile>,
    me: u32,
    /// Every player by DPID, in the order first heard of (a JS `Map`), this machine's first.
    players: Vec<LegacyPlayer>,
    host_id: Option<u32>,
    game: Game,
    penalties: BTreeMap<i32, u32>,
    ping_turn: usize,
    last_ping: f64,
    race: Option<RaceLink>,
    closed: bool,
    /// Each player's packet profile, from its 0x03 version.
    profiles: HashMap<u32, Profile>,
    events: Vec<LegacyEvent>,
}

impl LegacySession {
    /// `createLegacySession({ transport, me, hasTrack, trackCrc, now, random, profile })`. Everyone already in the
    /// game is greeted, as if they had just joined.
    pub fn new(transport: Box<dyn Transport>, o: LegacyOptions) -> LegacySession {
        let me = transport.self_id();
        let local = LegacyPlayer {
            dpid: me,
            name: o.me.name,
            truck: o.me.truck,
            skill: o.me.skill,
            location: location::MULTIPLAYER,
            ready: false,
            team: 0,
            version: o.profile.map_or(MTM2_NET_VERSION, |p| p.version()),
            latency: Some(0.0),
            local: true,
            computer: false,
            slot: None,
            barrier: 0,
            setup: Some([1, 1, 600, 1, 0]),
            unreadable: false,
            missing_track: false,
            track_crc: None,
            is_host: false,
        };
        let host_id = transport.host();
        let peers = transport.peers();
        let mut s = LegacySession {
            t: transport,
            has_track: o.has_track,
            track_crc: o.track_crc,
            now: o.now,
            random: o.random,
            profile: o.profile,
            me,
            players: vec![local],
            host_id,
            game: Game { track: None, laps: 3, weather: 0, team_play: false, crc: None, open: true, original_physics: false },
            penalties: BTreeMap::new(),
            ping_turn: 0,
            last_ping: 0.0,
            race: None,
            closed: false,
            profiles: HashMap::new(),
            events: Vec::new(),
        };
        for id in peers {
            s.new_player(id, None);
            s.greet(id);
        }
        s
    }

    fn now(&self) -> f64 {
        (self.now)()
    }

    // ---- Players ----

    fn at(&self, dpid: u32) -> Option<usize> {
        self.players.iter().position(|p| p.dpid == dpid)
    }
    fn player(&self, dpid: u32) -> Option<&LegacyPlayer> {
        self.players.iter().find(|p| p.dpid == dpid)
    }
    fn player_mut(&mut self, dpid: u32) -> Option<&mut LegacyPlayer> {
        self.players.iter_mut().find(|p| p.dpid == dpid)
    }
    fn local_mut(&mut self) -> &mut LegacyPlayer {
        let me = self.me;
        let i = self.at(me).unwrap_or(0);
        &mut self.players[i]
    }
    fn local(&self) -> &LegacyPlayer {
        let i = self.at(self.me).unwrap_or(0);
        &self.players[i]
    }
    /// `newPlayer(dpid, name)`: the player, made when not known yet.
    fn new_player(&mut self, dpid: u32, name: Option<&str>) -> usize {
        if let Some(i) = self.at(dpid) {
            return i;
        }
        self.players.push(LegacyPlayer {
            dpid,
            name: name.unwrap_or("").to_string(),
            truck: String::new(),
            skill: 1,
            location: location::MULTIPLAYER,
            ready: false,
            team: 0,
            version: MTM2_NET_VERSION,
            latency: None,
            local: false,
            computer: false,
            slot: None,
            barrier: 0,
            setup: None,
            unreadable: false,
            missing_track: false,
            track_crc: None,
            is_host: false,
        });
        self.players.len() - 1
    }

    // ---- Profiles and sending ----

    /// `isHost()`.
    pub fn is_host(&self) -> bool {
        self.host_id == Some(self.me)
    }
    /// `sendProfile()`: retail's, or a CP3 or CP4 host's profile when this machine joined one.
    fn send_profile(&self) -> Profile {
        if let Some(p) = self.profile {
            return p;
        }
        if !self.is_host() {
            if let Some(p) = self.host_id.and_then(|h| self.profiles.get(&h)) {
                if *p != Profile::Retail {
                    return *p;
                }
            }
        }
        Profile::Retail
    }
    /// `profileOf(dpid)`: its own profile once its 0x03 came, else the session's.
    fn profile_of(&self, dpid: u32) -> Profile {
        if let Some(p) = self.profiles.get(&dpid) {
            return *p;
        }
        self.profile.unwrap_or(if Some(dpid) == self.host_id { Profile::Retail } else { self.send_profile() })
    }
    /// `cp4()`: whether the session speaks CP4 2.0.52.4's layouts (0x2a and 0x2b).
    fn cp4(&self) -> bool {
        self.send_profile() == Profile::Cp4
    }
    /// `toWire(vehicle)`: a truck's number on the wire. CP4 numbers every truck by its 0-based index, the host's 0x87
    /// slot less one, the same on every machine: 0x02's vehicle byte, 0x0b, 0x1d, 0x1e, 0x1f, 0x20 and 0x26, 0x27,
    /// 0x2b (CP4's developers, reply_to_kmaster_online_rooms_4.md; CP4_EXE_ANALYSIS.md 18.1). OpenMTM2's vehicle
    /// numbers are the 1-based slots. Retail and CP3 keep the slot as it is.
    fn vehicle_to_wire(&self, vehicle: u32) -> u32 {
        if self.cp4() { vehicle.wrapping_sub(1) } else { vehicle }
    }
    /// `fromWire(n)`: a truck number from the wire as the vehicle number, `vehicle_to_wire`'s inverse.
    fn wire_to_vehicle(&self, n: u32) -> u32 {
        if self.cp4() { n.wrapping_add(1) } else { n }
    }
    /// `send(to, kind, fields)`: reliable as the profile's guaranteed packets.
    fn send(&mut self, to: Option<u32>, packet: Packet) {
        if self.closed {
            return;
        }
        let prof = self.send_profile();
        let Ok(bytes) = packet.encode(self.me, prof) else { return };
        self.t.send(to, &bytes, prof.is_guaranteed(packet.ty()));
    }
    fn emit(&mut self, e: LegacyEvent) {
        self.events.push(e);
    }
    /// `changed()`.
    fn changed(&mut self) {
        self.emit(LegacyEvent::Change);
    }
    /// `notice(code, text, extra)`.
    fn notice(&mut self, code: &'static str, text: String, name: Option<String>) {
        self.emit(LegacyEvent::Notice(Notice { code, text, name }));
    }

    /// `announce(dpid)`, the host's player list (14.2): everyone hears of the newcomer (0x81); the newcomer hears of
    /// every player already listed (0x81), of the active ones (0x82) and of the host (0x88).
    fn announce(&mut self, dpid: u32) {
        if !self.is_host() {
            return;
        }
        let Some(p) = self.player(dpid) else { return };
        let name = p.name.clone();
        self.send(None, Packet::AddPlayer { name, dpid });
        let others: Vec<(String, u32)> = self.players.iter().filter(|q| q.dpid != dpid && !q.computer).map(|q| (q.name.clone(), q.dpid)).collect();
        for (name, q) in &others {
            self.send(Some(dpid), Packet::AddPlayer { name: name.clone(), dpid: *q });
        }
        for (name, q) in &others {
            self.send(Some(dpid), Packet::ActivatePlayer { name: name.clone(), dpid: *q, flag: 1 });
        }
        let me = self.me;
        self.send(Some(dpid), Packet::Host { dpid: me });
    }
    /// `greet(dpid)`: what a newcomer is told (14.3), our info, and from the host the game's settings.
    fn greet(&mut self, dpid: u32) {
        let l = self.local();
        let info = InfoPacket {
            // The original knows no `.TR2`: a destructible truck goes by its `.TRK` twin's name.
            truck: omc_rules::truck_files::trk_twin(&l.truck),
            unknown1: 1,
            unknown2: 0,
            status: u8::from(l.ready),
            version: l.version,
            location: l.location,
            skill: l.skill,
            setup: l.setup.unwrap_or_default(),
            team: l.team,
        };
        self.send(Some(dpid), Packet::Info(info));
        if !self.is_host() {
            return;
        }
        if let Some(t) = self.game.track.clone() {
            self.send(Some(dpid), Packet::Track { sit: t.sit, name: t.name });
        }
        let (laps, weather, team_play) = (self.game.laps, self.game.weather, self.game.team_play);
        self.send(Some(dpid), Packet::Laps { laps });
        self.send(Some(dpid), Packet::Weather { weather });
        self.send(Some(dpid), Packet::TeamPlay { on: u8::from(team_play) });
        if let (Some(t), Some(crc)) = (self.game.track.clone(), self.game.crc) {
            self.send(Some(dpid), Packet::Checksum { sit: t.sit, name: t.name, crc });
        }
        // The host's Original Physics, in the late joiner's snapshot (CP4 2.0.52.4, CP4_ENGINE_UPDATES.md 10).
        if self.cp4() {
            let value = i16::from(self.game.original_physics);
            self.send(Some(dpid), Packet::OriginalPhysics { value });
        }
    }

    // ---- Transport events ----

    fn on_transport(&mut self, e: TransportEvent) {
        match e {
            TransportEvent::Peer { id, name, joined } => {
                if joined {
                    let known = self.at(id).is_some();
                    let i = self.new_player(id, Some(&name));
                    if !name.is_empty() && self.players[i].name.is_empty() {
                        self.players[i].name = name;
                    }
                    // A player first heard of through the host's 0x81 was greeted then.
                    if !known {
                        self.greet(id);
                    }
                    self.announce(id);
                } else {
                    // Ours: the host also tells the others with 0x83, for CP3 direct connect clients.
                    if self.is_host() && self.at(id).is_some() {
                        self.send(None, Packet::RemovePlayer { dpid: id });
                    }
                    self.gone(id);
                }
                self.changed();
            }
            TransportEvent::Host(id) => {
                let was = self.host_id;
                self.host_id = Some(id);
                if id == self.me && was != Some(self.me) {
                    // A new host (0x88), and in the lobby the game is cancelled (0x0e 9) and the list opened again. Mid-race
                    // the race goes on and the new host drives the departed trucks (CP4, reply_to_kmaster_online_rooms_5.md
                    // Q11).
                    let me = self.me;
                    self.send(None, Packet::Host { dpid: me });
                    if self.race.is_some() {
                        self.emit(LegacyEvent::BecameHost);
                    }
                    if self.race.is_none() {
                        self.send(None, Packet::Exit { code: EXIT_CANCELLED });
                        for p in &mut self.players {
                            p.ready = false;
                        }
                        self.players.retain(|p| !p.computer);
                        self.game.open = true;
                    }
                }
                let text = if self.is_host() {
                    "You are now the host.".to_string()
                } else {
                    format!("{} is now the host.", self.player(id).map_or("Another player", |p| p.name.as_str()))
                };
                self.notice("host", text, None);
                self.changed();
            }
            TransportEvent::Lost(reason) => self.end(&reason),
            TransportEvent::Message { from, bytes } => {
                // The game takes the sender from the packet's header (+8); its profile says how to read the rest.
                let header = if bytes.len() >= 12 { u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) } else { 0 };
                let prof = self.profile_of(if header != 0 { header } else { from });
                let Ok(d) = decode_packet(&bytes, prof) else { return };
                // The game takes the sender from the packet, not from DirectPlay (14.1).
                let sender = if d.sender != 0 { d.sender } else { from };
                if !matches!(d.packet, Ok(Packet::Info(_))) && self.player(sender).is_some_and(|p| p.unreadable) {
                    return;
                }
                self.receive(sender, d.packet);
            }
        }
    }

    /// `receive(from, p)`.
    fn receive(&mut self, from: u32, packet: Result<Packet, Rejection>) {
        // A packet of a kind this build does not read, from a player it does not know, adds no player.
        if packet.is_err() && self.at(from).is_none() {
            return;
        }
        let who = self.new_player(from, None);
        let Ok(p) = packet else { return };
        match p {
            Packet::OriginalPhysics { value } => {
                // Only the host's counts; a joiner races on it and never keeps it.
                if Some(from) != self.host_id || self.is_host() {
                    return;
                }
                self.game.original_physics = value != 0;
            }
            Packet::ParallelPenalty { truck, total_ms } => {
                // The owner's running total: set, so a repeat cannot count twice. The packet's truck is the 0-based
                // index (0x26's numbering): the vehicle number less one.
                self.penalties.insert(truck + 1, total_ms);
                self.emit(LegacyEvent::Penalty { truck: truck + 1, total_ms });
                return;
            }
            Packet::Info(i) => {
                let w = &mut self.players[who];
                w.truck = i.truck;
                w.ready = i.status != 0;
                w.version = i.version;
                w.location = i.location;
                w.skill = i.skill;
                w.setup = Some(i.setup);
                w.team = i.team;
                let name = if w.name.is_empty() { "A player".to_string() } else { w.name.clone() };
                // A patch version names exactly that build's layouts, with nothing negotiated: a build we have no
                // layouts for, or in a relay room any build but the room's, is refused rather than guessed at.
                if !known_version(i.version) || self.profile.is_some_and(|p| profile_for_version(i.version) != p) {
                    self.players[who].unreadable = true;
                    self.profiles.remove(&from);
                    let text = format!("{name} runs a version of the game this one cannot play with{}.", version_text(i.version));
                    self.notice("unknownVersion", text, None);
                    if Some(from) == self.host_id && !self.is_host() {
                        self.end("version");
                    }
                } else {
                    self.players[who].unreadable = false;
                    self.profiles.insert(from, profile_for_version(i.version));
                    let mine = self.local().version;
                    if i.version != mine {
                        let older = i.version < mine;
                        let text = format!(
                            "{name} runs {} version of the game{}.",
                            if older { "an older" } else { "a newer" },
                            version_text(i.version)
                        );
                        self.notice(if older { "olderVersion" } else { "newerVersion" }, text, None);
                    }
                }
            }
            Packet::Truck { truck } => self.players[who].truck = truck,
            Packet::Skill { skill } => self.players[who].skill = skill,
            Packet::Location { location } => self.players[who].location = location,
            Packet::Ready { ready } | Packet::Ready0 { ready } => self.players[who].ready = ready != 0,
            Packet::Track { sit, name } => {
                self.game.track = Some(Track { sit: sit.clone(), name: name.clone() });
                self.game.crc = None;
                if !(self.has_track)(&sit) {
                    self.send(Some(from), Packet::NoTrack { name: name.clone() });
                    self.notice("noTrack", format!("You do not have this track: {name}."), None);
                    self.changed();
                } else {
                    let crc = (self.track_crc)(&sit);
                    self.changed();
                    // `trackCrc(sit).then(...)`: applied after the change above.
                    if let Some(crc) = crc {
                        self.game.crc = Some(crc);
                        self.send(Some(from), Packet::Checksum { sit, name, crc });
                        self.changed();
                    }
                }
                return;
            }
            Packet::NoTrack { name } => {
                let text = format!("{} does not have the track {name}.", self.players[who].name);
                self.notice("theyLackTrack", text, None);
                self.players[who].missing_track = true;
            }
            Packet::Checksum { name, crc, .. } => {
                if self.game.crc.is_some_and(|c| c != crc) {
                    let text = format!("{} has a different version of {name}.", self.players[who].name);
                    self.notice("trackVersion", text, None);
                }
                self.players[who].track_crc = Some(crc);
                // A player who lacked the track has installed it since.
                self.players[who].missing_track = false;
            }
            Packet::Laps { laps } => self.game.laps = laps,
            Packet::Weather { weather } => self.game.weather = weather,
            Packet::TeamPlay { on } => {
                self.game.team_play = on != 0;
                let text = if self.game.team_play { "Team Play is Active" } else { "Team Play is Inactive" };
                self.notice("teams", text.into(), None);
            }
            Packet::JoinTeam { team } => {
                self.players[who].team = team;
                let text = format!("{} has joined team {}.", self.players[who].name, u64::from(team) + 1);
                self.notice("joinTeam", text, None);
            }
            Packet::Chat { private, text, flag } => {
                let name = self.players[who].name.clone();
                self.emit(LegacyEvent::Chat(Chat { from, name, text, private: private != 0, priority: flag != 0, quick: false, own: false }));
            }
            Packet::Quick { text } => {
                let name = self.players[who].name.clone();
                self.emit(LegacyEvent::Chat(Chat { from, name, text, private: false, priority: false, quick: true, own: false }));
            }
            Packet::Ridicule { n } => {
                let name = self.players[who].name.clone();
                self.emit(LegacyEvent::Sound(Sound::Ridicule { n, from, name }));
            }
            Packet::Horn { truck } => {
                if self.race.is_some() && truck >= 0 {
                    let vehicle = self.wire_to_vehicle(truck as u32) as i32;
                    self.emit(LegacyEvent::Race(RaceEvent::Horn { vehicle }));
                } else {
                    self.emit(LegacyEvent::Sound(Sound::Horn { from }));
                }
            }
            Packet::Yeehaw { truck } => {
                if self.race.is_some() && truck >= 0 {
                    let vehicle = self.wire_to_vehicle(truck as u32) as i32;
                    self.emit(LegacyEvent::Race(RaceEvent::Yeehaw { vehicle }));
                } else {
                    self.emit(LegacyEvent::Sound(Sound::Yeehaw { from }));
                }
            }
            Packet::Ping { time } => self.send(Some(from), Packet::Pong { time }),
            Packet::Pong { time } => {
                let rtt = ping_ms(time, ping_time(self.now()));
                self.players[who].latency = Some(rtt.round());
            }
            Packet::Exit { code } => {
                if self.race.is_some() {
                    let cp4 = self.cp4();
                    if let Some(r) = self.race.as_mut().filter(|_| cp4 && code == EXIT_CANCELLED) {
                        r.results_cancelled = true;
                    }
                    self.emit(LegacyEvent::HostEnded { code });
                } else {
                    // The host cancelled: everyone is not ready again.
                    for q in &mut self.players {
                        q.ready = false;
                    }
                }
            }
            Packet::Kick => {
                self.end("removed");
                return;
            }
            Packet::Host { dpid } => self.host_id = Some(dpid),
            Packet::ListState { a, .. } => self.game.open = a == 0,
            Packet::Slot { dpid, slot } => {
                if let Some(q) = self.player_mut(dpid) {
                    q.slot = Some(slot);
                }
            }
            Packet::AddPlayer { name, dpid } | Packet::ActivatePlayer { name, dpid, .. } => {
                // The host's player list (14.2): a player not known yet is created, and greeted as on DirectPlay's
                // create player. Over CP3's direct connect this is the only news of the others (14.5).
                if dpid != self.me {
                    let known = self.at(dpid).is_some();
                    let i = self.new_player(dpid, Some(&name));
                    if !name.is_empty() && self.players[i].name.is_empty() {
                        self.players[i].name = name;
                    }
                    if !known {
                        self.greet(dpid);
                    }
                }
            }
            Packet::RemovePlayer { dpid } => {
                if dpid != self.me {
                    self.gone(dpid);
                }
            }
            Packet::Start { sit, laps, weather, race_id } => self.start_race(&sit, laps, i32::from(weather), race_id),
            other => {
                self.race_packet(from, other);
                return;
            }
        }
        self.changed();
    }

    /// `gone(id)`: a player left, by the transport's report or the host's 0x83.
    fn gone(&mut self, id: u32) {
        // This machine's own player is never removed: no transport reports it, and 0x83 for it is ignored.
        if id == self.me {
            return;
        }
        let Some(i) = self.at(id) else { return };
        let p = self.players.remove(i);
        self.profiles.remove(&id);
        // The host's Original Physics is cleared with the host.
        if Some(id) == self.host_id {
            self.game.original_physics = false;
        }
        if let Some(v) = self.race.as_ref().and_then(|r| r.vehicle_of(p.dpid)) {
            self.emit(LegacyEvent::Race(RaceEvent::Gone { vehicle: v }));
        }
        let text = format!("{} has left the game.", p.name);
        self.notice("left", text, Some(p.name));
    }

    // ---- What this player does ----

    /// `setOriginalPhysics(on)`, the host's (CP4 2.0.52.4): sent on every change; a joiner's is the host's.
    pub fn set_original_physics(&mut self, on: bool) -> Result<(), String> {
        self.require_host()?;
        self.game.original_physics = on;
        if self.cp4() {
            self.send(None, Packet::OriginalPhysics { value: i16::from(on) });
        }
        self.changed();
        Ok(())
    }
    /// `sendPenalty(truck, totalMs)`: a Parallel race, this machine's truck's running total, `truck` its vehicle number.
    pub fn send_penalty(&mut self, truck: i32, total_ms: u32) {
        if self.cp4() {
            self.send(None, Packet::ParallelPenalty { truck: truck - 1, total_ms });
        }
    }
    /// `penalties()`: every Parallel penalty total heard, by vehicle number.
    pub fn penalties(&self) -> BTreeMap<i32, u32> {
        self.penalties.clone()
    }
    /// `setLocation(location)`.
    pub fn set_location(&mut self, location: u32) {
        self.local_mut().location = location;
        self.send(None, Packet::Location { location });
        self.changed();
    }
    /// `setReady(ready)`.
    pub fn set_ready(&mut self, ready: bool) {
        self.local_mut().ready = ready;
        self.send(None, Packet::Ready { ready: u8::from(ready) });
        self.changed();
    }
    /// `setTruck(truck)`.
    pub fn set_truck(&mut self, truck: &str) {
        self.local_mut().truck = truck.to_string();
        self.send(None, Packet::Truck { truck: omc_rules::truck_files::trk_twin(truck) });
        self.changed();
    }
    /// `setSkill(skill)`.
    pub fn set_skill(&mut self, skill: u32) {
        self.local_mut().skill = skill;
        self.send(None, Packet::Skill { skill });
        self.changed();
    }
    /// `chat(text, to)`: to everyone, or privately to one player (0x80), 81 characters at most; shown here too.
    pub fn chat(&mut self, text: &str, to: Option<u32>) {
        self.chat_priority(text, to, false);
    }

    pub fn chat_priority(&mut self, text: &str, to: Option<u32>, priority: bool) {
        let t: String = text.chars().take(81).collect();
        self.send(to, Packet::Chat { flag: u8::from(priority), private: u8::from(to.is_some()), text: t.clone() });
        let name = self.local().name.clone();
        self.emit(LegacyEvent::Chat(Chat { from: self.me, name, text: t, private: to.is_some(), priority, quick: false, own: true }));
    }
    /// `quick(text)`: a quick message (0x0d, the game's `<<1>> says "<<2>>"`), 43 characters at most; shown here too.
    pub fn quick(&mut self, text: &str) {
        let t: String = text.chars().take(43).collect();
        self.send(None, Packet::Quick { text: t.clone() });
        let name = self.local().name.clone();
        self.emit(LegacyEvent::Chat(Chat { from: self.me, name, text: t, private: false, priority: false, quick: true, own: true }));
    }
    /// `canTeamChat()`: never in a classic game.
    pub fn can_team_chat(&self) -> bool {
        false
    }
    /// `ridicule(n)`.
    pub fn ridicule(&mut self, n: u32) {
        self.send(None, Packet::Ridicule { n });
    }
    /// `horn()`, outside a race.
    pub fn horn(&mut self) {
        self.send(None, Packet::Horn { truck: -1 });
    }
    /// `yeehaw()`, outside a race.
    pub fn yeehaw(&mut self) {
        self.send(None, Packet::Yeehaw { truck: -1 });
    }
    /// `joinTeam(team)`.
    pub fn join_team(&mut self, team: u32) {
        self.local_mut().team = team;
        self.send(None, Packet::JoinTeam { team });
        self.changed();
    }

    // ---- The host's settings ----

    fn require_host(&self) -> Result<(), String> {
        if self.is_host() { Ok(()) } else { Err("Only the host can do that.".into()) }
    }
    /// `setTrack(track)`: its checksum (-1 when it fails), then 0x12 to everyone.
    pub fn set_track(&mut self, sit: &str, name: &str) -> Result<(), String> {
        self.require_host()?;
        self.game.track = Some(Track { sit: sit.to_string(), name: name.to_string() });
        self.game.crc = Some((self.track_crc)(sit).unwrap_or(u32::MAX));
        for p in &mut self.players {
            p.missing_track = false;
            p.track_crc = None;
        }
        self.send(None, Packet::Track { sit: sit.to_string(), name: name.to_string() });
        self.changed();
        Ok(())
    }
    /// Archives changed: a guest looks for the host's track again and says when it has it now, 0x25 (`recheckTrack`).
    pub fn recheck_track(&mut self) {
        let (Some(track), Some(host)) = (self.game.track.clone(), self.host_id) else { return };
        if self.is_host() || self.game.crc.is_some() || !(self.has_track)(&track.sit) {
            return;
        }
        if let Some(crc) = (self.track_crc)(&track.sit) {
            self.game.crc = Some(crc);
            self.send(Some(host), Packet::Checksum { sit: track.sit, name: track.name, crc });
            self.changed();
        }
    }
    /// `setLaps(laps)`.
    pub fn set_laps(&mut self, laps: i16) -> Result<(), String> {
        self.require_host()?;
        self.game.laps = laps;
        self.send(None, Packet::Laps { laps });
        self.changed();
        Ok(())
    }
    /// `setWeather(weather)`: -1 for Random.
    pub fn set_weather(&mut self, weather: i32) -> Result<(), String> {
        self.require_host()?;
        // The game has a number for each weather and each time of day, not for both at once: the weather goes.
        let weather = crate::room_session::sent_weather(weather);
        self.game.weather = weather;
        self.send(None, Packet::Weather { weather });
        self.changed();
        Ok(())
    }
    /// `setTeamPlay(on)`.
    pub fn set_team_play(&mut self, on: bool) -> Result<(), String> {
        self.require_host()?;
        self.game.team_play = on;
        self.send(None, Packet::TeamPlay { on: u8::from(on) });
        self.changed();
        Ok(())
    }
    /// `kick(dpid)`.
    pub fn kick(&mut self, dpid: u32) -> Result<(), String> {
        self.require_host()?;
        self.send(Some(dpid), Packet::Kick);
        Ok(())
    }
    /// `addComputer()`: computer opponents are not offered in a classic game (how the game announces them is not
    /// known; 0x81 and 0x82 are the host's list of every player, 14.2).
    pub fn add_computer(&mut self) -> Option<u32> {
        None
    }
    /// `canStart()`: the host, a track, and every human ready and not lacking it.
    pub fn can_start(&self) -> bool {
        self.is_host() && self.game.track.is_some() && self.players.iter().all(|p| p.local || p.computer || (p.ready && !p.missing_track))
    }

    /// `start({ weather, resolveWeather })` (host): shuffle the list (5n random swaps), close it, give every player its
    /// slot (its grid place and vehicle number), then 0x14 with Random weather resolved by `resolve_weather` (from the
    /// track's allowed weathers). `weather` is the game's when `None`.
    pub fn start(&mut self, weather: Option<i32>, resolve_weather: impl FnOnce() -> i32) -> Result<(), String> {
        self.require_host()?;
        let Some(track) = self.game.track.clone() else { return Err("Choose a track first.".into()) };
        let n = self.players.len();
        let mut order: Vec<usize> = (0..n).collect();
        for _ in 0..5 * n {
            let i = ((self.random)() * n as f64).floor() as usize;
            let j = ((self.random)() * n as f64).floor() as usize;
            order.swap(i.min(n - 1), j.min(n - 1));
        }
        self.send(None, Packet::ListState { a: 1, b: 0, c: 0 });
        for (k, &i) in order.iter().enumerate() {
            let slot = (k + 1) as u16;
            self.players[i].slot = Some(slot);
            let dpid = self.players[i].dpid;
            self.send(None, Packet::Slot { dpid, slot });
        }
        let weather = weather.unwrap_or(self.game.weather);
        let resolved = if weather < 0 { resolve_weather() } else { weather };
        // A CP4 host's race id (CP4_EXE_ANALYSIS.md 9, FUN_1401f32b0): GetTickCount() ^ (id << 20) | 1, odd, never 0.
        let race_id = (self.send_profile() == Profile::Cp4).then(|| ((self.now().floor() as i64 as u32) ^ self.me.wrapping_shl(20)) | 1);
        // CP4 2.0.52.4: the host's Original Physics again just before the start.
        if self.cp4() {
            let value = i16::from(self.game.original_physics);
            self.send(None, Packet::OriginalPhysics { value });
        }
        let laps = self.game.laps;
        self.send(None, Packet::Start { sit: track.sit.clone(), laps, weather: resolved as i16, race_id });
        self.start_race(&track.sit, laps, resolved, race_id);
        Ok(())
    }

    /// `startRace`: this machine races; the entrants are the seated players by slot.
    fn start_race(&mut self, sit: &str, laps: i16, weather: i32, race_id: Option<u32>) {
        self.local_mut().location = location::RACING;
        let mut seated: Vec<&LegacyPlayer> = self.players.iter().filter(|p| p.slot.is_some()).collect();
        seated.sort_by_key(|p| p.slot);
        let entrants: Vec<Entrant> = seated
            .iter()
            .map(|p| Entrant {
                dpid: p.dpid,
                vehicle: u32::from(p.slot.unwrap_or(0)),
                name: p.name.clone(),
                truck: p.truck.clone(),
                computer: p.computer,
                local: p.local,
            })
            .collect();
        self.race = Some(RaceLink {
            entrants: entrants.clone(),
            race_id,
            results: Vec::new(),
            tick_start: self.now(),
            sent_poses: HashMap::new(),
            released: None,
            loaded_from: HashSet::new(),
            barrier: None,
            results_cancelled: false,
        });
        let start = StartInfo { sit: sit.to_string(), track: self.game.track.clone(), laps, weather, entrants, host: self.is_host() };
        self.emit(LegacyEvent::Start(start));
    }

    // ---- In the race ----

    /// `race.packet(from, p)`: a packet from another machine during the race.
    fn race_packet(&mut self, from: u32, p: Packet) {
        if self.race.is_none() {
            return;
        }
        match p {
            Packet::Barrier { code } => {
                if let Some(q) = self.player_mut(from) {
                    q.barrier = code;
                }
            }
            Packet::Positions { positions } => {
                let mut out = [[0.0; 3]; 9];
                // CP4's 0x17 is by truck index (index 0 the truck in slot 1); ours by vehicle number, index 0 unused.
                let skip = usize::from(self.cp4());
                for (o, p) in out.iter_mut().skip(skip).zip(positions) {
                    *o = [f64::from(p[0]), f64::from(p[1]), f64::from(p[2])];
                }
                self.emit(LegacyEvent::Race(RaceEvent::Positions(out)));
            }
            Packet::Go { .. } => self.emit(LegacyEvent::Race(RaceEvent::Go)),
            Packet::State(sp) => {
                // The packet's own pose is the newest; its sender's tick and older poses go with it.
                let mut state = state_from_packet(&sp, self.profile_of(from));
                state.vehicle = self.wire_to_vehicle(u32::from(state.vehicle)) as u8;
                self.emit(LegacyEvent::Race(RaceEvent::State { state, sender: from }));
            }
            Packet::Progress { truck, segments, total } => {
                self.emit(LegacyEvent::Race(RaceEvent::Progress { vehicle: truck.wrapping_add(1), segments, total: f64::from(total) }));
            }
            Packet::Collision { target, source, linear, angular } => {
                let rtt = self.player(from).and_then(|q| q.latency).unwrap_or(0.0) / 1000.0;
                let f = |v: [f32; 3]| [f64::from(v[0]), f64::from(v[1]), f64::from(v[2])];
                self.emit(LegacyEvent::Race(RaceEvent::Collision {
                    vehicle: source.wrapping_add(1),
                    target: target.wrapping_add(1),
                    linear: f(linear),
                    angular: f(angular),
                    rtt,
                }));
            }
            Packet::RaceRelease { race_id } => {
                let Some(r) = self.race.as_mut() else { return };
                if r.id().is_some_and(|id| id == race_id) {
                    r.released = Some(race_id);
                    if matches!(r.barrier, Some(Barrier::ClientLoad { .. })) {
                        self.client_load_done(true);
                    }
                }
            }
            Packet::RaceLoaded { race_id } => {
                let is_host = self.is_host();
                let Some(r) = self.race.as_mut() else { return };
                if r.id() != Some(race_id) {
                    return;
                }
                r.loaded_from.insert(from);
                if is_host && r.released == Some(race_id) {
                    self.send(Some(from), Packet::RaceRelease { race_id });
                }
            }
            // The checkpoint just crossed (the packet's field keeps its old name, `next`).
            Packet::Split { truck, next, split } => {
                let vehicle = self.wire_to_vehicle(truck);
                self.emit(LegacyEvent::Race(RaceEvent::Split { vehicle, crossed: next, split: f64::from(split) }));
            }
            Packet::Damage { vehicle, code } => {
                let vehicle = self.wire_to_vehicle(vehicle);
                self.emit(LegacyEvent::Race(RaceEvent::Damage { vehicle, code }));
            }
            Packet::Lights { vehicle, lamps } => {
                let vehicle = self.wire_to_vehicle(vehicle);
                self.emit(LegacyEvent::Race(RaceEvent::Lights { vehicle, lamps }));
            }
            Packet::Gone => {
                if let Some(v) = self.race.as_ref().and_then(|r| r.vehicle_of(from)) {
                    self.emit(LegacyEvent::Race(RaceEvent::Gone { vehicle: v }));
                }
            }
            Packet::RaceResult { code, laps_led, laps, total, best } => {
                if let Some(r) = self.race.as_mut() {
                    let result = RaceResult { code, laps_led, laps, total, best };
                    match r.results.iter_mut().find(|(d, _)| *d == from) {
                        Some(e) => e.1 = result,
                        None => r.results.push((from, result)),
                    }
                }
                if let Some(q) = self.player_mut(from) {
                    q.barrier = code;
                }
            }
            _ => {}
        }
    }

    /// The humans racing on other machines (`humans()` in the barriers).
    fn racing_humans(&self) -> Vec<(u32, String)> {
        let Some(r) = self.race.as_ref() else { return Vec::new() };
        self.players.iter().filter(|p| !p.local && !p.computer && r.has(p.dpid)).map(|p| (p.dpid, p.name.clone())).collect()
    }

    /// `outgoingState(e)`: the 0x02 fields for an outgoing state in the profile we send.
    fn outgoing_state(&mut self, e: &TruckState) -> packets::StatePacket {
        let prof = self.send_profile();
        if prof == Profile::Retail {
            return state_fields(e, prof);
        }
        let now = self.now();
        let Some(r) = self.race.as_mut() else { return state_fields(e, prof) };
        // The simulation's own tick when it gives one (a CP4 room: the tick its pose belongs to), else the clock's.
        let tick = match e.tick {
            Some(t) if t > 0 => t,
            _ => ((now - r.tick_start) / (CP_TICK_S * 1000.0)).floor() as u32 + 1,
        };
        let ring = r.sent_poses.entry(u32::from(e.vehicle)).or_default();
        // Newest first: the first two sent before this tick and less than 256 ticks old.
        let fit: Vec<&SentPose> = ring.iter().filter(|q| q.tick < tick && tick - q.tick < POSE_MAX_AGE).collect();
        let poses: Vec<OlderPose> = fit[fit.len().saturating_sub(CP4_MAX_POSES)..]
            .iter()
            .rev()
            .map(|q| OlderPose { age: (tick - q.tick) as u8, pos: q.pos, euler: q.euler })
            .collect();
        ring.push_back(SentPose { tick, pos: e.pos, euler: e.euler });
        if ring.len() > POSE_RING {
            ring.pop_front();
        }
        state_fields(&TruckState { tick: Some(tick), poses: Some(poses), ..e.clone() }, prof)
    }

    // ---- Barriers (the JavaScript's setIntervals) ----

    fn run_barrier(&mut self) {
        let now = self.now();
        let due = match self.race.as_ref().and_then(|r| r.barrier.as_ref()) {
            Some(Barrier::Wait { next, .. } | Barrier::HostLoad { next, .. } | Barrier::ClientLoad { next, .. } | Barrier::Results { next, .. }) => now >= *next,
            None => false,
        };
        if due {
            self.barrier_tick();
        }
    }

    /// One tick of the barrier running: who is missing, then done or the next look.
    fn barrier_tick(&mut self) {
        let now = self.now();
        let Some(r) = self.race.as_mut() else { return };
        match r.barrier {
            Some(Barrier::Wait { code, deadline, .. }) => {
                let waiting: Vec<String> = {
                    let humans = self.racing_humans();
                    humans.into_iter().filter(|(d, _)| self.player(*d).is_some_and(|p| p.barrier != code)).map(|(_, n)| n).collect()
                };
                self.emit(LegacyEvent::Waiting { code: WaitCode::Barrier(code), left: waiting.clone() });
                if waiting.is_empty() || now >= deadline || self.closed {
                    self.set_barrier(None);
                    self.released(BarrierOutcome { complete: waiting.is_empty(), missing: waiting });
                    return;
                }
                self.send(None, Packet::Barrier { code });
                self.set_next(now + BARRIER_EVERY_MS);
            }
            Some(Barrier::HostLoad { deadline, .. }) => {
                let loaded = r.loaded_from.clone();
                let waiting: Vec<String> = self.racing_humans().into_iter().filter(|(d, _)| !loaded.contains(d)).map(|(_, n)| n).collect();
                self.emit(LegacyEvent::Waiting { code: WaitCode::Loaded, left: waiting.clone() });
                if waiting.is_empty() || now >= deadline || self.closed {
                    self.set_barrier(None);
                    let race_id = self.race.as_ref().and_then(|r| r.race_id).unwrap_or(0);
                    if let Some(r) = self.race.as_mut() {
                        r.released = Some(race_id);
                    }
                    self.send(None, Packet::RaceRelease { race_id });
                    self.after_load(BarrierOutcome { complete: waiting.is_empty(), missing: waiting });
                    return;
                }
                self.set_next(now + LOAD_EVERY_MS);
            }
            Some(Barrier::ClientLoad { deadline, .. }) => {
                if r.released.is_some() && r.released == r.id() {
                    return self.client_load_done(true);
                }
                let host = self.host_id.and_then(|h| self.player(h)).map(|p| p.name.clone());
                if self.closed || self.is_host() || host.is_none() || now >= deadline {
                    return self.client_load_done(false);
                }
                self.emit(LegacyEvent::Waiting { code: WaitCode::Release, left: vec![host.unwrap_or_default()] });
                self.set_next(now + LOAD_EVERY_MS);
            }
            Some(Barrier::Results { result, deadline, .. }) => {
                let have: HashSet<u32> = r.results.iter().map(|(d, _)| *d).collect();
                let cancelled = r.results_cancelled;
                // Cancelled (the host's 0x0e 9) or closed: done, and nothing more is sent.
                let mut done = self.closed || cancelled;
                if !done {
                    let missing: Vec<String> =
                        self.racing_humans().into_iter().filter(|(d, _)| !have.contains(d)).map(|(_, n)| n).collect();
                    done = missing.is_empty() || now >= deadline;
                    self.emit(LegacyEvent::Waiting { code: WaitCode::Barrier(BARRIER_RESULTS), left: missing });
                    // Sent on every tick, the first at once, even when every other result came before the wait: the
                    // tick on which the last one is in is the last copy (reply_to_kmaster_online_rooms_7.md 1b).
                    self.send(
                        None,
                        Packet::RaceResult { code: result.code, laps_led: result.laps_led, laps: result.laps, total: result.total, best: result.best },
                    );
                }
                if done {
                    self.set_barrier(None);
                    let r = self.race.as_ref();
                    let by_vehicle: Vec<(u32, RaceResult)> = r
                        .map(|r| r.results.iter().filter_map(|(d, res)| r.vehicle_of(*d).map(|v| (v, *res))).collect())
                        .unwrap_or_default();
                    self.emit(LegacyEvent::Results { by_vehicle, cancelled });
                    return;
                }
                self.set_next(now + BARRIER_EVERY_MS);
            }
            None => {}
        }
    }
    fn set_barrier(&mut self, b: Option<Barrier>) {
        if let Some(r) = self.race.as_mut() {
            r.barrier = b;
        }
    }
    fn set_next(&mut self, at: f64) {
        if let Some(Barrier::Wait { next, .. } | Barrier::HostLoad { next, .. } | Barrier::ClientLoad { next, .. } | Barrier::Results { next, .. }) =
            self.race.as_mut().and_then(|r| r.barrier.as_mut())
        {
            *next = at;
        }
    }
    /// `loadBarrier`'s `done(complete)`.
    fn client_load_done(&mut self, complete: bool) {
        self.set_barrier(None);
        let missing = if complete {
            Vec::new()
        } else {
            vec![self.host_id.and_then(|h| self.player(h)).map(|p| p.name.clone()).unwrap_or_default()]
        };
        self.after_load(BarrierOutcome { complete, missing });
    }
    /// After CP4's load barrier, `sync()` still sends our 0x15 `sync` once, for a host that waits for it.
    fn after_load(&mut self, r: BarrierOutcome) {
        self.local_mut().barrier = BARRIER_SYNC;
        self.send(None, Packet::Barrier { code: BARRIER_SYNC });
        self.released(r);
    }
    /// The race released: everyone hears we are racing (0x11 9). A CP4 machine sends it at its race start and waits at
    /// the first finish for every truck racing (reply_to_kmaster_online_rooms_7.md 1d); the location goes again after
    /// the race (`finish`).
    fn released(&mut self, r: BarrierOutcome) {
        self.local_mut().location = location::RACING;
        self.send(None, Packet::Location { location: location::RACING });
        self.emit(LegacyEvent::Synced(r));
    }

    // ---- Upkeep ----

    /// `update()`, called every frame or so: the transport's events, the lobby's ping of the next human every 5 s for
    /// the Latency column, and the race's barriers. Returns everything since the last call, oldest first.
    pub fn update(&mut self) -> Vec<LegacyEvent> {
        for e in self.t.poll() {
            // Once the session ended its listeners are gone (`off`).
            if !self.closed {
                self.on_transport(e);
            }
        }
        let now = self.now();
        if !self.closed && self.race.is_none() && now - self.last_ping >= PING_EVERY_MS {
            self.last_ping = now;
            let humans: Vec<u32> = self.players.iter().filter(|p| !p.local && !p.computer).map(|p| p.dpid).collect();
            if !humans.is_empty() {
                let p = humans[self.ping_turn % humans.len()];
                self.ping_turn += 1;
                self.send(Some(p), Packet::Ping { time: ping_time(now) });
            }
        }
        self.run_barrier();
        std::mem::take(&mut self.events)
    }

    /// `end(reason)`.
    fn end(&mut self, reason: &str) {
        if self.closed {
            return;
        }
        self.closed = true;
        self.emit(LegacyEvent::Left { reason: reason.to_string() });
    }

    /// `leave()`: in a race our truck goes to the autopilot everywhere (0x1c), then the transport closes.
    pub fn leave(&mut self) {
        if self.race.is_some() {
            self.send(None, Packet::Gone);
        }
        self.end("left");
        self.t.close();
    }

    /// `state()`.
    pub fn state(&self) -> LegacyState {
        LegacyState {
            self_id: self.me,
            host_id: self.host_id,
            is_host: self.is_host(),
            game: self.game.clone(),
            players: self.players.iter().map(|p| LegacyPlayer { is_host: Some(p.dpid) == self.host_id, ..p.clone() }).collect(),
            racing: self.race.is_some(),
            can_start: self.can_start(),
        }
    }

    /// The transport's id for this machine.
    pub fn self_id(&self) -> PeerId {
        self.me
    }

    /// `raceLink()`: the race's network side once the race starts.
    pub fn race_link(&mut self) -> Option<RaceLinkMut<'_>> {
        if self.race.is_some() { Some(RaceLinkMut { s: self }) } else { None }
    }
}

/// The race's network side for the race screen: barriers, start positions, every truck's packets in and out,
/// results. JS: the object `createRaceLink` returns; its events come from [`LegacySession::update`].
pub struct RaceLinkMut<'a> {
    s: &'a mut LegacySession,
}

impl RaceLinkMut<'_> {
    fn r(&self) -> &RaceLink {
        self.s.race.as_ref().expect("a race link only while racing")
    }
    /// `entrants`.
    pub fn entrants(&self) -> Vec<Entrant> {
        self.r().entrants.clone()
    }
    /// `isHost()`: whether this machine is the host now.
    pub fn is_host(&self) -> bool {
        self.s.is_host()
    }
    /// `raceId`: the CP4 race's id (from its 0x14), or `None`.
    pub fn race_id(&self) -> Option<u32> {
        self.r().race_id
    }
    /// `sync()`: wait for everyone to have loaded (the `sync` barrier). In a CP4 session the post-load barrier stands in
    /// for it (CP4's race loop skips the sync barrier when it ran, INFERRED, CP4_EXE_ANALYSIS.md 9); our 0x15 `sync`
    /// still goes once. Ends with [`LegacyEvent::Synced`].
    pub fn sync(&mut self) {
        let s = &mut *self.s;
        let now = s.now();
        let race_id = s.race.as_ref().and_then(|r| r.id());
        match race_id {
            Some(race_id) if s.send_profile() == Profile::Cp4 => {
                s.send(None, Packet::RaceLoaded { race_id });
                let b = if s.is_host() {
                    Barrier::HostLoad { deadline: now + SYNC_WAIT_S * 1000.0, next: now }
                } else {
                    Barrier::ClientLoad { deadline: now + RELEASE_WAIT_S * 1000.0, next: now }
                };
                s.set_barrier(Some(b));
            }
            _ => {
                s.local_mut().barrier = BARRIER_SYNC;
                s.set_barrier(Some(Barrier::Wait { code: BARRIER_SYNC, deadline: now + SYNC_WAIT_S * 1000.0, next: now }));
            }
        }
        s.barrier_tick();
    }
    /// `sendPositions(positions)`: the host's start positions, by vehicle number (0x17; index 0 unused, on CP4's wire
    /// truck index 0 is slot 1).
    // CP4 indexes 0x17 by the 0-based truck index (index 0 the truck in slot 1, the rest zero; CP4's developers,
    // reply_to_kmaster_online_rooms_6.md); ours are by vehicle number, index 0 unused.
    pub fn send_positions(&mut self, positions: [[f64; 3]; 9]) {
        if self.s.is_host() {
            let mut positions = positions;
            if self.s.cp4() {
                positions.rotate_left(1);
                positions[8] = [0.0; 3];
            }
            let p = positions.map(|v| [v[0] as f32, v[1] as f32, v[2] as f32]);
            self.s.send(None, Packet::Positions { positions: p });
        }
    }
    /// `outgoing(e)`: one of this machine's race events, as the game's packet.
    pub fn outgoing(&mut self, e: RaceOut) {
        let s = &mut *self.s;
        let cp4 = s.cp4();
        let packet = match e {
            RaceOut::State(st) => {
                let mut f = s.outgoing_state(&st);
                f.vehicle = s.vehicle_to_wire(u32::from(st.vehicle)) as u8;
                Packet::State(f)
            }
            // 0x0b's checkpoint is the one just crossed, sent before the index advances (MONSTER.EXE's checkpoint pass,
            // 0x485af0, sends `nextcheckpoint` +0xfa8 before advancing it, MONSTER_EXE_ANALYSIS.md 14.2; CP4's developers,
            // reply_to_kmaster_online_rooms_7.md 1a).
            RaceOut::Split { vehicle, crossed, split } => Packet::Split { truck: s.vehicle_to_wire(vehicle), next: crossed, split },
            RaceOut::Damage { vehicle, code } => Packet::Damage { vehicle: s.vehicle_to_wire(vehicle), code },
            RaceOut::Lights { vehicle, lamps } => Packet::Lights { vehicle: s.vehicle_to_wire(vehicle), lamps },
            RaceOut::Horn { vehicle } => Packet::Horn { truck: s.vehicle_to_wire(vehicle as u32) as i32 },
            RaceOut::Yeehaw { vehicle } => Packet::Yeehaw { truck: s.vehicle_to_wire(vehicle as u32) as i32 },
            RaceOut::Go => Packet::Go { zero: 0 },
            RaceOut::Gone => Packet::Gone,
            // CP4 (CP4_EXE_ANALYSIS.md 18.1, 18.3): trucks by their 0-based index, the vehicle number less one.
            RaceOut::Progress { vehicle, segments, total } if cp4 => Packet::Progress { truck: vehicle.wrapping_sub(1), segments, total },
            RaceOut::Collision { vehicle, target, linear, angular } if cp4 => {
                Packet::Collision { target: target.wrapping_sub(1), source: vehicle.wrapping_sub(1), linear, angular }
            }
            RaceOut::Progress { .. } | RaceOut::Collision { .. } => return,
        };
        s.send(None, packet);
    }
    /// `incoming(e)`: an event straight to the race's listeners.
    pub fn incoming(&mut self, e: RaceEvent) {
        self.s.emit(LegacyEvent::Race(e));
    }
    /// `exchangeResults(mine)`: the results barrier, ours (0x18 'rslt') sent once a second until every machine's own
    /// came, then one last copy; up to 30 s. A 0x18 that came before the wait counts, and ours goes at least once, so a
    /// machine that finished first and waits on us hears from us. Cancelled by the host's 0x0e 9 (CP4), nothing more is
    /// sent. Ends with [`LegacyEvent::Results`].
    pub fn exchange_results(&mut self, mine: MyResult) {
        let s = &mut *self.s;
        let result = RaceResult { code: BARRIER_RESULTS, laps_led: mine.laps_led, laps: mine.laps, total: mine.total, best: mine.best };
        s.local_mut().barrier = BARRIER_RESULTS;
        let now = s.now();
        s.set_barrier(Some(Barrier::Results { result, deadline: now + RESULTS_WAIT_S * 1000.0, next: now }));
        s.barrier_tick();
    }
    /// `leave()`: leave the race early; our truck goes to the autopilot everywhere (0x1c).
    pub fn leave(&mut self) {
        self.s.send(None, Packet::Gone);
    }
    /// `finish(code)`: the race is over for this machine, back to the lobby (the host also tells the others, 0x0e).
    pub fn finish(self, code: u32) {
        let s = self.s;
        s.set_barrier(None);
        if s.is_host() {
            s.send(None, Packet::Exit { code });
        }
        s.race = None;
        let l = s.local_mut();
        l.location = location::RESULTS;
        l.ready = false;
        for p in &mut s.players {
            p.slot = None;
            p.barrier = 0;
        }
        s.send(None, Packet::Location { location: location::RESULTS });
        s.changed();
    }
}

#[cfg(test)]
mod tests;
