//! Ports `src/sim/cp4/falls.ts`: Community Patch 4's waterfalls (OpenMTM2 docs/CP4_EXE_ANALYSIS.md 12 for beta
//! 0.53 and 16 for its hotfix 3, read from monster.exe and trid3d11.dll; its author published no source code).
//!
//! The .WFL holds only crests (`openphotex::mtm::wfl`); the engine builds each fall's sheet at load by walking water
//! from the crest over the terrain into the water, and this module is that build as hotfix 3 does it: the record
//! checks and REFUSED reasons (12.1.2, 12.1.4, roughFrom 16.2.2), the walk (12.2.4), the trailing-flat trim
//! (12.2.5), the per-row air flags and the dry landing row (16.3.2), the spacing, budget (with the back face, 16.3.3)
//! and shortening (12.2.6), the 16-float vertices with the sink vertex (12.2.7); then the hotfix's sheet
//! (`fall_sheet`), the foam strip (12.2.10), the landings, one per stream (16.3.12); then the mist fog volumes per
//! stream (16.4), the sound (12.7) and the looks (12.8) as plain data. The droplets' emitter is `fall_droplets`
//! (16.5). Falls never touch the simulation (12.10).
//!
//! Feet throughout, unwrapped from the crest's point 0 (positions may leave [0, W); the ground and water lookups
//! wrap). W is 8,192 ft, or 32 N ft for a track format version 6 world of N cells, whose .WFL version 2 takes every
//! world constant from N. The engine computes in floats; this computes in doubles and stores the buffer as f32, so
//! counts and rules match and values agree to float precision.

// The TS tests `!(a < b)` on purpose: they hold for NaN, which `a >= b` does not.
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use super::fall_sheet::{build_fall_sheet, fall_count_back, Sheet, SheetColumn, SheetOptions};
use openphotex::js::{round, to_int32};
use openphotex::mtm::heights::Mtm2TerrainMode;
use openphotex::mtm::sit::SitFog;
use openphotex::mtm::wfl::{WflFall, WflPoint};
use serde::Serialize;

// ---- Constants ----

/// Column spacings tried in order, ft (12.2.2).
pub const FALL_SPACINGS_FT: [f64; 5] = [2.0, 3.0, 4.0, 6.0, 8.0];
/// A spacing with more columns than this has none (12.2.2).
pub const FALL_MAX_COLUMNS: usize = 1100;
/// Floats per vertex (64 bytes).
pub const FALL_VERTEX_FLOATS: usize = 16;
/// Vertex budget of one fall (16.2.3; beta 0.53's was 16384).
pub const FALL_MAX_FALL_VERTICES: usize = 32768;
/// The track's vertex buffer (16 MiB of 64-byte vertices) and index buffer (6 MiB of u32).
pub const FALL_MAX_TRACK_VERTICES: usize = 262144;
pub const FALL_MAX_TRACK_INDICES: usize = 1572864;
/// Falls built at most (and records accepted at most).
pub const FALL_MAX_BUILT: usize = 64;
/// Rows a column walk can emit: row 0, 4000 steps, the sink.
pub const FALL_MAX_ROWS: usize = 4002;

/// The walk's constants (12.2.4, 12.2.5, 12.2.7). `FALL_WALK`.
#[derive(Clone, Copy, Debug)]
pub struct FallWalk;

impl FallWalk {
    pub const DT: f64 = 1.0 / 60.0;
    /// Added to vy each step after the move (-32 ft/s^2 * dt).
    pub const GRAVITY_PER_STEP: f64 = -32.0 / 60.0;
    pub const STEPS: u32 = 4000;
    /// The sheet stays this far above the ground when draped.
    pub const DRAPE_FT: f64 = 0.3;
    /// Every component of v, each draped step.
    pub const DRAG: f64 = 0.98;
    /// Not draped: air 1 when higher than this above the drape height.
    pub const AIR_GAP_FT: f64 = 0.05;
    /// Comes to rest when draped, the ground normal's y above cos 5 deg and |v| below this.
    pub const REST_COS: f64 = 0.9961947;
    pub const REST_SPEED_FT_PER_SEC: f64 = 2.0;
    /// The trim's "flat contact": air 0 and the ground normal's y above cos 10 deg.
    pub const FLAT_COS: f64 = 0.9848078;
    /// The trim keeps this much path past where the water got within `TRIM_RISE_FT` of its final height.
    pub const TRIM_PATH_FT: f64 = 8.0;
    pub const TRIM_RISE_FT: f64 = 1.0;
    /// The sink vertex goes this far below the water row.
    pub const SINK_FT: f64 = 4.0;
    /// Speed smoothing: prev * exp(-chord / this).
    pub const SPEED_DECAY_FT: f64 = 8.0;
    /// The end fade on a column without a sink: (path left) / this.
    pub const END_FADE_FT: f64 = 6.0;
}
use FallWalk as W;

/// The vertex layout as the shader reads it (12.0.1, 12.2.7): float offsets. `FALL_VERTEX`.
#[derive(Clone, Copy, Debug)]
pub struct FallVertex;

impl FallVertex {
    pub const POS_X: usize = 0;
    pub const POS_Y: usize = 1;
    pub const POS_Z: usize = 2;
    pub const U: usize = 3;
    pub const TAU: usize = 4;
    pub const SPEED: usize = 5;
    pub const AIR: usize = 6;
    pub const EDGE: usize = 7;
    pub const END: usize = 8;
    pub const KIND: usize = 9;
    pub const FALL: usize = 10;
    pub const DROP: usize = 11;
    pub const NORMAL_X: usize = 12;
    pub const NORMAL_Y: usize = 13;
    pub const NORMAL_Z: usize = 14;
    pub const PATH: usize = 15;
}
/// The vertex `kind` field: the sheet and its ribbons, the foam strip, the slab's back face (16.3.10).
pub const FALL_KIND_SHEET: u8 = 0;
pub const FALL_KIND_FOAM: u8 = 1;
pub const FALL_KIND_BACK: u8 = 2;
/// Vertex positions are in this many units a foot, relative to the fall's anchor.
pub const FALL_VERTEX_UNITS_PER_FT: f64 = 256.0;

/// The streams (landings) a fall keeps at most (16.3.12).
pub const FALL_MAX_STREAMS: usize = 4;

/// Column end kinds (12.2.4): 1 water, 2 at rest on the ground, 3 out of steps.
pub const FALL_END_WATER: u8 = 1;
pub const FALL_END_REST: u8 = 2;
pub const FALL_END_LIMIT: u8 = 3;

/// The record flags (12.1.2).
pub const FALL_FLAG_FREEZE: u16 = 1;
pub const FALL_FLAG_SPLASH: u16 = 2;
pub const FALL_FLAG_SOUND: u16 = 4;

/// The weather that is Snow (FREEZE stops sound, mist snow bit, droplets, rings; look 3).
pub const FALL_WEATHER_SNOW: u32 = 5;

// ---- Ground and water ----

/// One loaded lake: its id (1..255) and height in half feet. A `FallLakes` entry.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct FallLake {
    pub id: f64,
    pub height: f64,
}

/// The loaded lake table and tile map (a parsed .WTR fits): the lakes the WTR loader kept. `FallLakes`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FallLakes<'a> {
    pub lakes: &'a [FallLake],
    /// N x N lake ids, index z * N + x.
    pub tile_map: Option<&'a [u8]>,
    /// The world's cells a side, N (track format version 6); 256 when `None`.
    pub cells: Option<usize>,
}

/// Height samples in 1/128 ft as the caller holds them: u16 as CP4 reads them, or a version 6 track's 32-bit h128.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FallSamples<'a> {
    U16(&'a [u16]),
    I32(&'a [i32]),
    F64(&'a [f64]),
}

impl FallSamples<'_> {
    fn len(&self) -> usize {
        match self {
            FallSamples::U16(v) => v.len(),
            FallSamples::I32(v) => v.len(),
            FallSamples::F64(v) => v.len(),
        }
    }
    fn get(&self, i: usize) -> f64 {
        match self {
            FallSamples::U16(v) => v[i] as f64,
            FallSamples::I32(v) => v[i] as f64,
            FallSamples::F64(v) => v[i],
        }
    }
}

/// A height grid for the walk. `FallHeights`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FallHeights<'a> {
    pub mode: Mtm2TerrainMode,
    pub coarse: Option<FallSamples<'a>>,
    pub fine: Option<FallSamples<'a>>,
}

fn world_ft_of(cells: Option<usize>) -> f64 {
    32.0 * cells.unwrap_or(256) as f64
}

/// The crest height range in half-feet a record may hold. `FallHeightRange`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct FallHeightRange {
    pub min: f64,
    pub max: f64,
    /// A second window a height may lie in instead: a 256-cell .SI3's own range for its version 1 falls.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alt: Option<FallHeightWindow>,
}

/// One window of a `FallHeightRange`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct FallHeightWindow {
    pub min: f64,
    pub max: f64,
}

impl Default for FallHeightRange {
    fn default() -> Self {
        Self { min: 1.0, max: 4096.0, alt: None }
    }
}

/// The crest height range in half-feet a record may hold: 1..4096 in a version 1 file; in version 2 the terrain's
/// range from the track's step and base (128 and 0 without a terrainHeightMap). Community Patch 4 2.0.52.4: on a
/// 256-cell .SI3 (`si3`) a version 1 fall is 1..4096 or the track's own window 2 * base + 1 .. 2 * (base + 65536 /
/// step); a 512-cell .SI3's version 2 falls take the track's window only. `fallHeightRange`.
pub fn fall_height_range(major: u16, step: Option<f64>, base: Option<f64>, si3: bool) -> FallHeightRange {
    let (step, base) = (step.unwrap_or(128.0), base.unwrap_or(0.0));
    let track = FallHeightWindow { min: 2.0 * base + 1.0, max: 2.0 * (base + 65536.0 / step) };
    if major < 2 {
        let alt = si3.then_some(track);
        return FallHeightRange { min: 1.0, max: 4096.0, alt };
    }
    FallHeightRange { min: track.min, max: track.max, alt: None }
}

/// Whether a height fits a `FallHeightRange`. `fallHeightFits`.
pub fn fall_height_fits(h: f64, r: &FallHeightRange) -> bool {
    (h >= r.min && h <= r.max) || r.alt.is_some_and(|a| h >= a.min && h <= a.max)
}

/// The engine's ground for the walk (12.2.3): terrain only, the integer triangle rule. Classic (8 or 16-bit) on the
/// 256 x 256 corners at 32 ft, spline and Full Map on the 1024 x 1024 grid at 8 ft; heights as the engine holds them
/// (v >> 1 at 1/64 ft, times 4), the fraction in 16.16, `(a * b) >> 16` per edge, the parity split. Feet in, feet
/// out. `cells` (N) and `h128` are track format version 6's: the corners are N x N (or 4N x 4N) and the samples are
/// the 32-bit h128 store, kept whole (times 2 to 1/256 ft) instead of CP4's v >> 1. `fallGround`.
///
/// Fails with "RangeError" when the grid is absent or not the size the mode needs.
pub fn fall_ground(heights: &FallHeights, cells: Option<usize>, h128: bool) -> Result<impl Fn(f64, f64) -> f64, String> {
    let fine = matches!(heights.mode, Mtm2TerrainMode::Spline | Mtm2TerrainMode::Fine);
    let src = if fine { heights.fine } else { heights.coarse };
    let n = cells.unwrap_or(256);
    let side = if fine { 4 * n } else { n };
    let src = match src {
        Some(s) if s.len() == side * side => s,
        _ => return Err("RangeError".into()),
    };
    let corners: Vec<i32> = (0..src.len())
        .map(|i| if h128 { to_int32(src.get(i).trunc()) } else { to_int32(src.get(i)) >> 1 })
        .collect();
    let scale = if h128 { 2.0 } else { 4.0 };
    Ok(move |x: f64, z: f64| fall_terrain_height(&corners, side, x, z, scale))
}

fn fmul(a: f64, b: f64) -> f64 {
    ((a * b) / 65536.0).floor()
}

/// Terrain height in feet at (x, z) on a grid of `cells` x `cells` corner heights in 1/64 ft (rows along z): 256 for
/// the classic 32 ft grid, 1024 for the 8 ft fine grid (12.2.3). A version 6 world's grids are 512 (32 ft) and 2048
/// (8 ft); `scale` takes a corner to 1/256 ft (4 for 1/64 ft, 2 for the 1/128 ft h128 store). A corner past the
/// grid reads as NaN. `fallTerrainHeight`.
pub fn fall_terrain_height(corners: &[i32], cells: usize, x: f64, z: f64, scale: f64) -> f64 {
    let shift = if cells >= 1024 { 11 } else { 13 };
    let cell_mask = (1i32 << shift) - 1;
    let frac_mul = (65536 >> shift) as f64;
    let m = cells as i32 - 1;
    let (xi, zi) = (to_int32((x * 256.0).floor()), to_int32((z * 256.0).floor()));
    let (x1, z1) = ((xi >> shift) & m, (zi >> shift) & m);
    let (x2, z2) = ((x1 + 1) & m, (z1 + 1) & m);
    let (xf, zf) = (((xi & cell_mask) as f64) * frac_mul, ((zi & cell_mask) as f64) * frac_mul);
    let y = |tx: i32, tz: i32| {
        let i = tz as i64 * cells as i64 + tx as i64;
        corners.get(i as usize).map_or(f64::NAN, |&v| v as f64 * scale)
    };
    let r = if (x1 & 1) == (z1 & 1) {
        let y0 = y(x1, z1);
        if xf > zf {
            let (y1, y2) = (y(x2, z1), y(x2, z2));
            y0 + fmul(y1 - y0, xf) + fmul(y2 - y1, zf)
        } else {
            let (y2, y3) = (y(x2, z2), y(x1, z2));
            y0 + fmul(y2 - y3, xf) + fmul(y3 - y0, zf)
        }
    } else if 65536.0 - xf > zf {
        let (y0, y1, y3) = (y(x1, z1), y(x2, z1), y(x1, z2));
        y1 + fmul(y0 - y1, 65536.0 - xf) + fmul(y3 - y0, zf)
    } else {
        let (y1, y2, y3) = (y(x2, z1), y(x2, z2), y(x1, z2));
        y1 + fmul(y3 - y2, 65536.0 - xf) + fmul(y2 - y1, zf)
    };
    r / 256.0
}

/// The walk's water (12.2.3): the 32 ft tile's lake, unless the tile is dry or the fall's own source lake, where the
/// track's .LVL water counts instead, and none when that is below 1/256 ft (or absent). `lvl_water_ft` is the .LVL
/// `!waterHeight` in feet (the raw value * 0.5). A tile naming a lake not in `lakes` (one the WTR loader refused) has
/// no water. `fallWater`.
pub fn fall_water<'a>(wtr: Option<&FallLakes<'a>>, lvl_water_ft: Option<f64>) -> impl Fn(f64, f64, u8) -> Option<f64> + 'a {
    let n = wtr.and_then(|w| w.cells).unwrap_or(256) as i32;
    let m = n - 1;
    let lvl = lvl_water_ft.filter(|&w| (w * 256.0).floor() >= 1.0);
    let mut surface = [f64::NAN; 256];
    for k in wtr.map_or(&[][..], |w| w.lakes) {
        if k.id >= 1.0 && k.id <= 255.0 && k.id.fract() == 0.0 {
            surface[k.id as usize] = k.height * 0.5;
        }
    }
    let map = wtr.and_then(|w| w.tile_map);
    move |x: f64, z: f64, source: u8| {
        let tile = match map {
            Some(map) => {
                let tz = (to_int32((z * 256.0).floor()) >> 13) & m;
                let tx = (to_int32((x * 256.0).floor()) >> 13) & m;
                // A map shorter than the world reads as no tile and no water (undefined in the TS).
                match map.get(tz as usize * n as usize + tx as usize) {
                    Some(&t) => t,
                    None => return None,
                }
            }
            None => 0,
        };
        if tile == 0 || tile == source {
            return lvl;
        }
        let s = surface[tile as usize];
        if s.is_nan() { None } else { Some(s) }
    }
}

// ---- The engine's reader (12.1.2, 12.1.3) ----

/// The status texts the "damaged (%s)" message names (12.1.3), by status: 0 read, 1 empty file, 2 bad magic, 3
/// truncated header, 4 a major other than 1 or 2, 5 a directory past the end, 6 another terrain size, 7 no usable
/// FALL list. `FALL_FILE_STATUS_TEXT`.
pub const FALL_FILE_STATUS_TEXT: [&str; 8] = [
    "ok",
    "empty file",
    "not a waterfall file (bad magic)",
    "file truncated (header)",
    "newer format",
    "bad header size or chunk directory runs past the end",
    "authored for a different terrain size",
    "no usable waterfall list",
];

/// The directory and chunk counters, which never raise "skipped" (12.1.3). `FallFileCounters`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FallFileCounters {
    pub unknown: u32,
    pub duplicate: u32,
    pub out_of_bounds: u32,
    pub bad_version: u32,
    pub bad_stride: u32,
    pub truncated: u32,
}

/// `FallFile`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FallFile {
    /// `FallFileStatus`, 0..7 (`FALL_FILE_STATUS_TEXT`).
    pub status: u8,
    pub major: u16,
    pub minor: u16,
    pub stride: u16,
    pub counters: FallFileCounters,
    /// Records whose roughFrom (byte 0x82) was 251..254, which hotfix 3 reads as 0 (16.2.2).
    pub rough_invalid: u32,
    /// Every record in the (clamped) count, as `parse_wfl` shapes them: a point count outside 2..8 keeps that many
    /// placeholder points, and a name without a NUL in its 16 bytes keeps all 16 characters (badName).
    pub falls: Vec<WflFall>,
}

/// The engine's smallest record stride (12.1.2).
const WFL_RECORD_MIN: u16 = 0x80;

/// Read a .WFL as the engine's parser does (12.1.2), which differs from Traxx's reader (`parse_wfl`) on damaged
/// files: the status codes of the on-screen messages, only the first FALL entry considered, the record count clamped
/// to the chunk (truncated), and bad records left to the record checks instead of refusing the file. Hotfix 3 also
/// reads roughFrom (byte 0x82 of a record of at least 0x84 bytes), 251..254 as 0 (`rough_invalid` counts them).
/// Never fails. `readFallFile`.
pub fn read_fall_file(bytes: &[u8], cells: Option<usize>) -> FallFile {
    let cells = cells.unwrap_or(256);
    let mut counters = FallFileCounters::default();
    let mut rough_invalid = 0;
    let size = bytes.len();
    let r16 = |o: usize| u16::from_le_bytes([bytes[o], bytes[o + 1]]);
    let r32 = |o: usize| u32::from_le_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]]);
    let out = |status: u8, major: u16, minor: u16, stride: u16, counters: FallFileCounters, rough: u32, falls: Vec<WflFall>| {
        FallFile { status, major, minor, stride, counters, rough_invalid: rough, falls }
    };
    if size == 0 {
        return out(1, 0, 0, 0, counters, 0, Vec::new());
    }
    if size < 4 {
        return out(3, 0, 0, 0, counters, 0, Vec::new());
    }
    if &bytes[..4] != b"MWFL" {
        return out(2, 0, 0, 0, counters, 0, Vec::new());
    }
    if size < 0x20 {
        return out(3, 0, 0, 0, counters, 0, Vec::new());
    }
    let (major, minor) = (r16(4), r16(6));
    if major != 1 && major != 2 {
        return out(4, major, minor, 0, counters, 0, Vec::new());
    }
    let (dir, count) = (r32(8) as u64, r32(12) as u64);
    if dir < 0x20 || dir + count * 16 > size as u64 {
        return out(5, major, minor, 0, counters, 0, Vec::new());
    }
    // The world's size picks the version (9.3): version 1 is a 256-cell world's, version 2 a 512-cell one's.
    if r16(0x10) as usize != cells || r16(0x12) as usize != cells || cells != (if major == 1 { 256 } else { 512 }) {
        return out(6, major, minor, 0, counters, 0, Vec::new());
    }
    let mut chunk: Option<(usize, usize)> = None;
    let mut seen = false;
    for i in 0..count as usize {
        let e = dir as usize + i * 16;
        if &bytes[e..e + 4] != b"FALL" {
            counters.unknown += 1;
            continue;
        }
        if seen {
            counters.duplicate += 1;
            continue;
        }
        seen = true;
        let (version, off, len) = (r32(e + 4), r32(e + 8) as usize, r32(e + 12) as usize);
        if off as u64 + len as u64 > size as u64 {
            counters.out_of_bounds += 1;
        } else if version != 1 {
            counters.bad_version += 1;
        } else {
            chunk = Some((off, len));
        }
    }
    let Some((off, len)) = chunk.filter(|c| c.1 >= 8) else {
        return out(7, major, minor, 0, counters, 0, Vec::new());
    };
    let mut n = r32(off) as usize;
    let stride = r16(off + 4);
    if stride < WFL_RECORD_MIN {
        counters.bad_stride += 1;
        return out(7, major, minor, stride, counters, 0, Vec::new());
    }
    if n == 0 {
        return out(7, major, minor, stride, counters, 0, Vec::new());
    }
    let room = (len - 8) / stride as usize;
    if n > room {
        n = room;
        counters.truncated += 1;
    }
    if n == 0 {
        return out(7, major, minor, stride, counters, 0, Vec::new());
    }
    let name = |o: usize| -> String {
        let mut s = String::new();
        for i in 0..16 {
            let c = bytes[o + i];
            if c == 0 {
                return s;
            }
            s.push(c as char);
        }
        s // no NUL: 16 characters, which the record checks call badName
    };
    let mut falls = Vec::with_capacity(n);
    for i in 0..n {
        let r = off + 8 + i * stride as usize;
        let np = bytes[r + 2] as usize;
        let flags = r16(r + 4);
        let speed = r16(r + 6);
        let height = if major == 2 { r32(r + 8) as i32 as i64 } else { r32(r + 8) as i64 };
        let points = if (2..=8).contains(&np) {
            (0..np).map(|k| WflPoint { x: r32(r + 12 + 8 * k), z: r32(r + 16 + 8 * k) }).collect()
        } else {
            vec![WflPoint { x: 0, z: 0 }; np]
        };
        let v11 = stride >= 0x84;
        // roughFrom (16.2.2): 0 and 255 kept, 1..250 kept, 251..254 read as 0 and counted; no byte 0x82 below 0x84.
        let mut rough_from = if v11 { bytes[r + 0x82] } else { 0 };
        if (251..=254).contains(&rough_from) {
            rough_from = 0;
            rough_invalid += 1;
        }
        falls.push(WflFall {
            id: bytes[r],
            source: bytes[r + 1],
            flags,
            freeze: flags & FALL_FLAG_FREEZE != 0,
            splash: flags & FALL_FLAG_SPLASH != 0,
            sound: flags & FALL_FLAG_SOUND != 0,
            speed,
            speed_ft_per_sec: speed as f64 * 0.0625,
            height,
            height_ft: height as f64 * 0.5,
            points,
            opacity: bytes[r + 0x4c],
            mist: bytes[r + 0x4d],
            volume: bytes[r + 0x4e],
            mist_depth: if v11 { bytes[r + 0x80] } else { 100 },
            mist_height: if v11 { bytes[r + 0x81] } else { 100 },
            rough_from,
            sound_name: name(r + 0x50),
            texture_name: name(r + 0x60),
        });
    }
    out(0, major, minor, stride, counters, rough_invalid, falls)
}

// ---- Record checks and validation (12.1.2, 12.1.4) ----

/// `FallRecordError`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FallRecordError {
    BadId,
    DupId,
    BadPoints,
    BadCoord,
    BadSpeed,
    BadHeight,
    BadFlags,
    BadName,
    Over,
}

/// `FallRecordCounters`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FallRecordCounters {
    pub bad_id: u32,
    pub dup_id: u32,
    pub bad_points: u32,
    pub bad_coord: u32,
    pub bad_speed: u32,
    pub bad_height: u32,
    pub bad_flags: u32,
    pub bad_name: u32,
    pub over: u32,
}

impl FallRecordCounters {
    fn bump(&mut self, e: FallRecordError) {
        let slot = match e {
            FallRecordError::BadId => &mut self.bad_id,
            FallRecordError::DupId => &mut self.dup_id,
            FallRecordError::BadPoints => &mut self.bad_points,
            FallRecordError::BadCoord => &mut self.bad_coord,
            FallRecordError::BadSpeed => &mut self.bad_speed,
            FallRecordError::BadHeight => &mut self.bad_height,
            FallRecordError::BadFlags => &mut self.bad_flags,
            FallRecordError::BadName => &mut self.bad_name,
            FallRecordError::Over => &mut self.over,
        };
        *slot += 1;
    }
    fn any(&self) -> bool {
        self.bad_id + self.dup_id + self.bad_points + self.bad_coord + self.bad_speed + self.bad_height
            + self.bad_flags + self.bad_name + self.over
            != 0
    }
}

/// `FallRefusal`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum FallRefusal {
    #[serde(rename = "FALL_POINTS")]
    Points,
    #[serde(rename = "FALL_TURN")]
    Turn,
    #[serde(rename = "FALL_WIDTH")]
    Width,
    #[serde(rename = "FALL_SOURCE")]
    Source,
    #[serde(rename = "FALL_HEIGHT")]
    Height,
    #[serde(rename = "FALL_DIRECTION")]
    Direction,
}

/// An accepted record: its position in the input and the fall, clamped.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FallAccepted {
    pub index: usize,
    pub fall: WflFall,
}

/// A record the checks drop.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct FallRejected {
    pub index: usize,
    pub id: u8,
    pub reason: FallRecordError,
}

/// `FallRecordCheck`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FallRecordCheck {
    /// Accepted records, in file order, clamped; `index` is the position in the input.
    pub accepted: Vec<FallAccepted>,
    pub rejected: Vec<FallRejected>,
    pub counters: FallRecordCounters,
}

/// The parser's record checks (12.1.2) in its order: id 1..255, unique (marked used before the later checks), 2..8
/// points, coordinates below 0x20000, speed 16..1600, height 1..4096, no flag above bit 2, names that fit 15
/// characters, at most 64 accepted. Version 2 (track format version 6): coordinates below 16 W for a world of
/// `cells`, heights in `height_range` (`fall_height_range`). `checkFallRecords`.
pub fn check_fall_records(falls: &[WflFall], cells: Option<usize>, height_range: Option<FallHeightRange>) -> FallRecordCheck {
    let range = height_range.unwrap_or_default();
    let coord = 16.0 * world_ft_of(cells);
    let mut counters = FallRecordCounters::default();
    let mut accepted = Vec::new();
    let mut rejected = Vec::new();
    let mut used = [false; 256];
    for (index, f) in falls.iter().enumerate() {
        if let Some(reason) = record_error(f, &mut used, accepted.len(), coord, &range) {
            counters.bump(reason);
            rejected.push(FallRejected { index, id: f.id, reason });
            continue;
        }
        let size = |v: u8| if v != 0 { v.min(250) } else { 100 };
        let mut fall = f.clone();
        fall.opacity = f.opacity.min(100);
        fall.mist = f.mist.min(200);
        fall.volume = f.volume.min(200);
        fall.mist_depth = size(f.mist_depth);
        fall.mist_height = size(f.mist_height);
        accepted.push(FallAccepted { index, fall });
    }
    FallRecordCheck { accepted, rejected, counters }
}

fn record_error(f: &WflFall, used: &mut [bool; 256], n_accepted: usize, coord: f64, range: &FallHeightRange) -> Option<FallRecordError> {
    if f.id < 1 {
        return Some(FallRecordError::BadId);
    }
    if used[f.id as usize] {
        return Some(FallRecordError::DupId);
    }
    used[f.id as usize] = true;
    if f.points.len() < 2 || f.points.len() > 8 {
        return Some(FallRecordError::BadPoints);
    }
    for p in &f.points {
        if !((p.x as f64) < coord && (p.z as f64) < coord) {
            return Some(FallRecordError::BadCoord);
        }
    }
    if !(16..=1600).contains(&f.speed) {
        return Some(FallRecordError::BadSpeed);
    }
    if !fall_height_fits(f.height as f64, range) {
        return Some(FallRecordError::BadHeight);
    }
    if f.flags & 0xfff8 != 0 {
        return Some(FallRecordError::BadFlags);
    }
    if f.sound_name.encode_utf16().count() > 15 || f.texture_name.encode_utf16().count() > 15 {
        return Some(FallRecordError::BadName);
    }
    if n_accepted >= FALL_MAX_BUILT {
        return Some(FallRecordError::Over);
    }
    None
}

/// The world wraps at W (8192 ft): b - a brought into [-W/2, W/2) (12.1.4).
fn wrap_diff(a: f64, b: f64, w: f64) -> f64 {
    let mut d = b - a + w / 2.0;
    d -= (d / w).floor() * w;
    d - w / 2.0
}

struct Crest {
    /// Points in ft, unwrapped from point 0.
    px: Vec<f64>,
    pz: Vec<f64>,
    cum: Vec<f64>,
    len: f64,
    /// Segment unit vectors and lengths.
    ux: Vec<f64>,
    uz: Vec<f64>,
    seg: Vec<f64>,
    /// Segment flow dirs normalize(dz, -dx), and point dirs.
    sfx: Vec<f64>,
    sfz: Vec<f64>,
    pfx: Vec<f64>,
    pfz: Vec<f64>,
}

fn crest_of(points: &[WflPoint], w: f64) -> Crest {
    let n = points.len();
    let ft = |v: u32| v as f64 * 0.0625;
    let mut px = vec![ft(points[0].x)];
    let mut pz = vec![ft(points[0].z)];
    for k in 1..n {
        px.push(px[k - 1] + wrap_diff(ft(points[k - 1].x), ft(points[k].x), w));
        pz.push(pz[k - 1] + wrap_diff(ft(points[k - 1].z), ft(points[k].z), w));
    }
    let (mut cum, mut ux, mut uz, mut seg, mut sfx, mut sfz) = (vec![0.0], vec![], vec![], vec![], vec![], vec![]);
    for j in 0..n - 1 {
        let (dx, dz) = (px[j + 1] - px[j], pz[j + 1] - pz[j]);
        let l = dx.hypot(dz);
        seg.push(l);
        cum.push(cum[j] + l);
        if l < 1e-12 {
            ux.push(0.0);
            uz.push(0.0);
            sfx.push(1.0);
            sfz.push(0.0);
        } else {
            ux.push(dx / l);
            uz.push(dz / l);
            sfx.push(dz / l);
            sfz.push(-dx / l);
        }
    }
    let (mut pfx, mut pfz) = (Vec::with_capacity(n), Vec::with_capacity(n));
    for k in 0..n {
        if k == 0 {
            // A one-point crest has no segment (undefined, NaN, in the TS).
            pfx.push(sfx.first().copied().unwrap_or(f64::NAN));
            pfz.push(sfz.first().copied().unwrap_or(f64::NAN));
            continue;
        }
        if k == n - 1 {
            pfx.push(sfx[n - 2]);
            pfz.push(sfz[n - 2]);
            continue;
        }
        let (sx, sz) = (sfx[k - 1] + sfx[k], sfz[k - 1] + sfz[k]);
        let l = sx.hypot(sz);
        if l < 1e-12 {
            pfx.push(sfx[k]);
            pfz.push(sfz[k]);
        } else {
            pfx.push(sx / l);
            pfz.push(sz / l);
        }
    }
    let len = cum[n - 1];
    Crest { px, pz, cum, len, ux, uz, seg, sfx, sfz, pfx, pfz }
}

/// The loader's per-fall validation (12.1.4), in its order; `None` when the fall may be built. Springs (source 0)
/// skip SOURCE, HEIGHT and DIRECTION. `ctx.lakes` are the loaded WTR bodies (a refused lake has no entry),
/// `ctx.tile_map` the TMAP. The fall needs at least one point (the record checks ensure two). `validateFall`.
pub fn validate_fall(fall: &WflFall, ctx: &FallLakes) -> Option<FallRefusal> {
    let cells = ctx.cells.unwrap_or(256);
    let m = cells as i32 - 1;
    let c = crest_of(&fall.points, world_ft_of(Some(cells)));
    let n = fall.points.len();
    if c.seg.iter().any(|&s| s < 2.0) {
        return Some(FallRefusal::Points);
    }
    for j in 0..n.saturating_sub(2) {
        if c.ux[j] * c.ux[j + 1] + c.uz[j] * c.uz[j + 1] < 0.0 {
            return Some(FallRefusal::Turn);
        }
    }
    if c.len > 1024.0 {
        return Some(FallRefusal::Width);
    }
    if fall.source == 0 {
        return None;
    }
    let Some(lake) = ctx.lakes.iter().find(|k| k.id == fall.source as f64) else {
        return Some(FallRefusal::Source);
    };
    if lake.height != fall.height as f64 {
        return Some(FallRefusal::Height);
    }
    for k in 0..n {
        let segs: Vec<usize> = if k == 0 {
            vec![0]
        } else if k == n - 1 {
            vec![n - 2]
        } else {
            vec![k - 1, k]
        };
        let mut pass = false;
        for j in segs {
            let nudge = (0.5 * c.seg[j]).min(0.5) * if j == k { 1.0 } else { -1.0 };
            let (bx, bz) = (c.px[k] + nudge * c.ux[j], c.pz[k] + nudge * c.uz[j]);
            let tx = to_int32(((bx - c.sfx[j]) / 32.0).floor()) & m;
            let tz = to_int32(((bz - c.sfz[j]) / 32.0).floor()) & m;
            let tile = match ctx.tile_map {
                Some(map) => map.get(tz as usize * cells + tx as usize).map(|&t| t as i32).unwrap_or(-1),
                None => 0,
            };
            if tile == fall.source as i32 {
                pass = true;
                break;
            }
        }
        if !pass {
            return Some(FallRefusal::Direction);
        }
    }
    None
}

// ---- The walk (12.2.2 .. 12.2.5) ----

#[derive(Clone, Copy)]
struct Column {
    s: f64,
    x: f64,
    z: f64,
    fx: f64,
    fz: f64,
}

fn columns_of(c: &Crest, sp: f64) -> Vec<Column> {
    let mut n = (c.len / sp - 1e-9).ceil();
    let count: usize;
    if n < 1.0 {
        n = 1.0;
        count = 2;
    } else {
        count = n as usize + 1;
        if count > FALL_MAX_COLUMNS {
            return Vec::new();
        }
    }
    let np = c.px.len();
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let s = if (i as f64) < n { i as f64 * sp } else { c.len };
        let mut k = 0;
        while k + 2 < np && !(s <= c.cum[k + 1]) {
            k += 1;
        }
        let l = c.cum[k + 1] - c.cum[k];
        let mut t = if l <= 1e-12 { 0.0 } else { (s - c.cum[k]) / l };
        t = t.clamp(0.0, 1.0);
        let x = c.px[k] + (c.px[k + 1] - c.px[k]) * t;
        let z = c.pz[k] + (c.pz[k + 1] - c.pz[k]) * t;
        let mut fx = c.pfx[k] + (c.pfx[k + 1] - c.pfx[k]) * t;
        let mut fz = c.pfz[k] + (c.pfz[k + 1] - c.pfz[k]) * t;
        let fl = fx.hypot(fz);
        if fl < 1e-12 {
            fx = c.pfx[k];
            fz = c.pfz[k];
        } else {
            fx /= fl;
            fz /= fl;
        }
        out.push(Column { s, x, z, fx, fz });
    }
    out
}

/// A ground lookup: terrain height in feet at world feet (x, z); x and z may be unwrapped. `FallGround`.
pub type FallGround<'a> = &'a dyn Fn(f64, f64) -> f64;
/// A water lookup: the water surface in feet at (x, z) for a fall of lake `source` (0 a spring), or `None`.
/// `FallWater`.
pub type FallWater<'a> = &'a dyn Fn(f64, f64, u8) -> Option<f64>;

/// The drape normal's x, y, z from the ground 0.5 ft either side (12.2.3).
fn drape_normal(ground: FallGround, x: f64, z: f64) -> [f64; 3] {
    let a = -(ground(x + 0.5, z) - ground(x - 0.5, z));
    let b = -(ground(x, z + 0.5) - ground(x, z - 0.5));
    let l = (a * a + 1.0 + b * b).sqrt();
    [a / l, 1.0 / l, b / l]
}

/// One column's emitted rows (ft) and how it ended.
#[derive(Clone, Default)]
struct Rows {
    x: Vec<f64>,
    y: Vec<f64>,
    z: Vec<f64>,
    t: Vec<f64>,
    spd: Vec<f64>,
    air: Vec<f64>,
    /// Chord path to each row.
    path: Vec<f64>,
    end: u8,
}

#[allow(clippy::too_many_arguments)]
fn walk_column(col: &Column, crest_y: f64, speed: f64, sp: f64, ground: FallGround, water: FallWater, source: u8) -> Rows {
    let mut r = Rows {
        x: vec![col.x],
        y: vec![crest_y],
        z: vec![col.z],
        t: vec![0.0],
        spd: vec![speed],
        air: vec![1.0],
        path: vec![0.0],
        end: 0,
    };
    let (mut x, mut y, mut z) = (col.x, crest_y, col.z);
    let (mut vx, mut vy, mut vz) = (speed * col.fx, 0.0, speed * col.fz);
    let (mut px, mut py, mut pz, mut acc) = (x, y, z, 0.0);
    for step in 1..=W::STEPS {
        x += vx * W::DT;
        y += vy * W::DT;
        z += vz * W::DT;
        vy += W::GRAVITY_PER_STEP;
        let g = ground(x, z);
        let (mut draped, mut ny) = (false, 0.0);
        let air;
        if y < g + W::DRAPE_FT {
            y = g + W::DRAPE_FT;
            let n = drape_normal(ground, x, z);
            let vn = vx * n[0] + vy * n[1] + vz * n[2];
            if vn < 0.0 {
                vx -= vn * n[0];
                vy -= vn * n[1];
                vz -= vn * n[2];
            }
            vx *= W::DRAG;
            vy *= W::DRAG;
            vz *= W::DRAG;
            air = 0.0;
            ny = n[1];
            draped = true;
        } else {
            air = if y - (g + W::DRAPE_FT) > W::AIR_GAP_FT { 1.0 } else { 0.0 };
        }
        let mut end = 0;
        let s = water(x, z, source);
        let v = (vx * vx + vy * vy + vz * vz).sqrt();
        match s {
            Some(s) if s > g && s >= y => {
                y = s;
                end = FALL_END_WATER;
            }
            _ => {
                if draped && ny > W::REST_COS && v < W::REST_SPEED_FT_PER_SEC {
                    end = FALL_END_REST;
                } else if step == W::STEPS {
                    end = FALL_END_LIMIT;
                }
            }
        }
        let d = ((x - px).powi(2) + (y - py).powi(2) + (z - pz).powi(2)).sqrt();
        px = x;
        py = y;
        pz = z;
        if end == 0 {
            acc += d;
            if acc < sp {
                continue;
            }
        }
        let last = r.x.len() - 1;
        let chord = ((x - r.x[last]).powi(2) + (y - r.y[last]).powi(2) + (z - r.z[last]).powi(2)).sqrt();
        r.path.push(r.path[last] + chord);
        r.x.push(x);
        r.y.push(y);
        r.z.push(z);
        r.t.push(step as f64 / 60.0);
        r.spd.push(v);
        r.air.push(air);
        acc = 0.0;
        if end != 0 {
            r.end = end;
            return r;
        }
    }
    r
}

/// The trim's "flat contact" per emitted row (12.2.5): air 0 on ground flatter than 10 deg.
fn flat_rows(r: &Rows, ground: FallGround) -> Vec<bool> {
    (0..r.x.len()).map(|i| r.air[i] == 0.0 && drape_normal(ground, r.x[i], r.z[i])[1] > W::FLAT_COS).collect()
}

/// The run-out start (12.2.5 steps 1..2): back over the trailing flat-contact rows, then forward while the row is
/// still 1 ft above the last; -1 for a water column, fewer than 2 rows, no flat end, or a start at the last row.
fn runout_start(r: &Rows, flat: &[bool]) -> i64 {
    let n = r.x.len();
    if r.end == FALL_END_WATER || n < 2 {
        return -1;
    }
    let mut k = n;
    while k > 0 && flat[k - 1] {
        k -= 1;
    }
    if k >= n {
        return -1;
    }
    let mut s = k.saturating_sub(1);
    while s < n && r.y[s] - r.y[n - 1] >= W::TRIM_RISE_FT {
        s += 1;
    }
    if s >= n - 1 { -1 } else { s as i64 }
}

/// The trailing-flat trim (12.2.5): how many emitted rows a column keeps.
fn trimmed_rows(r: &Rows, flat: &[bool]) -> usize {
    let n = r.x.len();
    let s = runout_start(r, flat);
    if s < 0 || r.path[n - 1] - r.path[s as usize] <= W::TRIM_PATH_FT {
        return n;
    }
    let s = s as usize;
    let mut i = s + 1;
    while r.path[i] - r.path[s] <= W::TRIM_PATH_FT {
        i += 1;
    }
    i + 1
}

/// The dry landing row of a column (16.3.2, landPick) over its first `rows` written rows: -1 for a water column,
/// fewer than 2 rows or an airborne last row. FALL: the airborne stretch touching down before the last row with the
/// largest drop (the first on a tie), if at least half of crest to last row; else SLIDE: the run-out start, if in
/// 1 .. rows - 1.
fn land_pick(r: &Rows, flags: &[u8], rows: usize, crest_y: f64, runout: i64) -> i64 {
    if r.end == FALL_END_WATER || rows < 2 || flags[rows - 1] != 0 {
        return -1;
    }
    let (mut best, mut best_drop, mut i) = (-1i64, 0.0, 0usize);
    while i < rows {
        if flags[i] == 0 {
            i += 1;
            continue;
        }
        let a = i;
        while i < rows && flags[i] != 0 {
            i += 1;
        }
        if i >= rows {
            break;
        }
        let d = r.y[a.saturating_sub(1)] - r.y[i];
        if d > best_drop {
            best_drop = d;
            best = i as i64;
        }
    }
    if best >= 0 && best_drop >= 0.5 * (crest_y - r.y[rows - 1]) {
        return best;
    }
    if runout >= 1 && runout < rows as i64 { runout } else { -1 }
}

struct CountPass {
    cols: Vec<Column>,
    rows: Vec<Rows>,
    /// Emitted rows kept (trimmed) per column, and the counted rows (plus the sink row of a water column).
    kept: Vec<usize>,
    counted: Vec<usize>,
    /// Per column, the counted rows' air flags (air != 0; row 0 takes row 1's, a sink the water row's) (16.3.2).
    flags: Vec<Vec<u8>>,
    /// Per column, the run-out start over the whole walk (16.3.2), -1 for none.
    runout: Vec<i64>,
    max_rows: usize,
}

#[allow(clippy::too_many_arguments)]
fn count_pass(c: &Crest, sp: f64, crest_y: f64, speed: f64, ground: FallGround, water: FallWater, source: u8) -> Option<CountPass> {
    let cols = columns_of(c, sp);
    if cols.is_empty() {
        return None;
    }
    let (mut rows, mut kept, mut counted, mut flags, mut runout) = (vec![], vec![], vec![], vec![], vec![]);
    let mut max_rows = 0;
    for col in &cols {
        let r = walk_column(col, crest_y, speed, sp, ground, water, source);
        let flat = flat_rows(&r, ground);
        let k = trimmed_rows(&r, &flat);
        runout.push(runout_start(&r, &flat));
        kept.push(k);
        let sink = r.end == FALL_END_WATER;
        let m = k + usize::from(sink);
        counted.push(m);
        let mut f = vec![0u8; m];
        for i in 0..k {
            f[i] = u8::from(r.air[i] != 0.0);
        }
        if k >= 2 {
            f[0] = f[1];
        }
        if sink {
            f[k] = f[k - 1];
        }
        flags.push(f);
        rows.push(r);
        max_rows = max_rows.max(m);
    }
    Some(CountPass { cols, rows, kept, counted, flags, runout, max_rows })
}

/// Totals(R) of 12.2.6 with the back face (16.3.3): vertices (sheet, foam, back) and triangles with every column cut
/// at R rows, on the full grid before the flow tubes.
fn totals(p: &CountPass, r_cut: usize) -> (usize, usize) {
    let (mut verts, mut tris, mut run) = (0usize, 0i64, 0usize);
    let n = p.counted.len();
    let mut cut = Vec::with_capacity(n);
    for i in 0..n {
        let m = p.counted[i].min(r_cut);
        cut.push(m);
        verts += m;
        if i > 0 {
            tris += p.counted[i - 1].min(r_cut) as i64 + m as i64 - 2;
        }
        let foam = p.rows[i].end == FALL_END_WATER && p.counted[i] <= r_cut;
        if foam {
            run += 1;
        }
        if !foam || i == n - 1 {
            if run >= 2 {
                verts += 3 * run;
                tris += 4 * (run as i64 - 1);
            }
            if !foam {
                run = 0;
            }
        }
    }
    let back = fall_count_back(&cut, &p.flags);
    (verts + back.verts, (tris + back.tris as i64).max(0) as usize)
}

/// One emitted row of a debug column.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct FallDebugRow {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub t: f64,
    pub speed: f64,
    pub air: f64,
    pub path: f64,
}

/// `FallDebugColumn`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FallDebugColumn {
    /// Arc position along the crest (the vertex u), start position and flow dir, ft.
    pub s: f64,
    pub x: f64,
    pub z: f64,
    pub fx: f64,
    pub fz: f64,
    pub end: u8,
    /// Every emitted row, ft (unwrapped), t in s, raw speed, air, chord path.
    pub rows: Vec<FallDebugRow>,
    /// Rows the trailing-flat trim keeps (all of them on a water column).
    pub kept_rows: usize,
}

/// Re-walk every column of a fall at one spacing (as waterfallDebug does, 12.1.6): the rows of the count pass before
/// the row cut, with the trim's verdict. `None` when the spacing has no columns. `fallDebugColumns`.
pub fn fall_debug_columns(fall: &WflFall, spacing: f64, ground: FallGround, water: FallWater, cells: Option<usize>) -> Option<Vec<FallDebugColumn>> {
    let crest = crest_of(&fall.points, world_ft_of(cells));
    let p = count_pass(&crest, spacing, fall.height as f64 * 0.5, fall.speed as f64 * 0.0625, ground, water, fall.source)?;
    Some(
        p.cols
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let r = &p.rows[i];
                FallDebugColumn {
                    s: c.s,
                    x: c.x,
                    z: c.z,
                    fx: c.fx,
                    fz: c.fz,
                    end: r.end,
                    kept_rows: p.kept[i],
                    rows: (0..r.x.len())
                        .map(|k| FallDebugRow { x: r.x[k], y: r.y[k], z: r.z[k], t: r.t[k], speed: r.spd[k], air: r.air[k], path: r.path[k] })
                        .collect(),
                }
            })
            .collect(),
    )
}

// ---- The build (12.2.6 .. 12.2.12, 16.3) ----

/// One landing stream (16.3.12, the built table's +0x98 + 36 s): ft, unwrapped. `FallStream`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FallStream {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    /// Across the flow, ft, and the mean drop from the crest.
    pub width: f64,
    pub drop: f64,
    /// The landing direction (unit, horizontal).
    pub dir_x: f64,
    pub dir_z: f64,
    /// Live columns that land here.
    pub columns: usize,
    /// Whether it lands in water (all of a fall's streams are water, or all dry).
    pub water: bool,
}

/// The main landing of a built fall.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FallLanding {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub width: f64,
    pub drop: f64,
    pub dir_x: f64,
    pub dir_z: f64,
}

/// How a fall's columns ended.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct FallEnds {
    pub water: usize,
    pub rest: usize,
    pub limit: usize,
}

/// Vertex units (1/256 ft, anchor-relative), every part included.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct FallBounds {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

/// `BuiltFall`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BuiltFall {
    /// Build slot 0..63 (the vertex `fall` field).
    pub slot: usize,
    /// Position of the record in the input list.
    pub index: usize,
    pub id: u8,
    pub source: u8,
    pub flags: u16,
    /// The world's side the fall wraps at, ft: 8,192, or 32 N on a track format version 6 world.
    pub world_ft: f64,
    /// The anchor, crest point 0 at the crest height: ft, and the engine's ints in 1/256 ft (x0 * 16, height * 128,
    /// z0 * 16).
    pub anchor_ft: [f64; 3],
    pub anchor: [f64; 3],
    pub first_vertex: usize,
    pub vertex_count: usize,
    /// Buffer order (16.3.11): sheet (column by column), ribbons (2 a ribbon vertex), back face, foam strip.
    pub sheet_vertex_count: usize,
    pub ribbon_vertex_count: usize,
    pub back_vertex_count: usize,
    pub foam_vertex_count: usize,
    /// Written vertices per column (after the flow tubes: a merged column ends at its junction, without a sink).
    pub column_rows: Vec<usize>,
    /// Into the track's index buffer; the indices are global (the fall's vertex base added). Back face first.
    pub first_index: usize,
    pub index_count: usize,
    pub back_triangle_count: usize,
    pub ribbon_triangle_count: usize,
    /// Columns merged into a neighbour (16.3.4) and sheet triangles the split dropped (16.3.5).
    pub merged_columns: usize,
    pub dropped_triangles: usize,
    pub spacing: f64,
    pub shortened: bool,
    /// The row cut R when shortened, else `None`.
    pub row_limit: Option<usize>,
    pub columns: usize,
    /// Fewest and most vertices written in a column (sink included).
    pub rows_min: usize,
    pub rows_max: usize,
    /// Columns that ended in water (kept or cut by R), at rest, out of steps.
    pub ends: FallEnds,
    pub bounds: FallBounds,
    /// The landing streams (16.3.12), at most 4, in column order.
    pub streams: Vec<FallStream>,
    /// Columns over the kept streams (+0x94).
    pub total_columns: usize,
    /// The main landing: the stream with the most columns (the sound's place, 12.7); ft, unwrapped.
    pub landing: FallLanding,
    pub crest_length_ft: f64,
    pub crest_speed_ft_per_sec: f64,
    pub crest_y_ft: f64,
    pub opacity: u8,
    pub mist: u8,
    pub volume: u8,
    pub mist_depth: u8,
    pub mist_height: u8,
    /// The record's roughFrom (16.2.2; the shader's per-fall [3].y): 0 default, 1..250 ft/s, 255 off.
    pub rough_from: u8,
    pub sound_name: String,
    pub texture_name: String,
    /// The per-fall droplet RNG seed, id * 0x3c6ef362 + 0x9e3779b1 (u32).
    pub rng_seed: u32,
}

/// `FallBuildOptions`.
#[derive(Clone, Copy)]
pub struct FallBuildOptions<'a> {
    pub lakes: FallLakes<'a>,
    pub ground: FallGround<'a>,
    pub water: FallWater<'a>,
    /// The record check's height range (`fall_height_range`); version 1's 1..4096 when `None`.
    pub height_range: Option<FallHeightRange>,
    /// `[Graphics] wfDepthScale` and `waterfallBulk`, percent (16.2.1): 100 when `None`, clamped to 1..1000.
    pub wf_depth_scale: Option<f64>,
    pub waterfall_bulk: Option<f64>,
}

/// A fall the validation refuses.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct FallRefused {
    pub index: usize,
    pub id: u8,
    pub reason: FallRefusal,
}

/// A fall the budget leaves out; `left` is the vertex budget that was left.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct FallDropped {
    pub index: usize,
    pub id: u8,
    pub left: usize,
}

/// `FallMeshes`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FallMeshes {
    /// 16 floats a vertex (`FallVertex`), every built fall, one track buffer.
    pub vertices: Vec<f32>,
    /// u32 triangle list over `vertices`.
    pub indices: Vec<u32>,
    pub falls: Vec<BuiltFall>,
    /// Records the parser drops (12.1.2).
    pub rejected: Vec<FallRejected>,
    pub counters: FallRecordCounters,
    /// Falls the validation refuses (12.1.4).
    pub refused: Vec<FallRefused>,
    /// Falls the budget leaves out (12.1.5).
    pub dropped: Vec<FallDropped>,
    /// "Some of this track's waterfalls were skipped." (any record counter, or a refusal)
    pub skipped: bool,
    /// "Some of this track's waterfalls were too big and were left out." (a drop)
    pub too_big: bool,
}

/// A `[Graphics]` percent key as the hotfix's loader takes it: 1..1000 (16.2.1).
fn pct_key(v: Option<f64>) -> f64 {
    round(v.unwrap_or(100.0)).clamp(1.0, 1000.0)
}

/// The loader's build (12.1.5, 12.2, 16.3): the record checks, the validation, then each accepted fall in order
/// into one track vertex and index buffer, at the first spacing that fits its budget (sheet, foam and back face), or
/// shortened at the coarsest. `buildFallMeshes`.
pub fn build_fall_meshes(falls: &[WflFall], opts: &FallBuildOptions) -> FallMeshes {
    let check = check_fall_records(falls, opts.lakes.cells, opts.height_range);
    let mut refused = Vec::new();
    let mut dropped = Vec::new();
    let mut built: Vec<BuiltFall> = Vec::new();
    let mut vb: Vec<f32> = Vec::new();
    let mut ib: Vec<u32> = Vec::new();
    let slab = (pct_key(opts.wf_depth_scale) / 100.0, pct_key(opts.waterfall_bulk) / 100.0);
    let (mut used_v, mut used_i) = (0usize, 0usize);
    for FallAccepted { index, fall } in &check.accepted {
        if built.len() >= FALL_MAX_BUILT {
            break;
        }
        if let Some(reason) = validate_fall(fall, &opts.lakes) {
            refused.push(FallRefused { index: *index, id: fall.id, reason });
            continue;
        }
        let budget = FALL_MAX_FALL_VERTICES.min(FALL_MAX_TRACK_VERTICES - used_v);
        let room = FALL_MAX_TRACK_INDICES - used_i;
        let b = if budget < 1 {
            None
        } else {
            build_one(fall, *index, built.len(), opts, slab, budget, room, &mut vb, used_v, &mut ib, used_i)
        };
        let Some(b) = b else {
            dropped.push(FallDropped { index: *index, id: fall.id, left: budget });
            continue;
        };
        used_v += b.vertex_count;
        used_i += b.index_count;
        built.push(b);
    }
    vb.truncate(used_v * FALL_VERTEX_FLOATS);
    ib.truncate(used_i);
    let skipped = check.counters.any() || !refused.is_empty();
    let too_big = !dropped.is_empty();
    FallMeshes {
        vertices: vb,
        indices: ib,
        falls: built,
        rejected: check.rejected,
        counters: check.counters,
        refused,
        dropped,
        skipped,
        too_big,
    }
}

#[allow(clippy::too_many_arguments)]
fn build_one(
    fall: &WflFall,
    index: usize,
    slot: usize,
    opts: &FallBuildOptions,
    slab: (f64, f64),
    budget: usize,
    room: usize,
    vb: &mut Vec<f32>,
    base: usize,
    ib: &mut Vec<u32>,
    ibase: usize,
) -> Option<BuiltFall> {
    let (ground, water) = (opts.ground, opts.water);
    let world_ft = world_ft_of(opts.lakes.cells);
    let crest = crest_of(&fall.points, world_ft);
    if crest.len < 1e-6 {
        return None;
    }
    let crest_y = fall.height as f64 * 0.5;
    let speed = fall.speed as f64 * 0.0625;
    let fits = |p: &CountPass, r: usize| {
        let (verts, tris) = totals(p, r);
        verts <= budget && 3 * tris <= room
    };
    // The first spacing (with columns) that fits uncut; else the last spacing with columns, shortened.
    let (mut pass, mut spacing, mut r_cut, mut shortened, mut fitted) = (None, 0.0, 0x7fffffffusize, false, false);
    for sp in FALL_SPACINGS_FT {
        let Some(p) = count_pass(&crest, sp, crest_y, speed, ground, water, fall.source) else { continue };
        let fit = fits(&p, r_cut);
        pass = Some(p);
        spacing = sp;
        if fit {
            fitted = true;
            break;
        }
    }
    let pass = pass?;
    if !fitted {
        if !fits(&pass, 2) {
            return None;
        }
        let (mut lo, mut hi) = (2usize, pass.max_rows);
        while lo < hi {
            let mid = lo + (hi - lo).div_ceil(2);
            if fits(&pass, mid) {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        r_cut = lo;
        shortened = true;
    }

    // The build pass (12.2.7): each column's written rows, ft, with the sink of a kept water column.
    let ncols = pass.cols.len();
    let mut sheet_cols: Vec<SheetColumn> = Vec::with_capacity(ncols);
    let mut path_rows: Vec<usize> = Vec::with_capacity(ncols);
    for c in 0..ncols {
        let (col, r) = (&pass.cols[c], &pass.rows[c]);
        let edge = ((c.min(ncols - 1 - c)) as f64 / 3.0).min(1.0);
        let cap = if r.end == FALL_END_WATER { usize::MAX } else { pass.kept[c] };
        let mut sc = SheetColumn { s: col.s, fx: col.fx, fz: col.fz, edge, ..Default::default() };
        let put = |sc: &mut SheetColumn, x: f64, y: f64, z: f64, tau: f64, spd: f64, air: f64, path: f64| {
            sc.x.push(x);
            sc.y.push(y);
            sc.z.push(z);
            sc.tau.push(tau);
            sc.speed.push(spd);
            sc.air.push(air);
            sc.path.push(path);
            sc.end.push(0.0);
            sc.drop.push(crest_y - y);
        };
        let mut sm = speed;
        let n = r.x.len();
        let mut i = 0;
        while i < n && i < r_cut && i < cap {
            if i > 0 {
                sm = r.spd[i].max(sm * (-(r.path[i] - r.path[i - 1]) / W::SPEED_DECAY_FT).exp());
            }
            put(&mut sc, r.x[i], r.y[i], r.z[i], r.t[i], if i == 0 { speed } else { sm }, r.air[i], r.path[i]);
            if i == n - 1 && r.end == FALL_END_WATER && i > 0 && i + 1 < r_cut {
                let (dx, dy, dz) = (r.x[i] - r.x[i - 1], r.y[i] - r.y[i - 1], r.z[i] - r.z[i - 1]);
                let dl = (dx * dx + dy * dy + dz * dz).sqrt();
                let (mut ox, mut oz) = (0.0, 0.0);
                let s = W::SINK_FT;
                if dl > 1e-9 && -dy / dl >= 0.5 {
                    ox = (s / -dy) * dx;
                    oz = (s / -dy) * dz;
                }
                let step = (ox * ox + s * s + oz * oz).sqrt();
                put(
                    &mut sc,
                    r.x[i] + ox,
                    r.y[i] - s,
                    r.z[i] + oz,
                    r.t[i] + s / r.spd[i].max(0.5),
                    (-step / W::SPEED_DECAY_FT).exp() * sm,
                    r.air[i],
                    r.path[i] + step,
                );
                sc.sink = true;
            }
            i += 1;
        }
        // The end field: 1 on a water column with its sink (0 on the sink), else the fade over the last 6 ft of path.
        let written = sc.x.len() - usize::from(sc.sink);
        let p_last = r.path[written - 1];
        for k in 0..written {
            sc.end[k] = if sc.sink { 1.0 } else { ((p_last - r.path[k]) / W::END_FADE_FT).clamp(0.0, 1.0) };
        }
        sheet_cols.push(sc);
        path_rows.push(written);
    }

    // The hotfix's sheet (16.3.4 .. 16.3.10).
    let sheet = build_fall_sheet(
        &sheet_cols,
        &SheetOptions { spacing, crest_y, speed, ground, depth_scale: slab.0, bulk: slab.1, slot: slot as f64 },
    );
    let live = |c: usize| !sheet.merged[c];

    // The landing row of each column: a water column's water row; a dry one's landPick row (16.3.2), else its last.
    let kept_water = |c: usize| pass.rows[c].end == FALL_END_WATER && pass.counted[c] <= r_cut;
    let land_row = |c: usize| -> usize {
        let rows = path_rows[c];
        if pass.rows[c].end == FALL_END_WATER {
            return rows - 1;
        }
        let pick = land_pick(&pass.rows[c], &pass.flags[c], rows.min(r_cut), crest_y, pass.runout[c]);
        if pick >= 1 && (pick as usize) < rows { pick as usize } else { rows - 1 }
    };

    // Foam strip (12.2.10; hotfix: runs of live kept-water columns, broken over 3 x spacing between landings).
    let mut runs: Vec<Vec<usize>> = Vec::new();
    {
        let split2 = (3.0 * spacing).powi(2);
        let mut run: Vec<usize> = Vec::new();
        let close = |run: &mut Vec<usize>, runs: &mut Vec<Vec<usize>>| {
            if run.len() >= 2 {
                runs.push(std::mem::take(run));
            } else {
                run.clear();
            }
        };
        for c in 0..ncols {
            if !live(c) {
                continue;
            }
            if !kept_water(c) {
                close(&mut run, &mut runs);
                continue;
            }
            if let Some(&prev) = run.last() {
                let (a, b) = (&pass.rows[prev], &pass.rows[c]);
                let (la, lb) = (a.x.len() - 1, b.x.len() - 1);
                let d2 = (b.x[lb] - a.x[la]).powi(2) + (b.y[lb] - a.y[la]).powi(2) + (b.z[lb] - a.z[la]).powi(2);
                if d2 > split2 {
                    close(&mut run, &mut runs);
                }
            }
            run.push(c);
        }
        close(&mut run, &mut runs);
    }
    let mut foam: Vec<f64> = Vec::new();
    let slot_f = slot as f64;
    for run in &runs {
        for &c in run {
            let (col, r) = (&pass.cols[c], &pass.rows[c]);
            let l = r.x.len() - 1;
            let (mut fx, mut fz) = (col.fx, col.fz);
            if l >= 1 {
                let (hx, hz) = (r.x[l] - r.x[l - 1], r.z[l] - r.z[l - 1]);
                let hl = hx.hypot(hz);
                if hl >= 1e-6 {
                    fx = hx / hl;
                    fz = hz / hl;
                }
            }
            let drop = crest_y - r.y[l];
            let wd = (1.5 * drop).clamp(4.0, 40.0);
            let (ax, az) = (fz * wd / 2.0, -fx * wd / 2.0);
            let edge = ((c.min(ncols - 1 - c)) as f64 / 3.0).min(1.0);
            let y = r.y[l] + 0.1;
            let (t, spd) = (r.t[l], r.spd[l]);
            let fk = FALL_KIND_FOAM as f64;
            for (x, z, end) in [(r.x[l] + ax, r.z[l] + az, 0.0), (r.x[l], r.z[l], 1.0), (r.x[l] - ax, r.z[l] - az, 0.0)] {
                foam.extend([x, y, z, col.s, t, spd, 0.0, edge, end, fk, slot_f, drop, 0.0, 1.0, 0.0, 0.0]);
            }
        }
    }
    let foam_count = foam.len() / FALL_VERTEX_FLOATS;

    // Room: the ribbons may take a fall past its budget (16.3.3), never past the track's buffers.
    let sheet_all = sheet.verts.len() / FALL_VERTEX_FLOATS;
    let total = sheet_all + foam_count;
    let mut foam_tris: Vec<usize> = Vec::new();
    {
        let mut fb = sheet_all;
        for run in &runs {
            for i in 0..run.len() - 1 {
                let a = fb + 3 * i;
                let b2 = a + 3;
                foam_tris.extend([a, b2, b2 + 1, a, b2 + 1, a + 1, a + 1, b2 + 1, b2 + 2, a + 1, b2 + 2, a + 2]);
            }
            fb += 3 * run.len();
        }
    }
    let n_idx = sheet.tris.len() + foam_tris.len();
    if base + total > FALL_MAX_TRACK_VERTICES || n_idx > room {
        return None;
    }

    // The vertices, anchor-relative in 1/256 ft.
    let fl = FALL_VERTEX_FLOATS;
    let uu = FALL_VERTEX_UNITS_PER_FT;
    let (x0, z0) = (crest.px[0], crest.pz[0]);
    vb.resize((base + total) * fl, 0.0);
    let mut write = |src: &[f64], n: usize, at: usize| {
        for v in 0..n {
            let (o, i) = ((at + v) * fl, v * fl);
            for k in 0..fl {
                vb[o + k] = src[i + k] as f32;
            }
            vb[o] = ((src[i] - x0) * uu) as f32;
            vb[o + 1] = ((src[i + 1] - crest_y) * uu) as f32;
            vb[o + 2] = ((src[i + 2] - z0) * uu) as f32;
        }
    };
    write(&sheet.verts, sheet_all, base);
    write(&foam, foam_count, base + sheet_all);
    ib.resize(ibase + n_idx, 0);
    let mut q = ibase;
    for &v in &sheet.tris {
        ib[q] = (base as i64 + v as i64) as u32;
        q += 1;
    }
    for &v in &foam_tris {
        ib[q] = (base + v) as u32;
        q += 1;
    }

    // Bounds, every part included.
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for v in base..base + total {
        for k in 0..3 {
            let p = vb[v * fl + k] as f64;
            if p < min[k] {
                min[k] = p;
            }
            if p > max[k] {
                max[k] = p;
            }
        }
    }

    // Landings: one per stream (16.3.12).
    let mut ends = FallEnds::default();
    for r in &pass.rows {
        match r.end {
            FALL_END_WATER => ends.water += 1,
            FALL_END_REST => ends.rest += 1,
            FALL_END_LIMIT => ends.limit += 1,
            _ => {}
        }
    }
    let streams = fall_streams(&pass, &sheet, &crest, crest_y, spacing, water, fall.source, ground, &kept_water, &land_row, &path_rows);
    let mut main = 0;
    for (i, s) in streams.iter().enumerate() {
        if s.columns > streams[main].columns {
            main = i;
        }
    }
    let landing = match streams.get(main) {
        Some(m) => FallLanding { x: m.x, y: m.y, z: m.z, width: m.width, drop: m.drop, dir_x: m.dir_x, dir_z: m.dir_z },
        None => {
            // (Not reached: a fall keeps at least one live column.) The 0.53 dry rule.
            let (r, l) = (&pass.rows[0], path_rows[0] - 1);
            FallLanding { x: r.x[l], y: r.y[l], z: r.z[l], width: 0.0, drop: crest_y - r.y[l], dir_x: 0.0, dir_z: 1.0 }
        }
    };

    let rows_min = sheet.rows.iter().copied().min().unwrap_or(0);
    let rows_max = sheet.rows.iter().copied().max().unwrap_or(0);
    let p0 = fall.points[0];
    let total_columns = streams.iter().map(|s| s.columns).sum();
    Some(BuiltFall {
        slot,
        index,
        id: fall.id,
        source: fall.source,
        flags: fall.flags,
        world_ft,
        anchor_ft: [x0, crest_y, z0],
        anchor: [p0.x as f64 * 16.0, fall.height as f64 * 128.0, p0.z as f64 * 16.0],
        first_vertex: base,
        vertex_count: total,
        sheet_vertex_count: sheet.sheet_count,
        ribbon_vertex_count: sheet.ribbon_count,
        back_vertex_count: sheet.back_count,
        foam_vertex_count: foam_count,
        column_rows: sheet.rows.clone(),
        first_index: ibase,
        index_count: q - ibase,
        back_triangle_count: sheet.back_tris,
        ribbon_triangle_count: sheet.ribbon_tris,
        merged_columns: sheet.merges,
        dropped_triangles: sheet.dropped_tris,
        spacing,
        shortened,
        row_limit: shortened.then_some(r_cut),
        columns: ncols,
        rows_min,
        rows_max,
        ends,
        bounds: FallBounds { min, max },
        streams,
        total_columns,
        landing,
        crest_length_ft: crest.len,
        crest_speed_ft_per_sec: speed,
        crest_y_ft: crest_y,
        opacity: fall.opacity,
        mist: fall.mist,
        volume: fall.volume,
        mist_depth: fall.mist_depth,
        mist_height: fall.mist_height,
        rough_from: fall.rough_from,
        sound_name: fall.sound_name.clone(),
        texture_name: fall.texture_name.clone(),
        rng_seed: (fall.id as u32).wrapping_mul(0x3c6ef362).wrapping_add(0x9e3779b1),
    })
}

/// Whether two neighbouring landings are one stream (16.3.12, landContinuous): sampled every foot along the straight
/// line between them, water landings need water above the ground at every sample, dry ones ground no more than 2 ft
/// above the line.
fn land_continuous(a: [f64; 3], b: [f64; 3], wet: bool, ground: FallGround, water: FallWater, source: u8) -> bool {
    let (dx, dz) = (b[0] - a[0], b[2] - a[2]);
    let n = dx.hypot(dz).ceil();
    let mut k = 1.0;
    while k < n {
        let t = k / n;
        let (x, z) = (a[0] + dx * t, a[2] + dz * t);
        let g = ground(x, z);
        if wet {
            match water(x, z, source) {
                Some(w) if w > g => {}
                _ => return false,
            }
        } else if g > a[1] + (b[1] - a[1]) * t + 2.0 {
            return false;
        }
        k += 1.0;
    }
    true
}

/// The streams of a fall (16.3.12): candidates, groups, the 4 largest, their measures.
#[allow(clippy::too_many_arguments)]
fn fall_streams(
    pass: &CountPass,
    sheet: &Sheet,
    crest: &Crest,
    crest_y: f64,
    spacing: f64,
    water: FallWater,
    source: u8,
    ground: FallGround,
    kept_water: &dyn Fn(usize) -> bool,
    land_row: &dyn Fn(usize) -> usize,
    path_rows: &[usize],
) -> Vec<FallStream> {
    let cn = pass.cols.len();
    let live_cols: Vec<usize> = (0..cn).filter(|&c| !sheet.merged[c] && path_rows[c] >= 1).collect();
    let any_water = live_cols.iter().any(|&c| kept_water(c));
    let cand = |c: usize| if any_water { kept_water(c) } else { true };
    let point = |c: usize| {
        let (r, l) = (&pass.rows[c], land_row(c));
        [r.x[l], r.y[l], r.z[l]]
    };
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut cur: Vec<usize> = Vec::new();
    for &c in &live_cols {
        if !cand(c) {
            if !cur.is_empty() {
                groups.push(std::mem::take(&mut cur));
            }
            continue;
        }
        if let Some(&last) = cur.last() {
            if !land_continuous(point(last), point(c), any_water, ground, water, source) {
                groups.push(std::mem::take(&mut cur));
            }
        }
        cur.push(c);
    }
    if !cur.is_empty() {
        groups.push(cur);
    }
    let mut keep: Vec<usize> = (0..groups.len()).collect();
    if groups.len() > FALL_MAX_STREAMS {
        let mut used = vec![false; groups.len()];
        keep.clear();
        for _ in 0..FALL_MAX_STREAMS {
            let mut b: Option<usize> = None;
            for (i, g) in groups.iter().enumerate() {
                if !used[i] && b.map_or(true, |b| g.len() > groups[b].len()) {
                    b = Some(i);
                }
            }
            let b = b.unwrap_or(0);
            used[b] = true;
            keep.push(b);
        }
        keep.sort_unstable();
    }
    let (mut sdx, mut sdz) = (0.0, 0.0);
    for k in 0..crest.pfx.len() {
        sdx += crest.pfx[k];
        sdz += crest.pfz[k];
    }
    keep.iter()
        .map(|&gi| {
            let g = &groups[gi];
            let (mut sy, mut hx, mut hz) = (0.0, 0.0, 0.0);
            for &c in g {
                let (r, l) = (&pass.rows[c], land_row(c));
                sy += r.y[l];
                if l >= 1 {
                    let (dx, dz) = (r.x[l] - r.x[l - 1], r.z[l] - r.z[l - 1]);
                    let ll = dx.hypot(dz);
                    if ll > 1e-6 {
                        hx += dx / ll;
                        hz += dz / ll;
                    }
                }
            }
            let (hl, cl) = (hx.hypot(hz), sdx.hypot(sdz));
            let (fx, fz) = if hl > 1e-6 {
                (hx / hl, hz / hl)
            } else if cl > 1e-6 {
                (sdx / cl, sdz / cl)
            } else {
                (0.0, 1.0)
            };
            let (mut amin, mut amax, mut sb) = (f64::INFINITY, f64::NEG_INFINITY, 0.0);
            for &c in g {
                let [x, _, z] = point(c);
                let (a, b) = (z * fx - x * fz, x * fx + z * fz);
                if a < amin {
                    amin = a;
                }
                if a > amax {
                    amax = a;
                }
                sb += b;
            }
            let n = g.len() as f64;
            let (mb, ma, y) = (sb / n, (amin + amax) / 2.0, sy / n);
            let mut width = amax - amin + spacing;
            if g.len() == 1 {
                let w = sheet.ribbon_width.get(sheet.base[g[0]] + land_row(g[0])).copied().unwrap_or(0.0);
                if w > 0.0 {
                    width = w;
                }
            }
            FallStream {
                x: mb * fx - ma * fz,
                y,
                z: mb * fz + ma * fx,
                width,
                drop: crest_y - y,
                dir_x: fx,
                dir_z: fz,
                columns: g.len(),
                water: any_water,
            }
        })
        .collect()
}

// ---- Mist (12.4, 16.4) ----

/// Fog volume slots, shared by the .SIT fog volumes (type 14) and the falls' mist.
pub const FOG_VOLUME_SLOTS: usize = 64;
/// All nine weathers, and without Snow (bit 5) for a FREEZE fall.
pub const FALL_MIST_WEATHER_ALL: u32 = 0x1ff;
pub const FALL_MIST_WEATHER_NO_SNOW: u32 = 0x1df;

/// A mist volume may be added while the SIT volumes plus the mist volumes so far are below 64.
/// `fallMistSlotFree`.
pub fn fall_mist_slot_free(sit_fog_volumes: usize, mist_volumes: usize) -> bool {
    sit_fog_volumes + mist_volumes < FOG_VOLUME_SLOTS
}

/// `FallMist`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FallMist {
    pub density: f64,
    /// Box size, ft: W across the landing, L along it, H tall.
    pub width_ft: f64,
    pub length_ft: f64,
    pub height_ft: f64,
    /// Centre x, z in [0, W) and the floor y, ft.
    pub centre: [f64; 2],
    pub floor_ft: f64,
    /// Unit horizontal axes of W and L.
    pub axis_w: [f64; 2],
    pub axis_l: [f64; 2],
    /// The fog parameters, as a SIT fog record (base 0: the floor is `floor_ft`).
    pub fog: SitFog,
}

/// The record fields the mist reads (`Pick<WflFall, "mist" | "mistDepth" | "mistHeight" | "flags">`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FallMistRecord {
    pub mist: f64,
    pub mist_depth: f64,
    pub mist_height: f64,
    pub flags: u16,
}

impl From<&WflFall> for FallMistRecord {
    fn from(f: &WflFall) -> Self {
        Self { mist: f.mist as f64, mist_depth: f.mist_depth as f64, mist_height: f.mist_height as f64, flags: f.flags }
    }
}

impl From<&BuiltFall> for FallMistRecord {
    fn from(f: &BuiltFall) -> Self {
        Self { mist: f.mist as f64, mist_depth: f.mist_depth as f64, mist_height: f.mist_height as f64, flags: f.flags }
    }
}

fn wrap_world(v: f64, w: f64) -> f64 {
    let r = v % w;
    if r < 0.0 { r + w } else { r }
}

/// A built fall's mist fog volume for one stream (16.4), or `None` when it has none: `stream` (default 0) indexes
/// `fall.streams`; `record` is the fall's own when `None`. Dry streams have mist too. The density takes the stream's
/// share of the columns before the clamp; the box is W = width + 2 clamp(0.05 drop + 2, 2, 6) (at least 6) across,
/// L along, H up, from the stream's landing. `waterfall_mist_pct` is `[Graphics] waterfallMist`. `fallMist`.
pub fn fall_mist(fall: &BuiltFall, record: Option<FallMistRecord>, waterfall_mist_pct: Option<f64>, stream: Option<usize>) -> Option<FallMist> {
    let record = record.unwrap_or_else(|| fall.into());
    let pct = waterfall_mist_pct.unwrap_or(100.0).max(0.0);
    let st = fall.streams.get(stream.unwrap_or(0))?;
    if !(record.mist > 0.0) {
        return None;
    }
    let drop = st.drop;
    let share = if fall.total_columns >= 1 { st.columns as f64 / fall.total_columns as f64 } else { 1.0 };
    let k = (fall.crest_speed_ft_per_sec * fall.crest_length_ft * drop / 7200.0) * share;
    let density = (record.mist / 100.0) * k.clamp(0.25, 2.0) * (pct / 100.0);
    if !(density > 0.0) {
        return None;
    }
    let length_ft = (0.6 * drop).max(20.0) * record.mist_depth / 100.0;
    let width_ft = (st.width + 2.0 * (0.05 * drop + 2.0).clamp(2.0, 6.0)).max(6.0);
    let height_ft = ((0.7 * drop).min(120.0) * record.mist_height / 100.0).min(240.0);
    let (dir_x, dir_z) = (st.dir_x, st.dir_z);
    let has = dir_x.hypot(dir_z) > 1e-6;
    let w = fall.world_ft;
    let cx = wrap_world(st.x + if has { 0.3 * length_ft * dir_x } else { 0.0 }, w);
    let cz = wrap_world(st.z + if has { 0.3 * length_ft * dir_z } else { 0.0 }, w);
    let vis = (120.0 / density).clamp(20.0, 1000.0);
    let wmask = if record.flags & FALL_FLAG_FREEZE != 0 { FALL_MIST_WEATHER_NO_SNOW } else { FALL_MIST_WEATHER_ALL };
    Some(FallMist {
        density,
        width_ft,
        length_ft,
        height_ft,
        centre: [cx, cz],
        floor_ft: st.y - 2.0,
        axis_w: if has { [-dir_z, dir_x] } else { [1.0, 0.0] },
        axis_l: if has { [dir_x, dir_z] } else { [0.0, 1.0] },
        fog: SitFog {
            w: width_ft,
            l: length_ft,
            h: height_ft,
            base: 0.0,
            vis,
            color: [0.75, 0.78, 0.82],
            half: height_ft * 0.5,
            edge: 20.0,
            top: 5.0,
            bot: 0.0,
            max_op: 1.0,
            wmask: wmask as f64,
            round: 1.0,
            wisp: 0.6,
            wsize: 25.0,
            wspd: 2.0,
        },
    })
}

/// One mist that found a fog slot.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FallMistSlot {
    pub slot: usize,
    pub stream: usize,
    pub mist: FallMist,
}

/// A stream whose mist found no slot.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct FallMistNoSlot {
    pub slot: usize,
    pub stream: usize,
}

/// `fallMists`' result.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FallMists {
    pub mists: Vec<FallMistSlot>,
    pub no_slot: Vec<FallMistNoSlot>,
}

/// Every built fall's mists (16.4), with the 64 shared slots: the stream index outside, the falls inside, so every
/// fall's first stream takes a slot before any second stream. `no_slot` lists the streams that found none.
/// `fallMists`.
pub fn fall_mists(falls: &[BuiltFall], sit_fog_volumes: Option<usize>, waterfall_mist_pct: Option<f64>) -> FallMists {
    let sit = sit_fog_volumes.unwrap_or(0);
    let (mut mists, mut no_slot) = (Vec::new(), Vec::new());
    for stream in 0..FALL_MAX_STREAMS {
        for f in falls {
            if stream >= f.streams.len() {
                continue;
            }
            let Some(m) = fall_mist(f, None, waterfall_mist_pct, Some(stream)) else { continue };
            if !fall_mist_slot_free(sit, mists.len()) {
                no_slot.push(FallMistNoSlot { slot: f.slot, stream });
                continue;
            }
            mists.push(FallMistSlot { slot: f.slot, stream, mist: m });
        }
    }
    FallMists { mists, no_slot }
}

// ---- Sound (12.7) ----

/// The track's looping-sound table, shared with the SIT continuous sounds; the room left is the caller's.
pub const FALL_SOUND_LOOP_ROOM: usize = 30;
/// The engine's default sound range (the falloff's R).
pub const FALL_SOUND_RANGE: f64 = 1000.0;

/// Why a fall is silent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum FallSilence {
    #[serde(rename = "no-sound-flag")]
    NoSoundFlag,
    #[serde(rename = "no-stem")]
    NoStem,
    #[serde(rename = "frozen")]
    Frozen,
}

/// `FallSound`: `{ silent: null, stem, file, position, volume, hearing }` or `{ silent: reason }`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum FallSound {
    Loud { silent: (), stem: String, file: String, position: [f64; 3], volume: f64, hearing: f64 },
    Silent { silent: FallSilence },
}

/// The record fields the sound reads (`Pick<WflFall, "flags" | "soundName" | "volume">`).
#[derive(Clone, Debug, PartialEq)]
pub struct FallSoundRecord {
    pub flags: u16,
    pub sound_name: String,
    pub volume: f64,
}

impl From<&WflFall> for FallSoundRecord {
    fn from(f: &WflFall) -> Self {
        Self { flags: f.flags, sound_name: f.sound_name.clone(), volume: f.volume as f64 }
    }
}

impl From<&BuiltFall> for FallSoundRecord {
    fn from(f: &BuiltFall) -> Self {
        Self { flags: f.flags, sound_name: f.sound_name.clone(), volume: f.volume as f64 }
    }
}

/// A built fall's looping sound (12.7): the main landing (the largest stream, 16.6), wrapped, its volume and
/// hearing; `record` is the fall's own when `None`. Silent without the SOUND flag, with an empty stem (there is no
/// default roar) and, with `snow`, on a FREEZE fall. `fallSound`.
pub fn fall_sound(fall: &BuiltFall, record: Option<FallSoundRecord>, snow: bool) -> FallSound {
    let record = record.unwrap_or_else(|| fall.into());
    if record.flags & FALL_FLAG_SOUND == 0 {
        return FallSound::Silent { silent: FallSilence::NoSoundFlag };
    }
    if record.sound_name.is_empty() {
        return FallSound::Silent { silent: FallSilence::NoStem };
    }
    if snow && record.flags & FALL_FLAG_FREEZE != 0 {
        return FallSound::Silent { silent: FallSilence::Frozen };
    }
    let sl = fall.crest_speed_ft_per_sec * fall.crest_length_ft;
    let w = fall.world_ft;
    FallSound::Loud {
        silent: (),
        stem: record.sound_name.clone(),
        file: format!("sound\\{}.WAV", record.sound_name),
        position: [wrap_world(fall.landing.x, w), fall.landing.y, wrap_world(fall.landing.z, w)],
        volume: (record.volume / 100.0) * (sl / 240.0).clamp(0.3, 1.0),
        hearing: 1.0 + ((sl - 240.0) / 960.0).clamp(0.0, 1.0),
    }
}

/// The continuous-sound falloff at distance d: volume * (1 - sqrt(d) / (sqrt(R) * hearing)), 0 from R on;
/// `range` is `FALL_SOUND_RANGE` when `None`. `fallSoundGain`.
pub fn fall_sound_gain(volume: f64, hearing: f64, d: f64, range: Option<f64>) -> f64 {
    let range = range.unwrap_or(FALL_SOUND_RANGE);
    if d >= range {
        return 0.0;
    }
    volume * (1.0 - (d * d).sqrt().sqrt() / (range.sqrt() * hearing))
}

// ---- Looks and texture (12.8) ----

/// The four looks (12.0.1, 12.8.3).
pub const FALL_LOOK_ORIGINAL: u8 = 0;
pub const FALL_LOOK_ENHANCED: u8 = 1;
pub const FALL_LOOK_REALISTIC: u8 = 2;
pub const FALL_LOOK_ICE: u8 = 3;
/// gpuWaterfallsAvailable bits: 1 draws at all, 4 has the ice look.
pub const FALL_GPU_DRAW: u32 = 1;
pub const FALL_GPU_ICE: u32 = 4;

/// `fallLook`'s inputs.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FallLookInput {
    pub water_realism: bool,
    pub enhanced_water: bool,
    pub weather: u32,
    pub flags: u16,
    pub gpu: u32,
}

/// The look of a fall (12.8.3): ice when Snow, FREEZE and the DLL has the ice bit; else the water mode,
/// waterRealism before enhancedWater. `None` when the DLL cannot draw falls (bit 0). `fallLook`.
pub fn fall_look(o: &FallLookInput) -> Option<u8> {
    if o.gpu & FALL_GPU_DRAW == 0 {
        return None;
    }
    if o.weather == FALL_WEATHER_SNOW && o.flags & FALL_FLAG_FREEZE != 0 && o.gpu & FALL_GPU_ICE != 0 {
        return Some(FALL_LOOK_ICE);
    }
    Some(if o.water_realism {
        FALL_LOOK_REALISTIC
    } else if o.enhanced_water {
        FALL_LOOK_ENHANCED
    } else {
        FALL_LOOK_ORIGINAL
    })
}

/// The default texture (12.8.1): the retail ripple, RIPPL100 .. RIPPL800 .. RIPPL200, 14 frames ping-pong.
/// `FALL_RIPPLE_FRAMES`.
pub const FALL_RIPPLE_FRAMES: [&str; 14] = [
    "RIPPL100.RAW", "RIPPL200.RAW", "RIPPL300.RAW", "RIPPL400.RAW", "RIPPL500.RAW", "RIPPL600.RAW", "RIPPL700.RAW",
    "RIPPL800.RAW", "RIPPL700.RAW", "RIPPL600.RAW", "RIPPL500.RAW", "RIPPL400.RAW", "RIPPL300.RAW", "RIPPL200.RAW",
];
/// A ripple frame lasts 16384 ticks (0.25 s); it does not advance in Snow or in the mirror passes.
pub const FALL_RIPPLE_FRAME_TICKS: u32 = 16384;
pub const FALL_RIPPLE_FRAME_SEC: f64 = 0.25;

/// The ripple frame name after `seconds` of advancing clock. `fallRippleFrame`.
pub fn fall_ripple_frame(seconds: f64) -> &'static str {
    let n = FALL_RIPPLE_FRAMES.len() as f64;
    let i = (seconds / FALL_RIPPLE_FRAME_SEC).floor() % n;
    let i = if i < 0.0 { i + n } else { i };
    // NaN or an infinite clock indexes past the table (undefined in the TS); the first frame here.
    FALL_RIPPLE_FRAMES.get(i as usize).copied().filter(|_| i.is_finite()).unwrap_or(FALL_RIPPLE_FRAMES[0])
}

/// A custom texture stem without a '.' gets ".RAW" (12.8.2). `fallTextureName`.
pub fn fall_texture_name(stem: &str) -> String {
    if stem.contains('.') { stem.to_string() } else { format!("{stem}.RAW") }
}

/// The `[Graphics]` keys the falls read, with their defaults (12.0.1, 12.1.1, 12.4, 12.5, 16.2.1): wfDepthScale and
/// waterfallBulk (percent, 1..1000) set the hotfix's slab thickness (`build_fall_meshes` options).
/// `FALL_GRAPHICS_DEFAULTS`.
pub const FALL_GRAPHICS_DEFAULTS: [(&str, f64); 14] = [
    ("waterfalls", 1.0),
    ("waterBodyLog", 0.0),
    ("waterfallDebug", 0.0),
    ("waterfallMist", 100.0),
    ("waterfallDroplets", 100.0),
    ("wfDepthScale", 100.0),
    ("waterfallBulk", 100.0),
    ("wfRingDecay", 15.0),
    ("wfRingStrength", 100.0),
    ("wfChurn", 100.0),
    ("wfEdge", 100.0),
    ("wfLift", 40.0),
    ("wfDepthPull", 4.0),
    ("wfFoam", 100.0),
];
