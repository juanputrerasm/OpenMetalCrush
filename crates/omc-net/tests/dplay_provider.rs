//! Three DirectPlay nodes on this machine: a host and two that join, as MTM2 machines do. Each has its own ports;
//! the host's enumeration port is moved off 47624. Ports the OpenMTM2 Server project's
//! `tests/dplay-provider.test.mjs`, and the DirectPlay half of `tests/bridge.test.mjs` through [`ClassicNet`].
//! Localhost only.

use std::net::Ipv4Addr;
use std::time::{Duration, Instant};

use crossbeam_channel::Receiver;
use omc_net::classic::{ClassicNet, ClassicOptions};
use omc_net::dplay_provider::{DirectPlay, DirectPlayOptions, DpEvent, HostOptions};
use omc_net::transport::{Transport, TransportEvent};

const LOCAL: Ipv4Addr = Ipv4Addr::LOCALHOST;

fn enum_port(salt: u16) -> u16 {
    47700 + (std::process::id() as u16 % 50) * 4 + salt
}

fn options(k: u16, enum_port: u16) -> DirectPlayOptions {
    let (t, u) = (41000 + k * 10, 42000 + k * 10);
    DirectPlayOptions { bind: LOCAL, enum_port, tcp_ports: t..=t + 9, udp_ports: u..=u + 9, ..DirectPlayOptions::default() }
}

fn until(mut f: impl FnMut() -> bool, ms: u64) {
    let t0 = Instant::now();
    while !f() {
        assert!(t0.elapsed() < Duration::from_millis(ms), "timed out");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn drain(rx: &Receiver<DpEvent>, into: &mut Vec<DpEvent>) {
    into.extend(rx.try_iter());
}

#[test]
fn host_find_join_talk_leave_and_the_host_leaving() {
    let ep = enum_port(0);
    let (host, a, b) = (DirectPlay::new(options(0, ep)), DirectPlay::new(options(1, ep)), DirectPlay::new(options(2, ep)));
    host.host(HostOptions { name: "Host's Truckin' Game".into(), player_name: Some("Host".into()), ..HostOptions::default() }).unwrap();
    let found = a.enumerate(Some(LOCAL), 300, "", false).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].name, "Host's Truckin' Game");
    assert_eq!(found[0].max_players, 8);
    assert_eq!(found[0].flags, 0x46);

    let (_, pa) = a.join(&found[0], "Alice", "").unwrap();
    assert_ne!(pa, 0);
    until(|| host.players().len() == 2, 3000);
    let found2 = b.enumerate(Some(LOCAL), 300, "", false).unwrap();
    b.join(&found2[0], "Bob", "").unwrap();
    until(|| host.players().len() == 3 && a.players().len() == 3 && b.players().len() == 3, 3000);
    let mut names: Vec<String> = a.players().into_iter().map(|p| p.name).collect();
    names.sort();
    assert_eq!(names, ["Alice", "Bob", "Host"]);

    // Game messages: guaranteed (TCP) and not (UDP), to all and to one.
    let (rh, ra, rb) = (host.subscribe(), a.subscribe(), b.subscribe());
    let msgs = |rx: &Receiver<DpEvent>, got: &mut Vec<(u32, u8)>| {
        for e in rx.try_iter() {
            if let DpEvent::Message { from, payload, .. } = e {
                got.push((from, payload[0]));
            }
        }
    };
    let (mut gh, mut ga, mut gb) = (Vec::new(), Vec::new(), Vec::new());
    assert_eq!(b.send(0, &[0x02], false), 2);
    a.send(host.self_ids().1, &[0x14], true);
    until(
        || {
            msgs(&rh, &mut gh);
            msgs(&ra, &mut ga);
            gh.len() == 2 && ga.len() == 1
        },
        3000,
    );
    assert_eq!(ga, [(b.self_ids().1, 0x02)]);
    assert!(gh.contains(&(a.self_ids().1, 0x14)));
    msgs(&rb, &mut gb);
    assert!(gb.is_empty(), "nobody hears themselves");

    // Bob leaves: the others see his player go.
    let mut hev = Vec::new();
    b.leave();
    until(
        || {
            drain(&rh, &mut hev);
            hev.iter().any(|e| matches!(e, DpEvent::Player { name, joined: false, .. } if name == "Bob")) && a.players().len() == 2
        },
        3000,
    );

    // The host leaves: Alice is the only machine left and takes over.
    let mut aev = Vec::new();
    host.leave();
    until(
        || {
            drain(&ra, &mut aev);
            aev.iter().any(|e| matches!(e, DpEvent::Host { local: true, .. }))
        },
        3000,
    );
    assert!(a.is_host());
    assert_eq!(a.players().into_iter().map(|p| p.name).collect::<Vec<_>>(), ["Alice"]);
    for n in [&host, &a, &b] {
        n.stop();
    }
}

#[test]
fn a_full_session_refuses_another_machine() {
    let ep = enum_port(1);
    let (host, a) = (DirectPlay::new(options(3, ep)), DirectPlay::new(options(4, ep)));
    host.host(HostOptions { name: "Tiny".into(), player_name: Some("Host".into()), max_players: 1, ..HostOptions::default() }).unwrap();
    let found = a.enumerate(Some(LOCAL), 300, "", true).unwrap();
    assert_eq!(found.len(), 1);
    let err = a.join(&found[0], "Late", "").unwrap_err();
    assert!(err.contains("full"), "{err}");
    // An available-only search does not list it.
    assert!(a.enumerate(Some(LOCAL), 300, "", false).unwrap().is_empty());
    host.stop();
    a.stop();
}

#[test]
fn a_password_is_asked_for() {
    let ep = enum_port(2);
    let (host, a) = (DirectPlay::new(options(5, ep)), DirectPlay::new(options(6, ep)));
    host.host(HostOptions { name: "Locked".into(), player_name: Some("Host".into()), password: "pw".into(), ..HostOptions::default() }).unwrap();
    assert!(a.enumerate(Some(LOCAL), 300, "", false).unwrap().is_empty(), "no password, no listing");
    let found = a.enumerate(Some(LOCAL), 300, "pw", false).unwrap();
    assert_eq!(found.len(), 1);
    let err = a.join(&found[0], "Wrong", "nope").unwrap_err();
    assert!(err.contains("Join refused"), "{err}");
    host.stop();
    a.stop();
}

/// `bridge.test.mjs`: host through one helper, join through another, exchange MTM2 packets as transports.
#[test]
fn host_through_one_helper_join_through_another_exchange_mtm2_packets() {
    let ep = enum_port(3);
    let h1 = ClassicNet::new(ClassicOptions { dplay: options(7, ep), ..ClassicOptions::default() });
    let h2 = ClassicNet::new(ClassicOptions { dplay: options(8, ep), ..ClassicOptions::default() });
    let mut ann = h1.host("Ann's Truckin' Game", "Ann", 8, true).wait().unwrap();
    assert!(ann.is_host());
    assert_eq!(Transport::host(&ann), Some(ann.self_id()));
    let sessions = h2.enumerate(Some(LOCAL), 300, false).wait().unwrap();
    assert_eq!(sessions[0].name, "Ann's Truckin' Game");
    let mut ben = h2.join(&sessions[0].instance, "Ben", "").wait().unwrap();
    assert_eq!(ben.name(), "Ann's Truckin' Game");
    assert_eq!(ben.peers(), [ann.self_id()]);
    assert_eq!(Transport::host(&ben), Some(ann.self_id()), "the host's game player, not its machine");

    let mut ann_ev = Vec::new();
    until(
        || {
            ann_ev.extend(ann.poll());
            ann_ev.iter().any(|e| matches!(e, TransportEvent::Peer { name, joined: true, .. } if name == "Ben"))
        },
        3000,
    );
    // Ben's truck state to everyone, not guaranteed.
    let mut packet = vec![0u8; 61];
    packet[0] = 0x02;
    ben.send(None, &packet, false);
    until(
        || {
            ann_ev.extend(ann.poll());
            ann_ev.iter().any(|e| matches!(e, TransportEvent::Message { from, bytes } if *from == ben.self_id() && bytes == &packet))
        },
        3000,
    );
    // Ann's reliable reply to Ben alone.
    ann.send(Some(ben.self_id()), &[0x13, 0, 0, 0], true);
    let mut ben_ev = Vec::new();
    until(
        || {
            ben_ev.extend(ben.poll());
            ben_ev.iter().any(|e| matches!(e, TransportEvent::Message { bytes, .. } if bytes[0] == 0x13))
        },
        3000,
    );
    // Ann leaves: Ben takes over the session.
    ann.close();
    until(
        || {
            ben_ev.extend(ben.poll());
            ben.is_host()
        },
        3000,
    );
    assert!(ben_ev.iter().any(|e| matches!(e, TransportEvent::Host(id) if *id == ben.self_id())));
    ben.close();
    h1.close();
    h2.close();
    assert!(h2.join("nothing", "x", "").wait().is_err());
}
