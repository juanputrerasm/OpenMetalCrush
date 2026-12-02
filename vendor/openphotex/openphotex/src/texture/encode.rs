//! Ports `src/texture/encode.ts`: encoding true-colour art as an 8-bit `.RAW` and its own `.ACT`, the inverse of
//! `decode_raw_texture`.
//!
//! The legacy texture pair an MTM2 track needs: the software renderer has no HD path, and an unmodified 1998
//! install reads nothing else.

use super::raw::TextureRangeError;
use crate::js;
use serde::ser::SerializeMap;
use serde::{Serialize, Serializer};
use std::collections::HashMap;

/// An exact-colour histogram: `0xRRGGBB` to texel count, in insertion order (a JS `Map`). `ColourHistogram`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ColourHistogram {
    order: Vec<(u32, u32)>,
    slots: HashMap<u32, usize>,
}

impl ColourHistogram {
    pub fn new() -> Self {
        Self::default()
    }
    /// `size`.
    pub fn len(&self) -> usize {
        self.order.len()
    }
    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }
    pub fn get(&self, key: u32) -> Option<u32> {
        self.slots.get(&key).map(|&i| self.order[i].1)
    }
    /// `set`: a new key goes last, an existing one keeps its place.
    pub fn set(&mut self, key: u32, count: u32) {
        match self.slots.get(&key) {
            Some(&i) => self.order[i].1 = count,
            None => {
                self.slots.insert(key, self.order.len());
                self.order.push((key, count));
            }
        }
    }
    /// `(colour, count)` in insertion order.
    pub fn iter(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        self.order.iter().copied()
    }
}

/// As the TypeScript fixtures write a `Map`: an object keyed by the decimal colour.
impl Serialize for ColourHistogram {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.order.len()))?;
        for (key, count) in &self.order {
            map.serialize_entry(&key.to_string(), count)?;
        }
        map.end()
    }
}

/// The cap keeps photographic art from growing a histogram without bound; terrain tiles never approach it.
const MAX_HISTOGRAM: usize = 1 << 18;

/// Adds up to `budget` texels of one RGBA image to a colour histogram, skipping transparent ones (alpha under
/// 128), which are never drawn. `sampleForPalette`; the TypeScript's default budget is 4096.
///
/// Count exact colours, not RGB555 buckets: the histogram is the median cut's input, and rounding every channel
/// to five bits first collapsed Baja Beach's 1,792 distinct terrain colours into 223 buckets and left an RMS
/// error of 4.07 where exact counting reaches 1.95.
pub fn sample_for_palette<'h>(histogram: &'h mut ColourHistogram, rgba: &[u8], budget: usize) -> &'h mut ColourHistogram {
    let texels = rgba.len() >> 2;
    if texels == 0 {
        return histogram;
    }
    // ceil(texels / 0) is Infinity in the TypeScript: one sample.
    let step = if budget == 0 { texels } else { texels.div_ceil(budget).max(1) };
    for i in (0..texels).step_by(step) {
        let at = i << 2;
        if rgba[at + 3] < 128 {
            continue;
        }
        let key = (rgba[at] as u32) << 16 | (rgba[at + 1] as u32) << 8 | rgba[at + 2] as u32;
        let seen = histogram.get(key);
        if seen.is_none() && histogram.len() >= MAX_HISTOGRAM {
            continue;
        }
        histogram.set(key, seen.unwrap_or(0) + 1);
    }
    histogram
}

#[derive(Clone, Copy)]
struct Weighted {
    rgb: [u8; 3],
    weight: u32,
}

/// An RGB colour, `[r, g, b]`.
pub type Rgb = [u8; 3];

/// Median cut. `medianCutPalette`.
///
/// Split the box that costs the most (its population times its longest side cubed) along that side at the
/// weighted median, until there are `count` boxes. Each box becomes its population-weighted mean, which makes the
/// result follow the art's actual density rather than the corners of its bounding box (over Baja Beach's 191
/// terrain tiles an RMS error of 1.95 where a fixed 6x6x6 cube gives 24.54).
///
/// An empty histogram gives the cube (216 colours and a 4-step grey ramp). The result can have fewer than `count`
/// colours when the art has fewer.
pub fn median_cut_palette(histogram: &ColourHistogram, count: usize) -> Vec<Rgb> {
    let entries: Vec<Weighted> = histogram
        .iter()
        .map(|(key, weight)| Weighted { rgb: [(key >> 16 & 255) as u8, (key >> 8 & 255) as u8, (key & 255) as u8], weight })
        .collect();
    if entries.is_empty() {
        return colour_cube();
    }
    let mut boxes: Vec<Vec<Weighted>> = vec![entries];
    while boxes.len() < count {
        // A stable sort by descending cost, as `boxes.sort((a, b) => cost(b) - cost(a))`.
        let mut keyed: Vec<(f64, Vec<Weighted>)> = boxes.into_iter().map(|b| (cost(&b), b)).collect();
        keyed.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        boxes = keyed.into_iter().map(|(_, b)| b).collect();
        if boxes[0].len() < 2 {
            break;
        }
        let mut cell = boxes.remove(0);
        let axis = widest_axis(&cell);
        cell.sort_by_key(|e| e.rgb[axis]);
        let total: u64 = cell.iter().map(|e| e.weight as u64).sum();
        let (mut seen, mut cut) = (0u64, 1usize);
        for (i, e) in cell[..cell.len() - 1].iter().enumerate() {
            seen += e.weight as u64;
            if seen * 2 >= total {
                cut = i + 1;
                break;
            }
        }
        let upper = cell.split_off(cut);
        boxes.push(cell);
        boxes.push(upper);
    }
    boxes.iter().map(|b| mean(b)).collect()
}

fn cost(cell: &[Weighted]) -> f64 {
    let weight: u64 = cell.iter().map(|e| e.weight as u64).sum();
    weight as f64 * (spread(cell, widest_axis(cell)).max(1) as f64).powi(3)
}

fn widest_axis(cell: &[Weighted]) -> usize {
    let (mut axis, mut best) = (0, -1i32);
    for c in 0..3 {
        let s = spread(cell, c) as i32;
        if s > best {
            best = s;
            axis = c;
        }
    }
    axis
}

fn spread(cell: &[Weighted], axis: usize) -> u8 {
    let (mut low, mut high) = (255u8, 0u8);
    for e in cell {
        low = low.min(e.rgb[axis]);
        high = high.max(e.rgb[axis]);
    }
    high.saturating_sub(low)
}

fn mean(cell: &[Weighted]) -> Rgb {
    let weight = match cell.iter().map(|e| e.weight as u64).sum::<u64>() {
        0 => 1,
        w => w,
    };
    let channel = |c: usize| {
        let sum: u64 = cell.iter().map(|e| e.rgb[c] as u64 * e.weight as u64).sum();
        js::round(sum as f64 / weight as f64) as u8
    };
    [channel(0), channel(1), channel(2)]
}

/// The 6x6x6 colour cube and a 4-step grey ramp: the palette for art with no colours to fit. `colourCube`.
pub fn colour_cube() -> Vec<Rgb> {
    let step = |i: u32, n: f64| js::round(i as f64 * 255.0 / n) as u8;
    let mut out = Vec::with_capacity(220);
    for r in 0..6 {
        for g in 0..6 {
            for b in 0..6 {
                out.push([step(r, 5.0), step(g, 5.0), step(b, 5.0)]);
            }
        }
    }
    for i in 0..4 {
        let v = step(i, 3.0);
        out.push([v, v, v]);
    }
    out
}

/// A `.RAW` index plane and its `.ACT`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EncodedRawTexture {
    pub raw: Vec<u8>,
    pub act: Vec<u8>,
}

/// One RGBA image as a `.RAW` index plane and its own 256-colour `.ACT`, each texture with its own palette as
/// Evo's art and MTM2's stock art both have. `encodeRawTexture`.
///
/// Legacy art keys transparency on palette index 0. So an image with real alpha (any texel under 128) gives up
/// index 0 to it, left black, and quantises into the other 255; one without keeps all 256. `.RAW` textures are
/// square; anything else fails (`RangeError`). Texels past the end of `rgba` take the first usable index, as the
/// TypeScript's `undefined` channels do.
pub fn encode_raw_texture(rgba: &[u8], width: usize, height: usize) -> Result<EncodedRawTexture, TextureRangeError> {
    if width != height {
        return Err(TextureRangeError::new(format!("Legacy RAW art must be square, got {width}x{height}")));
    }
    let keyed = has_alpha(rgba);
    let first = usize::from(keyed);
    let mut histogram = ColourHistogram::new();
    sample_for_palette(&mut histogram, rgba, width * height);
    let palette = median_cut_palette(&histogram, 256 - first);

    let mut act = vec![0u8; 768];
    for (i, colour) in palette.iter().enumerate() {
        let o = (first + i) * 3;
        act[o..o + 3].copy_from_slice(colour);
    }
    let mut raw = vec![0u8; width * height];
    for (i, slot) in raw.iter_mut().enumerate() {
        let at = i << 2;
        if keyed && rgba.get(at + 3).is_some_and(|&a| a < 128) {
            *slot = 0;
            continue;
        }
        *slot = (first + nearest_at(&palette, rgba, at)) as u8;
    }
    Ok(EncodedRawTexture { raw, act })
}

/// One RGBA image mapped onto an existing 768-byte `.ACT`, for art that must share a palette already in an
/// archive. `quantizeToPalette`.
///
/// Each opaque texel takes the nearest palette colour by squared RGB distance. Transparent texels (alpha under
/// 128) take index 0, the colour key, and index 0 is then left out of the search so no opaque texel becomes
/// transparent; an image without alpha may use all 256 entries. Any width and height: a caller that writes
/// classic `.RAW` art checks squareness.
pub fn quantize_to_palette(rgba: &[u8], width: usize, height: usize, act: &[u8]) -> Result<Vec<u8>, TextureRangeError> {
    if act.len() < 768 {
        return Err(TextureRangeError::new(format!("A palette is 768 bytes, got {}", act.len())));
    }
    let need = width * height * 4;
    if rgba.len() < need {
        return Err(TextureRangeError::new(format!("{width}x{height} RGBA needs {need} bytes, got {}", rgba.len())));
    }
    let keyed = has_alpha(&rgba[..need]);
    let first = usize::from(keyed);
    let palette: Vec<Rgb> = (first..256).map(|i| [act[i * 3], act[i * 3 + 1], act[i * 3 + 2]]).collect();
    let mut raw = vec![0u8; width * height];
    let mut memo: HashMap<u32, u8> = HashMap::new();
    for (i, slot) in raw.iter_mut().enumerate() {
        let at = i << 2;
        if keyed && rgba[at + 3] < 128 {
            *slot = 0;
            continue;
        }
        let key = (rgba[at] as u32) << 16 | (rgba[at + 1] as u32) << 8 | rgba[at + 2] as u32;
        *slot = *memo.entry(key).or_insert_with(|| (first + nearest(&palette, rgba[at], rgba[at + 1], rgba[at + 2])) as u8);
    }
    Ok(raw)
}

/// `nearest` for the texel at `at`; 0 when a channel lies past the end (NaN distances never win in the TS).
fn nearest_at(palette: &[Rgb], rgba: &[u8], at: usize) -> usize {
    match rgba.get(at..at + 3) {
        Some(c) => nearest(palette, c[0], c[1], c[2]),
        None => 0,
    }
}

/// The first palette index at the smallest squared RGB distance.
fn nearest(palette: &[Rgb], r: u8, g: u8, b: u8) -> usize {
    let (mut best, mut distance) = (0, i32::MAX);
    for (index, p) in palette.iter().enumerate() {
        let (dr, dg, db) = (p[0] as i32 - r as i32, p[1] as i32 - g as i32, p[2] as i32 - b as i32);
        let candidate = dr * dr + dg * dg + db * db;
        if candidate < distance {
            distance = candidate;
            best = index;
        }
    }
    best
}

fn has_alpha(rgba: &[u8]) -> bool {
    rgba.iter().skip(3).step_by(4).any(|&a| a < 128)
}
