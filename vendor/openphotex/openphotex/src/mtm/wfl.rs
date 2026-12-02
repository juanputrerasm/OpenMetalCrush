//! Ports `src/mtm/wfl.ts`: `WORLD\<stem>.WFL`, Community Patch 4 beta 0.53's waterfalls.
//!
//! Each fall is a crest line of 2 to 8 points that water pours over, fed by a lake from the .WTR (source = lake
//! index + 1) or by nothing (source 0, a "spring" at its own height). The engine walks the water from the crest and
//! builds the sheet itself; the file holds only what the author set. Up to 64 falls a track.
//!
//! Layout, little-endian (Traxx 1.7.3 TrackPODFalls.cpp BuildWFL / ParseWFL):
//!
//! ```text
//! 0    "MWFL"
//! 4    u16 major = 1 for a 256-cell world, 2 for a 512-cell one (track format version 6, section
//!      9.3: the world's size picks it; 0 and a newer major are refused)
//! 6    u16 minor = 0, or 1 when the records carry the mist size or a rough-water speed (v1.1, v2.1)
//! 8    u32 header size = 32
//! 12   u32 chunk count = 1
//! 16   u16 tiles X, u16 tiles Z: 256 x 256 in version 1, 512 x 512 in version 2
//! 20   12 bytes zero
//! 32   directory, 16 bytes an entry: id[4], u32 version = 1, u32 offset, u32 size.
//!      Unknown ids are skipped. The first FALL entry is the one even when it is unusable (past
//!      the end, or version not 1), and then the file has no falls.
//!
//! FALL u32 count (at most 64), u16 stride (128, or 132 in v1.1), u16 0, then per fall:
//!       0   u8 id (index + 1; readers ignore it)
//!       1   u8 source (lake index + 1, 0 a spring)
//!       2   u8 point count (2..8; any other count rejects the whole file)
//!       3   u8 0
//!       4   u16 flags (1 freeze in snow, 2 splash: foam and droplets, 4 sound)
//!       6   u16 flow speed at the crest, 1/16 ft/s
//!       8   u32 crest height, 0.5 ft units (for a lake-fed fall its lake's height when written;
//!           the lake's own height wins); i32 in version 2
//!       12  8 x (u32 x, u32 z) crest points, 1/16 ft, below 16 W (0..131071 in version 1); unused
//!           points zero
//!       76  u8 opacity %, 77 u8 mist %, 78 u8 sound volume %, 79 u8 0
//!       80  char[16] sound stem (SOUND\<stem>.WAV; empty = no sound of its own), NUL-padded
//!       96  char[16] texture stem (a pod texture or .ANI base name; empty = the default), NUL-padded
//!       112 16 bytes zero
//!       v1.1 only: 128 u8 mist depth %, 129 u8 mist height % (0 means 100, capped at 250),
//!                  130 u8 rough from: where the whitewater starts, ft/s (0 = the engine's default 25,
//!                  1..250 ft/s, 255 = rough water off; 251..254 are invalid and beta 0.53 hotfix 3
//!                  treats them as 0), 131 u8 0
//! ```
//!
//! Errors are the TS `RangeError`s, as the code `"RangeError"`.

use super::wtr::{is_integer, wtr_height_range, V6HeightWindow};
use crate::js;
use serde::Serialize;

pub const WFL_MAGIC: &str = "MWFL";
pub const WFL_HEADER: usize = 32;
pub const WFL_DIRENTRY: usize = 16;
pub const WFL_CHUNKHEAD: usize = 8;
pub const WFL_STRIDE: usize = 128;
pub const WFL_STRIDE_V11: usize = 132;
pub const WFL_MAX_FALLS: usize = 64;
pub const WFL_MAX_POINTS: usize = 8;
pub const WFL_NAME_LEN: usize = 16;
/// Feet per crest point unit.
pub const WFL_POINT_FT: f64 = 1.0 / 16.0;
/// Feet per second per flow speed unit.
pub const WFL_SPEED_FT: f64 = 1.0 / 16.0;
/// Feet per crest height unit (the .WTR / .LVL water scale).
pub const WFL_HEIGHT_FT: f64 = 0.5;
pub const WFL_FLAG_FREEZE: u16 = 1;
pub const WFL_FLAG_SPLASH: u16 = 2;
pub const WFL_FLAG_SOUND: u16 = 4;
/// Rough from: 0 = the engine's default speed, 255 = rough water off.
pub const WFL_ROUGH_DEFAULT: u8 = 0;
pub const WFL_ROUGH_OFF: u8 = 255;
/// The engine's default rough-from speed, ft/s (beta 0.53 hotfix 3).
pub const WFL_ROUGH_DEFAULT_FT: f64 = 25.0;

const RANGE: &str = "RangeError";

/// A crest point, 1/16 ft.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WflPoint {
    pub x: u32,
    pub z: u32,
}

/// One fall.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WflFall {
    /// The record's id byte (index + 1 as written; readers ignore it).
    pub id: u8,
    /// Source lake index + 1, or 0 for a spring.
    pub source: u8,
    pub flags: u16,
    pub freeze: bool,
    pub splash: bool,
    pub sound: bool,
    /// Flow speed at the crest, 1/16 ft/s.
    pub speed: u16,
    pub speed_ft_per_sec: f64,
    /// Crest height, 0.5 ft units.
    pub height: i64,
    pub height_ft: f64,
    /// Crest points in 1/16 ft, as stored.
    pub points: Vec<WflPoint>,
    pub opacity: u8,
    pub mist: u8,
    pub volume: u8,
    /// Mist depth and height %, 100 when the file is v1.0.
    pub mist_depth: u8,
    pub mist_height: u8,
    /// Rough from, the byte as stored (0 when the file is v1.0): 0 default, 1..250 ft/s, 255 off, 251..254 invalid.
    pub rough_from: u8,
    pub sound_name: String,
    pub texture_name: String,
}

/// A parsed .WFL.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Wfl {
    pub major: u16,
    /// The header's tiles a side: 256 in version 1, N in version 2.
    pub cells: u16,
    pub minor: u16,
    pub stride: u16,
    pub falls: Vec<WflFall>,
}

fn r16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn r32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

fn read_name(b: &[u8], o: usize) -> String {
    // Traxx copies the 16 bytes and forces the last to NUL: at most 15 characters. `String.fromCharCode`: Latin-1.
    b[o..o + WFL_NAME_LEN - 1]
        .iter()
        .take_while(|&&c| c != 0)
        .map(|&c| c as char)
        .collect()
}

/// Whether `bytes` starts with "MWFL". `isWfl`.
pub fn is_wfl(bytes: &[u8]) -> bool {
    bytes.starts_with(b"MWFL")
}

/// Read a .WFL with Traxx 1.7.1's rules; a file Traxx would refuse is an error. Version 2 (track format version 6,
/// section 9.3) holds N x N in its header and i32 crest heights. `cells`, the track's world size, refuses a file
/// authored for another one (a version 1 file is 256). `parseWfl`.
pub fn parse_wfl(bytes: &[u8], cells: Option<u32>) -> Result<Wfl, String> {
    if bytes.len() < WFL_HEADER || !is_wfl(bytes) {
        return Err(RANGE.into());
    }
    let len = bytes.len() as u64;
    let major = r16(bytes, 4);
    if major == 0 || major > 2 {
        return Err(RANGE.into());
    }
    let header_cells = r16(bytes, 16);
    let size_ok =
        r16(bytes, 18) == header_cells && header_cells == if major == 1 { 256 } else { 512 };
    if !size_ok || cells.is_some_and(|c| c != header_cells as u32) {
        return Err(RANGE.into());
    }
    let header_size = r32(bytes, 8) as u64;
    let count = r32(bytes, 12) as u64;
    if header_size < WFL_HEADER as u64
        || header_size > len
        || count > (len - header_size) / WFL_DIRENTRY as u64
    {
        return Err(RANGE.into());
    }
    let mut chunk: Option<(usize, u64)> = None;
    for i in 0..count {
        let e = (header_size + i * WFL_DIRENTRY as u64) as usize;
        if &bytes[e..e + 4] != b"FALL" {
            continue;
        }
        let (v, o, s) = (
            r32(bytes, e + 4),
            r32(bytes, e + 8) as u64,
            r32(bytes, e + 12) as u64,
        );
        if o <= len && s <= len - o && v == 1 {
            chunk = Some((o as usize, s));
        }
        break; // the first FALL entry is claimed even when it is unusable
    }
    let Some((off, size)) = chunk.filter(|c| c.1 >= WFL_CHUNKHEAD as u64) else {
        return Err(RANGE.into());
    };
    let n = r32(bytes, off) as u64;
    let stride = r16(bytes, off + 4);
    if (stride as usize) < WFL_STRIDE
        || n > WFL_MAX_FALLS as u64
        || n * stride as u64 > size - WFL_CHUNKHEAD as u64
    {
        return Err(RANGE.into());
    }
    let v11 = stride as usize >= WFL_STRIDE_V11;
    let size11 = |v: u8| if v != 0 { v.min(250) } else { 100 };
    let mut falls = Vec::new();
    for i in 0..n as usize {
        let r = off + WFL_CHUNKHEAD + i * stride as usize;
        let np = bytes[r + 2] as usize;
        if !(2..=WFL_MAX_POINTS).contains(&np) {
            return Err(RANGE.into());
        }
        let flags = r16(bytes, r + 4);
        let speed = r16(bytes, r + 6);
        let height = if major >= 2 {
            r32(bytes, r + 8) as i32 as i64
        } else {
            r32(bytes, r + 8) as i64
        };
        let points = (0..np)
            .map(|k| WflPoint {
                x: r32(bytes, r + 12 + 8 * k),
                z: r32(bytes, r + 16 + 8 * k),
            })
            .collect();
        falls.push(WflFall {
            id: bytes[r],
            source: bytes[r + 1],
            flags,
            freeze: flags & WFL_FLAG_FREEZE != 0,
            splash: flags & WFL_FLAG_SPLASH != 0,
            sound: flags & WFL_FLAG_SOUND != 0,
            speed,
            speed_ft_per_sec: speed as f64 * WFL_SPEED_FT,
            height,
            height_ft: height as f64 * WFL_HEIGHT_FT,
            points,
            opacity: bytes[r + 76],
            mist: bytes[r + 77],
            volume: bytes[r + 78],
            mist_depth: if v11 { size11(bytes[r + 128]) } else { 100 },
            mist_height: if v11 { size11(bytes[r + 129]) } else { 100 },
            rough_from: if v11 { bytes[r + 130] } else { 0 },
            sound_name: read_name(bytes, r + 80),
            texture_name: read_name(bytes, r + 96),
        });
    }
    Ok(Wfl {
        major,
        cells: header_cells,
        minor: r16(bytes, 6),
        stride,
        falls,
    })
}

/// A fall to write. Numbers are taken as the TS takes them (checked where it checks, else stored with its typed
/// store conversions); `None` is the TS `undefined`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WflWriteFall {
    pub source: f64,
    pub flags: f64,
    pub speed: f64,
    /// The height to store: Traxx writes the effective one (the lake's for a lake-fed fall).
    pub height: f64,
    /// (x, z) crest points, 1/16 ft.
    pub points: Vec<(f64, f64)>,
    pub opacity: f64,
    pub mist: f64,
    pub volume: f64,
    /// 0 or 100 is the default; anything else makes the file v1.1.
    pub mist_depth: Option<f64>,
    pub mist_height: Option<f64>,
    /// Rough from (byte 130): 0 (the default) keeps v1.0; anything else makes the file v1.1.
    pub rough_from: Option<f64>,
    pub sound_name: Option<String>,
    pub texture_name: Option<String>,
}

fn put_name(out: &mut [u8], o: usize, name: &str) -> Result<(), String> {
    // The TS counts UTF-16 units and refuses any above 255 (a surrogate pair is two such units).
    if name.encode_utf16().count() > WFL_NAME_LEN - 1 {
        return Err(RANGE.into());
    }
    for (i, c) in name.chars().enumerate() {
        let c = c as u32;
        if c == 0 || c > 255 {
            return Err(RANGE.into());
        }
        out[o + i] = c as u8;
    }
    Ok(())
}

/// Whether a fall's height fits version 1, the 256-cell world's file: 0..4096 half-feet (the engine accepts
/// 1..4096; 0 is left to its record check, as Traxx writes it). With `height_window` (a 256-cell .SI3's step and
/// base) a height in the track's window 2 * base + 1 .. 2 * (base + 65536 / step) fits too, as with the lakes
/// (`wtr_v1_height_ok`). `wflFallFitsV1`.
pub fn wfl_fall_fits_v1(height: f64, height_window: Option<V6HeightWindow>) -> bool {
    if !is_integer(height) {
        return false;
    }
    if (0.0..=4096.0).contains(&height) {
        return true;
    }
    let Some(w) = height_window else { return false };
    let [lo, hi] = wtr_height_range(2, w.step, w.base);
    height >= lo && height <= hi
}

/// Write a .WFL exactly as Traxx 1.7.3 lays one out: v1.0 (128-byte records) unless some fall's mist depth or
/// height is neither 0 nor 100, or its rough from is not 0, then v1.1 (132). Fall i gets id i + 1. Validation of
/// the falls themselves (crest shape, source, names in the pod) is the caller's: this checks only what the file
/// cannot hold.
///
/// `cells` is the world's size (track format version 6, default 256), and it picks the version (section 9.3): 256
/// writes version 1 (a fall above 4096 half-feet fails, unless it is in `height_window`, the 256-cell .SI3's height
/// window), 512 version 2. `writeWfl`.
pub fn write_wfl(
    falls: &[WflWriteFall],
    cells: Option<f64>,
    height_window: Option<V6HeightWindow>,
) -> Result<Vec<u8>, String> {
    if falls.is_empty() || falls.len() > WFL_MAX_FALLS {
        return Err(RANGE.into());
    }
    let cells = cells.unwrap_or(256.0);
    if cells != 256.0 && cells != 512.0 {
        return Err(RANGE.into());
    }
    let major: u16 = if cells == 512.0 { 2 } else { 1 };
    let point_limit = 16.0 * 32.0 * cells;
    let custom = |v: Option<f64>| v.is_some_and(|v| v != 0.0 && v != 100.0);
    let stride = if falls.iter().any(|f| {
        custom(f.mist_depth) || custom(f.mist_height) || f.rough_from.unwrap_or(0.0) != 0.0
    }) {
        WFL_STRIDE_V11
    } else {
        WFL_STRIDE
    };
    let chunk_off = WFL_HEADER + WFL_DIRENTRY;
    let chunk_size = WFL_CHUNKHEAD + falls.len() * stride;
    let mut out = vec![0u8; chunk_off + chunk_size];
    let w16 = |out: &mut [u8], o: usize, v: u16| out[o..o + 2].copy_from_slice(&v.to_le_bytes());
    let w32 = |out: &mut [u8], o: usize, v: u32| out[o..o + 4].copy_from_slice(&v.to_le_bytes());
    out[..4].copy_from_slice(b"MWFL");
    w16(&mut out, 4, major);
    w16(&mut out, 6, if stride == WFL_STRIDE_V11 { 1 } else { 0 });
    w32(&mut out, 8, WFL_HEADER as u32);
    w32(&mut out, 12, 1);
    w16(&mut out, 16, cells as u16);
    w16(&mut out, 18, cells as u16);
    out[WFL_HEADER..WFL_HEADER + 4].copy_from_slice(b"FALL");
    w32(&mut out, WFL_HEADER + 4, 1);
    w32(&mut out, WFL_HEADER + 8, chunk_off as u32);
    w32(&mut out, WFL_HEADER + 12, chunk_size as u32);
    w32(&mut out, chunk_off, falls.len() as u32);
    w16(&mut out, chunk_off + 4, stride as u16);
    let byte = |x: f64| {
        if is_integer(x) && (0.0..=255.0).contains(&x) {
            Ok(x as u8)
        } else {
            Err(String::from(RANGE))
        }
    };
    for (i, f) in falls.iter().enumerate() {
        let p = chunk_off + WFL_CHUNKHEAD + i * stride;
        if f.points.len() < 2 || f.points.len() > WFL_MAX_POINTS {
            return Err(RANGE.into());
        }
        out[p] = (i + 1) as u8;
        out[p + 1] = byte(f.source)?;
        out[p + 2] = f.points.len() as u8;
        w16(&mut out, p + 4, (js::to_int32(f.flags) & 0xffff) as u16);
        w16(&mut out, p + 6, (js::to_int32(f.speed) & 0xffff) as u16);
        if major == 1 && !wfl_fall_fits_v1(f.height, height_window) {
            return Err(RANGE.into());
        }
        if !is_integer(f.height) {
            return Err(RANGE.into());
        }
        // `height >>> 0` (setUint32) and setInt32 store the same bytes.
        w32(&mut out, p + 8, js::to_uint32(f.height));
        for (k, &(x, z)) in f.points.iter().enumerate() {
            if !(is_integer(x)
                && is_integer(z)
                && x >= 0.0
                && z >= 0.0
                && x < point_limit
                && z < point_limit)
            {
                return Err(RANGE.into());
            }
            w32(&mut out, p + 12 + 8 * k, js::to_uint32(x));
            w32(&mut out, p + 16 + 8 * k, js::to_uint32(z));
        }
        out[p + 76] = byte(f.opacity)?;
        out[p + 77] = byte(f.mist)?;
        out[p + 78] = byte(f.volume)?;
        put_name(&mut out, p + 80, f.sound_name.as_deref().unwrap_or(""))?;
        put_name(&mut out, p + 96, f.texture_name.as_deref().unwrap_or(""))?;
        if stride == WFL_STRIDE_V11 {
            // `f.mistDepth ? byte(...) : 100`: 0, NaN and undefined are falsy.
            let truthy = |v: Option<f64>| v.filter(|v| *v != 0.0 && !v.is_nan());
            out[p + 128] = match truthy(f.mist_depth) {
                Some(v) => byte(v)?,
                None => 100,
            };
            out[p + 129] = match truthy(f.mist_height) {
                Some(v) => byte(v)?,
                None => 100,
            };
            out[p + 130] = byte(f.rough_from.unwrap_or(0.0))?;
        }
    }
    Ok(out)
}

/// A fall's crest points in feet (a point is stored in 1/16 ft). `wflPointsFt`.
pub fn wfl_points_ft(fall: &WflFall) -> Vec<[f64; 2]> {
    fall.points
        .iter()
        .map(|p| [p.x as f64 * WFL_POINT_FT, p.z as f64 * WFL_POINT_FT])
        .collect()
}
