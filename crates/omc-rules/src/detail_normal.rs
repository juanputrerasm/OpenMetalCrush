//! Community Patch 4's generated detail normal (docs/CP4_EXE_ANALYSIS.md 15.2.2): the 256 x 256 map Normal-Water (and
//! Normal-Terrain) draws where a track supplies no `<level>_WDTL` of its own. Five octaves of value noise from one
//! xorshift32 stream, its slopes turned into a tangent-space normal. Ports OpenMTM2 `src/shared/detail-normal.js`, in
//! f32 as the engine keeps it.

/// The map's side, texels (`DETAIL_NORMAL_SIDE`).
pub const DETAIL_NORMAL_SIDE: usize = 256;
/// The xorshift32 stream's seed (`DETAIL_NORMAL_SEED`).
pub const DETAIL_NORMAL_SEED: u32 = 0x92d6_8ca2;
const OCTAVES: [usize; 5] = [4, 8, 16, 32, 64];
const SLOPE_GAIN: f32 = 20.0;

/// The height field before it is made a normal, row y and column x at `y * 256 + x` (`detailNoiseHeights`).
pub fn detail_noise_heights() -> Vec<f32> {
    let side = DETAIL_NORMAL_SIDE;
    let mut h = vec![0f32; side * side];
    let mut s = DETAIL_NORMAL_SEED;
    for (octave, &g) in OCTAVES.iter().enumerate() {
        let lattice: Vec<f32> = (0..g * g)
            .map(|_| {
                s ^= s << 13;
                s ^= s >> 17;
                s ^= s << 5;
                (s & 0xffff) as f32 / 65535.0
            })
            .collect();
        let cell = side / g;
        let amplitude = 1.0 / (1u32 << octave) as f32;
        let blend = |n: usize| {
            let f = (n % cell) as f32 / cell as f32;
            (3.0 - (f + f)) * f * f
        };
        for y in 0..side {
            let (r0, r1, wy) = ((y / cell) * g, ((y / cell + 1) % g) * g, blend(y));
            for x in 0..side {
                let (c0, wx) = (x / cell, blend(x));
                let c1 = (c0 + 1) % g;
                let top = (lattice[r0 + c1] - lattice[r0 + c0]) * wx + lattice[r0 + c0];
                let bottom = (lattice[r1 + c1] - lattice[r1 + c0]) * wx + lattice[r1 + c0];
                h[y * side + x] += ((bottom - top) * wy + top) * amplitude;
            }
        }
    }
    h
}

/// The generated detail normal, RGBA8 256 x 256 (`buildDetailNormal`): R and G the normal's x and y, B and A 255; the
/// slopes wrap at the edges, so the map tiles.
pub fn build_detail_normal() -> Vec<u8> {
    let side = DETAIL_NORMAL_SIDE;
    let mask = side - 1;
    let h = detail_noise_heights();
    let to_byte = |v: f32| ((v as f64 * 0.5 + 0.5) * 255.0 + 0.5).trunc() as u8;
    let mut rgba = vec![255u8; side * side * 4];
    for y in 0..side {
        for x in 0..side {
            let dx = -(h[y * side + ((x + 1) & mask)] - h[y * side + ((x + mask) & mask)]) * SLOPE_GAIN;
            let dy = -(h[((y + 1) & mask) * side + x] - h[((y + mask) & mask) * side + x]) * SLOPE_GAIN;
            let length = (dx * dx + dy * dy + 1.0).sqrt();
            let o = (y * side + x) * 4;
            rgba[o] = to_byte(dx / length);
            rgba[o + 1] = to_byte(dy / length);
        }
    }
    rgba
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_generated_detail_normal_tiles_and_leans_about_level() {
        let n = build_detail_normal();
        assert_eq!(n.len(), 256 * 256 * 4);
        assert!(n.chunks(4).all(|p| p[2] == 255 && p[3] == 255));
        let mean = |c: usize| n.chunks(4).map(|p| p[c] as f64).sum::<f64>() / (256.0 * 256.0);
        assert!((mean(0) - 127.5).abs() < 4.0 && (mean(1) - 127.5).abs() < 4.0, "{} {}", mean(0), mean(1));
        // The same stream, the same map.
        assert_eq!(detail_noise_heights(), detail_noise_heights());
        let h = detail_noise_heights();
        assert!(h.iter().all(|v| (0.0..2.0).contains(v)));
    }
}
