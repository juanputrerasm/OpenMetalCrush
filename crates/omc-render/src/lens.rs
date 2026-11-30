//! The lens (OpenMTM2 `src/render/lens.js`, "Lens effects"): bright lights glow. The scene is drawn into a picture
//! that holds light brighter than white (half floats; MSAA's samples where that is the anti-aliasing), the bright parts
//! are blurred at five sizes and added back (three.js's `UnrealBloomPass`, lens.wgsl), and the whole goes to the screen
//! through the curve with its corners darkened. The numbers here are the passes' own; the passes run in `post`.

use omc_rules::lighting::LENS;

/// How strong the glow is, and how wide it spreads, 0 to 1 (`GLOW_STRENGTH`, `GLOW_RADIUS`).
pub const GLOW_STRENGTH: f32 = 0.42;
pub const GLOW_RADIUS: f32 = 0.55;
/// The blurs (`nMips`) and each one's kernel radius (`kernelSizeArray`).
pub const MIPS: usize = 5;
pub const KERNELS: [u32; MIPS] = [3, 5, 7, 9, 11];
/// The blurs' weights in the composite before the radius lerps them (`bloomFactors`).
const FACTORS: [f32; MIPS] = [1.0, 0.8, 0.6, 0.4, 0.2];

/// Where light begins to glow, how much further it glows in full, the corners' darkening and the brightest kept.
pub fn lens_numbers() -> [f32; 4] {
    [LENS.glow_from as f32, (LENS.glow_full - LENS.glow_from) as f32, LENS.corners as f32, LENS.brightest as f32]
}

/// The glow's picture sizes: the bright pass's (the first blur's) and each blur's, each half the one before
/// (`UnrealBloomPass.setSize`, rounded as `Math.round`). The glow is worked out by the screen's points, not its pixels
/// (lens.js `glowSize`): `dense` is the pixels a point (the display's, at most 2, times the picture size).
pub fn glow_sizes(width: u32, height: u32, dense: f32) -> [[u32; 2]; MIPS] {
    let d = dense.max(1.0);
    let round = |v: f32| (v.round() as u32).max(1);
    let (gw, gh) = (round(width as f32 / d), round(height as f32 / d));
    let mut out = [[1, 1]; MIPS];
    let (mut w, mut h) = (round(gw as f32 / 2.0), round(gh as f32 / 2.0));
    for o in &mut out {
        *o = [w, h];
        w = round(w as f32 / 2.0);
        h = round(h as f32 / 2.0);
    }
    out
}

/// A blur's Gaussian weights (`getSeperableBlurMaterial`).
pub fn gaussian(kernel: u32) -> Vec<f32> {
    let k = kernel as f32;
    (0..kernel).map(|i| 0.39894 * (-0.5 * (i * i) as f32 / (k * k)).exp() / k).collect()
}

/// The composite's factors, lerped toward their mirror by the radius (`lerpBloomFactor`).
pub fn bloom_factors(radius: f32) -> [f32; MIPS] {
    FACTORS.map(|f| f + (1.2 - f - f) * radius)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_glow_is_worked_out_by_points_at_five_halving_sizes() {
        assert_eq!(glow_sizes(1920, 1080, 1.0), [[960, 540], [480, 270], [240, 135], [120, 68], [60, 34]]);
        // A display of two pixels a point blurs no more texels than a plain one of its size.
        assert_eq!(glow_sizes(3840, 2160, 2.0), glow_sizes(1920, 1080, 1.0));
        assert_eq!(glow_sizes(1, 1, 1.0)[4], [1, 1]);
    }

    #[test]
    fn the_blurs_and_their_factors() {
        let g = gaussian(3);
        assert_eq!(g.len(), 3);
        assert!((g[0] - 0.39894 / 3.0).abs() < 1e-7 && g[1] < g[0] && g[2] < g[1]);
        let f = bloom_factors(GLOW_RADIUS);
        assert!((f[0] - (1.0 + (0.2 - 1.0) * 0.55)).abs() < 1e-6);
        assert_eq!(bloom_factors(0.0), FACTORS);
        assert_eq!(lens_numbers(), [1.2, 0.8, 0.16, 24.0]);
    }
}
