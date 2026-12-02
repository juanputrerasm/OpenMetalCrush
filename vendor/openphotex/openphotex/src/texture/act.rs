//! `.ACT` palettes. Ports `src/texture/act.ts`; see that file and `docs/RAW_ACT.md` for the 6-bit rule.

use crate::js;

/// Bytes in an `.ACT` palette: 256 RGB triples. `ACT_PALETTE_SIZE`.
pub const ACT_PALETTE_SIZE: usize = 256 * 3;

/// An `.ACT` as 8-bit RGB, `[r0, g0, b0, r1, ...]`; `None` under 768 bytes. `decodeActPalette`.
///
/// A palette is 6-bit when its largest channel byte is exactly 63, and is then scaled by `(v*255 + 31)/63`.
pub fn decode_act_palette(act: &[u8]) -> Option<Vec<u8>> {
    let raw = act.get(..ACT_PALETTE_SIZE)?;
    if act_palette_depth(raw) == Some(8) {
        return Some(raw.to_vec());
    }
    Some(raw.iter().map(|&v| js::round((v as f64 * 255.0 + 31.0) / 63.0) as u8).collect())
}

/// The channel depth `decode_act_palette` reads: 6 when the largest byte is exactly 63, else 8. `actPaletteDepth`.
pub fn act_palette_depth(act: &[u8]) -> Option<u8> {
    let raw = act.get(..ACT_PALETTE_SIZE)?;
    Some(if raw.iter().copied().max() == Some(63) { 6 } else { 8 })
}
