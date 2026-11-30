//! A texture as the engine finds it, by stem: `ART\<stem>.PNG`, then `.TGA` (Community Patch 3 HD art), then the
//! legacy `ART\<stem>.RAW` with its palette. Ports OpenMTM2 `src/worker/art-texture.js` (`loadArtTexture`, `artStem`)
//! and `loadTextureSource` of `src/worker/level-load.js`.
//!
//! Phase 5 hooks: normal and occlusion maps (`<stem>_N`, `<stem>_AO`), masks and detail art (`_MASK`, `_WMSK`,
//! `_DTL`, `_WDTL`, with CP4's `MaskArt\` folder) belong to the enhanced look and are not loaded here.

use crate::image::{decode_true_color_texture, hd_dimension_refusal, shrink_image, Image, HDTEX_MAX_DIM};
use crate::palette::{Palette, PaletteResolver};
use crate::pod_set::PodSet;
use crate::render_data::{ArtSource, Texture};
use openphotex::pod::pod_path_title;
use openphotex::texture::palette_rank::PaletteTextureKind;
use openphotex::texture::raw::{decode_raw_texture, raw_texture_side, DecodeRawTextureOptions, RawTextureFamily};

/// The largest side an HD texture keeps (Options, Graphics: Texture size; OpenMTM2's default).
pub const HD_TEXTURE_LIMIT: usize = 2048;

/// A name's stem: upper case, no folder, no extension (`artStem`).
pub fn art_stem(name: &str) -> String {
    let up = name.to_uppercase();
    let base = up.rsplit(['\\', '/']).next().unwrap_or("");
    match base.rfind('.') {
        Some(i) => base[..i].to_string(),
        None => base.to_string(),
    }
}

/// A title's stem: no extension, case kept (`stemOf` of level-load.js).
pub fn stem_of(name: &str) -> String {
    let title = pod_path_title(name);
    match title.rfind('.') {
        Some(i) => title[..i].to_string(),
        None => title,
    }
}

/// A legacy texture and the palette the resolver picked (`loadTextureSource`).
pub struct TextureSource {
    pub name: String,
    pub raw: Vec<u8>,
    pub palette: Option<Palette>,
}

/// `ART\<name>` as a `.RAW` (its stem's when the name has another extension), with its palette; `None` when missing.
pub fn load_texture_source(vfs: &PodSet, name: &str, palettes: &PaletteResolver, kind: PaletteTextureKind) -> Option<TextureSource> {
    let title = pod_path_title(name);
    let path = if title.ends_with(".RAW") { format!("ART\\{title}") } else { format!("ART\\{}.RAW", stem_of(&title)) };
    let hit = vfs.find(&path)?;
    let raw = hit.mount.source.read(hit.entry).ok()?;
    let palette = palettes.palette_for(&title, Some(hit.entry), kind);
    Some(TextureSource { name: title, raw, palette })
}

/// `ART\<stem>.PNG` or `.TGA` that the engine would take, shrunk to `limit` (`hdImage`).
pub fn hd_image(vfs: &PodSet, stem: &str, limit: usize) -> Option<(Image, ArtSource)> {
    for (ext, source) in [("PNG", ArtSource::Png), ("TGA", ArtSource::Tga)] {
        let Ok(Some(bytes)) = vfs.read(&format!("ART\\{stem}.{ext}")) else { continue };
        let name = format!("{stem}.{ext}");
        let Ok(image) = decode_true_color_texture(&bytes, &name, ext) else { continue };
        if hd_dimension_refusal(&name, image.width, image.height, HDTEX_MAX_DIM).is_some() {
            continue;
        }
        let image = if image.width > limit || image.height > limit { shrink_image(image, limit) } else { image };
        return Some((image, source));
    }
    None
}

/// A PNG or TGA by stem at whatever size it has (a mask is a picture of the level, not a texture), as Community Patch 4
/// finds a mask or detail map: `MASKART\` first for `_MASK`, `_WMSK`, `_WDTL` and `_DTL` stems, else `ART\`
/// (art-texture.js `loadPlainImage`, `readArt`); `None` when missing or not readable.
pub fn load_plain_image(vfs: &PodSet, stem: &str) -> Option<Image> {
    let masked = ["_MASK", "_WMSK", "_WDTL", "_DTL"].iter().any(|s| stem.to_uppercase().ends_with(s));
    for ext in ["PNG", "TGA"] {
        let bytes = masked
            .then(|| vfs.read(&format!("MASKART\\{stem}.{ext}")).ok().flatten())
            .flatten()
            .or_else(|| vfs.read(&format!("ART\\{stem}.{ext}")).ok().flatten());
        let Some(bytes) = bytes else { continue };
        if let Ok(image) = decode_true_color_texture(&bytes, &format!("{stem}.{ext}"), ext) {
            return Some(image);
        }
    }
    None
}

/// How a texture is to be loaded.
#[derive(Clone, Copy, Debug, Default)]
pub struct ArtOptions {
    /// Key the legacy art's black out.
    pub cutout: bool,
    pub kind: PaletteTextureKind,
    /// The HD file or nothing (a terrain tile's HD replacement).
    pub hd_only: bool,
    /// The legacy `.RAW` alone, an HD file of the same stem passed over (an original backdrop).
    pub legacy_only: bool,
}

/// A texture by name, HD art first (`loadArtTexture`), or `None`.
pub fn load_art_texture(vfs: &PodSet, name: &str, palettes: Option<&PaletteResolver>, opts: ArtOptions) -> Option<Texture> {
    let stem = art_stem(name);
    if stem.is_empty() {
        return None;
    }
    if !opts.legacy_only {
        if let Some((image, source)) = hd_image(vfs, &stem, HD_TEXTURE_LIMIT) {
            return Some(texture(name, image, source, true));
        }
    }
    if opts.hd_only {
        return None;
    }
    let palettes = palettes?;
    let source = load_texture_source(vfs, &format!("{stem}.RAW"), palettes, opts.kind)?;
    let palette = source.palette?;
    if raw_texture_side(source.raw.len(), RawTextureFamily::Classic) == 0 {
        return None;
    }
    let image = decode_raw_texture(&source.raw, &palette, DecodeRawTextureOptions { family: RawTextureFamily::Classic, cutout: opts.cutout }).ok()?;
    Some(Texture {
        name: name.to_uppercase(),
        width: image.width as u32,
        height: image.height as u32,
        rgba: image.rgba,
        source: ArtSource::Raw,
        has_alpha: image.has_alpha,
    })
}

/// An image as a named texture.
pub fn texture(name: &str, image: Image, source: ArtSource, has_alpha: bool) -> Texture {
    Texture { name: name.to_uppercase(), width: image.width as u32, height: image.height as u32, rgba: image.rgba, source, has_alpha }
}
