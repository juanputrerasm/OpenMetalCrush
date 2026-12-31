//! Snow on the track's objects (OpenMTM2 src/game/prop-snow.js, docs/VISUALS.md "Snow on props"): where it lies, as
//! Community Patch 4's beta 0.56 has it (OpenMTM2 docs/CP4_056_FEATURES.md, W4; its developer provided no source code,
//! the rule was read from the build's shader text).
//!
//! A face holds snow by how far it is turned up, a prop by what stands over it, and each point of a model by the model's
//! own roof. The face is judged by the shader (omc-render world.wgsl `PROP_SNOW`); the other two are worked out here when
//! the track is loaded, a value a placement and a value a vertex.

use crate::ground_maps::NO_COVER_FT;
use crate::terrain_relief::WORLD_FT;

/// The most of a face it covers on open ground, and along the course.
pub const MOST: f64 = 0.9;
pub const MOST_ROAD: f64 = 0.55;
/// What lies this far under a roof, feet, has part of the snow (the first) or none (the second).
pub const ROOF_FROM: f64 = 1.5;
pub const ROOF_FULL: f64 = 4.0;
/// The snow thins from this far under a roof's edge, feet.
const EDGE_FT: f64 = 7.0;
/// The most cells a side the raster of a model's own roof has, and the least a cell is, feet.
const ROOF_CELLS: f64 = 48.0;
const ROOF_CELL_FT: f64 = 0.75;
/// A corner is judged this share of the way to its triangle's middle, so that one on a wall's line is judged on its own side.
const CORNER_IN: f64 = 0.15;

/// How much of the sky is open to what lies `under` feet below the lowest thing that could be its roof, 0 to 1.
pub fn open_under(under: f64) -> f64 {
    let t = ((under - ROOF_FROM) / (ROOF_FULL - ROOF_FROM)).clamp(0.0, 1.0);
    1.0 - t * t * (3.0 - 2.0 * t)
}

/// How much of the most a prop can hold lies on one whose highest point is `top_y` at game (x, z), 0 to 1: `cover` is the
/// cover map's side and tops (its own top does not shelter it) read about the place, so a prop at a roof's edge has some,
/// and `share` how much of the open ground's snow the course leaves there (`SnowCover::course_share_at`).
pub fn prop_snow_kept(cover: Option<(usize, &[f32])>, x: f64, z: f64, top_y: f64, share: f64) -> f64 {
    let mut open = 1.0;
    if let Some((side, top)) = cover.filter(|(side, top)| *side > 0 && top.len() == side * side) {
        let step = WORLD_FT / side as f64;
        let cell = |v: f64| (v / step).floor().rem_euclid(side as f64) as usize;
        open = 0.0;
        for dx in [-EDGE_FT, EDGE_FT] {
            for dz in [-EDGE_FT, EDGE_FT] {
                let at = top[cell(z + dz) * side + cell(x + dx)];
                open += if at <= NO_COVER_FT { 1.0 } else { open_under(at as f64 - top_y) } / 4.0;
            }
        }
    }
    open * (MOST_ROAD + (MOST - MOST_ROAD) * share.clamp(0.0, 1.0)) / MOST
}

/// How open to the sky each vertex of a model is under the model's own roof, 0 to 1: `positions` (x, y up, z) and its
/// triangles' `indices`.
pub fn open_to_sky(positions: &[f32], indices: &[u32]) -> Vec<f32> {
    let points = positions.as_chunks::<3>().0;
    let mut out = vec![1f32; points.len()];
    let (mut x0, mut x1, mut z0, mut z1) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
    for p in points {
        (x0, x1) = (x0.min(p[0] as f64), x1.max(p[0] as f64));
        (z0, z1) = (z0.min(p[2] as f64), z1.max(p[2] as f64));
    }
    if x1.partial_cmp(&x0) != Some(std::cmp::Ordering::Greater) || z1.partial_cmp(&z0) != Some(std::cmp::Ordering::Greater) {
        return out;
    }
    let cells = |size: f64| (size / ROOF_CELL_FT).ceil().clamp(1.0, ROOF_CELLS);
    let (nx, nz) = (cells(x1 - x0), cells(z1 - z0));
    let (sx, sz) = ((x1 - x0) / nx, (z1 - z0) / nz);
    let (nx, nz) = (nx as usize, nz as usize);
    // The cell a place is in, held to the raster.
    let col = |x: f64| (((x - x0) / sx).floor().max(0.0) as usize).min(nx - 1);
    let row = |z: f64| (((z - z0) / sz).floor().max(0.0) as usize).min(nz - 1);
    let corners = |t: &[u32; 3]| -> Option<[[f64; 3]; 3]> {
        let p = |i: u32| points.get(i as usize).map(|p| p.map(|v| v as f64));
        Some([p(t[0])?, p(t[1])?, p(t[2])?])
    };
    let mut top = vec![f64::NEG_INFINITY; nx * nz];
    // The highest face over the middle of each cell.
    for t in indices.as_chunks::<3>().0 {
        let Some([a, b, c]) = corners(t) else { continue };
        let det = (b[2] - c[2]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[2] - c[2]);
        if det.abs() < 1e-4 {
            continue;
        }
        for j in row(a[2].min(b[2]).min(c[2]))..=row(a[2].max(b[2]).max(c[2])) {
            for i in col(a[0].min(b[0]).min(c[0]))..=col(a[0].max(b[0]).max(c[0])) {
                let (x, z) = (x0 + (i as f64 + 0.5) * sx, z0 + (j as f64 + 0.5) * sz);
                let u = ((b[2] - c[2]) * (x - c[0]) + (c[0] - b[0]) * (z - c[2])) / det;
                let v = ((c[2] - a[2]) * (x - c[0]) + (a[0] - c[0]) * (z - c[2])) / det;
                if u < -1e-4 || v < -1e-4 || u + v > 1.0001 {
                    continue;
                }
                let y = u * a[1] + v * b[1] + (1.0 - u - v) * c[1];
                top[j * nx + i] = top[j * nx + i].max(y);
            }
        }
    }
    // A sloping roof differs from its cell's middle by up to a cell's height, which is no roof over itself.
    let slack = sx.max(sz);
    for t in indices.as_chunks::<3>().0 {
        let Some(p) = corners(t) else { continue };
        let middle = [0, 1, 2].map(|k| (p[0][k] + p[1][k] + p[2][k]) / 3.0);
        for (i, p) in t.iter().zip(&p) {
            let at = [0, 1, 2].map(|k| p[k] + (middle[k] - p[k]) * CORNER_IN);
            let over = top[row(at[2]) * nx + col(at[0])];
            let o = &mut out[*i as usize];
            *o = o.min(open_under(over - at[1] - slack) as f32);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A level square of `half` a side about the middle, at height `y`.
    fn square(half: f32, y: f32) -> Vec<f32> {
        vec![-half, y, -half, half, y, -half, half, y, half, -half, y, half]
    }

    #[test]
    fn a_models_own_roof_shelters_its_floor() {
        let mut p = square(20.0, 0.0);
        p.extend(square(20.0, 12.0));
        let quad = |b: u32| [b, b + 1, b + 2, b, b + 2, b + 3];
        let open = open_to_sky(&p, &[quad(0), quad(4)].concat());
        assert_eq!(open[..4], [0.0; 4]);
        assert_eq!(open[4..], [1.0; 4]);
        // Nothing over it: all open, a steep roof too.
        assert_eq!(open_to_sky(&square(20.0, 0.0), &quad(0)), vec![1.0; 4]);
        let steep = [-20.0, 0.0, -20.0, 20.0, 40.0, -20.0, 20.0, 40.0, 20.0, -20.0, 0.0, 20.0];
        assert_eq!(open_to_sky(&steep, &quad(0)), vec![1.0; 4]);
        // An upright sheet has no footprint.
        assert_eq!(open_to_sky(&[0.0, 0.0, 0.0, 5.0, 0.0, 0.0, 5.0, 5.0, 0.0], &[0, 1, 2]), vec![1.0; 3]);
    }

    #[test]
    fn a_prop_keeps_less_under_a_roof_and_along_the_course() {
        let side = 256;
        let mut top = vec![NO_COVER_FT; side * side];
        top[10 * side + 10] = 30.0;
        let kept = |x: f64, z: f64, y: f64, share: f64| prop_snow_kept(Some((side, &top)), x, z, y, share);
        assert_eq!(kept(336.0, 336.0, 8.0, 1.0), 0.0);
        // The roof's own model is not under itself, and the open ground is open.
        assert_eq!(kept(336.0, 336.0, 30.0, 1.0), 1.0);
        assert_eq!(kept(1000.0, 1000.0, 8.0, 1.0), 1.0);
        assert_eq!(kept(336.0 + 8192.0, 336.0 - 8192.0, 8.0, 1.0), 0.0);
        // At its edge, half.
        assert_eq!(kept(320.0, 336.0, 8.0, 1.0), 0.5);
        assert!((prop_snow_kept(None, 0.0, 0.0, 0.0, 0.0) - 0.55 / 0.9).abs() < 1e-12);
    }
}
