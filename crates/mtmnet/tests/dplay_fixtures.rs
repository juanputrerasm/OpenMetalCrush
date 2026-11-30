//! `dplay` against the byte fixtures `tools/lan-codec-fixtures.mjs` exports from the OpenMTM2 Server project's
//! `dplay/codec.js`: every encoded message, every decoded value, every rejected input, exactly.

use mtmnet::dplay::{self, encode, DecodeError, Endpoint, PackedPlayer, PlayerInfo, Prefix, SessionDesc, SockAddr, SuperPackedPlayer,
    SystemBody, SystemMessage};
use serde_json::{json, Value};
use std::net::Ipv4Addr;

fn cases() -> Value {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/dplay/cases.json");
    let text = std::fs::read_to_string(path).expect("fixtures/dplay/cases.json (node tools/lan-codec-fixtures.mjs)");
    serde_json::from_str(&text).expect("fixture JSON")
}

fn unhex(v: &Value) -> Vec<u8> {
    let s = v.as_str().expect("hex string");
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).expect("hex")).collect()
}
fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}
fn n32(v: &Value) -> u32 {
    v.as_u64().expect("number") as u32
}
fn opt32(v: &Value, key: &str, default: u32) -> u32 {
    v.get(key).map_or(default, n32)
}
fn text(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").to_owned()
}
fn list(v: &Value) -> &Vec<Value> {
    v.as_array().expect("array")
}
fn guid(v: &Value) -> dplay::Guid {
    unhex(v).try_into().expect("16 bytes")
}

// ---- Building the encoders' inputs from the fixture's fields ----

fn endpoint(v: Option<&Value>) -> Endpoint {
    let Some(v) = v else { return Endpoint::default() };
    Endpoint {
        port: opt32(v, "port", 0) as u16,
        ip: v.get("ip").and_then(Value::as_str).map_or(Ipv4Addr::UNSPECIFIED, |s| s.parse().expect("ip")),
    }
}
fn player_info(v: &Value) -> PlayerInfo {
    PlayerInfo {
        id: n32(&v["id"]),
        flags: opt32(v, "flags", 0),
        short_name: text(v, "shortName"),
        long_name: text(v, "longName"),
        tcp: endpoint(v.get("tcp")),
        udp: endpoint(v.get("udp")),
        data: v.get("data").map(unhex).unwrap_or_default(),
        system_player_id: v.get("systemPlayerId").map(n32),
        version: v.get("version").map(n32),
    }
}
fn session_desc(v: &Value) -> SessionDesc {
    let mut user = [0u32; 4];
    if let Some(u) = v.get("user") {
        for (slot, x) in user.iter_mut().zip(list(u)) {
            *slot = n32(x);
        }
    }
    SessionDesc {
        size: 0,
        flags: opt32(v, "flags", 0),
        instance: v.get("instance").map_or(dplay::GUID_NULL, guid),
        application: v.get("application").map_or(dplay::GUID_NULL, guid),
        max_players: opt32(v, "maxPlayers", 0),
        current_players: opt32(v, "currentPlayers", 0),
        reserved1: opt32(v, "reserved1", 0),
        reserved2: opt32(v, "reserved2", 0),
        user,
    }
}

fn run_encode(name: &str, f: &Value, version: u16) -> Vec<u8> {
    match name {
        "enumSessions" => encode::enum_sessions(&guid(&f["application"]), opt32(f, "flags", dplay::enum_flags::AVAILABLE), &text(f, "password"), version),
        "enumSessionsReply" => encode::enum_sessions_reply(&session_desc(&f["desc"]), &text(f, "name"), version),
        "requestPlayerId" => encode::request_player_id(n32(&f["flags"]), version),
        "requestPlayerReply" => encode::request_player_reply(n32(&f["id"]), opt32(f, "result", dplay::dperr::OK), version),
        "addForwardRequest" => encode::add_forward_request(opt32(f, "toId", 0), n32(&f["playerId"]), &player_info(&f["player"]), &text(f, "password"),
            opt32(f, "tick", 0), version),
        "addForward" => encode::add_forward(opt32(f, "toId", 0), n32(&f["playerId"]), &player_info(&f["player"]), version),
        "addForwardAck" => encode::add_forward_ack(n32(&f["id"]), version),
        "addForwardReply" => encode::add_forward_reply(n32(&f["error"]), version),
        "superEnumPlayersReply" => {
            let players: Vec<PlayerInfo> = list(&f["players"]).iter().map(player_info).collect();
            encode::super_enum_players_reply(&session_desc(&f["desc"]), &text(f, "name"), &text(f, "password"), &players, version)
        }
        "createPlayer" => encode::create_player(n32(&f["playerId"]), &player_info(&f["player"]), version),
        "createPlayerVerify" => encode::create_player_verify(n32(&f["playerId"]), &player_info(&f["player"]), version),
        "deletePlayer" => encode::delete_player(n32(&f["playerId"]), version),
        "ping" => encode::ping(n32(&f["fromId"]), n32(&f["tick"]), version),
        "pingReply" => encode::ping_reply(n32(&f["fromId"]), n32(&f["tick"]), version),
        "youAreDead" => encode::you_are_dead(version),
        "iAmNameServer" => encode::i_am_name_server(opt32(f, "toId", 0), n32(&f["hostId"]), opt32(f, "flags", encode::NAMESERVER_FLAGS),
            n32(&f["tcpPort"]) as u16, n32(&f["udpPort"]) as u16, version),
        "playerWrapper" => encode::player_wrapper(&unhex(&f["message"]), version),
        other => panic!("no encoder {other}"),
    }
}

// ---- Decoded values in the shape codec.js gives them ----

fn sockaddr_js(a: &SockAddr) -> Value {
    json!({ "family": a.family, "port": a.port, "ip": a.ip.to_string() })
}
fn desc_js(d: &SessionDesc) -> Value {
    json!({
        "size": d.size, "flags": d.flags, "instance": hex(&d.instance), "application": hex(&d.application),
        "maxPlayers": d.max_players, "currentPlayers": d.current_players, "reserved1": d.reserved1, "reserved2": d.reserved2,
        "user": d.user,
    })
}
fn addrs_into(out: &mut Value, tcp: &Option<SockAddr>, udp: &Option<SockAddr>) {
    if let Some(a) = tcp {
        out["tcp"] = sockaddr_js(a);
    }
    if let Some(a) = udp {
        out["udp"] = sockaddr_js(a);
    }
}
fn packed_js(p: &PackedPlayer) -> Value {
    let mut out = json!({
        "size": p.size, "flags": p.flags, "id": p.id, "shortName": p.short_name, "longName": p.long_name, "data": hex(&p.data),
        "systemPlayerId": p.system_player_id, "version": p.version, "parentId": p.parent_id, "members": p.members, "end": p.end,
    });
    addrs_into(&mut out, &p.tcp, &p.udp);
    out
}
fn super_js(p: &SuperPackedPlayer) -> Value {
    let mut out = json!({
        "flags": p.flags, "id": p.id, "version": p.version, "systemPlayerId": p.system_player_id, "shortName": p.short_name,
        "longName": p.long_name, "data": hex(&p.data), "members": p.members, "end": p.end,
    });
    addrs_into(&mut out, &p.tcp, &p.udp);
    if let Some(id) = p.parent_id {
        out["parentId"] = json!(id);
    }
    out
}
fn system_js(m: &SystemMessage) -> Value {
    let mut out = json!({ "cmd": m.cmd, "version": m.version });
    let fields = match &m.body {
        SystemBody::EnumSessions { application, flags, password } => json!({ "application": hex(application), "flags": flags, "password": password }),
        SystemBody::EnumSessionsReply { desc, name } | SystemBody::SessionDescChanged { desc, name } => json!({ "desc": desc_js(desc), "name": name }),
        SystemBody::RequestId { flags } => json!({ "flags": flags }),
        SystemBody::RequestPlayerReply { id, result } => json!({ "id": id, "result": result }),
        SystemBody::NewPlayer { to_id, player_id, group_id, player, password, tick } => {
            let mut v = json!({ "toId": to_id, "playerId": player_id, "groupId": group_id, "player": packed_js(player) });
            if let Some(pw) = password {
                v["password"] = json!(pw);
            }
            if let Some(t) = tick {
                v["tick"] = json!(t);
            }
            v
        }
        SystemBody::AddForwardAck { id } => json!({ "id": id }),
        SystemBody::AddForwardReply { error } => json!({ "error": error }),
        SystemBody::SuperEnumPlayersReply { desc, name, password, players, groups } => json!({
            "desc": desc_js(desc), "name": name, "password": password,
            "players": players.iter().map(super_js).collect::<Vec<_>>(), "groups": groups.iter().map(super_js).collect::<Vec<_>>(),
        }),
        SystemBody::DeletePlayer { player_id } => json!({ "playerId": player_id }),
        SystemBody::Ping { from_id, tick } => json!({ "fromId": from_id, "tick": tick }),
        SystemBody::IAmNameServer { to_id, host_id, flags, tcp, udp } => {
            let mut v = json!({ "toId": to_id, "hostId": host_id, "flags": flags });
            addrs_into(&mut v, tcp, udp);
            v
        }
        SystemBody::PlayerWrapper { message } => json!({ "message": hex(message) }),
        SystemBody::Other => json!({}),
    };
    for (k, v) in fields.as_object().expect("object") {
        out[k] = v.clone();
    }
    out
}
fn prefix_js(p: &Option<Prefix>) -> Value {
    match p {
        Some(p) => json!({ "size": p.size, "token": p.token, "sockaddr": sockaddr_js(&p.sockaddr) }),
        None => Value::Null,
    }
}

// ---- The cases ----

#[test]
fn constants() {
    let c = &cases()["constants"];
    assert_eq!(n32(&c["SIGNATURE"]), dplay::SIGNATURE);
    assert_eq!(c["TOKEN"], json!({ "REMOTE": dplay::token::REMOTE, "FORWARD": dplay::token::FORWARD, "SERVER": dplay::token::SERVER }));
    assert_eq!(c["PREFIX"], json!(dplay::PREFIX));
    assert_eq!(c["HEADER"], json!(dplay::HEADER));
    assert_eq!(c["ENUM_PORT"], json!(dplay::ENUM_PORT));
    assert_eq!(c["PORT_RANGE"], json!({ "tcp": [2300, 2350], "udp": [2350, 2400] }));
    assert_eq!((*dplay::TCP_PORTS.start(), *dplay::TCP_PORTS.end(), *dplay::UDP_PORTS.start(), *dplay::UDP_PORTS.end()), (2300, 2350, 2350, 2400));
    use dplay::{cmd, dperr, enum_flags, player, session, version};
    assert_eq!(c["VERSION"], json!({ "DX6": version::DX6, "DX61": version::DX61, "DX61A": version::DX61A, "DX71": version::DX71, "DX8": version::DX8,
        "DX9": version::DX9 }));
    assert_eq!(c["PLAYER"], json!({ "SYSTEM": player::SYSTEM, "NAMESERVER": player::NAMESERVER, "INGROUP": player::INGROUP, "LOCAL": player::LOCAL }));
    assert_eq!(c["ENUM"], json!({ "AVAILABLE": enum_flags::AVAILABLE, "ALL": enum_flags::ALL, "PASSWORDREQUIRED": enum_flags::PASSWORDREQUIRED }));
    assert_eq!(c["DPERR"], json!({ "OK": dperr::OK, "NONEWPLAYERS": dperr::NONEWPLAYERS }));
    assert_eq!(c["SESSION"], json!({
        "NEWPLAYERSDISABLED": session::NEWPLAYERSDISABLED, "MIGRATEHOST": session::MIGRATEHOST, "NOMESSAGEID": session::NOMESSAGEID,
        "JOINDISABLED": session::JOINDISABLED, "KEEPALIVE": session::KEEPALIVE, "NODATAMESSAGES": session::NODATAMESSAGES,
        "SECURESERVER": session::SECURESERVER, "PRIVATE": session::PRIVATE, "PASSWORDREQUIRED": session::PASSWORDREQUIRED,
        "MULTICASTSERVER": session::MULTICASTSERVER, "CLIENTSERVER": session::CLIENTSERVER, "DIRECTPLAYPROTOCOL": session::DIRECTPLAYPROTOCOL,
    }));
    let cmds = [
        ("ENUMSESSIONSREPLY", cmd::ENUMSESSIONSREPLY), ("ENUMSESSIONS", cmd::ENUMSESSIONS), ("ENUMPLAYERSREPLY", cmd::ENUMPLAYERSREPLY),
        ("ENUMPLAYER", cmd::ENUMPLAYER), ("REQUESTPLAYERID", cmd::REQUESTPLAYERID), ("REQUESTGROUPID", cmd::REQUESTGROUPID),
        ("REQUESTPLAYERREPLY", cmd::REQUESTPLAYERREPLY), ("CREATEPLAYER", cmd::CREATEPLAYER), ("CREATEGROUP", cmd::CREATEGROUP),
        ("PLAYERMESSAGE", cmd::PLAYERMESSAGE), ("DELETEPLAYER", cmd::DELETEPLAYER), ("DELETEGROUP", cmd::DELETEGROUP),
        ("ADDPLAYERTOGROUP", cmd::ADDPLAYERTOGROUP), ("DELETEPLAYERFROMGROUP", cmd::DELETEPLAYERFROMGROUP),
        ("PLAYERDATACHANGED", cmd::PLAYERDATACHANGED), ("PLAYERNAMECHANGED", cmd::PLAYERNAMECHANGED), ("GROUPDATACHANGED", cmd::GROUPDATACHANGED),
        ("GROUPNAMECHANGED", cmd::GROUPNAMECHANGED), ("ADDFORWARDREQUEST", cmd::ADDFORWARDREQUEST), ("PACKET", cmd::PACKET), ("PING", cmd::PING),
        ("PINGREPLY", cmd::PINGREPLY), ("YOUAREDEAD", cmd::YOUAREDEAD), ("PLAYERWRAPPER", cmd::PLAYERWRAPPER),
        ("SESSIONDESCCHANGED", cmd::SESSIONDESCCHANGED), ("CHALLENGE", cmd::CHALLENGE), ("ACCESSGRANTED", cmd::ACCESSGRANTED),
        ("LOGONDENIED", cmd::LOGONDENIED), ("AUTHERROR", cmd::AUTHERROR), ("NEGOTIATE", cmd::NEGOTIATE), ("CHALLENGERESPONSE", cmd::CHALLENGERESPONSE),
        ("SIGNED", cmd::SIGNED), ("ADDFORWARDREPLY", cmd::ADDFORWARDREPLY), ("ASK4MULTICAST", cmd::ASK4MULTICAST),
        ("ASK4MULTICASTGUARANTEED", cmd::ASK4MULTICASTGUARANTEED), ("ADDSHORTCUTTOGROUP", cmd::ADDSHORTCUTTOGROUP),
        ("DELETEGROUPFROMGROUP", cmd::DELETEGROUPFROMGROUP), ("SUPERENUMPLAYERSREPLY", cmd::SUPERENUMPLAYERSREPLY), ("KEYEXCHANGE", cmd::KEYEXCHANGE),
        ("KEYEXCHANGEREPLY", cmd::KEYEXCHANGEREPLY), ("CHAT", cmd::CHAT), ("ADDFORWARD", cmd::ADDFORWARD), ("ADDFORWARDACK", cmd::ADDFORWARDACK),
        ("PACKET2_DATA", cmd::PACKET2_DATA), ("PACKET2_ACK", cmd::PACKET2_ACK), ("IAMNAMESERVER", cmd::IAMNAMESERVER), ("VOICE", cmd::VOICE),
        ("MULTICASTDELIVERY", cmd::MULTICASTDELIVERY), ("CREATEPLAYERVERIFY", cmd::CREATEPLAYERVERIFY),
    ];
    let js = c["CMD"].as_object().expect("CMD");
    assert_eq!(js.len(), cmds.len());
    for (name, value) in cmds {
        assert_eq!(js[name], json!(value), "{name}");
    }
}

#[test]
fn guids_ips_and_strings() {
    let all = cases();
    for c in list(&all["guid"]) {
        let t = c["text"].as_str().expect("text");
        match dplay::guid_bytes(t) {
            Ok(b) => {
                assert_eq!(hex(&b), c["bytes"].as_str().expect("bytes"), "{t}");
                assert_eq!(dplay::guid_text(&b), c["back"].as_str().expect("back"), "{t}");
            }
            Err(_) => assert_eq!(c["error"], json!(true), "{t}"),
        }
    }
    for c in list(&all["ip"]) {
        let ip: Ipv4Addr = c["ip"].as_str().expect("ip").parse().expect("ip");
        assert_eq!(dplay::ip_to_int(ip), n32(&c["int"]));
        assert_eq!(dplay::int_to_ip(n32(&c["int"])).to_string(), c["back"].as_str().expect("back"));
    }
    for c in list(&all["utf16z"]) {
        assert_eq!(hex(&dplay::utf16z(c["text"].as_str().expect("text"))), c["hex"].as_str().expect("hex"));
    }
    for c in list(&all["readUtf16z"]) {
        let (t, end) = dplay::read_utf16z(&unhex(&c["hex"]), c["at"].as_u64().expect("at"));
        assert_eq!((json!(t), json!(end)), (c["text"].clone(), c["end"].clone()), "{c}");
    }
}

#[test]
fn prefixes_frames_and_datagrams() {
    let all = cases();
    for c in list(&all["prefix"]) {
        let p = dplay::prefix(n32(&c["total"]), n32(&c["port"]) as u16, n32(&c["token"]) as u16);
        assert_eq!(hex(&p), c["hex"].as_str().expect("hex"), "{c}");
    }
    for c in list(&all["frame"]) {
        assert_eq!(hex(&dplay::frame(&unhex(&c["body"]), n32(&c["port"]) as u16)), c["hex"].as_str().expect("hex"), "{c}");
    }
    for c in list(&all["readPrefix"]) {
        assert_eq!(prefix_js(&dplay::read_prefix(&unhex(&c["hex"]))), c["result"], "{c}");
    }
    for c in list(&all["splitDatagram"]) {
        let bytes = unhex(&c["hex"]);
        let (p, body) = dplay::split_datagram(&bytes);
        assert_eq!((prefix_js(&p), json!(hex(body))), (c["prefix"].clone(), c["body"].clone()), "{c}");
    }
    for c in list(&all["isSystem"]) {
        assert_eq!(json!(dplay::is_system(&unhex(&c["hex"]))), c["system"], "{c}");
    }
}

#[test]
fn stream_reader() {
    let all = cases();
    for c in list(&all["stream"]) {
        let mut reader = dplay::StreamReader::new(n32(&c["maxSize"]));
        let pushes = list(&c["pushes"]);
        for (i, chunk) in list(&c["chunks"]).iter().enumerate().take(pushes.len()) {
            let mut got = Vec::new();
            let r = reader.push(&unhex(chunk), |p, body| got.push(json!({ "prefix": prefix_js(&Some(p)), "body": hex(body) })));
            assert_eq!(json!({ "messages": got, "error": r.is_err() }), pushes[i], "push {i}");
        }
    }
}

#[test]
fn every_encoder() {
    let all = cases();
    for c in list(&all["encode"]) {
        let name = c["fn"].as_str().expect("fn");
        let body = run_encode(name, &c["fields"], n32(&c["version"]) as u16);
        assert_eq!(hex(&body), c["hex"].as_str().expect("hex"), "{name} {}", c["fields"]);
    }
}

#[test]
fn decode_system_accepts_and_rejects_as_codec_js() {
    let all = cases();
    let mut ok = 0;
    let mut rejected = 0;
    for c in list(&all["decodeSystem"]) {
        let bytes = unhex(&c["hex"]);
        match dplay::decode_system(&bytes) {
            Ok(m) => {
                ok += 1;
                assert_eq!(system_js(&m), c["ok"], "{}", c["hex"]);
            }
            Err(e) => {
                rejected += 1;
                let want = match e {
                    DecodeError::OutOfBounds => "range",
                    DecodeError::NoSignature => "No 'play' signature",
                    DecodeError::TooShort => "too short",
                };
                assert_eq!(c["error"], json!(want), "{}: {:?}", c["hex"], c.get("ok"));
            }
        }
    }
    assert!(ok > 1000 && rejected > 1000, "{ok} read, {rejected} rejected");
}

#[test]
fn packed_players() {
    let all = cases();
    for c in list(&all["packedPlayer"]) {
        let mut w = Vec::new();
        dplay::write_packed_player(&mut w, &player_info(&c["player"]));
        assert_eq!(hex(&w), c["hex"].as_str().expect("hex"));
        assert_eq!(packed_js(&dplay::read_packed_player(&w, 0).expect("read")), c["read"]);
    }
    for c in list(&all["superPackedPlayer"]) {
        let mut w = Vec::new();
        dplay::write_super_packed_player(&mut w, &player_info(&c["player"]));
        assert_eq!(hex(&w), c["hex"].as_str().expect("hex"));
        assert_eq!(super_js(&dplay::read_super_packed_player(&w, 0).expect("read")), c["read"]);
    }
}

#[test]
fn player_messages() {
    let all = cases();
    for c in list(&all["playerMessage"]) {
        let body = dplay::player_message(n32(&c["from"]), n32(&c["to"]), &unhex(&c["payload"]), n32(&c["version"]) as u16);
        assert_eq!(hex(&body), c["hex"].as_str().expect("hex"));
    }
    for c in list(&all["decodePlayerMessage"]) {
        let bytes = unhex(&c["hex"]);
        match dplay::decode_player_message(&bytes) {
            Ok(m) => assert_eq!(json!({ "from": m.from, "to": m.to, "payload": hex(m.payload) }), c["ok"]),
            Err(e) => {
                assert_eq!(e, DecodeError::TooShort);
                assert_eq!(c["error"], json!(true));
            }
        }
    }
}

#[test]
fn id_allocator() {
    let all = cases();
    for c in list(&all["idAllocator"]) {
        let mut ids = dplay::IdAllocator::new(n32(&c["key"]), n32(&c["start"]));
        for op in list(&c["ops"]) {
            let id = n32(&op[1]);
            match op[0].as_str().expect("op") {
                "next" => assert_eq!(ids.next(), id),
                "release" => ids.release(id),
                "claim" => ids.claim(id),
                other => panic!("{other}"),
            }
        }
    }
}
