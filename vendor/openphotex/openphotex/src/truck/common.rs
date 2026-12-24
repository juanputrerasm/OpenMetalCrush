//! Ports `src/truck/common.ts`: what every truck and car manifest dialect shares, the line preparation and the
//! vector type. Also the JavaScript text-to-number rules (`parseFloat`, `parseInt`) the manifest readers use.

use serde::ser::{Serialize, SerializeMap, Serializer};
pub(crate) use crate::js::{or_zero, parse_float as js_parse_float, parse_int as js_parse_int};

/// A point or offset, feet.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Vec3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

/// The non-empty, trimmed lines of a truck manifest (MTM TRK, Evo TRK, CPR CAR). `truckManifestLines`.
///
/// NUL padding and the DOS end-of-file marker (0x1A) both show up in shipped MTM1 manifests and are dropped. Every
/// line ending is honoured: CRLF, LF, and a bare CR. Bytes are windows-1252, as `TextDecoder("latin1")` reads them.
pub fn truck_manifest_lines(input: &[u8]) -> Vec<String> {
    truck_manifest_text_lines(&crate::text::decode_latin1(input))
}

/// `truckManifestLines` for text already decoded.
pub fn truck_manifest_text_lines(text: &str) -> Vec<String> {
    let text: String = text.chars().filter(|&c| c != '\0' && c != '\u{1a}').collect();
    text.replace("\r\n", "\n")
        .split(['\r', '\n'])
        .map(crate::text::js_trim)
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect()
}

/// An object keyed by strings in insertion order, serialized as a JSON object (a TS `Record` or `Map`).
///
/// A later value for a key replaces the earlier one in place. The key `__proto__` is never stored: assigning it on a
/// plain JS object sets the prototype instead of a property, so the TS objects never hold it.
#[derive(Clone, Debug, PartialEq)]
pub struct Record<V>(pub Vec<(String, V)>);

impl<V> Default for Record<V> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<V> Record<V> {
    pub fn get(&self, key: &str) -> Option<&V> {
        self.0.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    pub(crate) fn get_mut(&mut self, key: &str) -> Option<&mut V> {
        self.0.iter_mut().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    /// `object[key] = value`.
    pub(crate) fn set(&mut self, key: &str, value: V) {
        if key == "__proto__" {
            return;
        }
        match self.get_mut(key) {
            Some(slot) => *slot = value,
            None => self.0.push((key.to_string(), value)),
        }
    }
}

impl<V: Serialize> Serialize for Record<V> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut map = s.serialize_map(Some(self.0.len()))?;
        for (k, v) in &self.0 {
            map.serialize_entry(k, v)?;
        }
        map.end()
    }
}

/// The `<key>` of a label shaped `<key>.x`, `.y` or `.z` (any case), with the axis in lower case; JS
/// `/^(.*)\.(x|y|z)$/i`.
pub(crate) fn axis_label(label: &str) -> Option<(&str, char)> {
    let b = label.as_bytes();
    if b.len() < 2 || b[b.len() - 2] != b'.' {
        return None;
    }
    let axis = (b[b.len() - 1] as char).to_ascii_lowercase();
    matches!(axis, 'x' | 'y' | 'z').then(|| (&label[..label.len() - 2], axis))
}

/// Set one axis of a vector by its lower-case name.
pub(crate) fn set_axis(v: &mut Vec3, axis: char, value: f64) {
    match axis {
        'x' => v.x = value,
        'y' => v.y = value,
        _ => v.z = value,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn js_number_parsing() {
        assert_eq!(js_parse_float(" 1.5e3x"), 1500.0);
        assert_eq!(js_parse_float(".5"), 0.5);
        assert_eq!(js_parse_float("5."), 5.0);
        assert_eq!(js_parse_float("1e"), 1.0);
        assert_eq!(js_parse_float("-Infinityx"), f64::NEG_INFINITY);
        assert!(js_parse_float(".").is_nan());
        assert!(js_parse_float("x1").is_nan());
        assert_eq!(js_parse_int(" -12.9"), -12.0);
        assert!(js_parse_int("+").is_nan());
        assert_eq!(or_zero(-0.0).to_bits(), 0);
        assert_eq!(axis_label("a.b.X"), Some(("a.b", 'x')));
        assert_eq!(axis_label(".y"), Some(("", 'y')));
        assert_eq!(axis_label("x"), None);
    }
}
