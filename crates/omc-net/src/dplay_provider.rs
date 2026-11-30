//! A DirectPlay 4 node over TCP/IP, native: finds, hosts and joins sessions and carries game messages, as
//! [MC-DPL4CS] section 3 describes (the host's duties in 3.2). Ports the OpenMTM2 Server project's `dplay/provider.js`
//! (`createDirectPlay`); the messages are [`mtmnet::dplay`]'s. One machine, one system player and one game player,
//! which is all Monster Truck Madness 2 uses; a host may hold more game players ([`DirectPlay::add_local_player`]),
//! as the room server's gateway does.
//!
//! Topology is a full mesh: every machine reaches every other on the TCP and UDP ports it advertises, so this machine
//! must accept connections on its own ([`dplay::TCP_PORTS`], [`dplay::UDP_PORTS`], and [`dplay::ENUM_PORT`] when
//! hosting). On Windows the firewall asks the player the first time a port is opened.
//!
//! Threading, where `provider.js` runs on Node's event loop: the node's state sits behind one mutex, taken for each
//! message, timer and call, so they are handled one at a time as on the event loop. Threads: one accepting on the TCP port (and one on 47624 while hosting), one reading each TCP connection, one
//! writing each outgoing connection (connecting first, the queue waiting meanwhile, as `connection` does), one
//! reading each UDP socket, and one for the keepalive interval. The readers hand what they read to one dispatching
//! thread through one channel, so it is handled in the order it was read, whichever socket it came on. The
//! asynchronous calls (`enumerate`, `host`, `join`) block the calling thread where the JavaScript awaits;
//! [`crate::classic`] runs them off the caller's frame. Events go to every [`DirectPlay::subscribe`] receiver, in the order they happened.
//!
//! Departures: the 20 ms a closed socket's thread may take to notice, and blocking `stop` (it waits the JavaScript's
//! 250 ms itself). Random keys come from the standard library's hasher seed, not a cryptographic source.

use std::collections::HashMap;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, SocketAddrV4, TcpListener, TcpStream, UdpSocket};
use std::ops::RangeInclusive;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::thread;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender};
use mtmnet::dplay::{
    self, cmd, dperr, encode, enum_flags, player as pflag, session as sflag, Endpoint, Guid, IdAllocator, PackedPlayer,
    PlayerInfo, SessionDesc, StreamReader, SuperPackedPlayer, SystemBody, SystemMessage,
};

use crate::classic::{lock, random_guid, random_u32};
use crate::transport::{PeerId, Transport, TransportEvent};

/// A request waits 5 s (3.1.2). JS: `provider.js` `REQUEST_MS`.
pub const REQUEST_MS: u64 = 5000;
/// The host waits 15 s for each machine's ADDFORWARDACK. JS: `provider.js` `ADDFORWARD_MS`.
pub const ADDFORWARD_MS: u64 = 15000;
/// The keepalive interval. JS: `provider.js` `PING_MS`.
pub const PING_MS: u64 = 35000;
/// Unanswered keepalive rounds before a machine is dropped. JS: `provider.js` `PING_TRIES`.
pub const PING_TRIES: u32 = 8;
/// After leaving, outgoing connections close this long later, so the deletes go out (`resetSession`'s timer).
const LINGER_MS: u64 = 200;
/// `stop` waits this long after leaving before it closes everything.
const STOP_MS: u64 = 250;
/// The TCP copy of an enumeration closes this long after it was written (`enumerate`).
const ENUM_TCP_MS: u64 = 200;
/// A DX8 or later machine is sent CREATEPLAYERVERIFY within this long of our own CREATEPLAYER (2.2.22).
const VERIFY_WITHIN: Duration = Duration::from_millis(40000);
/// How often a socket thread looks whether its socket was closed.
const POLL: Duration = Duration::from_millis(20);

/// How a node is set up. JS: `createDirectPlay`'s `options`.
#[derive(Clone, Debug)]
pub struct DirectPlayOptions {
    /// The game's application GUID (`application`); MTM2's by default.
    pub application: Guid,
    /// The dialect version sent (`version`); DX9 by default.
    pub version: u16,
    /// The address every socket binds (`bind`); 0.0.0.0 by default.
    pub bind: Ipv4Addr,
    /// The TCP listening port range (`tcpPorts`).
    pub tcp_ports: RangeInclusive<u16>,
    /// The UDP port range (`udpPorts`).
    pub udp_ports: RangeInclusive<u16>,
    /// The enumeration port (`enumPort`): 47624; tests move it.
    pub enum_port: u16,
    /// The keepalive interval in ms (`pingMs`).
    pub ping_ms: u64,
}

impl Default for DirectPlayOptions {
    fn default() -> Self {
        DirectPlayOptions {
            application: dplay::guid_bytes(mtmnet::packets::MTM2_APPLICATION).unwrap_or(dplay::GUID_NULL),
            version: dplay::version::DX9,
            bind: Ipv4Addr::UNSPECIFIED,
            tcp_ports: dplay::TCP_PORTS,
            udp_ports: dplay::UDP_PORTS,
            enum_port: dplay::ENUM_PORT,
            ping_ms: PING_MS,
        }
    }
}

/// What a node reports. JS: the `provider.js` events "player", "message", "host", "lost", "log".
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DpEvent {
    /// `"player" { id, name, joined, local, ip }`: a game player joined or left.
    Player { id: u32, name: String, joined: bool, local: bool, ip: Option<Ipv4Addr> },
    /// `"message" { from, to, payload }`: game bytes for one of our players.
    Message { from: u32, to: u32, payload: Vec<u8> },
    /// `"host" { id, local }`: the host machine (its system player) is now `id`. `player_id` is that machine's game
    /// player at that moment, which `openmtm2-bridge.mjs` adds (`hostPlayer()`).
    Host { id: u32, local: bool, player_id: Option<u32> },
    /// `"lost" { reason }`: the session ended.
    Lost { reason: String },
    /// `"log"`: diagnostics.
    Log(String),
}

/// A session `enumerate` found. JS: the objects `onEnumSessionsReply` collects.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoundSession {
    pub name: String,
    /// The instance GUID as text, the key `join` is asked by.
    pub instance: String,
    pub max_players: u32,
    pub current_players: u32,
    pub flags: u32,
    pub user: [u32; 4],
    /// Where joiners reach the host: the reply's address, the port of its prefix (its TCP listening port).
    pub host: Endpoint,
    /// The dialect version of the reply.
    pub version: u16,
    pub desc: SessionDesc,
}

/// How to host. JS: `host`'s parameter (`{ name, playerName, maxPlayers = 8, flags, password, user }`).
#[derive(Clone, Debug)]
pub struct HostOptions {
    pub name: String,
    /// `None`: a host with no game player of its own, which adds them with [`DirectPlay::add_local_player`].
    pub player_name: Option<String>,
    pub max_players: u32,
    /// MTM2's are 0x46: KEEPALIVE, MIGRATEHOST and 0x2.
    pub flags: u32,
    pub password: String,
    pub user: [u32; 4],
}

impl Default for HostOptions {
    fn default() -> Self {
        HostOptions {
            name: String::new(),
            player_name: None,
            max_players: 8,
            flags: sflag::KEEPALIVE | sflag::MIGRATEHOST | 0x2,
            password: String::new(),
            user: [0; 4],
        }
    }
}

/// A game player as `players()` lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerSummary {
    pub id: u32,
    pub name: String,
    pub local: bool,
    pub system_player_id: u32,
}

/// The session as `session()` describes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionSummary {
    pub name: String,
    pub max_players: u32,
    pub flags: u32,
    pub is_host: bool,
}

/// This machine's ports. JS: `ports()`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Ports {
    pub tcp_port: u16,
    pub udp_port: u16,
}

// ---- Internals ----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Via {
    Tcp,
    Udp,
}

/// Where a message came from: the address, and the port its prefix named (0 for a bare datagram).
#[derive(Clone, Copy, Debug)]
struct From {
    ip: Ipv4Addr,
    port: u16,
    #[allow(dead_code)]
    via: Via,
}

/// A player record. JS: `{ id, flags, shortName, longName, tcp, udp, systemPlayerId, version, local, chatter, pings }`.
#[derive(Clone, Debug)]
struct Player {
    id: u32,
    flags: u32,
    short_name: String,
    long_name: String,
    tcp: Option<Endpoint>,
    udp: Option<Endpoint>,
    system_player_id: u32,
    version: u32,
    local: bool,
    chatter: u32,
    pings: u32,
}

impl Player {
    fn name(&self) -> &str {
        if self.long_name.is_empty() { &self.short_name } else { &self.long_name }
    }
    fn system(&self) -> bool {
        self.flags & pflag::SYSTEM != 0
    }
}

/// What a message described of a player, either record form.
struct Info {
    id: u32,
    flags: u32,
    short_name: String,
    long_name: String,
    tcp: Option<Endpoint>,
    udp: Option<Endpoint>,
    system_player_id: Option<u32>,
    version: Option<u32>,
}

impl Info {
    fn packed(p: &PackedPlayer) -> Info {
        Info {
            id: p.id,
            flags: p.flags,
            short_name: p.short_name.clone(),
            long_name: p.long_name.clone(),
            tcp: p.tcp.map(|a| a.endpoint()),
            udp: p.udp.map(|a| a.endpoint()),
            system_player_id: Some(p.system_player_id),
            version: Some(p.version),
        }
    }
    fn super_packed(p: &SuperPackedPlayer) -> Info {
        Info {
            id: p.id,
            flags: p.flags,
            short_name: p.short_name.clone(),
            long_name: p.long_name.clone(),
            tcp: p.tcp.map(|a| a.endpoint()),
            udp: p.udp.map(|a| a.endpoint()),
            system_player_id: Some(p.system_player_id),
            version: p.version,
        }
    }
}

struct Session {
    is_host: bool,
    name: String,
    password: String,
    desc: SessionDesc,
    host_id: u32,
    ids: Option<IdAllocator>,
}

enum Wire {
    Data(Vec<u8>),
    End,
    Destroy,
}

struct Conn {
    tx: Sender<Wire>,
    dead: Arc<AtomicBool>,
    id: u64,
}

struct Listener {
    stop: Arc<AtomicBool>,
}

struct Udp {
    sock: UdpSocket,
    stop: Arc<AtomicBool>,
}

type Matcher = Box<dyn Fn(&SystemMessage, &From) -> bool + Send>;

struct Waiter {
    id: u64,
    cmd: u16,
    matcher: Matcher,
    tx: Sender<(SystemMessage, From)>,
}

type Shared = Arc<Mutex<Core>>;

fn with<R>(core: &Weak<Mutex<Core>>, f: impl FnOnce(&mut Core) -> R) -> Option<R> {
    let core = core.upgrade()?;
    let mut c = lock(&core);
    Some(f(&mut c))
}

fn v4(addr: SocketAddr) -> Ipv4Addr {
    // `cleanIp`: an IPv4-mapped IPv6 address is its IPv4 one.
    match addr {
        SocketAddr::V4(a) => *a.ip(),
        SocketAddr::V6(a) => a.ip().to_ipv4_mapped().unwrap_or(Ipv4Addr::UNSPECIFIED),
    }
}

struct Core {
    me: Weak<Mutex<Core>>,
    /// Where the socket threads hand in what they read.
    inbound: Sender<Inbound>,
    o: DirectPlayOptions,
    epoch: Instant,
    /// Subscribers; `true` for one that takes only the log.
    subs: Vec<(Sender<DpEvent>, bool)>,
    tcp_server: Option<Listener>,
    udp: Option<Udp>,
    enum_udp: Option<Udp>,
    enum_tcp: Option<Listener>,
    tcp_port: u16,
    udp_port: u16,
    /// Outgoing TCP connections by address (`outgoing`).
    outgoing: HashMap<(Ipv4Addr, u16), Conn>,
    /// Accepted connections, to close on `stop` (`incoming`).
    incoming: HashMap<u64, TcpStream>,
    next_conn: u64,
    waiting: Vec<Waiter>,
    next_wait: u64,
    enumerating: Option<Vec<FoundSession>>,
    session: Option<Session>,
    /// Every player, in the order first set (a JS `Map`).
    players: Vec<Player>,
    system_id: u32,
    player_id: u32,
    last_local_create: Option<Instant>,
    /// The keepalive interval's generation; bumping it stops the running one (`clearInterval(pingTimer)`).
    ping_gen: u64,
    pinging: bool,
}

impl Core {
    fn tick(&self) -> u32 {
        // `performance.now()` truncated, as a u32.
        self.epoch.elapsed().as_millis() as u32
    }

    fn emit(&mut self, e: DpEvent) {
        let log = matches!(e, DpEvent::Log(_));
        self.subs.retain(|(s, logs_only)| (*logs_only && !log) || s.send(e.clone()).is_ok());
    }

    fn log(&mut self, text: String) {
        self.emit(DpEvent::Log(text));
    }

    // ---- Players ----

    fn get(&self, id: u32) -> Option<&Player> {
        self.players.iter().find(|p| p.id == id)
    }
    fn get_mut(&mut self, id: u32) -> Option<&mut Player> {
        self.players.iter_mut().find(|p| p.id == id)
    }
    fn has(&self, id: u32) -> bool {
        self.get(id).is_some()
    }
    /// `players.set`: replaced where it was, or added last.
    fn set(&mut self, p: Player) {
        match self.players.iter_mut().find(|q| q.id == p.id) {
            Some(q) => *q = p,
            None => self.players.push(p),
        }
    }
    /// `machineOf`: a player's system player (a system player is its own).
    fn machine_of(&self, id: u32) -> Option<&Player> {
        let p = self.get(id)?;
        if p.system() { Some(p) } else { self.get(p.system_player_id) }
    }
    /// `remoteMachines`: the other machines' system players, as (id, tcp).
    fn remote_machines(&self) -> Vec<(u32, Option<Endpoint>)> {
        self.players.iter().filter(|p| p.system() && !p.local).map(|p| (p.id, p.tcp)).collect()
    }
    /// `record`: a player from what a message described, its addresses completed with where it came from.
    fn record(&self, info: Info, from_ip: Ipv4Addr) -> Player {
        let fix = |a: Option<Endpoint>| {
            a.map(|a| Endpoint { port: a.port, ip: if a.ip.is_unspecified() { from_ip } else { a.ip } })
        };
        Player {
            id: info.id,
            flags: info.flags & !pflag::LOCAL,
            short_name: info.short_name,
            long_name: info.long_name,
            tcp: fix(info.tcp),
            udp: fix(info.udp),
            system_player_id: info.system_player_id.unwrap_or(info.id),
            version: info.version.unwrap_or(u32::from(self.o.version)),
            local: false,
            chatter: 0,
            pings: 0,
        }
    }
    /// `addPlayer`: whether it is new. A new game player is reported.
    fn add_player(&mut self, p: Player) -> bool {
        let known = self.has(p.id);
        let (id, system, local, name, own_ip) = (p.id, p.system(), p.local, p.name().to_string(), p.tcp.map(|a| a.ip));
        self.set(p);
        if let Some(s) = self.session.as_mut() {
            if s.is_host {
                if let Some(ids) = s.ids.as_mut() {
                    ids.claim(id);
                }
            }
        }
        if !known && !system {
            let ip = if local { None } else { self.machine_of(id).and_then(|m| m.tcp).map(|a| a.ip).or(own_ip) };
            self.emit(DpEvent::Player { id, name, joined: true, local, ip });
        }
        !known
    }
    /// `removePlayer`: a machine takes its game players with it.
    fn remove_player(&mut self, id: u32) {
        let Some(at) = self.players.iter().position(|p| p.id == id) else { return };
        let p = self.players.remove(at);
        if let Some(ids) = self.session.as_mut().and_then(|s| s.ids.as_mut()) {
            ids.release(id);
        }
        if !p.system() {
            self.emit(DpEvent::Player { id, name: p.name().to_string(), joined: false, local: p.local, ip: None });
        } else {
            let theirs: Vec<u32> = self.players.iter().filter(|q| q.system_player_id == id && q.id != id).map(|q| q.id).collect();
            for q in theirs {
                self.remove_player(q);
            }
        }
    }
    /// `own`: one of our players as the messages describe it (addresses at 0.0.0.0, "where this came from").
    fn own(&self, id: u32, flags: u32, name: &str) -> PlayerInfo {
        PlayerInfo {
            id,
            flags,
            short_name: name.to_string(),
            long_name: name.to_string(),
            tcp: Endpoint { port: self.tcp_port, ip: Ipv4Addr::UNSPECIFIED },
            udp: Endpoint { port: self.udp_port, ip: Ipv4Addr::UNSPECIFIED },
            data: Vec::new(),
            system_player_id: Some(self.system_id),
            version: Some(u32::from(self.o.version)),
        }
    }
    /// `{ ...own(...), local: true, chatter: 0, pings: 0 }`.
    fn own_record(&self, id: u32, flags: u32, name: &str) -> Player {
        Player {
            id,
            flags,
            short_name: name.to_string(),
            long_name: name.to_string(),
            tcp: Some(Endpoint { port: self.tcp_port, ip: Ipv4Addr::UNSPECIFIED }),
            udp: Some(Endpoint { port: self.udp_port, ip: Ipv4Addr::UNSPECIFIED }),
            system_player_id: self.system_id,
            version: u32::from(self.o.version),
            local: true,
            chatter: 0,
            pings: 0,
        }
    }
    /// `described`: a player as other machines are told of it (the host fills in addresses).
    fn described(&self, p: &Player) -> PlayerInfo {
        let (tcp, udp) = if p.local {
            (Endpoint { port: self.tcp_port, ip: Ipv4Addr::UNSPECIFIED }, Endpoint { port: self.udp_port, ip: Ipv4Addr::UNSPECIFIED })
        } else {
            (p.tcp.unwrap_or_default(), p.udp.unwrap_or_default())
        };
        PlayerInfo {
            id: p.id,
            flags: p.flags,
            short_name: p.short_name.clone(),
            long_name: p.long_name.clone(),
            tcp,
            udp,
            data: Vec::new(),
            system_player_id: Some(p.system_player_id),
            version: Some(p.version),
        }
    }
    fn game_player_count(&self) -> u32 {
        self.players.iter().filter(|p| !p.system()).count() as u32
    }
    fn current_desc(&self) -> Option<SessionDesc> {
        let s = self.session.as_ref()?;
        Some(SessionDesc { current_players: self.game_player_count(), ..s.desc })
    }
    fn host_id(&self) -> u32 {
        self.session.as_ref().map_or(0, |s| s.host_id)
    }
    /// The host machine's game player (`hostPlayer()` in `openmtm2-bridge.mjs`).
    fn host_player(&self) -> Option<u32> {
        let h = self.host_id();
        self.players.iter().find(|p| !p.system() && p.system_player_id == h).map(|p| p.id)
    }
    fn emit_host(&mut self, id: u32, local: bool) {
        let player_id = self.host_player();
        self.emit(DpEvent::Host { id, local, player_id });
    }

    // ---- Sockets ----

    /// `connection`: the outgoing connection to an address, made on first use; messages wait until it connects.
    fn connection(&mut self, ip: Ipv4Addr, port: u16) -> Sender<Wire> {
        let key = (ip, port);
        if let Some(c) = self.outgoing.get(&key) {
            if !c.dead.load(Ordering::SeqCst) {
                return c.tx.clone();
            }
        }
        let (tx, rx) = crossbeam_channel::unbounded();
        let dead = Arc::new(AtomicBool::new(false));
        self.next_conn += 1;
        let id = self.next_conn;
        self.outgoing.insert(key, Conn { tx: tx.clone(), dead: dead.clone(), id });
        let core = self.me.clone();
        let inbound = self.inbound.clone();
        thread::spawn(move || outgoing_thread(core, inbound, ip, port, id, dead, rx));
        tx
    }
    /// `sendTcp`: framed with our prefix.
    fn send_tcp(&mut self, ip: Ipv4Addr, port: u16, body: &[u8]) {
        if ip.is_unspecified() || port == 0 {
            return;
        }
        let bytes = dplay::frame(body, self.tcp_port);
        let _ = self.connection(ip, port).send(Wire::Data(bytes));
    }
    fn send_tcp_to(&mut self, to: Option<Endpoint>, body: &[u8]) {
        if let Some(a) = to {
            self.send_tcp(a.ip, a.port, body);
        }
    }
    /// `sendUdp`.
    fn send_udp(&mut self, ip: Ipv4Addr, port: u16, bytes: &[u8]) {
        if ip.is_unspecified() || port == 0 {
            return;
        }
        let Some(u) = self.udp.as_ref() else { return };
        if let Err(e) = u.sock.send_to(bytes, SocketAddrV4::new(ip, port)) {
            self.log(format!("udp: {e}"));
        }
    }
    /// `sendSystemUdp`: a system message over UDP keeps its prefix.
    fn send_system_udp(&mut self, ip: Ipv4Addr, port: u16, body: &[u8]) {
        let bytes = dplay::frame(body, self.tcp_port);
        self.send_udp(ip, port, &bytes);
    }
    /// `hostSend`: to the host machine, when it is another.
    fn host_send(&mut self, body: &[u8]) {
        let h = self.host_id();
        if let Some(p) = self.get(h) {
            if !p.local {
                let tcp = p.tcp;
                self.send_tcp_to(tcp, body);
            }
        }
    }

    /// An outgoing connection closed (`socket.on("close")`): forgotten, and maybe its machine is gone.
    fn conn_closed(&mut self, ip: Ipv4Addr, port: u16, id: u64) {
        if self.outgoing.get(&(ip, port)).is_some_and(|c| c.id == id) {
            self.outgoing.remove(&(ip, port));
        }
        self.lost_connection(ip, port);
    }

    // ---- Requests ----

    /// `expect`: a reply awaited; the caller waits on the receiver (the timeout is its own).
    fn expect(&mut self, cmd: u16, matcher: Matcher) -> (u64, Receiver<(SystemMessage, From)>) {
        let (tx, rx) = crossbeam_channel::bounded(1);
        self.next_wait += 1;
        let id = self.next_wait;
        self.waiting.push(Waiter { id, cmd, matcher, tx });
        (id, rx)
    }
    fn unwait(&mut self, id: u64) {
        self.waiting.retain(|w| w.id != id);
    }
    /// `settle`: whether a reply was awaited; the first waiter it matches gets it.
    fn settle(&mut self, msg: &SystemMessage, from: &From) -> bool {
        let Some(at) = self.waiting.iter().position(|w| w.cmd == msg.cmd && (w.matcher)(msg, from)) else { return false };
        let w = self.waiting.remove(at);
        let _ = w.tx.send((msg.clone(), *from));
        true
    }

    // ---- Receiving ----

    /// `receive`.
    fn receive(&mut self, body: &[u8], from: From) {
        if body.is_empty() {
            return;
        }
        if !dplay::is_system(body) {
            let Ok(m) = dplay::decode_player_message(body) else { return };
            let machine = self.machine_of(m.from).map(|p| p.id);
            if let Some(mid) = machine {
                if let Some(p) = self.get_mut(mid) {
                    p.chatter += 1;
                }
            }
            if m.to != 0 && m.to != self.system_id && !self.get(m.to).is_some_and(|p| p.local) {
                return;
            }
            if self.session.is_none() {
                return;
            }
            self.emit(DpEvent::Message { from: m.from, to: m.to, payload: m.payload.to_vec() });
            return;
        }
        let Ok(msg) = dplay::decode_system(body) else { return };
        if let SystemBody::PlayerWrapper { message } = &msg.body {
            let inner = message.clone();
            return self.receive(&inner, from);
        }
        if let Err(e) = self.handle(msg.clone(), from) {
            self.log(format!("message {} from {}: {e}", msg.cmd, from.ip));
        }
    }

    /// `handle`. The `Err` is what `provider.js` would throw and log (a machine with no address).
    fn handle(&mut self, msg: SystemMessage, from: From) -> Result<(), String> {
        if self.settle(&msg, &from) {
            return Ok(());
        }
        match (msg.cmd, &msg.body) {
            (cmd::ENUMSESSIONS, SystemBody::EnumSessions { application, flags, password }) => {
                self.on_enum_sessions(application, *flags, password, from)
            }
            (cmd::ENUMSESSIONSREPLY, SystemBody::EnumSessionsReply { desc, name }) => {
                self.on_enum_sessions_reply(desc, name, msg.version, from)
            }
            (cmd::REQUESTPLAYERID, SystemBody::RequestId { flags }) => self.on_request_player_id(*flags, from),
            (cmd::ADDFORWARDREQUEST, SystemBody::NewPlayer { player_id, player, password, .. }) => {
                self.on_add_forward_request(*player_id, player, password.as_deref().unwrap_or(""), from)
            }
            (cmd::ADDFORWARD, SystemBody::NewPlayer { player_id, player, .. }) => {
                // A new machine (3.1.5.10): remember it and acknowledge to the host.
                if self.session.is_none() {
                    return Ok(());
                }
                let r = self.record(Info::packed(player), from.ip);
                self.add_player(r);
                let ack = encode::add_forward_ack(*player_id, self.o.version);
                self.host_send(&ack);
            }
            (cmd::CREATEPLAYER | cmd::CREATEPLAYERVERIFY, SystemBody::NewPlayer { player_id, player, .. }) => {
                self.on_create_player(msg.cmd, msg.version, *player_id, player, from)
            }
            (cmd::DELETEPLAYER, SystemBody::DeletePlayer { player_id }) => {
                if self.get(*player_id).is_some_and(|p| p.local) {
                    return Ok(());
                }
                self.remove_player(*player_id);
                self.after_loss();
            }
            (cmd::PING, SystemBody::Ping { from_id, tick }) => {
                if !self.has(*from_id) {
                    if self.session.as_ref().is_some_and(|s| s.is_host) {
                        let dead = encode::you_are_dead(self.o.version);
                        self.send_tcp(from.ip, from.port, &dead);
                    }
                    return Ok(());
                }
                let m = self.machine_of(*from_id).map(|p| (p.id, p.tcp)).ok_or("no machine")?;
                if let Some(p) = self.get_mut(m.0) {
                    p.chatter += 1;
                }
                let tcp = m.1.ok_or("no TCP address")?;
                let reply = encode::ping_reply(*from_id, *tick, self.o.version);
                self.send_tcp(tcp.ip, tcp.port, &reply);
            }
            (cmd::PINGREPLY, _) => {
                // The reply echoes our own ID: credit the machine it came from.
                let ids: Vec<u32> = self
                    .players
                    .iter()
                    .filter(|q| q.system() && !q.local)
                    .filter(|q| q.tcp.is_some_and(|t| t.ip == from.ip && (from.port == 0 || t.port == from.port)))
                    .map(|q| q.id)
                    .collect();
                for id in ids {
                    if let Some(q) = self.get_mut(id) {
                        q.chatter += 1;
                        q.pings = 0;
                    }
                }
            }
            (cmd::IAMNAMESERVER, SystemBody::IAmNameServer { host_id, tcp, .. }) => {
                let Some(s) = self.session.as_ref() else { return Ok(()) };
                if s.is_host {
                    let port = tcp.map(|a| a.port).filter(|&p| p != 0).unwrap_or(from.port);
                    let dead = encode::you_are_dead(self.o.version);
                    self.send_tcp(from.ip, port, &dead);
                    return Ok(());
                }
                self.set_host(*host_id);
            }
            (cmd::YOUAREDEAD, _) => self.close("removed"),
            (cmd::SESSIONDESCCHANGED, SystemBody::SessionDescChanged { desc, name }) => {
                if let Some(s) = self.session.as_mut() {
                    if !s.is_host {
                        s.desc = *desc;
                        if !name.is_empty() {
                            s.name = name.clone();
                        }
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    // ---- Finding games (3.1.4.1, 3.2.5.3) ----

    /// `onEnumSessionsReply`: a session to list; the reply's prefix holds the port joiners must reach the host on.
    fn on_enum_sessions_reply(&mut self, desc: &SessionDesc, name: &str, version: u16, from: From) {
        if desc.application != self.o.application {
            return;
        }
        let Some(list) = self.enumerating.as_mut() else { return };
        let found = FoundSession {
            name: name.to_string(),
            instance: dplay::guid_text(&desc.instance),
            max_players: desc.max_players,
            current_players: desc.current_players,
            flags: desc.flags,
            user: desc.user,
            host: Endpoint { ip: from.ip, port: from.port },
            version,
            desc: *desc,
        };
        match list.iter_mut().find(|s| s.instance == found.instance) {
            Some(s) => *s = found,
            None => list.push(found),
        }
    }
    /// `onEnumSessions`: the host answers over TCP, to the port the request's prefix names.
    fn on_enum_sessions(&mut self, application: &Guid, flags: u32, password: &str, from: From) {
        let Some(s) = self.session.as_ref() else { return };
        if !s.is_host || *application != self.o.application {
            return;
        }
        let d = s.desc;
        let full = self.game_player_count() >= d.max_players;
        if flags & enum_flags::AVAILABLE != 0 && (full || d.flags & (sflag::JOINDISABLED | sflag::NEWPLAYERSDISABLED) != 0) {
            return;
        }
        if !s.password.is_empty() && flags & enum_flags::PASSWORDREQUIRED == 0 && password != s.password {
            return;
        }
        let name = s.name.clone();
        let Some(desc) = self.current_desc() else { return };
        let reply = encode::enum_sessions_reply(&desc, &name, self.o.version);
        self.send_tcp(from.ip, from.port, &reply);
    }

    // ---- Hosting (3.2) ----

    /// `openEnumPorts`: UDP 47624 must open; TCP 47624 is only logged when it cannot.
    fn open_enum_ports(&mut self) -> Result<(), String> {
        if self.enum_udp.is_some() {
            return Ok(());
        }
        let port = self.o.enum_port;
        let udp = UdpSocket::bind((self.o.bind, port)).map_err(|e| format!("UDP {port}: {e}"))?;
        self.enum_udp = Some(self.start_udp(udp)?);
        match TcpListener::bind((self.o.bind, port)) {
            Ok(l) => self.enum_tcp = Some(self.start_listener(l)?),
            Err(e) => self.log(format!("TCP {port}: {e}")),
        }
        Ok(())
    }
    /// `onRequestPlayerId`: an ID, or none when the session is full or closed.
    fn on_request_player_id(&mut self, flags: u32, from: From) {
        let count = self.game_player_count();
        let version = self.o.version;
        let Some(s) = self.session.as_mut() else { return };
        if !s.is_host {
            return;
        }
        let system = flags & pflag::SYSTEM != 0;
        let d = s.desc;
        let refused = count >= d.max_players
            || if system { d.flags & sflag::JOINDISABLED != 0 } else { d.flags & sflag::NEWPLAYERSDISABLED != 0 };
        let id = if refused { 0 } else { s.ids.as_mut().map_or(0, |ids| ids.next()) };
        let reply = encode::request_player_reply(id, if refused { dperr::NONEWPLAYERS } else { dperr::OK }, version);
        // The reply goes to the requester's own TCP port (its prefix).
        self.send_tcp(from.ip, from.port, &reply);
    }
    /// `onAddForwardRequest`: tell the others of the joiner, wait for each to acknowledge (3.2.5.5, 3.2.5.6), then
    /// answer the joiner with every player.
    fn on_add_forward_request(&mut self, player_id: u32, player: &PackedPlayer, password: &str, from: From) {
        let Some(s) = self.session.as_ref() else { return };
        if !s.is_host {
            return;
        }
        if !s.password.is_empty() && password != s.password {
            let reply = encode::add_forward_reply(dperr::INVALIDPASSWORD, self.o.version);
            self.send_tcp(from.ip, from.port, &reply);
            return;
        }
        let mut info = Info::packed(player);
        info.id = player_id;
        let mut joiner = self.record(info, from.ip);
        // <22>: the address is the sender's, the port the one its message said.
        joiner.tcp = Some(Endpoint { ip: from.ip, port: player.tcp.map(|a| a.port).filter(|&p| p != 0).unwrap_or(from.port) });
        joiner.udp = Some(Endpoint { ip: from.ip, port: player.udp.map_or(0, |a| a.port) });
        joiner.flags = pflag::SYSTEM | pflag::INGROUP;
        let others = self.remote_machines();
        let joiner_tcp = joiner.tcp;
        let joiner_id = joiner.id;
        let joiner_info = self.described(&joiner);
        self.add_player(joiner);
        if others.is_empty() {
            self.reply_super_enum(joiner_tcp);
            return;
        }
        let mut acks = Vec::new();
        for (_, tcp) in &others {
            let ip = tcp.map_or(Ipv4Addr::UNSPECIFIED, |a| a.ip);
            let matcher: Matcher = Box::new(move |m, f| matches!(m.body, SystemBody::AddForwardAck { id } if id == joiner_id) && f.ip == ip);
            acks.push(self.expect(cmd::ADDFORWARDACK, matcher));
        }
        for (id, tcp) in &others {
            let body = encode::add_forward(*id, joiner_id, &joiner_info, self.o.version);
            self.send_tcp_to(*tcp, &body);
        }
        let core = self.me.clone();
        thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_millis(ADDFORWARD_MS);
            for (id, rx) in acks {
                if rx.recv_deadline(deadline).is_err() {
                    with(&core, |c| c.unwait(id));
                }
            }
            // `Promise.all(acks).then(reply)`; a session left meanwhile has nobody to answer.
            with(&core, |c| c.reply_super_enum(joiner_tcp));
        });
    }
    fn reply_super_enum(&mut self, to: Option<Endpoint>) {
        let Some(s) = self.session.as_ref() else { return };
        let (name, password) = (s.name.clone(), s.password.clone());
        let Some(desc) = self.current_desc() else { return };
        let players: Vec<PlayerInfo> = self.players.iter().map(|p| self.described(p)).collect();
        let body = encode::super_enum_players_reply(&desc, &name, &password, &players, self.o.version);
        self.send_tcp_to(to, &body);
    }

    // ---- Joining ----

    /// `onCreatePlayer`: a game player of another machine; its addresses are its machine's.
    fn on_create_player(&mut self, command: u16, version: u16, player_id: u32, player: &PackedPlayer, from: From) {
        let Some(s) = self.session.as_ref() else { return };
        let is_host = s.is_host;
        let mut info = Info::packed(player);
        info.id = player_id;
        let mut p = self.record(info, from.ip);
        let m = self.get(p.system_player_id).map(|m| (m.tcp, m.udp));
        if let Some((tcp, udp)) = m {
            p.tcp = tcp;
            p.udp = udp;
        }
        let system = p.system();
        let is_new = self.add_player(p);
        // 2.2.22: a DX8 or later machine is told of our recent player again, in case it missed it.
        let recent = self.last_local_create.is_some_and(|t| t.elapsed() < VERIFY_WITHIN);
        if is_new && command == cmd::CREATEPLAYER && version >= dplay::version::DX8 && !is_host && !system && recent {
            if let Some((tcp, _)) = m {
                let name = self.get(self.player_id).map(|q| q.name().to_string()).unwrap_or_default();
                let mine = self.own(self.player_id, 0, &name);
                let body = encode::create_player_verify(self.player_id, &mine, self.o.version);
                self.send_tcp_to(tcp, &body);
            }
        }
    }

    // ---- Sending game messages (3.1.4.16) ----

    /// `send`: guaranteed over TCP, the rest over UDP; each receiving player gets its own copy addressed to it.
    fn send(&mut self, to: u32, payload: &[u8], guaranteed: bool, from: u32) -> usize {
        if self.session.is_none() || from == 0 || !self.get(from).is_some_and(|p| p.local) {
            return 0;
        }
        let targets: Vec<u32> = if to != 0 {
            self.get(to).map(|p| p.id).into_iter().collect()
        } else {
            self.players.iter().filter(|p| !p.local && !p.system()).map(|p| p.id).collect()
        };
        let mut sent = 0;
        for id in targets {
            let Some(m) = self.machine_of(id) else { continue };
            if m.local {
                continue;
            }
            let (tcp, udp) = (m.tcp, m.udp);
            let body = dplay::player_message(from, id, payload, self.o.version);
            if guaranteed || dplay::is_system(&body) {
                self.send_tcp_to(tcp, &body);
            } else if let Some(u) = udp {
                self.send_udp(u.ip, u.port, &body);
            }
            sent += 1;
        }
        sent
    }

    // ---- Keepalive and host migration (3.1.2.5, 3.1.6.2, 3.1.7.1, 3.2.2.2) ----

    /// `startPings`.
    fn start_pings(&mut self) {
        let keepalive = self.session.as_ref().is_some_and(|s| s.desc.flags & sflag::KEEPALIVE != 0);
        if self.pinging || !keepalive {
            return;
        }
        self.pinging = true;
        let gen = self.ping_gen;
        let every = Duration::from_millis(self.o.ping_ms);
        let core = self.me.clone();
        thread::spawn(move || loop {
            thread::sleep(every);
            let go = with(&core, |c| {
                if c.ping_gen != gen {
                    return false;
                }
                c.ping_round();
                true
            });
            if go != Some(true) {
                break;
            }
        });
    }
    fn stop_pings(&mut self) {
        self.ping_gen += 1;
        self.pinging = false;
    }
    /// `pingRound`: the host pings every quiet machine; the others ping only the host.
    fn ping_round(&mut self) {
        let Some(s) = self.session.as_ref() else { return };
        let targets: Vec<u32> = if s.is_host {
            self.remote_machines().into_iter().map(|m| m.0).collect()
        } else {
            let h = s.host_id;
            self.get(h).filter(|m| !m.local).map(|m| m.id).into_iter().collect()
        };
        for id in targets {
            let Some(m) = self.get_mut(id) else { continue };
            if m.chatter > 0 {
                m.chatter = 0;
                m.pings = 0;
                continue;
            }
            m.pings += 1;
            if m.pings > PING_TRIES {
                self.drop_machine(id, "no answer");
                continue;
            }
            let tcp = m.tcp;
            let ping = encode::ping(self.system_id, self.tick(), self.o.version);
            self.send_tcp_to(tcp, &ping);
        }
    }
    /// `dropMachine`: the host tells the others to delete its players.
    fn drop_machine(&mut self, id: u32, why: &str) {
        self.log(format!("machine {id} gone ({why})"));
        if self.session.as_ref().is_some_and(|s| s.is_host) {
            let ids: Vec<u32> = self.players.iter().filter(|p| p.system_player_id == id || p.id == id).map(|p| p.id).collect();
            for pid in ids {
                for (m, tcp) in self.remote_machines() {
                    if m != id {
                        let body = encode::delete_player(pid, self.o.version);
                        self.send_tcp_to(tcp, &body);
                    }
                }
            }
        }
        self.remove_player(id);
        self.after_loss();
    }
    /// `lostConnection`: when a closed connection was the way to a machine, one probe; a refused one means it left.
    fn lost_connection(&mut self, ip: Ipv4Addr, port: u16) {
        if self.session.is_none() {
            return;
        }
        for (id, tcp) in self.remote_machines() {
            if tcp != Some(Endpoint { ip, port }) {
                continue;
            }
            let core = self.me.clone();
            thread::spawn(move || match TcpStream::connect(SocketAddrV4::new(ip, port)) {
                Ok(s) => {
                    let _ = s.shutdown(Shutdown::Write);
                }
                Err(_) => {
                    with(&core, |c| {
                        if c.has(id) {
                            c.drop_machine(id, "connection lost");
                        }
                    });
                }
            });
        }
    }
    /// `afterLoss`: when the host left, the system player with the lowest ID left becomes the host.
    fn after_loss(&mut self) {
        let Some(s) = self.session.as_ref() else { return };
        if s.is_host || self.has(s.host_id) {
            return;
        }
        if s.desc.flags & sflag::MIGRATEHOST == 0 {
            self.close("session lost");
            return;
        }
        let lowest = self.players.iter().filter(|p| p.system()).map(|p| p.id).min();
        if lowest == Some(self.system_id) {
            self.become_host();
        }
    }
    /// `becomeHost`: IAMNAMESERVER to every machine.
    fn become_host(&mut self) {
        let system_id = self.system_id;
        let ids_used: Vec<u32> = self.players.iter().map(|p| p.id).collect();
        let Some(s) = self.session.as_mut() else { return };
        s.is_host = true;
        s.host_id = system_id;
        let mut ids = IdAllocator::new(s.desc.reserved1, random_u32() & 0xffff);
        for id in ids_used {
            ids.claim(id);
        }
        s.ids = Some(ids);
        if let Some(p) = self.get_mut(system_id) {
            p.flags |= pflag::NAMESERVER;
        }
        if let Err(e) = self.open_enum_ports() {
            self.log(format!("enumeration port: {e}"));
        }
        for (id, tcp) in self.remote_machines() {
            let body = encode::i_am_name_server(id, system_id, encode::NAMESERVER_FLAGS, self.tcp_port, self.udp_port, self.o.version);
            self.send_tcp_to(tcp, &body);
        }
        self.emit_host(system_id, true);
    }
    /// `setHost`: another machine said it is the host now.
    fn set_host(&mut self, id: u32) {
        let old = self.host_id();
        if let Some(p) = self.get_mut(old) {
            p.flags &= !pflag::NAMESERVER;
        }
        if let Some(s) = self.session.as_mut() {
            s.host_id = id;
        }
        if let Some(p) = self.get_mut(id) {
            p.flags |= pflag::NAMESERVER;
        }
        self.emit_host(id, false);
    }

    // ---- Life cycle ----

    fn start_listener(&mut self, l: TcpListener) -> Result<Listener, String> {
        l.set_nonblocking(true).map_err(|e| e.to_string())?;
        let stop = Arc::new(AtomicBool::new(false));
        let core = self.me.clone();
        let flag = stop.clone();
        let inbound = self.inbound.clone();
        thread::spawn(move || accept_thread(core, inbound, l, flag));
        Ok(Listener { stop })
    }
    fn start_udp(&mut self, sock: UdpSocket) -> Result<Udp, String> {
        let _ = sock.set_broadcast(true);
        let reader = sock.try_clone().map_err(|e| e.to_string())?;
        reader.set_read_timeout(Some(POLL)).map_err(|e| e.to_string())?;
        let stop = Arc::new(AtomicBool::new(false));
        let core = self.me.clone();
        let flag = stop.clone();
        let inbound = self.inbound.clone();
        thread::spawn(move || udp_thread(core, inbound, reader, flag));
        Ok(Udp { sock, stop })
    }
    /// `start`: the TCP and UDP ports, the first free in each range.
    fn start(&mut self) -> Result<Ports, String> {
        if self.tcp_server.is_some() {
            return Ok(Ports { tcp_port: self.tcp_port, udp_port: self.udp_port });
        }
        let bind = self.o.bind;
        let tcp = listen_range(self.o.tcp_ports.clone(), |p| TcpListener::bind((bind, p)))?;
        self.tcp_port = tcp.local_addr().map_err(|e| e.to_string())?.port();
        self.tcp_server = Some(self.start_listener(tcp)?);
        let udp = listen_range(self.o.udp_ports.clone(), |p| UdpSocket::bind((bind, p)))?;
        self.udp_port = udp.local_addr().map_err(|e| e.to_string())?.port();
        self.udp = Some(self.start_udp(udp)?);
        Ok(Ports { tcp_port: self.tcp_port, udp_port: self.udp_port })
    }
    /// `leave`: our players are deleted on every machine (3.1.4.5), then the session closes down.
    fn leave(&mut self) {
        if self.session.is_none() {
            return;
        }
        let mut mine: Vec<u32> = self.players.iter().filter(|p| p.local && !p.system()).map(|p| p.id).collect();
        mine.push(self.system_id);
        for (_, tcp) in self.remote_machines() {
            for &id in &mine {
                if id != 0 {
                    let body = encode::delete_player(id, self.o.version);
                    self.send_tcp_to(tcp, &body);
                }
            }
        }
        self.reset_session();
    }
    /// `resetSession`. The waiters fail ("Left the session"); outgoing connections end 200 ms later.
    fn reset_session(&mut self) {
        self.session = None;
        self.players.clear();
        self.system_id = 0;
        self.player_id = 0;
        self.stop_pings();
        self.waiting.clear();
        let core = self.me.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(LINGER_MS));
            with(&core, |c| {
                for (_, conn) in c.outgoing.drain() {
                    let _ = conn.tx.send(Wire::End);
                }
            });
        });
        if let Some(u) = self.enum_udp.take() {
            u.stop.store(true, Ordering::SeqCst);
        }
        if let Some(l) = self.enum_tcp.take() {
            l.stop.store(true, Ordering::SeqCst);
        }
    }
    /// `close`: the session ended without our asking.
    fn close(&mut self, reason: &str) {
        let was = self.session.is_some();
        self.reset_session();
        if was {
            self.emit(DpEvent::Lost { reason: reason.to_string() });
        }
    }
    /// What `stop` does after its wait: every socket closes.
    fn shut_down(&mut self) {
        for (_, s) in self.incoming.drain() {
            let _ = s.shutdown(Shutdown::Both);
        }
        for (_, c) in self.outgoing.drain() {
            let _ = c.tx.send(Wire::Destroy);
        }
        for l in [self.tcp_server.take(), self.enum_tcp.take()].into_iter().flatten() {
            l.stop.store(true, Ordering::SeqCst);
        }
        for u in [self.udp.take(), self.enum_udp.take()].into_iter().flatten() {
            u.stop.store(true, Ordering::SeqCst);
        }
    }
}

impl Drop for Core {
    /// The last handle gone without `stop`: the sockets close all the same, so no thread waits on them.
    fn drop(&mut self) {
        self.shut_down();
    }
}

/// `listenRange`: the first port in the range that binds; a port in use or refused is skipped.
fn listen_range<T>(range: RangeInclusive<u16>, mut make: impl FnMut(u16) -> std::io::Result<T>) -> Result<T, String> {
    let (lo, hi) = (*range.start(), *range.end());
    for port in range {
        match make(port) {
            Ok(t) => return Ok(t),
            Err(e) if matches!(e.kind(), ErrorKind::AddrInUse | ErrorKind::PermissionDenied) => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
    Err(format!("No free port in {lo}-{hi}"))
}

/// What the socket threads hand the node, through one channel to one dispatching thread, so the node handles it in
/// the order it was read whichever socket it came on (as Node's event loop does): a TCP 0x14 never overtakes the
/// UDP 0x87 sent before it.
enum Inbound {
    Message { body: Vec<u8>, from: From },
    Log(String),
    /// An outgoing connection closed (`socket.on("close")`).
    Closed { ip: Ipv4Addr, port: u16, id: u64 },
}

impl Core {
    fn inbound(&mut self, m: Inbound) {
        match m {
            Inbound::Message { body, from } => self.receive(&body, from),
            Inbound::Log(text) => self.log(text),
            Inbound::Closed { ip, port, id } => self.conn_closed(ip, port, id),
        }
    }
}

fn dispatch_thread(core: Weak<Mutex<Core>>, rx: Receiver<Inbound>) {
    loop {
        match rx.recv_timeout(Duration::from_millis(500)) {
            Ok(m) => {
                if with(&core, |c| c.inbound(m)).is_none() {
                    break;
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                if core.strong_count() == 0 {
                    break;
                }
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

/// Reads a TCP stream's messages into the node; the stream reader is the connection's own.
fn read_stream(core: &Weak<Mutex<Core>>, tx: &Sender<Inbound>, mut s: TcpStream, ip: Ipv4Addr, incoming: bool) {
    let mut reader = StreamReader::default();
    let mut buf = vec![0u8; 65536];
    loop {
        let n = match s.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        let r = reader.push(&buf[..n], |p, body| {
            let _ = tx.send(Inbound::Message { body: body.to_vec(), from: From { ip, port: p.sockaddr.port, via: Via::Tcp } });
        });
        if let Err(e) = &r {
            if incoming {
                let _ = tx.send(Inbound::Log(format!("tcp from {ip}: {e}")));
            }
        }
        if core.strong_count() == 0 || r.is_err() {
            let _ = s.shutdown(Shutdown::Both);
            break;
        }
    }
}

fn accept_thread(core: Weak<Mutex<Core>>, tx: Sender<Inbound>, l: TcpListener, stop: Arc<AtomicBool>) {
    while !stop.load(Ordering::SeqCst) {
        match l.accept() {
            Ok((s, addr)) => {
                let _ = s.set_nonblocking(false);
                let ip = v4(addr);
                let Ok(clone) = s.try_clone() else { continue };
                let Some(id) = with(&core, |c| {
                    c.next_conn += 1;
                    c.incoming.insert(c.next_conn, clone);
                    c.next_conn
                }) else {
                    break;
                };
                let (core, tx) = (core.clone(), tx.clone());
                thread::spawn(move || {
                    read_stream(&core, &tx, s, ip, true);
                    with(&core, |c| c.incoming.remove(&id));
                });
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => thread::sleep(POLL),
            Err(_) => thread::sleep(POLL),
        }
        if core.strong_count() == 0 {
            break;
        }
    }
}

fn udp_thread(core: Weak<Mutex<Core>>, tx: Sender<Inbound>, sock: UdpSocket, stop: Arc<AtomicBool>) {
    let mut buf = vec![0u8; 65536];
    while !stop.load(Ordering::SeqCst) {
        match sock.recv_from(&mut buf) {
            Ok((n, addr)) => {
                let ip = v4(addr);
                let (prefix, body) = dplay::split_datagram(&buf[..n]);
                let port = prefix.map_or(0, |p| p.sockaddr.port);
                if tx.send(Inbound::Message { body: body.to_vec(), from: From { ip, port, via: Via::Udp } }).is_err() {
                    break;
                }
            }
            // A timeout lets the thread see `stop`; Windows reports an earlier datagram's ICMP refusal here too.
            Err(_) => {
                if core.strong_count() == 0 {
                    break;
                }
            }
        }
    }
}

fn outgoing_thread(core: Weak<Mutex<Core>>, tx: Sender<Inbound>, ip: Ipv4Addr, port: u16, id: u64, dead: Arc<AtomicBool>, rx: Receiver<Wire>) {
    let closed = Arc::new(AtomicBool::new(false));
    let on_close = {
        let (tx, dead, closed) = (tx.clone(), dead.clone(), closed.clone());
        move || {
            dead.store(true, Ordering::SeqCst);
            if !closed.swap(true, Ordering::SeqCst) {
                let _ = tx.send(Inbound::Closed { ip, port, id });
            }
        }
    };
    let mut s = match TcpStream::connect(SocketAddrV4::new(ip, port)) {
        Ok(s) => s,
        Err(e) => {
            dead.store(true, Ordering::SeqCst);
            let _ = tx.send(Inbound::Log(format!("connect {ip}:{port}: {e}")));
            on_close();
            return;
        }
    };
    let _ = s.set_nodelay(true);
    // What the other side sends back on our own connection is read too.
    if let Ok(r) = s.try_clone() {
        let on_close = on_close.clone();
        thread::spawn(move || {
            read_stream(&core, &tx, r, ip, false);
            on_close();
        });
    }
    for w in rx {
        match w {
            Wire::Data(bytes) => {
                if s.write_all(&bytes).is_err() {
                    let _ = s.shutdown(Shutdown::Both);
                    break;
                }
            }
            Wire::End => {
                let _ = s.shutdown(Shutdown::Write);
                break;
            }
            Wire::Destroy => {
                let _ = s.shutdown(Shutdown::Both);
                break;
            }
        }
    }
}

fn wait_reply(rx: &Receiver<(SystemMessage, From)>, ms: u64, cmd: u16) -> Result<(SystemMessage, From), String> {
    match rx.recv_timeout(Duration::from_millis(ms)) {
        Ok(r) => Ok(r),
        Err(RecvTimeoutError::Timeout) => Err(format!("No reply ({cmd})")),
        Err(RecvTimeoutError::Disconnected) => Err("Left the session".into()),
    }
}

/// A DirectPlay node. JS: the object `createDirectPlay` returns. Cloning gives another handle on the same node.
#[derive(Clone)]
pub struct DirectPlay {
    core: Shared,
}

impl DirectPlay {
    /// `createDirectPlay(options)`: nothing opens until `start`, `enumerate`, `host` or `join`.
    pub fn new(options: DirectPlayOptions) -> DirectPlay {
        let (inbound, rx) = crossbeam_channel::unbounded();
        let core = Arc::new_cyclic(|me| {
            Mutex::new(Core {
                me: me.clone(),
                inbound,
                o: options,
                epoch: Instant::now(),
                subs: Vec::new(),
                tcp_server: None,
                udp: None,
                enum_udp: None,
                enum_tcp: None,
                tcp_port: 0,
                udp_port: 0,
                outgoing: HashMap::new(),
                incoming: HashMap::new(),
                next_conn: 0,
                waiting: Vec::new(),
                next_wait: 0,
                enumerating: None,
                session: None,
                players: Vec::new(),
                system_id: 0,
                player_id: 0,
                last_local_create: None,
                ping_gen: 0,
                pinging: false,
            })
        });
        let weak = Arc::downgrade(&core);
        thread::spawn(move || dispatch_thread(weak, rx));
        DirectPlay { core }
    }

    /// `on(...)`: every event from now on, in order. Drop the receiver to unsubscribe.
    pub fn subscribe(&self) -> Receiver<DpEvent> {
        let (tx, rx) = crossbeam_channel::unbounded();
        lock(&self.core).subs.push((tx, false));
        rx
    }

    /// The `"log"` events alone, from now on.
    pub fn subscribe_log(&self) -> Receiver<DpEvent> {
        let (tx, rx) = crossbeam_channel::unbounded();
        lock(&self.core).subs.push((tx, true));
        rx
    }

    /// `start`: opens the TCP and UDP ports.
    pub fn start(&self) -> Result<Ports, String> {
        lock(&self.core).start()
    }

    /// `enumerate(hostIp, { timeoutMs, password, all })`: the sessions a host offers (`Some(ip)`: UDP and TCP to its
    /// port 47624), or on the local network (`None`: a UDP broadcast). Blocks for `timeout_ms`.
    pub fn enumerate(&self, host_ip: Option<Ipv4Addr>, timeout_ms: u64, password: &str, all: bool) -> Result<Vec<FoundSession>, String> {
        let (body, tcp_port, enum_port) = {
            let mut c = lock(&self.core);
            c.start()?;
            c.enumerating = Some(Vec::new());
            let flags = if all { enum_flags::ALL } else { enum_flags::AVAILABLE };
            let body = encode::enum_sessions(&c.o.application, flags, password, c.o.version);
            let target = host_ip.unwrap_or(Ipv4Addr::BROADCAST);
            let enum_port = c.o.enum_port;
            c.send_system_udp(target, enum_port, &body);
            (body, c.tcp_port, enum_port)
        };
        if let Some(ip) = host_ip {
            // Some hosts listen over TCP on 47624 too.
            thread::spawn(move || {
                if let Ok(mut s) = TcpStream::connect(SocketAddrV4::new(ip, enum_port)) {
                    let _ = s.write_all(&dplay::frame(&body, tcp_port));
                    thread::sleep(Duration::from_millis(ENUM_TCP_MS));
                    let _ = s.shutdown(Shutdown::Write);
                }
            });
        }
        thread::sleep(Duration::from_millis(timeout_ms));
        Ok(lock(&self.core).enumerating.take().unwrap_or_default())
    }

    /// `host(options)`: this machine's system player and game player IDs. MTM2's flags are 0x46.
    pub fn host(&self, opts: HostOptions) -> Result<(u32, u32), String> {
        let mut c = lock(&self.core);
        if c.session.is_some() {
            return Err("Already in a session".into());
        }
        c.start()?;
        let key = random_u32();
        let desc = SessionDesc {
            size: 80,
            flags: opts.flags,
            instance: random_guid(),
            application: c.o.application,
            max_players: opts.max_players,
            current_players: 0,
            reserved1: key,
            reserved2: 0,
            user: opts.user,
        };
        c.session = Some(Session {
            is_host: true,
            name: opts.name,
            password: opts.password,
            desc,
            host_id: 0,
            ids: Some(IdAllocator::new(key, random_u32() & 0xffff)),
        });
        c.open_enum_ports()?;
        let system_id = c.session.as_mut().and_then(|s| s.ids.as_mut()).map_or(0, |ids| ids.next());
        c.system_id = system_id;
        if let Some(s) = c.session.as_mut() {
            s.host_id = system_id;
        }
        let rec = c.own_record(system_id, pflag::SYSTEM | pflag::NAMESERVER | pflag::INGROUP, "");
        c.set(rec);
        if let Some(me) = opts.player_name {
            let pid = c.session.as_mut().and_then(|s| s.ids.as_mut()).map_or(0, |ids| ids.next());
            c.player_id = pid;
            let rec = c.own_record(pid, 0, &me);
            c.add_player(rec);
        }
        c.start_pings();
        c.emit_host(system_id, true);
        Ok((system_id, c.player_id))
    }

    /// `join(found, { playerName, password })`: returns once this machine's game player exists everywhere, with its
    /// system player and game player IDs. Blocks through the join's requests.
    pub fn join(&self, found: &FoundSession, player_name: &str, password: &str) -> Result<(u32, u32), String> {
        let host = found.host;
        let version;
        let ask = {
            let mut c = lock(&self.core);
            if c.session.is_some() {
                return Err("Already in a session".into());
            }
            c.start()?;
            version = c.o.version;
            let ask = c.expect(cmd::REQUESTPLAYERREPLY, Box::new(|_, _| true));
            c.send_tcp(host.ip, host.port, &encode::request_player_id(pflag::SYSTEM | pflag::LOCAL, version));
            ask
        };
        let (reply, _) = wait_reply(&ask.1, REQUEST_MS, cmd::REQUESTPLAYERREPLY).inspect_err(|_| lock(&self.core).unwait(ask.0))?;
        let SystemBody::RequestPlayerReply { id, result } = reply.body else { return Err("Refused".into()) };
        if result != 0 {
            return Err(if result == dperr::NONEWPLAYERS { "The session is full.".into() } else { format!("Refused (0x{result:x})") });
        }
        let (rx, waits) = {
            let mut c = lock(&self.core);
            c.system_id = id;
            // The table, or a refusal, whichever comes first.
            let (tx, rx) = crossbeam_channel::bounded(2);
            let mut waits = Vec::new();
            for command in [cmd::SUPERENUMPLAYERSREPLY, cmd::ADDFORWARDREPLY] {
                c.next_wait += 1;
                let wid = c.next_wait;
                c.waiting.push(Waiter { id: wid, cmd: command, matcher: Box::new(|_, _| true), tx: tx.clone() });
                waits.push(wid);
            }
            let me = c.own(id, pflag::SYSTEM | pflag::INGROUP | pflag::LOCAL, "");
            let tick = c.tick();
            c.send_tcp(host.ip, host.port, &encode::add_forward_request(0, id, &me, password, tick, version));
            (rx, waits)
        };
        let got = wait_reply(&rx, ADDFORWARD_MS + REQUEST_MS, cmd::SUPERENUMPLAYERSREPLY);
        {
            let mut c = lock(&self.core);
            for w in waits {
                c.unwait(w);
            }
        }
        let (table, _) = got?;
        let (desc, name, players) = match table.body {
            SystemBody::AddForwardReply { error } => return Err(format!("Join refused (0x{error:x})")),
            SystemBody::SuperEnumPlayersReply { desc, name, players, .. } => (desc, name, players),
            _ => return Err("Join refused".into()),
        };
        let ask2 = {
            let mut c = lock(&self.core);
            c.session = Some(Session {
                is_host: false,
                name: if name.is_empty() { found.name.clone() } else { name },
                password: password.to_string(),
                desc,
                host_id: 0,
                ids: None,
            });
            let system_id = c.system_id;
            for p in &players {
                if p.id == system_id {
                    continue;
                }
                // The host's own players come with address 0.0.0.0: the host's.
                let r = c.record(Info::super_packed(p), host.ip);
                if p.flags & pflag::NAMESERVER != 0 {
                    if let Some(s) = c.session.as_mut() {
                        s.host_id = p.id;
                    }
                }
                c.add_player(r);
            }
            let rec = c.own_record(system_id, pflag::SYSTEM | pflag::INGROUP, "");
            c.set(rec);
            // Now the game player (3.1.4.4): an ID from the host, then CREATEPLAYER to every machine.
            let ask = c.expect(cmd::REQUESTPLAYERREPLY, Box::new(|_, _| true));
            c.host_send(&encode::request_player_id(pflag::LOCAL, version));
            ask
        };
        let (reply, _) = wait_reply(&ask2.1, REQUEST_MS, cmd::REQUESTPLAYERREPLY).inspect_err(|_| lock(&self.core).unwait(ask2.0))?;
        let SystemBody::RequestPlayerReply { id: pid, result } = reply.body else { return Err("The session is full.".into()) };
        if result != 0 {
            return Err("The session is full.".into());
        }
        let mut c = lock(&self.core);
        c.player_id = pid;
        let rec = c.own_record(pid, 0, player_name);
        c.add_player(rec);
        c.last_local_create = Some(Instant::now());
        let mine = c.own(pid, 0, player_name);
        for (_, tcp) in c.remote_machines() {
            let body = encode::create_player(pid, &mine, version);
            c.send_tcp_to(tcp, &body);
        }
        c.start_pings();
        let h = c.host_id();
        c.emit_host(h, false);
        Ok((c.system_id, pid))
    }

    /// `send(to, payload, { guaranteed })` from our game player: `to` a player, or 0 for every other player. Returns
    /// how many players it went to.
    pub fn send(&self, to: u32, payload: &[u8], guaranteed: bool) -> usize {
        let mut c = lock(&self.core);
        let from = c.player_id;
        c.send(to, payload, guaranteed, from)
    }

    /// `send(to, payload, { guaranteed, from })` from another of this machine's players.
    pub fn send_from(&self, from: u32, to: u32, payload: &[u8], guaranteed: bool) -> usize {
        lock(&self.core).send(to, payload, guaranteed, from)
    }

    /// `addLocalPlayer(name)`: another game player of this machine (the host only), made known everywhere.
    pub fn add_local_player(&self, name: &str) -> Result<u32, String> {
        let mut c = lock(&self.core);
        let Some(id) = c.session.as_mut().filter(|s| s.is_host).and_then(|s| s.ids.as_mut()).map(|ids| ids.next()) else {
            return Err("Only the host adds players here".into());
        };
        let rec = c.own_record(id, 0, name);
        c.add_player(rec);
        let info = c.own(id, 0, name);
        for (_, tcp) in c.remote_machines() {
            let body = encode::create_player(id, &info, c.o.version);
            c.send_tcp_to(tcp, &body);
        }
        Ok(id)
    }

    /// `removeLocalPlayer(id)`: one of this machine's game players removed everywhere (3.1.4.5).
    pub fn remove_local_player(&self, id: u32) -> bool {
        let mut c = lock(&self.core);
        if !c.get(id).is_some_and(|p| p.local && !p.system()) {
            return false;
        }
        for (_, tcp) in c.remote_machines() {
            let body = encode::delete_player(id, c.o.version);
            c.send_tcp_to(tcp, &body);
        }
        c.remove_player(id);
        true
    }

    /// `removeRemote(id)`: the host removes another machine: it is told so, the others delete its players.
    pub fn remove_remote(&self, id: u32) -> bool {
        let mut c = lock(&self.core);
        let Some((mid, tcp, local)) = c.machine_of(id).map(|m| (m.id, m.tcp, m.local)) else { return false };
        if !c.session.as_ref().is_some_and(|s| s.is_host) || local {
            return false;
        }
        let body = encode::you_are_dead(c.o.version);
        c.send_tcp_to(tcp, &body);
        c.drop_machine(mid, "removed");
        true
    }

    /// `leave`: our players are deleted on every machine; the node stays open for the next search.
    pub fn leave(&self) {
        lock(&self.core).leave();
    }

    /// `stop`: leave, wait 250 ms, close every socket. Blocks for the wait.
    pub fn stop(&self) {
        self.leave();
        thread::sleep(Duration::from_millis(STOP_MS));
        lock(&self.core).shut_down();
    }

    /// `ports()`.
    pub fn ports(&self) -> Ports {
        let c = lock(&self.core);
        Ports { tcp_port: c.tcp_port, udp_port: c.udp_port }
    }

    /// `self()`: the system player and game player IDs (0 outside a session).
    pub fn self_ids(&self) -> (u32, u32) {
        let c = lock(&self.core);
        (c.system_id, c.player_id)
    }

    /// `isHost()`.
    pub fn is_host(&self) -> bool {
        lock(&self.core).session.as_ref().is_some_and(|s| s.is_host)
    }

    /// `hostId()`: the host machine's system player, 0 outside a session.
    pub fn host_id(&self) -> u32 {
        lock(&self.core).host_id()
    }

    /// The host machine's game player (`hostPlayer()` in `openmtm2-bridge.mjs`).
    pub fn host_player(&self) -> Option<u32> {
        lock(&self.core).host_player()
    }

    /// `session()`.
    pub fn session(&self) -> Option<SessionSummary> {
        let c = lock(&self.core);
        c.session.as_ref().map(|s| SessionSummary { name: s.name.clone(), max_players: s.desc.max_players, flags: s.desc.flags, is_host: s.is_host })
    }

    /// `players()`: the game players, in the order first heard of.
    pub fn players(&self) -> Vec<PlayerSummary> {
        let c = lock(&self.core);
        c.players
            .iter()
            .filter(|p| !p.system())
            .map(|p| PlayerSummary { id: p.id, name: p.name().to_string(), local: p.local, system_player_id: p.system_player_id })
            .collect()
    }
}

/// A DirectPlay session as a [`Transport`] whose ids are game player DPIDs. Ports `makeTransport` in OpenMTM2's
/// `src/net/bridge-transport.js` together with the helper's wiring (`wire` in `openmtm2-bridge.mjs`): the host is the
/// host machine's game player, local players are not peers, and closing leaves the session.
pub struct DplayTransport {
    dp: DirectPlay,
    rx: Receiver<DpEvent>,
    me: PeerId,
    name: String,
    peers: Vec<PeerId>,
    host: Option<PeerId>,
    open: bool,
}

impl DplayTransport {
    /// `makeTransport(info)` after a `host` or `join` that subscribed with `rx` before it began (so the events that
    /// came before its answer wait in `rx`, as `begin`'s `early` keeps them).
    pub fn new(dp: DirectPlay, rx: Receiver<DpEvent>) -> DplayTransport {
        let me = dp.self_ids().1;
        let name = dp.session().map(|s| s.name).unwrap_or_default();
        let peers = dp.players().into_iter().filter(|p| !p.local).map(|p| p.id).collect();
        let host = if dp.is_host() { Some(me) } else { dp.host_player() };
        DplayTransport { dp, rx, me, name, peers, host, open: true }
    }
    /// `transport.name`: the session's name.
    pub fn name(&self) -> &str {
        &self.name
    }
    /// `transport.isHost()`.
    pub fn is_host(&self) -> bool {
        self.host == Some(self.me)
    }
    /// The node underneath.
    pub fn node(&self) -> &DirectPlay {
        &self.dp
    }
}

impl Transport for DplayTransport {
    fn self_id(&self) -> PeerId {
        self.me
    }
    fn peers(&self) -> Vec<PeerId> {
        self.peers.clone()
    }
    fn host(&self) -> Option<PeerId> {
        self.host
    }
    fn send(&mut self, to: Option<PeerId>, bytes: &[u8], reliable: bool) {
        if self.open {
            self.dp.send(to.unwrap_or(0), bytes, reliable);
        }
    }
    fn poll(&mut self) -> Vec<TransportEvent> {
        let mut out = Vec::new();
        for e in self.rx.try_iter() {
            match e {
                DpEvent::Player { id, name, joined, local: false, .. } => {
                    self.peers.retain(|&p| p != id);
                    if joined {
                        self.peers.push(id);
                    }
                    out.push(TransportEvent::Peer { id, name, joined });
                }
                DpEvent::Host { local, player_id, .. } => {
                    // No game player on the host machine reads as 0, where the page gets null.
                    self.host = if local { Some(self.me) } else { player_id };
                    out.push(TransportEvent::Host(self.host.unwrap_or(0)));
                }
                DpEvent::Lost { reason } => out.push(TransportEvent::Lost(reason)),
                DpEvent::Message { from, payload, .. } => out.push(TransportEvent::Message { from, bytes: payload }),
                DpEvent::Player { .. } | DpEvent::Log(_) => {}
            }
        }
        out
    }
    fn close(&mut self) {
        if self.open {
            self.open = false;
            self.dp.leave();
        }
    }
}
