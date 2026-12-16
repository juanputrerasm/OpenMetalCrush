//! The light the waves focus on the bed of "Realistic water" (docs/WATER.md): OpenMetalCrush's own, not in OpenMTM2,
//! whose bed has a dancing light of noise (water-surface.js `dressBed`). Pure: the renderer uploads what this makes.
//!
//! Sunlight coming straight down is bent at the surface toward each facet's normal, so a facet tipped by a slope `s`
//! sends its light `(1 - 1 / 1.333) s` of the way down aside: about a quarter. Where the waves' curvature gathers the
//! light it falls in bright lines, and where it spreads it the bed is dimmer. Each picture of the wave field
//! (`water_waves::wave_tile`) is lit so: every point of it, four to a texel, sends its light down `DEPTH_TEXELS` and
//! adds it where it lands, shared between the four texels about that place. The field repeats every way, so the light
//! does too, and it loops with the field: the caustics move as the waves over them, laid at the waves' own sizes.

/// How deep the bed lies under the field, in the field's texels: deep enough that the waves' light falls in sharp lines
/// (the slope's spread of 0.1 sends it about a texel and a half aside), shallow enough that the lines are not crossed
/// into a blur.
pub const DEPTH_TEXELS: f64 = 56.0;
/// What a facet's slope sends the light aside, per unit of depth (`1 - 1 / n` for water's index).
const BEND: f64 = 1.0 - 1.0 / 1.333;
/// A byte is the light as a share of its mean over the bed: `BYTE_MEAN` the mean, 255 four times it.
pub const BYTE_MEAN: f64 = 63.75;

/// The light on the bed under each picture of the field: `side` x `side` x `frames` bytes, the light over its mean
/// times `BYTE_MEAN`, picture by picture, row by row.
pub struct CausticTile {
    pub side: usize,
    pub frames: usize,
    pub data: Vec<u8>,
}

/// The light under every picture of a wave field (`water_waves::wave_tile`'s `data`: `frames` pictures of `side` x
/// `side` texels, red and green the slopes over `slope_range` each way).
pub fn caustic_tile(field: &[u8], side: usize, frames: usize, slope_range: f64) -> CausticTile {
    let n = side as f64;
    let count = side * side;
    let to_slope = 2.0 * slope_range / 255.0;
    let mut data = vec![0u8; count * frames];
    let mut light = vec![0f64; count];
    // Four points to a texel, each a quarter of the texel's light.
    const SUB: usize = 2;
    let share = 1.0 / (SUB * SUB) as f64;
    for f in 0..frames {
        let frame = &field[f * count * 4..(f + 1) * count * 4];
        let slope = |x: usize, y: usize| {
            let o = ((y % side) * side + (x % side)) * 4;
            ((frame[o] as f64 - 127.5) * to_slope, (frame[o + 1] as f64 - 127.5) * to_slope)
        };
        light.iter_mut().for_each(|v| *v = 0.0);
        for y in 0..side {
            for x in 0..side {
                let (s00, s10, s01, s11) = (slope(x, y), slope(x + 1, y), slope(x, y + 1), slope(x + 1, y + 1));
                for sy in 0..SUB {
                    for sx in 0..SUB {
                        let (u, v) = ((sx as f64 + 0.5) / SUB as f64, (sy as f64 + 0.5) / SUB as f64);
                        let mix = |a: f64, b: f64, c: f64, d: f64| (a * (1.0 - u) + b * u) * (1.0 - v) + (c * (1.0 - u) + d * u) * v;
                        let gx = mix(s00.0, s10.0, s01.0, s11.0);
                        let gy = mix(s00.1, s10.1, s01.1, s11.1);
                        // Where its light lands, in texels (each texel's middle at +0.5).
                        let px = x as f64 + u + gx * BEND * DEPTH_TEXELS - 0.5;
                        let py = y as f64 + v + gy * BEND * DEPTH_TEXELS - 0.5;
                        let (fx, fy) = (px.floor(), py.floor());
                        let (ax, ay) = (px - fx, py - fy);
                        let ix = fx.rem_euclid(n) as usize;
                        let iy = fy.rem_euclid(n) as usize;
                        let (jx, jy) = ((ix + 1) % side, (iy + 1) % side);
                        light[iy * side + ix] += share * (1.0 - ax) * (1.0 - ay);
                        light[iy * side + jx] += share * ax * (1.0 - ay);
                        light[jy * side + ix] += share * (1.0 - ax) * ay;
                        light[jy * side + jx] += share * ax * ay;
                    }
                }
            }
        }
        // Every texel sent one texel's light: the mean is 1.
        for (i, v) in light.iter().enumerate() {
            data[f * count + i] = (v * BYTE_MEAN + 0.5).clamp(0.0, 255.0) as u8;
        }
    }
    CausticTile { side, frames, data }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::water_waves::{wave_tile, WaveSpec, WATER_WAVES};

    fn small() -> WaveSpec {
        WaveSpec { side: 32, frames: 4, ..WATER_WAVES }
    }

    #[test]
    fn the_light_is_kept_and_gathered_into_lines() {
        let spec = small();
        let c = caustic_tile(&wave_tile(&spec).data, spec.side, spec.frames, spec.slope_range);
        assert_eq!(c.data.len(), 32 * 32 * 4);
        for f in 0..c.frames {
            let frame = &c.data[f * 1024..(f + 1) * 1024];
            let mean = frame.iter().map(|&b| b as f64).sum::<f64>() / 1024.0 / BYTE_MEAN;
            // The light that reaches the bed is what came in (bytes round, and the brightest lines clip at 4).
            assert!((mean - 1.0).abs() < 0.06, "frame {f}: mean {mean}");
            // Gathered: some of the bed far brighter than the mean, some dimmer.
            let bright = frame.iter().filter(|&&b| b as f64 > 1.8 * BYTE_MEAN).count();
            let dim = frame.iter().filter(|&&b| (b as f64) < 0.6 * BYTE_MEAN).count();
            assert!(bright > 10 && dim > 50, "frame {f}: {bright} bright, {dim} dim");
        }
    }

    #[test]
    fn a_still_surface_lights_the_bed_evenly() {
        let c = caustic_tile(&[128u8, 128, 128, 0].repeat(16 * 16 * 2), 16, 2, 0.45);
        // 128 is a hair over the middle, so the light shifts a little and stays even.
        assert!(c.data.iter().all(|&b| (b as f64 - BYTE_MEAN).abs() <= 1.0));
    }
}
