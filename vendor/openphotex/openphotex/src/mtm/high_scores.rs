//! Ports `src/mtm/high-scores.ts`: MTM2's Hall of Fame (`MTM2 High Scores`), its cipher, reader and writer.
//!
//! The file `MTM2 High Scores` in the game folder, no extension; OpenMTM2 docs/MONSTER_EXE_ANALYSIS.md 16. The text
//! is enciphered in 8-byte blocks by a TEA-like cipher whose sum depends on where the block lies, so a block cannot
//! be read without those before it:
//!
//! ```text
//! key k = 5657cd21 1e8ed81f f7041c22 75055f5e, D = 0x60cd2161, R = 64 rounds
//! p = the bytes read so far, this block included; s = a running total from 0
//! decipher: sum = (p + R) D + s, then R times
//!   v1 -= ((v0 >>> 7) + k3) ^ ((v0 << 6) + k2) ^ (sum + v0)
//!   v0 -= ((v1 << 6) + k0) ^ ((v1 >>> 7) + k1) ^ (sum + v1)
//!   sum -= D
//! then s += floor(v0 / R) + floor(v1 / R), from the plain words
//! ```
//!
//! The game ciphers whatever its last read returned, so a file ends with one block past the text: the zero-padded
//! last bytes, or a block of zeros when the text filled its blocks exactly. A short last read counts only its own
//! bytes in `p`, while reading the file back always counts 8, so the game deciphers that block with the wrong sum;
//! the reader here tries each count for the last block and keeps the one that leaves zero padding.
//!
//! The plain text, one value a line, whitespace skipped after each: the number of tracks; per track its name, the
//! number of entries, and per entry the date (MM/DD/YY), the driver, the truck's name, the time (seconds), the
//! points, the skill level (0 Rookie, 1 Intermediate, 2 Professional) and 1 for a Summit Rumble or 0 for a race.

use super::ghost::js;
use crate::text::is_js_whitespace;
use serde::{Deserialize, Serialize};

pub const HIGH_SCORES_FILE: &str = "MTM2 High Scores";
const KEY: [u32; 4] = [0x5657cd21, 0x1e8ed81f, 0xf7041c22, 0x75055f5e];
const DELTA: u32 = 0x60cd2161;
const ROUNDS: u32 = 64;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MtmHighScore {
    pub date: String,
    pub driver: String,
    pub truck: String,
    /// Seconds: a race or lap time, or a Summit Rumble's length.
    pub time: f64,
    pub points: f64,
    /// 0 Rookie, 1 Intermediate, 2 Professional.
    pub skill: f64,
    pub summit: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MtmHighScoreTrack {
    /// The catalogue's track name.
    pub track: String,
    pub entries: Vec<MtmHighScore>,
}

fn decipher_block(v: [u32; 2], p: u32, s: u32) -> [u32; 2] {
    let [mut v0, mut v1] = v;
    let mut sum = p.wrapping_add(ROUNDS).wrapping_mul(DELTA).wrapping_add(s);
    for _ in 0..ROUNDS {
        v1 = v1.wrapping_sub(
            ((v0 >> 7).wrapping_add(KEY[3])) ^ ((v0 << 6).wrapping_add(KEY[2])) ^ sum.wrapping_add(v0),
        );
        v0 = v0.wrapping_sub(
            ((v1 << 6).wrapping_add(KEY[0])) ^ ((v1 >> 7).wrapping_add(KEY[1])) ^ sum.wrapping_add(v1),
        );
        sum = sum.wrapping_sub(DELTA);
    }
    [v0, v1]
}

fn encipher_block(v: [u32; 2], p: u32, s: u32) -> [u32; 2] {
    let [mut v0, mut v1] = v;
    let mut sum = p.wrapping_mul(DELTA).wrapping_add(s);
    for _ in 0..ROUNDS {
        sum = sum.wrapping_add(DELTA);
        v0 = v0.wrapping_add(
            ((v1 << 6).wrapping_add(KEY[0])) ^ ((v1 >> 7).wrapping_add(KEY[1])) ^ sum.wrapping_add(v1),
        );
        v1 = v1.wrapping_add(
            ((v0 >> 7).wrapping_add(KEY[3])) ^ ((v0 << 6).wrapping_add(KEY[2])) ^ sum.wrapping_add(v0),
        );
    }
    [v0, v1]
}

fn running_total(s: u32, v: [u32; 2]) -> u32 {
    s.wrapping_add(v[0] / ROUNDS).wrapping_add(v[1] / ROUNDS)
}

fn words(b: &[u8]) -> [u32; 2] {
    [u32::from_le_bytes([b[0], b[1], b[2], b[3]]), u32::from_le_bytes([b[4], b[5], b[6], b[7]])]
}

fn block_bytes(v: [u32; 2]) -> [u8; 8] {
    let mut out = [0; 8];
    out[..4].copy_from_slice(&v[0].to_le_bytes());
    out[4..].copy_from_slice(&v[1].to_le_bytes());
    out
}

/// The plain bytes of an enciphered file (whole blocks only; a trailing part of a block is dropped).
/// `decipherHighScores`.
pub fn decipher_high_scores(bytes: &[u8]) -> Vec<u8> {
    let blocks = bytes.len() / 8;
    let mut out = Vec::with_capacity(blocks * 8);
    let mut s = 0u32;
    for b in 0..blocks {
        let c = words(&bytes[b * 8..b * 8 + 8]);
        let mut v = decipher_block(c, ((b + 1) * 8) as u32, s);
        if b == blocks - 1 {
            // The closing block: the count it was ciphered with is 8b plus however many bytes the last read found.
            for k in (0..8).rev() {
                let t = decipher_block(c, (b * 8 + k) as u32, s);
                let bytes = block_bytes(t);
                if bytes[k..].iter().all(|&x| x == 0) && (k == 0 || bytes[k - 1] != 0) {
                    v = t;
                    break;
                }
            }
        }
        out.extend_from_slice(&block_bytes(v));
        s = running_total(s, v);
    }
    out
}

/// Plain bytes enciphered as the game writes them, with its closing block. `encipherHighScores`.
pub fn encipher_high_scores(plain: &[u8]) -> Vec<u8> {
    let blocks = plain.len() / 8 + 1;
    let mut padded = vec![0u8; blocks * 8];
    padded[..plain.len()].copy_from_slice(plain);
    let mut s = 0u32;
    for b in 0..blocks {
        // The bytes the game's read returned so far: 8 a block, then what the last read found (none after a full
        // text).
        let p = plain.len().min((b + 1) * 8) as u32;
        let v = words(&padded[b * 8..b * 8 + 8]);
        let next = running_total(s, v);
        let e = encipher_block(v, p, s);
        padded[b * 8..b * 8 + 8].copy_from_slice(&block_bytes(e));
        s = next;
    }
    padded
}

/// The Hall of Fame from the file's bytes; `None` when they do not read as one. `parseMtmHighScores`.
pub fn parse_mtm_high_scores(bytes: &[u8]) -> Option<Vec<MtmHighScoreTrack>> {
    let plain = decipher_high_scores(bytes);
    // `.replace(/\0[\s\S]*$/, "")`: the text ends at its first NUL.
    let plain = &plain[..plain.iter().position(|&b| b == 0).unwrap_or(plain.len())];
    let text: Vec<char> = crate::text::decode_latin1(plain).chars().collect();
    let mut at = 0usize;
    let ws = |at: &mut usize| {
        while *at < text.len() && is_js_whitespace(text[*at]) {
            *at += 1;
        }
    };
    let line = |at: &mut usize| {
        // The flag's `at++` can step past the end; `slice` then gives "".
        let from = (*at).min(text.len());
        let end = text[from..].iter().position(|&c| c == '\n').map(|p| p + from);
        let mut value: String = text[from..end.unwrap_or(text.len())].iter().collect();
        if value.ends_with('\r') {
            value.pop();
        }
        *at = end.map_or(text.len(), |e| e + 1);
        ws(at);
        value
    };
    // `/^[-+]?(\d+\.?\d*|\.\d+)([eE][-+]?\d+)?/` on the next 64 characters.
    let number = |at: &mut usize| {
        let from = (*at).min(text.len());
        let window = &text[from..text.len().min(from + 64)];
        let digits = |from: usize| window[from..].iter().take_while(|c| c.is_ascii_digit()).count();
        let mut i = usize::from(matches!(window.first(), Some('-' | '+')));
        let int = digits(i);
        if int > 0 {
            i += int;
            if window.get(i) == Some(&'.') {
                i += 1;
                i += digits(i);
            }
        } else if window.get(i) == Some(&'.') && digits(i + 1) > 0 {
            i += 1 + digits(i + 1);
        } else {
            return f64::NAN;
        }
        if matches!(window.get(i), Some('e' | 'E')) {
            let sign = usize::from(matches!(window.get(i + 1), Some('-' | '+')));
            let exp = digits(i + 1 + sign);
            if exp > 0 {
                i += 1 + sign + exp;
            }
        }
        let m: String = window[..i].iter().collect();
        *at += i;
        ws(at);
        js::to_number(&m)
    };
    ws(&mut at);
    let tracks = number(&mut at);
    if !js::is_integer(tracks) || !(0.0..=10000.0).contains(&tracks) {
        return None;
    }
    let mut out = Vec::new();
    for _ in 0..tracks as usize {
        let track = line(&mut at);
        let count = number(&mut at);
        if !js::is_integer(count) || !(0.0..=10000.0).contains(&count) {
            return None;
        }
        let mut entries = Vec::new();
        for _ in 0..count as usize {
            let date = line(&mut at);
            let driver = line(&mut at);
            let truck = line(&mut at);
            let time = number(&mut at);
            let points = number(&mut at);
            let skill = number(&mut at);
            let flag = text.get(at).copied().unwrap_or('0');
            at += 1;
            ws(&mut at);
            if ![time, points, skill].iter().all(|x| x.is_finite()) {
                return None;
            }
            entries.push(MtmHighScore { date, driver, truck, time, points: points.trunc(), skill: skill.trunc(), summit: flag == '1' });
        }
        out.push(MtmHighScoreTrack { track, entries });
    }
    Some(out)
}

/// The file's bytes for a Hall of Fame, enciphered as the game writes it. `writeMtmHighScores`.
pub fn write_mtm_high_scores(tracks: &[MtmHighScoreTrack]) -> Vec<u8> {
    let short = |n: f64| {
        let t = n.trunc();
        let t = if t.is_nan() || t == 0.0 { 0.0 } else { t };
        js::num(js::max(-32768.0, js::min(32767.0, t)))
    };
    let mut lines = vec![tracks.len().to_string()];
    for t in tracks {
        lines.push(t.track.clone());
        lines.push(t.entries.len().to_string());
        for e in &t.entries {
            lines.push(if e.date.is_empty() { "01/01/98".to_string() } else { e.date.clone() });
            lines.push(e.driver.clone());
            lines.push(e.truck.clone());
            let time = if e.time.is_finite() { e.time } else { 0.0 };
            lines.push(js::num(crate::js::round(time * 100.0) / 100.0));
            lines.push(short(e.points));
            lines.push(short(e.skill));
            lines.push(if e.summit { "1" } else { "0" }.to_string());
        }
    }
    let text = format!("{}\n", lines.join("\n"));
    // `charCodeAt(i) & 0xff`: UTF-16 code units, each kept to its low byte.
    let plain: Vec<u8> = text.encode_utf16().map(|u| u as u8).collect();
    encipher_high_scores(&plain)
}
