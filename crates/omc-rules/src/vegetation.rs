//! Community Patch 4's vegetation (OpenMTM2 `src/game/vegetation.js`, `src/worker/cp4-world.js` `buildVegetation`,
//! `sceneTurn`; docs/CP4_EXE_ANALYSIS.md 3; VISUALS.md "Vegetation"): how far each species is drawn as its model and
//! as its far card, how much grass is kept, which trees the scenery detail keeps, and the .VEG's instances by species
//! as the drawing takes them. Pure: omc-render's `vegetation` draws them.

use openphotex::mtm::veg::{veg_clump_at, veg_tree_at, Veg, VegSpecies};

pub const VEG_KIND_TREE: u8 = 0;
pub const VEG_KIND_GRASS: u8 = 1;
/// SPEC flags as the engine reads them: 0x04 a separate far-card band (a crossfade), 0x08 no far card.
pub const VEG_CROSSFADE: u8 = 0x04;
pub const VEG_NO_FAR_CARD: u8 = 0x08;
/// SPEC flags as Traxx 1.7 writes them, which the engine was not seen reading: shadows, the port's own.
pub const VEG_CAST_SHADOW: u8 = 0x01;
pub const VEG_FAR_SHADOW: u8 = 0x02;

/// The engine's defaults (`VEG_DEFAULTS`): model fade and far-card band 900..1000 ft, grass 1000 ft, `vegLodScale`
/// and `vegGrassDensity` 100 %.
pub const VEG_FADE_START_FT: f64 = 900.0;
pub const VEG_FADE_END_FT: f64 = 1000.0;
pub const VEG_GRASS_FT: f64 = 1000.0;
pub const VEG_LOD_SCALE: f64 = 100.0;
pub const VEG_GRASS_DENSITY: f64 = 100.0;
/// Distances are capped here after the scale.
const MOST_FT: f64 = 60000.0;

fn scaled(ft: f64, lod_scale: f64) -> f64 {
    MOST_FT.min(ft * lod_scale.clamp(10.0, 1000.0) / 100.0)
}

/// A band `[in0, in1, out0, out1]`: shown fully from in1 to out0, fading in over in0..in1 and out over out0..out1.
pub type Band = [f64; 4];

/// How a species is drawn by distance (`vegDistances`): its model's band and its card's, None where there is no far
/// card. The SPEC's own distances are not read by OpenPhotex's TS (the JS reads fields it does not have), so the
/// engine's defaults stand, as in OpenMTM2.
pub fn veg_distances(species: &VegSpecies, lod_scale: f64, has_card: bool) -> (Band, Option<Band>) {
    if species.kind == VEG_KIND_GRASS {
        let d = scaled(VEG_GRASS_FT, lod_scale);
        return ([0.0, 0.0, d * 0.75, d], None);
    }
    let (a, b) = (scaled(VEG_FADE_START_FT, lod_scale), scaled(VEG_FADE_END_FT, lod_scale));
    let carded = has_card && species.flags & VEG_NO_FAR_CARD == 0 && !species.far_model.is_empty();
    if !carded {
        return ([0.0, 0.0, f64::INFINITY, f64::INFINITY], None);
    }
    if species.flags & VEG_CROSSFADE != 0 {
        return ([0.0, 0.0, a, b], Some([a, b, f64::INFINITY, f64::INFINITY]));
    }
    let x = ((a + b) / 2.0).floor();
    ([0.0, 0.0, x + 1.0, x + 1.0], Some([x, x, f64::INFINITY, f64::INFINITY]))
}

/// How much a band shows at `dist_ft`, 0 to 1 (`bandShare`).
pub fn band_share(band: Band, dist_ft: f64) -> f64 {
    let [in0, in1, out0, out1] = band;
    let rise = if in1 > in0 { ((dist_ft - in0) / (in1 - in0)).clamp(0.0, 1.0) } else if dist_ft >= in0 { 1.0 } else { 0.0 };
    let fall = if out1 > out0 { 1.0 - ((dist_ft - out0) / (out1 - out0)).clamp(0.0, 1.0) } else if dist_ft < out0 { 1.0 } else { 0.0 };
    rise * fall
}

/// How many of a grass tile's `count` clumps `vegGrassDensity` keeps (`grassKept`).
pub fn grass_kept(count: u32, density: f64) -> u32 {
    (count as f64 * density.clamp(1.0, 100.0) / 100.0).ceil() as u32
}

/// Whether a tree of detail `tier` is drawn and collides at the scenery `detail` (`treeShown`).
pub fn tree_shown(tier: u8, detail: f64) -> bool {
    tier as f64 <= detail
}

/// Eight numbers an instance: scene x, y, z, the turn's matrix elements 0, 2, 8 and 10 (`sceneTurn`), the scale.
pub const VEG_PLACE_STRIDE: usize = 8;

fn push_place(list: &mut Vec<f32>, x: f64, y: f64, z: f64, psi: f64, scale: f64) {
    let (c, s) = (psi.cos(), psi.sin());
    list.extend_from_slice(&[x as f32, y as f32, -z as f32, c as f32, s as f32, -s as f32, c as f32, scale as f32]);
}

/// One species as the drawing takes it (`buildVegetation`'s `species`).
#[derive(Debug, Clone, PartialEq)]
pub struct VegSpeciesDraw {
    pub index: usize,
    pub grass: bool,
    /// Its model and far card, as the build's models key them.
    pub model: String,
    pub card: Option<String>,
    pub model_band: Band,
    pub card_band: Option<Band>,
    pub cast_shadow: bool,
    pub card_shadow: bool,
    /// `VEG_PLACE_STRIDE` numbers an instance.
    pub place: Vec<f32>,
}

/// The .VEG's species as the drawing takes them (`buildVegetation`): trees above the scenery `detail` left out, grass
/// only with `grass`, thinned per tile by `grass_density`. `has_model(name)` says whether a model could be read (a far
/// card that is missing is not drawn); `title_of` names a model as the build keys it.
pub fn build_vegetation(veg: &Veg, detail: f64, grass: bool, grass_density: f64, lod_scale: f64, has_model: &dyn Fn(&str) -> bool, title_of: &dyn Fn(&str) -> String) -> Vec<VegSpeciesDraw> {
    let mut places: Vec<Vec<f32>> = vec![Vec::new(); veg.species.len()];
    let t = &veg.trees;
    for i in 0..t.count as usize {
        let s = t.species[i] as usize;
        let Some(spec) = veg.species.get(s) else { continue };
        if spec.kind != VEG_KIND_TREE || !tree_shown(t.tier[i], detail) {
            continue;
        }
        let at = veg_tree_at(t, i);
        push_place(&mut places[s], at.x, at.y, at.z, at.heading_turns * 2.0 * std::f64::consts::PI, at.scale);
    }
    let c = &veg.clumps;
    if grass {
        for tile in &c.tiles {
            let kept = grass_kept(tile.count, grass_density);
            for i in tile.first..(tile.first + kept).min(c.count) {
                let i = i as usize;
                let s = c.species[i] as usize;
                let Some(spec) = veg.species.get(s) else { continue };
                if spec.kind != VEG_KIND_GRASS {
                    continue;
                }
                let at = veg_clump_at(c, tile, i);
                push_place(&mut places[s], at.x, at.y, at.z, at.heading_turns * 2.0 * std::f64::consts::PI, at.scale);
            }
        }
    }
    let mut out = Vec::new();
    for (index, (spec, place)) in veg.species.iter().zip(places).enumerate() {
        if place.is_empty() || spec.model.is_empty() || !has_model(&spec.model) {
            continue;
        }
        let card = (spec.kind == VEG_KIND_TREE && spec.flags & VEG_NO_FAR_CARD == 0 && !spec.far_model.is_empty() && has_model(&spec.far_model)).then(|| spec.far_model.clone());
        let (model_band, card_band) = veg_distances(spec, lod_scale, card.is_some());
        out.push(VegSpeciesDraw {
            index,
            grass: spec.kind == VEG_KIND_GRASS,
            model: title_of(&spec.model),
            card: card.filter(|_| card_band.is_some()).map(|c| title_of(&c)),
            model_band,
            card_band,
            cast_shadow: spec.flags & VEG_CAST_SHADOW != 0,
            card_shadow: spec.flags & VEG_FAR_SHADOW != 0,
            place,
        });
    }
    out
}

/// A tree's trunk cylinder (collide 1) before the tree's scale (`trunkOf`, docs/CP4_EXE_ANALYSIS.md 3): its width,
/// height and base, feet. `trunk_diameter` is in 1/64 ft and `trunk_height` in 1/16 ft (0 derives them); `bounds` the
/// model's extents (game frame), `positions` its vertices (x, y, z; the z mirror changes no spread).
pub fn trunk_of(species: &VegSpecies, bounds: ([f64; 3], [f64; 3]), positions: &[f32]) -> (f64, f64, f64) {
    let (min, max) = bounds;
    let radius = (max[0] - min[0]).max(max[2] - min[2]) / 2.0;
    let tall = max[1] - min[1];
    let width = if species.trunk_diameter != 0 {
        species.trunk_diameter as f64 / 64.0
    } else {
        // Refined from the vertices within 5 ft of the base: 65 % of their spread across, when more than two are there.
        let (mut n, mut x0, mut x1, mut z0, mut z1) = (0, f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
        for p in positions.as_chunks::<3>().0 {
            if p[1] as f64 > min[1] + 5.0 {
                continue;
            }
            n += 1;
            x0 = x0.min(p[0] as f64);
            x1 = x1.max(p[0] as f64);
            z0 = z0.min(p[2] as f64);
            z1 = z1.max(p[2] as f64);
        }
        if n > 2 {
            0.65 * (x1 - x0).max(z1 - z0)
        } else {
            radius * 0.3
        }
    };
    // CP4 2.0.52.4 (CP4_ENGINE_UPDATES.md 7.1): the height, authored or 30 % of the model's, clamped to 6 ft .. the model's.
    let height = tall.min(6f64.max(if species.trunk_height != 0 { species.trunk_height as f64 / 16.0 } else { tall * 0.3 }));
    (width, height, min[1])
}

/// A model as the walls take it: its extents (min, max; game frame) and its vertices.
pub type VegModel = (([f64; 3], [f64; 3]), Vec<f32>);

/// A tree the trucks run into, as the simulation's static walls take it: an upright box, game feet.
#[derive(Debug, Clone, PartialEq)]
pub struct VegWall {
    pub pos: [f64; 3],
    /// Width, height, length.
    pub size: [f64; 3],
    pub psi: f64,
}

/// The trees the trucks run into (`vegetationWalls`, docs/CP4_EXE_ANALYSIS.md 3): collide 1 the trunk, collide 2 the
/// model's bounds, each times the tree's scale. The trunk's cylinder stands as the upright square box whose side is its
/// width: the simulation has no cylinder against a truck. Trees above the scenery `detail` do not collide; grass never
/// does. `model_of(name)` gives a model's extents (game frame) and vertices, or None.
pub fn vegetation_walls(veg: &Veg, model_of: &dyn Fn(&str) -> Option<VegModel>, detail: f64) -> Vec<VegWall> {
    let t = &veg.trees;
    if t.count == 0 {
        return Vec::new();
    }
    // Per species: width, length, height, base, centre across (x, z).
    let shapes: Vec<Option<[f64; 6]>> = veg
        .species
        .iter()
        .map(|spec| {
            if spec.kind != VEG_KIND_TREE || spec.collide == 0 || spec.model.is_empty() {
                return None;
            }
            let (bounds, positions) = model_of(&spec.model)?;
            if spec.collide == 1 {
                let (w, h, base) = trunk_of(spec, bounds, &positions);
                return Some([w, w, h, base, 0.0, 0.0]);
            }
            let (min, max) = bounds;
            Some([max[0] - min[0], max[2] - min[2], max[1] - min[1], min[1], (max[0] + min[0]) / 2.0, (max[2] + min[2]) / 2.0])
        })
        .collect();
    let mut walls = Vec::new();
    for i in 0..t.count as usize {
        let Some(Some([w, l, h, base, cx, cz])) = shapes.get(t.species[i] as usize) else { continue };
        if !tree_shown(t.tier[i], detail) {
            continue;
        }
        let at = veg_tree_at(t, i);
        let (psi, s) = (at.heading_turns * 2.0 * std::f64::consts::PI, at.scale);
        // The model's centre across, turned with the tree (game R = [c 0 s; 0 1 0; -s 0 c]).
        let (c, sn) = (psi.cos(), psi.sin());
        let (ox, oz) = ((cx * c + cz * sn) * s, (-cx * sn + cz * c) * s);
        walls.push(VegWall { pos: [at.x + ox, at.y + (base + h / 2.0) * s, at.z + oz], size: [w * s, h * s, l * s], psi });
    }
    walls
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(flags: u8, far: &str) -> VegSpecies {
        VegSpecies { model: "PINE.BIN".into(), far_model: far.into(), kind: VEG_KIND_TREE, flags, ..Default::default() }
    }

    /// tests/cp4-world.test.mjs's distance rules (game/vegetation.js `vegDistances`, `bandShare`, `grassKept`).
    #[test]
    fn the_engines_distances() {
        let (m, c) = veg_distances(&tree(0, "F.BIN"), 100.0, true);
        assert_eq!(m, [0.0, 0.0, 951.0, 951.0]);
        assert_eq!(c, Some([950.0, 950.0, f64::INFINITY, f64::INFINITY]));
        let (m, c) = veg_distances(&tree(VEG_CROSSFADE, "F.BIN"), 100.0, true);
        assert_eq!(m, [0.0, 0.0, 900.0, 1000.0]);
        assert_eq!(c, Some([900.0, 1000.0, f64::INFINITY, f64::INFINITY]));
        assert_eq!(veg_distances(&tree(VEG_NO_FAR_CARD, "F.BIN"), 100.0, true).1, None);
        assert_eq!(veg_distances(&tree(0, ""), 100.0, true).0[2], f64::INFINITY);
        let grass = VegSpecies { kind: VEG_KIND_GRASS, ..tree(0, "") };
        assert_eq!(veg_distances(&grass, 100.0, true), ([0.0, 0.0, 750.0, 1000.0], None));
        assert_eq!(band_share([0.0, 0.0, 900.0, 1000.0], 950.0), 0.5);
        assert_eq!(band_share([950.0, 950.0, f64::INFINITY, f64::INFINITY], 949.0), 0.0);
        assert_eq!(band_share([950.0, 950.0, f64::INFINITY, f64::INFINITY], 950.0), 1.0);
        assert_eq!(grass_kept(10, 100.0), 10);
        assert_eq!(grass_kept(10, 15.0), 2);
        assert!(tree_shown(1, 2.0) && !tree_shown(2, 1.0));
    }
    fn sample_veg() -> Veg {
        use openphotex::mtm::veg::{parse_mtm2_veg, write_mtm2_veg, VegClumps, VegGrassTile, VegTrees, VegWrite};
        let sp = |model: &str, far: &str, kind: u8, collide: u8, flags: u8, td: u16, th: u16| VegSpecies { model: model.into(), far_model: far.into(), kind, collide, flags, trunk_diameter: td, trunk_height: th, ..Default::default() };
        let w = VegWrite {
            species: vec![sp("PINE.BIN", "PINEF.BIN", 0, 1, 1, 0, 0), sp("TUFT.BIN", "", 1, 0, 0, 0, 0), sp("ROCK.BIN", "", 0, 2, VEG_NO_FAR_CARD, 128, 160)],
            trees: VegTrees {
                count: 3,
                position: vec![256 * 100, 256 * 10, 256 * 200, 256 * 300, 0, 256 * 400, 256 * 50, 0, 256 * 60],
                species: vec![0, 0, 2],
                heading: vec![16384, 0, 0],
                scale: vec![8192, 4096, 4096],
                tint: vec![0; 3],
                tier: vec![0, 2, 1],
            },
            clumps: VegClumps { count: 4, tiles: vec![VegGrassTile { tx: 1, tz: 2, first: 0, count: 4 }], species: vec![1; 4], offset: vec![8, 16, 0, 0, 0, 0, 0, 0], y: vec![256 * 3, 0, 0, 0], heading: vec![0; 4], scale: vec![48, 0, 0, 0], tint: vec![0; 4] },
            rule: None,
            info: None,
        };
        parse_mtm2_veg(&write_mtm2_veg(&w, None).unwrap()).unwrap()
    }

    /// tests/cp4-world.test.mjs's trunk and wall cases (game/vegetation.js `trunkOf`, worker/cp4-world.js `vegetationWalls`).
    #[test]
    fn trunks_and_walls() {
        let none = VegSpecies::default();
        // A 20 ft wide, 40 ft tall tree: three vertices within 5 ft of the base beside the corners.
        let tree = vec![-10.0, 0.0, -10.0, 10.0, 40.0, 10.0, -1.0, 1.0, 0.0, 1.0, 2.0, 0.0, 0.0, 3.0, 1.0];
        let (w, h, _) = trunk_of(&none, ([-10.0, 0.0, -10.0], [10.0, 40.0, 10.0]), &tree);
        assert!((w - 0.65 * 11.0).abs() < 1e-9);
        assert_eq!(h, 12.0);
        let bare = ([-10.0, 0.0, -10.0], [10.0, 10.0, 10.0]);
        assert_eq!(trunk_of(&none, bare, &[]).0, 3.0, "no vertices near the base: 30 % of the radius");
        assert_eq!(trunk_of(&none, bare, &[]).1, 6.0, "at least 6 ft");
        assert_eq!(trunk_of(&none, ([0.0; 3], [1.0, 4.0, 1.0]), &[]).1, 4.0, "at most the model's height");
        let authored = VegSpecies { trunk_diameter: 128, trunk_height: 160, ..Default::default() };
        assert_eq!(trunk_of(&authored, bare, &[]), (2.0, 10.0, 0.0));

        let veg = sample_veg();
        let model_of = |n: &str| match n {
            "PINE.BIN" => Some((([-10.0, 0.0, -10.0], [10.0, 40.0, 10.0]), Vec::new())),
            "ROCK.BIN" => Some((([-2.0, -1.0, -4.0], [6.0, 3.0, 4.0]), vec![-2.0, -1.0, -4.0, 6.0, 3.0, 4.0])),
            _ => None,
        };
        let walls = vegetation_walls(&veg, &model_of, 1.0);
        assert_eq!(walls.len(), 2);
        // Traxx's writer keeps the trees sorted by tile: the rock comes first.
        let (rock, pine) = (&walls[0], &walls[1]);
        assert_eq!(pine.size, [6.0, 24.0, 6.0]);
        assert_eq!(pine.pos, [100.0, 22.0, 200.0]);
        assert_eq!(pine.psi, std::f64::consts::PI / 2.0);
        assert_eq!(rock.size, [8.0, 4.0, 8.0]);
        assert_eq!(rock.pos, [52.0, 1.0, 60.0]);
        assert_eq!(vegetation_walls(&veg, &model_of, 2.0).len(), 3);
    }
}
