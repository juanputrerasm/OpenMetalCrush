//! Ports `src/evo/veg.ts`: the 4x4 Evolution 2 .VEG (v6) vegetation record, its 256 `treeGrid` blocks (one per
//! 512 ft sector of a 16 x 16 grid) and the tree yaw and model slot rules (4x42.exe 0x468910, 0x4660b0).

use super::text::{evo_numbers, float_or_zero as float, int_or_zero as int, split_evo_lines};
use crate::text::js_trim;
use serde::Serialize;

/// One tree placement, Evo world units. `value` is its yaw in 1/256 turns; `sector` its 512 ft sector (x
/// `sector % 16`, z `sector >> 4`), `index` its place in that block. `EvoTree`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct EvoTree {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub value: f64,
    pub sector: usize,
    pub index: usize,
}

pub const EVO_TREE_SECTORS: usize = 16;
pub const EVO_TREES_PER_SECTOR: usize = 100;
pub const EVO_TREE_SECTOR_FT: f64 = 512.0;

/// A tree's yaw, radians, from its stored byte (byte * pi / 128). `evoTreeYaw`.
pub fn evo_tree_yaw(value: f64) -> f64 {
    (crate::js::to_int32(value) & 0xff) as f64 * (std::f64::consts::PI / 128.0)
}

/// A tree's model slot (0..3): its index in its sector's list, low two bits. `evoTreeSlot`.
pub fn evo_tree_slot(index: usize) -> usize {
    index & 3
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct EvoMinDistanceSquared {
    pub dense: f64,
    pub medium: f64,
    pub sparse: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EvoTreeSize {
    pub size_x: f64,
    pub size_y: f64,
    pub bias_y: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct EvoVegSize {
    pub min: f64,
    pub max: f64,
    pub bias: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct EvoVegColor {
    pub min: f64,
    pub max: f64,
    pub scrub: f64,
}

/// A parsed .VEG. `EvoVeg`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EvoVeg {
    pub source_name: String,
    pub version: f64,
    pub max_trees: f64,
    pub tree_models: Vec<String>,
    pub tree_texture: Option<String>,
    pub tree_line: f64,
    pub min_distance_squared: EvoMinDistanceSquared,
    pub tree_sizes: Vec<EvoTreeSize>,
    /// Read and never used by the game.
    pub whack_trees: f64,
    pub grass_texture: Option<String>,
    pub veg_sizes: Vec<EvoVegSize>,
    pub color: Option<EvoVegColor>,
    pub trees: Vec<EvoTree>,
    pub grid_count: usize,
    pub warnings: Vec<String>,
}

const TREE_MODEL_SLOTS: usize = 4;

/// Parse a .VEG. `parseEvoVeg`.
pub fn parse_evo_veg(bytes: &[u8], source_name: &str) -> EvoVeg {
    let lines: Vec<String> = split_evo_lines(bytes).iter().map(|l| js_trim(l).to_string()).collect();
    let at = |i: usize| lines.get(i).map(String::as_str).unwrap_or("");
    let upper_or_none = |v: &str| Some(v.to_uppercase()).filter(|s| !s.is_empty());
    let mut veg = EvoVeg {
        source_name: source_name.into(),
        version: 6.0,
        max_trees: 0.0,
        tree_models: Vec::new(),
        tree_texture: None,
        tree_line: 0.0,
        min_distance_squared: EvoMinDistanceSquared::default(),
        tree_sizes: Vec::new(),
        whack_trees: 0.0,
        grass_texture: None,
        veg_sizes: Vec::new(),
        color: None,
        trees: Vec::new(),
        grid_count: 0,
        warnings: Vec::new(),
    };
    let mut i = 0;
    while i < lines.len() {
        let label = lines[i].as_str();
        if label == "treeGrid" {
            break;
        }
        let value = at(i + 1);
        match label {
            "Version" => {
                veg.version = int(value);
                i += 1;
            }
            "maxTrees" => {
                veg.max_trees = int(value);
                i += 1;
            }
            "treeModel" => {
                for m in 0..TREE_MODEL_SLOTS {
                    let name = at(i + 1 + m);
                    if !name.is_empty() {
                        veg.tree_models.push(name.to_uppercase());
                    }
                }
                i += TREE_MODEL_SLOTS;
            }
            "treeTex" => {
                veg.tree_texture = upper_or_none(value);
                i += 1;
            }
            "treeLine" => {
                veg.tree_line = float(value);
                i += 1;
            }
            "treeMinDist2 Dense" => {
                veg.min_distance_squared.dense = float(value);
                i += 1;
            }
            "treeMinDist2 Medium" => {
                veg.min_distance_squared.medium = float(value);
                i += 1;
            }
            "treeMinDist2 Sparse" => {
                veg.min_distance_squared.sparse = float(value);
                i += 1;
            }
            "treeSizeX,treeSizeY,treeBiasY" => {
                for m in 0..TREE_MODEL_SLOTS {
                    let t = evo_numbers(at(i + 1 + m));
                    if t.len() == 3 {
                        veg.tree_sizes.push(EvoTreeSize { size_x: t[0], size_y: t[1], bias_y: t[2] });
                    }
                }
                i += TREE_MODEL_SLOTS;
            }
            "whackTrees" => {
                veg.whack_trees = int(value);
                i += 1;
            }
            "grassTexture" => {
                veg.grass_texture = upper_or_none(value);
                i += 1;
            }
            "vegMinSize,vegMaxSize,vegBias" => {
                for m in 0..TREE_MODEL_SLOTS {
                    let t = evo_numbers(at(i + 1 + m));
                    if t.len() == 3 {
                        veg.veg_sizes.push(EvoVegSize { min: t[0], max: t[1], bias: t[2] });
                    }
                }
                i += TREE_MODEL_SLOTS;
            }
            "vegiColorMin,vegiColorMax,scrubColor" => {
                let t = evo_numbers(value);
                if t.len() == 3 {
                    veg.color = Some(EvoVegColor { min: t[0], max: t[1], scrub: t[2] });
                }
                i += 1;
            }
            _ => {}
        }
        i += 1;
    }
    while i < lines.len() {
        if lines[i] != "treeGrid" {
            i += 1;
            continue;
        }
        let count = int(at(i + 1));
        let sector = veg.grid_count;
        veg.grid_count += 1;
        if !(count >= 0.0 && count < (1u32 << 20) as f64) {
            let raw = lines.get(i + 1).map(String::as_str).unwrap_or("undefined");
            veg.warnings.push(format!("{source_name}: implausible treeGrid count {raw}"));
            break;
        }
        let count = count as usize;
        for t in 0..count {
            let r = evo_numbers(at(i + 2 + t));
            if r.len() != 4 {
                veg.warnings.push(format!("{source_name}: malformed tree record in grid {}", veg.grid_count));
                continue;
            }
            veg.trees.push(EvoTree { x: r[0], y: r[1], z: r[2], value: r[3], sector, index: t });
        }
        i += 2 + count;
    }
    veg
}
