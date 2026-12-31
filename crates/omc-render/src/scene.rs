//! What the renderer draws a track from: plain data, so this crate does not depend on the asset build. The asset build
//! (OpenMTM2 `src/worker/track-build.js`, ported in omc-assets) and the app's debug view both fill these.
//!
//! Everything here is in the scene frame of OpenMTM2's `src/shared/scene-frame.js`: feet, x right, y up, and z the game's
//! z mirrored (scene = (x, y, -z)), so the frame is right-handed and front faces wind counter-clockwise. Placements are
//! column-major 4x4 scene matrices (three.js `Matrix4.elements`). Textures are RGBA8 in sRGB, rows top first.

/// A texture in the set: which array, which layer of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TextureRef {
    pub array: u32,
    pub layer: u32,
}

/// A stack of same-sized textures, drawn as one 2D texture array (part-merge.js's texture stacks).
#[derive(Debug, Clone, Default)]
pub struct TextureArray {
    pub width: u32,
    pub height: u32,
    /// Each layer's RGBA8 pixels, `width * height * 4` bytes.
    pub layers: Vec<Vec<u8>>,
}

/// Every texture of a track: the arrays `TextureRef::array` indexes.
#[derive(Debug, Clone, Default)]
pub struct TextureSet {
    pub arrays: Vec<TextureArray>,
    /// The layers (array, layer) that take Community Patch 4's mipmaps (omc-rules `cp4_mips`; track-scene.js
    /// `modelTexture`: a model's picture in the enhanced look), where they are see-through squares of a power of two.
    pub cp4_mips: Vec<(u32, u32)>,
    /// The arrays sampled with V clamped, sorted: a backdrop's pictures, whose panels run round the horizon (U) but not
    /// over it (render/track-scene.js `createBackdrops`: `wrapT` ClampToEdge).
    pub clamp_v: Vec<u32>,
}

/// The start lights' lamps (track-scene.js `setStartLights`: STRTRED.RAW and STRTGRN.RAW).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartLamp {
    Red,
    Green,
}

/// How a surface takes the light (track-scene.js: the ground's `MeshBasicMaterial` in the classic look, a model's
/// `MeshLambertMaterial`, faceted in the classic look and smooth in the enhanced one).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Lighting {
    /// As its texture and colours are: the classic ground, emissive faces, the debug view.
    #[default]
    Unlit,
    /// The sun and the ambient light on each face's own normal.
    Flat,
    /// The sun and the ambient light on the vertex normals.
    Smooth,
}

/// How a part of a mesh is drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Material {
    /// None: the colour alone.
    pub texture: Option<TextureRef>,
    /// Multiplies the texture and the vertex colours, RGBA8 (sRGB).
    pub color: [u8; 4],
    /// Texels under half alpha are not drawn (the colour key's cut-outs).
    pub cutout: bool,
    /// Drawn from both sides.
    pub double_sided: bool,
    /// A start lamp: its colour follows the countdown.
    pub lamp: Option<StartLamp>,
    /// The stock 3D cockpit selector: recolour only the selected letter and circle in its original texture.
    pub gear_selector: bool,
    /// Alpha blended over what is behind, after the solid world, not writing depth (glass, lenses).
    pub blended: bool,
    pub lighting: Lighting,
    /// Drawn a little toward the eye (CPR's road over the ground it covers: `polygonOffsetUnits` -2).
    pub depth_bias: bool,
    /// MRGL_TEXTURECYCLE: this many frames from `texture.layer` on, in consecutive layers.
    pub frames: u8,
    /// How long each of them lasts, seconds; 0 for a fifteenth.
    pub frame_seconds: f32,
    /// The classic look's unlit ground and ground boxes: as bright as the weather's light lets it, lightning's too
    /// (weather-scene.js `applyLight`: their material's colour `min(1, k)`).
    pub weather_shade: bool,
    /// Community Patch 4's foliage (track-scene.js `foliage`, CP4_EXE_ANALYSIS.md 15.12) in sixteenths, 0 to 16: a lit
    /// face takes the sun's cosine as `mix(max(n.l, 0), |n.l|, t)`, so a leaf lit from behind glows.
    pub translucency: u8,
    /// A cut-out's alpha test (track-scene.js `modelMaterial`: `alphaTest`, MRGL_MATERIAL's ALPHAREF) in sixteenths: 0
    /// for half (three.js's 0.5, every cut-out without ALPHAREF), 1 to 15 the texel's alpha under which it is not drawn.
    pub alpha_ref: u8,
    /// A lit material's emissive light (MRGL_MATERIAL's EMISSIVE: white at `emissiveIntensity`) in fifteenths, 0 to 15,
    /// added to the light the face takes.
    pub emissive: u8,
    /// Added to what is behind (three.js `AdditiveBlending`: the source by its alpha, plus what is there), in the pass
    /// `blended` puts it in.
    pub additive: bool,
    /// Whether it writes depth: None for what `blended` says (a solid writes it, a blended part not); Some where
    /// MRGL_MATERIAL says otherwise (`depthWrite: (alphaTested && !blended) || !NOZWRITE`).
    pub depth_write: Option<bool>,
    /// Community Patch 3's shading (track-scene.js `modelMaterial`: a lit record's Phong, its reflection and Fresnel, a
    /// normal map and occlusion), None for the plain Lambert of the game's own art. Drawn by world.wgsl's `CP3`
    /// variant, built only for a track that has such a part (renderer.rs `PipeKey::cp3`).
    pub cp3: Option<Cp3>,
    /// Physically based material layer (pbr.wgsl, docs/PBR_MATERIALS.md), None when PBR material layers are off.
    /// Drawn by world.wgsl's `PBR` variant (renderer.rs `PipeKey::pbr`).
    pub pbr: Option<PbrMaterial>,
}

/// Physically based surface material parameters for a mesh part (pbr.wgsl, docs/PBR_MATERIALS.md).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PbrMaterial {
    /// Tangent-space normal map layer in the part's texture array (OpenGL +Y up), None for flat shading normal.
    pub normal_layer: Option<u32>,
    /// Packed ORM+Clearcoat map layer in the part's texture array (R=AO, G=Roughness, B=Metallic, A=Clearcoat).
    pub orm_layer: Option<u32>,
    /// Emissive map layer in the part's texture array (RGB=emissive color, A=night-only mask).
    pub emissive_layer: Option<u32>,
    pub roughness: f32,
    pub metallic: f32,
    pub clearcoat: f32,
    pub clearcoat_roughness: f32,
    pub normal_scale: f32,
    pub ao_strength: f32,
    /// Dielectric F0 reflectance (`0.16 * r^2`, 0.04 default).
    pub f0_dielectric: f32,
    pub emissive_color: [f32; 3],
    pub emissive_strength: f32,
    pub emissive_night_only: bool,
    pub wet_roughness: f32,
    pub wet_darken: f32,
    /// True if `normal_layer` came from a CP3 normal map whose alpha holds an inverted shine mask.
    pub cp3_shine_mask: bool,
    /// Optional Fresnel alpha opening carried over from a CP3 blended glass record `(bias, strength)`.
    pub fresnel_alpha: Option<(f32, f32)>,
    /// Environment reflection multiplier (1.0 default).
    pub env_boost: f32,
}

impl Default for PbrMaterial {
    fn default() -> Self {
        Self {
            normal_layer: None,
            orm_layer: None,
            emissive_layer: None,
            roughness: 0.72,
            metallic: 0.0,
            clearcoat: 0.0,
            clearcoat_roughness: 0.12,
            normal_scale: 0.85,
            ao_strength: 0.65,
            f0_dielectric: 0.04,
            emissive_color: [0.0; 3],
            emissive_strength: 0.0,
            emissive_night_only: false,
            wet_roughness: 0.45,
            wet_darken: 0.22,
            cp3_shine_mask: false,
            fresnel_alpha: None,
            env_boost: 1.0,
        }
    }
}

/// Per-tile PBR properties for terrain and ground boxes (`ground.wgsl` `GROUND_PBR`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GroundSlotPbr {
    pub roughness: f32,
    pub metallic: f32,
    pub clearcoat: f32,
    pub normal_strength: f32,
    pub wet_roughness: f32,
    pub wet_darken: f32,
    pub ao_strength: f32,
    pub reflectance: f32,
    /// How much of rain's shine it holds, 0 to 1 (omc-rules `SurfacePreset::rain_sheen`).
    pub rain_sheen: f32,
    /// The slot's terrain maps (`GroundTiles::pbr_maps`), None for its values alone.
    pub map: Option<GroundSlotMap>,
}

/// Where a ground slot's terrain maps are and how they lie (docs/PBR_MATERIALS.md "Terrain maps"): its pair in
/// `GroundPbrMaps` (the normal at layer `2 * pair`, the ORM at `2 * pair + 1`), which of the two the pair has, and over
/// the tile or over the world, repeating every `feet` feet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GroundSlotMap {
    pub pair: u32,
    pub normal: bool,
    pub orm: bool,
    pub world: bool,
    pub feet: f32,
}

/// The ground's terrain maps (OpenMetalCrush desktop addition): `side` squared RGBA8 layers, linear, two a pair (a
/// tangent-space normal, OpenGL +Y up, then an ORM: R occlusion, G roughness, B metallic, A clearcoat), each layer
/// after the last.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GroundPbrMaps {
    pub side: u32,
    pub layers: Vec<Vec<u8>>,
}

impl Default for GroundSlotPbr {
    fn default() -> Self {
        Self {
            roughness: 0.88,
            metallic: 0.0,
            clearcoat: 0.0,
            normal_strength: 0.9,
            wet_roughness: 0.36,
            wet_darken: 0.30,
            ao_strength: 0.70,
            reflectance: 0.40,
            rain_sheen: 0.12,
            map: None,
        }
    }
}

/// The specular of a Community Patch 3 material (three.js Phong's `specular`): none (Lambert), black (a record's lit
/// face: only the Schlick term at a grazing light), Community Patch 3's shine (a shiny facet, `CP3_SHINE`), or
/// three.js's default 0x111111 (a TEXSOLID part's glass).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Specular {
    #[default]
    None,
    Black,
    Shine,
    Glass,
}

/// Community Patch 3's shading of a part (track-scene.js `modelMaterial`, `shineMask`, `fresnel`, `normalFor`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Cp3 {
    /// The normal map's layer in the part's texture array (`<stem>_N`), and its scale (`normalScale`: x by it, y by
    /// minus it, Community Patch 3's normal maps pointing green down). Its alpha masks the shine (`shineMask`).
    pub normal_layer: Option<u32>,
    pub normal_scale: f32,
    /// The occlusion's layer in the part's texture array (`<stem>_AO`): it darkens the ambient light.
    pub ao_layer: Option<u32>,
    pub specular: Specular,
    /// Phong's `shininess`.
    pub shininess: f32,
    /// How much of the sky it mirrors (`reflectivity`, the Mix combine), 0 for none.
    pub reflectivity: f32,
    /// The Fresnel term's bias and strength (`fresnel`), None for none; with `fresnel_alpha` it opens a blended face
    /// toward opaque at a glancing angle.
    pub fresnel: Option<(f32, f32)>,
    pub fresnel_alpha: bool,
}

impl Material {
    /// Whether it writes depth (`depth_write`, else not when blended).
    pub fn writes_depth(&self) -> bool {
        self.depth_write.unwrap_or(!self.blended)
    }
}

impl Default for Material {
    fn default() -> Self {
        Material {
            texture: None,
            color: [255; 4],
            cutout: false,
            double_sided: false,
            lamp: None,
            gear_selector: false,
            blended: false,
            lighting: Lighting::Unlit,
            depth_bias: false,
            frames: 1,
            frame_seconds: 0.0,
            weather_shade: false,
            translucency: 0,
            alpha_ref: 0,
            emissive: 0,
            additive: false,
            depth_write: None,
            cp3: None,
            pbr: None,
        }
    }
}

/// A run of a mesh's indices with one material.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeshPart {
    pub first_index: u32,
    pub index_count: u32,
    pub material: Material,
}

/// Triangles with their parts.
#[derive(Debug, Clone, Default)]
pub struct SceneMesh {
    /// x, y, z per vertex, scene feet.
    pub positions: Vec<f32>,
    /// x, y, z per vertex (empty: none; a lit part then takes its faces' own).
    pub normals: Vec<f32>,
    /// u, v per vertex (empty: all 0).
    pub uvs: Vec<f32>,
    /// RGBA8 per vertex, multiplying the material (empty: white). The classic terrain's baked shade goes here.
    pub colors: Vec<u8>,
    pub indices: Vec<u32>,
    pub parts: Vec<MeshPart>,
}

impl SceneMesh {
    pub fn vertex_count(&self) -> usize {
        self.positions.len() / 3
    }
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }
}

/// One placement of a model.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    /// Column-major scene matrix of the model's origin.
    pub matrix: [f32; 16],
    /// The SIT object it is (moved by the simulation's box poses), if any.
    pub sit_index: Option<i64>,
    /// A scale applied in the model's own frame before `matrix`, kept when the simulation moves it (the debug view's
    /// cuboids are one unit box scaled to each object's size); 1 for real models.
    pub local_scale: [f32; 3],
}

/// A model and where it stands: one instanced draw a part (track-scene.js `placeObjects`).
#[derive(Debug, Clone, Default)]
pub struct PlacedModel {
    pub mesh: SceneMesh,
    pub placements: Vec<Placement>,
    /// Camera-facing scenery (SIT types 8 and 9): turned about its vertical toward the camera.
    pub facing: bool,
    /// An animated model's frames (track-scene.js `placeAnimatedObjects`): its placements share one pose, blended into
    /// its vertices each frame (keyframed.rs). `None` for a still model.
    pub keyframes: Option<crate::keyframed::Keyframes>,
}

/// A polyline (the course in the debug view).
#[derive(Debug, Clone, Default)]
pub struct SceneLine {
    pub points: Vec<[f32; 3]>,
    pub color: [u8; 4],
    pub closed: bool,
}

/// The level's sky (track-scene.js `createSky`): the art the dome wraps (256 rows from the horizon up), and the cap's
/// colour (`skyCapColor`).
#[derive(Debug, Clone, Default)]
pub struct Sky {
    pub width: u32,
    pub height: u32,
    /// RGBA8, rows top first; empty for a flat colour.
    pub rgba: Vec<u8>,
    pub cap_color: [u8; 3],
    /// MTM1's own sky or a Terminal Velocity, Fury3 or Hellbender level's (track-scene.js `createFlatSky`): a flat
    /// ceiling with the art fixed to the world, fading into its horizon colour; `None` for the dome.
    pub flat: Option<FlatSky>,
    /// The track's own sky (omc-rules `ambience::ambient_sky`), which the realistic sky takes too: whether it has
    /// colours of its own, or its picture alone (the art's alpha says where that is). `None` for any other sky.
    pub track: Option<TrackArt>,
}

/// What a track's own sky brings (`Sky::track`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrackArt {
    pub colours: bool,
}

/// A flat sky (track-scene.js `createFlatSky`): the horizon colour it fades into with distance, and the height it is
/// fixed at in the world, feet (`sky.flat.ceilingFt`: a level's ceiling, which can be flown up to); `None` hangs it
/// over the camera wherever it goes, as MTM1's.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FlatSky {
    pub horizon: [u8; 3],
    pub ceiling_ft: Option<f32>,
}

/// A truck as drawn (truck-object.js): its body, a wheel at each corner (front right, front left, rear right, rear
/// left, each modelled about its hub with the axle along x), and the hubs in the truck's own game frame (feet).
#[derive(Debug, Clone, Default)]
pub struct TruckModel {
    pub body: SceneMesh,
    pub wheels: [SceneMesh; 4],
    /// The front and rear axle models, each about the middle of its axle (empty: none).
    pub axles: [SceneMesh; 2],
    pub hubs: [[f64; 3]; 4],
    /// A wheel drawn bigger or smaller than the simulation's tire stands higher or lower by this (`tireLift`).
    pub tire_lift: [f64; 4],
    /// The driveshaft model, along +z from its middle, stretched between the transfer case and each axle (empty: none).
    pub driveshaft: SceneMesh,
    /// The bars and shocks drawn as ribbons facing the eye, and the driveshafts (game/suspension.js): an MTM truck's.
    pub suspension: Option<TruckRibbons>,
    /// The hull points, body feet in the game's axes: where crash damage dents the body (zone n at point n - 1).
    pub hull: Vec<[f64; 3]>,
    /// A destructible truck's parts (omc-rules `truck_parts`), each a piece of `body`; none for any other truck.
    pub destructible: Vec<TruckPart>,
    /// The flags it flies (`.TR2`): their cloth is each frame's (`RaceDraw::flags`).
    pub flags: Vec<TruckFlag>,
    /// The TRK's lamps as the base look draws them (truck-object.js `createLamps`), in the TRK's order.
    pub lamps: Vec<TruckLamp>,
    /// A 4x4 Evolution truck's lens groups drawn again as their glow (truck-object.js `createEvoLampGlow`): each its
    /// group's triangles in its own art, added to the picture, unlit, at the brightness the race gives it
    /// (`RaceDraw::lamp_glows`).
    pub glows: Vec<SceneMesh>,
}

/// A truck's flag (truck-flags.js): what flies it, its picture, and half a texel of that, by which its edges keep off
/// the picture's (its art repeats; a flag's does not).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TruckFlag {
    pub spec: omc_rules::flag_cloth::FlagSpec,
    pub material: Material,
    pub inset: [f32; 2],
}

/// A destructible truck's part (truck-object.js `partGroups`), in the manifest's order. Departure: OpenMTM2 draws each
/// part as a mesh of its own; here the parts follow the frame in the body's mesh, each with its own vertices, so the
/// shadows, the reflection, the motion and the rays take the whole body as one, and what is off or hangs is in the
/// vertices the body is drawn with (`Renderer::set_truck_body`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TruckPart {
    /// Its vertices and its indices in `TruckModel::body` (both empty: a part without a model).
    pub vertices: std::ops::Range<u32>,
    pub indices: std::ops::Range<u32>,
    /// What it turns about, body feet in the game's axes, and how it hangs (none: it never does).
    pub pivot: [f64; 3],
    pub hinge: Option<omc_rules::truck_parts::Hinge>,
    /// The lamps on it, by their place in `TruckModel::lamps`.
    pub lights: Vec<usize>,
}

/// A truck lamp with optional lens artwork, an authored radius, and for a lamp with a
/// cone and its fuzz texture a beam (render/light-beam.js `beamGeometry`, `beamMaterial`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TruckLamp {
    /// A TRK kind-0 main headlight (including when it is off).
    pub main_headlight: bool,
    pub lens: Option<TextureRef>,
    pub radius: f32,
    pub beam: Option<Beam>,
}

/// An open cone from the lamp (`base` radius) to the rim (`rim` radius at `length` feet), its fuzz texture repeated
/// around and along it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Beam {
    pub length: f32,
    pub base: f32,
    pub rim: f32,
    /// The base look's cone needs it (truck-object.js `createLamps`); "Truck lamps"' light in the air does not.
    pub fuzz: Option<TextureRef>,
}

/// Community Patch 4's 3D cockpit (render/cockpit3d.js `createCockpit3d`), in the truck's body frame (scene axes): the
/// cab, the four moving parts each about its pivot (speedometer, tachometer, wheel, shifter; the pivot in the body's
/// game axes), the six gear lamps and the shift light, the lamps lit by themselves.
#[derive(Debug, Clone, Default)]
pub struct CockpitModel {
    pub cab: SceneMesh,
    pub lit_cab: SceneMesh,
    /// The parts as drawn with the headlights on; `None` draws the part's own.
    pub lit_parts: [Option<SceneMesh>; 4],
    pub parts: [Option<(SceneMesh, [f64; 3])>; 4],
    pub gear_lamps: [SceneMesh; 6],
    pub shift_light: SceneMesh,
}

/// A truck's visible suspension (truck-object.js `ribbons`): the TRK's offsets, body feet in the game's axes, and the
/// materials of the bars and the shocks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TruckRibbons {
    pub axlebar: [f64; 3],
    pub driveshaft: [f64; 3],
    pub bar: Material,
    pub shock: Material,
    /// A 4x4 Evolution truck's parts instead (game/evo-suspension.js): flat pieces, not ribbons that face the eye, and
    /// neither offset is used.
    pub evo: Option<omc_rules::evo_suspension::EvoSuspension>,
}

/// A chunk of the drawn ground (worker/relief-mesh.js `chunks`): 64 x 64 cells at `row`, `col`, a run of its level's
/// indices, and its lowest and highest point (scene feet).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct GroundChunk {
    pub row: u32,
    pub col: u32,
    pub first_index: u32,
    pub index_count: u32,
    pub low: f32,
    pub high: f32,
}

/// One level of detail of the drawn ground: its mesh (one part, the ground's material), its chunks, and with snow cover
/// for a race that begins in Snow how deep the settled snow lies at each vertex, feet (empty: none).
#[derive(Debug, Clone, Default)]
pub struct GroundLevel {
    pub mesh: SceneMesh,
    pub chunks: Vec<GroundChunk>,
    pub snow: Vec<f32>,
}

/// The drawn ground at two levels of detail (Smooth terrain, or snow with depth: worker/relief-mesh.js), the chunks near
/// the camera drawn fine and the rest coarse (track-scene.js `updateTrackWorld`, `FINE_RANGE_FT`).
#[derive(Debug, Clone, Default)]
pub struct GroundLevels {
    pub fine: GroundLevel,
    pub coarse: GroundLevel,
}

/// How the ground's tiles lie in its atlas (worker/terrain-mesh.js `buildTerrainAtlas`), so the ground can read each
/// tile from a stack of its own (render/ground-detail.js `stackLayers`, `atlasUniforms`), and what ground each slot is
/// (its `.TTY` value, game/ground-detail.js `grainShare`).
#[derive(Debug, Clone, Default)]
pub struct GroundTiles {
    /// The atlas's own size, texels.
    pub width: u32,
    pub height: u32,
    pub tile_side: u32,
    pub padding: u32,
    pub slots: u32,
    /// Each slot's `.TTY` value (`atlas.slotValues ?? sim.textureValues`); empty: none known.
    pub slot_values: Vec<u32>,
    /// Per-slot PBR material parameters (when PBR material layers are enabled); empty: derived from `slot_values`.
    pub pbr_slots: Vec<GroundSlotPbr>,
    /// The terrain maps `pbr_slots` name (PBR material layers' terrain rules); None: none.
    pub pbr_maps: Option<GroundPbrMaps>,
    /// The tiles at their own size where the track has wider art than the atlas holds (worker/terrain-mesh.js
    /// `buildTileStacks`); None: the stack is the atlas's tiles.
    pub stacks: Option<GroundStacks>,
}

/// A stack of same-sized tiles (`buildTileStacks` `stacks[i]`): `slots` layers of `side` squared RGBA8 texels, layer
/// after layer.
#[derive(Debug, Clone, Default)]
pub struct GroundStack {
    pub side: u32,
    pub slots: u32,
    pub data: Vec<u8>,
}

/// The tiles' stacks and where each slot is (`buildTileStacks` `{ stacks, place }`): four bytes a slot, its stack, then
/// its layer there, low byte first, then 0.
#[derive(Debug, Clone, Default)]
pub struct GroundStacks {
    pub stacks: Vec<GroundStack>,
    pub place: Vec<u8>,
}

/// What the ground in the weather reads (render/scenery.js `createGroundSurface`): the race's weather as it begins, the
/// puddle map and the shelter map (`side`, a byte a sample: ground-textures.js `createPuddleTexture`,
/// `createShelterTexture`), whether the ground's mesh carries the settled snow's depth in its colours' alpha (the
/// ground boxes their snow's share there), and the ground's own colour taken broadly (`meanTone`, linear).
#[derive(Debug, Clone, Default)]
pub struct GroundWeather {
    pub weather: i32,
    pub puddles: Option<(u32, Vec<u8>)>,
    pub shelter: Option<(u32, Vec<u8>)>,
    pub snow_depth: bool,
    pub ground_tone: [f32; 3],
    /// The sky art's mean colour (sRGB 0..1, `skyAverage`): what puddles mirror overhead where there is no dome.
    pub sky_average: [f32; 3],
}

/// A track's static picture.
#[derive(Debug, Clone, Default)]
pub struct TrackScene {
    /// The weather's data (atmosphere.rs): the fog's floor, the ground map rain and snow stop at, the game's sprites,
    /// the sun's flare.
    pub weather: crate::atmosphere::WeatherScene,
    /// The world's side, feet: the picture is drawn nine times, a world apart (track-scene.js `WORLD_COPIES`).
    pub world_ft: f32,
    /// The ground, cut in chunks.
    pub terrain: Vec<SceneMesh>,
    pub objects: Vec<PlacedModel>,
    pub lines: Vec<SceneLine>,
    pub sky: Option<Sky>,
    pub textures: TextureSet,
    /// The level palette's indices 0, 1 and 2 as RGB, for the start lights.
    pub lamp_colours: Option<[[u8; 3]; 3]>,
    /// Drawn once, not in nine copies (a stadium, a level whose edges do not meet).
    pub single_copy: bool,
    /// The way to the sun, scene frame (race.js: the light at `(-v0, -v1, v2)` of the level's sun vector).
    pub sun_dir: [f32; 3],
    /// The backdrop models, centred on the camera and drawn behind the world (track-scene.js `createBackdrops`).
    pub backdrops: Vec<SceneMesh>,
    /// The sun's shadows are drawn (the enhanced look: render/sun-shadows.js `enableSunShadows`).
    pub sun_shadows: bool,
    /// Which `terrain` meshes cast the sun's shadow (the ground boxes; not the ground, the water or CPR's road).
    pub casting_terrain: Vec<usize>,
    /// The `terrain` mesh that is the ground itself, which casts with Natural light in every copy of the world
    /// (sun-shadows.js `enableSunShadows` `natural`: the mesh named "terrain").
    pub ground: Option<usize>,
    /// The ground's texture atlas, whose mean colour is the light the ground throws back and what paint mirrors below
    /// the horizon (render/light-rig.js, render/gloss.js `groundArt`).
    pub ground_art: Option<TextureRef>,
    /// A stadium: a roof and no sky, lit by its floodlights whatever the weather (game/lighting.js `FLOODLIT`).
    pub indoor: bool,
    /// The track's own light tint (its .TXV's `lightTint`, omc-rules `ambience`: multipliers with a mean of 1), on the
    /// sun, the light with no direction and the classic look's unlit ground in every weather (weather-scene.js
    /// `applyLight`); None for none.
    pub light_tint: Option<[f32; 3]>,
    /// The trucks' 3D cockpits (`TruckModel`s name theirs by `RenderData`'s order).
    pub cockpits: Vec<CockpitModel>,
    /// The drag tree's lamps' texture layer (TRLFACE.RAW), repainted as the tree runs (`Renderer::paint_layer`).
    pub drag_tree: Option<TextureRef>,
    /// The drag strip's lines on the ground (render/drag-beams.js), shown while the Drag beam lines switch is on.
    pub drag_beams: Option<SceneMesh>,
    /// The track's water and Community Patch 4's lakes (water.rs).
    pub water: Option<crate::water::WaterScene>,
    /// Community Patch 4's trees and grass (vegetation.rs).
    pub vegetation: Option<crate::vegetation::VegetationScene>,
    /// 4x4 Evolution's trees by chunk, each a model near the eye and a card far off (forest.rs).
    pub forest: Option<crate::forest::ForestScene>,
    /// 4x4 Evolution's grass around the camera (evo_grass.rs).
    pub evo_grass: Option<crate::evo_grass::EvoGrassScene>,
    /// 4x4 Evolution's AI life's birds (evo_life.rs).
    pub evo_life: Option<crate::evo_life::EvoLifeScene>,
    /// The recovery helicopter and the pterodactyl (heli.rs), on every track that has them.
    pub heli: Option<crate::heli::HeliScene>,
    /// MTM2's blimp (GOODY.BIN), where the race has it (OpenMTM2 race.js: drawn with the look's model library).
    pub blimp: Option<SceneMesh>,
    /// Community Patch 4 beta 0.53's shadow shells (render/sun-shadows.js `setShadowShells`), each with the index of
    /// its model's entry in `objects`: left out of the sun's shadows while the camera is inside one (shells.rs).
    pub shadow_shells: Vec<(usize, omc_rules::shadow_shells::Shell)>,
    /// Community Patch 4's fog volumes and the falls' mist (fog_volumes.rs).
    pub fog_volumes: Option<crate::fog_volumes::FogVolumesScene>,
    /// Community Patch 3's track lights (track_lights.rs), game feet; none on most tracks.
    pub track_lights: Vec<omc_rules::track_lights::TrackLight>,
    /// CLOUDENV for MTM2's truck reflections in the race's weather (truck_reflection.rs), its side and RGBA8 sRGB.
    pub truck_env: Option<(u32, Vec<u8>)>,
    /// The ground's atlas layout (`ground_art`'s), for its tiles' stack; None for a level without one.
    pub ground_tiles: Option<GroundTiles>,
    /// The drawn ground's two levels, drawn in place of `terrain[ground]` (None: the game's own two triangles a cell).
    pub ground_levels: Option<GroundLevels>,
    /// The game's own ground as a fine grid: how many of its cells go to the side of a 32 ft one (omc-assets
    /// `build_fine_terrain_mesh`), for its coarse level (ground.rs `chunk_plain`); 0 for two triangles a cell.
    pub ground_sub: u32,
    /// The ground in the weather ("Rain puddles", "Snow cover").
    pub ground_weather: GroundWeather,
    /// How much of the snow a prop can hold lies on each placement, 0 to 1, by object and placement (omc-rules
    /// `prop_snow_kept`): an object past its end takes none.
    pub prop_snow: Vec<Vec<f32>>,
}
