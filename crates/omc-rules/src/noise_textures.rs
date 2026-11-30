//! Noise as texture bytes, made once and shared by the port's own scenery (docs/VISUALS.md): the ground's grain and
//! patches, the ragged edges of puddles and of settled snow. Ports the bytes of OpenMTM2 `src/render/noise-textures.js`
//! `cloudNoise` and `detailNoise` (256 x 256 RGBA8, rows first); the renderer makes them textures (Repeat, linear,
//! mipmapped, as `texture` there). Each repeats at its edges, so it can be laid across the world at any scale.

use crate::terrain_relief::{world_noise, WORLD_FT};

/// The textures' side, texels (`SIDE`).
pub const NOISE_SIDE: usize = 256;

/// Noise over a texture's square from the world's own (which repeats with the world), `periods` lattice cells across
/// (`tile`).
fn tile(x: usize, y: usize, periods: i32, seed: i32) -> f64 {
    world_noise((x as f64 / NOISE_SIDE as f64) * WORLD_FT, (y as f64 / NOISE_SIDE as f64) * WORLD_FT, periods, seed)
}

/// A byte as `Math.max(0, Math.min(255, Math.round(v)))`.
fn byte(v: f64) -> u8 {
    (v + 0.5).floor().clamp(0.0, 255.0) as u8
}

/// Four fields of soft noise, one a channel, each 0 to 1 around a half: red and green are broad (clouds, banks of fog),
/// blue is finer (ragged edges), alpha finer still (grain) (`cloudNoise`).
pub fn cloud_noise() -> Vec<u8> {
    let mut data = vec![0u8; NOISE_SIDE * NOISE_SIDE * 4];
    let b = |v: f64| byte((0.5 + v * 0.5) * 255.0);
    for y in 0..NOISE_SIDE {
        for x in 0..NOISE_SIDE {
            let o = (y * NOISE_SIDE + x) * 4;
            data[o] = b(tile(x, y, 4, 101) * 0.6 + tile(x, y, 9, 102) * 0.3 + tile(x, y, 19, 103) * 0.15);
            data[o + 1] = b(tile(x, y, 5, 111) * 0.6 + tile(x, y, 11, 112) * 0.3 + tile(x, y, 23, 113) * 0.15);
            data[o + 2] = b(tile(x, y, 13, 121) * 0.55 + tile(x, y, 29, 122) * 0.3 + tile(x, y, 61, 123) * 0.2);
            data[o + 3] = b(tile(x, y, 31, 131) * 0.55 + tile(x, y, 67, 132) * 0.45);
        }
    }
    data
}

/// The ground's grain (`detailNoise`): red the height of a field of clods and grit, green and blue its slopes along x
/// and y (0.5 level), alpha a broad field for the beds of rock. Laid with anisotropy 8 in OpenMTM2.
pub fn detail_noise() -> Vec<u8> {
    let n = NOISE_SIDE;
    let mut height = vec![0f32; n * n];
    // Clods: the broad octaves are smooth swells; only the finest is folded into rounded bumps.
    let bump = |x, y, periods: i32, seed| if periods < 60 { 0.5 + 0.5 * tile(x, y, periods, seed) } else { 1.0 - tile(x, y, periods, seed).abs() };
    let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
    for y in 0..n {
        for x in 0..n {
            let v = bump(x, y, 7, 301) * 0.38 + bump(x, y, 15, 302) * 0.3 + bump(x, y, 31, 303) * 0.22 + bump(x, y, 63, 304) * 0.1;
            height[y * n + x] = v as f32;
            low = low.min(v);
            high = high.max(v);
        }
    }
    let at = |x: i64, y: i64| (height[(y.rem_euclid(n as i64) as usize) * n + x.rem_euclid(n as i64) as usize] as f64 - low) / (high - low);
    let b = |v: f64| byte(v * 255.0);
    let mut data = vec![0u8; n * n * 4];
    for y in 0..n {
        for x in 0..n {
            let (xi, yi) = (x as i64, y as i64);
            let o = (y * n + x) * 4;
            data[o] = b(at(xi, yi));
            // Slopes across two texels, scaled so the steepest nearly fill the byte.
            data[o + 1] = b(0.5 + (at(xi + 1, yi) - at(xi - 1, yi)) * 2.6);
            data[o + 2] = b(0.5 + (at(xi, yi + 1) - at(xi, yi - 1)) * 2.6);
            data[o + 3] = b(0.5 + (tile(x, y, 3, 311) * 0.6 + tile(x, y, 6, 312) * 0.3 + tile(x, y, 13, 313) * 0.15) * 0.5);
        }
    }
    data
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fnv(d: &[u8]) -> u32 {
        d.iter().fold(0x811c9dc5u32, |h, &b| (h ^ b as u32).wrapping_mul(0x01000193))
    }

    /// The bytes OpenMTM2 makes (node, noise-textures.js's `cloudNoise` and `detailNoise` data): their FNV-1a hash and
    /// twelve of them.
    #[test]
    fn the_bytes_are_openmtm2s() {
        let cloud = cloud_noise();
        assert_eq!(&cloud[1000..1012], &[133, 141, 102, 115, 132, 140, 108, 117, 132, 138, 104, 107]);
        assert_eq!(fnv(&cloud), 0x32acf6e6);
        let detail = detail_noise();
        assert_eq!(&detail[1000..1012], &[100, 111, 91, 140, 103, 166, 114, 138, 115, 146, 143, 136]);
        assert_eq!(fnv(&detail), 0xa7142c45);
    }
}
