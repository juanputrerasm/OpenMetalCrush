//! Ports `src/evo/vegetation.ts`: 4x4 Evolution's shade (.RTD), shadow overlay (.SDW), grass table and generated
//! trees, as 4x4 Evolution 2 builds them (OpenMTM2 docs/EVO2_EXE_ANALYSIS.md 2 and 3).
//!
//! .RTD is a 1024 x 1024 bitmask, one bit per 8 ft square (bit x8 + z8 * 1024, least significant first): shade.
//! .SDW is 256 x 256 u16 words, per cell an index into the whole .TEX list, or 0x8000 for none. The grass table's
//! offsets come from the Watcom rand() seeded with 873; trees for a level without a .VEG are random points kept by
//! the cell's vegetation class and the .VEG spacing.

// The port keeps the TS's comparisons as written: `!(a < b)` is not `a >= b` with NaN.
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use super::veg::{EvoTree, EVO_TREES_PER_SECTOR, EVO_TREE_SECTORS, EVO_TREE_SECTOR_FT};
use serde::Serialize;

pub const EVO_RTD_SIZE: usize = 1024;
pub const EVO_RTD_BYTES: usize = EVO_RTD_SIZE * EVO_RTD_SIZE / 8;
pub const EVO_RTD_CELL_FT: f64 = 8.0;
/// The terrain's vertex light in shade (0x664684).
pub const EVO_SHADE_LIGHT: f64 = 0.35;
pub const EVO_SDW_NONE: u16 = 0x8000;
pub const EVO_SDW_KEEP: u16 = 0x4000;

/// The shade map of a .RTD, or `None` when it is not 131,072 bytes. `parseEvoRtd`.
pub fn parse_evo_rtd(bytes: &[u8]) -> Option<Vec<u8>> {
    (bytes.len() == EVO_RTD_BYTES).then(|| bytes.to_vec())
}

/// Whether (x, z), feet, is in shade; the map repeats with the world. `evoShadeAt`.
pub fn evo_shade_at(rtd: &[u8], x: f64, z: f64) -> bool {
    let cell = |v: f64| (crate::js::to_int32((v / EVO_RTD_CELL_FT).floor()) & (EVO_RTD_SIZE as i32 - 1)) as usize;
    let bit = cell(x) + cell(z) * EVO_RTD_SIZE;
    rtd.get(bit >> 3).is_some_and(|b| (b >> (bit & 7)) & 1 == 1)
}

/// The shadow words of a .SDW, or `None` when it is not 256 x 256 words. `parseEvoSdw`.
pub fn parse_evo_sdw(bytes: &[u8]) -> Option<Vec<u16>> {
    (bytes.len() == 256 * 256 * 2).then(|| bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect())
}

/// The Watcom C library's rand() (0x60fa5c): next = next * 1103515245 + 12345, the high 15 bits. `evoRand`.
#[derive(Clone, Debug)]
pub struct EvoRand(u32);

impl EvoRand {
    pub fn new(seed: u32) -> Self {
        Self(seed)
    }
    /// The next value, 0..32767.
    pub fn next_value(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(1103515245).wrapping_add(12345);
        (self.0 >> 16) & 0x7fff
    }
}

/// The seed the game gives rand() before drawing the grass table (0x469b20).
pub const EVO_GRASS_SEED: u32 = 873;
pub const EVO_GRASS_TUFTS: usize = 2048;

/// The 2,048-tuft table: per tuft its offset in the cell (ft), half-size (ft) and slot (0..3). `EvoGrassPattern`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct EvoGrassPattern {
    pub x: Vec<f32>,
    pub z: Vec<f32>,
    pub size: Vec<f32>,
    pub slot: Vec<u8>,
}

/// A .VEG grass size (`vegMinSize`, `vegMaxSize`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GrassSize {
    pub min: f64,
    pub max: f64,
}

/// The tuft table. Offsets are the game's; slots and sizes are redrawn from `veg_sizes` with `seed` (the game
/// redraws them unseeded). Without sizes they stay the first pass's, uniform [2, 4]. `evoGrassPattern`.
pub fn evo_grass_pattern(veg_sizes: &[GrassSize], seed: u32) -> EvoGrassPattern {
    let mut out = EvoGrassPattern {
        x: vec![0.0; EVO_GRASS_TUFTS],
        z: vec![0.0; EVO_GRASS_TUFTS],
        size: vec![0.0; EVO_GRASS_TUFTS],
        slot: vec![0; EVO_GRASS_TUFTS],
    };
    // The game's loops: 32 tufts, then 8 cell columns, then 8 cell rows, tuft-major.
    let order = || (0..32).flat_map(|t| (0..8).flat_map(move |j| (0..8).map(move |k| t + 32 * k + 256 * j)));
    let mut rand = EvoRand::new(EVO_GRASS_SEED);
    for i in order() {
        out.x[i] = (rand.next_value() as f64 * 32.0 / 32767.0) as f32;
        out.z[i] = (rand.next_value() as f64 * 32.0 / 32767.0) as f32;
        out.size[i] = (rand.next_value() as f64 * 2.0 / 32767.0 + 2.0) as f32;
        out.slot[i] = (rand.next_value() & 3) as u8;
    }
    if !veg_sizes.is_empty() {
        let mut again = EvoRand::new(seed);
        for i in order() {
            let slot = (again.next_value() & 3) as usize;
            let s = veg_sizes.get(slot).unwrap_or(&veg_sizes[0]);
            out.slot[i] = slot as u8;
            out.size[i] = ((s.max - s.min) * again.next_value() as f64 / 32767.0 + s.min) as f32;
        }
    }
    out
}

/// Tufts a cell of vegetation class `veg_class` draws (0x470f40). `evoGrassCount`.
pub fn evo_grass_count(veg_class: u32, high_detail: bool) -> u32 {
    if veg_class == 0 {
        return 0;
    }
    let n = 1u32 << veg_class.min(31);
    if high_detail { (n.saturating_mul(4)).min(32) } else { n }
}

/// The pattern index of tuft `t` of the cell (cx, cz), 32 ft cells. `evoGrassIndex`.
pub fn evo_grass_index(t: usize, cx: i64, cz: i64) -> usize {
    t + 32 * (cx & 7) as usize + 256 * (cz & 7) as usize
}

/// What the tree generator reads of a level. `EvoTreeFieldInput`.
pub trait EvoTreeField {
    /// Ground height at a world point, ft.
    fn height_at(&self, x: f64, z: f64) -> f64;
    /// The vegetation class (0..3) of the terrain cell under a point.
    fn veg_class_at(&self, x: f64, z: f64) -> f64;
    /// Whether a point lies inside a level object's box (the game widens each by 20 ft).
    fn blocked(&self, _x: f64, _z: f64) -> bool {
        false
    }
}

/// The .VEG values the generator takes (or the game's defaults). The rest of `EvoTreeFieldInput`.
#[derive(Clone, Debug, PartialEq)]
pub struct EvoTreeFieldValues {
    pub water_level_ft: Option<f64>,
    pub max_trees: f64,
    pub tree_line: f64,
    /// sparse, medium, dense.
    pub min_distance_squared: super::veg::EvoMinDistanceSquared,
    /// treeBiasY per slot.
    pub bias_y: Vec<f64>,
}

/// Trees generated for a level without a .VEG, in sector order like a .VEG's (0x467be0). `evoGenerateTrees`.
pub fn evo_generate_trees(field: &dyn EvoTreeField, values: &EvoTreeFieldValues, seed: u32) -> Vec<EvoTree> {
    let mut rand = EvoRand::new(seed);
    let mut sectors: Vec<Vec<(f64, f64, f64, f64)>> = vec![Vec::new(); EVO_TREE_SECTORS * EVO_TREE_SECTORS];
    let m = &values.min_distance_squared;
    let spacing = [0.0, m.sparse, m.medium, m.dense];
    let water = values.water_level_ft.unwrap_or(0.0);
    let world = EVO_TREE_SECTORS as f64 * EVO_TREE_SECTOR_FT;
    let mut k = 0.0;
    while k < values.max_trees {
        k += 1.0;
        let x = rand.next_value() as f64 * 8191.0 / 32767.0;
        let z = rand.next_value() as f64 * 8191.0 / 32767.0;
        let h = field.height_at(x, z);
        if !(h < values.tree_line) {
            continue;
        }
        let cls = field.veg_class_at(x, z);
        if !(cls > 0.0) || h < water + 1.0 || field.blocked(x, z) {
            continue;
        }
        let min2 = if cls.fract() == 0.0 && cls < 4.0 { spacing[cls as usize] } else { 0.0 };
        if !(min2 > 0.0) {
            continue;
        }
        let sector_of = |v: f64| ((v / world * EVO_TREE_SECTORS as f64).floor() as usize).min(EVO_TREE_SECTORS - 1);
        let list = &mut sectors[sector_of(x) + sector_of(z) * EVO_TREE_SECTORS];
        if list.len() >= EVO_TREES_PER_SECTOR {
            continue;
        }
        if list.iter().any(|t| (z - t.2) * (z - t.2) + (x - t.0) * (x - t.0) < min2) {
            continue;
        }
        let bias = values.bias_y.get(list.len() & 3).copied().unwrap_or(0.0);
        let y = (0.0 - bias) * rand.next_value() as f64 / 32767.0 + bias + h;
        list.push((x, y, z, (rand.next_value() & 0xff) as f64));
    }
    sectors
        .iter()
        .enumerate()
        .flat_map(|(sector, list)| {
            list.iter().enumerate().map(move |(index, t)| EvoTree { x: t.0, y: t.1, z: t.2, value: t.3, sector, index })
        })
        .collect()
}
