//! A Terminal Velocity, Fury3 or Hellbender level, built into what a race draws and simulates: the same result
//! `crate::track` gives for an MTM2 track. Ports OpenMTM2 `src/worker/tv-track-build.js` (`buildTvTrackRender`,
//! `buildTvSky`, `drivableTvLevel`, `tvClrWords`, `tileGrid`, `tileRecords`, `binCornerRadius`, `settleTvPlacement`,
//! `tvEditorToFeet`, `loadTvSky`, `readNamed`). It is a place to drive or fly about in, no more: these games have no
//! course and no checkpoints, and what their own objectives are is in their executables, which are not read.
//!
//! The files (OpenPhotex `tv::lvl`, `tv::def`, `tv::nav`, `tv::hb_nav`; the rules are JSTrackViewer's):
//! `LEVELS\<level>.LVL` the manifest; `DATA\<level>.RAW` heights, one byte a corner, 256 by 256 or 128 by 128 in
//! Hellbender; `DATA\<level>.CLR` the tile each cell draws (one byte: six bits of tile, two of turn, or MTM's two);
//! `<level>.ACT` the level palette, `DATA\<level>.TEX` the tile list, `ART\*.RAW` the tiles; `<level>.DEF` the objects
//! (definitions and placements, `MODELS\*.BIN`); `DATA\<level>.NAV` the navigation points, whose start point is where
//! the player begins; the sky, a 64 by 64 texture in palette slots 240 to 254 coloured by the sky `.ACT`.
//!
//! The world is MTM's shape: a square of cells, wrapping. A Hellbender level is 128 cells a side, half MTM's, so it is
//! laid out twice each way to fill MTM's 256 (`tile_grid`), its objects with it. A cell is MTM's 32 ft; a height step
//! is 1 ft in Terminal Velocity and Fury3 and 2 ft in Hellbender; a model unit is 1/128 (TV, Fury3) or 1/64
//! (Hellbender) of MTM's. Objects stand where each engine puts them (`settle_tv_placement`).
//!
//! What the port decides (OpenMTM2's): MTM2's trucks drive it with MTM2's physics; the ground is Dirt everywhere and
//! there is no water; objects are drawn and not collided with; the ground boxes (`.RA0`, `.RA1`, `.CL0`) are drawn
//! and solid; the sky is the level's own, a ceiling fixed in the world at `SKY_CEILING_FT` over the lowest ground,
//! which can be flown up to. Not built (as in OpenMTM2): tunnel levels, Terminal Velocity's chamber ceilings,
//! Hellbender's cavern and what stands in it, its moving terrain, powerups, texture animation, star-field skies.

use crate::art::{load_art_texture, ArtOptions};
use crate::ground_box_mesh::{build_ground_box_mesh, GroundBoxOptions};
use crate::level::{GroundBoxLayers, LoadError};
use crate::model::decode_model;
use crate::palette::PaletteResolver;
use crate::pod_set::PodSet;
use crate::render_data::*;
use crate::sim_data::*;
use crate::terrain_mesh::{build_terrain_atlas, build_terrain_mesh, TerrainInput, TileImage};
use crate::track::{add_truck, link_model_textures, BuildOptions, Clock, ReplayTable, TrackBuild};
use crate::truck::build_trucks;
use openphotex::model::bin::{parse_bin, BinKind};
use openphotex::mtm::sit::parse_tex_list;
use openphotex::pod::pod_path_title;
use openphotex::texture::raw::{decode_raw_texture, raw_texture_side, DecodeRawTextureOptions, RawTextureFamily};
use openphotex::texture::sky::{sky_gradient, sky_horizon};
use openphotex::tv::def::{def_placement_to_editor, parse_def, TR_ANGLE_TO_RAD};
use openphotex::tv::hb_nav::parse_hb_nav_points;
use openphotex::tv::lvl::{is_null_asset_name, parse_tv_lvl, TvLvl, TvLvlOrigin};
use openphotex::tv::nav::parse_nav_points;
use openphotex_sim::mtm2::math::euler_matrix;
use openphotex_sim::mtm2::world::terrain::{create_terrain, create_terrain_ft, terrain_height_at};
use std::collections::{BTreeSet, HashMap};

const GRID: usize = 256;
const CELL_FT: f64 = 32.0;
/// JSTrackViewer's editor units to a cell, in which OpenPhotex gives positions.
const EDITOR_PER_CELL: f64 = 64.0;
/// World units per height step, in all three games.
const WORLD_PER_STEP: f64 = (1 << 15) as f64;
/// The sky's height over the level's lowest ground, feet: above the highest a heightfield can reach. The port's.
pub const SKY_CEILING_FT: f64 = 640.0;
/// The sky art's palette slots, and where the sky `.ACT` keeps their sixteen colours (as MTM1's flat sky).
const SKY_FIRST_SLOT: usize = 240;
/// How high over the ground the player's truck is set down, as on MTM2's grids, and the fly-by camera's eye.
const GRID_RIDE_FT: f64 = 6.0;
const DIRT: i32 = 200;
/// A tunnel level's first line.
const LVL_KIND_TUNNEL: i64 = 1;
/// The bytes a cell's box takes in a `.CL0`: six faces of two.
const CL0_BYTES: usize = 12;

/// Feet to a height step, and a model's size against an MTM model's, by the level's kind (`TV_SCALES`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TvScale {
    pub height_ft: f64,
    pub model: f64,
}

/// `TV_SCALES["TV/F3"]` and `TV_SCALES.HB`.
pub fn tv_scale(origin: TvLvlOrigin) -> TvScale {
    match origin {
        TvLvlOrigin::TvF3 => TvScale { height_ft: 1.0, model: 1.0 / 128.0 },
        TvLvlOrigin::Hb => TvScale { height_ft: 2.0, model: 1.0 / 64.0 },
    }
}

/// World units per cell (`WORLD_PER_CELL`): Terminal Velocity and Fury3, and Hellbender's 16.16 at 8 a cell.
fn world_per_cell(origin: TvLvlOrigin) -> f64 {
    match origin {
        TvLvlOrigin::TvF3 => (1 << 20) as f64,
        TvLvlOrigin::Hb => 8.0 * 65536.0,
    }
}

/// The Terminal Velocity and Fury3 logics the engine lifts by half the model radius: the flyers (`FLYER_LOGICS`).
fn is_flyer(logic: Option<f64>) -> bool {
    matches!(logic, Some(l) if [2.0, 4.0, 7.0, 8.0].contains(&l))
}

/// `titleOf`: a name's file title, upper case.
fn title_of(name: Option<&str>) -> String {
    pod_path_title(name.unwrap_or("")).to_uppercase()
}

/// `stemOf`: the title without its extension.
fn stem_of(name: Option<&str>) -> String {
    let t = title_of(name);
    match t.rfind('.') {
        Some(i) => t[..i].to_string(),
        None => t,
    }
}

fn read(vfs: &PodSet, path: &str) -> Option<Vec<u8>> {
    vfs.read(path).ok().flatten()
}

/// A file a level names: in `folder` first, then by its own name (`readNamed`).
fn read_named(vfs: &PodSet, folder: &str, name: Option<&str>) -> Option<Vec<u8>> {
    let title = title_of(name);
    if is_null_asset_name(Some(&title)) {
        return None;
    }
    read(vfs, &format!("{folder}\\{title}")).or_else(|| read(vfs, name.unwrap_or("null")))
}

/// `Number.parseInt` of a line: its leading integer, if any.
fn leading_int(s: &str) -> Option<i64> {
    let s = s.trim_start();
    let (sign, rest) = match s.as_bytes().first() {
        Some(b'-') => (-1, &s[1..]),
        Some(b'+') => (1, &s[1..]),
        _ => (1, s),
    };
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse::<i64>().ok().map(|n| n * sign)
}

/// Whether a level's manifest is one that can be built: a complete Terminal Velocity, Fury3 or Hellbender level on the
/// surface (a heightfield, not a tunnel's spine). The parsed level, or `None` (`drivableTvLevel`).
pub fn drivable_tv_level(bytes: &[u8]) -> Option<TvLvl> {
    let lvl = parse_tv_lvl(bytes).ok()?;
    if !lvl.complete {
        return None;
    }
    let head: String = bytes.iter().take(16).map(|&b| b as char).collect();
    let first = head.split(['\r', '\n']).next().unwrap_or("").trim();
    if leading_int(first) == Some(LVL_KIND_TUNNEL) {
        return None;
    }
    let raw = title_of(lvl.raw_or_tnl_name.as_deref());
    if !raw.ends_with(".RAW") || is_null_asset_name(Some(&raw)) {
        return None;
    }
    Some(lvl)
}

/// A level's `.CLR` as MTM's words (bits 0 to 11 the tile, 14 and 15 the quarter turns) (`tvClrWords`). One byte a
/// cell packs six bits of tile and two of turn when the level has no more than 64 tiles, and Terminal Velocity and
/// Fury3 turn their tiles one step back from MTM's (JSTrackViewer's `readCell` and `effectiveRot`).
pub fn tv_clr_words(clr: Option<&[u8]>, texture_count: usize, origin: TvLvlOrigin, grid: usize) -> Vec<u16> {
    let cells = grid * grid;
    let mut out = vec![0u16; cells];
    let Some(clr) = clr.filter(|c| !c.is_empty()) else { return out };
    if clr.len() >= cells * 2 {
        for (i, w) in out.iter_mut().enumerate() {
            *w = clr[i * 2] as u16 | (clr[i * 2 + 1] as u16) << 8;
        }
        return out;
    }
    let back = if origin == TvLvlOrigin::Hb { 0 } else { 3 };
    for (i, &b) in clr.iter().enumerate().take(cells) {
        let tile = (b & 0x3f) as usize;
        out[i] = if texture_count > 0 && texture_count <= 64 && tile < texture_count {
            tile as u16 | ((((b >> 6) as u16 + back) & 3) << 14)
        } else if texture_count > 0 {
            (b as usize).min(texture_count - 1) as u16
        } else {
            0
        };
    }
    out
}

/// A level's own square grid of `side` cells (128 or 256) laid out to fill MTM's 256 by 256, repeating as the world
/// wraps (`tileGrid`).
pub fn tile_grid<T: Copy + Default>(values: &[T], side: usize) -> Vec<T> {
    if side == GRID {
        return values.to_vec();
    }
    let mut out = vec![T::default(); GRID * GRID];
    for row in 0..GRID {
        for col in 0..GRID {
            out[row * GRID + col] = values[(row % side) * side + (col % side)];
        }
    }
    out
}

/// `tileGrid` for a grid of `bytes`-long records (`tileRecords`).
pub fn tile_records(values: &[u8], side: usize, bytes: usize) -> Vec<u8> {
    if side == GRID {
        return values.to_vec();
    }
    let mut out = vec![0u8; GRID * GRID * bytes];
    for row in 0..GRID {
        for col in 0..GRID {
            let from = ((row % side) * side + (col % side)) * bytes;
            let to = (row * GRID + col) * bytes;
            out[to..to + bytes].copy_from_slice(&values[from..from + bytes]);
        }
    }
    out
}

/// The engine's model radius, in world units (TV GAME.EXE 0x22df0, Fury3 0x40bf80, HELLBEND.EXE 0x404d40): per axis
/// the larger of |min| and |max| over the raw vertices at `raw * 65536 / magnify`, then the length of that corner
/// (`binCornerRadius`). What the engine writes over a definition's hit radius. `None` for a model with no vertices.
pub fn bin_corner_radius(bytes: Option<&[u8]>) -> Option<f64> {
    let bytes = bytes.filter(|b| !b.is_empty())?;
    let bin = parse_bin(bytes).ok()?;
    let magnify = bin.magnify.filter(|&m| m > 0)?;
    if bin.kind != BinKind::Mrgl || bin.vertices.is_empty() {
        return None;
    }
    let mut extent = [0f64; 3];
    let scale = 65536.0 / magnify as f64;
    for (i, &v) in bin.vertices.iter().enumerate() {
        extent[i % 3] = extent[i % 3].max((v as f64 * scale).abs());
    }
    Some((extent[0] * extent[0] + extent[1] * extent[1] + extent[2] * extent[2]).sqrt().round())
}

/// A ground box's lower and upper heights, feet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TvBoxSpan {
    pub lower_ft: f64,
    pub upper_ft: f64,
}

/// What `settle_tv_placement` reads of the level: its kind, its height step, its ground and its ground boxes.
pub struct TvPlacementLevel<'a> {
    pub origin: TvLvlOrigin,
    pub height_ft: f64,
    pub ground_at: &'a dyn Fn(f64, f64) -> f64,
    pub box_at: Option<&'a dyn Fn(f64, f64) -> Option<TvBoxSpan>>,
}

/// Where an engine puts a placement, in feet `[x, y, z]`, from where the file stores it (`stored`, feet)
/// (`settleTvPlacement`). `logic` and `offset` (X, Y, Z, world units) are the definition's.
///
/// Terminal Velocity and Fury3 ignore the stored height on a surface level: the object goes on the ground at (x, z),
/// plus the definition's Y offset, plus half the model radius for the flyers. Hellbender keeps the stored height,
/// raises it to the ground when it is below, and onto the top of a ground box it is inside; it adds no Y offset and
/// lifts nothing. All three add the X and Z offsets.
pub fn settle_tv_placement(stored: [f64; 3], logic: Option<f64>, offset: [f64; 3], radius: Option<f64>, level: &TvPlacementLevel) -> [f64; 3] {
    let [x, stored_y, z] = stored;
    let per_cell = world_per_cell(level.origin);
    let (ox, oz) = (offset[0] / per_cell * CELL_FT, offset[2] / per_cell * CELL_FT);
    let ground = (level.ground_at)(x, z);
    if level.origin != TvLvlOrigin::Hb {
        let lift = match radius {
            Some(r) if is_flyer(logic) && r != 0.0 => r / 2.0,
            _ => 0.0,
        };
        return [x + ox, ground + ((offset[1] + lift) / WORLD_PER_STEP) * level.height_ft, z + oz];
    }
    let mut y = stored_y;
    if y < ground {
        y = ground;
    } else if let Some(b) = level.box_at.and_then(|f| f(x, z)) {
        if y >= b.lower_ft && y < b.upper_ft {
            y = b.upper_ft;
        }
    }
    [x + ox, y, z + oz]
}

/// A position OpenPhotex gives in JSTrackViewer's editor space, `[x, z, height steps]`, as game feet `[x, y, z]`
/// (`tvEditorToFeet`).
pub fn tv_editor_to_feet(p: [f64; 3], height_ft: f64) -> [f64; 3] {
    [(p[0] / EDITOR_PER_CELL) * CELL_FT, p[2] * height_ft, (p[1] / EDITOR_PER_CELL) * CELL_FT]
}

/// The level's sky as a flat ceiling (render/track-scene.js `createFlatSky`), or a plain one of the horizon colour
/// (`loadTvSky`). The ceiling is `ceiling_ft`.
fn load_tv_sky(vfs: &PodSet, lvl: &TvLvl, palette: Option<&[u8]>, ceiling_ft: f64, textures: &mut Vec<Texture>) -> Sky {
    let act = if is_null_asset_name(Some(&title_of(lvl.sky_act_name.as_deref()))) { None } else { read_named(vfs, "ART", lvl.sky_act_name.as_deref()) };
    let gradient = act.as_deref().and_then(|a| sky_gradient(Some(a)));
    let horizon = gradient.as_deref().map(sky_horizon).map(|h| h.map(|c| c.unwrap_or(0))).unwrap_or([0, 0, 0]);
    let mut push = |t: Texture| {
        textures.push(t);
        textures.len() - 1
    };
    let plain = |push: &mut dyn FnMut(Texture) -> usize| {
        let texture = push(Texture { name: "TVSKY".into(), width: 1, height: 1, rgba: vec![horizon[0], horizon[1], horizon[2], 255], source: ArtSource::Generated, has_alpha: false });
        Sky { name: "TVSKY".into(), texture, flat_horizon: Some(horizon), flat_ceiling_ft: Some(ceiling_ft) }
    };
    let name = title_of(lvl.sky_name.as_deref());
    if !name.ends_with(".RAW") || is_null_asset_name(Some(&name)) {
        return plain(&mut push);
    }
    let Some(raw) = read_named(vfs, "ART", Some(&name)).filter(|r| raw_texture_side(r.len(), RawTextureFamily::Classic) != 0) else {
        return plain(&mut push);
    };
    let mut colours = vec![0u8; 768];
    if let Some(p) = palette {
        let n = p.len().min(768);
        colours[..n].copy_from_slice(&p[..n]);
    }
    if let Some(g) = &gradient {
        let at = SKY_FIRST_SLOT * 3;
        let n = g.len().min(768 - at);
        colours[at..at + n].copy_from_slice(&g[..n]);
    }
    let Ok(image) = decode_raw_texture(&raw, &colours, DecodeRawTextureOptions::default()) else { return plain(&mut push) };
    let stem = stem_of(Some(&name));
    let texture = push(Texture { name: stem.clone(), width: image.width as u32, height: image.height as u32, rgba: image.rgba, source: ArtSource::Raw, has_alpha: false });
    Sky { name: stem, texture, flat_horizon: Some(horizon), flat_ceiling_ft: Some(ceiling_ft) }
}

/// The view a level is built through: its own game's archives first (the catalogue's `scope`, asset-worker.js
/// `scoped`), by the family of the archive that holds it.
pub fn tv_level_view(vfs: &PodSet, lvl_path: &str) -> PodSet {
    match vfs.find(lvl_path).and_then(|h| h.mount.family.clone()) {
        Some(f) if f == "TV" || f == "HB" => vfs.scoped(&f),
        _ => vfs.clone(),
    }
}

/// `buildTvTrackRender`: the level at `lvl_path` (`LEVELS\<level>.LVL`), through its own view (`tv_level_view`).
pub(crate) fn build_tv_track(vfs: &PodSet, lvl_path: &str, opts: &BuildOptions, mut clock: Clock) -> Result<TrackBuild, LoadError> {
    let lvl = read(vfs, lvl_path)
        .and_then(|b| drivable_tv_level(&b))
        .ok_or_else(|| LoadError::Invalid(format!("{lvl_path} is not a Terminal Velocity, Fury3 or Hellbender surface level")))?;
    let origin = lvl.origin;
    let hb = origin == TvLvlOrigin::Hb;
    let scales = tv_scale(origin);
    let title = title_of(Some(lvl_path));
    let mut missing: BTreeSet<String> = BTreeSet::new();
    let mtm = vfs.scoped("MTM");
    clock.lap("level");

    let raw = read_named(vfs, "DATA", lvl.raw_or_tnl_name.as_deref());
    let side = raw.as_ref().map_or(0, |r| (r.len() as f64).sqrt().round() as usize);
    let raw = match raw {
        Some(r) if side > 0 && side * side == r.len() && GRID.is_multiple_of(side) => r,
        _ => {
            return Err(LoadError::Invalid(format!(
                "{title}: its heightfield {} is missing or not a square that fills the world",
                lvl.raw_or_tnl_name.as_deref().unwrap_or("null")
            )))
        }
    };
    // How many times the level repeats each way inside MTM's world, and its own width in feet.
    let repeats = GRID / side;
    let span_ft = side as f64 * CELL_FT;
    let heights = tile_grid(&raw, side);
    // Hellbender's step is MTM's 2 ft, so its heights are MTM's as they are; Terminal Velocity's go in feet.
    let heights_ft: Option<Vec<f32>> = (scales.height_ft != 2.0).then(|| heights.iter().map(|&h| (h as f64 * scales.height_ft) as f32).collect());
    let act = read_named(vfs, "ART", lvl.act_name.as_deref());
    let palette: Option<Vec<u8>> = act.map(|a| a[..a.len().min(768)].to_vec());
    let palettes = PaletteResolver::new(vfs, origin.as_str(), palette.as_deref());

    // The ground's tiles.
    let texture_names: Vec<String> = read_named(vfs, "DATA", lvl.tex_name.as_deref()).map(|b| parse_tex_list(&b)).unwrap_or_default();
    let decoded: Vec<Option<Texture>> = texture_names.iter().map(|n| load_art_texture(vfs, n, Some(&palettes), ArtOptions { kind: openphotex::texture::palette_rank::PaletteTextureKind::Terrain, ..Default::default() })).collect();
    for (n, t) in texture_names.iter().zip(&decoded) {
        if t.is_none() {
            missing.insert(format!("ART\\{}", title_of(Some(n))));
        }
    }
    let tiles: Vec<Option<TileImage>> = decoded.into_iter().map(|t| t.map(|t| TileImage { width: t.width as usize, height: t.height as usize, rgba: t.rgba, legacy_width: 0 })).collect();
    let mut atlas = build_terrain_atlas(&tiles, 0, false);
    drop(tiles);
    // Every tile is Dirt, as the simulation has it (`slotValues`).
    atlas.atlas.slot_values = vec![DIRT; atlas.atlas.rects.len()];
    atlas.atlas.slot_names = texture_names.clone();
    let clr_bytes = read_named(vfs, "DATA", lvl.clr_name.as_deref());
    let clr = tile_grid(&tv_clr_words(clr_bytes.as_deref(), texture_names.len(), origin, side), side);
    let tile_inset = if opts.tile_overlap == Some(false) { 0.0 } else { 2.0 };
    let terrain_mesh = build_terrain_mesh(&TerrainInput {
        heights: Some(&heights),
        heights_ft: heights_ft.as_deref(),
        clr: &clr,
        lte: None,
        atlas: &atlas,
        footprint: None,
        hidden: None,
        tile_inset,
        grid: GRID,
    });
    // The ground boxes (the buildings and walls a level is built of), found by the heightfield's name as MTM's are:
    // `.RA0` and `.RA1` the lower and upper heights of each cell's box, `.CL0` its six faces' tiles.
    let box_stem = stem_of(lvl.raw_or_tnl_name.as_deref());
    let box_file = |extension: &str, per_cell: usize| read(vfs, &format!("DATA\\{box_stem}{extension}")).filter(|d| d.len() == side * side * per_cell);
    let (ra0_own, ra1_own, cl0_own) = (box_file(".RA0", 1), box_file(".RA1", 1), box_file(".CL0", CL0_BYTES));
    let (ra0, ra1) = match (&ra0_own, &ra1_own) {
        (Some(a), Some(b)) => (Some(tile_grid(a, side)), Some(tile_grid(b, side))),
        _ => (None, None),
    };
    let cl0 = if ra0.is_some() { cl0_own.as_ref().map(|c| tile_records(c, side, CL0_BYTES)) } else { None };
    let ground_boxes = if ra0.is_some() {
        let layers = GroundBoxLayers { ra0: ra0.clone(), ra1: ra1.clone(), cl0, depth: 8, step_ft: scales.height_ft, base_ft: 0.0 };
        build_ground_box_mesh(&layers, &atlas, &GroundBoxOptions { lte: None, heights: Some(&heights), heights_ft: heights_ft.as_deref(), footprint: None, drawn: None, tile_inset, grid: GRID })
    } else {
        None
    };
    let terrain = match &heights_ft {
        Some(ft) => create_terrain_ft(ft.clone(), None, None, GRID),
        None => create_terrain(heights.clone(), None, GRID),
    }
    .map_err(|e| LoadError::Invalid(e.0))?;
    let ground_at = |x: f64, z: f64| terrain_height_at(&terrain, x, z);
    clock.lap("terrain");

    // The objects: each placement of a definition that names a model, where its engine puts it.
    let mut models: HashMap<String, Option<Model>> = HashMap::new();
    let mut model_order: Vec<String> = Vec::new();
    let mut objects: Vec<(String, PlacedObject)> = Vec::new();
    let mut originals: Vec<[f64; 6]> = Vec::new();
    let mut radii: HashMap<String, Option<f64>> = HashMap::new();
    let box_at = |x: f64, z: f64| -> Option<TvBoxSpan> {
        let (ra0, ra1) = (ra0.as_ref()?, ra1.as_ref()?);
        let col = ((x / CELL_FT).floor() as i64).rem_euclid(GRID as i64) as usize;
        let row = ((z / CELL_FT).floor() as i64).rem_euclid(GRID as i64) as usize;
        let upper = ra1[row * GRID + col];
        (upper >= 1).then(|| TvBoxSpan { lower_ft: ra0[row * GRID + col] as f64 * scales.height_ft, upper_ft: upper as f64 * scales.height_ft })
    };
    let level = TvPlacementLevel { origin, height_ft: scales.height_ft, ground_at: &ground_at, box_at: ra0.is_some().then_some(&box_at as &dyn Fn(f64, f64) -> Option<TvBoxSpan>) };
    let def = if is_null_asset_name(Some(&title_of(lvl.def_name.as_deref()))) { None } else { read_named(vfs, "DATA", lvl.def_name.as_deref()) }.and_then(|b| parse_def(&b));
    if let Some(def) = &def {
        for (index, placement) in def.placements.iter().enumerate() {
            originals.push([0.0; 6]);
            let d = placement.def_index;
            let definition = (d >= 0.0 && d.fract() == 0.0).then(|| def.definitions.get(d as usize)).flatten();
            let Some(definition) = definition else { continue };
            let file = title_of(Some(&definition.bin_for_hydration));
            if placement.strength == 0.0 || !file.ends_with(".BIN") {
                continue;
            }
            // Below zero a Hellbender placement stands in the cavern, which is not built.
            if hb && placement.y < 0.0 {
                continue;
            }
            if !models.contains_key(&file) {
                let data = read(vfs, &format!("MODELS\\{file}"));
                if data.is_none() {
                    missing.insert(format!("MODELS\\{file}"));
                }
                models.insert(file.clone(), data.and_then(|b| decode_model(&b, &file, scales.model)));
                model_order.push(file.clone());
            }
            if models.get(&file).and_then(|m| m.as_ref()).is_none_or(|m| m.meshes.is_empty()) {
                continue;
            }
            let stored = tv_editor_to_feet(def_placement_to_editor(placement, definition, side as f64, origin.as_str()), scales.height_ft);
            let simple = title_of(definition.simple_asset.as_deref());
            let radius = if simple.ends_with(".BIN") {
                *radii.entry(simple.clone()).or_insert_with(|| bin_corner_radius(read(vfs, &format!("MODELS\\{simple}")).as_deref()))
            } else {
                None
            };
            let offset = [definition.ground_offset_x, definition.ground_offset_y, definition.ground_offset_z];
            let pos = settle_tv_placement(stored, definition.logic, offset, radius, &level);
            let (theta, phi, psi) = (placement.pitch * TR_ANGLE_TO_RAD, placement.roll * TR_ANGLE_TO_RAD, placement.yaw * TR_ANGLE_TO_RAD);
            originals[index] = [pos[0], pos[1], pos[2], theta, phi, psi];
            let rotation = euler_matrix(theta, phi, psi);
            // Once in every copy of the level.
            for i in 0..repeats {
                for j in 0..repeats {
                    objects.push((
                        file.clone(),
                        PlacedObject {
                            model: 0,
                            kind: ObjectKind::Box(0),
                            sit_index: Some(index),
                            matrix: to_scene_matrix(&rotation, &[pos[0] + i as f64 * span_ft, pos[1], pos[2] + j as f64 * span_ft]),
                            billboard: false,
                            forest: false,
                            tree: None,
                            moving: false,
                            crush: None,
                            frame_seconds: None,
                            far: None,
                            tilt: None,
                        },
                    ));
                }
            }
        }
    }
    model_order.retain(|f| models.get(f).and_then(|m| m.as_ref()).is_some_and(|m| !m.meshes.is_empty()));
    let mut model_textures: HashMap<String, Texture> = HashMap::new();
    let mut texture_order: Vec<String> = Vec::new();
    let mut tried: std::collections::HashSet<String> = std::collections::HashSet::new();
    for file in &model_order {
        let Some(Some(model)) = models.get(file) else { continue };
        for mesh in &model.meshes {
            let names: Vec<&String> = if mesh.texture_frames.is_empty() { vec![&mesh.texture_name] } else { mesh.texture_frames.iter().collect() };
            for name in names {
                if name.is_empty() || !tried.insert(name.clone()) {
                    continue;
                }
                match load_art_texture(vfs, name, Some(&palettes), ArtOptions { cutout: mesh.cutout, ..Default::default() }) {
                    Some(t) => {
                        model_textures.insert(name.clone(), t);
                        texture_order.push(name.clone());
                    }
                    None => {
                        missing.insert(format!("ART\\{name}"));
                    }
                }
            }
        }
    }
    clock.lap("objects");

    // Where the player begins: the level's start point, else the middle of the map.
    let nav_bytes = if is_null_asset_name(Some(&title_of(lvl.nav_name.as_deref()))) { None } else { read_named(vfs, "DATA", lvl.nav_name.as_deref()) };
    let start_point: Option<([f64; 3], f64)> = nav_bytes.and_then(|b| {
        if hb {
            parse_hb_nav_points(&b, side as f64).into_iter().find(|p| p.type_name == "Start point" && !p.position_is_placeholder).map(|p| (p.position, p.heading))
        } else {
            parse_nav_points(&b, side as f64).into_iter().find(|p| p.type_name == "Start point").map(|p| (p.position, p.heading))
        }
    });
    let at = start_point.map_or([span_ft / 2.0, 0.0, span_ft / 2.0], |(p, _)| tv_editor_to_feet(p, scales.height_ft));
    let heading = start_point.map_or(0.0, |(_, h)| h * TR_ANGLE_TO_RAD);
    let start = [at[0], ground_at(at[0], at[2]) + GRID_RIDE_FT, at[2]];

    // The render data.
    let mut render = RenderData {
        game: if hb { "HB".into() } else { "TV".into() },
        title: Some(title.clone()),
        track_name: Some(lvl.display_name.clone().unwrap_or_else(|| stem_of(Some(&title)))),
        music_name: None,
        terrain: terrain_mesh,
        ground_boxes,
        tile_overlap: opts.tile_overlap != Some(false),
        world_cells: GRID as u32,
        world_ft: GRID as f64 * CELL_FT,
        // The fly-by begins at the start point, looking the way it faces.
        viewpoint: Some((start, [start[0] + heading.sin() * 100.0, start[1], start[2] + heading.cos() * 100.0])),
        ..Default::default()
    };
    let mut scope: HashMap<String, TextureId> = HashMap::new();
    for n in texture_order {
        let mut t = model_textures.remove(&n).unwrap();
        t.name = n.clone();
        scope.insert(n, render.textures.len());
        render.textures.push(t);
    }
    render.texture_index = scope.clone();
    let mut model_ids: HashMap<String, ModelId> = HashMap::new();
    for name in &model_order {
        if let Some(Some(mut m)) = models.remove(name) {
            link_model_textures(&mut m, &scope);
            model_ids.insert(name.clone(), render.models.len());
            render.models.push(m);
        }
    }
    render.objects = objects
        .into_iter()
        .filter_map(|(name, mut o)| {
            o.model = *model_ids.get(&name)?;
            Some(o)
        })
        .collect();
    render.model_index = model_ids;

    // MTM2's trucks, blimp and helicopter.
    let truck_palettes = PaletteResolver::new(&mtm, "MTM2", None);
    crate::evo_track::add_race_vehicles(&mut render, &mtm, &truck_palettes);
    let lowest = heights.iter().copied().min().unwrap_or(0) as f64;
    render.sky = Some(load_tv_sky(vfs, &lvl, palette.as_deref(), lowest * scales.height_ft + SKY_CEILING_FT, &mut render.textures));
    let built = build_trucks(&mtm, &opts.truck_files, &truck_palettes);
    let mut truck_models = Vec::new();
    for (file, b) in built {
        truck_models.push((file, b.as_ref().map(|b| b.sim.clone())));
        if let Some(b) = b {
            add_truck(&mut render, b);
        }
    }
    clock.lap("trucks");

    let sim = TrackSim {
        heights: if heights_ft.is_some() { None } else { Some(heights) },
        heights_ft,
        world_cells: GRID,
        // No surface table is read for these games: one tile slot, Dirt, and `dirt_everywhere` keeps MTM2's level
        // rules off the ground (worker/sim-worker.js): its ground at exactly 0 ft is Default and its ground under the
        // level water.
        clr: vec![0; GRID * GRID],
        texture_values: vec![DIRT],
        dirt_everywhere: true,
        // There is no water.
        water_level_ft: Some(-1e6),
        ra0,
        ra1,
        ground_box_step_ft: Some(scales.height_ft),
        grid: vec![GridSlot { file: String::new(), pos: start, heading }],
        truck_models,
        ..Default::default()
    };
    Ok(TrackBuild {
        sim,
        render,
        problems: missing.into_iter().collect(),
        notices: Vec::new(),
        timings: clock.stages,
        sounds: Default::default(),
        replay: ReplayTable { boxes: Vec::new(), originals },
    })
}

/// OpenMTM2's tests/tv-levels.test.mjs.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_a_cell_is_32_ft_a_height_step_1_ft_in_tv_and_2_ft_in_hellbender() {
        assert_eq!(tv_editor_to_feet([64.0, 128.0, 10.0], tv_scale(TvLvlOrigin::TvF3).height_ft), [32.0, 10.0, 64.0]);
        assert_eq!(tv_editor_to_feet([32.0, 0.0, 10.0], tv_scale(TvLvlOrigin::Hb).height_ft), [16.0, 20.0, 0.0]);
        assert_eq!(tv_scale(TvLvlOrigin::TvF3).model, 1.0 / 128.0);
        assert_eq!(tv_scale(TvLvlOrigin::Hb).model, 1.0 / 64.0);
    }

    #[test]
    fn placements_settle_where_each_engine_puts_them() {
        let flat = |_: f64, _: f64| 10.0;
        let tv = TvPlacementLevel { origin: TvLvlOrigin::TvF3, height_ft: 1.0, ground_at: &flat, box_at: None };
        let off = |y: f64, x: f64| [x, y, 0.0];
        // Terminal Velocity: on the ground whatever the file says, plus the Y offset, plus half the radius for a flyer.
        assert_eq!(settle_tv_placement([5.0, 99.0, 5.0], Some(0.0), off(0.0, 0.0), Some(65536.0), &tv), [5.0, 10.0, 5.0]);
        assert_eq!(settle_tv_placement([5.0, 99.0, 5.0], Some(0.0), off((1 << 15) as f64, 0.0), Some(65536.0), &tv), [5.0, 11.0, 5.0]);
        assert_eq!(settle_tv_placement([5.0, 99.0, 5.0], Some(4.0), off(0.0, 0.0), Some(65536.0), &tv), [5.0, 11.0, 5.0]);
        assert_eq!(settle_tv_placement([5.0, 99.0, 5.0], Some(0.0), off(0.0, (1 << 20) as f64), None, &tv), [37.0, 10.0, 5.0], "an X offset of a cell is 32 ft");
        // Hellbender: the stored height, raised to the ground or onto a box it is inside; no Y offset, no lift.
        let boxed = |_: f64, _: f64| Some(TvBoxSpan { lower_ft: 10.0, upper_ft: 30.0 });
        let hb = TvPlacementLevel { origin: TvLvlOrigin::Hb, height_ft: 2.0, ground_at: &flat, box_at: Some(&boxed) };
        assert_eq!(settle_tv_placement([5.0, 4.0, 5.0], Some(4.0), off((1 << 20) as f64, 0.0), Some(65536.0), &hb), [5.0, 10.0, 5.0]);
        assert_eq!(settle_tv_placement([5.0, 20.0, 5.0], Some(0.0), off(0.0, 0.0), None, &hb), [5.0, 30.0, 5.0]);
        assert_eq!(settle_tv_placement([5.0, 50.0, 5.0], Some(0.0), off(0.0, 0.0), None, &hb), [5.0, 50.0, 5.0]);
    }

    #[test]
    fn the_tile_grid_one_byte_is_six_bits_of_tile_and_two_of_turn_two_bytes_are_mtms_word() {
        let mut one = vec![0u8; 65536];
        one[0] = 5;
        one[1] = 5 | (1 << 6);
        one[2] = 200;
        assert_eq!(tv_clr_words(Some(&one), 40, TvLvlOrigin::TvF3, GRID)[0], 5 | (3 << 14));
        assert_eq!(tv_clr_words(Some(&one), 40, TvLvlOrigin::TvF3, GRID)[1], 5);
        assert_eq!(tv_clr_words(Some(&one), 40, TvLvlOrigin::Hb, GRID)[1], 5 | (1 << 14));
        assert_eq!(tv_clr_words(Some(&one), 100, TvLvlOrigin::TvF3, GRID)[2], 99, "more than 64 tiles: the byte is the tile, held to the table");
        let mut two = vec![0u8; 131072];
        two[0] = 0x34;
        two[1] = 0xc1;
        assert_eq!(tv_clr_words(Some(&two), 40, TvLvlOrigin::Hb, GRID)[0], 0xc134);
        assert_eq!(tv_clr_words(None, 40, TvLvlOrigin::Hb, GRID).len(), 65536);
    }

    #[test]
    fn a_tunnel_level_an_unfinished_manifest_and_an_mtm_level_are_not_levels_to_drive() {
        let enc = |lines: &[String]| lines.join("\r\n").into_bytes();
        let mut lines: Vec<String> = vec!["NULL.XXX".into(); 24];
        lines[0] = "4".into();
        lines[2] = "CITY.RAW".into();
        assert!(drivable_tv_level(&enc(&lines)).is_some());
        let mut tunnel = lines.clone();
        tunnel[0] = "1".into();
        assert!(drivable_tv_level(&enc(&tunnel)).is_none(), "a tunnel by its first line");
        let mut spine = lines.clone();
        spine[2] = "CITY.TNL".into();
        assert!(drivable_tv_level(&enc(&spine)).is_none(), "a tunnel by its spine");
        assert!(drivable_tv_level(&enc(&lines[..8])).is_none());
    }

    #[test]
    fn a_level_of_128_cells_is_laid_out_twice_each_way_to_fill_the_world() {
        let mut small = vec![0u8; 128 * 128];
        small[0] = 7;
        small[127] = 9;
        small[128 * 5 + 3] = 4;
        let big = tile_grid(&small, 128);
        assert_eq!(big.len(), 65536);
        for (row, col) in [(0, 0), (0, 128), (128, 0), (128, 128)] {
            assert_eq!(big[row * 256 + col], 7);
        }
        assert_eq!(big[127], 9);
        assert_eq!(big[255], 9);
        assert_eq!(big[(128 + 5) * 256 + 128 + 3], 4);
        let full = vec![3u8; 65536];
        assert_eq!(tile_grid(&full, 256), full);
        let records: Vec<u8> = (0..128 * 128 * 2).map(|i| (i % 251) as u8).collect();
        let tiled = tile_records(&records, 128, 2);
        assert_eq!(tiled.len(), 65536 * 2);
        assert_eq!(&tiled[(128 * 256 + 129) * 2..(128 * 256 + 129) * 2 + 2], &records[2..4]);
    }

    use crate::catalog::build_catalog;
    use crate::install::mount_file_as;
    use std::path::PathBuf;

    /// A game's archive as tests/tv-levels.test.mjs mounts it (`ARCHIVES`), when it is under ~/games.
    fn mounted(game: &str) -> Option<PodSet> {
        let root = std::env::var_os("OPENMTM2_GAMES").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("games"));
        let path = match game {
            "TV" => root.join("tv").join("CDROM.POD"),
            _ => root.join("hb").join("system").join("GAME.POD"),
        };
        let mount = mount_file_as(&path, &path.file_name()?.to_string_lossy(), game).ok()?;
        Some(PodSet::new(vec![mount]))
    }

    /// A truck set down at `pos` after 240 steps: its height, its height over the ground, and the surface under it.
    fn settle(build: &TrackBuild, pos: [f64; 3]) -> (f64, f64, i32) {
        let o = crate::session::InitOptions::default();
        let mut init = crate::session::session_init(build, "omtm2", 1, &o).expect("init");
        init.trucks.truncate(1);
        init.trucks[0].start.pos = pos;
        let mut session = omc_sim::Session::new(init).expect("session");
        let mut input = omc_sim::StepInput::default();
        for _ in 0..240 {
            session.step(&mut input);
        }
        let s = &session.trucks[0].state;
        let terrain = match (&build.sim.heights_ft, &build.sim.heights) {
            (Some(ft), _) => create_terrain_ft(ft.clone(), None, None, GRID).unwrap(),
            (None, Some(h)) => create_terrain(h.clone(), None, GRID).unwrap(),
            _ => unreachable!(),
        };
        use openphotex_sim::mtm2::Mtm2Ground;
        let surface = session.world.ground.surface(s.pos[0], s.pos[1], s.pos[2]);
        (s.pos[1], s.pos[1] - terrain_height_at(&terrain, s.pos[0], s.pos[2]), surface)
    }

    #[test]
    fn the_surface_levels_are_listed_as_free_roam_only_and_one_builds_and_can_be_driven_on() {
        for (game, label) in [("TV", "TV/F3"), ("HB", "HB")] {
            let Some(vfs) = mounted(game) else { continue };
            let catalog = build_catalog(&vfs);
            assert!(catalog.problems.is_empty(), "{:?}", catalog.problems);
            let levels: Vec<_> = catalog.tracks.iter().filter(|t| t.game == game).collect();
            assert!(levels.len() > 5, "{} levels", levels.len());
            for level in &levels {
                assert_eq!(level.type_label.as_deref(), Some(format!("Level ({label})").as_str()));
                assert!(level.free_roam_only && level.no_tournament && level.race_type == "freeroam" && level.scope.as_deref() == Some(game));
            }
            let build = crate::track::build_track(&vfs, &levels[0].path, &BuildOptions { truck_files: vec!["BIGFOOT.TRK".into()], ..Default::default() }).expect("build");
            let r = &build.render;
            assert!(!r.terrain.mesh.positions.is_empty() && !r.terrain.atlas.rgba.is_empty(), "a ground with its tiles");
            assert!(!r.objects.is_empty() && !r.models.is_empty(), "{} objects", r.objects.len());
            assert!(!r.textures.is_empty(), "model art decoded");
            let sky = r.sky.as_ref().expect("a sky");
            assert!(sky.flat_horizon.is_some() && sky.flat_ceiling_ft.is_some_and(|c| c >= SKY_CEILING_FT), "the sky is a ceiling fixed in the world");
            assert!(build.sim.course.is_empty() && build.sim.checkpoints.is_empty());
            let found = r.models.len() + r.textures.len();
            assert!((build.problems.len() as f64) / ((found + build.problems.len()) as f64) < 0.25, "missing: {:?}", &build.problems[..build.problems.len().min(8)]);
            // Objects stand inside the world, at heights a heightfield can have.
            for o in build.replay.originals.iter().filter(|p| p.iter().any(|&v| v != 0.0)) {
                assert!(o[0] >= 0.0 && o[0] <= 8192.0 && o[2] >= 0.0 && o[2] <= 8192.0 && o[1] >= 0.0 && o[1] < 2000.0, "object at {:?}", &o[..3]);
            }
            // A truck set down at the start point comes to rest on the ground, and is not slowed as if in water.
            let (_, over, surface) = settle(&build, build.sim.grid[0].pos);
            assert!(over.is_finite() && over > 1.0 && over < 12.0, "rests {over} ft over the ground");
            assert_ne!(surface / 100, 13, "no deep water");
        }
    }

    #[test]
    fn hellbender_ground_boxes_are_drawn_and_solid_at_its_own_height_step() {
        let Some(vfs) = mounted("HB") else { return };
        let catalog = build_catalog(&vfs);
        let found = catalog
            .tracks
            .iter()
            .filter(|t| t.game == "HB")
            .filter_map(|t| crate::track::build_track(&vfs, &t.path, &BuildOptions { truck_files: vec!["BIGFOOT.TRK".into()], ..Default::default() }).ok())
            .find(|b| b.render.ground_boxes.is_some())
            .expect("a Hellbender level with ground boxes");
        let (ra0, ra1) = (found.sim.ra0.as_ref().unwrap(), found.sim.ra1.as_ref().unwrap());
        assert!(!found.render.ground_boxes.as_ref().unwrap().positions.is_empty() && ra0.len() == 65536 && ra1.len() == 65536);
        assert_eq!(found.sim.ground_box_step_ft, Some(tv_scale(TvLvlOrigin::Hb).height_ft));
        // The level's own 128 cells are laid out twice each way, its boxes with it.
        let mut boxes = 0;
        for i in 0..65536 {
            if ra0[i] == ra1[i] {
                continue;
            }
            boxes += 1;
            let (row, col) = (i >> 8, i & 255);
            assert_eq!(ra1[((row + 128) & 255) * 256 + ((col + 128) & 255)], ra1[i]);
        }
        assert!(boxes > 0);
        // A truck dropped over a box that stands clear of the ground comes to rest on its top.
        let terrain_at = |i: usize| found.sim.heights_ft.as_ref().map_or_else(|| found.sim.heights.as_ref().unwrap()[i] as f64 * 2.0, |h| h[i] as f64);
        let step = tv_scale(TvLvlOrigin::Hb).height_ft;
        let cell = (0..65536usize)
            .find(|&i| {
                let (row, col) = (i >> 8, i & 255);
                if row < 2 || col < 2 || row > 253 || col > 253 || ra1[i] == ra0[i] {
                    return false;
                }
                let flat = [-257i64, -256, -255, -1, 1, 255, 256, 257].iter().all(|d| {
                    let j = (i as i64 + d) as usize;
                    ra1[j] == ra1[i] && ra0[j] != ra1[j]
                });
                flat && ra1[i] as f64 * step - terrain_at(i) > 12.0
            })
            .expect("a flat roof of boxes to stand on");
        let top = ra1[cell] as f64 * step;
        let (x, z) = ((cell & 255) as f64 * 32.0 + 16.0, (cell >> 8) as f64 * 32.0 + 16.0);
        let (y, _, _) = settle(&found, [x, top + 8.0, z]);
        let over = y - top;
        assert!(over > 3.0 && over < 8.0, "rests {over} ft over the roof at {top} ft");
    }

    #[test]
    fn a_model_radius_is_the_length_of_its_largest_corner() {
        assert_eq!(bin_corner_radius(None), None);
        assert_eq!(bin_corner_radius(Some(&[])), None);
    }
}
