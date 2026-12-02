//! Ports `src/texture/tiff.ts`: a minimal TIFF reader for the forms 4x4 Evolution 2 ships.
//!
//! Only these are supported, verified across the `.TIF` entries of BAJBEACH and PEAK and all 641 in the Evo 2
//! TRUCK.POD:
//!
//! - little-endian ("II", magic 42), uncompressed (Compression 1)
//! - PlanarConfiguration 1 (chunky), or absent, which means 1
//! - PhotometricInterpretation 3 (palette colour) with a ColorMap, 1 or 2 samples per pixel: the diffuse art.
//!   The second sample is opacity.
//! - PhotometricInterpretation 2 (RGB) with 3 or 4 samples per pixel: the "_BUMP" normal maps Evo 2 vehicles
//!   carry, tangent space (R and G average 128, B 253 across TrailBlazer_bump.TIF).
//!
//! Anything else is refused with a reason rather than decoded into plausible-looking garbage. (A big-endian
//! header passes `is_tiff` but is read with big-endian fields, as the TypeScript does.)
//!
//! ColorMap stores three consecutive runs (all reds, all greens, all blues) of 16-bit values, not interleaved
//! RGB triples, and the values are scaled to 0..65535.

use super::raw::RgbaImage;
use crate::js;
use serde::Serialize;
use std::collections::HashMap;
use std::fmt;

const TIFF_LITTLE_ENDIAN: u16 = 0x4949;
const TIFF_BIG_ENDIAN: u16 = 0x4d4d;
const TIFF_MAGIC: u16 = 42;

const TAG_IMAGE_WIDTH: u16 = 256;
const TAG_IMAGE_LENGTH: u16 = 257;
const TAG_BITS_PER_SAMPLE: u16 = 258;
const TAG_COMPRESSION: u16 = 259;
const TAG_PHOTOMETRIC: u16 = 262;
const TAG_STRIP_OFFSETS: u16 = 273;
const TAG_SAMPLES_PER_PIXEL: u16 = 277;
const TAG_ROWS_PER_STRIP: u16 = 278;
const TAG_STRIP_BYTE_COUNTS: u16 = 279;
const TAG_PLANAR_CONFIGURATION: u16 = 284;
const TAG_COLOR_MAP: u16 = 320;

const COMPRESSION_NONE: i64 = 1;
const PHOTOMETRIC_RGB: i64 = 2;
const PHOTOMETRIC_PALETTE: i64 = 3;
const PLANAR_CHUNKY: i64 = 1;

/// The byte size of a TIFF field type, `TYPE_SIZE`; `None` for an unknown type.
fn type_size(kind: u16) -> Option<u64> {
    match kind {
        1 | 2 | 6 | 7 => Some(1),
        3 | 8 => Some(2),
        4 | 9 | 11 => Some(4),
        5 | 10 | 12 => Some(8),
        _ => None,
    }
}

/// Why `decode_tiff` refused a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TiffError {
    /// The TypeScript's `Error`, whose message names the texture and the reason.
    Format(String),
    /// The `RangeError` the TypeScript gets allocating the image for dimensions that multiply out negative (or
    /// too large to allocate), which only signed tag types can produce.
    Range,
}

impl TiffError {
    /// The TS error name: `"Error"` or `"RangeError"`.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Format(_) => "Error",
            Self::Range => "RangeError",
        }
    }
}

impl fmt::Display for TiffError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Format(message) => f.write_str(message),
            Self::Range => f.write_str("Invalid typed array length"),
        }
    }
}

impl std::error::Error for TiffError {}

/// Which TIFF form `decode_tiff` read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TiffKind {
    /// Diffuse art.
    Palette,
    /// Evo 2's "_BUMP" normal maps.
    Rgb,
}

/// A decoded TIFF: `TiffImage`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TiffImage {
    #[serde(flatten)]
    pub image: RgbaImage,
    pub kind: TiffKind,
}

struct Reader<'a> {
    bytes: &'a [u8],
    little: bool,
}

impl Reader<'_> {
    fn u16(&self, at: usize) -> u16 {
        let b = [self.bytes[at], self.bytes[at + 1]];
        if self.little { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) }
    }
    fn u32(&self, at: usize) -> u32 {
        let b = [self.bytes[at], self.bytes[at + 1], self.bytes[at + 2], self.bytes[at + 3]];
        if self.little { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) }
    }
}

/// True when the bytes begin with a TIFF header this decoder should be given. `isTiff`.
pub fn is_tiff(bytes: Option<&[u8]>) -> bool {
    let Some(bytes) = bytes else { return false };
    if bytes.len() < 8 {
        return false;
    }
    let order = u16::from_be_bytes([bytes[0], bytes[1]]);
    if order != TIFF_LITTLE_ENDIAN && order != TIFF_BIG_ENDIAN {
        return false;
    }
    Reader { bytes, little: order == TIFF_LITTLE_ENDIAN }.u16(2) == TIFF_MAGIC
}

struct TiffTag {
    values: Vec<i64>,
}

/// Decode one of the TIFF forms 4x4 Evolution 2 ships. `decodeTiff`. Fails naming the reason for any other form.
pub fn decode_tiff(bytes: &[u8], texture_name: &str) -> Result<TiffImage, TiffError> {
    let fail = |reason: String| Err(TiffError::Format(format!("{texture_name}: {reason}")));
    if !is_tiff(Some(bytes)) {
        return fail("not a TIFF".into());
    }
    let little = u16::from_be_bytes([bytes[0], bytes[1]]) == TIFF_LITTLE_ENDIAN;
    let view = Reader { bytes, little };

    let ifd_offset = view.u32(4) as u64;
    let tags = read_ifd(&view, ifd_offset, texture_name)?;

    let width = scalar(&tags, TAG_IMAGE_WIDTH, 0);
    let height = scalar(&tags, TAG_IMAGE_LENGTH, 0);
    let compression = scalar(&tags, TAG_COMPRESSION, COMPRESSION_NONE);
    let photometric = scalar(&tags, TAG_PHOTOMETRIC, -1);
    let samples_per_pixel = scalar(&tags, TAG_SAMPLES_PER_PIXEL, 1);
    let planar = scalar(&tags, TAG_PLANAR_CONFIGURATION, PLANAR_CHUNKY);
    let bits: &[i64] = tags.get(&TAG_BITS_PER_SAMPLE).map_or(&[8], |t| &t.values);

    if width == 0 || height == 0 {
        return fail("TIFF has no dimensions".into());
    }
    if compression != COMPRESSION_NONE {
        return fail(format!("unsupported TIFF compression {compression}"));
    }
    if photometric != PHOTOMETRIC_PALETTE && photometric != PHOTOMETRIC_RGB {
        return fail(format!("unsupported TIFF photometric {photometric} (only palette colour and RGB are handled)"));
    }
    if planar != PLANAR_CHUNKY {
        return fail(format!("unsupported TIFF planar configuration {planar}"));
    }
    let paletted = photometric == PHOTOMETRIC_PALETTE;
    if paletted && samples_per_pixel != 1 && samples_per_pixel != 2 {
        return fail(format!("unsupported TIFF samples/pixel {samples_per_pixel} for a palette image"));
    }
    if !paletted && samples_per_pixel != 3 && samples_per_pixel != 4 {
        return fail(format!("unsupported TIFF samples/pixel {samples_per_pixel} for an RGB image"));
    }
    if bits.iter().any(|&b| b != 8) {
        let joined: Vec<String> = bits.iter().map(i64::to_string).collect();
        return fail(format!("unsupported TIFF bit depth {}", joined.join("/")));
    }

    let color_map: Option<&[i64]> = if paletted { tags.get(&TAG_COLOR_MAP).map(|t| t.values.as_slice()) } else { None };
    if paletted && !color_map.is_some_and(|m| m.len() >= 768) {
        return fail("TIFF palette image has no usable ColorMap".into());
    }

    let no_values: &[i64] = &[];
    let strip_offsets = tags.get(&TAG_STRIP_OFFSETS).map_or(no_values, |t| &t.values);
    let strip_counts = tags.get(&TAG_STRIP_BYTE_COUNTS).map_or(no_values, |t| &t.values);
    if strip_offsets.is_empty() {
        return fail("TIFF has no strip offsets".into());
    }
    let rows_per_strip = scalar(&tags, TAG_ROWS_PER_STRIP, height);

    /*
      ColorMap holds all reds, then all greens, then all blues, each a 16-bit value. Entries are nominally
      0..65535, but some writers store 0..255 in the low byte; if nothing in the map exceeds 255 it is read as
      already-8-bit rather than crushed to near-black.

      `entries` is a JS number: a map whose length is not a multiple of 3 gives a fractional count, and the
      fractional indices then read `undefined` (stored as 0), exactly as the TypeScript does.
    */
    let mut entries = 0.0f64;
    let mut palette: Vec<u8> = Vec::new();
    if let Some(map) = color_map {
        entries = map.len() as f64 / 3.0;
        let sixteen_bit = map.iter().any(|&v| v > 255);
        let length = entries * 3.0;
        if length.fract() != 0.0 {
            return Err(TiffError::Range);
        }
        palette = vec![0u8; length as usize];
        let at = |index: f64| -> u8 {
            match index_of(index, map.len()) {
                Some(i) if sixteen_bit => js::to_uint8((js::to_int32(map[i] as f64) >> 8) as f64),
                Some(i) => js::to_uint8(map[i] as f64),
                None => 0,
            }
        };
        let mut i = 0.0;
        while i < entries {
            let o = i as usize * 3;
            // A store past the end of the typed array is dropped (a fractional count's last entry).
            for (c, value) in [at(i), at(entries + i), at(entries * 2.0 + i)].into_iter().enumerate() {
                if let Some(slot) = palette.get_mut(o + c) {
                    *slot = value;
                }
            }
            i += 1.0;
        }
    }

    // Only signed tag types give a negative size. One negative side is the TypeScript's RangeError; two would
    // give it an image with negative sides, which `usize` cannot hold, so that is refused too.
    if width < 0 || height < 0 {
        return Err(TiffError::Range);
    }
    let texels = width.checked_mul(height).ok_or(TiffError::Range)?;
    // The TypeScript's typed array allocation fails long before this.
    if texels > (1 << 30) {
        return Err(TiffError::Range);
    }
    let mut rgba = vec![0u8; texels as usize * 4];
    let len = bytes.len() as i64;
    let row_bytes = width * samples_per_pixel;
    let mut row: i64 = 0;
    let mut strip = 0usize;
    while strip < strip_offsets.len() && row < height {
        let offset = strip_offsets[strip];
        let available = strip_counts.get(strip).copied().unwrap_or(len - offset);
        if offset < 0 || offset + available > len {
            return fail(format!("TIFF strip {strip} lies outside the file"));
        }
        let rows_here = rows_per_strip.min(height - row);
        let mut r = 0;
        while r < rows_here {
            let src = offset + r * row_bytes;
            if src + row_bytes > len {
                return fail(format!("truncated TIFF strip {strip}"));
            }
            for x in 0..width {
                let sample = (src + x * samples_per_pixel) as usize;
                let out = ((row * width + x) * 4) as usize;
                if paletted {
                    let entry = (bytes[sample] as f64).min(entries - 1.0) * 3.0;
                    for c in 0..3 {
                        rgba[out + c] = index_of(entry + c as f64, palette.len()).map_or(0, |i| palette[i]);
                    }
                    rgba[out + 3] = if samples_per_pixel == 2 { bytes[sample + 1] } else { 255 };
                } else {
                    rgba[out] = bytes[sample];
                    rgba[out + 1] = bytes[sample + 1];
                    rgba[out + 2] = bytes[sample + 2];
                    rgba[out + 3] = if samples_per_pixel == 4 { bytes[sample + 3] } else { 255 };
                }
            }
            r += 1;
            row += 1;
        }
        strip += 1;
    }

    Ok(TiffImage {
        image: RgbaImage {
            width: width as usize,
            height: height as usize,
            rgba,
            has_alpha: samples_per_pixel == 2 || samples_per_pixel == 4,
        },
        kind: if paletted { TiffKind::Palette } else { TiffKind::Rgb },
    })
}

/// A JS array index: `Some` only for an integer in `0..len` (anything else reads `undefined`).
fn index_of(index: f64, len: usize) -> Option<usize> {
    (index >= 0.0 && index.fract() == 0.0 && index < len as f64).then_some(index as usize)
}

fn read_ifd(view: &Reader, offset: u64, texture_name: &str) -> Result<HashMap<u16, TiffTag>, TiffError> {
    let len = view.bytes.len() as u64;
    if offset + 2 > len {
        return Err(TiffError::Format(format!("{texture_name}: TIFF IFD lies outside the file")));
    }
    let count = view.u16(offset as usize) as u64;
    let mut tags = HashMap::new();
    for i in 0..count {
        let record = offset + 2 + i * 12;
        if record + 12 > len {
            break;
        }
        let record = record as usize;
        let tag = view.u16(record);
        let kind = view.u16(record + 2);
        let length = view.u32(record + 4) as u64;
        let Some(size) = type_size(kind) else { continue };

        let total_bytes = size * length;
        let value_offset = if total_bytes <= 4 { record as u64 + 8 } else { view.u32(record + 8) as u64 };
        if value_offset + total_bytes > len {
            continue;
        }

        // A ColorMap is 3 * 2^bits entries; anything longer than a full 16-bit palette is left unread.
        let limit = length.min(4096);
        let mut values = Vec::with_capacity(limit as usize);
        for v in 0..limit {
            let at = (value_offset + v * size) as usize;
            values.push(match kind {
                3 => view.u16(at) as i64,
                4 => view.u32(at) as i64,
                1 | 7 => view.bytes[at] as i64,
                8 => view.u16(at) as i16 as i64,
                9 => view.u32(at) as i32 as i64,
                _ => 0,
            });
        }
        tags.insert(tag, TiffTag { values });
    }
    Ok(tags)
}

fn scalar(tags: &HashMap<u16, TiffTag>, tag: u16, fallback: i64) -> i64 {
    tags.get(&tag).and_then(|t| t.values.first().copied()).unwrap_or(fallback)
}
