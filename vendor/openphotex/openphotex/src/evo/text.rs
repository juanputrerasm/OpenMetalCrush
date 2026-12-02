//! Ports `src/evo/text.ts`: the line and label handling shared by the 4x4 Evolution world files (.SIT, .LVL, .TEX,
//! .VEG, .WAT). Label lines carry a per-record sigil (`!`, `@`, `#`, `$`, `%`, `&`) that every reader strips first.

use crate::js::parse_float;
use crate::text::{decode_latin1, js_trim};

/// The file's lines, CRLF and bare CR honoured, as `TextDecoder("latin1")` reads them. `splitEvoLines`.
pub fn split_evo_lines(bytes: &[u8]) -> Vec<String> {
    split_text_lines(&decode_latin1(bytes))
}

/// `splitEvoLines` for text already decoded.
pub fn split_text_lines(text: &str) -> Vec<String> {
    text.replace("\r\n", "\n").replace('\r', "\n").split('\n').map(String::from).collect()
}

/// A label line with its sigil and surrounding space removed. `evoLabel`.
pub fn evo_label(line: &str) -> &str {
    js_trim(js_trim(line).trim_start_matches(['!', '@', '#', '$', '%', '&']))
}

/// `a,b,c` as numbers, tolerating spaces and a trailing separator; parts that are not finite numbers are dropped.
/// `evoNumbers`.
pub fn evo_numbers(line: &str) -> Vec<f64> {
    if line.is_empty() {
        return Vec::new();
    }
    line.split(',').map(|p| parse_float(js_trim(p))).filter(|v| v.is_finite()).collect()
}

/// A v7 string field unquoted: `"AUSTART.SMF"` is `AUSTART.SMF`. `evoUnquote`.
pub fn evo_unquote(value: &str) -> &str {
    let t = js_trim(value);
    if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') { &t[1..t.len() - 1] } else { t }
}

/// A v7 instance line's value and its `// fieldName` comment. `evoFieldLine`.
pub fn evo_field_line(line: &str) -> (&str, Option<&str>) {
    match line.find("//") {
        None => (js_trim(line), None),
        Some(at) => (js_trim(&line[..at]), Some(js_trim(&line[at + 2..]))),
    }
}

/// `Number.parseInt(trim(value), 10)`, NaN as 0 (the readers' `int`).
pub(crate) fn int_or_zero(value: &str) -> f64 {
    let n = crate::js::parse_int(js_trim(value));
    if n.is_finite() { n } else { 0.0 }
}

/// `Number.parseFloat(trim(value))`, not finite as 0 (the readers' `float`).
pub(crate) fn float_or_zero(value: &str) -> f64 {
    let n = parse_float(js_trim(value));
    if n.is_finite() { n } else { 0.0 }
}
