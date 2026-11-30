//! True-colour textures for Community Patch 3 HD art (PNG, TGA). Ports OpenMTM2 `src/worker/image-decoder.js`
//! (`detectImageFormat`, `hdDimensionRefusal`, `decodeTrueColorTexture`, `decodeTga`) and `shrinkImage` of
//! `src/worker/art-texture.js`. Pure.
//!
//! Departure: OpenMTM2 decodes a PNG with the browser (`createImageBitmap` and a canvas); here OpenPhotex's PNG reader
//! gives the samples and they are expanded to 8-bit RGBA as a canvas's `getImageData` returns them (16-bit samples
//! by their high byte, palettes and transparency keys applied). OpenPhotex reads no interlaced PNG, which is then
//! passed over as an unusable file is (the legacy art stands in).

use openphotex::texture::png::{decode_png_samples, is_png};

/// An RGBA8 image, rows top first.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Image {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

/// The smallest and largest HD side (`HDTEX_MIN_DIM`, `HDTEX_MAX_DIM`: 2048 since Community Patch 4 2.0.52.4).
pub const HDTEX_MIN_DIM: usize = 32;
pub const HDTEX_MAX_DIM: usize = 2048;
/// The largest side of a track's detail art (`DETAIL_MAX_DIM`).
pub const DETAIL_MAX_DIM: usize = 2048;

/// The format a file is by its signature (`detectImageFormat`). TGA has none, so it is never claimed.
pub fn detect_image_format(bytes: &[u8]) -> Option<&'static str> {
    const SIGNATURES: [(&str, &[u8]); 6] = [
        ("PNG", &[0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
        ("JPEG", &[0xff, 0xd8, 0xff]),
        ("GIF", &[0x47, 0x49, 0x46, 0x38]),
        ("BMP", &[0x42, 0x4d]),
        ("DDS", &[0x44, 0x44, 0x53, 0x20]),
        ("PSD", &[0x38, 0x42, 0x50, 0x53]),
    ];
    for (name, sig) in SIGNATURES {
        if bytes.starts_with(sig) {
            return Some(name);
        }
    }
    if bytes.len() >= 12 && &bytes[8..12] == b"WEBP" {
        return Some("WEBP");
    }
    None
}

/// Why the engine could not use an HD texture of this size, or `None` when it can (`hdDimensionRefusal`).
pub fn hd_dimension_refusal(name: &str, width: usize, height: usize, max: usize) -> Option<String> {
    if width != height {
        return Some(format!("{name}: {width}x{height} is not square"));
    }
    if !(HDTEX_MIN_DIM..=max).contains(&width) {
        return Some(format!("{name}: {width}x{height} is outside {HDTEX_MIN_DIM}..{max}"));
    }
    if !width.is_power_of_two() {
        return Some(format!("{name}: {width}x{height} is not a power of two"));
    }
    None
}

/// Decode an HD texture found under `extension` ("PNG" or "TGA") to RGBA (`decodeTrueColorTexture`).
pub fn decode_true_color_texture(bytes: &[u8], name: &str, extension: &str) -> Result<Image, String> {
    let declared = extension.trim_start_matches('.').to_uppercase();
    let actual = detect_image_format(bytes);
    if declared == "TGA" {
        if let Some(actual) = actual {
            return Err(format!("{name}: named .TGA but the content is {actual}"));
        }
        return decode_tga(bytes, name);
    }
    match actual {
        None => Err(format!("{name}: unrecognised image content")),
        Some("PNG") => decode_png_rgba(bytes).map_err(|e| format!("{name}: {e}")),
        Some(other) => Err(format!("{name}: named .{declared} but the content is {other}")),
    }
}

/// A PNG as 8-bit RGBA (what a canvas's `getImageData` gives the JS).
pub fn decode_png_rgba(bytes: &[u8]) -> Result<Image, String> {
    if !is_png(bytes) {
        return Err("not a PNG".into());
    }
    let png = decode_png_samples(bytes)?;
    let (w, h) = (png.width as usize, png.height as usize);
    let depth = png.bit_depth;
    // A sample to 8 bits: 16-bit by its high byte, low depths scaled up to the full range.
    let to8 = |v: u16| -> u8 {
        match depth {
            16 => (v >> 8) as u8,
            8 => v as u8,
            d => ((v as u32 * 255) / ((1u32 << d) - 1)) as u8,
        }
    };
    let ch = png.channels;
    let s = &png.samples;
    let mut rgba = vec![0u8; w * h * 4];
    for i in 0..w * h {
        let px = &s[i * ch..i * ch + ch];
        let o = i * 4;
        let (r, g, b, a) = match png.color_type {
            0 => {
                let v = to8(px[0]);
                let a = if png.transparent_key.as_ref().is_some_and(|k| k.first() == Some(&px[0])) { 0 } else { 255 };
                (v, v, v, a)
            }
            2 => {
                let key = png.transparent_key.as_ref().is_some_and(|k| k.len() >= 3 && k[..3] == px[..3]);
                (to8(px[0]), to8(px[1]), to8(px[2]), if key { 0 } else { 255 })
            }
            3 => {
                let idx = px[0] as usize;
                let pal = png.palette.as_deref().unwrap_or(&[]);
                let c = |k: usize| pal.get(idx * 3 + k).copied().unwrap_or(0);
                let a = png.palette_alpha.as_ref().and_then(|t| t.get(idx).copied()).unwrap_or(255);
                (c(0), c(1), c(2), a)
            }
            4 => {
                let v = to8(px[0]);
                (v, v, v, to8(px[1]))
            }
            6 => (to8(px[0]), to8(px[1]), to8(px[2]), to8(px[3])),
            t => return Err(format!("PNG colour type {t}")),
        };
        rgba[o] = r;
        rgba[o + 1] = g;
        rgba[o + 2] = b;
        rgba[o + 3] = a;
    }
    Ok(Image { width: w, height: h, rgba })
}

/// Uncompressed (type 2) and RLE (type 10) true-colour TGA, 24 or 32 bit (`decodeTga`).
pub fn decode_tga(bytes: &[u8], name: &str) -> Result<Image, String> {
    if bytes.len() < 18 {
        return Err(format!("{name}: TGA header is truncated"));
    }
    let id_length = bytes[0] as usize;
    let (color_map_type, image_type) = (bytes[1], bytes[2]);
    let width = u16::from_le_bytes([bytes[12], bytes[13]]) as usize;
    let height = u16::from_le_bytes([bytes[14], bytes[15]]) as usize;
    let (bpp, descriptor) = (bytes[16], bytes[17]);
    if color_map_type != 0 || (image_type != 2 && image_type != 10) {
        return Err(format!("{name}: expected uncompressed or RLE true-colour TGA"));
    }
    if width == 0 || height == 0 || (bpp != 24 && bpp != 32) {
        return Err(format!("{name}: expected 24- or 32-bit TGA pixels"));
    }
    let per = bpp as usize / 8;
    let mut offset = 18 + id_length;
    let count = width * height;
    let mut decoded = vec![0u8; count * 4];
    let mut pixel = 0usize;
    let read = |offset: &mut usize| -> Result<[u8; 4], String> {
        if *offset + per > bytes.len() {
            return Err(format!("{name}: TGA pixel data is truncated"));
        }
        let p = &bytes[*offset..*offset + per];
        *offset += per;
        Ok([p[2], p[1], p[0], if per == 4 { p[3] } else { 255 }])
    };
    let mut write = |px: [u8; 4], pixel: &mut usize| -> Result<(), String> {
        if *pixel >= count {
            return Err(format!("{name}: TGA has more pixels than its header says"));
        }
        decoded[*pixel * 4..*pixel * 4 + 4].copy_from_slice(&px);
        *pixel += 1;
        Ok(())
    };
    if image_type == 2 {
        while pixel < count {
            let px = read(&mut offset)?;
            write(px, &mut pixel)?;
        }
    } else {
        while pixel < count {
            let Some(&packet) = bytes.get(offset) else { return Err(format!("{name}: TGA RLE packet is truncated")) };
            offset += 1;
            let n = (packet & 0x7f) as usize + 1;
            if packet & 0x80 != 0 {
                let px = read(&mut offset)?;
                for _ in 0..n {
                    write(px, &mut pixel)?;
                }
            } else {
                for _ in 0..n {
                    let px = read(&mut offset)?;
                    write(px, &mut pixel)?;
                }
            }
        }
    }
    let top = descriptor & 0x20 != 0;
    let right = descriptor & 0x10 != 0;
    if top && !right {
        return Ok(Image { width, height, rgba: decoded });
    }
    let mut out = vec![0u8; decoded.len()];
    for y in 0..height {
        for x in 0..width {
            let tx = if right { width - 1 - x } else { x };
            let ty = if top { y } else { height - 1 - y };
            let s = (y * width + x) * 4;
            out[(ty * width + tx) * 4..(ty * width + tx) * 4 + 4].copy_from_slice(&decoded[s..s + 4]);
        }
    }
    Ok(Image { width, height, rgba: out })
}

/// An image box-filtered down by halves until its side is at most `max_side` (`shrinkImage`).
pub fn shrink_image(image: Image, max_side: usize) -> Image {
    let Image { mut width, mut height, mut rgba } = image;
    while width > max_side || height > max_side {
        let (w, h) = ((width >> 1).max(1), (height >> 1).max(1));
        let mut out = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                for c in 0..4 {
                    let mut sum = 0u32;
                    for dy in 0..2 {
                        for dx in 0..2 {
                            let sx = (x * 2 + dx).min(width - 1);
                            let sy = (y * 2 + dy).min(height - 1);
                            sum += rgba[(sy * width + sx) * 4 + c] as u32;
                        }
                    }
                    out[(y * w + x) * 4 + c] = ((sum + 2) >> 2) as u8;
                }
            }
        }
        width = w;
        height = h;
        rgba = out;
    }
    Image { width, height, rgba }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bottom_origin_tga_is_turned_top_first() {
        // 2 x 1... 1 x 2, 24-bit, bottom origin: the first stored pixel is the bottom row.
        let mut tga = vec![0u8; 18];
        tga[2] = 2;
        tga[12] = 1;
        tga[14] = 2;
        tga[16] = 24;
        tga.extend([1, 2, 3, 4, 5, 6]);
        let img = decode_tga(&tga, "t.tga").unwrap();
        assert_eq!(img.rgba, [6, 5, 4, 255, 3, 2, 1, 255]);
    }

    #[test]
    fn refusals_name_what_is_odd() {
        assert!(hd_dimension_refusal("a", 64, 32, HDTEX_MAX_DIM).unwrap().contains("not square"));
        assert!(hd_dimension_refusal("a", 16, 16, HDTEX_MAX_DIM).unwrap().contains("outside"));
        assert!(hd_dimension_refusal("a", 96, 96, HDTEX_MAX_DIM).unwrap().contains("power of two"));
        assert_eq!(hd_dimension_refusal("a", 256, 256, HDTEX_MAX_DIM), None);
        let img = shrink_image(Image { width: 2, height: 2, rgba: vec![0, 0, 0, 0, 4, 4, 4, 4, 0, 0, 0, 0, 4, 4, 4, 4] }, 1);
        assert_eq!(img.rgba, [2, 2, 2, 2]);
    }
}
