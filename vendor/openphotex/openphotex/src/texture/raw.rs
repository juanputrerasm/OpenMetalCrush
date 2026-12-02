//! Ports `src/texture/raw.ts`: indexed `.RAW` textures, and 4x4 Evolution's `.OPA` opacity planes.
//!
//! A `.RAW` texture is unheadered: one palette index per texel, row by row, square, with the side implied by
//! the byte count. It is drawn through an `.ACT` palette (see `act.rs`); which `.ACT` is the caller's decision
//! (see `docs/RAW_ACT.md`), so decoding takes the palette as given.

use super::act::ACT_PALETTE_SIZE;
use serde::Serialize;
use std::fmt;

/// Which games' size rules apply: `RawTextureFamily`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RawTextureFamily {
    /// Monster Truck Madness 1 and 2, CART Precision Racing, Terminal Velocity, Fury3, Hellbender. Square
    /// power-of-two sides from 32 to 1024.
    #[default]
    Classic,
    /// 4x4 Evolution 1 and 2. Square power-of-two sides from 8 to 2048.
    Evo,
}

impl RawTextureFamily {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Classic => "classic",
            Self::Evo => "evo",
        }
    }

    /// `SIDE_LIMITS`. Classic: square power-of-two 8-bit tiles, 32..1024, the MTM2 fork's POD1_RAW_MIN_SIDE and
    /// POD1_RAW_MAX_SIDE. Stock art really does use other sizes than 64 and 256: ART\CYLWH.RAW in game.pod is
    /// 1024 bytes, i.e. 32x32.
    fn side_limits(self) -> (usize, usize) {
        match self {
            Self::Classic => (32, 1024),
            Self::Evo => (8, 2048),
        }
    }
}

/// The `RangeError` the TypeScript throws for a bad size or a short palette. `code()` is `"RangeError"`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextureRangeError {
    pub message: String,
}

impl TextureRangeError {
    pub fn new(message: impl Into<String>) -> Self {
        Self { message: message.into() }
    }
    /// The TS error name, `"RangeError"`.
    pub fn code(&self) -> &'static str {
        "RangeError"
    }
}

impl fmt::Display for TextureRangeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for TextureRangeError {}

/// A decoded texture: `width * height` RGBA texels, row by row. `RgbaImage`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RgbaImage {
    pub width: usize,
    pub height: usize,
    /// A `Uint8ClampedArray` in the TypeScript.
    pub rgba: Vec<u8>,
    /// Whether any texel may be less than fully opaque.
    pub has_alpha: bool,
}

/// `DecodeRawTextureOptions`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DecodeRawTextureOptions {
    /// Size rules to apply. Defaults to `classic`.
    pub family: RawTextureFamily,
    /// Classic colour-key transparency: make every texel whose palette colour is (near) pure black fully
    /// transparent, and keep it black. For glass, trees, fences and grilles only; see `decode_indexed_image`.
    pub cutout: bool,
}

/// Side length of a square 8-bit `.RAW` texture with this many bytes, or 0 if the byte count is not one the
/// family's games accept. `rawTextureSide`.
pub fn raw_texture_side(byte_length: usize, family: RawTextureFamily) -> usize {
    let (min, max) = family.side_limits();
    let mut side = min;
    while side <= max {
        if byte_length == side * side {
            return side;
        }
        side <<= 1;
    }
    0
}

/// Decode an indexed `.RAW` through an 8-bit RGB palette (as `decode_act_palette` returns). `decodeRawTexture`.
///
/// Fails (`RangeError`) when the byte count is not a texture size for the family, or the palette is shorter than
/// 768 bytes.
pub fn decode_raw_texture(raw: &[u8], palette: &[u8], options: DecodeRawTextureOptions) -> Result<RgbaImage, TextureRangeError> {
    let family = options.family;
    let side = raw_texture_side(raw.len(), family);
    if side == 0 {
        return Err(TextureRangeError::new(format!("{} bytes is not a {} .RAW texture size.", raw.len(), family.as_str())));
    }
    decode_indexed_image(raw, palette, side, side, options.cutout)
}

/// Map palette indices to RGBA at any size, for 8-bit images that are not textures (screens, heightfields viewed
/// as images, or a size a user picks). Texels beyond the end of `indices` are left fully transparent black;
/// indices beyond `width * height` are ignored. `decodeIndexedImage`.
///
/// Fails (`RangeError`) for a zero size or a palette shorter than 768 bytes. (The TypeScript also refuses a
/// non-integer size, which `usize` cannot express.)
///
/// Cutout transparency: MTM2 has no alpha channel anywhere. The engine cuts a texel strictly by face type, and
/// the key is the texel resolving to black in the palette, not a particular index (Traxx_OnGoing_Updates
/// OpenGLTerrainRenderer.cpp:9048). "Black" is black as the game's 16-bit textures hold it, five bits a channel:
/// a palette entry below 8 in all three counts (AZTEC.POD's fences key on index 205 = (7, 7, 7)). `cutout` is
/// opt-in per texture (faces of type 0x11 / 0x33: glass, trees, fences, grilles), and a cut texel keeps black
/// RGB, since linear filtering bleeds the colour of transparent texels into their opaque neighbours and black is
/// what the legacy colour-key look bleeds.
pub fn decode_indexed_image(
    indices: &[u8],
    palette: &[u8],
    width: usize,
    height: usize,
    cutout: bool,
) -> Result<RgbaImage, TextureRangeError> {
    if width < 1 || height < 1 {
        return Err(TextureRangeError::new(format!("Invalid image size {width}x{height}.")));
    }
    if palette.len() < ACT_PALETTE_SIZE {
        return Err(TextureRangeError::new(format!("A palette needs {ACT_PALETTE_SIZE} bytes, not {}.", palette.len())));
    }
    let count = width * height;
    let texels = indices.len().min(count);
    let mut rgba = vec![0u8; count * 4];
    for (i, &index) in indices[..texels].iter().enumerate() {
        let ci = index as usize * 3;
        let o = i * 4;
        let (r, g, b) = (palette[ci], palette[ci + 1], palette[ci + 2]);
        let cut = cutout && (r | g | b) < 8;
        rgba[o] = if cut { 0 } else { r };
        rgba[o + 1] = if cut { 0 } else { g };
        rgba[o + 2] = if cut { 0 } else { b };
        rgba[o + 3] = if cut { 0 } else { 255 };
    }
    Ok(RgbaImage { width, height, rgba, has_alpha: cutout || texels < count })
}

/// Put an `.OPA` opacity plane into an image's alpha channel, in place, and set `has_alpha`; the image is left
/// untouched when the plane is missing or the wrong size. Returns whether it was applied. `applyOpacityPlane`.
///
/// 4x4 Evolution's `.OPA` is an unheadered byte per pixel, paired with its texture by stem, holding a real
/// gradient rather than a mask (AS3PINE1.OPA uses all 256 levels). A plane whose length does not match the
/// image's texel count means the pairing was wrong, so it is ignored rather than stretched.
pub fn apply_opacity_plane(image: &mut RgbaImage, opacity: Option<&[u8]>) -> bool {
    let texels = image.width * image.height;
    let Some(opacity) = opacity.filter(|o| o.len() == texels) else { return false };
    for (i, &a) in opacity.iter().enumerate() {
        // A store past the end of a typed array is dropped.
        if let Some(slot) = image.rgba.get_mut(i * 4 + 3) {
            *slot = a;
        }
    }
    image.has_alpha = true;
    true
}
