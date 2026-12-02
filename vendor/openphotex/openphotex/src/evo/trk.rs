//! Ports `src/evo/trk.ts`: 4x4 Evolution vehicle manifests, TRK version 6 (Evo 1) and version 7 (Evo 2).
//!
//! The same line-oriented label/value text MTM2 uses, with a "version" / 6|7 header instead of an "MTM2" one, and
//! three differences that matter to a reader:
//!
//! - Wheel anchors are ONE vec3 line ("faxle.rtire.static_bpos" -> "+2.385,-0.700,+5.360"); MTM2 splits the same
//!   data into three ".x"/".y"/".z" label/value pairs.
//! - Models are .SMF, not .BIN, and the manifest names bare stems ("trblaz", "TrailBlazer").
//! - Several fields are counted lists: a "<label>[]" line followed by N bare value lines. Where the count lives in
//!   an earlier field it is used; "sc[].pt" has no count anywhere, so its run is read until a line stops looking
//!   like a vec3. "xm.gear_ratio[]" carries a trailing gear-name comment, so list labels are matched on everything
//!   up to the "[]".
//!
//! Evo has no axle model, axle bars, driveshaft or instrument cluster: axleModelName is "NULL.BIN" and
//! barTextureName "NULL.RAW" in all 271 stock manifests. Positions are in feet, the unit MTM2 uses. Absent fields
//! are `None`, and paint swatch channels are not rounded.

use crate::js;
use crate::text::js_trim;
pub use crate::truck::common::truck_manifest_lines;
use crate::truck::common::{Record, Vec3};
use serde::ser::{Serialize, Serializer};

/// One light. `EvoTrkLight`.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EvoTrkLight {
    pub index: f64,
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub light_type: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pos: Option<Vec3>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bitmap_radius: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub heading: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pitch: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spin_speed: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cone_length: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cone_base_radius: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cone_rim_radius: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cone_texture: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_bitmap: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ms_on: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ms_off: Option<f64>,
}

/// A paint scheme: an HSV shift, the RGB swatch the Evo garage shows for it, and a decal texture ("NULL" in every
/// stock entry). `EvoTrkColor`.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EvoTrkColor {
    pub hue: f64,
    pub saturation: f64,
    pub brightness: f64,
    /// Swatch channels as written (not rounded or clamped).
    pub red: f64,
    pub green: f64,
    pub blue: f64,
    pub texture_name: String,
}

/// Any value in `specs`: a number, a number tuple, text, or a counted numeric list. `EvoTrkSpec`.
#[derive(Clone, Debug, PartialEq)]
pub enum EvoTrkSpec {
    Number(f64),
    Numbers(Vec<f64>),
    Text(String),
}

impl Serialize for EvoTrkSpec {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            EvoTrkSpec::Number(n) => n.serialize(s),
            EvoTrkSpec::Numbers(v) => v.serialize(s),
            EvoTrkSpec::Text(t) => t.serialize(s),
        }
    }
}

impl EvoTrkSpec {
    /// `Number(spec)`: an array converts through its `join(",")` text, as JavaScript does.
    fn to_number(&self) -> f64 {
        match self {
            EvoTrkSpec::Number(n) => *n,
            EvoTrkSpec::Text(t) => js::number(t),
            EvoTrkSpec::Numbers(v) => {
                js::number(&v.iter().map(|&n| js::number_to_string(n)).collect::<Vec<_>>().join(","))
            }
        }
    }
}

/// `EvoTrk`.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EvoTrk {
    pub source_name: String,
    /// 6 or 7.
    pub version: f64,
    /// 1 for 4x4 Evolution, 2 for 4x4 Evolution 2.
    pub game: u8,
    pub truck_name: String,
    pub truck_model_base_name: Option<String>,
    pub tire_model_base_name: Option<String>,
    pub axle_model_name: Option<String>,
    pub shock_texture_name: Option<String>,
    pub bar_texture_name: Option<String>,
    pub axlebar_offset: Option<Vec3>,
    pub driveshaft_pos: Option<Vec3>,
    /// Keyed by the manifest labels in `EVO_WHEEL_KEYS`.
    pub wheel_anchors: Record<Vec3>,
    pub scrape_points: Vec<Vec3>,
    pub instrument_cluster: Option<String>,
    pub number_of_lights: Option<f64>,
    pub lights: Vec<EvoTrkLight>,
    pub colors: Vec<EvoTrkColor>,
    pub stock_parts: Vec<String>,
    pub wave_files: Vec<String>,
    /// Every other label/value pair: scalars as numbers, comma tuples as number arrays, text as text (truckMake,
    /// truckModel, truckClass and teamRequirement always stay text). Counted numeric lists are stored under their
    /// "<name>[]" label.
    pub specs: Record<EvoTrkSpec>,
    pub signature: String,
    /// The raw value line of each scalar label/value pair, including the named fields above.
    pub raw_values: Record<String>,
    /// Scalar labels and counted-list labels ("<name>[]") in file order, repeats included.
    pub field_order: Vec<String>,
}

/// The counted lists and the field holding each one's count.
const COUNTED_LISTS: [(&str, &str); 5] = [
    ("xm.gear_ratio[]", "xm.maxGear"),
    ("xm.gearInertia[]", "xm.maxGear"),
    ("eng.torqueTable[]", "eng.torqueTableCount"),
    ("stockPartList[]", "numStockParts"),
    ("colorList[]", "numColors"),
];

/// The properties every plain JavaScript object inherits. The TS looks list labels up in a plain object, so a label
/// with one of these names finds a function, which reads as a list of 0 values.
const OBJECT_PROTOTYPE: [&str; 12] = [
    "constructor", "__defineGetter__", "__defineSetter__", "hasOwnProperty", "__lookupGetter__", "__lookupSetter__",
    "isPrototypeOf", "propertyIsEnumerable", "toString", "valueOf", "__proto__", "toLocaleString",
];

/// The four wheel-anchor labels, front right, front left, rear right, rear left. `EVO_WHEEL_KEYS`.
pub const EVO_WHEEL_KEYS: [&str; 4] =
    ["faxle.rtire.static_bpos", "faxle.ltire.static_bpos", "raxle.rtire.static_bpos", "raxle.ltire.static_bpos"];

const NAMED_STRINGS: [&str; 5] =
    ["truckModelBaseName", "tireModelBaseName", "axleModelName", "shockTextureName", "barTextureName"];
const TEXT_SPECS: [&str; 4] = ["truckMake", "truckModel", "truckClass", "teamRequirement"];

/// The game of a version header value, or `None` (`parseInt(...) in EVO_VERSIONS`).
fn evo_game(version: f64) -> Option<u8> {
    if version == 6.0 {
        Some(1)
    } else if version == 7.0 {
        Some(2)
    } else {
        None
    }
}

/// True when these lines open with the Evo "version" / 6|7 pair rather than an MTM header. `isEvoTrkLines`.
pub fn is_evo_trk_lines<S: AsRef<str>>(lines: &[S]) -> bool {
    let line = |i: usize| lines.get(i).map(AsRef::as_ref).unwrap_or("");
    js_trim(line(0)).to_lowercase() == "version" && evo_game(js::parse_int(line(1))).is_some()
}

/// True when these bytes are an Evo TRK. `isEvoTrk`.
pub fn is_evo_trk(bytes: &[u8]) -> bool {
    is_evo_trk_lines(&truck_manifest_lines(&bytes[..bytes.len().min(64)]))
}

/// Parse an Evo TRK. `parseEvoTrk`. Fails, with the TS error's message, when the bytes are not an Evo manifest.
pub fn parse_evo_trk(bytes: &[u8], source_name: &str) -> Result<EvoTrk, String> {
    parse_evo_trk_lines(&truck_manifest_lines(bytes), source_name)
}

/// Parse an Evo TRK already split by `truck_manifest_lines`. `parseEvoTrkLines`.
pub fn parse_evo_trk_lines<S: AsRef<str>>(input: &[S], source_name: &str) -> Result<EvoTrk, String> {
    if !is_evo_trk_lines(input) {
        return Err(format!("{source_name}: not an Evo TRK (expected a \"version\" header of 6 or 7)"));
    }
    let lines: Vec<&str> = input.iter().map(AsRef::as_ref).collect();
    let version = js::parse_int(lines[1]);
    let mut trk = EvoTrk {
        source_name: source_name.to_string(),
        version,
        game: evo_game(version).unwrap_or(1),
        truck_name: String::new(),
        truck_model_base_name: None,
        tire_model_base_name: None,
        axle_model_name: None,
        shock_texture_name: None,
        bar_texture_name: None,
        axlebar_offset: None,
        driveshaft_pos: None,
        wheel_anchors: Record::default(),
        scrape_points: Vec::new(),
        instrument_cluster: None,
        number_of_lights: None,
        lights: Vec::new(),
        colors: Vec::new(),
        stock_parts: Vec::new(),
        wave_files: Vec::new(),
        specs: Record::default(),
        signature: String::new(),
        raw_values: Record::default(),
        field_order: Vec::new(),
    };
    let mut lights: Vec<Option<EvoTrkLight>> = Vec::new();

    let mut i = 2;
    while i < lines.len() {
        let label = lines[i];
        if let Some(rest) = label.strip_prefix("signature:") {
            trk.signature = js_trim(rest.split("//").next().unwrap_or("")).to_string();
            i += 1;
            continue;
        }

        if label == "sc[].pt" {
            while i + 1 < lines.len() && is_vec3(lines[i + 1]) {
                i += 1;
                trk.scrape_points.push(vec3(lines[i]));
            }
            i += 1;
            continue;
        }

        let list_label = match label.find("[]") {
            Some(at) => &label[..at + 2],
            None => label,
        };
        let count_field = COUNTED_LISTS.iter().find(|(l, _)| *l == list_label).map(|(_, f)| *f);
        if count_field.is_some() || OBJECT_PROTOTYPE.contains(&list_label) {
            let count = match count_field {
                Some(field) => trk.specs.get(field).map_or(f64::NAN, EvoTrkSpec::to_number),
                None => f64::NAN,
            };
            let count = js::or_zero(count).trunc().max(0.0);
            let start = (i + 1).min(lines.len());
            let end = if count >= (lines.len() - start) as f64 { lines.len() } else { start + count as usize };
            let values = &lines[start..end];
            i += values.len();
            trk.field_order.push(list_label.to_string());
            if list_label == "colorList[]" {
                trk.colors = values.iter().map(|v| color_entry(v)).collect();
            } else if list_label == "stockPartList[]" {
                trk.stock_parts = values.iter().map(|v| js_trim(v).to_string()).collect();
            } else {
                trk.specs.set(list_label, EvoTrkSpec::Numbers(values.iter().map(|v| number(Some(v))).collect()));
            }
            i += 1;
            continue;
        }

        let value = lines.get(i + 1).copied().unwrap_or("");
        if label == "Wave File" {
            trk.wave_files.push(value.to_string());
            i += 1;
            // The one list whose length is neither counted nor bounded by a value shape: it ends at the first line
            // that is not a sound file name.
            while i + 1 < lines.len() && ends_with_wav(lines[i + 1]) {
                i += 1;
                trk.wave_files.push(lines[i].to_string());
            }
            i += 1;
            continue;
        }

        if let Some((index, prefix)) = light_label(label) {
            apply_light(&mut lights, index, js_trim(&label[prefix..]), value);
            i += 2;
            continue;
        }

        trk.raw_values.set(label, value.to_string());
        trk.field_order.push(label.to_string());
        i += 1;
        if EVO_WHEEL_KEYS.contains(&label) {
            trk.wheel_anchors.set(label, vec3(value));
        } else if label == "truckName" {
            trk.truck_name = value.to_string();
        } else if NAMED_STRINGS.contains(&label) {
            let slot = match label {
                "truckModelBaseName" => &mut trk.truck_model_base_name,
                "tireModelBaseName" => &mut trk.tire_model_base_name,
                "axleModelName" => &mut trk.axle_model_name,
                "shockTextureName" => &mut trk.shock_texture_name,
                _ => &mut trk.bar_texture_name,
            };
            *slot = Some(value.to_string());
        } else if label == "axlebarOffset" {
            trk.axlebar_offset = Some(vec3(value));
        } else if label == "driveshaftPos" {
            trk.driveshaft_pos = Some(vec3(value));
        } else if label == "Instrument Cluster" {
            trk.instrument_cluster = Some(value.to_string());
        } else if label == "Number of Lights" {
            trk.number_of_lights = Some(js::or_zero(js::parse_int(value)));
        } else {
            let spec = if TEXT_SPECS.contains(&label) { EvoTrkSpec::Text(value.to_string()) } else { trk_spec_value(value) };
            trk.specs.set(label, spec);
        }
        i += 1;
    }

    trk.lights = lights.into_iter().flatten().collect();
    Ok(trk)
}

/// The index of a `/^Light (\d+) /` label and the byte length of that prefix.
fn light_label(label: &str) -> Option<(f64, usize)> {
    let rest = label.strip_prefix("Light ")?;
    let n = rest.bytes().take_while(u8::is_ascii_digit).count();
    (n > 0 && rest.as_bytes().get(n) == Some(&b' ')).then(|| (js::parse_int(&rest[..n]), 6 + n + 1))
}

fn ends_with_wav(line: &str) -> bool {
    line.len() >= 4 && line.is_char_boundary(line.len() - 4) && line[line.len() - 4..].eq_ignore_ascii_case(".wav")
}

fn apply_light(lights: &mut Vec<Option<EvoTrkLight>>, index: f64, property: &str, value: &str) {
    let at = index as usize;
    if lights.len() <= at {
        lights.resize(at + 1, None);
    }
    let light = lights[at].get_or_insert_with(|| EvoTrkLight { index, ..Default::default() });
    let parts: Vec<&str> = value.split(',').collect();
    let part = |k: usize| parts.get(k).copied();
    if property == "type" {
        light.light_type = Some(js::or_zero(js::parse_int(value)));
    } else if property.starts_with("body axis pos") {
        light.pos = Some(Vec3 { x: number(part(0)), y: number(part(1)), z: number(part(2)) });
        light.bitmap_radius = Some(number(part(3)));
    } else if property.starts_with("heading") {
        light.heading = Some(number(part(0)));
        light.pitch = Some(number(part(1)));
        light.spin_speed = Some(number(part(2)));
    } else if property.starts_with("cone:") {
        light.cone_length = Some(number(part(0)));
        light.cone_base_radius = Some(number(part(1)));
        light.cone_rim_radius = Some(number(part(2)));
        light.cone_texture = Some(js_trim(part(3).unwrap_or("")).to_string());
    } else if property.starts_with("source:") {
        light.source_bitmap = Some(js_trim(value).to_string());
    } else if property.starts_with("ms on") {
        light.ms_on = Some(js::or_zero(js::parse_int(part(0).unwrap_or(""))));
        light.ms_off = Some(js::or_zero(js::parse_int(part(1).unwrap_or(""))));
    }
}

fn color_entry(line: &str) -> EvoTrkColor {
    let parts: Vec<&str> = line.split(',').collect();
    let part = |k: usize| parts.get(k).copied();
    EvoTrkColor {
        hue: number(part(0)),
        saturation: number(part(1)),
        brightness: number(part(2)),
        red: number(part(3)),
        green: number(part(4)),
        blue: number(part(5)),
        texture_name: js_trim(part(6).unwrap_or("")).to_string(),
    }
}

fn is_vec3(line: &str) -> bool {
    let parts: Vec<&str> = line.split(',').collect();
    parts.len() == 3 && parts.iter().all(|p| js::parse_float(p).is_finite())
}

fn vec3(value: &str) -> Vec3 {
    let parts: Vec<&str> = value.split(',').collect();
    let part = |k: usize| parts.get(k).copied();
    Vec3 { x: number(part(0)), y: number(part(1)), z: number(part(2)) }
}

/// `parseFloat` of the trimmed text, 0 when it is not finite (or absent).
fn number(value: Option<&str>) -> f64 {
    let parsed = js::parse_float(js_trim(value.unwrap_or("")));
    if parsed.is_finite() { parsed } else { 0.0 }
}

/// `/^[+-]?(\d+\.?\d*|\.\d+)([eE][+-]?\d+)?$/`.
fn is_decimal(s: &str) -> bool {
    let b = s.as_bytes();
    let mut i = 0;
    if matches!(b.first(), Some(b'+' | b'-')) {
        i += 1;
    }
    let digits = |i: usize| b[i..].iter().take_while(|c| c.is_ascii_digit()).count();
    let int = digits(i);
    i += int;
    if int > 0 {
        if b.get(i) == Some(&b'.') {
            i += 1;
            i += digits(i);
        }
    } else {
        if b.get(i) != Some(&b'.') {
            return false;
        }
        let frac = digits(i + 1);
        if frac == 0 {
            return false;
        }
        i += 1 + frac;
    }
    if matches!(b.get(i), Some(b'e' | b'E')) {
        let mut j = i + 1;
        if matches!(b.get(j), Some(b'+' | b'-')) {
            j += 1;
        }
        let exp = digits(j);
        if exp == 0 {
            return false;
        }
        i = j + exp;
    }
    i == b.len()
}

/// Scalars stay numbers, comma tuples become number arrays, anything else stays text. `trkSpecValue`.
pub fn trk_spec_value(value: &str) -> EvoTrkSpec {
    let trimmed = js_trim(value);
    if trimmed.is_empty() {
        return EvoTrkSpec::Text(String::new());
    }
    let parts: Vec<&str> = trimmed.split(',').collect();
    if parts.iter().all(|p| is_decimal(js_trim(p))) {
        return if parts.len() == 1 {
            EvoTrkSpec::Number(number(Some(parts[0])))
        } else {
            EvoTrkSpec::Numbers(parts.iter().map(|p| number(Some(p))).collect())
        };
    }
    EvoTrkSpec::Text(trimmed.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimal_shapes() {
        for ok in ["1", "+1.", "-.5", "1e5", "2.5E-3", "007"] {
            assert!(is_decimal(ok), "{ok}");
        }
        for bad in ["", ".", "+", "1e", "1.2.3", "0x10", "e5", "1 2"] {
            assert!(!is_decimal(bad), "{bad}");
        }
    }
}
