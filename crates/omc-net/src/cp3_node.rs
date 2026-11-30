//! A Community Patch 3 direct connect node, native: hosts or joins a game of CP3's own UDP protocol, a star in which
//! the host relays everything (OpenMTM2 docs/MONSTER_EXE_ANALYSIS.md 14.5). Ports the OpenMTM2 Server project's
//! `cp3udp/node.js` (`createDirectConnect`); the datagrams are [`mtmnet::cp3udp`]'s. Written from the analysis; CP3's
//! author published no source code.
//!
//! A player's ID is its direct connect ID (the host 1, joiners from 2), and the game uses it as its player ID. A client
//! hears only of the host here; the game's own 0x81 packets tell it of the others.
//!
//! Threading, where `node.js` runs on Node's event loop: the node's state sits behind one mutex. One thread reads the
//! UDP socket and one runs the 25 ms tick (resends, pings, the roster, time-outs); `host` and `join` block the caller
//! where the JavaScript awaits. On Windows the firewall asks the player the first time the port is opened.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::thread;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender};
use mtmnet::cp3udp::{self, kind, Datagram, RosterEntry, DEFAULT_PORT, HOST_ID, MAX_PAYLOAD, MAX_PEERS, MAX_RELIABLE};

use crate::classic::lock;
use crate::transport::{PeerId, Transport, TransportEvent};

/// Timings in ms (14.5). JS: `node.js` `TIMING`; tests shorten them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timing {
    pub connect_every_ms: u64,
    pub connect_for_ms: u64,
    pub join_every_ms: u64,
    pub join_for_ms: u64,
    pub ping_every_ms: u64,
    pub roster_every_ms: u64,
    pub timeout_ms: u64,
    pub resend_min_ms: u64,
    pub resend_max_ms: u64,
    pub tick_ms: u64,
}

/// `TIMING`.
pub const TIMING: Timing = Timing {
    connect_every_ms: 200,
    connect_for_ms: 3000,
    join_every_ms: 150,
    join_for_ms: 4000,
    ping_every_ms: 1000,
    roster_every_ms: 2000,
    timeout_ms: 8000,
    resend_min_ms: 60,
    resend_max_ms: 1200,
    tick_ms: 25,
};

impl Default for Timing {
    fn default() -> Self {
        TIMING
    }
}

/// The round trip a new peer starts with, and how a sample is blended in (`RTT_START`, `RTT_KEEP`, `RTT_TAKE`).
const RTT_START: f64 = 100.0;
const RTT_KEEP: f64 = 0.875;
const RTT_TAKE: f64 = 0.125;
/// A sample this long or longer is ignored (`RTT_IGNORE`).
const RTT_IGNORE: i64 = 10000;
/// Early reliable messages held, recent sequence numbers remembered, unacknowledged messages at most (`HELD`,
/// `RECENT`, `UNACKED`).
const HELD: usize = 16;
const RECENT: usize = 256;
const UNACKED: usize = 64;
/// The truck state, the one game packet CP3 sends unreliably unless told otherwise (`STATE_PACKET`).
const STATE_PACKET: u8 = 0x02;
/// `leave` keeps the socket this long, so the goodbyes still go out.
const LEAVE_LINGER_MS: u64 = 100;
/// How often the reading thread looks whether the socket was closed.
const POLL: Duration = Duration::from_millis(20);

/// How a node is set up. JS: `createDirectConnect`'s `options` (`bind`, `timing`).
#[derive(Clone, Copy, Debug)]
pub struct DirectConnectOptions {
    pub bind: Ipv4Addr,
    pub timing: Timing,
}

impl Default for DirectConnectOptions {
    fn default() -> Self {
        DirectConnectOptions { bind: Ipv4Addr::UNSPECIFIED, timing: TIMING }
    }
}

/// What a node reports, as `dplay/provider.js` does so the helper treats both alike. JS: the `node.js` events.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cp3Event {
    /// `"player" { id, name, joined, local }`.
    Player { id: u32, name: String, joined: bool, local: bool },
    /// `"message" { from, to, payload }`.
    Message { from: u32, to: u32, payload: Vec<u8> },
    /// `"host" { id, local }`.
    Host { id: u32, local: bool },
    /// `"lost" { reason }`.
    Lost { reason: String },
    /// `"log"`.
    Log(String),
}

/// A player as `players()` lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cp3Player {
    pub id: u32,
    pub name: String,
    pub local: bool,
}

/// A datagram received, kept for a waiter.
#[derive(Clone, Debug)]
struct Got {
    kind: u8,
    b: u32,
    payload: Vec<u8>,
    ip: Ipv4Addr,
    port: u16,
}

struct Held {
    b: u32,
    c: u32,
    payload: Vec<u8>,
}

struct Unacked {
    bytes: Vec<u8>,
    sent_at: u64,
}

/// A peer. JS: `newPeer`'s object.
struct Peer {
    id: u32,
    ip: Ipv4Addr,
    port: u16,
    name: String,
    last_recv: u64,
    last_ping: u64,
    rtt: f64,
    send_seq: u32,
    expect: u32,
    recent: VecDeque<u32>,
    held: HashMap<u32, Held>,
    unacked: BTreeMap<u32, Unacked>,
}

type Test = Box<dyn Fn(&Got) -> bool + Send>;

struct Wait {
    id: u64,
    test: Test,
    tx: Sender<Got>,
}

struct Core {
    me: Weak<Mutex<Core>>,
    o: DirectConnectOptions,
    epoch: Instant,
    /// Subscribers; `true` for one that takes only the log.
    subs: Vec<(Sender<Cp3Event>, bool)>,
    sock: Option<UdpSocket>,
    stop: Option<Arc<AtomicBool>>,
    port: u16,
    self_id: u32,
    is_host: bool,
    host_id: u32,
    my_name: String,
    next_id: u32,
    roster: Vec<RosterEntry>,
    last_roster: u64,
    closed: bool,
    /// The tick thread's generation (`clearInterval(ticker)` bumps it).
    ticker: u64,
    /// Peers in the order added (a JS `Map`; a client has one, the host).
    peers: Vec<Peer>,
    waits: Vec<Wait>,
    next_wait: u64,
}

fn with<R>(core: &Weak<Mutex<Core>>, f: impl FnOnce(&mut Core) -> R) -> Option<R> {
    let core = core.upgrade()?;
    let mut c = lock(&core);
    Some(f(&mut c))
}

impl Core {
    /// `now()`: milliseconds on this node's clock (only ever compared with itself, or echoed back to it).
    fn now(&self) -> u64 {
        self.epoch.elapsed().as_millis() as u64
    }
    fn emit(&mut self, e: Cp3Event) {
        let log = matches!(e, Cp3Event::Log(_));
        self.subs.retain(|(s, logs_only)| (*logs_only && !log) || s.send(e.clone()).is_ok());
    }
    fn log(&mut self, text: String) {
        self.emit(Cp3Event::Log(text));
    }
    fn new_peer(&self, id: u32, ip: Ipv4Addr, port: u16, name: String) -> Peer {
        let now = self.now();
        Peer {
            id,
            ip,
            port,
            name,
            last_recv: now,
            last_ping: now,
            rtt: RTT_START,
            send_seq: 0,
            expect: 1,
            recent: VecDeque::new(),
            held: HashMap::new(),
            unacked: BTreeMap::new(),
        }
    }
    fn peer_index(&self, id: u32) -> Option<usize> {
        self.peers.iter().position(|p| p.id == id)
    }
    /// `peers.set`: replaced where it was, or added last.
    fn set_peer(&mut self, p: Peer) {
        match self.peer_index(p.id) {
            Some(i) => self.peers[i] = p,
            None => self.peers.push(p),
        }
    }
    /// `raw`: one datagram, unless the node is closed. A payload over the limit is not sent.
    fn raw(&self, ip: Ipv4Addr, port: u16, d: &Datagram<'_>) {
        if let Ok(bytes) = cp3udp::encode(d) {
            self.raw_bytes(ip, port, &bytes);
        }
    }
    fn raw_bytes(&self, ip: Ipv4Addr, port: u16, bytes: &[u8]) {
        if self.closed {
            return;
        }
        if let Some(s) = self.sock.as_ref() {
            let _ = s.send_to(bytes, SocketAddrV4::new(ip, port));
        }
    }
    /// `rto`: the resend time from the peer's round trip.
    fn rto(&self, p: &Peer) -> u64 {
        let t = self.o.timing;
        (p.rtt * 1.5).clamp(t.resend_min_ms as f64, t.resend_max_ms as f64) as u64
    }

    // ---- Sending ----

    /// `sendReliable`.
    fn send_reliable(&mut self, at: usize, payload: &[u8], from: u32, to: u32) -> bool {
        let now = self.now();
        let p = &mut self.peers[at];
        if p.unacked.len() >= UNACKED {
            let id = p.id;
            self.log(format!("peer {id}: too many unacknowledged messages"));
            return false;
        }
        p.send_seq = p.send_seq.wrapping_add(1);
        let seq = p.send_seq;
        let Ok(bytes) = cp3udp::encode(&Datagram { kind: kind::RELIABLE, a: seq, b: from, c: to, payload }) else { return false };
        p.unacked.insert(seq, Unacked { bytes: bytes.clone(), sent_at: now });
        let (ip, port) = (p.ip, p.port);
        self.raw_bytes(ip, port, &bytes);
        true
    }
    /// `toPeer`: data to a peer, reliably or not, from `from` to `to` (0 for all).
    fn send_to_peer(&mut self, at: usize, payload: &[u8], reliable: bool, from: u32, to: u32) -> bool {
        if reliable {
            return self.send_reliable(at, payload, from, to);
        }
        let (ip, port) = (self.peers[at].ip, self.peers[at].port);
        self.raw(ip, port, &Datagram { kind: kind::DATA, a: 0, b: from, c: to, payload });
        true
    }
    /// `send`: everything reliable but the truck state, unless `guaranteed` asks for it.
    fn send(&mut self, to: u32, payload: &[u8], guaranteed: bool) -> Result<usize, String> {
        if self.self_id == 0 {
            return Ok(0);
        }
        let reliable = guaranteed || payload.first() != Some(&STATE_PACKET);
        if payload.len() > if reliable { MAX_RELIABLE } else { MAX_PAYLOAD } {
            return Err("Message too large".into());
        }
        let mut n = 0;
        let from = self.self_id;
        for at in 0..self.peers.len() {
            // A client sends everything to the host, which relays; the host sends to the peers the target matches.
            if self.is_host && to != 0 && self.peers[at].id != to {
                continue;
            }
            if self.send_to_peer(at, payload, reliable, from, to) {
                n += 1;
            }
        }
        Ok(n)
    }

    // ---- Receiving ----

    /// `arrived`: a game message for this machine, or one the host passes on.
    fn arrived(&mut self, from: u32, to: u32, payload: &[u8], reliable: bool, via: Option<u32>) {
        if self.is_host && from != self.self_id {
            for at in 0..self.peers.len() {
                let id = self.peers[at].id;
                if Some(id) != via && (to == 0 || id == to) {
                    self.send_to_peer(at, payload, reliable, from, to);
                }
            }
            if to != 0 && to != self.self_id {
                return;
            }
        }
        self.emit(Cp3Event::Message { from, to, payload: payload.to_vec() });
    }

    /// `onDatagram`.
    fn on_datagram(&mut self, bytes: &[u8], ip: Ipv4Addr, port: u16) {
        let Some(d) = cp3udp::decode(bytes) else { return };
        let now = self.now();
        let at = self.peers.iter().position(|p| p.ip == ip && p.port == port);
        if let Some(i) = at {
            self.peers[i].last_recv = now;
        }
        let got = Got { kind: d.kind, b: d.b, payload: d.payload.to_vec(), ip, port };
        let mut i = 0;
        while i < self.waits.len() {
            if (self.waits[i].test)(&got) {
                let w = self.waits.remove(i);
                let _ = w.tx.send(got.clone());
            } else {
                i += 1;
            }
        }
        let via = at.map(|i| self.peers[i].id);
        match d.kind {
            kind::DATA => self.arrived(d.b, d.c, d.payload, false, via),
            kind::RELIABLE => {
                let Some(i) = at else { return };
                let self_id = self.self_id;
                let ack = Datagram { kind: kind::ACK, a: d.a, b: self_id, c: 0, payload: &[] };
                let p = &self.peers[i];
                // Had already (delivered, or held): acknowledged again, not used again.
                if d.a < p.expect || p.held.contains_key(&d.a) || p.recent.contains(&d.a) {
                    self.raw(ip, port, &ack);
                    return;
                }
                // Ours: an early message that cannot be held is not acknowledged, so it comes again. CP3 acknowledges
                // every copy first and loses that one (MONSTER_EXE_ANALYSIS.md 14.5); both work with either.
                if d.a > p.expect && (p.held.len() >= HELD || d.payload.len() > MAX_RELIABLE) {
                    return;
                }
                self.raw(ip, port, &ack);
                let p = &mut self.peers[i];
                p.recent.push_back(d.a);
                if p.recent.len() > RECENT {
                    p.recent.pop_front();
                }
                if d.a == p.expect {
                    self.arrived(d.b, d.c, d.payload, true, via);
                    // Those that came early, in order (the peer is still at `i`: arriving adds or removes none).
                    loop {
                        let p = &mut self.peers[i];
                        p.expect = p.expect.wrapping_add(1);
                        let Some(next) = p.held.remove(&p.expect) else { break };
                        self.arrived(next.b, next.c, &next.payload, true, via);
                    }
                } else {
                    p.held.insert(d.a, Held { b: d.b, c: d.c, payload: d.payload.to_vec() });
                }
            }
            kind::ACK => {
                if let Some(i) = at {
                    self.peers[i].unacked.remove(&d.a);
                }
            }
            kind::CONNECT => {
                if self.is_host {
                    self.raw(ip, port, &Datagram { kind: kind::CONNECTED, a: 0, b: self.self_id, c: 0, payload: &[] });
                }
            }
            kind::JOIN => {
                if !self.is_host {
                    return;
                }
                let id = match at {
                    Some(i) => self.peers[i].id,
                    None => {
                        if self.peers.len() >= MAX_PEERS {
                            return;
                        }
                        let id = self.next_id;
                        self.next_id += 1;
                        let q = self.new_peer(id, ip, port, cp3udp::read_name(d.payload));
                        let name = q.name.clone();
                        self.peers.push(q);
                        let who = if name.is_empty() { "a player" } else { &name };
                        self.log(format!("{who} joined as {id} from {ip}:{port}"));
                        self.emit(Cp3Event::Player { id, name, joined: true, local: false });
                        id
                    }
                };
                let payload = cp3udp::id_payload(id);
                self.raw(ip, port, &Datagram { kind: kind::WELCOME, a: 0, b: self.self_id, c: 0, payload: &payload });
            }
            kind::LEAVE => {
                let Some(i) = at else { return };
                if self.is_host {
                    let id = self.peers[i].id;
                    self.drop_peer(id, "left");
                } else {
                    self.end("the host left");
                }
            }
            kind::PING => {
                self.raw(ip, port, &Datagram { kind: kind::PONG, a: d.a, b: self.self_id, c: 0, payload: &[] });
            }
            kind::PONG => {
                let Some(i) = at else { return };
                // `(now() >>> 0) - d.a`: our clock's low 32 bits, less the echoed time, as a signed difference.
                let sample = i64::from(now as u32) - i64::from(d.a);
                if (0..RTT_IGNORE).contains(&sample) {
                    let p = &mut self.peers[i];
                    p.rtt = p.rtt * RTT_KEEP + sample as f64 * RTT_TAKE;
                }
            }
            kind::ROSTER if !self.is_host => {
                if let Some(r) = cp3udp::decode_roster(d.payload) {
                    self.roster = r;
                }
            }
            _ => {}
        }
    }

    // ---- Upkeep ----

    /// `drop`.
    fn drop_peer(&mut self, id: u32, reason: &str) {
        let Some(i) = self.peer_index(id) else { return };
        let p = self.peers.remove(i);
        self.log(format!("peer {id} gone ({reason})"));
        self.emit(Cp3Event::Player { id, name: p.name, joined: false, local: false });
    }

    /// `tick`: the roster (host), resends, pings and time-outs.
    fn tick(&mut self) {
        let t = self.o.timing;
        let now = self.now();
        if self.is_host && now - self.last_roster >= t.roster_every_ms {
            self.last_roster = now;
            let entries: Vec<RosterEntry> = self.peers.iter().map(|p| RosterEntry { id: p.id, ip: p.ip, port: p.port }).collect();
            let list = cp3udp::encode_roster(&entries);
            for p in &self.peers {
                self.raw(p.ip, p.port, &Datagram { kind: kind::ROSTER, a: 0, b: self.self_id, c: 0, payload: &list });
            }
        }
        let ids: Vec<u32> = self.peers.iter().map(|p| p.id).collect();
        for id in ids {
            let Some(i) = self.peer_index(id) else { continue };
            let rto = self.rto(&self.peers[i]);
            let (ip, port) = (self.peers[i].ip, self.peers[i].port);
            let mut resend = Vec::new();
            for u in self.peers[i].unacked.values_mut() {
                if now - u.sent_at >= rto {
                    u.sent_at = now;
                    resend.push(u.bytes.clone());
                }
            }
            for bytes in resend {
                self.raw_bytes(ip, port, &bytes);
            }
            if now - self.peers[i].last_ping >= t.ping_every_ms {
                self.peers[i].last_ping = now;
                self.raw(ip, port, &Datagram { kind: kind::PING, a: now as u32, b: self.self_id, c: 0, payload: &[] });
            }
            if now - self.peers[i].last_recv >= t.timeout_ms {
                if self.is_host {
                    self.drop_peer(id, "no answer");
                } else {
                    self.migrate(id);
                }
            }
        }
    }

    /// `migrate`: the host went quiet (14.5); the lowest ID in its last roster takes over.
    fn migrate(&mut self, lost: u32) {
        let Some(i) = self.peer_index(lost) else { return };
        let lost_peer = self.peers.remove(i);
        let next = self.roster.iter().filter(|r| r.id != lost).min_by_key(|r| r.id).copied();
        let Some(next) = next else {
            self.end("the host is gone");
            return;
        };
        self.emit(Cp3Event::Player { id: lost, name: lost_peer.name, joined: false, local: false });
        if next.id == self.self_id {
            self.is_host = true;
            self.host_id = self.self_id;
            let roster = self.roster.clone();
            for r in &roster {
                if r.id != self.self_id && r.id != lost && self.peer_index(r.id).is_none() {
                    let p = self.new_peer(r.id, r.ip, r.port, String::new());
                    self.peers.push(p);
                }
            }
            self.next_id = roster.iter().map(|r| r.id).chain([self.self_id]).max().unwrap_or(self.self_id) + 1;
            self.log("this machine is the host now".into());
            let id = self.self_id;
            self.emit(Cp3Event::Host { id, local: true });
        } else {
            self.host_id = next.id;
            let p = self.new_peer(next.id, next.ip, next.port, String::new());
            self.set_peer(p);
            self.log(format!("the host is now {}", next.id));
            self.emit(Cp3Event::Host { id: next.id, local: false });
        }
    }

    // ---- Life cycle ----

    /// `open`: the socket and the tick.
    fn open(&mut self, port: u16) -> Result<(), String> {
        self.closed = false;
        let sock = UdpSocket::bind((self.o.bind, port)).map_err(|e| e.to_string())?;
        self.port = sock.local_addr().map_err(|e| e.to_string())?.port();
        let reader = sock.try_clone().map_err(|e| e.to_string())?;
        reader.set_read_timeout(Some(POLL)).map_err(|e| e.to_string())?;
        let stop = Arc::new(AtomicBool::new(false));
        self.sock = Some(sock);
        self.stop = Some(stop.clone());
        let core = self.me.clone();
        thread::spawn(move || read_thread(core, reader, stop));
        self.ticker += 1;
        let gen = self.ticker;
        let every = Duration::from_millis(self.o.timing.tick_ms.max(1));
        let core = self.me.clone();
        thread::spawn(move || loop {
            thread::sleep(every);
            let go = with(&core, |c| {
                if c.ticker != gen {
                    return false;
                }
                c.tick();
                true
            });
            if go != Some(true) {
                break;
            }
        });
        Ok(())
    }

    fn wait(&mut self, test: Test) -> (u64, Receiver<Got>) {
        let (tx, rx) = crossbeam_channel::bounded(1);
        self.next_wait += 1;
        let id = self.next_wait;
        self.waits.push(Wait { id, test, tx });
        (id, rx)
    }

    /// `close(linger)`: the socket closes `linger` ms later, so datagrams just sent still go out.
    fn close(&mut self, linger: u64) {
        self.ticker += 1;
        self.waits.clear();
        self.closed = true;
        let sock = self.sock.take();
        let stop = self.stop.take();
        let shut = move || {
            if let Some(s) = stop {
                s.store(true, Ordering::SeqCst);
            }
            drop(sock);
        };
        if linger > 0 {
            thread::spawn(move || {
                thread::sleep(Duration::from_millis(linger));
                shut();
            });
        } else {
            shut();
        }
        self.peers.clear();
        self.self_id = 0;
    }
    /// `end`: the game is over for this machine.
    fn end(&mut self, reason: &str) {
        if self.sock.is_none() {
            return;
        }
        self.close(0);
        self.emit(Cp3Event::Lost { reason: reason.to_string() });
    }
    /// `leave`: every peer is told (type 8), then the socket closes.
    fn leave(&mut self) {
        if self.sock.is_none() {
            return;
        }
        let payload = cp3udp::id_payload(self.self_id);
        for p in &self.peers {
            self.raw(p.ip, p.port, &Datagram { kind: kind::LEAVE, a: 0, b: self.self_id, c: 0, payload: &payload });
        }
        self.close(LEAVE_LINGER_MS);
    }
}

fn read_thread(core: Weak<Mutex<Core>>, sock: UdpSocket, stop: Arc<AtomicBool>) {
    let mut buf = vec![0u8; 65536];
    while !stop.load(Ordering::SeqCst) {
        match sock.recv_from(&mut buf) {
            Ok((n, addr)) => {
                // `rinfo.address.replace(/^::ffff:/, "")`.
                let ip = match addr {
                    SocketAddr::V4(a) => *a.ip(),
                    SocketAddr::V6(a) => a.ip().to_ipv4_mapped().unwrap_or(Ipv4Addr::UNSPECIFIED),
                };
                if with(&core, |c| c.on_datagram(&buf[..n], ip, addr.port())).is_none() {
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

/// A direct connect node. JS: the object `createDirectConnect` returns. Cloning gives another handle on the same node.
#[derive(Clone)]
pub struct DirectConnect {
    core: Arc<Mutex<Core>>,
}

impl DirectConnect {
    /// `createDirectConnect(options)`.
    pub fn new(options: DirectConnectOptions) -> DirectConnect {
        let core = Arc::new_cyclic(|me| {
            Mutex::new(Core {
                me: me.clone(),
                o: options,
                epoch: Instant::now(),
                subs: Vec::new(),
                sock: None,
                stop: None,
                port: 0,
                self_id: 0,
                is_host: false,
                host_id: 0,
                my_name: String::new(),
                next_id: 2,
                roster: Vec::new(),
                last_roster: 0,
                closed: false,
                ticker: 0,
                peers: Vec::new(),
                waits: Vec::new(),
                next_wait: 0,
            })
        });
        DirectConnect { core }
    }

    /// `on(...)`: every event from now on, in order. Drop the receiver to unsubscribe.
    pub fn subscribe(&self) -> Receiver<Cp3Event> {
        let (tx, rx) = crossbeam_channel::unbounded();
        lock(&self.core).subs.push((tx, false));
        rx
    }

    /// The `"log"` events alone, from now on.
    pub fn subscribe_log(&self) -> Receiver<Cp3Event> {
        let (tx, rx) = crossbeam_channel::unbounded();
        lock(&self.core).subs.push((tx, true));
        rx
    }

    /// `host({ playerName, port })` on `port` (CP3's default 2350): this machine's ID (1) and the port.
    pub fn host(&self, player_name: &str, port: u16) -> Result<(u32, u16), String> {
        let mut c = lock(&self.core);
        if c.sock.is_some() {
            return Err("Already in a game".into());
        }
        c.open(port)?;
        c.self_id = HOST_ID;
        c.host_id = HOST_ID;
        c.is_host = true;
        c.my_name = player_name.to_string();
        c.next_id = 2;
        c.emit(Cp3Event::Host { id: HOST_ID, local: true });
        let name = c.my_name.clone();
        c.emit(Cp3Event::Player { id: HOST_ID, name, joined: true, local: true });
        Ok((HOST_ID, c.port))
    }

    /// `ask`: send `d` every `every` ms until `test` matches an answer, for up to `ms`.
    fn ask(&self, ip: Ipv4Addr, port: u16, bytes: &[u8], test: Test, every: u64, ms: u64) -> Option<Got> {
        let (id, rx) = {
            let mut c = lock(&self.core);
            let w = c.wait(test);
            c.raw_bytes(ip, port, bytes);
            w
        };
        let deadline = Instant::now() + Duration::from_millis(ms);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            match rx.recv_timeout(left.min(Duration::from_millis(every.max(1)))) {
                Ok(g) => return Some(g),
                Err(crossbeam_channel::RecvTimeoutError::Disconnected) => return None,
                Err(crossbeam_channel::RecvTimeoutError::Timeout) => {
                    if Instant::now() < deadline {
                        lock(&self.core).raw_bytes(ip, port, bytes);
                    }
                }
            }
        }
        lock(&self.core).waits.retain(|w| w.id != id);
        None
    }

    /// `join({ ip, port, playerName })`: connect, then join (14.5). Returns this machine's ID.
    pub fn join(&self, ip: Ipv4Addr, port: u16, player_name: &str) -> Result<u32, String> {
        let timing = {
            let mut c = lock(&self.core);
            if c.sock.is_some() {
                return Err("Already in a game".into());
            }
            c.open(0)?;
            c.o.timing
        };
        let fail = |e: String| {
            lock(&self.core).close(0);
            Err(e)
        };
        let Ok(connect) = cp3udp::encode(&Datagram::new(kind::CONNECT)) else { return fail("encode".into()) };
        let Some(hello) = self.ask(ip, port, &connect, Box::new(move |g| g.kind == kind::CONNECTED && g.ip == ip && g.port == port), timing.connect_every_ms, timing.connect_for_ms) else {
            return fail(format!("No CP3 host answers at {ip}:{port}."));
        };
        let host_id = if hello.b != 0 { hello.b } else { HOST_ID };
        {
            let mut c = lock(&self.core);
            c.host_id = host_id;
            let p = c.new_peer(host_id, ip, port, String::new());
            c.set_peer(p);
        }
        let name = cp3udp::name_bytes(player_name);
        let Ok(join) = cp3udp::encode(&Datagram { kind: kind::JOIN, a: 0, b: 0, c: 0, payload: &name }) else { return fail("encode".into()) };
        let Some(welcome) = self.ask(ip, port, &join, Box::new(|g| g.kind == kind::WELCOME && cp3udp::read_id(&g.payload) != 0), timing.join_every_ms, timing.join_for_ms) else {
            return fail("The host did not let us in (full, or gone).".into());
        };
        let mut c = lock(&self.core);
        c.self_id = cp3udp::read_id(&welcome.payload);
        c.my_name = player_name.to_string();
        c.is_host = false;
        c.emit(Cp3Event::Host { id: host_id, local: false });
        c.emit(Cp3Event::Player { id: host_id, name: String::new(), joined: true, local: false });
        let (id, name) = (c.self_id, c.my_name.clone());
        c.emit(Cp3Event::Player { id, name, joined: true, local: true });
        Ok(id)
    }

    /// `send(to, payload, { guaranteed })`: to player `to`, or 0 for everyone else. Returns how many peers it went to
    /// directly; an error when the payload is over the limit (`"Message too large"`).
    pub fn send(&self, to: u32, payload: &[u8], guaranteed: bool) -> Result<usize, String> {
        lock(&self.core).send(to, payload, guaranteed)
    }

    /// `leave`: every peer is told, then the socket closes 100 ms later.
    pub fn leave(&self) {
        lock(&self.core).leave();
    }

    /// `stop`: as `leave`.
    pub fn stop(&self) {
        self.leave();
    }

    /// `vanish`: close without telling anyone, as a crash or a pulled cable would (for tests).
    pub fn vanish(&self) {
        lock(&self.core).close(0);
    }

    /// `self()`: this machine's ID (0 outside a game).
    pub fn self_id(&self) -> u32 {
        lock(&self.core).self_id
    }

    /// `isHost()`.
    pub fn is_host(&self) -> bool {
        lock(&self.core).is_host
    }

    /// `hostId()`.
    pub fn host_id(&self) -> u32 {
        lock(&self.core).host_id
    }

    /// `session()`'s name: `"<name>'s game"` for the host, empty for a client; `None` outside a game.
    pub fn session_name(&self) -> Option<String> {
        let c = lock(&self.core);
        c.sock.as_ref().map(|_| if c.is_host { format!("{}'s game", c.my_name) } else { String::new() })
    }

    /// `players()`: this machine, then its peers.
    pub fn players(&self) -> Vec<Cp3Player> {
        let c = lock(&self.core);
        let mut out = Vec::new();
        if c.self_id != 0 {
            out.push(Cp3Player { id: c.self_id, name: c.my_name.clone(), local: true });
        }
        out.extend(c.peers.iter().map(|p| Cp3Player { id: p.id, name: p.name.clone(), local: false }));
        out
    }

    /// `ports()`: the UDP port, 0 when closed.
    pub fn port(&self) -> u16 {
        let c = lock(&self.core);
        if c.sock.is_some() { c.port } else { 0 }
    }

    /// `rtt`: each peer's round trip in ms, rounded.
    pub fn rtt(&self) -> Vec<(u32, f64)> {
        lock(&self.core).peers.iter().map(|p| (p.id, p.rtt.round())).collect()
    }
}

/// A direct connect game as a [`Transport`] whose ids are direct connect IDs. Ports `makeTransport` in OpenMTM2's
/// `src/net/bridge-transport.js` with the helper's wiring: the host is the host's ID, and closing leaves the game.
pub struct Cp3Transport {
    node: DirectConnect,
    rx: Receiver<Cp3Event>,
    me: PeerId,
    name: String,
    peers: Vec<PeerId>,
    host: Option<PeerId>,
    open: bool,
}

impl Cp3Transport {
    /// `makeTransport(info)` after a `host` or `join` that subscribed with `rx` before it began; `name` as
    /// `hostCp3` (`"<player>'s game"`) and `joinCp3` (`"<ip>:<port>"`) set it.
    pub fn new(node: DirectConnect, rx: Receiver<Cp3Event>, name: String) -> Cp3Transport {
        let me = node.self_id();
        let players = node.players();
        let peers = players.iter().filter(|p| !p.local).map(|p| p.id).collect();
        let h = node.host_id();
        let host = if node.is_host() { Some(me) } else { players.iter().find(|p| p.id == h).map(|p| p.id) };
        Cp3Transport { node, rx, me, name, peers, host, open: true }
    }
    /// `transport.name`.
    pub fn name(&self) -> &str {
        &self.name
    }
    /// `transport.isHost()`.
    pub fn is_host(&self) -> bool {
        self.host == Some(self.me)
    }
    /// The node underneath.
    pub fn node(&self) -> &DirectConnect {
        &self.node
    }
}

impl Transport for Cp3Transport {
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
            // The helper drops what the node refuses (`"Message too large"` is thrown into its message handler).
            let _ = self.node.send(to.unwrap_or(0), bytes, reliable);
        }
    }
    fn poll(&mut self) -> Vec<TransportEvent> {
        let mut out = Vec::new();
        for e in self.rx.try_iter() {
            match e {
                Cp3Event::Player { id, name, joined, local: false } => {
                    self.peers.retain(|&p| p != id);
                    if joined {
                        self.peers.push(id);
                    }
                    out.push(TransportEvent::Peer { id, name, joined });
                }
                Cp3Event::Host { id, local } => {
                    // `hostPlayer()`: the host's ID, as its system player is itself.
                    self.host = Some(if local { self.me } else { id });
                    out.push(TransportEvent::Host(if local { self.me } else { id }));
                }
                Cp3Event::Lost { reason } => out.push(TransportEvent::Lost(reason)),
                Cp3Event::Message { from, payload, .. } => out.push(TransportEvent::Message { from, bytes: payload }),
                Cp3Event::Player { .. } | Cp3Event::Log(_) => {}
            }
        }
        out
    }
    fn close(&mut self) {
        if self.open {
            self.open = false;
            self.node.leave();
        }
    }
}

/// CP3's default port, re-exported for the helper's callers.
pub const CP3_PORT: u16 = DEFAULT_PORT;
