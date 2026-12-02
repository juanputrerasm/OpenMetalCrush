//! Ports `src/terrain/ground-boxes.ts`: ground boxes, the solid blocks MTM, CPR, TV/F3 and Hellbender levels stand
//! on the terrain grid.
//!
//! Three companion grids, found beside the heightfield by stem (the level never names them):
//!
//! ```text
//! .RA0  1 byte per cell   the box's lower height (legacy height steps)
//! .RA1  1 byte per cell   its upper height; 0 means no box in that cell
//! .CL0  12 bytes per cell six faces, each a 2-byte .CLR texture word (see decode_clr_word)
//! ```
//!
//! A Hellbender level has a second such layer in its cavern (.RA4/.RA5/.CL2), in the same encoding on the biased
//! cavern altitude (see hb-underground.ts), so callers pass the height offset.
//!
//! Ported from JSTrackViewer's src/worker/gbox-loader.js, which found the files and decoded them in one pass. This
//! is the decoding half. Errors are the TS `RangeError`s, as the code `"RangeError"`.

use crate::js;
use serde::Serialize;

const RANGE: &str = "RangeError";

/// A decoded .CLR texture word.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClrWord {
    pub texture: i32,
    pub mirror: i32,
    pub rotation: i32,
}

/// The 2-byte texture word .CLR grids and ground-box faces use: bits 0-11 texture index, bits 12-13 mirror, bits
/// 14-15 rotation (quarter turns). Taken as a JS number (ToInt32). `decodeClrWord`.
pub fn decode_clr_word(word: f64) -> ClrWord {
    let w = js::to_int32(word);
    ClrWord {
        texture: w & 0x0fff,
        mirror: (w >> 12) & 3,
        rotation: (w >> 14) & 3,
    }
}

/// The inverse of `decode_clr_word`. A negative texture (a face with no texture) is written as 0. `encodeClrWord`
/// (mirror and rotation default to 0).
pub fn encode_clr_word(texture: f64, mirror: f64, rotation: f64) -> u16 {
    // Math.max(0, NaN) is NaN, which ToInt32 makes 0.
    let t = if texture.is_nan() {
        f64::NAN
    } else {
        texture.max(0.0)
    };
    ((js::to_int32(t) & 0x0fff)
        | ((js::to_int32(mirror) & 3) << 12)
        | ((js::to_int32(rotation) & 3) << 14)) as u16
}

/// A .CLR texture grid: one little-endian word per cell, row by row. `None` when the file is shorter than the grid.
///
/// A file of exactly one byte per cell is the narrow form Hellbender's loader (HELLBEND.EXE 0x412c3e) accepts by
/// size: each byte is a texture index with no mirror or rotation. No shipped level uses it. `decodeClrGrid`
/// (gridSize defaults to 256).
pub fn decode_clr_grid(bytes: &[u8], grid_size: usize) -> Option<Vec<u16>> {
    let cells = grid_size * grid_size;
    if bytes.len() >= cells * 2 {
        return Some(
            (0..cells)
                .map(|i| u16::from_le_bytes([bytes[2 * i], bytes[2 * i + 1]]))
                .collect(),
        );
    }
    if bytes.len() == cells {
        return Some(bytes.iter().map(|&b| b as u16).collect());
    }
    None
}

/// The bytes of a .CLR texture grid (each word taken as a JS number: low byte, then `(w >> 8) & 0xff`).
/// `encodeClrGrid`.
pub fn encode_clr_grid<T: Copy + Into<f64>>(words: &[T]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(words.len() * 2);
    for &w in words {
        let w = js::to_int32(w.into());
        bytes.push((w & 0xff) as u8);
        bytes.push(((w >> 8) & 0xff) as u8);
    }
    bytes
}

/// One box, in cell coordinates and legacy height steps; `mid*` in editor units (64 per cell).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GroundBox {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub lower: f64,
    pub upper: f64,
    pub mid_x: i32,
    pub mid_y: i32,
    pub mid_z: f64,
    pub face_texture: [i32; 6],
    pub face_rotation: [i32; 6],
    pub face_mirror: [i32; 6],
}

/// Decode a ground-box layer. Returns [] when a grid is shorter than the level's cell count; `faces` may be `None`,
/// leaving every face at texture -1.
///
/// A face grid of exactly six bytes per cell is the narrow form Hellbender's loader accepts by size
/// (HELLBEND.EXE 0x412c3e): each byte is a texture index with no mirror or rotation.
///
/// `depth` 16 reads a track format version 6 layer of u16 heights (`mtm2_ground_box_depth` tells it by size);
/// `lower` and `upper` are then the 16-bit values, in the terrain's height steps (`mtm2_ground_box_height_ft`).
/// `decodeGroundBoxes` (heightOffset defaults to 0, depth to 8).
pub fn decode_ground_boxes(
    ra0: &[u8],
    ra1: &[u8],
    cl0: Option<&[u8]>,
    grid_size: usize,
    height_offset: f64,
    depth: u8,
) -> Vec<GroundBox> {
    let cells = grid_size * grid_size;
    let per = if depth == 16 { 2 } else { 1 };
    if ra0.len() < cells * per || ra1.len() < cells * per {
        return Vec::new();
    }
    let read = |g: &[u8], i: usize| -> i32 {
        if depth == 16 {
            g[2 * i] as i32 | (g[2 * i + 1] as i32) << 8
        } else {
            g[i] as i32
        }
    };
    let face_width = match cl0 {
        None => 0,
        Some(c) if c.len() >= cells * 12 => 2,
        Some(c) if c.len() == cells * 6 => 1,
        Some(_) => return Vec::new(),
    };
    let mut boxes = Vec::new();
    for y in 0..grid_size {
        for x in 0..grid_size {
            let idx = x + y * grid_size;
            let upper = read(ra1, idx);
            if upper < 1 {
                continue;
            }
            let lower = read(ra0, idx);
            let mut face_texture = [-1; 6];
            let mut face_rotation = [0; 6];
            let mut face_mirror = [0; 6];
            if let Some(c) = cl0 {
                let base = idx * 6 * face_width;
                for face in 0..6 {
                    let off = base + face * face_width;
                    let w = if face_width == 2 {
                        c[off] as u16 | (c[off + 1] as u16) << 8
                    } else {
                        c[off] as u16
                    };
                    let word = decode_clr_word(w as f64);
                    face_texture[face] = word.texture;
                    face_mirror[face] = word.mirror;
                    face_rotation[face] = word.rotation;
                }
            }
            boxes.push(GroundBox {
                x: x as u32,
                y: y as u32,
                width: 1,
                height: 1,
                lower: lower as f64 + height_offset,
                upper: upper as f64 + height_offset,
                mid_x: ((x as i32) << 6) + 32,
                mid_y: ((y as i32) << 6) + 32,
                mid_z: ((lower + upper) >> 1) as f64 + height_offset,
                face_texture,
                face_rotation,
                face_mirror,
            });
        }
    }
    boxes
}

/// What `encode_ground_boxes` needs of a box: its cell, heights and six faces, as JS numbers (a face list may be
/// short; a missing face is 0).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GroundBoxCell {
    pub x: f64,
    pub y: f64,
    pub lower: f64,
    pub upper: f64,
    pub face_texture: Vec<f64>,
    pub face_rotation: Vec<f64>,
    pub face_mirror: Vec<f64>,
}

impl From<&GroundBox> for GroundBoxCell {
    fn from(b: &GroundBox) -> Self {
        GroundBoxCell {
            x: b.x as f64,
            y: b.y as f64,
            lower: b.lower,
            upper: b.upper,
            face_texture: b.face_texture.iter().map(|&v| v as f64).collect(),
            face_rotation: b.face_rotation.iter().map(|&v| v as f64).collect(),
            face_mirror: b.face_mirror.iter().map(|&v| v as f64).collect(),
        }
    }
}

/// The .RA0, .RA1 and .CL0 grids of a layer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GroundBoxGrids {
    pub ra0: Vec<u8>,
    pub ra1: Vec<u8>,
    pub cl0: Vec<u8>,
}

/// A typed array store at a JS number index: ignored unless the index is a whole number inside the array.
fn store(g: &mut [u8], index: f64, v: f64) {
    if index.fract() == 0.0 && index >= 0.0 && index < g.len() as f64 {
        g[index as usize] = js::to_uint8(v);
    }
}

/// The inverse of `decode_ground_boxes`: the .RA0, .RA1 and .CL0 grids of a layer. Cells without a box are zero; a
/// later box in the same cell replaces an earlier one. `height_offset` is the one `decode_ground_boxes` was given,
/// taken back off the heights. A box outside the grid, or one whose heights do not fit a byte (upper 1..255), is an
/// error, as the grids cannot hold it. `depth` 16 writes a track format version 6 layer of u16 heights (upper
/// 1..65535). `encodeGroundBoxes`.
pub fn encode_ground_boxes(
    boxes: &[GroundBoxCell],
    grid_size: usize,
    height_offset: f64,
    depth: u8,
) -> Result<GroundBoxGrids, String> {
    let cells = grid_size * grid_size;
    let bytes = if depth == 16 { 2 } else { 1 };
    let max = if depth == 16 { 65535.0 } else { 255.0 };
    let (mut ra0, mut ra1, mut cl0) = (
        vec![0u8; cells * bytes],
        vec![0u8; cells * bytes],
        vec![0u8; cells * 12],
    );
    let put = |g: &mut [u8], i: f64, v: f64| {
        if bytes == 2 {
            store(g, 2.0 * i, (js::to_int32(v) & 0xff) as f64);
            store(g, 2.0 * i + 1.0, (js::to_int32(v) >> 8) as f64);
        } else {
            store(g, i, v);
        }
    };
    let gs = grid_size as f64;
    for b in boxes {
        // NaN passes these comparisons, as in TS; its stores are then ignored.
        if b.x < 0.0 || b.y < 0.0 || b.x >= gs || b.y >= gs {
            return Err(RANGE.into());
        }
        let (lower, upper) = (b.lower - height_offset, b.upper - height_offset);
        let int = |v: f64| v.is_finite() && v.trunc() == v;
        if !(int(lower)
            && int(upper)
            && lower >= 0.0
            && lower <= max
            && upper >= 1.0
            && upper <= max)
        {
            return Err(RANGE.into());
        }
        let idx = b.x + b.y * gs;
        put(&mut ra0, idx, lower);
        put(&mut ra1, idx, upper);
        let at = |v: &[f64], k: usize| v.get(k).copied().unwrap_or(0.0);
        for face in 0..6 {
            let word = encode_clr_word(
                at(&b.face_texture, face),
                at(&b.face_mirror, face),
                at(&b.face_rotation, face),
            ) as f64;
            store(
                &mut cl0,
                idx * 12.0 + face as f64 * 2.0,
                (word as u16 & 0xff) as f64,
            );
            store(
                &mut cl0,
                idx * 12.0 + face as f64 * 2.0 + 1.0,
                (word as u16 >> 8) as f64,
            );
        }
    }
    Ok(GroundBoxGrids { ra0, ra1, cl0 })
}

/// Track format version 6 grid files (https://openmtm2.github.io/proposals/track-format-v6, section 8.2): each
/// keeps its DATA\<stem> name and layout and holds N x N cells, N being the track's worldCells. A reader refuses a
/// file whose size does not match: .CLR 2 bytes a cell, .LTE 7, .RA0 to .RA5 1 (8-bit) or 2 (16-bit), .CL0, .CL2
/// 12, .CL1 4. `MTM2_GRID_BYTES_PER_CELL`.
pub const MTM2_GRID_BYTES_PER_CELL: [(&str, &[u32]); 11] = [
    ("CLR", &[2]),
    ("LTE", &[7]),
    ("RA0", &[1, 2]),
    ("RA1", &[1, 2]),
    ("RA2", &[1, 2]),
    ("RA3", &[1, 2]),
    ("RA4", &[1, 2]),
    ("RA5", &[1, 2]),
    ("CL0", &[12]),
    ("CL1", &[4]),
    ("CL2", &[12]),
];

/// `name.replace(/^.*\./, "")`: `.` does not match a line terminator, so only a dot on the first line counts.
fn extension(name: &str) -> &str {
    let first_line = name
        .find(['\n', '\r', '\u{2028}', '\u{2029}'])
        .unwrap_or(name.len());
    match name[..first_line].rfind('.') {
        Some(dot) => &name[dot + 1..],
        None => name,
    }
}

/// Refuse a version 6 grid file whose size is not N x N cells: an error naming the file, else its bytes per cell.
/// `checkMtm2GridSize`.
pub fn check_mtm2_grid_size(name: &str, length: u64, cells: u32) -> Result<u32, String> {
    let ext = extension(name).to_uppercase();
    let Some((_, per)) = MTM2_GRID_BYTES_PER_CELL.iter().find(|(e, _)| *e == ext) else {
        return Err(RANGE.into());
    };
    let n = cells as u64 * cells as u64;
    per.iter()
        .copied()
        .find(|&b| b as u64 * n == length)
        .ok_or_else(|| RANGE.into())
}

/// The depth of a ground box pair (.RA0/.RA1, .RA4/.RA5) of a version 6 track, told by size (section 8.3): 8 for
/// one byte a cell, 16 for two. The two files of a pair must agree. `mtm2GroundBoxDepth` (names default to
/// ["RA0", "RA1"]).
pub fn mtm2_ground_box_depth(
    lower: &[u8],
    upper: &[u8],
    cells: u32,
    names: [&str; 2],
) -> Result<u8, String> {
    let a = check_mtm2_grid_size(names[0], lower.len() as u64, cells)?;
    let b = check_mtm2_grid_size(names[1], upper.len() as u64, cells)?;
    if a != b {
        return Err(RANGE.into());
    }
    Ok(if a == 2 { 16 } else { 8 })
}

/// A version 6 ground box height in feet (section 8.3): 8-bit base + 2 * byte, 16-bit base + value / step, the
/// terrain's rule. A top of 0 still means no box. `mtm2GroundBoxHeightFt` (step defaults to 128, base to 0).
pub fn mtm2_ground_box_height_ft(value: f64, depth: u8, step: f64, base: f64) -> f64 {
    if depth == 16 {
        base + value / step
    } else {
        base + 2.0 * value
    }
}
