//! What a headset gives up to keep its frame rate, ported from OpenMTM2 `src/game/vr/budget.js`
//! (docs/VR.md, "What it costs"). Pure.

/// The most a texture is read along a slant in a headset.
pub const HEADSET_ANISOTROPY: u16 = 4;

/// How many times a texture whose own anisotropy is `own` is read along a slant, in a headset or not.
pub fn anisotropy_for(own: u16, presenting: bool) -> u16 {
    if presenting { own.min(HEADSET_ANISOTROPY) } else { own }
}

/// How far from where the fog was worked out ahead a headset's eye may be and read it, feet.
pub const HEADSET_FOG_REACH_FT: f64 = 0.25;

/// A sun shadow cascade's map side in a race begun in a headset, texels (2048 on flat screen).
pub const HEADSET_SHADOW_MAP: u32 = 1024;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budget_constants() {
        assert_eq!(anisotropy_for(8, true), 4);
        assert_eq!(anisotropy_for(2, true), 2);
        assert_eq!(anisotropy_for(8, false), 8);
        assert_eq!(HEADSET_SHADOW_MAP, 1024);
    }
}
