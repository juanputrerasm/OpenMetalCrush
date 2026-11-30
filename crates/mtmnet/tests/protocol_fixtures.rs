//! Conformance with the JavaScript protocol OpenMTM2 runs: the fixtures `tools/mtmnet-fixtures.mjs` exports from
//! `src/net/vendor/mtmnet/` (packets, rejections, profiles, the truck state, room messages, track checksums).
//! Integers, bytes and text must match exactly; so must floats, which here are f32 values or doubles computed from them
//! the same way.

use std::path::PathBuf;

use mtmnet::packets::{
    angle_to_byte, byte_to_angle, decode_packet, encode_packet, known_version, ping_ms, ping_time, profile_for_version, state_fields,
    state_from_packet, type_of, Packet, Profile, TruckState, CP_TICK_S,
};
use mtmnet::room::{
    check_client, check_race_event, decode_relay, decode_state, encode_relay, encode_state, is_room_code, relay_only, room_code, seq_newer,
    StateFrame,
};
use mtmnet::track_crc::{crc_start, crc_update, track_crc};
use serde_json::Value;

fn fixture(name: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures").join(name);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e} (run `node tools/mtmnet-fixtures.mjs`)", path.display()));
    serde_json::from_str(&text).expect("fixture JSON")
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).expect("hex")).collect()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// The same JSON value, numbers compared by value (JavaScript writes 4.0 as 4).
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| same(p, q)),
        (Value::Object(x), Value::Object(y)) => x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| same(v, w))),
        _ => a == b,
    }
}

fn assert_same(rust: &Value, js: &Value, what: &str) {
    assert!(same(rust, js), "{what}\n  rust {rust}\n  js   {js}");
}

fn profile(v: &Value) -> Profile {
    Profile::from_name(v.as_str().expect("profile name")).expect("known profile")
}

fn u(v: &Value) -> u64 {
    v.as_u64().expect("unsigned")
}

/// A decoded packet as the JavaScript's object: its fields, `type`, `kind` and `sender`.
fn as_js(ty: u8, sender: u32, p: &Packet) -> Value {
    let mut v = serde_json::to_value(p).expect("packet to JSON");
    let o = v.as_object_mut().expect("an object");
    o.insert("type".into(), ty.into());
    o.insert("sender".into(), sender.into());
    v
}

#[test]
fn packets_decode_and_encode_as_the_javascript_does() {
    let cases = fixture("packets.json");
    let cases = cases.as_array().expect("cases");
    assert!(cases.len() > 900);
    for c in cases {
        let prof = profile(&c["profile"]);
        let what = format!("{} {} {}", c["profile"], c["note"], c["bytes"]);
        let d = decode_packet(&unhex(c["bytes"].as_str().unwrap()), prof).expect("a header");
        let p = d.packet.as_ref().unwrap_or_else(|r| panic!("{what}: refused, {r}"));
        assert_same(&as_js(d.ty, d.sender, p), &c["decoded"], &what);
        let from_js: Packet = serde_json::from_value(c["decoded"].clone()).unwrap_or_else(|e| panic!("{what}: {e}"));
        let bytes = encode_packet(&from_js, u(&c["decoded"]["sender"]) as u32, prof).expect("encodes");
        assert_eq!(hex(&bytes), c["encoded"].as_str().unwrap(), "{what}");
    }
}

#[test]
fn strict_decoding_refuses_what_the_javascript_refuses() {
    let f = fixture("rejections.json");
    let cases = f["decoding"].as_array().unwrap();
    for c in cases {
        let prof = profile(&c["profile"]);
        let what = format!("{} {}", c["profile"], c["note"]);
        match decode_packet(&unhex(c["bytes"].as_str().unwrap()), prof) {
            Err(e) => assert_eq!(Some(e.to_string().as_str()), c["error"].as_str(), "{what}"),
            Ok(d) => {
                assert!(c["error"].is_null(), "{what}: decoded");
                assert_eq!(d.ty as u64, u(&c["type"]), "{what}");
                assert_eq!(d.sender as u64, u(&c["sender"]), "{what}");
                match d.packet {
                    Err(r) => {
                        assert!(c["kind"].is_null(), "{what}: refused, {r}");
                        assert_eq!(r.to_string(), c["reason"].as_str().unwrap(), "{what}");
                    }
                    Ok(p) => assert_eq!(p.kind(), c["kind"].as_str().unwrap_or("(refused)"), "{what}"),
                }
            }
        }
    }
    let encoding = f["encoding"].as_array().unwrap();
    for prof in Profile::ALL {
        for (kind, _) in fixture("profiles.json")["types"].as_object().unwrap() {
            let ty = type_of(kind).expect("a type");
            let p = Packet::zeroed(ty, Profile::Cp4).expect("in CP4");
            let refused = encoding.iter().find(|e| e["profile"] == prof.name() && e["kind"] == kind.as_str());
            match (encode_packet(&p, 1, prof), refused) {
                (Ok(_), None) => {}
                (Err(e), Some(r)) => assert_eq!(e.to_string(), r["error"].as_str().unwrap()),
                (got, want) => panic!("{prof} {kind}: rust {got:?}, js {want:?}"),
            }
        }
    }
}

#[test]
fn profiles_sizes_versions_and_names() {
    let f = fixture("profiles.json");
    for p in f["profiles"].as_array().unwrap() {
        let prof = profile(&p["name"]);
        assert_eq!(prof.version() as u64, u(&p["version"]));
        let sizes: Vec<(u64, u64)> = p["sizes"].as_array().unwrap().iter().map(|s| (u(&s[0]), u(&s[1]))).collect();
        let ours: Vec<(u64, u64)> = prof.defs().map(|d| (d.ty as u64, d.size as u64)).collect();
        assert_eq!(ours, sizes, "{prof}");
        let guaranteed: Vec<u64> = p["guaranteed"].as_array().unwrap().iter().map(u).collect();
        let ours: Vec<u64> = (0..=255u8).filter(|&t| prof.is_guaranteed(t)).map(u64::from).collect();
        assert_eq!(ours, guaranteed, "{prof}");
    }
    for v in f["versions"].as_array().unwrap() {
        let version = u(&v["version"]) as u16;
        assert_eq!(profile_for_version(version).name(), v["profile"].as_str().unwrap(), "{version:#x}");
        assert_eq!(known_version(version), v["known"].as_bool().unwrap(), "{version:#x}");
    }
    for (kind, ty) in f["types"].as_object().unwrap() {
        assert_eq!(type_of(kind).map(u64::from), Some(u(ty)), "{kind}");
        assert_eq!(Packet::zeroed(u(ty) as u8, Profile::Cp4).unwrap().kind(), kind);
    }
    let k = &f["constants"];
    use mtmnet::packets as p;
    assert_eq!(p::MTM2_APPLICATION, k["application"].as_str().unwrap());
    for (ours, key) in [
        (p::MTM2_NET_VERSION as u64, "mtm2"),
        (p::CP3_NET_VERSION as u64, "cp3"),
        (p::CP4_NET_VERSION as u64, "cp4"),
        (p::CP4_BETA_NET_VERSION as u64, "cp4Beta"),
        (p::CP_FIRST_VERSION as u64, "cpFirst"),
        (p::BARRIER_SYNC as u64, "sync"),
        (p::BARRIER_RESULTS as u64, "results"),
        (p::EXIT_CANCELLED as u64, "exitCancelled"),
        (p::CP4_MAX_POSES as u64, "cp4MaxPoses"),
    ] {
        assert_eq!(ours, u(&k[key]), "{key}");
    }
    assert_eq!([p::SKILL_ROOKIE, p::SKILL_INTERMEDIATE, p::SKILL_PROFESSIONAL].map(u64::from), ["ROOKIE", "INTERMEDIATE", "PROFESSIONAL"].map(|s| u(&k["skill"][s])));
    assert_eq!(CP_TICK_S, k["cpTickS"].as_f64().unwrap());
    assert_eq!(p::RADIO as u64, u(&f["radio"]));
}

#[test]
fn truck_state_angles_and_ping_times() {
    let f = fixture("state.json");
    for (i, c) in f["states"].as_array().unwrap().iter().enumerate() {
        let prof = profile(&c["profile"]);
        let s: TruckState = serde_json::from_value(c["state"].clone()).expect("a state");
        let bytes = unhex(c["bytes"].as_str().unwrap());
        let sender = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
        let ours = encode_packet(&Packet::State(state_fields(&s, prof)), sender, prof).unwrap();
        assert_eq!(hex(&ours), c["bytes"].as_str().unwrap(), "state {i} {prof}");
        let Ok(Packet::State(p)) = decode_packet(&bytes, prof).unwrap().packet else { panic!("state {i}") };
        let back = serde_json::to_value(state_from_packet(&p, prof)).unwrap();
        assert_same(&back, &c["back"], &format!("state {i} {prof}"));
    }
    for c in f["angles"].as_array().unwrap() {
        assert_eq!(angle_to_byte(c["angle"].as_f64().unwrap()), c["byte"].as_f64().unwrap(), "{c}");
    }
    for c in f["bytes"].as_array().unwrap() {
        assert_eq!(byte_to_angle(c["byte"].as_f64().unwrap()), c["angle"].as_f64().unwrap(), "{c}");
    }
    for c in f["ping"].as_array().unwrap() {
        assert_eq!(ping_time(c["ms"].as_f64().unwrap()) as u64, u(&c["time"]), "{c}");
    }
    for c in f["pingMs"].as_array().unwrap() {
        assert_eq!(ping_ms(u(&c["sent"]) as u32, u(&c["now"]) as u32), c["ms"].as_f64().unwrap(), "{c}");
    }
}

#[test]
fn room_messages_are_checked_as_the_javascript_checks_them() {
    let f = fixture("room.json");
    for c in f["checks"].as_array().unwrap() {
        let what = format!("check {}", c["input"]);
        let out = &c["out"];
        match check_client(&c["input"]) {
            Ok(m) => {
                assert_eq!(out["ok"], true, "{what}: accepted, js {out}");
                assert_same(&m, &out["message"], &what);
            }
            Err(r) => {
                assert_eq!(out["ok"], false, "{what}: refused, {r}");
                assert_eq!(r.code.as_str(), out["code"].as_str().unwrap(), "{what}");
                assert_eq!(r.message, out["message"].as_str().unwrap(), "{what}");
            }
        }
    }
    for c in f["raceChecks"].as_array().unwrap() {
        let what = format!("race event {}", c["input"]);
        match check_race_event(Some(&c["input"])) {
            Ok(e) => {
                assert_eq!(c["out"]["ok"], true, "{what}");
                assert_same(&e, &c["out"]["value"], &what);
            }
            Err(why) => assert_eq!(Some(why.as_str()), c["out"]["why"].as_str(), "{what}"),
        }
    }
}

#[test]
fn state_and_relay_frames() {
    let f = fixture("room.json");
    for c in f["frames"].as_array().unwrap() {
        let bytes = unhex(c["bytes"].as_str().unwrap());
        let s = decode_state(&bytes).expect("a state frame");
        assert_same(&serde_json::to_value(&s).unwrap(), &c["decoded"], "frame");
        let from_js: StateFrame = serde_json::from_value(c["decoded"].clone()).unwrap();
        assert_eq!(encode_state(&from_js).as_slice(), bytes.as_slice());
    }
    for c in f["badFrames"].as_array().unwrap() {
        let got = decode_state(&unhex(c["bytes"].as_str().unwrap())).map(|s| serde_json::to_value(s).unwrap()).unwrap_or(Value::Null);
        assert_same(&got, &c["decoded"], c["note"].as_str().unwrap());
    }
    for c in f["seq"].as_array().unwrap() {
        assert_eq!(seq_newer(u(&c["a"]) as u16, u(&c["b"]) as u16), c["newer"].as_bool().unwrap(), "{c}");
    }
    for c in f["relays"].as_array().unwrap() {
        let b = encode_relay(u(&c["flags"]) as u8, u(&c["member"]) as u16, &unhex(c["payload"].as_str().unwrap())).unwrap();
        assert_eq!(hex(&b), c["bytes"].as_str().unwrap());
        let d = decode_relay(&b).unwrap();
        assert_eq!((d.flags as u64, d.member as u64, hex(d.payload)), (u(&c["flags"]), u(&c["member"]), c["payload"].as_str().unwrap().to_owned()));
    }
    for c in f["relayErrors"].as_array().unwrap() {
        let r = encode_relay(u(&c["flags"]) as u8, 1, &vec![0; u(&c["len"]) as usize]);
        assert_eq!(r.err().map(|e| e.to_string()).as_deref(), c["error"].as_str(), "{c}");
    }
    for c in f["relayDecode"].as_array().unwrap() {
        let mut b = unhex(c["bytes"].as_str().unwrap());
        if let Some(n) = c["length"].as_u64() {
            b.resize(n as usize, 0);
        }
        let got = decode_relay(&b);
        let want = &c["decoded"];
        match got {
            None => assert!(want.is_null(), "{c}"),
            Some(d) => {
                assert_eq!(d.flags as u64, u(&want["flags"]));
                assert_eq!(d.member as u64, u(&want["member"]));
                match want["payloadLength"].as_u64() {
                    Some(n) => assert_eq!(d.payload.len() as u64, n),
                    None => assert_eq!(hex(d.payload), want["payload"].as_str().unwrap()),
                }
            }
        }
    }
    for c in f["codes"].as_array().unwrap() {
        let mut values = c["random"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap());
        assert_eq!(room_code(|| values.next().unwrap()), c["code"].as_str().unwrap());
    }
    for c in f["isCode"].as_array().unwrap() {
        let ok = c["input"].as_str().is_some_and(is_room_code);
        assert_eq!(ok, c["ok"].as_bool().unwrap(), "{c}");
    }
    for c in f["relayOnly"].as_array().unwrap() {
        let caps: Vec<&str> = c["caps"].as_array().unwrap().iter().map(|x| x.as_str().unwrap()).collect();
        assert_eq!(relay_only(&caps), c["relayOnly"].as_bool().unwrap(), "{c}");
    }
}

#[test]
fn room_constants() {
    use mtmnet::room::{self as r, caps, close, limits, room_state, ErrorCode};
    let k = &fixture("room.json")["constants"];
    assert_eq!(r::ROOM_PROTOCOL as u64, u(&k["protocol"]));
    assert_eq!(r::ROOM_PATH, k["path"].as_str().unwrap());
    let l = &k["limits"];
    for (ours, key) in [
        (limits::PLAYER_NAME, "playerName"),
        (limits::ROOM_NAME, "roomName"),
        (limits::PASSWORD, "password"),
        (limits::CHAT, "chat"),
        (limits::TRUCK, "truck"),
        (limits::SIT, "sit"),
        (limits::TRACK_NAME, "trackName"),
        (limits::MODE, "mode"),
        (limits::MAX_PLAYERS, "maxPlayers"),
        (limits::COMPUTERS, "computers"),
        (limits::LAPS, "laps"),
        (limits::TEXT_FRAME, "textFrame"),
        (limits::CODE, "code"),
        (limits::RULES, "rules"),
    ] {
        assert_eq!(ours as u64, u(&l[key]), "{key}");
    }
    assert_eq!(l.as_object().unwrap().len(), 14);
    let codes: Vec<&str> = k["error"].as_object().unwrap().values().map(|v| v.as_str().unwrap()).collect();
    assert_eq!(codes.len(), ErrorCode::ALL.len());
    for c in codes {
        assert_eq!(ErrorCode::parse(c).map(ErrorCode::as_str), Some(c));
    }
    assert_eq!(caps::CP3_RELAY, k["caps"]["CP3_RELAY"].as_str().unwrap());
    assert_eq!(caps::ROOM_RACE, k["caps"]["ROOM_RACE"].as_str().unwrap());
    assert_eq!(r::CAPS_MAX as u64, u(&k["capsMax"]));
    assert_eq!(r::CAP_LENGTH as u64, u(&k["capLength"]));
    for (ours, key) in [
        (close::PROTOCOL, "PROTOCOL"),
        (close::BANNED, "BANNED"),
        (close::KICKED, "KICKED"),
        (close::RATE, "RATE"),
        (close::TOO_MANY, "TOO_MANY"),
        (close::IDLE, "IDLE"),
    ] {
        assert_eq!(ours as u64, u(&k["close"][key]), "{key}");
    }
    assert_eq!([room_state::LOBBY, room_state::LOADING, room_state::RACING], ["LOBBY", "LOADING", "RACING"].map(|s| k["roomState"][s].as_str().unwrap()));
    let events: Vec<&str> = k["raceEvents"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
    assert_eq!(r::RACE_EVENTS.as_slice(), events.as_slice());
    assert_eq!(r::CODE_ALPHABET, k["codeAlphabet"].as_str().unwrap());
    for (ours, key) in [
        (r::STATE_FRAME as u64, "stateFrame"),
        (r::STATE_SIZE as u64, "stateSize"),
        (r::STATE_MAX_HZ as u64, "stateMaxHz"),
        (r::RELAY_TAG as u64, "relayTag"),
        (r::RELAY_HEADER as u64, "relayHeader"),
        (r::RELAY_MAX_PAYLOAD as u64, "relayMaxPayload"),
        (r::RELAY_RELIABLE as u64, "relayReliable"),
        (r::RELAY_MAX_RELIABLE as u64, "relayMaxReliable"),
    ] {
        assert_eq!(ours, u(&k[key]), "{key}");
    }
    assert_eq!(r::RELAY_BYTES_PER_SECOND as u64, u(&k["relayRate"]["bytesPerSecond"]));
    assert_eq!(r::RELAY_BURST as u64, u(&k["relayRate"]["burst"]));
}

#[test]
fn track_checksums() {
    let f = fixture("crc.json");
    assert_eq!(crc_start() as u64, u(&f["start"]));
    for c in f["cases"].as_array().unwrap() {
        let b = unhex(c["bytes"].as_str().unwrap());
        assert_eq!(track_crc(&b) as u64, u(&c["crc"]));
        let at = u(&c["split"]["at"]) as usize;
        assert_eq!(crc_update(crc_update(crc_start(), &b[..at]), &b[at..]) as u64, u(&c["split"]["crc"]));
    }
}
