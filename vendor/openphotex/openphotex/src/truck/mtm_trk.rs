//! Ports `src/truck/mtm-trk.ts`: the Monster Truck Madness truck manifest (.TRK) of MTM1, MTM2 and the Community
//! Patch "MTM2.1" form, and MTM2.2, which adds a frame with destructible parts, flags, engine sounds and axle entries
//! after the classic truck (`tr2`). Its earlier form, a .TR2, has the same entries among the classic ones, so all are
//! found by label.
//!
//! It is an assembly manifest: model names, the four static wheel centres, the scrape hull, axle-bar and driveshaft
//! layout, lights and sounds, as label/value line pairs. It holds no mass, spring rate, gearing or even a tire
//! radius. Units are feet; axes are x lateral (+ right), y up, z longitudinal (+ forward).
//!
//! - MTM2: "MTM2 truckName" or "MTM2.1 truckName" header, then the truck name, unlabelled.
//! - MTM1: no header; it opens with the bare "truckName" label, then the name. It stores full model file names
//!   ("bigfoot.bin") where MTM2 stores stems ("bigfoot").
//!
//! Wheel anchors are three ".x"/".y"/".z" label/value pairs each ("faxle.rtire.static_bpos.x"). Any label of that
//! shape is gathered as an anchor, so the four wheels need no special case. See docs/TRUCKS.md.

use super::tr2::{
    engine_sound_of, is_axle_key, is_flag_key, is_part_key, is_tr2_name, read_flag_key, read_part_key, MtmEngineSounds, MtmTrkAxles,
    MtmTrkFlag, MtmTrkPart,
    MTM_MAX_FLAGS, MTM_MAX_PARTS,
};
use super::common::{axis_label, js_parse_float, js_parse_int, or_zero, set_axis, Record, Vec3};
use std::collections::BTreeMap;

/// `MtmTrkDialect`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub enum MtmTrkDialect {
    #[serde(rename = "MTM1")]
    Mtm1,
    #[serde(rename = "MTM2")]
    Mtm2,
    #[serde(rename = "MTM2.1")]
    Mtm21,
    #[serde(rename = "MTM2.2")]
    Mtm22,
}

/// One light. `MtmTrkLight`.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MtmTrkLight {
    pub index: f64,
    /// BinEdit's Truck.h enumerates 0 headlight, 1 brake, 3 roof, 4 special, 5 backup. Matched by the "type" prefix.
    #[serde(rename = "type")]
    pub light_type: Option<f64>,
    pub pos: Option<Vec3>,
    /// The fourth "body axis pos" value; `Some(None)` when the line has only three (TS `null`), `None` when unread.
    pub bitmap_radius: Option<Option<f64>>,
    pub heading: Option<f64>,
    pub pitch: Option<f64>,
    pub spin_speed: Option<f64>,
    pub cone_length: Option<f64>,
    pub cone_base_radius: Option<f64>,
    pub cone_rim_radius: Option<f64>,
    pub cone_texture: Option<String>,
    pub source_bitmap: Option<String>,
    pub ms_on: Option<f64>,
    pub ms_off: Option<f64>,
    /// Property labels exactly as written, for each property read.
    pub property_labels: Vec<String>,
}

/// The MTM2.1 three-value form: front axle, rear axle and middle bar heights.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SuperiorAxlebarOffset {
    pub front_axle_y: f64,
    pub rear_axle_y: f64,
    pub middle_y: f64,
}

/// `MtmTrk`.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MtmTrk {
    pub dialect: MtmTrkDialect,
    /// The header line as written ("MTM2 truckName"), or `None` for headerless MTM1.
    pub header: Option<String>,
    pub truck_name: String,
    /// "truckModelBaseName" (MTM2 stem) or "truckModelName" (MTM1 file name).
    pub truck_model_base_name: Option<String>,
    /// MTM2.2: the frame, which the parts go around; `None` when not named, and then the body above is the frame
    /// (`frame_model_name`).
    pub truck_frame_model_base_name: Option<String>,
    /// "tireModelBaseName" or "tireModelName".
    pub tire_model_base_name: Option<String>,
    pub axle_model_name: Option<String>,
    pub shock_texture_name: Option<String>,
    pub bar_texture_name: Option<String>,
    pub axlebar_offset: Option<Vec3>,
    pub superior_axlebar_offset: Option<SuperiorAxlebarOffset>,
    pub driveshaft_pos: Option<Vec3>,
    /// Every "<key>.x/.y/.z" group, keyed by <key>; the four wheels are "faxle.rtire.static_bpos" etc.
    pub wheel_anchors: Record<Vec3>,
    pub scrape_points: Vec<Vec3>,
    pub instrument_cluster: Option<String>,
    pub wave_files: Vec<String>,
    pub number_of_lights: Option<f64>,
    pub lights: Vec<MtmTrkLight>,
    /// Community Patch 4's custom 3D cockpit: the .CPT a truck names with its last two non-blank lines, `COCKPIT`
    /// then `<name>.CPT` (5..31 characters, no \ / or :), or `None` (OpenMTM2 docs/CP4_EXE_ANALYSIS.md 6).
    pub cockpit: Option<String>,
    /// MTM2.2: the destructible parts, in file order, at most `MTM_MAX_PARTS`; empty in every other dialect.
    pub parts: Vec<MtmTrkPart>,
    /// MTM2.2: how many parts past `MTM_MAX_PARTS` the file names, which are not read.
    pub parts_ignored: usize,
    /// MTM2.2: the flags, in file order, at most `MTM_MAX_FLAGS`; empty in every other dialect.
    pub flags: Vec<MtmTrkFlag>,
    /// MTM2.2: how many flags past `MTM_MAX_FLAGS` the file names, which are not read.
    pub flags_ignored: usize,
    /// MTM2.2: the truck's own engine sounds; all `None` in every other dialect.
    pub engine_sounds: MtmEngineSounds,
    /// Community Patch 4's axle entries, read under any MTM2 header; `None` when the file has none.
    pub axles: Option<MtmTrkAxles>,
    /// Any other label/value pair, verbatim, last occurrence wins.
    pub unknown_fields: Record<String>,
}

/// The four wheel anchor keys: front pair first, right before left, as the TRK lists them. `MTM_WHEEL_KEYS`.
pub const MTM_WHEEL_KEYS: [&str; 4] =
    ["faxle.rtire.static_bpos", "faxle.ltire.static_bpos", "raxle.rtire.static_bpos", "raxle.ltire.static_bpos"];

/// The .CPT named by a TRK's last two non-blank lines, `COCKPIT` then the file name, or `None`. `mtmTrkCockpit`.
pub fn mtm_trk_cockpit<S: AsRef<str>>(lines: &[S]) -> Option<String> {
    let kept: Vec<&str> =
        lines.iter().map(|l| crate::text::js_trim(l.as_ref())).filter(|l| !l.is_empty()).collect();
    if kept.len() < 2 || kept[kept.len() - 2].to_uppercase() != "COCKPIT" {
        return None;
    }
    let name = kept[kept.len() - 1];
    let len = name.encode_utf16().count();
    ((5..=31).contains(&len) && !name.contains(['\\', '/', ':'])).then(|| name.to_string())
}

/// The digits of a `/^Light (\d+) /` label and the length of that prefix.
fn light_label(label: &str) -> Option<(&str, usize)> {
    let rest = label.strip_prefix("Light ")?;
    let n = rest.bytes().take_while(u8::is_ascii_digit).count();
    (n > 0 && rest.as_bytes().get(n) == Some(&b' ')).then(|| (&rest[..n], 6 + n + 1))
}

/// Parse an MTM1/MTM2 TRK already split by `truck_manifest_lines`. `parseMtmTrkLines`.
///
/// Any line set that is not an MTM2 header is read as MTM1, the headerless dialect; use `detectTruckManifest`
/// first to refuse Evo and CPR manifests.
///
/// The header decides MTM2.2, in a `.TRK` and in a `.TR2`. `source_name` is only for refusing a `.TR2` with another
/// header, which is an error.
pub fn parse_mtm_trk_lines<S: AsRef<str>>(input: &[S], source_name: Option<&str>) -> Result<MtmTrk, String> {
    let all: Vec<&str> = input.iter().map(AsRef::as_ref).collect();
    let header_line = all.first().copied().unwrap_or("");
    let upper_header = header_line.to_uppercase();
    let is_mtm2 = upper_header.starts_with("MTM2");
    let is_mtm22 = upper_header.starts_with("MTM2.2");
    if let Some(name) = source_name.filter(|n| is_tr2_name(n) && !is_mtm22) {
        let head: String = header_line.chars().take(40).collect();
        return Err(format!("{name}: a .TR2 must open with an \"MTM2.2\" header, not \"{head}\"."));
    }
    let is_mtm1 = !is_mtm2 && upper_header.starts_with("TRUCKNAME");
    let mut lines: &[&str] = &all;
    if is_mtm2 || is_mtm1 {
        lines = lines.get(1..).unwrap_or(&[]);
    }
    let truck_name = lines.first().copied().unwrap_or("").to_string();
    lines = lines.get(1..).unwrap_or(&[]);

    let mut trk = MtmTrk {
        dialect: if is_mtm1 {
            MtmTrkDialect::Mtm1
        } else if is_mtm22 {
            MtmTrkDialect::Mtm22
        } else if upper_header.starts_with("MTM2.1") {
            MtmTrkDialect::Mtm21
        } else {
            MtmTrkDialect::Mtm2
        },
        header: is_mtm2.then(|| header_line.to_string()),
        truck_name,
        truck_model_base_name: None,
        truck_frame_model_base_name: None,
        tire_model_base_name: None,
        axle_model_name: None,
        shock_texture_name: None,
        bar_texture_name: None,
        axlebar_offset: None,
        superior_axlebar_offset: None,
        driveshaft_pos: None,
        wheel_anchors: Record::default(),
        scrape_points: Vec::new(),
        instrument_cluster: None,
        wave_files: Vec::new(),
        number_of_lights: None,
        lights: Vec::new(),
        cockpit: mtm_trk_cockpit(&all),
        parts: Vec::new(),
        parts_ignored: 0,
        flags: Vec::new(),
        flags_ignored: 0,
        engine_sounds: MtmEngineSounds::default(),
        axles: None,
        unknown_fields: Record::default(),
    };
    // Keyed by the index's bits: a positive number's bits order as the number does, as the TS array of lights does.
    let mut lights: BTreeMap<u64, MtmTrkLight> = BTreeMap::new();
    let mut partial: Record<Vec3> = Record::default();

    // The open part block, until a label that is not a part key ends it. A part past the 16th is read and dropped.
    let mut in_block = false;
    let mut extra: Option<MtmTrkPart> = None;
    // The open flag block, likewise.
    let mut in_flag = false;
    let mut extra_flag: Option<MtmTrkFlag> = None;
    let mut sounds_read = [false; 5];

    let mut i = 0;
    while i < lines.len() {
        let label = lines[i];
        let value = lines.get(i + 1).copied().unwrap_or("");
        if is_mtm22 {
            if label == "truckPartModelBaseName" {
                in_block = true;
                in_flag = false;
                if trk.parts.len() < MTM_MAX_PARTS {
                    trk.parts.push(MtmTrkPart::new(value));
                } else {
                    trk.parts_ignored += 1;
                    extra = Some(MtmTrkPart::new(value));
                }
                i += 2;
                continue;
            }
            if !is_part_key(label) {
                in_block = false;
            } else if let Some(part) = extra.as_mut().or(trk.parts.last_mut()).filter(|_| in_block) {
                if read_part_key(part, label, value) {
                    i += 2;
                    continue;
                }
            }
            if label == "truckFlagTextureName" {
                in_flag = true;
                if trk.flags.len() < MTM_MAX_FLAGS {
                    trk.flags.push(MtmTrkFlag::new(value));
                } else {
                    trk.flags_ignored += 1;
                    extra_flag = Some(MtmTrkFlag::new(value));
                }
                i += 2;
                continue;
            }
            if !is_flag_key(label) {
                in_flag = false;
            } else if let Some(flag) = extra_flag.as_mut().or(trk.flags.last_mut()).filter(|_| in_flag) {
                if read_flag_key(flag, label, value) {
                    i += 2;
                    continue;
                }
            }
            if let Some(sound) = engine_sound_of(label) {
                // Of a label that is repeated the first counts.
                if !std::mem::replace(&mut sounds_read[sound], true) {
                    trk.engine_sounds.set(sound, value);
                }
                i += 2;
                continue;
            }
            if label == "truckFrameModelBaseName" {
                trk.truck_frame_model_base_name = Some(value.to_string());
                i += 2;
                continue;
            }
        }
        if is_mtm2 && is_axle_key(label) {
            trk.axles.get_or_insert_with(MtmTrkAxles::default).read(label, value);
            i += 2;
            continue;
        }
        let owned = || Some(value.to_string());
        match label {
            "truckModelBaseName" | "truckModelName" => trk.truck_model_base_name = owned(),
            "tireModelBaseName" | "tireModelName" => trk.tire_model_base_name = owned(),
            "axleModelName" => trk.axle_model_name = owned(),
            "shockTextureName" => trk.shock_texture_name = owned(),
            "barTextureName" => trk.bar_texture_name = owned(),
            "axlebarOffset" => trk.axlebar_offset = Some(vec3(value)),
            "superiorAxlebarOffset" => {
                let parts: Vec<&str> = value.split(',').collect();
                let at = |k: usize| float(Some(parts.get(k).copied().unwrap_or("0")));
                trk.superior_axlebar_offset =
                    Some(SuperiorAxlebarOffset { front_axle_y: at(0), rear_axle_y: at(1), middle_y: at(2) });
            }
            "driveshaftPos" => trk.driveshaft_pos = Some(vec3(value)),
            "Instrument Cluster" => trk.instrument_cluster = owned(),
            "Wave File" => {
                trk.wave_files.push(value.to_string());
                i += 1;
                while i + 1 < lines.len() && !is_mtm_trk_label(lines[i + 1], is_mtm2, is_mtm22) {
                    i += 1;
                    trk.wave_files.push(lines[i].to_string());
                }
                i += 1;
                continue;
            }
            "Number of Lights" => trk.number_of_lights = Some(or_zero(js_parse_int(value))),
            _ if label.starts_with("Scrape point ") => trk.scrape_points.push(vec3(value)),
            _ => {
                if let Some((digits, prefix)) = light_label(label) {
                    let index = js_parse_int(digits);
                    let light =
                        lights.entry(index.to_bits()).or_insert_with(|| MtmTrkLight { index, ..Default::default() });
                    let property = crate::text::js_trim(&label[prefix..]);
                    light.property_labels.push(property.to_string());
                    read_light_property(light, property, value);
                } else if let Some((key, axis)) = axis_label(label) {
                    let mut current = partial.get(key).copied().unwrap_or_default();
                    set_axis(&mut current, axis, float(Some(value)));
                    partial.set(key, current);
                } else {
                    trk.unknown_fields.set(label, value.to_string());
                }
            }
        }
        i += 2;
    }

    for (key, vec) in partial.0 {
        trk.wheel_anchors.set(&key, vec);
    }
    trk.lights = lights.into_values().collect();
    Ok(trk)
}

fn read_light_property(light: &mut MtmTrkLight, property: &str, value: &str) {
    if property.starts_with("body axis pos") {
        let parts: Vec<f64> = value.split(',').map(|v| float(Some(v))).collect();
        let at = |k: usize| parts.get(k).copied();
        light.pos = Some(Vec3 { x: at(0).unwrap_or(0.0), y: at(1).unwrap_or(0.0), z: at(2).unwrap_or(0.0) });
        light.bitmap_radius = Some(at(3));
    } else if property.starts_with("type") {
        light.light_type = Some(or_zero(js_parse_int(value)));
    } else if property.starts_with("heading") {
        let parts: Vec<f64> = value.split(',').map(|v| float(Some(v))).collect();
        let at = |k: usize| parts.get(k).copied().unwrap_or(0.0);
        light.heading = Some(at(0));
        light.pitch = Some(at(1));
        light.spin_speed = Some(at(2));
    } else if property.starts_with("cone:") {
        let parts: Vec<&str> = value.split(',').collect();
        light.cone_length = Some(float(parts.first().copied()));
        light.cone_base_radius = Some(float(parts.get(1).copied()));
        light.cone_rim_radius = Some(float(parts.get(2).copied()));
        light.cone_texture = Some(crate::text::js_trim(parts.get(3).copied().unwrap_or("")).to_string());
    } else if property.starts_with("source:") {
        light.source_bitmap = Some(crate::text::js_trim(value).to_string());
    } else if property.starts_with("ms on") {
        let parts: Vec<f64> = value.split(',').map(|v| or_zero(js_parse_int(v))).collect();
        light.ms_on = parts.first().copied();
        light.ms_off = parts.get(1).copied();
    }
}

/// The labels that end a "Wave File" run; the frame's, the flags' and the engine sounds' only do in MTM2.2.
fn is_mtm_trk_label(line: &str, is_mtm2: bool, is_mtm22: bool) -> bool {
    if is_mtm2 && is_axle_key(line) {
        return true;
    }
    if is_mtm22 && (matches!(line, "truckFrameModelBaseName" | "truckFlagTextureName" | "flagPos" | "flagPole" | "flagSize" | "flagPart") || engine_sound_of(line).is_some()) {
        return true;
    }
    matches!(
        line,
        "truckModelBaseName"
            | "truckModelName"
            | "tireModelBaseName"
            | "tireModelName"
            | "axleModelName"
            | "shockTextureName"
            | "barTextureName"
            | "axlebarOffset"
            | "superiorAxlebarOffset"
            | "driveshaftPos"
            | "Instrument Cluster"
            | "Wave File"
            | "Number of Lights"
            | "truckPartModelBaseName"
    ) || line.starts_with("Scrape point ")
        || light_label(line).is_some()
        || axis_label(line).is_some()
}

/// `parseFloat(v) || 0`: NaN and -0 become 0, as every copy of this reader has always read them.
fn float(value: Option<&str>) -> f64 {
    or_zero(js_parse_float(value.unwrap_or("")))
}

fn vec3(value: &str) -> Vec3 {
    let parts: Vec<&str> = value.split(',').collect();
    let at = |k: usize| float(Some(parts.get(k).copied().unwrap_or("0")));
    Vec3 { x: at(0), y: at(1), z: at(2) }
}
