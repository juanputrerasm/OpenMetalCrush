//! Ports `src/evo/lte.ts`: 4x4 Evolution 1 Lite tracks (`.LTE`), a custom track in one LZW-compressed file that
//! borrows a stock world's level, tiles, art and models. Not MTM2's light grid of the same extension.
//!
//! The LZW stream (the game's `CLZWDictionary`): bits least significant first; a dictionary of the 256 bytes, code
//! width 8 growing by a bit when an entry is added at a power-of-two count; each code read against the count with
//! the bits `count - 1` lacks left out until a stored 0 is met where it has a 1; up to 0x8000 entries, the add that
//! finds it full empties it. Decoded: `LTE 1\n`, the base world, an Evo 1 .SIT, then hMin, hMax (int32), 256 x 256
//! height bytes and two 256 x 256 planes of tile numbers (low bytes, then high bytes).

use crate::text::{decode_latin1, js_trim};
use serde::Serialize;

pub const EVO_LITE_GRID: usize = 256;
pub const EVO_LITE_TERRAIN_BYTES: usize = 8 + 3 * EVO_LITE_GRID * EVO_LITE_GRID;
pub const EVO_LITE_MAX_FILE: usize = 0x18800;
pub const EVO_LZW_MAX_OUTPUT: usize = 1 << 26;
pub const EVO_LZW_ENTRIES: usize = 0x8000;

/// A Lite track. `EvoLite`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EvoLite {
    pub version: f64,
    /// The stock world it borrows from, as written (`ZONA`).
    pub base_world: String,
    /// The Evo 1 .SIT, for `parse_evo_sit`.
    pub sit_bytes: Vec<u8>,
    pub h_min: i32,
    pub h_max: i32,
    /// 256 x 256 corner heights in .RAW units (1/32 ft), rows along z.
    pub heights: Vec<u16>,
    /// 256 x 256 tile numbers (into `<base>.tex`).
    pub tiles: Vec<u16>,
}

/// Decode the game's LZW stream. `Err` (the message) on a bad code or an output past `EVO_LZW_MAX_OUTPUT`.
/// `decodeEvoLzw`.
pub fn decode_evo_lzw(data: &[u8]) -> Result<Vec<u8>, String> {
    let (mut pos, mut buffer, mut bits) = (0usize, 0u32, 0u32);
    let mut bit = || -> Option<u32> {
        if bits == 0 {
            if pos >= data.len() {
                return None;
            }
            buffer = data[pos] as u32;
            pos += 1;
            bits = 8;
        }
        let b = buffer & 1;
        buffer >>= 1;
        bits -= 1;
        Some(b)
    };
    let mut prefix = vec![0i32; EVO_LZW_ENTRIES];
    let mut last = vec![0u8; EVO_LZW_ENTRIES];
    let mut length = vec![0usize; EVO_LZW_ENTRIES];
    for i in 0..256 {
        prefix[i] = -1;
        last[i] = i as u8;
        length[i] = 1;
    }
    let (mut count, mut width) = (256usize, 8u32);
    let mut out: Vec<u8> = Vec::with_capacity(1024.max(data.len() * 4));
    let mut previous: i64 = -1;
    let write = |out: &mut Vec<u8>, code: usize, prefix: &[i32], last: &[u8], length: &[usize]| -> Result<u8, String> {
        let n = length[code];
        if out.len() + n > EVO_LZW_MAX_OUTPUT {
            return Err("LZW: output too large".into());
        }
        let start = out.len();
        out.resize(start + n, 0);
        let mut c = code as i32;
        for k in (0..n).rev() {
            out[start + k] = last[c as usize];
            c = prefix[c as usize];
        }
        Ok(out[start])
    };
    loop {
        // One code against the dictionary's count.
        let top = count - 1;
        let (mut code, mut free, mut ended) = (0usize, false, false);
        for b in (0..width).rev() {
            let mask = 1usize << b;
            if !free && top & mask == 0 {
                continue;
            }
            match bit() {
                None => {
                    ended = true;
                    break;
                }
                Some(1) => code |= mask,
                Some(_) => {
                    if !free {
                        free = true;
                    }
                }
            }
        }
        if ended {
            break;
        }
        let first;
        if code < count {
            first = write(&mut out, code, &prefix, &last, &length)?;
        } else if code == count && previous >= 0 {
            first = write(&mut out, previous as usize, &prefix, &last, &length)?;
            if out.len() + 1 > EVO_LZW_MAX_OUTPUT {
                return Err("LZW: output too large".into());
            }
            out.push(first);
        } else {
            return Err(format!("LZW: code {code} with {count} entries"));
        }
        if previous >= 0 {
            if count >= EVO_LZW_ENTRIES {
                count = 256;
                width = 8;
                previous = -1;
                continue;
            }
            if count & (count - 1) == 0 {
                width += 1;
            }
            prefix[count] = previous as i32;
            last[count] = first;
            length[count] = length[previous as usize] + 1;
            count += 1;
        }
        previous = code as i64;
    }
    Ok(out)
}

/// The decoded text's first line, when it is a Lite track's (`LTE <n>`).
fn lite_version(decoded: &[u8]) -> Option<f64> {
    let head = decode_latin1(&decoded[..decoded.len().min(16)]);
    let rest = head.strip_prefix("LTE ")?;
    let n = rest.bytes().take_while(u8::is_ascii_digit).count();
    if n == 0 {
        return None;
    }
    let tail = &rest[n..];
    (tail.starts_with('\n') || tail.starts_with("\r\n")).then(|| rest[..n].parse().ok()).flatten()
}

/// Whether a file is a Lite track (its decoded start reads `LTE <n>`). `isEvoLite`.
pub fn is_evo_lite(bytes: &[u8]) -> bool {
    if bytes.is_empty() || bytes.len() > EVO_LITE_MAX_FILE {
        return false;
    }
    decode_evo_lzw(&bytes[..bytes.len().min(32)]).ok().and_then(|d| lite_version(&d)).is_some()
}

/// Read a Lite track. `Err` (the message) when it is not one. `parseEvoLte`.
pub fn parse_evo_lte(bytes: &[u8], source_name: &str) -> Result<EvoLite, String> {
    let decoded = decode_evo_lzw(bytes)?;
    let Some(version) = lite_version(&decoded) else {
        return Err(format!("{source_name}: not a 4x4 Evolution Lite track (no \"LTE\" line)"));
    };
    if version != 1.0 {
        return Err(format!("{source_name}: Lite track version {} (only 1 is known)", crate::js::number_to_string(version)));
    }
    let nl = |from: usize| decoded[from.min(decoded.len())..].iter().position(|&b| b == 0x0a).map(|k| k + from);
    let mut at = nl(0).map_or(0, |k| k + 1);
    let Some(end) = nl(at) else { return Err(format!("{source_name}: no base world line")) };
    let base_world = js_trim(&decode_latin1(&decoded[at..end])).to_string();
    at = end + 1;
    let terrain_at = decoded.len() as i64 - EVO_LITE_TERRAIN_BYTES as i64;
    if terrain_at <= at as i64 {
        return Err(format!("{source_name}: too short for the terrain ({} bytes decoded)", decoded.len()));
    }
    let t = terrain_at as usize;
    let h_min = i32::from_le_bytes(decoded[t..t + 4].try_into().unwrap());
    let h_max = i32::from_le_bytes(decoded[t + 4..t + 8].try_into().unwrap());
    let cells = EVO_LITE_GRID * EVO_LITE_GRID;
    let plane = |k: usize| &decoded[t + 8 + k * cells..t + 8 + (k + 1) * cells];
    let (hb, low, high) = (plane(0), plane(1), plane(2));
    let (lo, hi) = (h_min as i64, h_max as i64);
    let heights = (0..cells)
        .map(|i| {
            let b = hb[i] as i64;
            let h = if lo == hi { lo - 1 + b / 255 } else { lo + (b * (hi - lo)) / 255 };
            (h & 0xffff) as u16
        })
        .collect();
    let tiles = (0..cells).map(|i| (low[i] as u16 + high[i] as u16 * 256) & 0xfff).collect();
    Ok(EvoLite { version, base_world, sit_bytes: decoded[at..t].to_vec(), h_min, h_max, heights, tiles })
}
