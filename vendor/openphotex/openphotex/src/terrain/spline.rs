//! Ports `src/terrain/spline.ts`: the Community Patch 4 smooth-terrain spline, an N x N 16-bit height map (32 ft
//! spacing) expanded into a 4N x 4N one (8 ft spacing).
//!
//! The engine's rule, published as terrainspline.c (TERRAIN_SPLINE_VERSION 2), which the CP4 engine and Traxx 1.7
//! share verbatim. Each segment between two coarse points is a monotone cubic Hermite curve sampled at t = 1/4, 2/4
//! and 3/4. A point's tangent is the harmonic mean of its two secants, n / q with n = 2 * dl * dr and q = dl + dr,
//! and zero at a crest, a valley or a flat (dl * dr <= 0). The weights are integers over 64:
//!
//! ```text
//!   k   A (p1)  B (n1/q1)  C (p2)  D (n2/q2)
//!   1     54        9        10       -3
//!   2     32        8        32       -8
//!   3     10        3        54       -9
//!   N = (A p1 + C p2) q1 q2 + B n1 q2 + D n2 q1,  den = 64 q1 q2,  h = floor((2N + den) / (2 den)) clamped to 0..65535
//! ```
//!
//! Pass 1 runs along X on the coarse rows (fine rows 4z), pass 2 along Z on every fine column, reading the pass-1
//! values on the coarse rows. Indices wrap at N. N reaches about 1e17; the TS falls back to BigInt past 2^52, and
//! this port computes every segment in 128-bit integers, exact as the C code's 64-bit integers are.

/// The spline version this port implements (terrainspline.h TERRAIN_SPLINE_VERSION).
pub const TERRAIN_SPLINE_VERSION: u32 = 2;
pub const TERRAIN_COARSE: usize = 256;
pub const TERRAIN_FINE: usize = 1024;

const BA: [i128; 4] = [0, 54, 32, 10];
const BB: [i128; 4] = [0, 9, 8, 3];
const BC: [i128; 4] = [0, 10, 32, 54];
const BD: [i128; 4] = [0, -3, -8, -9];

fn clamp16(v: i128) -> u16 {
    v.clamp(0, 65535) as u16
}

fn tangents(p0: i64, p1: i64, p2: i64, p3: i64) -> (i128, i128, i128, i128) {
    let (d0, d1, d2) = ((p1 - p0) as i128, (p2 - p1) as i128, (p3 - p2) as i128);
    let (mut n1, mut q1, mut n2, mut q2) = (0, 1, 0, 1);
    let pa = d0 * d1;
    if pa > 0 {
        n1 = 2 * pa;
        q1 = d0 + d1;
        if q1 < 0 {
            n1 = -n1;
            q1 = -q1;
        }
    }
    let pb = d1 * d2;
    if pb > 0 {
        n2 = 2 * pb;
        q2 = d1 + d2;
        if q2 < 0 {
            n2 = -n2;
            q2 = -q2;
        }
    }
    (n1, q1, n2, q2)
}

fn seg_with(p1: i64, p2: i64, (n1, q1, n2, q2): (i128, i128, i128, i128), k: usize) -> u16 {
    let n = (BA[k] * p1 as i128 + BC[k] * p2 as i128) * q1 * q2 + BB[k] * n1 * q2 + BD[k] * n2 * q1;
    let den = 64 * q1 * q2;
    clamp16((2 * n + den).div_euclid(2 * den))
}

/// One Hermite segment from p1 to p2 at t = k / 4 (k = 1..3), with p0 and p3 its neighbours, clamped to 0..65535.
/// Any other k gives p1 (clamped), as the C code does. `terrainSplineSeg`.
pub fn terrain_spline_seg(p0: i64, p1: i64, p2: i64, p3: i64, k: i64) -> u16 {
    if !(1..=3).contains(&k) {
        return clamp16(p1 as i128);
    }
    seg_with(p1, p2, tangents(p0, p1, p2, p3), k as usize)
}

/// Fill out[o + step], out[o + 2 step], out[o + 3 step] with the three samples of segment p1 -> p2.
fn fill_segment(p: [u16; 4], out: &mut [u16], o: usize, step: usize) {
    let [p0, p1, p2, p3] = p.map(i64::from);
    let t = tangents(p0, p1, p2, p3);
    if p1 == p2 && t.0 == 0 && t.2 == 0 {
        // Flat segment with flat tangents: every sample is p1.
        out[o + step] = p1 as u16;
        out[o + 2 * step] = p1 as u16;
        out[o + 3 * step] = p1 as u16;
        return;
    }
    for k in 1..=3 {
        out[o + k * step] = seg_with(p1, p2, t, k);
    }
}

/// Expand an N x N height map (row = Z, u16 heights) into the 4N x 4N smooth grid. fine[4z * 4N + 4x] equals
/// coarse[z * N + x]. Indices wrap at N (CP4 wraps at 256; a 512-cell version 6 world at 512). N must be a power of
/// two, at least 4. `terrainSplineExpand`; errors are its `RangeError` messages.
pub fn terrain_spline_expand(coarse: &[u16], size: usize) -> Result<Vec<u16>, String> {
    if !(size >= 4 && size.is_power_of_two()) {
        return Err(format!("terrainSplineExpand: size {size} is not a power of two"));
    }
    if coarse.len() != size * size {
        return Err(format!("terrainSplineExpand: expected {} heights, got {}", size * size, coarse.len()));
    }
    let fine_side = 4 * size;
    let m = size - 1;
    let mut fine = vec![0u16; fine_side * fine_side];
    let h = |z: usize, x: usize| coarse[(z & m) * size + (x & m)];
    for z in 0..size {
        let row = 4 * z * fine_side;
        for x in 0..size {
            let p1 = h(z, x);
            fine[row + 4 * x] = p1;
            let p = [h(z, x.wrapping_sub(1)), p1, h(z, x + 1), h(z, x + 2)];
            fill_segment(p, &mut fine, row + 4 * x, 1);
        }
    }
    for xx in 0..fine_side {
        for z in 0..size {
            let fr = |r: usize, fine: &[u16]| fine[4 * (r & m) * fine_side + xx];
            let p = [fr(z.wrapping_sub(1), &fine), fr(z, &fine), fr(z + 1, &fine), fr(z + 2, &fine)];
            fill_segment(p, &mut fine, 4 * z * fine_side + xx, fine_side);
        }
    }
    Ok(fine)
}
