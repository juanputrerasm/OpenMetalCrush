//! The OpenMTM2 Server project's own protocol tests, ported: `tests/mtm2-packets.test.mjs`,
//! `tests/mtm2-profiles.test.mjs` and `tests/room-messages.test.mjs`.

use mtmnet::packets::{
    angle_to_byte, byte_to_angle, decode_packet, encode_packet, known_version, ping_ms, ping_time, profile_for_version, state_fields,
    state_from_packet, type_of, InfoPacket, OlderPose, Packet, Profile, StatePacket, TruckState, BARRIER_RESULTS, BARRIER_SYNC,
    CP3_NET_VERSION, CP4_NET_VERSION, CP_TICK_S, GUARANTEED, MTM2_NET_VERSION,
};
use mtmnet::room::{check_client, check_race_event, decode_state, encode_state, is_room_code, limits, room_code, seq_newer, ErrorCode, StateFrame, STATE_SIZE};
use mtmnet::track_crc::{crc_start, crc_update, track_crc};
use serde_json::{json, Value};

use std::f64::consts::PI;

const RETAIL: Profile = Profile::Retail;
const CP3: Profile = Profile::Cp3;
const CP4: Profile = Profile::Cp4;

fn f32_at(b: &[u8], at: usize) -> f32 {
    f32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}
fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}
fn near(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-6
}
fn decode(b: &[u8], p: Profile) -> Packet {
    decode_packet(b, p).unwrap().packet.unwrap_or_else(|r| panic!("refused: {r}"))
}
fn state_of(b: &[u8], p: Profile) -> StatePacket {
    match decode(b, p) {
        Packet::State(s) => s,
        other => panic!("not a state: {other:?}"),
    }
}
fn zeroed(kind: &str, p: Profile) -> Packet {
    Packet::zeroed(type_of(kind).unwrap(), p).unwrap()
}

// ---- mtm2-packets.test.mjs ----

#[test]
fn every_packet_has_the_games_wire_size() {
    let sizes = [
        (0x02, 61), (0x03, 92), (0x06, 16), (0x0b, 24), (0x0d, 56), (0x0e, 16), (0x0f, 32), (0x10, 16), (0x11, 16), (0x12, 112), (0x13, 16),
        (0x14, 36), (0x15, 16), (0x16, 16), (0x17, 120), (0x18, 32), (0x19, 16), (0x1a, 92), (0x1b, 16), (0x1c, 12), (0x1d, 16), (0x1e, 16),
        (0x1f, 20), (0x20, 20), (0x21, 16), (0x22, 48), (0x23, 16), (0x24, 12), (0x25, 116), (0x80, 96),
        (0x81, 96), (0x82, 100), (0x83, 16), (0x84, 16), (0x85, 16), (0x86, 96), (0x87, 20), (0x88, 16), (0x8a, 16),
    ];
    for (ty, size) in sizes {
        assert_eq!(RETAIL.packet_size(ty), Some(size), "type {ty:#x}");
        assert_eq!(Packet::zeroed(ty, RETAIL).unwrap().encode(0, RETAIL).unwrap().len(), size);
    }
}

#[test]
fn the_header_type_zero_padding_u32_0_the_senders_dpid_at_8() {
    let b = encode_packet(&Packet::Go { zero: 0 }, 0x1234_5678, RETAIL).unwrap();
    assert_eq!(b[..12], [0x19, 0, 0, 0, 0, 0, 0, 0, 0x78, 0x56, 0x34, 0x12]);
    assert_eq!(decode_packet(&b, RETAIL).unwrap().sender, 0x1234_5678);
}

#[test]
fn the_truck_state_0x02_at_its_offsets() {
    let s = StatePacket {
        pos: [1.0, 2.0, 3.0], bvel: [4.0, 5.0, 6.0], theta: 7.0, phi: 8.0, psi: 9.0, steer: 10.0, throttle: 255, brake: 128,
        gear: 4, auto_shift: 1, vehicle: 3, score: 42.5, ..StatePacket::default()
    };
    let b = encode_packet(&Packet::State(s), 7, RETAIL).unwrap();
    assert_eq!(f32_at(&b, 0x0c), 1.0);
    assert_eq!(f32_at(&b, 0x20), 6.0);
    assert_eq!(f32_at(&b, 0x2c), 9.0);
    assert_eq!(f32_at(&b, 0x30), 10.0);
    assert_eq!(b[0x34..0x39], [255, 128, 4, 1, 3]);
    assert_eq!(f32_at(&b, 0x39), 42.5, "the score is unaligned at +0x39");
    let p = decode(&b, RETAIL);
    assert_eq!(p.kind(), "state");
    assert_eq!(state_of(&b, RETAIL).pos, [1.0, 2.0, 3.0]);
}

#[test]
fn angles_travel_as_byte_values_256_a_turn_and_come_back_within_pi() {
    assert_eq!(angle_to_byte(0.0), 0.0);
    assert_eq!(angle_to_byte(PI / 2.0), 64.0);
    assert_eq!(angle_to_byte(-PI / 2.0), 192.0);
    assert!((byte_to_angle(192.0) + PI / 2.0).abs() < 1e-9);
    let s = TruckState {
        pos: [10.0, 20.0, 30.0], bvel: [0.0, 0.0, 50.0], euler: [0.1, -0.2, 3.0], steer: -0.3, throttle: 1.0, brake_rear: 0.5, gear: 5,
        auto_shift: true, vehicle: 2, score: 0.0, ..TruckState::default()
    };
    let b = encode_packet(&Packet::State(state_fields(&s, RETAIL)), 0, RETAIL).unwrap();
    let back = state_from_packet(&state_of(&b, RETAIL), RETAIL);
    for k in 0..3 {
        assert!((back.euler[k] - s.euler[k]).abs() < 2.0 * PI / 256.0 + 1e-6);
    }
    assert!((back.steer - s.steer).abs() < 2.0 * PI / 256.0 + 1e-6);
    assert_eq!(back.throttle, 1.0);
    assert_eq!(back.gear, 5);
    assert!(back.auto_shift);
}

#[test]
fn strings_are_fixed_fields_nul_terminated() {
    let b = encode_packet(&Packet::Track { sit: "TPARK.SIT".into(), name: "Farm Road 29".into() }, 0, RETAIL).unwrap();
    assert_eq!(decode(&b, RETAIL), Packet::Track { sit: "TPARK.SIT".into(), name: "Farm Road 29".into() });
    assert_eq!(decode(&b, RETAIL).kind(), "track");
    let b = encode_packet(&Packet::Truck { truck: "X".repeat(40) }, 0, RETAIL).unwrap();
    let Packet::Truck { truck } = decode(&b, RETAIL) else { panic!() };
    assert_eq!(truck.len(), 19, "room is kept for the NUL");
}

#[test]
fn player_info_carries_version_0x0201_start_positions_are_nine_points() {
    assert_eq!(MTM2_NET_VERSION, 0x0201);
    let info = InfoPacket { truck: "Bigfoot".into(), version: MTM2_NET_VERSION, skill: 2, setup: [1, 1, 600, 1, 0], ..InfoPacket::default() };
    let Packet::Info(back) = decode(&encode_packet(&Packet::Info(info), 0, RETAIL).unwrap(), RETAIL) else { panic!() };
    assert_eq!(back.version, 0x0201);
    assert_eq!(back.setup, [1, 1, 600, 1, 0]);
    let positions: [[f32; 3]; 9] = std::array::from_fn(|i| [i as f32, (i * 2) as f32, (i * 3) as f32]);
    let b = encode_packet(&Packet::Positions { positions }, 0, RETAIL).unwrap();
    assert_eq!(decode(&b, RETAIL), Packet::Positions { positions });
}

#[test]
fn barrier_codes_are_c_multi_character_constants() {
    assert_eq!(BARRIER_SYNC, 0x7379_6e63);
    assert_eq!(BARRIER_RESULTS, 0x7273_6c74);
}

#[test]
fn which_packets_go_guaranteed() {
    for name in ["info", "location", "track", "start", "barrier", "result", "kick"] {
        assert!(GUARANTEED.contains(&type_of(name).unwrap()), "{name}");
        assert!(RETAIL.is_guaranteed(type_of(name).unwrap()), "{name}");
    }
    for name in ["state", "go", "split", "chat", "damage"] {
        assert!(!RETAIL.is_guaranteed(type_of(name).unwrap()), "{name}");
    }
}

#[test]
fn unknown_packets_are_passed_through_undecoded() {
    let mut b = [0u8; 20];
    b[0] = 0x89;
    let d = decode_packet(&b, RETAIL).unwrap();
    assert!(d.packet.is_err());
    assert_eq!(d.ty, 0x89);
}

#[test]
fn ping_times_1_179648_mhz_ticks_a_second_is_0x120000() {
    assert_eq!(ping_time(1000.0), 1_179_648);
    assert_eq!(ping_ms(ping_time(1000.0), ping_time(1250.0)), 250.0);
}

#[test]
fn the_track_checksum_is_crc32_mpeg2() {
    // The standard check value for "123456789".
    assert_eq!(track_crc(b"123456789"), 0x0376_e6e7);
    assert_eq!(crc_update(crc_update(crc_start(), b"12345"), b"6789"), 0x0376_e6e7);
}

// ---- mtm2-profiles.test.mjs ----

#[test]
fn the_version_in_0x03_picks_the_profile() {
    assert_eq!(CP3_NET_VERSION, 0x3400);
    assert_eq!(CP4_NET_VERSION, 0x3406, "CP4 2.0.52.6, beta 0.55");
    assert_eq!(profile_for_version(MTM2_NET_VERSION), RETAIL);
    assert_eq!(profile_for_version(0x3400), CP3);
    assert_eq!(profile_for_version(0x3402), CP4, "beta 0.52 reads with CP4's layouts");
    assert_eq!(profile_for_version(0x3404), CP4, "beta 0.54 too");
    assert_eq!(profile_for_version(0x3406), CP4);
    assert_eq!(profile_for_version(0x0204), RETAIL, "anything else is retail's layout");
    // A patch build names its own layouts; one we have no profile for is unknown, not retail.
    for v in [MTM2_NET_VERSION, 0x0204, CP3_NET_VERSION, 0x3402, 0x3404, CP4_NET_VERSION] {
        assert!(known_version(v), "{v:#x}");
    }
    for v in [0x3401, 0x3403, 0x3405, 0x3407, 0x3500] {
        assert!(!known_version(v), "{v:#x}");
    }
    // 0x03 is the same in every profile, so it can be read before the profile is known.
    for p in Profile::ALL {
        assert_eq!(p.packet_size(0x03), Some(92));
    }
    let info = InfoPacket { truck: "Bigfoot".into(), version: CP4_NET_VERSION, ..InfoPacket::default() };
    let b = encode_packet(&Packet::Info(info), 1, CP4).unwrap();
    assert_eq!(u16::from_le_bytes([b[0x3a], b[0x3b]]), 0x3406);
    let Packet::Info(back) = decode(&b, RETAIL) else { panic!() };
    assert_eq!(back.version, 0x3406);
}

#[test]
fn sizes_by_profile() {
    type Sizes = &'static [(u8, Option<usize>)];
    let table: [(Profile, Sizes); 3] = [
        (RETAIL, &[(0x02, Some(61)), (0x14, Some(36)), (0x25, Some(116)), (0x26, None), (0x27, None), (0x28, None), (0x29, None)]),
        (CP3, &[(0x02, Some(65)), (0x14, Some(36)), (0x25, Some(116)), (0x26, Some(24)), (0x27, Some(44)), (0x28, None), (0x29, None)]),
        (CP4, &[(0x02, Some(116)), (0x14, Some(40)), (0x25, Some(116)), (0x26, Some(24)), (0x27, Some(44)), (0x28, Some(16)), (0x29, Some(16)), (0x2a, Some(14)), (0x2b, Some(20))]),
    ];
    for (p, sizes) in table {
        for &(ty, size) in sizes {
            assert_eq!(p.packet_size(ty), size, "{p} {ty:#x}");
        }
        // All other packets keep their retail sizes.
        for t in [0x01, 0x03, 0x0b, 0x12, 0x15, 0x17, 0x18, 0x80, 0x81, 0x8a] {
            assert_eq!(p.packet_size(t), RETAIL.packet_size(t));
        }
    }
    let e = encode_packet(&zeroed("progress", CP3), 1, RETAIL).unwrap_err();
    assert!(e.to_string().contains("retail"));
    let e = encode_packet(&zeroed("raceLoaded", CP4), 1, CP3).unwrap_err();
    assert!(e.to_string().contains("cp3"));
}

#[test]
fn cp3_0x02_65_bytes_retail_order_radians_the_sender_tick_at_0x3d() {
    let s = TruckState {
        pos: [1.0, 2.0, 3.0], bvel: [4.0, 5.0, 6.0], euler: [0.5, -1.25, 3.0], steer: -0.3, throttle: 1.0, brake_rear: 0.5, gear: 4,
        auto_shift: true, vehicle: 3, score: 42.5, tick: Some(123_456), poses: None,
    };
    let b = encode_packet(&Packet::State(state_fields(&s, CP3)), 2, CP3).unwrap();
    assert_eq!(b.len(), 65);
    assert_eq!(f32_at(&b, 0x24), 0.5f32, "theta as f32 radians");
    assert_eq!(f32_at(&b, 0x2c), 3.0f32);
    assert_eq!(f32_at(&b, 0x30), -0.3f32, "steering as f32 radians");
    assert_eq!(b[0x34..0x39], [255, 127, 4, 1, 3]);
    assert_eq!(f32_at(&b, 0x39), 42.5);
    assert_eq!(u32_at(&b, 0x3d), 123_456);
    let p = state_of(&b, CP3);
    assert_eq!(p.tick, Some(123_456));
    let back = state_from_packet(&p, CP3);
    assert_eq!(back.pos, [1.0, 2.0, 3.0]);
    assert!(near(back.euler[0], 0.5) && near(back.euler[1], -1.25) && near(back.euler[2], 3.0));
    assert!(near(back.steer, -0.3));
    assert_eq!(back.tick, Some(123_456));
    assert_eq!(back.poses, None);
}

#[test]
fn cp4_0x02_116_bytes_cp3s_plus_two_older_poses_with_their_ages() {
    let s = TruckState {
        pos: [10.0, 20.0, 30.0], bvel: [0.0, 0.0, 50.0], euler: [0.1, -0.2, 1.5], steer: 0.25, throttle: 0.5, brake_rear: 0.0, gear: 5,
        auto_shift: false, vehicle: 2, score: 0.0, tick: Some(777),
        poses: Some(vec![
            OlderPose { age: 2, pos: [9.0, 19.0, 29.0], euler: [0.11, -0.21, 1.49] },
            OlderPose { age: 5, pos: [8.0, 18.0, 28.0], euler: [0.12, -0.22, 1.48] },
        ]),
    };
    let b = encode_packet(&Packet::State(state_fields(&s, CP4)), 3, CP4).unwrap();
    assert_eq!(b.len(), 116);
    assert_eq!(u32_at(&b, 0x3d), 777);
    assert_eq!(b[0x41], 2, "pose count");
    assert_eq!([b[0x42], b[0x43]], [2, 5], "ages in ticks");
    assert_eq!(f32_at(&b, 0x44), 9.0);
    assert_eq!(f32_at(&b, 0x50), 8.0, "the second pose's x");
    assert_eq!(f32_at(&b, 0x5c), 0.11f32);
    assert_eq!(f32_at(&b, 0x60), 0.12f32);
    assert_eq!(f32_at(&b, 0x64), -0.21f32);
    assert_eq!(f32_at(&b, 0x6c), 1.49f32);
    assert_eq!(f32_at(&b, 0x70), 1.48f32);
    let back = state_from_packet(&state_of(&b, CP4), CP4);
    assert_eq!(back.pos, [10.0, 20.0, 30.0], "the packet's own pose is the newest");
    assert!(near(back.euler[2], 1.5));
    assert_eq!(back.tick, Some(777));
    let poses = back.poses.unwrap();
    assert_eq!(poses.len(), 2);
    assert_eq!(poses[1].age, 5);
    assert_eq!(poses[1].pos, [8.0, 18.0, 28.0]);
    assert!(near(poses[0].euler[1], -0.21));
    // None to send is valid; more than two is dropped, as CP4's receiver does.
    let none = encode_packet(&Packet::State(state_fields(&TruckState { poses: Some(vec![]), ..s.clone() }, CP4)), 3, CP4).unwrap();
    let p = state_of(&none, CP4);
    assert_eq!(p.poses.as_ref().unwrap().count, 0);
    assert_eq!(state_from_packet(&p, CP4).poses, Some(vec![]));
    let mut three = b.clone();
    three[0x41] = 3;
    let bad = decode_packet(&three, CP4).unwrap().packet.unwrap_err();
    assert!(bad.to_string().contains("poses"));
    assert!(near(CP_TICK_S, 0.039_993_286_1));
}

#[test]
fn cp4_0x14_carries_the_race_id_at_0x24_0x28_and_0x29_carry_it_at_0x0c() {
    let race_id = (0x123_4567u32 ^ (2 << 20)) | 1;
    let start = Packet::Start { sit: "TPARK.SIT".into(), laps: 3, weather: 1, race_id: Some(race_id) };
    let b = encode_packet(&start, 1, CP4).unwrap();
    assert_eq!(b.len(), 40);
    assert_eq!(u32_at(&b, 0x24), race_id);
    assert_eq!(decode(&b, CP4), start);
    for kind in ["raceLoaded", "raceRelease"] {
        let p = if kind == "raceLoaded" { Packet::RaceLoaded { race_id } } else { Packet::RaceRelease { race_id } };
        let m = encode_packet(&p, 2, CP4).unwrap();
        assert_eq!(m.len(), 16);
        assert_eq!(Some(m[0]), type_of(kind));
        assert_eq!(decode(&m, CP4), p);
    }
    assert_eq!(type_of("raceLoaded"), Some(0x28));
    assert_eq!(type_of("raceRelease"), Some(0x29));
    assert!(CP4.is_guaranteed(0x28) && CP4.is_guaranteed(0x29));
    assert!(!RETAIL.is_guaranteed(0x28));
    // CP3's start is retail's.
    let b = encode_packet(&Packet::Start { sit: "A.SIT".into(), laps: 2, weather: 0, race_id: Some(5) }, 1, CP3).unwrap();
    let Packet::Start { race_id, .. } = decode(&b, CP3) else { panic!() };
    assert_eq!(race_id, None);
}

#[test]
fn progress_0x26_and_collision_0x27_cp3_and_cp4() {
    for p in [CP3, CP4] {
        let progress = Packet::Progress { truck: 4, segments: 37, total: 81.25 };
        let g = encode_packet(&progress, 1, p).unwrap();
        assert_eq!(g.len(), 24);
        assert_eq!((u32_at(&g, 0x0c), u32_at(&g, 0x10), f32_at(&g, 0x14)), (4, 37, 81.25));
        assert_eq!(decode(&g, p), progress);
        let collision = Packet::Collision { target: 1, source: 6, linear: [1.5, -2.0, 3.0], angular: [0.25, 0.5, -1.0] };
        let c = encode_packet(&collision, 1, p).unwrap();
        assert_eq!(c.len(), 44);
        assert_eq!(f32_at(&c, 0x14), 1.5);
        assert_eq!(f32_at(&c, 0x28), -1.0, "the angular impulse's z at +0x28");
        assert_eq!(decode(&c, p), collision);
    }
}

#[test]
fn checksum_0x25_is_retails_in_every_profile() {
    for p in Profile::ALL {
        let c = Packet::Checksum { sit: "TPARK.SIT".into(), name: "Farm Road 29".into(), crc: 0xdead_beef };
        assert_eq!(decode(&encode_packet(&c, 1, p).unwrap(), p), c);
    }
}

#[test]
fn retail_stays_as_it_was() {
    let s = TruckState {
        pos: [10.0, 20.0, 30.0], bvel: [0.0, 0.0, 50.0], euler: [0.1, -0.2, 3.0], steer: -0.3, throttle: 1.0, brake_rear: 0.5, gear: 5,
        auto_shift: true, vehicle: 2, ..TruckState::default()
    };
    let b = encode_packet(&Packet::State(state_fields(&s, Profile::default())), 9, Profile::default()).unwrap();
    assert_eq!(b.len(), 61);
    assert_eq!(f32_at(&b, 0x24), 4.0, "byte-coded theta: 0.1 rad is byte 4");
    let back = state_from_packet(&state_of(&b, RETAIL), RETAIL);
    assert_eq!((back.tick, back.poses), (None, None));
    let start = Packet::Start { sit: "A.SIT".into(), laps: 0, weather: 0, race_id: None };
    assert_eq!(encode_packet(&start, 0, RETAIL).unwrap().len(), 36);
}

#[test]
fn decoding_is_strict_the_profiles_exact_size_else_a_reason() {
    let cp3_state = encode_packet(&Packet::State(state_fields(&TruckState { pos: [1.0, 2.0, 3.0], ..TruckState::default() }, CP3)), 5, CP3).unwrap();
    assert_eq!(cp3_state.len(), 65);
    let as_retail = decode_packet(&cp3_state, RETAIL).unwrap();
    let reason = as_retail.packet.unwrap_err().to_string();
    assert!(reason.contains("65 bytes") && reason.contains("61"), "a 65-byte 0x02 is not retail's: {reason}");
    assert_eq!(as_retail.sender, 5);
    assert_eq!(decode(&cp3_state, CP3).kind(), "state");
    assert!(decode_packet(&cp3_state, CP4).unwrap().packet.is_err());
    let retail = encode_packet(&zeroed("state", RETAIL), 0, RETAIL).unwrap();
    assert!(decode_packet(&retail, CP3).unwrap().packet.is_err(), "a 61-byte 0x02 is not CP3's");
    let mut long = vec![0u8; 20];
    long[..16].copy_from_slice(&encode_packet(&Packet::Go { zero: 0 }, 0, RETAIL).unwrap());
    assert!(decode_packet(&long, RETAIL).unwrap().packet.is_err(), "longer than the packet is rejected too");
    let unknown = decode_packet(&encode_packet(&zeroed("progress", CP3), 1, CP3).unwrap(), RETAIL).unwrap();
    assert!(unknown.packet.unwrap_err().to_string().contains("not in the retail profile"));
    let mut radio = [0u8; 12];
    radio[0] = 0x89;
    assert!(decode_packet(&radio, RETAIL).unwrap().packet.unwrap_err().to_string().contains("radio shorter"));
    assert!(decode_packet(&radio[..11], RETAIL).is_err(), "shorter than the header");
}

#[test]
fn cp4_2_0_52_4s_packets_0x2a_and_0x2b() {
    let phys = encode_packet(&Packet::OriginalPhysics { value: 1 }, 1, CP4).unwrap();
    assert_eq!(phys.len(), 14);
    assert_eq!(decode(&phys, CP4), Packet::OriginalPhysics { value: 1 });
    // Only the two payload bytes are read: a longer packet is taken.
    let mut longer = vec![0u8; 20];
    longer[..14].copy_from_slice(&phys);
    assert_eq!(decode(&longer, CP4), Packet::OriginalPhysics { value: 1 });
    let pen = Packet::ParallelPenalty { truck: 1, total_ms: 10000 };
    let b = encode_packet(&pen, 2, CP4).unwrap();
    assert_eq!(b.len(), 20);
    assert_eq!(decode(&b, CP4), pen);
    assert!(CP4.is_guaranteed(0x2a) && CP4.is_guaranteed(0x2b), "the ordered reliable channel");
    assert!(decode_packet(&b, CP3).unwrap().packet.is_err(), "not in CP3's layouts");
}

// ---- room-messages.test.mjs ----

fn ok(m: Value) -> bool {
    check_client(&m).is_ok()
}

#[test]
fn a_clients_messages_are_checked_and_trimmed_to_their_fields() {
    let m = check_client(&json!({ "type": "create", "id": 3, "name": "  Mud Pit  ", "maxPlayers": 6, "extra": "dropped" })).unwrap();
    assert_eq!(m, json!({ "type": "create", "id": 3, "name": "Mud Pit", "maxPlayers": 6 }));
    assert!(!ok(json!({ "type": "create", "name": "" })));
    assert!(!ok(json!({ "type": "create", "name": "x", "maxPlayers": 40 })));
    assert_eq!(check_client(&json!({ "type": "nope" })).unwrap_err().code, ErrorCode::BadRequest);
    assert!(!ok(json!({ "type": "__proto__" })));
    assert!(!ok(json!([])));
    assert_eq!(check_client(&json!({ "type": "chat", "text": "hi\u{0}there" })).unwrap()["text"], "hithere");
    let s = check_client(&json!({ "type": "settings", "track": { "sit": "TPARK.SIT", "name": "Farm Road 29", "crc": 0x1234 }, "laps": 5 })).unwrap();
    assert_eq!(s["track"], json!({ "sit": "TPARK.SIT", "name": "Farm Road 29", "crc": 0x1234 }));
    assert!(ok(json!({ "type": "settings", "track": null })), "null clears the track");
}

#[test]
fn race_events_only_the_known_kinds_with_their_fields() {
    assert!(check_race_event(Some(&json!({ "kind": "split", "vehicle": 2, "next": 3, "split": 12.5 }))).is_ok());
    assert!(check_race_event(Some(&json!({ "kind": "split", "vehicle": 0, "next": 3, "split": 12.5 }))).is_err());
    assert!(check_race_event(Some(&json!({ "kind": "teleport", "vehicle": 1 }))).is_err());
    assert!(check_race_event(Some(&json!({ "kind": "positions", "positions": [null, [1, 2, 3], [4, 5, 6]] }))).is_ok());
    assert!(check_race_event(Some(&json!({ "kind": "positions", "positions": [[1, 2]] }))).is_err());
    assert!(ok(json!({ "type": "race", "e": { "kind": "horn", "vehicle": 3 } })));
    let mode = check_client(&json!({ "type": "race", "e": { "kind": "mode", "data": { "it": 2, "points": { "1": 100, "2": 98 } } } })).unwrap();
    assert_eq!(mode["e"]["data"], json!({ "it": 2, "points": { "1": 100, "2": 98 } }), "a mode's state is kept whole");
    assert!(!ok(json!({ "type": "race", "e": { "kind": "mode", "data": [1] } })));
    assert!(ok(json!({ "type": "race", "e": { "kind": "modeTruck", "vehicle": 2, "data": { "trucks": { "2": { "hp": 900 } } } } })));
    assert!(!ok(json!({ "type": "race", "e": { "kind": "modeTruck", "data": {} } })), "a modeTruck names its vehicle");
    assert!(ok(json!({ "type": "race", "e": { "kind": "wheels", "vehicle": 3, "lost": 5, "axles": 1, "wear": [1, 0.5, 0, 0.25], "repairs": 2, "pits": 1 } })));
    assert!(!ok(json!({ "type": "race", "e": { "kind": "wheels", "vehicle": 3, "lost": 16, "axles": 0 } })), "four wheels, four bits");
    assert!(!ok(json!({ "type": "race", "e": { "kind": "wheels", "vehicle": 3, "lost": 1, "axles": 0, "wear": [2, 0, 0, 0] } })), "wear is a share");
    assert!(ok(json!({ "type": "settings", "wheels": true, "wheelsRepairS": 12 })));
    let rules = json!({ "physics": "evo2", "aiBehaviour": "omtm2", "ext.combat.names": false, "aiSpeed": 1.2 });
    assert_eq!(check_client(&json!({ "type": "settings", "rules": rules })).unwrap()["rules"], rules, "the host's rules are kept whole");
    assert!(!ok(json!({ "type": "settings", "rules": { "nested": { "a": 1 } } })), "rules are flat");
    assert!(!ok(json!({ "type": "settings", "rules": { "bad key": 1 } })));
    assert!(ok(json!({ "type": "settings", "rules": { "ext.race-rumble.laps": 3, "ext.cops-robbers.minutes": 5 } })), "an extension id may have hyphens");
    let many: serde_json::Map<String, Value> = (0..200).map(|i| (format!("k{i}"), Value::String("x".repeat(20)))).collect();
    assert!(!ok(json!({ "type": "settings", "rules": many })), "bounded");
}

#[test]
fn openmtm2s_deathmatch_fits_in_one_text_frame() {
    assert!(ok(json!({ "type": "settings", "mode": "deathmatch" })));
    let rules = json!({
        "ext.deathmatch.minutes": 5, "ext.deathmatch.toughness": "normal", "ext.deathmatch.respawn": true, "ext.deathmatch.repairs": false,
        "ext.deathmatch.cpuRepairs": true, "ext.deathmatch.helicopter": false, "ext.deathmatch.names": true, "ext.deathmatch.aggression": "high",
    });
    assert!(ok(json!({ "type": "settings", "rules": rules })));
    // The owner judging eight trucks (its own and seven computer ones), each as OpenMTM2 0.7.0 sends it, and owing all of them.
    let truck = |v: u32| {
        json!({
            "g": 0.123456789012345, "e": 0.987654321098765, "b": 0.5555555555555556, "w": [0.1111111111111111, 0.2222222222222222, 0.3333333333333333, 1],
            "l": [false, true, false, false], "cr": 12345, "d": 6789, "wk": 12, "rp": 3, "wr": false, "q": false, "by": v % 8 + 1, "sw": 2, "dt": 9, "rs": 9,
        })
    };
    let trucks: serde_json::Map<String, Value> = (1..=8).map(|i| (i.to_string(), truck(i))).collect();
    let owed: serde_json::Map<String, Value> = (1..=8).map(|i| (i.to_string(), json!({ "hp": 123456.789, "wrecks": 40 }))).collect();
    let data = json!({ "trucks": trucks, "owed": owed });
    let frame = serde_json::to_string(&json!({ "type": "race", "e": { "kind": "modeTruck", "vehicle": 1, "data": data } })).unwrap();
    assert!(frame.len() < limits::TEXT_FRAME / 2, "{} bytes", frame.len());
    let checked = check_client(&serde_json::from_str(&frame).unwrap()).unwrap();
    assert_eq!(checked["e"]["data"], data, "kept whole");
    let mode = json!({ "type": "race", "e": { "kind": "mode", "data": { "over": false, "winner": 0, "rules": { "toughness": "tough", "respawn": true, "repairs": false, "helicopter": false } } } });
    assert!(ok(mode));
}

#[test]
fn truck_state_round_trips_through_its_68_bytes() {
    let s = StateFrame {
        vehicle: 3, seq: 65535, time: 123_456_789, pos: [100.5, -2.25, 3000.0], bvel: [0.0, 1.0, 55.5], euler: [0.1, -0.2, 3.0],
        steer: -0.3, throttle: 1.0, brake_rear: 0.5, brake_front: 0.0, gear: -1, auto_shift: true, score: 42.0,
    };
    let bytes = encode_state(&s);
    assert_eq!(bytes.len(), STATE_SIZE);
    assert_eq!(bytes[0], 1);
    let back = decode_state(&bytes).unwrap();
    assert_eq!(back, s);
    assert_eq!(decode_state(&bytes[1..]), None);
    let bad = encode_state(&StateFrame { pos: [f32::NAN, 0.0, 0.0], ..s });
    assert_eq!(decode_state(&bad), None, "non-finite numbers are refused");
}

#[test]
fn sequence_numbers_wrap_room_codes_avoid_look_alikes() {
    assert!(seq_newer(1, 65535));
    assert!(!seq_newer(65535, 1));
    assert!(!seq_newer(5, 5));
    let code = room_code(|| 0.5);
    assert!(is_room_code(&code));
    assert!(!is_room_code("ABCDE0"), "0 is not in the alphabet");
}
