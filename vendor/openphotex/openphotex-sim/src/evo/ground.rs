//! Port of `src/sim/evo/ground.ts`: 4x4 Evolution 2's smoothed ground (OpenMTM2 docs/EVO2_EXE_ANALYSIS.md,
//! "Ground").
//!
//! Each 32 ft cell keeps a 4 x 4 grid of heights 8 ft apart (CGround, 0x469b20). At the game's high detail they are
//! filled by a cardinal spline of tension 0 (Catmull-Rom) through the cell corners (0x46a160): along x on the cell's
//! first row, along z on its first column, then every other row along x from the first column's values; each value
//! rounded and held in 0..0xFFE0. The height query (0x471cb0) reads that grid, so the trucks drive on the same surface
//! that is drawn.

use crate::mtm2::math::{js_round, max, min};

/// Sub-heights per cell side, and their spacing in feet.
pub const EVO_SUB: usize = 4;
pub const EVO_SUB_FT: f64 = 8.0;
const GRID: usize = 256;
const MASK: i64 = GRID as i64 - 1;
const FINE: usize = GRID * EVO_SUB;

/// Catmull-Rom weights of p0..p3 at t (0x5c7780 with tension 0).
fn weights(t: f64) -> [f64; 4] {
    let t2 = t * t;
    let t3 = t2 * t;
    [-0.5 * t3 + t2 - 0.5 * t, 1.5 * t3 - 2.5 * t2 + 1.0, -1.5 * t3 + 2.0 * t2 + 0.5 * t, 0.5 * t3 - 0.5 * t2]
}

fn blend(w: &[f64; 4], a: f64, b: f64, c: f64, d: f64) -> f64 {
    max(0.0, min(65504.0, js_round(w[0] * a + w[1] * b + w[2] * c + w[3] * d)))
}

/// A Uint16Array store (ECMAScript ToUint16).
fn to_uint16(v: f64) -> u16 {
    if !v.is_finite() {
        return 0;
    }
    v.trunc().rem_euclid(65536.0) as u16
}

/// The fine grid of a 256 x 256 heightfield of corners (the level .RAW, 1/32 ft units, rows along z): 1024 x 1024
/// heights in the same units, 8 ft apart, rows along z, the world wrapping as the corners do. Sub-height (sz, sx) of
/// cell (row, col) is at `(row * 4 + sz) * 1024 + col * 4 + sx`. A corner missing from a short input reads NaN, which
/// stores 0.
pub fn evo_smooth_heights<T: Copy + Into<f64>>(corners: &[T]) -> Vec<u16> {
    let w: [[f64; 4]; 3] = [weights(0.25), weights(0.5), weights(0.75)];
    let mut out = vec![0u16; FINE * FINE];
    let at = |row: i64, col: i64| -> f64 {
        corners.get(((row & MASK) as usize) * GRID + (col & MASK) as usize).map_or(f64::NAN, |&v| v.into())
    };
    let idx = |row: i64, col: i64, sz: usize, sx: usize| -> usize {
        ((row & MASK) as usize * EVO_SUB + sz) * FINE + (col & MASK) as usize * EVO_SUB + sx
    };
    // The corners, then the first row along x and the first column along z.
    for row in 0..GRID as i64 {
        for col in 0..GRID as i64 {
            out[idx(row, col, 0, 0)] = to_uint16(at(row, col));
            for k in 0..3 {
                out[idx(row, col, 0, k + 1)] =
                    to_uint16(blend(&w[k], at(row, col - 1), at(row, col), at(row, col + 1), at(row, col + 2)));
                out[idx(row, col, k + 1, 0)] =
                    to_uint16(blend(&w[k], at(row - 1, col), at(row, col), at(row + 1, col), at(row + 2, col)));
            }
        }
    }
    // Every other row along x, from the first column's values of the cells either side.
    for row in 0..GRID as i64 {
        for col in 0..GRID as i64 {
            for sz in 1..EVO_SUB {
                let [a, b, c, d] = [col - 1, col, col + 1, col + 2].map(|c| out[idx(row, c, sz, 0)] as f64);
                for k in 0..3 {
                    out[idx(row, col, sz, k + 1)] = to_uint16(blend(&w[k], a, b, c, d));
                }
            }
        }
    }
    out
}
