//! The OpenMTM2 Server project's codec tests, ported: `tests/dplay-codec.test.mjs` (the DirectPlay 4 messages
//! against [MC-DPL4CS], section numbers its) and the datagram case of `tests/cp3udp.test.mjs`. The rest of
//! `cp3udp.test.mjs` runs nodes over sockets; that belongs to the transport (omc-net), not to the codec.

use mtmnet::cp3udp::{self, Datagram, RosterEntry};
use mtmnet::dplay::{self, cmd, encode, enum_flags, player, session, version, Endpoint, PlayerInfo, SessionDesc, SystemBody};
use std::net::Ipv4Addr;

const MTM2: &str = "{6CD1C6E0-96FB-11D1-A268-00A024F2C995}";

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}
fn at(ip: &str, port: u16) -> Endpoint {
    Endpoint { port, ip: ip.parse().unwrap() }
}
fn port(port: u16) -> Endpoint {
    Endpoint { port, ip: Ipv4Addr::UNSPECIFIED }
}

// ---- dplay-codec.test.mjs ----

#[test]
fn guids_mtm2_application_guid_in_wire_order() {
    let g = dplay::guid_bytes(MTM2).unwrap();
    assert_eq!(g, [0xe0, 0xc6, 0xd1, 0x6c, 0xfb, 0x96, 0xd1, 0x11, 0xa2, 0x68, 0x00, 0xa0, 0x24, 0xf2, 0xc9, 0x95]);
    assert_eq!(dplay::guid_text(&g), MTM2);
}

#[test]
fn enum_sessions_with_a_password_is_70_bytes_password_at_32() {
    let body = encode::enum_sessions(&dplay::guid_bytes("{A052A50B-FFE0-CF11-9C4E-00A0C905425E}").unwrap(), enum_flags::ALL, "Password", version::DX9);
    let msg = dplay::frame(&body, 2300);
    assert_eq!(msg.len(), 70);
    let p = dplay::read_prefix(&msg).unwrap();
    assert_eq!(p.token, 0xfab);
    assert_eq!(p.size, 70);
    assert_eq!((p.sockaddr.family, p.sockaddr.port, p.sockaddr.ip), (2, 2300, Ipv4Addr::UNSPECIFIED));
    assert_eq!(msg[4..8], [2, 0, 0x08, 0xfc], "family little-endian, port in network order");
    let d = dplay::decode_system(&body).unwrap();
    assert_eq!(d.cmd, cmd::ENUMSESSIONS);
    assert_eq!(d.version, 14);
    let SystemBody::EnumSessions { flags, password, .. } = d.body else { panic!("{d:?}") };
    assert_eq!(flags, enum_flags::ALL);
    assert_eq!(password, "Password");
    assert_eq!(u32_at(&body, 24), 32);
}

#[test]
fn enum_sessions_reply_named_lothair_is_128_bytes() {
    let desc = SessionDesc {
        flags: 0x404,
        instance: dplay::guid_bytes("{21FAA08E-42FC-B546-AFD3-5E1584FBBB60}").unwrap(),
        application: dplay::guid_bytes(MTM2).unwrap(),
        max_players: 1000,
        current_players: 1,
        reserved1: 0x1e52a0a1,
        user: [0, 2, 3, 4],
        ..SessionDesc::default()
    };
    let body = encode::enum_sessions_reply(&desc, "LOTHAIR", version::DX9);
    assert_eq!(dplay::frame(&body, 2300).len(), 128);
    let SystemBody::EnumSessionsReply { desc: d, name } = dplay::decode_system(&body).unwrap().body else { panic!() };
    assert_eq!(name, "LOTHAIR");
    assert_eq!(d.size, 80);
    assert_eq!(d.max_players, 1000);
    assert_eq!(d.reserved1, 0x1e52a0a1);
    assert_eq!(d.user, [0, 2, 3, 4]);
    assert_eq!(dplay::guid_text(&d.application), MTM2);
}

#[test]
fn request_player_reply_is_68_bytes_result_last() {
    let body = encode::request_player_reply(0x12345678, 0x8877014a, version::DX9);
    assert_eq!(dplay::frame(&body, 2300).len(), 68);
    let SystemBody::RequestPlayerReply { id, result } = dplay::decode_system(&body).unwrap().body else { panic!() };
    assert_eq!((id, result), (0x12345678, 0x8877014a));
}

#[test]
fn packed_player_with_names_and_two_addresses() {
    let p = PlayerInfo {
        id: 7,
        flags: player::SYSTEM | player::INGROUP,
        short_name: "Juan".into(),
        long_name: "Juan P".into(),
        tcp: at("10.0.0.5", 2301),
        udp: at("10.0.0.5", 2351),
        system_player_id: Some(7),
        version: Some(14),
        ..PlayerInfo::default()
    };
    let body = encode::add_forward_request(0, 7, &p, "", 99, 14);
    let SystemBody::NewPlayer { player_id, player: d, tick, .. } = dplay::decode_system(&body).unwrap().body else { panic!() };
    assert_eq!(player_id, 7);
    assert_eq!(d.short_name, "Juan");
    assert_eq!(d.long_name, "Juan P");
    let tcp = d.tcp.unwrap();
    assert_eq!((tcp.family, tcp.port, tcp.ip.to_string().as_str()), (2, 2301, "10.0.0.5"));
    assert_eq!(d.udp.unwrap().port, 2351);
    assert_eq!(tick, Some(99));
    assert_eq!(u32_at(&body, 20), 28, "CreateOffset is 28");
}

#[test]
fn super_enum_players_reply_carries_the_session_and_every_player() {
    let desc = SessionDesc { flags: 0x46, instance: [1; 16], application: dplay::guid_bytes(MTM2).unwrap(), max_players: 8, reserved1: 0xdeadbeef,
        ..SessionDesc::default() };
    let players = [
        PlayerInfo { id: 1, flags: player::SYSTEM | player::NAMESERVER | player::INGROUP, tcp: port(2300), udp: port(2350), version: Some(14),
            ..PlayerInfo::default() },
        PlayerInfo { id: 2, short_name: "Host".into(), long_name: "Host".into(), tcp: port(2300), udp: port(2350), system_player_id: Some(1),
            ..PlayerInfo::default() },
        PlayerInfo { id: 3, flags: player::SYSTEM | player::INGROUP, tcp: at("10.0.0.9", 2301), udp: at("10.0.0.9", 2351), version: Some(11),
            ..PlayerInfo::default() },
    ];
    let body = encode::super_enum_players_reply(&desc, "Juan's Truckin' Game", "", &players, 14);
    assert_eq!(u32_at(&body, 24), 36, "DescriptionOffset");
    let SystemBody::SuperEnumPlayersReply { desc: d, name, players: got, .. } = dplay::decode_system(&body).unwrap().body else { panic!() };
    assert_eq!(name, "Juan's Truckin' Game");
    assert_eq!(d.reserved1, 0xdeadbeef);
    assert_eq!(got.len(), 3);
    assert_eq!(got[0].version, Some(14));
    assert_eq!(got[1].system_player_id, 1);
    assert_eq!(got[1].long_name, "Host");
    let tcp = got[2].tcp.unwrap();
    assert_eq!((tcp.family, tcp.port, tcp.ip.to_string().as_str()), (2, 2301, "10.0.0.9"));
    assert_eq!(got[2].version, Some(11));
}

#[test]
fn player_messages_have_no_play_and_one_that_would_is_wrapped() {
    let plain = dplay::player_message(5, 6, &[2, 0, 0, 0], 14);
    assert!(!dplay::is_system(&plain));
    let m = dplay::decode_player_message(&plain).unwrap();
    assert_eq!((m.from, m.to, m.payload), (5, 6, &[2u8, 0, 0, 0][..]));
    // An idFrom of 'play' would read as a signature.
    let odd = dplay::player_message(dplay::SIGNATURE, 6, &[1], 14);
    let d = dplay::decode_system(&odd).unwrap();
    assert_eq!(d.cmd, cmd::PLAYERWRAPPER);
    let SystemBody::PlayerWrapper { message } = d.body else { panic!() };
    assert_eq!(dplay::decode_player_message(&message).unwrap().from, dplay::SIGNATURE);
}

#[test]
fn udp_system_message_keeps_its_prefix_bare_player_message_has_none() {
    let sys = dplay::frame(&encode::ping(1, 2, 14), 2300);
    assert_eq!(dplay::decode_system(dplay::split_datagram(&sys).1).unwrap().cmd, cmd::PING);
    let bare = dplay::player_message(1, 2, &[0; 61], 14);
    let (p, body) = dplay::split_datagram(&bare);
    assert!(p.is_none());
    assert_eq!(body.len(), 69);
}

#[test]
fn tcp_stream_split_anywhere_gives_whole_messages() {
    let a = dplay::frame(&encode::ping(1, 2, 14), 2300);
    let b = dplay::frame(&dplay::player_message(3, 4, &[9, 9], 14), 2300);
    let all: Vec<u8> = a.iter().chain(&b).copied().collect();
    let mut got = Vec::new();
    let mut read = dplay::StreamReader::default();
    for chunk in all.chunks(7) {
        read.push(chunk, |_, body| got.push(body.len())).unwrap();
    }
    assert_eq!(got, [a.len() - 20, b.len() - 20]);
    assert!(dplay::StreamReader::default().push(&[0xff; 24], |_, _| {}).is_err());
}

#[test]
fn player_ids_are_an_index_and_a_counter_xored_with_reserved1() {
    let mut ids = dplay::IdAllocator::new(0x5a5a1234, 0);
    let a = ids.next();
    let b = ids.next();
    assert_eq!(a ^ 0x5a5a1234, 0x00010000);
    assert_eq!(b ^ 0x5a5a1234, 0x00020001);
    ids.release(a);
    assert_eq!((ids.next() ^ 0x5a5a1234) & 0xffff, 0, "a freed index is used again");
}

#[test]
fn session_flags_mtm2_uses() {
    assert_eq!(session::KEEPALIVE | session::MIGRATEHOST | 0x2, 0x46);
}

// ---- cp3udp.test.mjs: "datagrams: the 20-byte header, names, the roster" ----

#[test]
fn cp3_datagrams_header_names_roster() {
    let bytes = cp3udp::encode(&Datagram { kind: cp3udp::kind::RELIABLE, a: 7, b: 2, c: 0, payload: &[0x80, 1, 2] }).unwrap();
    assert_eq!(bytes.len(), 23);
    assert_eq!(u32_at(&bytes, 0), cp3udp::MAGIC);
    assert_eq!(bytes[0..4], *b"MTU3");
    assert_eq!(bytes[4], 2);
    assert_eq!(u16::from_le_bytes([bytes[6], bytes[7]]), 3);
    let d = cp3udp::decode(&bytes).unwrap();
    assert_eq!((d.kind, d.a, d.b, d.c, d.payload), (2, 7, 2, 0, &[0x80u8, 1, 2][..]));
    assert_eq!(cp3udp::decode(&bytes[..19]), None);
    assert_eq!(cp3udp::read_name(&cp3udp::name_bytes("Juan")), "Juan");
    assert_eq!(cp3udp::name_bytes(&"x".repeat(40)).len(), 32);
    let peers = [
        RosterEntry { id: 2, ip: Ipv4Addr::new(192, 168, 1, 20), port: 51000 },
        RosterEntry { id: 3, ip: Ipv4Addr::new(10, 0, 0, 5), port: 2350 },
    ];
    let roster = cp3udp::encode_roster(&peers);
    assert_eq!(roster.len(), 24);
    assert_eq!(roster[8..12], [192, 168, 1, 20], "address in network order");
    assert_eq!(roster[12..14], [0xc7, 0x38], "port in network order");
    assert_eq!(cp3udp::decode_roster(&roster).unwrap(), peers);
}
