//! The classic lobby and race protocol over a loopback network. Ports OpenMTM2 `tests/net-legacy-session.test.mjs`,
//! with its `tests/helpers/loopback-transport.mjs` (`createLoopbackNetwork`): delivery is queued and happens on
//! `flush`, and `star` makes it like CP3's direct connect (a client hears only of the host joining and leaving).

use super::*;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

// ---- The loopback network ----

struct Member {
    name: String,
    inbox: Vec<TransportEvent>,
}

struct Net {
    members: BTreeMap<u32, Member>,
    next_id: u32,
    host: Option<u32>,
    /// (to, event, only while `to` is a member): what `flush` delivers.
    queue: Vec<(u32, TransportEvent, bool)>,
    star: bool,
}

#[derive(Clone)]
struct Network(Arc<Mutex<Net>>);

impl Network {
    fn new(star: bool) -> Network {
        Network(Arc::new(Mutex::new(Net { members: BTreeMap::new(), next_id: 1, host: None, queue: Vec::new(), star })))
    }
    /// `join(name)`: the first member is the host.
    fn join(&self, name: &str) -> LoopT {
        let mut n = self.0.lock().unwrap();
        let id = n.next_id;
        n.next_id += 1;
        if n.host.is_none() {
            n.host = Some(id);
        }
        let (host, star) = (n.host, n.star);
        let hears = |a: u32, b: u32| !star || Some(a) == host || Some(b) == host;
        let others: Vec<(u32, String)> = n.members.iter().map(|(k, m)| (*k, m.name.clone())).collect();
        for (m, mname) in others {
            if hears(m, id) {
                n.queue.push((m, TransportEvent::Peer { id, name: name.into(), joined: true }, false));
            }
            if hears(id, m) {
                n.queue.push((id, TransportEvent::Peer { id: m, name: mname, joined: true }, false));
            }
        }
        n.members.insert(id, Member { name: name.into(), inbox: Vec::new() });
        LoopT { net: self.clone(), id, name: name.into() }
    }
    /// One round of delivery; whether anything was queued.
    fn deliver(&self) -> bool {
        let mut n = self.0.lock().unwrap();
        let q = std::mem::take(&mut n.queue);
        let any = !q.is_empty();
        for (to, e, _) in q {
            if let Some(m) = n.members.get_mut(&to) {
                m.inbox.push(e);
            }
        }
        any
    }
    fn idle(&self) -> bool {
        self.0.lock().unwrap().queue.is_empty()
    }
    fn members(&self) -> Vec<u32> {
        self.0.lock().unwrap().members.keys().copied().collect()
    }
}

struct LoopT {
    net: Network,
    id: u32,
    name: String,
}

impl Transport for LoopT {
    fn self_id(&self) -> PeerId {
        self.id
    }
    fn peers(&self) -> Vec<PeerId> {
        let n = self.net.0.lock().unwrap();
        n.members.keys().copied().filter(|&k| k != self.id && (!n.star || Some(k) == n.host || Some(self.id) == n.host)).collect()
    }
    fn host(&self) -> Option<PeerId> {
        self.net.0.lock().unwrap().host
    }
    fn send(&mut self, to: Option<PeerId>, bytes: &[u8], _reliable: bool) {
        let mut n = self.net.0.lock().unwrap();
        if !n.members.contains_key(&self.id) {
            return;
        }
        let ids: Vec<u32> = n.members.keys().copied().filter(|&k| k != self.id && to.is_none_or(|t| t == k)).collect();
        for k in ids {
            n.queue.push((k, TransportEvent::Message { from: self.id, bytes: bytes.to_vec() }, true));
        }
    }
    fn poll(&mut self) -> Vec<TransportEvent> {
        let mut n = self.net.0.lock().unwrap();
        n.members.get_mut(&self.id).map(|m| std::mem::take(&mut m.inbox)).unwrap_or_default()
    }
    fn close(&mut self) {
        let mut n = self.net.0.lock().unwrap();
        if n.members.remove(&self.id).is_none() {
            return;
        }
        let (host, star) = (n.host, n.star);
        let left: Vec<u32> = n.members.keys().copied().collect();
        for &m in &left {
            if !star || Some(m) == host || Some(self.id) == host {
                n.queue.push((m, TransportEvent::Peer { id: self.id, name: self.name.clone(), joined: false }, false));
            }
        }
        if host == Some(self.id) {
            // The lowest id left takes over, as DirectPlay's host migration does.
            n.host = left.iter().copied().min();
            if let Some(h) = n.host {
                for &m in &left {
                    n.queue.push((m, TransportEvent::Host(h), false));
                }
            }
        }
    }
}

// ---- Sessions on it ----

#[derive(Clone)]
struct Clock(Arc<Mutex<f64>>);

impl Clock {
    fn new() -> Clock {
        Clock(Arc::new(Mutex::new(0.0)))
    }
    fn add(&self, ms: f64) {
        *self.0.lock().unwrap() += ms;
    }
    fn now(&self) -> Box<dyn Fn() -> f64 + Send> {
        let c = self.0.clone();
        Box::new(move || *c.lock().unwrap())
    }
}

fn lcg(seed: u64) -> Box<dyn FnMut() -> f64 + Send> {
    let mut x = seed;
    Box::new(move || {
        x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (x >> 11) as f64 / (1u64 << 53) as f64
    })
}

fn options(name: &str, clock: &Clock) -> LegacyOptions {
    LegacyOptions {
        me: Me { name: name.into(), truck: "BIGFOOT.TRK".into(), skill: 1 },
        has_track: Box::new(|_| true),
        track_crc: Box::new(|_| Some(0x1234)),
        now: clock.now(),
        random: lcg(name.len() as u64 + 7),
        profile: None,
    }
}

struct Lobby {
    net: Network,
    s: Vec<LegacySession>,
    ev: Vec<Vec<LegacyEvent>>,
    clock: Clock,
}

impl Lobby {
    fn new(names: &[&str], star: bool, tweak: impl Fn(&str, &mut LegacyOptions)) -> Lobby {
        let net = Network::new(star);
        let clock = Clock::new();
        let mut s = Vec::new();
        for name in names {
            let t = net.join(name);
            let mut o = options(name, &clock);
            tweak(name, &mut o);
            s.push(LegacySession::new(Box::new(t), o));
        }
        let mut l = Lobby { net, ev: vec![Vec::new(); s.len()], s, clock };
        l.flush();
        l
    }
    /// `network.flush()`, with each session's `update` standing in for its listeners.
    fn flush(&mut self) {
        for _ in 0..100 {
            let moved = self.net.deliver();
            for (i, s) in self.s.iter_mut().enumerate() {
                self.ev[i].extend(s.update());
            }
            if !moved && self.net.idle() {
                break;
            }
        }
    }
    fn take(&mut self, i: usize) -> Vec<LegacyEvent> {
        std::mem::take(&mut self.ev[i])
    }
}

fn notices(ev: &[LegacyEvent]) -> Vec<&'static str> {
    ev.iter().filter_map(|e| if let LegacyEvent::Notice(n) = e { Some(n.code) } else { None }).collect()
}
fn chats(ev: &[LegacyEvent]) -> Vec<(String, bool)> {
    ev.iter().filter_map(|e| if let LegacyEvent::Chat(c) = e { Some((c.text.clone(), c.private)) } else { None }).collect()
}
fn race_events(ev: &[LegacyEvent]) -> Vec<RaceEvent> {
    ev.iter().filter_map(|e| if let LegacyEvent::Race(r) = e { Some(r.clone()) } else { None }).collect()
}
fn player(st: &LegacyState, dpid: u32) -> &LegacyPlayer {
    st.players.iter().find(|p| p.dpid == dpid).expect("player")
}

#[test]
fn the_list_columns_as_the_game_words_them() {
    assert_eq!(status_text(true, location::MULTIPLAYER), "Ready");
    assert_eq!(status_text(true, location::RACING), "Racing!");
    assert_eq!(status_text(false, location::GARAGE), "Garage");
    assert_eq!(status_text(false, 42), "Unknown");
    assert_eq!(latency_text(true, None), "Local");
    assert_eq!(latency_text(false, None), "Unknown");
    assert_eq!(latency_text(false, Some(120.0)), "Low");
    assert_eq!(latency_text(false, Some(900.0)), "Normal");
    assert_eq!(latency_text(false, Some(2000.0)), "High");
    assert_eq!(version_text(0x0201), "");
    assert_eq!(version_text(0x0204), " (Version 2.04)");
    assert_eq!(version_text(0x0232), " (Version 2.50)");
    assert_eq!(latency_ms(true, Some(0.0)), None);
    assert_eq!(latency_ms(false, Some(12.4)), Some(12.0));
    assert_eq!(skill_text(2), "Professional");
}

#[test]
fn a_newcomer_gets_everyones_info_and_the_hosts_track_laps_and_weather() {
    let mut l = Lobby::new(&["Host", "Ann"], false, |_, _| {});
    l.s[0].set_track("TPARK.SIT", "Farm Road 29").unwrap();
    l.s[0].set_laps(5).unwrap();
    l.s[0].set_weather(2).unwrap();
    l.flush();
    let a = l.s[1].state();
    assert_eq!(a.game.track.as_ref().unwrap().name, "Farm Road 29");
    assert_eq!(a.game.laps, 5);
    assert_eq!(a.game.weather, 2);
    let host = l.s[0].self_id();
    assert_eq!(player(&a, host).truck, "BIGFOOT.TRK");
    assert!(!a.is_host);
    assert!(l.s[0].state().is_host);
}

#[test]
fn ready_location_chat_and_the_host_may_start_once_all_are_ready() {
    let mut l = Lobby::new(&["Host", "Ann", "Ben"], false, |_, _| {});
    l.take(0);
    l.take(2);
    l.s[0].set_track("TPARK.SIT", "Farm Road 29").unwrap();
    l.s[1].set_ready(true);
    l.s[1].set_location(location::GARAGE);
    l.s[1].chat("hello everyone", None);
    let host = l.s[0].self_id();
    l.s[1].chat("just you", Some(host));
    l.flush();
    let ann = l.s[1].self_id();
    let st = l.s[0].state();
    let seen = player(&st, ann);
    assert!(seen.ready);
    assert_eq!(status_text(seen.ready, seen.location), "Ready");
    assert_eq!(chats(&l.take(0)), vec![("hello everyone".to_string(), false), ("just you".to_string(), true)]);
    assert_eq!(chats(&l.take(2)).into_iter().map(|c| c.0).collect::<Vec<_>>(), vec!["hello everyone"]);
    assert!(!l.s[0].can_start(), "Ben is not ready");
    l.s[2].set_ready(true);
    l.flush();
    assert!(l.s[0].can_start());
}

#[test]
fn a_track_installed_during_the_lobby_clears_its_mark() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let here = Arc::new(AtomicBool::new(false));
    let mut l = Lobby::new(&["Host", "Cy"], false, |name, o| {
        if name == "Cy" {
            let here = here.clone();
            o.has_track = Box::new(move |_| here.load(Ordering::Relaxed));
        }
    });
    l.s[0].set_track("TPARK.SIT", "Farm Road 29").unwrap();
    l.flush();
    let cy = l.s[1].self_id();
    assert!(player(&l.s[0].state(), cy).missing_track);
    l.s[1].recheck_track();
    l.flush();
    assert!(player(&l.s[0].state(), cy).missing_track, "still not here");
    here.store(true, Ordering::Relaxed);
    l.s[1].recheck_track();
    l.flush();
    let st = l.s[0].state();
    let p = player(&st, cy);
    assert!(!p.missing_track && p.track_crc == Some(0x1234));
}

#[test]
fn a_joiner_without_the_track_says_so_and_a_same_checksum_is_not_noticed() {
    let mut l2 = Lobby::new(&["Host2", "Cy"], false, |name, o| {
        if name == "Cy" {
            o.has_track = Box::new(|sit| sit != "TPARK.SIT");
        }
    });
    l2.take(0);
    l2.s[0].set_track("TPARK.SIT", "Farm Road 29").unwrap();
    l2.flush();
    assert!(notices(&l2.take(0)).contains(&"theyLackTrack"));
    assert!(!l2.s[0].can_start());

    let mut l = Lobby::new(&["Host", "Ann"], false, |_, _| {});
    l.take(0);
    l.s[0].set_track("TPARK.SIT", "Farm Road 29").unwrap();
    l.flush();
    assert!(!notices(&l.take(0)).contains(&"trackVersion"), "same checksum");
    let ann = l.s[1].self_id();
    assert_eq!(player(&l.s[0].state(), ann).track_crc, Some(0x1234));

    // Another checksum is noticed.
    let mut l3 = Lobby::new(&["Host", "Dee"], false, |name, o| {
        if name == "Dee" {
            o.track_crc = Box::new(|_| Some(0x9999));
        }
    });
    l3.take(0);
    l3.s[0].set_track("TPARK.SIT", "Farm Road 29").unwrap();
    l3.flush();
    assert!(notices(&l3.take(0)).contains(&"trackVersion"));
}

fn starts(ev: &[LegacyEvent]) -> Vec<StartInfo> {
    ev.iter().filter_map(|e| if let LegacyEvent::Start(s) = e { Some(s.clone()) } else { None }).collect()
}

#[test]
fn start_every_player_gets_a_slot_and_the_start_packet_carries_the_resolved_weather() {
    let mut l = Lobby::new(&["Host", "Ann", "Ben"], false, |_, _| {});
    l.s[0].set_track("TPARK.SIT", "Farm Road 29").unwrap();
    l.s[0].set_weather(-1).unwrap();
    l.flush();
    l.s[1].set_ready(true);
    l.s[2].set_ready(true);
    l.flush();
    for i in 0..3 {
        l.take(i);
    }
    l.s[0].start(None, || 4).unwrap();
    l.flush();
    let all: Vec<StartInfo> = (0..3).flat_map(|i| starts(&l.take(i))).collect();
    assert_eq!(all.len(), 3);
    for s in &all {
        assert_eq!(s.weather, 4);
        assert_eq!(s.sit, "TPARK.SIT");
        assert_eq!(s.entrants.iter().map(|e| e.vehicle).collect::<Vec<_>>(), vec![1, 2, 3]);
    }
    // Every machine has the same seating.
    let seat = |s: &StartInfo| s.entrants.iter().map(|e| e.dpid).collect::<Vec<_>>();
    assert_eq!(seat(&all[0]), seat(&all[1]));
    assert_eq!(seat(&all[1]), seat(&all[2]));
    assert!(all[0].host && !all[1].host);
}

fn synced(ev: &[LegacyEvent]) -> Vec<BarrierOutcome> {
    ev.iter().filter_map(|e| if let LegacyEvent::Synced(r) = e { Some(r.clone()) } else { None }).collect()
}

fn started(names: &[&str]) -> Lobby {
    let mut l = Lobby::new(names, false, |_, _| {});
    l.s[0].set_track("TPARK.SIT", "Farm Road 29").unwrap();
    for s in l.s.iter_mut().skip(1) {
        s.set_ready(true);
    }
    l.flush();
    l.s[0].start(None, || 0).unwrap();
    l.flush();
    for i in 0..names.len() {
        l.take(i);
    }
    l
}

#[test]
fn in_the_race_the_sync_barrier_positions_state_and_leavers_become_net_race_events() {
    let mut l = started(&["Host", "Ann"]);
    l.s[0].race_link().unwrap().sync();
    l.s[1].race_link().unwrap().sync();
    l.flush();
    l.clock.add(1000.0);
    l.flush();
    let (a, b) = (synced(&l.ev[0]), synced(&l.ev[1]));
    assert!(a.len() == 1 && a[0].complete, "{a:?}");
    assert!(b.len() == 1 && b[0].complete, "{b:?}");
    l.take(1);

    let host = l.s[0].self_id();
    let mut link = l.s[0].race_link().unwrap();
    let mut pos = [[0.0; 3]; 9];
    for (i, p) in pos.iter_mut().enumerate() {
        p[0] = i as f64;
    }
    link.send_positions(pos);
    let vehicle = link.entrants().iter().find(|e| e.dpid == host).unwrap().vehicle;
    link.outgoing(RaceOut::State(TruckState {
        vehicle: vehicle as u8,
        pos: [1.0, 2.0, 3.0],
        bvel: [0.0, 0.0, 9.0],
        euler: [0.0, 0.0, std::f64::consts::FRAC_PI_2],
        throttle: 1.0,
        gear: 4,
        auto_shift: true,
        ..TruckState::default()
    }));
    link.outgoing(RaceOut::Go);
    link.leave();
    l.flush();
    let got = race_events(&l.take(1));
    let kinds: Vec<&str> = got
        .iter()
        .map(|e| match e {
            RaceEvent::Positions(_) => "positions",
            RaceEvent::State { .. } => "state",
            RaceEvent::Go => "go",
            RaceEvent::Gone { .. } => "gone",
            _ => "other",
        })
        .collect();
    assert_eq!(kinds, ["positions", "state", "go", "gone"]);
    let RaceEvent::State { state, sender } = &got[1] else { unreachable!() };
    assert_eq!(u32::from(state.vehicle), vehicle);
    assert_eq!(*sender, host);
    assert!((state.euler[2] - std::f64::consts::FRAC_PI_2).abs() < 0.03);
    assert_eq!(got[3], RaceEvent::Gone { vehicle });
}

#[test]
fn results_are_exchanged_by_the_rslt_barrier() {
    let mut l = started(&["Host", "Ann"]);
    l.s[0].race_link().unwrap().exchange_results(MyResult { laps: 3, total: 181.5, best: 58.25, laps_led: 0 });
    l.s[1].race_link().unwrap().exchange_results(MyResult { laps: 3, total: 190.0, best: 61.0, laps_led: 0 });
    l.flush();
    l.clock.add(1000.0);
    l.flush();
    let ann = l.s[1].self_id();
    let ann_vehicle = l.s[0].race_link().unwrap().entrants().iter().find(|e| e.dpid == ann).unwrap().vehicle;
    let res: Vec<Vec<(u32, RaceResult)>> = l.ev[0].iter().filter_map(|e| if let LegacyEvent::Results { by_vehicle, .. } = e { Some(by_vehicle.clone()) } else { None }).collect();
    assert_eq!(res.len(), 1);
    let at_host = res[0].iter().find(|(v, _)| *v == ann_vehicle).unwrap().1;
    assert_eq!(at_host.total, 190.0);
    assert_eq!(at_host.code, BARRIER_RESULTS);

    // Back in the lobby.
    l.s[0].race_link().unwrap().finish(0);
    l.flush();
    assert!(!l.s[0].state().racing);
}

#[test]
fn the_race_release_tells_everyone_we_are_racing() {
    // reply_to_kmaster_online_rooms_7.md 1d: 0x11 9 to everyone at the race release.
    let mut l = started(&["Host", "Ann"]);
    l.s[0].race_link().unwrap().sync();
    l.s[1].race_link().unwrap().sync();
    l.flush();
    l.clock.add(1000.0);
    l.flush();
    let (host, ann) = (l.s[0].self_id(), l.s[1].self_id());
    assert_eq!(player(&l.s[0].state(), ann).location, location::RACING);
    assert_eq!(player(&l.s[1].state(), host).location, location::RACING);
}

#[test]
fn the_rslt_barrier_sends_ours_even_when_every_other_result_came_first() {
    // reply_to_kmaster_online_rooms_7.md 1b: the host finished first and waits on Ann; Ann has the host's result before
    // her own wait, and still sends hers, so the host is not left to its 30 s.
    let mut l = started(&["Host", "Ann"]);
    l.s[0].race_link().unwrap().exchange_results(MyResult { laps: 3, total: 181.5, best: 58.25, laps_led: 0 });
    l.flush();
    l.clock.add(1000.0);
    l.flush();
    l.s[1].race_link().unwrap().exchange_results(MyResult { laps: 3, total: 190.0, best: 61.0, laps_led: 0 });
    l.flush();
    let ann: Vec<usize> = l.take(1).iter().filter_map(|e| if let LegacyEvent::Results { by_vehicle, .. } = e { Some(by_vehicle.len()) } else { None }).collect();
    assert_eq!(ann, [1]);
    l.clock.add(1000.0);
    l.flush();
    let host: Vec<f32> = l.take(0).iter().filter_map(|e| if let LegacyEvent::Results { by_vehicle, .. } = e { Some(by_vehicle[0].1.total) } else { None }).collect();
    assert_eq!(host, [190.0]);
}

#[test]
fn the_host_leaving_the_next_one_takes_over_and_cancels_the_lobby() {
    let mut l = Lobby::new(&["Host", "Ann", "Ben"], false, |_, _| {});
    l.s[1].set_ready(true);
    l.flush();
    l.s[0].leave();
    l.flush();
    assert!(l.s[1].state().is_host);
    assert!(l.s[1].state().players.iter().all(|p| !p.ready), "0x0e 9 clears the ready flags");
    assert!(l.s[2].state().players.iter().all(|p| !p.ready));
    assert_eq!(l.net.members().len(), 2);
    assert!(notices(&l.ev[2]).contains(&"host"));
}

#[test]
fn a_kick_closes_the_kicked_players_session() {
    let mut l = Lobby::new(&["Host", "Ann"], false, |_, _| {});
    let ann = l.s[1].self_id();
    l.s[0].kick(ann).unwrap();
    l.flush();
    assert!(l.take(1).contains(&LegacyEvent::Left { reason: "removed".into() }));
    assert!(l.s[1].kick(1).is_err(), "only the host kicks");
}

#[test]
fn the_hosts_player_list_people_not_computers_in_a_star_how_clients_meet() {
    // CP3's direct connect: a client hears only of the host; the host's 0x81 tells it of the others (14.5).
    let mut l = Lobby::new(&["Host", "Ann", "Ben"], true, |_, _| {});
    let names = |s: &LegacySession| {
        let mut n: Vec<String> = s.state().players.iter().map(|p| p.name.clone()).collect();
        n.sort();
        n
    };
    assert_eq!(names(&l.s[1]), ["Ann", "Ben", "Host"]);
    assert_eq!(names(&l.s[2]), ["Ann", "Ben", "Host"]);
    assert!(l.s[1].state().players.iter().all(|p| !p.computer), "0x81 announces people");
    // Ann and Ben greeted each other (0x03), so each knows the other's truck.
    let ben = l.s[2].self_id();
    assert_eq!(player(&l.s[1].state(), ben).truck, "BIGFOOT.TRK");
    assert!(!l.s[2].state().is_host);
    assert_eq!(l.s[2].state().host_id, Some(l.s[0].self_id()));
    // Ben leaves: the host's list drops him, and its 0x83 tells Ann.
    l.s[2].leave();
    l.flush();
    assert_eq!(names(&l.s[0]), ["Ann", "Host"]);
    assert_eq!(names(&l.s[1]), ["Ann", "Host"]);
}

// ---- Community Patch hosts, played by hand ----

struct CpHost {
    net: Network,
    host_t: LoopT,
    ann: LegacySession,
    ann_ev: Vec<LegacyEvent>,
    heard: Vec<Packet>,
    heard_ty: Vec<u8>,
    profile: Profile,
    clock: Clock,
}

impl CpHost {
    /// `cpHost(profile)`: a CP host announces its version in 0x03 and talks in its own profile.
    fn new(profile: Profile, ann_profile: Option<Profile>) -> CpHost {
        let net = Network::new(true);
        let host_t = net.join("CP Host");
        let clock = Clock::new();
        let mut o = options("Ann", &clock);
        o.profile = ann_profile;
        let ann = LegacySession::new(Box::new(net.join("Ann")), o);
        let mut s = CpHost { net, host_t, ann, ann_ev: Vec::new(), heard: Vec::new(), heard_ty: Vec::new(), profile, clock };
        s.flush();
        let info = InfoPacket { truck: "GRAVE.TRK".into(), version: profile.version(), location: 5, skill: 2, ..InfoPacket::default() };
        s.host_send(Packet::Info(info), true);
        s.flush();
        s
    }
    fn host_send(&mut self, p: Packet, reliable: bool) {
        let me = self.host_t.self_id();
        let bytes = p.encode(me, self.profile).unwrap();
        self.host_t.send(None, &bytes, reliable);
    }
    fn flush(&mut self) {
        for _ in 0..100 {
            let moved = self.net.deliver();
            self.ann_ev.extend(self.ann.update());
            for e in self.host_t.poll() {
                if let TransportEvent::Message { bytes, .. } = e {
                    let d = decode_packet(&bytes, self.profile).unwrap();
                    self.heard_ty.push(d.ty);
                    if let Ok(p) = d.packet {
                        self.heard.push(p);
                    }
                }
            }
            if !moved && self.net.idle() {
                break;
            }
        }
    }
    /// `cpStart`: the host seats both players and starts (0x87 slots, 0x14 in its profile).
    fn start(&mut self, race_id: Option<u32>) {
        let (h, a) = (self.host_t.self_id(), self.ann.self_id());
        self.host_send(Packet::Slot { dpid: h, slot: 1 }, false);
        self.host_send(Packet::Slot { dpid: a, slot: 2 }, false);
        self.host_send(Packet::Start { sit: "TPARK.SIT".into(), laps: 3, weather: 0, race_id }, true);
        self.flush();
    }
    fn states(&self) -> Vec<&packets::StatePacket> {
        self.heard.iter().filter_map(|p| if let Packet::State(s) = p { Some(s) } else { None }).collect()
    }
}

fn cp_state() -> TruckState {
    TruckState {
        vehicle: 1,
        pos: [100.0, 5.0, -40.0],
        bvel: [0.0, 0.0, 30.0],
        euler: [0.2, -0.1, 2.5],
        steer: 0.15,
        throttle: 1.0,
        brake_rear: 0.0,
        gear: 4,
        auto_shift: true,
        score: 0.0,
        tick: None,
        poses: None,
    }
}

#[test]
fn a_cp3_hosts_65_byte_state_is_read_in_radians_and_ann_sends_cp3s() {
    let mut s = CpHost::new(Profile::Cp3, None);
    let h = s.host_t.self_id();
    assert_eq!(player(&s.ann.state(), h).version, 0x3400);
    s.start(None);
    s.ann_ev.clear();
    let st = state_fields(&TruckState { tick: Some(50), ..cp_state() }, Profile::Cp3);
    s.host_send(Packet::State(st), false);
    s.host_send(Packet::Progress { truck: 0, segments: 12, total: 33.5 }, false);
    s.flush();
    let got = race_events(&s.ann_ev);
    let RaceEvent::State { state, sender } = &got[0] else { panic!("{got:?}") };
    assert_eq!(state.vehicle, 1);
    assert_eq!(state.pos, [100.0, 5.0, -40.0]);
    assert!((state.euler[2] - 2.5).abs() < 1e-6, "radians, not byte values");
    assert!((state.steer - 0.15).abs() < 1e-6);
    assert_eq!(state.tick, Some(50), "the sender's tick goes with it");
    assert_eq!(*sender, h);
    // 0x26's truck is the 0-based index: truck 0 is vehicle 1.
    assert_eq!(got[1], RaceEvent::Progress { vehicle: 1, segments: 12, total: 33.5 });
    s.ann.race_link().unwrap().outgoing(RaceOut::State(TruckState { vehicle: 2, ..cp_state() }));
    s.flush();
    let sent = s.states();
    assert_eq!(sent.len(), 1, "Ann's 0x02 is CP3's 65 bytes");
    assert!(sent[0].tick.unwrap() > 0);
    assert!((sent[0].psi - 2.5).abs() < 1e-6);
}

#[test]
fn a_cp4_host_116_byte_state_the_race_id_and_the_load_barrier() {
    let mut s = CpHost::new(Profile::Cp4, None);
    let race_id = 0x2468_ace1;
    s.start(Some(race_id));
    assert_eq!(s.ann.race_link().unwrap().race_id(), Some(race_id));
    s.ann_ev.clear();
    s.ann.race_link().unwrap().sync();
    s.flush();
    let loaded = s.heard.iter().find_map(|p| if let Packet::RaceLoaded { race_id } = p { Some(*race_id) } else { None });
    assert_eq!(loaded, Some(race_id), "Ann says she loaded this race");
    s.host_send(Packet::RaceRelease { race_id: race_id + 2 }, true);
    s.host_send(Packet::RaceRelease { race_id }, true);
    s.flush();
    let r = synced(&s.ann_ev);
    assert_eq!(r, vec![BarrierOutcome { complete: true, missing: vec![] }]);
    assert!(s.heard.contains(&Packet::Barrier { code: BARRIER_SYNC }), "a sync code still goes once");
    s.ann_ev.clear();

    let older = vec![OlderPose { age: 3, pos: [99.0, 5.0, -41.0], euler: [0.2, -0.1, 2.4] }];
    let st = state_fields(&TruckState { tick: Some(900), poses: Some(older), ..cp_state() }, Profile::Cp4);
    s.host_send(Packet::State(st), false);
    s.flush();
    let got = race_events(&s.ann_ev);
    assert_eq!(got.len(), 1);
    let RaceEvent::State { state, .. } = &got[0] else { panic!() };
    assert_eq!(state.pos, [100.0, 5.0, -40.0], "the packet's own pose, the newest");
    assert!((state.euler[0] - 0.2).abs() < 1e-6);

    let mine = |x: f64| RaceOut::State(TruckState { vehicle: 2, pos: [x, 5.0, -40.0], ..cp_state() });
    s.ann.race_link().unwrap().outgoing(mine(100.0));
    s.clock.add(250.0);
    s.ann.race_link().unwrap().outgoing(mine(101.0));
    s.clock.add(250.0);
    s.ann.race_link().unwrap().outgoing(mine(102.0));
    s.flush();
    let sent = s.states();
    assert_eq!(sent.len(), 3, "Ann's 0x02 are CP4's 116 bytes");
    let poses = |i: usize| sent[i].poses.clone().unwrap();
    assert_eq!(poses(0).count, 0);
    assert_eq!(poses(1).count, 1);
    // 250 ms is 6 ticks of 0xa3d / 65536 s; the older poses come newest first.
    assert_eq!((poses(2).count, poses(2).ages), (2, [6, 12]));
    assert_eq!(poses(2).pos, [[101.0, 5.0, -40.0], [100.0, 5.0, -40.0]]);
    assert_eq!(sent[2].tick.unwrap() - sent[0].tick.unwrap(), 12);
}

#[test]
fn a_retail_host_is_read_and_answered_in_retails_layout() {
    let mut s = CpHost::new(Profile::Retail, None);
    s.start(None);
    assert_eq!(s.ann.race_link().unwrap().race_id(), None);
    s.ann.race_link().unwrap().outgoing(RaceOut::State(TruckState { vehicle: 2, ..cp_state() }));
    s.flush();
    let sent = s.states();
    assert_eq!(sent[0].psi, 101.0, "byte-coded: 2.5 rad is byte 101");
}

#[test]
fn a_patch_build_we_have_no_layouts_for_is_refused_and_its_host_ends_the_session() {
    let net = Network::new(true);
    let mut host_t = net.join("CP Host");
    let clock = Clock::new();
    let mut ann = LegacySession::new(Box::new(net.join("Ann")), options("Ann", &clock));
    let mut ev = Vec::new();
    for _ in 0..3 {
        net.deliver();
        ev.extend(ann.update());
    }
    let info = InfoPacket { truck: "GRAVE.TRK".into(), version: 0x3403, location: 5, skill: 2, ..InfoPacket::default() };
    let bytes = Packet::Info(info).encode(host_t.self_id(), Profile::Cp4).unwrap();
    host_t.send(None, &bytes, true);
    for _ in 0..3 {
        net.deliver();
        ev.extend(ann.update());
    }
    assert!(notices(&ev).contains(&"unknownVersion"));
    let left: Vec<&LegacyEvent> = ev.iter().filter(|e| matches!(e, LegacyEvent::Left { .. })).collect();
    assert_eq!(left, vec![&LegacyEvent::Left { reason: "version".into() }]);
}

#[test]
fn in_a_relay_room_only_the_rooms_build_is_played_with() {
    let net = Network::new(true);
    let host_t = net.join("Host");
    let clock = Clock::new();
    let mut o = options("Ann", &clock);
    o.profile = Some(Profile::Cp4);
    let mut ann = LegacySession::new(Box::new(host_t), o);
    let mut cp3 = net.join("Cp3");
    let mut ev = Vec::new();
    let pump = |ann: &mut LegacySession, ev: &mut Vec<LegacyEvent>| {
        for _ in 0..3 {
            net.deliver();
            ev.extend(ann.update());
        }
    };
    pump(&mut ann, &mut ev);
    let info = InfoPacket { truck: "GRAVE.TRK".into(), version: 0x3400, location: 5, skill: 2, ..InfoPacket::default() };
    cp3.send(None, &Packet::Info(info).encode(cp3.self_id(), Profile::Cp3).unwrap(), true);
    pump(&mut ann, &mut ev);
    assert!(notices(&ev).contains(&"unknownVersion"));
    assert!(!ev.iter().any(|e| matches!(e, LegacyEvent::Left { .. })), "a player we cannot read does not end the host's session");
    assert!(player(&ann.state(), cp3.self_id()).unreadable);
    cp3.send(None, &Packet::Ready { ready: 1 }.encode(cp3.self_id(), Profile::Cp3).unwrap(), true);
    pump(&mut ann, &mut ev);
    assert!(!player(&ann.state(), cp3.self_id()).ready, "its packets are dropped");
}

#[test]
fn cp4_original_physics_reaches_every_joiner_and_a_parallel_penalty_is_set_not_added() {
    let mut l = Lobby::new(&["Host", "Ann"], false, |_, o| o.profile = Some(Profile::Cp4));
    l.s[0].set_original_physics(true).unwrap();
    l.flush();
    assert!(l.s[1].state().game.original_physics);
    assert!(l.s[1].set_original_physics(false).is_err());
    l.take(0);
    l.s[1].send_penalty(2, 5000);
    l.s[1].send_penalty(2, 5000);
    l.flush();
    assert_eq!(l.s[0].penalties().get(&2), Some(&5000), "a repeat cannot count twice");
    let heard = l.take(0).iter().filter(|e| matches!(e, LegacyEvent::Penalty { .. })).count();
    assert_eq!(heard, 2);
    l.s[0].set_original_physics(false).unwrap();
    l.flush();
    assert!(!l.s[1].state().game.original_physics);
}

#[test]
fn cp4_version_is_0x3406_and_every_player_is_readable() {
    assert_eq!(Profile::Cp4.version(), 0x3406);
    let l = Lobby::new(&["Host", "Ann"], false, |_, o| o.profile = Some(Profile::Cp4));
    assert_eq!(l.s[1].state().players.iter().filter(|p| p.unreadable).count(), 0);
}

#[test]
fn cp4_trucks_number_from_0_and_a_state_keeps_its_tick_poses_and_sender() {
    let mut s = CpHost::new(Profile::Cp4, None);
    s.start(Some(0x1357));
    s.ann_ev.clear();
    // Ours out: Ann is vehicle 2, so truck 1 on the wire; a hit on the host's vehicle 1 is target 0.
    {
        let mut link = s.ann.race_link().unwrap();
        link.outgoing(RaceOut::Progress { vehicle: 2, segments: 7, total: 61.25 });
        link.outgoing(RaceOut::Collision { vehicle: 2, target: 1, linear: [10.0, 0.0, -500.0], angular: [0.0, 40.0, 0.0] });
    }
    s.ann.send_penalty(2, 5000);
    s.ann.race_link().unwrap().outgoing(RaceOut::State(TruckState { vehicle: 2, tick: Some(77), ..cp_state() }));
    s.flush();
    assert!(s.heard.contains(&Packet::Progress { truck: 1, segments: 7, total: 61.25 }));
    assert!(s.heard.contains(&Packet::Collision { target: 0, source: 1, linear: [10.0, 0.0, -500.0], angular: [0.0, 40.0, 0.0] }));
    assert!(s.heard.contains(&Packet::ParallelPenalty { truck: 1, total_ms: 5000 }), "0x2b's truck: 0x26's numbering");
    assert_eq!(s.states()[0].tick, Some(77), "the simulation's own tick is sent");
    // Theirs in: the host hits Ann's truck (index 1) and reports its own penalty.
    s.host_send(Packet::Collision { target: 1, source: 0, linear: [0.0, 0.0, 300.0], angular: [0.0; 3] }, true);
    s.host_send(Packet::ParallelPenalty { truck: 0, total_ms: 2500 }, true);
    let st = state_fields(&TruckState { tick: Some(40), poses: Some(vec![OlderPose { age: 1, pos: [99.0, 5.0, -41.0], euler: [0.0, 0.0, 2.5] }]), ..cp_state() }, Profile::Cp4);
    s.host_send(Packet::State(st), false);
    s.flush();
    let got = race_events(&s.ann_ev);
    let hit = got.iter().find_map(|e| if let RaceEvent::Collision { vehicle, target, .. } = e { Some((*vehicle, *target)) } else { None });
    assert_eq!(hit, Some((1, 2)));
    assert_eq!(s.ann.penalties().get(&1), Some(&2500), "the host's truck 0 is vehicle 1");
    let state = got.iter().find_map(|e| if let RaceEvent::State { state, sender } = e { Some((state.clone(), *sender)) } else { None }).unwrap();
    assert_eq!(state.0.tick, Some(40));
    assert_eq!(state.0.poses.as_ref().map(Vec::len), Some(1));
    assert_eq!(state.1, s.host_t.self_id());
}

#[test]
fn a_cp4_host_waits_for_every_load_and_answers_a_late_one_at_once() {
    let mut l = Lobby::new(&["Host", "Ann"], false, |_, o| o.profile = Some(Profile::Cp4));
    l.s[0].set_track("TPARK.SIT", "Farm Road 29").unwrap();
    l.s[1].set_ready(true);
    l.flush();
    l.s[0].start(None, || 0).unwrap();
    l.flush();
    let id = l.s[0].race_link().unwrap().race_id().unwrap();
    assert_eq!(id & 1, 1, "odd");
    assert_eq!(l.s[1].race_link().unwrap().race_id(), Some(id));
    l.take(0);
    l.take(1);
    l.s[0].race_link().unwrap().sync();
    l.flush();
    assert!(synced(&l.ev[0]).is_empty(), "Ann has not loaded");
    l.s[1].race_link().unwrap().sync();
    l.flush();
    l.clock.add(250.0);
    l.flush();
    assert_eq!(synced(&l.ev[0]), vec![BarrierOutcome { complete: true, missing: vec![] }]);
    l.flush();
    assert_eq!(synced(&l.ev[1]), vec![BarrierOutcome { complete: true, missing: vec![] }]);
}

#[test]
fn cp4_every_truck_number_on_the_wire_is_the_hosts_0x87_slot_less_one() {
    // JS: "CP4: every truck number on the wire is the host's 0x87 slot less one (the first mixed race, host in slot 2)".
    // As raced on 2026-11-29 (reply_to_kmaster_online_rooms_4.md): the CP4 host put itself in slot 2 and OpenMTM2 in
    // slot 1, so OpenMTM2 is truck 0 and the host truck 1 on every machine.
    let mut s = CpHost::new(Profile::Cp4, None);
    let (h, a) = (s.host_t.self_id(), s.ann.self_id());
    s.host_send(Packet::Slot { dpid: a, slot: 1 }, false);
    s.host_send(Packet::Slot { dpid: h, slot: 2 }, false);
    s.host_send(Packet::Start { sit: "TPARK.SIT".into(), laps: 3, weather: 0, race_id: Some(0x2001) }, true);
    s.flush();
    let entrants: Vec<(u32, bool)> = s.ann.race_link().unwrap().entrants().iter().map(|e| (e.vehicle, e.local)).collect();
    assert_eq!(entrants, [(1, true), (2, false)]);
    s.ann_ev.clear();

    // Ours out: vehicle 1 is truck 0 in every per-truck packet.
    {
        let mut link = s.ann.race_link().unwrap();
        link.outgoing(RaceOut::State(TruckState { vehicle: 1, tick: Some(30), ..cp_state() }));
        link.outgoing(RaceOut::Split { vehicle: 1, crossed: 3, split: 12.5 });
        link.outgoing(RaceOut::Damage { vehicle: 1, code: 5 });
        link.outgoing(RaceOut::Lights { vehicle: 1, lamps: 2 });
        link.outgoing(RaceOut::Horn { vehicle: 1 });
        link.outgoing(RaceOut::Yeehaw { vehicle: 1 });
        link.outgoing(RaceOut::Progress { vehicle: 1, segments: 3, total: 0.0 });
    }
    s.flush();
    assert_eq!(s.states()[0].vehicle, 0, "0x02's vehicle byte: truck 0, not the host's 1");
    let heard = |want: fn(&Packet) -> Option<i64>| s.heard.iter().find_map(want);
    assert_eq!(heard(|p| if let Packet::Split { truck, .. } = p { Some(i64::from(*truck)) } else { None }), Some(0));
    assert_eq!(heard(|p| if let Packet::Damage { vehicle, .. } = p { Some(i64::from(*vehicle)) } else { None }), Some(0));
    assert_eq!(heard(|p| if let Packet::Lights { vehicle, .. } = p { Some(i64::from(*vehicle)) } else { None }), Some(0));
    assert_eq!(heard(|p| if let Packet::Horn { truck } = p { Some(i64::from(*truck)) } else { None }), Some(0));
    assert_eq!(heard(|p| if let Packet::Yeehaw { truck } = p { Some(i64::from(*truck)) } else { None }), Some(0));
    assert_eq!(heard(|p| if let Packet::Progress { truck, .. } = p { Some(i64::from(*truck)) } else { None }), Some(0));

    // Theirs in: the host's truck 1 is vehicle 2, never ours.
    let st = state_fields(&TruckState { vehicle: 1, tick: Some(31), ..cp_state() }, Profile::Cp4);
    s.host_send(Packet::State(st), false);
    s.host_send(Packet::Split { truck: 1, next: 2, split: 11.0 }, true);
    s.host_send(Packet::Damage { vehicle: 1, code: 3 }, true);
    s.host_send(Packet::Lights { vehicle: 1, lamps: 0 }, true);
    s.host_send(Packet::Horn { truck: 1 }, true);
    s.flush();
    let got = race_events(&s.ann_ev);
    let of = |want: fn(&RaceEvent) -> Option<i64>| got.iter().find_map(want);
    let vehicles = [
        of(|e| if let RaceEvent::State { state, .. } = e { Some(i64::from(state.vehicle)) } else { None }),
        of(|e| if let RaceEvent::Split { vehicle, .. } = e { Some(i64::from(*vehicle)) } else { None }),
        of(|e| if let RaceEvent::Damage { vehicle, .. } = e { Some(i64::from(*vehicle)) } else { None }),
        of(|e| if let RaceEvent::Lights { vehicle, .. } = e { Some(i64::from(*vehicle)) } else { None }),
        of(|e| if let RaceEvent::Horn { vehicle } = e { Some(i64::from(*vehicle)) } else { None }),
    ];
    assert_eq!(vehicles, [Some(2); 5]);
}

#[test]
fn retail_and_cp3_keep_the_1_based_slot_in_0x02_and_0x0b() {
    // JS: "retail and CP3 keep the 1-based slot in 0x02 and 0x0b".
    for profile in [Profile::Retail, Profile::Cp3] {
        let mut s = CpHost::new(profile, None);
        s.start(None);
        s.ann_ev.clear();
        {
            let mut link = s.ann.race_link().unwrap();
            link.outgoing(RaceOut::State(TruckState { vehicle: 2, ..cp_state() }));
            link.outgoing(RaceOut::Split { vehicle: 2, crossed: 1, split: 9.0 });
        }
        s.host_send(Packet::Split { truck: 1, next: 1, split: 8.0 }, true);
        s.flush();
        assert_eq!(s.states()[0].vehicle, 2, "{profile:?}");
        let split = s.heard.iter().find_map(|p| if let Packet::Split { truck, .. } = p { Some(*truck) } else { None });
        assert_eq!(split, Some(2), "{profile:?}");
        let got = race_events(&s.ann_ev);
        let heard = got.iter().find_map(|e| if let RaceEvent::Split { vehicle, .. } = e { Some(*vehicle) } else { None });
        assert_eq!(heard, Some(1), "{profile:?}");
    }
}

#[test]
fn the_host_leaving_mid_race_the_race_goes_on_and_the_new_host_is_told_to_take_over() {
    // JS: "the host leaving mid-race: the race goes on and the new host is told to take over (CP4 Q11)".
    let mut l = Lobby::new(&["Host", "Ann", "Ben"], false, |_, o| o.profile = Some(Profile::Cp4));
    l.s[0].set_track("TPARK.SIT", "Farm Road 29").unwrap();
    l.flush();
    l.s[1].set_ready(true);
    l.s[2].set_ready(true);
    l.flush();
    l.s[0].start(None, || 0).unwrap();
    l.flush();
    assert!(l.s[1].race_link().is_some());
    l.take(1);
    l.s[0].leave();
    l.flush();
    assert!(l.s[1].state().is_host);
    assert!(l.s[1].race_link().unwrap().is_host());
    let heard: Vec<String> = l
        .take(1)
        .into_iter()
        .filter_map(|e| match e {
            LegacyEvent::BecameHost => Some("becameHost".to_string()),
            LegacyEvent::Race(RaceEvent::Gone { vehicle }) => Some(format!("gone {vehicle}")),
            _ => None,
        })
        .collect();
    assert!(heard.iter().any(|h| h.starts_with("gone")) && heard.last().map(String::as_str) == Some("becameHost"), "{}", heard.join(", "));
    assert!(l.s[1].race_link().is_some(), "still racing");
}

#[test]
fn cp4s_0x17_is_by_truck_index_index_0_is_the_truck_in_slot_1() {
    // JS: "CP4's 0x17 is by truck index: index 0 is the truck in slot 1 (reply_to_kmaster_online_rooms_6.md)".
    let mut s = CpHost::new(Profile::Cp4, None);
    s.start(Some(0x3001));
    s.ann_ev.clear();
    let mut list = [[0.0f32; 3]; 9];
    list[0] = [10.0, 1.0, 20.0];
    list[1] = [30.0, 1.0, 40.0];
    s.host_send(Packet::Positions { positions: list }, true);
    s.flush();
    let pos = race_events(&s.ann_ev).into_iter().find_map(|e| if let RaceEvent::Positions(p) = e { Some(p) } else { None }).unwrap();
    assert_eq!([pos[1], pos[2]], [[10.0, 1.0, 20.0], [30.0, 1.0, 40.0]], "vehicle 1 (slot 1) is index 0");
}

/// A transport that keeps a copy of every message it takes in.
struct Spy {
    inner: LoopT,
    heard: Arc<Mutex<Vec<Vec<u8>>>>,
}

impl Transport for Spy {
    fn self_id(&self) -> PeerId {
        self.inner.self_id()
    }
    fn peers(&self) -> Vec<PeerId> {
        self.inner.peers()
    }
    fn host(&self) -> Option<PeerId> {
        self.inner.host()
    }
    fn send(&mut self, to: Option<PeerId>, bytes: &[u8], reliable: bool) {
        self.inner.send(to, bytes, reliable);
    }
    fn poll(&mut self) -> Vec<TransportEvent> {
        let got = self.inner.poll();
        for e in &got {
            if let TransportEvent::Message { bytes, .. } = e {
                self.heard.lock().unwrap().push(bytes.clone());
            }
        }
        got
    }
    fn close(&mut self) {
        self.inner.close();
    }
}

#[test]
fn as_a_cp4_host_our_0x17_by_vehicle_number_goes_out_by_truck_index() {
    // JS: "as a CP4 host, our 0x17 by vehicle number goes out by truck index".
    let net = Network::new(false);
    let clock = Clock::new();
    let heard = Arc::new(Mutex::new(Vec::new()));
    let session = |name: &str, t: Box<dyn Transport>| {
        let mut o = options(name, &clock);
        o.profile = Some(Profile::Cp4);
        LegacySession::new(t, o)
    };
    let mut host = session("Host", Box::new(net.join("Host")));
    let mut ann = session("Ann", Box::new(Spy { inner: net.join("Ann"), heard: heard.clone() }));
    let flush = |host: &mut LegacySession, ann: &mut LegacySession| {
        for _ in 0..100 {
            let moved = net.deliver();
            host.update();
            ann.update();
            if !moved && net.idle() {
                break;
            }
        }
    };
    flush(&mut host, &mut ann);
    host.set_track("TPARK.SIT", "Farm Road 29").unwrap();
    flush(&mut host, &mut ann);
    ann.set_ready(true);
    flush(&mut host, &mut ann);
    host.start(None, || 0).unwrap();
    flush(&mut host, &mut ann);
    let mut by_vehicle = [[0.0; 3]; 9];
    by_vehicle[1] = [10.0, 1.0, 20.0];
    by_vehicle[2] = [30.0, 1.0, 40.0];
    host.race_link().unwrap().send_positions(by_vehicle);
    flush(&mut host, &mut ann);
    let sent = heard
        .lock()
        .unwrap()
        .iter()
        .find_map(|b| if let Ok(Packet::Positions { positions }) = decode_packet(b, Profile::Cp4).ok()?.packet { Some(positions) } else { None })
        .expect("a 0x17");
    assert_eq!([sent[0], sent[1], sent[2]], [[10.0, 1.0, 20.0], [30.0, 1.0, 40.0], [0.0, 0.0, 0.0]]);
    host.leave();
    ann.leave();
}

#[test]
fn a_cp4_room_the_hosts_cancel_ends_the_results_barrier_without_results() {
    // JS tests/cp4-054-hotfix4.test.mjs: "a CP4 room: the host's cancel (0x0e 9) ends the results barrier without
    // results (21.6)".
    let mut l = Lobby::new(&["Host", "Ann", "Ben"], false, |_, o| o.profile = Some(Profile::Cp4));
    l.s[0].set_track("TPARK.SIT", "Farm Road 29").unwrap();
    l.flush();
    l.s[1].set_ready(true);
    l.s[2].set_ready(true);
    l.flush();
    l.s[0].start(None, || 0).unwrap();
    l.flush();
    l.take(1);
    // Ann waits on Ben's results; the host cancels the game meanwhile.
    l.s[1].race_link().unwrap().exchange_results(MyResult { laps: 3, total: 190.0, best: 61.0, laps_led: 0 });
    l.flush();
    l.s[0].race_link().unwrap().finish(EXIT_CANCELLED);
    l.flush();
    l.clock.add(1000.0);
    l.flush();
    let got: Vec<bool> = l.take(1).iter().filter_map(|e| if let LegacyEvent::Results { cancelled, .. } = e { Some(*cancelled) } else { None }).collect();
    assert_eq!(got, [true]);
}

#[test]
fn a_cp4_room_the_hosts_end_race_during_the_race_leaves_no_results_and_sends_none() {
    // reply_to_kmaster_online_rooms_7.md 1c: the host's 0x0e 9 before our results wait: cancelled at once, no 0x18.
    let mut l = Lobby::new(&["Host", "Ann"], false, |_, o| o.profile = Some(Profile::Cp4));
    l.s[0].set_track("TPARK.SIT", "Farm Road 29").unwrap();
    l.flush();
    l.s[1].set_ready(true);
    l.flush();
    l.s[0].start(None, || 0).unwrap();
    l.flush();
    l.take(0);
    l.take(1);
    l.s[0].race_link().unwrap().finish(EXIT_CANCELLED);
    l.flush();
    let ended: Vec<u32> = l.take(1).iter().filter_map(|e| if let LegacyEvent::HostEnded { code } = e { Some(*code) } else { None }).collect();
    assert_eq!(ended, [EXIT_CANCELLED]);
    l.s[1].race_link().unwrap().exchange_results(MyResult { laps: 1, total: 60.0, best: 60.0, laps_led: 0 });
    l.flush();
    let got: Vec<bool> = l.take(1).iter().filter_map(|e| if let LegacyEvent::Results { cancelled, .. } = e { Some(*cancelled) } else { None }).collect();
    assert_eq!(got, [true]);
    let ann = l.s[1].self_id();
    assert_ne!(player(&l.s[0].state(), ann).barrier, BARRIER_RESULTS);
}
