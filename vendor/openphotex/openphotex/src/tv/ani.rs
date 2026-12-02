//! Ports `src/tv/ani.ts`: `.ANI` animated texture definitions (Terminal Velocity, Fury3, F!Zone; MTM2 levels use
//! the same layout as `DATA\<stem>.ANI`).
//!
//! Plain ASCII, CRLF, count-prefixed. Each animation names the texture slot it replaces, then its frame count and
//! rate, then the frames:
//!
//! ```text
//! <animationCount>
//!   <base texture name>
//!   <frameCount>,<rate>
//!   <frame 1 name>
//!   ...
//!   <frame N name>
//! ```
//!
//! The rate is 16.16 fixed point (16384 in shipped content). Its unit is not recorded, so viewers read it as a
//! rate relative to [`ANIMATION_BASE_FPS`] at 16384.

use super::coords::to_data_lines;
use crate::js::{number_to_string, parse_int};
use serde::Serialize;

/// Frames per second at rate 16384, scaled linearly by an animation's own rate. Ports `ANIMATION_BASE_FPS`.
pub const ANIMATION_BASE_FPS: f64 = 8.0;
const ANIMATION_BASE_RATE: f64 = 16384.0;

/// One animated texture: its base slot, frames and rate (16.16), and the viewer-rate fps. Ports
/// `TextureAnimation`. Names are upper-cased as the TS does (`toUpperCase`).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextureAnimation {
    pub base_name: String,
    pub frames: Vec<String>,
    /// A JavaScript number: `parseInt` of the file's rate field, 16384 when missing or not a number.
    pub rate: f64,
    pub fps: f64,
}

/// Parses a `.ANI` file into animation records. Ports `parseAnimations`.
///
/// Returns an empty list rather than failing on malformed input: a count that is not a number, negative or above
/// 1024. Reading stops at a blank base name or a frame count outside 1..=256; animations with fewer than two
/// frames are skipped.
pub fn parse_animations(bytes: &[u8]) -> Vec<TextureAnimation> {
    if bytes.is_empty() {
        return Vec::new();
    }
    let lines = to_data_lines(bytes);
    let line = |i: usize| lines.get(i).map(String::as_str);
    let mut i = 0;
    while i < lines.len() && lines[i].is_empty() {
        i += 1;
    }
    // parseInt(undefined) is NaN.
    let count = line(i).map_or(f64::NAN, parse_int);
    if !count.is_finite() || count < 0.0 || count > 1024.0 {
        return Vec::new();
    }
    i += 1;

    let mut animations = Vec::new();
    let mut n = 0.0;
    while n < count && i < lines.len() {
        n += 1.0;
        let base_name = line(i).unwrap_or("").to_uppercase();
        if base_name.is_empty() {
            break;
        }
        i += 1;
        let header = line(i).unwrap_or("");
        let mut parts = header.split(',');
        let frame_count = parse_int(parts.next().unwrap_or(""));
        let rate = parse_int(parts.next().unwrap_or(""));
        if !frame_count.is_finite() || !(1.0..=256.0).contains(&frame_count) {
            break;
        }
        i += 1;
        let mut frames = Vec::new();
        let mut k = 0.0;
        while k < frame_count && i < lines.len() {
            frames.push(lines[i].to_uppercase());
            k += 1.0;
            i += 1;
        }
        if frames.len() < 2 {
            continue; // a single frame is a still, nothing to animate
        }
        let rate = if rate.is_finite() { rate } else { ANIMATION_BASE_RATE };
        animations.push(TextureAnimation {
            base_name,
            frames,
            rate,
            fps: ANIMATION_BASE_FPS * (rate / ANIMATION_BASE_RATE),
        });
    }
    animations
}

/// Writes a `.ANI`: the count, then for each animation its base texture, `frameCount,rate` (the rate truncated
/// toward zero, written as JavaScript's `String` does) and the frame names, each line ending CRLF. Ports
/// `writeAnimations`; `fps` is ignored.
///
/// Each character is stored as the low byte of its first UTF-16 code unit, as the TS does
/// (`charCodeAt(0) & 0xff`), so text outside Latin-1 is not preserved.
pub fn write_animations(animations: &[TextureAnimation]) -> Vec<u8> {
    let mut lines = vec![animations.len().to_string()];
    for animation in animations {
        lines.push(animation.base_name.clone());
        lines.push(format!("{},{}", animation.frames.len(), number_to_string(animation.rate.trunc())));
        lines.extend(animation.frames.iter().cloned());
    }
    let mut out = Vec::new();
    for line in &lines {
        out.extend(line.chars().map(low_byte));
        out.extend_from_slice(b"\r\n");
    }
    out
}

/// `c.charCodeAt(0) & 0xff` for one code point: the high surrogate's low byte past the BMP.
fn low_byte(c: char) -> u8 {
    let code = c as u32;
    let unit = if code > 0xFFFF { 0xD800 + ((code - 0x10000) >> 10) } else { code };
    (unit & 0xFF) as u8
}
