//! Community Patch 4's lakes as the drawing takes them (docs/CP4_EXE_ANALYSIS.md 2; docs/VISUALS.md, "Lakes"): each
//! lake's water sheet, built from the .WTR's tile map, and its shore. Ports OpenMTM2 `src/worker/cp4-world.js`
//! (`buildLakeSheets`, `lakeShore`, `LAKE_SHORE`). The arrays are in scene coordinates (x, y, -z), feet.

use crate::sim_data::Lakes;
use std::collections::HashMap;

const TILE_FT: f64 = 32.0;
/// The water texture's repeat on the ground plane, feet: one retail world (render/track-scene.js `createWater`).
const WATER_TEXTURE_FT: f64 = 8192.0;

/// How far a lake's water reaches past its tiles, in tiles, and the cells of that shore, feet (`LAKE_SHORE`,
/// OpenMTM2's own).
pub const LAKE_SHORE_REACH_TILES: i64 = 2;
pub const LAKE_SHORE_CELL_FT: f64 = 16.0;

/// A flat sheet: positions (scene feet), uvs (world x / 8192, game z / 8192), indices; a shore's `dry` per vertex.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sheet {
    pub positions: Vec<f32>,
    pub uvs: Vec<f32>,
    pub indices: Vec<u32>,
    /// The shore's: 0 at the lake's tiles to 1 at the reach (empty for a lake's own sheet).
    pub dry: Vec<f32>,
    /// The shore's tiles.
    pub tiles: usize,
}

/// A lake with its sheet and, given the drawn ground, its shore.
#[derive(Debug, Clone, PartialEq)]
pub struct LakeBody {
    pub id: u8,
    pub level_ft: f64,
    pub reflective: bool,
    pub sheet: Sheet,
    pub shore: Option<Sheet>,
}

/// One flat sheet per lake at its surface, each row's runs of its tiles one quad facing up (`buildLakeSheets`); with
/// `height_at` (the drawn ground at game feet) its shore too. Bodies without a tile are left out.
pub fn build_lake_sheets(lakes: &Lakes, height_at: Option<&dyn Fn(f64, f64) -> f64>, water_level_ft: Option<f64>) -> Vec<LakeBody> {
    let tiles = lakes.cells;
    let mut runs: HashMap<u8, Vec<(usize, usize, usize)>> = HashMap::new();
    for z in 0..tiles {
        let mut x = 0;
        while x < tiles {
            let id = lakes.tile_map[z * tiles + x];
            if id == 0 {
                x += 1;
                continue;
            }
            let mut end = x + 1;
            while end < tiles && lakes.tile_map[z * tiles + end] == id {
                end += 1;
            }
            runs.entry(id).or_default().push((x, end, z));
            x = end;
        }
    }
    let mut out = Vec::new();
    for &(id, level_ft, reflective, _) in &lakes.bodies {
        let Some(list) = runs.get(&id) else { continue };
        let mut sheet = Sheet::default();
        for (k, &(x0, x1, z)) in list.iter().enumerate() {
            for (cx, cz) in [(x0, z), (x1, z), (x1, z + 1), (x0, z + 1)] {
                let (xf, zf) = (cx as f64 * TILE_FT, cz as f64 * TILE_FT);
                sheet.positions.extend_from_slice(&[xf as f32, level_ft as f32, -zf as f32]);
                sheet.uvs.extend_from_slice(&[(xf / WATER_TEXTURE_FT) as f32, (zf / WATER_TEXTURE_FT) as f32]);
            }
            // Counter-clockwise seen from above in the scene (z mirrored), so the face looks up.
            let v = (k * 4) as u32;
            sheet.indices.extend_from_slice(&[v, v + 1, v + 2, v, v + 2, v + 3]);
        }
        let shore = height_at.and_then(|h| lake_shore(lakes, id, level_ft, h, water_level_ft));
        out.push(LakeBody { id, level_ft, reflective, sheet, shore });
    }
    out
}

/// A lake's shore (`lakeShore`): the water going on past the lake's tiles where the ground is under its surface, over
/// the tiles within the reach that are no lake's, have ground under the surface somewhere and do not dip to the track's
/// own water; `None` when there is no such tile. Only the drawing: the tiles stay dry for the trucks.
pub fn lake_shore(lakes: &Lakes, id: u8, level_ft: f64, height_at: &dyn Fn(f64, f64) -> f64, water_level_ft: Option<f64>) -> Option<Sheet> {
    let tiles = lakes.cells as i64;
    let map = &lakes.tile_map;
    let reach = LAKE_SHORE_REACH_TILES;
    let per = (TILE_FT / LAKE_SHORE_CELL_FT) as i64;
    let step = LAKE_SHORE_CELL_FT;
    let wrap = |t: i64| ((t % tiles) + tiles) % tiles;
    let own = |tx: i64, tz: i64| map[(wrap(tz) * tiles + wrap(tx)) as usize] == id;
    let mut shore = Vec::new();
    let mut seen = vec![false; (tiles * tiles) as usize];
    for tz in 0..tiles {
        for tx in 0..tiles {
            if map[(tz * tiles + tx) as usize] != id {
                continue;
            }
            for dz in -reach..=reach {
                for dx in -reach..=reach {
                    let (x, z) = (tx + dx, tz + dz);
                    if x < 0 || z < 0 || x >= tiles || z >= tiles {
                        continue;
                    }
                    let k = (z * tiles + x) as usize;
                    if seen[k] || map[k] != 0 {
                        continue;
                    }
                    seen[k] = true;
                    let (mut wet, mut low) = (false, f64::INFINITY);
                    for j in 0..=per {
                        for i in 0..=per {
                            let h = height_at(x as f64 * TILE_FT + i as f64 * step, z as f64 * TILE_FT + j as f64 * step);
                            if h < level_ft {
                                wet = true;
                            }
                            low = low.min(h);
                        }
                    }
                    // Not over the track's own water: there the lake's sheet would float over it.
                    if wet && !water_level_ft.is_some_and(|w| low <= w) {
                        shore.push((x, z));
                    }
                }
            }
        }
    }
    if shore.is_empty() {
        return None;
    }
    let distance = |x: f64, z: f64| {
        let (cx, cz) = ((x / TILE_FT).floor() as i64, (z / TILE_FT).floor() as i64);
        let mut best = f64::INFINITY;
        for dz in -reach - 1..=reach + 1 {
            for dx in -reach - 1..=reach + 1 {
                let (tx, tz) = (cx + dx, cz + dz);
                if !own(tx, tz) {
                    continue;
                }
                let ex = (tx as f64 * TILE_FT - x).max(0.0).max(x - (tx + 1) as f64 * TILE_FT);
                let ez = (tz as f64 * TILE_FT - z).max(0.0).max(z - (tz + 1) as f64 * TILE_FT);
                best = best.min(ex.hypot(ez));
            }
        }
        best
    };
    let mut index: HashMap<(i64, i64), u32> = HashMap::new();
    let mut s = Sheet { tiles: shore.len(), ..Default::default() };
    let mut corner = |s: &mut Sheet, x: f64, z: f64| -> u32 {
        *index.entry((x as i64, z as i64)).or_insert_with(|| {
            let v = (s.positions.len() / 3) as u32;
            s.positions.extend_from_slice(&[x as f32, level_ft as f32, -z as f32]);
            s.uvs.extend_from_slice(&[(x / WATER_TEXTURE_FT) as f32, (z / WATER_TEXTURE_FT) as f32]);
            s.dry.push((distance(x, z) / (reach as f64 * TILE_FT)).min(1.0) as f32);
            v
        })
    };
    for &(tx, tz) in &shore {
        for j in 0..per {
            for i in 0..per {
                let (x0, z0) = (tx as f64 * TILE_FT + i as f64 * step, tz as f64 * TILE_FT + j as f64 * step);
                let a = corner(&mut s, x0, z0);
                let b = corner(&mut s, x0 + step, z0);
                let c = corner(&mut s, x0 + step, z0 + step);
                let d = corner(&mut s, x0, z0 + step);
                s.indices.extend_from_slice(&[a, b, c, a, c, d]);
            }
        }
    }
    Some(s)
}

#[cfg(test)]
mod tests {
    //! tests/cp4-world.test.mjs (the lakes) and tests/lake-shore.test.mjs.
    use super::*;

    fn lake_build() -> Lakes {
        let mut tile_map = vec![0u8; 65536];
        for x in [10, 11, 12] {
            tile_map[5 * 256 + x] = 1;
        }
        tile_map[6 * 256 + 10] = 1;
        tile_map[255 * 256 + 255] = 2;
        let mut level_ft = vec![0f32; 256];
        level_ft[1] = 40.5;
        level_ft[2] = 12.0;
        Lakes { tile_map, level_ft, cells: 256, bodies: vec![(1, 40.5, true, [0; 4]), (2, 12.0, false, [0; 4]), (3, 9.0, true, [0; 4])] }
    }

    #[test]
    fn a_lakes_sheet_is_its_tiles_each_rows_run_one_quad_facing_up() {
        let sheets = build_lake_sheets(&lake_build(), None, None);
        assert_eq!(sheets.iter().map(|s| s.id).collect::<Vec<_>>(), [1, 2]);
        let one = &sheets[0].sheet;
        assert_eq!(one.indices.len() / 6, 2);
        let p = &one.positions;
        assert!(p.iter().skip(1).step_by(3).all(|&y| y == 40.5));
        let xs = [p[0], p[3], p[6], p[9]];
        let zs = [p[2], p[5], p[8], p[11]];
        assert_eq!([xs.iter().copied().fold(f32::INFINITY, f32::min), xs.iter().copied().fold(f32::NEG_INFINITY, f32::max)], [320.0, 416.0]);
        assert_eq!([zs.iter().copied().fold(f32::INFINITY, f32::min), zs.iter().copied().fold(f32::NEG_INFINITY, f32::max)], [-192.0, -160.0]);
        assert_eq!(one.uvs[2], (416.0 / 8192.0) as f32);
        assert_eq!(one.uvs[3], (160.0 / 8192.0) as f32);
        for t in one.indices.chunks(3) {
            let v = |i: u32| [p[i as usize * 3], p[i as usize * 3 + 2]];
            let (a, b, c) = (v(t[0]), v(t[1]), v(t[2]));
            let (u, w) = ([b[0] - a[0], b[1] - a[1]], [c[0] - a[0], c[1] - a[1]]);
            assert!(u[1] * w[0] - u[0] * w[1] > 0.0);
        }
    }

    fn lake_over(x0: usize, x1: usize, z0: usize, z1: usize, level: f64) -> Lakes {
        let mut tile_map = vec![0u8; 65536];
        for z in z0..=z1 {
            for x in x0..=x1 {
                tile_map[z * 256 + x] = 1;
            }
        }
        Lakes { tile_map, level_ft: vec![0.0; 256], cells: 256, bodies: vec![(1, level, true, [0; 4])] }
    }

    #[test]
    fn the_shore_is_the_tiles_within_two_with_ground_under_the_surface() {
        let mut lakes = lake_over(100, 103, 100, 103, 100.0);
        let shore = lake_shore(&lakes, 1, 100.0, &|_, _| 90.0, None).unwrap();
        assert_eq!(shore.tiles, 64 - 16);
        assert!(lake_shore(&lakes, 1, 100.0, &|_, _| 120.0, None).is_none());
        let east = lake_shore(&lakes, 1, 100.0, &|x, _| if x > 104.0 * 32.0 + 16.0 { 90.0 } else { 120.0 }, None).unwrap();
        assert!(east.tiles > 0 && east.tiles < shore.tiles);
        lakes.tile_map[101 * 256 + 104] = 2;
        assert_eq!(lake_shore(&lakes, 1, 100.0, &|_, _| 90.0, None).unwrap().tiles, 64 - 16 - 1);
        assert!(lake_shore(&lake_over(100, 103, 100, 103, 100.0), 1, 100.0, &|_, _| 90.0, Some(95.0)).is_none());
    }

    #[test]
    fn the_shores_sheet_is_16_ft_cells_dry_from_the_lake_to_the_reach() {
        let lakes = lake_over(100, 100, 100, 100, 50.0);
        let shore = lake_shore(&lakes, 1, 50.0, &|_, _| 40.0, None).unwrap();
        assert_eq!(shore.indices.len() / 6, shore.tiles * 4);
        for v in 0..shore.positions.len() / 3 {
            let (x, y, z) = (shore.positions[v * 3] as f64, shore.positions[v * 3 + 1], -shore.positions[v * 3 + 2] as f64);
            assert_eq!(y, 50.0);
            let ex = (3200.0 - x).max(0.0).max(x - 3232.0);
            let ez = (3200.0 - z).max(0.0).max(z - 3232.0);
            assert!((shore.dry[v] as f64 - (ex.hypot(ez) / 64.0).min(1.0)).abs() < 1e-6);
        }
        assert!(shore.dry.contains(&0.0) && shore.dry.contains(&1.0));
        assert!(build_lake_sheets(&lakes, Some(&|_, _| 40.0), None)[0].shore.is_some());
        assert!(build_lake_sheets(&lakes, None, None)[0].shore.is_none());
    }
}
