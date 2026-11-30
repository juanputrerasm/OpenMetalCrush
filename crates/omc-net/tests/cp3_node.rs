//! Community Patch 3's direct connect: a host with two clients on this machine, joining, the relay, reliable
//! delivery under loss, leaving, and the host going quiet. Ports the socket cases of the OpenMTM2 Server project's
//! `tests/cp3udp.test.mjs` (its datagram case is `mtmnet::cp3udp`'s), and the direct connect half of
//! `tests/bridge.test.mjs` through [`ClassicNet`]. Localhost only.

use std::net::{Ipv4Addr, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crossbeam_channel::Receiver;
use omc_net::classic::{ClassicNet, ClassicOptions};
use omc_net::cp3_node::{Cp3Event, DirectConnect, DirectConnectOptions, Timing, TIMING};
use omc_net::transport::{Transport, TransportEvent};

const LOCAL: Ipv4Addr = Ipv4Addr::LOCALHOST;

fn fast() -> Timing {
    Timing { ping_every_ms: 100, roster_every_ms: 100, timeout_ms: 600, tick_ms: 10, ..TIMING }
}

fn node(timing: Timing) -> DirectConnect {
    DirectConnect::new(DirectConnectOptions { bind: LOCAL, timing })
}

/// A free UDP port on this machine.
fn free_port() -> u16 {
    UdpSocket::bind((LOCAL, 0)).unwrap().local_addr().unwrap().port()
}

fn until(mut f: impl FnMut() -> bool, ms: u64) {
    let t0 = Instant::now();
    while !f() {
        assert!(t0.elapsed() < Duration::from_millis(ms), "timed out");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn messages(rx: &Receiver<Cp3Event>, got: &mut Vec<(u32, u32, u8)>) {
    for e in rx.try_iter() {
        if let Cp3Event::Message { from, to, payload } = e {
            got.push((from, to, payload[1]));
        }
    }
}

#[test]
fn a_host_and_two_clients_join_ids_the_relay_reliable_and_not_to_one_and_to_all_leaving() {
    let port = free_port();
    let (host, ann, ben) = (node(fast()), node(fast()), node(fast()));
    let (rh, ra, rb) = (host.subscribe(), ann.subscribe(), ben.subscribe());
    assert_eq!(host.host("Host", port).unwrap().0, 1);
    assert_eq!(ann.join(LOCAL, port, "Ann").unwrap(), 2);
    assert_eq!(ben.join(LOCAL, port, "Ben").unwrap(), 3);
    let mut hostp = Vec::new();
    let mut hm = Vec::new();
    for e in rh.try_iter() {
        match e {
            Cp3Event::Player { id, name, joined, local: false } => hostp.push((id, name, joined)),
            Cp3Event::Message { from, to, payload } => hm.push((from, to, payload[1])),
            _ => {}
        }
    }
    assert_eq!(hostp, [(2, "Ann".to_string(), true), (3, "Ben".to_string(), true)]);
    assert_eq!(ann.host_id(), 1);

    // Ann to everyone: the host keeps it and passes it to Ben, with Ann as the sender.
    ann.send(0, &[0x80, 1], false).unwrap();
    // Ben to Ann only, through the host; the host does not keep it.
    ben.send(2, &[0x80, 2], false).unwrap();
    // Truck state goes unreliably; it still arrives on a quiet network.
    host.send(0, &[0x02, 3], false).unwrap();
    let (mut ga, mut gb) = (Vec::new(), Vec::new());
    until(
        || {
            messages(&rh, &mut hm);
            messages(&ra, &mut ga);
            messages(&rb, &mut gb);
            gb.len() >= 2 && ga.len() >= 2 && !hm.is_empty()
        },
        4000,
    );
    assert_eq!(hm.iter().map(|m| (m.0, m.2)).collect::<Vec<_>>(), [(2, 1)]);
    let mut b: Vec<(u32, u8)> = gb.iter().map(|m| (m.0, m.2)).collect();
    b.sort();
    assert_eq!(b, [(1, 3), (2, 1)]);
    ga.sort();
    assert_eq!(ga, [(1, 0, 3), (3, 2, 2)]);

    // Many reliable messages arrive once each, in order.
    for i in 0..30u8 {
        ann.send(0, &[0x80, 100 + i], false).unwrap();
    }
    until(
        || {
            messages(&rb, &mut gb);
            gb.iter().filter(|m| m.2 >= 100).count() == 30
        },
        4000,
    );
    assert_eq!(gb.iter().filter(|m| m.2 >= 100).map(|m| m.2).collect::<Vec<_>>(), (100..130).collect::<Vec<u8>>());

    // Too large is refused; truck states may be longer than reliable messages.
    assert!(ann.send(0, &[0x80; 1025], false).is_err());
    assert!(ann.send(0, &[0x02; 1100], false).is_ok());

    // Ben leaves: the host reports it.
    ben.leave();
    until(|| rh.try_iter().any(|e| matches!(e, Cp3Event::Player { id: 3, joined: false, .. })), 4000);
    ann.leave();
    host.leave();
}

#[test]
fn reliable_messages_survive_a_lossy_link_through_a_lossy_relay() {
    let port = free_port();
    let host = node(fast());
    let rh = host.subscribe();
    host.host("Host", port).unwrap();
    // A proxy in front of the host drops a third of the datagrams both ways.
    let proxy = UdpSocket::bind((LOCAL, 0)).unwrap();
    let proxy_port = proxy.local_addr().unwrap().port();
    let out = UdpSocket::bind((LOCAL, 0)).unwrap();
    for s in [&proxy, &out] {
        s.set_read_timeout(Some(Duration::from_millis(20))).unwrap();
    }
    let client = Arc::new(Mutex::new(None));
    let dropped = Arc::new(AtomicUsize::new(0));
    let stop = Arc::new(AtomicBool::new(false));
    let seed = Arc::new(Mutex::new(0x2545_f491_4f6c_dd1du64));
    let lossy = {
        let (dropped, seed) = (dropped.clone(), seed.clone());
        move || {
            let mut x = seed.lock().unwrap();
            *x ^= *x << 13;
            *x ^= *x >> 7;
            *x ^= *x << 17;
            let d = *x % 3 == 0;
            if d {
                dropped.fetch_add(1, Ordering::SeqCst);
            }
            d
        }
    };
    let threads = [
        {
            let (proxy, out, client, stop, lossy) = (proxy.try_clone().unwrap(), out.try_clone().unwrap(), client.clone(), stop.clone(), lossy.clone());
            std::thread::spawn(move || {
                let mut buf = [0u8; 2048];
                while !stop.load(Ordering::SeqCst) {
                    if let Ok((n, from)) = proxy.recv_from(&mut buf) {
                        *client.lock().unwrap() = Some(from);
                        if !lossy() {
                            let _ = out.send_to(&buf[..n], (LOCAL, port));
                        }
                    }
                }
            })
        },
        {
            let (proxy, out, client, stop, lossy) = (proxy.try_clone().unwrap(), out.try_clone().unwrap(), client.clone(), stop.clone(), lossy.clone());
            std::thread::spawn(move || {
                let mut buf = [0u8; 2048];
                while !stop.load(Ordering::SeqCst) {
                    if let Ok((n, _)) = out.recv_from(&mut buf) {
                        let to = *client.lock().unwrap();
                        if let Some(to) = to {
                            if !lossy() {
                                let _ = proxy.send_to(&buf[..n], to);
                            }
                        }
                    }
                }
            })
        },
    ];
    let ann = node(Timing { connect_for_ms: 5000, join_for_ms: 5000, timeout_ms: 5000, ..fast() });
    ann.join(LOCAL, proxy_port, "Ann").unwrap();
    for i in 0..40u8 {
        ann.send(0, &[0x80, i], false).unwrap();
    }
    let mut got = Vec::new();
    until(
        || {
            for e in rh.try_iter() {
                if let Cp3Event::Message { payload, .. } = e {
                    got.push(payload[1]);
                }
            }
            got.len() >= 40
        },
        15000,
    );
    assert_eq!(got[..40], (0..40).collect::<Vec<u8>>()[..], "every one, once, in order");
    assert!(dropped.load(Ordering::SeqCst) > 5, "the link did lose datagrams");
    ann.leave();
    host.leave();
    stop.store(true, Ordering::SeqCst);
    for t in threads {
        t.join().unwrap();
    }
}

#[test]
fn the_host_goes_quiet_the_lowest_id_in_its_roster_takes_over_the_other_follows() {
    let port = free_port();
    let (host, ann, ben) = (node(fast()), node(fast()), node(fast()));
    host.host("Host", port).unwrap();
    ann.join(LOCAL, port, "Ann").unwrap();
    ben.join(LOCAL, port, "Ben").unwrap();
    // Let the roster reach both clients, then the host vanishes without a word.
    std::thread::sleep(Duration::from_millis(300));
    let (ra, rb) = (ann.subscribe(), ben.subscribe());
    host.vanish();
    let (mut ha, mut hb) = (None, None);
    until(
        || {
            for e in ra.try_iter() {
                if let Cp3Event::Host { id, local } = e {
                    ha = Some((id, local));
                }
            }
            for e in rb.try_iter() {
                if let Cp3Event::Host { id, local } = e {
                    hb = Some((id, local));
                }
            }
            ha.is_some() && hb.is_some()
        },
        5000,
    );
    assert_eq!(ha, Some((2, true)));
    assert_eq!(hb, Some((2, false)));
    assert!(ann.is_host());
    // The new host relays.
    ben.send(0, &[0x80, 9], false).unwrap();
    let mut got = Vec::new();
    until(
        || {
            messages(&ra, &mut got);
            got.iter().any(|m| m.2 == 9)
        },
        4000,
    );
    ann.leave();
    ben.leave();
}

/// The direct connect through the helper's operations: `hostCp3`, `joinCp3`, transports, names.
#[test]
fn direct_connect_through_the_helper() {
    let port = free_port();
    let opts = || ClassicOptions { dplay: omc_net::dplay_provider::DirectPlayOptions { bind: LOCAL, ..Default::default() }, cp3_timing: fast() };
    let (h1, h2) = (ClassicNet::new(opts()), ClassicNet::new(opts()));
    let mut host = h1.host_cp3("Ann", Some(port)).wait().unwrap();
    assert_eq!((host.name(), host.kind(), host.self_id(), host.is_host()), ("Ann's game", "cp3", 1, true));
    assert!(h2.join_cp3("not an address", Some(port), "Ben").wait().err().unwrap().contains("IPv4"));
    let mut ben = h2.join_cp3("127.0.0.1", Some(port), "Ben").wait().unwrap();
    assert_eq!(ben.name(), format!("127.0.0.1:{port}"));
    assert_eq!((ben.self_id(), Transport::host(&ben), ben.peers()), (2, Some(1), vec![1]));
    ben.send(None, &[0x80, 7], false);
    let mut ev = Vec::new();
    until(
        || {
            ev.extend(host.poll());
            ev.iter().any(|e| matches!(e, TransportEvent::Message { from: 2, bytes } if bytes[1] == 7))
        },
        4000,
    );
    assert!(ev.iter().any(|e| matches!(e, TransportEvent::Peer { id: 2, name, joined: true } if name == "Ben")));
    ben.close();
    h2.left();
    until(
        || {
            ev.extend(host.poll());
            ev.iter().any(|e| matches!(e, TransportEvent::Peer { id: 2, joined: false, .. }))
        },
        4000,
    );
    host.close();
    h1.close();
}
