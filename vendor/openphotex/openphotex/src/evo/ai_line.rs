//! Ports `src/evo/ai-line.ts`: 4x4 Evolution's recorded AI laps (`AI\CLASSc\AI_cnTRACK.TXT`) and which course runs
//! make up a lap. A file is a text header then samples: a position (x, height, z, as the .SIT), its speed (ft/s)
//! and the checkpoint the driver heads for.

use crate::text::{decode_latin1, js_trim};
use serde::Serialize;
use std::collections::HashMap;

/// A parsed AI line. `EvoAiLine`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EvoAiLine {
    pub driver: String,
    pub lap_time: String,
    /// (x, height, z), in .SIT axes.
    pub points: Vec<[f64; 3]>,
    /// Each sample's recorded speed, ft/s; NaN (null in JSON) where a sample has none.
    pub speeds: Vec<f64>,
}

/// `-?\d+(?:\.\d+)?` as the whole of `s`.
fn decimal(s: &str) -> Option<f64> {
    let b = s.as_bytes();
    let mut i = usize::from(b.first() == Some(&b'-'));
    let int = b[i..].iter().take_while(|c| c.is_ascii_digit()).count();
    if int == 0 {
        return None;
    }
    i += int;
    if b.get(i) == Some(&b'.') {
        let frac = b[i + 1..].iter().take_while(|c| c.is_ascii_digit()).count();
        if frac == 0 {
            return None;
        }
        i += 1 + frac;
    }
    (i == b.len()).then(|| s.parse::<f64>().ok()).flatten()
}

/// `^(num),\s*(num),\s*(num)$`.
fn position(line: &str) -> Option<[f64; 3]> {
    let mut parts = line.splitn(3, ',');
    let x = decimal(parts.next()?)?;
    let y = decimal(parts.next()?.trim_start_matches(crate::text::is_js_whitespace))?;
    let z = decimal(parts.next()?.trim_start_matches(crate::text::is_js_whitespace))?;
    Some([x, y, z])
}

/// `^([A-Za-z ]+):\s*(.*)$`.
fn header_field(line: &str) -> Option<(&str, &str)> {
    let n = line.bytes().take_while(|b| b.is_ascii_alphabetic() || *b == b' ').count();
    if n == 0 || line.as_bytes().get(n) != Some(&b':') {
        return None;
    }
    let rest = &line[n + 1..];
    if rest.contains(['\r', '\u{2028}', '\u{2029}']) {
        return None;
    }
    Some((&line[..n], rest.trim_start_matches(crate::text::is_js_whitespace)))
}

/// One AI line file. `parseEvoAiLine`.
pub fn parse_evo_ai_line(bytes: &[u8]) -> EvoAiLine {
    let text = decode_latin1(bytes);
    let mut header: HashMap<String, String> = HashMap::new();
    let mut points = Vec::new();
    let mut speeds: Vec<f64> = Vec::new();
    let mut after_position = false;
    for raw in text.split('\n') {
        let line = js_trim(raw.strip_suffix('\r').unwrap_or(raw));
        if points.is_empty() {
            if let Some((k, v)) = header_field(line) {
                header.insert(js_trim(k).to_string(), js_trim(v).to_string());
                continue;
            }
        }
        if let Some(p) = position(line) {
            points.push(p);
            speeds.push(f64::NAN);
            after_position = true;
            continue;
        }
        if after_position {
            if let Some(v) = decimal(line) {
                *speeds.last_mut().unwrap() = v;
            }
        }
        after_position = false;
    }
    EvoAiLine {
        driver: header.get("Driver Name").cloned().unwrap_or_default(),
        lap_time: header.get("Lap Time").cloned().unwrap_or_default(),
        points,
        speeds,
    }
}

/// An AI line's class and line number from its archive path (`AI\CLASSc\AI_cnTRACK.TXT`), when it is
/// `track_stem`'s. `matchEvoAiLineName`.
pub fn match_evo_ai_line_name(name: &str, track_stem: &str) -> Option<(u32, u32)> {
    let up = name.to_ascii_uppercase();
    let b = up.as_bytes();
    let sep = |c: u8| c == b'\\' || c == b'/';
    for at in 0..b.len() {
        if at > 0 && !sep(b[at - 1]) {
            continue;
        }
        let r = &b[at..];
        // AI<sep>CLASS<d><sep>AI_<d><d><rest>.TXT
        if r.len() < 16 || &r[..2] != b"AI" || !sep(r[2]) || &r[3..8] != b"CLASS" || !r[8].is_ascii_digit() || !sep(r[9]) {
            continue;
        }
        if &r[10..13] != b"AI_" || !r[13].is_ascii_digit() || !r[14].is_ascii_digit() || !r.ends_with(b".TXT") {
            continue;
        }
        let stem = &r[15..r.len() - 4];
        if stem.is_empty() || stem.contains(&b'\n') {
            continue;
        }
        // The track part is compared in the original's case folded.
        let original = &name[at + 15..name.len() - 4];
        if original.to_uppercase() != track_stem.to_uppercase() {
            return None;
        }
        return Some(((r[8] - b'0') as u32, (r[14] - b'0') as u32));
    }
    None
}

/// A course run: where it starts and ends (x, height, z).
pub trait CourseRun {
    fn run_start(&self) -> &[f64];
    fn run_end(&self) -> &[f64];
}

impl CourseRun for super::sit::EvoCourseSegment {
    fn run_start(&self) -> &[f64] {
        &self.start
    }
    fn run_end(&self) -> &[f64] {
        &self.end
    }
}

const RUN_SAMPLES: usize = 5;
const OFF_LINE_DISTANCE: f64 = 80.0;

/// The course runs that make up a lap, judged against the recorded lines: runs at the end of the list are dropped
/// while each is off every line (median distance over five samples above 80 ft). `lapRuns`.
pub fn lap_runs<'a, T: CourseRun>(runs: &'a [T], lines: &[&[[f64; 3]]]) -> &'a [T] {
    let samples: Vec<&[f64; 3]> = lines.iter().flat_map(|l| l.iter()).collect();
    if samples.is_empty() || runs.len() < 3 {
        return runs;
    }
    let nearest = |x: f64, z: f64| {
        let mut best = f64::INFINITY;
        for p in &samples {
            let d = (p[0] - x) * (p[0] - x) + (p[2] - z) * (p[2] - z);
            if d < best {
                best = d;
            }
        }
        best.sqrt()
    };
    let off_line = |run: &T| {
        let (s, e) = (run.run_start(), run.run_end());
        let g = |v: &[f64], k: usize| v.get(k).copied().unwrap_or(f64::NAN);
        let mut d: Vec<f64> = (0..RUN_SAMPLES)
            .map(|k| {
                let t = k as f64 / (RUN_SAMPLES - 1) as f64;
                nearest(g(s, 0) + (g(e, 0) - g(s, 0)) * t, g(s, 2) + (g(e, 2) - g(s, 2)) * t)
            })
            .collect();
        d.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        d[(RUN_SAMPLES - 1) / 2] > OFF_LINE_DISTANCE
    };
    let mut keep = runs.len();
    while keep > 2 && off_line(&runs[keep - 1]) {
        keep -= 1;
    }
    &runs[..keep]
}
