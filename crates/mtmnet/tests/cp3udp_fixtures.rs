//! `cp3udp` against the byte fixtures `tools/lan-codec-fixtures.mjs` exports from the OpenMTM2 Server project's
//! `cp3udp/codec.js`: every encoded datagram, every decoded value, every rejected input, exactly.

use mtmnet::cp3udp::{self, kind, Datagram, RosterEntry};
use serde_json::{json, Value};

fn cases() -> Value {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/cp3udp/cases.json");
    let text = std::fs::read_to_string(path).expect("fixtures/cp3udp/cases.json (node tools/lan-codec-fixtures.mjs)");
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
fn list(v: &Value) -> &Vec<Value> {
    v.as_array().expect("array")
}
fn datagram_js(d: &Option<Datagram<'_>>) -> Value {
    match d {
        Some(d) => json!({ "type": d.kind, "a": d.a, "b": d.b, "c": d.c, "payload": hex(d.payload) }),
        None => Value::Null,
    }
}
fn roster_js(r: &Option<Vec<RosterEntry>>) -> Value {
    match r {
        Some(r) => json!(r.iter().map(|p| json!({ "id": p.id, "ip": p.ip.to_string(), "port": p.port })).collect::<Vec<_>>()),
        None => Value::Null,
    }
}

#[test]
fn constants() {
    let c = &cases()["constants"];
    assert_eq!(n32(&c["MAGIC"]), cp3udp::MAGIC);
    assert_eq!(c["HEADER"], json!(cp3udp::HEADER));
    assert_eq!(c["MAX_PAYLOAD"], json!(cp3udp::MAX_PAYLOAD));
    assert_eq!(c["MAX_RELIABLE"], json!(cp3udp::MAX_RELIABLE));
    assert_eq!(c["DEFAULT_PORT"], json!(cp3udp::DEFAULT_PORT));
    assert_eq!(c["HOST_ID"], json!(cp3udp::HOST_ID));
    assert_eq!(c["MAX_PEERS"], json!(cp3udp::MAX_PEERS));
    assert_eq!(c["NAME_BYTES"], json!(cp3udp::NAME_BYTES));
    assert_eq!(c["TYPE"], json!({
        "DATA": kind::DATA, "RELIABLE": kind::RELIABLE, "ACK": kind::ACK, "CONNECT": kind::CONNECT, "CONNECTED": kind::CONNECTED,
        "JOIN": kind::JOIN, "WELCOME": kind::WELCOME, "LEAVE": kind::LEAVE, "PING": kind::PING, "PONG": kind::PONG, "ROSTER": kind::ROSTER,
    }));
}

#[test]
fn datagrams() {
    let all = cases();
    for c in list(&all["encode"]) {
        let payload = unhex(&c["payload"]);
        let d = Datagram { kind: n32(&c["type"]) as u8, a: n32(&c["a"]), b: n32(&c["b"]), c: n32(&c["c"]), payload: &payload };
        assert_eq!(hex(&cp3udp::encode(&d).expect("encode")), c["hex"].as_str().expect("hex"), "{c}");
    }
    for c in list(&all["encodeRejected"]) {
        let payload = vec![0; c["payloadLength"].as_u64().expect("length") as usize];
        let d = Datagram { payload: &payload, ..Datagram::new(kind::DATA) };
        assert_eq!(cp3udp::encode(&d).is_err(), c["error"].as_bool().expect("error"));
    }
    let mut read = 0;
    for c in list(&all["decode"]) {
        let bytes = unhex(&c["hex"]);
        let d = cp3udp::decode(&bytes);
        read += usize::from(d.is_some());
        assert_eq!(datagram_js(&d), c["result"], "{}", c["hex"]);
    }
    assert!(read > 50 && read < list(&all["decode"]).len(), "{read} read");
}

#[test]
fn names_and_ids() {
    let all = cases();
    for c in list(&all["nameBytes"]) {
        assert_eq!(hex(&cp3udp::name_bytes(c["name"].as_str().expect("name"))), c["hex"].as_str().expect("hex"), "{c}");
    }
    for c in list(&all["readName"]) {
        assert_eq!(json!(cp3udp::read_name(&unhex(&c["hex"]))), c["name"], "{c}");
    }
    for c in list(&all["idPayload"]) {
        assert_eq!(hex(&cp3udp::id_payload(n32(&c["id"]))), c["hex"].as_str().expect("hex"));
    }
    for c in list(&all["readId"]) {
        assert_eq!(cp3udp::read_id(&unhex(&c["hex"])), n32(&c["id"]), "{c}");
    }
}

#[test]
fn rosters() {
    let all = cases();
    for c in list(&all["encodeRoster"]) {
        let peers: Vec<RosterEntry> = list(&c["peers"])
            .iter()
            .map(|p| RosterEntry { id: n32(&p["id"]), ip: p["ip"].as_str().expect("ip").parse().expect("ip"), port: n32(&p["port"]) as u16 })
            .collect();
        assert_eq!(hex(&cp3udp::encode_roster(&peers)), c["hex"].as_str().expect("hex"));
    }
    for c in list(&all["decodeRoster"]) {
        assert_eq!(roster_js(&cp3udp::decode_roster(&unhex(&c["hex"]))), c["result"], "{}", c["hex"]);
    }
}
