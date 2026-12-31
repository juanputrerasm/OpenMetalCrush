//! What a track build hands the renderer for the base look (the "Off" preset): plain CPU data, no GPU types. The
//! shapes follow OpenMTM2 `src/worker/track-build.js` `buildTrackRender`'s result, reduced to what the base look
//! draws.
//!
//! Units and frame: game feet throughout, in OpenMTM2's scene frame, which is the game frame with z mirrored
//! (`shared/scene-frame.js`: scene = (x, y, -z)). Every mesh position, normal and object matrix here is in that
//! frame; the renderer maps it to its own units. Rotations from the game frame go through `to_scene_matrix`.
//!
//! Meshes are flat `Vec<f32>` / `Vec<u32>` arrays: three floats a position or normal, two a texture coordinate. A
//! model mesh is unindexed triangles (three vertices a triangle, wound for the mirrored frame); the terrain, the
//! ground boxes and the road are indexed. Textures are RGBA8, rows top first, kept once in `RenderData::textures`
//! and named by index (`TextureId`).
//!
//! Left for Phase 5 (enhanced graphics), each with a hook where it is built (see `crate::track`): the smoothed
//! ground (relief mesh), snow cover, ground and water maps, puddles, shelter, terrain and water detail masks, HD tile
//! stacks, normal and occlusion maps, CP4 shadow shells, HD weather skies. CP4's waterfalls, their mist, fog volumes
//! and vegetation are built (`falls`, `fog_volumes`, `vegetation`).

use openphotex::model::bin::BinPhysics;
use std::collections::HashMap;

/// An index into `RenderData::textures`.
pub type TextureId = usize;
/// An index into `RenderData::models`.
pub type ModelId = usize;

/// Where a texture's pixels came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArtSource {
    /// An indexed `.RAW` through its palette.
    Raw,
    /// Community Patch 3 HD art.
    Png,
    Tga,
    /// 4x4 Evolution 2's `.TIF`.
    Tif,
    /// Made by the build (a stand-in such as CPR's catch fence).
    Generated,
}

/// An RGBA8 texture.
#[derive(Clone, Debug, PartialEq)]
pub struct Texture {
    /// The name meshes ask for it by (upper case, as the model names it).
    pub name: String,
    pub width: u32,
    pub height: u32,
    /// `width * height * 4` bytes, rows top first.
    pub rgba: Vec<u8>,
    pub source: ArtSource,
    /// Whether any texel may be less than opaque (a cutout's keyed black, an `.OPA` plane, HD alpha).
    pub has_alpha: bool,
}

/// Game-frame extents of a model's vertices, feet (z not mirrored: the game sizes boxes from these).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

/// One draw of a model: the triangles one material draws (`worker/models.js` groups).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct ModelMesh {
    /// The texture's name as the model gives it ("" for a flat colour).
    pub texture_name: String,
    /// The texture, once the build has loaded it; `None` for a flat colour or art that could not be decoded (drawn
    /// in `color`, or grey).
    pub texture: Option<TextureId>,
    /// MRGL_TEXTURECYCLE: the frames the texture runs through (names, and their textures where loaded).
    pub texture_frames: Vec<String>,
    pub frame_textures: Vec<Option<TextureId>>,
    /// How long each of them lasts, seconds; 0 where the record gives none.
    pub frame_seconds: f32,
    /// How much of the part is seen, where it is drawn at an opacity (MRGL_ZXFACETTMAP: the helicopter's rotors).
    pub opacity: Option<f32>,
    /// 0xRRGGBB for a flat-coloured mesh.
    pub color: Option<u32>,
    /// Keyed transparency (alpha test).
    pub cutout: bool,
    /// Alpha blended.
    pub blended: bool,
    /// Community Patch 3's shiny facet (0x29).
    pub shiny: bool,
    pub emissive: bool,
    /// Community Patch 4's foliage (CP4_EXE_ANALYSIS.md 15.12): a lit MRGL_MATERIAL's translucency, its record's top 16
    /// bits over 65536 (track-scene.js `modelMaterial`), 0 for none: the face is lit from behind too (`foliage`).
    pub translucency: f32,
    /// Drawn from both sides (4x4 Evolution and CPR models say so; MTM2's are one-sided).
    pub double_sided: bool,
    /// The model group's name where the format has one (SMF groups, CMD parts).
    pub group_name: String,
    /// Community Patch 3's material record (MRGL_MATERIAL) the faces are drawn with, as worker/models.js hands it to
    /// track-scene.js `modelMaterial`: its flags, tint, base alpha, alpha reference and emissive.
    pub material: Option<openphotex::model::bin::BinMaterial>,
    /// MRGL_MATERIAL2's normal map strength where it sets one (NORMALMAP), else None for 1 (worker/models.js
    /// `normalStrength`).
    pub normal_strength: Option<f32>,
    /// Community Patch 3's normal map and occlusion of the texture (`<stem>_N`, `<stem>_AO`), once the build has loaded
    /// them (track-build.js: they ride along with the texture; track-scene.js `normalFor`).
    pub normal_texture: Option<TextureId>,
    pub ao_texture: Option<TextureId>,
    /// Unindexed triangles: 9 floats a triangle.
    pub positions: Vec<f32>,
    pub normals: Vec<f32>,
    /// 6 floats a triangle.
    pub uvs: Vec<f32>,
    /// A track model's .SRF surface type for this texture, as the engine's code (type x 100, the `.TTY` terrain values;
    /// openphotex `srf_type_code`): its PBR material is that ground's, as the terrain's is (OMC only). None for a model
    /// without one, or a texture its .SRF does not type.
    pub surface: Option<i32>,
}

/// A keyframe of an animated model: each mesh's positions and normals at that frame.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Keyframe {
    pub meshes: Vec<(Vec<f32>, Vec<f32>)>,
}

/// A vehicle's crushed shape (OpenPhotex docs/BIN.md, "MCRU"): the height its hard part then has, feet over its origin,
/// and each vertex's place (the scene's frame) with the place it is crushed to.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct ModelCrushed {
    pub sink_ft: f64,
    pub places: Vec<([f32; 3], [f32; 3])>,
}

/// A decoded model (`decodeModel`, `decodeSmfModel`, `decodeCmdModel`).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Model {
    /// The file title ("TP8TR2.BIN").
    pub name: String,
    pub meshes: Vec<ModelMesh>,
    /// Every texture name the meshes use, in first use order.
    pub texture_names: Vec<String>,
    /// An animated BIN's frame models before they are resolved.
    pub frame_names: Vec<String>,
    /// An animated model's time a frame, seconds.
    pub frame_seconds: Option<f64>,
    pub bounds: Option<Bounds>,
    /// Where a pushed prop of this model has its weight, and how hard it is to turn (Community Patch 4 beta 0.56's MPHY).
    pub physics: Option<BinPhysics>,
    /// How this vehicle looks once driven flat (Community Patch 4 beta 0.56's MCRU).
    pub crush: Option<ModelCrushed>,
    /// Morph targets of an animated model, frame 0 included; empty for a still one.
    pub keyframes: Vec<Keyframe>,
}

/// What a placed object is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectKind {
    /// A SIT box of this type.
    Box(i32),
    /// The arena's model.
    Stadium,
    /// A 4x4 Evolution tree.
    Tree,
}

/// Which part of which top-crush car an object is (its SIT group), and the most of its height a cab can lose (omc-rules
/// `car_crush::crush_most`, by its two models' heights as the simulation has them; 0 for a body). `record`: neither, but a
/// vehicle that crushes by its model's own record (`Model::crush`), `car` its number after the SIT's top-crush cars.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CrushPart {
    pub car: usize,
    pub cab: bool,
    pub most: f64,
    pub record: bool,
}

/// A model placed in the world.
#[derive(Clone, Debug, PartialEq)]
pub struct PlacedObject {
    pub model: ModelId,
    pub kind: ObjectKind,
    /// The SIT box it stands for (the simulation's poses name boxes by it); `None` for the stadium and trees.
    pub sit_index: Option<usize>,
    /// Column-major 4x4, scene frame, translation in feet (`to_scene_matrix`).
    pub matrix: [f32; 16],
    /// A camera-facing card (box types 8 and 9, CPR's trees).
    pub billboard: bool,
    /// Never moves and nothing meets it: drawn by chunks around the camera, once (`forest` in the JS).
    pub forest: bool,
    /// A 4x4 Evolution tree's number: the simulation names it `t<n>` when a truck touches it.
    pub tree: Option<usize>,
    /// Moved by the simulation (a mover, a path's object): drawn by itself.
    pub moving: bool,
    /// A top-crush car's body or cab: the cab is shown by how far it is crushed.
    pub crush: Option<CrushPart>,
    /// An animated model's time a frame (4x4 Evolution's `timePerFrame`).
    pub frame_seconds: Option<f64>,
    /// A 4x4 Evolution tree's far card: its model and matrix.
    pub far: Option<(ModelId, [f32; 16])>,
    /// A camera-facing model's pitch and roll (theta, phi), column-major scene matrix without the move (track-build.js
    /// `tilt`): built into its model's geometry, the turn to the camera about the upright taking the place of its
    /// heading (psi). None for an upright one and for the rest.
    pub tilt: Option<[f32; 16]>,
}

/// An indexed mesh (terrain, ground boxes, road).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Mesh {
    pub positions: Vec<f32>,
    pub normals: Vec<f32>,
    pub uvs: Vec<f32>,
    /// Baked brightness a vertex, 0..1 (the `.LTE`'s); empty for none.
    pub shade: Vec<f32>,
    pub indices: Vec<u32>,
}

/// The terrain's tiles packed in one texture, one slot a texture index (`buildTerrainAtlas`).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Atlas {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    /// Texels a slot side, and the clamped skirt around each.
    pub tile_side: u32,
    pub padding: u32,
    pub slots: u32,
    /// Each slot's rectangle `[x, y, w, h]` in texels.
    pub rects: Vec<[u32; 4]>,
    /// What ground each slot is, its `.TTY` value (`atlas.slotValues ?? sim.textureValues`, for the ground's grain and
    /// dust: render/scenery.js); the track's texture values where its slots are its textures.
    pub slot_values: Vec<i32>,
    /// Each slot's texture as the level names it (`ART\<name>`), for PBR material layers' terrain rules to target by
    /// stem (OpenMetalCrush desktop addition, docs/PBR_MATERIALS.md); empty where the names are not known.
    pub slot_names: Vec<String>,
    /// The tiles at their own size, one stack for each tile width (worker/terrain-mesh.js `buildTileStacks`, track-build.js
    /// `atlas.stacks`): built where the track has HD ground art wider than the atlas's slots; None, the stack is the
    /// atlas's own tiles (render/ground-detail.js `stackLayers`).
    pub stacks: Option<TileStacks>,
}

/// One stack of tiles (worker/terrain-mesh.js `buildTileStack`): `slots` layers of `side` x `side` RGBA8, layer after
/// layer, rows top first.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct TileStack {
    pub side: u32,
    pub slots: u32,
    pub data: Vec<u8>,
}

/// The tiles' stacks and where each slot is (`buildTileStacks`' `{ stacks, place }`): `place` four bytes a slot, its
/// stack, then its layer there, low byte first, then 0.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct TileStacks {
    pub stacks: Vec<TileStack>,
    pub place: Vec<u8>,
}

/// The ground.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Terrain {
    /// Each 32 ft cell its own vertices (four, or `(sub + 1)^2` on a fine grid), textured from `atlas`.
    pub mesh: Mesh,
    pub atlas: Atlas,
    /// Whether `mesh.shade` is the baked light (`.LTE`, or 4x4 Evolution's shade map).
    pub has_lte: bool,
    /// Cells a side.
    pub grid: u32,
    /// Indices a cell on a fine grid (`sub * sub * 6`), 6 on the coarse one; 0 for the drawn ground (`relief`).
    pub indices_per_cell: u32,
    /// The drawn ground (Smooth terrain, or a race in Snow: worker/relief-mesh.js), whose coarse level is `mesh`;
    /// None for the game's own two triangles a cell.
    pub relief: Option<ReliefLevels>,
}

/// The maps over the ground (track-build.js `groundMap`, `cover`, `puddles`, `snowCover`; omc-rules `ground_maps`,
/// `snow_cover`), `GROUND_MAP_SIDE` squared samples each.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct GroundMaps {
    /// The drawn ground's height at each sample, feet (`buildGroundMap`).
    pub ground: Option<Vec<f32>>,
    /// What stands over the ground: its height and where the ground is under cover (`buildCoverMap`, `buildShelterMap`).
    pub cover: Option<omc_rules::ground_maps::Cover>,
    /// Where rain stands, a byte a sample against the waterline (`buildPuddleMap`).
    pub puddles: Option<omc_rules::ground_maps::Puddles>,
    /// What the settled snow's depth is made from besides the drawn ground, for a race that begins in Snow
    /// (`snowCover`: `calm`, `held`, the shelter being `cover`'s).
    pub snow: Option<SnowData>,
}

/// `createSnowCover`'s inputs besides the drawn ground (track-build.js `snowData`).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct SnowData {
    pub calm: Vec<f32>,
    pub held: Vec<u8>,
}

/// The drawn ground's levels of detail (track-build.js `terrain.relief`): the fine level whole, and the coarse level's
/// chunks and snow, its mesh being `Terrain::mesh`.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct ReliefLevels {
    pub fine: crate::relief_mesh::ReliefLevel,
    pub coarse_chunks: Vec<crate::relief_mesh::ReliefChunk>,
    /// The coarse level's settled snow a vertex, feet (empty: none).
    pub coarse_snow: Vec<f32>,
    /// The tolerance the fine level was cut to, feet.
    pub tolerance_ft: f64,
}

/// One mesh of CPR's road layer.
#[derive(Clone, Debug, PartialEq)]
pub struct RoadMesh {
    /// Into `RoadRender::textures` by the `.TTX` slot; `None` for the catch fence (`RoadRender::fence`).
    pub slot: Option<usize>,
    /// A wall (casts shadows) rather than the road's surface.
    pub wall: bool,
    pub mesh: Mesh,
}

/// CART Precision Racing's road layer for drawing (`worker/cpr-road.js` `render`).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct RoadRender {
    pub meshes: Vec<RoadMesh>,
    /// The `.TTX` slots' textures (`None` where the art is missing).
    pub textures: Vec<Option<TextureId>>,
    pub fence: Option<TextureId>,
    /// Where the road covers the ground, from above: one byte a texel over `bounds` `[x, z, width, depth]` feet.
    pub mask: Option<(u32, u32, Vec<u8>, [f64; 4])>,
}

/// One part of a truck for drawing.
#[derive(Clone, Debug, PartialEq)]
pub struct TruckPart {
    /// "body", "tireLeft", "tireRight", "tireFR".., "axle", "driveshaft", "axleFront", "axleRear".
    pub role: String,
    pub model: Model,
}

/// A truck's models for drawing (`buildTruckRender`).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct TruckRender {
    /// The truck's id ("BIGFOOT.TRK", "EVO2:AMT.TRK", "CPR:DAVIS.CAR").
    pub file: String,
    pub name: String,
    pub game: Option<String>,
    pub parts: Vec<TruckPart>,
    /// The four wheel anchors, body feet, game frame (FR, FL, RR, RL).
    pub anchors: Vec<Option<[f64; 3]>>,
    /// How far each wheel is drawn over the simulation's hub (CPR).
    pub tire_lift: Option<Vec<f64>>,
    /// The hull points, body feet, game frame: where crash damage dents the body (zone n is point n - 1).
    pub scrape_points: Vec<[f64; 3]>,
    /// The bars, shocks and driveshafts drawn between the axles and the body (game/suspension.js), an MTM truck's.
    pub suspension: Option<TruckSuspension>,
    /// The TRK's lamps (truck-build.js `lights`), an MTM truck's.
    pub lights: Vec<TruckLight>,
    /// Its 3D cockpit in `RenderData::cockpits`, where it has one (Community Patch 4's; `crate::cockpit3d`).
    pub cockpit: Option<usize>,
    /// The files its manifest and models name that no mounted archive has (`MODELS\..`, `ART\..`), sorted: a body,
    /// tires or textures drawn without them. OMC only: OpenMTM2 builds such a truck without a word
    /// (docs/OPENMTM2_BUGS.md); `crate::truck::missing_notice` words it.
    pub missing: Vec<String>,
    /// An Evolution vehicle's driver's head, body feet, game frame (its TRK's `driverHead.initBPos`, else 3 ft over the
    /// origin): where 4x42.exe's Hood view sits (OMC only, user 2026-12-14; omc-rules `cameras::evo_hood_eye`). None
    /// for the other games' trucks.
    pub driver_head: Option<[f64; 3]>,
    /// An Evolution vehicle's engine, for its counters (`omc_rules::evo_engine`).
    pub evo_engine: Option<omc_rules::evo_engine::Engine>,
    /// A destructible truck's parts (`.TR2`), in the manifest's order; empty for any other.
    pub destructible: Vec<DestructiblePart>,
    /// The flags it flies (`.TR2`): those with their picture and their place.
    pub flags: Vec<TruckFlag>,
    /// Its own engine sounds (`.TR2`), none when it has the game's.
    pub engine_sounds: Option<omc_rules::sound_model::EngineSounds>,
}

/// A truck's flag (truck-build.js `truckFlags`) and its picture, by its stem and once the truck is in a build's table.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct TruckFlag {
    pub spec: omc_rules::flag_cloth::FlagSpec,
    pub picture: String,
    pub texture: Option<TextureId>,
}

/// The name a flag's picture is kept under in a truck's textures: apart from the body's, as the JS keeps
/// `flagTextures`.
pub fn flag_texture_key(stem: &str) -> String {
    format!("FLAG:{stem}")
}

/// A part of a destructible truck (truck-build.js `destructibleParts`): its model, put at its offset here so it is drawn
/// in the body's own frame and dented by the body's zones, and what the rules need of it. One without its model is never
/// drawn or lost, and keeps its number for the masks.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct DestructiblePart {
    pub model: Option<Model>,
    pub spec: omc_rules::truck_parts::PartSpec,
    /// The truck's lamps that go with it, by their number in `TruckRender::lights`.
    pub lights: Vec<usize>,
}

/// A lamp of a truck's TRK (truck-build.js `lights`, game/truck-lights.js): its type, where it sits (body feet, game
/// frame), its lens bitmap's radius, its aim (radians) and spin, its cone and blink, and its art.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct TruckLight {
    pub kind: i32,
    pub pos: [f64; 3],
    pub radius: f64,
    pub heading: f64,
    pub pitch: f64,
    pub spin: f64,
    pub cone_length: f64,
    pub cone_base: f64,
    pub cone_rim: f64,
    pub ms_on: f64,
    pub ms_off: f64,
    /// The lens bitmap's and the cone's fuzz texture's names, upper case ("" for none).
    pub source: String,
    pub cone_texture: String,
    /// Their textures, once the truck is in a build's table.
    pub source_texture: Option<TextureId>,
    pub cone_texture_id: Option<TextureId>,
}

/// The name a lamp's art is kept under in a truck's textures: apart from the body's, as the JS keeps `lightTextures`.
pub fn lamp_texture_key(name: &str) -> String {
    format!("LAMP:{name}")
}

/// A truck's visible suspension (truck-build.js `suspension`): the TRK's offsets and the ribbons' textures.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct TruckSuspension {
    pub axlebar: [f64; 3],
    pub driveshaft: [f64; 3],
    pub shock_texture_name: String,
    pub bar_texture_name: String,
    /// A 4x4 Evolution truck's instead (foreign-truck-build.js `evoSuspension`).
    pub evo: Option<omc_rules::evo_suspension::EvoSuspension>,
    pub shock_texture: Option<TextureId>,
    pub bar_texture: Option<TextureId>,
}

/// What a weather's sky is made from (`crate::track::weather_sky`).
#[derive(Clone, Debug, PartialEq)]
pub struct SkySource {
    /// The level's own sky (or MTM's old one), without `.RAW`.
    pub stem: Option<String>,
    /// The level's palette, 768 bytes.
    pub palette: Vec<u8>,
    /// The track's own sky (omc-rules `ambience`), drawn in Clear weather (track-build.js `loadSky`).
    pub ambience: Option<omc_rules::ambience::Ambience>,
}

/// The sky texture and how it is drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct Sky {
    pub name: String,
    pub texture: TextureId,
    /// MTM1's flat sky: the horizon colour it fades into. `None` for MTM2's dome.
    pub flat_horizon: Option<[u8; 3]>,
    /// A flat sky fixed in the world at this height, feet (`sky.flat.ceilingFt`: a Terminal Velocity, Fury3 or
    /// Hellbender level's ceiling, which can be flown up to); `None` hangs it over the camera, as MTM1's.
    pub flat_ceiling_ft: Option<f64>,
}

/// A stadium's drawn cells, `[col0, col1) x [row0, row1)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Footprint {
    pub col0: i32,
    pub col1: i32,
    pub row0: i32,
    pub row1: i32,
}

/// Everything the base look draws.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct RenderData {
    /// "MTM1", "MTM2", "CPR", "EVO1", "EVO2".
    pub game: String,
    pub title: Option<String>,
    pub track_name: Option<String>,
    pub music_name: Option<String>,
    /// The track's own sky, haze and light (omc-rules `ambience`, game/ambience.js), or None: the weather scene applies
    /// its haze in Clear weather and its light tint in every weather (track-build.js `ambience`).
    pub ambience: Option<omc_rules::ambience::Ambience>,
    pub terrain: Terrain,
    /// What the drawn ground is made from besides the heights (track-build.js `relief`: game/terrain-relief.js
    /// `buildReliefData`), with Smooth terrain; None when the drawn ground is the game's own.
    pub relief: Option<omc_rules::terrain_relief::ReliefData>,
    /// The maps over the ground the scenery reads (track-build.js `groundMap`, `cover`, `puddles`, `snowCover`), each
    /// built only where its part is on (omc-rules `visuals::track_visuals`).
    pub ground_maps: GroundMaps,
    pub ground_boxes: Option<Mesh>,
    pub road: Option<RoadRender>,
    pub textures: Vec<Texture>,
    pub texture_index: HashMap<String, TextureId>,
    pub models: Vec<Model>,
    pub model_index: HashMap<String, ModelId>,
    pub objects: Vec<PlacedObject>,
    /// Camera-centred backdrop models.
    pub backdrops: Vec<ModelId>,
    pub trucks: Vec<TruckRender>,
    /// The trucks' 3D cockpits (`crate::cockpit3d::add_truck_cockpits`), when they are read.
    pub cockpits: Vec<crate::cockpit3d::Cockpit3dRender>,
    /// The SIT's grid shown before a race: a truck (index into `trucks`) and its matrix.
    pub grid_preview: Vec<(usize, [f32; 16])>,
    pub blimp: Option<ModelId>,
    pub heli: Option<ModelId>,
    /// The pterodactyl the third rescue brings (TERYL.BIN, keyframed by its four wing frames).
    pub teryl: Option<ModelId>,
    pub sky: Option<Sky>,
    /// What another weather's sky is made from (the level's sky stem and palette), for a weather changed in a race
    /// (race.js `setWeather`: `updateSky`; `crate::track::weather_sky`).
    pub sky_source: Option<SkySource>,
    /// The start lights' colours: level palette entries 0 (off), 1 (red) and 2 (green).
    pub start_light_colours: Option<[[u8; 3]; 3]>,
    /// The level palette's colours the drag tree's face uses (track-build.js `dragTreeColours`): index and RGB.
    pub drag_tree_colours: Option<Vec<(u8, [u8; 3])>>,
    pub water_level_ft: Option<f64>,
    /// The game's water art (`crate::effects_art`): the eight `RIPPL` frames cropped (`cropWaterFrame`) and the ice's
    /// `SNOW0-3` mosaic (`iceMosaic`), read where the level has water or lakes.
    pub water_art: Option<WaterArt>,
    /// Community Patch 4's lakes with their sheets and shores (`crate::lake_sheets`, worker/cp4-world.js).
    pub lakes: Vec<crate::lake_sheets::LakeBody>,
    /// The lakes' tile map, its side and each id's surface (`lakes.tileMap`, `cells`, `levelFt`): the eye's water is a
    /// lake's over its tiles (game/lakes.js `waterLevelAt`).
    pub lake_map: Option<(Vec<u8>, usize, Vec<f32>)>,
    /// Community Patch 4's Normal-Water art (track-build.js `loadWaterDetail`): the track's `<level>_WMSK` (its red
    /// channel, at most 4096 a side) and `<level>_WDTL` (at most `DETAIL_MAX_DIM`), where it has them.
    pub water_mask: Option<crate::image::Image>,
    /// Community Patch 4's waterfalls built for drawing (`crate::falls`, cp4-falls.js `buildTrackFalls`), and the
    /// eight `RIPPL` frames they wear without a texture of their own.
    pub falls: Option<openphotex_sim::cp4::falls::FallMeshes>,
    /// The falls' own textures (`fallTextures`: the track's .ANI animation of the stem's name, or the still
    /// `ART\<stem>` or its HD picture), each once, and each built fall's index there (None for the ripple).
    pub fall_textures: Vec<FallTexture>,
    pub fall_texture_of: Vec<Option<usize>>,
    pub water_detail: Option<crate::image::Image>,
    /// Community Patch 4's fog volumes (track-build.js `fogVolumes`, omc-rules `fog_volumes`): the SIT's type 14 boxes,
    /// then the falls' mist, each with the drawn ground under it.
    pub fog_volumes: Vec<omc_rules::fog_volumes::FogVolume>,
    /// Community Patch 3's track lights (track-build.js `trackLights`, omc-rules `track_lights`): the SIT's type 12 boxes,
    /// the first 128, each with the ground's height under its pool.
    pub track_lights: Vec<omc_rules::track_lights::TrackLight>,
    /// Community Patch 4's trees and grass by species (worker/cp4-world.js `buildVegetation`), their models named as
    /// `model_index` keys them.
    pub vegetation: Vec<omc_rules::vegetation::VegSpeciesDraw>,
    /// Community Patch 4 beta 0.53's shadow shells (worker/cp4-world.js `buildShadowShells`), game feet.
    pub shadow_shells: Vec<omc_rules::shadow_shells::Shell>,
    /// 4x4 Evolution's grass (worker/evo-track-build.js `grass`, render/evo-grass.js).
    pub evo_grass: Option<EvoGrassData>,
    /// 4x4 Evolution's AI life (`life`, game/evo-life.js): where LIFE.POD's bird is installed and the level has 3
    /// checkpoints or more.
    pub evo_life: Option<EvoLifeData>,
    pub stadium: Option<Footprint>,
    /// The ground tiles overlap by two pixels (MTM2's look).
    pub tile_overlap: bool,
    pub world_cells: u32,
    pub world_ft: f64,
    /// The LVL's sun direction (16.16, game frame).
    pub sun_vector: Option<[f64; 3]>,
    /// A first view: the first course straight's start and end, game feet.
    pub viewpoint: Option<([f64; 3], [f64; 3])>,
}

/// A waterfall's own texture (cp4-falls.js `fallTextures`): its frames and the delay a frame, in the engine's ticks
/// (65536 a second; 0 for a still).
#[derive(Clone, Debug, PartialEq)]
pub struct FallTexture {
    pub name: String,
    pub frames: Vec<Texture>,
    pub delay: f64,
}

/// The game's water art (render/water-effects.js): the surface's frames, each 60 x 60, and the ice over it in Snow.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WaterArt {
    /// Eight frames, or none where one is missing.
    pub frames: Vec<crate::image::Image>,
    /// The ice's 2 x 2 mosaic, where all four are there.
    pub ice: Option<crate::image::Image>,
    /// A wheel's spray (`WAKEBLOB`) and a ripple's rings (`SPLATRIP`), the base look's (water-effects.js).
    pub blob: Option<crate::image::Image>,
    pub ripple: Option<crate::image::Image>,
}

impl RenderData {
    /// The texture of a name, if loaded.
    pub fn texture(&self, name: &str) -> Option<&Texture> {
        self.texture_index.get(name).map(|&i| &self.textures[i])
    }
    /// The model of a name, if built.
    pub fn model(&self, name: &str) -> Option<&Model> {
        self.model_index.get(name).map(|&i| &self.models[i])
    }
}

/// A row-major game-frame rotation and a position (game feet) as a column-major scene matrix
/// (`shared/scene-frame.js` `toSceneMatrix`).
pub fn to_scene_matrix(m: &[f64; 9], pos: &[f64; 3]) -> [f32; 16] {
    [
        m[0] as f32, m[3] as f32, -m[6] as f32, 0.0,
        m[1] as f32, m[4] as f32, -m[7] as f32, 0.0,
        -m[2] as f32, -m[5] as f32, m[8] as f32, 0.0,
        pos[0] as f32, pos[1] as f32, -pos[2] as f32, 1.0,
    ]
}

/// 4x4 Evolution's grass: the pattern, the cells' classes and the shade map (omc-rules `evo_grass`), and the grass
/// texture, a 2 x 2 sheet of slots.
#[derive(Clone, Debug, PartialEq)]
pub struct EvoGrassData {
    pub field: omc_rules::evo_grass::GrassField,
    pub texture: Texture,
}

/// 4x4 Evolution's AI life: the bird's model, the computer drivers' line the flocks follow and the checkpoints they
/// start at without one (game feet).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct EvoLifeData {
    pub model: ModelId,
    pub path: Vec<[f64; 3]>,
    pub checkpoints: Vec<[f64; 3]>,
}
