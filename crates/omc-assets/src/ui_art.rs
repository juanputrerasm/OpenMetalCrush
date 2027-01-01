//! The menus' art from the install: the `UI\*.BMP` backdrops and pictures (OpenMTM2 `src/worker/asset-worker.js`
//! `uiImage`, `uiText`, `tournaments`), a track's picture (`src/worker/track-picture.js`), the race loading screen
//! (`src/worker/screen-art.js`) and the game's bitmap fonts (`src/worker/bitmap-font.js`).
//!
//! Departure: OpenMTM2 hands a BMP's bytes to the browser, which decodes it; here `decode_bmp` reads the Windows
//! bitmaps the game's UI archive holds (1, 4, 8, 24 and 32 bits a pixel, uncompressed or RLE8/RLE4, rows bottom up or
//! top down) into RGBA.

use crate::image::{decode_tga, detect_image_format, decode_png_rgba, Image};
use crate::pod_set::PodSet;
use openphotex::texture::act::decode_act_palette;
use openphotex::texture::raw::decode_indexed_image;

fn u16le(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..at + 2).map(|s| u16::from_le_bytes([s[0], s[1]]) as u32)
}
fn u32le(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..at + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

/// A Windows bitmap as RGBA, or `None` when it is not one this reads.
pub fn decode_bmp(b: &[u8]) -> Option<Image> {
    if b.get(0..2)? != b"BM" {
        return None;
    }
    let data_at = u32le(b, 10)? as usize;
    let header = u32le(b, 14)? as usize;
    let (width, height, bits, compression, colours) = if header == 12 {
        (u16le(b, 18)? as i32, u16le(b, 20)? as i16 as i32, u16le(b, 24)?, 0, 0)
    } else {
        (u32le(b, 18)? as i32, u32le(b, 22)? as i32, u16le(b, 28)?, u32le(b, 30)?, u32le(b, 46)?)
    };
    let top_down = height < 0;
    let (w, h) = (width.unsigned_abs() as usize, height.unsigned_abs() as usize);
    if w == 0 || h == 0 || w > 8192 || h > 8192 {
        return None;
    }
    // The palette after the header: BGR(A) quads, or BGR triples in the old 12-byte header.
    let entry = if header == 12 { 3 } else { 4 };
    let count = if bits <= 8 { if colours == 0 { 1usize << bits } else { colours as usize } } else { 0 };
    let pal_at = 14 + header;
    let palette: Vec<[u8; 3]> = (0..count).map(|i| b.get(pal_at + i * entry..pal_at + i * entry + 3).map(|p| [p[2], p[1], p[0]]).unwrap_or([0, 0, 0])).collect();
    let mut rgba = vec![0u8; w * h * 4];
    let mut put = |x: usize, y: usize, c: [u8; 3], a: u8| {
        let row = if top_down { y } else { h - 1 - y };
        if x < w && row < h {
            let o = (row * w + x) * 4;
            rgba[o..o + 4].copy_from_slice(&[c[0], c[1], c[2], a]);
        }
    };
    let pal = |i: usize| palette.get(i).copied().unwrap_or([0, 0, 0]);
    match (compression, bits) {
        (0, 1 | 4 | 8 | 24 | 32) | (3, 32) => {
            let stride = (w * bits as usize).div_ceil(32) * 4;
            for y in 0..h {
                let row = b.get(data_at + y * stride..data_at + y * stride + stride)?;
                for x in 0..w {
                    match bits {
                        1 => put(x, y, pal(((row[x / 8] >> (7 - x % 8)) & 1) as usize), 255),
                        4 => put(x, y, pal(((row[x / 2] >> if x % 2 == 0 { 4 } else { 0 }) & 15) as usize), 255),
                        8 => put(x, y, pal(row[x] as usize), 255),
                        24 => put(x, y, [row[x * 3 + 2], row[x * 3 + 1], row[x * 3]], 255),
                        _ => put(x, y, [row[x * 4 + 2], row[x * 4 + 1], row[x * 4]], 255),
                    }
                }
            }
        }
        (1, 8) | (2, 4) => {
            // RLE8 and RLE4: runs and escapes, as the format has them.
            let (mut x, mut y, mut i) = (0usize, 0usize, data_at);
            let nibble = bits == 4;
            while i + 1 < b.len() && y < h {
                let (n, v) = (b[i] as usize, b[i + 1]);
                i += 2;
                if n > 0 {
                    for k in 0..n {
                        let idx = if nibble { if k % 2 == 0 { v >> 4 } else { v & 15 } } else { v };
                        put(x, y, pal(idx as usize), 255);
                        x += 1;
                    }
                    continue;
                }
                match v {
                    0 => {
                        x = 0;
                        y += 1;
                    }
                    1 => break,
                    2 => {
                        x += *b.get(i)? as usize;
                        y += *b.get(i + 1)? as usize;
                        i += 2;
                    }
                    m => {
                        let m = m as usize;
                        for k in 0..m {
                            let idx = if nibble { let byte = *b.get(i + k / 2)?; if k % 2 == 0 { byte >> 4 } else { byte & 15 } } else { *b.get(i + k)? };
                            put(x, y, pal(idx as usize), 255);
                            x += 1;
                        }
                        let used = if nibble { m.div_ceil(2) } else { m };
                        i += used + (used & 1);
                    }
                }
            }
        }
        _ => return None,
    }
    Some(Image { width: w, height: h, rgba })
}

fn plain_name(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// `uiImage`: `UI\<name>.BMP` as RGBA, or `None` when the install lacks it.
pub fn ui_image(vfs: &PodSet, name: &str) -> Option<Image> {
    if name.eq_ignore_ascii_case("HLFOVAL") {
        return crate::image::decode_png_rgba(include_bytes!("../assets/hall_oval.png")).ok();
    }
    if !plain_name(name) {
        return None;
    }
    let bytes = vfs.read(&format!("UI\\{}.BMP", name.to_uppercase())).ok()??;
    let mut image = decode_bmp(&bytes)?;
    if name.ends_with("BTN") {
        for pixel in image.rgba.chunks_exact_mut(4) {
            if pixel[..3] == [255, 0, 255] {
                pixel[3] = 0;
            }
        }
    }
    Some(image)
}

/// `uiText`: `UI\<name>.TXT` as Latin-1 text with its line ends kept.
pub fn ui_text(vfs: &PodSet, name: &str) -> Option<String> {
    if !plain_name(name) {
        return None;
    }
    let bytes = vfs.read(&format!("UI\\{}.TXT", name.to_uppercase())).ok()??;
    Some(bytes.iter().map(|&c| c as char).collect())
}

/// A text the archives hold at `path` (a track's description, a tournament's), Latin-1.
pub fn text_file(vfs: &PodSet, path: &str) -> Option<String> {
    let bytes = vfs.read(path).ok()??;
    Some(bytes.iter().map(|&c| c as char).collect())
}

/// `readTrackPicture`: the PNG, then the TGA, then the BMP of `UI\<stem>`, each only when it is what its name says.
pub fn track_picture(vfs: &PodSet, stem: &str) -> Option<Image> {
    if !plain_name(stem) {
        return None;
    }
    let base = format!("UI\\{}", stem.to_uppercase());
    for ext in ["PNG", "TGA", "BMP"] {
        let Some(bytes) = vfs.read(&format!("{base}.{ext}")).ok().flatten().filter(|b| !b.is_empty()) else { continue };
        let format = detect_image_format(&bytes);
        let image = match (ext, format) {
            ("PNG", Some("PNG")) => decode_png_rgba(&bytes).ok(),
            ("BMP", Some("BMP")) => decode_bmp(&bytes),
            ("TGA", None) => decode_tga(&bytes, &format!("{base}.TGA")).ok(),
            _ => None,
        };
        if image.is_some() {
            return image;
        }
    }
    None
}

/// A 4x4 Evolution track's picture (OMC only, user 2026-12-14): `ART\<stem>.TIF` among the archives of its game
/// (`EVO1` or `EVO2`), the shot the game's own track list shows (ASPEN.POD's `ART\ASPEN.TIF`, 256 x 256). The
/// missions have none.
pub fn evo_track_picture(vfs: &PodSet, game: &str, stem: &str) -> Option<Image> {
    if !plain_name(stem) {
        return None;
    }
    let path = format!("ART\\{}.TIF", stem.to_uppercase());
    // Both games ship an ASPEN: only the track's own game's archive answers (`scoped` puts it first, others after).
    let view = vfs.scoped(game);
    let hit = view.find(&path).filter(|h| h.mount.family.as_deref() == Some(game))?;
    let bytes = hit.mount.source.read(hit.entry).ok().filter(|b| !b.is_empty())?;
    let tif = openphotex::texture::tiff::decode_tiff(&bytes, &path).ok()?;
    Some(Image { width: tif.image.width, height: tif.image.height, rgba: tif.image.rgba })
}

/// `loadingScreen`: `ART\DATA<h>.RAW` (KOTH for Summit Rumbles) with its `.ACT`, for the heights 480, 400 and 200.
pub fn loading_screen(vfs: &PodSet, race_type: &str) -> Option<Image> {
    let base = if race_type == "summit" { "KOTH" } else { "DATA" };
    for (h, size) in [(480, (640, 480)), (400, (640, 400)), (200, (320, 200))] {
        let Some(raw) = vfs.read(&format!("ART\\{base}{h}.RAW")).ok().flatten() else { continue };
        let Some(act) = vfs.read(&format!("ART\\{base}{h}.ACT")).ok().flatten() else { continue };
        let Some(palette) = decode_act_palette(&act) else { continue };
        if raw.len() < size.0 * size.1 {
            continue;
        }
        if let Ok(img) = decode_indexed_image(&raw, &palette, size.0, size.1, false) {
            return Some(Image { width: img.width, height: img.height, rgba: img.rgba });
        }
    }
    None
}

/// A glyph's box on the sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Glyph {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

/// A bitmap font: its sheet as a mask (255 where a glyph pixel is set), the line height and the glyphs by code.
#[derive(Debug, Clone, PartialEq)]
pub struct BitmapFont {
    pub width: u32,
    pub height: u32,
    pub line_height: u32,
    pub glyphs: Vec<(u32, Glyph)>,
    pub mask: Vec<u8>,
}

/// The sheet sizes for the 480 line set, by stem (`FONT_SHEETS`).
pub const FONT_SHEETS: [(&str, [usize; 2]); 3] = [("FNTO_480", [248, 330]), ("FNT1_480", [248, 330]), ("FNT2_480", [384, 520])];

const BACKGROUND: u8 = 255;

/// `parseBitmapFont`: marker runs, line by line and left to right, give the glyphs `!` to `~`, a box for 0x7F, then
/// 0x80 to 0xFF; a last marker row ends the sheet.
pub fn parse_bitmap_font(raw: &[u8], width: usize, height: usize) -> Result<BitmapFont, String> {
    if raw.len() < width * height {
        return Err("The font sheet is smaller than its size says.".into());
    }
    let marker = *raw.iter().find(|&&b| b != BACKGROUND).ok_or("No character markers found in the font sheet.")?;
    let rows: Vec<usize> = (0..height).filter(|&y| raw[y * width..(y + 1) * width].contains(&marker)).collect();
    let order: Vec<u32> = (0x21..=0x7e).chain(0x7f..=0xff).collect();
    let (mut glyphs, mut next, mut line_height) = (Vec::new(), 0usize, 0usize);
    for pair in rows.windows(2) {
        let (top, h) = (pair[0], pair[1] - pair[0] - 1);
        line_height = line_height.max(h);
        let mut x = 0;
        while x < width {
            if raw[top * width + x] != marker {
                x += 1;
                continue;
            }
            let mut end = x;
            while end < width && raw[top * width + end] == marker {
                end += 1;
            }
            if next < order.len() {
                glyphs.push((order[next], Glyph { x: x as u32, y: top as u32 + 1, w: (end - x) as u32, h: h as u32 }));
                next += 1;
            }
            x = end;
        }
    }
    let mask = raw[..width * height].iter().map(|&b| if b != BACKGROUND && b != marker { 255 } else { 0 }).collect();
    Ok(BitmapFont { width: width as u32, height: height as u32, line_height: line_height as u32, glyphs, mask })
}

/// `font`: `ART\<stem>.RAW` read as a bitmap font of its known size.
pub fn bitmap_font(vfs: &PodSet, stem: &str) -> Option<BitmapFont> {
    let [w, h] = FONT_SHEETS.iter().find(|(s, _)| *s == stem)?.1;
    let raw = vfs.read(&format!("ART\\{stem}.RAW")).ok()??;
    parse_bitmap_font(&raw, w, h).ok()
}

/// The mounted tournaments (`TOURNEY\*.TRN`): `(path, trn, description)`, the description from the text file the TRN
/// names beside it.
pub fn tournaments(vfs: &PodSet) -> Vec<(String, openphotex::mtm::trn::MtmTrn, String)> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for hit in vfs.list(&[".TRN"]) {
        if !seen.insert(hit.path.to_uppercase()) {
            continue;
        }
        let Ok(bytes) = hit.mount.source.read(hit.entry) else { continue };
        let Some(trn) = openphotex::mtm::trn::parse_trn(&bytes) else { continue };
        let folder = hit.path.rfind(['\\', '/']).map(|i| &hit.path[..i + 1]).unwrap_or("");
        let description = if trn.description_file.is_empty() { None } else { text_file(vfs, &format!("{folder}{}", trn.description_file)) };
        out.push((hit.path.clone(), trn, description.unwrap_or_default()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bmp8(w: u32, h: u32, pixels: &[u8], palette: &[[u8; 3]]) -> Vec<u8> {
        let stride = (w as usize).div_ceil(4) * 4;
        let data_at = 14 + 40 + 256 * 4;
        let mut b = vec![0u8; data_at + stride * h as usize];
        b[0..2].copy_from_slice(b"BM");
        b[10..14].copy_from_slice(&(data_at as u32).to_le_bytes());
        b[14..18].copy_from_slice(&40u32.to_le_bytes());
        b[18..22].copy_from_slice(&w.to_le_bytes());
        b[22..26].copy_from_slice(&h.to_le_bytes());
        b[26..28].copy_from_slice(&1u16.to_le_bytes());
        b[28..30].copy_from_slice(&8u16.to_le_bytes());
        for (i, c) in palette.iter().enumerate() {
            b[54 + i * 4..54 + i * 4 + 3].copy_from_slice(&[c[2], c[1], c[0]]);
        }
        for y in 0..h as usize {
            // Bottom up.
            let src = &pixels[(h as usize - 1 - y) * w as usize..][..w as usize];
            b[data_at + y * stride..][..w as usize].copy_from_slice(src);
        }
        b
    }

    #[test]
    fn an_eight_bit_bitmap() {
        let b = bmp8(3, 2, &[0, 1, 2, 2, 1, 0], &[[255, 0, 0], [0, 255, 0], [0, 0, 255]]);
        let img = decode_bmp(&b).unwrap();
        assert_eq!((img.width, img.height), (3, 2));
        assert_eq!(&img.rgba[0..4], &[255, 0, 0, 255]);
        assert_eq!(&img.rgba[8..12], &[0, 0, 255, 255]);
        assert_eq!(&img.rgba[12..16], &[0, 0, 255, 255]);
        assert!(decode_bmp(b"PK").is_none());
    }

    #[test]
    fn a_font_sheet() {
        // Two marker runs on the first row, glyph pixels under them, the closing marker row.
        let (w, h) = (8, 5);
        let mut raw = vec![255u8; w * h];
        raw[..2].fill(254);
        raw[4..7].fill(254);
        raw[w] = 0;
        raw[w + 5] = 0;
        raw[4 * w] = 254;
        let f = parse_bitmap_font(&raw, w, h).unwrap();
        assert_eq!(f.line_height, 3);
        assert_eq!(f.glyphs[0], (0x21, Glyph { x: 0, y: 1, w: 2, h: 3 }));
        assert_eq!(f.glyphs[1], (0x22, Glyph { x: 4, y: 1, w: 3, h: 3 }));
        assert_eq!(f.mask[w], 255);
        assert_eq!(f.mask[0], 0);
    }

    #[test]
    fn the_stock_art() {
        let root = std::env::var_os("OPENMTM2_GAMES").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("games"));
        // Only with a game folder: without a POD.INI the install mounts the default list and finds nothing.
        if crate::install::find_case_insensitive(&root.join("mtm2"), "POD.INI").is_none() {
            return;
        }
        let Ok(i) = crate::install::mount_install(&root.join("mtm2")) else { return };
        // An install whose POD.INI names a UI.POD it no longer has keeps its fonts and loading screens.
        if let Some(start) = ui_image(&i.pods, "START") {
            assert_eq!((start.width, start.height), (640, 480));
        }
        for name in ["READYBTN", "NREDYBTN", "GOBTN"] {
            if let Some(sheet) = ui_image(&i.pods, name) {
                assert_eq!(sheet.width, 115);
                assert!(sheet.height >= 160);
                for frame in 0..4 {
                    let corner = 4 * frame * 40 * sheet.width;
                    assert_eq!(sheet.rgba[corner + 3], 0, "{name} frame {frame}");
                    assert_eq!(sheet.rgba[corner + 4 * (20 * sheet.width + 57) + 3], 255);
                }
            }
        }
        let font = bitmap_font(&i.pods, "FNT1_480").expect("FNT1_480");
        assert!(font.line_height > 6 && font.glyphs.len() > 90);
        assert!(loading_screen(&i.pods, "circuit").is_some());
    }
}

