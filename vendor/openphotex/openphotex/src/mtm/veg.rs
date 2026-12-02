//! Ports `src/mtm/veg.ts`: `WORLD\<stem>.VEG`, Community Patch 4's MTM2 vegetation (binary, magic "MVEG").
//!
//! Not to be confused with 4x4 Evolution's text .VEG (`src/evo/veg.ts`): same extension, different game.
//!
//! The file holds placements already made: Traxx 1.7 plants the trees and grass from painted masks
//! (ART\<stem>_V.PNG trees, ART\<stem>_G.PNG grass, shipped in the pod but never read by the engine) and the engine
//! draws what the file says. It is only read from the track's own pod. Limits: Traxx 1.7 plants at most 60 species
//! of which at most 16 ground (grass), 30,000 trees, 131,072 clumps (2,097,152 from Traxx 1.8.0), 1,024 clumps a
//! tile; Community Patch 4 beta 0.53 (hotfix 3 and 4, its load messages) holds 64 species, 32,768 trees and
//! 2,097,152 clumps.
//!
//! Layout, little-endian (Traxx TrackPODVegetation.cpp BuildVEG):
//!
//! ```text
//! header (32)  "MVEG", u16 major 1, u16 minor 0, u32 header size 32, u32 chunk count,
//!              u16 tiles X 256, u16 tiles Z 256, u32 flags 0, 8 zero bytes
//! directory    16 bytes a chunk: id[4], u32 version 1, u32 offset, u32 length;
//!              SPEC, TREE, GRAS, RULE, INFO in that order, an empty one left out
//!
//! SPEC  u32 n, u16 stride 192, u16 0; per species:
//!         0 char[64] model (bare name, e.g. PINE01.BIN)    64 char[64] far-card model
//!         128 u8 kind (0 placed tree, 1 ground/grass)       129 u8 collide (0 none, 1 trunk, 2 model)
//!         130 u8 flags (1 cast shadow, 2 far shadow, 4 cross-fade, 8 facing: always turned to the
//!             camera, so the engine draws it with no far card)
//!         132 u16 trunk diameter, 1/64 ft                   134 u16 trunk height, 1/16 ft
//!         136 u16 model fade near, 138 u16 far; 140 u16 far-card band near, 142 u16 far;
//!         144 u32 grass draw distance; 148 char[32] name (all ft; the CP4 engine reads them,
//!         0 meaning its defaults 900 / 1000 ft and vegGrassDist; Traxx 1.7 writes them as 0)
//! TREE  u32 n, u16 stride 20, u16 0; per tree, sorted by 32 ft tile (z, then x):
//!         0 i32 x, 4 i32 y, 8 i32 z (1/256 ft; y is the model origin)
//!         12 u16 species   14 u16 heading (1/65536 turn)   16 u16 scale (x 4096, at least 256)
//!         18 u8 tint (128)  19 u8 tier (scenery detail: 0 sparse, 1 normal, 2 complex)
//! GRAS  u32 n, u16 stride 12, u16 0, u32 tile count; then per tile {u16 tx, u16 tz, u32 first,
//!       u32 count}, ascending by (tz, tx); then the clumps, grouped by tile (their order inside
//!       a tile is random and the engine's density thinning relies on it):
//!         0 u16 species   2 u8 fx, 3 u8 fz (1/8 ft inside the tile)   4 i32 y (1/256 ft)
//!         8 u8 heading (1/256 turn)   9 u8 scale (0.25 + s / 64)   10 u8 tint (128)   11 0
//! RULE  Traxx's planting recipe, CRLF key=value text; the engine never reads it. A .VEG
//!       without one came from another tool and Traxx keeps it read-only.
//! INFO  CRLF key=value text: tool, toolVersion, built, trees, clumps.
//! ```
//!
//! Errors are the TS `RangeError`s, as the code `"RangeError"`.

use super::sun::split_js_lines;
use crate::text::{decode_latin1, js_trim};
use serde::Serialize;
use std::collections::BTreeMap;

pub const VEG_MAGIC: &str = "MVEG";
pub const VEG_SPEC_STRIDE: usize = 192;
pub const VEG_TREE_STRIDE: usize = 20;
pub const VEG_CLUMP_STRIDE: usize = 12;
/// Position units per foot (TREE x/y/z and clump y).
pub const VEG_UNITS_PER_FT: f64 = 256.0;
pub const VEG_KIND_PLACED: u8 = 0;
pub const VEG_KIND_GROUND: u8 = 1;
pub const VEG_FLAG_CAST_SHADOW: u8 = 1;
pub const VEG_FLAG_FAR_SHADOW: u8 = 2;
pub const VEG_FLAG_CROSSFADE: u8 = 4;
pub const VEG_FLAG_FACING: u8 = 8;
pub const VEG_COLLIDE: [&str; 3] = ["none", "trunk", "model"];

const RANGE: &str = "RangeError";

/// A species.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VegSpecies {
    pub model: String,
    pub far_model: String,
    pub kind: u8,
    pub collide: u8,
    pub flags: u8,
    /// 1/64 ft.
    pub trunk_diameter: u16,
    /// 1/16 ft.
    pub trunk_height: u16,
    /// Model fade band in ft, [near, far]; 0 = the engine's 900 / 1000 (OpenMTM2 docs/CP4_EXE_ANALYSIS.md 3).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_fade: Option<[u16; 2]>,
    /// Far-card band in ft, [near, far]; 0 = 900 / 1000.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card_band: Option<[u16; 2]>,
    /// Grass draw distance in ft; 0 = vegGrassDist (1000).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grass_distance: Option<u32>,
    /// The species' own name, or "".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Trees, one array per field (30,000 at most).
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VegTrees {
    pub count: u32,
    /// x, y, z in 1/256 ft, three per tree.
    pub position: Vec<i32>,
    pub species: Vec<u16>,
    /// 1/65536 turn.
    pub heading: Vec<u16>,
    /// x 4096.
    pub scale: Vec<u16>,
    pub tint: Vec<u8>,
    pub tier: Vec<u8>,
}

/// A grass tile's run of clumps.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VegGrassTile {
    pub tx: u16,
    pub tz: u16,
    pub first: u32,
    pub count: u32,
}

/// Grass clumps, one array per field.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VegClumps {
    pub count: u32,
    pub tiles: Vec<VegGrassTile>,
    pub species: Vec<u16>,
    /// 1/8 ft inside the tile, two per clump (fx, fz).
    pub offset: Vec<u8>,
    /// 1/256 ft.
    pub y: Vec<i32>,
    /// 1/256 turn.
    pub heading: Vec<u8>,
    /// 0.25 + s / 64.
    pub scale: Vec<u8>,
    pub tint: Vec<u8>,
}

/// A parsed .VEG.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Veg {
    pub major: u16,
    pub minor: u16,
    pub species: Vec<VegSpecies>,
    pub trees: VegTrees,
    pub clumps: VegClumps,
    /// The RULE text, or `None` (a foreign file).
    pub rule: Option<String>,
    pub info: BTreeMap<String, String>,
}

fn r16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn r32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}
fn i32le(b: &[u8], o: usize) -> i32 {
    r32(b, o) as i32
}

fn cstr(b: &[u8], o: usize, n: usize) -> String {
    let s = &b[o..o + n];
    decode_latin1(&s[..s.iter().position(|&c| c == 0).unwrap_or(n)])
}

/// Whether `bytes` starts with "MVEG". `isMtm2Veg`.
pub fn is_mtm2_veg(bytes: &[u8]) -> bool {
    bytes.starts_with(b"MVEG")
}

fn key_values(text: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for line in split_js_lines(text) {
        let Some(eq) = line.find('=') else { continue };
        if eq > 0 && !line.starts_with('#') {
            let key = js_trim(&line[..eq]);
            // A plain object ignores a string stored under "__proto__".
            if key != "__proto__" {
                out.insert(key.to_string(), js_trim(&line[eq + 1..]).to_string());
            }
        }
    }
    out
}

/// Parse a .VEG. `parseMtm2Veg`.
pub fn parse_mtm2_veg(bytes: &[u8]) -> Result<Veg, String> {
    if bytes.len() < 32 || !is_mtm2_veg(bytes) {
        return Err(RANGE.into());
    }
    let len = bytes.len() as u64;
    let major = r16(bytes, 4);
    if major > 1 {
        return Err(RANGE.into());
    }
    let header_size = r32(bytes, 8) as u64;
    let count = r32(bytes, 12) as u64;
    if header_size < 32 || header_size > len || count * 16 > len - header_size {
        return Err(RANGE.into());
    }
    // Unknown ids are skipped, so a later format can add chunks old readers pass over. The first entry of an id
    // wins: when it has a version we do not know or runs past the file, the id is absent and a later duplicate is
    // never consulted (Traxx TrackPODVegetation.cpp VegFindChunk).
    let mut chunks: Vec<([u8; 4], usize, usize)> = Vec::new();
    let mut seen: Vec<[u8; 4]> = Vec::new();
    for i in 0..count {
        let e = (header_size + i * 16) as usize;
        let id: [u8; 4] = bytes[e..e + 4].try_into().unwrap();
        if seen.contains(&id) {
            continue;
        }
        seen.push(id);
        let (ver, off, clen) = (
            r32(bytes, e + 4),
            r32(bytes, e + 8) as u64,
            r32(bytes, e + 12) as u64,
        );
        if ver != 1 || off > len || clen > len - off {
            continue;
        }
        chunks.push((id, off as usize, clen as usize));
    }
    let get = |id: &[u8; 4]| chunks.iter().find(|c| &c.0 == id).map(|c| (c.1, c.2));
    let mut species = Vec::new();
    if let Some((o, clen)) = get(b"SPEC") {
        let (n, stride) = (r32(bytes, o) as u64, r16(bytes, o + 4) as u64);
        if stride < 136 || 8 + n * stride > clen as u64 {
            return Err(RANGE.into());
        }
        for i in 0..n as usize {
            let p = o + 8 + i * stride as usize;
            let long = stride >= 0xb4;
            species.push(VegSpecies {
                model: cstr(bytes, p, 64),
                far_model: cstr(bytes, p + 64, 64),
                kind: bytes[p + 128],
                collide: bytes[p + 129],
                flags: bytes[p + 130],
                trunk_diameter: r16(bytes, p + 132),
                trunk_height: r16(bytes, p + 134),
                model_fade: long.then(|| [r16(bytes, p + 136), r16(bytes, p + 138)]),
                card_band: long.then(|| [r16(bytes, p + 140), r16(bytes, p + 142)]),
                grass_distance: long.then(|| r32(bytes, p + 144)),
                name: long.then(|| cstr(bytes, p + 148, 32)),
            });
        }
    }
    let mut trees = VegTrees::default();
    if let Some((o, clen)) = get(b"TREE") {
        let (n, stride) = (r32(bytes, o) as u64, r16(bytes, o + 4) as u64);
        if stride < VEG_TREE_STRIDE as u64 || 8 + n * stride > clen as u64 {
            return Err(RANGE.into());
        }
        let n = n as usize;
        trees = VegTrees {
            count: n as u32,
            position: Vec::with_capacity(3 * n),
            species: Vec::with_capacity(n),
            heading: Vec::with_capacity(n),
            scale: Vec::with_capacity(n),
            tint: Vec::with_capacity(n),
            tier: Vec::with_capacity(n),
        };
        for i in 0..n {
            let p = o + 8 + i * stride as usize;
            trees
                .position
                .extend([i32le(bytes, p), i32le(bytes, p + 4), i32le(bytes, p + 8)]);
            trees.species.push(r16(bytes, p + 12));
            trees.heading.push(r16(bytes, p + 14));
            trees.scale.push(r16(bytes, p + 16));
            trees.tint.push(bytes[p + 18]);
            trees.tier.push(bytes[p + 19]);
        }
    }
    let mut clumps = VegClumps::default();
    if let Some((o, clen)) = get(b"GRAS") {
        let (n, stride, ntiles) = (
            r32(bytes, o) as u64,
            r16(bytes, o + 4) as u64,
            r32(bytes, o + 8) as u64,
        );
        let rel_base = 12 + ntiles * 12;
        if stride < VEG_CLUMP_STRIDE as u64 || rel_base + n * stride > clen as u64 {
            return Err(RANGE.into());
        }
        let tiles = (0..ntiles as usize)
            .map(|t| {
                let p = o + 12 + t * 12;
                VegGrassTile {
                    tx: r16(bytes, p),
                    tz: r16(bytes, p + 2),
                    first: r32(bytes, p + 4),
                    count: r32(bytes, p + 8),
                }
            })
            .collect();
        let n = n as usize;
        let base = o + rel_base as usize;
        clumps = VegClumps {
            count: n as u32,
            tiles,
            ..VegClumps::default()
        };
        for i in 0..n {
            let p = base + i * stride as usize;
            clumps.species.push(r16(bytes, p));
            clumps.offset.extend([bytes[p + 2], bytes[p + 3]]);
            clumps.y.push(i32le(bytes, p + 4));
            clumps.heading.push(bytes[p + 8]);
            clumps.scale.push(bytes[p + 9]);
            clumps.tint.push(bytes[p + 10]);
        }
    }
    let text = |id: &[u8; 4]| get(id).map(|(o, l)| decode_latin1(&bytes[o..o + l]));
    let info = text(b"INFO");
    Ok(Veg {
        major,
        minor: r16(bytes, 6),
        species,
        trees,
        clumps,
        rule: text(b"RULE"),
        info: info.map(|t| key_values(&t)).unwrap_or_default(),
    })
}

/// A tree's or clump's world feet and scale, for drawing.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VegPlacement {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub heading_turns: f64,
    pub scale: f64,
}

/// A tree's world feet and scale, for drawing. `vegTreeAt`.
pub fn veg_tree_at(trees: &VegTrees, i: usize) -> VegPlacement {
    VegPlacement {
        x: trees.position[3 * i] as f64 / VEG_UNITS_PER_FT,
        y: trees.position[3 * i + 1] as f64 / VEG_UNITS_PER_FT,
        z: trees.position[3 * i + 2] as f64 / VEG_UNITS_PER_FT,
        heading_turns: trees.heading[i] as f64 / 65536.0,
        scale: trees.scale[i] as f64 / 4096.0,
    }
}

/// A clump's world feet and scale, for drawing (tiles are 32 ft). `vegClumpAt`.
pub fn veg_clump_at(clumps: &VegClumps, tile: &VegGrassTile, i: usize) -> VegPlacement {
    VegPlacement {
        x: tile.tx as f64 * 32.0 + clumps.offset[2 * i] as f64 / 8.0,
        y: clumps.y[i] as f64 / VEG_UNITS_PER_FT,
        z: tile.tz as f64 * 32.0 + clumps.offset[2 * i + 1] as f64 / 8.0,
        heading_turns: clumps.heading[i] as f64 / 256.0,
        scale: 0.25 + clumps.scale[i] as f64 / 64.0,
    }
}

/// `Uint8Array.from(s, (c) => c.charCodeAt(0) & 0xff)`: one byte per code point, the low byte of its first UTF-16
/// unit.
fn enc(s: &str) -> Vec<u8> {
    s.chars()
        .map(|c| {
            let mut units = [0u16; 2];
            c.encode_utf16(&mut units)[0] as u8
        })
        .collect()
}

/// What `write_mtm2_veg` writes.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct VegWrite {
    pub species: Vec<VegSpecies>,
    pub trees: VegTrees,
    pub clumps: VegClumps,
    pub rule: Option<String>,
    pub info: Option<String>,
}

/// Write a .VEG in Traxx 1.7's layout. Trees are written sorted by 32 ft tile (z, then x, stable), as Traxx does;
/// clumps must already be grouped by tile in ascending (tz, tx) order. `rule` and `info` are written verbatim when
/// given (CRLF text). With `cells`, `check_mtm2_veg_bounds` first. `writeMtm2Veg`.
///
/// A field array shorter than `count` reads as 0 where the TS reads `undefined` (and a missing tree scale stores 0,
/// as `Math.max(256, undefined)` does).
pub fn write_mtm2_veg(veg: &VegWrite, cells: Option<u32>) -> Result<Vec<u8>, String> {
    if let Some(c) = cells {
        check_mtm2_veg_bounds(&veg.trees, &veg.clumps, c)?;
    }
    let w16 = |b: &mut [u8], o: usize, v: u16| b[o..o + 2].copy_from_slice(&v.to_le_bytes());
    let w32 = |b: &mut [u8], o: usize, v: u32| b[o..o + 4].copy_from_slice(&v.to_le_bytes());
    let put = |b: &mut [u8], o: usize, src: &[u8]| b[o..o + src.len()].copy_from_slice(src);
    let mut parts: Vec<(&[u8; 4], Vec<u8>)> = Vec::new();
    if !veg.species.is_empty() {
        let mut b = vec![0u8; 8 + veg.species.len() * VEG_SPEC_STRIDE];
        w32(&mut b, 0, veg.species.len() as u32);
        w16(&mut b, 4, VEG_SPEC_STRIDE as u16);
        for (i, s) in veg.species.iter().enumerate() {
            let p = 8 + i * VEG_SPEC_STRIDE;
            let m = enc(&s.model);
            put(&mut b, p, &m[..m.len().min(63)]);
            let m = enc(&s.far_model);
            put(&mut b, p + 64, &m[..m.len().min(63)]);
            b[p + 128] = s.kind;
            b[p + 129] = if s.kind == VEG_KIND_GROUND {
                0
            } else {
                s.collide
            };
            b[p + 130] = s.flags;
            w16(&mut b, p + 132, s.trunk_diameter);
            w16(&mut b, p + 134, s.trunk_height);
            if let Some([a, z]) = s.model_fade {
                w16(&mut b, p + 136, a);
                w16(&mut b, p + 138, z);
            }
            if let Some([a, z]) = s.card_band {
                w16(&mut b, p + 140, a);
                w16(&mut b, p + 142, z);
            }
            if let Some(d) = s.grass_distance.filter(|d| *d != 0) {
                w32(&mut b, p + 144, d);
            }
            if let Some(name) = s.name.as_deref().filter(|n| !n.is_empty()) {
                let m = enc(name);
                put(&mut b, p + 148, &m[..m.len().min(31)]);
            }
        }
        parts.push((b"SPEC", b));
    }
    let t = &veg.trees;
    if t.count != 0 {
        let n = t.count as usize;
        let pos = |k: usize| t.position.get(k).copied().unwrap_or(0);
        let mut order: Vec<usize> = (0..n).collect();
        // Math.trunc(v / 8192) is integer division toward zero; the sort is stable.
        order.sort_by_key(|&i| (pos(3 * i + 2) / 8192, pos(3 * i) / 8192));
        let mut b = vec![0u8; 8 + n * VEG_TREE_STRIDE];
        w32(&mut b, 0, t.count);
        w16(&mut b, 4, VEG_TREE_STRIDE as u16);
        for (k, &i) in order.iter().enumerate() {
            let p = 8 + k * VEG_TREE_STRIDE;
            w32(&mut b, p, pos(3 * i) as u32);
            w32(&mut b, p + 4, pos(3 * i + 1) as u32);
            w32(&mut b, p + 8, pos(3 * i + 2) as u32);
            w16(&mut b, p + 12, t.species.get(i).copied().unwrap_or(0));
            w16(&mut b, p + 14, t.heading.get(i).copied().unwrap_or(0));
            w16(&mut b, p + 16, t.scale.get(i).map_or(0, |s| (*s).max(256)));
            b[p + 18] = 128;
            b[p + 19] = t.tier.get(i).copied().unwrap_or(0);
        }
        parts.push((b"TREE", b));
    }
    let c = &veg.clumps;
    if c.count != 0 {
        let n = c.count as usize;
        let mut b = vec![0u8; 12 + c.tiles.len() * 12 + n * VEG_CLUMP_STRIDE];
        w32(&mut b, 0, c.count);
        w16(&mut b, 4, VEG_CLUMP_STRIDE as u16);
        w32(&mut b, 8, c.tiles.len() as u32);
        for (k, tile) in c.tiles.iter().enumerate() {
            let p = 12 + k * 12;
            w16(&mut b, p, tile.tx);
            w16(&mut b, p + 2, tile.tz);
            w32(&mut b, p + 4, tile.first);
            w32(&mut b, p + 8, tile.count);
        }
        let base = 12 + c.tiles.len() * 12;
        for i in 0..n {
            let p = base + i * VEG_CLUMP_STRIDE;
            w16(&mut b, p, c.species.get(i).copied().unwrap_or(0));
            b[p + 2] = c.offset.get(2 * i).copied().unwrap_or(0);
            b[p + 3] = c.offset.get(2 * i + 1).copied().unwrap_or(0);
            w32(&mut b, p + 4, c.y.get(i).copied().unwrap_or(0) as u32);
            b[p + 8] = c.heading.get(i).copied().unwrap_or(0);
            b[p + 9] = c.scale.get(i).copied().unwrap_or(0);
            b[p + 10] = 128;
        }
        parts.push((b"GRAS", b));
    }
    if let Some(rule) = veg.rule.as_deref().filter(|r| !r.is_empty()) {
        parts.push((b"RULE", enc(rule)));
    }
    if let Some(info) = veg.info.as_deref().filter(|r| !r.is_empty()) {
        parts.push((b"INFO", enc(info)));
    }
    let mut offset = 32 + parts.len() * 16;
    let total = offset + parts.iter().map(|(_, b)| b.len()).sum::<usize>();
    let mut out = vec![0u8; total];
    out[..4].copy_from_slice(b"MVEG");
    w16(&mut out, 4, 1);
    w32(&mut out, 8, 32);
    w32(&mut out, 12, parts.len() as u32);
    w16(&mut out, 16, 256);
    w16(&mut out, 18, 256);
    for (k, (id, b)) in parts.iter().enumerate() {
        let e = 32 + k * 16;
        out[e..e + 4].copy_from_slice(*id);
        w32(&mut out, e + 4, 1);
        w32(&mut out, e + 8, offset as u32);
        w32(&mut out, e + 12, b.len() as u32);
        out[offset..offset + b.len()].copy_from_slice(b);
        offset += b.len();
    }
    Ok(out)
}

/// Refuse a .VEG whose placements fall outside an N-cell world (track format version 6, section 9.2): TREE x and z
/// in 0 to W * 256 (exclusive) 1/256 ft units, W = 32 N ft, and GRAS tile numbers 0 to N - 1. With N = 256 that is
/// CP4's own bound (x and z below 0x200000). The layout does not change with N; the header's tile counts stay 256 as
/// Traxx writes them. `checkMtm2VegBounds`.
pub fn check_mtm2_veg_bounds(
    trees: &VegTrees,
    clumps: &VegClumps,
    cells: u32,
) -> Result<(), String> {
    let limit = cells as f64 * 32.0 * VEG_UNITS_PER_FT;
    for i in 0..trees.count as usize {
        // A missing value is undefined in TS, and every comparison with it is false.
        let (Some(&x), Some(&z)) = (trees.position.get(3 * i), trees.position.get(3 * i + 2))
        else {
            continue;
        };
        let (x, z) = (x as f64, z as f64);
        if x < 0.0 || x >= limit || z < 0.0 || z >= limit {
            return Err(RANGE.into());
        }
    }
    for tile in &clumps.tiles {
        if tile.tx as u32 >= cells || tile.tz as u32 >= cells {
            return Err(RANGE.into());
        }
    }
    Ok(())
}
