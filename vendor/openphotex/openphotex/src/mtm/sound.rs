//! Ports `src/mtm/sound.ts`: MTM2 sound data, the loop points beside each sample (`.KLP`) and the per-level ambient
//! sound list (`DATA\SOUNDnnn.TXT`).
//!
//! .KLP (MONSTER.EXE 0x524730, loaded with the .WAV of the same stem from SOUND\):
//!
//! ```text
//! type                   0..6; anything else, or a malformed file, means no loop points
//! type 1, 2:  "start end"           one loop; end is stored minus 1
//! type 3..6:  count (1..20), then count lines "end start"
//! ```
//!
//! An end of 0 or less means "to the end of the sample". The game rejects a loop whose start is negative or past
//! the end, whose end is past the sample's length, or, for a single loop, one shorter than 200. Types 1 and 3/4 set
//! the playback mode to 1, types 2 and 5/6 to 2; types 4 and 6 also set a flag. What the two modes and the flag do
//! is not traced yet.
//!
//! SOUNDnnn.TXT (0x42a1a0; nnn is the SIT's ambient sound number) is positional, a label line before each value:
//! checkpoint wav file, finish lap wav file, number of one-shots, then "wavName, vol, timerMin, timerMax,
//! weatherMask" per one-shot, number of looping sounds, then "wavName, vol, weatherMask" per loop. Weather masks
//! have one bit per weather state (0 clear .. 8 pitch black; 511 is all).

use super::sun::{
    js_number_string, js_parse_float, js_parse_int, split_js_lines, split_js_whitespace,
};
use crate::js;
use crate::text::{decode_latin1, js_trim};
use serde::Serialize;

/// One loop.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KlpLoop {
    /// First sample of the loop.
    pub start: f64,
    /// Last sample of the loop as the game keeps it, or `None` for "to the end".
    pub end: Option<f64>,
}

/// A parsed .KLP.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MtmKlp {
    #[serde(rename = "type")]
    pub kind: f64,
    /// 1 or 2 (0 when there are no loops); its meaning is not traced yet.
    pub mode: u8,
    /// Set by types 4 and 6.
    pub flag: bool,
    pub loops: Vec<KlpLoop>,
}

/// Read a .KLP (bytes, latin1); `None` when the game would ignore it. Sample-length checks need the WAV. `parseKlp`.
pub fn parse_klp(input: &[u8]) -> Option<MtmKlp> {
    parse_klp_text(&decode_latin1(input))
}

/// `parseKlp` on a string.
pub fn parse_klp_text(text: &str) -> Option<MtmKlp> {
    let tokens: Vec<f64> = split_js_whitespace(js_trim(text))
        .into_iter()
        .filter(|t| !t.is_empty())
        .map(js_parse_int)
        .collect();
    if tokens.is_empty() || tokens.iter().any(|n| !n.is_finite()) {
        return None;
    }
    let kind = tokens[0];
    if !(0.0..=6.0).contains(&kind) {
        return None;
    }
    let end_of = |raw: f64| if raw <= 0.0 { None } else { Some(raw) };
    if kind == 0.0 {
        return Some(MtmKlp {
            kind,
            mode: 0,
            flag: false,
            loops: Vec::new(),
        });
    }
    if kind < 3.0 {
        if tokens.len() < 3 {
            return None;
        }
        let mode = if kind == 1.0 { 1 } else { 2 };
        return Some(MtmKlp {
            kind,
            mode,
            flag: false,
            loops: vec![KlpLoop {
                start: tokens[1],
                end: end_of(tokens[2] - 1.0),
            }],
        });
    }
    let count = tokens[1];
    if !(1.0..=20.0).contains(&count) || (tokens.len() as f64) < 2.0 + count * 2.0 {
        return None;
    }
    let count = count as usize;
    let loops = (0..count)
        .map(|i| KlpLoop {
            start: tokens[3 + i * 2],
            end: end_of(tokens[2 + i * 2]),
        })
        .collect();
    Some(MtmKlp {
        kind,
        mode: if kind > 4.0 { 2 } else { 1 },
        flag: js::to_int32(kind) & 1 == 0,
        loops,
    })
}

/// The inverse of `parse_klp`: the tokens of a .KLP, space-separated, CRLF. Types 1 and 2 hold one loop as
/// `start end+1`; types 3 to 6 a count and `end start` pairs; an open end is 0. `writeKlp`.
pub fn write_klp(kind: f64, loops: &[KlpLoop]) -> Vec<u8> {
    let mut tokens: Vec<f64> = vec![kind];
    if kind == 1.0 || kind == 2.0 {
        let (start, end) = loops.first().map_or((0.0, None), |l| (l.start, l.end));
        tokens.push(start);
        tokens.push(end.map_or(0.0, |e| e + 1.0));
    } else if kind >= 3.0 {
        tokens.push(loops.len() as f64);
        for l in loops {
            tokens.push(l.end.unwrap_or(0.0));
            tokens.push(l.start);
        }
    }
    let text = format!(
        "{}\r\n",
        tokens
            .iter()
            .map(|t| js_number_string(*t))
            .collect::<Vec<_>>()
            .join(" ")
    );
    // `Uint8Array.from(text, (c) => c.charCodeAt(0))`: the text is ASCII.
    text.into_bytes()
}

/// A one-shot ambient sound.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MtmOneShotSound {
    pub wav: String,
    pub volume: f64,
    /// Seconds between plays, chosen between these.
    pub timer_min: f64,
    pub timer_max: f64,
    pub weather_mask: f64,
}

/// A looping ambient sound.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MtmLoopedSound {
    pub wav: String,
    pub volume: f64,
    pub weather_mask: f64,
}

/// A parsed SOUNDnnn.TXT.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MtmAmbientSounds {
    pub checkpoint_wav: String,
    pub finish_lap_wav: String,
    pub one_shots: Vec<MtmOneShotSound>,
    pub loops: Vec<MtmLoopedSound>,
}

/// Read a SOUNDnnn.TXT (bytes, latin1). `parseMtmAmbientSounds`.
pub fn parse_mtm_ambient_sounds(input: &[u8]) -> MtmAmbientSounds {
    parse_mtm_ambient_sounds_text(&decode_latin1(input))
}

/// `parseMtmAmbientSounds` on a string.
pub fn parse_mtm_ambient_sounds_text(text: &str) -> MtmAmbientSounds {
    let rows: Vec<&str> = split_js_lines(text)
        .into_iter()
        .map(js_trim)
        .filter(|l| !l.is_empty())
        .collect();
    let mut i = 0usize;
    // A label line, then the value.
    let value = |i: &mut usize| {
        *i += 2;
        rows.get(*i - 1).copied().unwrap_or("")
    };
    let fields =
        |row: &str| -> Vec<String> { row.split(',').map(|f| js_trim(f).to_string()).collect() };
    let float = |f: &[String], k: usize| f.get(k).map_or(f64::NAN, |s| js_parse_float(s));
    let int = |f: &[String], k: usize| f.get(k).map_or(f64::NAN, |s| js_parse_int(s));
    let or0 = |x: f64| if x.is_nan() { 0.0 } else { x };
    let checkpoint_wav = value(&mut i).to_string();
    let finish_lap_wav = value(&mut i).to_string();
    let mut one_shots = Vec::new();
    let one_shot_count = or0(js_parse_int(value(&mut i)));
    i += 1; // the column labels
    let mut n = 0.0;
    while n < one_shot_count && i < rows.len() {
        let f = fields(rows[i]);
        i += 1;
        one_shots.push(MtmOneShotSound {
            wav: f[0].clone(),
            volume: float(&f, 1),
            timer_min: float(&f, 2),
            timer_max: float(&f, 3),
            weather_mask: int(&f, 4),
        });
        n += 1.0;
    }
    let mut loops = Vec::new();
    let loop_count = or0(js_parse_int(value(&mut i)));
    i += 1;
    let mut n = 0.0;
    while n < loop_count && i < rows.len() {
        let f = fields(rows[i]);
        i += 1;
        loops.push(MtmLoopedSound {
            wav: f[0].clone(),
            volume: float(&f, 1),
            weather_mask: int(&f, 2),
        });
        n += 1.0;
    }
    MtmAmbientSounds {
        checkpoint_wav,
        finish_lap_wav,
        one_shots,
        loops,
    }
}

/// Whether a weather-masked sound plays in a weather state (0..8): `((mask >> weather) & 1) === 1`.
pub fn weather_mask_includes(mask: f64, weather: f64) -> bool {
    (js::to_int32(mask) >> (js::to_uint32(weather) & 31)) & 1 == 1
}
