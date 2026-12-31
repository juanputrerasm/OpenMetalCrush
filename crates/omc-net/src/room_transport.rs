//! The connection to an OpenMTM2 room server (OpenMTM2 Server's openmtm2d), ported from OpenMTM2
//! `src/net/room-transport.js` (docs/MULTIPLAYER.md; the protocol is the server project's docs/PROTOCOL.md).
//!
//! ```text
//!     let (server, mut events) = connect_rooms(RoomOptions::new("rooms.example.org", "Juan", product::NAME))?;
//!     let info = events.wait_connected(Duration::from_secs(10))?;          // or watch for ServerEvent::Connected
//!     let id = server.list();                                            // a request: its answer is a Reply { id }
//!     let rooms = parse_rooms(&events.wait_reply(id, Duration::from_secs(10))?);
//! ```
//!
//! Where the JS returns promises and calls listeners (`request` resolving, `on(type, fn)`), a [`RoomClient`] queues
//! [`ServerEvent`]s: every [`Subscription`] made with [`RoomClient::subscribe`] gets each event from the moment it was
//! made, as each JS listener hears every message. A request returns its id at once; its answer comes as
//! [`ServerEvent::Reply`] with that id (a `ping` made with [`RoomClient::ping`] as [`ServerEvent::Pinged`]).
//!
//! Threading: each connection runs on its own thread ("omc-rooms") with a single-threaded tokio runtime that owns the
//! socket; [`RoomClient`] is a cheap handle (`Clone`, `Send`, `Sync`) that hands frames to it over a channel, and the
//! thread fans what arrives out to the subscriptions. The thread ends when the socket closes or when every handle is
//! dropped (it then closes with 1000, as `close()` does).

use mtmnet::room::{self, StateFrame, ROOM_PATH, ROOM_PROTOCOL};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The default port of openmtm2d (`ROOM_PORT`).
pub const ROOM_PORT: u16 = 47660;
/// A ping this often while connected, so the server knows we are still here (`KEEPALIVE_MS`): it drops a member
/// silent for 2 minutes (its `idleTimeoutS`), and a Cloudflare Worker has no other way to tell a dead connection.
pub const KEEPALIVE_MS: u64 = 15000;

/// A clock in milliseconds (`now`, `Date.now()` by default): injected so tests run without real time.
pub type Clock = Arc<dyn Fn() -> f64 + Send + Sync>;

/// The wall clock in ms since 1970, as `Date.now()`.
pub fn system_clock() -> Clock {
    Arc::new(|| std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64() * 1000.0))
}

// ---- Errors ----

/// A failed request or connection: the server's error `code` (PROTOCOL.md, `ErrorCode::as_str`), when the server
/// gave one, and the text to show (the JS `Error` with its `code`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoomError {
    pub code: Option<String>,
    pub message: String,
}

impl RoomError {
    pub fn new(message: impl Into<String>) -> RoomError {
        RoomError { code: None, message: message.into() }
    }
    /// The code as the protocol's enum, when it is one.
    pub fn kind(&self) -> Option<room::ErrorCode> {
        self.code.as_deref().and_then(room::ErrorCode::parse)
    }
}

impl fmt::Display for RoomError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for RoomError {}

/// Why the connection closed, for a WebSocket close code (`ws.onclose`).
pub fn close_reason(code: u16) -> &'static str {
    match code {
        room::close::BANNED => "This address is banned from the server.",
        room::close::PROTOCOL => "The server speaks another version of the room protocol.",
        room::close::KICKED => "You were removed from the server.",
        room::close::IDLE => "The server stopped hearing from this computer and closed the connection.",
        1001 => "The server shut down.",
        _ => "The connection to the server was lost.",
    }
}

// ---- The address ----

fn starts_with_ci(s: &str, prefix: &str) -> bool {
    s.len() >= prefix.len() && s.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
}

/// `^\d+\.\d+\.\d+\.\d+$`
fn dotted_quad(host: &str) -> bool {
    let parts: Vec<&str> = host.split('.').collect();
    parts.len() == 4 && parts.iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

/// The host part of `rest` (after `ws://`) as `(\[[^\]]+\]|[^/:]+)` takes it, each way the alternation can.
fn host_parts(rest: &str) -> [Option<usize>; 2] {
    let bracket = rest.strip_prefix('[').and_then(|r| r.find(']')).filter(|&i| i >= 1).map(|i| i + 2);
    let plain = rest.find(['/', ':']).unwrap_or(rest.len());
    [bracket, (plain > 0).then_some(plain)]
}

/// The WebSocket address for what a player typed (`roomServerUrl`): "rooms.example.org" is
/// wss://rooms.example.org/play; this computer and plain addresses on a home network use ws://, with the server's own
/// port when none is given.
pub fn room_server_url(text: &str) -> Result<String, RoomError> {
    let mut s = text.trim().to_string();
    if s.is_empty() {
        return Err(RoomError::new("Type the server's address."));
    }
    if starts_with_ci(&s, "http://") || starts_with_ci(&s, "https://") {
        s = format!("ws{}", &s[4..]);
    }
    if !(starts_with_ci(&s, "ws://") || starts_with_ci(&s, "wss://")) {
        let host = s.split(['/', ':']).next().unwrap_or("");
        let plain = host == "localhost" || dotted_quad(host) || host.starts_with('[');
        s = format!("{}://{}", if plain { "ws" } else { "wss" }, s);
        if plain {
            let rest = &s[5..];
            let has_port = host_parts(rest).iter().flatten().any(|&end| {
                let after = &rest[end..];
                after.starts_with(':') && after[1..].starts_with(|c: char| c.is_ascii_digit())
            });
            if !has_port {
                if let Some(end) = host_parts(rest).into_iter().flatten().next() {
                    s = format!("ws://{}:{ROOM_PORT}{}", &rest[..end], &rest[end..]);
                }
            }
        }
    }
    let mut url = url::Url::parse(&s).map_err(|e| RoomError::new(format!("Invalid URL: {e}")))?;
    if url.path() == "/" || url.path().is_empty() {
        url.set_path(ROOM_PATH);
    }
    Ok(url.to_string())
}

// ---- What the server says ----

/// `hello`'s answer (`server.info`): `you: { id }`, `server: { name, motd, version }`, `limits`, `features`, `relay`.
#[derive(Clone, Debug, PartialEq)]
pub struct HelloInfo {
    /// `you.id`: this client's member id, 1 to 65535.
    pub you: u32,
    pub server_name: String,
    pub motd: String,
    pub version: String,
    pub limits: Value,
    pub features: Vec<String>,
    /// The relay's limits (`relay: { tag, header, maxPayload, ... }`), when the server has relay rooms.
    pub relay: Option<Value>,
    /// The whole answer.
    pub raw: Value,
}

impl HelloInfo {
    /// From `hello`'s result message.
    pub fn from_value(v: &Value) -> HelloInfo {
        let text = |x: &Value| x.as_str().map(str::to_string).unwrap_or_default();
        HelloInfo {
            you: v["you"]["id"].as_u64().unwrap_or(0) as u32,
            server_name: text(&v["server"]["name"]),
            motd: text(&v["server"]["motd"]),
            version: text(&v["server"]["version"]),
            limits: v.get("limits").cloned().unwrap_or(Value::Null),
            features: v["features"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default(),
            relay: v.get("relay").filter(|r| !r.is_null()).cloned(),
            raw: v.clone(),
        }
    }
    /// Whether `features` lists `name` (`teamChat`, `classic`, `cp3-relay/1`, ...).
    pub fn has_feature(&self, name: &str) -> bool {
        self.features.iter().any(|f| f == name)
    }
}

/// A member's track report (`content: { sit, crc }`), `crc` -1 when it lacks the track.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Content {
    #[serde(default)]
    pub sit: String,
    #[serde(default)]
    pub crc: i64,
}

/// A member of a room (PROTOCOL.md "A member"). Fields the server left out are `None`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Member {
    pub id: u32,
    pub name: String,
    pub client: Option<String>,
    pub truck: Option<String>,
    pub truck_crc: Option<i64>,
    pub skill: Option<i32>,
    pub location: Option<i32>,
    pub ready: bool,
    pub team: Option<i32>,
    /// The lane picked for the next pass of a drag weekend: 0 left, 1 right, -1 none.
    pub lane: Option<i32>,
    pub latency: Option<f64>,
    pub content: Option<Content>,
    pub classic: bool,
    pub caps: Vec<String>,
}

/// The room's track setting (`settings.track`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TrackSetting {
    pub sit: String,
    pub name: String,
    pub crc: i64,
}

/// The owner's settings (`room.settings`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub track: Option<TrackSetting>,
    pub laps: i32,
    pub weather: i32,
    pub mode: String,
    pub computers: i32,
    pub damage: bool,
    pub collisions: bool,
    pub wheels: bool,
    /// Kept as sent: the session takes it only when it is a whole number (`Number.isInteger`).
    pub wheels_repair_s: Option<Value>,
    pub rules: Option<Value>,
    /// The room's drag weekend (`omc_rules::net_weekend`), `{}` for none.
    pub weekend: Option<Value>,
}

impl Default for Settings {
    /// A new room's settings on the server.
    fn default() -> Settings {
        Settings {
            track: None,
            laps: 3,
            weather: 0,
            mode: String::new(),
            computers: 0,
            damage: true,
            collisions: true,
            wheels: false,
            wheels_repair_s: Some(json!(8)),
            rules: Some(json!({})),
            weekend: Some(json!({})),
        }
    }
}

/// A room (PROTOCOL.md "A room"), as `create`, `join` and `room` give it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Room {
    pub code: String,
    pub name: String,
    /// 0 while the test room is empty.
    pub owner: u32,
    pub locked: bool,
    pub public: bool,
    pub max_players: u32,
    pub state: String,
    pub classic: bool,
    pub relay: bool,
    pub test: bool,
    pub settings: Settings,
    pub members: Vec<Member>,
    pub race: Option<Value>,
}

/// A room in the list (`list`'s `rooms`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RoomSummary {
    pub code: String,
    pub name: String,
    pub players: u32,
    pub max_players: u32,
    pub locked: bool,
    pub state: String,
    pub classic: bool,
    pub relay: bool,
    pub test: bool,
    pub track: Option<TrackRef>,
    pub mode: String,
    /// The owner's name.
    pub owner: String,
}

/// A track by its SIT and name.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TrackRef {
    pub sit: String,
    pub name: String,
}

/// One seat of a race (`starting`'s `race.entrants`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Entrant {
    pub vehicle: u32,
    /// `null` for a computer truck.
    pub member: Option<u32>,
    pub computer: bool,
    pub name: String,
    pub truck: String,
    pub truck_crc: Option<i64>,
    /// The member whose client drives it.
    pub owner: Option<u32>,
}

/// A race as `starting` gives it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RaceStart {
    pub id: Value,
    pub sit: String,
    pub track: Option<TrackRef>,
    pub laps: i32,
    pub weather: i32,
    pub mode: String,
    pub entrants: Vec<Entrant>,
}

/// One truck's result (`results`' values, `result`'s fields).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RaceResult {
    pub laps: f64,
    pub total: f64,
    pub best: f64,
    pub laps_led: f64,
}

/// A chat line from another member (`chat`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChatLine {
    pub from: u32,
    pub name: String,
    pub text: String,
    pub private: bool,
    pub team: bool,
}

/// A server message (PROTOCOL.md "Server messages"), its `type` as the variant; what this port does not know, or
/// cannot read, is `Other` with the whole message.
#[derive(Clone, Debug, PartialEq)]
pub enum ServerMessage {
    Member(Member),
    Left { member: u32, reason: String },
    Owner { member: u32 },
    Room(Room),
    Chat(ChatLine),
    Kicked { reason: String },
    Starting(RaceStart),
    Waiting { left: Vec<String> },
    Synced { start_at: f64, server_time: f64 },
    /// Another member's race event: `from` 0 for the server, `e` as the server checked it.
    Race { from: u32, e: Value },
    Results { race: Value, results: BTreeMap<String, RaceResult> },
    Shutdown { text: String, in_ms: f64 },
    /// An error without a request id (`events.emit("error", m)`).
    Error(RoomError),
    Other(Value),
}

impl ServerMessage {
    /// A text frame's message by its `type`.
    pub fn from_value(m: Value) -> ServerMessage {
        fn field<T: serde::de::DeserializeOwned>(m: &Value, k: &str) -> Option<T> {
            serde_json::from_value(m.get(k)?.clone()).ok()
        }
        let text = |k: &str| m[k].as_str().unwrap_or("").to_string();
        let id = |k: &str| m[k].as_u64().map(|v| v as u32);
        let parsed = match m["type"].as_str().unwrap_or("") {
            "member" => field(&m, "member").map(ServerMessage::Member),
            "left" => id("member").map(|member| ServerMessage::Left { member, reason: text("reason") }),
            "owner" => Some(ServerMessage::Owner { member: id("member").unwrap_or(0) }),
            "room" => field(&m, "room").map(ServerMessage::Room),
            "chat" => serde_json::from_value(m.clone()).ok().map(ServerMessage::Chat),
            "kicked" => Some(ServerMessage::Kicked { reason: text("reason") }),
            "starting" => field(&m, "race").map(ServerMessage::Starting),
            "waiting" => Some(ServerMessage::Waiting { left: field(&m, "left").unwrap_or_default() }),
            "synced" => Some(ServerMessage::Synced { start_at: m["startAt"].as_f64().unwrap_or(0.0), server_time: m["serverTime"].as_f64().unwrap_or(0.0) }),
            "race" => Some(ServerMessage::Race { from: id("from").unwrap_or(0), e: m.get("e").cloned().unwrap_or(Value::Null) }),
            "results" => Some(ServerMessage::Results { race: m.get("race").cloned().unwrap_or(Value::Null), results: field(&m, "results").unwrap_or_default() }),
            "shutdown" => Some(ServerMessage::Shutdown { text: text("text"), in_ms: m["inMs"].as_f64().unwrap_or(0.0) }),
            "error" => Some(ServerMessage::Error(error_of(&m))),
            _ => None,
        };
        parsed.unwrap_or(ServerMessage::Other(m))
    }
}

fn error_of(m: &Value) -> RoomError {
    RoomError { code: m["code"].as_str().map(str::to_string), message: m["message"].as_str().unwrap_or("").to_string() }
}

/// What a subscription hears, in the order it happened.
#[derive(Clone, Debug, PartialEq)]
pub enum ServerEvent {
    /// `hello` was answered and the first round trip measured: `connectRooms` resolved.
    Connected(HelloInfo),
    /// `connectRooms` rejected: no server answers, or `hello` was refused (then the connection is closed too).
    ConnectFailed(RoomError),
    /// The answer to a request (`request` resolved or rejected).
    Reply { id: u32, result: Result<Value, RoomError> },
    /// A round trip measured by [`RoomClient::ping`], ms (`ping()` resolved).
    Pinged { id: u32, trip_ms: f64 },
    /// A server message.
    Message(ServerMessage),
    /// A truck state frame ("state"), decoded.
    State(StateFrame),
    /// A relay frame ("relay"): the sender written by the server, the sender's flags, the payload.
    Relay { from: u16, flags: u8, payload: Vec<u8> },
    /// The connection closed ("closed"): the WebSocket close code and the text for it.
    Closed { code: u16, reason: String },
}

// ---- The client ----

/// What to connect with (`connectRooms({ url, name, client, caps, now })`).
#[derive(Clone)]
pub struct RoomOptions {
    /// What the player typed (see [`room_server_url`]).
    pub url: String,
    /// The player's name (24 UTF-16 units at most; "Driver" when empty).
    pub name: String,
    /// The client's name in `hello` (shown to other players, never acted on). OpenMTM2 sends "OpenMTM2"; the app
    /// passes its product name.
    pub client: String,
    /// The capabilities declared in `hello` (`mtmnet::room::caps`).
    pub caps: Vec<String>,
    pub clock: Clock,
}

impl RoomOptions {
    pub fn new(url: impl Into<String>, name: impl Into<String>, client: impl Into<String>) -> RoomOptions {
        RoomOptions { url: url.into(), name: name.into(), client: client.into(), caps: Vec::new(), clock: system_clock() }
    }
}

/// The first `n` UTF-16 units of text (`slice(0, n)`); a pair cut in half loses the half.
pub(crate) fn utf16_prefix(s: &str, n: usize) -> String {
    let mut used = 0;
    let mut out = String::new();
    for c in s.chars() {
        used += c.len_utf16();
        if used > n {
            break;
        }
        out.push(c);
    }
    out
}

#[derive(Clone, Copy, Debug)]
enum Pending {
    Hello,
    FirstPing { t: f64 },
    Ping { t: f64 },
    Keepalive,
    Request,
}

enum Cmd {
    Text(String),
    Binary(Vec<u8>),
    Close,
}

struct State {
    open: bool,
    hello_done: bool,
    failed: bool,
    closed: bool,
    info: Option<HelloInfo>,
    /// The server's clock minus ours, from the best (shortest) ping.
    offset: f64,
    best_rtt: f64,
    rtt: Option<f64>,
    pending: HashMap<u32, Pending>,
}

struct Inner {
    href: String,
    caps: Vec<String>,
    hello: Map<String, Value>,
    clock: Clock,
    next_id: AtomicU32,
    open: AtomicBool,
    st: Mutex<State>,
    subs: Mutex<Vec<crossbeam_channel::Sender<ServerEvent>>>,
}

impl Inner {
    fn emit(&self, events: Vec<ServerEvent>) {
        if events.is_empty() {
            return;
        }
        let mut subs = self.subs.lock().expect("subscriptions");
        subs.retain(|tx| events.iter().all(|e| tx.send(e.clone()).is_ok()));
    }

    /// A request's frame, its id kept pending (`request(type, fields)`): `None` when not connected, its rejection
    /// queued instead.
    fn frame(&self, ty: &str, fields: Map<String, Value>, kind: Pending) -> (u32, Option<String>) {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        if !self.open.load(Ordering::Acquire) {
            if matches!(kind, Pending::Request | Pending::Ping { .. }) {
                self.emit(vec![ServerEvent::Reply { id, result: Err(RoomError::new("Not connected to the server.")) }]);
            }
            return (id, None);
        }
        self.st.lock().expect("room state").pending.insert(id, kind);
        let mut m = Map::new();
        m.insert("type".into(), Value::from(ty));
        m.insert("id".into(), Value::from(id));
        m.extend(fields);
        (id, Some(Value::Object(m).to_string()))
    }

    fn opened(&self) -> String {
        self.open.store(true, Ordering::Release);
        self.st.lock().expect("room state").open = true;
        self.frame("hello", self.hello.clone(), Pending::Hello).1.expect("open")
    }

    fn keepalive(&self) -> Option<String> {
        if !self.st.lock().expect("room state").hello_done {
            return None;
        }
        let t = (self.clock)();
        self.frame("ping", obj(json!({ "t": t })), Pending::Keepalive).1
    }

    /// One text frame from the server (`ws.onmessage`); returns what to send back (the first ping after `hello`).
    fn on_text(&self, text: &str) -> Vec<String> {
        let Ok(m) = serde_json::from_str::<Value>(text) else { return Vec::new() };
        if !m.is_object() {
            return Vec::new();
        }
        let ty = m["type"].as_str().unwrap_or("").to_string();
        let mut out = Vec::new();
        let mut events = Vec::new();
        let answer = matches!(ty.as_str(), "result" | "error" | "pong");
        let pending = match m.get("id").and_then(Value::as_u64) {
            Some(id) if answer => self.st.lock().expect("room state").pending.remove(&(id as u32)).map(|p| (id as u32, p)),
            _ => None,
        };
        if let Some((id, kind)) = pending {
            let result = if ty == "error" { Err(error_of(&m)) } else { Ok(m) };
            match (kind, result) {
                (Pending::Hello, Ok(m)) => {
                    let info = HelloInfo::from_value(&m);
                    {
                        let mut st = self.st.lock().expect("room state");
                        st.hello_done = true;
                        st.info = Some(info);
                    }
                    let t = (self.clock)();
                    if let (_, Some(f)) = self.frame("ping", obj(json!({ "t": t })), Pending::FirstPing { t }) {
                        out.push(f);
                    }
                }
                (Pending::Hello, Err(e)) => {
                    self.st.lock().expect("room state").failed = true;
                    events.push(ServerEvent::ConnectFailed(e));
                    out.push(CLOSE_FRAME.into());
                }
                (Pending::FirstPing { t }, r) => {
                    if let Ok(m) = &r {
                        self.measured(t, m);
                    }
                    if let Some(info) = self.st.lock().expect("room state").info.clone() {
                        events.push(ServerEvent::Connected(info));
                    }
                }
                (Pending::Ping { t }, Ok(m)) => {
                    let trip_ms = self.measured(t, &m);
                    events.push(ServerEvent::Pinged { id, trip_ms });
                }
                (Pending::Keepalive, _) => {}
                (_, result) => events.push(ServerEvent::Reply { id, result }),
            }
        } else if ty == "error" {
            events.push(ServerEvent::Message(ServerMessage::Error(error_of(&m))));
        } else {
            events.push(ServerEvent::Message(ServerMessage::from_value(m)));
        }
        self.emit(events);
        out
    }

    /// A pong for a ping sent at `t`: the round trip, and the clock offset when it is the best yet (`ping()`).
    fn measured(&self, t: f64, m: &Value) -> f64 {
        let trip = (self.clock)() - t;
        let mut st = self.st.lock().expect("room state");
        st.rtt = Some(trip);
        if trip <= st.best_rtt {
            st.best_rtt = trip;
            st.offset = m["server"].as_f64().unwrap_or(0.0) - (t + trip / 2.0);
        }
        trip
    }

    /// One binary frame (`ws.onmessage`): a relay frame by its tag, else truck state.
    fn on_binary(&self, bytes: &[u8]) {
        if bytes.first() == Some(&room::RELAY_TAG) {
            if let Some(r) = room::decode_relay(bytes) {
                self.emit(vec![ServerEvent::Relay { from: r.member, flags: r.flags, payload: r.payload.to_vec() }]);
            }
            return;
        }
        if let Some(s) = room::decode_state(bytes) {
            self.emit(vec![ServerEvent::State(s)]);
        }
    }

    /// The connection is gone (`ws.onclose`), or never opened (`ws.onerror` first).
    fn on_closed(&self, code: u16, never_opened: bool) {
        self.open.store(false, Ordering::Release);
        let why = close_reason(code).to_string();
        let mut events = Vec::new();
        let (pending, hello_done, failed) = {
            let mut st = self.st.lock().expect("room state");
            if st.closed {
                return;
            }
            st.closed = true;
            st.open = false;
            let mut p: Vec<(u32, Pending)> = st.pending.drain().collect();
            p.sort_by_key(|(id, _)| *id);
            (p, st.hello_done, st.failed)
        };
        if never_opened {
            events.push(ServerEvent::ConnectFailed(RoomError::new(format!("No OpenMTM2 server answers at {}.", self.href))));
        }
        for (id, kind) in pending {
            match kind {
                Pending::Request | Pending::Ping { .. } => events.push(ServerEvent::Reply { id, result: Err(RoomError::new(why.clone())) }),
                Pending::FirstPing { .. } => {
                    if let Some(info) = self.st.lock().expect("room state").info.clone() {
                        events.push(ServerEvent::Connected(info));
                    }
                }
                Pending::Hello | Pending::Keepalive => {}
            }
        }
        if !hello_done && !failed && !never_opened {
            events.push(ServerEvent::ConnectFailed(RoomError::new(why.clone())));
        }
        events.push(ServerEvent::Closed { code, reason: why });
        self.emit(events);
    }
}

const CLOSE_FRAME: &str = "\u{0}close";

fn obj(v: Value) -> Map<String, Value> {
    match v {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}

/// A connection to a room server (`connectRooms`'s `server`). Cheap to clone; every clone is the same connection.
#[derive(Clone)]
pub struct RoomClient {
    inner: Arc<Inner>,
    tx: tokio::sync::mpsc::UnboundedSender<Cmd>,
}

/// The events of one listener (each JS `on(...)`), from when it was made. Dropping it unsubscribes.
pub struct Subscription {
    rx: crossbeam_channel::Receiver<ServerEvent>,
    stash: VecDeque<ServerEvent>,
}

impl Subscription {
    /// Every event since the last call, oldest first.
    pub fn drain(&mut self) -> Vec<ServerEvent> {
        let mut out: Vec<ServerEvent> = self.stash.drain(..).collect();
        out.extend(self.rx.try_iter());
        out
    }

    fn wait_for<T>(&mut self, timeout: Duration, mut pick: impl FnMut(&ServerEvent) -> Option<T>) -> Option<T> {
        if let Some(i) = self.stash.iter().position(|e| pick(e).is_some()) {
            let e = self.stash.remove(i).expect("found");
            return pick(&e);
        }
        let end = Instant::now() + timeout;
        loop {
            let left = end.checked_duration_since(Instant::now())?;
            let e = self.rx.recv_timeout(left).ok()?;
            if let Some(v) = pick(&e) {
                return Some(v);
            }
            self.stash.push_back(e);
        }
    }

    /// Block until the answer to request `id` (other events stay queued for [`Subscription::drain`]). For a worker
    /// thread or a test: a frame loop watches for [`ServerEvent::Reply`] instead.
    pub fn wait_reply(&mut self, id: u32, timeout: Duration) -> Result<Value, RoomError> {
        self.wait_for(timeout, |e| match e {
            ServerEvent::Reply { id: i, result } if *i == id => Some(result.clone()),
            ServerEvent::Pinged { id: i, trip_ms } if *i == id => Some(Ok(json!({ "trip": trip_ms }))),
            _ => None,
        })
        .unwrap_or_else(|| Err(RoomError::new("The server did not answer in time.")))
    }

    /// Block until the connection is made or has failed (`await connectRooms(...)`).
    pub fn wait_connected(&mut self, timeout: Duration) -> Result<HelloInfo, RoomError> {
        self.wait_for(timeout, |e| match e {
            ServerEvent::Connected(info) => Some(Ok(info.clone())),
            ServerEvent::ConnectFailed(err) => Some(Err(err.clone())),
            _ => None,
        })
        .unwrap_or_else(|| Err(RoomError::new("The server did not answer in time.")))
    }

    /// The answer to request `id` if it has come, without waiting; every other event stays queued for
    /// [`Subscription::drain`] (a frame loop's [`Subscription::wait_reply`]).
    pub fn poll_reply(&mut self, id: u32) -> Option<Result<Value, RoomError>> {
        self.stash.extend(self.rx.try_iter());
        let i = self.stash.iter().position(|e| matches!(e, ServerEvent::Reply { id: i, .. } if *i == id))?;
        match self.stash.remove(i) {
            Some(ServerEvent::Reply { result, .. }) => Some(result),
            _ => None,
        }
    }

    /// Whether the connection was made or failed, without waiting (a frame loop's [`Subscription::wait_connected`]).
    pub fn poll_connected(&mut self) -> Option<Result<HelloInfo, RoomError>> {
        self.stash.extend(self.rx.try_iter());
        let i = self.stash.iter().position(|e| matches!(e, ServerEvent::Connected(_) | ServerEvent::ConnectFailed(_)))?;
        match self.stash.remove(i) {
            Some(ServerEvent::Connected(info)) => Some(Ok(info)),
            Some(ServerEvent::ConnectFailed(e)) => Some(Err(e)),
            _ => None,
        }
    }

    /// Block until an event `pick` takes, keeping the others queued.
    pub fn wait_event<T>(&mut self, timeout: Duration, pick: impl FnMut(&ServerEvent) -> Option<T>) -> Option<T> {
        self.wait_for(timeout, pick)
    }
}

/// Connect and say hello (`connectRooms`). Returns at once: the first subscription hears
/// [`ServerEvent::Connected`] once `hello` is answered and the round trip measured, or
/// [`ServerEvent::ConnectFailed`]. An address that cannot be read fails here.
pub fn connect_rooms(opts: RoomOptions) -> Result<(RoomClient, Subscription), RoomError> {
    let href = room_server_url(&opts.url)?;
    let (client, sub, rx) = RoomClient::make(&opts, href.clone());
    let inner = client.inner.clone();
    std::thread::Builder::new()
        .name("omc-rooms".into())
        .spawn(move || socket::run(inner, href, rx))
        .map_err(|e| RoomError::new(format!("Cannot reach {}: {e}", client.inner.href)))?;
    Ok((client, sub))
}

impl RoomClient {
    fn make(opts: &RoomOptions, href: String) -> (RoomClient, Subscription, tokio::sync::mpsc::UnboundedReceiver<Cmd>) {
        let name = utf16_prefix(&opts.name, room::limits::PLAYER_NAME);
        let mut hello = obj(json!({ "protocol": ROOM_PROTOCOL, "name": if name.is_empty() { "Driver".to_string() } else { name }, "client": opts.client }));
        if !opts.caps.is_empty() {
            hello.insert("caps".into(), json!(opts.caps));
        }
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let inner = Arc::new(Inner {
            href,
            caps: opts.caps.clone(),
            hello,
            clock: opts.clock.clone(),
            next_id: AtomicU32::new(1),
            open: AtomicBool::new(false),
            st: Mutex::new(State {
                open: false,
                hello_done: false,
                failed: false,
                closed: false,
                info: None,
                offset: 0.0,
                best_rtt: f64::INFINITY,
                rtt: None,
                pending: HashMap::new(),
            }),
            subs: Mutex::new(Vec::new()),
        });
        let client = RoomClient { inner, tx };
        let sub = client.subscribe();
        (client, sub, rx)
    }

    /// A new listener: it hears every event from now on.
    pub fn subscribe(&self) -> Subscription {
        let (tx, rx) = crossbeam_channel::unbounded();
        self.inner.subs.lock().expect("subscriptions").push(tx);
        Subscription { rx, stash: VecDeque::new() }
    }

    /// The address connected to (`server.url`).
    pub fn url(&self) -> &str {
        &self.inner.href
    }
    /// `hello`'s answer (`server.info`), once it came.
    pub fn info(&self) -> Option<HelloInfo> {
        self.inner.st.lock().expect("room state").info.clone()
    }
    /// This client's member id, once `hello` was answered (`server.info.you.id`).
    pub fn you(&self) -> Option<u32> {
        self.inner.st.lock().expect("room state").info.as_ref().map(|i| i.you)
    }
    /// The capabilities declared in `hello` (`server.caps`).
    pub fn caps(&self) -> &[String] {
        &self.inner.caps
    }
    /// Whether the WebSocket is open (`server.alive`).
    pub fn alive(&self) -> bool {
        self.inner.open.load(Ordering::Acquire)
    }
    /// The last measured round trip, ms (`server.latency`).
    pub fn latency(&self) -> Option<f64> {
        self.inner.st.lock().expect("room state").rtt
    }
    /// Our clock in the server's time (`server.clock()`).
    pub fn clock(&self) -> f64 {
        (self.inner.clock)() + self.inner.st.lock().expect("room state").offset
    }
    /// This connection's clock (`now`).
    pub fn now(&self) -> f64 {
        (self.inner.clock)()
    }

    fn push(&self, cmd: Cmd) {
        let _ = self.tx.send(cmd);
    }

    /// `request(type, fields)`: its id; the answer comes as [`ServerEvent::Reply`] with it (an error carrying its
    /// `code`; "Not connected to the server." at once when the socket is not open).
    pub fn request(&self, ty: &str, fields: Value) -> u32 {
        let (id, frame) = self.inner.frame(ty, obj(fields), Pending::Request);
        if let Some(f) = frame {
            self.push(Cmd::Text(f));
        }
        id
    }
    /// `send(type, fields)`: a message no answer is wanted for; dropped when the socket is not open.
    pub fn send(&self, ty: &str, fields: Value) {
        if !self.alive() {
            return;
        }
        let mut m = Map::new();
        m.insert("type".into(), Value::from(ty));
        m.extend(obj(fields));
        self.push(Cmd::Text(Value::Object(m).to_string()));
    }
    /// `sendState(state)`: one truck state frame.
    pub fn send_state(&self, s: &StateFrame) {
        if self.alive() {
            self.push(Cmd::Binary(room::encode_state(s).to_vec()));
        }
    }
    /// `sendRelay(member, payload, flags)`: one game packet in a relay room, `member` 0 for every other member.
    pub fn send_relay(&self, member: u16, payload: &[u8], flags: u8) -> Result<(), room::RelayTooLong> {
        if self.alive() {
            self.push(Cmd::Binary(room::encode_relay(flags, member, payload)?));
        }
        Ok(())
    }
    /// `ping()`: measure the round trip; it comes as [`ServerEvent::Pinged`] with this id, and the clock offset is
    /// taken from the best one.
    pub fn ping(&self) -> u32 {
        let t = (self.inner.clock)();
        let (id, frame) = self.inner.frame("ping", obj(json!({ "t": t })), Pending::Ping { t });
        if let Some(f) = frame {
            self.push(Cmd::Text(f));
        }
        id
    }
    /// `close()`: close with 1000.
    pub fn close(&self) {
        self.push(Cmd::Close);
    }

    // ---- The requests the screens make (app/net.js) ----

    /// `request("list")`: its answer's `rooms` ([`parse_rooms`]).
    pub fn list(&self) -> u32 {
        self.request("list", json!({}))
    }
    /// `request("create", ...)`: its answer's `room` ([`parse_room`]).
    pub fn create(&self, room: &CreateRoom) -> u32 {
        let mut f = obj(json!({ "name": room.name, "maxPlayers": room.max_players, "public": room.public }));
        if !room.password.is_empty() {
            f.insert("password".into(), json!(room.password));
        }
        if room.classic {
            f.insert("classic".into(), json!(true));
        }
        if let Some(relay) = room.relay {
            f.insert("relay".into(), json!(relay));
        }
        self.request("create", Value::Object(f))
    }
    /// `request("join", { room, password })`: its answer's `room` ([`parse_room`]). The code is taken in any case.
    pub fn join(&self, code: &str, password: &str) -> u32 {
        let mut f = obj(json!({ "room": code.trim().to_uppercase() }));
        if !password.is_empty() {
            f.insert("password".into(), json!(password));
        }
        self.request("join", Value::Object(f))
    }
}

/// What `create` asks for (app/net.js `createRoom`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreateRoom {
    pub name: String,
    pub password: String,
    pub max_players: u32,
    pub public: bool,
    /// Open to the original game through the server's DirectPlay gateway.
    pub classic: bool,
    /// `Some` to say which kind of room, as app/net.js does when the relay capability is declared (the server makes
    /// a relay room by default then); `None` leaves it out.
    pub relay: Option<bool>,
}

impl CreateRoom {
    pub fn new(name: impl Into<String>) -> CreateRoom {
        CreateRoom { name: name.into(), password: String::new(), max_players: 8, public: true, classic: false, relay: None }
    }
}

/// The room in a `create` or `join` answer.
pub fn parse_room(answer: &Value) -> Option<Room> {
    serde_json::from_value(answer.get("room")?.clone()).ok()
}
/// The rooms in a `list` answer.
pub fn parse_rooms(answer: &Value) -> Vec<RoomSummary> {
    answer.get("rooms").and_then(|r| serde_json::from_value(r.clone()).ok()).unwrap_or_default()
}

// ---- A connection without a socket, for tests ----

/// One frame a [`FakeServer`]'s client sent.
#[derive(Clone, Debug, PartialEq)]
pub enum Sent {
    Text(Value),
    Binary(Vec<u8>),
    Close,
}

/// The server's side of [`RoomClient::fake`]: what the client sent, and frames to hand it as the server would.
pub struct FakeServer {
    inner: Arc<Inner>,
    rx: tokio::sync::mpsc::UnboundedReceiver<Cmd>,
    sent: Vec<Sent>,
}

impl RoomClient {
    /// A client already through `hello` (`info` its answer, `{ you: { id } ... }`), connected to no socket: for
    /// session tests, as OpenMTM2's tests use a stand-in server.
    pub fn fake(info: Value, caps: &[&str], clock: Clock) -> (RoomClient, FakeServer) {
        let mut opts = RoomOptions::new("localhost", "Test", "Test");
        opts.caps = caps.iter().map(|c| c.to_string()).collect();
        opts.clock = clock;
        let (client, _sub, rx) = RoomClient::make(&opts, "ws://localhost:47660/play".into());
        client.inner.subs.lock().expect("subscriptions").clear();
        client.inner.open.store(true, Ordering::Release);
        {
            let mut st = client.inner.st.lock().expect("room state");
            st.open = true;
            st.hello_done = true;
            st.info = Some(HelloInfo::from_value(&info));
        }
        let fake = FakeServer { inner: client.inner.clone(), rx, sent: Vec::new() };
        (client, fake)
    }
}

impl FakeServer {
    fn collect(&mut self) {
        while let Ok(cmd) = self.rx.try_recv() {
            self.sent.push(match cmd {
                Cmd::Text(t) => Sent::Text(serde_json::from_str(&t).unwrap_or(Value::Null)),
                Cmd::Binary(b) => Sent::Binary(b),
                Cmd::Close => Sent::Close,
            });
        }
    }
    /// Every frame sent so far, oldest first.
    pub fn sent(&mut self) -> &[Sent] {
        self.collect();
        &self.sent
    }
    /// The text messages sent so far.
    pub fn texts(&mut self) -> Vec<Value> {
        self.collect();
        self.sent.iter().filter_map(|s| if let Sent::Text(v) = s { Some(v.clone()) } else { None }).collect()
    }
    /// The last text message sent.
    pub fn last_text(&mut self) -> Option<Value> {
        self.texts().pop()
    }
    /// The state frames sent so far, decoded.
    pub fn states(&mut self) -> Vec<StateFrame> {
        self.collect();
        self.sent.iter().filter_map(|s| if let Sent::Binary(b) = s { room::decode_state(b) } else { None }).collect()
    }
    /// A server message, as `{ type, ...fields }`.
    pub fn emit(&mut self, ty: &str, fields: Value) {
        let mut m = Map::new();
        m.insert("type".into(), Value::from(ty));
        m.extend(obj(fields));
        self.text(&Value::Object(m).to_string());
    }
    /// A text frame from the server.
    pub fn text(&mut self, frame: &str) {
        for f in self.inner.on_text(frame) {
            self.sent.push(if f == CLOSE_FRAME { Sent::Close } else { Sent::Text(serde_json::from_str(&f).unwrap_or(Value::Null)) });
        }
    }
    /// A binary frame from the server.
    pub fn binary(&mut self, frame: &[u8]) {
        self.inner.on_binary(frame);
    }
    /// The answer to request `id`.
    pub fn reply(&mut self, id: u32, fields: Value) {
        let mut m = obj(fields);
        m.insert("type".into(), json!("result"));
        m.insert("id".into(), json!(id));
        self.text(&Value::Object(m).to_string());
    }
    /// The pong to ping `id`, the server's clock `server`.
    pub fn pong(&mut self, id: u32, server: f64) {
        self.text(&json!({ "type": "pong", "id": id, "t": 0, "server": server }).to_string());
    }
    /// The connection closes with `code`.
    pub fn close(&mut self, code: u16) {
        self.inner.on_closed(code, false);
    }
}

// ---- The socket ----

mod socket {
    use super::{Cmd, Inner, CLOSE_FRAME, KEEPALIVE_MS};
    use futures_util::{SinkExt, StreamExt};
    use std::sync::Arc;
    use std::time::Duration;
    use tokio::io::{AsyncRead, AsyncWrite};
    use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
    use tokio_tungstenite::tungstenite::protocol::CloseFrame;
    use tokio_tungstenite::tungstenite::Message;

    trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
    impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}

    /// TLS for wss://: rustls with ring, Mozilla's roots (webpki-roots), no client certificate.
    fn tls() -> Result<tokio_rustls::TlsConnector, rustls::Error> {
        let mut roots = rustls::RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        let config = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions()?
            .with_root_certificates(roots)
            .with_no_client_auth();
        Ok(tokio_rustls::TlsConnector::from(Arc::new(config)))
    }

    async fn open(href: &str) -> Option<tokio_tungstenite::WebSocketStream<Box<dyn Io>>> {
        let url = url::Url::parse(href).ok()?;
        let host = url.host_str()?.trim_start_matches('[').trim_end_matches(']').to_string();
        let port = url.port_or_known_default()?;
        let tcp = tokio::net::TcpStream::connect((host.as_str(), port)).await.ok()?;
        let _ = tcp.set_nodelay(true);
        let stream: Box<dyn Io> = if url.scheme() == "wss" {
            let name = rustls::pki_types::ServerName::try_from(host).ok()?;
            Box::new(tls().ok()?.connect(name, tcp).await.ok()?)
        } else {
            Box::new(tcp)
        };
        tokio_tungstenite::client_async(href, stream).await.ok().map(|(ws, _)| ws)
    }

    /// The connection's thread: open, say hello, then pass frames both ways until it closes.
    pub(super) fn run(inner: Arc<Inner>, href: String, mut rx: tokio::sync::mpsc::UnboundedReceiver<Cmd>) {
        let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() else {
            inner.on_closed(1006, true);
            return;
        };
        rt.block_on(async move {
            let Some(ws) = open(&href).await else {
                inner.on_closed(1006, true);
                return;
            };
            let (mut sink, mut stream) = ws.split();
            let hello = inner.opened();
            let mut code: Option<u16> = if sink.send(Message::text(hello)).await.is_err() { Some(1006) } else { None };
            let every = Duration::from_millis(KEEPALIVE_MS);
            let mut keepalive = tokio::time::interval_at(tokio::time::Instant::now() + every, every);
            let mut closing: Option<tokio::time::Instant> = None;
            while code.is_none() {
                let deadline = closing;
                let close_wait = async move {
                    match deadline {
                        Some(at) => tokio::time::sleep_until(at).await,
                        None => std::future::pending().await,
                    }
                };
                tokio::select! {
                    msg = stream.next() => match msg {
                        Some(Ok(Message::Text(t))) => {
                            for f in inner.on_text(t.as_str()) {
                                if f == CLOSE_FRAME {
                                    closing.get_or_insert(tokio::time::Instant::now() + Duration::from_secs(2));
                                    let _ = sink.send(Message::Close(Some(CloseFrame { code: CloseCode::Normal, reason: "".into() }))).await;
                                } else if sink.send(Message::text(f)).await.is_err() {
                                    code = Some(1006);
                                }
                            }
                        }
                        Some(Ok(Message::Binary(b))) => inner.on_binary(&b),
                        Some(Ok(Message::Close(frame))) => code = Some(frame.map_or(1005, |f| u16::from(f.code))),
                        Some(Ok(_)) => {}
                        Some(Err(_)) | None => code = Some(if closing.is_some() { 1000 } else { 1006 }),
                    },
                    cmd = rx.recv(), if closing.is_none() => {
                        let sent = match cmd {
                            Some(Cmd::Text(t)) => sink.send(Message::text(t)).await,
                            Some(Cmd::Binary(b)) => sink.send(Message::binary(b)).await,
                            Some(Cmd::Close) | None => {
                                closing = Some(tokio::time::Instant::now() + Duration::from_secs(2));
                                sink.send(Message::Close(Some(CloseFrame { code: CloseCode::Normal, reason: "".into() }))).await
                            }
                        };
                        if sent.is_err() && closing.is_none() {
                            code = Some(1006);
                        }
                    },
                    _ = keepalive.tick() => {
                        if let Some(f) = inner.keepalive() {
                            if sink.send(Message::text(f)).await.is_err() {
                                code = Some(1006);
                            }
                        }
                    },
                    _ = close_wait => code = Some(1000),
                }
            }
            inner.on_closed(code.unwrap_or(1006), false);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_addresses_wss_for_names_ws_with_the_servers_port_for_this_computer() {
        assert_eq!(room_server_url("rooms.example.org").unwrap(), "wss://rooms.example.org/play");
        assert_eq!(room_server_url("localhost").unwrap(), "ws://localhost:47660/play");
        assert_eq!(room_server_url("192.168.1.5:9000").unwrap(), "ws://192.168.1.5:9000/play");
        assert_eq!(room_server_url("https://rooms.example.org/custom").unwrap(), "wss://rooms.example.org/custom");
        assert!(room_server_url("  ").is_err());
        // Beyond OpenMTM2's cases: IPv6, a path on this computer, an explicit scheme, the default server.
        assert_eq!(room_server_url("[::1]").unwrap(), "ws://[::1]:47660/play");
        assert_eq!(room_server_url("localhost/rooms").unwrap(), "ws://localhost:47660/rooms");
        assert_eq!(room_server_url("WS://10.0.0.2").unwrap(), "ws://10.0.0.2/play");
        assert_eq!(room_server_url("multiplayer.openmtm2.workers.dev").unwrap(), "wss://multiplayer.openmtm2.workers.dev/play");
    }

    fn fixed_clock(ms: f64) -> (Clock, Arc<Mutex<f64>>) {
        let t = Arc::new(Mutex::new(ms));
        let c = t.clone();
        (Arc::new(move || *c.lock().unwrap()), t)
    }

    #[test]
    fn requests_answers_pings_and_the_servers_clock() {
        let (clock, t) = fixed_clock(1000.0);
        let (client, mut fake) = RoomClient::fake(json!({ "you": { "id": 3 }, "features": ["teamChat"] }), &[], clock);
        let mut sub = client.subscribe();
        assert_eq!(client.you(), Some(3));
        assert!(client.info().unwrap().has_feature("teamChat"));
        let id = client.request("chat", json!({ "text": "hi" }));
        assert_eq!(fake.last_text().unwrap(), json!({ "type": "chat", "id": id, "text": "hi" }));
        fake.text(&json!({ "type": "error", "id": id, "code": "rate-limited", "message": "Slow down." }).to_string());
        let p = client.ping();
        *t.lock().unwrap() = 1040.0;
        fake.pong(p, 5000.0);
        fake.emit("chat", json!({ "from": 2, "name": "Ben", "text": "yo", "private": false }));
        fake.binary(&room::encode_relay(1, 2, &[9]).unwrap());
        let got = sub.drain();
        assert_eq!(got[0], ServerEvent::Reply { id, result: Err(RoomError { code: Some("rate-limited".into()), message: "Slow down.".into() }) });
        assert_eq!(got[1], ServerEvent::Pinged { id: p, trip_ms: 40.0 });
        assert!(matches!(&got[2], ServerEvent::Message(ServerMessage::Chat(c)) if c.name == "Ben" && !c.team));
        assert_eq!(got[3], ServerEvent::Relay { from: 2, flags: 1, payload: vec![9] });
        assert_eq!(client.latency(), Some(40.0));
        // The offset from the best ping: the server's clock at the trip's middle.
        assert_eq!(client.clock(), 1040.0 + (5000.0 - 1020.0));
        fake.close(4004);
        let got = sub.drain();
        assert_eq!(got, vec![ServerEvent::Closed { code: 4004, reason: "You were removed from the server.".into() }]);
        assert!(!client.alive());
        let late = client.request("list", json!({}));
        assert_eq!(sub.drain(), vec![ServerEvent::Reply { id: late, result: Err(RoomError::new("Not connected to the server.")) }]);
    }

    #[test]
    fn a_closed_connection_rejects_what_was_waiting() {
        let (clock, _) = fixed_clock(0.0);
        let (client, mut fake) = RoomClient::fake(json!({ "you": { "id": 1 } }), &[], clock);
        let mut sub = client.subscribe();
        let id = client.list();
        fake.close(1001);
        assert_eq!(
            sub.drain(),
            vec![
                ServerEvent::Reply { id, result: Err(RoomError::new("The server shut down.")) },
                ServerEvent::Closed { code: 1001, reason: "The server shut down.".into() },
            ]
        );
    }

    #[test]
    fn messages_are_read_by_type() {
        let room = json!({ "code": "ABC234", "name": "Mud Pit", "owner": 1, "settings": { "track": null, "laps": 3 }, "members": [{ "id": 1, "name": "Ann", "latency": null, "content": null }] });
        match ServerMessage::from_value(json!({ "type": "room", "room": room })) {
            ServerMessage::Room(r) => {
                assert_eq!((r.code.as_str(), r.owner, r.members[0].name.as_str(), r.members[0].latency), ("ABC234", 1, "Ann", None));
                assert!(r.settings.damage, "the server's default where it said nothing");
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(ServerMessage::from_value(json!({ "type": "left", "member": 4, "reason": "removed" })), ServerMessage::Left { member: 4, reason: "removed".into() });
        assert!(matches!(ServerMessage::from_value(json!({ "type": "newThing", "x": 1 })), ServerMessage::Other(_)));
        let r = ServerMessage::from_value(json!({ "type": "results", "race": 1, "results": { "1": { "laps": 2, "total": 110, "best": 52, "lapsLed": 0 } } }));
        assert!(matches!(r, ServerMessage::Results { results, .. } if results["1"].total == 110.0));
    }
}
