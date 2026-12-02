//! Ports `src/mtm/heights.ts`: MTM2 track heights, classic, Community Patch 4 and track format version 6.
//!
//! Classic MTM2 stores DATA\<stem>.RAW as 256 x 256 bytes, a byte step being 2 ft. Community Patch 4 adds three
//! 16-bit grids, told apart by the file's length and the .TXV `terrainGrid` key:
//!
//! ```text
//!   length      samples             mode        surface
//!   65,536      u8   256 x 256      classic8    flat 32 ft triangles (the original game)
//!   131,072     u16  256 x 256      classic16   flat 32 ft triangles, finer steps
//!   131,072     u16  256 x 256      spline      terrainGrid=spline: expanded to 1024 x 1024 (terrain/spline)
//!   2,097,152   u16  1024 x 1024    fine        "Full Map": 8 ft heights stored as authored
//! ```
//!
//! 16-bit samples are little-endian, rows along Z, 1/128 ft a step; a classic byte b is b << 8. The engine keeps
//! only v >> 1 (`mtm2_engine_heights_ft`). A track can instead name a grey PNG (`terrainHeights`, see
//! `decode_mtm2_height_png`). Mode rules follow Traxx 1.7's ResolveTerrainMode. A version 6 track (`.SI3`) names its
//! heights with `terrainHeightMap` (`decode_mtm2_v6_heights`): N x N or 4N x 4N samples, base + sample / step feet.
//! Errors are the TypeScript `RangeError` messages.

use super::sit::js_number_to_string;
use crate::terrain::spline::terrain_spline_expand;
use crate::texture::png::decode_png_samples;
use serde::Serialize;

/// The CP4 terrain modes. `Mtm2TerrainMode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Mtm2TerrainMode {
    #[serde(rename = "classic8")]
    Classic8,
    #[serde(rename = "classic16")]
    Classic16,
    Spline,
    Fine,
}

/// 16-bit height units per foot.
pub const MTM2_H16_PER_FT: f64 = 128.0;
pub const MTM2_RAW_LENGTH_8BIT: usize = 65536;
pub const MTM2_RAW_LENGTH_16BIT: usize = 131072;
pub const MTM2_RAW_LENGTH_FINE: usize = 2097152;
/// Fine-grid spacing in feet (the coarse grid is 32 ft).
pub const MTM2_FINE_CELL_FT: f64 = 8.0;

/// The decoded heights of an MTM2 track, in 1/128 ft units. `Mtm2Heights`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Mtm2Heights {
    pub mode: Mtm2TerrainMode,
    /// 256 x 256 corner heights (for fine: every fourth fine point).
    pub coarse: Vec<u16>,
    /// 1024 x 1024 at 8 ft for spline (expanded) and fine; `None` for the 32 ft modes.
    pub fine: Option<Vec<u16>>,
    /// Set when the .TXV key and the file disagree, as Traxx reports it.
    pub warning: Option<String>,
}

/// `decodeMtm2HeightPng`'s result: the heights and the PNG's bit depth.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Mtm2HeightPng {
    #[serde(flatten)]
    pub heights: Mtm2Heights,
    pub bit_depth: u8,
}

/// The .TXV `terrainGrid` key read as a mode. `parseTerrainGridKey`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TerrainGridKey {
    Classic,
    Spline,
    Fine,
    Unknown,
}

/// The .TXV `terrainGrid` value as a mode, `None` when absent or blank, `Unknown` for a value no tool knows.
pub fn parse_terrain_grid_key(value: Option<&str>) -> Option<TerrainGridKey> {
    let v = crate::text::js_trim(value?).to_lowercase();
    Some(match v.as_str() {
        "" => return None,
        "classic" => TerrainGridKey::Classic,
        "spline" => TerrainGridKey::Spline,
        "fine" => TerrainGridKey::Fine,
        _ => TerrainGridKey::Unknown,
    })
}

/// The terrain mode for a height file of `length` bytes and a .TXV `terrainGrid` value. `resolveMtm2TerrainMode`.
pub fn resolve_mtm2_terrain_mode(length: usize, terrain_grid: Option<&str>) -> Result<(Mtm2TerrainMode, Option<String>), String> {
    use TerrainGridKey as K;
    let key = parse_terrain_grid_key(terrain_grid);
    let raw = terrain_grid.unwrap_or("");
    if length == MTM2_RAW_LENGTH_FINE {
        let warning = match key {
            Some(K::Spline) => Some("terrainGrid=spline but the height file is 1024 x 1024: read as a Full Map".to_string()),
            Some(K::Unknown) => Some(format!("unknown terrainGrid value \"{raw}\": the height file is 1024 x 1024, read as a Full Map")),
            Some(K::Classic) => Some("terrainGrid=classic but the height file is 1024 x 1024: read as a Full Map".to_string()),
            _ => None,
        };
        return Ok((Mtm2TerrainMode::Fine, warning));
    }
    if length != MTM2_RAW_LENGTH_8BIT && length != MTM2_RAW_LENGTH_16BIT {
        return Err(format!(
            "MTM2 height file is {length} bytes; expected 65536 (8-bit 256x256), 131072 (16-bit 256x256) or 2097152 (16-bit 1024x1024)"
        ));
    }
    let base = if length == MTM2_RAW_LENGTH_16BIT { Mtm2TerrainMode::Classic16 } else { Mtm2TerrainMode::Classic8 };
    Ok(match key {
        Some(K::Spline) => (Mtm2TerrainMode::Spline, None),
        Some(K::Fine) => (base, Some("terrainGrid=fine but the height file is 256 x 256: read as a 32 ft grid".into())),
        Some(K::Unknown) => (base, Some(format!("unknown terrainGrid value \"{raw}\": read as a 32 ft grid"))),
        _ => (base, None),
    })
}

fn u16le(bytes: &[u8], count: usize) -> Vec<u16> {
    bytes[..2 * count].chunks_exact(2).map(|p| u16::from_le_bytes([p[0], p[1]])).collect()
}

/// Every fourth sample of every fourth row of a `side`-square grid.
fn coarse_of(fine: &[u16], cells: usize) -> Vec<u16> {
    let side = 4 * cells;
    let mut coarse = vec![0u16; cells * cells];
    for z in 0..cells {
        for x in 0..cells {
            coarse[z * cells + x] = fine[4 * z * side + 4 * x];
        }
    }
    coarse
}

fn finish(mode: Mtm2TerrainMode, mut coarse: Vec<u16>, mut fine: Option<Vec<u16>>, warning: Option<String>) -> Mtm2Heights {
    if mode == Mtm2TerrainMode::Spline {
        fine = Some(terrain_spline_expand(&coarse, 256).expect("a 256 x 256 grid always expands"));
    }
    if mode == Mtm2TerrainMode::Fine {
        if let Some(f) = &fine {
            coarse = coarse_of(f, 256);
        }
    }
    let keep = matches!(mode, Mtm2TerrainMode::Spline | Mtm2TerrainMode::Fine);
    Mtm2Heights { mode, coarse, fine: if keep { fine } else { None }, warning }
}

/// Decode DATA\<stem>.RAW of an MTM2 track. `decodeMtm2Heights`.
pub fn decode_mtm2_heights(bytes: &[u8], terrain_grid: Option<&str>) -> Result<Mtm2Heights, String> {
    let (mode, warning) = resolve_mtm2_terrain_mode(bytes.len(), terrain_grid)?;
    Ok(match bytes.len() {
        MTM2_RAW_LENGTH_8BIT => finish(mode, bytes.iter().map(|&b| (b as u16) << 8).collect(), None, warning),
        MTM2_RAW_LENGTH_16BIT => finish(mode, u16le(bytes, 65536), None, warning),
        _ => finish(mode, Vec::new(), Some(u16le(bytes, 1024 * 1024)), warning),
    })
}

/// Decode a CP4 height PNG (.TXV terrainHeights): grey or grey + alpha (alpha ignored), 8 or 16 bits, 256 or 1024
/// square. 8-bit samples mean b << 8. A 1024-square image is a Full Map; a 256-square one is classic16, or spline
/// when terrainGrid says so. `decodeMtm2HeightPng`.
pub fn decode_mtm2_height_png(bytes: &[u8], terrain_grid: Option<&str>) -> Result<Mtm2HeightPng, String> {
    let png = decode_png_samples(bytes)?;
    if png.color_type != 0 && png.color_type != 4 {
        return Err("height PNG must be greyscale (RGB and palette images are refused, as the engine does)".into());
    }
    if png.bit_depth != 8 && png.bit_depth != 16 {
        return Err(format!("png: bit depth {} is not supported", png.bit_depth));
    }
    if png.width != png.height || (png.width != 256 && png.width != 1024) {
        return Err(format!("height PNG is {} x {}; expected 256 x 256 or 1024 x 1024", png.width, png.height));
    }
    let v = grey_samples(&png);
    let bit_depth = png.bit_depth;
    if png.width == 1024 {
        let (_, warning) = resolve_mtm2_terrain_mode(MTM2_RAW_LENGTH_FINE, terrain_grid)?;
        let warning8 = (bit_depth == 8).then(|| "Full Map height PNG is 8-bit: 2 ft height steps only".to_string());
        return Ok(Mtm2HeightPng { heights: finish(Mtm2TerrainMode::Fine, Vec::new(), Some(v), warning.or(warning8)), bit_depth });
    }
    let (mode, warning) = resolve_mtm2_terrain_mode(MTM2_RAW_LENGTH_16BIT, terrain_grid)?;
    Ok(Mtm2HeightPng { heights: finish(mode, v, None, warning), bit_depth })
}

/// The first channel of every pixel, an 8-bit sample b as b << 8.
fn grey_samples(png: &crate::texture::png::PngSamples) -> Vec<u16> {
    let n = png.width as usize * png.height as usize;
    (0..n)
        .map(|i| {
            let s = png.samples[i * png.channels];
            if png.bit_depth == 8 { s << 8 } else { s }
        })
        .collect()
}

/// Heights in feet as the CP4 engine holds them: v >> 1 in signed 16 bits, 1/64 ft a step. Pass the expanded grid
/// for a spline track. `mtm2EngineHeightsFt`.
pub fn mtm2_engine_heights_ft(v: &[u16]) -> Vec<f32> {
    v.iter().map(|&s| (s >> 1) as f32 / 64.0).collect()
}

/// Heights in feet (v / 128) of a 1/128 ft grid, at the file's full precision. `mtm2HeightsToFeet`.
pub fn mtm2_heights_to_feet(v: &[u16]) -> Vec<f32> {
    v.iter().map(|&s| s as f32 / 128.0).collect()
}

/// The version 6 grid modes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Mtm2V6Mode {
    Classic,
    Spline,
    Fine,
}

/// The version 6 heights of a track, in sample units. `Mtm2V6Heights`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Mtm2V6Heights {
    pub mode: Mtm2V6Mode,
    /// N, cells a side.
    pub cells: usize,
    /// N x N corner samples (for fine: every fourth fine sample).
    pub coarse: Vec<u16>,
    /// 4N x 4N at 8 ft for spline (expanded) and fine; `None` for classic.
    pub fine: Option<Vec<u16>>,
    pub step: f64,
    pub base: f64,
    /// 8 for an 8-bit PNG (samples are b << 8), else 16.
    pub bit_depth: u8,
    pub warning: Option<String>,
}

/// log2 of an allowed terrainHeightStep (1, 2, 4, .. 128).
fn step_shift(step: f64) -> Result<u32, String> {
    let shift = step.log2();
    if !(shift.is_finite() && shift.fract() == 0.0 && (0.0..=7.0).contains(&shift)) {
        return Err(format!("terrainHeightStep={}; allowed: 1, 2, 4, 8, 16, 32, 64 or 128", js_number_to_string(step)));
    }
    Ok(shift as u32)
}

fn v6_mode(side: usize, cells: usize, terrain_grid: Option<&str>) -> (Mtm2V6Mode, Option<String>) {
    let key = terrain_grid.filter(|g| !g.is_empty()).map(str::to_lowercase);
    let fine = side == 4 * cells;
    match key.as_deref() {
        // An unknown value reads as classic (readTxvV6 gives the warning), as Community Patch 4 2.0.52.4 does.
        Some(k) if !matches!(k, "classic" | "spline" | "fine") => (if fine { Mtm2V6Mode::Fine } else { Mtm2V6Mode::Classic }, None),
        k if fine => (
            Mtm2V6Mode::Fine,
            match k {
                None | Some("fine") => None,
                Some(k) => Some(format!("terrainGrid={k} but the height file is {side} x {side}: read as 8 ft heights")),
            },
        ),
        Some("spline") => (Mtm2V6Mode::Spline, None),
        Some("fine") => (Mtm2V6Mode::Classic, Some(format!("terrainGrid=fine but the height file is {side} x {side}: read as a 32 ft grid"))),
        _ => (Mtm2V6Mode::Classic, None),
    }
}

/// The options of `decode_mtm2_v6_heights`: the key's value, worldCells, and the .TXV's step, base and grid.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mtm2V6HeightOptions {
    pub name: String,
    pub cells: f64,
    /// Default 128.
    pub step: Option<f64>,
    /// Default 0.
    pub base: Option<f64>,
    pub terrain_grid: Option<String>,
}

fn ends_with_ci(name: &str, suffix: &str) -> bool {
    name.len() >= suffix.len()
        && name.is_char_boundary(name.len() - suffix.len())
        && name[name.len() - suffix.len()..].eq_ignore_ascii_case(suffix)
}

/// Decode a version 6 terrainHeightMap entry. `name` says PNG or RAW by its extension; `cells` is worldCells; step
/// and base are carried, not applied. A file of the wrong size, depth or colour type is refused.
/// `decodeMtm2V6Heights`.
pub fn decode_mtm2_v6_heights(bytes: &[u8], opts: &Mtm2V6HeightOptions) -> Result<Mtm2V6Heights, String> {
    let name = &opts.name;
    let step = opts.step.unwrap_or(128.0);
    let base = opts.base.unwrap_or(0.0);
    step_shift(step)?;
    if opts.cells != 256.0 && opts.cells != 512.0 {
        return Err(format!("worldCells={}; allowed: 256 or 512", js_number_to_string(opts.cells)));
    }
    let cells = opts.cells as usize;
    let fine_side = 4 * cells;
    let (side, samples, bit_depth);
    if ends_with_ci(name, ".png") {
        let png = decode_png_samples(bytes)?;
        if png.color_type != 0 && png.color_type != 4 {
            return Err(format!("{name}: a height PNG must be greyscale (colour type 0 or 4), not colour type {}", png.color_type));
        }
        if png.bit_depth != 8 && png.bit_depth != 16 {
            return Err(format!("{name}: a height PNG must be 8 or 16-bit, not {}-bit", png.bit_depth));
        }
        let w = png.width as usize;
        if png.width != png.height || (w != cells && w != fine_side) {
            return Err(format!(
                "{name} is {} x {}; a {cells}-cell world needs {cells} x {cells} or {fine_side} x {fine_side}",
                png.width, png.height
            ));
        }
        side = w;
        bit_depth = png.bit_depth;
        samples = grey_samples(&png);
    } else if ends_with_ci(name, ".raw") {
        let (coarse_bytes, fine_bytes) = (2 * cells * cells, 2 * fine_side * fine_side);
        if bytes.len() != coarse_bytes && bytes.len() != fine_bytes {
            return Err(format!(
                "{name} is {} bytes; a {cells}-cell world needs {coarse_bytes} ({cells} x {cells}) or {fine_bytes} ({fine_side} x {fine_side}) bytes of u16 samples",
                bytes.len()
            ));
        }
        side = if bytes.len() == coarse_bytes { cells } else { fine_side };
        bit_depth = 16;
        samples = u16le(bytes, side * side);
    } else {
        return Err(format!("terrainHeightMap={name}; it must name a .PNG or a .RAW"));
    }
    let (mode, warning) = v6_mode(side, cells, opts.terrain_grid.as_deref());
    let (coarse, fine) = if side == fine_side {
        (coarse_of(&samples, cells), Some(samples))
    } else {
        let fine = (mode == Mtm2V6Mode::Spline).then(|| terrain_spline_expand(&samples, cells).expect("a 256 or 512 grid expands"));
        (samples, fine)
    };
    let warning8 = (bit_depth == 8 && side == fine_side).then(|| "8-bit fine height PNG: 256 sample steps only".to_string());
    Ok(Mtm2V6Heights { mode, cells, coarse, fine, step, base, bit_depth, warning: warning.or(warning8) })
}

/// Samples to the recommended engine store: h128 = (sample << (7 - log2 step)) + base * 128, in 1/128 ft.
/// `mtm2V6HeightsH128`.
pub fn mtm2_v6_heights_h128(samples: &[u16], step: f64, base: f64) -> Result<Vec<i32>, String> {
    let shift = 7 - step_shift(step)?;
    let offset = base * 128.0;
    Ok(samples.iter().map(|&s| crate::js::to_int32(((s as u32) << shift) as f64 + offset)).collect())
}

/// Samples to feet, base + sample / step. `mtm2V6HeightsFt`.
pub fn mtm2_v6_heights_ft(samples: &[u16], step: f64, base: f64) -> Result<Vec<f32>, String> {
    let shift = 7 - step_shift(step)?;
    let offset = base * 128.0;
    Ok(samples.iter().map(|&s| ((((s as u32) << shift) as f64 + offset) / 128.0) as f32).collect())
}

/// The step and base a writer picks for heights spanning low_ft..high_ft: base the floor of the lowest point, step
/// the largest power of two up to 128 with (high - base) * step at most 65535. `mtm2V6StepAndBase`.
pub fn mtm2_v6_step_and_base(low_ft: f64, high_ft: f64) -> Result<(f64, f64), String> {
    let s = js_number_to_string;
    if !low_ft.is_finite() || !high_ft.is_finite() || high_ft < low_ft {
        return Err(format!("heights {}..{} ft are not a range", s(low_ft), s(high_ft)));
    }
    let base = low_ft.floor();
    if !(0.0..=32767.0).contains(&base) {
        return Err(format!(
            "lowest point {} ft: terrainHeightBase must be 0..32767 (Community Patch 4 refuses a negative base)",
            s(low_ft)
        ));
    }
    let mut step = 128.0;
    while step >= 1.0 {
        if (high_ft - base) * step <= 65535.0 {
            return Ok((step, base));
        }
        step /= 2.0;
    }
    Err(format!("heights span {} ft; the most a track can hold is 65535 ft", s(high_ft - base)))
}

/// Feet to samples for a step and base: round((ft - base) * step), refused outside 0..65535. `mtm2V6SamplesFromFt`.
pub fn mtm2_v6_samples_from_ft(feet: &[f64], step: f64, base: f64) -> Result<Vec<u16>, String> {
    step_shift(step)?;
    feet.iter()
        .map(|&f| {
            let s = crate::js::round((f - base) * step);
            if !(0.0..=65535.0).contains(&s) {
                let n = js_number_to_string;
                return Err(format!("height {} ft does not fit terrainHeightBase={}, terrainHeightStep={}", n(f), n(base), n(step)));
            }
            Ok(s as u16)
        })
        .collect()
}

/// A u16 RAW height file (little-endian samples, row by row): the .RAW form of terrainHeightMap.
/// `encodeMtm2HeightRaw16`.
pub fn encode_mtm2_height_raw16(samples: &[f64]) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(2 * samples.len());
    for (i, &v) in samples.iter().enumerate() {
        if !(v.fract() == 0.0 && (0.0..=65535.0).contains(&v)) {
            return Err(format!("height sample {i} = {} is not a u16", js_number_to_string(v)));
        }
        out.extend((v as u16).to_le_bytes());
    }
    Ok(out)
}
