//! Interop with the browser game's own network code, on this machine only: the OpenMTM2 Server project's
//! `dplay/provider.js` and `cp3udp/node.js` (what OpenMTM2's helper runs), and OpenMTM2's `src/net/legacy-session.js`
//! over them, driven by `tools/classic-interop.mjs` under Node. OpenMetalCrush hosts and the Node side joins, then the
//! reverse, exchanging game packets; for DirectPlay the two classic sessions also meet in the lobby.
//!
//! Skips (with a line on stderr) when `node`, `../OpenMTM2-Server` or `../OpenMTM2` is missing (`OPENMTM2_SERVER`
//! and `OPENMTM2` point elsewhere), and when DirectPlay's fixed port 47624 is taken. Those tests hold one lock, so
//! they run one at a time. Everything binds 127.0.0.1, so no firewall asks.

use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, UdpSocket};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crossbeam_channel::Receiver;
use mtmnet::packets::{state_fields, Packet, Profile, TruckState};
use omc_net::classic::{ClassicNet, ClassicOptions};
use omc_net::cp3_node::{Cp3Event, DirectConnect, DirectConnectOptions};
use omc_net::dplay_provider::{DirectPlay, DirectPlayOptions, DpEvent, HostOptions};
use omc_net::legacy_session::{LegacyEvent, LegacyOptions, LegacySession, Me};
use serde_json::{json, Value};

const LOCAL: Ipv4Addr = Ipv4Addr::LOCALHOST;
/// DirectPlay's enumeration port is fixed: one such test at a time.
static PORT_47624: Mutex<()> = Mutex::new(());

fn repo(env: &str, name: &str) -> PathBuf {
    std::env::var_os(env).map(PathBuf::from).unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..").join(name))
}

fn can_run() -> bool {
    let node = Command::new("node").arg("--version").output().is_ok_and(|o| o.status.success());
    let server = repo("OPENMTM2_SERVER", "OpenMTM2-Server").join("dplay/provider.js").is_file();
    let game = repo("OPENMTM2", "OpenMTM2").join("src/net/legacy-session.js").is_file();
    if !(node && server && game) {
        eprintln!("skipped: needs node, ../OpenMTM2-Server and ../OpenMTM2");
    }
    node && server && game
}

fn port_47624_free() -> bool {
    let free = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 47624)).is_ok() && UdpSocket::bind((LOCAL, 47624)).is_ok();
    if !free {
        eprintln!("skipped: port 47624 is taken");
    }
    free
}

/// The Node side: one `classic-interop.mjs` process.
struct NodePeer {
    child: Child,
    stdin: ChildStdin,
    rx: Receiver<Value>,
    seen: Vec<Value>,
}

impl NodePeer {
    fn spawn(kind: &str, role: &str, mut opts: Value) -> NodePeer {
        opts["openmtm2"] = json!(repo("OPENMTM2", "OpenMTM2"));
        let script = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/classic-interop.mjs");
        let mut child = Command::new("node")
            .arg(script)
            .arg(repo("OPENMTM2_SERVER", "OpenMTM2-Server"))
            .args([kind, role])
            .arg(opts.to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("node");
        let stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let (tx, rx) = crossbeam_channel::unbounded();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Ok(v) = serde_json::from_str::<Value>(&line) {
                    if tx.send(v).is_err() {
                        break;
                    }
                }
            }
        });
        NodePeer { child, stdin, rx, seen: Vec::new() }
    }
    fn cmd(&mut self, v: Value) {
        writeln!(self.stdin, "{v}").unwrap();
        self.stdin.flush().unwrap();
    }
    fn drain(&mut self) {
        for v in self.rx.try_iter() {
            assert_ne!(v["ev"], "error", "the Node side failed: {v}");
            self.seen.push(v);
        }
    }
    /// The first event, so far or within `ms`, that `f` takes; `pump` runs between looks.
    fn wait(&mut self, ms: u64, mut pump: impl FnMut(), f: impl Fn(&Value) -> bool) -> Value {
        let t0 = Instant::now();
        loop {
            self.drain();
            if let Some(v) = self.seen.iter().find(|v| f(v)) {
                return v.clone();
            }
            assert!(t0.elapsed() < Duration::from_millis(ms), "timed out; the Node side said {:#?}", self.seen);
            pump();
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for NodePeer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn until(ms: u64, mut f: impl FnMut() -> bool) {
    let t0 = Instant::now();
    while !f() {
        assert!(t0.elapsed() < Duration::from_millis(ms), "timed out");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn state_packet(sender: u32) -> Vec<u8> {
    let s = TruckState { vehicle: 1, pos: [10.0, 2.0, -3.0], euler: [0.0, 0.0, 1.0], gear: 4, ..TruckState::default() };
    Packet::State(state_fields(&s, Profile::Retail)).encode(sender, Profile::Retail).unwrap()
}

fn chat_packet(sender: u32, text: &str) -> Vec<u8> {
    Packet::Chat { flag: 0, private: 0, text: text.into() }.encode(sender, Profile::Retail).unwrap()
}

fn dp_message(rx: &Receiver<DpEvent>, seen: &mut Vec<DpEvent>, from: u32, bytes: &[u8]) -> bool {
    seen.extend(rx.try_iter());
    seen.iter().any(|e| matches!(e, DpEvent::Message { from: f, payload, .. } if *f == from && payload == bytes))
}

#[test]
fn dplay_omc_hosts_and_the_node_provider_joins() {
    if !can_run() {
        return;
    }
    let _serial = PORT_47624.lock().unwrap_or_else(|e| e.into_inner());
    if !port_47624_free() {
        return;
    }
    let dp = DirectPlay::new(DirectPlayOptions { bind: LOCAL, ..DirectPlayOptions::default() });
    let rx = dp.subscribe();
    dp.host(HostOptions { name: "OMC's Truckin' Game".into(), player_name: Some("OMC".into()), ..HostOptions::default() }).unwrap();
    let me = dp.self_ids().1;
    let mut node = NodePeer::spawn("dplay", "join", json!({ "playerName": "Node" }));
    let ready = node.wait(10000, || {}, |v| v["ev"] == "ready");
    assert_eq!(ready["session"], "OMC's Truckin' Game");
    assert!(ready["players"].as_array().unwrap().iter().any(|p| p["name"] == "OMC" && p["id"] == me));
    let theirs = ready["playerId"].as_u64().unwrap() as u32;
    let mut seen = Vec::new();
    until(5000, || {
        seen.extend(rx.try_iter());
        seen.iter().any(|e| matches!(e, DpEvent::Player { id, name, joined: true, .. } if *id == theirs && name == "Node"))
    });

    // OMC to Node: guaranteed to everyone (TCP), and a truck state to it alone (UDP).
    let start = Packet::Start { sit: "TPARK.SIT".into(), laps: 3, weather: 1, race_id: None }.encode(me, Profile::Retail).unwrap();
    let state = state_packet(me);
    assert_eq!(dp.send(0, &start, true), 1);
    assert_eq!(dp.send(theirs, &state, false), 1);
    for b in [&start, &state] {
        let h = hex(b);
        node.wait(5000, || {}, |v| v["ev"] == "message" && v["from"] == me && v["hex"] == h);
    }
    // Node to OMC, both ways too.
    let (chat, state2) = (chat_packet(theirs, "hello from Node"), state_packet(theirs));
    node.cmd(json!({ "cmd": "send", "to": 0, "hex": hex(&chat), "guaranteed": true }));
    node.cmd(json!({ "cmd": "send", "to": me, "hex": hex(&state2), "guaranteed": false }));
    until(5000, || dp_message(&rx, &mut seen, theirs, &chat) && dp_message(&rx, &mut seen, theirs, &state2));

    // Node leaves: its player goes.
    node.cmd(json!({ "cmd": "leave" }));
    until(5000, || {
        seen.extend(rx.try_iter());
        seen.iter().any(|e| matches!(e, DpEvent::Player { id, joined: false, .. } if *id == theirs))
    });
    dp.stop();
}

#[test]
fn dplay_the_node_provider_hosts_omc_joins_and_takes_over_when_it_leaves() {
    if !can_run() {
        return;
    }
    let _serial = PORT_47624.lock().unwrap_or_else(|e| e.into_inner());
    if !port_47624_free() {
        return;
    }
    let mut node = NodePeer::spawn("dplay", "host", json!({ "playerName": "Node", "name": "Node's Truckin' Game" }));
    let ready = node.wait(10000, || {}, |v| v["ev"] == "ready");
    let theirs = ready["playerId"].as_u64().unwrap() as u32;
    let dp = DirectPlay::new(DirectPlayOptions { bind: LOCAL, ..DirectPlayOptions::default() });
    let found = dp.enumerate(Some(LOCAL), 500, "", false).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!((found[0].name.as_str(), found[0].flags, found[0].max_players), ("Node's Truckin' Game", 0x46, 8));
    let rx = dp.subscribe();
    let (_, me) = dp.join(&found[0], "OMC", "").unwrap();
    assert_eq!(dp.host_player(), Some(theirs));
    node.wait(5000, || {}, |v| v["ev"] == "player" && v["joined"] == true && v["name"] == "OMC" && v["id"] == me);

    let (chat, state) = (chat_packet(me, "hello from OMC"), state_packet(me));
    dp.send(0, &chat, true);
    dp.send(0, &state, false);
    for b in [&chat, &state] {
        let h = hex(b);
        node.wait(5000, || {}, |v| v["ev"] == "message" && v["from"] == me && v["hex"] == h);
    }
    let state2 = state_packet(theirs);
    node.cmd(json!({ "cmd": "send", "to": 0, "hex": hex(&state2), "guaranteed": false }));
    let mut seen = Vec::new();
    until(5000, || dp_message(&rx, &mut seen, theirs, &state2));

    // The host leaves: OMC is the only machine left and becomes the host.
    node.cmd(json!({ "cmd": "leave" }));
    until(5000, || {
        seen.extend(rx.try_iter());
        seen.iter().any(|e| matches!(e, DpEvent::Host { local: true, .. }))
    });
    assert!(dp.is_host());
    assert_eq!(dp.players().into_iter().map(|p| p.name).collect::<Vec<_>>(), ["OMC"]);
    dp.stop();
}

fn cp3_message(rx: &Receiver<Cp3Event>, seen: &mut Vec<Cp3Event>, from: u32, bytes: &[u8]) -> bool {
    seen.extend(rx.try_iter());
    seen.iter().any(|e| matches!(e, Cp3Event::Message { from: f, payload, .. } if *f == from && payload == bytes))
}

fn free_udp() -> u16 {
    UdpSocket::bind((LOCAL, 0)).unwrap().local_addr().unwrap().port()
}

#[test]
fn cp3_omc_hosts_and_the_node_direct_connect_joins() {
    if !can_run() {
        return;
    }
    let port = free_udp();
    let host = DirectConnect::new(DirectConnectOptions { bind: LOCAL, ..DirectConnectOptions::default() });
    let rx = host.subscribe();
    host.host("OMC", port).unwrap();
    let mut node = NodePeer::spawn("cp3", "join", json!({ "port": port, "playerName": "Node" }));
    let ready = node.wait(10000, || {}, |v| v["ev"] == "ready");
    assert_eq!((ready["playerId"].as_u64(), ready["hostId"].as_u64()), (Some(2), Some(1)));
    let mut seen = Vec::new();
    until(5000, || {
        seen.extend(rx.try_iter());
        seen.iter().any(|e| matches!(e, Cp3Event::Player { id: 2, name, joined: true, .. } if name == "Node"))
    });
    // Reliable and not, both ways.
    let (chat, state) = (chat_packet(1, "hello from OMC"), state_packet(1));
    host.send(0, &chat, false).unwrap();
    host.send(2, &state, false).unwrap();
    for b in [&chat, &state] {
        let h = hex(b);
        node.wait(5000, || {}, |v| v["ev"] == "message" && v["from"] == 1 && v["hex"] == h);
    }
    let (chat2, state2) = (chat_packet(2, "hello from Node"), state_packet(2));
    node.cmd(json!({ "cmd": "send", "to": 0, "hex": hex(&chat2) }));
    node.cmd(json!({ "cmd": "send", "to": 0, "hex": hex(&state2) }));
    until(5000, || cp3_message(&rx, &mut seen, 2, &chat2) && cp3_message(&rx, &mut seen, 2, &state2));
    node.cmd(json!({ "cmd": "leave" }));
    until(5000, || {
        seen.extend(rx.try_iter());
        seen.iter().any(|e| matches!(e, Cp3Event::Player { id: 2, joined: false, .. }))
    });
    host.leave();
}

#[test]
fn cp3_the_node_direct_connect_hosts_and_omc_joins() {
    if !can_run() {
        return;
    }
    let port = free_udp();
    let mut node = NodePeer::spawn("cp3", "host", json!({ "port": port, "playerName": "Node" }));
    node.wait(10000, || {}, |v| v["ev"] == "ready");
    let me = DirectConnect::new(DirectConnectOptions { bind: LOCAL, ..DirectConnectOptions::default() });
    let rx = me.subscribe();
    assert_eq!(me.join(LOCAL, port, "OMC").unwrap(), 2);
    node.wait(5000, || {}, |v| v["ev"] == "player" && v["id"] == 2 && v["name"] == "OMC" && v["joined"] == true);
    let (chat, state) = (chat_packet(2, "hello from OMC"), state_packet(2));
    me.send(0, &chat, false).unwrap();
    me.send(0, &state, false).unwrap();
    for b in [&chat, &state] {
        let h = hex(b);
        node.wait(5000, || {}, |v| v["ev"] == "message" && v["from"] == 2 && v["hex"] == h);
    }
    let chat2 = chat_packet(1, "hello from Node");
    node.cmd(json!({ "cmd": "send", "to": 2, "hex": hex(&chat2) }));
    let mut seen = Vec::new();
    until(5000, || cp3_message(&rx, &mut seen, 1, &chat2));
    me.leave();
    node.wait(5000, || {}, |v| v["ev"] == "player" && v["id"] == 2 && v["joined"] == false);
}

fn session_options(name: &str) -> LegacyOptions {
    let mut o = LegacyOptions::new(Me { name: name.into(), truck: "BIGFOOT.TRK".into(), skill: 1 });
    o.track_crc = Box::new(|_| Some(0x1234));
    o
}

fn players_of(v: &Value) -> Vec<Value> {
    v["state"]["players"].as_array().cloned().unwrap_or_default()
}

/// OpenMetalCrush's classic session hosts over DirectPlay; OpenMTM2's own, under Node, joins: the lobby both ways.
#[test]
fn dplay_lobby_omc_session_hosts_openmtm2_session_joins() {
    if !can_run() {
        return;
    }
    let _serial = PORT_47624.lock().unwrap_or_else(|e| e.into_inner());
    if !port_47624_free() {
        return;
    }
    let net = ClassicNet::new(ClassicOptions { dplay: DirectPlayOptions { bind: LOCAL, ..DirectPlayOptions::default() }, ..ClassicOptions::default() });
    let t = net.host("OMC's Truckin' Game", "OMC", 8, true).wait().unwrap();
    let mut s = LegacySession::new(Box::new(t), session_options("OMC"));
    let me = s.self_id();
    let mut ev: Vec<LegacyEvent> = Vec::new();
    let mut node = NodePeer::spawn("dplay", "join", json!({ "playerName": "Node", "session": true }));
    s.set_track("TPARK.SIT", "Farm Road 29").unwrap();
    s.set_laps(5).unwrap();
    // The joiner hears the host's game and truck.
    node.wait(
        10000,
        || ev.extend(s.update()),
        |v| v["ev"] == "state" && v["state"]["track"] == "Farm Road 29" && v["state"]["laps"] == 5 && players_of(v).iter().any(|p| p["dpid"] == me && p["truck"] == "BIGFOOT.TRK"),
    );
    // And the host hears its truck and skill; then it is ready, and they chat.
    let theirs = node.seen.iter().find(|v| v["ev"] == "ready").unwrap()["playerId"].as_u64().unwrap() as u32;
    until(5000, || {
        ev.extend(s.update());
        s.state().players.iter().any(|p| p.dpid == theirs && p.truck == "GRAVE.TRK" && p.skill == 2 && p.track_crc == Some(0x1234))
    });
    node.cmd(json!({ "cmd": "ready" }));
    node.cmd(json!({ "cmd": "chat", "text": "hello from OpenMTM2" }));
    until(5000, || {
        ev.extend(s.update());
        s.can_start() && ev.iter().any(|e| matches!(e, LegacyEvent::Chat(c) if c.from == theirs && c.text == "hello from OpenMTM2"))
    });
    s.chat("hello from OMC", None);
    node.wait(5000, || ev.extend(s.update()), |v| v["ev"] == "chat" && v["from"] == me && v["text"] == "hello from OMC");
    // The start: both seat the same.
    s.start(None, || 0).unwrap();
    ev.extend(s.update());
    let ours = ev.iter().find_map(|e| if let LegacyEvent::Start(st) = e { Some(st.clone()) } else { None }).unwrap();
    let seats: Vec<Value> = ours.entrants.iter().map(|e| json!([e.dpid, e.vehicle])).collect();
    let started = node.wait(5000, || ev.extend(s.update()), |v| v["ev"] == "start");
    assert_eq!(started["entrants"], json!(seats));
    assert_eq!((started["sit"].as_str(), started["laps"].as_i64()), (Some("TPARK.SIT"), Some(5)));
    s.leave();
    node.wait(5000, || {}, |v| v["ev"] == "notice" && v["code"] == "left");
    net.close();
}

/// OpenMTM2's classic session hosts under Node; OpenMetalCrush's joins through the helper's operations.
#[test]
fn dplay_lobby_openmtm2_session_hosts_omc_session_joins() {
    if !can_run() {
        return;
    }
    let _serial = PORT_47624.lock().unwrap_or_else(|e| e.into_inner());
    if !port_47624_free() {
        return;
    }
    let mut node = NodePeer::spawn("dplay", "host", json!({ "playerName": "Node", "name": "Node's Truckin' Game", "session": true }));
    let ready = node.wait(10000, || {}, |v| v["ev"] == "ready");
    let theirs = ready["playerId"].as_u64().unwrap() as u32;
    node.cmd(json!({ "cmd": "track", "sit": "TPARK.SIT", "name": "Farm Road 29" }));
    let net = ClassicNet::new(ClassicOptions { dplay: DirectPlayOptions { bind: LOCAL, ..DirectPlayOptions::default() }, ..ClassicOptions::default() });
    let found = net.enumerate(Some(LOCAL), 500, false).wait().unwrap();
    assert_eq!(found.len(), 1);
    let t = net.join(&found[0].instance, "OMC", "").wait().unwrap();
    let mut s = LegacySession::new(Box::new(t), session_options("OMC"));
    let me = s.self_id();
    let mut ev = Vec::new();
    until(5000, || {
        ev.extend(s.update());
        let st = s.state();
        st.host_id == Some(theirs)
            && st.game.track.as_ref().is_some_and(|t| t.name == "Farm Road 29")
            && st.players.iter().any(|p| p.dpid == theirs && p.truck == "GRAVE.TRK")
    });
    s.set_ready(true);
    node.wait(5000, || ev.extend(s.update()), |v| v["ev"] == "state" && v["state"]["canStart"] == true && players_of(v).iter().any(|p| p["dpid"] == me && p["ready"] == true));
    node.cmd(json!({ "cmd": "start" }));
    until(5000, || {
        ev.extend(s.update());
        ev.iter().any(|e| matches!(e, LegacyEvent::Start(_)))
    });
    let started = node.wait(5000, || ev.extend(s.update()), |v| v["ev"] == "start");
    // The host's seating: OpenMTM2 sends 0x87 without DPSEND_GUARANTEED (UDP) and 0x14 with it (TCP), and Node's
    // dgram send goes out after the TCP write, so the start overtakes the slots and this machine's start event can
    // come with no entrants (as it does for an OpenMTM2 joiner; reported, not fixed). The slots themselves land.
    let want: Vec<(u32, u16)> = started["entrants"].as_array().unwrap().iter().map(|e| (e[0].as_u64().unwrap() as u32, e[1].as_u64().unwrap() as u16)).collect();
    until(5000, || {
        ev.extend(s.update());
        let st = s.state();
        want.iter().all(|(d, v)| st.players.iter().any(|p| p.dpid == *d && p.slot == Some(*v)))
    });
    assert!(want.iter().any(|(d, _)| *d == me));
    node.cmd(json!({ "cmd": "leave" }));
    until(5000, || {
        ev.extend(s.update());
        s.state().is_host
    });
    s.leave();
    net.close();
}
