//! A track built for a race, in process, from the PODs: what the session simulates (`TrackBuild::sim`) and what the
//! base look draws (`TrackBuild::render`). Ports OpenMTM2 `src/worker/track-build.js` (`buildTrackRender`,
//! `trackHome`, `boxIsDrawn`, `solidParts`, `replayBoxOrder`, `lakesOf`, `tileLowFt`, `loadSky`, `loadFlatSky`,
//! `loadRaceVehicles`, `courseOf`, `mtm1StadiumCells`, `mtm1EdgeBoxDrawn`) and `rumbleGrid` of `src/game/race-setup.js`.
//! 4x4 Evolution tracks are built by `crate::evo_track`, CPR's road layer by `crate::cpr_road`.
//!
//! The work is spread with rayon: models are decoded, textures decoded and the terrain meshed in parallel; nothing is
//! precomputed for later and nothing is written to disk.
//!
//! Phase 5 hooks (enhanced graphics, not built for the base look), each marked `PHASE 5` below: HD tile stacks and the
//! tiles' normal atlas, terrain and water detail, Smooth terrain (relief mesh), snow cover, ground, cover and puddle
//! maps, lake sheets, HD weather skies, normal and occlusion maps. CP4's vegetation and its walls, the shadow shells,
//! waterfalls with their mist and sounds, and fog volumes are built here. Terminal Velocity, Fury3 and Hellbender
//! levels (`.LVL` tracks) are built by `crate::tv_track`. Not ported yet: CP4's `.CPX` race rules, sound objects and
//! CP3 track lights (Phase 4).

use crate::art::{load_art_texture, load_texture_source, ArtOptions};
use crate::ground_box_mesh::{build_ground_box_mesh, GroundBoxOptions};
use crate::level::{load_level, Level, LoadError};
use crate::model::{collision_soup_of_model, decode_model, js_round, keyframed_collision_soup, resolve_keyframe_model};
use crate::palette::PaletteResolver;
use crate::pod_set::PodSet;
use crate::render_data::*;
use crate::sim_data::*;
use crate::terrain_mesh::{build_fine_terrain_mesh, build_terrain_atlas, build_terrain_mesh, FineTerrainInput, TerrainInput, TileImage};
use crate::truck::{build_truck_render, build_trucks, truck_key, BuiltTruck};
use openphotex::mtm::sit::{SitBox, SitCourse, SitOrigin, BOX_FOG, BOX_MOVING};
use openphotex::mtm::srf::{parse_srf, srf_type_code, srf_type_of};
use openphotex::model::bin::BinPhysics;
use openphotex::pod::pod_path_title;
use openphotex::texture::act::decode_act_palette;
use openphotex::texture::palette_rank::PaletteTextureKind;
use openphotex::texture::raw::{decode_raw_texture, raw_texture_side, DecodeRawTextureOptions, RawTextureFamily};
use openphotex_sim::mtm2::collide::r#box::level_box_collides;
use openphotex_sim::mtm2::math::euler_matrix;
use openphotex_sim::mtm2::world::checkpoints::{build_checkpoints, CheckpointBoxInput};
use rayon::prelude::*;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Mutex;
use std::time::Instant;

const RAMP_TYPE: f64 = 99.0;
/// The SIT box type of a vehicle.
const VEHICLE_BOX: f64 = 5.0;
const CPR_TREE_TYPE: f64 = 3.0;
const CHECKPOINT_TYPE: f64 = 6.0;
const OLD_MTM_LEVEL: f64 = 4.0;
const MAX_GRID: usize = 8;
const GRID_RIDE_FT: f64 = 6.0;
const DEFAULT_TRACK_WIDTH_FT: f64 = 32.0;
const TERRAIN_HD_SIDE: usize = 256;
/// The ground's tiles at their own size are at most this wide a layer (track-build.js `HD_STACK_SIDE`).
const HD_STACK_SIDE: usize = 1024;
const OLD_MTM_SKY: &str = "CLOUDY2";
/// Summit Rumble: a grid whose slots all stand this far from the zone starts inside it (`RUMBLE_FAR_FT`).
const RUMBLE_FAR_FT: f64 = 400.0;

/// The build's choices (the JS `options` the base look uses).
#[derive(Clone, Debug)]
pub struct BuildOptions {
    /// MONSTER.INI's scenery detail: 0 low, 1 normal, 2 complex.
    pub detail_level: f64,
    /// "circuit", "drag", "summit"...
    pub race_type: String,
    /// More trucks to build (the race's grid), `<GAME>:<file>` for another game's vehicle.
    pub truck_files: Vec<String>,
    /// The weather number (0 clear, 1 cloudy, 4 rain, 5 snow, 6 dusk, 7/8 night).
    pub weather: i32,
    /// MTM2's two-pixel tile overlap; `None`: as the track's own game drew it.
    pub tile_overlap: Option<bool>,
    /// 4x4 Evolution's generated forest on a level without a `.VEG`.
    pub evo_forest: bool,
    /// Whether the renderer draws sun shadows of its own (4x4 Evolution's painted shade is then left off).
    pub sun_shadows: bool,
    /// What the port's scenery needs built with the track (`options.visuals`, game/visuals.js `trackVisuals`): all off
    /// builds the base look's track.
    pub visuals: omc_rules::visuals::TrackVisuals,
    /// The largest side HD ground art keeps (Options, Graphics: Texture size; worker/art-texture.js `hdTextureLimit`):
    /// 2048, 1024, 512 or 256.
    pub hd_texture_limit: usize,
    /// The enhanced look's smooth textures (track-build.js `smoothTiles`): a narrow tile scaled up in a wider stack is
    /// blended, not blocky.
    pub smooth_tiles: bool,
    /// Options' "Waterfalls" (`cp4Waterfalls`, the engine's `[Graphics] waterfalls`): beta 0.53's falls, their mist and
    /// their loops are read at all (level-load.js `readLevelFalls`).
    pub waterfalls: bool,
    /// Community Patch 4's grass is drawn (`createVegetation`'s `grass`: the Grass slider is not None).
    pub veg_grass: bool,
    /// Options' "Original backdrops" (`originalBackdrops`): the game's own backdrop over Community Patch 3's HD one,
    /// where an archive still has it (track-build.js `originalBackdrop`).
    pub original_backdrops: bool,
    /// Which parts of the track's own ambience are used (`txvAmbience`; Options, Advanced, OMTM2).
    pub txv_ambience: omc_rules::ambience::AmbienceParts,
}

impl Default for BuildOptions {
    fn default() -> Self {
        Self {
            detail_level: 2.0,
            race_type: "circuit".into(),
            truck_files: Vec::new(),
            weather: 0,
            tile_overlap: None,
            evo_forest: true,
            sun_shadows: false,
            visuals: Default::default(),
            hd_texture_limit: 2048,
            smooth_tiles: false,
            waterfalls: true,
            veg_grass: true,
            original_backdrops: false,
            txv_ambience: Default::default(),
        }
    }
}

/// A built track.
pub struct TrackBuild {
    pub sim: TrackSim,
    pub render: RenderData,
    /// Files the track names that no mounted archive has.
    pub problems: Vec<String>,
    /// Messages to show as the race begins.
    pub notices: Vec<omc_rules::strings::Notice>,
    /// How long each stage took, for the load-time report.
    pub timings: Vec<(&'static str, f64)>,
    /// The objects that sound by themselves and the ambient sound number (`crate::sounds`).
    pub sounds: crate::sounds::TrackSounds,
    /// The game's box table for replays (`replayBoxes`) and where each of its objects starts (`originals`).
    pub replay: ReplayTable,
}

/// The game's box table as SIT box indexes, which a replay's object numbers count, and each object's starting place
/// `x, y, z, theta, phi, psi` (track-build.js `replayBoxes`, `originals`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ReplayTable {
    pub boxes: Vec<usize>,
    pub originals: Vec<[f64; 6]>,
}

/// Stage timing.
pub(crate) struct Clock {
    at: Instant,
    pub stages: Vec<(&'static str, f64)>,
}
impl Clock {
    pub fn new() -> Self {
        Self { at: Instant::now(), stages: Vec::new() }
    }
    pub fn lap(&mut self, name: &'static str) {
        let now = Instant::now();
        self.stages.push((name, (now - self.at).as_secs_f64() * 1000.0));
        self.at = now;
    }
}

/// The mounts as a track of `scope` (the catalogue's `scope`) sees them: two games may each have a file of its name.
/// asset-worker.js `scoped`.
pub fn scoped_view(vfs: &PodSet, scope: Option<&str>) -> PodSet {
    scope.map_or_else(|| vfs.clone(), |s| vfs.scoped(s))
}

/// The view with the archive that holds `sit_path` first, for a track of another game than MTM (`trackHome`).
pub fn track_home(vfs: &PodSet, sit_path: &str) -> PodSet {
    match vfs.find(sit_path) {
        Some(hit) if hit.mount.family.as_deref().unwrap_or("MTM") != "MTM" => vfs.prefer_mount(&hit.mount.name.clone()),
        _ => vfs.clone(),
    }
}

/// Whether a checkpoint's model is a CKBOX-style marker (fourth letter O).
fn is_checkpoint_marker(model_name: &str) -> bool {
    pod_path_title(model_name).chars().nth(3) == Some('O')
}

/// Whether the game draws a box (MONSTER.EXE 0x54ec00; `boxIsDrawn`).
pub fn box_is_drawn(b: &SitBox, level_type: f64, race_type: &str, detail_level: f64) -> bool {
    if b.model_name.is_empty() || b.priority.unwrap_or(0.0) > detail_level {
        return false;
    }
    if b.box_type != CHECKPOINT_TYPE {
        return true;
    }
    level_type == OLD_MTM_LEVEL && race_type != "drag" && !is_checkpoint_marker(&b.model_name)
}

/// The game's box table as SIT box indexes: every box but ramps and top-crush parts (`replayBoxOrder`).
pub fn replay_box_order(boxes: &[SitBox]) -> Vec<usize> {
    (0..boxes.len()).filter(|&i| boxes[i].box_type != RAMP_TYPE && boxes[i].crush_role.is_none()).collect()
}

/// A model's solid parts, game frame: each connected piece of its non-cutout faces (`solidParts`).
pub fn solid_parts(model: Option<&Model>) -> Vec<Bounds> {
    let mut parts = Vec::new();
    for mesh in model.map(|m| m.meshes.as_slice()).unwrap_or(&[]) {
        if mesh.cutout {
            continue;
        }
        let p = &mesh.positions;
        let triangles = p.len() / 9;
        let mut parent: Vec<usize> = (0..triangles).collect();
        fn find(parent: &mut [usize], mut i: usize) -> usize {
            while parent[i] != i {
                parent[i] = parent[parent[i]];
                i = parent[i];
            }
            i
        }
        let mut owner: HashMap<(i64, i64, i64), usize> = HashMap::new();
        for v in 0..triangles * 3 {
            let key = (
                js_round(p[v * 3] as f64 * 64.0) as i64,
                js_round(p[v * 3 + 1] as f64 * 64.0) as i64,
                js_round(p[v * 3 + 2] as f64 * 64.0) as i64,
            );
            let t = v / 3;
            match owner.get(&key) {
                Some(&o) => {
                    let (a, b) = (find(&mut parent, t), find(&mut parent, o));
                    parent[a] = b;
                }
                None => {
                    owner.insert(key, t);
                }
            }
        }
        let mut pieces: Vec<(usize, Bounds)> = Vec::new();
        for v in 0..triangles * 3 {
            let root = find(&mut parent, v / 3);
            let i = match pieces.iter().position(|(r, _)| *r == root) {
                Some(i) => i,
                None => {
                    pieces.push((root, Bounds { min: [f64::INFINITY; 3], max: [f64::NEG_INFINITY; 3] }));
                    pieces.len() - 1
                }
            };
            let g = [p[v * 3] as f64, p[v * 3 + 1] as f64, -(p[v * 3 + 2] as f64)];
            let b = &mut pieces[i].1;
            for k in 0..3 {
                b.min[k] = b.min[k].min(g[k]);
                b.max[k] = b.max[k].max(g[k]);
            }
        }
        parts.extend(pieces.into_iter().map(|(_, b)| b));
    }
    parts
}

/// A SIT course's straights as the session takes them (`courseOf`).
pub fn course_of(course: Option<&SitCourse>) -> Vec<Straight> {
    course
        .map(|c| c.segments.as_slice())
        .unwrap_or(&[])
        .iter()
        .map(|g| Straight {
            start_ft: g.start_ft,
            end_ft: g.end_ft,
            ctype: g.ctype,
            cspeed_type: g.cspeed_type,
            cdec_point: g.cdec_point,
            cspeed: g.cspeed,
            speed_limit: g.speed_limit,
            track_width_ft: if g.track_width_ft != 0.0 && !g.track_width_ft.is_nan() { g.track_width_ft } else { DEFAULT_TRACK_WIDTH_FT },
        })
        .collect()
}

/// The lowest ground of a tile, feet (`tileLowFt`).
pub fn tile_low_ft(level: &Level, x: usize, z: usize) -> f64 {
    let cells = level.cells;
    if let Some(fine) = &level.fine_ft {
        let side = 4 * cells;
        let mut low = f64::INFINITY;
        for dz in 0..=4 {
            for dx in 0..=4 {
                low = low.min(fine[((4 * z + dz) % side) * side + ((4 * x + dx) % side)] as f64);
            }
        }
        return low;
    }
    let at = |cx: usize, cz: usize| {
        let i = (cz % cells) * cells + (cx % cells);
        match (&level.heights_ft, &level.heights) {
            (Some(ft), _) => ft[i] as f64,
            (None, Some(h)) => h[i] as f64 * 2.0,
            _ => 0.0,
        }
    };
    at(x, z).min(at(x + 1, z)).min(at(x, z + 1)).min(at(x + 1, z + 1))
}

/// A level's usable Community Patch 4 lakes (`lakesOf`).
pub fn lakes_of(level: &Level) -> Option<Lakes> {
    let wtr = level.lakes.as_ref()?;
    let mut tile_map = wtr.tile_map.clone()?;
    let cells = (tile_map.len() as f64).sqrt().round() as usize;
    let mut level_ft = vec![0f32; 256];
    let water = level.water_level_ft;
    let mut drowned = HashSet::new();
    if let Some(water) = water {
        if level.heights.is_some() || level.heights_ft.is_some() {
            for (i, &id) in tile_map.iter().enumerate() {
                if id != 0 && !drowned.contains(&id) && tile_low_ft(level, i % cells, i / cells) < water {
                    drowned.insert(id);
                }
            }
        }
    }
    let mut kept = HashSet::new();
    let mut bodies = Vec::new();
    for lake in &wtr.lakes {
        let ok = level.lake_height_ok(lake.height as f64, wtr.major) && water.is_none_or_gt(lake.height_ft) && !drowned.contains(&lake.id);
        if ok {
            level_ft[lake.id as usize] = lake.height_ft as f32;
            kept.insert(lake.id);
            let b = lake.bbox;
            bodies.push((lake.id, lake.height_ft, lake.reflective, [b.min_x, b.min_z, b.max_x, b.max_z]));
        }
    }
    for id in tile_map.iter_mut() {
        if *id != 0 && !kept.contains(id) {
            *id = 0;
        }
    }
    (!bodies.is_empty()).then_some(Lakes { tile_map, level_ft, cells, bodies })
}

trait WaterBelow {
    fn is_none_or_gt(&self, v: f64) -> bool;
}
impl WaterBelow for Option<f64> {
    /// `water === null || v > water`.
    fn is_none_or_gt(&self, v: f64) -> bool {
        self.is_none_or(|w| v > w)
    }
}

/// The cells an MTM1 stadium's walls enclose (`mtm1StadiumCells`).
fn mtm1_stadium_cells(ra0: Option<&[u8]>, ra1: Option<&[u8]>) -> Option<Footprint> {
    let (ra0, ra1) = (ra0?, ra1?);
    let (cx, cz) = (64i32, 64i32);
    let reach = 16;
    let (mut col0, mut col1, mut row0, mut row1) = (i32::MAX, i32::MIN, i32::MAX, i32::MIN);
    for row in (cz - reach).max(0)..(cz + reach).min(256) {
        for col in (cx - reach).max(0)..(cx + reach).min(256) {
            let i = (row * 256 + col) as usize;
            if ra0[i] == ra1[i] {
                continue;
            }
            col0 = col0.min(col);
            col1 = col1.max(col + 1);
            row0 = row0.min(row);
            row1 = row1.max(row + 1);
        }
    }
    (col1 - col0 > 2 && row1 - row0 > 2).then_some(Footprint { col0: col0 + 1, col1: col1 - 1, row0: row0 + 1, row1: row1 - 1 })
}

/// A Summit Rumble whose slots all stand far from its zone starts inside the zone (`rumbleGrid`).
pub fn rumble_grid(grid: Vec<GridSlot>, zone: Option<&openphotex_sim::mtm2::world::checkpoints::CheckpointBox>) -> Vec<GridSlot> {
    let Some(zone) = zone else { return grid };
    if grid.is_empty() {
        return grid;
    }
    let [cx, cy, cz] = zone.position;
    let [sx, sy, sz] = zone.size;
    let far = RUMBLE_FAR_FT.max(sx).max(sz);
    if !grid.iter().all(|s| (s.pos[0] - cx).hypot(s.pos[2] - cz) > far) {
        return grid;
    }
    let radius = sx.min(sz) * 0.3;
    let top = cy + sy / 2.0 + 6.0;
    let n = grid.len() as f64;
    grid.into_iter()
        .enumerate()
        .map(|(i, slot)| {
            let a = (i as f64 / n) * std::f64::consts::PI * 2.0;
            let (x, z) = (cx + a.sin() * radius, cz + a.cos() * radius);
            GridSlot { pos: [x, top, z], heading: (cx - x).atan2(cz - z), ..slot }
        })
        .collect()
}

/// Decoded models by file title, each decoded once, resolved through their animation frames. Thread safe.
pub(crate) struct ModelCache<'a> {
    vfs: &'a PodSet,
    raw: Mutex<HashMap<String, Option<Model>>>,
    pub missing: Mutex<HashSet<String>>,
}

impl<'a> ModelCache<'a> {
    pub fn new(vfs: &'a PodSet) -> Self {
        Self { vfs, raw: Mutex::new(HashMap::new()), missing: Mutex::new(HashSet::new()) }
    }
    /// `decodeNamed`: the model as decoded, not resolved.
    pub fn decoded(&self, name: &str) -> Option<Model> {
        let title = pod_path_title(name);
        if let Some(m) = self.raw.lock().unwrap().get(&title) {
            return m.clone();
        }
        let m = self.decode(&title);
        self.raw.lock().unwrap().insert(title, m.clone());
        m
    }
    fn decode(&self, title: &str) -> Option<Model> {
        match self.vfs.read(&format!("MODELS\\{title}")).ok().flatten() {
            Some(bytes) => decode_model(&bytes, title, 1.0),
            None => {
                self.missing.lock().unwrap().insert(format!("MODELS\\{title}"));
                None
            }
        }
    }
    /// Decode many at once (`Promise.all(... decodeNamed)`).
    pub fn prefetch(&self, names: &[String]) {
        let todo: Vec<String> = {
            let raw = self.raw.lock().unwrap();
            let mut seen = HashSet::new();
            names.iter().map(|n| pod_path_title(n)).filter(|t| !raw.contains_key(t) && seen.insert(t.clone())).collect()
        };
        let done: Vec<(String, Option<Model>)> = todo.par_iter().map(|t| (t.clone(), self.decode(t))).collect();
        let frames: Vec<String> = done.iter().flat_map(|(_, m)| m.iter().flat_map(|m| m.frame_names.clone())).collect();
        self.raw.lock().unwrap().extend(done);
        if !frames.is_empty() {
            self.prefetch(&frames);
        }
    }
}

/// A race vehicle's model (track-build.js `loadRaceVehicles`), None when it has no meshes: the pterodactyl's TERYL.BIN
/// lists its four wing frames (TERYL1 to TERYL4), which become its keyframes (`resolveKeyframeModel`).
pub(crate) fn decode_vehicle(mtm: &PodSet, file: &str) -> Option<Model> {
    let read = |f: &str| mtm.read(&format!("MODELS\\{}", f.to_uppercase())).ok().flatten().and_then(|b| decode_model(&b, f, 1.0));
    resolve_keyframe_model(read(file), read).filter(|m| !m.meshes.is_empty())
}

/// The resolved models in the order the JS's `models` object gains them.
pub(crate) struct Models<'a> {
    pub cache: ModelCache<'a>,
    pub order: Vec<String>,
    pub by_name: HashMap<String, Option<Model>>,
}

impl<'a> Models<'a> {
    pub fn new(vfs: &'a PodSet) -> Self {
        Self { cache: ModelCache::new(vfs), order: Vec::new(), by_name: HashMap::new() }
    }
    /// `loadModel`.
    pub fn load(&mut self, name: &str) -> Option<&Model> {
        let title = pod_path_title(name);
        if !self.by_name.contains_key(&title) {
            let raw = self.cache.decoded(&title);
            let resolved = resolve_keyframe_model(raw, |f| self.cache.decoded(f));
            self.by_name.insert(title.clone(), resolved);
            self.order.push(title.clone());
        }
        self.by_name[&title].as_ref()
    }
    pub fn get(&self, name: &str) -> Option<&Model> {
        self.by_name.get(name).and_then(Option::as_ref)
    }
    /// A model put in as it is (track-build.js `models[name] = original`), in place of what `load` would find.
    pub fn insert(&mut self, name: &str, model: Model) {
        let title = pod_path_title(name);
        if self.by_name.insert(title.clone(), Some(model)).is_none() {
            self.order.push(title);
        }
    }
    pub fn bounds(&mut self, name: &str) -> Option<Bounds> {
        if name.is_empty() {
            return None;
        }
        self.load(name).and_then(|m| m.bounds)
    }
    /// The height a vehicle's hard part has once driven flat, if its model has an MCRU record.
    pub fn sink_ft(&mut self, name: &str) -> Option<f64> {
        if name.is_empty() {
            return None;
        }
        self.load(name).and_then(|m| m.crush.as_ref()).map(|c| c.sink_ft)
    }
    /// A model's MPHY record, if it has one.
    pub fn physics(&mut self, name: &str) -> Option<BinPhysics> {
        if name.is_empty() {
            return None;
        }
        self.load(name).and_then(|m| m.physics)
    }
}

/// Gives each of a model's meshes its .SRF surface type (`ModelMesh::surface`), from `MODELS\<stem>.SRF` in the
/// model's own archive, as its triangles' collision reads it: a surface model drawn as the ground it is (a quarry's
/// dirt as dirt, not the Concrete every other track model's face is taken for, which caught a low sun like water).
fn type_model_surfaces(vfs: &PodSet, model: &mut Model) {
    let srf_path = format!("MODELS\\{}.SRF", strip_ext(&model.name));
    let (srf_hit, bin_hit) = (vfs.find(&srf_path), vfs.find(&format!("MODELS\\{}", model.name)));
    if matches!((&srf_hit, &bin_hit), (Some(s), Some(b)) if s.mount.name != b.mount.name) {
        return;
    }
    let Some(bytes) = vfs.read(&srf_path).ok().flatten().filter(|b| !b.is_empty() && b.len() <= 65535) else { return };
    let srf = parse_srf(&bytes);
    for mesh in &mut model.meshes {
        let texture = mesh.texture_frames.first().unwrap_or(&mesh.texture_name);
        mesh.surface = srf_type_of(&srf, texture).and_then(srf_type_code).map(|c| c as i32);
    }
}

/// Gives each of a model's meshes its texture's id, from the names in `scope`.
pub(crate) fn link_model_textures(model: &mut Model, scope: &HashMap<String, TextureId>) {
    for mesh in &mut model.meshes {
        mesh.texture = if mesh.texture_name.is_empty() { None } else { scope.get(&mesh.texture_name).copied() };
        mesh.frame_textures = mesh.texture_frames.iter().map(|n| scope.get(n).copied()).collect();
        // Community Patch 3's normal map and occlusion, by the texture's stem (track-scene.js `normalFor`).
        let stem = crate::art::art_stem(&mesh.texture_name);
        mesh.normal_texture = if stem.is_empty() { None } else { scope.get(&format!("{stem}_N")).copied() };
        mesh.ao_texture = if stem.is_empty() { None } else { scope.get(&format!("{stem}_AO")).copied() };
    }
}

/// Puts a truck's own textures in the table and its parts' meshes on them.
pub(crate) fn add_truck(render: &mut RenderData, built: BuiltTruck) -> usize {
    let mut scope = HashMap::new();
    for t in built.textures {
        scope.insert(t.name.clone(), render.textures.len());
        render.textures.push(t);
    }
    let mut truck = built.render;
    // Another game's vehicle has its hull points with its figures only.
    if truck.scrape_points.is_empty() {
        truck.scrape_points = built.sim.scrape_points;
    }
    for part in &mut truck.parts {
        link_model_textures(&mut part.model, &scope);
    }
    for model in truck.destructible.iter_mut().filter_map(|p| p.model.as_mut()) {
        link_model_textures(model, &scope);
    }
    if let Some(s) = truck.suspension.as_mut() {
        s.shock_texture = scope.get(&s.shock_texture_name).copied();
        s.bar_texture = scope.get(&s.bar_texture_name).copied();
    }
    for f in &mut truck.flags {
        f.texture = scope.get(&crate::render_data::flag_texture_key(&f.picture)).copied();
    }
    for l in &mut truck.lights {
        l.source_texture = scope.get(&crate::render_data::lamp_texture_key(&l.source)).copied();
        l.cone_texture_id = scope.get(&crate::render_data::lamp_texture_key(&l.cone_texture)).copied();
    }
    render.trucks.push(truck);
    render.trucks.len() - 1
}

/// The level palette indices the start lights' textures are filled with (off, red, green): MONSTER.EXE 2.00.42
/// `FUN_00548de0` (OpenMTM2 MONSTER_EXE_ANALYSIS.md 6.1), and MTM1's `0x41d830` (MTM1_MONSTER_EXE_ANALYSIS.md 5.6;
/// track-build.js `START_LIGHT_INDICES`, `MTM1_START_LIGHT_INDICES`).
pub const START_LIGHT_INDICES: [usize; 3] = [0, 1, 2];
pub const MTM1_START_LIGHT_INDICES: [usize; 3] = [0, 0x9c, 0xd6];

/// `buildTrackRender` for a situation (`.SIT`, `.SI2`, `.SI3`, a 4x4 Evolution `.SIT` or Lite `.LTE`).
pub fn build_track(vfs: &PodSet, sit_path: &str, opts: &BuildOptions) -> Result<TrackBuild, LoadError> {
    // A Terminal Velocity, Fury3 or Hellbender level, through its own game's view (`crate::tv_track`).
    if sit_path.to_uppercase().ends_with(".LVL") {
        return crate::tv_track::build_tv_track(&crate::tv_track::tv_level_view(vfs, sit_path), sit_path, opts, Clock::new());
    }
    let vfs = track_home(vfs, sit_path);
    let mut clock = Clock::new();
    let bytes = vfs.read(sit_path).ok().flatten();
    let (sit_bytes, lite) = match bytes {
        Some(b) if sit_path.to_uppercase().ends_with(".LTE") => {
            let lite = openphotex::evo::lte::parse_evo_lte(&b, sit_path).map_err(LoadError::Invalid)?;
            (Some(lite.sit_bytes.clone()), Some(lite))
        }
        b => (b, None),
    };
    if let Some(b) = &sit_bytes {
        if openphotex::evo::sit::is_evo_sit(b) {
            return crate::evo_track::build_evo_track(&vfs, sit_path, b, opts, lite.as_ref(), clock);
        }
    }
    let mut level = load_level(&vfs, sit_path, sit_bytes)?;
    level.ambience = omc_rules::ambience::chosen_ambience(level.ambience.take(), opts.txv_ambience);
    clock.lap("level");
    build_mtm_track(&vfs, level, opts, clock)
}

/// A model whose art is HD (track-build.js `hdArt`): a mesh names a PNG or TGA.
fn hd_art(model: &Model) -> bool {
    model.meshes.iter().any(|m| {
        let n = m.texture_name.to_uppercase();
        n.ends_with(".PNG") || n.ends_with(".TGA")
    })
}

/// The first `MODELS\<name>` in the lookup order whose art is not HD, decoded, or None when every one is
/// (track-build.js `originalBackdrop`).
fn original_backdrop(vfs: &PodSet, name: &str) -> Option<Model> {
    let title = pod_path_title(name);
    let path = openphotex::pod::normalize_pod_path(&format!("MODELS\\{title}"));
    vfs.mounts().find_map(|mount| {
        let entry = mount.archive.entries.iter().find(|e| e.normalized_name == path)?;
        let bytes = mount.source.read(entry).ok()?;
        decode_model(&bytes, &title, 1.0).filter(|m| !hd_art(m))
    })
}

/// An object wider than this holds no more ground to the game's than this, feet (`KEEPOUT_MAX_FT`).
const KEEPOUT_MAX_FT: f64 = 400.0;
/// A model whose lowest point is this far above the ground at its place stands on nothing, feet (`KEEPOUT_CLEAR_FT`).
const KEEPOUT_CLEAR_FT: f64 = 15.0;
/// The port's margin past a CPR road's edges inside which the drawn ground stays the game's, feet.
const CPR_ROAD_KEEPOUT_FT: f64 = 10.0;

/// What stands on the ground, for the drawn ground to stay the game's under it (track-build.js `groundKeepouts`):
/// every drawn object by its model's reach, and every ramp by its box.
pub(crate) fn ground_keepouts(
    objects: &[(String, PlacedObject)], boxes: &[SitBox], ramps: &[Ramp], bounds_of: &mut dyn FnMut(&str) -> Option<Bounds>, ground_at: &dyn Fn(f64, f64) -> f64,
) -> Vec<omc_rules::terrain_relief::Keepout> {
    let mut out = Vec::new();
    for (name, object) in objects {
        let Some(b) = object.sit_index.and_then(|i| boxes.get(i)) else { continue };
        let (Some([x, y, z]), Some(bounds)) = (b.position_ft, bounds_of(name)) else { continue };
        if y + bounds.min[1] > ground_at(x, z) + KEEPOUT_CLEAR_FT {
            continue;
        }
        let reach_x = bounds.min[0].abs().max(bounds.max[0].abs());
        let reach_z = bounds.min[2].abs().max(bounds.max[2].abs());
        // Camera-facing scenery is a flat picture: it reaches as far as it is wide, whichever way it turns.
        let radius = if object.billboard { reach_x } else { omc_rules::terrain_relief::js_hypot(&[reach_x, reach_z]) };
        out.push(omc_rules::terrain_relief::Keepout { x, z, radius: KEEPOUT_MAX_FT.min(radius) });
    }
    for ramp in ramps {
        // A SIT box's size is its length, width and height.
        let [length, width, _] = ramp.size_ft.unwrap_or([0.0; 3]);
        out.push(omc_rules::terrain_relief::Keepout {
            x: ramp.position_ft[0],
            z: ramp.position_ft[2],
            radius: KEEPOUT_MAX_FT.min(omc_rules::terrain_relief::js_hypot(&[length, width]) / 2.0),
        });
    }
    out
}

/// A CPR road's footprint as keepouts (track-build.js `cprRoadKeepouts`): one circle a centreline point, as wide as
/// the road there.
pub(crate) fn cpr_road_keepouts(line: Option<&[CprLinePoint]>) -> Vec<omc_rules::terrain_relief::Keepout> {
    line.unwrap_or(&[]).iter().map(|p| omc_rules::terrain_relief::Keepout { x: p.pos[0], z: p.pos[2], radius: p.left.max(p.right) + CPR_ROAD_KEEPOUT_FT }).collect()
}

fn build_mtm_track(vfs: &PodSet, level: Level, opts: &BuildOptions, mut clock: Clock) -> Result<TrackBuild, LoadError> {
    let sit = &level.sit;
    let cpr = sit.origin == SitOrigin::Cpr;
    let mtm1_track = sit.origin == SitOrigin::Mtm1;
    let detail = opts.detail_level;
    let mtm2_courses: Vec<Option<Vec<Straight>>> = if sit.origin == SitOrigin::Mtm2 {
        std::iter::once(sit.primary_course.as_ref())
            .chain(sit.extended_courses.iter().map(Some))
            .map(|c| c.filter(|c| !c.segments.is_empty()).map(|c| course_of(Some(c))))
            .collect()
    } else {
        Vec::new()
    };
    let palettes = PaletteResolver::new(vfs, if cpr { "CPR" } else { "MTM2" }, level.palette.as_deref());
    let mtm = if cpr { vfs.scoped("MTM") } else { vfs.clone() };
    let cpr_truck_palettes = cpr.then(|| PaletteResolver::new(&mtm, "MTM2", level.palette.as_deref()));
    let truck_palettes = cpr_truck_palettes.as_ref().unwrap_or(&palettes);
    let mut missing: HashSet<String> = HashSet::new();
    let mut render = RenderData {
        game: match sit.origin {
            SitOrigin::Mtm1 => "MTM1",
            SitOrigin::Mtm2 => "MTM2",
            SitOrigin::Cpr => "CPR",
        }
        .into(),
        title: Some(level.title.clone()),
        track_name: sit.track_name.clone(),
        music_name: level.lvl.music_name.clone(),
        ambience: level.ambience.clone(),
        world_cells: level.cells as u32,
        world_ft: level.world_ft,
        water_level_ft: level.water_level_ft,
        sun_vector: level.lvl.sun_vector,
        ..Default::default()
    };

    // The ground's tiles: legacy art, and CP3's HD art in its place (track-build.js `fullTerrain`): at its own size in the
    // stacks, at most the Texture size (`hdTextureLimit`), and scaled to TERRAIN_HD_SIDE in the atlas so the atlas stays
    // in reach. PHASE 5: the tiles' normal atlas.
    let hd_limit = if [2048, 1024, 512, 256].contains(&opts.hd_texture_limit) { opts.hd_texture_limit } else { 2048 };
    let tiles: Vec<(Option<TileImage>, Option<TileImage>)> = level
        .texture_names
        .par_iter()
        .map(|n| {
            let legacy = load_texture_source(vfs, n, &palettes, PaletteTextureKind::Terrain).and_then(|s| {
                let palette = s.palette?;
                if raw_texture_side(s.raw.len(), RawTextureFamily::Classic) == 0 {
                    return None;
                }
                let img = decode_raw_texture(&s.raw, &palette, DecodeRawTextureOptions::default()).ok()?;
                Some(TileImage { width: img.width, height: img.height, rgba: img.rgba, legacy_width: 0 })
            });
            let hd = load_art_texture(vfs, n, None, ArtOptions { hd_only: true, kind: PaletteTextureKind::Terrain, ..Default::default() })
                .map(|t| {
                    let image = crate::image::Image { width: t.width as usize, height: t.height as usize, rgba: t.rgba };
                    let image = if image.width.max(image.height) > hd_limit { crate::image::shrink_image(image, hd_limit) } else { image };
                    TileImage { width: image.width, height: image.height, rgba: image.rgba, legacy_width: legacy.as_ref().map_or(0, |l| l.width) }
                });
            (legacy, hd)
        })
        .collect();
    let full_terrain: Vec<Option<TileImage>> = tiles.into_iter().map(|(legacy, hd)| hd.or(legacy)).collect();
    // The atlas's copy: an HD tile wider than TERRAIN_HD_SIDE shrunk to it (`decodedTerrain`).
    let decoded_terrain: Vec<Option<TileImage>> = full_terrain
        .par_iter()
        .map(|t| {
            t.as_ref().map(|t| {
                if t.width <= TERRAIN_HD_SIDE {
                    return t.clone();
                }
                let small = crate::image::shrink_image(crate::image::Image { width: t.width, height: t.height, rgba: t.rgba.clone() }, TERRAIN_HD_SIDE);
                TileImage { width: small.width, height: small.height, rgba: small.rgba, legacy_width: t.legacy_width }
            })
        })
        .collect();
    for (i, n) in level.texture_names.iter().enumerate() {
        if !n.is_empty() && decoded_terrain[i].is_none() {
            missing.insert(format!("ART\\{n}"));
        }
    }
    // `smoothTiles`: a small tile scaled up to the widest is blended, not blocky.
    let mut atlas = build_terrain_atlas(&decoded_terrain, 0, opts.smooth_tiles);
    drop(decoded_terrain);
    // The tiles at their own size, one stack for each width (`buildTileStacks`): a slot no cell and no ground box names
    // is left out (it would draw as the narrowest stack's checker). A smaller Texture size shrinks the stacks' budget
    // with the area: 128 MB at 512, 32 MB at 256.
    {
        let box_slots = if cpr { Vec::new() } else { crate::ground_box_mesh::ground_box_slots(&level.ground_boxes, level.cells) };
        let in_use = crate::terrain_mesh::slots_in_use(&level.clr, &box_slots);
        let images: Vec<Option<&TileImage>> = full_terrain.iter().enumerate().map(|(slot, t)| t.as_ref().filter(|_| in_use.contains(&(slot as i32)))).collect();
        let limits = crate::terrain_mesh::StackLimits {
            min_side: atlas.atlas.tile_side as usize,
            max_side: HD_STACK_SIDE.min(hd_limit),
            budget_bytes: (crate::terrain_mesh::TILE_STACK_BUDGET as f64 * (hd_limit as f64 / HD_STACK_SIDE as f64).powi(2)) as u64,
            max_stacks: 4,
        };
        atlas.atlas.stacks = crate::terrain_mesh::build_tile_stacks(&images, &limits, opts.smooth_tiles);
    }
    drop(full_terrain);
    // The slots are the level's textures: their `.TTY` values say what ground each is (render/scenery.js `sim.textureValues`).
    atlas.atlas.slot_values = level.texture_values.clone();
    atlas.atlas.slot_names = level.texture_names.clone();
    clock.lap("terrain art");
    // PHASE 5: terrain detail (`loadTerrainDetail`).
    // Water detail (`loadWaterDetail`): the track's Normal-Water mask and detail normal, where it has them; the switch
    // (Always On Normal-Water) is read where the race's scene is made.
    render.water_mask = crate::art::load_plain_image(vfs, &format!("{}_WMSK", level.stem))
        .map(|m| if m.width > 4096 || m.height > 4096 { crate::image::shrink_image(m, 4096) } else { m });
    render.water_detail = crate::art::load_plain_image(vfs, &format!("{}_WDTL", level.stem))
        .filter(|d| d.width <= crate::image::DETAIL_MAX_DIM && d.height <= crate::image::DETAIL_MAX_DIM);

    let arena = sit.arena.as_ref().filter(|a| !a.model_name.is_empty());
    let mtm1_stadium = arena.is_some_and(|a| !(a.sx > 0.0 && a.sy > 0.0));
    let footprint = match arena {
        None => None,
        Some(_) if mtm1_stadium => mtm1_stadium_cells(level.ground_boxes.ra0.as_deref(), level.ground_boxes.ra1.as_deref()),
        Some(a) => Some(Footprint {
            col0: (a.x - (a.sx / 2.0).trunc()) as i32,
            col1: (a.x + (a.sx / 2.0).trunc()) as i32,
            row0: (a.y - (a.sy / 2.0).trunc()) as i32,
            row1: (a.y + (a.sy / 2.0).trunc()) as i32,
        }),
    };
    let tile_inset = if opts.tile_overlap.unwrap_or(sit.origin != SitOrigin::Mtm1) { 2.0 } else { 0.0 };
    render.tile_overlap = tile_inset > 0.0;
    render.stadium = footprint;
    if !cpr {
        let edge = |b: &openphotex::terrain::ground_boxes::GroundBox| !(b.x <= 1 || b.y <= 1 || b.x >= 254 || b.y >= 254);
        let drawn: Option<&dyn Fn(&openphotex::terrain::ground_boxes::GroundBox) -> bool> =
            if mtm1_track && footprint.is_none() { Some(&edge) } else { None };
        render.ground_boxes = build_ground_box_mesh(
            &level.ground_boxes,
            &atlas,
            &GroundBoxOptions {
                lte: level.lte.as_deref(),
                heights: level.heights.as_deref(),
                heights_ft: if level.heights.is_some() { None } else { level.heights_ft.as_deref() },
                footprint,
                drawn,
                tile_inset,
                grid: level.cells,
            },
        );
    }
    // The terrain cells the drawn boxes hold, which the game leaves out (MONSTER.EXE 0x4fc370).
    let box_held: Option<Vec<bool>> = if cpr || render.ground_boxes.is_none() {
        None
    } else {
        let heights_ft = if level.heights.is_some() { None } else { level.heights_ft.as_deref() };
        crate::ground_box_mesh::terrain_cells_in_boxes(&level.ground_boxes, level.heights.as_deref(), heights_ft, level.cells).map(|mut held| {
            // An MTM1 track's edge boxes are never drawn, so the terrain under them stays.
            if mtm1_track && footprint.is_none() {
                let n = level.cells;
                for (i, h) in held.iter_mut().enumerate() {
                    let (x, y) = (i % n, i / n);
                    if x <= 1 || y <= 1 || x >= 254 || y >= 254 {
                        *h = false;
                    }
                }
            }
            held
        })
    };
    clock.lap("ground boxes");
    let road = if cpr { crate::cpr_road::build_cpr_road_layer(vfs, &level) } else { None };
    if let Some(r) = &road {
        missing.extend(r.missing.iter().cloned());
    }
    // The ground of a CPR track as the simulation has it: the terrain, and the road layer over it.
    let cpr_ground = if cpr { Some(crate::cpr_road::CprGround::new(&level, road.as_ref())) } else { None };
    clock.lap("road");

    // Models: every model a box draws, decoded at once, then taken in the SIT's order.
    let mut models = Models::new(vfs);
    let level_type = level.lvl.level_type;
    let drawn_box = |b: &SitBox| {
        !b.model_name.is_empty()
            && b.box_type != BOX_FOG
            && (b.box_type != RAMP_TYPE || mtm1_track)
            && box_is_drawn(b, level_type, &opts.race_type, detail)
    };
    let mut wanted: Vec<String> = sit.boxes.iter().filter(|b| !b.model_name.is_empty()).map(|b| b.model_name.clone()).collect();
    wanted.extend(sit.backdrop_model_names.iter().flatten().cloned());
    wanted.extend(sit.top_crush.iter().flat_map(|c| [c.model_name.clone(), c.cab_model_name.clone()]).filter(|n| !n.is_empty()));
    if let Some(a) = arena {
        wanted.push(a.model_name.clone());
    }
    models.cache.prefetch(&wanted);
    clock.lap("models");

    // The vehicles that crush by their model's own record (type 5 with an MCRU record; OpenMTM2 docs/CP4_056_FEATURES.md
    // 5.1), by SIT index: each one's number among the simulation's crush cars, after the SIT's own top-crush cars.
    let mut record_cars: HashMap<usize, usize> = HashMap::new();
    let mut objects: Vec<(String, PlacedObject)> = Vec::new();
    for (sit_index, b) in sit.boxes.iter().enumerate() {
        if b.model_name.is_empty() || !drawn_box(b) {
            continue;
        }
        let name = pod_path_title(&b.model_name);
        if models.load(&name).is_none() {
            continue;
        }
        let Some(pos) = b.position_ft else { continue };
        let m = euler_matrix(b.theta, b.phi, b.psi);
        let billboard = b.box_type == 8.0 || b.box_type == 9.0 || (cpr && b.box_type == CPR_TREE_TYPE);
        // A camera-facing model turns to the camera about its upright, which takes the place of its heading (psi); its
        // pitch and roll (theta, phi) stay. Zo0NeTTe EURO's ZOONTREE02 is a card drawn on its side, stood up by a quarter
        // roll. The tilt is in the scene's frame, without the move (track-build.js `tilt`).
        let tilt = (billboard && (b.theta.abs() > 1e-4 || b.phi.abs() > 1e-4)).then(|| to_scene_matrix(&euler_matrix(b.theta, b.phi, 0.0), &[0.0; 3]));
        let crush = b.crush_role.map(|role| {
            let (car, cab) = (b.crush_group.unwrap_or(0.0) as usize, role == openphotex::mtm::sit::CrushRole::Cab);
            let most = sit.top_crush.get(car).filter(|_| cab).map_or(0.0, |c| cab_crush_most(&mut models, c));
            crate::render_data::CrushPart { car, cab, most, record: false }
        });
        let record = b.box_type == VEHICLE_BOX && !cpr && level_box_collides(b.box_type as i32, b.priority, detail) && models.sink_ft(&name).is_some();
        let crush = crush.or_else(|| {
            record.then(|| {
                let car = sit.top_crush.len() + record_cars.len();
                record_cars.insert(sit_index, car);
                crate::render_data::CrushPart { car, cab: false, most: 0.0, record: true }
            })
        });
        let forest = !billboard && b.crush_role.is_none() && !level_box_collides(b.box_type as i32, b.priority, detail);
        objects.push((
            name,
            PlacedObject {
                model: 0,
                kind: ObjectKind::Box(b.box_type as i32),
                sit_index: Some(sit_index),
                matrix: to_scene_matrix(&m, &pos),
                billboard,
                forest,
                tree: None,
                moving: false,
                crush,
                frame_seconds: None,
                far: None,
                tilt,
            },
        ));
    }
    // Community Patch 4 2.0.52.4's twin props: at Normal and Complex detail the higher-priority copy is not drawn.
    if detail >= 1.0 && !cpr && !mtm1_track {
        let (index, props): (Vec<usize>, Vec<crate::twin_props::Prop>) = objects
            .iter()
            .enumerate()
            .filter_map(|(i, (name, o))| {
                let b = &sit.boxes[o.sit_index?];
                let model = models.get(name)?;
                if o.billboard || o.crush.is_some_and(|c| c.cab || c.record) || b.bvel.is_some() || b.mass > 0.0 || model.meshes.is_empty() {
                    return None;
                }
                Some((
                    i,
                    crate::twin_props::Prop {
                        meshes: model.meshes.iter().map(|m| (m.positions.as_slice(), m.texture_name.as_str())).collect(),
                        matrix: euler_matrix(b.theta, b.phi, b.psi),
                        pos: b.position_ft?,
                        priority: b.priority.unwrap_or(0.0),
                    },
                ))
            })
            .unzip();
        let hidden = crate::twin_props::twin_props_hidden(&props);
        let drop: HashSet<usize> = hidden.iter().map(|&k| index[k]).collect();
        drop_props(props);
        let mut i = 0;
        objects.retain(|_| {
            let keep = !drop.contains(&i);
            i += 1;
            keep
        });
    }
    // Community Patch 4 beta 0.53's shadow shells (docs/CP4_EXE_ANALYSIS.md 13, worker/cp4-world.js
    // `buildShadowShells`): the roofed buildings whose model the sun's shadows leave out while the camera is inside one.
    // Measured here, once a level, before the stadium joins the objects; a model too small is never measured.
    let placed: Vec<omc_rules::shadow_shells::Placed> = objects
        .iter()
        .filter_map(|(name, o)| {
            let b = sit.boxes.get(o.sit_index?)?;
            Some(omc_rules::shadow_shells::Placed { model: name.clone(), sit_index: o.sit_index?, pos: b.position_ft?, rot: euler_matrix(b.theta, b.phi, b.psi) })
        })
        .collect();
    render.shadow_shells = omc_rules::shadow_shells::level_shells(&placed, &mut |name| {
        let model = models.get(name)?;
        let b = model.bounds?;
        let bounds = omc_rules::shadow_shells::Bounds { min: b.min, max: b.max };
        if !omc_rules::shadow_shells::is_shadow_shell(&bounds, f64::INFINITY, omc_rules::shadow_shells::SHELL_MIN_FT, omc_rules::shadow_shells::SHELL_ROOF_PCT) {
            return None;
        }
        Some((bounds, collision_soup_of_model(Some(model))?.positions))
    });
    // Community Patch 4's vegetation (WORLD\<stem>.VEG, track-build.js, worker/cp4-world.js `buildVegetation`): each
    // species' model and far card, read as the boxes' are, its instances by species, and the trees the trucks run into
    // (`vegetationWalls`). A tree above the scenery detail is neither drawn nor met.
    let mut veg_walls: Vec<Wall> = Vec::new();
    if let Some(veg) = level.vegetation.as_ref().filter(|_| !cpr) {
        for spec in &veg.species {
            for n in [&spec.model, &spec.far_model].into_iter().filter(|n| !n.is_empty()) {
                models.load(n);
            }
        }
        let has = |n: &str| models.get(&pod_path_title(n)).is_some();
        render.vegetation = omc_rules::vegetation::build_vegetation(veg, detail, opts.veg_grass, omc_rules::vegetation::VEG_GRASS_DENSITY, omc_rules::vegetation::VEG_LOD_SCALE, &has, &|n| pod_path_title(n));
        let model_of = |n: &str| {
            let m = models.get(&pod_path_title(n))?;
            let b = m.bounds?;
            Some(((b.min, b.max), m.meshes.iter().flat_map(|k| k.positions.iter().copied()).collect::<Vec<f32>>()))
        };
        veg_walls = omc_rules::vegetation::vegetation_walls(veg, &model_of, detail)
            .into_iter()
            .map(|w| Wall { pos: w.pos, size: w.size, psi: w.psi, matrix: None, tree: None, foot: None, cp4_tree: true })
            .collect();
    }

    // Backdrops: ordinary BIN models drawn around the camera. "Original backdrops" (Options, Advanced): the game's own
    // backdrop, passed over an HD one (a model naming PNG art, Community Patch 3) wherever an archive later in the order
    // still has the original, and drawn in its RAW art (track-build.js).
    let backdrops: Vec<String> = sit.backdrop_model_names.iter().flatten().map(|n| pod_path_title(n)).filter(|n| !n.is_empty()).collect();
    let mut legacy_art: HashSet<String> = HashSet::new();
    for name in &backdrops {
        match opts.original_backdrops.then(|| original_backdrop(vfs, name)).flatten() {
            Some(original) => {
                legacy_art.extend(original.meshes.iter().map(|m| m.texture_name.clone()).filter(|n| !n.is_empty()));
                models.insert(name, original);
            }
            None => {
                models.load(name);
            }
        }
    }

    // Collision boxes (MTM2_PHYSICS.md 14.15).
    let mut collision_boxes: Vec<CollisionBox> = Vec::new();
    for (sit_index, b) in sit.boxes.iter().enumerate() {
        if b.box_type == RAMP_TYPE || b.box_type == BOX_FOG || b.crush_role.is_some() {
            continue;
        }
        let Some(pos) = b.position_ft else { continue };
        if !level_box_collides(b.box_type as i32, b.priority, detail) {
            continue;
        }
        let name = if b.model_name.is_empty() { String::new() } else { pod_path_title(&b.model_name) };
        let bounds = models.bounds(&name);
        if cpr && (b.box_type == CPR_TREE_TYPE || cpr_ground.as_ref().is_some_and(|g| g.over_road(b, bounds.as_ref()))) {
            continue;
        }
        collision_boxes.push(CollisionBox {
            position_ft: pos,
            theta: b.theta,
            phi: b.phi,
            psi: b.psi,
            size_ft: b.size_ft,
            mass: b.mass,
            box_type: b.box_type,
            priority: b.priority.unwrap_or(0.0),
            bounds,
            sit_index,
            bvel: if b.box_type == 10.0 || b.box_type == BOX_MOVING { b.bvel } else { None },
            hit_sound: b.hit_sound.clone().flatten(),
            physics: if b.mass > 0.0 { models.physics(&name) } else { None },
            // Under the CommPatch4 and OpenMTM2 physics it is no box but a crush car (omc-sim session.rs).
            crush: record_cars.get(&sit_index).and_then(|&car| Some((car, models.sink_ft(&name)?))),
            model_name: name,
            ..Default::default()
        });
    }

    // Community Patch 4's triangle collision: each collidable model's triangles and their .SRF surface types.
    let soup_names: Vec<String> = {
        let mut seen = HashSet::new();
        collision_boxes.iter().map(|b| b.model_name.clone()).filter(|n| !n.is_empty() && seen.insert(n.clone())).collect()
    };
    let collision_soups: BTreeMap<String, Soup> = soup_names
        .par_iter()
        .filter_map(|name| {
            let soup = collision_soup_of_model(models.get(name))?;
            let srf_path = format!("MODELS\\{}.SRF", strip_ext(name));
            let (srf_hit, bin_hit) = (vfs.find(&srf_path), vfs.find(&format!("MODELS\\{name}")));
            let other_archive = matches!((&srf_hit, &bin_hit), (Some(s), Some(b)) if s.mount.name != b.mount.name);
            let srf_bytes = if other_archive { None } else { vfs.read(&srf_path).ok().flatten() };
            let surface_types = srf_bytes.filter(|b| !b.is_empty() && b.len() <= 65535).map(|b| {
                let srf = parse_srf(&b);
                let codes: Vec<i16> = soup
                    .textures
                    .iter()
                    .map(|t| match srf_type_of(&srf, t) {
                        None => -2,
                        Some(ty) => srf_type_code(ty).map_or(0, |c| c as i16),
                    })
                    .collect();
                let fallback = match &srf.fallback {
                    Some(f) if !f.is_empty() => srf_type_code(f).map_or(0, |c| c as i16),
                    _ => -2,
                };
                soup.texture_index.iter().map(|&ti| if ti < 0 { fallback } else { codes[ti as usize] }).collect()
            });
            Some((name.clone(), Soup { positions: soup.positions, surface_types }))
        })
        .collect();
    // Community Patch 4 beta 0.54 hotfix 2 (OpenMTM2 docs/CP4_EXE_ANALYSIS.md 20): an animated collision model collides
    // by its triangles where its frames put them, unless it is also a top-crush car's body or cab. Its key frames'
    // soups; the session poses them on the race clock.
    let crush_models: HashSet<String> = sit
        .top_crush
        .iter()
        .flat_map(|c| [&c.model_name, &c.cab_model_name])
        .filter(|n| !n.is_empty())
        .map(|n| pod_path_title(n))
        .collect();
    let keyframed_soups: BTreeMap<String, crate::model::KeyframedSoup> = soup_names
        .iter()
        .filter(|name| !crush_models.contains(*name))
        .filter_map(|name| Some((name.clone(), keyframed_collision_soup(models.get(name))?)))
        .collect();

    // An MTM1 checkpoint's banner stands on solid poles.
    if mtm1_track {
        for (sit_index, b) in sit.boxes.iter().enumerate() {
            if b.box_type != CHECKPOINT_TYPE || b.model_name.is_empty() || is_checkpoint_marker(&b.model_name) {
                continue;
            }
            let Some(pos) = b.position_ft else { continue };
            if !level_box_collides(0, Some(b.priority.unwrap_or(0.0)), detail) {
                continue;
            }
            let name = pod_path_title(&b.model_name);
            let m = euler_matrix(b.theta, b.phi, b.psi);
            for part in solid_parts(models.load(&name)) {
                let c: [f64; 3] = std::array::from_fn(|k| (part.min[k] + part.max[k]) / 2.0);
                let half: [f64; 3] = std::array::from_fn(|k| (part.max[k] - part.min[k]) / 2.0);
                let at: [f64; 3] = std::array::from_fn(|r| pos[r] + m[r * 3] * c[0] + m[r * 3 + 1] * c[1] + m[r * 3 + 2] * c[2]);
                collision_boxes.push(CollisionBox {
                    position_ft: at,
                    theta: b.theta,
                    phi: b.phi,
                    psi: b.psi,
                    size_ft: None,
                    mass: 0.0,
                    box_type: 0.0,
                    priority: b.priority.unwrap_or(0.0),
                    bounds: Some(Bounds { min: half.map(|v| -v), max: half }),
                    sit_index,
                    model_name: name.clone(),
                    checkpoint_pole: true,
                    ..Default::default()
                });
            }
        }
    }

    let mut top_crush = Vec::new();
    for car in &sit.top_crush {
        let body_bounds = models.bounds(&pod_path_title(&car.model_name));
        let cab_bounds = models.bounds(&pod_path_title(&car.cab_model_name));
        top_crush.push(TopCrush { car: serde_json::to_value(car).unwrap_or_default(), body_bounds, cab_bounds });
    }
    let mut sounds = crate::sounds::track_sounds(sit);
    let replay_boxes = replay_box_order(&sit.boxes);
    let replay = ReplayTable {
        originals: replay_boxes
            .iter()
            .map(|&i| {
                let b = &sit.boxes[i];
                b.position_ft.map(|p| [p[0], p[1], p[2], b.theta, b.phi, b.psi]).unwrap_or([0.0; 6])
            })
            .collect(),
        boxes: replay_boxes,
    };
    // PHASE 4: CP3 track lights (box type 12).

    // Checkpoint models, for their extents.
    let mut bounds_of: HashMap<String, Option<Bounds>> = HashMap::new();
    for b in &sit.boxes {
        if !b.model_name.is_empty() && (b.box_type == CHECKPOINT_TYPE || b.box_type == RAMP_TYPE) {
            let name = pod_path_title(&b.model_name);
            let bounds = models.bounds(&name);
            bounds_of.insert(name, bounds);
        }
    }
    let ramps: Vec<Ramp> = sit
        .boxes
        .iter()
        // Every ramp of the SIT's ramp section (more than CP4 holds only warns: level.rs `cp4_limit_warnings`).
        .filter(|b| b.box_type == RAMP_TYPE)
        .filter_map(|b| {
            let name = if b.model_name.is_empty() { String::new() } else { pod_path_title(&b.model_name) };
            Some(Ramp {
                position_ft: b.position_ft?,
                theta: b.theta,
                phi: b.phi,
                psi: b.psi,
                size_ft: b.size_ft,
                mass: b.mass,
                modern_ramp: b.modern_ramp,
                bounds: bounds_of.get(&name).copied().flatten(),
            })
        })
        .collect();
    clock.lap("boxes");

    // The ground itself, once what stands on it is known (track-build.js "Loading terrain database"): the game's own two
    // triangles a cell, or with "Smooth terrain" the drawn ground (omc-rules terrain_relief), which keeps to the game's
    // under all of that. For a race in Snow the mesh also carries the snow that will lie on it (game/snow-cover.js),
    // whatever ground is drawn. A CART Precision Racing level takes Smooth terrain only. A Community Patch 4 Spline or
    // Full Map track, and a track format version 6 world of other than 256 cells, are drawn as the game's own ground:
    // the drawn ground, the snow cover and the maps over the world are OpenMTM2's additions for a 256-cell world.
    let mut visuals = opts.visuals;
    if cpr {
        visuals = omc_rules::visuals::TrackVisuals { smoothing: visuals.smoothing, ..Default::default() };
    }
    let other_world = level.cells != 256;
    if level.fine_ft.is_some() || other_world {
        visuals.smoothing = false;
        visuals.snow = false;
    }
    if other_world {
        visuals.cover = false;
        visuals.ground_map = false;
        visuals.puddles = false;
    }
    let relief_heights = match (&level.heights, &level.heights_ft) {
        (Some(h), _) => Some(omc_rules::terrain_relief::ReliefHeights::Steps(h)),
        (None, Some(ft)) => Some(omc_rules::terrain_relief::ReliefHeights::Feet(ft)),
        _ => None,
    }
    .filter(|_| level.fine_ft.is_none() && !other_world);
    // The game's own ground as the drawn ground (`createRelief({ heights })`), which the objects' clearance is measured
    // against and which the ground maps read without Smooth terrain.
    let mut drawn_ground = relief_heights.map(|h| omc_rules::terrain_relief::create_relief(h, None));
    // What stands over the ground and keeps the rain and the snow off it (track-build.js `visuals.cover`,
    // game/ground-maps.js `buildCoverMap`, `buildShelterMap`): a coarse map, one sample per 32 ft terrain cell, from the
    // ground boxes' own cell tops and the bounding boxes of large static models. No triangle scan.
    let mut cover: Option<omc_rules::ground_maps::Cover> = None;
    if let (true, Some(ground)) = (visuals.cover, drawn_ground.as_ref()) {
        use omc_rules::ground_maps::{build_cover_map, build_shelter_map, CoverBox, GroundBoxCells, COVER_MIN_WIDTH_FT, COVER_SIDE};
        let gb = level.ground_boxes.ra0.as_ref().zip(level.ground_boxes.ra1.as_ref()).map(|(ra0, ra1)| GroundBoxCells {
            ra0, ra1, step_ft: level.ground_boxes.step_ft, base_ft: level.ground_boxes.base_ft,
        });
        let mut boxes: Vec<CoverBox> = Vec::new();
        for (name, o) in &objects {
            let ObjectKind::Box(kind) = o.kind else { continue };
            if o.billboard || kind == 10 || kind as f64 == BOX_MOVING {
                continue;
            }
            let Some(model) = models.get(name) else { continue };
            let Some(bounds) = model.bounds else { continue };
            if (bounds.max[0] - bounds.min[0]).min(bounds.max[2] - bounds.min[2]) < COVER_MIN_WIDTH_FT {
                continue;
            }
            let matrix: [f64; 16] = std::array::from_fn(|k| o.matrix[k] as f64);
            boxes.push(CoverBox { min: bounds.min, max: bounds.max, matrix });
        }
        let top = build_cover_map(gb, |x, z| ground.height_at(x, z), &boxes, COVER_SIDE);
        if let Some(shelter) = build_shelter_map(&top, |x, z| ground.height_at(x, z), COVER_SIDE) {
            cover = Some(omc_rules::ground_maps::Cover { side: COVER_SIDE, top, shelter });
        }
        clock.lap("cover");
    }
    // Every course a truck may be put on: the primary one, and Professional's (MONSTER_EXE_ANALYSIS.md 9).
    let relief_courses: Vec<Vec<omc_rules::terrain_relief::CourseStraight>> = std::iter::once(sit.primary_course.as_ref())
        .chain(sit.extended_courses.iter().map(Some))
        .map(|c| {
            c.map(|c| c.segments.iter().map(|s| omc_rules::terrain_relief::CourseStraight { start_ft: s.start_ft, end_ft: s.end_ft, track_width_ft: s.track_width_ft }).collect())
                .unwrap_or_default()
        })
        .filter(|c: &Vec<omc_rules::terrain_relief::CourseStraight>| !c.is_empty())
        .collect();
    // The drawn ground's samples, which the ground map reads where it samples on the same spacing (`sampledGround`).
    let mut sampled_ground: Option<crate::relief_mesh::ReliefSamples> = None;
    let mut relief_mesh: Option<crate::relief_mesh::ReliefMesh> = None;
    if let (true, Some(heights), Some(ground)) = (visuals.smoothing || visuals.snow, relief_heights, drawn_ground.as_ref()) {
        let mut keepouts = ground_keepouts(&objects, &sit.boxes, &ramps, &mut |n| models.bounds(n), &|x, z| ground.sim_at(x, z));
        keepouts.extend(cpr_road_keepouts(road.as_ref().map(|r| r.sim_line.as_slice())));
        let texture_values: Vec<f64> = level.texture_values.iter().map(|&v| v as f64).collect();
        let relief_footprint = footprint.map(|f| omc_rules::terrain_relief::Footprint { col0: f.col0 as i64, col1: f.col1 as i64, row0: f.row0 as i64, row1: f.row1 as i64 });
        let data = omc_rules::terrain_relief::build_relief_data(
            &level.clr,
            &texture_values,
            level.ground_boxes.ra0.as_deref(),
            level.ground_boxes.ra1.as_deref(),
            relief_footprint,
            &keepouts,
            &relief_courses,
        );
        if visuals.smoothing {
            drawn_ground = Some(omc_rules::terrain_relief::create_relief(heights, Some(&data)));
            render.relief = Some(data.clone());
        }
        // For a race in Snow, the snow that will lie on this ground (track-build.js `snowData`, game/snow-cover.js).
        let shelter = cover.as_ref().map(|c| c.shelter.as_slice());
        let settled = visuals.snow.then(|| {
            let ground = drawn_ground.as_ref().expect("the drawn ground");
            omc_rules::snow_cover::SnowCover::new(|x, z| ground.height_at(x, z), &data.calm, Some(&data.smooth), shelter)
        });
        if visuals.snow {
            render.ground_maps.snow = Some(SnowData { calm: data.calm.clone(), held: data.smooth.clone() });
        }
        let snow: Option<&dyn crate::relief_mesh::ReliefSnow> = settled.as_ref().map(|s| s as &dyn crate::relief_mesh::ReliefSnow);
        let mesh = crate::relief_mesh::build_relief_mesh(&crate::relief_mesh::ReliefMeshInput {
            clr: &level.clr,
            lte: if cpr { None } else { level.lte.as_deref() },
            atlas: &atlas,
            footprint,
            hidden: box_held.as_deref(),
            relief: drawn_ground.as_ref().expect("the drawn ground"),
            snow,
            sun_vector: level.lvl.sun_vector,
            courses: &relief_courses,
            vertex_budget: crate::relief_mesh::DEFAULT_VERTEX_BUDGET,
            tile_inset,
        });
        relief_mesh = Some(mesh);
        clock.lap("relief");
    }
    render.terrain = if let Some(mut m) = relief_mesh {
        sampled_ground = Some(std::mem::take(&mut m.samples));
        Terrain {
            mesh: std::mem::take(&mut m.coarse.mesh),
            atlas: atlas.atlas.clone(),
            has_lte: m.has_lte,
            grid: level.cells as u32,
            indices_per_cell: 0,
            relief: Some(ReliefLevels { fine: m.fine, coarse_chunks: m.coarse.chunks, coarse_snow: m.coarse.snow, tolerance_ft: m.tolerance_ft }),
        }
    } else if let Some(fine) = &level.fine_ft {
        // Community Patch 4 lights each 8 ft point of its own (game/cp4-fine-shade.js); a track format version 6 world,
        // which the engine does not load, keeps the .LTE between the corners (track-build.js `fineShade`).
        let fine_shade = if level.v6.is_some() {
            None
        } else {
            let light = omc_rules::cp4_fine_shade::cp4_ground_light(opts.weather, level.lvl.sun_vector, level.lvl.shadow_intensity);
            omc_rules::cp4_fine_shade::cp4_fine_shade(fine, level.lte.as_deref(), &light)
        };
        build_fine_terrain_mesh(&FineTerrainInput {
            fine_ft: fine,
            sub: 4,
            clr: &level.clr,
            lte: level.lte.as_deref(),
            fine_shade: fine_shade.as_deref(),
            atlas: &atlas,
            hidden: box_held.as_deref(),
            tile_inset,
            grid: level.cells,
        })
    } else {
        build_terrain_mesh(&TerrainInput {
            heights: level.heights.as_deref(),
            heights_ft: if level.heights.is_some() { None } else { level.heights_ft.as_deref() },
            clr: &level.clr,
            lte: if cpr { None } else { level.lte.as_deref() },
            atlas: &atlas,
            footprint,
            hidden: box_held.as_deref(),
            tile_inset,
            grid: level.cells,
        })
    };
    clock.lap("terrain mesh");
    // The map of the ground's height for the water and the weather, and where rain stands (track-build.js
    // `buildGroundMap`, `buildPuddleMap`): the ground map's samples lie on the mesh's own, so it reads the heights the
    // mesh was cut from. The driven line holds the deepest puddles: the trucks have churned it into potholes.
    if let (true, Some(ground)) = (visuals.ground_map || visuals.puddles, drawn_ground.as_ref()) {
        use omc_rules::ground_maps::{build_ground_map, build_puddle_map, PuddleOptions, Puddles, GROUND_MAP_SIDE};
        let map = match &sampled_ground {
            Some(samples) => build_ground_map(|x, z| samples.height_at_sample(ground, x, z), GROUND_MAP_SIDE),
            None => build_ground_map(|x, z| ground.height_at(x, z), GROUND_MAP_SIDE),
        };
        if visuals.puddles {
            let options = PuddleOptions { side: GROUND_MAP_SIDE, water_level_ft: level.water_level_ft, wraps: footprint.is_none(), courses: &relief_courses };
            render.ground_maps.puddles = Some(Puddles { side: GROUND_MAP_SIDE, depth: build_puddle_map(&map, &options) });
        }
        render.ground_maps.ground = Some(map);
        clock.lap("ground maps");
    }
    render.ground_maps.cover = cover;

    // The stadium, at cell (x, z), unrotated, at the ground height of its footprint's low corner.
    if let Some(a) = arena {
        let name = pod_path_title(&a.model_name);
        if models.load(&name).is_some() {
            let ground = crate::cpr_road::terrain_of_level(&level);
            let ident = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
            let matrix = if !mtm1_stadium {
                let (x, z) = (a.x * 32.0, a.y * 32.0);
                let y = ground.ground_height(x - a.sx * 16.0, z - a.sy * 16.0);
                to_scene_matrix(&ident, &[x, y, z])
            } else {
                let mut m = to_scene_matrix(&ident, &[2048.0, ground.ground_height(2048.0, 2048.0), 2048.0]);
                for i in [0, 1, 2, 4, 5, 6, 8, 9, 10] {
                    m[i] *= 10.0;
                }
                m
            };
            objects.push((
                name,
                PlacedObject {
                    model: 0,
                    kind: ObjectKind::Stadium,
                    sit_index: None,
                    matrix,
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

    // Model textures: cutout where any face using the texture is a cutout face; by stem, HD art first.
    let mut texture_use: Vec<(String, bool)> = Vec::new();
    for name in &models.order {
        for mesh in models.get(name).iter().flat_map(|m| &m.meshes) {
            let names: Vec<&String> = if mesh.texture_frames.is_empty() { vec![&mesh.texture_name] } else { mesh.texture_frames.iter().collect() };
            for n in names {
                if n.is_empty() {
                    continue;
                }
                match texture_use.iter_mut().find(|(k, _)| k == n) {
                    Some(e) => e.1 = e.1 || mesh.cutout,
                    None => texture_use.push((n.clone(), mesh.cutout)),
                }
            }
        }
    }
    let loaded: Vec<Option<Texture>> = texture_use
        .par_iter()
        .map(|(name, cutout)| load_art_texture(vfs, name, Some(&palettes), ArtOptions { cutout: *cutout, legacy_only: legacy_art.contains(name), ..Default::default() }))
        .collect();
    // A texture's normal map and occlusion ride along with it (track-build.js: `loadNormalMap`, `loadAoMap`, as
    // `<stem>_N` and `<stem>_AO`), HD art only; none for a texture that did not load.
    let extras: Vec<[Option<Texture>; 2]> = texture_use
        .par_iter()
        .zip(loaded.par_iter())
        .map(|((name, _), t)| {
            let stem = crate::art::art_stem(name);
            let load = |suffix: &str| {
                let key = format!("{stem}{suffix}");
                crate::art::hd_image(vfs, &key, crate::art::HD_TEXTURE_LIMIT).map(|(image, source)| Texture { name: key, width: image.width as u32, height: image.height as u32, rgba: image.rgba, source, has_alpha: true })
            };
            if t.is_none() || stem.is_empty() { [None, None] } else { [load("_N"), load("_AO")] }
        })
        .collect();
    let mut scope: HashMap<String, TextureId> = HashMap::new();
    for (((name, _), t), extra) in texture_use.iter().zip(loaded).zip(extras) {
        match t {
            Some(mut t) => {
                t.name = name.clone();
                scope.insert(name.clone(), render.textures.len());
                render.textures.push(t);
                for e in extra.into_iter().flatten() {
                    scope.entry(e.name.clone()).or_insert(render.textures.len());
                    render.textures.push(e);
                }
            }
            None => {
                missing.insert(format!("ART\\{name}"));
            }
        }
    }
    render.texture_index = scope.clone();
    clock.lap("model textures");

    // MTM2's blimp, helicopter and pterodactyl, on every track (PHASE 4: the TREX code's dinosaur).
    let vehicle_palettes = truck_palettes;
    for (file, slot) in [("GOODY.BIN", 0), ("HELI.BIN", 1), ("TERYL.BIN", 2)] {
        let Some(mut model) = decode_vehicle(&mtm, file) else { continue };
        let mut own = HashMap::new();
        for mesh in &model.meshes {
            let names: Vec<String> = if mesh.texture_frames.is_empty() { vec![mesh.texture_name.clone()] } else { mesh.texture_frames.clone() };
            for n in names.into_iter().filter(|n| !n.is_empty()) {
                if let std::collections::hash_map::Entry::Vacant(e) = own.entry(n.clone()) {
                    if let Some(mut t) = load_art_texture(&mtm, &n, Some(vehicle_palettes), ArtOptions { cutout: mesh.cutout, ..Default::default() }) {
                        t.name = n;
                        e.insert(render.textures.len());
                        render.textures.push(t);
                    }
                }
            }
        }
        link_model_textures(&mut model, &own);
        render.models.push(model);
        let id = render.models.len() - 1;
        match slot {
            0 => render.blimp = Some(id),
            1 => render.heli = Some(id),
            _ => render.teryl = Some(id),
        }
    }

    // A CPR track takes MTM2's sky and weathers.
    render.sky = load_sky(&mtm, &level, opts.weather, &mut render.textures);
    // With the track's own sky (`ambience`) a weather change back to Clear draws it, palette or not (`buildSky`).
    render.sky_source = (level.palette.is_some() || level.ambience.as_ref().is_some_and(|a| a.sky)).then(|| SkySource {
        stem: level_sky_stem(&level),
        palette: level.palette.clone().unwrap_or_default(),
        ambience: level.ambience.clone(),
    });

    // The SIT's start grid (a preview), then the race's trucks.
    let mut truck_models: Vec<(String, Option<BuiltTruck>)> = Vec::new();
    let mut previews: Vec<(String, [f32; 16])> = Vec::new();
    if !cpr {
        let grid_trucks: Vec<&openphotex::mtm::sit::SitTruck> =
            sit.trucks.iter().filter(|t| t.player_slot != Some(true) && t.position_ft.is_some()).collect();
        let files: Vec<String> = grid_trucks.iter().map(|t| pod_path_title(&t.name)).collect();
        let mut unique: Vec<String> = Vec::new();
        for f in &files {
            if !unique.contains(f) {
                unique.push(f.clone());
            }
        }
        let built: Vec<Option<BuiltTruck>> = unique.par_iter().map(|f| build_truck_render(vfs, f, &palettes)).collect();
        truck_models.extend(unique.into_iter().zip(built));
        for (t, file) in grid_trucks.iter().zip(&files) {
            if truck_models.iter().any(|(k, b)| k == file && b.is_some()) {
                previews.push((file.clone(), to_scene_matrix(&euler_matrix(t.theta, t.phi, t.psi), &t.position_ft.unwrap())));
            }
        }
    }
    let race_files: Vec<String> =
        opts.truck_files.iter().filter(|f| !truck_models.iter().any(|(k, _)| *k == truck_key(f))).cloned().collect();
    truck_models.extend(build_trucks(&mtm, &race_files, truck_palettes));
    clock.lap("trucks");

    // The grid, the checkpoints.
    let mut grid_slots: Vec<&openphotex::mtm::sit::SitTruck> =
        sit.trucks.iter().filter(|t| t.player_slot != Some(true) && t.position_ft.is_some()).collect();
    if cpr {
        grid_slots.truncate(MAX_GRID);
    }
    let mut grid: Vec<GridSlot> = grid_slots
        .iter()
        .map(|t| {
            let mut pos = t.position_ft.unwrap();
            if let Some(g) = &cpr_ground {
                pos = [pos[0], g.height(pos[0], pos[2]) + GRID_RIDE_FT, pos[2]];
            }
            GridSlot { file: pod_path_title(&t.name), pos, heading: t.psi }
        })
        .collect();
    let extents = |name: &str| -> Option<[f64; 3]> {
        let b = bounds_of.get(&pod_path_title(name)).copied().flatten()?;
        Some([b.max[0] - b.min[0], b.max[1] - b.min[1], b.max[2] - b.min[2]])
    };
    let checkpoint_boxes: Vec<SitBox> = if cpr {
        crate::cpr_road::cpr_lap_checkpoint_boxes(&sit.boxes, sit.primary_course.as_ref().map(|c| c.segments.as_slice()).unwrap_or(&[]))
    } else {
        sit.boxes.clone()
    };
    let inputs: Vec<CheckpointBoxInput> = checkpoint_boxes.iter().map(checkpoint_input).collect();
    let checkpoints = build_checkpoints(&inputs, Some(&extents));
    if sit.track_type_code == Some(4.0) && !cpr {
        grid = rumble_grid(grid, checkpoints.first().map(|c| &c.gate));
    }
    let lakes = lakes_of(&level);
    // The game's water art and the lakes' sheets (render/water-effects.js, worker/cp4-world.js `buildLakeSheets` with the
    // drawn ground for each lake's shore).
    if level.water_level_ft.is_some() || lakes.is_some() {
        render.water_art = Some(crate::effects_art::water_art(vfs));
    }
    if let Some(l) = &lakes {
        let ground = crate::cpr_road::terrain_of_level(&level);
        render.lakes = crate::lake_sheets::build_lake_sheets(l, Some(&|x, z| ground.ground_height(x, z)), level.water_level_ft);
        render.lake_map = Some((l.tile_map.clone(), l.cells, l.level_ft.clone()));
    }
    // Beta 0.53's waterfalls on the terrain and the lakes the WTR loader kept (cp4-falls.js `buildTrackFalls`), and the
    // messages the engine shows as the race begins.
    let mut fall_notices: Vec<omc_rules::strings::Notice> = Vec::new();
    // Community Patch 4's fog volumes (game/fog-volumes.js `fogVolumesOf`): the SIT's type 14 boxes, then the falls' mist.
    let mut fog_volumes = if cpr { Vec::new() } else { omc_rules::fog_volumes::fog_volumes_of(&sit.boxes) };
    if let Some((size, file)) = level.falls.as_ref().filter(|_| opts.waterfalls) {
        fall_notices.extend(crate::falls::fall_read_notices(*size, file));
        let heights: Vec<(u8, f64)> = lakes.as_ref().map(|l| l.bodies.iter().map(|b| (b.0, (b.1 * 2.0).round())).collect()).unwrap_or_default();
        if let Some(m) = crate::falls::build_level_falls(&level, *size, file, &heights) {
            fall_notices.extend(crate::falls::fall_build_notices(&m));
            // Each landing stream's mist as a fog volume while the 64 slots last (cp4-falls.js `fallMists`, `withFallMists`).
            let mists = openphotex_sim::cp4::falls::fall_mists(&m.falls, Some(fog_volumes.len()), None);
            fog_volumes = omc_rules::fog_volumes::with_fall_mists(fog_volumes, &mists.mists).0;
            // The falls' loops while the track's 30 looping sounds have room (`fallSoundObjects`).
            let player = grid_slots.first().and_then(|t| t.position_ft);
            let (objects, silent) = crate::falls::fall_sound_objects(&m, opts.weather, sounds.objects.len(), player);
            for stem in silent {
                fall_notices.push(omc_rules::strings::Notice::with("Too many looping sounds on this track; '<<1>>' is silent.", std::slice::from_ref(&stem)));
            }
            sounds.objects.extend(objects);
            if render.water_art.is_none() {
                render.water_art = Some(crate::effects_art::water_art(vfs));
            }
            // Each fall's texture (`fallTextures`): the track's .ANI animation of its stem, else its stem as a still, else
            // the ripple. The animations are read only where a fall names a texture (`trackAnimations`).
            let animations = if m.falls.iter().any(|f| !f.texture_name.is_empty()) { crate::falls::track_animations(vfs, level.lvl.ani_name.as_deref(), &if sit.lvl_name.is_empty() { format!("{}.LVL", level.stem) } else { pod_path_title(&sit.lvl_name) }) } else { Vec::new() };
            let (textures, of) = crate::falls::fall_textures(&m, &animations, &|n| crate::art::load_art_texture(vfs, n, Some(&palettes), Default::default()));
            render.fall_textures = textures;
            render.fall_texture_of = of;
            render.falls = Some(m).filter(|m| !m.falls.is_empty());
        }
    }

    // Each volume with the drawn ground under it, where its lines of sight end (`withFogGround`).
    if !fog_volumes.is_empty() {
        match drawn_ground.as_ref() {
            Some(g) => omc_rules::fog_volumes::with_fog_ground(&mut fog_volumes, &|x, z| g.height_at(x, z)),
            None => {
                let g = crate::cpr_road::terrain_of_level(&level);
                omc_rules::fog_volumes::with_fog_ground(&mut fog_volumes, &|x, z| g.ground_height(x, z));
            }
        }
    }
    render.fog_volumes = fog_volumes;
    // Community Patch 3's lights (track-build.js `trackLights`), each pool on the ground the race draws (track-lights.js
    // `poolY`).
    render.track_lights = match drawn_ground.as_ref() {
        Some(g) => omc_rules::track_lights::track_lights_of(&sit.boxes, &|x, z| g.height_at(x, z)),
        None => {
            let g = crate::cpr_road::terrain_of_level(&level);
            omc_rules::track_lights::track_lights_of(&sit.boxes, &|x, z| g.ground_height(x, z))
        }
    };

    // The render data's models and objects, in the order the JS's `models` gained them.
    let mut model_ids: HashMap<String, ModelId> = HashMap::new();
    for name in &models.order {
        if let Some(Some(model)) = models.by_name.remove(name) {
            let mut model = model;
            link_model_textures(&mut model, &scope);
            type_model_surfaces(vfs, &mut model);
            model_ids.insert(name.clone(), render.models.len());
            render.models.push(model);
        }
    }
    render.objects = objects
        .into_iter()
        .filter_map(|(name, mut o)| {
            o.model = *model_ids.get(&name)?;
            Some(o)
        })
        .collect();
    render.backdrops = backdrops.iter().filter_map(|n| model_ids.get(n).copied()).collect();
    render.model_index = model_ids;
    // The start lights' fill colours (off, red, green; track-build.js `startLightColours`): MTM1's own indices on an MTM1
    // track, whose palettes hold black at 2.
    let lamp_indices = if mtm1_track { MTM1_START_LIGHT_INDICES } else { START_LIGHT_INDICES };
    render.start_light_colours = level.palette.as_ref().map(|p| lamp_indices.map(|i| [p[i * 3], p[i * 3 + 1], p[i * 3 + 2]]));
    // The drag tree's face (game/drag-tree-face.js), painted in the level palette.
    render.drag_tree_colours = level.palette.as_ref().map(|p| {
        omc_rules::drag_tree_face::TREE_FACE_INDICES.iter().filter_map(|&i| p.get(i as usize * 3..i as usize * 3 + 3).map(|c| (i, [c[0], c[1], c[2]]))).collect()
    });
    let course = sit.primary_course.as_ref().map(|c| c.segments.as_slice()).unwrap_or(&[]);
    render.viewpoint = course.first().map(|g| (g.start_ft, g.end_ft));

    let mut sim_trucks: Vec<(String, Option<crate::truck::TruckSim>)> = Vec::new();
    for (file, built) in truck_models {
        sim_trucks.push((file.clone(), built.as_ref().map(|b| b.sim.clone())));
        if let Some(b) = built {
            let i = add_truck(&mut render, b);
            for (_, m) in previews.iter().filter(|(f, _)| *f == file) {
                render.grid_preview.push((i, *m));
            }
        }
    }
    missing.extend(models.cache.missing.into_inner().unwrap());
    let mut problems: Vec<String> = missing.into_iter().collect();
    problems.sort();

    let v6 = level.v6.is_some();
    let sim = TrackSim {
        heights: level.heights.clone(),
        heights_ft: level.heights_ft.clone(),
        fine_ft: level.fine_ft.clone(),
        lakes,
        world_cells: level.cells,
        water_level_ft: level.water_level_ft,
        clr: level.clr.clone(),
        texture_values: level.texture_values.clone(),
        dirt_everywhere: false,
        ra0: level.ground_boxes.ra0.clone(),
        ra1: level.ground_boxes.ra1.clone(),
        cl0: level.ground_boxes.cl0.clone(),
        ground_box_v6: v6.then_some((level.ground_boxes.depth, level.ground_boxes.step_ft, level.ground_boxes.base_ft)),
        boxes: collision_boxes,
        collision_soups,
        keyframed_soups,
        cp4_track: level.txv.is_some(),
        top_crush,
        ramps,
        course: course_of(sit.primary_course.as_ref()),
        pro_course: sit.extended_courses.first().filter(|c| !c.segments.is_empty()).map(|c| course_of(Some(c))),
        race_course: mtm2_courses.get(1).cloned().flatten(),
        pro_race_course: mtm2_courses.get(2).cloned().flatten(),
        route_courses: mtm2_courses,
        sonic_track: sit.sonic_track,
        start_on_nearest_segment: cpr,
        road: road.as_ref().map(|r| r.sim_road.clone()),
        // Community Patch 4's trees as static walls (worker/cp4-world.js `vegetationWalls`) on an MTM2 track.
        walls: road.as_ref().map(|r| r.sim_walls.clone()).or((!veg_walls.is_empty()).then_some(veg_walls)),
        cpr_line: road.as_ref().map(|r| r.sim_line.clone()),
        grid,
        checkpoints,
        truck_models: sim_trucks,
        ..Default::default()
    };
    if let Some(r) = road {
        render.road = Some(crate::cpr_road::add_road_render(&mut render, r.render));
    }
    clock.lap("assemble");
    Ok(TrackBuild { sim, render, problems, notices: level
            .v6
            .iter()
            .flat_map(|v| v.warnings.iter().map(|w| omc_rules::strings::Notice::with("Track format: <<1>>", std::slice::from_ref(w))))
            .chain(level.notices.iter().cloned())
            .chain(fall_notices)
            .collect(), timings: clock.stages, sounds, replay })
}

fn drop_props(_: Vec<crate::twin_props::Prop>) {}

/// The most of its height a top-crush car's cab can lose, by its two models' heights as the simulation has them
/// (track-build.js `cabCrushMost`).
fn cab_crush_most(models: &mut Models, car: &openphotex::mtm::sit::SitTopCrush) -> f64 {
    let mut tall = |name: &str, size: Option<[f64; 3]>| models.bounds(&pod_path_title(name)).map_or(size.map_or(0.0, |s| s[2]), |b| b.max[1] - b.min[1]);
    let (body, cab) = (tall(&car.model_name, car.size_ft), tall(&car.cab_model_name, car.size2_ft));
    omc_rules::car_crush::crush_most(body, cab)
}

fn strip_ext(name: &str) -> &str {
    match name.rfind('.') {
        Some(i) if !name[i..].contains('\\') => &name[..i],
        _ => name,
    }
}

/// A SIT box as the checkpoint builder reads it.
pub fn checkpoint_input(b: &SitBox) -> CheckpointBoxInput {
    CheckpointBoxInput {
        box_type: b.box_type as i32,
        position_ft: b.position_ft,
        size_ft: b.size_ft,
        theta: b.theta,
        phi: b.phi,
        psi: b.psi,
        model_name: (!b.model_name.is_empty()).then(|| b.model_name.clone()),
    }
}

/// The sky as the game draws it (`loadSky`): the level's sky (or the weather's), its 16 colours taken from
/// 192..207 of the sky's .ACT and placed at 230..245 of the level palette; Cloudy greys them.
/// In Clear weather a track's own sky (its .TXV's gradient and picture, `ambient_sky`) takes the level's place.
/// PHASE 5: Community Patch 3's HD weather art; MTM1's flat sky (Options' "MTM1 sky", off by default).
fn load_sky(vfs: &PodSet, level: &Level, weather: i32, textures: &mut Vec<Texture>) -> Option<Sky> {
    let own = level.ambience.as_ref().filter(|a| weather == 0 && a.sky).map(|a| {
        let source = SkySource { stem: level_sky_stem(level), palette: level.palette.clone().unwrap_or_default(), ambience: None };
        ambience_sky(vfs, a, &source, weather)
    });
    let texture = match own {
        Some(t) => t,
        None => weather_sky(vfs, &SkySource { stem: level_sky_stem(level), palette: level.palette.clone()?, ambience: None }, weather)?,
    };
    let name = texture.name.clone();
    textures.push(texture);
    Some(Sky { name, texture: textures.len() - 1, flat_horizon: None, flat_ceiling_ft: None })
}

/// The level's own sky's stem (MTM's old one for an old level or CPR's).
fn level_sky_stem(level: &Level) -> Option<String> {
    if level.lvl.level_type == OLD_MTM_LEVEL || level.sit.origin == SitOrigin::Cpr {
        return Some(OLD_MTM_SKY.into());
    }
    level.sky.as_ref().map(|s| s.name.trim_end_matches(".RAW").to_string())
}

/// A weather's sky texture (`loadSky`; the asset worker's `sky` for race.js `updateSky` when the weather changes in a
/// race): the weather's own art or the level's, its colours placed in the level's palette.
pub fn weather_sky(vfs: &PodSet, source: &SkySource, weather: i32) -> Option<Texture> {
    // The track's own sky (game/ambience.js: its .TXV's gradient and picture), in Clear weather; the other weathers keep
    // theirs (`loadSky`).
    if let Some(a) = source.ambience.as_ref().filter(|a| weather == 0 && a.sky) {
        let own = SkySource { ambience: None, ..source.clone() };
        return Some(ambience_sky(vfs, a, &own, weather));
    }
    let stem = weather_sky_stem(weather).map(String::from).or(source.stem.clone())?;
    let palette = &source.palette;
    if palette.len() < 768 {
        return None;
    }
    // HD sky art: an archive's ART\<stem>.PNG or .TGA.
    if let Some(mut hd) = load_art_texture(vfs, &format!("{stem}.PNG"), None, ArtOptions { hd_only: true, ..Default::default() }) {
        if omc_rules::weather::plain_weather(weather) == 1 {
            grey(&mut hd.rgba, 4);
        }
        hd.name = stem.clone();
        return Some(hd);
    }
    let read = |p: String| vfs.read(&p).ok().flatten();
    let (mut raw, mut act) = (read(format!("ART\\{stem}.RAW")), read(format!("ART\\{stem}.ACT")));
    if raw.is_none() || act.is_none() {
        raw = read(format!("ART\\{OLD_MTM_SKY}.RAW"));
        act = read(format!("ART\\{OLD_MTM_SKY}.ACT"));
    }
    let (raw, act) = (raw?, act?);
    if raw_texture_side(raw.len(), RawTextureFamily::Classic) == 0 {
        return None;
    }
    let colours = decode_act_palette(&act)?;
    let mut pal = palette.clone();
    pal[230 * 3..246 * 3].copy_from_slice(&colours[192 * 3..208 * 3]);
    if omc_rules::weather::plain_weather(weather) == 1 {
        grey(&mut pal[230 * 3..246 * 3], 3);
    }
    let image = decode_raw_texture(&raw, &pal, DecodeRawTextureOptions::default()).ok()?;
    Some(Texture { name: stem, width: image.width as u32, height: image.height as u32, rgba: image.rgba, source: ArtSource::Raw, has_alpha: false })
}

/// A track's own sky texture (`loadSky`): `ambient_sky` with its picture, the PNG or TGA `skyImage` names (its file name
/// without the folder), when an archive has it: any size, a panorama being no square, which HD art must be. A picture
/// without sky colours lies over the level's own sky (`level`).
fn ambience_sky(vfs: &PodSet, ambience: &omc_rules::ambience::Ambience, level: &SkySource, weather: i32) -> Texture {
    let name = ambience.sky_image.as_deref().map(|n| n.rsplit(['\\', '/']).next().unwrap_or(n));
    let image = name.and_then(|n| crate::art::load_plain_image(vfs, n.rsplit_once('.').map_or(n, |(stem, _)| stem)));
    let picture = image.as_ref().map(|t| omc_rules::ambience::SkyImage { width: t.width, height: t.height, rgba: &t.rgba });
    let under = if ambience.sky_top.is_none() && ambience.sky_bottom.is_none() { weather_sky(vfs, level, weather) } else { None };
    let base = under.as_ref().map(|t| omc_rules::ambience::SkyImage { width: t.width as usize, height: t.height as usize, rgba: &t.rgba });
    let sky = omc_rules::ambience::ambient_sky(ambience, picture, base);
    Texture { name: omc_rules::ambience::SKY_NAME.into(), width: sky.width as u32, height: sky.height as u32, rgba: sky.rgba, source: ArtSource::Generated, has_alpha: false }
}

fn grey(px: &mut [u8], stride: usize) {
    for c in px.chunks_exact_mut(stride) {
        let g = ((c[0] as u32 + c[1] as u32 + c[2] as u32) / 3) as u8;
        c[0] = g;
        c[1] = g;
        c[2] = g;
    }
}

/// The sky a weather brings, or `None` for the level's own (`weatherSkyStem`).
pub fn weather_sky_stem(weather: i32) -> Option<&'static str> {
    // An overcast sky at a time of day keeps its own art, drawn as dark as the time (light_rig.rs `sky_shade`).
    match if weather >= omc_rules::weather::FIRST_PAIR { omc_rules::weather::plain_weather(weather) } else { weather } {
        4 => Some("CCLOUDS"),
        6 => Some("DUSKSKY"),
        7 | 8 => Some("NITESKY"),
        _ => None,
    }
}

/// OpenMTM2's tests/relief-mesh.test.mjs ("what stands on the ground holds it to the game's") and
/// tests/drawn-ground.test.mjs (`cprRoadKeepouts`).
#[cfg(test)]
mod keepout_tests {
    use super::*;
    use omc_rules::terrain_relief::Keepout;

    fn sit_box(position_ft: Option<[f64; 3]>) -> SitBox {
        SitBox {
            position: [0.0; 3],
            modern_ramp: None,
            theta: 0.0,
            phi: 0.0,
            psi: 0.0,
            length: 64.0,
            width: 64.0,
            height: 64.0,
            model_name: String::new(),
            mass: 0.0,
            box_type: 0.0,
            flags: 0.0,
            checkpoint_sequence: -1.0,
            bvel: None,
            rates: None,
            position_ft,
            size_ft: None,
            priority: None,
            hit_sound: None,
            loop_sound: None,
            light: None,
            light_fields: None,
            fog: None,
            fog_fields: None,
            crush_group: None,
            crush_role: None,
        }
    }

    fn placed(sit_index: usize, billboard: bool) -> PlacedObject {
        PlacedObject {
            model: 0,
            kind: ObjectKind::Box(0),
            sit_index: Some(sit_index),
            matrix: [0.0; 16],
            billboard,
            forest: false,
            tree: None,
            moving: false,
            crush: None,
            frame_seconds: None,
            far: None,
            tilt: None,
        }
    }

    #[test]
    fn what_stands_on_the_ground_holds_it_by_its_models_reach_and_ramps_by_their_box() {
        let bounds = |name: &str| -> Option<Bounds> {
            Some(match name {
                "BARN.BIN" => Bounds { min: [-30.0, 0.0, -40.0], max: [30.0, 25.0, 40.0] },
                "TREE.BIN" => Bounds { min: [-8.0, 0.0, -0.1], max: [8.0, 30.0, 0.1] },
                "SIGN.BIN" => Bounds { min: [-900.0, 0.0, -900.0], max: [900.0, 10.0, 900.0] },
                "BANNER.BIN" => Bounds { min: [-20.0, 40.0, -1.0], max: [20.0, 50.0, 1.0] },
                _ => return None,
            })
        };
        let boxes = vec![
            sit_box(Some([100.0, 12.0, 200.0])),
            sit_box(Some([500.0, 12.0, 600.0])),
            sit_box(Some([900.0, 12.0, 900.0])),
            sit_box(Some([50.0, 12.0, 50.0])),
            sit_box(None),
        ];
        let objects = vec![
            ("BARN.BIN".to_string(), placed(0, false)),
            ("TREE.BIN".to_string(), placed(1, true)),
            ("SIGN.BIN".to_string(), placed(2, false)),
            ("BANNER.BIN".to_string(), placed(3, false)),
            ("BARN.BIN".to_string(), placed(4, false)),
            ("GONE.BIN".to_string(), placed(0, false)),
        ];
        let ramps = vec![Ramp { position_ft: [1000.0, 12.0, 2000.0], theta: 0.0, phi: 0.0, psi: 0.0, size_ft: Some([60.0, 80.0, 10.0]), mass: 0.0, modern_ramp: None, bounds: None }];
        let keepouts = ground_keepouts(&objects, &boxes, &ramps, &mut |n| bounds(n), &|_, _| 12.0);
        assert_eq!(
            keepouts,
            vec![
                Keepout { x: 100.0, z: 200.0, radius: 50.0 },
                Keepout { x: 500.0, z: 600.0, radius: 8.0 },
                Keepout { x: 900.0, z: 900.0, radius: 400.0 },
                Keepout { x: 1000.0, z: 2000.0, radius: 50.0 },
            ]
        );
    }

    #[test]
    fn a_cpr_roads_footprint_is_a_circle_a_centreline_point() {
        let line = [CprLinePoint { pos: [100.0, 0.0, 200.0], left: 20.0, right: 25.0 }];
        assert_eq!(cpr_road_keepouts(Some(&line)), vec![Keepout { x: 100.0, z: 200.0, radius: 35.0 }]);
        assert!(cpr_road_keepouts(None).is_empty());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render_data::{DestructiblePart, ModelMesh, Texture, TruckPart, TruckRender};

    #[test]
    fn a_destructible_trucks_parts_take_its_textures() {
        let model = |texture: &str| Model { meshes: vec![ModelMesh { texture_name: texture.into(), ..Default::default() }], ..Default::default() };
        let texture = |name: &str| Texture { name: name.into(), width: 1, height: 1, rgba: vec![255; 4], source: crate::render_data::ArtSource::Raw, has_alpha: false };
        let built = BuiltTruck {
            render: TruckRender {
                parts: vec![TruckPart { role: "body".into(), model: model("FRAME.RAW") }],
                destructible: vec![DestructiblePart::default(), DestructiblePart { model: Some(model("HOOD.RAW")), ..Default::default() }],
                flags: vec![crate::render_data::TruckFlag { picture: "HOOD".into(), ..Default::default() }],
                ..Default::default()
            },
            textures: vec![texture("FRAME.RAW"), texture("HOOD.RAW"), texture("FLAG:HOOD")],
            ..Default::default()
        };
        let mut render = RenderData { textures: vec![texture("GRASS.RAW")], ..Default::default() };
        let i = add_truck(&mut render, built);
        let truck = &render.trucks[i];
        assert_eq!(truck.parts[0].model.meshes[0].texture, Some(1));
        assert_eq!(truck.destructible[1].model.as_ref().unwrap().meshes[0].texture, Some(2));
        assert_eq!(truck.flags[0].texture, Some(3));
    }
}
