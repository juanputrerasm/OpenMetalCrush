//! Classic multiplayer without the browser's helper: what OpenMTM2's `src/net/bridge-transport.js` (`connectBridge`)
//! offers the screens, done in-process with what the OpenMTM2 Server project's `bin/openmtm2-bridge.mjs`
//! (`startBridge`) does with the nodes: DirectPlay over TCP/IP ([`crate::dplay_provider`]) and Community Patch 3's
//! direct connect ([`crate::cp3_node`]). There is no WebSocket, pairing token or origin check: the game owns the
//! sockets itself.
//!
//! As in the helper, one node at a time: a DirectPlay node stays open from one search to the next, a direct connect
//! node is used once, and opening one kind closes the other first (both use UDP port 2350). Requests run on their
//! own threads and come back as a [`Pending`], which a frame loop polls.
//!
//! Firewall: the first time a port opens on Windows, its firewall asks the player whether to let the game listen.

use std::collections::HashMap;
use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use crossbeam_channel::Receiver;
use mtmnet::dplay::session as sflag;

use crate::cp3_node::{Cp3Event, Cp3Transport, DirectConnect, DirectConnectOptions, Timing, CP3_PORT};
use crate::dplay_provider::{DirectPlay, DirectPlayOptions, DpEvent, DplayTransport, FoundSession, HostOptions};
use crate::transport::{PeerId, Transport, TransportEvent};

// ---- Shared helpers ----

/// A mutex's guard, a poisoned one included (a panicked socket thread leaves the state usable).
pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// 64 random bits from the standard library's per-process hasher seed, a counter and the clock. Not cryptographic:
/// session keys and GUIDs need only differ (where `provider.js` uses `node:crypto`).
pub(crate) fn random_u64() -> u64 {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let mut h = RandomState::new().build_hasher();
    h.write_u64(COUNTER.fetch_add(1, Ordering::Relaxed));
    h.write_u128(SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos()));
    h.finish()
}

pub(crate) fn random_u32() -> u32 {
    random_u64() as u32
}

pub(crate) fn random_guid() -> [u8; 16] {
    let (a, b) = (random_u64().to_le_bytes(), random_u64().to_le_bytes());
    let mut g = [0; 16];
    g[..8].copy_from_slice(&a);
    g[8..].copy_from_slice(&b);
    g
}

/// A uniform number in [0, 1), for [`crate::legacy_session`]'s default `random` (`Math.random`).
pub(crate) fn random_unit() -> f64 {
    (random_u64() >> 11) as f64 / (1u64 << 53) as f64
}

/// A request under way on its own thread (the JavaScript's promise): poll it each frame, or wait.
pub struct Pending<T> {
    rx: Receiver<Result<T, String>>,
    done: Option<Result<T, String>>,
}

impl<T: Send + 'static> Pending<T> {
    fn spawn(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Pending<T> {
        let (tx, rx) = crossbeam_channel::bounded(1);
        thread::spawn(move || {
            let _ = tx.send(f());
        });
        Pending { rx, done: None }
    }

    /// The result once it is there; `None` while it runs. Given once.
    pub fn poll(&mut self) -> Option<Result<T, String>> {
        if self.done.is_none() {
            self.done = self.rx.try_recv().ok();
        }
        self.done.take()
    }

    /// Wait for the result.
    pub fn wait(self) -> Result<T, String> {
        if let Some(d) = self.done {
            return d;
        }
        self.rx.recv().unwrap_or_else(|_| Err("The request stopped.".into()))
    }
}

// ---- The helper ----

/// A session a search found, as the page is given it (`enum`'s `sessions`, without `desc`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionInfo {
    pub instance: String,
    pub name: String,
    pub max_players: u32,
    pub current_players: u32,
    pub flags: u32,
    pub user: [u32; 4],
    pub host_ip: Ipv4Addr,
    pub host_port: u16,
    pub version: u16,
}

impl From<&FoundSession> for SessionInfo {
    fn from(s: &FoundSession) -> Self {
        SessionInfo {
            instance: s.instance.clone(),
            name: s.name.clone(),
            max_players: s.max_players,
            current_players: s.current_players,
            flags: s.flags,
            user: s.user,
            host_ip: s.host.ip,
            host_port: s.host.port,
            version: s.version,
        }
    }
}

/// How the nodes are made (`startBridge`'s `dplay` options, and `dplay.cp3Timing`).
#[derive(Clone, Debug, Default)]
pub struct ClassicOptions {
    pub dplay: DirectPlayOptions,
    pub cp3_timing: Timing,
}

/// The session a `host` or `join` gives: either kind as one [`Transport`].
pub enum ClassicTransport {
    Dplay(DplayTransport),
    Cp3(Cp3Transport),
}

impl ClassicTransport {
    /// `transport.name`: the session's name (DirectPlay), `"<player>'s game"` or `"<ip>:<port>"` (direct connect).
    pub fn name(&self) -> &str {
        match self {
            ClassicTransport::Dplay(t) => t.name(),
            ClassicTransport::Cp3(t) => t.name(),
        }
    }
    /// `transport.isHost()`.
    pub fn is_host(&self) -> bool {
        match self {
            ClassicTransport::Dplay(t) => t.is_host(),
            ClassicTransport::Cp3(t) => t.is_host(),
        }
    }
    /// `"cp3"` for the direct connect, `"dplay"` otherwise (the helper's `kind`).
    pub fn kind(&self) -> &'static str {
        match self {
            ClassicTransport::Dplay(_) => "dplay",
            ClassicTransport::Cp3(_) => "cp3",
        }
    }
}

impl Transport for ClassicTransport {
    fn self_id(&self) -> PeerId {
        match self {
            ClassicTransport::Dplay(t) => t.self_id(),
            ClassicTransport::Cp3(t) => t.self_id(),
        }
    }
    fn peers(&self) -> Vec<PeerId> {
        match self {
            ClassicTransport::Dplay(t) => t.peers(),
            ClassicTransport::Cp3(t) => t.peers(),
        }
    }
    fn host(&self) -> Option<PeerId> {
        match self {
            ClassicTransport::Dplay(t) => Transport::host(t),
            ClassicTransport::Cp3(t) => Transport::host(t),
        }
    }
    fn send(&mut self, to: Option<PeerId>, bytes: &[u8], reliable: bool) {
        match self {
            ClassicTransport::Dplay(t) => t.send(to, bytes, reliable),
            ClassicTransport::Cp3(t) => t.send(to, bytes, reliable),
        }
    }
    fn poll(&mut self) -> Vec<TransportEvent> {
        match self {
            ClassicTransport::Dplay(t) => t.poll(),
            ClassicTransport::Cp3(t) => t.poll(),
        }
    }
    fn close(&mut self) {
        match self {
            ClassicTransport::Dplay(t) => t.close(),
            ClassicTransport::Cp3(t) => t.close(),
        }
    }
}

enum Node {
    Dplay(DirectPlay, Receiver<DpEvent>),
    Cp3(DirectConnect, Receiver<Cp3Event>),
}

impl Node {
    fn stop(&self) {
        match self {
            Node::Dplay(d, _) => d.stop(),
            Node::Cp3(c, _) => c.stop(),
        }
    }
}

struct Inner {
    options: ClassicOptions,
    node: Option<Node>,
    /// What the last search found, by instance (`sessions`).
    sessions: HashMap<String, FoundSession>,
    logs: Vec<String>,
}

impl Inner {
    /// Logs of the node being replaced are kept.
    fn drain_logs(&mut self) {
        let mut got = Vec::new();
        match &self.node {
            Some(Node::Dplay(_, rx)) => got.extend(rx.try_iter().filter_map(|e| if let DpEvent::Log(t) = e { Some(t) } else { None })),
            Some(Node::Cp3(_, rx)) => got.extend(rx.try_iter().filter_map(|e| if let Cp3Event::Log(t) = e { Some(t) } else { None })),
            None => {}
        }
        self.logs.extend(got);
    }
    /// `node("dplay")`.
    fn dplay(&mut self) -> DirectPlay {
        if let Some(Node::Dplay(d, _)) = &self.node {
            return d.clone();
        }
        self.replace();
        let d = DirectPlay::new(self.options.dplay.clone());
        let rx = d.subscribe_log();
        self.node = Some(Node::Dplay(d.clone(), rx));
        d
    }
    /// `node("cp3")`. A direct connect node is used once: one that left its game is replaced, as the helper drops it
    /// on `leave`.
    fn cp3(&mut self) -> DirectConnect {
        if let Some(Node::Cp3(c, _)) = &self.node {
            if c.port() != 0 {
                return c.clone();
            }
        }
        self.replace();
        let c = DirectConnect::new(DirectConnectOptions { bind: self.options.dplay.bind, timing: self.options.cp3_timing });
        let rx = c.subscribe_log();
        self.node = Some(Node::Cp3(c.clone(), rx));
        c
    }
    fn replace(&mut self) {
        self.drain_logs();
        if let Some(n) = self.node.take() {
            n.stop();
        }
    }
}

/// The classic helper: `enumerate`, `host`, `join`, `host_cp3`, `join_cp3`, `close`, and its log. JS: the object
/// `connectBridge` resolves to; there is nothing to connect to first.
pub struct ClassicNet {
    inner: Arc<Mutex<Inner>>,
}

impl ClassicNet {
    /// The helper with these node options (the defaults are the game's ports).
    pub fn new(options: ClassicOptions) -> ClassicNet {
        ClassicNet { inner: Arc::new(Mutex::new(Inner { options, node: None, sessions: HashMap::new(), logs: Vec::new() })) }
    }

    /// `enumerate(ip, { all, timeoutMs })`: the sessions a host offers (`Some(ip)`), or on the local network
    /// (`None`). `timeout_ms` is capped at 5000, as the helper caps it.
    pub fn enumerate(&self, ip: Option<Ipv4Addr>, timeout_ms: u64, all: bool) -> Pending<Vec<SessionInfo>> {
        let inner = self.inner.clone();
        Pending::spawn(move || {
            let d = lock(&inner).dplay();
            let found = d.enumerate(ip, timeout_ms.min(5000), "", all)?;
            let mut i = lock(&inner);
            i.sessions = found.iter().map(|s| (s.instance.clone(), s.clone())).collect();
            Ok(found.iter().map(SessionInfo::from).collect())
        })
    }

    /// `host({ name, playerName, maxPlayers = 8, migrateHost = true })`: a DirectPlay session, as the game hosts it
    /// (`<<1>>'s Truckin' Game`). The name is cut to 80 characters, the player's to 40, players to 2 through 8.
    pub fn host(&self, name: &str, player_name: &str, max_players: u32, migrate_host: bool) -> Pending<ClassicTransport> {
        let inner = self.inner.clone();
        let name: String = name.chars().take(80).collect();
        let player: String = player_name.chars().take(40).collect();
        Pending::spawn(move || {
            let d = lock(&inner).dplay();
            let rx = d.subscribe();
            let flags = sflag::KEEPALIVE | 0x2 | if migrate_host { sflag::MIGRATEHOST } else { 0 };
            d.host(HostOptions { name, player_name: Some(player), max_players: max_players.clamp(2, 8), flags, ..HostOptions::default() })?;
            Ok(ClassicTransport::Dplay(DplayTransport::new(d, rx)))
        })
    }

    /// `join(instance, playerName, password)`: a session the last search found.
    pub fn join(&self, instance: &str, player_name: &str, password: &str) -> Pending<ClassicTransport> {
        let inner = self.inner.clone();
        let instance = instance.to_string();
        let player: String = player_name.chars().take(40).collect();
        let password = password.to_string();
        Pending::spawn(move || {
            let (d, s) = {
                let mut i = lock(&inner);
                let s = i.sessions.get(&instance).cloned().ok_or("That session is no longer listed; refresh.")?;
                (i.dplay(), s)
            };
            let rx = d.subscribe();
            d.join(&s, &player, &password)?;
            Ok(ClassicTransport::Dplay(DplayTransport::new(d, rx)))
        })
    }

    /// `hostCp3({ playerName, port })`: Community Patch 3's direct connect on a UDP port (2350 by default, `0` too).
    pub fn host_cp3(&self, player_name: &str, port: Option<u16>) -> Pending<ClassicTransport> {
        let inner = self.inner.clone();
        let player: String = player_name.chars().take(31).collect();
        let port = port.filter(|&p| p != 0).unwrap_or(CP3_PORT);
        Pending::spawn(move || {
            let c = lock(&inner).cp3();
            let rx = c.subscribe();
            c.host(&player, port)?;
            let name = format!("{player}'s game");
            Ok(ClassicTransport::Cp3(Cp3Transport::new(c, rx, name)))
        })
    }

    /// `joinCp3({ ip, port, playerName })`: a direct connect host by its IPv4 address and port.
    pub fn join_cp3(&self, ip: &str, port: Option<u16>, player_name: &str) -> Pending<ClassicTransport> {
        let inner = self.inner.clone();
        let player: String = player_name.chars().take(31).collect();
        let port = port.filter(|&p| p != 0).unwrap_or(CP3_PORT);
        let ip = ip.trim().to_string();
        Pending::spawn(move || {
            let addr: Ipv4Addr = ip.parse().map_err(|_| "Type the host's IPv4 address.".to_string())?;
            let c = lock(&inner).cp3();
            let rx = c.subscribe();
            c.join(addr, port, &player)?;
            let name = format!("{ip}:{port}");
            Ok(ClassicTransport::Cp3(Cp3Transport::new(c, rx, name)))
        })
    }

    /// The helper's `leave` after a transport's `close()` (which already left): a direct connect node is forgotten.
    /// Optional: the next direct connect game makes a new node anyway.
    pub fn left(&self) {
        let mut i = lock(&self.inner);
        if matches!(i.node, Some(Node::Cp3(..))) {
            i.drain_logs();
            if let Some(n) = i.node.take() {
                n.stop();
            }
        }
    }

    /// The helper's `"log"` lines since the last call.
    pub fn poll_log(&self) -> Vec<String> {
        let mut i = lock(&self.inner);
        i.drain_logs();
        std::mem::take(&mut i.logs)
    }

    /// `close()`: every node stops (the helper's `ws.on("close")`). Blocks for DirectPlay's 250 ms.
    pub fn close(&self) {
        let mut i = lock(&self.inner);
        i.replace();
    }
}
