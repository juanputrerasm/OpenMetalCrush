//! Ports `src/mtm/wtr.ts`: `WORLD\<stem>.WTR`, Community Patch 4's lakes, extra water bodies above a track's main
//! water.
//!
//! Body 0 is the track's own water, the .LVL `!waterHeight`. A .WTR adds up to 255 lakes, each a flat sheet at its
//! own height covering the tiles its map assigns it. The engine uses the tile map as written; it never floods a
//! lake itself (Traxx 1.7 does that when the author places one). Lakes have no tide and can never sit at or below
//! body 0 (the engine skips such a lake and logs BELOW_BODY0 / TOUCHES_BODY0), and heights outside 1..4096 are
//! refused (HEIGHT_RANGE).
//!
//! Layout, little-endian (Traxx 1.7.3 TrackPODLakes.cpp BuildWTR / ParseWTR):
//!
//! ```text
//! 0    "MWTR"
//! 4    u16 major = 1 (a reader refuses a newer major)
//! 6    u16 minor = 0, or 1 for a file built with Traxx 1.7.3's edge rule
//! 8    u32 header size = 32
//! 12   u32 chunk count
//! 16   u16 tiles X = 256, u16 tiles Z = 256
//! 20   u32 flags: bit 0 = the lakes were filled with the edge rule (water crosses between tiles only
//!      through an edge whose lowest point is at or below the lake's height); clear = the tile rule
//!      (Traxx 1.7.0 to 1.7.2). The tile map is final either way: the flag says how it was made.
//! 24   8 bytes zero
//! 32   directory, 16 bytes a chunk: id[4], u32 version = 1, u32 offset, u32 size
//!      BODY, then TMAP. Unknown ids are skipped, the first of a duplicate wins.
//!
//! BODY  u32 count, u16 stride = 64, u16 0, then per lake (id order 1..N):
//!       0  u8 id (index + 1)        1  u8 seed count (1..8)    2  u16 flags (1 = reflective)
//!       4  u32 height, 0.5 ft units (the !waterHeight scale)
//!       8  8 x (u16 x, u16 z) seed tiles
//!       40 u8 min x, min z, max x, max z (the bounding box; it wraps, so min may exceed max)
//!       44 u32 tile count           48..63 zero
//! TMAP  65,536 bytes, one per 32 ft tile at x + z * 256: 0 dry, else the lake's id.
//! ```
//!
//! Version 2, track format version 6 (https://openmtm2.github.io/proposals/track-format-v6, 9.1), widens the map,
//! the boxes and the heights for larger and taller worlds:
//!
//! ```text
//! 4    u16 major = 2
//! 16   u16 tiles X = 512, u16 tiles Z = 512 (worldCells; version 2 is the 512-cell world's only)
//! BODY 4  i32 height, 0.5 ft units, valid from 2 * terrainHeightBase + 1 to
//!         2 * (terrainHeightBase + 65536 / terrainHeightStep)
//!      40 u16 min x, min z, max x, max z (tiles 0..N-1)
//!      48 u32 tile count             52..63 zero
//! TMAP N * N bytes, at x + z * N.
//! ```
//!
//! The world's size picks the version: a 256-cell world's .WTR is version 1 (the CP4 file, which a .SI3 track of
//! 256 cells keeps too), a 512-cell world's version 2. A reader refuses any other pairing, and a 256-cell world's
//! lake above 2,048 ft cannot be written. CP4 0.52 refuses any major but 1, so it never misreads a version 2 file.
//!
//! Errors are the TS `RangeError`s, as the code `"RangeError"`.

use crate::js;
use serde::Serialize;

pub const WTR_MAGIC: &str = "MWTR";
pub const WTR_HEADER: usize = 32;
pub const WTR_STRIDE: usize = 64;
pub const WTR_TILES: usize = 65536;
/// Feet per .WTR height unit (the .LVL water scale).
pub const WTR_HEIGHT_FT: f64 = 0.5;
pub const WTR_FLAG_REFLECTIVE: u16 = 1;
/// Header flags (byte 20) bit 0: the lakes were filled with the edge rule.
pub const WTR_HEADER_EDGE_RULE: u32 = 1;

const RANGE: &str = "RangeError";

/// A tile position.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WtrSeed {
    pub x: u16,
    pub z: u16,
}

/// A lake's bounding box, in tiles.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WtrBox {
    pub min_x: u16,
    pub min_z: u16,
    pub max_x: u16,
    pub max_z: u16,
}

/// One lake.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WtrLake {
    pub id: u8,
    pub flags: u16,
    pub reflective: bool,
    /// Height in 0.5 ft units (signed in version 2).
    pub height: i64,
    pub height_ft: f64,
    pub seeds: Vec<WtrSeed>,
    #[serde(rename = "box")]
    pub bbox: WtrBox,
    pub tile_count: u32,
}

/// Why a lake record was left out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum WtrSkipReason {
    #[serde(rename = "id")]
    Id,
    #[serde(rename = "seeds")]
    Seeds,
    #[serde(rename = "tileCount")]
    TileCount,
}

/// A lake record left out.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WtrSkipped {
    pub record: u32,
    pub id: u8,
    pub reason: WtrSkipReason,
}

/// A parsed .WTR.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Wtr {
    pub major: u16,
    pub minor: u16,
    /// The header's u32 flags at byte 20 (0 in files before Traxx 1.7.3).
    pub header_flags: u32,
    /// Header flags bit 0: built with the edge rule.
    pub edge_rule: bool,
    pub tiles_x: u16,
    pub tiles_z: u16,
    pub lakes: Vec<WtrLake>,
    /// Lake records left out (Community Patch 4 2.0.52.4, F4): an id of 0 or one already used, a seed count outside
    /// 1..8, or a tile count that is not the number of TMAP tiles carrying the id. Their tiles are dry in `tile_map`.
    pub skipped: Vec<WtrSkipped>,
    /// Tile to lake id (0 dry), x + z * N (N = 256 in version 1, tilesX in version 2); `None` without a TMAP chunk.
    pub tile_map: Option<Vec<u8>>,
}

fn r16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn r32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

/// Whether `bytes` starts with "MWTR". `isWtr`.
pub fn is_wtr(bytes: &[u8]) -> bool {
    bytes.starts_with(b"MWTR")
}

/// Parse a .WTR, version 1 or 2. With `cells` (a version 6 track's worldCells) the header's size must be N x N and
/// the TMAP N * N bytes, else it is refused. `parseWtr`.
pub fn parse_wtr(bytes: &[u8], cells: Option<u32>) -> Result<Wtr, String> {
    if bytes.len() < WTR_HEADER || !is_wtr(bytes) {
        return Err(RANGE.into());
    }
    let len = bytes.len() as u64;
    let major = r16(bytes, 4);
    if !(1..=2).contains(&major) {
        return Err(RANGE.into());
    }
    let header_size = r32(bytes, 8) as u64;
    let count = r32(bytes, 12) as u64;
    if header_size < WTR_HEADER as u64 || header_size > len || count * 16 > len - header_size {
        return Err(RANGE.into());
    }
    let (tiles_x, tiles_z) = (r16(bytes, 16), r16(bytes, 18));
    if major == 2 && (tiles_x != 512 || tiles_z != 512) {
        return Err(RANGE.into());
    }
    // Version 1's map is 256 x 256 whatever its header says (CP4 0.52 and Traxx 1.7 read 65,536 bytes).
    let side: u32 = if major == 2 { tiles_x as u32 } else { 256 };
    if let Some(c) = cells {
        if side != c || (major == 1 && (tiles_x != 256 || tiles_z != 256)) {
            return Err(RANGE.into());
        }
    }
    let tiles = (side * side) as usize;
    let mut body: Option<(usize, u64)> = None;
    let mut tmap: Option<usize> = None;
    for i in 0..count {
        let e = (header_size + i * 16) as usize;
        let id = &bytes[e..e + 4];
        let (off, size) = (r32(bytes, e + 8) as u64, r32(bytes, e + 12) as u64);
        if off > len || size > len - off {
            continue;
        }
        if id == b"BODY" && body.is_none() {
            body = Some((off as usize, size));
        } else if id == b"TMAP" && tmap.is_none() {
            if size == tiles as u64 {
                tmap = Some(off as usize);
            } else if major == 2 || cells.is_some() {
                return Err(RANGE.into());
            }
        }
    }
    let Some((bo, bsize)) = body.filter(|b| b.1 >= 8) else {
        return Err(RANGE.into());
    };
    let n = r32(bytes, bo) as u64;
    let stride = r16(bytes, bo + 4) as u64;
    if stride < WTR_STRIDE as u64 || n > 255 || n * stride > bsize - 8 {
        return Err(RANGE.into());
    }
    let mut lakes: Vec<WtrLake> = Vec::new();
    let mut skipped = Vec::new();
    let mut used = [false; 256];
    for i in 0..n as usize {
        let r = bo + 8 + i * stride as usize;
        let (id, ns) = (bytes[r], bytes[r + 1]);
        // A malformed record is left out, the rest of the file kept (F4).
        if id == 0 || used[id as usize] {
            skipped.push(WtrSkipped {
                record: i as u32 + 1,
                id,
                reason: WtrSkipReason::Id,
            });
            continue;
        }
        used[id as usize] = true;
        if !(1..=8).contains(&ns) {
            skipped.push(WtrSkipped {
                record: i as u32 + 1,
                id,
                reason: WtrSkipReason::Seeds,
            });
            continue;
        }
        let flags = r16(bytes, r + 2);
        let height = if major == 2 {
            r32(bytes, r + 4) as i32 as i64
        } else {
            r32(bytes, r + 4) as i64
        };
        let seeds = (0..ns as usize)
            .map(|s| WtrSeed {
                x: r16(bytes, r + 8 + 4 * s),
                z: r16(bytes, r + 10 + 4 * s),
            })
            .collect();
        let bbox = if major == 2 {
            WtrBox {
                min_x: r16(bytes, r + 40),
                min_z: r16(bytes, r + 42),
                max_x: r16(bytes, r + 44),
                max_z: r16(bytes, r + 46),
            }
        } else {
            WtrBox {
                min_x: bytes[r + 40] as u16,
                min_z: bytes[r + 41] as u16,
                max_x: bytes[r + 42] as u16,
                max_z: bytes[r + 43] as u16,
            }
        };
        lakes.push(WtrLake {
            id,
            flags,
            reflective: flags & WTR_FLAG_REFLECTIVE != 0,
            height,
            height_ft: height as f64 * WTR_HEIGHT_FT,
            seeds,
            bbox,
            tile_count: r32(bytes, r + if major == 2 { 48 } else { 44 }),
        });
    }
    let mut tile_map = tmap.map(|t| bytes[t..t + tiles].to_vec());
    if let Some(map) = tile_map.as_mut() {
        let mut counts = [0u32; 256];
        for &t in map.iter() {
            counts[t as usize] += 1;
        }
        let mut bad = [false; 256];
        for k in &lakes {
            if k.tile_count != counts[k.id as usize] {
                bad[k.id as usize] = true;
                skipped.push(WtrSkipped {
                    record: 0,
                    id: k.id,
                    reason: WtrSkipReason::TileCount,
                });
            }
        }
        // TMAP tiles that name a lake left out (or no record at all) are dry.
        let mut kept = [false; 256];
        for k in lakes.iter().filter(|k| !bad[k.id as usize]) {
            kept[k.id as usize] = true;
        }
        for t in map.iter_mut() {
            if *t != 0 && !kept[*t as usize] {
                *t = 0;
            }
        }
        lakes.retain(|k| !bad[k.id as usize]);
    }
    let header_flags = r32(bytes, 20);
    Ok(Wtr {
        major,
        minor: r16(bytes, 6),
        header_flags,
        edge_rule: header_flags & WTR_HEADER_EDGE_RULE != 0,
        tiles_x,
        tiles_z,
        lakes,
        skipped,
        tile_map,
    })
}

/// The valid lake heights, in half-feet, inclusive: version 1's 1..4096, or version 2's
/// 2 * base + 1 .. 2 * (base + 65536 / step), the terrain's whole range (9.1). `wtrHeightRange` (defaults: step 128,
/// base 0).
pub fn wtr_height_range(major: u16, step: f64, base: f64) -> [f64; 2] {
    if major == 2 {
        [2.0 * base + 1.0, 2.0 * (base + 65536.0 / step)]
    } else {
        [1.0, 4096.0]
    }
}

/// The height window of a track format version 6 level: its .TXV's terrainHeightStep and terrainHeightBase. On a
/// 256-cell .SI3 the engine takes a version 1 lake (and fall) height in 1..4096 OR in the track's own window
/// 2 * base + 1 .. 2 * (base + 65536 / step) (CP4's rule, Traxx origin/main TrackPODLakes.h LakeHeightWindow).
/// Without it a version 1 file keeps the classic 1..4096.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct V6HeightWindow {
    pub step: f64,
    pub base: f64,
}

/// Whether a version 1 lake height (half-feet) is one a reader takes: 1..4096, or, with `height_window` (a 256-cell
/// .SI3), also 2 * base + 1 .. 2 * (base + 65536 / step). `wtrV1HeightOk`.
pub fn wtr_v1_height_ok(height: f64, height_window: Option<V6HeightWindow>) -> bool {
    if !is_integer(height) {
        return false;
    }
    if (1.0..=4096.0).contains(&height) {
        return true;
    }
    let Some(w) = height_window else { return false };
    let [lo, hi] = wtr_height_range(2, w.step, w.base);
    height >= lo && height <= hi
}

/// `Number.isInteger`.
pub(crate) fn is_integer(x: f64) -> bool {
    x.is_finite() && x.trunc() == x
}

/// A lake to write. Numbers are taken as the TS takes them (checked where it checks, else stored with its typed
/// store conversions).
#[derive(Debug, Clone, PartialEq)]
pub struct WtrWriteLake {
    pub flags: f64,
    pub height: f64,
    /// (x, z) seed tiles.
    pub seeds: Vec<(f64, f64)>,
    /// min x, min z, max x, max z.
    pub bbox: [f64; 4],
    pub tile_count: f64,
}

/// Options of `write_wtr`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct WtrWriteOptions {
    pub version: Option<u16>,
    pub edge_rule: bool,
    pub height_window: Option<V6HeightWindow>,
}

/// Write a .WTR as Traxx 1.7 lays one out. Lake i gets id i + 1, which `tile_map` must use. The tile map is N * N
/// bytes, and N picks the version (9.1): 256 x 256 writes version 1 (heights 1..4096, the CP4 file; a lake outside
/// that fails), 512 x 512 version 2. `version`, when given, must agree. `height_window` (a 256-cell .SI3's step and
/// base) also lets a version 1 lake take the track's height window, as the engine does (`wtr_v1_height_ok`).
/// `edge_rule` marks a file filled with the edge rule as Traxx 1.7.3 does (minor 1, header flags bit 0); without it
/// the header is Traxx 1.7.0's (minor 0, flags 0). `writeWtr`.
pub fn write_wtr(
    lakes: &[WtrWriteLake],
    tile_map: &[u8],
    opts: WtrWriteOptions,
) -> Result<Vec<u8>, String> {
    let cells = js::round((tile_map.len() as f64).sqrt()) as usize;
    if cells * cells != tile_map.len() || (cells != 256 && cells != 512) {
        return Err(RANGE.into());
    }
    if lakes.is_empty() || lakes.len() > 255 {
        return Err(RANGE.into());
    }
    let major: u16 = if cells == 512 { 2 } else { 1 };
    if opts.version.is_some_and(|v| v != major) {
        return Err(RANGE.into());
    }
    if major == 1
        && !lakes
            .iter()
            .all(|k| wtr_v1_height_ok(k.height, opts.height_window))
    {
        return Err(RANGE.into());
    }
    let tiles = cells * cells;
    let body_size = 8 + lakes.len() * WTR_STRIDE;
    let body_off = WTR_HEADER + 32;
    let tmap_off = body_off + body_size;
    let mut out = vec![0u8; tmap_off + tiles];
    let w16 = |out: &mut [u8], o: usize, v: f64| {
        out[o..o + 2].copy_from_slice(&(js::to_uint32(v) as u16).to_le_bytes())
    };
    let w32 = |out: &mut [u8], o: usize, v: f64| {
        out[o..o + 4].copy_from_slice(&js::to_uint32(v).to_le_bytes())
    };
    out[..4].copy_from_slice(b"MWTR");
    w16(&mut out, 4, major as f64);
    w16(&mut out, 6, if opts.edge_rule { 1.0 } else { 0.0 });
    w32(&mut out, 8, WTR_HEADER as f64);
    w32(&mut out, 12, 2.0);
    w16(&mut out, 16, cells as f64);
    w16(&mut out, 18, cells as f64);
    w32(
        &mut out,
        20,
        if opts.edge_rule {
            WTR_HEADER_EDGE_RULE as f64
        } else {
            0.0
        },
    );
    let dir = |out: &mut [u8], o: usize, id: &[u8; 4], off: usize, size: usize| {
        out[o..o + 4].copy_from_slice(id);
        w32(out, o + 4, 1.0);
        w32(out, o + 8, off as f64);
        w32(out, o + 12, size as f64);
    };
    dir(&mut out, WTR_HEADER, b"BODY", body_off, body_size);
    dir(&mut out, WTR_HEADER + 16, b"TMAP", tmap_off, tiles);
    w32(&mut out, body_off, lakes.len() as f64);
    w16(&mut out, body_off + 4, WTR_STRIDE as f64);
    for (i, k) in lakes.iter().enumerate() {
        let p = body_off + 8 + i * WTR_STRIDE;
        if k.seeds.is_empty() || k.seeds.len() > 8 {
            return Err(RANGE.into());
        }
        if !is_integer(k.height) || k.height < -2147483648.0 || k.height > 2147483647.0 {
            return Err(RANGE.into());
        }
        if k.bbox
            .iter()
            .any(|&t| !is_integer(t) || t < 0.0 || t >= cells as f64)
        {
            return Err(RANGE.into());
        }
        out[p] = (i + 1) as u8;
        out[p + 1] = k.seeds.len() as u8;
        w16(&mut out, p + 2, k.flags);
        // setInt32 and setUint32 store the same bytes for a 32-bit integer.
        w32(&mut out, p + 4, k.height);
        for (j, &(x, z)) in k.seeds.iter().enumerate() {
            w16(&mut out, p + 8 + 4 * j, x);
            w16(&mut out, p + 10 + 4 * j, z);
        }
        let b = k.bbox;
        if major == 2 {
            for (n, v) in b.iter().enumerate() {
                w16(&mut out, p + 40 + 2 * n, *v);
            }
            w32(&mut out, p + 48, k.tile_count);
        } else {
            for (n, v) in b.iter().enumerate() {
                out[p + 40 + n] = js::to_uint8(*v);
            }
            w32(&mut out, p + 44, k.tile_count);
        }
    }
    out[tmap_off..].copy_from_slice(tile_map);
    Ok(out)
}

/// The lake id (0 none) of the 32 ft tile under world feet (x, z); the world wraps at 32 N ft, N the map's side.
/// `wtrLakeAt`.
pub fn wtr_lake_at(tile_map: Option<&[u8]>, x_ft: f64, z_ft: f64) -> u8 {
    let Some(map) = tile_map else { return 0 };
    let n: i32 = if map.len() == 512 * 512 { 512 } else { 256 };
    let m = n - 1;
    let tx = js::to_int32((x_ft / 32.0).floor()) & m;
    let tz = js::to_int32((z_ft / 32.0).floor()) & m;
    // A shorter map reads undefined in TS; 0 here.
    map.get((tx + tz * n) as usize).copied().unwrap_or(0)
}
