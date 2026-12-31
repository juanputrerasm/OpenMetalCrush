//! Online rooms against a real room server (OpenMTM2 Server's openmtm2d): two OpenMetalCrush clients in an
//! ordinary room (the lobby, the race's barrier, state frames and race events, the results) and in a relay room
//! (relay frames both ways), and cross-play with browser OpenMTM2's own room-transport.js and room-session.js under
//! Node.
//!
//! Gated on `OMC_ROOM_URL` (the server's address, such as ws://127.0.0.1:47661/play); the cross-play test also on
//! `OMC_CROSSPLAY_SCRIPT` (tools/net/rooms-crossplay.mjs). Without them each test says so and passes.
//! tools/net/rooms-live.sh starts a server on a free port, runs them and stops it.

use omc_net::net_race::{NetEvent, TruckState};
use omc_net::relay_transport::RelayTransport;
use omc_net::room_session::{CrcAnswer, OwnResult, RaceLinkEvent, RoomMe, RoomSession, SessionEvent, TrackChoice, TrackLibrary};
use omc_net::room_transport::{connect_rooms, parse_room, CreateRoom, RoomClient, RoomOptions, Subscription};
use omc_net::transport::{Transport, TransportEvent};
use std::io::BufRead;
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(10);
/// The client name these tests say hello with.
const CLIENT: &str = "OMC tests";

fn url() -> Option<String> {
    let u = std::env::var("OMC_ROOM_URL").ok().filter(|u| !u.is_empty());
    if u.is_none() {
        eprintln!("OMC_ROOM_URL is not set: skipped (tools/net/rooms-live.sh runs it against a local openmtm2d)");
    }
    u
}

fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs_f64() * 1000.0
}

fn connect(url: &str, name: &str, caps: &[&str]) -> (RoomClient, Subscription) {
    let mut opts = RoomOptions::new(url, name, CLIENT);
    opts.caps = caps.iter().map(|c| c.to_string()).collect();
    let (client, mut sub) = connect_rooms(opts).expect("an address");
    let info = sub.wait_connected(WAIT).expect("connected");
    assert!(info.you > 0);
    assert!(client.latency().is_some(), "the first round trip is measured before Connected");
    (client, sub)
}

struct Tracks;
impl TrackLibrary for Tracks {
    fn has_track(&self, sit: &str) -> bool {
        sit == "TPARK.SIT"
    }
    fn track_crc(&mut self, _: &str) -> CrcAnswer {
        CrcAnswer::Ready(0x1234_5678)
    }
}

/// Run the sessions' updates until `done` says so, every event kept per session.
fn pump(sessions: &mut [&mut RoomSession], seen: &mut [Vec<SessionEvent>], what: &str, mut done: impl FnMut(&[&mut RoomSession], &[Vec<SessionEvent>]) -> bool) {
    let end = Instant::now() + WAIT;
    loop {
        for (s, log) in sessions.iter_mut().zip(seen.iter_mut()) {
            log.extend(s.update(now()));
        }
        if done(sessions, seen) {
            return;
        }
        assert!(Instant::now() < end, "timed out waiting for {what}: {seen:#?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn started(log: &[SessionEvent]) -> Option<&omc_net::room_session::StartEvent> {
    log.iter().find_map(|e| if let SessionEvent::Start(s) = e { Some(s) } else { None })
}
fn has_race(log: &[SessionEvent], f: impl Fn(&RaceLinkEvent) -> bool) -> bool {
    log.iter().any(|e| matches!(e, SessionEvent::Race(r) if f(r)))
}
fn states_from(log: &[SessionEvent], vehicle: u32) -> Vec<TruckState> {
    log.iter()
        .filter_map(|e| match e {
            SessionEvent::Race(RaceLinkEvent::Event(NetEvent::State(s))) if s.vehicle == vehicle => Some(s.clone()),
            _ => None,
        })
        .collect()
}
fn state(vehicle: u32, x: f64) -> NetEvent {
    NetEvent::State(TruckState { vehicle, pos: [x, 2.0, 3.0], bvel: [0.0, 0.0, 10.0], throttle: 1.0, gear: 4, auto_shift: true, ..TruckState::default() })
}

#[test]
fn two_clients_make_and_join_a_room_race_by_state_frames_and_events_and_leave() {
    let Some(url) = url() else { return };
    let caps = [mtmnet::room::caps::CP3_RELAY, mtmnet::room::caps::ROOM_RACE];
    let (a, mut a_sub) = connect(&url, "Ann", &caps);
    let (b, mut b_sub) = connect(&url, "Ben", &caps);
    a_sub.drain();
    b_sub.drain();

    // An ordinary room: Ann makes it, Ben joins by its code.
    let mut create = CreateRoom::new("OMC test room");
    create.relay = Some(false);
    let id = a.create(&create);
    let room = parse_room(&a_sub.wait_reply(id, WAIT).expect("created")).expect("a room");
    assert!(!room.relay);
    let mut ann = RoomSession::new(a.clone(), a_sub, room.clone(), RoomMe { name: "Ann".into(), truck: Some("BIGFOOT.TRK".into()), skill: Some(1) }, Box::new(Tracks));
    let list_sub = &mut b_sub;
    let id = b.list();
    let rooms = omc_net::room_transport::parse_rooms(&list_sub.wait_reply(id, WAIT).expect("the list"));
    assert!(rooms.iter().any(|r| r.code == room.code && r.owner == "Ann"));
    let id = b.join(&room.code.to_lowercase(), "");
    let joined = parse_room(&b_sub.wait_reply(id, WAIT).expect("joined")).expect("a room");
    let mut ben = RoomSession::new(b.clone(), b_sub, joined, RoomMe { name: "Ben".into(), truck: Some("GRAVE.TRK".into()), skill: Some(0) }, Box::new(Tracks));
    let mut seen = vec![Vec::new(), Vec::new()];
    pump(&mut [&mut ann, &mut ben], &mut seen, "Ann to see Ben", |_, s| s[0].iter().any(|e| matches!(e, SessionEvent::Notice(n) if n.code == "joined")));

    // The owner sets the track; Ben reports his copy and gets ready; Ann starts.
    ann.set_track(TrackChoice { sit: "TPARK.SIT".into(), name: Some("Farm Road 29".into()) }).unwrap();
    assert!(ben.set_laps(2).is_err(), "only the owner");
    pump(&mut [&mut ann, &mut ben], &mut seen, "the track at Ben's", |ss, _| ben_has_track(&ss[1].state()));
    ben.set_ready(true, -1);
    pump(&mut [&mut ann, &mut ben], &mut seen, "Ann may start", |ss, _| ss[0].can_start());
    ann.start(|| 0, &[], None, None).unwrap();
    pump(&mut [&mut ann, &mut ben], &mut seen, "the start", |_, s| started(&s[0]).is_some() && started(&s[1]).is_some());
    let (ann_v, ben_v) = {
        let e = &started(&seen[0]).unwrap().entrants;
        (e.iter().find(|x| x.local).unwrap().vehicle, e.iter().find(|x| !x.local).unwrap().vehicle)
    };
    assert_eq!(started(&seen[1]).unwrap().entrants.iter().find(|x| x.local).unwrap().vehicle, ben_v);

    // The loading barrier, then state frames and an event both ways.
    ann.race_link().unwrap().sync(now());
    ben.race_link().unwrap().sync(now());
    pump(&mut [&mut ann, &mut ben], &mut seen, "the synced start", |_, s| s.iter().all(|l| has_race(l, |r| matches!(r, RaceLinkEvent::Synced { .. }))));
    for i in 0..5 {
        ann.race_link().unwrap().outgoing(&state(ann_v, f64::from(i)), now());
        ben.race_link().unwrap().outgoing(&state(ben_v, 100.0 + f64::from(i)), now());
        std::thread::sleep(Duration::from_millis(60));
    }
    ann.race_link().unwrap().outgoing(&NetEvent::Horn { vehicle: ann_v }, now());
    pump(&mut [&mut ann, &mut ben], &mut seen, "the trucks' states", |_, s| {
        states_from(&s[0], ben_v).len() == 5 && states_from(&s[1], ann_v).len() == 5 && has_race(&s[1], |r| matches!(r, RaceLinkEvent::Event(NetEvent::Horn { .. })))
    });
    let at_ben = states_from(&seen[1], ann_v);
    assert_eq!(at_ben.iter().map(|s| s.pos[0]).collect::<Vec<_>>(), vec![0.0, 1.0, 2.0, 3.0, 4.0]);
    assert_eq!((at_ben[4].gear, at_ben[4].auto_shift, at_ben[4].bvel), (4, true, [0.0, 0.0, 10.0]));

    // The results barrier, then back to the lobby.
    ann.race_link().unwrap().exchange_results(OwnResult { laps: 2, total: 100.0, best: 49.0, laps_led: 2 }, now());
    ben.race_link().unwrap().exchange_results(OwnResult { laps: 2, total: 110.0, best: 52.0, laps_led: 0 }, now());
    let results = |l: &Vec<SessionEvent>| {
        l.iter().find_map(|e| if let SessionEvent::Race(RaceLinkEvent::Results(m)) = e { Some(m.clone()) } else { None })
    };
    pump(&mut [&mut ann, &mut ben], &mut seen, "the results", |_, s| results(&s[0]).is_some() && results(&s[1]).is_some());
    let r = results(&seen[1]).unwrap();
    assert_eq!((r[&ann_v].total, r[&ben_v].total, r[&ann_v].laps_led), (100.0, 110.0, 2.0));
    ann.race_link().unwrap().finish();
    ben.race_link().unwrap().finish();

    // Ben leaves; Ann hears it.
    ben.leave();
    pump(&mut [&mut ann, &mut ben], &mut seen, "Ben gone", |_, s| {
        s[0].iter().any(|e| matches!(e, SessionEvent::Notice(n) if n.code == "left")) && s[1].iter().any(|e| matches!(e, SessionEvent::Left { reason } if reason == "left"))
    });
    assert_eq!(ann.state().players.len(), 1);
    ann.leave();
    a.close();
    b.close();
}

fn ben_has_track(st: &omc_net::room_session::LobbyState) -> bool {
    st.game.track.as_ref().is_some_and(|t| t.sit == "TPARK.SIT")
}

#[test]
fn a_relay_room_carries_game_packets_both_ways() {
    let Some(url) = url() else { return };
    let caps = [mtmnet::room::caps::CP3_RELAY];
    let (a, mut a_sub) = connect(&url, "Host", &caps);
    let (b, mut b_sub) = connect(&url, "Guest", &caps);
    a_sub.drain();
    b_sub.drain();
    let id = a.create(&CreateRoom::new("OMC relay room"));
    let room = parse_room(&a_sub.wait_reply(id, WAIT).expect("created")).expect("a room");
    assert!(room.relay, "a relay room by default with cp3-relay/1");
    let mut host = RelayTransport::new(a.clone(), a_sub, &room);
    assert!(host.is_host());
    let id = b.join(&room.code, "");
    let joined = parse_room(&b_sub.wait_reply(id, WAIT).expect("joined")).expect("a room");
    let mut guest = RelayTransport::new(b.clone(), b_sub, &joined);
    assert_eq!(guest.host(), Some(host.self_id()));
    assert_eq!(guest.peers(), vec![host.self_id()]);

    let poll_until = |t: &mut RelayTransport, what: &str, f: &dyn Fn(&TransportEvent) -> bool| -> Vec<TransportEvent> {
        let end = Instant::now() + WAIT;
        let mut got = Vec::new();
        while !got.iter().any(f) {
            got.extend(t.poll());
            assert!(Instant::now() < end, "timed out waiting for {what}: {got:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
        got
    };
    let guest_id = guest.self_id();
    poll_until(&mut host, "the guest", &|e| matches!(e, TransportEvent::Peer { id, joined: true, .. } if *id == guest_id));
    host.send(None, &[0x14, 1, 2, 3], true);
    let got = poll_until(&mut guest, "the host's packet", &|e| matches!(e, TransportEvent::Message { .. }));
    assert!(got.contains(&TransportEvent::Message { from: host.self_id(), bytes: vec![0x14, 1, 2, 3] }));
    guest.send(Some(host.self_id()), &[0x28; 40], false);
    let got = poll_until(&mut host, "the guest's packet", &|e| matches!(e, TransportEvent::Message { .. }));
    assert!(got.contains(&TransportEvent::Message { from: guest_id, bytes: vec![0x28; 40] }));

    // The guest leaves the room: the host's transport hears the peer go.
    guest.close();
    b.request("leave", serde_json::json!({}));
    poll_until(&mut host, "the guest leaving", &|e| matches!(e, TransportEvent::Peer { joined: false, .. }));
    host.close();
    a.close();
    b.close();
}

#[test]
fn cross_play_with_openmtm2s_own_room_client_under_node() {
    let Some(url) = url() else { return };
    let Some(script) = std::env::var("OMC_CROSSPLAY_SCRIPT").ok().filter(|s| !s.is_empty()) else {
        eprintln!("OMC_CROSSPLAY_SCRIPT is not set: skipped");
        return;
    };
    let (a, mut a_sub) = connect(&url, "OMC", &[mtmnet::room::caps::ROOM_RACE]);
    a_sub.drain();
    let id = a.create(&CreateRoom::new("Cross-play"));
    let room = parse_room(&a_sub.wait_reply(id, WAIT).expect("created")).expect("a room");
    let mut omc = RoomSession::new(a.clone(), a_sub, room.clone(), RoomMe { name: "OMC".into(), truck: Some("BIGFOOT.TRK".into()), skill: Some(1) }, Box::new(Tracks));

    // OpenMTM2's room client joins as a member: it gets ready once the track is set, sends its truck's state after
    // the start and prints what it hears, one JSON object a line.
    let mut child = std::process::Command::new("node")
        .arg(&script)
        .arg(&url)
        .arg(&room.code)
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("node");
    let (tx, rx) = crossbeam_channel::unbounded::<serde_json::Value>();
    let out = child.stdout.take().unwrap();
    std::thread::spawn(move || {
        for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
            eprintln!("node: {line}");
            if let Ok(v) = serde_json::from_str(&line) {
                let _ = tx.send(v);
            }
        }
    });
    let mut node_log: Vec<serde_json::Value> = Vec::new();
    let mut seen = vec![Vec::new()];
    pump(&mut [&mut omc], &mut seen, "OpenMTM2 joining", |_, s| s[0].iter().any(|e| matches!(e, SessionEvent::Notice(n) if n.code == "joined")));
    let node_player = omc.state().players.iter().find(|p| !p.local).cloned().unwrap();
    assert_eq!(node_player.client, "OpenMTM2");
    omc.set_track(TrackChoice { sit: "TPARK.SIT".into(), name: Some("Farm Road 29".into()) }).unwrap();
    pump(&mut [&mut omc], &mut seen, "OpenMTM2 ready", |ss, _| ss[0].can_start());
    omc.start(|| 0, &[], None, None).unwrap();
    pump(&mut [&mut omc], &mut seen, "the start", |_, s| started(&s[0]).is_some());
    let entrants = started(&seen[0]).unwrap().entrants.clone();
    let (mine, theirs) = (entrants.iter().find(|e| e.local).unwrap().vehicle, entrants.iter().find(|e| !e.local).unwrap().vehicle);
    omc.race_link().unwrap().sync(now());
    pump(&mut [&mut omc], &mut seen, "the synced start", |_, s| has_race(&s[0], |r| matches!(r, RaceLinkEvent::Synced { .. })));
    let end = Instant::now() + Duration::from_secs(20);
    let mut i = 0.0;
    loop {
        if i < 10.0 {
            omc.race_link().unwrap().outgoing(&state(mine, i), now());
            i += 1.0;
        }
        seen[0].extend(omc.update(now()));
        node_log.extend(rx.try_iter());
        let node_heard = node_log.iter().filter(|v| v["state"]["vehicle"] == mine).count();
        if states_from(&seen[0], theirs).len() >= 5 && node_heard >= 5 && node_log.iter().any(|v| v["done"] == true) {
            break;
        }
        assert!(Instant::now() < end, "cross-play timed out: OMC heard {} states, Node {node_heard}: {node_log:?}", states_from(&seen[0], theirs).len());
        std::thread::sleep(Duration::from_millis(50));
    }
    // What OpenMTM2 sent, as OMC decoded it; what OMC sent, as OpenMTM2 decoded it.
    let from_node = states_from(&seen[0], theirs);
    assert_eq!(from_node[0].pos, [0.5, 2.0, 3.0]);
    assert_eq!((from_node[0].gear, from_node[0].auto_shift, from_node[0].steer as f32), (5, true, 0.25));
    let at_node: Vec<f64> = node_log.iter().filter(|v| v["state"]["vehicle"] == mine).map(|v| v["state"]["pos"][0].as_f64().unwrap()).collect();
    assert_eq!(&at_node[..5], &[0.0, 1.0, 2.0, 3.0, 4.0]);
    assert!(has_race(&seen[0], |r| matches!(r, RaceLinkEvent::Event(NetEvent::Horn { vehicle }) if *vehicle == theirs)), "OpenMTM2's horn event");
    let status = child.wait().expect("node exits");
    assert!(status.success());
    pump(&mut [&mut omc], &mut seen, "OpenMTM2 leaving", |_, s| s[0].iter().any(|e| matches!(e, SessionEvent::Notice(n) if n.code == "left")));
    omc.leave();
    a.close();
}

/// wss:// with rustls and webpki's roots against a public server, gated on `OMC_ROOM_WSS` (an address as a player
/// types it, such as multiplayer.openmtm2.workers.dev): hello, the first ping, the room list.
#[test]
fn wss_to_a_public_server() {
    let Some(addr) = std::env::var("OMC_ROOM_WSS").ok().filter(|s| !s.is_empty()) else {
        eprintln!("OMC_ROOM_WSS is not set: skipped");
        return;
    };
    let (client, mut sub) = connect(&addr, "OMC check", &[mtmnet::room::caps::ROOM_RACE]);
    assert!(client.url().starts_with("wss://"));
    let id = client.list();
    let answer = sub.wait_reply(id, WAIT).expect("the list");
    eprintln!("{}: server {:?}, {} public rooms, round trip {:?} ms", client.url(), client.info().unwrap().server_name, omc_net::room_transport::parse_rooms(&answer).len(), client.latency());
    client.close();
    assert!(sub.wait_event(WAIT, |e| matches!(e, omc_net::room_transport::ServerEvent::Closed { .. }).then_some(())).is_some());
}
