//! 4x4 Evolution's grass (OpenMTM2 `src/render/evo-grass.js` `refill`, `updateEvoGrass`; docs/EVO2_EXE_ANALYSIS.md
//! 2.4), the part that is pure: which tufts the cells around the camera draw, where, how large and how lit. The
//! drawing is omc-render `evo_grass`.
//!
//! Each terrain cell whose texture has vegetation class c > 0 draws 1 << c tufts from the level's pattern (OpenPhotex
//! `evo_grass_pattern`): at the cell's corner plus the tuft's offset, a quad facing the camera with half-size the tuft's
//! size, centred `vegBias * size * 0.5` under the ground, from the grass texture's quadrant of the tuft's slot. A tuft
//! under the water is not drawn. A truck presses the tufts under it down to `ground + vegBias * size * 0.25`. The port
//! draws a square of cells around the camera, as many each way as the Evo grass slider asks (`GRASS_RADII`).

use openphotex::evo::vegetation::{evo_shade_at, EVO_SHADE_LIGHT};

/// A terrain cell's side, feet.
pub const CELL_FT: f64 = 32.0;
/// The Evo grass slider: how many cells each way around the camera, by level (`options_lists::grass_level`); 0 none.
pub const GRASS_RADII: [u32; 5] = [0, 8, 16, 24, 32];
/// The most trucks that press the grass (`PRESSERS`).
pub const PRESSERS: usize = 16;
/// The quadrant UVs inside a slot (0x6356fc, 0x635700): an inset of 1/128 from each edge.
pub const UV_LO: f32 = 0.0078125;
pub const UV_HI: f32 = 0.4921875;

/// A level's grass as the track build hands it (worker/evo-track-build.js `grass`, less the texture).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GrassField {
    /// The pattern's 2048 tufts: offset in the cell (ft), half-size (ft), slot (0..3).
    pub x: Vec<f32>,
    pub z: Vec<f32>,
    pub size: Vec<f32>,
    pub slot: Vec<u8>,
    /// Each slot's `vegBias`.
    pub bias: [f32; 4],
    /// Each of the 256 x 256 cells' vegetation class (row-major, z then x).
    pub veg_class: Vec<u8>,
    pub water_level_ft: Option<f64>,
    /// The shade map (.RTD), so a tuft in the painted shade is as dark as the ground under it.
    pub rtd: Option<Vec<u8>>,
}

/// One tuft as drawn: its centre (game feet, y up), half-size, how far a truck presses it down (negative), its slot's
/// quadrant and the ground's light under it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tuft {
    pub pos: [f32; 3],
    pub size: f32,
    pub drop: f32,
    pub slot: u8,
    pub shade: f32,
}

/// How many tufts the mesh holds at `radius` cells each way (`CAPACITY`).
pub fn capacity(radius: u32) -> usize {
    (2 * radius as usize + 1).pow(2) * 32
}

/// The cell the camera is over, game feet (`updateEvoGrass`).
pub fn camera_cell(x: f64, z: f64) -> (i64, i64) {
    ((x / CELL_FT).floor() as i64, (z / CELL_FT).floor() as i64)
}

/// The tufts of the cells around cell (cx, cz), `radius` each way (`refill`), into `out`. `height(x, z)` is the bare
/// terrain's height (mtm2Sim.terrainHeightAt).
pub fn refill(field: &GrassField, cx: i64, cz: i64, radius: u32, height: &dyn Fn(f64, f64) -> f64, out: &mut Vec<Tuft>) {
    out.clear();
    let cap = capacity(radius);
    let r = radius as i64;
    for dz in -r..=r {
        for dx in -r..=r {
            let (gx, gz) = (cx + dx, cz + dz);
            let (x0, z0) = (gx as f64 * CELL_FT, gz as f64 * CELL_FT);
            let c = field.veg_class.get((((gz & 255) << 8) | (gx & 255)) as usize).copied().unwrap_or(0);
            if c == 0 {
                continue;
            }
            let count = 1usize << c.min(31);
            for t in 0..count {
                if out.len() >= cap {
                    break;
                }
                let i = t + 32 * (gx & 7) as usize + 256 * (gz & 7) as usize;
                let (Some(&ox), Some(&oz)) = (field.x.get(i), field.z.get(i)) else { continue };
                let (x, z) = (x0 + ox as f64, z0 + oz as f64);
                let size = field.size[i];
                let slot = field.slot[i];
                let bias = field.bias.get(slot as usize).copied().unwrap_or(0.0) as f64;
                let ground = height(x, z);
                let y = ground - bias * size as f64 * 0.5;
                // Kept only over the water (`!(y > waterLevelFt)`: NaN is under it).
                if field.water_level_ft.is_some_and(|w| y.partial_cmp(&w) != Some(std::cmp::Ordering::Greater)) {
                    continue;
                }
                // Pressed, the tuft's centre is at ground + bias * size * 0.25.
                let drop = ground + bias * size as f64 * 0.25 - y;
                // The light of the ground there (worker/evo-track-build.js shades the terrain by the same map).
                let shade = if field.rtd.as_ref().is_some_and(|m| evo_shade_at(m, x, z)) { EVO_SHADE_LIGHT } else { 1.0 };
                out.push(Tuft { pos: [x as f32, y as f32, z as f32], size, drop: drop as f32, slot, shade: shade as f32 });
            }
        }
    }
}

/// The trucks pressing the grass (`grassPressers`): game x, z and reach each, at most `PRESSERS`, the rest 0.
pub fn pressers(trucks: &[[f64; 3]]) -> [[f32; 4]; PRESSERS] {
    let mut out = [[0.0f32; 4]; PRESSERS];
    for (o, t) in out.iter_mut().zip(trucks) {
        *o = [t[0] as f32, t[1] as f32, t[2] as f32, 0.0];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field() -> GrassField {
        let mut veg_class = vec![0u8; 65536];
        // Cell (1, 2) of class 2: four tufts.
        veg_class[(2 << 8) | 1] = 2;
        GrassField {
            x: (0..2048).map(|i| (i % 32) as f32).collect(),
            z: vec![5.0; 2048],
            size: vec![2.0; 2048],
            slot: (0..2048).map(|i| (i % 4) as u8).collect(),
            bias: [-1.0, 0.0, 1.0, 2.0],
            veg_class,
            water_level_ft: None,
            rtd: None,
        }
    }

    #[test]
    fn a_cell_draws_one_tuft_per_power_of_its_class_biased_from_the_ground() {
        let mut out = Vec::new();
        refill(&field(), 1, 2, 1, &|_, _| 10.0, &mut out);
        assert_eq!(out.len(), 4);
        // Tuft t of cell (1, 2) is pattern entry t + 32 * 1 + 256 * 2.
        let t0 = out[0];
        assert_eq!(t0.pos, [32.0 + (544 % 32) as f32, 10.0 + 2.0 * 0.5, 64.0 + 5.0]);
        assert_eq!(t0.slot, 0);
        // Pressed to ground + bias * size * 0.25.
        assert!((t0.pos[1] + t0.drop - (10.0 - 0.5)).abs() < 1e-6);
        assert_eq!(t0.shade, 1.0);
        // Out of reach, nothing.
        refill(&field(), 10, 10, 1, &|_, _| 10.0, &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn a_tuft_under_the_water_is_not_drawn_and_the_cells_wrap() {
        let mut f = field();
        f.water_level_ft = Some(10.5);
        let mut out = Vec::new();
        refill(&f, 1, 2, 0, &|_, _| 10.0, &mut out);
        // Slot 0 (bias -1) stands at 11, slot 1 at 10, slot 2 at 9, slot 3 at 8.
        assert_eq!(out.len(), 1);
        f.water_level_ft = None;
        refill(&f, 257, 258, 0, &|_, _| 0.0, &mut out);
        assert_eq!(out.len(), 4);
        assert_eq!(out[0].pos[0], 257.0 * 32.0);
        assert_eq!(capacity(16), 33 * 33 * 32);
        assert_eq!(camera_cell(-1.0, 65.0), (-1, 2));
    }
}
