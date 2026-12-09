//! The window's GPU and the race's picture at the classic look (OpenMTM2 `src/render/track-scene.js`,
//! `src/render/truck-object.js`, and the renderer set-up of `src/ui/screens/race.js`).
//!
//! - Metal on macOS; Direct3D 12 on Windows with Vulkan as the fallback; Vulkan elsewhere. Never OpenGL.
//! - Every pipeline is built in `Renderer::new`, before the first frame (the rule of OpenMTM2's `warmPools`).
//! - The static scenery (terrain, placed objects, lines) is one render bundle, recorded when the track loads. Its nine
//!   world copies are instances whose offsets and visibility live in the view's uniform (`centreCopies`, `showCopies`),
//!   and a moved object is a write to the instance buffer, so the bundle is never recorded again.
//! - Model parts sharing a texture size share a 2D texture array; a vertex carries its layer.
//! - GPU time per pass from timestamp queries where the device has them (`timing`).

use crate::fog::{srgb_to_linear, Fog};
use crate::frame::{to_scene, to_scene_matrix};
use crate::hud::{Hud, HudPass};
use crate::scene::{Lighting, Material, SceneMesh, StartLamp, TextureArray, TrackScene, TruckModel};
use crate::shader::{Shaders, GLOW, LINE, SHADOW, SHADOW_RESTORE, SKY, WORLD};
use crate::visuals::RenderVisuals;

#[path = "renderer_particles.rs"]
mod renderer_particles;
#[path = "renderer_extensions.rs"]
mod renderer_extensions;
#[path = "renderer_xr.rs"]
mod renderer_xr;
use crate::shadows::{self, Caster, CasterUniform, Cascades, ShadowUniform, CASCADES, CASTER_SLOTS, CASTER_STRIDE, MAP_SIZE, MOTION_EPSILON, SLOT_GROUND, SLOT_LOOSE, SLOT_STATIC, SLOT_TRUCKS};
use crate::timing::{GpuTimer, GpuTimes};
use crate::truck::{truck_matrices, TruckPose};
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Quat, Vec3};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;
use wgpu::util::DeviceExt;

pub(crate) const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Where the world is drawn, in worlds: the original first, then its eight neighbours (track-scene.js `WORLD_COPIES`).
const WORLD_COPIES: [[i32; 2]; 9] = [[0, 0], [-1, -1], [-1, 0], [-1, 1], [0, -1], [0, 1], [1, -1], [1, 0], [1, 1]];
/// A copy is drawn while the camera is within the draw distance and this of it (track-scene.js `COPY_MARGIN_FT`).
const COPY_MARGIN_FT: f64 = 600.0;
/// The enhanced look's anisotropic filtering of the art (track-scene.js `dataTexture`: `texture.anisotropy = 8`).
pub(crate) const ART_ANISOTROPY: u16 = 8;
/// How far a clean-edged cut-out's colour is carried into its see-through texels (game/cutouts.js `bleedCutout`'s
/// default `passes`).
const CUTOUT_BLEED_PASSES: u32 = 3;
/// The near plane, feet (race.js's camera).
pub(crate) const NEAR_FT: f32 = 0.5;

#[derive(Debug)]
pub enum RenderError {
    NoAdapter(String),
    Device(String),
    Shader(String),
    Surface(String),
}

impl std::fmt::Display for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RenderError::NoAdapter(s) => write!(f, "no graphics adapter: {s}"),
            RenderError::Device(s) => write!(f, "graphics device: {s}"),
            RenderError::Shader(s) => write!(f, "shader: {s}"),
            RenderError::Surface(s) => write!(f, "window surface: {s}"),
        }
    }
}

impl std::error::Error for RenderError {}

/// How the window is drawn.
#[derive(Debug, Clone, Copy)]
pub struct RenderOptions {
    /// Wait for the display (Fifo); off, frames go out as soon as they are drawn where the display allows it.
    pub vsync: bool,
    /// The enhanced look's filtered textures (trilinear); off, the classic look's point sampling.
    pub filtered: bool,
    /// The perf harness's: while the window cannot be shown (hidden, or the screen locked) the frame is still drawn,
    /// into a picture of the window's size that is not presented, so its cost is still measured.
    pub draw_when_hidden: bool,
    /// The switches the first race is drawn with, where they are known as the window opens (the `--track` path): its
    /// pipelines are built in place of the game's own picture's, which nothing in that run draws with.
    pub first: Option<RenderVisuals>,
    /// Options' Saved shader cache: where the adapter has a pipeline cache (Vulkan), it is opened seeded from the file
    /// this reads (`pipeline_cache`); None, no cache.
    pub pipeline_cache: Option<crate::pipeline_cache::CacheLoad>,
    /// Headset mode requested when creating the renderer (`Off`, `OpenXr`, `Mock`).
    pub xr: crate::xr::XrMode,
    /// VR eye render scale (0.5..=1.5), read when entering XR.
    pub xr_render_scale: f64,
}

impl Default for RenderOptions {
    fn default() -> Self {
        RenderOptions {
            vsync: true,
            filtered: true,
            draw_when_hidden: false,
            first: None,
            pipeline_cache: None,
            xr: crate::xr::XrMode::Off,
            xr_render_scale: 1.0,
        }
    }
}

/// The camera, game feet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraInput {
    pub position: [f64; 3],
    pub forward: [f64; 3],
    pub up: [f64; 3],
    /// Vertical field of view, degrees.
    pub fov_deg: f64,
}

/// A truck to draw this frame: its model (as loaded) and its pose, already at the copy nearest the camera.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TruckDraw {
    pub model: usize,
    pub pose: TruckPose,
}

/// A level object the simulation moved: its SIT index and pose at its model's origin (game frame).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MovedObject {
    pub sit_index: i64,
    pub pos: [f64; 3],
    pub matrix: [f64; 9],
}

/// One frame's input.
pub struct FrameInput<'a> {
    pub camera: CameraInput,
    pub trucks: &'a [TruckDraw],
    pub moved: &'a [MovedObject],
    /// The countdown is running (the red lamps lit).
    pub start_lights_on: bool,
    pub fog: Fog,
    pub draw_distance_ft: f32,
    /// The race's clock for the texture cycles, seconds.
    pub time_s: f64,
    pub light: Light,
    /// Draw the track's backdrops (Options: "Track backdrops", off by default).
    pub backdrops: bool,
    pub hud: &'a Hud,
    /// The 2D layer (`sprites`): the bitmap menus, under and over the world; `None` for a race.
    pub layer: Option<&'a crate::sprites::Layer2d>,
    /// What a race draws besides the world and the trucks (`RaceDraw::default()` for none).
    pub race: RaceDraw<'a>,
}

/// What a race draws besides the world and the trucks: the truck the cockpit view sits in, the lamps, the 3D cockpit,
/// the rear-view mirror, the drag strip's lines.
#[derive(Debug, Clone, Copy, Default)]
pub struct RaceDraw<'a> {
    /// The truck of `FrameInput::trucks` not drawn, nor its shadow: the one the cockpit view sits in (race.js: "The
    /// truck the cockpit view sits in is not drawn from inside it").
    pub inside: Option<usize>,
    /// The lamps lit this frame.
    pub lamps: &'a [LampDraw],
    /// The 3D cockpit the view sits in.
    pub cockpit: Option<CockpitDraw>,
    /// The rear-view mirror's second view, drawn into the picture `MIRROR_IMAGE` names.
    pub mirror: Option<MirrorView>,
    /// The drag strip's lines on the ground (Options, Drag beam lines).
    pub drag_beams: bool,
    /// The main camera's projection centre moved up the screen (three.js `projectionMatrix.elements[9]`: the 3D
    /// cockpit's centre row), 0 for none.
    pub centre_shift: f32,
    /// What the water reads besides the camera and the weather (water.rs): the tide, the pause, the wheels' spin.
    pub water: crate::water::WaterInput<'a>,
    /// The sun, the moon and the lens flare (sun_flare.rs), the enhanced look's: None draws none of them.
    pub sun: Option<SunDraw<'a>>,
    /// The shade under each truck with Natural light (ground.rs `contact_patch`, render/contact-shade.js).
    pub contact: &'a [crate::ground::ContactPatch],
    /// The lights on the ground this frame (game/truck-lights.js `placeHeadlightPools`, start-lamps.js): every one shown
    /// is summed at each lit point, put out or not; none while none is lit. Drawn only where the race's pipelines have
    /// them (`RenderVisuals::pools`).
    pub pools: &'a [PoolLight],
    /// The classic look's ground is lit (weather-scene.js `set`: its lit twin in the weathers that light the lamps).
    pub ground_lit: bool,
    /// Time Attack's see-through ghost truck (race.js `ghostTruck`), drawn with the extension scene's pipeline.
    pub ghost: Option<TruckDraw>,
    /// A mode's say over each truck's wheels and axles (combat-scene.js `setTire`, `setAxle`), by `FrameInput::trucks`.
    pub truck_looks: &'a [crate::extensions::combat_scene::TruckLook],
    /// The loose wheels (combat-scene.js: a truck's own tire drawn on its own).
    pub loose_tires: &'a [crate::extensions::combat_scene::LooseTire],
    /// The 4x4 Evolution lens groups glowing this frame (truck-object.js `createEvoLampGlow` `update`).
    pub lamp_glows: &'a [LampGlow],
}

/// A 4x4 Evolution lens group's glow this frame: truck `truck` of `FrameInput::trucks`, its model's glow `glow`
/// (`TruckModel::glows`), at `brightness` (the lamp's level times its facing, times the passes 4x42.exe draws it).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LampGlow {
    pub truck: usize,
    pub glow: usize,
    pub brightness: f32,
}


/// A start lamp's glow (start-lamps.js): a soft round lens (truck-object.js `lensTexture`) at `centre` (scene feet),
/// `half` across each way from it, `glow` times white in `tone`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GantryGlow {
    pub centre: [f32; 3],
    pub half: f32,
    pub glow: f32,
    pub tone: [f32; 3],
}

/// What the sun's lens flare needs from the race (race.js): the ground its rays are marched over, and the Lens flare
/// option (`sunFlare`; off keeps the sun and moon discs).
#[derive(Debug, Clone, Copy)]
pub struct SunDraw<'a> {
    pub test: Option<crate::sun_flare::SunTest<'a>>,
    pub flare: bool,
}

/// A lamp of truck `truck` (its place in `FrameInput::trucks`), lamp `lamp` of its model's, as the base look draws it
/// this frame (render/truck-object.js `createLamps`), body feet in the game's axes: the lens's centre and opacity, the
/// beam's start, aim and intensity.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LampDraw {
    pub truck: usize,
    pub lamp: usize,
    pub lens: Option<([f32; 3], f32)>,
    pub beam: Option<([f32; 3], [f32; 3], f32)>,
    /// "Truck lamps" (truck-object.js `createRichLamps`): the lens glows in its colour (`lens.1` its glow against white,
    /// a soft round glow in `tone` where the lamp has no bitmap) and the beam is light in the air (light-beam.js
    /// `shaftMaterial`, `beam.2` its intensity) in `tone`.
    pub rich: bool,
    pub tone: [f32; 3],
}

/// Most lights on the ground at once (the headlights' four pools, the start gantry's light, Community Patch 3's eight
/// nearest track lights): view.wgsl `pool_*`.
pub const POOL_LIGHTS: usize = 16;

/// A spot light on what is lit (three.js `SpotLight`, render/weather-scene.js's pools, start-lamps.js's light): where it
/// is and what it aims at (scene feet), its half-angle (rad) and soft edge (`penumbra`, 0 to 1), how far it reaches
/// (`distance`, feet; 0 without end) and how it falls off with the distance (`decay`, 0 none), its strength and colour.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PoolLight {
    pub position: [f32; 3],
    pub target: [f32; 3],
    pub angle: f32,
    pub penumbra: f32,
    pub distance: f32,
    pub decay: f32,
    pub intensity: f32,
    pub colour: [f32; 3],
}

/// The 3D cockpit (render/cockpit3d.js), hung from truck `truck` of the frame: cockpit `cockpit` of the scene, each
/// moving part's turn (speedometer, tachometer, wheel, shifter: the axis in the scene and the angle, radians), the gear
/// lamp lit and the shift light.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CockpitDraw {
    pub cockpit: usize,
    pub truck: usize,
    pub turns: [([f32; 3], f32); 4],
    pub gear_lamp: Option<usize>,
    pub shift_light: bool,
}

/// The rear-view mirror's second view (race.js `renderMirror`, render/cockpit3d.js `drawMirror`): its camera, its
/// picture's size in pixels, whether it is drawn again this frame (else the last picture stands), and whether the 3D
/// cockpit is left out of it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MirrorView {
    pub camera: CameraInput,
    pub size: [u32; 2],
    pub redraw: bool,
    pub hide_cockpit: bool,
}

/// The lights' strengths (race.js: an ambient light of 0.9 and a sun of 2.2, scaled by the weather), the weather they
/// are for and lightning's extra light this frame (0 when there is none): with Natural light the renderer makes the
/// weather's rig from them (`light_rig`), and Glossy paint shines wet in Rain.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Light {
    pub ambient: f32,
    pub sun: f32,
    pub weather: i32,
    pub flash: f32,
}

impl Default for Light {
    fn default() -> Self {
        Light { ambient: 0.9, sun: 2.2, weather: 0, flash: 0.0 }
    }
}

/// What one frame cost.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FrameStats {
    pub draw_calls: u32,
    pub triangles: u64,
    /// CPU time recording and submitting the frame, ms.
    pub cpu_ms: f64,
    /// Of that, waiting for the swap chain's picture and for the frame `MAX_IN_FLIGHT` back to be done, ms.
    pub acquire_ms: f64,
    pub wait_ms: f64,
    /// The latest GPU times (`timing::PASSES`), a few frames old.
    pub gpu: Option<GpuTimes>,
    /// The frame was not drawn (the window hidden or its surface being remade).
    pub skipped: bool,
    /// Drawn but not shown: the window was hidden (`RenderOptions::draw_when_hidden`).
    pub offscreen: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct Vertex {
    pub pos: [f32; 3],
    pub uv: [f32; 2],
    pub color: [u8; 4],
    pub flags: u32,
    pub normal: [f32; 3],
    /// Community Patch 3's shading (`Material::cp3`, `cp3_words`), read by world.wgsl's `CP3` variant alone.
    pub ext: [u32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Instance {
    model: [f32; 16],
    info: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ViewUniform {
    view_proj: [f32; 16],
    eye: [f32; 4],
    forward: [f32; 4],
    fog_color: [f32; 4],
    fog: [f32; 4],
    lamp_red: [f32; 4],
    lamp_green: [f32; 4],
    sun: [f32; 4],
    light: [f32; 4],
    copies: [[f32; 4]; 9],
    shadow: ShadowUniform,
    // Natural light and Glossy paint (view.wgsl): Phase 5's parts add their fields after these.
    sun_light: [f32; 4],
    sky_light: [f32; 4],
    ground_light: [f32; 4],
    gloss_zenith: [f32; 4],
    gloss_horizon: [f32; 4],
    gloss_ground: [f32; 4],
    gloss_sun: [f32; 4],
    // The lights on the ground (view.wgsl `pool_*`, light.wgsl `pools_light`).
    pool_at: [[f32; 4]; POOL_LIGHTS],
    pool_way: [[f32; 4]; POOL_LIGHTS],
    pool_cone: [[f32; 4]; POOL_LIGHTS],
    pool_colour: [[f32; 4]; POOL_LIGHTS],
    pools: [f32; 4],
    // The start gantry with "Truck lamps" (start_lamps.rs, world.wgsl `START_LAMPS`): the red and the green bar's face
    // and lit colour.
    gantry_face: [[f32; 4]; 2],
    gantry_lit: [[f32; 4]; 2],
    // Each bar's own box (start_lamps.rs `GantryFrame::bars`) and how many.
    gantry_bars: [[f32; 4]; crate::start_lamps::GANTRY_BARS * 2],
    gantry_bar_count: [f32; 4],
    // Hardware ray tracing (view.wgsl `rt`): x 1 where the temporal anti-aliasing gathers the frames, y the frame for the
    // rays' noise, z and w the picture's size in pixels.
    rt: [f32; 4],
    // The truck each light on the ground belongs to: centre (scene) and reach (`pool_owners`).
    pool_owner: [[f32; 4]; POOL_LIGHTS],
    // The lamps as lights (view.wgsl `lamps_air`): the race camera's view, the projection's depth terms, the air.
    lamps_air: [f32; 4],
    // PBR material layers (view.wgsl `pbr`, docs/PBR_MATERIALS.md): wetness, night factor, env strength, relief scale.
    pbr: [f32; 4],
}

/// GPU layout of one PBR material in `pbr_materials` storage buffer (`world.wgsl` `PbrMatGpu`).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, PartialEq)]
struct PbrMatGpu {
    maps: [u32; 4],
    params0: [f32; 4],
    params1: [f32; 4],
    params2: [f32; 4],
    params3: [f32; 4],
}

fn pbr_mat_gpu(p: &crate::scene::PbrMaterial) -> PbrMatGpu {
    let flags = (p.emissive_night_only as u32)
        | ((p.cp3_shine_mask as u32) << 1)
        | ((p.fresnel_alpha.is_some() as u32) << 2);
    let (fb, fs) = p.fresnel_alpha.unwrap_or((0.0, 0.0));
    PbrMatGpu {
        maps: [
            p.normal_layer.map_or(0xffff, |l| l & 0xff),
            p.orm_layer.map_or(0xffff, |l| l & 0xff),
            p.emissive_layer.map_or(0xffff, |l| l & 0xff),
            flags,
        ],
        params0: [p.roughness, p.metallic, p.clearcoat, p.clearcoat_roughness],
        params1: [p.normal_scale, p.ao_strength, p.f0_dielectric, p.emissive_strength],
        params2: [p.emissive_color[0], p.emissive_color[1], p.emissive_color[2], p.wet_roughness],
        params3: [p.wet_darken, fb, fs, p.env_boost],
    }
}

/// The lights on the ground as view.wgsl reads them: each one's place and strength, its aim and reach, the cosines of
/// its edge (three.js `coneCos`, `penumbraCos`) and its decay, its colour; how many are summed, and the classic
/// ground lit.
#[allow(clippy::type_complexity)]
fn pool_uniform(pools: &[PoolLight], ground_lit: bool) -> ([[f32; 4]; POOL_LIGHTS], [[f32; 4]; POOL_LIGHTS], [[f32; 4]; POOL_LIGHTS], [[f32; 4]; POOL_LIGHTS], [f32; 4]) {
    let (mut at, mut way, mut cone, mut colour) = ([[0.0; 4]; POOL_LIGHTS], [[0.0; 4]; POOL_LIGHTS], [[0.0; 4]; POOL_LIGHTS], [[0.0; 4]; POOL_LIGHTS]);
    for (i, p) in pools.iter().take(POOL_LIGHTS).enumerate() {
        let d = (Vec3::from(p.target) - Vec3::from(p.position)).normalize_or(Vec3::NEG_Y);
        at[i] = [p.position[0], p.position[1], p.position[2], p.intensity];
        way[i] = [d.x, d.y, d.z, p.distance];
        cone[i] = [p.angle.cos(), (p.angle * (1.0 - p.penumbra)).cos(), p.decay, 0.0];
        colour[i] = [p.colour[0], p.colour[1], p.colour[2], 0.0];
    }
    (at, way, cone, colour, [pools.len().min(POOL_LIGHTS) as f32, ground_lit as u32 as f32, 0.0, 0.0])
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SkyUniform {
    radius: [f32; 4],
    cap: [f32; 4],
    /// A flat sky (track-scene.js `createFlatSky`): x 1 for one, y its ceiling, feet (`FLAT_SKY_FREE` over the camera),
    /// z the feet a tile of its art spans. Its horizon colour is `cap`.
    flat: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct LineVertex {
    pos: [f32; 3],
    color: [u8; 4],
}

/// Which world pipeline draws a part.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
struct PipeKey {
    blended: bool,
    double_sided: bool,
    bias: bool,
    /// Added to what is behind (track-scene.js `modelMaterial`: ADDITIVE, three.js `AdditiveBlending`).
    additive: bool,
    /// Writes depth where `blended` says it would not, or not where it would (MRGL_MATERIAL's NOZWRITE: `depthWrite`).
    zflip: bool,
    /// Community Patch 3's shading (`Material::cp3`): world.wgsl's `CP3` variant, with the sky it mirrors in group 2.
    cp3: bool,
    /// Physically based material layers (`Material::pbr`): world.wgsl's `PBR` variant, with sky and material table in group 2.
    pbr: bool,
    /// A world model's cut-out with Natural light (track-scene.js `createModelLibrary` `cleanEdges`: `alphaToCoverage`):
    /// drawn by world.wgsl's CLEAN_EDGES variant, its edge ramped and, under MSAA, spread over the samples. Built only in
    /// a set with Natural light; elsewhere the key without it.
    coverage: bool,
}

impl PipeKey {
    /// A key only some Community Patch 3 or PBR materials take: its pipelines are built for the track that has them
    /// (`Pipelines::need`), not with every set.
    fn rare(&self) -> bool {
        self.additive || self.zflip || self.cp3 || self.pbr
    }
}

/// A run of indices drawn with one texture array and one pipeline.
#[derive(Debug, Clone, Copy)]
struct Draw {
    array: usize,
    key: PipeKey,
    first_index: u32,
    index_count: u32,
    base_vertex: i32,
}

/// Instances a truck takes: the body, four wheels, two axles, two driveshafts.
const TRUCK_SLOTS: usize = 9;

/// The least air the ray-traced lamps' beams are seen in on the darkest night (truck_lights.rs `BEAM_AIR`, a clear
/// night's 0.04): a slight haze, less as the weather's light grows, none in full daylight.
const RT_AIR_FLOOR: f64 = 0.25;

/// How much of the ray-traced lamps' light the air scatters (and so takes out of their way) a foot, for each unit of the
/// air that shows a beam (`rt_air`): a clear night's haze 0.003 a foot, a night's 0.006 (seen for some 500 ft), dense
/// fog's 0.02 (seen for some 150 ft) (view.wgsl `lamps_air`, lamps.wgsl; what the air shows of it, lamps.wgsl
/// `AIR_GLOW`).
const LAMP_AIR: f64 = 0.012;

/// The frames the rays' noise steps through before it starts again (rt.wgsl `rt_noise`), as the temporal anti-aliasing
/// gathers some 16 and a float keeps the steps exact.
const RT_NOISE_FRAMES: u32 = 64;

/// An instance's flag (`Instance::info.x`, world.wgsl `inst_flags`): its colour times `info.w`'s float (a 4x4 Evolution
/// lens group's glow, `LampGlow::brightness`).
const GLOW_INSTANCE: u32 = 4;

/// A loaded truck model: its parts' draws, its hubs, and how far it reaches from its origin (feet, for its shadow).
struct LoadedTruck {
    body: Vec<Draw>,
    wheels: [Vec<Draw>; 4],
    axles: [Vec<Draw>; 2],
    hubs: [[f64; 3]; 4],
    tire_lift: [f64; 4],
    radius: f32,
    /// The driveshaft model's draws (drawn twice, one an axle) and the bars and shocks (`truck_parts`).
    shaft: Vec<Draw>,
    ribbons: Option<crate::scene::TruckRibbons>,
    ribbon_pbr: [Option<u32>; 2],
    /// The body's vertices as loaded, which a dented body's own copy starts from.
    body_template: Vec<Vertex>,
    /// The lamps (`glow`).
    lamps: Vec<crate::scene::TruckLamp>,
    /// A 4x4 Evolution truck's lens groups' glow draws (`TruckModel::glows`).
    glows: Vec<Vec<Draw>>,
}

/// The recovery helicopters (heli.rs, heli-object.js): the airframe's, the rotors' blades' and discs' draws (drawn with
/// the trucks), the pterodactyl's morph drawer and frame time, the rotors' clock and each truck's flight this frame.
struct LoadedHeli {
    airframe: Vec<Draw>,
    blades: Vec<Draw>,
    disc: Vec<Draw>,
    teryl: Option<(crate::evo_life::EvoLife, usize, f64)>,
    clock: f64,
    flights: Vec<Option<crate::heli::HeliDraw>>,
}

/// A loaded 3D cockpit: its cab's, moving parts' (with each pivot in the body's scene frame) and lamps' draws.
struct LoadedCockpit {
    cab: Vec<Draw>,
    parts: [Option<(Vec<Draw>, Vec3)>; 4],
    gear_lamps: [Vec<Draw>; 6],
    shift_light: Vec<Draw>,
}

/// A placement the simulation may move: its instance, model-frame scale, whether it faces the camera, its placed
/// model (`Track::object_draws`) and its matrix as placed.
struct MovingSlot {
    slot: u32,
    scale: [f32; 3],
    facing: bool,
    object: usize,
    placed: Mat4,
}

/// Where the moved objects' instances are, by SIT index.
struct Moving {
    slots: HashMap<i64, Vec<MovingSlot>>,
}

/// The sun's shadows of a loaded track on the GPU (`shadows`): the cascades' maps and their kept copies (one layer a
/// cascade; 1 texel when the look has no sun shadows), the casters' uniforms and the kept copies' draws.
struct TrackShadows {
    enabled: bool,
    map: wgpu::Texture,
    map_layers: Vec<wgpu::TextureView>,
    kept: wgpu::Texture,
    caster_buf: wgpu::Buffer,
    static_group: wgpu::BindGroup,
    truck_group: wgpu::BindGroup,
    restore_group: wgpu::BindGroup,
    /// A cascade's kept copy: the placed objects and the ground boxes, as a render bundle, with its draws.
    bundles: Vec<(wgpu::RenderBundle, u32)>,
}

/// The shadows' bookkeeping from frame to frame.
#[derive(Default)]
struct ShadowFrames {
    cascades: Cascades,
    /// The trucks' poses last frame, to tell whether they moved.
    trucks: Vec<TruckPose>,
    /// The objects the simulation has moved, by instance: as last drawn. They cast with what moves from then on.
    loose: HashMap<u32, (Mat4, usize, f32)>,
    /// The world copy whose objects cast (the one the camera is over), scene x and z.
    offset: [f32; 2],
}

/// An instance's matrix from its placement (track-scene.js `placement`): a camera-facing model keeps only its place,
/// its turn coming from the camera alone (the shader's `face`), so the SIT's own angles do not turn it again.
fn instance_matrix(at: Mat4, scale: [f32; 3], facing: bool) -> Mat4 {
    let at = if facing { Mat4::from_translation(at.w_axis.truncate()) } else { at };
    at * Mat4::from_scale(Vec3::from(scale))
}

/// What a loaded track holds on the GPU.
struct Track {
    /// The start gantry's lamp bars with "Truck lamps" (start_lamps.rs); none without.
    gantry: Vec<crate::start_lamps::GantryBar>,
    /// Community Patch 3's track lights (track_lights.rs), game feet; none on most tracks.
    track_lights: Vec<omc_rules::track_lights::TrackLight>,
    world_ft: f64,
    copies: bool,
    /// The level's sky and ground tones for Natural light and Glossy paint (`light_rig`), read when it loads.
    light_scene: Option<crate::light_rig::LightScene>,
    /// The ground casts into the kept copies (Natural light).
    ground_casts: bool,
    /// The level's own colour (`meanTone`, scene.rs `GroundWeather::ground_tone`), where a hollow in the snow goes down
    /// to the ground (tire_tracks.rs).
    ground_tone: [f32; 3],
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    instances: wgpu::Buffer,
    static_group: wgpu::BindGroup,
    identity_slot: u32,
    arrays: Vec<wgpu::BindGroup>,
    /// The solid world's bundles and the blended ones, one a world copy (only those in reach are drawn), each with
    /// its draws and its triangles.
    solid: Vec<(wgpu::RenderBundle, u32, u64)>,
    /// The solid copies again, drawn blended to dissolve into the backdrop (empty without the dissolve).
    fading: Vec<(wgpu::RenderBundle, u32, u64)>,
    blend: Vec<(wgpu::RenderBundle, u32, u64)>,
    /// Instances in the static buffer: copy k's of slot s is instance `k * instance_count + s`.
    instance_count: u32,
    /// What the bundles hold, kept to record them again with other pipelines (a weather change: `light_weather`).
    scenery: Scenery,
    backdrops: Vec<Draw>,
    moving: Moving,
    trucks: Vec<LoadedTruck>,
    truck_instances: wgpu::Buffer,
    truck_group: wgpu::BindGroup,
    truck_capacity: usize,
    sky: Option<(wgpu::BindGroup, wgpu::Buffer)>,
    /// A flat sky's plane (sky.rs `flat_plane`), drawn in the dome's place; `None` for the dome.
    sky_plane: Option<(wgpu::Buffer, wgpu::Buffer, u32)>,
    lamp_colours: Option<[[u8; 3]; 3]>,
    sun: [f32; 3],
    /// Each placed model's draws and its reach from its origin (feet), by `MovingSlot::object`.
    object_draws: Vec<(Vec<Draw>, f32)>,
    shadows: TrackShadows,
    bytes: u64,
    /// Each texture array (by draw array: the white one first) with its size and mips, for a layer repainted as the
    /// race runs (`paint_layer`).
    array_textures: Vec<(wgpu::Texture, u32, u32, u32)>,
    cockpits: Vec<LoadedCockpit>,
    drag_beams: Vec<Draw>,
    /// The track's water and lakes (water.rs), drawn with the world, and with "Reflective water" the ground's bed.
    water: Option<crate::water::Water>,
    water_bed: Option<crate::water::Bed>,
    /// Community Patch 4's fog volumes and the falls' mist (fog_volumes.rs), drawn with the world.
    fog_volumes: Option<crate::fog_volumes::FogVolumes>,
    /// Community Patch 4's trees and grass (vegetation.rs).
    vegetation: Option<crate::vegetation::Vegetation>,
    /// 4x4 Evolution's trees (forest.rs), its grass (evo_grass.rs) and AI life's birds (evo_life.rs).
    forest: Option<crate::forest::Forest>,
    evo_grass: Option<crate::evo_grass::EvoGrass>,
    evo_life: Option<crate::evo_life::EvoLife>,
    /// The recovery helicopters (heli.rs).
    heli: Option<LoadedHeli>,
    /// MTM2's blimp: its draws (with the trucks) and where it is drawn this frame (`update_blimp`).
    blimp: Vec<Draw>,
    blimp_at: Option<Mat4>,
    /// The keyframed placed models' poses (keyframed.rs).
    keyframed: Option<crate::keyframed::Keyframed>,
    /// GOLD's collision boxes (collision_overlay.rs), made when first asked for.
    collision: Option<crate::collision_overlay::CollisionOverlay>,
    /// The box round each placed model's placements, by its first instance (Skip hidden scenery, occlusion.rs).
    object_boxes: HashMap<u32, crate::occlusion::Bounds>,
    /// Skip hidden scenery (occlusion.rs) and the race camera's bundles it culls (solid, blended), with the setting.
    occlusion: Option<(crate::occlusion::Occlusion, Bundles, Bundles)>,
    /// Community Patch 4 beta 0.53's shadow shells (shells.rs), where the sun casts shadows.
    shells: Option<crate::shells::Shells>,
    /// MTM2's truck reflections (truck_reflection.rs), where Options asks for them.
    truck_reflection: Option<crate::truck_reflection::TruckReflection>,
    /// The scene the rays see (rt.rs), where the race traces any; the ray-traced ambient occlusion's group (post.rs);
    /// whether the sun's shadows are traced (no cascades are drawn then). The scene is made again each frame while the
    /// frame's draws hold the track (`render`).
    rt: Option<std::cell::RefCell<crate::rt::RtScene>>,
    rt_post: Option<wgpu::BindGroup>,
    rt_shadows: bool,
    /// The weather (Volumetric weather): the fog's state, the rain and snow, the sun's disc and flare.
    weather: TrackWeather,
    /// The ground and its boxes (ground.rs); None where the world's pipelines draw them.
    ground: Option<crate::ground::Ground>,
}

/// A loaded track's weather (atmosphere.rs, precipitation.rs, sun_flare.rs).
struct TrackWeather {
    atmosphere: crate::atmosphere::Atmosphere,
    precipitation: Option<crate::precipitation::Precipitation>,
    flare: Option<crate::sun_flare::SunFlare>,
    /// The race's clock last frame, for the frame's step.
    last_time: Option<f64>,
    /// Each 3D cockpit's cab, which hides the sun from the eye inside it.
    cab_covers: Vec<crate::sun_flare::CabCover>,
}

/// Which world pipelines a picture draws with: its colour format and samples, and the switches compiled in
/// (`RenderVisuals::defines`). The menus' and the Off preset's is the window's format, one sample, no defines.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct SetKey {
    format: wgpu::TextureFormat,
    samples: u32,
    defines: Vec<&'static str>,
}

/// The world's pipelines for one `SetKey`: built in `Renderer::new` for the base look, and in `load_track` for a race's
/// switches (kept for the next race that asks for the same).
struct WorldSet {
    key: SetKey,
    /// By (drawn in the world's nine copies, key).
    world: HashMap<(bool, PipeKey), wgpu::RenderPipeline>,
    backdrop: wgpu::RenderPipeline,
    backdrop_blend: wgpu::RenderPipeline,
    sky: wgpu::RenderPipeline,
    line: wgpu::RenderPipeline,
    /// The lamps' light added to the picture (glow.wgsl): in gamma space on an encoded picture, as light on a half
    /// float one.
    glow: wgpu::RenderPipeline,
    /// "Truck lamps"' beams as light in the air (glow.wgsl `vs_shaft`, `fs_shaft`), added the same way.
    shaft: wgpu::RenderPipeline,
    /// With ray-traced lamp shadows, the beams with a map this frame (glow.wgsl `RT_BEAM_MAPPED`, rt.rs `trace_beams`):
    /// no ray traced from their steps, which keeps the pass light (`shaft` draws the beams past them).
    shaft_mapped: Option<wgpu::RenderPipeline>,
    /// With ray-traced lamp shadows the beams read the scene's depth (glow.wgsl `shaft_depth`, group 2: `draw_glow`).
    shaft_depth: bool,
}

impl WorldSet {
    /// The pipeline for `key`, or for it without alpha to coverage where this set has none (no MSAA, or no Natural light),
    /// or the common key's where a rare key's was not built (`PipeKey::rare`).
    fn world(&self, copies: bool, key: PipeKey) -> &wgpu::RenderPipeline {
        let plain = PipeKey { additive: false, zflip: false, ..key };
        self.world
            .get(&(copies, key))
            .or_else(|| self.world.get(&(copies, PipeKey { coverage: false, ..key })))
            .or_else(|| self.world.get(&(copies, plain)))
            .unwrap_or_else(|| &self.world[&(copies, PipeKey { coverage: false, ..plain })])
    }

    /// Builds the rare keys' pipelines this set lacks (`PipeKey::rare`), their modules compiled for them.
    fn ensure(&mut self, d: &wgpu::Device, shaders: &mut Shaders, layouts: &WorldLayouts, needed: &std::collections::BTreeSet<(bool, PipeKey)>) {
        let mut modules: HashMap<(bool, bool, bool, bool), wgpu::ShaderModule> = HashMap::new();
        for &(copies, pk) in needed {
            if self.world.contains_key(&(copies, pk)) {
                continue;
            }
            let m = (copies, pk.coverage, pk.cp3, pk.pbr);
            if let std::collections::hash_map::Entry::Vacant(e) = modules.entry(m) {
                match shaders.module(d, WORLD, &world_defines(&self.key, copies, pk.coverage, pk.cp3, pk.pbr, false)) {
                    Ok(module) => {
                        e.insert(module);
                    }
                    Err(e) => {
                        eprintln!("shader: {e}");
                        continue;
                    }
                }
            }
            let p = world_pipeline(d, layouts, &modules[&m], &self.key, pk, false);
            self.world.insert((copies, pk), p);
        }
    }
}

struct Pipelines {
    set: WorldSet,
    /// The rare keys the loaded track draws with (`need`), built into each set it uses.
    needed: std::collections::BTreeSet<(bool, PipeKey)>,
    /// The sets built before and not in use.
    spare: Vec<WorldSet>,
    view_layout: wgpu::BindGroupLayout,
    art_layout: wgpu::BindGroupLayout,
    sky_layout: wgpu::BindGroupLayout,
    /// The sun's shadow casters, one-sided and double-sided (shadow.wgsl), the ground drawn from behind (front faces
    /// culled: Natural light), and the kept copies' restore.
    shadow_casters: [wgpu::RenderPipeline; 2],
    ground_caster: wgpu::RenderPipeline,
    shadow_restore: wgpu::RenderPipeline,
    caster_layout: wgpu::BindGroupLayout,
    restore_layout: wgpu::BindGroupLayout,
    world_layout: wgpu::PipelineLayout,
    /// The world's pipeline layout with Community Patch 3's group (`cp3_layout`: the sky it mirrors) third.
    cp3_pl: wgpu::PipelineLayout,
    cp3_layout: wgpu::BindGroupLayout,
    /// With ray-traced lamp shadows the beams' pipeline layout, the scene's depth third (`shaft_depth_layout`): for a
    /// single sampled scene and a multisampled one.
    shaft_pl: [wgpu::PipelineLayout; 2],
    shaft_depth_layout: [wgpu::BindGroupLayout; 2],
    /// The world's pipeline layout with PBR material layers (`pbr_layout`: sky + material table) third.
    pbr_pl: wgpu::PipelineLayout,
    pbr_layout: wgpu::BindGroupLayout,
    sky_pl: wgpu::PipelineLayout,
    line_pl: wgpu::PipelineLayout,
}

impl Pipelines {
    fn world(&self, copies: bool, key: PipeKey) -> &wgpu::RenderPipeline {
        self.set.world(copies, key)
    }

    fn world_layouts(&self) -> WorldLayouts<'_> {
        WorldLayouts { plain: &self.world_layout, cp3: &self.cp3_pl, pbr: &self.pbr_pl }
    }

    /// Makes `key`'s set the one in use, building it if no set was built for it before.
    fn activate(&mut self, d: &wgpu::Device, shaders: &mut Shaders, key: SetKey) -> Result<(), RenderError> {
        if self.set.key != key {
            let next = match self.spare.iter().position(|s| s.key == key) {
                Some(i) => self.spare.swap_remove(i),
                None => build_world_set(d, shaders, self, key)?,
            };
            self.adopt(next);
        }
        let layouts = WorldLayouts { plain: &self.world_layout, cp3: &self.cp3_pl, pbr: &self.pbr_pl };
        self.set.ensure(d, shaders, &layouts, &self.needed);
        Ok(())
    }

    /// The rare keys (`PipeKey::rare`) the track being loaded draws with: built into each set it uses.
    fn need(&mut self, d: &wgpu::Device, shaders: &mut Shaders, keys: std::collections::BTreeSet<PipeKey>) {
        self.needed = keys.into_iter().flat_map(|k| [(false, k), (true, k)]).collect();
        let layouts = WorldLayouts { plain: &self.world_layout, cp3: &self.cp3_pl, pbr: &self.pbr_pl };
        self.set.ensure(d, shaders, &layouts, &self.needed);
    }

    /// Makes `set` the one in use (built ahead by `Renderer::prepare_visuals`).
    fn adopt(&mut self, set: WorldSet) {
        if let Some(i) = self.spare.iter().position(|s| s.key == set.key) {
            self.spare.swap_remove(i);
        }
        let last = std::mem::replace(&mut self.set, set);
        self.spare.push(last);
    }
}

/// The pipelines a race's switches ask for, being built on a thread of their own while the track is built
/// (`Renderer::prepare_visuals`): the world's set (None where it is built already) and the passes over the picture.
struct Pending {
    visuals: RenderVisuals,
    size: [u32; 2],
    handle: std::thread::JoinHandle<Result<Prepared, String>>,
}

/// What `prepare_visuals`'s thread builds: the world's set (None where it is built already) and the race's passes.
type Prepared = (Option<WorldSet>, Option<crate::post::Post>);

pub struct Renderer {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    adapter_info: wgpu::AdapterInfo,
    present_modes: Vec<wgpu::PresentMode>,
    /// V-sync as asked for (`set_vsync`); the present mode is what the surface could give for it.
    vsync: bool,
    scale: f32,
    depth: wgpu::TextureView,
    pipelines: Pipelines,
    view_buffer: wgpu::Buffer,
    art_sampler: wgpu::Sampler,
    sky_sampler: wgpu::Sampler,
    shadow_sampler: wgpu::Sampler,
    shadow_frames: ShadowFrames,
    /// The placements that came loose last frame, for the race camera's culling (occlusion.rs `pin_slot`).
    came_loose: Vec<u32>,
    /// The trucks' ribbons this frame and their dented bodies (`truck_parts`).
    truck_parts: crate::truck_parts::TruckParts,
    sky_mesh: (wgpu::Buffer, wgpu::Buffer, u32),
    track: Option<Track>,
    hud: HudPass,
    sprites: crate::sprites::SpritePass,
    /// The video quad (`video`), made the first time a video plays.
    video: Option<crate::video::VideoPass>,
    timer: Option<GpuTimer>,
    draw_when_hidden: bool,
    /// The next frames are drawn into the hidden window's picture, not shown (the harness's picture check).
    pub draw_offscreen: bool,
    /// The window gave no picture to draw on at the last frame (hidden behind others, minimised): the loop should
    /// try again later rather than spin (`surface_hidden`).
    surface_hidden: bool,
    offscreen: Option<(u32, u32, wgpu::TextureView, wgpu::Texture)>,
    /// The frames sent and not known to be done: at most `MAX_IN_FLIGHT` (the swapchain's frame latency of 2 holds
    /// a presented frame back the same way; a hidden window's frames need it said).
    in_flight: std::collections::VecDeque<wgpu::SubmissionIndex>,
    /// The frame's view uniform while the mirror's pass has the view buffer (copied back after it).
    view_staging: wgpu::Buffer,
    /// The rear-view mirror's picture and depth, made the first time it is drawn.
    mirror: Option<MirrorTarget>,
    /// MTM2's water reflections (water-mirror.js): the mirrored world's picture, half the screen's size, and the view
    /// uniform its pass is drawn with.
    water_mirror: Option<(MirrorTarget, wgpu::Buffer)>,
    /// The frame's lamps (`glow`) and the buffer's size.
    glow: Option<(wgpu::Buffer, u64)>,
    /// The frame's beams as light in the air ("Truck lamps", glow.wgsl `vs_shaft`) and the buffer's size.
    shafts: Option<(wgpu::Buffer, u64)>,
    /// The shader modules' composer, kept for the pipelines a race's switches ask for (`load_track`).
    shaders: Shaders,
    /// The switches the loaded track is drawn with (`load_track`).
    visuals: RenderVisuals,
    /// The race's passes over the picture (`post`); None where the world is drawn straight onto the window.
    post: Option<crate::post::Post>,
    /// Per-object motion vector pass for TAAU (dynamic trucks, wheels, axles, moved props, cockpit, helis).
    motion: Option<crate::motion::MotionPass>,
    /// Screen-Space Reflections state (double-buffered linear color/depth snapshots for water and puddles).
    ssr: Option<crate::ssr::SsrState>,
    /// The sample counts the window's format and the half float picture take (wgpu `TextureFormatFeatureFlags`).
    sample_counts: [(wgpu::TextureFormat, wgpu::TextureFormatFeatureFlags); 2],
    /// The next race's pipelines, being built (`prepare_visuals`).
    pending: Option<Pending>,
    /// The ground's pipelines (ground.rs), built with them, and the last built.
    ground_pending: Option<crate::ground::PendingGround>,
    /// The race's world and ground pipelines with the pools, built on a thread once its weather may change to one that
    /// lights the lamps (`prepare_weather_change`), adopted when it does (`light_weather`).
    lit_pending: Option<LitPending>,
    ground_spare: Option<crate::ground::GroundPipelines>,
    /// The enhanced look's filtering (`RenderOptions::filtered`); off, the classic look's.
    filtered: bool,
    /// The noises the scenery shares (ground.rs `SharedNoise`), made the first time a part asks.
    shared_noise: Option<crate::ground::SharedNoise>,
    /// The realistic sky (real_sky.rs, docs/SKY.md): the clouds' noises, made the first time a race asks and kept, and
    /// the loaded track's sky in the painted one's place.
    cloud_noise: Option<crate::real_sky::CloudNoise>,
    real_sky: Option<crate::real_sky::RealSky>,
    /// "Rich particles" (`renderer_particles`): the particles' and the ruts' pipelines, whether the depth is made
    /// readable for them, and whether a replay holds the sun's shadows back.
    particles: Option<crate::particles::Particles>,
    ruts: Option<crate::tire_tracks::Ruts>,
    /// The game's own dust, tracks, sparks and drops, with "Rich particles" off (`classic_effects`).
    classic: Option<crate::classic_effects::ClassicEffects>,
    /// 4x4 Evolution's and MTM1's tire debris, where the race throws them (`tire_debris`).
    debris: Option<crate::tire_debris::TireDebris>,
    /// What the race's extension mode draws (`extensions`), built only for a mode that draws.
    extension: Option<crate::extensions::gpu::ExtensionGpu>,
    depth_read: bool,
    sun_shadows_held: bool,
    /// Hardware ray tracing (rt.rs), where the device has it: the empty scene the view group binds where a race traces
    /// none, and the ray-traced ambient occlusion's group 1's layout. None on a card without it (and in the headset).
    rt_empty: Option<crate::rt::RtEmpty>,
    /// The rays' noise's frame (view.wgsl `rt.y`), counted to `RT_NOISE_FRAMES`.
    rt_frame: u32,
    rt_post_layout: Option<wgpu::BindGroupLayout>,
    /// OpenXR Vulkan handles when opened with `XrMode::OpenXr` (Windows, Linux, Android).
    #[cfg(any(target_os = "windows", target_os = "linux", target_os = "android"))]
    xr_bridge: Option<crate::xr::openxr_backend::OpenXrVulkanBridge>,
    /// Active stereo headset session (OpenXR or cross-platform Mock).
    xr: Option<crate::xr::XrSession>,
    /// 3D VR overlays (HUD boards, menus, beams, idle grid, modelled cab, desktop mirror).
    xr_overlay: Option<crate::xr::overlay::VrOverlayPass>,
}

/// The rear-view mirror's picture (race.js `mirrorTarget`) and its depth, in the world's format and samples (the
/// world's bundles draw into it): with samples, resolved into the picture the HUD shows.
struct MirrorTarget {
    size: [u32; 2],
    format: wgpu::TextureFormat,
    samples: u32,
    /// What the world draws into (with the samples).
    view: wgpu::TextureView,
    /// What the HUD shows: `view` itself without samples, else what they resolve into.
    shown: wgpu::TextureView,
    /// The same pictures without the sRGB encoding, for the lamps (`draw_glow`); the half float picture's own.
    gamma: wgpu::TextureView,
    shown_gamma: wgpu::TextureView,
    depth: wgpu::TextureView,
    /// The depth readable as a texture (for the rich particles in the mirror).
    readable: bool,
}

impl MirrorTarget {
    fn new(d: &wgpu::Device, format: wgpu::TextureFormat, samples: u32, size: [u32; 2]) -> MirrorTarget {
        Self::with_depth(d, format, samples, size, false)
    }

    fn with_depth(d: &wgpu::Device, format: wgpu::TextureFormat, samples: u32, size: [u32; 2], readable: bool) -> MirrorTarget {
        let extent = wgpu::Extent3d { width: size[0].max(1), height: size[1].max(1), depth_or_array_layers: 1 };
        let gamma_f = if format.is_srgb() { gamma_format(format) } else { format };
        let extra = [gamma_f];
        let views: &[wgpu::TextureFormat] = if gamma_f != format { &extra } else { &[] };
        let make = |samples: u32| {
            let tex = d.create_texture(&wgpu::TextureDescriptor {
                label: Some("mirror"),
                size: extent,
                mip_level_count: 1,
                sample_count: samples,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | if samples == 1 { wgpu::TextureUsages::TEXTURE_BINDING } else { wgpu::TextureUsages::empty() },
                view_formats: views,
            });
            (tex.create_view(&wgpu::TextureViewDescriptor::default()), tex.create_view(&wgpu::TextureViewDescriptor { format: Some(gamma_f), ..Default::default() }))
        };
        let (view, gamma) = make(samples);
        let (shown, shown_gamma) = if samples > 1 { make(1) } else { (view.clone(), gamma.clone()) };
        let depth = d
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("mirror depth"),
                size: extent,
                mip_level_count: 1,
                sample_count: samples,
                dimension: wgpu::TextureDimension::D2,
                format: DEPTH,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | if readable { wgpu::TextureUsages::TEXTURE_BINDING } else { wgpu::TextureUsages::empty() },
                view_formats: &[],
            })
            .create_view(&wgpu::TextureViewDescriptor::default());
        MirrorTarget { size, format, samples, view, shown, gamma, shown_gamma, depth, readable }
    }
}

const MAX_IN_FLIGHT: usize = 2;

/// The graphics API asked for on Windows (Options' Graphics API, `--graphics-api`), set once before the first window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BackendChoice {
    #[default]
    Auto,
    Dx12,
    Vulkan,
}

static BACKEND_CHOICE: std::sync::OnceLock<BackendChoice> = std::sync::OnceLock::new();

/// Sets the graphics API for this run; only the first call counts, and it must come before `gpu_name` or a renderer.
pub fn choose_backend(choice: BackendChoice) {
    let _ = BACKEND_CHOICE.set(choice);
}

/// Whether this Windows build runs under Wine (Proton on Linux and the Steam Deck, CrossOver): its ntdll exports
/// `wine_get_version`, Windows' does not.
pub fn under_wine() -> bool {
    #[cfg(windows)]
    {
        use std::ffi::c_void;
        #[link(name = "kernel32")]
        extern "system" {
            fn GetModuleHandleA(name: *const std::ffi::c_char) -> *mut c_void;
            fn GetProcAddress(module: *mut c_void, name: *const std::ffi::c_char) -> *mut c_void;
        }
        static WINE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *WINE.get_or_init(|| {
            // SAFETY: both names are C strings; a null module is checked before it is used.
            unsafe {
                let ntdll = GetModuleHandleA(c"ntdll.dll".as_ptr());
                !ntdll.is_null() && !GetProcAddress(ntdll, c"wine_get_version".as_ptr()).is_null()
            }
        })
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// The backends tried in order: the chosen one first, the other as the fallback.
fn backends() -> [wgpu::Backends; 2] {
    if cfg!(target_os = "macos") || cfg!(target_os = "ios") {
        [wgpu::Backends::METAL, wgpu::Backends::empty()]
    } else if cfg!(windows) {
        match BACKEND_CHOICE.get().copied().unwrap_or_default() {
            BackendChoice::Vulkan => [wgpu::Backends::VULKAN, wgpu::Backends::DX12],
            // Under Wine or Proton (a Steam Deck) Direct3D 12 compiles its shaders with Wine's own d3dcompiler, which
            // cannot build ours (no shader model 5.1 resource arrays: "shadow casters" fails); Vulkan is the system's
            // own there, so Auto takes it first.
            BackendChoice::Auto if under_wine() => [wgpu::Backends::VULKAN, wgpu::Backends::DX12],
            BackendChoice::Auto | BackendChoice::Dx12 => [wgpu::Backends::DX12, wgpu::Backends::VULKAN],
        }
    } else {
        [wgpu::Backends::VULKAN, wgpu::Backends::empty()]
    }
}

/// The name of the graphics chip the renderer would take (`Renderer::new`'s backends, high performance), asked before
/// any window exists, for the graphics preset's Auto where the track is built first (the `--track` path).
/// Asked once a run: the `--track` path asks as the track is built and as the window opens.
pub fn gpu_name() -> Option<String> {
    static NAME: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    NAME.get_or_init(ask_gpu_name).clone()
}

fn ask_gpu_name() -> Option<String> {
    let mut software = None;
    for b in backends().into_iter().filter(|b| !b.is_empty()) {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = b;
        let instance = wgpu::Instance::new(desc);
        match pick_adapter(&instance, b, None) {
            Some(a) if is_software(&a.get_info()) => software = software.or(Some(a.get_info().name)),
            Some(a) => return Some(a.get_info().name),
            None => {}
        }
    }
    software
}

/// Whether an adapter draws on the processor: Windows's WARP ("Microsoft Basic Render Driver"), which Direct3D 12
/// offers where the graphics card has no Direct3D 12 driver (a virtual machine, an old or missing driver), or a
/// software Vulkan (llvmpipe, SwiftShader).
pub fn is_software(info: &wgpu::AdapterInfo) -> bool {
    info.device_type == wgpu::DeviceType::Cpu || info.name.contains("Basic Render Driver") || info.name.contains("llvmpipe") || info.name.contains("SwiftShader")
}

/// The backend's adapter for `surface` (any with None): wgpu's high performance pick, but a graphics card before a
/// software one when the backend has both.
fn pick_adapter(instance: &wgpu::Instance, backends: wgpu::Backends, surface: Option<&wgpu::Surface<'_>>) -> Option<wgpu::Adapter> {
    let first = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: surface,
        apply_limit_buckets: false,
    }))
    .ok();
    if first.as_ref().is_some_and(|a| !is_software(&a.get_info())) {
        return first;
    }
    let hardware = pollster::block_on(instance.enumerate_adapters(backends))
        .into_iter()
        .filter(|a| !is_software(&a.get_info()) && surface.is_none_or(|s| a.is_surface_supported(s)))
        .max_by_key(|a| match a.get_info().device_type {
            wgpu::DeviceType::DiscreteGpu => 3,
            wgpu::DeviceType::IntegratedGpu => 2,
            _ => 1,
        });
    hardware.or(first)
}

impl Renderer {
    /// The GPU for `window`, `size` its inner size in pixels and `scale` its points-to-pixels factor.
    pub fn new<W>(window: Arc<W>, size: (u32, u32), scale: f64, options: RenderOptions) -> Result<Renderer, RenderError>
    where
        W: wgpu::rwh::HasWindowHandle + wgpu::rwh::HasDisplayHandle + std::fmt::Debug + Send + Sync + 'static,
    {
        #[cfg(any(target_os = "windows", target_os = "linux", target_os = "android"))]
        let mut xr_bridge: Option<crate::xr::openxr_backend::OpenXrVulkanBridge> = None;

        #[cfg(any(target_os = "windows", target_os = "linux", target_os = "android"))]
        let (surface, adapter, device, queue) = if options.xr == crate::xr::XrMode::OpenXr {
            let (instance, adapter, device, queue, bridge) =
                crate::xr::openxr_backend::create_wgpu_with_openxr("OpenMetalCrush", options.pipeline_cache.is_some())
                    .map_err(RenderError::Device)?;
            if let Some(load) = options.pipeline_cache.filter(|_| device.features().contains(wgpu::Features::PIPELINE_CACHE)) {
                crate::pipeline_cache::open(&device, &adapter.get_info(), load);
            }
            let surface = instance.create_surface(window.clone()).map_err(|e| RenderError::Surface(e.to_string()))?;
            xr_bridge = Some(bridge);
            (surface, adapter, device, queue)
        } else {
            let mut found = None;
            // A software adapter is taken only when no backend has a graphics card (`pick_adapter`).
            let mut software = None;
            let mut why = String::new();
            for b in backends().into_iter().filter(|b| !b.is_empty()) {
                let mut desc = wgpu::InstanceDescriptor::new_with_display_handle(Box::new(window.clone()));
                desc.backends = b;
                let instance = wgpu::Instance::new(desc);
                let surface = match instance.create_surface(window.clone()) {
                    Ok(s) => s,
                    Err(e) => {
                        why = e.to_string();
                        continue;
                    }
                };
                match pick_adapter(&instance, b, Some(&surface)) {
                    Some(a) if is_software(&a.get_info()) => {
                        if software.is_none() {
                            software = Some((surface, a));
                        }
                    }
                    Some(a) => {
                        found = Some((surface, a));
                        break;
                    }
                    None => why = format!("no {b:?} adapter for the window"),
                }
            }
            let (surface, adapter) = found.or(software).ok_or(RenderError::NoAdapter(why))?;
            // The pass times, and the indirect draws' first instance that Skip hidden scenery's bundles take (occlusion.rs).
            let mut features = adapter.features() & (wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::INDIRECT_FIRST_INSTANCE);
            // The saved shader cache, where the backend has one (pipeline_cache.rs).
            let cached = options.pipeline_cache.filter(|_| crate::pipeline_cache::supported(&adapter));
            if cached.is_some() {
                features |= wgpu::Features::PIPELINE_CACHE;
            }
            // Hardware ray tracing, where the card has it (rt.rs): asked for always, used by a race that switches it on.
            if crate::rt::adapter_traces(&adapter) {
                features |= crate::rt::features();
            }
            let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                label: Some("omc"),
                required_features: features,
                required_limits: adapter.limits(),
                // SAFETY: the ray queries are wgpu's experimental feature; only a race that switches ray tracing on
                // uses them, through rt.rs.
                experimental_features: if features.contains(crate::rt::features()) { unsafe { wgpu::ExperimentalFeatures::enabled() } } else { Default::default() },
                memory_hints: wgpu::MemoryHints::Performance,
                ..Default::default()
            }))
            .map_err(|e| RenderError::Device(e.to_string()))?;
            if let Some(load) = cached {
                crate::pipeline_cache::open(&device, &adapter.get_info(), load);
            }
            (surface, adapter, device, queue)
        };

        #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "android")))]
        let (surface, adapter, device, queue) = {
            let mut found = None;
            let mut software = None;
            let mut why = String::new();
            for b in backends().into_iter().filter(|b| !b.is_empty()) {
                let mut desc = wgpu::InstanceDescriptor::new_with_display_handle(Box::new(window.clone()));
                desc.backends = b;
                let instance = wgpu::Instance::new(desc);
                let surface = match instance.create_surface(window.clone()) {
                    Ok(s) => s,
                    Err(e) => {
                        why = e.to_string();
                        continue;
                    }
                };
                match pick_adapter(&instance, b, Some(&surface)) {
                    Some(a) if is_software(&a.get_info()) => {
                        if software.is_none() {
                            software = Some((surface, a));
                        }
                    }
                    Some(a) => {
                        found = Some((surface, a));
                        break;
                    }
                    None => why = format!("no {b:?} adapter for the window"),
                }
            }
            let (surface, adapter) = found.or(software).ok_or(RenderError::NoAdapter(why))?;
            let mut features = adapter.features() & (wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::INDIRECT_FIRST_INSTANCE);
            let cached = options.pipeline_cache.filter(|_| crate::pipeline_cache::supported(&adapter));
            if cached.is_some() {
                features |= wgpu::Features::PIPELINE_CACHE;
            }
            if crate::rt::adapter_traces(&adapter) {
                features |= crate::rt::features();
            }
            let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                label: Some("omc"),
                required_features: features,
                required_limits: adapter.limits(),
                // SAFETY: as above.
                experimental_features: if features.contains(crate::rt::features()) { unsafe { wgpu::ExperimentalFeatures::enabled() } } else { Default::default() },
                memory_hints: wgpu::MemoryHints::Performance,
                ..Default::default()
            }))
            .map_err(|e| RenderError::Device(e.to_string()))?;
            if let Some(load) = cached {
                crate::pipeline_cache::open(&device, &adapter.get_info(), load);
            }
            (surface, adapter, device, queue)
        };
        let caps = surface.get_capabilities(&adapter);
        let format = caps.formats.iter().copied().find(|f| f.is_srgb()).or(caps.formats.first().copied()).ok_or(RenderError::Surface("no format".into()))?;
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            color_space: Default::default(),
            width: size.0.max(1),
            height: size.1.max(1),
            present_mode: present_mode(&caps.present_modes, options.vsync),
            desired_maximum_frame_latency: FRAME_LATENCY,
            alpha_mode: caps.alpha_modes.first().copied().unwrap_or(wgpu::CompositeAlphaMode::Auto),
            // The egui pass draws through a view without the sRGB encoding (`gamma_format`).
            view_formats: if gamma_format(format) != format { vec![gamma_format(format)] } else { vec![] },
        };
        surface.configure(&device, &config);
        let depth = depth_view(&device, config.width, config.height);
        let mut shaders = Shaders::new().map_err(RenderError::Shader)?;
        let sample_counts = [format, crate::post::HDR].map(|f| (f, adapter.get_texture_format_features(f).flags));
        // Whether the device traces rays (rt.rs): its view group then has the rays' bindings, empty where a race traces
        // none; the headset's never does.
        let traces = options.xr == crate::xr::XrMode::Off && crate::rt::can_trace(device.features(), &device.limits());
        let rt_empty = traces.then(|| crate::rt::RtEmpty::new(&device, &queue));
        let rt_post_layout = traces.then(|| crate::rt::post_layout(&device));
        let first = options.first.map(|v| set_key(&config, &sample_counts, &v.traced(traces)).1);
        let pipelines = build_pipelines(&device, &mut shaders, first.unwrap_or(SetKey { format, samples: 1, defines: Vec::new() }), traces)?;
        let view_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("view"),
            size: std::mem::size_of::<ViewUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let view_staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("view staging"),
            size: std::mem::size_of::<ViewUniform>() as u64,
            usage: wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        // The classic look samples point by point; the enhanced one filters, sharply at a slant (track-scene.js
        // `dataTexture`: `anisotropy = 8` when not nearest). Without it a face seen at a slant, or a picture stretched one
        // way across its face, reads a far smaller level, and a cut-out's smaller levels (Community Patch 4's, each
        // alpha the OR of four) are solid: its see-through texels filled with the colour of its lines (ZO0NKITC's wine
        // glasses, TRANTST1.RAW, drawn as whitish solids from a few car lengths away).
        let (filter, mip, anisotropy) = if options.filtered {
            (wgpu::FilterMode::Linear, wgpu::MipmapFilterMode::Linear, ART_ANISOTROPY)
        } else {
            (wgpu::FilterMode::Nearest, wgpu::MipmapFilterMode::Nearest, 1)
        };
        let art_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("art"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: filter,
            min_filter: filter,
            mipmap_filter: mip,
            anisotropy_clamp: anisotropy,
            ..Default::default()
        });
        let sky_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("sky"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: filter,
            min_filter: filter,
            ..Default::default()
        });
        // The cascades are read compared and weighed bilinearly (sun-shadows.js `cascadeMap`: LessEqualCompare, linear).
        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("sun shadows"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        let (p, uv, index) = crate::sky::dome();
        let verts: Vec<f32> = p.iter().zip(&uv).flat_map(|(p, t)| [p[0], p[1], p[2], t[0], t[1]]).collect();
        let sky_mesh = (
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("sky"), contents: bytemuck::cast_slice(&verts), usage: wgpu::BufferUsages::VERTEX }),
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("sky"), contents: bytemuck::cast_slice(&index), usage: wgpu::BufferUsages::INDEX }),
            index.len() as u32,
        );
        let hud = HudPass::new(&device, gamma_format(format));
        let sprites = crate::sprites::SpritePass::new(&device, format);
        let timer = GpuTimer::new(&device, &queue);
        let mut renderer = Renderer {
            surface,
            adapter_info: adapter.get_info(),
            present_modes: caps.present_modes,
            vsync: options.vsync,
            device,
            queue,
            config,
            scale: scale as f32,
            depth,
            pipelines,
            view_buffer,
            art_sampler,
            sky_sampler,
            shadow_sampler,
            shadow_frames: ShadowFrames::default(),
            came_loose: Vec::new(),
            truck_parts: crate::truck_parts::TruckParts { blas_input: traces, ..Default::default() },
            sky_mesh,
            track: None,
            hud,
            sprites,
            video: None,
            timer,
            draw_when_hidden: options.draw_when_hidden,
            draw_offscreen: false,
            surface_hidden: false,
            offscreen: None,
            in_flight: Default::default(),
            view_staging,
            mirror: None,
            water_mirror: None,
            glow: None,
            shafts: None,
            shaders,
            visuals: RenderVisuals::default(),
            post: None,
            motion: None,
            ssr: None,
            sample_counts,
            pending: None,
            ground_pending: None,
            lit_pending: None,
            ground_spare: None,
            filtered: options.filtered,
            shared_noise: None,
            cloud_noise: None,
            real_sky: None,
            particles: None,
            ruts: None,
            classic: None,
            debris: None,
            extension: None,
            depth_read: false,
            sun_shadows_held: false,
            rt_empty,
            rt_frame: 0,
            rt_post_layout,
            #[cfg(any(target_os = "windows", target_os = "linux", target_os = "android"))]
            xr_bridge,
            xr: None,
            xr_overlay: None,
        };
        match options.xr {
            crate::xr::XrMode::OpenXr => {
                if let Err(e) = renderer.enter_openxr(options.xr_render_scale) {
                    return Err(RenderError::Device(e));
                }
            }
            crate::xr::XrMode::Mock => {
                renderer.enter_mock_xr(options.xr_render_scale);
            }
            crate::xr::XrMode::Off => {}
        }
        // The first race's ground and passes over the picture start building at once.
        if let Some(v) = options.first {
            renderer.prepare_visuals(&v);
        }
        Ok(renderer)
    }

    /// `visuals` as this device draws them: ray tracing only where it traces rays (`RenderVisuals::traced`).
    fn traced(&self, visuals: &RenderVisuals) -> RenderVisuals {
        visuals.traced(self.rt_empty.is_some() && self.xr.is_none())
    }

    /// Whether the device traces rays (rt.rs): Options greys ray tracing out where it does not.
    pub fn traces_rays(&self) -> bool {
        self.rt_empty.is_some()
    }

    /// The truck each light on the ground stands in (view.wgsl `pool_owner`): the one whose reach about its body holds
    /// the light's place, nearest first; none for the gantry's and the track lights'. The game's own pool stands inside
    /// its truck (truck_lights.rs `place_headlight_pools`), so its rays leave that truck out (light.wgsl `pools_light`).
    fn pool_owners(&self, f: &FrameInput, pools: &[PoolLight]) -> [[f32; 4]; POOL_LIGHTS] {
        let mut out = [[0.0; 4]; POOL_LIGHTS];
        let spheres: Vec<(Vec3, f32)> = (0..f.trucks.len()).filter_map(|k| self.truck_sphere(f, k)).collect();
        for (k, p) in pools.iter().take(POOL_LIGHTS).enumerate() {
            let at = Vec3::from(p.position);
            if let Some((c, r)) = spheres.iter().filter(|(c, r)| c.distance(at) < *r).min_by(|a, b| a.0.distance(at).total_cmp(&b.0.distance(at))) {
                out[k] = [c.x, c.y, c.z, *r];
            }
        }
        out
    }

    /// The frame's truck `k` as a sphere about its body (scene): its centre and its model's reach.
    fn truck_sphere(&self, f: &FrameInput, k: usize) -> Option<(Vec3, f32)> {
        let d = f.trucks.get(k)?;
        let m = self.track.as_ref()?.trucks.get(d.model)?;
        let (body, _, _) = truck_matrices(&d.pose, &m.hubs, &m.tire_lift);
        Some((body.w_axis.truncate(), m.radius))
    }

    /// The chain of passes and the world's pipelines `visuals` ask for at the window's size now (or the XR eye size).
    fn chain_for(&self, visuals: &RenderVisuals) -> ([u32; 2], crate::post::Chain, SetKey) {
        if let Some(xr) = &self.xr {
            let mut vr_vis = visuals.traced(false);
            vr_vis.on.lens = false;
            vr_vis.gtao = false;
            vr_vis.ssr = false;
            vr_vis.taau = false;
            let key = SetKey { format: xr.eye_format(), samples: xr.eye_samples(), defines: vr_vis.defines() };
            let chain = crate::post::Chain { lens: false, samples: 1, taa: false, taau: false, gtao: false, rtao: false, ssr: false, rcas: false, spatial: None, scaled: false };
            return (xr.eye_size(), chain, key);
        }
        let (chain, key) = set_key(&self.config, &self.sample_counts, visuals);
        (crate::post::scene_size([self.config.width, self.config.height], visuals.render_scale), chain, key)
    }

    /// Starts building the pipelines `visuals` ask for on a thread of their own, as the next race begins to load
    /// (OpenMTM2 compiles its materials while the track is built: render/scenery.js `compile`), so `load_track` finds
    /// them made. Pipelines already built are not built again.
    pub fn prepare_visuals(&mut self, visuals: &RenderVisuals) {
        let visuals = &self.traced(visuals);
        let (size, chain, key) = self.chain_for(visuals);
        // The ground's pipelines (ground.rs), on a thread of their own.
        let gk = crate::ground::GroundKey { format: key.format, samples: key.samples, defines: key.defines.clone(), detail: visuals.on.detail, box_grain: visuals.on.detail && visuals.box_grain, puddles: visuals.on.puddles, snow: visuals.on.snow, water_bed: visuals.on.water, ripples: visuals.on.puddles, fade: visuals.weather_level > 0 && visuals.backdrops, ssr: visuals.ssr && visuals.on.puddles && self.xr.is_none(), pbr: visuals.pbr };
        if self.ground_spare.as_ref().map(|g| &g.key) != Some(&gk) && self.ground_pending.as_ref().map(|g| &g.key) != Some(&gk) {
            self.ground_pending = Some(crate::ground::prepare(&self.device, &self.pipelines.view_layout, world_vertex_layout(), gk));
        }
        // The water's wave field and noise, made once a run (water_surface.rs).
        if visuals.on.water {
            crate::water_surface::warm();
        }
        let have_set = self.pipelines.set.key == key || self.pipelines.spare.iter().any(|s| s.key == key);
        if have_set && chain.direct() {
            self.pending = None;
            return;
        }
        let (d, q, format) = (self.device.clone(), self.queue.clone(), self.config.format);
        let layouts = (self.pipelines.world_layout.clone(), self.pipelines.sky_pl.clone(), self.pipelines.line_pl.clone(), self.pipelines.shaft_pl.clone());
        let light = visuals.light;
        let sharpness = visuals.sharpness;
        let rays = self.rt_post_layout.clone();
        let handle = std::thread::spawn(move || {
            let mut shaders = Shaders::new()?;
            let set = if have_set { None } else { Some(build_world_set_with(&d, &mut shaders, (&layouts.0, &layouts.1, &layouts.2, &layouts.3), key).map_err(|e| e.to_string())?) };
            let post = if chain.direct() { None } else { Some(crate::post::Post::new(&d, &q, &mut shaders, chain, format, light, sharpness, rays.as_ref())?) };
            Ok((set, post))
        });
        self.pending = Some(Pending { visuals: *visuals, size, handle });
    }

    /// The race's weather may change (GOLD mode came on, or the console set a weather): where its pipelines have no
    /// pools, the ones with them are built now on a thread, for a weather that lights the lamps (`light_weather`).
    /// OpenMTM2 builds the lit materials' shaders as a weather change first draws them (render/weather-scene.js
    /// `warmPools`); here they are made ahead, so the change does not stop the race.
    pub fn prepare_weather_change(&mut self) {
        if self.visuals.pools || self.track.is_none() || self.lit_pending.is_some() {
            return;
        }
        let lit = RenderVisuals { pools: true, ..self.visuals };
        let mut key = self.pipelines.set.key.clone();
        key.defines = lit.defines();
        let ground = self.track.as_ref().and_then(|t| t.ground.as_ref()).map(|g| {
            let gk = crate::ground::GroundKey { defines: key.defines.clone(), ..g.key().clone() };
            crate::ground::prepare(&self.device, &self.pipelines.view_layout, world_vertex_layout(), gk)
        });
        let have = self.pipelines.spare.iter().any(|s| s.key == key);
        let (d, layouts) = (self.device.clone(), (self.pipelines.world_layout.clone(), self.pipelines.sky_pl.clone(), self.pipelines.line_pl.clone(), self.pipelines.shaft_pl.clone()));
        let world = std::thread::spawn(move || {
            if have {
                return Ok(None);
            }
            let mut shaders = Shaders::new()?;
            build_world_set_with(&d, &mut shaders, (&layouts.0, &layouts.1, &layouts.2, &layouts.3), key).map(Some).map_err(|e| e.to_string())
        });
        self.lit_pending = Some(LitPending { visuals: lit, world, ground });
    }

    /// The weather is now `weather`: one that lights the lamps, in a race whose pipelines have no pools, takes the ones
    /// with them (`prepare_weather_change`, built now if they were not ahead), so the classic ground is lit and the
    /// game's pools are drawn as in a race begun in it (weather-scene.js `set`'s lit twin).
    pub fn light_weather(&mut self, weather: i32) {
        if self.visuals.pools || self.track.is_none() || !omc_rules::weather::weather_look(weather).headlights {
            return;
        }
        self.prepare_weather_change();
        let Some(lit) = self.lit_pending.take() else { return };
        let world = match lit.world.join() {
            Ok(Ok(w)) => w,
            Ok(Err(e)) => return eprintln!("shader: {e}"),
            Err(_) => return eprintln!("shader: the pipelines' thread stopped"),
        };
        let ground = match lit.ground.map(|g| g.join()) {
            Some(Err(e)) => return eprintln!("ground shader: {e}"),
            g => g.and_then(Result::ok),
        };
        let mut key = self.pipelines.set.key.clone();
        key.defines = lit.visuals.defines();
        if let Some(set) = world {
            self.pipelines.spare.push(set);
        }
        if self.pipelines.activate(&self.device, &mut self.shaders, key.clone()).is_err() {
            return;
        }
        self.visuals = lit.visuals;
        let Some(t) = self.track.as_mut() else { return };
        if let (Some(g), Some(p)) = (t.ground.as_mut(), ground) {
            g.set_pipelines(p);
        }
        // The scenery's bundles again with the new pipelines (and the dissolve's faded ones).
        let layouts = self.pipelines.world_layouts();
        let fade = if t.scenery.dissolve { fade_pipelines(&self.device, &mut self.shaders, &layouts, &key, t.scenery.copies, &self.pipelines.needed).ok() } else { None };
        let (solid, blend, fading) = t.scenery.record(&self.device, &self.pipelines.set, &t.static_group, (&t.vertices, &t.indices), &t.arrays, fade.as_ref());
        (t.solid, t.blend, t.fading) = (solid, blend, fading);
        if let Some((o, solid, blend)) = t.occlusion.as_mut() {
            (*solid, *blend) = t.scenery.record_culled(&self.device, &self.pipelines.set, &t.static_group, (&t.vertices, &t.indices), &t.arrays, &o.args);
        }
    }

    /// The graphics chip's name as the driver gives it (wgpu `AdapterInfo::name`), for the graphics preset's Auto
    /// (OpenMTM2 src/app/graphics-hardware.js reads WebGL's `UNMASKED_RENDERER_WEBGL`).
    pub fn adapter_name(&self) -> &str {
        &self.adapter_info.name
    }

    /// The adapter, its backend and driver, for the log and the bench report.
    pub fn adapter(&self) -> String {
        let i = &self.adapter_info;
        format!("{} ({:?}, {})", i.name, i.backend, i.driver_info)
    }

    /// Drawing on the processor (`is_software`): no graphics card with a Direct3D 12 or Vulkan driver.
    pub fn software(&self) -> bool {
        is_software(&self.adapter_info)
    }

    pub fn backend(&self) -> String {
        format!("{:?}", self.adapter_info.backend)
    }

    pub fn present_mode(&self) -> String {
        format!("{:?}", self.config.present_mode)
    }

    pub fn has_gpu_timing(&self) -> bool {
        self.timer.is_some()
    }

    pub fn size(&self) -> (u32, u32) {
        (self.config.width, self.config.height)
    }

    /// The egui context the HUD is drawn with, which the app's panels share (its input goes in through `run_ui`).
    pub fn egui_context(&self) -> &egui::Context {
        self.hud.context()
    }

    /// This frame's egui pass with the app's input and panels over the HUD (`hud`, the same one the frame's input
    /// carries); the next `render` draws it. Returns what egui asks of the platform (cursor, copied text).
    pub fn run_ui(&mut self, input: egui::RawInput, hud: &Hud, ui: impl FnMut(&egui::Context)) -> egui::PlatformOutput {
        self.hud.run_ui(input, hud, ui)
    }

    /// Bytes of GPU memory the track's buffers and textures take (this renderer's own count).
    pub fn gpu_bytes(&self) -> u64 {
        self.track.as_ref().map(|t| t.bytes).unwrap_or(0) + self.sprites.gpu_bytes()
    }

    /// Lets the loaded track (or truck preview) go: the menus draw no world.
    pub fn unload_track(&mut self) {
        self.keep_ground_pipelines();
        self.lit_pending = None;
        self.track = None;
        self.real_sky = None;
        // The race's passes and pictures go with it; the menus draw straight to the window.
        self.post = None;
        self.motion = None;
        self.ssr = None;
        self.visuals = RenderVisuals::default();
        self.truck_parts.dented.clear();
        self.particles = None;
        self.ruts = None;
        self.classic = None;
        self.debris = None;
        self.extension = None;
        self.sun_shadows_held = false;
    }

    /// Truck `index` of the frame's list (drawn with model `model`) as crash damage has dented it: the body's positions
    /// and normals, scene feet, in the order of the model's body mesh; `None` puts the body back as built (`repair`).
    pub fn set_truck_body(&mut self, index: usize, model: usize, body: Option<(&[f32], &[f32])>) {
        let Some(template) = self.track.as_ref().and_then(|t| t.trucks.get(model)).map(|m| &m.body_template) else { return };
        self.truck_parts.set_body(&self.device, &self.queue, index, model, template, body);
    }

    /// The weather changed in a race (race.js `setWeather`: `updateSky`): the dome takes that weather's sky art and its
    /// cap's colour. A track drawn without a sky (a stadium) keeps none.
    pub fn set_sky(&mut self, sky: &crate::scene::Sky) {
        let Some(t) = self.track.as_mut() else { return };
        let Some((bg, ub)) = t.sky.as_mut() else { return };
        if sky.width == 0 || sky.rgba.len() as u32 != sky.width * sky.height * 4 {
            return;
        }
        let art = TextureArray { width: sky.width, height: sky.height, layers: vec![sky.rgba.clone()] };
        let (view, _, _) = upload_array(&self.device, &self.queue, &art);
        *bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sky"),
            layout: &self.pipelines.sky_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sky_sampler) },
                wgpu::BindGroupEntry { binding: 2, resource: ub.as_entire_binding() },
            ],
        });
        // A flat sky and a dome take one another's place (track-scene.js `updateSky`).
        let cap = sky.flat.map_or(sky.cap_color, |f| f.horizon).map(|c| srgb_to_linear(c as f32 / 255.0));
        self.queue.write_buffer(ub, 16, bytemuck::bytes_of(&[cap[0], cap[1], cap[2], 1.0]));
        self.queue.write_buffer(ub, 32, bytemuck::bytes_of(&flat_uniform(sky.flat)));
        t.sky_plane = match (sky.flat, t.sky_plane.take()) {
            (Some(_), Some(p)) => Some(p),
            (Some(_), None) => Some(sky_plane_mesh(&self.device)),
            (None, _) => None,
        };
        // The port's water mirrors the new sky (water_surface.rs `set_sky`); the realistic sky's round picture stays in
        // the art's place, made for the new weather each frame.
        if let Some(w) = t.water.as_mut().filter(|_| self.real_sky.is_none()) {
            w.set_sky(&self.device, &view, cap);
        }
    }

    /// Repaints one texture layer as the race runs (the drag tree's face: render/drag-tree-lamps.js `paint`): `rgba`
    /// of `w` x `h` texels, rows top first, taken point by point to the layer's size, its mips made again.
    pub fn paint_layer(&self, at: crate::scene::TextureRef, w: u32, h: u32, rgba: &[u8]) {
        let Some((tex, tw, th, mips)) = self.track.as_ref().and_then(|t| t.array_textures.get(at.array as usize + 1)) else { return };
        if w == 0 || h == 0 || rgba.len() < (w * h * 4) as usize {
            return;
        }
        let mut px = vec![0u8; (tw * th * 4) as usize];
        for y in 0..*th {
            for x in 0..*tw {
                let (sx, sy) = (x * w / tw, y * h / th);
                let s = ((sy * w + sx) * 4) as usize;
                let d = ((y * tw + x) * 4) as usize;
                px[d..d + 4].copy_from_slice(&rgba[s..s + 4]);
            }
        }
        write_layer(&self.queue, tex, at.layer, *tw, *th, *mips, &px);
    }

    /// A track (or a truck preview's trucks) is loaded.
    /// 4x4 Evolution's grass (render/evo-grass.js `updateEvoGrass`), before `render`: the tufts of the cells around the
    /// camera when it has moved into another (`tufts`), the camera and the trucks pressing the grass (game x, z, reach).
    pub fn update_evo_grass(&mut self, tufts: Option<&[omc_rules::evo_grass::Tuft]>, camera: &CameraInput, pressers: &[[f64; 3]]) {
        let Some(g) = self.track.as_mut().and_then(|t| t.evo_grass.as_mut()) else { return };
        if let Some(t) = tufts {
            g.upload(&self.queue, t);
        }
        let fwd = Vec3::new(camera.forward[0] as f32, camera.forward[1] as f32, -camera.forward[2] as f32).normalize_or(Vec3::Z);
        let up0 = Vec3::new(camera.up[0] as f32, camera.up[1] as f32, -camera.up[2] as f32);
        let right = fwd.cross(up0).normalize_or(Vec3::X);
        let up = right.cross(fwd);
        g.frame(&self.queue, right.to_array(), up.to_array(), pressers);
    }

    /// Whether the track draws 4x4 Evolution's grass.
    pub fn has_evo_grass(&self) -> bool {
        self.track.as_ref().is_some_and(|t| t.evo_grass.is_some())
    }

    /// AI life's birds this frame (render/evo-life.js `update`), before `render`.
    /// The race camera's culling, after `load_track`: the boxes watched, their pipeline and the race camera's culled
    /// bundles. What is wholly out of view is always left out (three.js `frustumCulled`); `on` is Skip hidden scenery
    /// (Options; race.js `createOcclusion` with `occlusionCulling`), which also leaves out what is hidden behind
    /// something. Without indirect draws from a first instance everything is drawn.
    pub fn load_occlusion(&mut self, on: bool) {
        self.came_loose.clear();
        let Some(t) = self.track.as_mut() else { return };
        t.occlusion = None;
        if !self.device.features().contains(wgpu::Features::INDIRECT_FIRST_INSTANCE) {
            return;
        }
        let statics: Vec<crate::occlusion::StaticDraw> = t
            .scenery
            .statics
            .iter()
            .map(|(dr, base, count)| crate::occlusion::StaticDraw { first_index: dr.first_index, index_count: dr.index_count, base_vertex: dr.base_vertex, first_instance: *base, instance_count: *count, watched: t.object_boxes.get(base).copied() })
            .collect();
        let chunks = t.ground.as_ref().map(|g| g.chunk_boxes()).unwrap_or_default();
        let target = crate::water::Target { format: self.pipelines.set.key.format, samples: self.pipelines.set.key.samples };
        let copies = if t.scenery.copies { 9 } else { 1 };
        match crate::occlusion::Occlusion::new(&self.device, &mut self.shaders, &self.pipelines.view_layout, target, &statics, copies, t.instance_count, &chunks, t.world_ft as f32, on) {
            Ok(o) => {
                let (solid, blend) = t.scenery.record_culled(&self.device, &self.pipelines.set, &t.static_group, (&t.vertices, &t.indices), &t.arrays, &o.args);
                t.bytes += o.bytes();
                t.occlusion = Some((o, solid, blend));
            }
            Err(e) => eprintln!("skip hidden scenery: {e}"),
        }
    }

    /// Whether the race camera's picture is culled this frame: not while a replay plays (OpenMTM2's replay screen draws
    /// everything).
    pub fn set_occlusion_active(&mut self, active: bool) {
        if let Some((o, _, _)) = self.track.as_mut().and_then(|t| t.occlusion.as_mut()) {
            o.active = active;
        }
    }

    /// GOLD's Ctrl+B (gold-mode.js `overlayNow().cycle()`): the collision boxes' next mode, made from `boxes` the first
    /// time. Returns the mode's name (`OVERLAY_MODES`), None without a track.
    pub fn cycle_collision_overlay(&mut self, boxes: &[crate::collision_overlay::OverlayBox]) -> Option<&'static str> {
        let t = self.track.as_mut()?;
        Some(t.collision.get_or_insert_with(|| crate::collision_overlay::CollisionOverlay::new(&self.device, boxes)).cycle())
    }

    /// Each truck's recovery flight this frame, `None` where it has none, and the frame's step (heli-object.js `update`).
    pub fn update_helis(&mut self, flights: &[Option<crate::heli::HeliDraw>], dt: f64) {
        let Some(h) = self.track.as_mut().and_then(|t| t.heli.as_mut()) else { return };
        h.clock += dt;
        h.flights.clear();
        h.flights.extend_from_slice(flights);
        if let Some((l, frames, seconds)) = h.teryl.as_mut() {
            let birds: Vec<crate::evo_life::BirdDraw> = flights
                .iter()
                .flatten()
                .filter(|f| f.teryl)
                .map(|f| {
                    let (frames, weights) = crate::heli::wing_weights(h.clock, *frames, *seconds);
                    crate::evo_life::BirdDraw { matrix: crate::heli::root_matrix(f).to_cols_array(), frames, weights }
                })
                .collect();
            l.frame(&self.queue, &birds);
        }
    }

    /// MTM2's blimp this frame (race.js): where it flies (game feet, at the world copy nearest the camera) and its
    /// heading, or None where it is not drawn (none this race, or the BlimpCam's own view).
    pub fn update_blimp(&mut self, at: Option<([f64; 3], f64)>) {
        let Some(t) = self.track.as_mut() else { return };
        t.blimp_at = at.filter(|_| !t.blimp.is_empty()).map(|(p, heading)| Mat4::from_translation(Vec3::new(p[0] as f32, p[1] as f32, -p[2] as f32)) * Mat4::from_rotation_y(-heading as f32));
    }

    /// The keyframed placed models' clock (track-scene.js `updateTrackWorld`): the world's time moves on by `dt`;
    /// `clock` the session's race clock under the CommPatch4 physics with keyframed collision (race.js
    /// `keyframeClock`), `None` without it; `crush` each top-crush car's share when the frame has them.
    pub fn advance_keyframes(&mut self, dt: f64, clock: Option<f64>, crush: Option<&[f64]>) {
        if let Some(k) = self.track.as_mut().and_then(|t| t.keyframed.as_mut()) {
            k.advance(dt, clock, crush);
        }
    }

    pub fn update_evo_life(&mut self, birds: &[crate::evo_life::BirdDraw]) {
        if let Some(l) = self.track.as_mut().and_then(|t| t.evo_life.as_mut()) {
            l.frame(&self.queue, birds);
        }
    }

    pub fn has_track(&self) -> bool {
        self.track.is_some()
    }

    /// The window changed size (pixels) or scale.
    pub fn resize(&mut self, width: u32, height: u32, scale: f64) {
        self.scale = scale as f32;
        if width == 0 || height == 0 || (width == self.config.width && height == self.config.height) {
            return;
        }
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.device, &self.config);
        self.depth = renderer_particles::depth_view_read(&self.device, width, height, self.depth_read);
    }

    /// V-sync on or off, at once (OpenMTM2's Options, Display, V-sync, which `render/xr/xr-host.js` reads every frame):
    /// the surface is configured again only when the setting changes.
    pub fn set_vsync(&mut self, vsync: bool) {
        if vsync == self.vsync {
            return;
        }
        self.vsync = vsync;
        self.config.present_mode = present_mode(&self.present_modes, vsync);
        self.surface.configure(&self.device, &self.config);
    }

    /// Whether V-sync is asked for.
    pub fn vsync(&self) -> bool {
        self.vsync
    }

    /// Uploads a track and its trucks, and records the static scenery's bundles (the solid world, then what is
    /// blended over it), drawn with `visuals`: the pipelines and the passes over the picture they ask for are built
    /// here, while the track loads, or found built by `prepare_visuals` (scenery.js `createScenery`; a change of the
    /// switches takes effect from the next race). The menus' truck previews pass `RenderVisuals::default()`, the game's
    /// own picture.
    /// Keeps the loaded track's ground pipelines for the next race that asks for the same (ground.rs).
    fn keep_ground_pipelines(&mut self) {
        if let Some(g) = self.track.as_mut().and_then(|t| t.ground.take()) {
            self.ground_spare = Some(g.into_pipelines());
        }
    }

    pub fn load_track(&mut self, scene: &TrackScene, trucks: &[TruckModel], visuals: &RenderVisuals) {
        let mut visuals = self.traced(visuals);
        // The realistic sky takes the place of a dome (docs/SKY.md): a track with a flat sky (MTM1's ceiling, a level's
        // fixed in the world) or none keeps its own, and what mirrors the sky reads the art as the game has it.
        visuals.sky &= scene.sky.as_ref().is_some_and(|s| s.flat.is_none());
        let visuals = &visuals;
        self.keep_ground_pipelines();
        self.lit_pending = None;
        self.post = None;
        // A new track's water takes the mirrored picture anew (water.rs `set_mirror`).
        self.water_mirror = None;
        let (size, _, key) = self.chain_for(visuals);
        // The world's, the ground's and the lens's pipelines, on threads while the rest loads: started by the menus as
        // the track was built (`prepare_visuals`), else now (the `--track` path).
        if !self.pending.as_ref().is_some_and(|p| p.visuals == *visuals && p.size == size) {
            self.prepare_visuals(visuals);
        }
        let mut bytes = 0u64;
        // The noises the scenery shares (ground.rs `SharedNoise`): the fog's banks, "Reflective water" and the ground's
        // detail and weather read them.
        let ground_reads = scene.ground.is_some() && (visuals.on.detail || visuals.on.puddles || visuals.on.snow);
        if (visuals.weather_level > 0 || visuals.on.water || ground_reads) && self.shared_noise.is_none() {
            let n = crate::ground::SharedNoise::new(&self.device, &self.queue);
            bytes += n.bytes;
            self.shared_noise = Some(n);
        }
        let sky = self.upload_sky(scene, &mut bytes);
        // The realistic sky (real_sky.rs, docs/SKY.md) in the painted one's place, where the track has a sky: what
        // mirrors the sky (the water, the puddles, Community Patch 3's materials) reads its round picture instead.
        self.real_sky = None;
        if visuals.sky && sky.is_some() {
            match self.build_real_sky(visuals, &key) {
                Ok(r) => {
                    bytes += r.gpu_bytes() + self.cloud_noise.as_ref().map_or(0, |n| n.bytes);
                    self.real_sky = Some(r);
                }
                Err(e) => eprintln!("realistic sky: {e}"),
            }
        }
        let sky = match &self.real_sky {
            Some(r) => sky.map(|(bg, ub, _)| (bg, ub, r.round_view().clone())),
            None => sky,
        };
        let sky_view = sky.as_ref().map(|s| s.2.clone());
        // The weather's and the water's parts (their pipelines compiled by the driver) on threads of their own beside the
        // world's: `build_parts`.
        let parts_in = |r: &Renderer, key: SetKey, mut visuals: RenderVisuals| {
            if r.xr.is_some() {
                visuals.gtao = false;
                visuals.ssr = false;
                visuals.taau = false;
                visuals.sharpness = 0.0;
            }
            PartsInput {
                d: r.device.clone(),
                q: r.queue.clone(),
                view_layout: r.pipelines.view_layout.clone(),
                key,
                visuals,
                screen: r.config.format,
                scene,
                trucks,
                cloud: r.shared_noise.as_ref().map(|n| n.cloud.clone()),
                sky_view: sky_view.clone(),
            }
        };
        let input = parts_in(self, key, *visuals);
        std::thread::scope(|s| {
            let parts = s.spawn(move || build_parts(&input));
            let parts = Box::new(move || parts.join().unwrap_or_else(|e| std::panic::resume_unwind(e)));
            self.load_track_with(scene, trucks, visuals, sky, bytes, parts, &parts_in);
        });
    }

    /// The realistic sky for a race drawn with `key`'s pipelines: its clouds' noises made the first time.
    fn build_real_sky(&mut self, visuals: &RenderVisuals, key: &SetKey) -> Result<crate::real_sky::RealSky, String> {
        if self.cloud_noise.is_none() {
            self.cloud_noise = Some(crate::real_sky::CloudNoise::new(&self.device, &self.queue, &mut self.shaders)?);
        }
        let noise = self.cloud_noise.as_ref().ok_or("no cloud noise")?;
        let build = crate::real_sky::SkyBuild { format: key.format, samples: key.samples, volumetric: key.defines.contains(&"VOLUMETRIC"), cloud_level: visuals.clouds, view_layout: &self.pipelines.view_layout };
        crate::real_sky::RealSky::new(&self.device, &mut self.shaders, noise, &build)
    }

    /// The sky art's picture, which "Reflective water" mirrors (water_surface.rs), its bind group and uniform.
    fn upload_sky(&self, scene: &TrackScene, bytes: &mut u64) -> Option<(wgpu::BindGroup, wgpu::Buffer, wgpu::TextureView)> {
        let d = &self.device;
        scene.sky.as_ref().map(|s| {
            let art = if s.rgba.len() as u32 == s.width * s.height * 4 && s.width > 0 {
                TextureArray { width: s.width, height: s.height, layers: vec![s.rgba.clone()] }
            } else {
                TextureArray { width: 1, height: 1, layers: vec![[s.cap_color[0], s.cap_color[1], s.cap_color[2], 255].to_vec()] }
            };
            let (view, b, _) = upload_array(d, &self.queue, &art);
            *bytes += b;
            let ub = d.create_buffer(&wgpu::BufferDescriptor {
                label: Some("sky"),
                size: std::mem::size_of::<SkyUniform>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let bg = d.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("sky"),
                layout: &self.pipelines.sky_layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sky_sampler) },
                    wgpu::BindGroupEntry { binding: 2, resource: ub.as_entire_binding() },
                ],
            });
            // A flat sky's horizon colour stands where the dome's cap colour does.
            let cap = s.flat.map_or(s.cap_color, |f| f.horizon).map(|c| srgb_to_linear(c as f32 / 255.0));
            self.queue.write_buffer(&ub, 0, bytemuck::bytes_of(&SkyUniform { radius: [6000.0, 0.0, 0.0, 0.0], cap: [cap[0], cap[1], cap[2], 1.0], flat: flat_uniform(s.flat) }));
            (bg, ub, view)
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn load_track_with<'s>(
        &mut self,
        scene: &'s TrackScene,
        trucks: &'s [TruckModel],
        visuals: &RenderVisuals,
        sky: Option<(wgpu::BindGroup, wgpu::Buffer, wgpu::TextureView)>,
        mut bytes: u64,
        parts: Box<dyn FnOnce() -> Parts + '_>,
        parts_in: &dyn Fn(&Renderer, SetKey, RenderVisuals) -> PartsInput<'s>,
    ) {
        self.visuals = *visuals;
        let (size, chain, key) = self.chain_for(visuals);
        // The pipelines built ahead while the track loaded (`prepare_visuals`), or built now.
        let ahead = self.pending.take().filter(|p| p.visuals == *visuals && p.size == size).map(|p| p.handle.join().unwrap_or_else(|_| Err("the pipelines' thread stopped".into())));
        let built = match ahead {
            Some(Ok((set, post))) => {
                if let Some(set) = set {
                    self.pipelines.adopt(set);
                }
                self.pipelines.activate(&self.device, &mut self.shaders, key).map(|_| post).map_err(|e| e.to_string())
            }
            Some(Err(e)) => Err(e),
            None => self.pipelines.activate(&self.device, &mut self.shaders, key).map_err(|e| e.to_string()).and_then(|_| {
                if chain.direct() {
                    Ok(None)
                } else {
                    crate::post::Post::new(&self.device, &self.queue, &mut self.shaders, chain, self.config.format, visuals.light, visuals.sharpness, self.rt_post_layout.as_ref()).map(Some)
                }
            }),
        };
        match built {
            Ok(post) => self.post = post,
            Err(e) => {
                // A switch whose shaders cannot be built: the game's own picture, straight to the window.
                eprintln!("shader: {e}");
                self.visuals = RenderVisuals::default();
                let _ = self.pipelines.activate(&self.device, &mut self.shaders, SetKey { format: self.config.format, samples: 1, defines: Vec::new() });
            }
        }
        // Per-object motion vectors for TAAU and screen-space reflections for water/puddles.
        if self.xr.is_none() && self.post.as_ref().is_some_and(|p| p.chain.taau) {
            if let Some(m) = self.motion.as_mut() {
                m.history.reset();
            } else {
                self.motion = crate::motion::MotionPass::new(&self.device, &mut self.shaders, std::mem::size_of::<Vertex>() as u64)
                    .map_err(|e| eprintln!("motion shader: {e}"))
                    .ok();
            }
        } else {
            self.motion = None;
        }
        let ssr_ms = self.post.as_ref().is_some_and(|p| p.chain.samples > 1);
        if self.xr.is_none() && self.visuals.ssr && self.post.as_ref().is_some_and(|p| p.chain.ssr) {
            let reuse = self.ssr.as_ref().is_some_and(|s| s.depth_ms == ssr_ms);
            if reuse {
                if let Some(s) = self.ssr.as_mut() {
                    s.reset();
                }
            } else {
                self.ssr = crate::ssr::SsrState::new(&self.device, &self.queue, &mut self.shaders, ssr_ms)
                    .map_err(|e| eprintln!("ssr shader: {e}"))
                    .ok();
            }
        } else {
            self.ssr = None;
        }
        // The ground's pipelines (ground.rs): built ahead with the world's, kept from a race before, or built now. A
        // ground that cannot be built is drawn as the rest of the world is.
        let ground_key = crate::ground::GroundKey {
            format: self.pipelines.set.key.format,
            samples: self.pipelines.set.key.samples,
            defines: self.pipelines.set.key.defines.clone(),
            detail: self.visuals.on.detail,
            box_grain: self.visuals.on.detail && self.visuals.box_grain,
            puddles: self.visuals.on.puddles,
            snow: self.visuals.on.snow,
            water_bed: self.visuals.on.water,
            ripples: self.visuals.on.puddles,
            fade: self.visuals.weather_level > 0 && self.visuals.backdrops,
            ssr: self.ssr.is_some() && self.visuals.on.puddles,
            pbr: self.visuals.pbr,
        };
        let mut ground_pipelines = match self.ground_pending.take() {
            Some(p) if p.key == ground_key => p.join().map_err(|e| eprintln!("ground shader: {e}")).ok(),
            _ => None,
        };
        if ground_pipelines.is_none() && self.ground_spare.as_ref().is_some_and(|g| g.key == ground_key) {
            ground_pipelines = self.ground_spare.take();
        }
        if scene.ground.is_some() && ground_pipelines.is_none() {
            ground_pipelines = crate::ground::GroundPipelines::new(&self.device, &mut self.shaders, &self.pipelines.view_layout, world_vertex_layout(), ground_key)
                .map_err(|e| eprintln!("ground shader: {e}"))
                .ok();
        }
        if scene.ground.is_none() {
            self.ground_spare = ground_pipelines.take().or(self.ground_spare.take());
        }
        // The ground's tiles as stacks (ground.rs): the track's own (its HD tiles at their own size), else the atlas's
        // tiles, where the card holds them; the atlas is then not kept on the card, where it holds nothing else.
        let limits = self.device.limits();
        let own_stacks = scene.ground_tiles.as_ref().and_then(|t| t.stacks.as_ref());
        let atlas_stack = if own_stacks.is_none() {
            ground_pipelines.as_ref().and(scene.ground_art).zip(scene.ground_tiles.as_ref()).and_then(|(art, tiles)| crate::ground::stack_layers(scene.textures.arrays.get(art.array as usize)?, tiles))
        } else {
            None
        };
        let ground_stack = ground_pipelines.as_ref().and(own_stacks.or(atlas_stack.as_ref())).filter(|s| crate::ground::stacks_fit(s, &limits));
        let atlas_alone = scene.ground_art.filter(|art| art.layer == 0 && scene.textures.arrays.get(art.array as usize).is_some_and(|a| a.layers.len() == 1));
        // Hardware ray tracing (rt.rs): the race's scenes as the rays see them, where a part of it is on. Its reflections
        // read the ground's colour from the atlas, which is then kept on the card.
        // The scene the rays see is made only where a part traces in this race: the sun's shadows where the look casts
        // them, the lamps' where their pools are summed.
        let switches = self.visuals.rt;
        let rt_shadows = self.rt_empty.is_some() && switches.shadows && scene.sun_shadows;
        let rt_on = self.rt_empty.is_some() && (rt_shadows || switches.reflections || switches.ambient_occlusion || (switches.lamp_shadows && self.visuals.pools));
        let skip_atlas = if ground_stack.is_some() && !(rt_on && self.visuals.rt.reflections) { atlas_alone.map(|a| a.array as usize + 1) } else { None };
        let d = &self.device;
        // Texture arrays: an internal white one first, for parts with no texture.
        let white = TextureArray { width: 1, height: 1, layers: vec![vec![255; 4]] };
        let mut array_textures = Vec::new();
        // The drag tree's face is sampled point by point from its first mip only (render/drag-tree-lamps.js:
        // NearestFilter, no mipmaps); its array holds nothing else (`track_scene`).
        let tree_array = scene.drag_tree.map(|t| t.array as usize + 1);
        let nearest = d.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("drag tree"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            ..Default::default()
        });
        // A backdrop's pictures: filtered as the art, but V clamped, so the picture's top row is never filtered into its
        // bottom (render/track-scene.js `createBackdrops`).
        let clamp_v = (!scene.textures.clamp_v.is_empty()).then(|| {
            let (filter, mip) = if self.filtered { (wgpu::FilterMode::Linear, wgpu::MipmapFilterMode::Linear) } else { (wgpu::FilterMode::Nearest, wgpu::MipmapFilterMode::Nearest) };
            d.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("backdrop art"),
                address_mode_u: wgpu::AddressMode::Repeat,
                address_mode_v: wgpu::AddressMode::ClampToEdge,
                mag_filter: filter,
                min_filter: filter,
                mipmap_filter: mip,
                // As the art (track-scene.js `dataTexture`: `anisotropy = 8` in the enhanced look).
                anisotropy_clamp: if self.filtered { ART_ANISOTROPY } else { 1 },
                ..Default::default()
            })
        });
        // Natural light's clean edges (track-scene.js `createModelLibrary` `cleanEdges`): a picture that a cut-out face of
        // the world's models uses (the placed models, Community Patch 4's plants, the forest) has its see-through texels
        // take the colour beside them (omc-rules `cutouts`, game/cutouts.js `bleedCutout`), before its mipmaps are made.
        let bleed: std::collections::HashSet<(u32, u32)> = if self.visuals.light {
            let veg = scene.vegetation.iter().flat_map(|v| v.layers.iter().map(|l| &l.mesh));
            let forest = scene.forest.iter().flat_map(|f| f.models.iter().map(|m| &m.mesh));
            scene
                .objects
                .iter()
                .map(|o| &o.mesh)
                .chain(veg)
                .chain(forest)
                .flat_map(|m| m.parts.iter())
                .filter(|p| p.material.cutout && p.material.frames <= 1)
                .filter_map(|p| p.material.texture.map(|t| (t.array, t.layer)))
                .collect()
        } else {
            Default::default()
        };
        let arrays: Vec<wgpu::BindGroup> = std::iter::once(&white)
            .chain(scene.textures.arrays.iter())
            .enumerate()
            .map(|(k, a)| {
                // A model's see-through picture in the enhanced look with Community Patch 4's mipmaps (`modelTexture`).
                let cp4 = |layer: usize| k > 0 && scene.textures.cp4_mips.binary_search(&((k - 1) as u32, layer as u32)).is_ok();
                let bled = |layer: usize| k > 0 && bleed.contains(&((k - 1) as u32, layer as u32));
                let (view, b, tex) = upload_array_bled(d, &self.queue, if skip_atlas == Some(k) { &white } else { a }, &cp4, &bled);
                bytes += b;
                let (w, h) = (a.width.max(1), a.height.max(1));
                let tree = tree_array == Some(k);
                let view = if tree { tex.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), mip_level_count: Some(1), ..Default::default() }) } else { view };
                array_textures.push((tex, w, h, 32 - w.max(h).leading_zeros()));
                d.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("art"),
                    layout: &self.pipelines.art_layout,
                    entries: &[
                        wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(match clamp_v.as_ref().filter(|_| k > 0 && scene.textures.clamp_v.binary_search(&((k - 1) as u32)).is_ok()) {
                                Some(clamped) => clamped,
                                None if tree => &nearest,
                                None => &self.art_sampler,
                            }),
                        },
                    ],
                })
            })
            .collect();

        let mut geo = Geometry::default();
        // Natural light's clean edges (`cleanEdges`: `alphaToCoverage`): the models' cut-outs take the pipelines with the
        // edge's ramp, which spread it over the samples under MSAA.
        let clean_edges = self.visuals.light;
        let mut instances: Vec<Instance> = Vec::new();
        // Static draws with the instance range each covers (slot base, count).
        let mut statics: Vec<(Draw, u32, u32)> = Vec::new();
        // What casts the sun's shadow into the kept copies (`enableSunShadows`): the ground boxes but not the ground,
        // water or road, and nothing blended; every placed object.
        let mut casters: Vec<(Draw, u32, u32)> = Vec::new();
        let identity = Instance { model: Mat4::IDENTITY.to_cols_array(), info: [0; 4] };
        let identity_slot = instances.len() as u32;
        instances.push(identity);
        // With Natural light the ground casts too, from behind, in every copy of the world (`enableSunShadows`
        // `natural`).
        let mut ground_casters: Vec<Draw> = Vec::new();
        // OMC only (a Windows player's report, 2026-12-05): the drawn ground's fine level casts in the copy the camera is
        // in, so a smoothed hill throws the shadow of its rounded shape; the other copies, always far, cast the
        // game's facets. OpenMTM2 casts each chunk by the level it shows (docs/OPENMTM2_BUGS.md); the static cascades
        // here are recorded once, so the near copy takes the fine level whole.
        let mut ground_fine_casters: Vec<Draw> = Vec::new();
        // The ground and its boxes, drawn by ground.rs where its pipelines are built.
        let mut ground_runs = crate::ground::GroundRuns::default();
        let run_of = |dr: &Draw| crate::ground::IndexRun { first_index: dr.first_index, index_count: dr.index_count, base_vertex: dr.base_vertex };
        // What the rays see of it (rt.rs): the solid ground and boxes, the drawn ground's own draws marked.
        let rt_draw = |dr: &Draw, ground: bool| (!dr.key.blended && !dr.key.additive).then_some(crate::rt::RtDraw { first_index: dr.first_index, index_count: dr.index_count, base_vertex: dr.base_vertex, array: dr.array, ground });
        let rt_draws = |draws: &[Draw]| -> Vec<crate::rt::RtDraw> { draws.iter().filter_map(|dr| rt_draw(dr, false)).collect() };
        let mut rt_terrain: Vec<crate::rt::RtDraw> = Vec::new();
        for (k, m) in scene.terrain.iter().enumerate() {
            let casts = scene.casting_terrain.contains(&k);
            let ground = self.visuals.light && scene.ground == Some(k);
            let own = ground_pipelines.is_some() && (scene.ground == Some(k) || casts);
            // The game's own ground in chunks, so the race camera leaves out those out of view (occlusion.rs); the drawn
            // ground has its own.
            let chunked = (own && scene.ground == Some(k) && scene.ground_levels.is_none()).then(|| crate::ground::chunk_plain(m)).flatten();
            let m = chunked.as_ref().map_or(m, |(c, _)| c);
            for dr in geo.add(m) {
                rt_terrain.extend(rt_draw(&dr, scene.ground == Some(k)));
                if own && !dr.key.blended && !dr.key.double_sided {
                    if scene.ground == Some(k) {
                        match &chunked {
                            Some((_, chunks)) => ground_runs.chunks = chunks.iter().map(|c| crate::ground::ChunkRuns::of(c, run_of(&dr), c, run_of(&dr))).collect(),
                            None => ground_runs.plain = Some(run_of(&dr)),
                        }
                    } else {
                        ground_runs.boxes = Some(run_of(&dr));
                    }
                } else {
                    statics.push((dr, identity_slot, 1));
                }
                if casts && !dr.key.blended {
                    casters.push((dr, identity_slot, 1));
                }
                if ground && !dr.key.blended {
                    ground_casters.push(dr);
                }
            }
        }
        // The drawn ground's two levels (Smooth terrain, snow with depth): the fine level's own mesh, the coarse level the
        // ground's mesh itself, chunk by chunk.
        if let (Some(levels), Some(coarse)) = (scene.ground_levels.as_ref().filter(|_| ground_pipelines.is_some()), ground_runs.plain) {
            let fine_draws = geo.add(&levels.fine.mesh);
            // The rays see the fine level, which the ground near the eye is drawn with, in the coarse one's place.
            if !fine_draws.is_empty() {
                rt_terrain.retain(|r| !r.ground);
                rt_terrain.extend(fine_draws.iter().filter_map(|dr| rt_draw(dr, true)));
            }
            if let Some(fine) = fine_draws.first().map(run_of) {
                // Cast by the fine level only where it covers every chunk of the ground.
                let whole = levels.coarse.chunks.iter().all(|c| levels.fine.chunks.iter().any(|f| f.row == c.row && f.col == c.col));
                if self.visuals.light && whole && !ground_casters.is_empty() {
                    ground_fine_casters = fine_draws.iter().filter(|dr| !dr.key.blended).cloned().collect();
                }
                ground_runs.chunks = levels
                    .fine
                    .chunks
                    .iter()
                    .filter_map(|f| levels.coarse.chunks.iter().find(|c| c.row == f.row && c.col == f.col).map(|c| crate::ground::ChunkRuns::of(f, fine, c, coarse)))
                    .collect();
                ground_runs.plain = None;
            }
        }
        let mut moving = Moving { slots: HashMap::new() };
        let mut object_draws: Vec<(Vec<Draw>, f32)> = Vec::new();
        // Each scene object's first instance, for the shadow shells (shells.rs).
        let mut object_bases: Vec<u32> = Vec::with_capacity(scene.objects.len());
        let mut object_boxes: HashMap<u32, crate::occlusion::Bounds> = HashMap::new();
        // The keyframed placed models (keyframed.rs): each one's frames and run of vertices, and its placements'
        // instances, which cast with what moves (sun-shadows.js: a mesh with `frameCount` is a dynamic caster).
        let mut keyframed_meshes: Vec<crate::keyframed::KeyframedMesh> = Vec::new();
        let mut keyframed_loose: Vec<(u32, Mat4, usize, f32)> = Vec::new();
        // Each placed model as the rays see it: its draws, its placements (slot, matrix), facing, keyframed; and the
        // slots the simulation may move.
        type RtObject = (Vec<crate::rt::RtDraw>, Vec<(u32, Mat4)>, bool, bool);
        let mut rt_objects: Vec<RtObject> = Vec::new();
        let mut rt_movable: std::collections::HashSet<u32> = std::collections::HashSet::new();
        for obj in &scene.objects {
            object_bases.push(instances.len() as u32);
            if obj.placements.is_empty() {
                continue;
            }
            let base = instances.len() as u32;
            let reach = mesh_reach(&obj.mesh);
            let animated = obj.keyframes.as_ref().filter(|k| k.frames.len() > 1);
            for p in &obj.placements {
                let placed = Mat4::from_cols_array(&p.matrix);
                let m = instance_matrix(placed, p.local_scale, obj.facing);
                if let Some(s) = p.sit_index {
                    rt_movable.insert(instances.len() as u32);
                    let ms = MovingSlot { slot: instances.len() as u32, scale: p.local_scale, facing: obj.facing, object: object_draws.len(), placed: m };
                    moving.slots.entry(s).or_default().push(ms);
                }
                if animated.is_some() {
                    keyframed_loose.push((instances.len() as u32, m, object_draws.len(), reach * p.local_scale.iter().fold(1f32, |a, b| a.max(b.abs()))));
                }
                instances.push(Instance { model: m.to_cols_array(), info: [obj.facing as u32, animated.is_some() as u32, 0, 0] });
            }
            // The box round its placements, for Skip hidden scenery (track-scene.js `boundInstances`). Not a keyframed
            // model's: OpenMTM2 places those apart (`placeAnimatedObjects`), where occlusion.js never leaves them out.
            let placed: Vec<Mat4> = instances[base as usize..].iter().map(|i| Mat4::from_cols_array(&i.model)).collect();
            if let Some(b) = crate::occlusion::instances_box(&obj.mesh.positions, &placed, obj.facing).filter(|_| animated.is_none()) {
                object_boxes.insert(base, b);
            }
            // A placed model's cut-outs with Natural light: alpha to coverage (`cleanEdges`).
            geo.coverage = clean_edges;
            let first_vertex = geo.vertices.len() as u32;
            let draws = geo.add(&obj.mesh);
            geo.coverage = false;
            if let Some(k) = animated {
                keyframed_meshes.push(crate::keyframed::KeyframedMesh { keyframes: k, first_vertex, vertices: obj.mesh.vertex_count() as u32 });
            }
            for &dr in &draws {
                statics.push((dr, base, obj.placements.len() as u32));
                casters.push((dr, base, obj.placements.len() as u32));
            }
            if rt_on {
                let placed = instances[base as usize..].iter().enumerate().map(|(k, i)| (base + k as u32, Mat4::from_cols_array(&i.model))).collect();
                rt_objects.push((rt_draws(&draws), placed, obj.facing, animated.is_some()));
            }
            let scale = obj.placements.iter().map(|p| p.local_scale.iter().fold(0f32, |a, b| a.max(b.abs()))).fold(1f32, f32::max);
            object_draws.push((draws, reach * scale));
        }
        // Community Patch 4's trees and grass (vegetation.rs): each layer's mesh with the world's, its instances by chunk
        // after the placed objects' (`info.y` the chunk, `info.w` the band).
        // Community Patch 4's plants and the forest are the world's models too (`createVegetation`, `createForest` with the
        // model library): their cut-outs take the clean edges as the placed models' do.
        geo.coverage = clean_edges;
        let veg_parts = scene.vegetation.as_ref().map(|vs| {
            let draws: Vec<Vec<crate::vegetation::VegDraw>> = vs
                .layers
                .iter()
                .map(|l| {
                    geo.add(&l.mesh)
                        .into_iter()
                        .map(|dr| crate::vegetation::VegDraw { array: dr.array, double_sided: dr.key.double_sided, blended: dr.key.blended, coverage: dr.key.coverage, additive: dr.key.additive, zflip: dr.key.zflip, first_index: dr.first_index, index_count: dr.index_count, base_vertex: dr.base_vertex })
                        .collect()
                })
                .collect();
            let first = instances.len() as u32;
            let chunks = crate::vegetation::chunk_layers(vs, first, &mut |i| instances.push(Instance { model: i.matrix, info: [0, i.chunk, 0, i.band] }));
            (vs, draws, chunks)
        });
        // 4x4 Evolution's trees (forest.rs): each model's mesh with the world's, its instances by chunk (`info.y` the
        // chunk, `info.x` 1 for a card turned to the camera); the models cast into the kept copies as the placed objects.
        let forest_parts = scene.forest.as_ref().map(|fs| {
            let draws: Vec<Vec<Draw>> = fs.models.iter().map(|m| geo.add(&m.mesh)).collect();
            let runs = crate::forest::chunk_runs(fs, instances.len() as u32, &mut |m, facing, chunk| instances.push(Instance { model: m, info: [facing as u32, chunk, 0, 0] }));
            for r in runs.iter().filter(|r| r.lod != crate::forest::ForestLod::Card) {
                for &dr in &draws[r.model] {
                    casters.push((dr, r.first_instance, r.count));
                }
            }
            let draws: Vec<Vec<crate::forest::ForestDraw>> = draws
                .iter()
                .map(|ds| ds.iter().map(|dr| crate::forest::ForestDraw { array: dr.array, double_sided: dr.key.double_sided, blended: dr.key.blended, coverage: dr.key.coverage, additive: dr.key.additive, zflip: dr.key.zflip, first_index: dr.first_index, index_count: dr.index_count, base_vertex: dr.base_vertex }).collect())
                .collect();
            (fs, draws, runs)
        });
        geo.coverage = false;
        // AI life's bird (evo_life.rs), its mesh with the world's.
        let life_draws: Vec<crate::evo_life::LifeDraw> = scene
            .evo_life
            .as_ref()
            .map(|l| geo.add(&l.mesh).into_iter().map(|dr| crate::evo_life::LifeDraw { array: dr.array, double_sided: dr.key.double_sided, blended: dr.key.blended, additive: dr.key.additive, zflip: dr.key.zflip, first_index: dr.first_index, index_count: dr.index_count, base_vertex: dr.base_vertex }).collect())
            .unwrap_or_default();
        // The recovery helicopter, its rotors and the pterodactyl (heli.rs), their meshes with the world's.
        // MTM2's blimp, its mesh with the world's.
        let blimp = scene.blimp.as_ref().map(|m| geo.add(m)).unwrap_or_default();
        let heli_parts = scene.heli.as_ref().map(|h| {
            let life = |dr: Draw| crate::evo_life::LifeDraw { array: dr.array, double_sided: dr.key.double_sided, blended: dr.key.blended, additive: dr.key.additive, zflip: dr.key.zflip, first_index: dr.first_index, index_count: dr.index_count, base_vertex: dr.base_vertex };
            let airframe = h.airframe.as_ref().map(|m| geo.add(m)).unwrap_or_default();
            let rotors = if airframe.is_empty() { (Vec::new(), Vec::new()) } else { (geo.add(&crate::heli::blade_mesh()), geo.add(&crate::heli::disc_mesh())) };
            let teryl: Vec<crate::evo_life::LifeDraw> = h.teryl.as_ref().map(|t| geo.add(&t.mesh).into_iter().map(life).collect()).unwrap_or_default();
            (airframe, rotors, teryl)
        });
        let backdrops: Vec<Draw> = scene.backdrops.iter().flat_map(|m| geo.add(m)).collect();
        let mut pending_body: Vec<Draw> = Vec::new();
        self.truck_parts.dented.clear();
        let loaded: Vec<LoadedTruck> = trucks
            .iter()
            .map(|t| {
                let ribbon_pbr = t.suspension.map_or([None, None], |r| {
                    let mut reg = |mat: &Material| {
                        mat.pbr.map(|p| {
                            let idx = geo.register_pbr(&p);
                            geo.rare.insert(PipeKey { double_sided: true, pbr: true, ..Default::default() });
                            idx
                        })
                    };
                    [reg(&r.bar), reg(&r.shock)]
                });
                LoadedTruck {
                    body_template: {
                        let from = geo.vertices.len();
                        let draws = geo.add(&t.body);
                        let template = geo.vertices[from..].to_vec();
                        pending_body = draws;
                        template
                    },
                    body: std::mem::take(&mut pending_body),
                    shaft: if t.suspension.is_some() { geo.add(&t.driveshaft) } else { Vec::new() },
                    ribbons: t.suspension,
                    ribbon_pbr,
                    wheels: std::array::from_fn(|i| geo.add(&t.wheels[i])),
                    axles: std::array::from_fn(|i| geo.add(&t.axles[i])),
                    hubs: t.hubs,
                    tire_lift: t.tire_lift,
                    radius: truck_reach(t),
                    lamps: t.lamps.clone(),
                    glows: t.glows.iter().map(|g| geo.add(g)).collect(),
                }
            })
            .collect();
        // The 3D cockpits, each part in the body frame (render/cockpit3d.js `createCockpit3d`).
        let cockpits: Vec<LoadedCockpit> = scene
            .cockpits
            .iter()
            .map(|c| LoadedCockpit {
                cab: geo.add(&c.cab),
                parts: std::array::from_fn(|i| c.parts[i].as_ref().map(|(m, p)| (geo.add(m), Vec3::new(p[0] as f32, p[1] as f32, -p[2] as f32)))),
                gear_lamps: std::array::from_fn(|i| geo.add(&c.gear_lamps[i])),
                shift_light: geo.add(&c.shift_light),
            })
            .collect();
        // Their triangles for the lens flare's cover (cockpit3d.js `covers`), only where the flare is drawn.
        let cab_covers: Vec<crate::sun_flare::CabCover> = if scene.weather.flare.is_some() {
            scene
                .cockpits
                .iter()
                .map(|c| {
                    let parts = c.parts.iter().flatten().map(|(m, p)| (m, Vec3::new(p[0] as f32, p[1] as f32, -p[2] as f32)));
                    crate::sun_flare::CabCover::new(&std::iter::once((&c.cab, Vec3::ZERO)).chain(parts).collect::<Vec<_>>())
                })
                .collect()
        } else {
            Vec::new()
        };
        let drag_beams: Vec<Draw> = scene.drag_beams.as_ref().map(|m| geo.add(m)).unwrap_or_default();
        // The keyframed models' poses are written into the vertices (keyframed.rs); the rays read the vertices and the
        // indices as their models' and for their texels (rt.rs).
        let rays_read = if rt_on { wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::BLAS_INPUT } else { wgpu::BufferUsages::empty() };
        let vertex_usage = if keyframed_meshes.is_empty() { wgpu::BufferUsages::VERTEX } else { wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::STORAGE };
        let vertices = buffer(d, "vertices", bytemuck::cast_slice(&geo.vertices), vertex_usage | rays_read, &mut bytes);
        let keyframed = crate::keyframed::Keyframed::new(d, &mut self.shaders, &vertices, &keyframed_meshes).unwrap_or_else(|e| {
            eprintln!("keyframed models: {e}");
            None
        });
        bytes += keyframed.as_ref().map(|k| k.bytes).unwrap_or(0);
        let indices = buffer(d, "indices", bytemuck::cast_slice(&geo.indices), wgpu::BufferUsages::INDEX | rays_read, &mut bytes);
        let instance_buf = buffer(d, "instances", bytemuck::cast_slice(&instances), wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST, &mut bytes);
        // Room for every truck's slots twice over (the loose wheels, the ghost, the helicopters), and its lens groups'
        // glows.
        let glows = trucks.iter().map(|t| t.glows.len()).max().unwrap_or(0);
        // One more for MTM2's blimp.
        let truck_capacity = trucks.len().max(8) * (TRUCK_SLOTS * 2 + glows) + 1;
        let truck_instances = d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("truck instances"),
            size: (truck_capacity * std::mem::size_of::<Instance>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        bytes += truck_instances.size();
        // The race's scenes as the rays see them (rt.rs), each model built now.
        let rt = match (&self.rt_empty, rt_on) {
            (Some(_), true) => {
                let mut b = crate::rt::RtBuilder::new(&geo.vertices, &geo.indices);
                b.terrain(&rt_terrain);
                for (draws, placed, facing, keyframed) in &rt_objects {
                    b.object(draws, placed, *facing, *keyframed, &|slot| rt_movable.contains(&slot));
                }
                let at = |slot: u32| instances.get(slot as usize).map(|i| Mat4::from_cols_array(&i.model)).unwrap_or(Mat4::IDENTITY);
                // Community Patch 4's plants that cast (vegetation.rs `casts`), chunk by chunk.
                if let Some((vs, draws, chunks)) = &veg_parts {
                    let models: Vec<Option<usize>> = vs
                        .layers
                        .iter()
                        .zip(draws)
                        .map(|(l, ds)| {
                            let rd: Vec<crate::rt::RtDraw> = ds.iter().filter(|dr| !dr.blended && !dr.additive).map(|dr| crate::rt::RtDraw { first_index: dr.first_index, index_count: dr.index_count, base_vertex: dr.base_vertex, array: dr.array, ground: false }).collect();
                            if l.casts { b.model(&rd, false) } else { None }
                        })
                        .collect();
                    for (k, c) in chunks.iter().enumerate() {
                        b.veg_chunk(models.get(c.layer).copied().flatten(), k, (c.first_instance..c.first_instance + c.count).map(at).collect());
                    }
                }
                // 4x4 Evolution's trees as their models (the cards' runs left out: forest.rs `ForestLod`).
                if let Some((fs, draws, runs)) = &forest_parts {
                    let models: Vec<Option<usize>> = draws
                        .iter()
                        .map(|ds| {
                            let rd: Vec<crate::rt::RtDraw> = ds.iter().filter(|dr| !dr.blended && !dr.additive).map(|dr| crate::rt::RtDraw { first_index: dr.first_index, index_count: dr.index_count, base_vertex: dr.base_vertex, array: dr.array, ground: false }).collect();
                            b.model(&rd, false)
                        })
                        .collect();
                    for (k, r) in runs.iter().enumerate().filter(|(_, r)| r.lod != crate::forest::ForestLod::Card) {
                        let card = fs.models.get(r.model).is_some_and(|m| m.card);
                        b.forest_run(models.get(r.model).copied().flatten(), k, card, (r.first_instance..r.first_instance + r.count).map(at).collect());
                    }
                }
                for t in &loaded {
                    let models = crate::rt::TruckModels {
                        body: b.model(&rt_draws(&t.body), false),
                        wheels: std::array::from_fn(|k| b.model(&rt_draws(&t.wheels[k]), false)),
                        axles: std::array::from_fn(|k| b.model(&rt_draws(&t.axles[k]), false)),
                        body_first_vertex: t.body.first().map_or(0, |dr| dr.base_vertex.max(0) as u32),
                    };
                    b.truck(models);
                }
                if let Some((airframe, _, _)) = &heli_parts {
                    b.heli(&rt_draws(airframe));
                }
                b.moving_room(truck_capacity);
                // The art as the rays read it (rt.rs `Texels`).
                match crate::rt::Texels::new(d, &self.queue, &mut self.shaders, &array_textures) {
                    Ok(texels) => {
                        let mut r = b.finish(d, &self.queue, &vertices, &indices, texels);
                        if switches.lamp_shadows && self.visuals.pools {
                            r.make_beams(d, &mut self.shaders);
                        }
                        bytes += r.bytes;
                        eprintln!("ray tracing: {}, {} MB", r.summary, r.bytes >> 20);
                        Some(r)
                    }
                    Err(e) => {
                        eprintln!("ray tracing: {e}");
                        None
                    }
                }
            }
            _ => None,
        };
        let shadow_tex = |label: &str, size: u32, usage: wgpu::TextureUsages, bytes: &mut u64| {
            *bytes += (size * size * 4) as u64 * CASCADES as u64;
            d.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: size, height: size, depth_or_array_layers: CASCADES as u32 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: DEPTH,
                usage,
                view_formats: &[],
            })
        };
        // The cascades are drawn only where the sun's shadows are not traced (rt.rs).
        let shadows_on = scene.sun_shadows && !rt_shadows;
        let map_size = if shadows_on { MAP_SIZE } else { 1 };
        let copy = wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING;
        let shadow_map = shadow_tex("sun shadow cascades", map_size, copy | wgpu::TextureUsages::RENDER_ATTACHMENT, &mut bytes);
        let kept = shadow_tex("sun shadow kept copies", map_size, copy, &mut bytes);
        let array_view = |t: &wgpu::Texture| t.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() });
        let (map_array, kept_array) = (array_view(&shadow_map), array_view(&kept));
        let map_layers: Vec<wgpu::TextureView> = (0..CASCADES as u32)
            .map(|i| {
                shadow_map.create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_array_layer: i,
                    array_layer_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        // The weather (Volumetric weather, docs/VISUALS.md "Weather"): the fog's state and noises in the view's group
        // (bindings 8 to 14), the rain and snow, the sun's disc and flare in the enhanced look.
        // The weather's and the water's parts, built beside the world's pipelines; a race that fell back to the game's
        // own picture (a switch whose shaders cannot be built) takes them again for it.
        let parts = parts();
        let parts = if self.visuals != *visuals { build_parts(&parts_in(self, self.pipelines.set.key.clone(), self.visuals)) } else { parts };
        let Parts { atmosphere, precipitation, mut flare, water, truck_reflection } = parts;
        let d = &self.device;
        // The flare dims as the realistic sky's clouds hide the sun.
        if let Some(fl) = flare.as_mut() {
            fl.see_sun_through(d, self.real_sky.as_ref().map(|r| r.sun_seen_view()));
        }
        bytes += atmosphere.bytes;
        // The rays' bindings: the race's scene, or an empty one where the device traces and the race does not.
        let rt_entries = || match (&rt, &self.rt_empty) {
            (Some(r), _) => r.view_entries(),
            (None, Some(e)) => e.view_entries(),
            _ => Vec::new(),
        };
        // The ray-traced ambient occlusion's group (post.rs), where the race traces it.
        let rt_post = match (&rt, &self.rt_post_layout) {
            (Some(r), Some(layout)) if self.visuals.rt.ambient_occlusion => Some(d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("rays: ambient occlusion"), layout, entries: &r.entries() })),
            _ => None,
        };
        let view_group = |inst: &wgpu::Buffer| {
            d.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("view"),
                layout: &self.pipelines.view_layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: self.view_buffer.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: inst.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&map_array) },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&self.shadow_sampler) },
                ]
                .into_iter()
                .chain(atmosphere.entries())
                .chain(rt_entries())
                .collect::<Vec<_>>(),
            })
        };
        let static_group = view_group(&instance_buf);
        let truck_group = view_group(&truck_instances);
        let caster_buf = d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("shadow casters"),
            size: CASTER_SLOTS as u64 * CASTER_STRIDE,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let caster_binding = wgpu::BufferBinding { buffer: &caster_buf, offset: 0, size: std::num::NonZeroU64::new(std::mem::size_of::<CasterUniform>() as u64) };
        let caster_group = |inst: &wgpu::Buffer| {
            d.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("shadow casters"),
                layout: &self.pipelines.caster_layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::Buffer(caster_binding.clone()) },
                    wgpu::BindGroupEntry { binding: 1, resource: inst.as_entire_binding() },
                ],
            })
        };
        let (shadow_static_group, shadow_truck_group) = (caster_group(&instance_buf), caster_group(&truck_instances));
        let restore_group = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("shadow restore"),
            layout: &self.pipelines.restore_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::Buffer(caster_binding.clone()) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&kept_array) },
            ],
        });
        // A cascade's kept copy: one bundle, its caster uniform at the cascade's slot.
        casters.sort_by_key(|(dr, _, _)| (dr.key.double_sided, dr.array));
        let shadow_bundles: Vec<(wgpu::RenderBundle, u32)> = if !shadows_on {
            Vec::new()
        } else {
            (0..CASCADES)
                .map(|i| {
                    let mut enc = d.create_render_bundle_encoder(&wgpu::RenderBundleEncoderDescriptor {
                        label: Some("shadow kept copy"),
                        color_formats: &[],
                        depth_stencil: Some(wgpu::RenderBundleDepthStencil { format: DEPTH, depth_read_only: false, stencil_read_only: true }),
                        sample_count: 1,
                        multiview: None,
                    });
                    enc.set_bind_group(0, &shadow_static_group, &[((SLOT_STATIC + i) as u64 * CASTER_STRIDE) as u32]);
                    enc.set_vertex_buffer(0, vertices.slice(..));
                    enc.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
                    let mut last: Option<(bool, usize)> = None;
                    for (dr, base, count) in &casters {
                        if last != Some((dr.key.double_sided, dr.array)) {
                            enc.set_pipeline(&self.pipelines.shadow_casters[dr.key.double_sided as usize]);
                            enc.set_bind_group(1, &arrays[dr.array], &[]);
                            last = Some((dr.key.double_sided, dr.array));
                        }
                        enc.draw_indexed(dr.first_index..dr.first_index + dr.index_count, dr.base_vertex, *base..*base + count);
                    }
                    // The ground in each copy of the world (instance k its copy k), from behind.
                    if !ground_casters.is_empty() {
                        enc.set_bind_group(0, &shadow_static_group, &[((SLOT_GROUND + i) as u64 * CASTER_STRIDE) as u32]);
                        enc.set_pipeline(&self.pipelines.ground_caster);
                        let n_copies = if scene.single_copy { 1 } else { 9 };
                        // The camera's copy (instance 0) by the fine level where there is one, the rest by the facets.
                        let first_coarse = if ground_fine_casters.is_empty() { 0 } else { 1 };
                        for dr in &ground_fine_casters {
                            enc.set_bind_group(1, &arrays[dr.array], &[]);
                            enc.draw_indexed(dr.first_index..dr.first_index + dr.index_count, dr.base_vertex, 0..1);
                        }
                        for dr in ground_casters.iter().filter(|_| first_coarse < n_copies) {
                            enc.set_bind_group(1, &arrays[dr.array], &[]);
                            enc.draw_indexed(dr.first_index..dr.first_index + dr.index_count, dr.base_vertex, first_coarse..n_copies);
                        }
                    }
                    (enc.finish(&wgpu::RenderBundleDescriptor { label: None }), (casters.len() + ground_casters.len() + ground_fine_casters.len()) as u32)
                })
                .collect()
        };
        let track_shadows = TrackShadows {
            enabled: shadows_on,
            map: shadow_map,
            map_layers,
            kept,
            caster_buf,
            static_group: shadow_static_group,
            truck_group: shadow_truck_group,
            restore_group,
            bundles: shadow_bundles,
        };

        // Lines: a line list.
        let mut line_verts: Vec<LineVertex> = Vec::new();
        for l in &scene.lines {
            let n = l.points.len();
            let segs = if l.closed { n } else { n.saturating_sub(1) };
            for i in 0..segs {
                line_verts.push(LineVertex { pos: l.points[i], color: l.color });
                line_verts.push(LineVertex { pos: l.points[(i + 1) % n], color: l.color });
            }
        }
        let line_buf = (!line_verts.is_empty()).then(|| buffer(d, "lines", bytemuck::cast_slice(&line_verts), wgpu::BufferUsages::VERTEX, &mut bytes));

        // Two bundles: the solid world (terrain, objects, the lines) and, after the sky, what is blended over it.
        statics.sort_by_key(|(dr, _, _)| (dr.key, dr.array));
        let copies = !scene.single_copy;
        let instance_count = instances.len() as u32;
        // With the volume and the backdrop drawn, the far fade dissolves the world into the backdrop
        // (`mtmFogDissolve`): the solid scenery's copies are recorded a second time drawn blended, and each frame a copy
        // reaching the fade is drawn so (`solidWhenNear`, by copy).
        let dissolve = atmosphere.on && scene.weather.backdrops && !scene.backdrops.is_empty();
        self.pipelines.need(d, &mut self.shaders, std::mem::take(&mut geo.rare));
        let fade = if dissolve {
            let key = self.pipelines.set.key.clone();
            let layouts = self.pipelines.world_layouts();
            fade_pipelines(d, &mut self.shaders, &layouts, &key, copies, &self.pipelines.needed).map_err(|e| eprintln!("shader: {e}")).ok()
        } else {
            None
        };
        // Community Patch 3's group (the sky its reflective materials mirror: track-scene.js `setReflectionSky`), where a
        // part has its shading; a white texel stands in where there is no sky (no material then mirrors one).
        let cp3_group = self.pipelines.needed.iter().any(|(_, k)| k.cp3).then(|| {
            let white;
            let view = match sky.as_ref() {
                Some(s) => &s.2,
                None => {
                    white = upload_array(d, &self.queue, &TextureArray { width: 1, height: 1, layers: vec![vec![255; 4]] }).0;
                    &white
                }
            };
            let sampler = d.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("cp3 sky"),
                address_mode_u: wgpu::AddressMode::Repeat,
                address_mode_v: wgpu::AddressMode::Repeat,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            });
            d.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("cp3"),
                layout: &self.pipelines.cp3_layout,
                entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(view) }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&sampler) }],
            })
        });
        // Physically based material layers' group (sky IBL with mipmapped sampler + material storage table).
        let pbr_group = self.pipelines.needed.iter().any(|(_, k)| k.pbr).then(|| {
            let white;
            let view = match sky.as_ref() {
                Some(s) => &s.2,
                None => {
                    white = upload_array(d, &self.queue, &TextureArray { width: 1, height: 1, layers: vec![vec![255; 4]] }).0;
                    &white
                }
            };
            let sampler = d.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("pbr sky"),
                address_mode_u: wgpu::AddressMode::Repeat,
                address_mode_v: wgpu::AddressMode::ClampToEdge,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                ..Default::default()
            });
            if geo.pbr_materials.is_empty() {
                geo.pbr_materials.push(pbr_mat_gpu(&crate::scene::PbrMaterial::default()));
            }
            let mat_buf = buffer(d, "pbr materials", bytemuck::cast_slice(&geo.pbr_materials), wgpu::BufferUsages::STORAGE, &mut bytes);
            d.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("pbr"),
                layout: &self.pipelines.pbr_layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(view) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&sampler) },
                    wgpu::BindGroupEntry { binding: 2, resource: mat_buf.as_entire_binding() },
                ],
            })
        });
        let scenery = Scenery { statics, lines: line_buf.map(|b| (b, line_verts.len() as u32)), instance_count, copies, dissolve: fade.is_some(), cp3_group: cp3_group.clone(), pbr_group: pbr_group.clone() };
        let (solid, blend, fading) = scenery.record(d, &self.pipelines.set, &static_group, (&vertices, &indices), &arrays, fade.as_ref());
        let mut atmosphere = atmosphere;
        atmosphere.dissolve = !fading.is_empty();

        let sky_view = sky.as_ref().map(|s| s.2.clone());
        let sky = sky.map(|(bg, ub, _)| (bg, ub));
        let sun = Vec3::from(scene.sun_dir).normalize_or(Vec3::new(-1.0, 1.0, 0.0).normalize());

        bytes += precipitation.as_ref().map(|p| p.bytes).unwrap_or(0) + flare.as_ref().map(|f| f.bytes).unwrap_or(0);
        bytes += water.as_ref().map(|w| w.bytes).unwrap_or(0);
        let key = self.pipelines.set.key.clone();
        // Community Patch 4's fog volumes (track-scene.js `createFogVolumes`), in both looks and at every preset.
        let fog_volumes = match scene.fog_volumes.as_ref().map(|fv| crate::fog_volumes::FogVolumes::new(&self.device, &self.queue, &mut self.shaders, fv, &self.pipelines.view_layout, crate::water::Target { format: key.format, samples: key.samples }, &key.defines.clone())) {
            Some(Ok(v)) => v,
            Some(Err(e)) => {
                eprintln!("fog volumes: {e}");
                None
            }
            None => None,
        };
        bytes += fog_volumes.as_ref().map(|v| v.bytes).unwrap_or(0);
        // Community Patch 4's trees and grass (track-scene.js `createVegetation`), in both looks.
        let vegetation = veg_parts.filter(|(_, _, c)| !c.is_empty()).and_then(|(vs, draws, chunks)| {
            let target = crate::water::Target { format: key.format, samples: key.samples };
            crate::vegetation::Vegetation::new(&self.device, &mut self.shaders, &self.pipelines.view_layout, &self.pipelines.art_layout, shadows_on.then_some(&self.pipelines.caster_layout), world_vertex_layout(), target, &key.defines.clone(), vs, draws, chunks)
                .map_err(|e| eprintln!("vegetation: {e}"))
                .ok()
        });
        bytes += vegetation.as_ref().map(|v| v.bytes).unwrap_or(0);
        // 4x4 Evolution's trees, grass and birds (track-scene.js `createForest`, render/evo-grass.js, render/evo-life.js).
        let evo_target = || crate::water::Target { format: key.format, samples: key.samples };
        let forest = forest_parts.filter(|(_, _, r)| !r.is_empty()).and_then(|(fs, draws, runs)| {
            crate::forest::Forest::new(&self.device, &mut self.shaders, &self.pipelines.view_layout, &self.pipelines.art_layout, world_vertex_layout(), evo_target(), &key.defines, fs, draws, runs).map_err(|e| eprintln!("forest: {e}")).ok()
        });
        let evo_grass = scene.evo_grass.as_ref().and_then(|g| {
            crate::evo_grass::EvoGrass::new(&self.device, &self.queue, &mut self.shaders, &self.pipelines.view_layout, evo_target(), &key.defines, g).map_err(|e| eprintln!("evo grass: {e}")).ok()
        });
        let evo_life = scene.evo_life.as_ref().filter(|_| !life_draws.is_empty()).and_then(|l| {
            crate::evo_life::EvoLife::new(&self.device, &mut self.shaders, &self.pipelines.view_layout, &self.pipelines.art_layout, world_vertex_layout(), evo_target(), &key.defines, l, life_draws).map_err(|e| eprintln!("evo life: {e}")).ok()
        });
        let heli = scene.heli.as_ref().zip(heli_parts).map(|(h, (airframe, (blades, disc), teryl_draws))| {
            let teryl = h.teryl.as_ref().filter(|_| !teryl_draws.is_empty()).and_then(|ts| {
                crate::evo_life::EvoLife::new(&self.device, &mut self.shaders, &self.pipelines.view_layout, &self.pipelines.art_layout, world_vertex_layout(), evo_target(), &key.defines, ts, teryl_draws).map_err(|e| eprintln!("pterodactyl: {e}")).ok().map(|l| (l, ts.frames.len(), h.teryl_frame_seconds))
            });
            LoadedHeli { airframe, blades, disc, teryl, clock: 0.0, flights: Vec::new() }
        });
        bytes += heli.as_ref().and_then(|h| h.teryl.as_ref()).map(|t| t.0.bytes).unwrap_or(0);
        bytes += forest.as_ref().map(|v| v.bytes).unwrap_or(0) + evo_grass.as_ref().map(|v| v.bytes).unwrap_or(0) + evo_life.as_ref().map(|v| v.bytes).unwrap_or(0);
        // The ground's water group: its bed under "Reflective water", the ripples' field for "Rain puddles".
        let water_bed = (self.visuals.on.water || self.visuals.on.puddles).then(|| crate::water::Bed::new(&self.device, &self.queue, water.as_ref().and_then(|w| w.ripple_view())));
        // The ground (ground.rs), drawn after the rest of what is opaque.
        if ground_pipelines.as_ref().is_some_and(|p| p.key.detail || p.key.puddles || p.key.snow) && self.shared_noise.is_none() {
            let n = crate::ground::SharedNoise::new(d, &self.queue);
            bytes += n.bytes;
            self.shared_noise = Some(n);
        }
        let ground = ground_pipelines.filter(|_| ground_runs.plain.is_some() || !ground_runs.chunks.is_empty()).map(|pipelines| {
            let atlas_texture = scene.ground_art.filter(|_| ground_stack.is_none()).and_then(|a| array_textures.get(a.array as usize + 1)).map(|t| &t.0);
            let g = crate::ground::Ground::new(
                d,
                &self.queue,
                pipelines,
                crate::ground::GroundInput { scene, runs: ground_runs, classic: !self.filtered, sky: sky_view.as_ref(), atlas_texture, stacks: ground_stack, noise: self.shared_noise.as_ref() },
            );
            bytes += g.bytes;
            g
        });
        self.track = Some(Track {
            gantry: if self.visuals.on.lamps { crate::start_lamps::bars_of(&scene.objects) } else { Vec::new() },
            track_lights: scene.track_lights.clone(),
            ground,
            world_ft: if scene.world_ft > 0.0 { scene.world_ft as f64 } else { 8192.0 },
            copies,
            vertices,
            indices,
            instances: instance_buf,
            static_group,
            identity_slot,
            arrays,
            solid,
            fading,
            blend,
            instance_count,
            scenery,
            backdrops,
            moving,
            trucks: loaded,
            truck_instances,
            truck_group,
            truck_capacity,
            sky,
            sky_plane: scene.sky.as_ref().and_then(|s| s.flat).map(|_| sky_plane_mesh(&self.device)),
            lamp_colours: scene.lamp_colours,
            light_scene: (self.visuals.light || self.visuals.on.gloss || self.visuals.pbr).then(|| crate::light_rig::LightScene::new(scene)),
            ground_casts: !ground_casters.is_empty(),
            ground_tone: scene.ground_weather.ground_tone,
            sun: [sun.x, sun.y, sun.z],
            object_draws,
            shadows: track_shadows,
            bytes,
            array_textures,
            cockpits,
            drag_beams,
            water,
            water_bed,
            fog_volumes,
            vegetation,
            forest,
            evo_grass,
            evo_life,
            heli,
            blimp,
            blimp_at: None,
            keyframed,
            collision: None,
            object_boxes,
            occlusion: None,
            // Each shell model's placements (copy 0's: the kept copies draw those) by their instances.
            shells: shadows_on
                .then(|| crate::shells::Shells::new(&scene.shadow_shells, &|o| scene.objects.get(o).map(|obj| (0..obj.placements.len() as u32).map(|k| (object_bases[o] + k, obj.facing as u32)).collect()).unwrap_or_default(), !scene.single_copy, scene.world_ft as f64))
                .flatten(),
            truck_reflection,
            rt_post,
            rt: rt.map(std::cell::RefCell::new),
            rt_shadows,
            weather: TrackWeather { atmosphere, precipitation, flare, last_time: None, cab_covers },
        });
        let cascades = if self.visuals.light { Cascades::new(scene.world_ft).natural() } else { Cascades::new(scene.world_ft) };
        self.shadow_frames = ShadowFrames { cascades, ..Default::default() };
        // The keyframed placements cast with what moves from the start (their instances' `info.y` 1).
        for (slot, m, object, reach) in keyframed_loose {
            self.shadow_frames.loose.insert(slot, (m, object, reach));
        }
    }

    /// Whether the window gave no picture at the last frame (hidden, minimised). The loop then asks again a little
    /// later instead of at once, where it ran thousands of empty frames a second.
    pub fn surface_hidden(&self) -> bool {
        self.surface_hidden
    }

    /// A frame not drawn: the uploads the frame's parts queued before it are sent now, so they do not pile up in the
    /// queue while the window is hidden and go all at once when it shows again.
    fn skip_frame(&mut self) {
        self.queue.submit(std::iter::empty());
    }

    /// Draws a frame and presents it.
    pub fn render(&mut self, f: &FrameInput) -> FrameStats {
        let started = Instant::now();
        // The ray-traced lamps' beams read the scene's depth (glow.wgsl `scene_reach`): it is made readable.
        if self.visuals.rt.lamp_shadows && self.visuals.pools && self.track.as_ref().is_some_and(|t| t.rt.is_some()) {
            if let Some(p) = self.post.as_mut() {
                p.read_depth();
            }
            if !self.depth_read {
                self.depth_read = true;
                self.depth = renderer_particles::depth_view_read(&self.device, self.config.width, self.config.height, true);
            }
        }
        let mut stats = FrameStats { gpu: self.timer.as_ref().and_then(|t| t.last), ..Default::default() };
        let acquired = Instant::now();
        let got = if self.draw_offscreen { wgpu::CurrentSurfaceTexture::Occluded } else { self.surface.get_current_texture() };
        stats.acquire_ms = acquired.elapsed().as_secs_f64() * 1e3;
        let frame = match got {
            _ if self.draw_offscreen => None,
            wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => {
                self.surface_hidden = false;
                Some(t)
            }
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(&self.device, &self.config);
                self.skip_frame();
                stats.skipped = true;
                return stats;
            }
            _ if self.draw_when_hidden => None,
            _ => {
                self.surface_hidden = true;
                self.skip_frame();
                stats.skipped = true;
                return stats;
            }
        };
        let gamma = gamma_format(self.config.format);
        let gamma_view = |t: &wgpu::Texture| t.create_view(&wgpu::TextureViewDescriptor { format: Some(gamma), ..Default::default() });
        let hud_target = match &frame {
            Some(t) => gamma_view(&t.texture),
            None => {
                let (w, h) = (self.config.width, self.config.height);
                if !self.offscreen.as_ref().is_some_and(|o| o.0 == w && o.1 == h) {
                    self.offscreen = None;
                }
                match &self.offscreen {
                    Some(o) => gamma_view(&o.3),
                    None => {
                        let tex = self.device.create_texture(&wgpu::TextureDescriptor {
                            label: Some("hidden window"),
                            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                            mip_level_count: 1,
                            sample_count: 1,
                            dimension: wgpu::TextureDimension::D2,
                            format: self.config.format,
                            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                            view_formats: &[gamma],
                        });
                        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
                        let hv = gamma_view(&tex);
                        self.offscreen = Some((w, h, view, tex));
                        hv
                    }
                }
            }
        };
        let target = match &frame {
            Some(t) => t.texture.create_view(&wgpu::TextureViewDescriptor::default()),
            None => {
                let (w, h) = (self.config.width, self.config.height);
                if !self.offscreen.as_ref().is_some_and(|o| o.0 == w && o.1 == h) {
                    let tex = self.device.create_texture(&wgpu::TextureDescriptor {
                        label: Some("hidden window"),
                        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: self.config.format,
                        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                        view_formats: &[gamma_format(self.config.format)],
                    });
                    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
                    self.offscreen = Some((w, h, view, tex));
                }
                stats.offscreen = true;
                self.offscreen.as_ref().map(|o| o.2.clone()).expect("the hidden window's picture")
            }
        };
        // A world drawn in a viewport (a menu's truck preview) takes the viewport's shape.
        let aspect = match f.layer.and_then(|l| l.world_viewport) {
            Some([_, _, w, h]) if w > 0.0 && h > 0.0 => w / h,
            _ => self.config.width as f32 / self.config.height.max(1) as f32,
        };

        // The view, in the scene frame.
        let c = &f.camera;
        let eye = to_scene(c.position).as_vec3();
        let fwd = to_scene(c.forward).as_vec3().normalize_or(Vec3::NEG_Z);
        let up = to_scene(c.up).as_vec3().normalize_or(Vec3::Y);
        let far = f.draw_distance_ft.max(64.0);
        let view = look_to_rh(eye, fwd, up);
        let mut proj = perspective_rh((c.fov_deg as f32).to_radians(), aspect, NEAR_FT, far);
        // The 3D cockpit's centre row (render/cockpit3d.js `placeCamera`: three.js `projectionMatrix.elements[9]`).
        proj.z_axis.y = f.race.centre_shift;
        // MTM2's water reflections (render/water-mirror.js): with the eye over the game's water, the world mirrored in the
        // water's plane is drawn first into a picture of its own, half the screen's size, cut at the plane by an oblique
        // near plane, without the water and the trucks' reflections; the game's water shows it at its own opacity.
        let mirror_level = self.track.as_ref().and_then(|t| t.water.as_ref()).and_then(|w| w.mirror_level(f.light.weather)).filter(|l| self.visuals.water_reflections && f.layer.is_none() && eye.y > *l);
        let mut water_mirror_view = None;
        if let Some(level) = mirror_level {
            let (format, samples) = (self.pipelines.set.key.format, self.pipelines.set.key.samples);
            let size = [(self.config.width / 2).max(1), (self.config.height / 2).max(1)];
            if self.water_mirror.as_ref().is_none_or(|(t, _)| t.size != size || t.format != format || t.samples != samples) {
                let target = MirrorTarget::new(&self.device, format, samples, size);
                let buf = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("water mirror view"), size: std::mem::size_of::<ViewUniform>() as u64, usage: wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
                if let Some(w) = self.track.as_mut().and_then(|t| t.water.as_mut()) {
                    w.set_mirror(&self.device, Some(&target.shown));
                }
                self.water_mirror = Some((target, buf));
            }
            // The eye, where it looks and its up, mirrored in y = level (three.js's Reflector).
            let me = Vec3::new(eye.x, 2.0 * level - eye.y, eye.z);
            let (mf, mu_up) = (Vec3::new(fwd.x, -fwd.y, fwd.z), Vec3::new(up.x, -up.y, up.z));
            let mview = look_to_rh(me, mf, mu_up);
            // What lies under the water is cut away by the projection itself (Lengyel's oblique near plane, depth 0 to 1).
            let mut mproj = proj;
            let plane_n = (mview * glam::Vec4::new(0.0, 1.0, 0.0, 0.0)).truncate();
            let plane_p = (mview * glam::Vec4::new(eye.x, level, eye.z, 1.0)).truncate();
            let clip = glam::Vec4::new(plane_n.x, plane_n.y, plane_n.z, -plane_n.dot(plane_p) - 0.003);
            let qv = mproj.inverse() * glam::Vec4::new(clip.x.signum(), clip.y.signum(), 1.0, 1.0);
            let cc = clip * (1.0 / clip.dot(qv));
            mproj.x_axis.z = cc.x;
            mproj.y_axis.z = cc.y;
            mproj.z_axis.z = cc.z;
            mproj.w_axis.z = cc.w;
            let mvp = mproj * mview;
            water_mirror_view = Some((mvp, me, mf));
        }
        if let Some(w) = self.track.as_mut().and_then(|t| t.water.as_mut()) {
            w.mirror_matrix(&self.queue, water_mirror_view.map(|v| v.0));
        }
        // The water this frame (water.rs): its clocks and bob, whether the eye is under it, and the fog there.
        let under_fog = match self.track.as_mut().and_then(|t| t.water.as_mut()) {
            Some(w) => {
                w.frame(&self.queue, f);
                w.under_fog(f.light.weather)
            }
            None => None,
        };
        let fog = under_fog.unwrap_or(f.fog);
        // The fog volumes this frame (fog-volumes.js `update`): the nearest the weather allows, at the copy nearest the eye.
        if let Some(fv) = self.track.as_mut().and_then(|t| t.fog_volumes.as_mut()) {
            fv.frame(&self.queue, f.camera.position, f.time_s, f.light.weather, f.draw_distance_ft as f64);
        }
        // 4x4 Evolution's forest chunks at the copy nearest the eye, as models or cards (track-scene.js `placeForest`).
        // A chunk that moved or turned on or off is in the rays' scene anew (rt.rs).
        let mut chunks_moved = false;
        if let Some(fo) = self.track.as_mut().and_then(|t| t.forest.as_mut()) {
            let e = f.camera.position;
            chunks_moved |= fo.frame(&self.queue, [e[0] as f32, e[1] as f32, -e[2] as f32]);
        }
        // The vegetation's chunks at the copy of the world nearest the eye (vegetation.js `update`).
        if let Some(v) = self.track.as_mut().and_then(|t| t.vegetation.as_mut()) {
            let e = f.camera.position;
            // A chunk that moved or turned on or off casts anew: the kept copies again (track-scene.js `bumpShadowStatic`).
            if v.frame(&self.queue, [e[0] as f32, e[1] as f32, -e[2] as f32]) && v.casts() {
                self.shadow_frames.cascades.bump_static(None);
                chunks_moved = true;
            }
        }
        // The shadow shells holding the camera (sun-shadows.js `_updateShells`): their models stop casting.
        if let Some(t) = self.track.as_mut() {
            if let Some(sh) = t.shells.as_mut() {
                let loose = &self.shadow_frames.loose;
                if let Some(spheres) = sh.frame(&self.queue, &t.instances, f.camera.position, &|slot| loose.contains_key(&slot)) {
                    self.shadow_frames.cascades.bump_static(Some(spheres));
                }
            }
        }
        if let Some(t) = &self.track {
            if let Some(b) = &t.water_bed {
                b.write(&self.queue, t.water.as_ref(), f.light.weather);
            }
        }
        let fog_c = fog.color.map(srgb_to_linear);
        let (mut lamp_red, mut lamp_green) = ([1.0, 0.0, 0.0, 1.0], [0.0, 1.0, 0.0, 1.0]);
        let mut copies = [[0.0f32; 4]; 9];
        copies[0][3] = 1.0;
        let mut instance_count = 1u32;
        let mut sun = [0.0, 1.0, 0.0];
        if let Some(t) = &self.track {
            sun = t.sun;
            instance_count = t.instance_count;
            // The start lights (track-scene.js `setStartLights`): during the countdown red takes palette index 1 and
            // green 0; after it, red 0 and green 2.
            if let Some(cols) = t.lamp_colours {
                let lin = |k: usize| {
                    let [r, g, b] = cols[k].map(|v| srgb_to_linear(v as f32 / 255.0));
                    [r, g, b, 1.0]
                };
                (lamp_red, lamp_green) = if f.start_lights_on { (lin(1), lin(0)) } else { (lin(0), lin(2)) };
            }
            // The copies round the one the camera is over (`centreCopies`), drawn while in reach (`showCopies`).
            if t.copies {
                let w = t.world_ft;
                let (kx, kz) = ((c.position[0] / w).floor(), (c.position[2] / w).floor());
                let reach = f.draw_distance_ft as f64 + COPY_MARGIN_FT;
                for (k, [i, j]) in WORLD_COPIES.iter().enumerate() {
                    let (x0, z0) = ((kx + *i as f64) * w, (kz + *j as f64) * w);
                    let dx = (x0 - c.position[0]).max(0.0).max(c.position[0] - (x0 + w));
                    let dz = (z0 - c.position[2]).max(0.0).max(c.position[2] - (z0 + w));
                    let shown = dx.hypot(dz) <= reach;
                    copies[k] = [x0 as f32, -z0 as f32, 0.0, shown as u32 as f32];
                }
            }
        }
        // The lights this frame (render/light-rig.js with Natural light; race.js's white sun and ambient light
        // without), and what paint mirrors (render/gloss.js).
        let mut level_sun = Vec3::from(sun);
        let mut light_scene = self.track.as_ref().and_then(|t| t.light_scene);
        // The realistic sky (real_sky.rs): the sun where the weather has it (lighting `sun_direction`, Dusk's low sun)
        // with Natural light or without, so the sky, the shadows and the flare agree; the sky worked out for it, and
        // its colours in the painted sky's place for the lights and the paint.
        let sky_weather = !omc_rules::weather::weather_look(f.light.weather).no_sky || self.track.as_ref().is_some_and(|t| t.weather.atmosphere.on);
        if let (Some(r), None) = (self.real_sky.as_mut(), f.layer) {
            let way = omc_rules::lighting::sun_direction(f.light.weather, level_sun.as_dvec3().to_array(), false);
            level_sun = Vec3::new(way[0] as f32, way[1] as f32, way[2] as f32);
            let size = self.post.as_ref().map(|_| crate::post::scene_size([self.config.width, self.config.height], self.visuals.render_scale)).unwrap_or([self.config.width, self.config.height]);
            let frame = crate::real_sky::SkyFrame { weather: f.light.weather, to_sun: level_sun, eye, forward: fwd, view, proj, size, time_s: f.time_s, dome_radius: 6000f32.min(far * 0.95), shown: sky_weather };
            r.frame(&self.device, &self.queue, &frame, true);
            if let (Some(ls), Some(tones)) = (light_scene.as_mut(), r.tones()) {
                ls.tones = tones;
            }
        }
        let lit = match &light_scene {
            Some(ls) => crate::light_rig::frame_light(ls, self.visuals.light, level_sun, &f.light),
            None => crate::light_rig::FrameLight { to_sun: level_sun, sun_light: [f.light.sun; 3], sky: [f.light.ambient; 3], ground: [f.light.ambient; 3], shadow: 1.0 },
        };
        let sun = lit.to_sun.to_array();
        // The light on the water (water.rs), the sky it mirrors and the fog that veils its horizon.
        let sky_on = self.track.as_ref().is_some_and(|t| t.sky.is_some());
        // The haze the volume lays on what is far off (atmosphere.js `haze`: its density a foot, where its far fade starts
        // and ends), as the weather last worked it out, for the land in the water.
        let haze = self.track.as_ref().map(|t| t.weather.atmosphere.uniform.s).filter(|s| s[0][0] > 0.5).map(|s| [s[0][1], s[1][0], s[1][1]]);
        // How far under its full level a puddle stands now, for the ripples' field (ground-surface.js `ripples.puddles`).
        let puddle_drop = self.track.as_ref().and_then(|t| t.ground.as_ref()).map(|g| *g.clock()).filter(|c| c.puddles && c.wet > 0.0 && c.filled > 0.0).map(|c| (1.0 - c.filled) * omc_rules::water::PUDDLE_FILL_DROP_FT);
        if let Some(w) = self.track.as_mut().and_then(|t| t.water.as_mut()) {
            w.light(&self.queue, f.light.weather, &lit, self.visuals.light, f.light.ambient, f.light.flash, sky_on, fog_c);
            // Its own passes before the world's (`prepare`): the ripples' field and the land in the water.
            if f.layer.is_none() {
                let height = self.config.height as f32 * self.visuals.render_scale;
                w.prepare(&self.device, &self.queue, f, &lit, self.visuals.light, &fog, haze, puddle_drop, height, self.timer.as_ref());
                // The lens takes the red out of the picture under the water (lens.wgsl `fs_final`, `post.texel.w`).
                let under = w.under_amount();
                if let Some(p) = self.post.as_mut() {
                    p.under = under;
                }
            }
        }
        let gloss = light_scene.as_ref().map(|ls| crate::light_rig::gloss_light(ls, &lit, f.light.weather));
        // The materials apply the curve where they go to the screen themselves: not through the lens, whose final pass
        // applies it.
        let curve = (self.visuals.light && !self.visuals.on.lens) as u32 as f32;
        // TAA/TAAU shifts the projection for the world's draw (render/aa.js `begin`); the mirror is drawn unshifted.
        let size_now = self.post.as_ref().map(|_| crate::post::scene_size([self.config.width, self.config.height], self.visuals.render_scale));
        let drawn_proj = match (self.post.as_mut(), size_now) {
            (Some(p), Some(sz)) if p.chain.taau && f.layer.is_none() => p.taa.jitter_taau(proj, sz, self.visuals.render_scale as f64),
            (Some(p), Some(sz)) if p.chain.taa && f.layer.is_none() => p.taa.jitter(proj, sz),
            _ => proj,
        };
        let mip_bias = if self.visuals.taau && f.layer.is_none() { omc_rules::aa::taau_mip_bias(self.visuals.render_scale as f64) as f32 } else { 0.0 };
        // The texture cycles run at 15 frames a second (track-scene.js `TEXTURE_CYCLE_FPS`).
        let cycle = ((f.time_s * 15.0).floor() as u64 % 720_720) as f32;
        // The start gantry with "Truck lamps" (start-lamps.js `update`): its glows, and in the dark its light.
        let gantry = match self.track.as_ref().filter(|t| !t.gantry.is_empty()) {
            Some(t) => {
                let drawn: Vec<[f32; 2]> = copies.iter().filter(|c| c[3] > 0.5).map(|c| [c[0], c[1]]).collect();
                let look = omc_rules::weather::weather_look(f.light.weather);
                crate::start_lamps::frame(&t.gantry, eye, f.start_lights_on, look.light, look.headlights, if drawn.is_empty() { &[[0.0, 0.0]] } else { &drawn })
            }
            None => Default::default(),
        };
        // Community Patch 3's track lights this frame (track-lights.js `update`): night's, and every weather's allWx glows
        // and cones; with "Truck lamps" the cones as light in the air.
        let track_lights = match self.track.as_ref().filter(|t| !t.track_lights.is_empty() && f.layer.is_none()) {
            Some(t) => omc_rules::track_lights::lights_frame(&t.track_lights, f.camera.position, f.camera.forward, omc_rules::weather::weather_look(f.light.weather).headlights, self.visuals.on.lamps, t.world_ft),
            None => Default::default(),
        };
        // The ray-traced lamps (docs/RAY_TRACING.md): every beam is its lamp's light in the air (glow.wgsl `lamp_air`), the
        // base look's too, in air that shows a little of it however clear the night (`rt_air`). With the beams' maps the
        // trucks' lamps light what they fall on themselves (lamps.wgsl `lamps_light`), in place of their pools, while
        // every one of them is mapped.
        let traced_lamps = self.visuals.rt.lamp_shadows && self.visuals.pools && self.track.as_ref().is_some_and(|t| t.rt.is_some());
        let air = omc_rules::truck_lights::beam_air(f.light.weather);
        let rt_air = air.max(RT_AIR_FLOOR * (1.0 - omc_rules::weather::weather_look(f.light.weather).light).clamp(0.0, 1.0));
        let truck_beams = f.race.lamps.iter().filter(|l| l.beam.is_some() && f.race.inside != Some(l.truck)).count();
        let lamp_lights = traced_lamps && truck_beams <= crate::rt::BEAM_MAX && self.track.as_ref().and_then(|t| t.rt.as_ref()).is_some_and(|r| r.borrow().maps_beams());
        // The lights on the ground, where the race's pipelines sum them (`RenderVisuals::pools`): the headlights' pools,
        // the gantry's light and the track lights' nearest pools. Where the lamps are lights only the pool of the truck
        // the cockpit view sits in is left, as its lamps are not drawn (`inside`).
        let race_pools: Vec<PoolLight> = if lamp_lights {
            let inside = f.race.inside.and_then(|k| self.truck_sphere(f, k));
            let owners = self.pool_owners(f, f.race.pools);
            f.race.pools.iter().zip(owners).filter(|(_, o)| inside.is_some_and(|(c, _)| o[3] > 0.0 && Vec3::new(o[0], o[1], o[2]) == c)).map(|(p, _)| *p).collect()
        } else {
            f.race.pools.to_vec()
        };
        let pools: Vec<PoolLight> = race_pools.into_iter().chain(gantry.light).chain(crate::track_lights::pools(&track_lights)).collect();
        let pool_u = pool_uniform(if self.visuals.pools { &pools } else { &[] }, self.visuals.pools && f.race.ground_lit);
        let mut u = ViewUniform {
            view_proj: (drawn_proj * view).to_cols_array(),
            eye: [eye.x, eye.y, eye.z, mip_bias],
            forward: [fwd.x, fwd.y, fwd.z, 0.0],
            fog_color: [fog_c[0], fog_c[1], fog_c[2], 1.0],
            fog: [fog.near, fog.far, 1.0, 0.0],
            lamp_red,
            lamp_green,
            sun: [sun[0], sun[1], sun[2], f.light.sun],
            // w: the classic look's unlit ground's brightness (weather-scene.js `applyLight`: `min(1, k)`; in the weathers
            // that light the lamps the ground is lit instead, its lit twin under `POOLS`, `view.pools.y`).
            light: [f.light.ambient, cycle, instance_count as f32, if omc_rules::weather::weather_look(f.light.weather).headlights { 1.0 } else { omc_rules::lightning::weather_light(f.light.weather, f.light.flash as f64).2 as f32 }],
            copies,
            shadow: ShadowUniform::default(),
            sun_light: [lit.sun_light[0], lit.sun_light[1], lit.sun_light[2], curve],
            sky_light: [lit.sky[0], lit.sky[1], lit.sky[2], 0.0],
            ground_light: [lit.ground[0], lit.ground[1], lit.ground[2], 0.0],
            gloss_zenith: gloss.map(|g| g.zenith).unwrap_or_default(),
            gloss_horizon: gloss.map(|g| g.horizon).unwrap_or_default(),
            gloss_ground: gloss.map(|g| g.ground).unwrap_or_default(),
            gloss_sun: gloss.map(|g| g.sun).unwrap_or_default(),
            pool_at: pool_u.0,
            pool_way: pool_u.1,
            pool_cone: pool_u.2,
            pool_colour: pool_u.3,
            pools: pool_u.4,
            gantry_face: gantry.faces,
            gantry_lit: gantry.lit,
            gantry_bars: gantry.bars,
            gantry_bar_count: [gantry.bar_count as f32, 0.0, 0.0, 0.0],
            rt: {
                let gathers = self.post.as_ref().is_some_and(|p| p.chain.taa || p.chain.taau) && f.layer.is_none();
                let [w, h] = size_now.unwrap_or([self.config.width, self.config.height]);
                self.rt_frame = (self.rt_frame + 1) % RT_NOISE_FRAMES;
                [gathers as u32 as f32, self.rt_frame as f32, w as f32, h as f32]
            },
            pool_owner: if self.visuals.rt.lamp_shadows && self.visuals.pools { self.pool_owners(f, &pools) } else { [[0.0; 4]; POOL_LIGHTS] },
            lamps_air: [traced_lamps as u32 as f32, drawn_proj.w_axis.z, drawn_proj.z_axis.z, (LAMP_AIR * rt_air) as f32],
            pbr: omc_rules::materials::weather_pbr_params(
                f.light.weather,
                self.track.as_ref().and_then(|t| t.light_scene).is_some_and(|l| l.indoor),
                self.visuals.pbr_relief_percent,
            ),
        };

        // The weather this frame (weather-volume.js `fog`, `update`; precipitation.js `update`; sun-flare.js
        // `update`): the fog's state, the rain and snow, the sun. Under the water the fog is the water's.
        if let (Some(t), None) = (self.track.as_mut(), f.layer) {
            let tw = &mut t.weather;
            let dt = tw.last_time.map(|l| (f.time_s - l).clamp(0.0, 0.25) as f32).unwrap_or(0.0);
            tw.last_time = Some(f.time_s);
            let under = t.water.as_ref().is_some_and(|w| w.eye_under());
            tw.atmosphere.frame(&crate::atmosphere::AtmosFrame {
                weather: if under { -1 } else { f.light.weather },
                fog_color: fog_c,
                flash: f.light.flash,
                to_sun: lit.to_sun,
                draw_distance_ft: f.draw_distance_ft,
                backdrop: f.backdrops && !t.backdrops.is_empty(),
                eye,
                proj,
                view,
                size: size_now.unwrap_or([self.config.width, self.config.height]),
                time_s: f.time_s,
                encoded: self.pipelines.set.key.format.is_srgb(),
            });
            tw.atmosphere.write(&self.queue);
            if let Some(p) = tw.precipitation.as_mut() {
                // The rain and snow stop at the water as it stands now, bob and all.
                p.set_floor(t.water.as_ref().and_then(|w| w.level_now()));
                let px = size_now.map(|s| s[1]).unwrap_or(self.config.height) as f32;
                let frame = crate::precipitation::PrecipFrame { weather: f.light.weather, dt, eye, flash: f.light.flash, view_height: px, focal: proj.y_axis.y, hdr: !self.pipelines.set.key.format.is_srgb() };
                p.frame(&self.device, &self.queue, &frame);
            }
            // What stands at the eye: the 3D cockpit's cab the view sits in (race.js `seatCockpit3d().covers`).
            let covered = f.race.sun.is_some()
                && f.race.cockpit.is_some_and(|cd| {
                    let (Some(cab), Some(d)) = (tw.cab_covers.get_mut(cd.cockpit), f.trucks.get(cd.truck)) else { return false };
                    let Some(model) = t.trucks.get(d.model) else { return false };
                    let body = truck_matrices(&d.pose, &model.hubs, &model.tire_lift).0;
                    cab.covers(&body, eye, lit.to_sun.normalize_or(Vec3::Y))
                });
            if let Some(fl) = tw.flare.as_mut() {
                match f.race.sun {
                    Some(sd) => fl.frame(
                        &self.queue,
                        &crate::sun_flare::FlareFrame {
                            weather: f.light.weather,
                            show_flare: sd.flare,
                            to_sun: lit.to_sun,
                            eye,
                            proj,
                            view,
                            fov_y: (c.fov_deg as f32).to_radians(),
                            far,
                            size: [self.config.width, self.config.height],
                            test: sd.test,
                            covered,
                        },
                    ),
                    None => fl.hide(),
                }
            }
        }
        // The ground's levels of detail and its weather this frame (ground.rs).
        if let (Some(t), None) = (self.track.as_mut(), f.layer) {
            let sky_shown = !omc_rules::weather::weather_look(f.light.weather).no_sky || t.weather.atmosphere.on;
            if let Some(g) = t.ground.as_mut() {
                let frame = crate::ground::GroundFrame {
                    eye_game: c.position,
                    copies,
                    draw_distance_ft: f.draw_distance_ft as f64,
                    time_s: f.time_s,
                    weather: f.light.weather,
                    flash: f.light.flash,
                    to_sun: lit.to_sun.to_array(),
                    fog: fog_c,
                    sky_shown: sky_shown && t.sky.is_some(),
                };
                g.frame(&self.queue, &frame);
                // The shade under the trucks, fainter where the sun's own shadows do the work (`rig.shadow`).
                if self.visuals.light {
                    g.contact(&self.queue, f.race.contact, lit.shadow);
                }
            }
        }
        // Skip hidden scenery (occlusion.js `prepare`): the answers come so far, what is left out of the race camera's
        // picture, what is asked this frame.
        let asking = match (self.track.as_mut(), f.layer) {
            (Some(t), None) => {
                let ground = t.ground.as_ref();
                match t.occlusion.as_mut() {
                    Some((o, _, _)) => {
                        // What came loose last frame is never left out for being out of view from now on.
                        for slot in self.came_loose.drain(..) {
                            o.pin_slot(slot);
                        }
                        o.prepare(&self.queue, &(drawn_proj * view), eye, &copies, &|_| true, &|c, k| ground.is_some_and(|g| g.chunk_drawn(c, k, &copies)))
                    }
                    None => None,
                }
            }
            _ => None,
        };
        // The keyframed placed models' poses this frame (track-scene.js `updateTrackWorld`); a pose that changed casts
        // anew (sun-shadows.js `invalidateIfMoved`).
        let keyframes_moved = match self.track.as_mut().and_then(|t| t.keyframed.as_mut()) {
            Some(k) => k.frame(&self.queue),
            None => false,
        };
        // Moved objects and the trucks' instances.
        let mut truck_draws: Vec<(&Draw, u32)> = Vec::new();
        // Time Attack's ghost's draws (extensions/gpu.rs), with the trucks' instances.
        let mut ghost_draws: Vec<(&Draw, u32)> = Vec::new();
        // The bars' and shocks' ribbons (array, pipeline, first vertex, count, the body's instance) and their vertices,
        // and the dented bodies drawn from their own vertices (the body's instance, the truck, its model).
        let mut ribbon_draws: Vec<(usize, PipeKey, u32, u32, u32)> = Vec::new();
        let mut ribbon_verts: Vec<Vertex> = Vec::new();
        let mut dented_bodies: Vec<(u32, usize, usize)> = Vec::new();
        // What moves and casts: the trucks, then the loose objects (instance, placed model); each one's sphere.
        let mut movers: Vec<Caster> = Vec::new();
        let mut truck_slots: Vec<u32> = Vec::new();
        let mut loose_now: Vec<(u32, usize)> = Vec::new();
        let mut cast_moved = keyframes_moved;
        // What moves as the rays see it (rt.rs): the trucks' parts and the helicopters, each with its matrix.
        let tracing = self.track.as_ref().is_some_and(|t| t.rt.is_some()) && f.layer.is_none();
        let mut rt_parts: Vec<(crate::rt::RtPart, Mat4)> = Vec::new();
        // Each truck's body matrix, drawn or not (the 3D cockpit hangs from the one the view sits in), and the 3D
        // cockpit's draws (the cab, its parts, its lit lamps) with their instances.
        let mut bodies: Vec<Option<Mat4>> = vec![None; f.trucks.len()];
        let mut cockpit_draws: Vec<(&Draw, u32)> = Vec::new();
        // Per-object motion draws for TAAU (empty when TAAU is off).
        let mut motion_draws: Vec<crate::motion::MotionDraw> = Vec::new();
        let mut dented_motion_draws: Vec<(usize, u32, u32, u32)> = Vec::new();
        let track_motion = self.motion.is_some() && f.layer.is_none();
        if let Some(mp) = self.motion.as_mut().filter(|_| track_motion) {
            mp.begin_frame();
        }
        let frames = &mut self.shadow_frames;
        if let Some(t) = &self.track {
            let stride = std::mem::size_of::<Instance>() as u64;
            let copy0_shift = Mat4::from_translation(Vec3::new(copies[0][0], 0.0, copies[0][1]));
            for m in f.moved {
                let Some(slots) = t.moving.slots.get(&m.sit_index) else { continue };
                let at = to_scene_matrix(&m.matrix, m.pos);
                for ms in slots {
                    let model = instance_matrix(at, ms.scale, ms.facing);
                    if let Some(mp) = self.motion.as_mut().filter(|_| track_motion) {
                        let mslot = mp.push_instance(crate::motion::moved_object_key(m.sit_index), copy0_shift * model);
                        if let Some(od) = t.object_draws.get(ms.object) {
                            for dr in od.0.iter().filter(|dr| !dr.key.blended) {
                                motion_draws.push(crate::motion::MotionDraw { index_start: dr.first_index, index_count: dr.index_count, base_vertex: dr.base_vertex, instance: mslot });
                            }
                        }
                    }
                    let reach = t.object_draws.get(ms.object).map(|o| o.1).unwrap_or(0.0);
                    match frames.loose.get_mut(&ms.slot) {
                        Some(last) => {
                            if !matrices_close(&last.0, &model) {
                                last.0 = model;
                                cast_moved = true;
                            }
                        }
                        None if !matrices_close(&ms.placed, &model) => {
                            // It leaves what never moves (track-scene.js `moveObjects`): the kept copies leave it
                            // out from now on, where it stood and where it stands, and it casts with what moves.
                            let at = |m: &Mat4| {
                                let p = m.w_axis;
                                [p.x, p.y, p.z, reach]
                            };
                            frames.cascades.bump_static(Some(vec![at(&ms.placed), at(&model)]));
                            frames.loose.insert(ms.slot, (model, ms.object, reach));
                            self.came_loose.push(ms.slot);
                            let info = [ms.facing as u32, 1, 0, 0];
                            self.queue.write_buffer(&t.instances, ms.slot as u64 * stride + 64, bytemuck::bytes_of(&info));
                            cast_moved = true;
                        }
                        None => {}
                    }
                    self.queue.write_buffer(&t.instances, ms.slot as u64 * stride, bytemuck::bytes_of(&model.to_cols_array()));
                }
            }
            let poses: Vec<TruckPose> = f.trucks.iter().map(|d| d.pose).collect();
            if poses.len() != frames.trucks.len() || poses.iter().zip(&frames.trucks).any(|(a, b)| !poses_close(a, b)) {
                cast_moved = true;
            }
            frames.trucks = poses;
            let mut inst: Vec<Instance> = Vec::with_capacity(f.trucks.len() * TRUCK_SLOTS);
            let mut glows: Vec<(Mat4, f32, &Vec<Draw>)> = Vec::new();
            for (k_truck, d) in f.trucks.iter().take(t.truck_capacity / TRUCK_SLOTS).enumerate() {
                let Some(model) = t.trucks.get(d.model) else { continue };
                let (body, wheels, axles) = truck_matrices(&d.pose, &model.hubs, &model.tire_lift);
                // A mode's say over its wheels and axles (combat-scene.js `setTire`, `setAxle`): hidden, or wobbling.
                let look = f.race.truck_looks.get(k_truck).copied().unwrap_or_default();
                let wheels = crate::truck::wobbled_wheels(&d.pose, &model.hubs, &model.tire_lift, look.wobble, wheels);
                bodies[k_truck] = Some(body);
                // The truck the cockpit view sits in is not drawn, nor its shadow.
                if f.race.inside == Some(k_truck) {
                    continue;
                }
                let base = inst.len() as u32;
                movers.push(Caster { center: body.w_axis.truncate(), radius: model.radius });
                truck_slots.push(base);
                // The bars, shocks and driveshafts, near the eye only (`FINE_PARTS_FT`).
                let near = (body.w_axis.truncate() - eye).length() < crate::truck_parts::FINE_PARTS_FT;
                let fine = model.ribbons.filter(|_| near);
                let shafts = fine.map(|r| crate::truck_parts::shaft_matrices(&d.pose, &model.hubs, &r).map(|m| body * m)).unwrap_or([body; 2]);
                // How strongly each part shines with Glossy paint (truck-object.js `userData.gloss`): the body in full,
                // the tires not at all, the axles as running gear; the driveshafts are no part's.
                let shine = |k: usize| match k {
                    0 => crate::light_rig::GLOSS_BODY,
                    5 | 6 => crate::light_rig::GLOSS_GEAR,
                    1..=4 => crate::light_rig::GLOSS_TIRE,
                    _ => 0.0,
                };
                for (k, m) in std::iter::once(body).chain(wheels).chain(axles).chain(shafts).enumerate() {
                    inst.push(Instance { model: m.to_cols_array(), info: [0, 0, shine(k).to_bits(), 0] });
                }
                if let Some(r) = fine {
                    for k in (0..2u32).filter(|&k| !look.hidden_axles[k as usize]) {
                        truck_draws.extend(model.shaft.iter().map(|dr| (dr, base + 7 + k)));
                    }
                    let (bars, shocks) = crate::truck_parts::ribbon_vertices(&d.pose, &model.hubs, &r, crate::truck_parts::eye_in_body(&body, eye));
                    for ((mut verts, mat), pbr_idx) in [(bars, r.bar), (shocks, r.shock)].into_iter().zip(model.ribbon_pbr) {
                        // The parts come axle by axle, front first: a lost axle's are folded to nothing.
                        let half = verts.len() / 2;
                        for (k, v) in verts.iter_mut().enumerate() {
                            if look.hidden_axles[usize::from(k >= half)] {
                                v.pos = [0.0; 3];
                            }
                            if let Some(idx) = pbr_idx {
                                v.ext = [idx, 0];
                            }
                        }
                        let array = mat.texture.map(|t| t.array as usize + 1).unwrap_or(0);
                        let key = PipeKey { double_sided: true, pbr: pbr_idx.is_some(), ..Default::default() };
                        ribbon_draws.push((array, key, ribbon_verts.len() as u32, verts.len() as u32, base));
                        ribbon_verts.extend(verts);
                    }
                }
                if self.truck_parts.dented.contains_key(&k_truck) {
                    dented_bodies.push((base, k_truck, d.model));
                }
                if tracing {
                    use crate::rt::RtPart;
                    let body_part = if self.truck_parts.dented.contains_key(&k_truck) { RtPart::Dented { truck: k_truck, model: d.model } } else { RtPart::Body { model: d.model } };
                    rt_parts.push((body_part, body));
                    rt_parts.extend((0..4).filter(|&k| !look.hidden_tires.get(k).copied().unwrap_or(false)).map(|k| (RtPart::Wheel { model: d.model, wheel: k }, wheels[k])));
                    rt_parts.extend((0..2).filter(|&k| !look.hidden_axles.get(k).copied().unwrap_or(false)).map(|k| (RtPart::Axle { model: d.model, axle: k }, axles[k])));
                }
                if let Some(mp) = self.motion.as_mut().filter(|_| track_motion) {
                    let body_slot = mp.push_instance(crate::motion::truck_part_key(k_truck, 0), body);
                    if self.truck_parts.dented.contains_key(&k_truck) {
                        for dr in model.body.iter().filter(|dr| !dr.key.blended) {
                            dented_motion_draws.push((k_truck, dr.first_index, dr.index_count, body_slot));
                        }
                    } else {
                        for dr in model.body.iter().filter(|dr| !dr.key.blended) {
                            motion_draws.push(crate::motion::MotionDraw { index_start: dr.first_index, index_count: dr.index_count, base_vertex: dr.base_vertex, instance: body_slot });
                        }
                    }
                    for (k, wd) in model.wheels.iter().enumerate().filter(|(k, _)| !look.hidden_tires.get(*k).copied().unwrap_or(false)) {
                        let wslot = mp.push_instance(crate::motion::truck_part_key(k_truck, 1 + k as u32), wheels[k]);
                        for dr in wd.iter().filter(|dr| !dr.key.blended) {
                            motion_draws.push(crate::motion::MotionDraw { index_start: dr.first_index, index_count: dr.index_count, base_vertex: dr.base_vertex, instance: wslot });
                        }
                    }
                    for (k, ad) in model.axles.iter().enumerate().filter(|(k, _)| !look.hidden_axles.get(*k).copied().unwrap_or(false)) {
                        let aslot = mp.push_instance(crate::motion::truck_part_key(k_truck, 5 + k as u32), axles[k]);
                        for dr in ad.iter().filter(|dr| !dr.key.blended) {
                            motion_draws.push(crate::motion::MotionDraw { index_start: dr.first_index, index_count: dr.index_count, base_vertex: dr.base_vertex, instance: aslot });
                        }
                    }
                }
                truck_draws.extend(model.body.iter().map(|dr| (dr, base)));
                // Its lens groups' glow (truck-object.js `createEvoLampGlow`), placed after every truck's slots so a body's
                // stays a multiple of TRUCK_SLOTS.
                glows.extend(f.race.lamp_glows.iter().filter(|g| g.truck == k_truck && g.brightness > 1.0 / 255.0).filter_map(|g| Some((body, g.brightness, model.glows.get(g.glow)?))));
                for (k, wd) in model.wheels.iter().enumerate().filter(|(k, _)| !look.hidden_tires.get(*k).copied().unwrap_or(false)) {
                    truck_draws.extend(wd.iter().map(|dr| (dr, base + 1 + k as u32)));
                }
                for (k, ad) in model.axles.iter().enumerate().filter(|(k, _)| !look.hidden_axles.get(*k).copied().unwrap_or(false)) {
                    truck_draws.extend(ad.iter().map(|dr| (dr, base + 5 + k as u32)));
                }
            }
            // The 4x4 Evolution lens groups' glow: each over its body, at its brightness in the instance (world.wgsl's glow
            // instance, `GLOW_INSTANCE`).
            for (body, brightness, draws) in glows {
                if inst.len() >= t.truck_capacity {
                    break;
                }
                truck_draws.extend(draws.iter().map(|dr| (dr, inst.len() as u32)));
                inst.push(Instance { model: body.to_cols_array(), info: [GLOW_INSTANCE, 0, 0, brightness.to_bits()] });
            }
            // The loose wheels (combat-scene.js: `tireModel`, the truck's own tire on its own), drawn with the trucks.
            for lt in f.race.loose_tires {
                let Some(model) = f.trucks.get(lt.truck).and_then(|d| t.trucks.get(d.model)) else { continue };
                let Some(wd) = model.wheels.get(lt.wheel) else { continue };
                if inst.len() >= t.truck_capacity {
                    break;
                }
                truck_draws.extend(wd.iter().map(|dr| (dr, inst.len() as u32)));
                inst.push(Instance { model: lt.model.to_cols_array(), info: [0, 0, crate::light_rig::GLOSS_TIRE.to_bits(), 0] });
                if tracing {
                    rt_parts.push((crate::rt::RtPart::Wheel { model: f.trucks[lt.truck].model, wheel: lt.wheel }, lt.model));
                }
            }
            // Time Attack's ghost (race.js `ghostTruck`): the player's truck at the ghost's pose, see-through, casting no
            // shadow; its body, wheels and axles.
            if let (Some(g), Some(_)) = (f.race.ghost, self.extension.as_ref().and_then(|e| e.ghost_pipeline(false))) {
                if let Some(model) = t.trucks.get(g.model).filter(|_| inst.len() + 7 <= t.truck_capacity) {
                    let (body, wheels, axles) = truck_matrices(&g.pose, &model.hubs, &model.tire_lift);
                    let base = inst.len() as u32;
                    // It takes the sun's shadow and shines as the trucks do (the materials cloned), casting none.
                    let shine = [crate::light_rig::GLOSS_BODY, crate::light_rig::GLOSS_TIRE, crate::light_rig::GLOSS_TIRE, crate::light_rig::GLOSS_TIRE, crate::light_rig::GLOSS_TIRE, crate::light_rig::GLOSS_GEAR, crate::light_rig::GLOSS_GEAR];
                    for (k, m) in std::iter::once(body).chain(wheels).chain(axles).enumerate() {
                        inst.push(Instance { model: m.to_cols_array(), info: [0, 0, shine[k].to_bits(), 0] });
                    }
                    ghost_draws.extend(model.body.iter().map(|dr| (dr, base)));
                    for (k, wd) in model.wheels.iter().enumerate() {
                        ghost_draws.extend(wd.iter().map(|dr| (dr, base + 1 + k as u32)));
                    }
                    for (k, ad) in model.axles.iter().enumerate() {
                        ghost_draws.extend(ad.iter().map(|dr| (dr, base + 5 + k as u32)));
                    }
                }
            }
            // The 3D cockpit (render/cockpit3d.js `pose`, `update`): the cab and the lamps hang from the body as they
            // are, each moving part stands at its pivot turned about its axis; it takes no sun shadow and casts none.
            if let Some((cd, lc, Some(body))) = f.race.cockpit.and_then(|cd| Some((cd, t.cockpits.get(cd.cockpit)?, bodies.get(cd.truck).copied().flatten()))) {
                fn add<'d>(m: Mat4, draws: &'d [Draw], inst: &mut Vec<Instance>) -> (u32, &'d [Draw]) {
                    let slot = inst.len() as u32;
                    inst.push(Instance { model: m.to_cols_array(), info: [2, 0, 0, 0] });
                    (slot, draws)
                }
                let mut placed: Vec<(u32, &[Draw])> = vec![add(body, &lc.cab, &mut inst)];
                for (k, part) in lc.parts.iter().enumerate() {
                    if let Some((draws, pivot)) = part {
                        let (axis, angle) = cd.turns[k];
                        let turn = Quat::from_axis_angle(Vec3::from(axis).normalize_or(Vec3::Y), angle);
                        placed.push(add(body * Mat4::from_rotation_translation(turn, *pivot), draws, &mut inst));
                    }
                }
                if let Some(l) = cd.gear_lamp.and_then(|k| lc.gear_lamps.get(k)) {
                    placed.push(add(body, l, &mut inst));
                }
                if cd.shift_light {
                    placed.push(add(body, &lc.shift_light, &mut inst));
                }
                for (slot, draws) in placed {
                    cockpit_draws.extend(draws.iter().map(|dr| (dr, slot)));
                }
                if let Some(mp) = self.motion.as_mut().filter(|_| track_motion) {
                    let cslot = mp.push_instance(crate::motion::cockpit_part_key(0), body);
                    for dr in lc.cab.iter().filter(|dr| !dr.key.blended) {
                        motion_draws.push(crate::motion::MotionDraw { index_start: dr.first_index, index_count: dr.index_count, base_vertex: dr.base_vertex, instance: cslot });
                    }
                    for (k, part) in lc.parts.iter().enumerate() {
                        if let Some((draws, pivot)) = part {
                            let (axis, angle) = cd.turns[k];
                            let turn = Quat::from_axis_angle(Vec3::from(axis).normalize_or(Vec3::Y), angle);
                            let pslot = mp.push_instance(crate::motion::cockpit_part_key(1 + k as u32), body * Mat4::from_rotation_translation(turn, *pivot));
                            for dr in draws.iter().filter(|dr| !dr.key.blended) {
                                motion_draws.push(crate::motion::MotionDraw { index_start: dr.first_index, index_count: dr.index_count, base_vertex: dr.base_vertex, instance: pslot });
                            }
                        }
                    }
                }
            }
            // The recovery helicopters with the trucks (heli-object.js `update`): the airframe at the flight's pose, each
            // rotor's blades and disc turning on the rotors' clock; a pterodactyl's flight is the morph drawer's.
            if let Some(lh) = &t.heli {
                for (hi, h) in lh.flights.iter().flatten().filter(|h| !(h.teryl && lh.teryl.is_some()) && !lh.airframe.is_empty()).enumerate() {
                    if inst.len() + 5 > t.truck_capacity {
                        break;
                    }
                    let root = crate::heli::root_matrix(h);
                    if tracing {
                        rt_parts.push((crate::rt::RtPart::Heli, root));
                    }
                    let mut parts = vec![(root, &lh.airframe)];
                    for r in &crate::heli::ROTORS {
                        let (blades, disc) = crate::heli::rotor_matrices(root, r, lh.clock);
                        parts.extend([(blades, &lh.blades), (disc, &lh.disc)]);
                    }
                    for (pi, (m, draws)) in parts.into_iter().enumerate() {
                        truck_draws.extend(draws.iter().map(|dr| (dr, inst.len() as u32)));
                        inst.push(Instance { model: m.to_cols_array(), info: [0; 4] });
                        if let Some(mp) = self.motion.as_mut().filter(|_| track_motion) {
                            let hslot = mp.push_instance(crate::motion::heli_part_key(hi, pi as u32), m);
                            for dr in draws.iter().filter(|dr| !dr.key.blended) {
                                motion_draws.push(crate::motion::MotionDraw { index_start: dr.first_index, index_count: dr.index_count, base_vertex: dr.base_vertex, instance: hslot });
                            }
                        }
                    }
                }
            }
            // MTM2's blimp with the trucks (race.js: `blimpObject` at its pose).
            if let Some(m) = t.blimp_at.filter(|_| inst.len() < t.truck_capacity) {
                truck_draws.extend(t.blimp.iter().map(|dr| (dr, inst.len() as u32)));
                inst.push(Instance { model: m.to_cols_array(), info: [0; 4] });
            }
            if !inst.is_empty() {
                self.queue.write_buffer(&t.truck_instances, 0, bytemuck::cast_slice(&inst[..inst.len().min(t.truck_capacity)]));
            }
            self.truck_parts.write_ribbons(&self.device, &self.queue, &ribbon_verts);
            let offset = [copies[0][0], copies[0][1]];
            for (&slot, (m, object, reach)) in &frames.loose {
                movers.push(Caster { center: m.w_axis.truncate() + Vec3::new(offset[0], 0.0, offset[1]), radius: *reach });
                loose_now.push((slot, *object));
            }
            if offset != frames.offset {
                // The world copy that casts changed (`centreCopies` moved the original): every kept copy again.
                frames.offset = offset;
                frames.cascades.bump_static(None);
            }
            if let Some((_, ub)) = &t.sky {
                let radius = 6000f32.min(far * 0.95);
                self.queue.write_buffer(ub, 0, bytemuck::bytes_of(&radius));
            }
        }
        truck_draws.sort_by_key(|(dr, _)| (dr.key, dr.array));
        cockpit_draws.sort_by_key(|(dr, _)| (dr.key, dr.array));

        // The mirror's camera (race.js `mirrorCamera`, render/cockpit3d.js `drawMirror`) and whether it draws this frame.
        let mirror = f.race.mirror.filter(|_| self.track.is_some());
        let mirror_view = mirror.map(|m| {
            let mc = &m.camera;
            let (me, mf, mu) = (to_scene(mc.position).as_vec3(), to_scene(mc.forward).as_vec3().normalize_or(Vec3::NEG_Z), to_scene(mc.up).as_vec3().normalize_or(Vec3::Y));
            let aspect = m.size[0].max(1) as f32 / m.size[1].max(1) as f32;
            (me, mf, look_to_rh(me, mf, mu), perspective_rh((mc.fov_deg as f32).to_radians(), aspect, NEAR_FT, far))
        });
        let mirror_draws = mirror.is_some_and(|m| m.redraw || self.mirror.as_ref().is_none_or(|t| t.size != m.size));

        // The lamps (render/truck-object.js `createLamps`): the beams, then the lenses facing the frame's camera, and
        // the lenses again facing the mirror's.
        // Each kind in its own list, so a run is one texture array's lamps of that kind (a draw each).
        let (mut beam_verts, mut lens_verts, mut mirror_verts) = (Vec::new(), Vec::new(), Vec::new());
        let (mut beam_runs, mut lens_runs, mut mirror_lens_runs) = (Vec::new(), Vec::new(), Vec::new());
        // "Truck lamps"' beams as light in the air (light-beam.js `shaftMaterial`), drawn before the lenses.
        let mut shaft_verts: Vec<crate::glow::ShaftVertex> = Vec::new();
        // A traced lamp's strength: its truck's pool's (`place_headlight_pools`), with "Truck lamps" as strongly as the
        // day leaves it to be seen, shared by its headlights (glow.rs `lamp_strength`). The trucks' beams come first.
        let daylight = omc_rules::weather::weather_look(f.light.weather).light;
        let pool_strength = |rich: bool| (omc_rules::truck_lights::POOL_STRENGTH * if rich { omc_rules::truck_lights::headlight_reach(daylight) } else { 1.0 }) as f32;
        let mut truck_shafts = 0usize;
        if let Some(t) = &self.track {
            let axes = |v: &Mat4| (Vec3::new(v.x_axis.x, v.y_axis.x, v.z_axis.x), Vec3::new(v.x_axis.y, v.y_axis.y, v.z_axis.y));
            let (right, up_axis) = axes(&view);
            let mirror_axes = mirror_view.filter(|_| mirror_draws).map(|(_, _, v, _)| axes(&v));
            let scene_local = |p: [f32; 3]| Vec3::new(p[0], p[1], -p[2]);
            for l in f.race.lamps {
                if f.race.inside == Some(l.truck) {
                    continue;
                }
                let (Some(Some(body)), Some(d)) = (bodies.get(l.truck), f.trucks.get(l.truck)) else { continue };
                let Some(lamp) = t.trucks.get(d.model).and_then(|m| m.lamps.get(l.lamp)) else { continue };
                if let (Some((at, dir, intensity)), Some(beam)) = (l.beam, lamp.beam) {
                    if traced_lamps {
                        // A "Truck lamps" beam's strength is its level times the air (race_looks.rs); a base look's its
                        // level times its cone's opacity: either as that level of its lamp's light (glow.rs `lamp_shaft`).
                        let level = if l.rich { intensity as f64 / (omc_rules::truck_lights::SHAFT_INTENSITY * air) } else { intensity as f64 / omc_rules::truck_lights::BEAM_INTENSITY };
                        let strength = level as f32 * crate::glow::lamp_strength(&beam, pool_strength(l.rich), crate::glow::LAMP_SHARE);
                        shaft_verts.extend(crate::glow::lamp_shaft(body, scene_local(at), scene_local(dir), &beam, eye, l.tone.map(|c| c * strength)));
                        truck_shafts += 1;
                    } else if l.rich {
                        // The eye the shaft is aimed at is the frame's camera's, the mirror's too (`aimShaft`).
                        shaft_verts.extend(crate::glow::shaft(body, scene_local(at), scene_local(dir), &beam, eye, l.tone.map(|c| c * intensity)));
                    } else if let Some(fuzz) = beam.fuzz {
                        let verts = crate::glow::beam_cone(body, scene_local(at), scene_local(dir), &beam, intensity);
                        crate::glow::push_run(&mut beam_runs, &mut beam_verts, fuzz.array as usize + 1, &verts);
                    }
                }
                // The lens: the base look's bitmap at its opacity; "Truck lamps"' bitmap glowing, as large as the TRK
                // makes it, or without one a soft round glow 2.6 radii across in the lamp's tone (`createRichLamps`).
                let Some((centre, strength)) = l.lens.filter(|_| lamp.radius > 0.0) else { continue };
                let (kind, half, array, layer) = match (lamp.lens, l.rich) {
                    (Some(tex), false) => (crate::glow::LensKind::Base, lamp.radius, tex.array as usize + 1, tex.layer),
                    (Some(tex), true) => (crate::glow::LensKind::Bitmap, lamp.radius, tex.array as usize + 1, tex.layer),
                    (None, true) => (crate::glow::LensKind::Soft(l.tone), lamp.radius * 1.3, 0, 0),
                    (None, false) => continue,
                };
                let world = body.transform_point3(scene_local(centre));
                // With ray-traced lamp shadows, "Truck lamps"' lens as its lamp's light shows it (docs/RAY_TRACING.md,
                // "Lamps"): a lamp with a beam its lit glass and glare, as wide as the lens its light leaves by (glow.rs
                // `lamp_glare`), any other its bitmap's shape in its own colour (a kind with none, white, keeps its art's),
                // each turned with its truck (`turned_with`).
                let traced_lens = traced_lamps && l.rich;
                let own_tone = l.tone != [1.0; 3];
                let (kind, world, half, strength, array, layer) = match (l.beam.zip(lamp.beam), kind) {
                    (Some(((_, dir, _), beam)), _) if traced_lens && own_tone => {
                        let aim = body.transform_vector3(scene_local(dir));
                        let g = crate::glow::lamp_glare(&beam, world, strength, Some(aim), eye);
                        (crate::glow::LensKind::Glare(l.tone), g.centre, g.half, g.strength, 0, 0)
                    }
                    (_, crate::glow::LensKind::Bitmap) if traced_lens && own_tone => (crate::glow::LensKind::Toned(l.tone), world, half, strength, array, layer),
                    _ => (kind, world, half, strength, array, layer),
                };
                let body_up = body.transform_vector3(Vec3::Y);
                let turn = |r: Vec3, u: Vec3| if traced_lens { crate::glow::turned_with(r, u, body_up) } else { (r, u) };
                let (lens_right, lens_up) = turn(right, up_axis);
                let quad = crate::glow::lens_quad(world, half, lens_right, lens_up, strength, layer, kind);
                crate::glow::push_run(&mut lens_runs, &mut lens_verts, array, &quad);
                if let Some((mr, mu)) = mirror_axes {
                    let (mr, mu) = turn(mr, mu);
                    let quad = crate::glow::lens_quad(world, half, mr, mu, strength, layer, kind);
                    crate::glow::push_run(&mut mirror_lens_runs, &mut mirror_verts, array, &quad);
                }
            }
            // The start gantry's glows (start-lamps.js), soft round lenses in the lit bar's colour.
            for g in &gantry.glows {
                let quad = crate::glow::lens_quad(Vec3::from(g.centre), g.half, right, up_axis, g.glow, 0, crate::glow::LensKind::Soft(g.tone));
                crate::glow::push_run(&mut lens_runs, &mut lens_verts, 0, &quad);
                if let Some((mr, mu)) = mirror_axes {
                    let quad = crate::glow::lens_quad(Vec3::from(g.centre), g.half, mr, mu, g.glow, 0, crate::glow::LensKind::Soft(g.tone));
                    crate::glow::push_run(&mut mirror_lens_runs, &mut mirror_verts, 0, &quad);
                }
            }
            // The track lights' cones and glows (track-lights.js), fixed in the world: the mirror shows them too.
            crate::track_lights::append(&track_lights, eye, traced_lamps, &mut beam_runs, &mut beam_verts, &mut shaft_verts);
        }
        if !shaft_verts.is_empty() {
            let bytes: &[u8] = bytemuck::cast_slice(&shaft_verts);
            if self.shafts.as_ref().is_none_or(|g| g.1 < bytes.len() as u64) {
                let size = (bytes.len() as u64).next_power_of_two().max(64 * 1024);
                let buf = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("lamp shafts"), size, usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
                self.shafts = Some((buf, size));
            }
            if let Some((buf, _)) = &self.shafts {
                self.queue.write_buffer(buf, 0, bytes);
            }
        }
        let shaft_count = if self.shafts.is_some() { shaft_verts.len() as u32 } else { 0 };
        let shift = |runs: &mut Vec<crate::glow::GlowRun>, by: usize| runs.iter_mut().for_each(|r| r.first += by as u32);
        shift(&mut lens_runs, beam_verts.len());
        shift(&mut mirror_lens_runs, beam_verts.len() + lens_verts.len());
        let mut glow_verts = beam_verts;
        glow_verts.append(&mut lens_verts);
        glow_verts.append(&mut mirror_verts);
        if !glow_verts.is_empty() {
            let bytes: &[u8] = bytemuck::cast_slice(&glow_verts);
            if self.glow.as_ref().is_none_or(|g| g.1 < bytes.len() as u64) {
                let size = (bytes.len() as u64).next_power_of_two().max(64 * 1024);
                let buf = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("lamps"), size, usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
                self.glow = Some((buf, size));
            }
            if let Some((buf, _)) = &self.glow {
                self.queue.write_buffer(buf, 0, bytes);
            }
        }
        let main_glow: Vec<crate::glow::GlowRun> = beam_runs.iter().chain(&lens_runs).copied().collect();
        let mirror_glow: Vec<crate::glow::GlowRun> = beam_runs.iter().chain(&mirror_lens_runs).copied().collect();

        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("frame") });
        // The realistic sky's pictures (real_sky.rs), before every picture that shows or mirrors the sky: the mirrors'
        // too.
        if let (Some(r), None) = (self.real_sky.as_mut(), f.layer) {
            r.encode(&mut encoder, self.timer.as_ref());
        }
        // The beams with a map this frame, the first of `shaft_verts` (`trace_beams`).
        let mut mapped_beams = 0u32;
        // The keyframed models' poses into the track's vertices, before the shadows and the picture draw them.
        if let Some(k) = self.track.as_ref().and_then(|t| t.keyframed.as_ref()) {
            k.dispatch(&mut encoder);
        }
        // The scenes the rays see this frame (rt.rs), after the poses and before every pass that traces.
        if let Some(t) = self.track.as_ref().filter(|_| tracing) {
            if let Some(rt) = &t.rt {
                if let Some(stamp) = self.timer.as_ref().and_then(|t| t.begin_compute(crate::timing::BUILD)) {
                    drop(encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("rays: build"), timestamp_writes: Some(stamp) }));
                }
                rt.borrow_mut().frame(
                    &self.device,
                    &mut encoder,
                    &crate::rt::RtFrame {
                        copies: &copies,
                        sun: Vec3::from(sun),
                        loose: &frames.loose,
                        parts: &rt_parts,
                        dented: &self.truck_parts.dented,
                        dent_gens: &self.truck_parts.dent_gens,
                        keyframes_moved,
                        chunks_moved,
                        veg: t.vegetation.as_ref(),
                        forest: t.forest.as_ref(),
                    },
                );
                // The beams' maps (rt_beams.wgsl), which their light in the air reads (glow.wgsl `fs_shaft`).
                if traced_lamps {
                    let beams: Vec<crate::rt::BeamFrame> = shaft_verts.as_chunks::<{ crate::glow::SHAFT_VERTS }>().0.iter().take(crate::rt::BEAM_MAX).enumerate().map(|(i, c)| crate::glow::shaft_frame(c, lamp_lights && i < truck_shafts)).collect();
                    mapped_beams = rt.borrow().trace_beams(&self.queue, &mut encoder, &beams, self.timer.as_ref()) as u32;
                }
            }
        }
        let timer = self.timer.as_ref();
        // The sun's shadows (`SunShadows.update` and the shadow pass), before the picture that reads them.
        // A sun under the horizon casts nothing, nor a shadow of no strength (Pitch Black with Natural light).
        let sun_up = Vec3::from(sun).y > 0.0 && lit.shadow > 0.0;
        // Traced, the sun's shadow is a ray (view.wgsl `sun_shadow_of`): only its strength.
        if self.track.as_ref().is_some_and(|t| t.rt_shadows) && sun_up && !self.sun_shadows_held {
            u.shadow.params = [lit.shadow, 1.0, 0.0, 0.0];
        }
        if let Some(t) = self.track.as_ref().filter(|t| t.shadows.enabled && sun_up && !self.sun_shadows_held) {
            let fov = (c.fov_deg as f32).to_radians();
            let to_sun = Vec3::from(sun);
            frames.cascades.moved(cast_moved);
            let plans = frames.cascades.update(eye, fov, aspect, far, -to_sun);
            u.shadow = frames.cascades.uniform(far, lit.shadow);
            let sh = &t.shadows;
            // The casters' uniforms: each cascade's light for its kept copy (the loose objects left out), for the
            // loose objects and for the trucks.
            let turn = shadows::sun_turn(to_sun);
            let mut slots = vec![0u8; CASTER_SLOTS * CASTER_STRIDE as usize];
            for (i, cascade) in frames.cascades.cascades.iter().enumerate() {
                let Some(fit) = cascade.fit else { continue };
                for (slot, skip, offset) in [(SLOT_STATIC, 1, frames.offset), (SLOT_LOOSE, 0, frames.offset), (SLOT_TRUCKS, 0, [0.0; 2])] {
                    let cu = CasterUniform { view_proj: fit.view_proj.to_cols_array(), turn: [turn[0], turn[1], offset[0], offset[1]], mode: [skip, i as u32, 0, 0], copies: [[0.0; 4]; 9] };
                    let at = (slot + i) * CASTER_STRIDE as usize;
                    slots[at..at + std::mem::size_of::<CasterUniform>()].copy_from_slice(bytemuck::bytes_of(&cu));
                }
                // The ground, in the copies of the world this cascade can reach (Natural light).
                if t.ground_casts {
                    let copies = shadows::ground_copies(&copies, &fit, t.world_ft as f32);
                    let cu = CasterUniform { view_proj: fit.view_proj.to_cols_array(), turn: [turn[0], turn[1], 0.0, 0.0], mode: [1, i as u32, 1, t.identity_slot], copies };
                    let at = (SLOT_GROUND + i) * CASTER_STRIDE as usize;
                    slots[at..at + std::mem::size_of::<CasterUniform>()].copy_from_slice(bytemuck::bytes_of(&cu));
                }
            }
            self.queue.write_buffer(&sh.caster_buf, 0, &slots);
            let layer = |i: usize| wgpu::TexelCopyTextureInfo { texture: &sh.map, mip_level: 0, origin: wgpu::Origin3d { x: 0, y: 0, z: i as u32 }, aspect: wgpu::TextureAspect::All };
            let kept = |i: usize| wgpu::TexelCopyTextureInfo { texture: &sh.kept, mip_level: 0, origin: wgpu::Origin3d { x: 0, y: 0, z: i as u32 }, aspect: wgpu::TextureAspect::All };
            let whole = wgpu::Extent3d { width: MAP_SIZE, height: MAP_SIZE, depth_or_array_layers: 1 };
            let depth_pass = |enc: &mut wgpu::CommandEncoder, i: usize, clear: bool| {
                enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("sun shadow cascade"),
                    color_attachments: &[],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &sh.map_layers[i],
                        depth_ops: Some(wgpu::Operations { load: if clear { wgpu::LoadOp::Clear(1.0) } else { wgpu::LoadOp::Load }, store: wgpu::StoreOp::Store }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: timer.and_then(|t| t.begin(crate::timing::SHADOWS)),
                    occlusion_query_set: None,
                    multiview_mask: None,
                })
                .forget_lifetime()
            };
            for (i, plan) in plans.iter().enumerate().filter(|(_, p)| p.draw) {
                if plan.rebuild {
                    // What never moves, drawn afresh and kept.
                    {
                        let mut pass = depth_pass(&mut encoder, i, true);
                        pass.execute_bundles(std::iter::once(&sh.bundles[i].0));
                        stats.draw_calls += sh.bundles[i].1;
                        // Community Patch 4's trees and grass that cast (vegetation.rs `draw_shadow`).
                        if let Some(v) = &t.vegetation {
                            stats.draw_calls += v.draw_shadow(&mut pass, &sh.static_group, ((SLOT_STATIC + i) as u64 * CASTER_STRIDE) as u32, &t.arrays, &t.vertices, &t.indices);
                        }
                    }
                    encoder.copy_texture_to_texture(layer(i), kept(i), whole);
                } else {
                    // What moved, as drawn last time, put back from the kept copy.
                    match frames.cascades.cascades[i].drawn.take() {
                        None => encoder.copy_texture_to_texture(kept(i), layer(i), whole),
                        Some(patches) if !patches.is_empty() => {
                            let mut pass = depth_pass(&mut encoder, i, false);
                            pass.set_pipeline(&self.pipelines.shadow_restore);
                            pass.set_bind_group(0, &sh.restore_group, &[(i as u64 * CASTER_STRIDE) as u32]);
                            for [x0, y0, x1, y1] in patches {
                                pass.set_scissor_rect(x0, y0, x1 - x0, y1 - y0);
                                pass.draw(0..3, 0..1);
                                stats.draw_calls += 1;
                            }
                        }
                        Some(_) => {}
                    }
                }
                // What moves, over it, where its shadow can fall in this cascade's band.
                let (shown, patches) = frames.cascades.overlay(i, &movers, eye, fwd, far);
                frames.cascades.cascades[i].drawn = if shown.is_empty() { Some(Vec::new()) } else { shadows::patches_to_restore(patches) };
                if shown.is_empty() {
                    continue;
                }
                let mut pass = depth_pass(&mut encoder, i, false);
                pass.set_vertex_buffer(0, t.vertices.slice(..));
                pass.set_index_buffer(t.indices.slice(..), wgpu::IndexFormat::Uint32);
                let mut dented_casts = (0u32, 0u64);
                let mut draw = |pass: &mut wgpu::RenderPass, dr: &Draw, slot: u32| {
                    pass.set_pipeline(&self.pipelines.shadow_casters[dr.key.double_sided as usize]);
                    pass.set_bind_group(1, &t.arrays[dr.array], &[]);
                    pass.draw_indexed(dr.first_index..dr.first_index + dr.index_count, dr.base_vertex, slot..slot + 1);
                    stats.draw_calls += 1;
                    stats.triangles += (dr.index_count / 3) as u64;
                };
                let trucks_shown: Vec<u32> = shown.iter().filter_map(|&k| truck_slots.get(k).copied()).collect();
                if !trucks_shown.is_empty() {
                    pass.set_bind_group(0, &sh.truck_group, &[((SLOT_TRUCKS + i) as u64 * CASTER_STRIDE) as u32]);
                    let dented = |slot: u32| dented_bodies.iter().any(|b| b.0 == slot);
                    for (dr, slot) in &truck_draws {
                        // A truck's instances run from its body's for TRUCK_SLOTS; a dented body casts below.
                        if !dented(*slot) && trucks_shown.iter().any(|b| (*b..*b + TRUCK_SLOTS as u32).contains(slot)) {
                            draw(&mut pass, dr, *slot);
                        }
                    }
                    // A dented body casts its shadow as it now is (three.js draws the shadow from the mesh's own
                    // positions, which `dent` moved).
                    for &(slot, index, model) in dented_bodies.iter().filter(|b| trucks_shown.contains(&b.0)) {
                        let (Some((_, buf)), Some(m)) = (self.truck_parts.dented.get(&index), t.trucks.get(model)) else { continue };
                        pass.set_vertex_buffer(0, buf.slice(..));
                        for dr in &m.body {
                            pass.set_pipeline(&self.pipelines.shadow_casters[dr.key.double_sided as usize]);
                            pass.set_bind_group(1, &t.arrays[dr.array], &[]);
                            pass.draw_indexed(dr.first_index..dr.first_index + dr.index_count, 0, slot..slot + 1);
                            dented_casts.0 += 1;
                            dented_casts.1 += (dr.index_count / 3) as u64;
                        }
                        pass.set_vertex_buffer(0, t.vertices.slice(..));
                    }
                }
                let loose_shown: Vec<(u32, usize)> = shown.iter().filter_map(|&k| k.checked_sub(truck_slots.len()).and_then(|j| loose_now.get(j).copied())).collect();
                if !loose_shown.is_empty() {
                    pass.set_bind_group(0, &sh.static_group, &[((SLOT_LOOSE + i) as u64 * CASTER_STRIDE) as u32]);
                    for (slot, object) in loose_shown {
                        for dr in t.object_draws.get(object).map(|o| o.0.as_slice()).unwrap_or(&[]) {
                            draw(&mut pass, dr, slot);
                        }
                    }
                }
                stats.draw_calls += dented_casts.0;
                stats.triangles += dented_casts.1;
            }
        }
        // The rear-view mirror's picture (race.js `renderMirror`, render/cockpit3d.js `drawMirror`): the scene again from
        // its camera, into its own picture, which the HUD shows (`hud::MIRROR_IMAGE`). The view's uniform is the
        // mirror's for its pass and the frame's after it (copied in between, in the encoder's order).
        if let (Some(m), Some((me, mf, mview, mproj)), true) = (mirror, mirror_view, mirror_draws) {
            let (format, samples) = (self.pipelines.set.key.format, self.pipelines.set.key.samples);
            // With "Rich particles" its depth is read by the particles drawn in it.
            let readable = self.particles.is_some() || traced_lamps;
            if self.mirror.as_ref().is_none_or(|t| t.size != m.size || t.format != format || t.samples != samples || t.readable != readable) {
                let target = MirrorTarget::with_depth(&self.device, format, samples, m.size, readable);
                self.hud.set_native(&self.device, crate::hud::MIRROR_IMAGE, &target.shown, [m.size[0] as usize, m.size[1] as usize]);
                self.mirror = Some(target);
            }
            // The mirror's picture is a target of its own, which three.js does not tone map: no curve in it.
            let mu = ViewUniform {
                view_proj: (mproj * mview).to_cols_array(),
                eye: [me.x, me.y, me.z, 0.0],
                forward: [mf.x, mf.y, mf.z, 0.0],
                sun_light: [u.sun_light[0], u.sun_light[1], u.sun_light[2], 0.0],
                // Its beams are aimed at the race camera's eye: they do not stop at its depth.
                lamps_air: [0.0, u.lamps_air[1], u.lamps_air[2], u.lamps_air[3]],
                ..u
            };
            self.queue.write_buffer(&self.view_buffer, 0, bytemuck::bytes_of(&mu));
            self.queue.write_buffer(&self.view_staging, 0, bytemuck::bytes_of(&u));
            if let (Some(t), Some(mt)) = (&self.track, &self.mirror) {
                let sampled = mt.samples > 1;
                // The game's own effects are in the mirror's picture as in the scene (race.js draws the one scene
                // again), between the world and the lamps.
                let mirror_fx = self.classic.as_ref().filter(|c| c.any());
                // And the rich particles, as the scene has them (race.js `renderMirror` draws the one scene again).
                let mirror_particles = self.particles.as_ref().filter(|p| p.any());
                let lamps = !mirror_glow.is_empty() || shaft_count > 0 || mirror_fx.is_some() || mirror_particles.is_some();
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("mirror"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &mt.view,
                        depth_slice: None,
                        resolve_target: (sampled && !lamps).then_some(&mt.shown),
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color { r: fog_c[0] as f64, g: fog_c[1] as f64, b: fog_c[2] as f64, a: 1.0 }),
                            store: if sampled && !lamps { wgpu::StoreOp::Discard } else { wgpu::StoreOp::Store },
                        },
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &mt.depth,
                        depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: if lamps { wgpu::StoreOp::Store } else { wgpu::StoreOp::Discard } }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: timer.and_then(|t| t.begin(crate::timing::MIRROR)),
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                // The cab is not in its own mirror's picture: the view back from the eye would be its back wall.
                let w = WorldDraw {
                    pipelines: &self.pipelines,
                    t,
                    parts: &self.truck_parts,
                    sky_mesh: &self.sky_mesh,
                    truck_draws: &truck_draws,
                    dented_bodies: &dented_bodies,
                    ribbon_draws: &ribbon_draws,
                    cockpit_draws: if m.hide_cockpit { &[] } else { &cockpit_draws },
                    copies: &copies,
                    backdrops: f.backdrops,
                    drag_beams: f.race.drag_beams,
                    water: t.water.as_ref(),
                    weather: f.light.weather,
                    precipitation: t.weather.precipitation.as_ref().filter(|_| f.layer.is_none()),
                    // The mirror draws the fields with its world; the frame's go after the lamps.
                    fields_in_world: true,
                    fade_from: (t.weather.atmosphere.uniform.s[7][3] > 0.5).then(|| (me, t.weather.atmosphere.uniform.s[1][0], t.world_ft as f32)),
                    // Not in the weathers that show fog alone, but with the fog as a volume, which veils it, in every
                    // weather (weather-scene.js `skyShown`).
                    sky_weather: !omc_rules::weather::weather_look(f.light.weather).no_sky || t.weather.atmosphere.on,
                    flare: t.weather.flare.as_ref().filter(|_| f.layer.is_none()),
                    truck_reflections: true,
                    occlusion: None,
                    ssr: self.ssr.as_ref().map(|s| s.disabled_group()),
                    real_sky: self.real_sky.as_ref().filter(|_| f.layer.is_none()).map(|r| (r, false)),
                };
                draw_world(&w, &mut pass, &mut stats);
                // The ruts in the mirror too, after what is seen through (tire-tracks.js `TRACK_ORDER`).
                if let Some(r) = self.ruts.as_ref() {
                    let (triangles, draws) = r.draw(&mut pass, &t.static_group);
                    stats.triangles += triangles;
                    stats.draw_calls += draws;
                }
                // What the extension mode draws, in the mirror as race.js `renderMirror` draws the one scene again.
                if let Some(x) = self.extension.as_ref() {
                    draw_extension(x, t, &ghost_draws, &mut pass, &mut stats);
                }
                drop(pass);
                let glow_follows = (!mirror_glow.is_empty() && self.glow.is_some()) || shaft_count > 0;
                if let Some(p) = mirror_particles {
                    let resolve = (sampled && !glow_follows).then_some(&mt.shown_gamma);
                    stats.draw_calls += p.draw_mirror(&self.device, &self.queue, &mut encoder, (mview, mproj), mt.size, &mt.gamma, resolve, &mt.depth, &t.static_group);
                }
                if let Some(c) = mirror_fx {
                    let resolve = (sampled && !glow_follows).then_some(&mt.shown_gamma);
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("mirror classic effects"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &mt.gamma,
                            depth_slice: None,
                            resolve_target: resolve,
                            ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: if resolve.is_some() { wgpu::StoreOp::Discard } else { wgpu::StoreOp::Store } },
                        })],
                        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment { view: &mt.depth, depth_ops: None, stencil_ops: None }),
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                    stats.draw_calls += c.draw(&mut pass, &t.static_group);
                }
                if glow_follows {
                    let target = GlowTarget { view: &mt.gamma, resolve: sampled.then_some(&mt.shown_gamma), depth: &mt.depth, keep_depth: false };
                    let shafts = self.shafts.as_ref().map(|b| (&b.0, shaft_count, mapped_beams));
                    let beam_depth = (self.pipelines.set.shaft_depth && mt.readable).then(|| beam_depth_group(&self.device, &self.pipelines, &mt.depth));
                    draw_glow(&mut encoder, target, &self.pipelines, t, self.glow.as_ref().map(|g| &g.0), shafts, beam_depth.as_ref(), &mirror_glow, None, &mut stats);
                }
            }
            encoder.copy_buffer_to_buffer(&self.view_staging, 0, &self.view_buffer, 0, std::mem::size_of::<ViewUniform>() as u64);
        } else {
            self.queue.write_buffer(&self.view_buffer, 0, bytemuck::bytes_of(&u));
        }
        if let Some((mvp, me, mf)) = water_mirror_view {
            let wu = ViewUniform {
                view_proj: mvp.to_cols_array(),
                eye: [me.x, me.y, me.z, 0.0],
                forward: [mf.x, mf.y, mf.z, 0.0],
                sun_light: [u.sun_light[0], u.sun_light[1], u.sun_light[2], 0.0],
                // Its beams are aimed at the race camera's eye: they do not stop at its depth.
                lamps_air: [0.0, u.lamps_air[1], u.lamps_air[2], u.lamps_air[3]],
                ..u
            };
            if let (Some(t), Some((mt, buf))) = (&self.track, &self.water_mirror) {
                self.queue.write_buffer(buf, 0, bytemuck::bytes_of(&wu));
                self.queue.write_buffer(&self.view_staging, 0, bytemuck::bytes_of(&u));
                encoder.copy_buffer_to_buffer(buf, 0, &self.view_buffer, 0, std::mem::size_of::<ViewUniform>() as u64);
                {
                    let sampled = mt.samples > 1;
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("water mirror"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &mt.view,
                            depth_slice: None,
                            resolve_target: sampled.then_some(&mt.shown),
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(wgpu::Color { r: fog_c[0] as f64, g: fog_c[1] as f64, b: fog_c[2] as f64, a: 1.0 }),
                                store: if sampled { wgpu::StoreOp::Discard } else { wgpu::StoreOp::Store },
                            },
                        })],
                        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                            view: &mt.depth,
                            depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }),
                            stencil_ops: None,
                        }),
                        timestamp_writes: timer.and_then(|t| t.begin(crate::timing::WATER)),
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                    let w = WorldDraw {
                        pipelines: &self.pipelines,
                        t,
                        parts: &self.truck_parts,
                        sky_mesh: &self.sky_mesh,
                        truck_draws: &truck_draws,
                        dented_bodies: &dented_bodies,
                        ribbon_draws: &ribbon_draws,
                        cockpit_draws: &cockpit_draws,
                        copies: &copies,
                        backdrops: f.backdrops,
                        drag_beams: f.race.drag_beams,
                        water: None,
                        weather: f.light.weather,
                        precipitation: None,
                        fields_in_world: true,
                        fade_from: None,
                        sky_weather: !omc_rules::weather::weather_look(f.light.weather).no_sky || t.weather.atmosphere.on,
                        flare: None,
                        truck_reflections: false,
                        occlusion: None,
                        ssr: self.ssr.as_ref().map(|s| s.disabled_group()),
                        real_sky: self.real_sky.as_ref().filter(|_| f.layer.is_none()).map(|r| (r, false)),
                    };
                    draw_world(&w, &mut pass, &mut stats);
                }
                encoder.copy_buffer_to_buffer(&self.view_staging, 0, &self.view_buffer, 0, std::mem::size_of::<ViewUniform>() as u64);
            }
        }
        // The 2D layer's backdrop under the world (sprites.rs), which then draws inside its viewport.
        let size2d = [self.config.width, self.config.height];
        let (under, over) = match f.layer {
            Some(l) => self.sprites.prepare(&self.device, &self.queue, l, size2d),
            None => (Vec::new(), Vec::new()),
        };
        if let Some(l) = f.layer {
            let [r, g, b] = l.clear.map(|v| srgb_to_linear(v as f32 / 255.0) as f64);
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("2d under"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a: 1.0 }), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            stats.draw_calls += self.sprites.draw(&mut pass, &under, size2d);
        }
        // The world's picture: straight onto the window, or into the chain's own picture (`post`). The menus' 2D layer
        // always draws straight.
        let post_on = self.post.is_some() && f.layer.is_none();
        let out_size = [self.config.width, self.config.height];
        let scene_sz = crate::post::scene_size(out_size, self.visuals.render_scale);
        let mut taa_frame = None;
        if let Some(p) = self.post.as_mut().filter(|_| post_on) {
            // The glow is worked out by the screen's points (lens.js `glowSize`): the display's, at most 2, times the
            // picture size (full display scale when TAAU upscales before the lens).
            let dense = if p.chain.taau { self.scale.min(2.0).max(1.0) } else { (self.scale.min(2.0) * self.visuals.render_scale).max(1.0) };
            p.prepare(&self.device, &self.queue, scene_sz, out_size, dense);
            if p.chain.taa {
                taa_frame = Some(p.taa.settle(drawn_proj, view, proj));
            }
        }
        if let Some(ssr) = self.ssr.as_mut().filter(|_| post_on) {
            ssr.prepare(&self.device, scene_sz);
            ssr.begin_frame(&self.queue, view);
        }
        let post = self.post.as_ref().filter(|_| post_on);
        let lamps_lit = ((!main_glow.is_empty() && self.glow.is_some()) || shaft_count > 0) && self.track.is_some();
        // "Rich particles" (renderer_particles): drawn after the lamps, on the same picture and depth, where any are up.
        let particles_on = f.layer.is_none() && self.track.is_some() && self.particles.as_ref().is_some_and(|p| p.any());
        // Or the game's own, with it off (`classic_effects`): the same place, a pass of their own.
        let particles_on = particles_on || (f.layer.is_none() && self.track.is_some() && self.classic.as_ref().is_some_and(|c| c.any()));
        // And the water's spray and rings of the base look (water_sprites.rs), in that pass.
        let water_sprites = f.layer.is_none() && self.track.as_ref().and_then(|t| t.water.as_ref()).is_some_and(|w| w.sprites_any());
        let particles_on = particles_on || water_sprites;
        // The rain's and snow's fields after them (precipitation.js `renderOrder` 4), the last on that picture.
        let precip_after = f.layer.is_none() && self.track.as_ref().is_some_and(|t| t.weather.precipitation.as_ref().is_some_and(|p| p.falls()));
        let after_lamps = particles_on || precip_after;
        let (world_at, glow_at, depth_view) = match post {
            Some(p) => {
                let (w, g) = p.attachments(&target, &hud_target, lamps_lit || after_lamps);
                (w, g, p.depth())
            }
            None => (crate::post::Attach { view: &target, resolve: None }, crate::post::Attach { view: &hud_target, resolve: None }, &self.depth),
        };
        // The depth is read after the pass by the lamps, particles, TAA/TAAU, GTAO, and SSR.
        let keep_depth = lamps_lit || after_lamps || post.is_some_and(|p| p.chain.taa || p.chain.gtao || p.chain.ssr);
        // The fog along every way from the eye, worked out just before the world is drawn (fog-state.js `prepare`).
        if let (Some(t), None) = (&self.track, f.layer) {
            stats.draw_calls += t.weather.atmosphere.dispatch(&mut encoder, timer);
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("world"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: world_at.view,
                    depth_slice: None,
                    resolve_target: world_at.resolve,
                    // The background is the fog's colour (race.js: `scene.background`).
                    ops: wgpu::Operations {
                        load: if f.layer.is_some() {
                            wgpu::LoadOp::Load
                        } else {
                            wgpu::LoadOp::Clear(wgpu::Color { r: fog_c[0] as f64, g: fog_c[1] as f64, b: fog_c[2] as f64, a: 1.0 })
                        },
                        store: if world_at.resolve.is_some() { wgpu::StoreOp::Discard } else { wgpu::StoreOp::Store },
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth_view,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: if keep_depth { wgpu::StoreOp::Store } else { wgpu::StoreOp::Discard } }),
                    stencil_ops: None,
                }),
                timestamp_writes: timer.and_then(|t| t.begin(crate::timing::WORLD)),
                // Skip hidden scenery's boxes are counted in the race camera's pass (occlusion.rs).
                occlusion_query_set: self.track.as_ref().and_then(|t| t.occlusion.as_ref()).zip(asking).map(|((o, _, _), a)| o.query_set(a)),
                multiview_mask: None,
            });
            if let Some(vp) = f.layer.and_then(|l| l.world_viewport) {
                if let Some([x, y, w, h]) = crate::sprites::clip_rect(vp, size2d) {
                    pass.set_viewport(x as f32, y as f32, w as f32, h as f32, 0.0, 1.0);
                    pass.set_scissor_rect(x, y, w, h);
                }
            }
            if let Some(t) = &self.track {
                // The copies of the world out of the race camera's view are not drawn (occlusion.rs `copy_seen`).
                let mut race_copies = copies;
                if let Some((o, _, _)) = t.occlusion.as_ref().filter(|(o, _, _)| o.active && f.layer.is_none()) {
                    for (k, c) in race_copies.iter_mut().enumerate().skip(1) {
                        if !o.copy_seen(k) {
                            c[3] = 0.0;
                        }
                    }
                }
                let w = WorldDraw {
                    pipelines: &self.pipelines,
                    t,
                    parts: &self.truck_parts,
                    sky_mesh: &self.sky_mesh,
                    truck_draws: &truck_draws,
                    dented_bodies: &dented_bodies,
                    ribbon_draws: &ribbon_draws,
                    cockpit_draws: &cockpit_draws,
                    copies: &race_copies,
                    backdrops: f.backdrops,
                    drag_beams: f.race.drag_beams,
                    water: t.water.as_ref(),
                    weather: f.light.weather,
                    precipitation: t.weather.precipitation.as_ref().filter(|_| f.layer.is_none()),
                    fields_in_world: false,
                    fade_from: (t.weather.atmosphere.uniform.s[7][3] > 0.5).then(|| (eye, t.weather.atmosphere.uniform.s[1][0], t.world_ft as f32)),
                    // Not in the weathers that show fog alone, but with the fog as a volume, which veils it, in every
                    // weather (weather-scene.js `skyShown`).
                    sky_weather: !omc_rules::weather::weather_look(f.light.weather).no_sky || t.weather.atmosphere.on,
                    flare: t.weather.flare.as_ref().filter(|_| f.layer.is_none()),
                    truck_reflections: true,
                    occlusion: t.occlusion.as_ref().filter(|(o, _, _)| o.active && f.layer.is_none()).map(|(o, solid, blend)| (o, solid, blend, asking)),
                    ssr: self.ssr.as_ref().map(|s| s.read_group()),
                    real_sky: self.real_sky.as_ref().filter(|_| f.layer.is_none()).map(|r| (r, true)),
                };
                draw_world(&w, &mut pass, &mut stats);
                stats.triangles = stats.triangles.saturating_sub(w.occlusion.map_or(0, |o| o.0.left_triangles));
                // The ruts, after what is seen through (tire-tracks.js `TRACK_ORDER`), with "Rich particles".
                if let Some(r) = self.ruts.as_ref().filter(|_| f.layer.is_none()) {
                    let (triangles, draws) = r.draw(&mut pass, &t.static_group);
                    stats.triangles += triangles;
                    stats.draw_calls += draws;
                }
                // 4x4 Evolution's and MTM1's tire debris (evo-particles.js, mtm1-particles.js), after them.
                if let Some(d) = self.debris.as_ref().filter(|_| f.layer.is_none()) {
                    stats.draw_calls += d.draw(&mut pass, &t.static_group);
                }
                // What the extension mode draws (render/extensions/): its meshes, Time Attack's ghost, the glass and the
                // smoke, and the arrow last, over everything.
                if let Some(x) = self.extension.as_ref().filter(|_| f.layer.is_none()) {
                    draw_extension(x, t, &ghost_draws, &mut pass, &mut stats);
                }
            }
        }
        if let (Some((o, _, _)), Some(a)) = (self.track.as_ref().and_then(|t| t.occlusion.as_ref()), asking) {
            o.resolve(&mut encoder, a);
        }
        if let (Some(t), true) = (&self.track, lamps_lit) {
            // The particles' pass resolves the samples where it follows.
            let target = GlowTarget { view: glow_at.view, resolve: if after_lamps { None } else { glow_at.resolve }, depth: depth_view, keep_depth: after_lamps };
            let shafts = self.shafts.as_ref().map(|b| (&b.0, shaft_count, mapped_beams));
            let beam_depth = (self.pipelines.set.shaft_depth && traced_lamps).then(|| beam_depth_group(&self.device, &self.pipelines, depth_view));
            draw_glow(&mut encoder, target, &self.pipelines, t, self.glow.as_ref().map(|g| &g.0), shafts, beam_depth.as_ref(), &main_glow, timer, &mut stats);
        }
        if let (Some(t), true) = (self.track.as_ref(), particles_on && (self.classic.is_some() || water_sprites)) {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("classic effects"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: glow_at.view,
                    depth_slice: None,
                    resolve_target: if precip_after { None } else { glow_at.resolve },
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: if glow_at.resolve.is_some() && !precip_after { wgpu::StoreOp::Discard } else { wgpu::StoreOp::Store } },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment { view: depth_view, depth_ops: None, stencil_ops: None }),
                timestamp_writes: timer.and_then(|t| t.begin(crate::timing::PARTICLES)),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if let Some(c) = self.classic.as_ref() {
                stats.draw_calls += c.draw(&mut pass, &t.static_group);
            }
            if let (Some(w), true) = (t.water.as_ref(), water_sprites) {
                stats.draw_calls += w.draw_sprites(&mut pass, &t.static_group);
            }
        }
        if let (Some(pp), Some(t), true) = (self.particles.as_mut(), self.track.as_ref(), particles_on) {
            let size = post.map(|p| p.size()).unwrap_or([self.config.width, self.config.height]);
            stats.draw_calls += pp.draw(&self.device, &self.queue, &mut encoder, (view, drawn_proj), size, glow_at.view, if precip_after { None } else { glow_at.resolve }, depth_view, &t.static_group, timer);
        }
        // The rain's and snow's fields, last on the lamps' picture, which their pass resolves.
        if let (Some(t), true) = (self.track.as_ref(), precip_after) {
            if let Some(p) = &t.weather.precipitation {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("rain and snow"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: glow_at.view,
                        depth_slice: None,
                        resolve_target: glow_at.resolve,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: if glow_at.resolve.is_some() { wgpu::StoreOp::Discard } else { wgpu::StoreOp::Store } },
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment { view: depth_view, depth_ops: None, stencil_ops: None }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                p.draw(&mut pass, &t.truck_group, &mut stats, Some(true), false);
            }
        }
        // Per-object dynamic motion vectors for TAAU (drawn after the world pass so `scene_depth` is complete).
        let mut motion_valid = false;
        if let (Some(mp), Some(p), Some(t), Some(tf)) = (self.motion.as_mut().filter(|_| track_motion), post, self.track.as_ref(), taa_frame) {
            if let Some(mv) = p.motion_view() {
                let dented: Vec<(&wgpu::Buffer, u32, u32, u32)> = dented_motion_draws
                    .iter()
                    .filter_map(|&(k_truck, first, count, slot)| Some((&self.truck_parts.dented.get(&k_truck)?.1, first, count, slot)))
                    .collect();
                stats.draw_calls += mp.run(&self.device, &self.queue, &mut encoder, mv, p.depth(), drawn_proj * view, proj * view, tf.prev_view_proj, &t.vertices, &t.indices, &motion_draws, &dented);
                motion_valid = true;
            }
        }
        // Snapshot the resolved scene color and linear depth for next frame's SSR traces.
        if let (Some(ssr), Some(p)) = (self.ssr.as_mut().filter(|_| post_on), post) {
            stats.draw_calls += ssr.capture(&self.device, &self.queue, &mut encoder, p.scene_color_view(), p.depth(), drawn_proj, view, proj);
        }
        // The passes over the finished picture, in order (`post`), into the window.
        if let Some(p) = self.post.as_mut().filter(|_| post_on) {
            let unshifted_clouds = f.layer.is_none() && self.real_sky.as_ref().is_some_and(|r| r.unshifted_clouds());
            p.write(&self.queue, drawn_proj, view, taa_frame, motion_valid, unshifted_clouds);
            let rays = self.track.as_ref().and_then(|t| t.rt_post.as_ref());
            stats.draw_calls += p.run(&mut encoder, &target, &hud_target, timer, rays);
        }
        // The sun's lens flare over the finished frame (sun-flare.js `render`), under the HUD.
        if let (Some(t), None) = (&self.track, f.layer) {
            if let Some(fl) = &t.weather.flare {
                fl.draw_layers(&mut encoder, &hud_target, &t.truck_group, &mut stats);
            }
        }
        // The 2D layer over the world (the menus' widgets and text), under the HUD and the egui panels.
        if !over.is_empty() {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("2d over"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            stats.draw_calls += self.sprites.draw(&mut pass, &over, size2d);
        }
        // The HUD over the picture.
        let (prims, screen) = self.hud.prepare(&self.device, &self.queue, &mut encoder, f.hud, [self.config.width, self.config.height], self.scale);
        {
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("hud"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &hud_target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: timer.and_then(|t| t.begin(crate::timing::HUD)),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let mut pass = pass.forget_lifetime();
            self.hud.draw(&mut pass, &prims, &screen);
            stats.draw_calls += prims.len() as u32;
        }
        let slot = self.timer.as_mut().and_then(|t| t.resolve(&mut encoder));
        let submitted = self.queue.submit(std::iter::once(encoder.finish()));
        if let (Some(t), Some(k)) = (self.timer.as_mut(), slot) {
            t.map(k);
        }
        if let Some(frame) = frame {
            self.queue.present(frame);
        }
        if let (Some((o, _, _)), Some(a)) = (self.track.as_ref().and_then(|t| t.occlusion.as_ref()), asking) {
            o.map(a);
        }
        self.in_flight.push_back(submitted);
        let waited = Instant::now();
        if self.in_flight.len() > MAX_IN_FLIGHT {
            let oldest = self.in_flight.pop_front();
            let _ = self.device.poll(wgpu::PollType::Wait { submission_index: oldest, timeout: Some(std::time::Duration::from_secs(1)) });
        } else {
            let _ = self.device.poll(wgpu::PollType::Poll);
        }
        stats.wait_ms = waited.elapsed().as_secs_f64() * 1e3;
        if let Some(t) = self.timer.as_mut() {
            t.collect();
        }
        if let Some((o, _, _)) = self.track.as_mut().and_then(|t| t.occlusion.as_mut()) {
            o.collect();
        }
        stats.cpu_ms = started.elapsed().as_secs_f64() * 1e3;
        stats
    }

    /// The last frame drawn while the window was hidden (or with `draw_offscreen`), as RGBA8 rows top first (the harness's picture check).
    pub fn read_hidden_frame(&self) -> Option<(u32, u32, Vec<u8>)> {
        let (w, h, _, tex) = self.offscreen.as_ref()?;
        let row = (w * 4).div_ceil(256) * 256;
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("picture read"),
            size: (row * h) as u64,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("picture read") });
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(*h) } },
            wgpu::Extent3d { width: *w, height: *h, depth_or_array_layers: 1 },
        );
        self.queue.submit(std::iter::once(enc.finish()));
        buf.map_async(wgpu::MapMode::Read, .., |_| {});
        self.wait_idle();
        let view = buf.get_mapped_range(..).ok()?;
        let bgra = matches!(self.config.format, wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb);
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..*h {
            let line = &view[(y * row) as usize..(y * row + w * 4) as usize];
            for px in line.as_chunks::<4>().0 {
                out.extend_from_slice(&if bgra { [px[2], px[1], px[0], 255] } else { [px[0], px[1], px[2], 255] });
            }
        }
        Some((*w, *h, out))
    }

    /// Waits for the GPU to finish everything sent (before a held-picture measurement ends, or on exit).
    /// Draws a frame of video over the whole window and presents it (`video`); false when the window shows nothing.
    pub fn render_video(&mut self, f: &crate::video::VideoFrame) -> bool {
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(&self.device, &self.config);
                return false;
            }
            _ => return false,
        };
        let video = self.video.get_or_insert_with(|| crate::video::VideoPass::new(&self.device, self.config.format));
        video.upload(&self.device, &self.queue, f);
        let target = frame.texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("video") });
        video.draw(&self.queue, &mut encoder, &target, (self.config.width, self.config.height));
        self.queue.submit(std::iter::once(encoder.finish()));
        self.queue.present(frame);
        true
    }

    /// Lets the video quad's picture go (the video ended).
    pub fn end_video(&mut self) {
        self.video = None;
    }

    pub fn wait_idle(&self) {
        let _ = self.device.poll(wgpu::PollType::Wait { submission_index: None, timeout: None });
    }
}

/// A flat sky's uniform (`SkyUniform::flat`): on, its ceiling (or hung over the camera), the feet a tile spans.
fn flat_uniform(flat: Option<crate::scene::FlatSky>) -> [f32; 4] {
    match flat {
        Some(f) => [1.0, f.ceiling_ft.map_or(crate::sky::FLAT_SKY_FREE, |c| c - crate::sky::FLAT_SKY_HEIGHT_FT), crate::sky::FLAT_SKY_TILE_FT, 0.0],
        None => [0.0; 4],
    }
}

/// The flat sky's plane in buffers, as the dome's (sky.rs `flat_plane`).
fn sky_plane_mesh(device: &wgpu::Device) -> (wgpu::Buffer, wgpu::Buffer, u32) {
    let (p, uv, index) = crate::sky::flat_plane();
    let verts: Vec<f32> = p.iter().zip(&uv).flat_map(|(p, t)| [p[0], p[1], p[2], t[0], t[1]]).collect();
    (
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("flat sky"), contents: bytemuck::cast_slice(&verts), usage: wgpu::BufferUsages::VERTEX }),
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("flat sky"), contents: bytemuck::cast_slice(&index), usage: wgpu::BufferUsages::INDEX }),
        index.len() as u32,
    )
}

/// What one picture of the world draws (the frame's, the mirror's): the track, the trucks, the 3D cockpit, the lamps.
struct WorldDraw<'a> {
    pipelines: &'a Pipelines,
    t: &'a Track,
    parts: &'a crate::truck_parts::TruckParts,
    sky_mesh: &'a (wgpu::Buffer, wgpu::Buffer, u32),
    truck_draws: &'a [(&'a Draw, u32)],
    dented_bodies: &'a [(u32, usize, usize)],
    ribbon_draws: &'a [(usize, PipeKey, u32, u32, u32)],
    cockpit_draws: &'a [(&'a Draw, u32)],
    copies: &'a [[f32; 4]; 9],
    backdrops: bool,
    drag_beams: bool,
    water: Option<&'a crate::water::Water>,
    weather: i32,
    /// The rain and snow, and the sun's disc (precipitation.rs, sun_flare.rs).
    precipitation: Option<&'a crate::precipitation::Precipitation>,
    /// The rain's and snow's fields are drawn with the world (the mirror's) and not after the lamps.
    fields_in_world: bool,
    /// The eye, where the far fade starts and the world's side, feet, where the world dissolves into the backdrop.
    fade_from: Option<(Vec3, f32, f32)>,
    flare: Option<&'a crate::sun_flare::SunFlare>,
    /// The weather shows the sky.
    sky_weather: bool,
    /// MTM2's truck reflections are drawn (not in the water's mirrored picture).
    truck_reflections: bool,
    /// The race camera's picture with Skip hidden scenery (occlusion.rs): the culled bundles, the chunks left out, and
    /// this frame's boxes asked after the solid scene.
    occlusion: Option<(&'a crate::occlusion::Occlusion, &'a Bundles, &'a Bundles, Option<crate::occlusion::Asking>)>,
    /// Screen-Space Reflections bind group (group 3 for water and rain puddles; disabled group in mirrors and VR).
    ssr: Option<&'a wgpu::BindGroup>,
    /// The realistic sky in the game's dome's place (real_sky.rs), and whether this is the eye's own picture (its own
    /// clouds) or another's (the mirrors', the headset's: the round picture's).
    real_sky: Option<(&'a crate::real_sky::RealSky, bool)>,
}

/// The world into `pass`: the sky and backdrops, the solid world, the trucks and the 3D cockpit, what is seen through,
/// the drag strip's lines.
fn draw_world(w: &WorldDraw, pass: &mut wgpu::RenderPass, stats: &mut FrameStats) {
    let t = w.t;
    let trucks = |pass: &mut wgpu::RenderPass, blended: bool, stats: &mut FrameStats| {
        pass.set_bind_group(0, &t.truck_group, &[]);
        let bind_group2 = |pass: &mut wgpu::RenderPass, key: PipeKey| {
            if key.pbr {
                if let Some(g) = &t.scenery.pbr_group {
                    pass.set_bind_group(2, g, &[]);
                }
            } else if key.cp3 {
                if let Some(g) = &t.scenery.cp3_group {
                    pass.set_bind_group(2, g, &[]);
                }
            }
        };
        pass.set_vertex_buffer(0, t.vertices.slice(..));
        pass.set_index_buffer(t.indices.slice(..), wgpu::IndexFormat::Uint32);
        let mut last: Option<(PipeKey, usize)> = None;
        // A truck's first instance is its body's: only its body is drawn with it.
        let dented = |slot: u32| w.dented_bodies.iter().find(|b| b.0 == slot);
        for (dr, slot) in w.truck_draws.iter().filter(|(dr, _)| dr.key.blended == blended) {
            // A dented body is drawn below, from its own vertices.
            if dented(*slot).is_some() {
                continue;
            }
            if last != Some((dr.key, dr.array)) {
                pass.set_pipeline(w.pipelines.world(false, dr.key));
                pass.set_bind_group(1, &t.arrays[dr.array], &[]);
                bind_group2(pass, dr.key);
                last = Some((dr.key, dr.array));
            }
            pass.draw_indexed(dr.first_index..dr.first_index + dr.index_count, dr.base_vertex, *slot..*slot + 1);
            stats.draw_calls += 1;
            stats.triangles += (dr.index_count / 3) as u64;
        }
        for &(slot, index, model) in w.dented_bodies {
            let (Some((_, buf)), Some(m)) = (w.parts.dented.get(&index), t.trucks.get(model)) else { continue };
            pass.set_vertex_buffer(0, buf.slice(..));
            for dr in m.body.iter().filter(|dr| dr.key.blended == blended) {
                pass.set_pipeline(w.pipelines.world(false, dr.key));
                pass.set_bind_group(1, &t.arrays[dr.array], &[]);
                bind_group2(pass, dr.key);
                pass.draw_indexed(dr.first_index..dr.first_index + dr.index_count, 0, slot..slot + 1);
                stats.draw_calls += 1;
                stats.triangles += (dr.index_count / 3) as u64;
            }
        }
        if !blended && !w.ribbon_draws.is_empty() {
            if let Some((buf, _)) = &w.parts.ribbons {
                pass.set_vertex_buffer(0, buf.slice(..));
                for &(array, key, first, count, slot) in w.ribbon_draws {
                    pass.set_pipeline(w.pipelines.world(false, key));
                    pass.set_bind_group(1, &t.arrays[array], &[]);
                    bind_group2(pass, key);
                    pass.draw(first..first + count, slot..slot + 1);
                    stats.draw_calls += 1;
                    stats.triangles += (count / 3) as u64;
                }
            }
        }
        // The 3D cockpit with the trucks, from the track's vertices.
        if !w.cockpit_draws.is_empty() {
            pass.set_vertex_buffer(0, t.vertices.slice(..));
            for (dr, slot) in w.cockpit_draws.iter().filter(|(dr, _)| dr.key.blended == blended) {
                pass.set_pipeline(w.pipelines.world(false, dr.key));
                pass.set_bind_group(1, &t.arrays[dr.array], &[]);
                bind_group2(pass, dr.key);
                pass.draw_indexed(dr.first_index..dr.first_index + dr.index_count, dr.base_vertex, *slot..*slot + 1);
                stats.draw_calls += 1;
                stats.triangles += (dr.index_count / 3) as u64;
            }
        }
    };
    // Under the water there is no sky (race.js: `sky.visible = weatherScene.skyShown`).
    let sky_shown = !w.water.is_some_and(|x| x.eye_under()) && w.sky_weather;
    let sky = |pass: &mut wgpu::RenderPass, stats: &mut FrameStats| {
        if let (Some((bg, _)), true) = (&t.sky, sky_shown) {
            // The realistic sky draws its own disc of the sun or the moon, and the clouds over it.
            if let Some((r, own)) = w.real_sky {
                stats.triangles += r.draw(pass, &t.truck_group, w.sky_mesh, own);
                stats.draw_calls += 1;
                return;
            }
            pass.set_pipeline(&w.pipelines.set.sky);
            pass.set_bind_group(0, &t.truck_group, &[]);
            pass.set_bind_group(1, bg, &[]);
            // A flat sky's plane in the dome's place (track-scene.js `createFlatSky`).
            let mesh = t.sky_plane.as_ref().unwrap_or(w.sky_mesh);
            pass.set_vertex_buffer(0, mesh.0.slice(..));
            pass.set_index_buffer(mesh.1.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..mesh.2, 0, 0..1);
            stats.draw_calls += 1;
            stats.triangles += (mesh.2 / 3) as u64;
            // The sun's or the moon's disc, after the dome (sun-flare.js `renderOrder` 1).
            if let Some(fl) = w.flare {
                fl.draw_disc(pass, &t.truck_group, stats);
            }
        }
    };
    // The sky first, behind everything, as three.js draws the scene's background (OpenMTM2's dome and flat sky): a
    // part that writes no depth (a Community Patch 3 NOZWRITE material, CTARCADE's tree crowns) then stays drawn over
    // it. Drawn after the solid world, it painted over those parts wherever only sky was behind them.
    sky(pass, stats);
    // The backdrops after it, behind everything (`drawBackdropFirst`), when they are shown.
    let backdrops_first = w.backdrops && !t.backdrops.is_empty();
    if backdrops_first {
        pass.set_bind_group(0, &t.static_group, &[]);
        pass.set_vertex_buffer(0, t.vertices.slice(..));
        pass.set_index_buffer(t.indices.slice(..), wgpu::IndexFormat::Uint32);
        for dr in &t.backdrops {
            pass.set_pipeline(if dr.key.blended { &w.pipelines.set.backdrop_blend } else { &w.pipelines.set.backdrop });
            pass.set_bind_group(1, &t.arrays[dr.array], &[]);
            pass.draw_indexed(dr.first_index..dr.first_index + dr.index_count, dr.base_vertex, t.identity_slot..t.identity_slot + 1);
            stats.draw_calls += 1;
            stats.triangles += (dr.index_count / 3) as u64;
        }
    }
    let shown = |k: usize| k == 0 || w.copies[k][3] != 0.0;
    // A copy that reaches the far fade's start dissolves into the backdrop: its blended copy (`solidWhenNear`).
    let fades = |k: usize| {
        let Some((eye, start, side)) = w.fade_from.filter(|_| !t.fading.is_empty()) else { return false };
        let [x0, z1] = [w.copies[k][0], w.copies[k][1]];
        let far_x = (eye.x - x0).abs().max((eye.x - x0 - side).abs());
        let far_z = (eye.z - z1).abs().max((eye.z - z1 + side).abs());
        far_x.hypot(far_z) >= start
    };
    // With Skip hidden scenery the race camera's own bundles, each placed model drawn as its arguments say (occlusion.rs).
    let solid = w.occlusion.map_or(&t.solid, |o| o.1);
    for b in solid.iter().enumerate().filter(|(k, _)| shown(*k)).map(|(k, b)| if fades(k) { &t.fading[k] } else { b }) {
        pass.execute_bundles(std::iter::once(&b.0));
        stats.draw_calls += b.1;
        stats.triangles += b.2;
    }
    trucks(pass, false, stats);
    // The ground after the rest of what is opaque (track-scene.js `GROUND_ORDER`), so it is not shaded under what stands
    // in front of it (ground.rs).
    if let Some(g) = &t.ground {
        let fade = w.fade_from.filter(|_| !t.fading.is_empty()).map(|(_, start, _)| (start as f64, std::array::from_fn(fades)));
        let hidden = w.occlusion.map(|o| move |c: usize, k: usize| o.0.chunk_hidden(c, k));
        let (calls, triangles) = g.draw(pass, &t.static_group, &t.vertices, &t.indices, w.copies, t.water_bed.as_ref().map(|b| &b.group), w.ssr, fade, hidden.as_ref().map(|h| h as &dyn Fn(usize, usize) -> bool));
        stats.draw_calls += calls;
        stats.triangles += triangles;
    }
    // 4x4 Evolution's trees after the ground (track-scene.js `FOREST_ORDER`), its grass and AI life's birds.
    if let Some(fo) = &t.forest {
        let (calls, triangles) = fo.draw(pass, &t.static_group, &t.arrays, &t.vertices, &t.indices);
        stats.draw_calls += calls;
        stats.triangles += triangles;
    }
    if let Some(g) = &t.evo_grass {
        let (calls, triangles) = g.draw(pass, &t.static_group);
        stats.draw_calls += calls;
        stats.triangles += triangles;
    }
    if let Some(l) = &t.evo_life {
        let (calls, triangles) = l.draw(pass, &t.static_group, &t.arrays, &t.vertices, &t.indices);
        stats.draw_calls += calls;
        stats.triangles += triangles;
    }
    // The pterodactyl (heli.rs), by the birds' morph drawer.
    if let Some((l, _, _)) = t.heli.as_ref().and_then(|h| h.teryl.as_ref()) {
        let (calls, triangles) = l.draw(pass, &t.static_group, &t.arrays, &t.vertices, &t.indices);
        stats.draw_calls += calls;
        stats.triangles += triangles;
    }
    // Community Patch 4's trees and grass after the ground, as the forest (vegetation.js `VEGETATION_ORDER`).
    if let Some(v) = &t.vegetation {
        let (calls, triangles) = v.draw(pass, &t.static_group, &t.arrays, &t.vertices, &t.indices);
        stats.draw_calls += calls;
        stats.triangles += triangles;
    }
    // Once the solid scene is drawn, the boxes asked of the GPU (occlusion.js `ask`, after `GROUND_ORDER`).
    if let Some((o, _, _, Some(a))) = w.occlusion {
        stats.draw_calls += o.ask(pass, &t.static_group, a);
    }
    // The water (water.rs), seen through, before the blended scenery.
    if let Some(water) = w.water {
        let (calls, triangles) = water.draw(pass, &t.static_group, w.ssr, w.weather);
        stats.draw_calls += calls;
        stats.triangles += triangles;
    }
    // Then what is seen through: blended scenery, the trucks' glass.
    let blend = w.occlusion.map_or(&t.blend, |o| o.2);
    for b in blend.iter().enumerate().filter(|(k, b)| shown(*k) && b.1 > 0).map(|(_, b)| b) {
        pass.execute_bundles(std::iter::once(&b.0));
        stats.draw_calls += b.1;
        stats.triangles += b.2;
    }
    trucks(pass, true, stats);
    // MTM2's truck reflections (truck-reflection.js): each body drawn again in CLOUDENV, but not in the weathers without.
    if let (Some(tr), false, true) = (&t.truck_reflection, crate::truck_reflection::NO_TRUCK_REFLECTION.contains(&w.weather), w.truck_reflections) {
        tr.begin(pass, &t.truck_group);
        pass.set_vertex_buffer(0, t.vertices.slice(..));
        pass.set_index_buffer(t.indices.slice(..), wgpu::IndexFormat::Uint32);
        let dented = |slot: u32| w.dented_bodies.iter().any(|b| b.0 == slot);
        for (dr, slot) in w.truck_draws.iter().filter(|(dr, s)| *s % TRUCK_SLOTS as u32 == 0 && !dr.key.additive && !dented(*s)) {
            pass.draw_indexed(dr.first_index..dr.first_index + dr.index_count, dr.base_vertex, *slot..*slot + 1);
            stats.draw_calls += 1;
            stats.triangles += (dr.index_count / 3) as u64;
        }
        for &(slot, index, model) in w.dented_bodies {
            let (Some((_, buf)), Some(m)) = (w.parts.dented.get(&index), t.trucks.get(model)) else { continue };
            pass.set_vertex_buffer(0, buf.slice(..));
            for dr in &m.body {
                pass.draw_indexed(dr.first_index..dr.first_index + dr.index_count, 0, slot..slot + 1);
                stats.draw_calls += 1;
            }
        }
    }
    // The shade under the trucks (ground.rs), after what is seen through (contact-shade.js `renderOrder` 1).
    if let Some(g) = &t.ground {
        let (calls, triangles) = g.draw_contact(pass, &t.static_group);
        stats.draw_calls += calls;
        stats.triangles += triangles;
    }
    // Under the water, the motes and the sun's shafts after what is seen through (underwater.js `renderOrder` 4).
    if let Some(water) = w.water {
        let (calls, triangles) = water.draw_after(pass, &t.static_group);
        stats.draw_calls += calls;
        stats.triangles += triangles;
    }
    // The drag strip's lines (render/drag-beams.js): white bands laid over the ground in each world copy drawn, after
    // what is seen through (`renderOrder` 2), not writing depth.
    if w.drag_beams && !t.drag_beams.is_empty() {
        pass.set_bind_group(0, &t.static_group, &[]);
        pass.set_vertex_buffer(0, t.vertices.slice(..));
        pass.set_index_buffer(t.indices.slice(..), wgpu::IndexFormat::Uint32);
        let n = if t.copies { 9 } else { 1 };
        for dr in &t.drag_beams {
            pass.set_pipeline(w.pipelines.world(t.copies, dr.key));
            pass.set_bind_group(1, &t.arrays[dr.array], &[]);
            for k in (0..n).filter(|&k| k == 0 || w.copies[k][3] != 0.0) {
                let at = k as u32 * t.instance_count + t.identity_slot;
                pass.draw_indexed(dr.first_index..dr.first_index + dr.index_count, dr.base_vertex, at..at + 1);
                stats.draw_calls += 1;
                stats.triangles += (dr.index_count / 3) as u64;
            }
        }
    }
    // GOLD's collision boxes (collision-overlay.js), over the world as it stands.
    if let Some(o) = &t.collision {
        let fill = w.pipelines.world(false, PipeKey { blended: true, double_sided: true, ..Default::default() });
        let (calls, triangles) = o.draw(pass, (&w.pipelines.set.line, fill), &t.static_group, &t.arrays[0], t.identity_slot);
        stats.draw_calls += calls;
        stats.triangles += triangles;
    }
    // Community Patch 4's fog volumes after the water, the falls and what is seen through (fog-volumes.js
    // `FOG_VOLUME_ORDER` 2.5), before the rain and snow.
    if let Some(fv) = &t.fog_volumes {
        let (calls, triangles) = fv.draw(pass, &t.static_group);
        stats.draw_calls += calls;
        stats.triangles += triangles;
    }
    // The rain and snow, after what is seen through (precipitation.js `renderOrder` 4).
    if let Some(p) = w.precipitation {
        p.draw(pass, &t.truck_group, stats, w.fields_in_world.then_some(false), true);
    }
}

/// What the extension mode draws (extensions/gpu.rs), in the world's pass after the tire debris: its meshes, Time
/// Attack's ghost (the trucks' group and art), the glass and the smoke, and the arrow last, over everything.
fn draw_extension(x: &crate::extensions::gpu::ExtensionGpu, t: &Track, ghost_draws: &[(&Draw, u32)], pass: &mut wgpu::RenderPass, stats: &mut FrameStats) {
    stats.draw_calls += x.draw_solid(pass, &t.static_group);
    if x.ghost_pipeline(false).is_some() && !ghost_draws.is_empty() {
        pass.set_blend_constant(wgpu::Color { r: crate::extensions::gpu::GHOST_OPACITY, g: crate::extensions::gpu::GHOST_OPACITY, b: crate::extensions::gpu::GHOST_OPACITY, a: crate::extensions::gpu::GHOST_OPACITY });
        pass.set_bind_group(0, &t.truck_group, &[]);
        pass.set_vertex_buffer(0, t.vertices.slice(..));
        pass.set_index_buffer(t.indices.slice(..), wgpu::IndexFormat::Uint32);
        for (dr, slot) in ghost_draws {
            let Some(p) = x.ghost_pipeline(dr.key.double_sided) else { continue };
            pass.set_pipeline(p);
            pass.set_bind_group(1, &t.arrays[dr.array], &[]);
            pass.draw_indexed(dr.first_index..dr.first_index + dr.index_count, dr.base_vertex, *slot..*slot + 1);
            stats.draw_calls += 1;
            stats.triangles += (dr.index_count / 3) as u64;
        }
    }
    stats.draw_calls += x.draw_blended(pass, &t.static_group);
    stats.draw_calls += x.draw_marker(pass, &t.static_group);
}

/// Where the lamps' light goes: the picture (its view without the sRGB encoding, or the half float one), where its
/// samples resolve to at the end, and the world's depth.
struct GlowTarget<'a> {
    view: &'a wgpu::TextureView,
    resolve: Option<&'a wgpu::TextureView>,
    depth: &'a wgpu::TextureView,
    /// The depth is read after the lamps (the particles).
    keep_depth: bool,
}

/// The lamps' beams, then their lenses (`renderOrder` 1 and 2), light added to the picture in gamma space (glow.wgsl):
/// a pass of its own through the target's view without the sRGB encoding, on the world's depth; through the lens, as
/// light into the half float picture. `shafts`: the beams' vertices, how many, and how many beams have a map this frame
/// (the first; rt.rs `trace_beams`). `beam_depth`: with ray-traced lamp shadows the scene's depth the beams read
/// (`beam_depth_group`), without which they are not drawn; the pass's depth is then only read.
#[allow(clippy::too_many_arguments)]
fn draw_glow(encoder: &mut wgpu::CommandEncoder, target: GlowTarget, pipelines: &Pipelines, t: &Track, buf: Option<&wgpu::Buffer>, shafts: Option<(&wgpu::Buffer, u32, u32)>, beam_depth: Option<&wgpu::BindGroup>, runs: &[crate::glow::GlowRun], timer: Option<&GpuTimer>, stats: &mut FrameStats) {
    let beam_depth = beam_depth.filter(|_| pipelines.set.shaft_depth);
    let shafts = shafts.filter(|s| s.1 > 0 && (beam_depth.is_some() || !pipelines.set.shaft_depth));
    let runs = if buf.is_some() { runs } else { &[] };
    if runs.is_empty() && shafts.is_none() {
        return;
    }
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("lamps"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target.view,
            depth_slice: None,
            resolve_target: target.resolve,
            ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: if target.resolve.is_some() { wgpu::StoreOp::Discard } else { wgpu::StoreOp::Store } },
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: target.depth,
            depth_ops: if beam_depth.is_some() { None } else { Some(wgpu::Operations { load: wgpu::LoadOp::Load, store: if target.keep_depth { wgpu::StoreOp::Store } else { wgpu::StoreOp::Discard } }) },
            stencil_ops: None,
        }),
        timestamp_writes: timer.and_then(|t| t.begin(crate::timing::LAMPS)),
        occlusion_query_set: None,
        multiview_mask: None,
    });
    pass.set_bind_group(0, &t.truck_group, &[]);
    // "Truck lamps"' beams as light in the air first (`renderOrder` 1), then the lenses.
    if let Some((sb, count, mapped)) = shafts {
        pass.set_bind_group(1, &t.arrays[0], &[]);
        if let Some(g) = beam_depth {
            pass.set_bind_group(2, g, &[]);
        }
        pass.set_vertex_buffer(0, sb.slice(..));
        // The beams with a map read it; those past them trace rays (glow.wgsl `RT_BEAM_MAPPED`).
        let split = match &pipelines.set.shaft_mapped {
            Some(p) => {
                let split = (mapped * crate::glow::SHAFT_VERTS as u32).min(count);
                if split > 0 {
                    pass.set_pipeline(p);
                    pass.draw(0..split, 0..1);
                    stats.draw_calls += 1;
                }
                split
            }
            None => 0,
        };
        if split < count {
            pass.set_pipeline(&pipelines.set.shaft);
            pass.draw(split..count, 0..1);
            stats.draw_calls += 1;
        }
        stats.triangles += (count / 3) as u64;
    }
    let Some(buf) = buf.filter(|_| !runs.is_empty()) else { return };
    pass.set_pipeline(&pipelines.set.glow);
    pass.set_vertex_buffer(0, buf.slice(..));
    for r in runs {
        pass.set_bind_group(1, &t.arrays[r.array], &[]);
        pass.draw(r.first..r.first + r.count, 0..1);
        stats.draw_calls += 1;
        stats.triangles += (r.count / 3) as u64;
    }
}

/// The ray-traced lamps' beams' group 2 (glow.wgsl `shaft_depth`): the scene's depth `depth`, readable, with the set's
/// samples.
fn beam_depth_group(d: &wgpu::Device, p: &Pipelines, depth: &wgpu::TextureView) -> wgpu::BindGroup {
    let layout = &p.shaft_depth_layout[(p.set.key.samples > 1) as usize];
    d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("lamp shafts: depth"), layout, entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(depth) }] })
}

/// Two matrices within `MOTION_EPSILON` of each other, entry by entry (sun-shadows.js `truckMoved`).
fn matrices_close(a: &Mat4, b: &Mat4) -> bool {
    a.to_cols_array().iter().zip(b.to_cols_array()).all(|(x, y)| (x - y).abs() <= MOTION_EPSILON)
}

/// Two truck poses within `MOTION_EPSILON` of each other (`truckMoved`).
fn poses_close(a: &TruckPose, b: &TruckPose) -> bool {
    let e = MOTION_EPSILON as f64;
    let close = |x: &[f64], y: &[f64]| x.iter().zip(y).all(|(p, q)| (p - q).abs() <= e);
    let rest = |p: &TruckPose| [p.axles[0].0, p.axles[0].1, p.axles[1].0, p.axles[1].1, p.steer, p.rear_steer];
    close(&a.pos, &b.pos) && close(&a.matrix, &b.matrix) && close(&rest(a), &rest(b)) && close(&a.tire_angles, &b.tire_angles)
}

/// How far a mesh reaches from its origin, feet.
fn mesh_reach(m: &SceneMesh) -> f32 {
    m.positions.as_chunks::<3>().0.iter().map(|p| Vec3::from_array(*p).length()).fold(0.0, f32::max)
}

/// How far a truck reaches from its origin, feet: its body, and each wheel and axle about its hub.
fn truck_reach(t: &TruckModel) -> f32 {
    let hub = |i: usize| Vec3::new(t.hubs[i][0] as f32, t.hubs[i][1] as f32, t.hubs[i][2] as f32).length();
    let wheels = (0..4).map(|i| hub(i) + mesh_reach(&t.wheels[i])).fold(0.0, f32::max);
    let axles = (0..2).map(|k| hub(k * 2) + mesh_reach(&t.axles[k])).fold(0.0, f32::max);
    mesh_reach(&t.body).max(wheels).max(axles)
}

/// A right-handed view looking along `dir` (three.js's camera: -z forward in view space).
pub(crate) fn look_to_rh(eye: Vec3, dir: Vec3, up: Vec3) -> Mat4 {
    let f = dir.normalize();
    let s = f.cross(up).normalize_or(Vec3::X);
    let u = s.cross(f);
    Mat4::from_cols(
        glam::Vec4::new(s.x, u.x, -f.x, 0.0),
        glam::Vec4::new(s.y, u.y, -f.y, 0.0),
        glam::Vec4::new(s.z, u.z, -f.z, 0.0),
        glam::Vec4::new(-s.dot(eye), -u.dot(eye), f.dot(eye), 1.0),
    )
}

/// A right-handed perspective with depth 0 at `near` and 1 at `far` (wgpu's clip space).
pub(crate) fn perspective_rh(fov_y: f32, aspect: f32, near: f32, far: f32) -> Mat4 {
    let h = 1.0 / (0.5 * fov_y).tan();
    let r = far / (near - far);
    Mat4::from_cols(
        glam::Vec4::new(h / aspect, 0.0, 0.0, 0.0),
        glam::Vec4::new(0.0, h, 0.0, 0.0),
        glam::Vec4::new(0.0, 0.0, r, -1.0),
        glam::Vec4::new(0.0, 0.0, r * near, 0.0),
    )
}

/// The target's format without the sRGB encoding: egui draws and blends in gamma space, as a browser composites its
/// page over the canvas (egui-wgpu's preferred `fs_main_gamma_framebuffer`). Through the sRGB view its translucent
/// fills were blended in linear light and a 0.55 black hardly darkened the picture.
fn gamma_format(format: wgpu::TextureFormat) -> wgpu::TextureFormat {
    format.remove_srgb_suffix()
}

/// Frames the CPU may queue ahead of the display. Metal offers 1 or 2 (wgpu-hal sets the CAMetalLayer's
/// maximumDrawableCount to this plus one): 2, its most, keeps a drawable free with V-sync off so a frame never waits for
/// the display to hand one back, and is wgpu's default with V-sync on.
const FRAME_LATENCY: u32 = 2;

/// The present mode for V-sync on (Fifo, which every surface has) or off: Immediate, then Mailbox, where the surface
/// has one (Metal's Immediate is the CAMetalLayer with displaySyncEnabled off), else `AutoNoVsync`, wgpu's own pick.
fn present_mode(modes: &[wgpu::PresentMode], vsync: bool) -> wgpu::PresentMode {
    if vsync {
        return wgpu::PresentMode::Fifo;
    }
    [wgpu::PresentMode::Immediate, wgpu::PresentMode::Mailbox].into_iter().find(|m| modes.contains(m)).unwrap_or(wgpu::PresentMode::AutoNoVsync)
}

fn depth_view(device: &wgpu::Device, w: u32, h: u32) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("depth"),
            size: wgpu::Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        })
        .create_view(&wgpu::TextureViewDescriptor::default())
}

fn buffer(d: &wgpu::Device, label: &str, contents: &[u8], usage: wgpu::BufferUsages, bytes: &mut u64) -> wgpu::Buffer {
    // wgpu refuses an empty buffer; a few bytes stand in.
    let pad = [0u8; 16];
    let contents = if contents.is_empty() { &pad[..] } else { contents };
    *bytes += contents.len() as u64;
    d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents, usage })
}

/// A texture array with its mip chain (box filtered, as `generateMipmaps`); returns its view, its bytes and itself.
pub(crate) fn upload_array(d: &wgpu::Device, q: &wgpu::Queue, a: &TextureArray) -> (wgpu::TextureView, u64, wgpu::Texture) {
    upload_array_with(d, q, a, &|_| false)
}

/// `upload_array`, the layers `cp4(layer)` names with Community Patch 4's mipmaps where they are see-through squares
/// of a power of two (omc-rules `cp4_mips`, shared/cp4-mips.js: each level's alpha the OR of the four texels under it).
pub(crate) fn upload_array_with(d: &wgpu::Device, q: &wgpu::Queue, a: &TextureArray, cp4: &dyn Fn(usize) -> bool) -> (wgpu::TextureView, u64, wgpu::Texture) {
    upload_array_bled(d, q, a, cp4, &|_| false)
}

/// `upload_array_with`, the layers `bleed(layer)` names first given Natural light's clean edges (omc-rules `cutouts`,
/// game/cutouts.js `bleedCutout`: three texels out), as track-scene.js `createModelLibrary` does before `modelTexture`.
fn upload_array_bled(d: &wgpu::Device, q: &wgpu::Queue, a: &TextureArray, cp4: &dyn Fn(usize) -> bool, bleed: &dyn Fn(usize) -> bool) -> (wgpu::TextureView, u64, wgpu::Texture) {
    let (w, h) = (a.width.max(1), a.height.max(1));
    let layers = a.layers.len().max(1) as u32;
    let mips = 32 - w.max(h).leading_zeros();
    let tex = d.create_texture(&wgpu::TextureDescriptor {
        label: Some("art"),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: layers },
        mip_level_count: mips,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let mut bytes = 0u64;
    for (layer, px) in a.layers.iter().enumerate() {
        let bled;
        let px = if bleed(layer) && px.len() as u32 == w * h * 4 {
            let mut copy = px.clone();
            omc_rules::cutouts::bleed_cutout(&mut copy, w, h, CUTOUT_BLEED_PASSES);
            bled = copy;
            &bled
        } else {
            px
        };
        let chain = if cp4(layer) { omc_rules::cp4_mips::cp4_mip_chain(px, w, h) } else { None };
        bytes += match chain {
            Some(levels) => write_levels(q, &tex, layer as u32, w, std::iter::once(px.as_slice()).chain(levels.iter().map(|l| l.as_slice()))),
            None => write_layer(q, &tex, layer as u32, w, h, mips, px),
        };
    }
    (tex.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() }), bytes, tex)
}

/// One layer of an array and its mips; returns the bytes written.
pub(crate) fn write_layer(q: &wgpu::Queue, tex: &wgpu::Texture, layer: u32, w: u32, h: u32, mips: u32, px: &[u8]) -> u64 {
    let mut bytes = 0u64;
    let mut level = if px.len() as u32 == w * h * 4 { px.to_vec() } else { vec![255; (w * h * 4) as usize] };
    let (mut lw, mut lh) = (w, h);
    for mip in 0..mips {
        q.write_texture(
            wgpu::TexelCopyTextureInfo { texture: tex, mip_level: mip, origin: wgpu::Origin3d { x: 0, y: 0, z: layer }, aspect: wgpu::TextureAspect::All },
            &level,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(lw * 4), rows_per_image: Some(lh) },
            wgpu::Extent3d { width: lw, height: lh, depth_or_array_layers: 1 },
        );
        bytes += level.len() as u64;
        if mip + 1 < mips {
            let (nw, nh) = ((lw / 2).max(1), (lh / 2).max(1));
            level = downsample(&level, lw, lh, nw, nh);
            (lw, lh) = (nw, nh);
        }
    }
    bytes
}

/// A square layer's levels as given, each half the last from `side`; returns the bytes written.
fn write_levels<'a>(q: &wgpu::Queue, tex: &wgpu::Texture, layer: u32, side: u32, levels: impl Iterator<Item = &'a [u8]>) -> u64 {
    let mut bytes = 0u64;
    for (mip, level) in levels.enumerate() {
        let s = (side >> mip).max(1);
        q.write_texture(
            wgpu::TexelCopyTextureInfo { texture: tex, mip_level: mip as u32, origin: wgpu::Origin3d { x: 0, y: 0, z: layer }, aspect: wgpu::TextureAspect::All },
            level,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(s * 4), rows_per_image: Some(s) },
            wgpu::Extent3d { width: s, height: s, depth_or_array_layers: 1 },
        );
        bytes += level.len() as u64;
    }
    bytes
}

fn downsample(src: &[u8], w: u32, h: u32, nw: u32, nh: u32) -> Vec<u8> {
    let mut out = vec![0u8; (nw * nh * 4) as usize];
    for y in 0..nh {
        for x in 0..nw {
            for k in 0..4 {
                let mut s = 0u32;
                let mut n = 0u32;
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let (sx, sy) = ((x * 2 + dx).min(w - 1), (y * 2 + dy).min(h - 1));
                    s += src[((sy * w + sx) * 4 + k) as usize] as u32;
                    n += 1;
                }
                out[((y * nw + x) * 4 + k) as usize] = (s / n) as u8;
            }
        }
    }
    out
}

/// All meshes' vertices and indices, in two buffers.
#[derive(Default)]
struct Geometry {
    vertices: Vec<Vertex>,
    indices: Vec<u32>,
    /// The parts added now that cut out are drawn with alpha to coverage (`PipeKey::coverage`): set round the placed
    /// models while Natural light is on under MSAA.
    coverage: bool,
    /// The rare keys the parts added take (`PipeKey::rare`).
    rare: std::collections::BTreeSet<PipeKey>,
    /// Deduplicated PBR materials uploaded to group 2 (`pbr_materials`).
    pbr_materials: Vec<PbrMatGpu>,
}

impl Geometry {
    fn register_pbr(&mut self, p: &crate::scene::PbrMaterial) -> u32 {
        let gpu = pbr_mat_gpu(p);
        if let Some(pos) = self.pbr_materials.iter().position(|x| *x == gpu) {
            return pos as u32;
        }
        let idx = self.pbr_materials.len() as u32;
        self.pbr_materials.push(gpu);
        idx
    }
}

/// Community Patch 3's shading packed for world.wgsl's `CP3` variant. The first word: the normal map's layer (bits 0
/// to 7) and whether there is one (8), the occlusion's layer (9 to 16) and whether there is one (17), the specular (18
/// and 19: none, black, Community Patch 3's shine, three.js's default), the shininess (20 to 27, a whole number). The
/// second: the reflectivity in 255ths (0 to 7), the Fresnel bias in 255ths (8 to 15) and strength in 32nds (16 to 23),
/// the normal scale in 16ths (24 to 30), the Fresnel's opening of a blended face's alpha (31).
fn cp3_words(c: &crate::scene::Cp3) -> [u32; 2] {
    let q = |v: f32, k: f32, max: u32| ((v * k).round().max(0.0) as u32).min(max);
    let spec = match c.specular {
        crate::scene::Specular::None => 0,
        crate::scene::Specular::Black => 1,
        crate::scene::Specular::Shine => 2,
        crate::scene::Specular::Glass => 3,
    };
    let (bias, strength) = c.fresnel.unwrap_or((0.0, 0.0));
    [
        c.normal_layer.map_or(0, |l| (l & 0xff) | 1 << 8) | c.ao_layer.map_or(0, |l| ((l & 0xff) << 9) | 1 << 17) | (spec << 18) | (q(c.shininess, 1.0, 255) << 20),
        q(c.reflectivity, 255.0, 255) | (q(bias, 255.0, 255) << 8) | (q(strength, 32.0, 255) << 16) | (q(c.normal_scale, 16.0, 127) << 24) | ((c.fresnel_alpha as u32) << 31),
    ]
}

/// A vertex of a part drawn with `mat`: its colour (the vertex colour times the material's), its layer, lamp, cut-out,
/// lighting and texture cycle packed in `flags`.
pub(crate) fn material_vertex(mat: &Material, pos: [f32; 3], uv: [f32; 2], normal: Option<[f32; 3]>, vc: [u8; 4]) -> Vertex {
    let color = std::array::from_fn(|k| ((vc[k] as u32 * mat.color[k] as u32) / 255) as u8);
    // A layer is under 256 (track_scene.rs `MAX_LAYERS`): bits 8 to 15 hold the alpha test and the emissive light.
    let layer = mat.texture.map(|t| t.layer).unwrap_or(0) & 0xff;
    let lamp = match mat.lamp {
        None => 0,
        Some(StartLamp::Red) => 1,
        Some(StartLamp::Green) => 2,
    };
    let (lit, smooth) = match mat.lighting {
        Lighting::Unlit => (0, 0),
        Lighting::Flat => (1, 0),
        Lighting::Smooth => (1, normal.is_some() as u32),
    };
    let frames = (mat.frames.max(1) as u32).min(31);
    Vertex {
        pos,
        uv,
        color,
        ext: mat.cp3.map(|c| cp3_words(&c)).unwrap_or([0; 2]),
        flags: layer | ((mat.alpha_ref.min(15) as u32) << 8) | ((mat.emissive.min(15) as u32) << 12) | (lamp << 16) | ((mat.cutout as u32) << 18) | (lit << 19) | (smooth << 20) | (frames << 21) | ((mat.weather_shade as u32) << 26) | ((mat.translucency.min(16) as u32) << 27),
        normal: normal.unwrap_or([0.0, 1.0, 0.0]),
    }
}

impl Geometry {
    /// Adds a mesh; returns a draw a part (the white array for parts with no texture is 0, the set's arrays from 1).
    fn add(&mut self, m: &SceneMesh) -> Vec<Draw> {
        let n = m.vertex_count();
        let base_vertex = self.vertices.len() as i32;
        let first = self.indices.len() as u32;
        // Each vertex takes its part's material (a vertex shared by two parts takes the last).
        let mut material = vec![Material::default(); n];
        let mut pbr_ids: Vec<Option<u32>> = vec![None; n];
        for p in &m.parts {
            let pbr_id = p.material.pbr.as_ref().map(|pm| self.register_pbr(pm));
            for &i in &m.indices[p.first_index as usize..(p.first_index + p.index_count) as usize] {
                if let Some(slot) = material.get_mut(i as usize) {
                    *slot = p.material;
                    pbr_ids[i as usize] = pbr_id;
                }
            }
        }
        for (i, mat) in material.iter().enumerate() {
            let vc = if m.colors.len() >= (i + 1) * 4 { [m.colors[i * 4], m.colors[i * 4 + 1], m.colors[i * 4 + 2], m.colors[i * 4 + 3]] } else { [255; 4] };
            let uv = if m.uvs.len() >= (i + 1) * 2 { [m.uvs[i * 2], m.uvs[i * 2 + 1]] } else { [0.0, 0.0] };
            let normal = (m.normals.len() >= (i + 1) * 3).then(|| [m.normals[i * 3], m.normals[i * 3 + 1], m.normals[i * 3 + 2]]);
            let mut v = material_vertex(mat, [m.positions[i * 3], m.positions[i * 3 + 1], m.positions[i * 3 + 2]], uv, normal, vc);
            if let Some(id) = pbr_ids[i] {
                v.ext = [id, 0];
            }
            self.vertices.push(v);
        }
        self.indices.extend_from_slice(&m.indices);
        // Neighbouring parts with one texture array and one pipeline are one draw: each vertex carries its own layer,
        // lamp and cut-out, so nothing else tells them apart.
        let mut out: Vec<Draw> = Vec::new();
        for p in m.parts.iter().filter(|p| p.index_count > 0) {
            let is_pbr = p.material.pbr.is_some();
            let d = Draw {
                array: p.material.texture.map(|t| t.array as usize + 1).unwrap_or(0),
                key: PipeKey {
                    double_sided: p.material.double_sided,
                    blended: p.material.blended,
                    bias: p.material.depth_bias,
                    coverage: self.coverage && p.material.cutout,
                    additive: p.material.additive,
                    zflip: p.material.writes_depth() == p.material.blended,
                    cp3: !is_pbr && p.material.cp3.is_some(),
                    pbr: is_pbr,
                },
                first_index: first + p.first_index,
                index_count: p.index_count,
                base_vertex,
            };
            if d.key.rare() {
                self.rare.insert(d.key);
            }
            match out.last_mut() {
                Some(l) if l.array == d.array && l.key == d.key && l.first_index + l.index_count == d.first_index => l.index_count += d.index_count,
                _ => out.push(d),
            }
        }
        out
    }
}

/// The chain of passes and the world's pipelines `visuals` ask for in a window configured so.
fn set_key(config: &wgpu::SurfaceConfiguration, counts: &[(wgpu::TextureFormat, wgpu::TextureFormatFeatureFlags); 2], visuals: &RenderVisuals) -> (crate::post::Chain, SetKey) {
    let size = crate::post::scene_size([config.width, config.height], visuals.render_scale);
    let supported = |f: wgpu::TextureFormat, n: u32| counts.iter().any(|(g, flags)| *g == f && flags.sample_count_supported(n));
    let chain = crate::post::Chain::new(visuals, size, supported, config.format);
    let key = SetKey { format: chain.scene_format(config.format), samples: chain.samples, defines: visuals.defines() };
    (chain, key)
}

/// `traces`: the view's group has the rays' bindings (rt.rs `layout_entries`), as a device that traces rays binds them.
fn build_pipelines(d: &wgpu::Device, shaders: &mut Shaders, key: SetKey, traces: bool) -> Result<Pipelines, RenderError> {
    let shadow = shaders.module(d, SHADOW, &[]).map_err(RenderError::Shader)?;
    let shadow_restore = shaders.module(d, SHADOW_RESTORE, &[]).map_err(RenderError::Shader)?;
    let vf = wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT;
    let view_layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("view"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: vf,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None },
                count: None,
            },
            // The sun's shadow cascades and their compared sampler.
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Depth, view_dimension: wgpu::TextureViewDimension::D2Array, multisampled: false },
                count: None,
            },
            wgpu::BindGroupLayoutEntry { binding: 3, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison), count: None },
        ]
        .into_iter()
        // The fog as a volume (atmosphere.rs): its state, noises, floor and the fog along every way.
        .chain(crate::atmosphere::layout_entries())
        // The scene the rays see (rt.rs), on a device that traces them.
        .chain(if traces { crate::rt::layout_entries(wgpu::ShaderStages::FRAGMENT).into_iter().chain(crate::rt::beam_layout_entries(wgpu::ShaderStages::FRAGMENT)).collect() } else { Vec::new() })
        .collect::<Vec<_>>(),
    });
    let caster_uniform = wgpu::BindingType::Buffer {
        ty: wgpu::BufferBindingType::Uniform,
        has_dynamic_offset: true,
        min_binding_size: std::num::NonZeroU64::new(std::mem::size_of::<CasterUniform>() as u64),
    };
    let caster_layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("shadow casters"),
        entries: &[
            wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::VERTEX, ty: caster_uniform, count: None },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None },
                count: None,
            },
        ],
    });
    let restore_layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("shadow restore"),
        entries: &[
            wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::FRAGMENT, ty: caster_uniform, count: None },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Depth, view_dimension: wgpu::TextureViewDimension::D2Array, multisampled: false },
                count: None,
            },
        ],
    });
    let tex_entries = |sky: bool| {
        let mut e = vec![
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2Array,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry { binding: 1, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
        ];
        if sky {
            e.push(wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: vf,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                count: None,
            });
        }
        e
    };
    let art_layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("art"), entries: &tex_entries(false) });
    let sky_layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("sky"), entries: &tex_entries(true) });
    let world_layout = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("world"), bind_group_layouts: &[Some(&view_layout), Some(&art_layout)], immediate_size: 0 });
    // Community Patch 3's group: the sky its reflective materials mirror (track-scene.js `setReflectionSky`).
    let cp3_layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("cp3"),
        entries: &[
            wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2Array, multisampled: false }, count: None },
            wgpu::BindGroupLayoutEntry { binding: 1, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
        ],
    });
    let cp3_pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("world, cp3"), bind_group_layouts: &[Some(&view_layout), Some(&art_layout), Some(&cp3_layout)], immediate_size: 0 });
    // The ray-traced lamps' beams: the scene's depth third (glow.wgsl `shaft_depth`), single sampled and multisampled.
    let shaft_depth_layout = [false, true].map(|multisampled| {
        d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("lamp shafts: depth"),
            entries: &[wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Depth, view_dimension: wgpu::TextureViewDimension::D2, multisampled }, count: None }],
        })
    });
    let shaft_pl = [0, 1].map(|i| d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("lamp shafts"), bind_group_layouts: &[Some(&view_layout), Some(&art_layout), Some(&shaft_depth_layout[i])], immediate_size: 0 }));
    // PBR material layers' group: sky IBL texture, sampler, and PBR material table storage buffer.
    let pbr_layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("pbr"),
        entries: &[
            wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2Array, multisampled: false }, count: None },
            wgpu::BindGroupLayoutEntry { binding: 1, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            wgpu::BindGroupLayoutEntry { binding: 2, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None }, count: None },
        ],
    });
    let pbr_pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("world, pbr"), bind_group_layouts: &[Some(&view_layout), Some(&art_layout), Some(&pbr_layout)], immediate_size: 0 });
    let sky_pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("sky"), bind_group_layouts: &[Some(&view_layout), Some(&sky_layout)], immediate_size: 0 });
    let line_pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("line"), bind_group_layouts: &[Some(&view_layout)], immediate_size: 0 });
    let caster_pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("shadow casters"), bind_group_layouts: &[Some(&caster_layout), Some(&art_layout)], immediate_size: 0 });
    let restore_pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("shadow restore"), bind_group_layouts: &[Some(&restore_layout)], immediate_size: 0 });

    let world_vb = [Some(wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<Vertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &VERTEX_ATTRS })];
    let tl = wgpu::PrimitiveTopology::TriangleList;
    let less = wgpu::CompareFunction::Less;
    // Depth only. A caster is drawn on the side it is drawn on in the picture (`shadowSide = side`); the bias is the
    // reader's (view.wgsl `sun_shadow`), as three.js's.
    let depth_only = |label: &str, layout: &wgpu::PipelineLayout, module: &wgpu::ShaderModule, vb: &[Option<wgpu::VertexBufferLayout>], cull: Option<wgpu::Face>, cmp: wgpu::CompareFunction| {
        d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(layout),
            vertex: wgpu::VertexState { module, entry_point: Some("vs_main"), compilation_options: Default::default(), buffers: vb },
            primitive: wgpu::PrimitiveState { topology: tl, front_face: wgpu::FrontFace::Ccw, cull_mode: cull, ..Default::default() },
            depth_stencil: Some(wgpu::DepthStencilState { format: DEPTH, depth_write_enabled: Some(true), depth_compare: Some(cmp), stencil: Default::default(), bias: Default::default() }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState { module, entry_point: Some("fs_main"), compilation_options: Default::default(), targets: &[] }),
            multiview_mask: None,
            cache: crate::pipeline_cache::get(d),
        })
    };
    let shadow_casters = [
        depth_only("shadow casters", &caster_pl, &shadow, &world_vb, Some(wgpu::Face::Back), less),
        depth_only("shadow casters, double-sided", &caster_pl, &shadow, &world_vb, None, less),
    ];
    // The ground is one sheet with nothing under it, drawn into the shadow maps from behind (three.js's way with a
    // one-sided surface): a slope in the sun never shades itself.
    let ground_caster = depth_only("shadow casters, the ground", &caster_pl, &shadow, &world_vb, Some(wgpu::Face::Front), less);
    let shadow_restore = depth_only("shadow restore", &restore_pl, &shadow_restore, &[], None, wgpu::CompareFunction::Always);
    let set = build_world_set_with(d, shaders, (&world_layout, &sky_pl, &line_pl, &shaft_pl), key)?;
    Ok(Pipelines {
        set,
        needed: Default::default(),
        spare: Vec::new(),
        shadow_casters,
        ground_caster,
        shadow_restore,
        caster_layout,
        restore_layout,
        view_layout,
        art_layout,
        sky_layout,
        world_layout,
        cp3_pl,
        cp3_layout,
        shaft_pl,
        shaft_depth_layout,
        pbr_pl,
        pbr_layout,
        sky_pl,
        line_pl,
    })
}

/// The world's opaque scenery drawn blended, so the far fade dissolves it into the drawn backdrop (atmosphere.js
/// `fadesToBackdrop`: source alpha, one less source alpha, the picture's alpha kept; FADE_SOLID's alpha the fog's cover),
/// by key, for the copies' shader (`copies`) or the one drawn once. Built as a track loads where it is needed.
fn fade_pipelines(d: &wgpu::Device, shaders: &mut Shaders, layouts: &WorldLayouts, key: &SetKey, copies: bool, rare: &std::collections::BTreeSet<(bool, PipeKey)>) -> Result<HashMap<PipeKey, wgpu::RenderPipeline>, String> {
    // A model's clean-edged cut-out keeps its edge while it fades (atmosphere.js `fadesToBackdrop` changes the blending of
    // the same material, its `alphaToCoverage` kept): the CLEAN_EDGES variant, with coverage under MSAA.
    let clean_edges = key.defines.contains(&"NATURAL_LIGHT");
    let mut keys: Vec<PipeKey> = Vec::new();
    for coverage in [false, true].into_iter().filter(|&c| !c || clean_edges) {
        for double_sided in [false, true] {
            for bias in [false, true] {
                keys.push(PipeKey { double_sided, bias, coverage, ..Default::default() });
            }
        }
    }
    // The track's rare opaque keys fade too (atmosphere.js changes the blending of whatever material is opaque).
    keys.extend(rare.iter().filter(|(c, k)| *c == copies && !k.blended).map(|(_, k)| *k));
    let mut modules: HashMap<(bool, bool, bool), wgpu::ShaderModule> = HashMap::new();
    let mut out = HashMap::new();
    for pk in keys {
        let m = (pk.coverage, pk.cp3, pk.pbr);
        if let std::collections::hash_map::Entry::Vacant(e) = modules.entry(m) {
            e.insert(shaders.module(d, WORLD, &world_defines(key, copies, pk.coverage, pk.cp3, pk.pbr, true))?);
        }
        out.insert(pk, world_pipeline(d, layouts, &modules[&m], key, pk, true));
    }
    Ok(out)
}

const VERTEX_ATTRS: [wgpu::VertexAttribute; 6] = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Unorm8x4, 3 => Uint32, 4 => Float32x3, 5 => Uint32x2];

/// The world's vertices' layout, for the pipelines of the parts that draw them (ground.rs).
pub(crate) fn world_vertex_layout() -> wgpu::VertexBufferLayout<'static> {
    wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<Vertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &VERTEX_ATTRS }
}

/// The pipelines with the pools being built for a weather change (`Renderer::prepare_weather_change`).
struct LitPending {
    visuals: RenderVisuals,
    world: std::thread::JoinHandle<Result<Option<WorldSet>, String>>,
    ground: Option<crate::ground::PendingGround>,
}

/// The static scenery's draws (each with its first instance slot and count) and the debug lines, which the world's
/// bundles record: one solid and one blended bundle a copy of the world, and with the dissolve the solid ones again,
/// faded.
struct Scenery {
    statics: Vec<(Draw, u32, u32)>,
    /// Community Patch 3's group, bound for the draws with its shading (`PipeKey::cp3`).
    cp3_group: Option<wgpu::BindGroup>,
    /// Physically based material layers' group, bound for draws with `PipeKey::pbr`.
    pbr_group: Option<wgpu::BindGroup>,
    lines: Option<(wgpu::Buffer, u32)>,
    instance_count: u32,
    copies: bool,
    dissolve: bool,
}

type Bundles = Vec<(wgpu::RenderBundle, u32, u64)>;

impl Scenery {
    /// One copy's bundle, solid or blended, with `set`'s pipelines (`fading` the faded ones); with `args` (Skip hidden
    /// scenery, occlusion.rs) each draw is indirect, its arguments in `args` at copy `copy`'s row of the statics.
    #[allow(clippy::too_many_arguments)]
    fn record_one(&self, d: &wgpu::Device, set: &WorldSet, group: &wgpu::BindGroup, (vertices, indices): (&wgpu::Buffer, &wgpu::Buffer), arrays: &[wgpu::BindGroup], blended: bool, copy: u32, fading: Option<&HashMap<PipeKey, wgpu::RenderPipeline>>, args: Option<&wgpu::Buffer>) -> (wgpu::RenderBundle, u32, u64) {
        let mut enc = d.create_render_bundle_encoder(&wgpu::RenderBundleEncoderDescriptor {
            label: Some(if blended { "blended scenery" } else { "static scenery" }),
            color_formats: &[Some(set.key.format)],
            depth_stencil: Some(wgpu::RenderBundleDepthStencil { format: DEPTH, depth_read_only: false, stencil_read_only: true }),
            sample_count: set.key.samples,
            multiview: None,
        });
        enc.set_bind_group(0, group, &[]);
        enc.set_vertex_buffer(0, vertices.slice(..));
        enc.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
        let (mut draws, mut triangles) = (0u32, 0u64);
        let mut last: Option<(PipeKey, usize)> = None;
        let row = copy as u64 * self.statics.len() as u64;
        for (k, (dr, base, count)) in self.statics.iter().enumerate().filter(|(_, (dr, _, _))| dr.key.blended == blended) {
            if last != Some((dr.key, dr.array)) {
                enc.set_pipeline(fading.and_then(|f| f.get(&dr.key).or_else(|| f.get(&PipeKey { coverage: false, ..dr.key }))).unwrap_or_else(|| set.world(self.copies, dr.key)));
                enc.set_bind_group(1, &arrays[dr.array], &[]);
                if let (true, Some(g)) = (dr.key.pbr, self.pbr_group.as_ref()) {
                    enc.set_bind_group(2, g, &[]);
                } else if let (true, Some(g)) = (dr.key.cp3, self.cp3_group.as_ref()) {
                    enc.set_bind_group(2, g, &[]);
                }
                last = Some((dr.key, dr.array));
            }
            match args {
                Some(a) => enc.draw_indexed_indirect(a, (row + k as u64) * 20),
                None => {
                    let at = copy * self.instance_count + base;
                    enc.draw_indexed(dr.first_index..dr.first_index + dr.index_count, dr.base_vertex, at..at + count);
                }
            }
            draws += 1;
            triangles += (dr.index_count / 3) as u64 * *count as u64;
        }
        if let (false, 0, Some((lb, n))) = (blended, copy, &self.lines) {
            enc.set_pipeline(&set.line);
            enc.set_vertex_buffer(0, lb.slice(..));
            enc.draw(0..*n, 0..1);
            draws += 1;
        }
        (enc.finish(&wgpu::RenderBundleDescriptor { label: None }), draws, triangles)
    }

    /// The bundles with `set`'s pipelines (`fade` the faded ones, with the dissolve): solid, blended, faded.
    fn record(&self, d: &wgpu::Device, set: &WorldSet, group: &wgpu::BindGroup, buffers: (&wgpu::Buffer, &wgpu::Buffer), arrays: &[wgpu::BindGroup], fade: Option<&HashMap<PipeKey, wgpu::RenderPipeline>>) -> (Bundles, Bundles, Bundles) {
        let record = |blended: bool, copy: u32, fading: Option<&HashMap<PipeKey, wgpu::RenderPipeline>>| self.record_one(d, set, group, buffers, arrays, blended, copy, fading, None);
        let n_copies = if self.copies { 9 } else { 1 };
        let solid = (0..n_copies).map(|k| record(false, k, None)).collect();
        let blend = (0..n_copies).map(|k| record(true, k, None)).collect();
        let fading = fade.map(|f| (0..n_copies).map(|k| record(false, k, Some(f))).collect()).unwrap_or_default();
        (solid, blend, fading)
    }

    /// The race camera's bundles with Skip hidden scenery (occlusion.rs): solid and blended, every draw indirect from
    /// `args`.
    fn record_culled(&self, d: &wgpu::Device, set: &WorldSet, group: &wgpu::BindGroup, buffers: (&wgpu::Buffer, &wgpu::Buffer), arrays: &[wgpu::BindGroup], args: &wgpu::Buffer) -> (Bundles, Bundles) {
        let n_copies = if self.copies { 9 } else { 1 };
        let solid = (0..n_copies).map(|k| self.record_one(d, set, group, buffers, arrays, false, k, None, Some(args))).collect();
        let blend = (0..n_copies).map(|k| self.record_one(d, set, group, buffers, arrays, true, k, None, Some(args))).collect();
        (solid, blend)
    }
}

/// What the weather's and the water's parts of a race are made from: owned handles and the scene, so they are built on
/// threads while the rest of the track loads (`build_parts`).
struct PartsInput<'a> {
    d: wgpu::Device,
    q: wgpu::Queue,
    view_layout: wgpu::BindGroupLayout,
    key: SetKey,
    visuals: RenderVisuals,
    /// The window's format (the flare goes over the finished frame).
    screen: wgpu::TextureFormat,
    scene: &'a TrackScene,
    trucks: &'a [TruckModel],
    cloud: Option<wgpu::TextureView>,
    sky_view: Option<wgpu::TextureView>,
}

/// A race's weather and water: the fog's volume, the rain and snow, the sun's flare, the water, MTM2's truck
/// reflections.
struct Parts {
    atmosphere: crate::atmosphere::Atmosphere,
    precipitation: Option<crate::precipitation::Precipitation>,
    flare: Option<crate::sun_flare::SunFlare>,
    water: Option<crate::water::Water>,
    truck_reflection: Option<crate::truck_reflection::TruckReflection>,
}

/// Traces a part's time when dropped (`shader::trace`).
struct Done(&'static str, std::time::Instant);

impl Drop for Done {
    fn drop(&mut self) {
        crate::shader::trace(self.0, self.1);
    }
}

/// Builds `Parts`, each on a thread of its own (the rain's ground map is the water's, so the water follows it).
fn build_parts(i: &PartsInput) -> Parts {
    let (d, q, scene) = (&i.d, &i.q, i.scene);
    let shaders = || Shaders::new().expect("the shared shader modules compose");
    // The weather (Volumetric weather, docs/VISUALS.md "Weather"): the fog's state and noises in the view's group
    // (bindings 8 to 14), the rain and snow, the sun's disc and flare in the enhanced look.
    let on = i.visuals.weather_level > 0;
    let amount = omc_rules::visuals::FOG_AMOUNTS[i.visuals.weather_level.min(3) as usize];
    let (format, samples) = (i.key.format, i.key.samples);
    let target = crate::water::Target { format, samples };
    std::thread::scope(|s| {
        let atmosphere = s.spawn(|| {
            let since = std::time::Instant::now();
            let _done = Done("atmosphere", since);
            let mut sh = shaders();
            // The fog's banks are the cloud noise the ground reads too (noise-textures.js `SHARED_NOISE_GLSL`): one texture.
            let cloud = i.cloud.as_ref().filter(|_| on);
            crate::atmosphere::Atmosphere::new(d, q, &mut sh, scene, on, amount, cloud).unwrap_or_else(|e| {
                eprintln!("shader: {e}");
                crate::atmosphere::Atmosphere::new(d, q, &mut sh, scene, false, 0.0, None).expect("the weather's bindings")
            })
        });
        let flare = s.spawn(|| {
            let _done = Done("flare", std::time::Instant::now());
            scene.weather.flare.as_ref().and_then(|art| {
                crate::sun_flare::SunFlare::new(d, q, &mut shaders(), art, &i.view_layout, (format, samples), gamma_format(i.screen))
                    .map_err(|e| eprintln!("shader: {e}"))
                    .ok()
            })
        });
        let truck_reflection = s.spawn(|| {
            scene.truck_env.as_ref().filter(|_| i.visuals.truck_reflections).and_then(|env| {
                crate::truck_reflection::TruckReflection::new(d, q, &mut shaders(), env, &i.view_layout, target, &i.key.defines)
                    .map_err(|e| eprintln!("truck reflection: {e}"))
                    .ok()
            })
        });
        let since = std::time::Instant::now();
        let mut sh = shaders();
        // The fields go on the lamps' picture after them: the window's without the sRGB encoding, or the lens's.
        let after = if format.is_srgb() { gamma_format(format) } else { format };
        let floor = scene.water.as_ref().and_then(|w| w.level_ft);
        let precipitation = crate::precipitation::Precipitation::new(d, q, &mut sh, &scene.weather, on, format, after, samples, &i.view_layout, floor, omc_rules::atmosphere::precipitation_of(i.visuals.weather).is_some()).map_err(|e| eprintln!("shader: {e}")).ok();
        // "Reflective water" reads the sky's art and cap and the ground's own colour (water-surface.js, `meanTone`).
        let ground_tone = scene
            .ground_art
            .and_then(|t| scene.textures.arrays.get(t.array as usize).and_then(|a| a.layers.get(t.layer as usize)))
            .map(|px| omc_rules::lighting::mean_tone(Some(px)))
            .unwrap_or(omc_rules::lighting::DEFAULT_GROUND)
            .map(|v| v as f32);
        let surface = i.visuals.on.water.then(|| crate::water_surface::SurfaceInputs {
            sky: i.sky_view.as_ref(),
            sky_cap: scene.sky.as_ref().map(|s| s.cap_color.map(|c| srgb_to_linear(c as f32 / 255.0))).unwrap_or([0.0; 3]),
            // The ground map the weather's part carries (render/scenery.js builds one for the water and the weather).
            ground: scene.weather.ground_map.as_ref().filter(|g| g.side > 0 && g.heights.len() == (g.side * g.side) as usize).map(|g| (g.side as usize, g.heights.as_slice())),
            reference_ft: scene.weather.ground_map.as_ref().map(|g| g.reference_ft).or(scene.water.as_ref().and_then(|w| w.level_ft)).unwrap_or(0.0),
            // One ground map: the weather's where it made one (precipitation.rs, with the volume on).
            shared_ground: precipitation.as_ref().and_then(|p| p.ground_view.as_ref()),
            detail: scene.water.as_ref().and_then(|w| w.detail.as_ref()),
            cloud: i.cloud.as_ref(),
            ground_tone,
            land_tones: scene.water.as_ref().and_then(|w| w.land_tones.as_deref()),
            wraps: !scene.single_copy,
            ssr: i.visuals.ssr,
        });
        // A level with no water still has the ripples' field for its puddles ("Rain puddles").
        let no_water = crate::water::WaterScene::default();
        crate::shader::trace("precipitation", since);
        let since = std::time::Instant::now();
        let puddles = scene.ground_weather.puddles.as_ref().filter(|_| i.visuals.on.puddles).map(|(s, p)| (*s, p.as_slice()));
        let water = match crate::water::Water::new(d, q, &mut sh, scene.water.as_ref().unwrap_or(&no_water), scene.world_ft, i.trucks, &i.view_layout, target, &i.key.defines, surface.as_ref(), puddles, i.visuals.on.particles, i.sky_view.as_ref().map(|v| (v, scene.sky.as_ref().map(|s| s.cap_color.map(|c| srgb_to_linear(c as f32 / 255.0))).unwrap_or([0.0; 3])))) {
            Ok(w) => w,
            Err(e) => {
                eprintln!("water: {e}");
                None
            }
        };
        crate::shader::trace("water", since);
        fn join<T>(e: Box<dyn std::any::Any + Send>) -> T {
            std::panic::resume_unwind(e)
        }
        Parts {
            atmosphere: atmosphere.join().unwrap_or_else(join),
            precipitation,
            flare: flare.join().unwrap_or_else(join),
            water,
            truck_reflection: truck_reflection.join().unwrap_or_else(join),
        }
    })
}

fn build_world_set(d: &wgpu::Device, shaders: &mut Shaders, p: &Pipelines, key: SetKey) -> Result<WorldSet, RenderError> {
    build_world_set_with(d, shaders, (&p.world_layout, &p.sky_pl, &p.line_pl, &p.shaft_pl), key)
}

/// The world's pipeline layouts a set is built with: the world's, the sky's, the lines', the ray-traced lamps' beams'
/// (single sampled, multisampled).
type SetLayouts<'a> = (&'a wgpu::PipelineLayout, &'a wgpu::PipelineLayout, &'a wgpu::PipelineLayout, &'a [wgpu::PipelineLayout; 2]);

/// The world's pipelines for `key` (its colour format, samples and switches).
fn build_world_set_with(d: &wgpu::Device, shaders: &mut Shaders, layouts: SetLayouts<'_>, key: SetKey) -> Result<WorldSet, RenderError> {
    let since = std::time::Instant::now();
    let what = format!("world {key:?}");
    let set = build_world_set_inner(d, shaders, layouts, key);
    crate::shader::trace(&what, since);
    set
}

/// three.js's `AdditiveBlending` (`blendFunc(SRC_ALPHA, ONE)`): what MRGL_MATERIAL's ADDITIVE draws with.
pub(crate) const ADDITIVE: wgpu::BlendState = wgpu::BlendState {
    color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::SrcAlpha, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
    alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::SrcAlpha, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
};

/// The world's pipeline layouts: plain, Community Patch 3's (`PipeKey::cp3`), and PBR material layers (`PipeKey::pbr`).
struct WorldLayouts<'a> {
    plain: &'a wgpu::PipelineLayout,
    cp3: &'a wgpu::PipelineLayout,
    pbr: &'a wgpu::PipelineLayout,
}

/// The defines of world.wgsl for a pipeline of the set `key`: in the world's copies or once (Glossy paint only once, the
/// trucks'), Natural light's clean edges (`coverage`), Community Patch 3's shading (`cp3`), PBR material layers (`pbr`),
/// and the far fade (`fade`).
fn world_defines(key: &SetKey, copies: bool, coverage: bool, cp3: bool, pbr: bool, fade: bool) -> Vec<&'static str> {
    let mut defs: Vec<&'static str> = Vec::new();
    if copies {
        defs.push("WORLD_COPIES");
    }
    if fade {
        defs.push("FADE_SOLID");
    }
    defs.extend(key.defines.iter().copied().filter(|d| (!copies && !fade && !pbr) || *d != "GLOSS"));
    if coverage && key.defines.contains(&"NATURAL_LIGHT") {
        defs.push("CLEAN_EDGES");
    }
    if pbr {
        defs.push("PBR");
    } else if cp3 {
        defs.push("CP3");
    }
    defs
}

/// A world pipeline (world.wgsl) for `pk` in the set `key`. A blended part leaves the depth to what is solid, as glass
/// does (`depthWrite: !mesh.blended`), unless its MRGL_MATERIAL says otherwise (`zflip`); an additive one adds its light
/// (three.js `AdditiveBlending`: `blendFunc(SRC_ALPHA, ONE)`), solid or not (track-scene.js `modelMaterial`).
/// `fade`: an opaque key's pipeline drawn blended so the far fade dissolves it into the backdrop (`fade_pipelines`).
fn world_pipeline(d: &wgpu::Device, layouts: &WorldLayouts, module: &wgpu::ShaderModule, key: &SetKey, pk: PipeKey, fade: bool) -> wgpu::RenderPipeline {
    let add = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::SrcAlpha, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add };
    let over = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::SrcAlpha, dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha, operation: wgpu::BlendOperation::Add };
    let keep = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add };
    let blend = if fade {
        Some(wgpu::BlendState { color: if pk.additive { add } else { over }, alpha: keep })
    } else if pk.additive {
        Some(ADDITIVE)
    } else {
        pk.blended.then_some(wgpu::BlendState::ALPHA_BLENDING)
    };
    let layout = if pk.pbr {
        layouts.pbr
    } else if pk.cp3 {
        layouts.cp3
    } else {
        layouts.plain
    };
    let world_vb = [Some(wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<Vertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &VERTEX_ATTRS })];
    d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(if fade { "world, fading to the backdrop" } else { "world" }),
        layout: Some(layout),
        vertex: wgpu::VertexState { module, entry_point: Some("vs_main"), compilation_options: Default::default(), buffers: &world_vb },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: if pk.double_sided { None } else { Some(wgpu::Face::Back) },
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH,
            depth_write_enabled: Some(pk.blended == pk.zflip),
            depth_compare: Some(if pk.blended { wgpu::CompareFunction::LessEqual } else { wgpu::CompareFunction::Less }),
            stencil: Default::default(),
            // Toward the eye, as three.js's polygonOffsetUnits -2 (the road over the ground it lies on).
            bias: if pk.bias { wgpu::DepthBiasState { constant: -2, slope_scale: -1.0, clamp: 0.0 } } else { Default::default() },
        }),
        // The edge spread over the samples only where there are several (WebGL's SAMPLE_ALPHA_TO_COVERAGE).
        multisample: wgpu::MultisampleState { count: key.samples, alpha_to_coverage_enabled: pk.coverage && key.samples > 1, ..Default::default() },
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some("fs_main"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState { format: key.format, blend, write_mask: wgpu::ColorWrites::ALL })],
        }),
        multiview_mask: None,
        cache: crate::pipeline_cache::get(d),
    })
}

fn build_world_set_inner(d: &wgpu::Device, shaders: &mut Shaders, (world_layout, sky_pl, line_pl, shaft_pls): SetLayouts<'_>, key: SetKey) -> Result<WorldSet, RenderError> {
    // Glossy paint is the trucks' alone, and they are drawn once (not in the world's copies): the scenery's shaders
    // leave its lines out, and its varyings with them.
    let defs = |extra: &[&'static str], gloss: bool| -> Vec<&'static str> { extra.iter().copied().chain(key.defines.iter().copied().filter(|d| gloss || *d != "GLOSS")).collect() };
    let world_copies = shaders.module(d, WORLD, &defs(&["WORLD_COPIES"], false)).map_err(RenderError::Shader)?;
    let world_once = shaders.module(d, WORLD, &defs(&[], true)).map_err(RenderError::Shader)?;
    // Natural light's clean edges (track-scene.js `createModelLibrary` `cleanEdges`: `alphaToCoverage` on a world model's
    // cut-out, three.js's ALPHA_TO_COVERAGE define whatever the picture's samples): their own variants of the shader,
    // the other cut-outs (a truck's parts, the ground's) keeping the plain alpha test.
    let clean_edges = key.defines.contains(&"NATURAL_LIGHT");
    let mut clean = |extra: &[&'static str], gloss: bool| -> Result<Option<wgpu::ShaderModule>, RenderError> {
        if !clean_edges {
            return Ok(None);
        }
        let with: Vec<&'static str> = extra.iter().copied().chain(["CLEAN_EDGES"]).collect();
        shaders.module(d, WORLD, &defs(&with, gloss)).map(Some).map_err(RenderError::Shader)
    };
    let (clean_copies, clean_once) = (clean(&["WORLD_COPIES"], false)?, clean(&[], true)?);
    let backdrop = shaders.module(d, WORLD, &defs(&["BACKDROP"], false)).map_err(RenderError::Shader)?;
    // The sky and the lamps take the fog as a volume where it is on (`veilSky`, `fogDims`).
    let volumetric: Vec<&'static str> = key.defines.iter().copied().filter(|d| *d == "VOLUMETRIC").collect();
    let sky = shaders.module(d, SKY, &volumetric).map_err(RenderError::Shader)?;
    let line = shaders.module(d, LINE, &volumetric).map_err(RenderError::Shader)?;
    // A half float picture takes the lamps' light as light; an encoded one in gamma space.
    let hdr = !key.format.is_srgb();
    // The ray-traced lamps cut the beams where something stands in their light (glow.wgsl `fs_shaft`).
    let traced_lamps = key.defines.iter().copied().filter(|d| *d == "RT_LAMP_SHADOWS");
    let glow_defs: Vec<&'static str> = (if hdr { vec!["LINEAR_OUT"] } else { vec![] }).into_iter().chain(volumetric.iter().copied()).chain(traced_lamps).collect();
    // Then the beams read the scene's depth, multisampled with the scene (glow.wgsl `shaft_depth`).
    let shaft_depth = glow_defs.contains(&"RT_LAMP_SHADOWS");
    let glow_defs: Vec<&'static str> = glow_defs.into_iter().chain((shaft_depth && key.samples > 1).then_some("SHAFT_DEPTH_MS")).collect();
    let shaft_layout = if shaft_depth { &shaft_pls[(key.samples > 1) as usize] } else { world_layout };
    let glow = shaders.module(d, GLOW, &glow_defs).map_err(RenderError::Shader)?;
    let glow_mapped = if glow_defs.contains(&"RT_LAMP_SHADOWS") {
        let with: Vec<&'static str> = glow_defs.iter().copied().chain(["RT_BEAM_MAPPED"]).collect();
        Some(shaders.module(d, GLOW, &with).map_err(RenderError::Shader)?)
    } else {
        None
    };
    let format = key.format;
    let multisample = wgpu::MultisampleState { count: key.samples, ..Default::default() };
    let world_vb = [Some(wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<Vertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &VERTEX_ATTRS })];
    let sky_attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2];
    let sky_vb = [Some(wgpu::VertexBufferLayout { array_stride: 20, step_mode: wgpu::VertexStepMode::Vertex, attributes: &sky_attrs })];
    let line_attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Unorm8x4];
    let line_vb = [Some(wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<LineVertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &line_attrs })];
    let make = |label: &str,
                layout: &wgpu::PipelineLayout,
                module: &wgpu::ShaderModule,
                vb: &[Option<wgpu::VertexBufferLayout>],
                topology: wgpu::PrimitiveTopology,
                cull: Option<wgpu::Face>,
                blend: bool,
                depth_write: bool,
                cmp: wgpu::CompareFunction,
                bias: bool,
                coverage: bool| {
        let targets = [Some(wgpu::ColorTargetState {
            format,
            blend: blend.then_some(wgpu::BlendState::ALPHA_BLENDING),
            write_mask: wgpu::ColorWrites::ALL,
        })];
        d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(layout),
            vertex: wgpu::VertexState { module, entry_point: Some("vs_main"), compilation_options: Default::default(), buffers: vb },
            primitive: wgpu::PrimitiveState { topology, front_face: wgpu::FrontFace::Ccw, cull_mode: cull, ..Default::default() },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(depth_write),
                depth_compare: Some(cmp),
                stencil: Default::default(),
                // Toward the eye, as three.js's polygonOffsetUnits -2 (the road over the ground it lies on).
                bias: if bias { wgpu::DepthBiasState { constant: -2, slope_scale: -1.0, clamp: 0.0 } } else { Default::default() },
            }),
            // The edge spread over the samples only where there are several (WebGL's SAMPLE_ALPHA_TO_COVERAGE).
            multisample: wgpu::MultisampleState { alpha_to_coverage_enabled: coverage && key.samples > 1, ..multisample },
            fragment: Some(wgpu::FragmentState { module, entry_point: Some("fs_main"), compilation_options: Default::default(), targets: &targets }),
            multiview_mask: None,
            cache: crate::pipeline_cache::get(d),
        })
    };
    let tl = wgpu::PrimitiveTopology::TriangleList;
    let le = wgpu::CompareFunction::LessEqual;
    // A set with Natural light also has the keys with coverage (`clean_edges`).
    let mut keys = Vec::new();
    for copies in [false, true] {
        for double_sided in [false, true] {
            for blended in [false, true] {
                for bias in [false, true] {
                    for coverage in [false, true].into_iter().filter(|&c| !c || clean_edges) {
                        keys.push((copies, PipeKey { double_sided, blended, bias, coverage, ..Default::default() }));
                    }
                }
            }
        }
    }
    // Each pipeline on a thread of its own (shader.rs `parallel`), with the set's others below.
    enum Job {
        World(bool, PipeKey),
        Backdrop(bool),
        Sky,
        Line,
        Glow,
        Shaft,
        ShaftMapped,
    }
    let jobs: Vec<Job> = keys
        .into_iter()
        .map(|(c, k)| Job::World(c, k))
        .chain([Job::Backdrop(false), Job::Backdrop(true), Job::Sky, Job::Line, Job::Glow, Job::Shaft])
        .chain(glow_mapped.is_some().then_some(Job::ShaftMapped))
        .collect();
    // Additive (three.js `AdditiveBlending`: source by its alpha, plus what is there), tested against the world's depth
    // and not writing it, from both sides.
    let glow_attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Float32, 3 => Float32, 4 => Uint32, 5 => Uint32, 6 => Float32x3];
    let glow_vb = [Some(wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<crate::glow::GlowVertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &glow_attrs })];
    let add = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::SrcAlpha, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add };
    let keep = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add };
    let glow_targets = [Some(wgpu::ColorTargetState { format: if hdr { format } else { gamma_format(format) }, blend: Some(wgpu::BlendState { color: add, alpha: keep }), write_mask: wgpu::ColorWrites::ALL })];
    let glow_pipe = || d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("lamps"),
        layout: Some(world_layout),
        vertex: wgpu::VertexState { module: &glow, entry_point: Some("vs_main"), compilation_options: Default::default(), buffers: &glow_vb },
        primitive: wgpu::PrimitiveState { topology: tl, front_face: wgpu::FrontFace::Ccw, cull_mode: None, ..Default::default() },
        depth_stencil: Some(wgpu::DepthStencilState { format: DEPTH, depth_write_enabled: Some(false), depth_compare: Some(le), stencil: Default::default(), bias: Default::default() }),
        multisample,
        fragment: Some(wgpu::FragmentState { module: &glow, entry_point: Some("fs_main"), compilation_options: Default::default(), targets: &glow_targets }),
        multiview_mask: None,
        cache: crate::pipeline_cache::get(d),
    });
    // The beams as light in the air: the same additive light, both sides of the frustum drawn (the shader keeps the side
    // a line of sight enters by from outside, leaves by from inside).
    let shaft_attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x3, 3 => Float32x4, 4 => Float32x3, 5 => Float32x3];
    let shaft_vb = [Some(wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<crate::glow::ShaftVertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &shaft_attrs })];
    let shaft_pipe = |module: &wgpu::ShaderModule| d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("lamp shafts"),
        layout: Some(shaft_layout),
        vertex: wgpu::VertexState { module, entry_point: Some("vs_shaft"), compilation_options: Default::default(), buffers: &shaft_vb },
        primitive: wgpu::PrimitiveState { topology: tl, front_face: wgpu::FrontFace::Ccw, cull_mode: None, ..Default::default() },
        depth_stencil: Some(wgpu::DepthStencilState { format: DEPTH, depth_write_enabled: Some(false), depth_compare: Some(le), stencil: Default::default(), bias: Default::default() }),
        multisample,
        fragment: Some(wgpu::FragmentState { module, entry_point: Some("fs_shaft"), compilation_options: Default::default(), targets: &glow_targets }),
        multiview_mask: None,
        cache: crate::pipeline_cache::get(d),
    });
    // The world's variants share two modules: one of each first (`parallel_shared`).
    let source = |job: &Job| match job {
        Job::World(copies, _) => *copies as u8,
        Job::Backdrop(_) => 2,
        Job::Sky => 3,
        Job::Line => 4,
        Job::Glow => 5,
        Job::Shaft => 6,
        Job::ShaftMapped => 7,
    };
    let built = crate::shader::parallel_shared(jobs, source, |job| match job {
        Job::World(copies, pk) => {
            let module = match (pk.coverage, copies) {
                (true, true) => clean_copies.as_ref().unwrap_or(&world_copies),
                (true, false) => clean_once.as_ref().unwrap_or(&world_once),
                (false, true) => &world_copies,
                (false, false) => &world_once,
            };
            (Some((copies, pk)), world_pipeline(d, &WorldLayouts { plain: world_layout, cp3: world_layout, pbr: world_layout }, module, &key, pk, false))
        }
        Job::Backdrop(blend) => (None, make(if blend { "backdrop blended" } else { "backdrop" }, world_layout, &backdrop, &world_vb, tl, None, blend, false, le, false, false)),
        Job::Sky => (None, make("sky", sky_pl, &sky, &sky_vb, tl, None, false, false, le, false, false)),
        Job::Line => (None, make("lines", line_pl, &line, &line_vb, wgpu::PrimitiveTopology::LineList, None, false, true, le, false, false)),
        Job::Glow => (None, glow_pipe()),
        Job::Shaft => (None, shaft_pipe(&glow)),
        Job::ShaftMapped => (None, shaft_pipe(glow_mapped.as_ref().unwrap_or(&glow))),
    });
    let mut world = HashMap::new();
    let mut rest = Vec::new();
    for (k, p) in built {
        match k {
            Some(k) => {
                world.insert(k, p);
            }
            None => rest.push(p),
        }
    }
    let shaft_mapped = if glow_mapped.is_some() { rest.pop() } else { None };
    let [backdrop, backdrop_blend, sky, line, glow, shaft]: [wgpu::RenderPipeline; 6] = rest.try_into().map_err(|_| RenderError::Shader("the world's pipelines".into()))?;
    Ok(WorldSet { key, glow, shaft, shaft_mapped, shaft_depth, world, backdrop, backdrop_blend, sky, line })
}

#[cfg(test)]
mod present_mode_tests {
    use super::*;
    use wgpu::PresentMode::*;

    #[test]
    fn vsync_off_takes_immediate_then_mailbox_else_wgpus_own() {
        assert_eq!(present_mode(&[Fifo, Immediate], true), Fifo);
        assert_eq!(present_mode(&[Fifo, Immediate], false), Immediate);
        assert_eq!(present_mode(&[Fifo, Mailbox], false), Mailbox);
        assert_eq!(present_mode(&[Fifo], false), AutoNoVsync);
    }

    #[test]
    fn pbr_material_gpu_packing_matches_layout_and_flags() {
        let p = crate::scene::PbrMaterial {
            normal_layer: Some(7),
            orm_layer: Some(8),
            emissive_layer: Some(9),
            roughness: 0.25,
            metallic: 0.8,
            clearcoat: 0.9,
            clearcoat_roughness: 0.06,
            normal_scale: 1.2,
            ao_strength: 0.7,
            f0_dielectric: 0.04,
            emissive_color: [1.0, 0.8, 0.4],
            emissive_strength: 1.5,
            emissive_night_only: true,
            wet_roughness: 0.3,
            wet_darken: 0.2,
            cp3_shine_mask: true,
            fresnel_alpha: Some((0.1, 0.5)),
            env_boost: 1.0,
        };
        let gpu = pbr_mat_gpu(&p);
        assert_eq!(std::mem::size_of::<PbrMatGpu>(), 80);
        assert_eq!(gpu.maps, [7, 8, 9, 0b111]);
        assert!((gpu.params0[0] - 0.25).abs() < 1e-6);
        assert!((gpu.params3[1] - 0.1).abs() < 1e-6);
        assert!((gpu.params3[2] - 0.5).abs() < 1e-6);

        let plain = pbr_mat_gpu(&crate::scene::PbrMaterial::default());
        assert_eq!(plain.maps[0], 0xffff);
        assert_eq!(plain.maps[1], 0xffff);
        assert_eq!(plain.maps[2], 0xffff);
        assert_eq!(plain.maps[3], 0);
    }
}
