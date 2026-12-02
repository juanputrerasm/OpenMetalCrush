//! Ports `src/texture/png.ts`: a small PNG reader for the samples themselves, at their stored bit depth.
//!
//! Browsers flatten a 16-bit grey image to 8 bits, and Community Patch 4 stores track heights as 16-bit grey PNGs
//! (DATA\<stem>_H.PNG), so this reader keeps every sample exact. It covers 8- and 16-bit samples of every colour
//! type, palette images at 1, 2, 4 or 8 bits (the samples are the palette indices, with the PLTE colours and the tRNS
//! alphas beside them), packed grey at 1, 2 or 4 bits, the five scanline filters, no interlace. tRNS is kept as
//! stored; the other ancillary chunks are skipped. Errors are the TypeScript `RangeError` messages.

use super::inflate::inflate_zlib;
use serde::Serialize;

/// PNG image samples, channel-interleaved, row-major, at the stored bit depth. `PngSamples`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PngSamples {
    pub width: u32,
    pub height: u32,
    /// 1, 2 and 4 occur only in palette and grey images.
    pub bit_depth: u8,
    /// 0 grey, 2 RGB, 3 palette, 4 grey + alpha, 6 RGBA.
    pub color_type: u8,
    /// Samples per pixel: 1 for a palette image (the index).
    pub channels: usize,
    pub samples: Vec<u16>,
    /// A palette image's PLTE: RGB triplets, one per entry (up to 256). `None` for the other types.
    pub palette: Option<Vec<u8>>,
    /// A palette image's tRNS: the alpha of the first entries (the rest are opaque). `None` without tRNS.
    pub palette_alpha: Option<Vec<u8>>,
    /// Grey or RGB tRNS: the one sample value (grey) or triplet (RGB) that is transparent. `None` without it.
    pub transparent_key: Option<Vec<u16>>,
}

const SIGNATURE: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];

/// `isPng`.
pub fn is_png(bytes: &[u8]) -> bool {
    bytes.starts_with(&SIGNATURE)
}

/// A big-endian u32; bytes past the end read as 0, as the TS's `undefined << n` does.
fn u32_at(b: &[u8], o: usize) -> u32 {
    (0..4).fold(0u32, |v, i| (v << 8) | *b.get(o + i).unwrap_or(&0) as u32)
}

fn paeth(a: i32, b: i32, c: i32) -> i32 {
    let p = a + b - c;
    let (pa, pb, pc) = ((p - a).abs(), (p - b).abs(), (p - c).abs());
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

/// Decode a PNG's samples. `decodePngSamples`.
pub fn decode_png_samples(bytes: &[u8]) -> Result<PngSamples, String> {
    if !is_png(bytes) {
        return Err("png: bad signature".into());
    }
    let mut o = 8usize;
    let (mut width, mut height, mut bit_depth, mut color_type) = (0u32, 0u32, 0u32, -1i32);
    let mut plte: Option<Vec<u8>> = None;
    let mut trns: Option<Vec<u8>> = None;
    let mut z = Vec::new();
    while o + 8 <= bytes.len() {
        let len = u32_at(bytes, o) as usize;
        let kind: String = bytes[o + 4..o + 8].iter().map(|&b| b as char).collect();
        let data = o + 8;
        if data + len > bytes.len() {
            return Err(format!("png: chunk {kind} runs past the end"));
        }
        match kind.as_str() {
            "IHDR" => {
                width = u32_at(bytes, data);
                height = u32_at(bytes, data + 4);
                bit_depth = bytes.get(data + 8).copied().unwrap_or(0) as u32;
                color_type = bytes.get(data + 9).copied().unwrap_or(0) as i32;
                if bytes.get(data + 10) != Some(&0) || bytes.get(data + 11) != Some(&0) {
                    return Err("png: unknown compression or filter method".into());
                }
                if bytes.get(data + 12) != Some(&0) {
                    return Err("png: interlaced images are not supported".into());
                }
            }
            "PLTE" => {
                if len % 3 != 0 || len == 0 || len > 768 {
                    return Err("png: bad PLTE".into());
                }
                plte = Some(bytes[data..data + len].to_vec());
            }
            "tRNS" => trns = Some(bytes[data..data + len].to_vec()),
            "IDAT" => z.extend_from_slice(&bytes[data..data + len]),
            "IEND" => break,
            _ => {}
        }
        o = data + len + 4;
    }
    if width == 0 || height == 0 {
        return Err("png: no IHDR".into());
    }
    let channels: usize = match color_type {
        0 => 1,
        2 => 3,
        3 => 1,
        4 => 2,
        6 => 4,
        _ => return Err(format!("png: unknown colour type {color_type}")),
    };
    let indexed = color_type == 3;
    if indexed {
        if !matches!(bit_depth, 1 | 2 | 4 | 8) {
            return Err(format!("png: bit depth {bit_depth} is not valid for a palette image"));
        }
        if plte.is_none() {
            return Err("png: palette image without PLTE".into());
        }
    } else if color_type == 0 {
        if !matches!(bit_depth, 1 | 2 | 4 | 8 | 16) {
            return Err(format!("png: bit depth {bit_depth} is not valid for a grey image"));
        }
    } else if bit_depth != 8 && bit_depth != 16 {
        return Err(format!("png: bit depth {bit_depth} is not supported"));
    }
    // The filters work on whole bytes: a sub-byte row is ceil(width * bits / 8) bytes, one byte per "pixel".
    let (w, h) = (width as usize, height as usize);
    let packed = bit_depth < 8;
    let bpp = if packed { 1 } else { channels * (bit_depth as usize / 8) };
    let stride = if packed { w.saturating_mul(bit_depth as usize).div_ceil(8) } else { w.saturating_mul(bpp) };
    // Saturating: a size past memory cannot match the data, which the length check below then reports.
    let need = stride.saturating_add(1).saturating_mul(h);
    let raw = inflate_zlib(&z, Some(need))?;
    if raw.len() < need {
        return Err("png: image data too short".into());
    }
    let mut cur = vec![0u8; stride];
    let mut prev = vec![0u8; stride];
    let mut samples = Vec::with_capacity(w * h * channels);
    for y in 0..h {
        let r = y * (stride + 1);
        let filter = raw[r];
        for i in 0..stride {
            let x = raw[r + 1 + i] as i32;
            let a = if i >= bpp { cur[i - bpp] as i32 } else { 0 };
            let b = prev[i] as i32;
            let c = if i >= bpp { prev[i - bpp] as i32 } else { 0 };
            let v = match filter {
                0 => x,
                1 => x + a,
                2 => x + b,
                3 => x + ((a + b) >> 1),
                4 => x + paeth(a, b, c),
                _ => return Err(format!("png: bad filter type {filter} on row {y}")),
            };
            cur[i] = (v & 255) as u8;
        }
        if bit_depth == 8 {
            samples.extend(cur.iter().map(|&v| v as u16));
        } else if bit_depth == 16 {
            samples.extend(cur.chunks_exact(2).map(|p| (p[0] as u16) << 8 | p[1] as u16));
        } else {
            // Packed indices or grey levels, most significant bits first; the row's spare low bits are padding.
            let bits = bit_depth as usize;
            let mask = (1u16 << bits) - 1;
            for x in 0..w {
                let bit = x * bits;
                samples.push((cur[bit >> 3] as u16 >> (8 - bits - (bit & 7))) & mask);
            }
        }
        prev.copy_from_slice(&cur);
    }
    let (mut palette_alpha, mut transparent_key) = (None, None);
    if let Some(t) = &trns {
        let be = |k: usize| (t[k] as u16) << 8 | t[k + 1] as u16;
        if indexed {
            palette_alpha = Some(t[..t.len().min(plte.as_ref().unwrap().len() / 3)].to_vec());
        } else if color_type == 0 && t.len() >= 2 {
            transparent_key = Some(vec![be(0)]);
        } else if color_type == 2 && t.len() >= 6 {
            transparent_key = Some(vec![be(0), be(2), be(4)]);
        }
    }
    Ok(PngSamples {
        width,
        height,
        bit_depth: bit_depth as u8,
        color_type: color_type as u8,
        channels,
        samples,
        palette: if indexed { plte } else { None },
        palette_alpha,
        transparent_key,
    })
}
