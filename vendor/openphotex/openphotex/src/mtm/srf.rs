//! Ports `src/mtm/srf.ts`: MODELS\<model>.SRF, Community Patch 4's surface-mesh sidecar.
//!
//! It makes a placed 3D model a drivable surface and gives its materials (the model's texture names) surface types.
//! Text, one `material = type` line each (CP4 monster.exe 2.0.52.2, OpenMTM2 docs/CP4_EXE_ANALYSIS.md 5): `;` and
//! `#` start comments; at most 64 material lines; a line with no '=' is rejected, as is an empty name or type; type
//! is one of the engine's surface table (stored as id x 100), water and water2 refused; '*' names the default; a name
//! given twice: the later wins; a NUL byte ends the text. A texture finds its line by its exact name
//! (case-insensitive), then its stem, then its first 15 characters, then '*'.

use crate::text::{decode_latin1, js_trim};
use serde::ser::SerializeMap;
use serde::{Serialize, Serializer};

/// The surface types and their engine codes (id x 100). `SRF_TYPE_CODES`.
pub const SRF_TYPE_CODES: [(&str, u32); 12] = [
    ("default", 0),
    ("cement", 100),
    ("dirt", 200),
    ("mud", 400),
    ("sand", 500),
    ("grass", 600),
    ("gravel", 700),
    ("ice", 800),
    ("snow", 900),
    ("metal", 1000),
    ("wood", 1100),
    ("rocks", 1200),
];
pub const SRF_MAX_LINES: usize = 64;

/// A rejected line. 1-based line number.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SrfRejected {
    pub line: usize,
    pub text: String,
    pub reason: String,
}

/// A parsed `.SRF`. `Srf`. `materials` holds (name as written, type) in the TS object's key order and serializes as
/// an object.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Srf {
    #[serde(serialize_with = "as_object")]
    pub materials: Vec<(String, String)>,
    /// The '*' default, or `None`.
    pub fallback: Option<String>,
    /// Lines the engine would reject, with the reason.
    pub rejected: Vec<SrfRejected>,
}

fn as_object<S: Serializer>(entries: &[(String, String)], s: S) -> Result<S::Ok, S::Error> {
    let mut map = s.serialize_map(Some(entries.len()))?;
    for (k, v) in entries {
        map.serialize_entry(k, v)?;
    }
    map.end()
}

/// `type in SRF_TYPE_CODES`: a table key, or one of the two all-lower-case names on `Object.prototype` that the
/// TS's `in` also accepts (`constructor`, `__proto__`).
fn is_type_key(t: &str) -> bool {
    SRF_TYPE_CODES.iter().any(|(k, _)| *k == t) || t == "constructor" || t == "__proto__"
}

/// Split as `/\r\n|\r|\n/`.
fn split_lines(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (b, mut start, mut i) = (text.as_bytes(), 0, 0);
    while i < b.len() {
        if b[i] == b'\r' || b[i] == b'\n' {
            out.push(&text[start..i]);
            i += if b[i] == b'\r' && b.get(i + 1) == Some(&b'\n') { 2 } else { 1 };
            start = i;
        } else {
            i += 1;
        }
    }
    out.push(&text[start..]);
    out
}

/// `parseSrf` of bytes (latin1).
pub fn parse_srf(input: &[u8]) -> Srf {
    parse_srf_text(&decode_latin1(input))
}

/// `parseSrf` of text.
pub fn parse_srf_text(text: &str) -> Srf {
    let text = text.split('\0').next().unwrap_or("");
    let mut out = Srf { materials: Vec::new(), fallback: None, rejected: Vec::new() };
    let mut by_lower: Vec<(String, String)> = Vec::new();
    let mut accepted = 0;
    for (i, raw) in split_lines(text).into_iter().enumerate() {
        let line = js_trim(raw);
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        let mut reject = |reason: String| out.rejected.push(SrfRejected { line: i + 1, text: raw.to_string(), reason });
        let Some(eq) = line.find('=') else {
            reject("no '='".into());
            continue;
        };
        let name = js_trim(&line[..eq]);
        let ty = js_trim(&line[eq + 1..]).to_lowercase();
        if name.is_empty() || ty.is_empty() {
            reject("empty name or type".into());
            continue;
        }
        if ty == "water" || ty == "water2" {
            reject(format!("{ty} is not allowed on a mesh (a mesh never sinks you)"));
            continue;
        }
        if !is_type_key(&ty) {
            reject(format!("unknown type '{ty}'"));
            continue;
        }
        if accepted >= SRF_MAX_LINES {
            reject(format!("more than {SRF_MAX_LINES} material lines"));
            continue;
        }
        accepted += 1;
        if name == "*" {
            out.fallback = Some(ty);
            continue;
        }
        let lower = name.to_lowercase();
        if let Some(at) = by_lower.iter().position(|(l, _)| *l == lower) {
            let prev = by_lower[at].1.clone();
            out.materials.retain(|(n, _)| *n != prev);
            by_lower[at].1 = name.to_string();
        } else {
            by_lower.push((lower, name.to_string()));
        }
        // `materials["__proto__"] = type` sets nothing on a plain object.
        if name == "__proto__" {
            continue;
        }
        match out.materials.iter_mut().find(|(n, _)| n == name) {
            Some(slot) => slot.1 = ty,
            None => out.materials.push((name.to_string(), ty)),
        }
    }
    // A JavaScript object lists array index keys first, ascending, then the rest in insertion order.
    out.materials.sort_by_key(|(n, _)| array_index(n).map_or((1, 0), |i| (0, i)));
    out
}

/// An array index key ("0", "17", never "01" or 4294967295).
fn array_index(key: &str) -> Option<u32> {
    let n: u32 = key.parse().ok()?;
    (n != u32::MAX && n.to_string() == key).then_some(n)
}

/// The first `n` UTF-16 units of `s`, as `slice(0, n)`.
fn utf16_prefix(s: &str, n: usize) -> String {
    let units: Vec<u16> = s.encode_utf16().take(n).collect();
    String::from_utf16_lossy(&units)
}

/// The surface type of a model texture, or `None` (not a surface): exact name, stem, 15-character prefix, then '*'.
/// `srfTypeOf`.
pub fn srf_type_of<'a>(srf: &'a Srf, texture: &str) -> Option<&'a str> {
    let find = |key: &str| srf.materials.iter().find(|(n, _)| n.to_lowercase() == key).map(|(_, t)| t.as_str());
    let want = texture.to_lowercase();
    let stem = match want.rfind('.') {
        Some(dot) if dot > 0 => &want[..dot],
        _ => &want[..],
    };
    find(&want).or_else(|| find(stem)).or_else(|| find(&utf16_prefix(&want, 15))).or(srf.fallback.as_deref())
}

/// The engine's type code (id x 100) of a surface type; `None` for a name outside the table. `srfTypeCode`.
pub fn srf_type_code(ty: &str) -> Option<u32> {
    SRF_TYPE_CODES.iter().find(|(k, _)| *k == ty).map(|(_, c)| *c)
}
