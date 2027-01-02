//! A 4x4 Evolution 1 or 2 track, built into what a race draws and simulates: the same result `crate::track` gives for
//! an MTM2 track. Ports OpenMTM2 `src/worker/evo-track-build.js` (`buildEvoTrackRender`, `loadEvoLevel`, `loadEvoSky`,
//! `loadAiLines`, `collisionOf`, `steepFace`, `readGrid`).
//!
//! `WORLD\<track>.SIT` is the scene, `LEVELS\<track>.LVL` the terrain manifest (heights 1/32 ft, the tile grid, the
//! `.TEX` tile table, sky, water), `MODELS\*.SMF` the models, `DATA\<track>.VEG` Evo 2's trees, `AI\CLASSc\AI_cn<track>.TXT`
//! the recorded laps that say which part of the course is the lap. What the port decides where Evo's own rules are
//! not known (OpenMTM2's): eight trucks race, objects collide as the SIT says (rocks by their surface, authored boxes
//! as decks, the rest as boxes round their models, trees by their trunks, a boxed object the course runs through by
//! its surface), gates are at least 120 x 60 ft and face the way the course runs, the sky is MTM2's.
//!
//! Grass (the `.VEG`/`.LVL` grass texture, `evoGrassPattern` and each cell's vegetation class) and AI life's birds
//! are built here for omc-render `evo_grass` and `evo_life`. PHASE 5: the `.WAT` water animation; the HD weather sky
//! is Phase 5 as on MTM2 tracks.

use crate::art::{load_art_texture, ArtOptions};
use crate::cpr_road::along_course;
use crate::evo_models::{decode_smf_model, load_evo_model_textures, load_evo_texture, stem_upper};
use crate::level::LoadError;
use crate::palette::PaletteResolver;
use crate::pod_set::PodSet;
use crate::render_data::*;
use crate::sim_data::*;
use crate::terrain_mesh::{build_fine_terrain_mesh, build_terrain_atlas, build_terrain_mesh, FineTerrainInput, TerrainInput, TileImage};
use crate::track::{add_truck, link_model_textures, weather_sky_stem, BuildOptions, Clock, TrackBuild};
use crate::truck::build_trucks;
use openphotex::evo::ai_line::{lap_runs, match_evo_ai_line_name, parse_evo_ai_line, EvoAiLine};
use openphotex::evo::lte::EvoLite;
use openphotex::evo::lvl::{parse_evo_lvl, EvoLvl};
use openphotex::evo::script::parse_evo_script;
use openphotex::evo::sit::{parse_evo_sit, EvoSit, EvoSitBox};
use openphotex::evo::tex::parse_evo_tex;
use openphotex::evo::veg::{evo_tree_slot, evo_tree_yaw, parse_evo_veg, EvoMinDistanceSquared, EvoTree, EvoTreeSize, EvoVeg};
use openphotex::evo::vegetation::{evo_generate_trees, evo_grass_pattern, evo_shade_at, GrassSize, parse_evo_rtd, parse_evo_sdw, EvoTreeField, EvoTreeFieldValues, EVO_SDW_NONE, EVO_SHADE_LIGHT};
use openphotex::pod::pod_path_title;
use openphotex::texture::act::decode_act_palette;
use openphotex::texture::raw::{decode_raw_texture, raw_texture_side, DecodeRawTextureOptions, RawTextureFamily};
use openphotex_sim::evo::ground::{evo_smooth_heights, EVO_SUB};
use openphotex_sim::mtm2::math::euler_matrix;
use openphotex_sim::mtm2::world::checkpoints::{build_checkpoints, CheckpointBoxInput};
use openphotex_sim::mtm2::world::terrain::{create_terrain_ft, terrain_height_at};
use rayon::prelude::*;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

const GRID: usize = 256;
const MTM_SKY: &str = "CLOUDY2";
const OPEN_COURSE_GAP_FT: f64 = 1000.0;
const HEIGHT_DIVISOR: f64 = 32.0;
/// The .SIT version from which both games smooth the ground (`EVO_SMOOTH_SIT_VERSION`).
pub const EVO_SMOOTH_SIT_VERSION: f64 = 3.0;
const WATER_DIVISOR: f64 = 2.0;
const MAX_GRID: usize = 8;
const GRID_RIDE_FT: f64 = 6.0;
const CHECKPOINT_TYPE: f64 = 6.0;
const GATE_MIN_WIDTH_FT: f64 = 120.0;
const GATE_MIN_HEIGHT_FT: f64 = 60.0;
const GATE_MIN_LENGTH_FT: f64 = 32.0;
/// The trunk box of a tree that stands among the level's objects (Evo 1): its side in feet.
const TRUNK_FT: f64 = 2.0;
/// A tree's trunk as the game's collision box (`0x54ebf0`; docs/EVO2_EXE_ANALYSIS.md 2.5): the span of the model's
/// vertices less than this over its foot, feet; the share of that span it is wide and deep; the share of the tree's
/// height it is tall. The port keeps a trunk without a depth (a flat model) from being thinner than the last.
const TRUNK_LOW_FT: f64 = 5.0;
const TRUNK_WIDE: f64 = 0.65;
const TRUNK_TALL: f64 = 0.3;
const TRUNK_LEAST_FT: f64 = 0.2;
const DIRT: i32 = 200;
const COURSE_SAMPLE_FT: f64 = 8.0;
const ROCKS: i32 = 1200;
const TRUNK_HEIGHT_FT: f64 = 20.0;
const CARD_UV_INSET: f64 = 0.0078125;
const EVO2_TREE_MODELS: [&str; 2] = ["PINE80.SMF", "PINE100.SMF"];

fn is_checkpoint(b: &EvoSitBox) -> bool {
    b.source_class == "CCheckpoint" || b.box_type == Some(CHECKPOINT_TYPE)
}
fn is_facing(b: &EvoSitBox) -> bool {
    b.source_class == "CNonCollideFacing" || b.box_type == Some(8.0)
}
fn is_tree(name: &str) -> bool {
    let u = name.to_uppercase();
    ["TREE", "PINE", "PALM", "JUNGLE", "BUSH", "SHRUB", "PLANT"].iter().any(|k| u.contains(k))
}
/// A stable seed from a track's name (`seedOf`).
fn seed_of(name: &str) -> u32 {
    name.encode_utf16().fold(7u32, |h, ch| h.wrapping_mul(31).wrapping_add(ch as u32))
}
/// A model's file: the name's title, `.SMF` when it has no extension (`modelFile`).
fn model_file(name: &str) -> String {
    let t = pod_path_title(name);
    let has_ext = t.rfind('.').is_some_and(|i| i + 1 < t.len());
    if has_ext { t } else { format!("{t}.SMF") }
}

/// Track-specific SMF replacements in patch PODs are addressed explicitly by
/// game and track stem. Ordinary model names still resolve to the track's home
/// archive first, including when EVO1 and EVO2 have identically named tracks.
fn read_track_model(vfs: &PodSet, game: &str, stem: &str, file: &str) -> Option<Vec<u8>> {
    read(vfs, &format!("{game}\\{stem}\\MODELS\\{file}"))
        .or_else(|| read(vfs, &format!("MODELS\\{file}")))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Collision {
    None,
    Box,
    Mesh,
    Trunk,
}

/// How an object collides, from what the SIT says of it (`collisionOf`).
fn collision_of(b: &EvoSitBox, has_model: bool) -> Collision {
    let cls = b.source_class.as_str();
    if !cls.is_empty() && cls != "Box" {
        if cls == "CCollisionBox" {
            return Collision::Box;
        }
        if cls != "CCollide" {
            return Collision::None;
        }
        let ct = b.source_fields.as_ref().and_then(|f| f.get("collisionType")).map_or("0", String::as_str);
        return if openphotex::text::js_trim(ct) == "1" { Collision::Mesh } else { Collision::Box };
    }
    if matches!(b.box_type, Some(t) if [6.0, 7.0, 8.0, 12.0].contains(&t)) {
        return Collision::None;
    }
    if !has_model {
        return if b.parent != 0.0 && !b.parent.is_nan() { Collision::Trunk } else { Collision::None };
    }
    Collision::Box
}

/// A steep triangle (world points) as a wall face: its corners and the way out, or `None` (`steepFace`).
fn steep_face(w: &[[f64; 3]; 3], out: [f64; 3]) -> Option<[f64; 12]> {
    let wall_normal_y = (50.0 * std::f64::consts::PI / 180.0).cos();
    let (a, b) = (sub(w[1], w[0]), sub(w[2], w[0]));
    let n = cross(a, b);
    let area = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if !(area > 0.25) || (n[1] / area).abs() >= wall_normal_y {
        return None;
    }
    let mut f = [0.0; 12];
    for (k, v) in w.iter().flatten().chain(out.iter()).enumerate() {
        f[k] = *v;
    }
    Some(f)
}
fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn turn(m: &[f64; 9], v: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| m[i * 3] * v[0] + m[i * 3 + 1] * v[1] + m[i * 3 + 2] * v[2])
}
fn orient(b: &EvoSitBox) -> [f64; 3] {
    std::array::from_fn(|i| b.orient.get(i).copied().unwrap_or(0.0))
}
fn pos3(v: &[f64]) -> [f64; 3] {
    std::array::from_fn(|i| v.get(i).copied().unwrap_or(0.0))
}

fn read(vfs: &PodSet, path: &str) -> Option<Vec<u8>> {
    vfs.read(path).ok().flatten()
}

/// One of the level's 256 x 256 16-bit grids from `DATA\` (`readGrid`).
fn read_grid(vfs: &PodSet, name: &str, stem: &str, ext: &str) -> Option<Vec<u8>> {
    let bytes = (!name.is_empty()).then(|| read(vfs, &format!("DATA\\{}", pod_path_title(name)))).flatten().or_else(|| read(vfs, &format!("DATA\\{stem}{ext}")));
    bytes.filter(|b| b.len() == GRID * GRID * 2)
}

/// MTM2's sky for the weather, as on its own old levels, else the level's own (`loadEvoSky`).
fn load_evo_sky(vfs: &PodSet, lvl: &EvoLvl, weather: i32, textures: &mut Vec<Texture>) -> Option<Sky> {
    let stem = weather_sky_stem(weather).unwrap_or(MTM_SKY).to_string();
    let mtm = vfs.scoped("MTM");
    let push = |textures: &mut Vec<Texture>, t: Texture, name: String| {
        textures.push(t);
        Some(Sky { name, texture: textures.len() - 1, flat_horizon: None, flat_ceiling_ft: None })
    };
    if let Some(mut hd) = load_art_texture(&mtm, &format!("{stem}.PNG"), None, ArtOptions { hd_only: true, ..Default::default() }) {
        if omc_rules::weather::plain_weather(weather) == 1 {
            for c in hd.rgba.as_chunks_mut::<4>().0 {
                let g = ((c[0] as u32 + c[1] as u32 + c[2] as u32) / 3) as u8;
                c[..3].fill(g);
            }
        }
        hd.name = stem.clone();
        return push(textures, hd, stem);
    }
    let raw = read(&mtm, &format!("ART\\{stem}.RAW"));
    let colours = read(&mtm, &format!("ART\\{stem}.ACT")).and_then(|a| decode_act_palette(&a));
    if let (Some(raw), Some(colours)) = (raw, colours) {
        if raw_texture_side(raw.len(), RawTextureFamily::Classic) != 0 {
            let mut palette = colours.clone();
            palette[230 * 3..246 * 3].copy_from_slice(&colours[192 * 3..208 * 3]);
            if let Ok(img) = decode_raw_texture(&raw, &palette, DecodeRawTextureOptions::default()) {
                let t = Texture { name: stem.clone(), width: img.width as u32, height: img.height as u32, rgba: img.rgba, source: ArtSource::Raw, has_alpha: false };
                return push(textures, t, stem);
            }
        }
    }
    if lvl.sky_name.is_empty() {
        return None;
    }
    let own = load_evo_texture(vfs, &lvl.sky_name)?;
    push(textures, own, stem_upper(&lvl.sky_name))
}

/// The recorded laps of a track, each distinct one once (`loadAiLines`).
fn load_ai_lines(vfs: &PodSet, stem: &str) -> Vec<EvoAiLine> {
    let mut seen = HashSet::new();
    let mut lines = Vec::new();
    for hit in vfs.list(&[".TXT"]) {
        if match_evo_ai_line_name(&hit.path, stem).is_none() {
            continue;
        }
        let Ok(bytes) = hit.mount.source.read(hit.entry) else { continue };
        if !seen.insert(bytes.clone()) {
            continue;
        }
        let line = parse_evo_ai_line(&bytes);
        if line.points.len() >= 2 {
            lines.push(line);
        }
    }
    lines
}

/// A model's scene matrix scaled along its own axes (`scaled`).
fn scaled(mut m: [f32; 16], sx: f64, sy: f64, sz: f64) -> [f32; 16] {
    for i in 0..3 {
        m[i] = (m[i] as f64 * sx) as f32;
        m[4 + i] = (m[4 + i] as f64 * sy) as f32;
        m[8 + i] = (m[8 + i] as f64 * sz) as f32;
    }
    m
}

/// The .VEG a level without one is given (`DEFAULT_VEG`), with the forest's models.
fn default_veg(models: Vec<String>) -> EvoVeg {
    EvoVeg {
        source_name: String::new(),
        version: 0.0,
        max_trees: 20000.0,
        tree_models: models,
        tree_texture: None,
        tree_line: 1000.0,
        min_distance_squared: EvoMinDistanceSquared { sparse: 10000.0, medium: 1600.0, dense: 400.0 },
        tree_sizes: vec![EvoTreeSize { size_x: 80.0, size_y: 128.0, bias_y: -28.0 }; 4],
        whack_trees: 0.0,
        grass_texture: None,
        veg_sizes: vec![openphotex::evo::veg::EvoVegSize { min: 2.0, max: 4.0, bias: 0.0 }; 4],
        color: None,
        trees: Vec::new(),
        grid_count: 0,
        warnings: Vec::new(),
    }
}

struct Field<'a> {
    terrain: &'a openphotex_sim::mtm2::world::terrain::Mtm2Terrain,
    veg_class: &'a [u8],
    blockers: &'a [(f64, f64, f64)],
}
impl EvoTreeField for Field<'_> {
    fn height_at(&self, x: f64, z: f64) -> f64 {
        terrain_height_at(self.terrain, x, z)
    }
    fn veg_class_at(&self, x: f64, z: f64) -> f64 {
        self.veg_class[cell_of(x, z)] as f64
    }
    fn blocked(&self, x: f64, z: f64) -> bool {
        self.blockers.iter().any(|b| (x - b.0).hypot(z - b.1) < b.2)
    }
}
fn cell_of(x: f64, z: f64) -> usize {
    ((((z / 32.0).floor() as i64) & 255) << 8 | (((x / 32.0).floor() as i64) & 255)) as usize
}

/// `buildEvoTrackRender`. `lite`: a 4x4 Evolution 1 Lite track, whose heights and tiles stand in for the `.RAW` and
/// `.CLR`, its base world giving the `.TEX`.
pub(crate) fn build_evo_track(
    vfs: &PodSet,
    sit_path: &str,
    sit_bytes: &[u8],
    opts: &BuildOptions,
    lite: Option<&EvoLite>,
    mut clock: Clock,
) -> Result<TrackBuild, LoadError> {
    let title = pod_path_title(sit_path);
    let sit: EvoSit = parse_evo_sit(sit_bytes, &title).map_err(LoadError::Invalid)?;
    let stem = stem_upper(&title);
    let lvl_name = if sit.lvl_name.is_empty() { format!("{stem}.LVL") } else { pod_path_title(&sit.lvl_name) };
    let lvl_bytes = read(vfs, &format!("LEVELS\\{lvl_name}")).or_else(|| read(vfs, &format!("LEVELS\\{stem}.LVL")));
    let Some(lvl_bytes) = lvl_bytes else {
        if title.ends_with(".LTE") {
            return Err(LoadError::Missing(format!(
                "This Lite track is built on {} from 4x4 Evolution: add the POD that holds LEVELS\\{lvl_name}.",
                stem_upper(&lvl_name)
            )));
        }
        return Err(LoadError::Missing(format!("LEVELS\\{lvl_name} is missing.")));
    };
    let lvl = parse_evo_lvl(&lvl_bytes, &lvl_name).map_err(LoadError::Invalid)?;
    let game = format!("EVO{}", sit.game);
    let mtm = vfs.scoped("MTM");
    let mut missing: HashSet<String> = HashSet::new();
    clock.lap("level");

    // Terrain.
    let raw_corners: Vec<u16> = match lite {
        Some(l) => l.heights.clone(),
        None => {
            let raw = read_grid(vfs, &lvl.height_name, &stem, ".RAW").ok_or_else(|| {
                LoadError::Invalid(format!("{}: not a 256 x 256 heightfield.", if lvl.height_name.is_empty() { format!("{stem}.RAW") } else { lvl.height_name.clone() }))
            })?;
            raw.as_chunks::<2>().0.iter().map(|b| b[0] as u16 | (b[1] as u16) << 8).collect()
        }
    };
    let heights_ft: Vec<f32> = raw_corners.iter().map(|&v| (v as f64 / HEIGHT_DIVISOR) as f32).collect();
    let clr: Vec<u16> = match lite {
        Some(l) => l.tiles.clone(),
        None => match read_grid(vfs, &lvl.clr_name, &stem, ".CLR") {
            Some(b) => b.as_chunks::<2>().0.iter().map(|b| b[0] as u16 | (b[1] as u16) << 8).collect(),
            None => vec![0; GRID * GRID],
        },
    };
    let tex_bytes = lite
        .and_then(|l| read(vfs, &format!("DATA\\{}.TEX", l.base_world.to_uppercase())))
        .or_else(|| (!lvl.tex_name.is_empty()).then(|| read(vfs, &format!("DATA\\{}", pod_path_title(&lvl.tex_name)))).flatten())
        .or_else(|| read(vfs, &format!("DATA\\{stem}.TEX")));
    let tex = tex_bytes.and_then(|b| parse_evo_tex(&b, &format!("{stem}.TEX")).ok());
    let (ordinary, shadow) = tex.map(|t| (t.ordinary, t.shadow)).unwrap_or_default();
    let mut tiles: Vec<Option<Texture>> = ordinary.par_iter().map(|r| load_evo_texture(vfs, &r.name)).collect();
    for (r, t) in ordinary.iter().zip(&tiles) {
        if t.is_none() {
            missing.insert(format!("ART\\{}", pod_path_title(&r.name)));
        }
    }
    // Under a sun the .SDW swaps a cell's tile for its pre-shadowed copy; the simulation keeps the .CLR's surfaces.
    let sunny = omc_rules::weather::plain_weather(opts.weather) <= 1 && omc_rules::weather::dark_of(opts.weather) <= 6;
    let painted = sunny && !opts.sun_shadows;
    let sdw = if painted && !shadow.is_empty() { read(vfs, &format!("DATA\\{stem}.SDW")).and_then(|b| parse_evo_sdw(&b)) } else { None };
    let mut drawn_clr = clr.clone();
    // What ground each drawn tile is, for the ground's grain and dust (evo-track-build.js `slotValues`): a shadow tile is
    // the ground of the tile it stands in for. The ordinary tiles' as the simulation's texture values have them.
    let surface_of = |slot: usize| ordinary.get(slot).map_or(DIRT, |r| if r.surface_value.is_finite() { r.surface_value as i64 as i32 } else { 0 });
    let mut slot_values: Vec<i32> = Vec::new();
    // Each slot's texture (PBR material layers' terrain rules target them by stem): the ordinary tiles', then the shadow
    // tiles' where they are drawn.
    let mut slot_names: Vec<String> = ordinary.iter().map(|r| r.name.clone()).collect();
    if let Some(sdw) = &sdw {
        slot_names.extend(shadow.iter().map(|r| r.name.clone()));
        let more: Vec<Option<Texture>> = shadow.par_iter().map(|r| load_evo_texture(vfs, &r.name)).collect();
        tiles.extend(more);
        slot_values = (0..tiles.len()).map(|slot| if slot < ordinary.len() { surface_of(slot) } else { DIRT }).collect();
        let mut valued = vec![false; tiles.len()];
        for (i, w) in drawn_clr.iter_mut().enumerate() {
            let word = sdw[i];
            if word == EVO_SDW_NONE || word as usize >= tiles.len() || tiles[word as usize].is_none() {
                continue;
            }
            *w = (clr[i] & 0xf000) | word;
            if !valued[word as usize] {
                valued[word as usize] = true;
                slot_values[word as usize] = surface_of((clr[i] & 0xfff) as usize);
            }
        }
    }
    let tile_images: Vec<Option<TileImage>> =
        tiles.into_iter().map(|t| t.map(|t| TileImage { width: t.width as usize, height: t.height as usize, rgba: t.rgba, legacy_width: 0 })).collect();
    let mut atlas = build_terrain_atlas(&tile_images, 0, false);
    drop(tile_images);
    // Without shadow tiles the slots are the textures, whose values the simulation's are.
    atlas.atlas.slot_values = if slot_values.is_empty() {
        if ordinary.is_empty() { vec![DIRT] } else { (0..ordinary.len()).map(surface_of).collect() }
    } else {
        slot_values
    };
    atlas.atlas.slot_names = slot_names;
    let fine_ft: Option<Vec<f32>> = (sit.version >= EVO_SMOOTH_SIT_VERSION)
        .then(|| evo_smooth_heights(&raw_corners).iter().map(|&v| (v as f64 / HEIGHT_DIVISOR) as f32).collect());
    let tile_inset = if opts.tile_overlap == Some(false) { 0.0 } else { 2.0 };
    let mut terrain_mesh = match &fine_ft {
        Some(fine) => build_fine_terrain_mesh(&FineTerrainInput {
            fine_ft: fine,
            sub: EVO_SUB,
            clr: &drawn_clr,
            lte: None,
            fine_shade: None,
            atlas: &atlas,
            hidden: None,
            tile_inset,
            grid: GRID,
        }),
        None => build_terrain_mesh(&TerrainInput {
            heights: None,
            heights_ft: Some(&heights_ft),
            clr: &drawn_clr,
            lte: None,
            atlas: &atlas,
            footprint: None,
            hidden: None,
            tile_inset,
            grid: GRID,
        }),
    };
    let w = &lvl.water;
    let water_level_ft = (w.color.get(3).is_some_and(|&a| a > 0.0) && w.height > 0.0).then(|| w.height / WATER_DIVISOR);
    let terrain = create_terrain_ft(heights_ft.clone(), water_level_ft, fine_ft.clone(), GRID).map_err(|e| LoadError::Invalid(e.0))?;
    let ground_at = |x: f64, z: f64| terrain_height_at(&terrain, x, z);
    // The shade map (.RTD): under a sun a vertex in shade takes 0.35 of the light; under water the light fades over 50 ft.
    let rtd = if painted { read(vfs, &format!("DATA\\{stem}.RTD")).and_then(|b| parse_evo_rtd(&b)) } else { None };
    let mut shaded = false;
    if rtd.is_some() || water_level_ft.is_some() {
        let m = &mut terrain_mesh.mesh;
        for v in 0..m.shade.len() {
            let (x, y, z) = (m.positions[v * 3] as f64, m.positions[v * 3 + 1] as f64, -(m.positions[v * 3 + 2] as f64));
            let mut light = if rtd.as_ref().is_some_and(|r| evo_shade_at(r, x, z)) { EVO_SHADE_LIGHT } else { 1.0 };
            if let Some(wl) = water_level_ft {
                if y < wl {
                    light *= 1.0 - (wl - y).min(50.0) / 50.0;
                }
            }
            if light != 1.0 {
                shaded = true;
            }
            m.shade[v] = light as f32;
        }
    }
    terrain_mesh.has_lte = shaded;
    clock.lap("terrain");

    // Vegetation: the level's .VEG, or the game's defaults with a generated forest.
    let veg = read(vfs, &format!("DATA\\{stem}.VEG")).map(|b| parse_evo_veg(&b, &format!("{stem}.VEG")));
    let veg_class: Vec<u8> = clr
        .iter()
        .map(|&w| ordinary.get((w & 0xfff) as usize).map_or(0, |r| if r.veg_class.is_finite() { r.veg_class as i64 as u8 } else { 0 }))
        .collect();

    // Models, once each, decoded at once.
    let mut names: Vec<String> = Vec::new();
    let mut add_name = |n: String| {
        if !names.contains(&n) {
            names.push(n);
        }
    };
    for b in &sit.boxes {
        if !b.model_name.is_empty() {
            add_name(model_file(&b.model_name));
        }
    }
    for n in veg.iter().flat_map(|v| &v.tree_models) {
        if !n.is_empty() {
            add_name(model_file(n));
        }
    }
    if veg.is_none() {
        for n in EVO2_TREE_MODELS {
            add_name(n.to_string());
        }
    }
    let decoded: Vec<(String, Option<Model>, bool)> = names
        .par_iter()
        .map(|file| match read_track_model(vfs, &game, &stem, file) {
            Some(bytes) => (file.clone(), decode_smf_model(&bytes, file).map(|(m, _)| m), true),
            None => (file.clone(), None, false),
        })
        .collect();
    let mut models: HashMap<String, Model> = HashMap::new();
    let mut model_order: Vec<String> = Vec::new();
    let evo2_only: HashSet<&str> = EVO2_TREE_MODELS.into_iter().collect();
    let mut evo2_trees: HashMap<String, Option<Model>> = HashMap::new();
    let mut box_files: HashSet<String> = sit.boxes.iter().filter(|b| !b.model_name.is_empty()).map(|b| model_file(&b.model_name)).collect();
    box_files.extend(veg.iter().flat_map(|v| v.tree_models.iter()).filter(|n| !n.is_empty()).map(|n| model_file(n)));
    for (file, model, found) in decoded {
        // Evo 2's pines are loaded only when the level's own objects hold no tree (below).
        if evo2_only.contains(file.as_str()) && !box_files.contains(&file) {
            evo2_trees.insert(file, model.filter(|_| found));
            continue;
        }
        if !found {
            missing.insert(format!("MODELS\\{file}"));
        }
        model_order.push(file.clone());
        if let Some(m) = model {
            models.insert(file, m);
        }
    }
    let mut forest_models: Vec<String> = Vec::new();
    if veg.is_none() {
        for b in &sit.boxes {
            if b.model_name.is_empty() {
                continue;
            }
            let f = model_file(&b.model_name);
            if is_tree(&f) && models.get(&f).is_some_and(|m| !m.meshes.is_empty()) && !forest_models.contains(&f) {
                forest_models.push(f);
            }
        }
        if forest_models.is_empty() {
            for n in EVO2_TREE_MODELS {
                if let Some(m) = models.get(n) {
                    if !m.meshes.is_empty() {
                        forest_models.push(n.to_string());
                    }
                    continue;
                }
                match evo2_trees.remove(n) {
                    Some(Some(m)) => {
                        let has = !m.meshes.is_empty();
                        model_order.push(n.to_string());
                        models.insert(n.to_string(), m);
                        if has {
                            forest_models.push(n.to_string());
                        }
                    }
                    Some(None) => {
                        missing.insert(format!("MODELS\\{n}"));
                    }
                    None => {}
                }
            }
        }
    }
    // AI life's bird (game/evo-life.js) is loaded as the JS loads it, where LIFE.POD is installed.
    if !models.contains_key("BIRD.SMF") {
        if let Some(m) = read(vfs, "MODELS\\BIRD.SMF").and_then(|b| decode_smf_model(&b, "BIRD.SMF").map(|(m, _)| m)) {
            model_order.push("BIRD.SMF".into());
            models.insert("BIRD.SMF".into(), m);
        }
    }
    models.retain(|_, m| !m.meshes.is_empty());
    model_order.retain(|n| models.contains_key(n));
    let mut model_textures = {
        let mut list: Vec<&mut Model> = models.values_mut().collect();
        list.sort_by(|a, b| a.name.cmp(&b.name));
        load_evo_model_textures(vfs, list.into_iter(), &mut missing)
    };
    clock.lap("models");

    // The course: the first one, cut to the lap by the recorded laps.
    let ai_lines = load_ai_lines(vfs, &stem);
    let segments = sit.courses.first().map(|c| c.segments.as_slice()).unwrap_or(&[]);
    let line_points: Vec<&[[f64; 3]]> = ai_lines.iter().map(|l| l.points.as_slice()).collect();
    let runs = lap_runs(segments, &line_points);
    let course: Vec<Straight> = runs
        .iter()
        .map(|g| Straight {
            start_ft: pos3(&g.start),
            end_ft: pos3(&g.end),
            ctype: 1.0,
            cspeed_type: 0.0,
            cdec_point: 30.0,
            cspeed: 0.0,
            speed_limit: 0.0,
            track_width_ft: if g.track_width != 0.0 && !g.track_width.is_nan() { g.track_width } else { 32.0 },
        })
        .collect();
    let course_open = course.len() > 1
        && (course[0].start_ft[0] - course[course.len() - 1].end_ft[0]).hypot(course[0].start_ft[2] - course[course.len() - 1].end_ft[2]) > OPEN_COURSE_GAP_FT;
    let mut samples: Vec<(f64, f64)> = Vec::new();
    for (i, g) in course.iter().enumerate() {
        let next = course[(i + 1) % course.len()].start_ft;
        for (a, b) in [(g.start_ft, g.end_ft), (g.end_ft, next)] {
            let steps = ((b[0] - a[0]).hypot(b[2] - a[2]) / COURSE_SAMPLE_FT).ceil().max(1.0) as usize;
            for k in 0..steps {
                samples.push((a[0] + (b[0] - a[0]) * k as f64 / steps as f64, a[2] + (b[2] - a[2]) * k as f64 / steps as f64));
            }
        }
    }
    let course_through = |x: f64, z: f64, psi: f64, hx: f64, hz: f64| {
        let (sin, cos, reach) = (psi.sin(), psi.cos(), hx.hypot(hz));
        samples.iter().any(|&(sx, sz)| {
            let (dx, dz) = (sx - x, sz - z);
            !(dx.abs() > reach || dz.abs() > reach) && (dx * cos - dz * sin).abs() <= hx && (dx * sin + dz * cos).abs() <= hz
        })
    };

    // Placements: what is drawn and what is solid.
    let mut objects: Vec<(String, PlacedObject)> = Vec::new();
    let mut statics: Vec<Wall> = Vec::new();
    let mut movers: Vec<CollisionBox> = Vec::new();
    let mut faces: Vec<f32> = Vec::new();
    let mut mesh_positions: Vec<f32> = Vec::new();
    let mut mesh_values: Vec<i32> = Vec::new();
    let add_ground = |m: &[f64; 9], pos: [f64; 3], tri: [[f64; 3]; 3], value: i32, mp: &mut Vec<f32>, mv: &mut Vec<i32>| {
        let w: [[f64; 3]; 3] = tri.map(|v| {
            let t = turn(m, v);
            [pos[0] + t[0], pos[1] + t[1], pos[2] + t[2]]
        });
        let n = cross(sub(w[1], w[0]), sub(w[2], w[0]));
        let length = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if length == 0.0 || length.is_nan() || n[1].abs() / length < 0.5 {
            return;
        }
        for p in w {
            mp.extend(p.map(|v| v as f32));
        }
        mv.push(value);
    };
    let by_id: HashMap<i64, usize> = sit
        .boxes
        .iter()
        .enumerate()
        .filter_map(|(i, b)| b.instance_id.map(|id| (id as i64, i)))
        .collect();
    let is_mover = |b: &EvoSitBox| (b.box_type == Some(10.0) || b.source_class == "CTrain") && b.bvel.is_some();
    let parent_of = |b: &EvoSitBox| -> Option<usize> { (b.parent != 0.0 && !b.parent.is_nan()).then(|| by_id.get(&(b.parent as i64)).copied()).flatten() };
    let mut path_of_root: HashMap<usize, usize> = HashMap::new();
    for (k, p) in sit.paths.iter().enumerate() {
        if p.object > 0.0 && p.points.len() >= 4 && (p.object as usize) <= sit.boxes.len() {
            path_of_root.insert(p.object as usize - 1, k);
        }
    }
    let mut moved_by: HashMap<usize, usize> = path_of_root.keys().map(|&i| (i, i)).collect();
    loop {
        let mut changed = false;
        for i in 0..sit.boxes.len() {
            if let Some(up) = parent_of(&sit.boxes[i]) {
                if let Some(&root) = moved_by.get(&up) {
                    if let std::collections::hash_map::Entry::Vacant(e) = moved_by.entry(i) {
                        e.insert(root);
                        changed = true;
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }
    let mut path_runs: Vec<Value> = Vec::new();
    for (sit_index, b) in sit.boxes.iter().enumerate() {
        let [theta, phi, psi] = orient(b);
        let pos = pos3(&b.position);
        let rotation = euler_matrix(theta, phi, psi);
        let file = if b.model_name.is_empty() { String::new() } else { model_file(&b.model_name) };
        let model = models.get(&file);
        let parent = parent_of(b).map(|i| &sit.boxes[i]);
        let kind = collision_of(b, model.is_some());
        let object = |moving: bool, frame_seconds: Option<f64>| PlacedObject {
            model: 0,
            kind: ObjectKind::Box(b.box_type.unwrap_or(0.0) as i32),
            sit_index: Some(sit_index),
            matrix: to_scene_matrix(&rotation, &pos),
            billboard: is_facing(b),
            forest: false,
            tree: None,
            moving,
            crush: None,
            frame_seconds,
            far: None,
            tilt: None,
        };
        if let Some(&root) = moved_by.get(&sit_index) {
            if model.is_some() {
                objects.push((file.clone(), object(true, None)));
            }
            let bounds = model.and_then(|m| m.bounds).or_else(|| {
                b.size.as_ref().map(|s| {
                    let s = pos3(s);
                    Bounds { min: s.map(|v| -v / 2.0), max: s.map(|v| v / 2.0) }
                })
            });
            let Some(bounds) = bounds else { continue };
            let c: [f64; 3] = std::array::from_fn(|a| (bounds.min[a] + bounds.max[a]) / 2.0);
            let t = turn(&rotation, c);
            let mut entry = CollisionBox {
                position_ft: [pos[0] + t[0], pos[1] + t[1], pos[2] + t[2]],
                theta,
                phi,
                psi,
                bounds: Some(bounds),
                sit_index,
                model_name: file.clone(),
                draw_offset: Some(c.map(|v| -v)),
                ghost: Some(kind == Collision::None),
                path_root: Some(root),
                ..Default::default()
            };
            if root == sit_index {
                let k = path_of_root[&sit_index];
                path_runs.push(json!({
                    "path": serde_json::to_value(&sit.paths[k]).unwrap_or(Value::Null),
                    "number": k + 1, "sitIndex": sit_index, "bottom": -bounds.min[1],
                }));
            } else {
                let r = &sit.boxes[root];
                let [rt, rp, rs] = orient(r);
                let rm = euler_matrix(rt, rp, rs);
                let rpos = pos3(&r.position);
                let d = sub(pos, rpos);
                let apos: [f64; 3] = std::array::from_fn(|col| rm[col] * d[0] + rm[3 + col] * d[1] + rm[6 + col] * d[2]);
                let mut am = [0.0; 9];
                for row in 0..3 {
                    for col in 0..3 {
                        am[row * 3 + col] = rm[row] * rotation[col] + rm[3 + row] * rotation[3 + col] + rm[6 + row] * rotation[6 + col];
                    }
                }
                entry.attach = Some((apos, am));
            }
            movers.push(entry);
            continue;
        }
        let Some(model) = model else {
            if kind == Collision::Box {
                if let Some(s) = &b.size {
                    statics.push(Wall { pos, size: pos3(s), psi, matrix: Some(rotation), ..Default::default() });
                }
            } else if kind == Collision::Trunk {
                statics.push(Wall { pos: [pos[0], pos[1] + TRUNK_HEIGHT_FT / 2.0, pos[2]], size: [TRUNK_FT, TRUNK_HEIGHT_FT, TRUNK_FT], psi: 0.0, ..Default::default() });
            }
            continue;
        };
        let carrier = if is_mover(b) { Some(b) } else { parent.filter(|p| is_mover(p)) };
        let frame_seconds = (!model.keyframes.is_empty() && b.time_per_frame > 0.0).then_some(b.time_per_frame);
        objects.push((file.clone(), object(carrier.is_some() && model.bounds.is_some(), frame_seconds)));
        if let (Some(carrier), Some(bounds)) = (carrier, model.bounds) {
            let cv = carrier.bvel.as_ref().map(|v| pos3(v)).unwrap_or([0.0; 3]);
            let bvel = if std::ptr::eq(carrier, b) {
                cv
            } else {
                let [pt, pp, ps] = orient(carrier);
                let world = turn(&euler_matrix(pt, pp, ps), cv);
                std::array::from_fn(|c| rotation[c] * world[0] + rotation[3 + c] * world[1] + rotation[6 + c] * world[2])
            };
            movers.push(CollisionBox {
                position_ft: pos,
                theta,
                phi,
                psi,
                box_type: 10.0,
                bounds: Some(bounds),
                sit_index,
                bvel: Some(bvel),
                model_name: file.clone(),
                ..Default::default()
            });
            continue;
        }
        let Some(bounds) = model.bounds else { continue };
        if kind == Collision::None {
            continue;
        }
        let mass = b.source_fields.as_ref().and_then(|f| f.get("mass")).map_or(0.0, |s| openphotex::js::number(s));
        if kind == Collision::Box && mass > 0.0 && parent_of(b).is_none() && !(b.parent != 0.0 && !b.parent.is_nan()) {
            let c: [f64; 3] = std::array::from_fn(|a| (bounds.min[a] + bounds.max[a]) / 2.0);
            let t = turn(&rotation, c);
            movers.push(CollisionBox {
                position_ft: [pos[0] + t[0], pos[1] + t[1], pos[2] + t[2]],
                theta,
                phi,
                psi,
                mass: mass.max(1.0),
                bounds: Some(bounds),
                sit_index,
                model_name: file.clone(),
                draw_offset: Some(c.map(|v| -v)),
                ..Default::default()
            });
            continue;
        }
        let surface_as_ground = |value: i32, mp: &mut Vec<f32>, mv: &mut Vec<i32>| {
            for mesh in &model.meshes {
                for t in mesh.positions.as_chunks::<9>().0 {
                    let g = |o: usize| [t[o] as f64, t[o + 1] as f64, -(t[o + 2] as f64)];
                    add_ground(&rotation, pos, [g(0), g(3), g(6)], value, mp, mv);
                }
            }
        };
        if kind == Collision::Mesh {
            surface_as_ground(ROCKS, &mut mesh_positions, &mut mesh_values);
            // The steep faces as walls, faced the way the model's normals point (the winding where they say nothing).
            for mesh in &model.meshes {
                let (p, nv) = (&mesh.positions, &mesh.normals);
                let mut k = 0;
                while k + 8 < p.len() {
                    let w: [[f64; 3]; 3] = [0, 3, 6].map(|o| {
                        let t = turn(&rotation, [p[k + o] as f64, p[k + o + 1] as f64, -(p[k + o + 2] as f64)]);
                        [t[0] + pos[0], t[1] + pos[1], t[2] + pos[2]]
                    });
                    let n = cross(sub(w[1], w[0]), sub(w[2], w[0]));
                    let wound = n.map(|v| -v);
                    let out = if nv.len() >= k + 9 {
                        let s = [0, 3, 6].iter().fold([0.0; 3], |a, &o| [a[0] + nv[k + o] as f64, a[1] + nv[k + o + 1] as f64, a[2] - nv[k + o + 2] as f64]);
                        let s = turn(&rotation, s);
                        if (s[0] * s[0] + s[1] * s[1] + s[2] * s[2]).sqrt() > 0.3 { s } else { wound }
                    } else {
                        wound
                    };
                    if let Some(f) = steep_face(&w, out) {
                        faces.extend(f.map(|v| v as f32));
                    }
                    k += 9;
                }
            }
            continue;
        }
        let (min, max) = (bounds.min, bounds.max);
        let (sin, cos) = (psi.sin(), psi.cos());
        let (cx, cy, cz) = ((min[0] + max[0]) / 2.0, (min[1] + max[1]) / 2.0, (min[2] + max[2]) / 2.0);
        let centre = [pos[0] + cx * cos + cz * sin, pos[1] + cy, pos[2] - cx * sin + cz * cos];
        let tree = is_tree(&file);
        let size = if tree { [TRUNK_FT, max[1] - min[1], TRUNK_FT] } else { [max[0] - min[0], max[1] - min[1], max[2] - min[2]] };
        if !tree && course_through(centre[0], centre[2], psi, size[0] / 2.0, size[2] / 2.0) {
            surface_as_ground(DIRT, &mut mesh_positions, &mut mesh_values);
            continue;
        }
        statics.push(Wall { pos: centre, size, psi, ..Default::default() });
    }

    // Trees: the model by the tree's index in its sector, its yaw from its byte, scaled to the slot's size.
    let veg_used: Option<EvoVeg> = match &veg {
        Some(v) => Some(v.clone()),
        None if opts.evo_forest && !forest_models.is_empty() => Some(default_veg(forest_models.iter().take(4).cloned().collect())),
        None => None,
    };
    let blockers: Vec<(f64, f64, f64)> = statics.iter().map(|w| (w.pos[0], w.pos[2], w.size[0].hypot(w.size[2]) / 2.0 + 20.0)).collect();
    let trees: Vec<EvoTree> = match (&veg, &veg_used) {
        (Some(v), _) => v.trees.clone(),
        (None, Some(v)) => evo_generate_trees(
            &Field { terrain: &terrain, veg_class: &veg_class, blockers: &blockers },
            &EvoTreeFieldValues {
                water_level_ft,
                max_trees: v.max_trees,
                tree_line: v.tree_line,
                min_distance_squared: v.min_distance_squared,
                bias_y: v.tree_sizes.iter().map(|t| t.bias_y).collect(),
            },
            seed_of(&stem),
        ),
        _ => Vec::new(),
    };
    // Far trees: a card from the .VEG's `treeTexture`, a 2 x 2 sheet, one picture a model slot.
    let card_texture = veg.as_ref().and_then(|v| v.tree_texture.as_ref()).and_then(|t| {
        let image = load_evo_texture(vfs, t)?;
        let name = format!("{}#cards", pod_path_title(t));
        model_textures.insert(name.clone(), image);
        Some(name)
    });
    let mut cards: HashMap<usize, String> = HashMap::new();
    let mut card_models: Vec<(String, Model)> = Vec::new();
    let mut card_of = |slot: usize, width: f64, height: f64| -> String {
        let tex = card_texture.clone().unwrap_or_default();
        cards
            .entry(slot)
            .or_insert_with(|| {
                let name = format!("{tex}{slot}");
                let w = width / 2.0;
                let u0 = (slot & 1) as f64 * 0.5 + CARD_UV_INSET;
                let u1 = u0 + 0.5 - 2.0 * CARD_UV_INSET;
                let v0 = (slot >> 1) as f64 * 0.5 + CARD_UV_INSET;
                let v1 = v0 + 0.5 - 2.0 * CARD_UV_INSET;
                let f = |a: &[f64]| a.iter().map(|&v| v as f32).collect::<Vec<f32>>();
                card_models.push((
                    name.clone(),
                    Model {
                        name: name.clone(),
                        texture_names: vec![tex.clone()],
                        bounds: Some(Bounds { min: [-w, 0.0, 0.0], max: [w, height, 0.0] }),
                        meshes: vec![ModelMesh {
                            positions: f(&[-w, 0.0, 0.0, w, 0.0, 0.0, w, height, 0.0, -w, 0.0, 0.0, w, height, 0.0, -w, height, 0.0]),
                            normals: f(&[0.0, 0.0, 1.0].repeat(6)),
                            uvs: f(&[u0, v1, u1, v1, u1, v0, u0, v1, u1, v0, u0, v0]),
                            texture_name: tex.clone(),
                            cutout: true,
                            double_sided: true,
                            ..Default::default()
                        }],
                        ..Default::default()
                    },
                ));
                name
            })
            .clone()
    };
    let upright = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
    let mut trunks: HashMap<usize, TrunkBox> = HashMap::new();
    if let Some(v) = &veg_used {
        for tree in &trees {
            let names = &v.tree_models;
            if names.is_empty() {
                break;
            }
            let slot = evo_tree_slot(tree.index);
            let file = model_file(names.get(slot % names.len()).map_or("", String::as_str));
            let Some(bounds) = models.get(&file).and_then(|m| m.bounds) else { continue };
            let (min, max) = (bounds.min, bounds.max);
            let height = max[1] - min[1];
            let width = (max[0] - min[0]).max(1e-3);
            let depth = (max[2] - min[2]).max(1e-3);
            let want = v.tree_sizes.get(slot);
            let sy = match want {
                Some(w) if height > 0.0 => w.size_y / height,
                _ => 1.0,
            };
            let (sx, sz) = match want {
                Some(w) => (w.size_x / width, w.size_x / depth),
                None => (sy, sy),
            };
            let base = tree.y + want.map_or(0.0, |w| w.bias_y);
            let turn = euler_matrix(0.0, 0.0, evo_tree_yaw(tree.value));
            let trunk = *trunks.entry(slot).or_insert_with(|| evo_trunk_box(&models[&file], &bounds, [sx, sy, sz]));
            let matrix = to_scene_matrix(&turn, &[tree.x, base - min[1] * sy, tree.z]);
            let tree_number = objects.len();
            let id = format!("t{tree_number}");
            let far = card_texture.as_ref().map(|_| (card_of(slot, width * sx, height * sy), to_scene_matrix(&upright, &[tree.x, base, tree.z])));
            objects.push((
                file.clone(),
                PlacedObject {
                    model: 0,
                    kind: ObjectKind::Tree,
                    sit_index: None,
                    matrix: scaled(matrix, sx, sy, sz),
                    billboard: false,
                    forest: true,
                    tree: Some(tree_number),
                    moving: false,
                    crush: None,
                    frame_seconds: None,
                    far: far.map(|(name, m)| (usize::MAX - cards_index(&name), m)),
                    tilt: None,
                },
            ));
            statics.push(Wall {
                pos: [tree.x + turn[0] * trunk.x + turn[2] * trunk.z, base + trunk.size[1] / 2.0, tree.z + turn[6] * trunk.x + turn[8] * trunk.z],
                size: trunk.size,
                psi: evo_tree_yaw(tree.value),
                tree: Some(id),
                foot: Some([tree.x, base, tree.z]),
                ..Default::default()
            });
        }
    }
    // Grass (2.4): the pattern, each cell's class, the grass texture (a 2 x 2 atlas of slots) and the slots' biases
    // (render/evo-grass.js, omc-rules `evo_grass`).
    let grass_name = veg.as_ref().and_then(|v| v.grass_texture.clone()).or_else(|| lvl.veg_texture.clone());
    let grass_image = grass_name.as_deref().and_then(|n| load_evo_texture(vfs, n));
    let grass_sizes = veg_used.as_ref().map(|v| v.veg_sizes.clone()).unwrap_or_else(|| default_veg(Vec::new()).veg_sizes);
    let evo_grass = grass_image.filter(|_| veg_class.iter().any(|&c| c > 0)).map(|texture| {
        let sizes: Vec<GrassSize> = grass_sizes.iter().map(|s| GrassSize { min: s.min, max: s.max }).collect();
        let pattern = evo_grass_pattern(&sizes, seed_of(&stem));
        let field = omc_rules::evo_grass::GrassField {
            x: pattern.x,
            z: pattern.z,
            size: pattern.size,
            slot: pattern.slot,
            bias: std::array::from_fn(|k| grass_sizes.get(k).map_or(0.0, |s| s.bias as f32)),
            veg_class,
            water_level_ft,
            // The shade map, so a tuft in the painted shade is as dark as the ground under it.
            rtd,
        };
        EvoGrassData { field, texture }
    });

    // Checkpoints, in file order.
    let straights: Vec<([f64; 3], [f64; 3])> = course.iter().map(|g| (g.start_ft, g.end_ft)).collect();
    let checkpoint_boxes: Vec<CheckpointBoxInput> = sit
        .boxes
        .iter()
        .filter(|b| is_checkpoint(b))
        .map(|b| {
            let bounds = (!b.model_name.is_empty()).then(|| models.get(&model_file(&b.model_name)).and_then(|m| m.bounds)).flatten();
            let [sx, sy, sz] = match bounds {
                Some(bd) => [bd.max[0] - bd.min[0], bd.max[1] - bd.min[1], bd.max[2] - bd.min[2]],
                None => b.size.as_ref().map(|s| pos3(s)).unwrap_or([0.0; 3]),
            };
            let position = pos3(&b.position);
            let psi = b.orient.get(2).copied().unwrap_or(0.0);
            CheckpointBoxInput {
                box_type: CHECKPOINT_TYPE as i32,
                position_ft: Some(position),
                size_ft: Some([sz.max(GATE_MIN_LENGTH_FT), sx.max(GATE_MIN_WIDTH_FT), sy.max(GATE_MIN_HEIGHT_FT)]),
                theta: 0.0,
                phi: 0.0,
                psi: along_course(position, psi, &straights),
                model_name: Some(String::new()),
            }
        })
        .collect();
    let checkpoints = build_checkpoints(&checkpoint_boxes, None);

    // The grid: the SIT's vehicle slots, a truck's body over the ground.
    let grid: Vec<GridSlot> = sit
        .vehicles
        .iter()
        .take(MAX_GRID)
        .map(|v| {
            let p = pos3(&v.position);
            GridSlot { file: String::new(), pos: [p[0], ground_at(p[0], p[2]) + GRID_RIDE_FT, p[2]], heading: v.orient.get(2).copied().unwrap_or(0.0) }
        })
        .collect();

    // The track's script and the trigger boxes it names.
    let script = read(vfs, &format!("SCRIPTS\\{stem}.SC")).map(|b| parse_evo_script(&b, &format!("{stem}.SC")));
    let triggers: Vec<Value> = sit
        .boxes
        .iter()
        .filter(|b| b.source_class == "CTriggerBox" && b.size.is_some())
        .map(|b| json!({ "name": b.name.to_lowercase(), "pos": b.position, "size": b.size, "orient": pos3(&b.orient) }))
        .collect();
    let script = script.filter(|s| !s.rules.is_empty()).map(|s| json!({ "rules": s.rules, "triggers": triggers }));
    let evo_line = ai_lines.first().filter(|l| l.points.len() > 10).map(|l| json!({ "points": l.points, "speeds": l.speeds }));
    clock.lap("objects");

    // The render data.
    let mut render = RenderData {
        game: game.clone(),
        title: Some(title.clone()),
        track_name: Some(sit.track_name.clone()),
        terrain: terrain_mesh,
        tile_overlap: tile_inset > 0.0,
        world_cells: GRID as u32,
        world_ft: GRID as f64 * 32.0,
        water_level_ft,
        // The game's water art (render/water-effects.js), from the MTM2 install as OpenMTM2's effects art is.
        water_art: water_level_ft.map(|_| crate::effects_art::water_art(&vfs.scoped("MTM"))),
        viewpoint: course.first().map(|g| (g.start_ft, g.end_ft)),
        ..Default::default()
    };
    let mut scope: HashMap<String, TextureId> = HashMap::new();
    let mut texture_names: Vec<String> = model_textures.keys().cloned().collect();
    texture_names.sort();
    for n in texture_names {
        let mut t = model_textures.remove(&n).unwrap();
        t.name = n.clone();
        scope.insert(n, render.textures.len());
        render.textures.push(t);
    }
    render.texture_index = scope.clone();
    let mut model_ids: HashMap<String, ModelId> = HashMap::new();
    for name in &model_order {
        if let Some(mut m) = models.remove(name) {
            link_model_textures(&mut m, &scope);
            model_ids.insert(name.clone(), render.models.len());
            render.models.push(m);
        }
    }
    let mut card_ids: HashMap<String, ModelId> = HashMap::new();
    for (name, mut m) in card_models {
        link_model_textures(&mut m, &scope);
        card_ids.insert(name.clone(), render.models.len());
        model_ids.insert(name, render.models.len());
        render.models.push(m);
    }
    render.objects = objects
        .into_iter()
        .filter_map(|(name, mut o)| {
            o.model = *model_ids.get(&name)?;
            if let Some((tag, m)) = o.far {
                o.far = card_of_tag(tag, &card_ids).map(|id| (id, m));
            }
            Some(o)
        })
        .collect();
    render.model_index = model_ids;
    render.evo_grass = evo_grass;
    // AI life (game/evo-life.js): the flocks follow the computer drivers' line (the game's AI path), and start at a
    // checkpoint without one; the game has none on a level of fewer than 3 checkpoints.
    let checkpoint_positions: Vec<[f64; 3]> = sit.boxes.iter().filter(|b| is_checkpoint(b) && !b.position.is_empty()).map(|b| pos3(&b.position)).collect();
    render.evo_life = render
        .model_index
        .get("BIRD.SMF")
        .copied()
        .filter(|&m| !render.models[m].meshes.is_empty() && checkpoint_positions.len() >= 3)
        .map(|model| EvoLifeData { model, path: ai_lines.first().map(|l| l.points.iter().map(|p| [p[0], p[1], p[2]]).collect()).unwrap_or_default(), checkpoints: checkpoint_positions });

    // MTM2's blimp and helicopter, and the race's trucks.
    let truck_palettes = PaletteResolver::new(&mtm, "MTM2", None);
    add_race_vehicles(&mut render, &mtm, &truck_palettes);
    render.sky = load_evo_sky(vfs, &lvl, omc_rules::weather::lighting_preset(opts.time_of_day.scene(opts.weather)), &mut render.textures);
    let built = build_trucks(&mtm, &opts.truck_files, &truck_palettes);
    let mut truck_models = Vec::new();
    for (file, b) in built {
        truck_models.push((file, b.as_ref().map(|b| b.sim.clone())));
        if let Some(b) = b {
            add_truck(&mut render, b);
        }
    }
    clock.lap("trucks");

    let texture_values: Vec<i32> =
        if ordinary.is_empty() { vec![DIRT] } else { ordinary.iter().map(|r| if r.surface_value.is_finite() { r.surface_value as i64 as i32 } else { 0 }).collect() };
    let mut problems: Vec<String> = missing.into_iter().collect();
    problems.sort();
    // EVO2 stores the object sounds on the instance. Only
    // activate names that actually exist in the optional effects bank.
    let mut sounds = crate::sounds::TrackSounds::default();
    if crate::sounds::has_evo2_bank(vfs) {
        let clip = |i: usize, field: &str| -> Option<String> {
            let raw = sit.boxes.get(i)?.source_fields.as_ref()?.get(field)?;
            let stem = crate::sounds::sound_stem(raw.trim().trim_matches('"'));
            if stem.is_empty() || stem == "NULL" {
                return None;
            }
            vfs.find(&format!("SOUND/EV2_{stem}.WAV"))?;
            Some(stem)
        };
        for b in &mut movers {
            b.hit_sound = clip(b.sit_index, "soundEffectWavName");
        }
        for (i, b) in sit.boxes.iter().enumerate() {
            if b.position.len() < 3 {
                continue;
            }
            if let Some(stem) = clip(i, "continuousWavName") {
                sounds.objects.push(crate::sounds::SoundObject {
                    sit_index: i as i64,
                    position_ft: pos3(&b.position),
                    sound: format!("EV2_{stem}"),
                    moving: moved_by.contains_key(&i) || is_mover(b),
                    train: false,
                    model: b.model_name.clone(),
                    fall: None,
                });
            }
        }
    }
    let sim = TrackSim {
        heights_ft: Some(heights_ft),
        fine_ft,
        world_cells: GRID,
        water_level_ft,
        clr,
        texture_values,
        boxes: movers,
        course,
        start_on_nearest_segment: true,
        course_open,
        evo_line,
        evo_world: true,
        paths: path_runs,
        script,
        mesh_ground: (!mesh_values.is_empty()).then_some(SurfaceTriangles { positions: mesh_positions, surface_values: mesh_values }),
        walls: Some(statics),
        faces: (!faces.is_empty()).then_some(faces),
        grid,
        checkpoints,
        truck_models,
        ..Default::default()
    };
    Ok(TrackBuild { sim, render, problems, notices: Vec::new(), timings: clock.stages, sounds, replay: Default::default() })
}

/// A tree's trunk box: its middle across (game axes, from the model's origin) and its size.
#[derive(Debug, Clone, Copy, PartialEq)]
struct TrunkBox {
    x: f64,
    z: f64,
    size: [f64; 3],
}

/// The trunk box of a tree model scaled by `s` (`evoTrunkBox`).
fn evo_trunk_box(model: &Model, bounds: &Bounds, s: [f64; 3]) -> TrunkBox {
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for p in model.meshes.iter().flat_map(|m| m.positions.chunks_exact(3)) {
        if (p[1] as f64 - bounds.min[1]) * s[1] < TRUNK_LOW_FT {
            for (k, v) in [p[0] as f64, p[2] as f64].into_iter().enumerate() {
                lo[k] = lo[k].min(v);
                hi[k] = hi[k].max(v);
            }
        }
    }
    if hi[0] < lo[0] {
        (lo, hi) = ([0.0; 2], [0.0; 2]);
    }
    let wide = |k: usize, s: f64| ((hi[k] - lo[k]) * s * TRUNK_WIDE).max(TRUNK_LEAST_FT);
    TrunkBox {
        x: (lo[0] + hi[0]) / 2.0 * s[0],
        // The model's meshes are in the scene's frame (z mirrored); back to the game's.
        z: -(lo[1] + hi[1]) / 2.0 * s[2],
        size: [wide(0, s[0]), (bounds.max[1] - bounds.min[1]) * s[1] * TRUNK_TALL, wide(1, s[2])],
    }
}

/// A far card's model is named while the objects are made; its id is known once the models are in the table. The
/// card is carried as a tag (`usize::MAX - slot`) until then.
fn cards_index(name: &str) -> usize {
    name.chars().last().and_then(|c| c.to_digit(10)).unwrap_or(0) as usize
}
fn card_of_tag(tag: usize, ids: &HashMap<String, ModelId>) -> Option<ModelId> {
    let slot = usize::MAX - tag;
    ids.iter().find(|(n, _)| cards_index(n) == slot).map(|(_, &id)| id)
}

/// MTM2's blimp, helicopter and pterodactyl (`loadRaceVehicles`).
pub(crate) fn add_race_vehicles(render: &mut RenderData, mtm: &PodSet, palettes: &PaletteResolver) {
    for (file, slot) in [("GOODY.BIN", 0), ("HELI.BIN", 1), ("TERYL.BIN", 2)] {
        let Some(mut model) = crate::track::decode_vehicle(mtm, file) else { continue };
        let mut own: HashMap<String, TextureId> = HashMap::new();
        for mesh in &model.meshes {
            let names: Vec<String> = if mesh.texture_frames.is_empty() { vec![mesh.texture_name.clone()] } else { mesh.texture_frames.clone() };
            for n in names.into_iter().filter(|n| !n.is_empty()) {
                if own.contains_key(&n) {
                    continue;
                }
                if let Some(mut t) = load_art_texture(mtm, &n, Some(palettes), ArtOptions { cutout: mesh.cutout, ..Default::default() }) {
                    t.name = n.clone();
                    own.insert(n, render.textures.len());
                    render.textures.push(t);
                }
            }
        }
        link_model_textures(&mut model, &own);
        render.models.push(model);
        let id = Some(render.models.len() - 1);
        match slot {
            0 => render.blimp = id,
            1 => render.heli = id,
            _ => render.teryl = id,
        }
    }
}

#[cfg(test)]
mod model_override_tests {
    use super::*;
    use crate::pod_set::{BytesSource, Mount};
    use openphotex::pod::{parse_pod, write_pod1, Pod1Entry};

    fn mount(name: &str, game: &str, entries: &[(&str, &[u8])]) -> Mount {
        let entries: Vec<_> = entries.iter().map(|(name, data)| Pod1Entry { name, data, palette_name: None }).collect();
        let data = write_pod1("test", &entries).unwrap();
        Mount { name: name.into(), archive: parse_pod(&data).unwrap(), family: Some(game.into()), game: Some(game.into()), source: Box::new(BytesSource(data)) }
    }

    #[test]
    fn scoped_models_override_home_without_changing_other_tracks_or_games() {
        let pods = PodSet::new(vec![
            mount("FIXMORE4.POD", "MTM", &[(r"EVO2\CZ2000\MODELS\CZ3STAND.SMF", b"fixed"), (r"MODELS\CZ3STAND.SMF", b"unrelated MTM")]),
            mount("EVO1/CZ2000.POD", "EVO1", &[(r"MODELS\CZ3STAND.SMF", b"original evo1")]),
            mount("EVO2/CZ2000.POD", "EVO2", &[(r"MODELS\CZ3STAND.SMF", b"original evo2")]),
        ]);
        let evo2 = pods.scoped("EVO2").prefer_mount("EVO2/CZ2000.POD");
        let evo1 = pods.scoped("EVO1").prefer_mount("EVO1/CZ2000.POD");
        assert_eq!(read_track_model(&evo2, "EVO2", "CZ2000", "CZ3STAND.SMF").as_deref(), Some(&b"fixed"[..]));
        assert_eq!(read_track_model(&evo2, "EVO2", "OTHER", "CZ3STAND.SMF").as_deref(), Some(&b"original evo2"[..]));
        assert_eq!(read_track_model(&evo1, "EVO1", "CZ2000", "CZ3STAND.SMF").as_deref(), Some(&b"original evo1"[..]));
        assert_eq!(evo2.read(r"MODELS\CZ3STAND.SMF").unwrap().as_deref(), Some(&b"original evo2"[..]));
    }
}
