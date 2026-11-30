//! Community Patch 4's texture mipmaps (OpenMTM2 `src/shared/cp4-mips.js`; docs/CP4_EXE_ANALYSIS.md 15.13). Pure.
//!
//! Beta 0.53 hotfix 4's `trid3d11.dll` builds every texture's levels itself: each level halves the last, a texel's
//! colour the mean of those of its four that are not black, its alpha the bitwise OR of their four alphas, down to
//! 1 x 1. So a texel with anything solid under it stays solid: a grass blade or a leaf a few texels thin keeps its
//! cover at every distance, where averaged alphas thin it away under the cut-out's 0.5.

/// The levels after the first of a picture with see-through texels (`cp4MipChain` without its level 0, which is the
/// picture itself), each `side * side * 4` bytes; None for a picture that is not a square power of two, or that is
/// opaque throughout (its mipmaps are the GPU's).
pub fn cp4_mip_chain(rgba: &[u8], width: u32, height: u32) -> Option<Vec<Vec<u8>>> {
    if width != height || width < 2 || !width.is_power_of_two() || rgba.len() != (width * height * 4) as usize {
        return None;
    }
    if !rgba.as_chunks::<4>().0.iter().any(|t| t[3] != 255) {
        return None;
    }
    let mut levels: Vec<Vec<u8>> = Vec::new();
    let mut side = width as usize;
    while side > 1 {
        let half = side / 2;
        let src: &[u8] = levels.last().map(|l| l.as_slice()).unwrap_or(rgba);
        let mut out = vec![0u8; half * half * 4];
        for y in 0..half {
            for x in 0..half {
                let a = (2 * y * side + 2 * x) * 4;
                let (mut r, mut g, mut b, mut n, mut alpha) = (0u32, 0u32, 0u32, 0u32, 0u8);
                for t in [a, a + 4, a + side * 4, a + side * 4 + 4] {
                    alpha |= src[t + 3];
                    if src[t] | src[t + 1] | src[t + 2] != 0 {
                        r += src[t] as u32;
                        g += src[t + 1] as u32;
                        b += src[t + 2] as u32;
                        n += 1;
                    }
                }
                let o = (y * half + x) * 4;
                if let (Some(r), Some(g), Some(b)) = (r.checked_div(n), g.checked_div(n), b.checked_div(n)) {
                    out[o] = r as u8;
                    out[o + 1] = g as u8;
                    out[o + 2] = b as u8;
                }
                out[o + 3] = alpha;
            }
        }
        levels.push(out);
        side = half;
    }
    Some(levels)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(side: usize, fill: impl Fn(usize, usize) -> u8) -> Vec<u8> {
        (0..side * side * 4).map(|i| fill(i / 4, i % 4)).collect()
    }

    /// tests/cp4-mips.test.mjs.
    #[test]
    fn a_thin_blade_keeps_its_cover() {
        // 4 x 4, clear and black but for one opaque green texel at (1, 1).
        let img = image(4, |t, ch| if t == 5 { [0, 200, 0, 255][ch] } else { 0 });
        let chain = cp4_mip_chain(&img, 4, 4).unwrap();
        assert_eq!(chain.len(), 2);
        assert_eq!(chain[0].len(), 2 * 2 * 4);
        assert_eq!(chain[0][0..4], [0, 200, 0, 255], "the green texel alone, solid");
        assert_eq!(chain[0][4..8], [0, 0, 0, 0]);
        assert_eq!(chain[1], vec![0, 200, 0, 255]);
        // Soft alphas OR together: 0x80 | 0x41 = 0xc1.
        let soft = image(2, |t, ch| if ch == 3 { [0x80, 0x41, 0, 0][t] } else { 100 });
        assert_eq!(cp4_mip_chain(&soft, 2, 2).unwrap()[0][3], 0xc1);
    }

    #[test]
    fn opaque_pictures_and_odd_shapes_keep_the_gpus_mipmaps() {
        assert_eq!(cp4_mip_chain(&image(4, |_, _| 255), 4, 4), None);
        assert_eq!(cp4_mip_chain(&[0; 144], 6, 6), None);
        assert_eq!(cp4_mip_chain(&[0; 128], 8, 4), None);
    }
}
