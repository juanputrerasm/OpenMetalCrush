//! Ports `src/evo/sit.ts`: the 4x4 Evolution .SIT scene script.
//!
//! Both games share a header and a `*** Course ***` section; the `*** Boxes ***` section differs: v6 (Evo 1) is
//! sequential `Box N of M` label/value records, v7 (Evo 2) a class registry and brace-delimited instances whose
//! every value line names its field in a `// fieldName` comment. An Evo .SIT starts with the word `version` and a
//! number (`is_evo_sit`), which is what tells it from an MTM-family one. Positions are Evo world units on Evo axes
//! (x east, y up, z north); `orient` is (pitch, roll, heading) in radians.

use super::text::{evo_field_line, evo_label, evo_numbers, evo_unquote, split_evo_lines};
use crate::js::{parse_float, parse_int};
use crate::text::{decode_latin1, is_js_whitespace, js_trim};
use serde::Serialize;
use std::collections::BTreeMap;

/// One scene placement. `EvoSitBox`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EvoSitBox {
    pub source_class: String,
    pub schema_version: Option<f64>,
    /// What a child's `parent` refers to: v6 `Box N`, v7 the number in the opening brace.
    pub instance_id: Option<f64>,
    pub bvel: Option<Vec<f64>>,
    pub name: String,
    pub model_name: String,
    pub position: Vec<f64>,
    /// (pitch, roll, heading), radians.
    pub orient: Vec<f64>,
    pub size: Option<Vec<f64>>,
    pub box_type: Option<f64>,
    pub box_flags: Option<f64>,
    pub parent: f64,
    pub time_per_frame: f64,
    pub cast_shadow_on_me: bool,
    /// v7: every labelled field of the instance, verbatim. `None` for v6.
    pub source_fields: Option<BTreeMap<String, String>>,
}

/// One starting-grid vehicle. `EvoSitVehicle`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EvoSitVehicle {
    pub name: String,
    pub position: Vec<f64>,
    pub orient: Vec<f64>,
    pub course_to_follow: f64,
}

/// One course segment. `EvoCourseSegment`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EvoCourseSegment {
    pub start: Vec<f64>,
    pub end: Vec<f64>,
    pub speed_limit: f64,
    pub track_width: f64,
}

/// A course: a run of segments.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct EvoCourse {
    pub segments: Vec<EvoCourseSegment>,
}

/// One point of an object path (4x42.exe 0x4f2840). `EvoPathPoint`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EvoPathPoint {
    pub position: Vec<f64>,
    pub orient: Vec<f64>,
    /// mph.
    pub vel: f64,
    pub time: f64,
    pub pause_time: f64,
    pub segment_flag: f64,
    pub orient_flag: f64,
    pub vel_flag: f64,
    pub follow_terrain_flag: f64,
    pub animation_flag: f64,
    pub light_flag: f64,
    #[serde(rename = "AIFlag")]
    pub ai_flag: f64,
    pub point_wav_name: String,
    pub continuous_wav_name: String,
}

/// An object path. `EvoPath`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EvoPath {
    #[serde(rename = "type")]
    pub path_type: f64,
    pub direction: f64,
    pub cycles: f64,
    pub time: f64,
    pub pause_time_elapsed: f64,
    pub t: f64,
    pub tension: f64,
    pub stop_flag: f64,
    pub collision_type: f64,
    /// The box it moves, counted from 1 (0 for an unused path).
    pub object: f64,
    pub points: Vec<EvoPathPoint>,
}

/// A parsed Evo .SIT. `EvoSit`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EvoSit {
    pub source_name: String,
    pub version: f64,
    /// 1 for Evo 1 (v6), 2 for Evo 2 (v7 and later).
    pub game: u8,
    pub lvl_name: String,
    pub track_name: String,
    pub author: String,
    pub race_type: f64,
    pub ambient_sound: Option<f64>,
    pub track_length: f64,
    pub weather_mask: Option<f64>,
    pub logo_name: String,
    pub boxes: Vec<EvoSitBox>,
    pub vehicles: Vec<EvoSitVehicle>,
    pub courses: Vec<EvoCourse>,
    pub paths: Vec<EvoPath>,
    pub warnings: Vec<String>,
}

const HEADER_LVL_LINE: usize = 2;

fn line(lines: &[String], i: usize) -> &str {
    lines.get(i).map(String::as_str).unwrap_or("")
}

/// `parseInt(x, 10) || 0`.
fn int0(s: &str) -> f64 {
    let n = parse_int(s);
    if n.is_nan() || n == 0.0 { 0.0 } else { n }
}

/// True when the bytes are an Evo scene script rather than an MTM-family one. `isEvoSit`.
pub fn is_evo_sit(bytes: &[u8]) -> bool {
    let head = decode_latin1(&bytes[..bytes.len().min(64)]);
    let lines = super::text::split_text_lines(&head);
    if js_trim(line(&lines, 0)).to_lowercase() != "version" {
        return false;
    }
    let version = parse_int(js_trim(line(&lines, 1)));
    version.is_finite() && (1.0..=99.0).contains(&version)
}

/// v6 is Evo 1, v7 and later Evo 2. `evoGameForSitVersion`.
pub fn evo_game_for_sit_version(version: f64) -> u8 {
    if version >= 7.0 { 2 } else { 1 }
}

/// "Track Race Type" as a name. `evoTrackTypeName`.
pub fn evo_track_type_name(race_type: f64) -> String {
    if race_type == 0.0 || race_type.is_nan() {
        return "UNKNOWN".into();
    }
    if race_type == 2.0 {
        "CIRCUIT".into()
    } else if race_type == 3.0 {
        "RALLY".into()
    } else if race_type == 6.0 {
        "MISSION".into()
    } else {
        format!("TYPE {}", crate::js::number_to_string(race_type))
    }
}

/// Parse a .SIT. `Err` (the message) when the version line is unreadable. `parseEvoSit`.
pub fn parse_evo_sit(bytes: &[u8], source_name: &str) -> Result<EvoSit, String> {
    let lines = split_evo_lines(bytes);
    let version = parse_int(js_trim(line(&lines, 1)));
    if !version.is_finite() {
        return Err(format!("{source_name}: unreadable .SIT version line"));
    }
    let h = parse_header(&lines);
    let mut sit = EvoSit {
        source_name: source_name.into(),
        version,
        game: evo_game_for_sit_version(version),
        lvl_name: js_trim(line(&lines, HEADER_LVL_LINE)).into(),
        track_name: h.track_name,
        author: h.author,
        race_type: h.race_type,
        ambient_sound: h.ambient_sound,
        track_length: h.track_length,
        weather_mask: h.weather_mask,
        logo_name: h.logo_name,
        boxes: Vec::new(),
        vehicles: Vec::new(),
        courses: Vec::new(),
        paths: Vec::new(),
        warnings: Vec::new(),
    };
    let find = |label: &str| lines.iter().position(|l| js_trim(l) == label);
    if let Some(at) = find("*** Boxes ***") {
        let (boxes, warnings) =
            if version >= 7.0 { parse_boxes_v7(&lines, at, source_name) } else { parse_boxes_v6(&lines, at, source_name) };
        sit.boxes = boxes;
        sit.warnings.extend(warnings);
    } else {
        sit.warnings.push(format!("{source_name}: no *** Boxes *** section"));
    }
    if let Some(at) = find("*** Vehicles ***") {
        sit.vehicles = parse_vehicles(&lines, at);
    }
    if let Some(at) = find("*** Course ***") {
        sit.courses = parse_courses(&lines, at);
    }
    if let Some(at) = find("#*** Paths ***") {
        sit.paths = parse_paths(&lines, at);
    }
    Ok(sit)
}

/// `word` (any case when `ci`), whitespace, digits, whitespace, `of`, whitespace, digits, at the start of `s`
/// (`/^Word\s+(\d+)\s+of\s+\d+/`). The first number when it matches. `single` asks single spaces.
fn n_of(s: &str, word: &str, ci: bool, single: bool) -> Option<f64> {
    let head = s.get(..word.len())?;
    if if ci { !head.eq_ignore_ascii_case(word) } else { head != word } {
        return None;
    }
    let mut rest = &s[word.len()..];
    let spaces = |r: &mut &str| -> bool {
        if single {
            if let Some(x) = r.strip_prefix(' ') {
                *r = x;
                return true;
            }
            return false;
        }
        let t = r.trim_start_matches(is_js_whitespace);
        let moved = t.len() < r.len();
        *r = t;
        moved
    };
    let digits = |r: &mut &str| -> Option<f64> {
        let n = r.bytes().take_while(u8::is_ascii_digit).count();
        if n == 0 {
            return None;
        }
        let v = r[..n].parse::<f64>().ok();
        *r = &r[n..];
        v
    };
    if !spaces(&mut rest) {
        return None;
    }
    let first = digits(&mut rest)?;
    if !spaces(&mut rest) {
        return None;
    }
    let of = rest.get(..2)?;
    if if ci { !of.eq_ignore_ascii_case("of") } else { of != "of" } {
        return None;
    }
    rest = &rest[2..];
    if !spaces(&mut rest) {
        return None;
    }
    digits(&mut rest)?;
    Some(first)
}

fn triple(value: &str) -> Vec<f64> {
    let p = evo_numbers(value);
    if p.len() == 3 { p } else { vec![0.0; 3] }
}

fn parse_paths(lines: &[String], start: usize) -> Vec<EvoPath> {
    let mut paths: Vec<EvoPath> = Vec::new();
    let mut in_point = false;
    let int = |v: &str| {
        let n = parse_int(js_trim(v));
        if n.is_finite() { n } else { 0.0 }
    };
    let real = |v: &str| {
        let n = parse_float(js_trim(v));
        if n.is_finite() { n } else { 0.0 }
    };
    let wav = |v: &str| {
        let v = js_trim(v);
        if v.eq_ignore_ascii_case("NULL.WAV") { String::new() } else { v.to_string() }
    };
    let mut i = start + 1;
    while i < lines.len() {
        let label = evo_label(&lines[i]);
        if label.is_empty() || label == "pathCount" {
            if label == "pathCount" {
                i += 1;
            }
            i += 1;
            continue;
        }
        if n_of(label, "Path", false, true).is_some() {
            paths.push(EvoPath {
                path_type: 0.0,
                direction: 0.0,
                cycles: 0.0,
                time: 0.0,
                pause_time_elapsed: 0.0,
                t: 0.0,
                tension: 0.0,
                stop_flag: 0.0,
                collision_type: 0.0,
                object: 0.0,
                points: Vec::new(),
            });
            in_point = false;
            i += 1;
            continue;
        }
        if n_of(label, "Point", false, true).is_some() {
            if let Some(path) = paths.last_mut() {
                path.points.push(EvoPathPoint {
                    position: vec![0.0; 3],
                    orient: vec![0.0; 3],
                    vel: 0.0,
                    time: 0.0,
                    pause_time: 0.0,
                    segment_flag: 0.0,
                    orient_flag: 0.0,
                    vel_flag: 0.0,
                    follow_terrain_flag: 0.0,
                    animation_flag: 0.0,
                    light_flag: 0.0,
                    ai_flag: 0.0,
                    point_wav_name: String::new(),
                    continuous_wav_name: String::new(),
                });
                in_point = true;
            }
            i += 1;
            continue;
        }
        let Some(path) = paths.last_mut() else {
            i += 1;
            continue;
        };
        let value = line(lines, i + 1);
        i += 1;
        if in_point {
            let p = path.points.last_mut().unwrap();
            match label {
                "wPos" => p.position = triple(value),
                "wOrient" => p.orient = triple(value),
                "vel" => p.vel = real(value),
                "time" => p.time = real(value),
                "pauseTime" => p.pause_time = real(value),
                "segmentFlag" => p.segment_flag = int(value),
                "orientFlag" => p.orient_flag = int(value),
                "velFlag" => p.vel_flag = int(value),
                "followTerrainFlag" => p.follow_terrain_flag = int(value),
                "animationFlag" => p.animation_flag = int(value),
                "lightFlag" => p.light_flag = int(value),
                "AIFlag" => p.ai_flag = int(value),
                "pointWavName" => p.point_wav_name = wav(value),
                "continuousWavName" => p.continuous_wav_name = wav(value),
                _ => {}
            }
        } else {
            match label {
                "type" => path.path_type = int(value),
                "direction" => path.direction = int(value),
                "cycles" => path.cycles = int(value),
                "stopFlag" => path.stop_flag = int(value),
                "collisionType" => path.collision_type = int(value),
                "object" => path.object = int(value),
                "time" => path.time = real(value),
                "pauseTimeElapsed" => path.pause_time_elapsed = real(value),
                "t" => path.t = real(value),
                "tension" => path.tension = real(value),
                _ => {}
            }
        }
        i += 1;
    }
    paths
}

fn parse_vehicles(lines: &[String], start: usize) -> Vec<EvoSitVehicle> {
    let declared = int0(js_trim(line(lines, start + 1)));
    let mut vehicles: Vec<BTreeMap<&'static str, String>> = Vec::new();
    let mut i = start + 2;
    while i < lines.len() {
        let trimmed = js_trim(&lines[i]);
        if trimmed.starts_with("***") {
            break;
        }
        if n_of(trimmed, "Vehicle", true, false).is_some() {
            vehicles.push(BTreeMap::new());
            i += 1;
            continue;
        }
        let Some(current) = vehicles.last_mut() else {
            i += 1;
            continue;
        };
        if trimmed.is_empty() {
            i += 1;
            continue;
        }
        let label = evo_label(&lines[i]);
        let value = js_trim(line(lines, i + 1)).to_string();
        let key = match label {
            "staticName" => Some("staticName"),
            "wPos" => Some("wPos"),
            "wOrient" => Some("wOrient"),
            "ap.courseToFollow" => Some("courseToFollow"),
            _ => None,
        };
        if let Some(k) = key {
            current.insert(k, value);
            i += 1;
        }
        i += 1;
    }
    if declared != 0.0 && vehicles.len() as f64 != declared && (vehicles.len() as f64) > declared {
        vehicles.truncate(declared.max(0.0) as usize);
    }
    let get = |v: &BTreeMap<&str, String>, k: &str| v.get(k).cloned().unwrap_or_default();
    vehicles
        .iter()
        .map(|v| {
            let position = evo_numbers(&get(v, "wPos"));
            let orient = evo_numbers(&get(v, "wOrient"));
            EvoSitVehicle {
                name: evo_unquote(&get(v, "staticName")).to_string(),
                position: if position.len() == 3 { position } else { vec![0.0; 3] },
                orient: if orient.len() == 3 { orient } else { vec![0.0; 3] },
                course_to_follow: int0(&get(v, "courseToFollow")),
            }
        })
        .collect()
}

struct Header {
    track_name: String,
    author: String,
    race_type: f64,
    ambient_sound: Option<f64>,
    track_length: f64,
    weather_mask: Option<f64>,
    logo_name: String,
}

fn parse_header(lines: &[String]) -> Header {
    let mut h = Header {
        track_name: String::new(),
        author: String::new(),
        race_type: 0.0,
        ambient_sound: None,
        track_length: 0.0,
        weather_mask: None,
        logo_name: String::new(),
    };
    for i in 0..lines.len().min(40) {
        let label = evo_label(&lines[i]);
        let value = js_trim(line(lines, i + 1));
        match label {
            "Race Track Name" => h.track_name = value.into(),
            "authorName" => h.author = value.into(),
            "Track Logo .BMP file" => h.logo_name = value.into(),
            "Track Race Type" => h.race_type = int0(value),
            "ambient sound,track length,weather mask" => {
                let n = evo_numbers(value);
                h.ambient_sound = n.first().copied();
                h.track_length = n.get(1).copied().unwrap_or(0.0);
                h.weather_mask = n.get(2).copied();
            }
            _ => {}
        }
    }
    h
}

/// A box as read: its class, schema, id and the fields that matter.
struct RawBox {
    source_class: String,
    schema_version: Option<f64>,
    instance_id: Option<f64>,
    fields: BTreeMap<&'static str, String>,
    source_fields: Option<BTreeMap<String, String>>,
}

fn parse_boxes_v6(lines: &[String], start: usize, source_name: &str) -> (Vec<EvoSitBox>, Vec<String>) {
    let mut boxes: Vec<RawBox> = Vec::new();
    let mut warnings = Vec::new();
    let declared = int0(js_trim(line(lines, start + 1)));
    let mut i = start + 2;
    while i < lines.len() {
        let raw = &lines[i];
        let trimmed = js_trim(raw);
        if trimmed.starts_with("***") {
            break;
        }
        if let Some(id) = n_of(trimmed, "Box", true, false) {
            boxes.push(RawBox {
                source_class: "Box".into(),
                schema_version: Some(6.0),
                instance_id: Some(id),
                fields: BTreeMap::new(),
                source_fields: None,
            });
            i += 1;
            continue;
        }
        let Some(current) = boxes.last_mut() else {
            i += 1;
            continue;
        };
        if trimmed.is_empty() {
            i += 1;
            continue;
        }
        let label = evo_label(raw);
        if label.is_empty() {
            i += 1;
            continue;
        }
        let value = js_trim(line(lines, i + 1)).to_string();
        let key = match label {
            "wPos" => Some("wPos"),
            "wOrient" => Some("wOrient"),
            "model" => Some("staticName"),
            "type,flags" => Some("typeFlags"),
            "parent" => Some("parent"),
            "timePerFrame" => Some("timePerFrame"),
            "castShadowOnMe" => Some("castShadowOnMe"),
            "priority" => Some("priority"),
            "bvel" => Some("bvel"),
            _ => None,
        };
        if let Some(k) = key {
            current.fields.insert(k, value);
            i += 1;
        } else if label == "mass" || label == "p,q,r" {
            i += 1;
        } else if label == "sound effect entries" {
            i += 2;
        }
        i += 1;
    }
    if declared != 0.0 && boxes.len() as f64 != declared {
        warnings.push(format!(
            "{source_name}: .SIT declares {} boxes, read {}",
            crate::js::number_to_string(declared),
            boxes.len()
        ));
    }
    (boxes.into_iter().map(normalize_box).collect(), warnings)
}

/// `/^\{\s*(\d+)\s+(\w+)/`: the instance number and class.
fn opening(s: &str) -> Option<(f64, String)> {
    let rest = s.strip_prefix('{')?.trim_start_matches(is_js_whitespace);
    let n = rest.bytes().take_while(u8::is_ascii_digit).count();
    if n == 0 {
        return None;
    }
    let id = rest[..n].parse::<f64>().ok()?;
    let after = &rest[n..];
    let tail = after.trim_start_matches(is_js_whitespace);
    if tail.len() == after.len() {
        return None;
    }
    let w = tail.bytes().take_while(|b| b.is_ascii_alphanumeric() || *b == b'_').count();
    if w == 0 {
        return None;
    }
    Some((id, tail[..w].to_string()))
}

fn parse_boxes_v7(lines: &[String], start: usize, source_name: &str) -> (Vec<EvoSitBox>, Vec<String>) {
    let mut boxes: Vec<RawBox> = Vec::new();
    let mut warnings = Vec::new();
    let mut registry: BTreeMap<String, f64> = BTreeMap::new();
    let mut declared = 0.0;
    let mut data_at = None;
    let mut i = start + 1;
    while i < lines.len() {
        let trimmed = js_trim(&lines[i]);
        if trimmed == "// boxTypeList" {
            let count = int0(js_trim(line(lines, i + 1)));
            let count = if count > 0.0 { (count as usize).min(lines.len()) } else { 0 };
            for t in 0..count {
                let entry = js_trim(line(lines, i + 2 + t));
                let parts: Vec<&str> = entry.split(is_js_whitespace).filter(|p| !p.is_empty()).collect();
                let parts = if parts.is_empty() { vec![""] } else { parts };
                if parts.len() >= 2 {
                    registry.insert(parts[0].to_string(), int0(parts[1]));
                }
            }
            i += 1 + count;
        } else if trimmed == "// boxCount" {
            declared = int0(js_trim(line(lines, i + 1)));
            i += 1;
        } else if trimmed == "// Box data list" {
            data_at = Some(i + 1);
            break;
        }
        i += 1;
    }
    let Some(data_at) = data_at else {
        warnings.push(format!("{source_name}: v7 .SIT has no \"// Box data list\""));
        return (Vec::new(), warnings);
    };
    let mut i = data_at;
    while i < lines.len() {
        let trimmed = js_trim(&lines[i]);
        if trimmed.starts_with("***") {
            break;
        }
        if !trimmed.starts_with('{') {
            i += 1;
            continue;
        }
        let open = opening(trimmed);
        let source_class = open.as_ref().map(|o| o.1.clone()).unwrap_or_else(|| "unknown".into());
        let mut b = RawBox {
            schema_version: registry.get(&source_class).copied(),
            instance_id: Some(open.as_ref().map(|o| o.0).unwrap_or((boxes.len() + 1) as f64)),
            source_class,
            fields: BTreeMap::new(),
            source_fields: Some(BTreeMap::new()),
        };
        i += 1;
        let mut closed = false;
        while i < lines.len() {
            let l = &lines[i];
            if js_trim(l).starts_with('}') {
                closed = true;
                break;
            }
            let (value, field) = evo_field_line(l);
            if let Some(field) = field {
                if field != "__proto__" {
                    b.source_fields.as_mut().unwrap().insert(field.to_string(), value.to_string());
                }
                let key = match field {
                    "staticName" => Some(("staticName", evo_unquote(value))),
                    "name" => Some(("name", evo_unquote(value))),
                    "wPos" => Some(("wPos", value)),
                    "wOrient" => Some(("wOrient", value)),
                    "size" => Some(("size", value)),
                    "parent" => Some(("parent", value)),
                    "timePerFrame" => Some(("timePerFrame", value)),
                    "castShadowOnMe" => Some(("castShadowOnMe", value)),
                    "priority" => Some(("priority", value)),
                    "trainVelocity" => Some(("bvel", value)),
                    _ => None,
                };
                if let Some((k, v)) = key {
                    b.fields.insert(k, v.to_string());
                }
            }
            i += 1;
        }
        if !closed {
            warnings.push(format!("{source_name}: unterminated {} instance at line {i}", b.source_class));
            break;
        }
        boxes.push(b);
        i += 1;
    }
    if declared != 0.0 && boxes.len() as f64 != declared {
        warnings.push(format!(
            "{source_name}: .SIT declares {} boxes, read {}",
            crate::js::number_to_string(declared),
            boxes.len()
        ));
    }
    (boxes.into_iter().map(normalize_box).collect(), warnings)
}

fn normalize_box(b: RawBox) -> EvoSitBox {
    let get = |k: &str| b.fields.get(k).map(String::as_str);
    let position = evo_numbers(get("wPos").unwrap_or(""));
    let orient = evo_numbers(get("wOrient").unwrap_or(""));
    let size = evo_numbers(get("size").unwrap_or(""));
    let tf = evo_numbers(get("typeFlags").unwrap_or(""));
    let bvel = evo_numbers(get("bvel").unwrap_or(""));
    let tpf = parse_float(get("timePerFrame").unwrap_or("0"));
    EvoSitBox {
        source_class: b.source_class.clone(),
        schema_version: b.schema_version,
        instance_id: b.instance_id,
        bvel: (bvel.len() == 3).then_some(bvel),
        name: get("name").unwrap_or("").to_string(),
        model_name: js_trim(get("staticName").unwrap_or("")).to_string(),
        position: if position.len() == 3 { position } else { vec![0.0; 3] },
        orient: if orient.len() == 3 { orient } else { vec![0.0; 3] },
        size: (size.len() == 3).then_some(size),
        box_type: tf.first().copied(),
        box_flags: tf.get(1).copied(),
        parent: int0(get("parent").unwrap_or("0")),
        time_per_frame: if tpf.is_nan() || tpf == 0.0 { 0.0 } else { tpf },
        cast_shadow_on_me: js_trim(get("castShadowOnMe").unwrap_or("0")) != "0",
        source_fields: b.source_fields.clone(),
    }
}

fn parse_courses(lines: &[String], start: usize) -> Vec<EvoCourse> {
    let mut courses: Vec<EvoCourse> = Vec::new();
    let mut previous = f64::INFINITY;
    for i in start + 1..lines.len() {
        let trimmed = js_trim(&lines[i]);
        if trimmed.starts_with("*** ") {
            break;
        }
        // `/^\*{5,}\s*(\d+)$/`
        let stars = trimmed.bytes().take_while(|&b| b == b'*').count();
        if stars < 5 {
            continue;
        }
        let digits = trimmed[stars..].trim_start_matches(is_js_whitespace);
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let index: f64 = digits.parse().unwrap_or(f64::NAN);
        if courses.is_empty() || index <= previous {
            courses.push(EvoCourse { segments: Vec::new() });
        }
        previous = index;
        let mut seg = EvoCourseSegment { start: vec![0.0; 3], end: vec![0.0; 3], speed_limit: 0.0, track_width: 0.0 };
        let mut j = i + 1;
        while j < (i + 12).min(lines.len()) {
            let label = evo_label(&lines[j]);
            let value = line(lines, j + 1);
            if label == "cstart" {
                seg.start = triple(value);
                j += 1;
            } else if label == "cend" {
                seg.end = triple(value);
                j += 1;
            } else if label == "cSpeedLimit,cTrackWidth" {
                let n = evo_numbers(value);
                seg.speed_limit = n.first().copied().unwrap_or(0.0);
                seg.track_width = n.get(1).copied().unwrap_or(0.0);
                break;
            }
            j += 1;
        }
        courses.last_mut().unwrap().segments.push(seg);
    }
    courses.retain(|c| !c.segments.is_empty());
    courses
}
