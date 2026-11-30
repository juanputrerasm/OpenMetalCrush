//! The ground as it is drawn, read back off its mesh (docs/VISUALS.md, "The mesh"). Ports OpenMTM2
//! `src/game/drawn-ground.js`.
//!
//! The drawn ground's mesh is its surface cut into triangles within a tolerance. What is laid flat on the ground (a
//! tire's track) asks the mesh itself, here: the height of the triangle that is drawn at a place, and the depth of
//! settled snow the mesh has there. The mesh's fine level is what is asked. Pure.

use crate::terrain_relief::{wrap_ft, CELL_FT, GRID};

const MASK: i64 = GRID as i64 - 1;
/// How far outside a triangle a point may lie and still count as on it, as a share of the triangle.
const EDGE: f64 = 1e-4;

/// The reader of one level of the drawn ground's mesh (`createDrawnGround`).
#[derive(Debug, Clone)]
pub struct DrawnGround {
    positions: Vec<f32>,
    indices: Vec<u32>,
    /// Each vertex's settled snow, feet (empty: none).
    snow: Vec<f32>,
    first: Vec<i32>,
    count: Vec<u16>,
}

impl DrawnGround {
    /// `positions` in the scene's axes (x, y up, z the game's mirrored), triangles cell after cell, and for a race in
    /// Snow each vertex's settled snow in feet (`snow` the byte of `SNOW_DEPTH_SCALE_FT` read back; empty without).
    /// None for a mesh whose triangles do not come cell after cell.
    pub fn new(positions: &[f32], indices: &[u32], snow: &[f32]) -> Option<DrawnGround> {
        let triangles = indices.len() / 3;
        let mut first = vec![-1i32; GRID * GRID];
        let mut count = vec![0u16; GRID * GRID];
        for t in 0..triangles {
            let (a, b, c) = (indices[t * 3] as usize * 3, indices[t * 3 + 1] as usize * 3, indices[t * 3 + 2] as usize * 3);
            // A triangle's middle lies inside its cell, whichever of the cell's edges its corners are on.
            let x = (positions[a] as f64 + positions[b] as f64 + positions[c] as f64) / 3.0;
            let z = -(positions[a + 2] as f64 + positions[b + 2] as f64 + positions[c + 2] as f64) / 3.0;
            let cell = ((((z / CELL_FT).floor() as i64) & MASK) * GRID as i64 + (((x / CELL_FT).floor() as i64) & MASK)) as usize;
            if first[cell] < 0 {
                first[cell] = t as i32;
            } else if first[cell] as usize + count[cell] as usize != t {
                return None;
            }
            count[cell] += 1;
        }
        Some(DrawnGround { positions: positions.to_vec(), indices: indices.to_vec(), snow: snow.to_vec(), first, count })
    }

    /// The drawn triangle at game (x, z): its height and settled snow (`find`).
    fn find(&self, x: f64, z: f64) -> Option<(f64, f64)> {
        let (wx, wz) = (wrap_ft(x), wrap_ft(z));
        let cell = ((((wz / CELL_FT).floor() as i64) & MASK) * GRID as i64 + (((wx / CELL_FT).floor() as i64) & MASK)) as usize;
        let start = self.first[cell];
        if start < 0 {
            return None;
        }
        let p = &self.positions;
        for t in start as usize..start as usize + self.count[cell] as usize {
            let (ia, ib, ic) = (self.indices[t * 3] as usize, self.indices[t * 3 + 1] as usize, self.indices[t * 3 + 2] as usize);
            let (ax, az) = (p[ia * 3] as f64, -(p[ia * 3 + 2] as f64));
            let (bx, bz) = (p[ib * 3] as f64, -(p[ib * 3 + 2] as f64));
            let (cx, cz) = (p[ic * 3] as f64, -(p[ic * 3 + 2] as f64));
            let area = (bz - cz) * (ax - cx) + (cx - bx) * (az - cz);
            if area.abs() < 1e-9 {
                continue;
            }
            let u = ((bz - cz) * (wx - cx) + (cx - bx) * (wz - cz)) / area;
            let v = ((cz - az) * (wx - cx) + (ax - cx) * (wz - cz)) / area;
            let w = 1.0 - u - v;
            if u < -EDGE || v < -EDGE || w < -EDGE {
                continue;
            }
            let height = u * p[ia * 3 + 1] as f64 + v * p[ib * 3 + 1] as f64 + w * p[ic * 3 + 1] as f64;
            let s = &self.snow;
            let snow = if s.is_empty() { 0.0 } else { u * s[ia] as f64 + v * s[ib] as f64 + w * s[ic] as f64 };
            return Some((height, snow));
        }
        None
    }

    /// The height of the drawn ground at game (x, z), feet, without its snow; None where nothing is drawn (`heightAt`).
    pub fn height_at(&self, x: f64, z: f64) -> Option<f64> {
        self.find(x, z).map(|f| f.0)
    }

    /// How deep the mesh has the settled snow at game (x, z), feet (`snowAt`).
    pub fn snow_at(&self, x: f64, z: f64) -> f64 {
        self.find(x, z).map_or(0.0, |f| f.1)
    }

    /// Whether the mesh carries the snow's depth (`hasSnow`).
    pub fn has_snow(&self) -> bool {
        !self.snow.is_empty()
    }
}
