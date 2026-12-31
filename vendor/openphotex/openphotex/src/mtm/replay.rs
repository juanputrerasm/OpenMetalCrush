//! Ports `src/mtm/replay.ts`: MTM2 instant replays and demos (`.rpl`), text reader and writer.
//!
//! `core/Demo.c`, reader 0x565050, writer 0x5659f0: the engine's record of a race, as plain text with CRLF line
//! endings. A header, the original place of every object in the track's SIT, then records at 4 Hz (0.25 s), each a
//! `type,time` line and label and value line pairs. Time is in 1/65536 s, distances in feet, angles in radians.
//!
//! ```text
//! demoLevel / <track>.sit / weather / <n> / vehicleCount / <n>
//! <truck>.TRK / <driver>            one pair per vehicle
//! detailLevel / <n> / demoRecordPtr / <n> / demoRecordCount / <n>
//! Original object locations / <count> / x,y,z,theta,phi,psi ...
//! type,time / <type>,<time>         type 0 a vehicle (9 fields), 1 an object (5 fields), 2 a top-crush
//!                                   object (an object's fields)
//!   ipos, bvel (body axes), theta,phi,psi, p,q,r, number,
//!   then for vehicles: fsteering_angle,rsteering_angle / four tire angles (FR, FL, RR, RL) /
//!   eng_throttle,faxle_brake_pct,raxle_brake_pct,ap_cnumber / damageCode,gear
//! ```
//!
//! The game keeps 2240 records in a ring and writes the ring from the oldest record; `demoRecordPtr` is where the
//! ring's next write would go. The writer here keeps the records in order and writes the count for both. Format
//! notes: JSTrackViewer docs/MTM2_REPLAY_FORMAT.md.
//!
//! Both MTM2 2.00.42 (0x565050) and Community Patch 3 read exactly `demoRecordCount` records and close the file, so
//! lines after them are never seen. OpenMTM2 puts its in-between samples there, in an extension block that the
//! games skip:
//!
//! ```text
//! OpenMTM2 samples / 1 / <count>
//! time,number,x,y,z,theta,phi,psi,fsteering,rsteering,frtire,fltire,rrtire,rltire,throttle,speed   one line each
//! ```
//!
//! A sample is a vehicle's pose between two records (the recorder takes them at 16 Hz where the game takes 4 Hz);
//! the records stay as the games write them.
//!
//! A second block holds how far each top-crush car is crushed, which no record carries (the game's kind 2 record
//! has the car's place and angles only, so the games replay every car as crushed as it is when the replay plays):
//!
//! ```text
//! OpenMTM2 crush / 1 / <count>
//! time,car,share                    one line each time a car's share changes: the SIT's top-crush car
//!                                   number (0 the first) and the share of its crush, 0 intact to 1 flat
//! ```
//!
//! A third block holds which destructible parts a truck has lost (MTM2.2's .TR2, `truck::tr2`), which no record
//! carries either:
//!
//! ```text
//! OpenMTM2 parts / 1 / <count>
//! time,number,off,hanging           one line each time a truck's parts change: the vehicle's number and two
//!                                   16-bit masks, bit n for the .TR2's part n: come off, and hanging from its hinge
//! ```
//!
//! Community Patch 4 2.0.52.4 adds its own block right after the last record, written only when a Parallel race
//! (.CPX) recorded wall penalties (OpenMTM2 docs/CP4_ENGINE_UPDATES.md 11):
//!
//! ```text
//! penalties / <count, at most 4096>
//! time,slot,total                   the replay's record clock, the vehicle slot, its running total in ms
//! ```
//!
//! On playback each truck's total is set to its value at the current time (idempotent).

use super::ghost::js;
use crate::js::round;
use crate::text::js_trim;
use serde::{Deserialize, Serialize};

/// Community Patch 4 2.0.52.4's penalty block: its heading line, and the most events it holds.
pub const REPLAY_PENALTIES_HEADING: &str = "penalties";
pub const REPLAY_PENALTIES_MAX: usize = 4096;
/// The most records the game's ring holds.
pub const REPLAY_RING_RECORDS: usize = 2240;
/// The record interval, in the file's time unit (1/65536 s): 0.25 s.
pub const REPLAY_FRAME_TICKS: u32 = 0x4000;
pub const REPLAY_TICKS_PER_SECOND: u32 = 65536;
/// The heading of the extension block after the counted records, and its version.
pub const REPLAY_SAMPLES_HEADING: &str = "OpenMTM2 samples";
pub const REPLAY_SAMPLES_VERSION: u32 = 1;
/// The heading of the crush block after the counted records, and its version.
pub const REPLAY_CRUSH_HEADING: &str = "OpenMTM2 crush";
pub const REPLAY_CRUSH_VERSION: u32 = 1;

/// The heading of the lost parts block after the counted records, and its version.
pub const REPLAY_PARTS_HEADING: &str = "OpenMTM2 parts";
pub const REPLAY_PARTS_VERSION: u32 = 1;

/// A Parallel race's wall penalty: at `time` (record clock) vehicle `slot`'s total became `total_ms`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MtmReplayPenalty {
    pub time: f64,
    pub slot: f64,
    pub total_ms: f64,
}

/// A top-crush car's crush from a moment on (the crush block).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MtmReplayCrush {
    /// In 1/65536 s.
    pub time: f64,
    /// The SIT's top-crush car, 0 the first.
    pub car: f64,
    /// 0 intact to 1 flat.
    pub share: f64,
}

/// A truck's destructible parts from a moment on (the parts block): bit n is its .TR2's part n.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MtmReplayParts {
    /// In 1/65536 s.
    pub time: f64,
    pub number: f64,
    /// The parts that have come off. A JavaScript number, as the writer masks it to 16 bits.
    pub off: u32,
    /// The parts hanging from their hinges.
    pub hanging: u32,
}

/// A vehicle's pose between two records (the extension block).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MtmReplaySample {
    /// In 1/65536 s.
    pub time: f64,
    pub number: f64,
    pub ipos: [f64; 3],
    pub angles: [f64; 3],
    pub steering: [f64; 2],
    pub tires: [f64; 4],
    pub throttle: f64,
    /// ft/s.
    pub speed: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MtmReplayVehicle {
    pub truck: String,
    pub driver: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MtmReplayRecord {
    /// 0 a vehicle, 1 a moving object, 2 a top-crush object (MONSTER_EXE_ANALYSIS.md, "Instant replay").
    #[serde(rename = "type")]
    pub kind: u8,
    /// In 1/65536 s.
    pub time: f64,
    pub ipos: [f64; 3],
    /// Velocity in body axes.
    pub bvel: [f64; 3],
    /// theta (pitch), phi (roll), psi (yaw).
    pub angles: [f64; 3],
    /// Angular rates p, q, r in body axes.
    pub rates: [f64; 3],
    /// The vehicle's number (0 is the player), or the object's index in the SIT's boxes.
    pub number: f64,
    /// Vehicles only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steering: Option<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tires: Option<[f64; 4]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub throttle: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brake_front: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brake_rear: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub course: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub damage_code: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gear: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MtmReplay {
    pub level: String,
    pub weather: f64,
    pub detail_level: f64,
    pub vehicles: Vec<MtmReplayVehicle>,
    /// Where each SIT object started: x, y, z, theta, phi, psi.
    pub objects: Vec<[f64; 6]>,
    pub records: Vec<MtmReplayRecord>,
    /// The extension block's samples, oldest first (`None` in a file the game wrote).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub samples: Option<Vec<MtmReplaySample>>,
    /// The crush block's changes, oldest first (`None` in a file the game wrote).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crush: Option<Vec<MtmReplayCrush>>,
    /// The parts block's changes, oldest first (`None` in a file the game wrote).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parts: Option<Vec<MtmReplayParts>>,
    /// Community Patch 4's penalty events, oldest first (a Parallel race's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub penalties: Option<Vec<MtmReplayPenalty>>,
}

/// Each vehicle slot's penalty total in ms at `time` (record clock): the last event at or before it. As
/// `(slot, total)` pairs in the TS Map's order (a slot's first event places it). `replayPenaltiesAt`.
pub fn replay_penalties_at(penalties: &[MtmReplayPenalty], time: f64) -> Vec<(f64, f64)> {
    let mut out: Vec<(f64, f64)> = Vec::new();
    for p in penalties.iter().filter(|p| p.time <= time) {
        // Map keys compare by SameValueZero: NaN equals NaN, +0 equals -0.
        let same = |k: f64| k == p.slot || (k.is_nan() && p.slot.is_nan());
        match out.iter_mut().find(|(k, _)| same(*k)) {
            Some(e) => e.1 = p.total_ms,
            None => out.push((p.slot, p.total_ms)),
        }
    }
    out
}

fn numbers(line: Option<&str>) -> Vec<f64> {
    line.unwrap_or("").split(',').map(js_trim).filter(|v| !v.is_empty()).map(js::to_number).collect()
}

fn triple(line: Option<&str>) -> [f64; 3] {
    let n = numbers(line);
    [n.first().copied().unwrap_or(0.0), n.get(1).copied().unwrap_or(0.0), n.get(2).copied().unwrap_or(0.0)]
}

fn get(n: &[f64], i: usize) -> f64 {
    n.get(i).copied().unwrap_or(0.0)
}

/// `parseInt(s, 10) || 0`.
fn int_or0(s: Option<&str>, d: &str) -> f64 {
    let v = js::parse_int(s.unwrap_or(d));
    if v.is_nan() || v == 0.0 { 0.0 } else { v }
}

fn is_heading(line: &str) -> bool {
    line == REPLAY_SAMPLES_HEADING || line == REPLAY_CRUSH_HEADING || line == REPLAY_PARTS_HEADING || line == REPLAY_PENALTIES_HEADING
}

/// Read a replay; `None` when it is not one (no `demoLevel` header). `parseMtmReplay` on bytes.
pub fn parse_mtm_replay(input: &[u8]) -> Option<MtmReplay> {
    parse_mtm_replay_text(&crate::text::decode_latin1(input))
}

/// `parseMtmReplay` on a string.
pub fn parse_mtm_replay_text(text: &str) -> Option<MtmReplay> {
    let lines: Vec<&str> = js::split_lines(text).into_iter().map(js_trim).collect();
    if lines[0] != "demoLevel" {
        return None;
    }
    let at = |i: usize| lines.get(i).copied();
    let mut i = 1;
    let level = at(i).unwrap_or("").to_string();
    i += 2; // the level, "weather"
    let weather = int_or0(at(i), "0");
    i += 2; // the weather, "vehicleCount"
    let vehicle_count = int_or0(at(i), "0");
    i += 1;
    let mut vehicles = Vec::new();
    let mut v = 0.0;
    // Both lists end with the file, whatever a damaged one counts.
    while v < vehicle_count && i < lines.len() {
        vehicles.push(MtmReplayVehicle {
            truck: at(i).unwrap_or("").to_string(),
            driver: at(i + 1).unwrap_or("").to_string(),
        });
        i += 2;
        v += 1.0;
    }
    i += 1; // "detailLevel"
    let detail_level = int_or0(at(i), "0");
    i += 1;
    i += 2; // "demoRecordPtr", its value
    i += 1; // "demoRecordCount"
    // As the games do, exactly this many records are read; a file without a usable count is read to its end.
    let counted = js::parse_int(at(i).unwrap_or(""));
    i += 1;
    let record_limit = if counted.is_finite() && counted >= 0.0 { counted } else { f64::INFINITY };
    i += 1; // "Original object locations"
    let object_count = int_or0(at(i), "0");
    i += 1;
    let mut objects = Vec::new();
    let mut o = 0.0;
    while o < object_count && i < lines.len() {
        let n = numbers(at(i));
        i += 1;
        objects.push([get(&n, 0), get(&n, 1), get(&n, 2), get(&n, 3), get(&n, 4), get(&n, 5)]);
        o += 1.0;
    }
    let mut records = Vec::new();
    while i < lines.len() && (records.len() as f64) < record_limit {
        if is_heading(lines[i]) {
            break;
        }
        if lines[i] != "type,time" {
            i += 1;
            continue;
        }
        let head = numbers(at(i + 1));
        i += 2;
        // A top-crush object (2) is kept as one: read as a vehicle it would add a truck that was never in the race.
        let kind = match head.first().copied() {
            Some(1.0) => 1,
            Some(2.0) => 2,
            _ => 0,
        };
        let mut r = MtmReplayRecord {
            kind,
            time: get(&head, 1),
            ipos: [0.0; 3],
            bvel: [0.0; 3],
            angles: [0.0; 3],
            rates: [0.0; 3],
            number: 0.0,
            steering: None,
            tires: None,
            throttle: None,
            brake_front: None,
            brake_rear: None,
            course: None,
            damage_code: None,
            gear: None,
        };
        // Fields run until the next record, so a record's length is never assumed.
        while i < lines.len() && lines[i] != "type,time" && !is_heading(lines[i]) {
            let (label, value) = (lines[i], at(i + 1));
            i += 2;
            match label {
                "ipos" => r.ipos = triple(value),
                "bvel" => r.bvel = triple(value),
                "theta,phi,psi" => r.angles = triple(value),
                "p,q,r" => r.rates = triple(value),
                "number" => r.number = get(&numbers(value), 0),
                "fsteering_angle,rsteering_angle" => {
                    let n = numbers(value);
                    r.steering = Some([get(&n, 0), get(&n, 1)]);
                }
                "frtire_theta,fltire_theta,rrtire_theta,rltire_theta" => {
                    let n = numbers(value);
                    r.tires = Some([get(&n, 0), get(&n, 1), get(&n, 2), get(&n, 3)]);
                }
                "eng_throttle,faxle_brake_pct,raxle_brake_pct,ap_cnumber" => {
                    let n = numbers(value);
                    r.throttle = Some(get(&n, 0));
                    r.brake_front = Some(get(&n, 1));
                    r.brake_rear = Some(get(&n, 2));
                    r.course = Some(get(&n, 3));
                }
                "damageCode,gear" => {
                    let n = numbers(value);
                    r.damage_code = Some(get(&n, 0));
                    r.gear = Some(get(&n, 1));
                }
                _ => {}
            }
        }
        records.push(r);
    }
    // The extension blocks, wherever they start after the records, in any order.
    let mut samples = Vec::new();
    let mut crush = Vec::new();
    let mut parts = Vec::new();
    let mut penalties = Vec::new();
    while i < lines.len() {
        let heading = lines[i];
        if heading == REPLAY_PENALTIES_HEADING {
            let count = js::min(REPLAY_PENALTIES_MAX as f64, int_or0(at(i + 1), ""));
            i += 2;
            let mut n = 0.0;
            while n < count && i < lines.len() {
                let v = numbers(at(i));
                if v.len() >= 3 && v.iter().all(|x| x.is_finite()) {
                    penalties.push(MtmReplayPenalty { time: v[0], slot: v[1], total_ms: v[2] });
                }
                n += 1.0;
                i += 1;
            }
            continue;
        }
        if heading != REPLAY_SAMPLES_HEADING && heading != REPLAY_CRUSH_HEADING && heading != REPLAY_PARTS_HEADING {
            i += 1;
            continue;
        }
        let version = js::parse_int(at(i + 1).unwrap_or(""));
        let count = int_or0(at(i + 2), "");
        i += 3;
        if heading == REPLAY_SAMPLES_HEADING && version == REPLAY_SAMPLES_VERSION as f64 {
            let mut n = 0.0;
            while n < count && i < lines.len() {
                let v = numbers(at(i));
                if v.len() >= 16 {
                    samples.push(MtmReplaySample {
                        time: v[0],
                        number: v[1],
                        ipos: [v[2], v[3], v[4]],
                        angles: [v[5], v[6], v[7]],
                        steering: [v[8], v[9]],
                        tires: [v[10], v[11], v[12], v[13]],
                        throttle: v[14],
                        speed: v[15],
                    });
                }
                n += 1.0;
                i += 1;
            }
        } else if heading == REPLAY_CRUSH_HEADING && version == REPLAY_CRUSH_VERSION as f64 {
            let mut n = 0.0;
            while n < count && i < lines.len() {
                let v = numbers(at(i));
                if v.len() >= 3 && v.iter().all(|x| x.is_finite()) {
                    crush.push(MtmReplayCrush { time: v[0], car: v[1], share: js::max(0.0, js::min(1.0, v[2])) });
                }
                n += 1.0;
                i += 1;
            }
        } else if heading == REPLAY_PARTS_HEADING && version == REPLAY_PARTS_VERSION as f64 {
            let mut n = 0.0;
            while n < count && i < lines.len() {
                let v = numbers(at(i));
                if v.len() >= 4 && v.iter().all(|x| x.is_finite()) {
                    // A mask is a small whole number: `as i64` keeps the low 16 bits as JavaScript's `& 0xffff` does.
                    let mask = |x: f64| (x as i64 & 0xffff) as u32;
                    parts.push(MtmReplayParts { time: v[0], number: v[1], off: mask(v[2]), hanging: mask(v[3]) });
                }
                n += 1.0;
                i += 1;
            }
        }
    }
    Some(MtmReplay {
        level,
        weather,
        detail_level,
        vehicles,
        objects,
        records,
        samples: (!samples.is_empty()).then_some(samples),
        crush: (!crush.is_empty()).then_some(crush),
        parts: (!parts.is_empty()).then_some(parts),
        penalties: (!penalties.is_empty()).then_some(penalties),
    })
}

/// `(finite ? n : 0).toFixed(d)`.
fn fixed(n: f64, d: usize) -> String {
    js::to_fixed(if n.is_finite() { n } else { 0.0 }, d)
}

fn row(n: &[f64]) -> String {
    n.iter().map(|&v| fixed(v, 6)).collect::<Vec<_>>().join(",")
}

/// The file's text for a replay, CRLF lines as the game writes. `writeMtmReplay`.
pub fn write_mtm_replay(replay: &MtmReplay) -> String {
    let mut out: Vec<String> = vec![
        "demoLevel".into(),
        replay.level.clone(),
        "weather".into(),
        js::num(replay.weather),
        "vehicleCount".into(),
        replay.vehicles.len().to_string(),
    ];
    for v in &replay.vehicles {
        out.push(v.truck.clone());
        out.push(v.driver.clone());
    }
    let count = replay.records.len().to_string();
    out.extend(["detailLevel".into(), js::num(replay.detail_level), "demoRecordPtr".into(), count.clone()]);
    out.extend(["demoRecordCount".into(), count]);
    out.push("Original object locations".into());
    out.push(replay.objects.len().to_string());
    for o in &replay.objects {
        out.push(row(o));
    }
    for r in &replay.records {
        out.extend([
            "type,time".into(),
            format!("{},{}", r.kind, js::num(round(r.time))),
            "ipos".into(),
            row(&r.ipos),
            "bvel".into(),
            row(&r.bvel),
            "theta,phi,psi".into(),
            row(&r.angles),
            "p,q,r".into(),
            row(&r.rates),
            "number".into(),
            js::num(r.number),
        ]);
        if r.kind == 0 {
            out.extend([
                "fsteering_angle,rsteering_angle".into(),
                row(&r.steering.unwrap_or([0.0; 2])),
                "frtire_theta,fltire_theta,rrtire_theta,rltire_theta".into(),
                row(&r.tires.unwrap_or([0.0; 4])),
                "eng_throttle,faxle_brake_pct,raxle_brake_pct,ap_cnumber".into(),
                format!(
                    "{},{},{},{}",
                    fixed(r.throttle.unwrap_or(0.0), 6),
                    fixed(r.brake_front.unwrap_or(0.0), 6),
                    fixed(r.brake_rear.unwrap_or(0.0), 6),
                    js::num(round(r.course.unwrap_or(0.0)))
                ),
                "damageCode,gear".into(),
                format!("{},{}", js::num(round(r.damage_code.unwrap_or(0.0))), js::num(round(r.gear.unwrap_or(0.0)))),
            ]);
        }
    }
    let penalties = replay.penalties.as_deref().unwrap_or(&[]);
    let penalties = &penalties[..penalties.len().min(REPLAY_PENALTIES_MAX)];
    if !penalties.is_empty() {
        out.push(REPLAY_PENALTIES_HEADING.into());
        out.push(penalties.len().to_string());
        for p in penalties {
            out.push(format!("{},{},{}", js::num(round(p.time)), js::num(round(p.slot)), js::num(round(p.total_ms))));
        }
    }
    let samples = replay.samples.as_deref().unwrap_or(&[]);
    if !samples.is_empty() {
        out.extend([REPLAY_SAMPLES_HEADING.into(), REPLAY_SAMPLES_VERSION.to_string(), samples.len().to_string()]);
        for p in samples {
            out.push(
                [
                    js::num(round(p.time)),
                    js::num(round(p.number)),
                    fixed(p.ipos[0], 3),
                    fixed(p.ipos[1], 3),
                    fixed(p.ipos[2], 3),
                    fixed(p.angles[0], 4),
                    fixed(p.angles[1], 4),
                    fixed(p.angles[2], 4),
                    fixed(p.steering[0], 3),
                    fixed(p.steering[1], 3),
                    fixed(p.tires[0], 3),
                    fixed(p.tires[1], 3),
                    fixed(p.tires[2], 3),
                    fixed(p.tires[3], 3),
                    fixed(p.throttle, 2),
                    fixed(p.speed, 2),
                ]
                .join(","),
            );
        }
    }
    let crush = replay.crush.as_deref().unwrap_or(&[]);
    if !crush.is_empty() {
        out.extend([REPLAY_CRUSH_HEADING.into(), REPLAY_CRUSH_VERSION.to_string(), crush.len().to_string()]);
        for c in crush {
            out.push(format!("{},{},{}", js::num(round(c.time)), js::num(round(c.car)), fixed(c.share, 4)));
        }
    }
    let parts = replay.parts.as_deref().unwrap_or(&[]);
    if !parts.is_empty() {
        out.extend([REPLAY_PARTS_HEADING.into(), REPLAY_PARTS_VERSION.to_string(), parts.len().to_string()]);
        for p in parts {
            out.push(format!("{},{},{},{}", js::num(round(p.time)), js::num(round(p.number)), p.off & 0xffff, p.hanging & 0xffff));
        }
    }
    format!("{}\r\n", out.join("\r\n"))
}
