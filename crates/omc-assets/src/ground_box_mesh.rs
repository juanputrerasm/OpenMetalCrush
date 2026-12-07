//! Ground boxes (`.RA0`/`.RA1`/`.CL0`) as one mesh in the scene frame (feet). Ports OpenMTM2
//! `src/worker/ground-box-mesh.js` (`groundBoxSlots`, `buildGroundBoxMesh`). Pure.
//!
//! Each box fills one 32 ft cell from its lower to its upper height, six faces textured from the terrain's slots. As
//! the game draws them (MONSTER.EXE 0x4fcbe0): a side face only where the neighbour's box does not cover it, from the
//! terrain up where the box starts below the ground; the bottom only where the box floats.

use crate::level::GroundBoxLayers;
use crate::render_data::{Footprint, Mesh};
use crate::terrain_mesh::{tile_crop_texels, BuiltAtlas};
use openphotex::terrain::ground_boxes::{decode_ground_boxes, GroundBox};

const CELL_FT: f64 = 32.0;
const FACE_TO_CL0: [usize; 6] = [2, 3, 4, 5, 0, 1];
const SIDE_CORNERS: [usize; 4] = [3, 2, 0, 1];
const FLAT_CORNERS: [usize; 4] = [0, 1, 3, 2];
const TOP_CORNERS: [usize; 4] = [3, 2, 0, 1];
const NORMALS: [[f32; 3]; 6] = [[1.0, 0.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0, -1.0]];

fn boxes(layers: &GroundBoxLayers, grid: usize) -> Vec<GroundBox> {
    match (&layers.ra0, &layers.ra1) {
        (Some(a), Some(b)) => decode_ground_boxes(a, b, layers.cl0.as_deref(), grid, 0.0, layers.depth),
        _ => Vec::new(),
    }
}

/// The texture slots any box face names (`groundBoxSlots`).
pub fn ground_box_slots(layers: &GroundBoxLayers, grid: usize) -> Vec<i32> {
    let mut slots: Vec<i32> = boxes(layers, grid).iter().flat_map(|b| b.face_texture).collect();
    slots.sort_unstable();
    slots.dedup();
    slots
}

/// The terrain cells the game does not draw because a ground box holds them (MONSTER.EXE 0x4fc370): a cell with a
/// box (lower and upper differ) whose four terrain corners all lie from the box's lower height to its upper one,
/// both included. The box's own top then is the ground there, and the terrain does not fight it for the same depth.
/// `None` without boxes or heights.
pub fn terrain_cells_in_boxes(layers: &GroundBoxLayers, heights: Option<&[u8]>, heights_ft: Option<&[f32]>, grid: usize) -> Option<Vec<bool>> {
    let (ra0, ra1) = (layers.ra0.as_deref()?, layers.ra1.as_deref()?);
    if heights.is_none() && heights_ft.is_none() {
        return None;
    }
    let cells = grid * grid;
    let wide = layers.depth == 16;
    if ra0.len() < cells * if wide { 2 } else { 1 } || ra1.len() < ra0.len() {
        return None;
    }
    let mask = grid as i64 - 1;
    let at = |x: i64, y: i64| ((y & mask) * grid as i64 + (x & mask)) as usize;
    let ground = |x: i64, y: i64| -> f64 {
        match (heights_ft, heights) {
            (Some(ft), _) => ft[at(x, y)] as f64,
            (None, Some(h)) => h[at(x, y)] as f64 * 2.0,
            _ => 0.0,
        }
    };
    let layer = |g: &[u8], i: usize| -> f64 { if wide { (g[2 * i] as u32 | (g[2 * i + 1] as u32) << 8) as f64 } else { g[i] as f64 } };
    let mut out = vec![false; cells];
    let mut any = false;
    for y in 0..grid as i64 {
        for x in 0..grid as i64 {
            let i = at(x, y);
            let (lower, upper) = (layer(ra0, i), layer(ra1, i));
            if upper < 1.0 || lower == upper {
                continue;
            }
            let (lo, hi) = (layers.base_ft + lower * layers.step_ft - 1e-3, layers.base_ft + upper * layers.step_ft + 1e-3);
            if [(0, 0), (1, 0), (1, 1), (0, 1)].iter().all(|&(dx, dy)| (lo..=hi).contains(&ground(x + dx, y + dy))) {
                out[i] = true;
                any = true;
            }
        }
    }
    any.then_some(out)
}

/// How the boxes are drawn.
pub struct GroundBoxOptions<'a> {
    pub lte: Option<&'a [u8]>,
    pub heights: Option<&'a [u8]>,
    pub heights_ft: Option<&'a [f32]>,
    pub footprint: Option<Footprint>,
    /// `false` for a box the game never draws (`mtm1EdgeBoxDrawn`).
    pub drawn: Option<&'a dyn Fn(&GroundBox) -> bool>,
    pub tile_inset: f64,
    pub grid: usize,
}

/// The level's ground boxes as a mesh, or `None` when it has none (`buildGroundBoxMesh`).
pub fn build_ground_box_mesh(layers: &GroundBoxLayers, atlas: &BuiltAtlas, o: &GroundBoxOptions) -> Option<Mesh> {
    let (ra0, ra1) = (layers.ra0.as_deref()?, layers.ra1.as_deref()?);
    let grid = o.grid;
    let mask = grid as i64 - 1;
    let step = layers.step_ft;
    let base = layers.base_ft;
    let list: Vec<GroundBox> = boxes(layers, grid)
        .into_iter()
        .filter(|b| {
            o.footprint.is_none_or(|f| (b.x as i32) >= f.col0 && (b.x as i32) < f.col1 && (b.y as i32) >= f.row0 && (b.y as i32) < f.row1)
                && o.drawn.is_none_or(|d| d(b))
        })
        .collect();
    if list.is_empty() {
        return None;
    }
    let has_lte = o.lte.is_some_and(|l| l.len() >= grid * grid * 7);
    let cell = |x: i64, y: i64| ((y & mask) * grid as i64 + (x & mask)) as usize;
    let ground = |x: i64, y: i64| -> f64 {
        match (o.heights_ft, o.heights) {
            (Some(ft), _) => ft[cell(x, y)] as f64,
            (None, Some(h)) => h[cell(x, y)] as f64 * 2.0,
            _ => f64::NEG_INFINITY,
        }
    };
    let layer = |g: &[u8], i: usize| -> f64 {
        if layers.depth == 16 { (g[2 * i] as u32 | (g[2 * i + 1] as u32) << 8) as f64 } else { g[i] as f64 }
    };
    const NEIGHBOUR: [(i64, i64); 6] = [(1, 0), (-1, 0), (0, 0), (0, 0), (0, -1), (0, 1)];
    const EDGE: [[(i64, i64); 2]; 6] = [[(1, 0), (1, 1)], [(0, 0), (0, 1)], [(0, 0), (0, 0)], [(0, 0), (0, 0)], [(0, 0), (1, 0)], [(0, 1), (1, 1)]];
    let mut m = Mesh::default();
    let a = &atlas.atlas;
    for b in &list {
        let (bx, by) = (b.x as i64, b.y as i64);
        let x0 = b.x as f64 * CELL_FT;
        let x1 = x0 + CELL_FT;
        let z1 = -(b.y as f64) * CELL_FT;
        let z0 = z1 - CELL_FT;
        let y0 = base + b.lower * step;
        let y1 = (y0 + 0.01).max(base + b.upper * step);
        let visible = |face: usize| -> bool {
            if face == 2 {
                return true;
            }
            if face == 3 {
                let low = ground(bx, by).min(ground(bx + 1, by)).min(ground(bx, by + 1)).min(ground(bx + 1, by + 1));
                return y0 > low;
            }
            let (dx, dy) = NEIGHBOUR[face];
            let n = cell(bx + dx, by + dy);
            let (n_lower, n_upper) = (layer(ra0, n), layer(ra1, n));
            if n_upper < 1.0 || n_upper == n_lower {
                return true;
            }
            b.lower < n_lower || n_upper < b.upper
        };
        let mut faces: [[[f64; 3]; 4]; 6] = [
            [[x1, y1, z1], [x1, y1, z0], [x1, y0, z1], [x1, y0, z0]],
            [[x0, y1, z0], [x0, y1, z1], [x0, y0, z0], [x0, y0, z1]],
            [[x0, y1, z0], [x1, y1, z0], [x0, y1, z1], [x1, y1, z1]],
            [[x0, y0, z1], [x1, y0, z1], [x0, y0, z0], [x1, y0, z0]],
            [[x0, y1, z1], [x1, y1, z1], [x0, y0, z1], [x1, y0, z1]],
            [[x1, y1, z0], [x0, y1, z0], [x1, y0, z0], [x0, y0, z0]],
        ];
        for face in [0, 1, 4, 5] {
            let bottom = y0.max(EDGE[face].iter().map(|&(dx, dy)| ground(bx + dx, by + dy)).fold(f64::INFINITY, f64::min));
            if bottom > y0 && bottom < y1 {
                faces[face][2][1] = bottom;
                faces[face][3][1] = bottom;
            }
        }
        let light = if has_lte { o.lte.unwrap()[(b.y as usize * grid + b.x as usize) * 7 + 2] as f32 / 255.0 } else { 1.0 };
        for (face, corners) in faces.iter().enumerate() {
            if !visible(face) {
                continue;
            }
            let v = (m.positions.len() / 3) as u32;
            for p in corners {
                m.positions.extend(p.map(|c| c as f32));
                m.normals.extend(NORMALS[face]);
                m.shade.push(light);
            }
            m.indices.extend([v, v + 2, v + 1, v + 2, v + 3, v + 1]);
            let slot = b.face_texture[FACE_TO_CL0[face]];
            let at = (slot.max(0) as usize).min(a.rects.len() - 1);
            let rect = a.rects[at].map(|v| v as f64);
            let inset = tile_crop_texels(atlas, at, o.tile_inset);
            let (w, h) = (a.width as f64, a.height as f64);
            let (u0, u1) = ((rect[0] + inset) / w, (rect[0] + rect[2] - inset) / w);
            let (t0, t1) = ((rect[1] + inset) / h, (rect[1] + rect[3] - inset) / h);
            let cu = [u0, u1, u1, u0];
            let cv = [t1, t1, t0, t0];
            let order = if face == 2 { TOP_CORNERS } else if face == 3 { FLAT_CORNERS } else { SIDE_CORNERS };
            let rot = b.face_rotation[FACE_TO_CL0[face]];
            let mirror = b.face_mirror[FACE_TO_CL0[face]];
            for &corner0 in &order {
                let mut corner = corner0 as i32;
                if mirror & 1 != 0 {
                    corner = (3 - corner) & 3;
                }
                if mirror & 2 != 0 {
                    corner = (1 - corner) & 3;
                }
                corner = if face == 2 || face == 3 { (corner + rot) & 3 } else { (corner - rot + 4) & 3 };
                m.uvs.push(cu[corner as usize] as f32);
                m.uvs.push(cv[corner as usize] as f32);
            }
        }
    }
    Some(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cell_whose_corners_lie_within_its_box_is_held_and_one_poking_out_is_not() {
        const G: usize = 8;
        let mut heights = vec![100u8; G * G];
        let (mut ra0, mut ra1) = (vec![0u8; G * G], vec![0u8; G * G]);
        // Cell (2,2): box 95..100, terrain 100 at its corners (a bridge's deck on the ground): held.
        ra0[2 * G + 2] = 95;
        ra1[2 * G + 2] = 100;
        // Cell (5,5): the same box, one corner at 101 (above the top): drawn.
        ra0[5 * G + 5] = 95;
        ra1[5 * G + 5] = 100;
        heights[6 * G + 6] = 101;
        let layers = GroundBoxLayers { ra0: Some(ra0), ra1: Some(ra1), cl0: None, depth: 8, step_ft: 2.0, base_ft: 0.0 };
        let held = terrain_cells_in_boxes(&layers, Some(&heights), None, G).expect("a held cell");
        assert!(held[2 * G + 2]);
        assert!(!held[5 * G + 5]);
        assert_eq!(held.iter().filter(|&&h| h).count(), 1);
    }
}
