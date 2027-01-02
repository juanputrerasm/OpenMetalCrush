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
#[path = "renderer_load.rs"]
mod renderer_load;
pub use renderer_load::RaceLoad;
use renderer_load::Eyes;
use crate::shadows::{self, Caster, CasterUniform, Cascades, ShadowUniform, CASCADES, CASTER_SLOTS, CASTER_STRIDE, MAP_SIZE, MOTION_EPSILON, SLOT_GROUND, SLOT_LOOSE, SLOT_STATIC, SLOT_TRUCKS};
use crate::timing::{GpuTimer, GpuTimes};
use crate::truck::{truck_matrices, TruckPose};
use bytemuck::{Pod, Zeroable};
use glam::{DMat4, DVec3, Mat4, Quat, Vec3};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;
use wgpu::util::DeviceExt;

pub(crate) const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// How far round what "Realistic water" can show its mirror is drawn (water.rs `mirror_reach`), in the picture's -1 to
/// 1 across (as much again up): the waves' turn of what the water mirrors, and its blur.
const MIRROR_MARGIN: f32 = 0.12;
/// How near the eye a ground chunk is drawn fine in the water's mirror, feet (ground.rs `FINE_RANGE_FT` in the eye's
/// picture): farther off, the coarse ground's reflection is the fine one's through the waves.
const MIRROR_FINE_FT: f64 = 150.0;
/// How near the eye grass is drawn in "Realistic water"'s mirror, feet, for the same reason.
const MIRROR_GRASS_FT: f32 = 150.0;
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
    /// Independent effects; replacing the headlight pools with mapped RT beams must not remove these.
    pub beacon_pools: &'a [PoolLight],
    pub spark_pool: Option<PoolLight>,
    pub rear_pools: &'a [PoolLight],
    /// The classic look's ground is lit (weather-scene.js `set`: its lit twin in the weathers that light the lamps).
    pub ground_lit: bool,
    /// See-through ghost trucks (race.js `ghostTruck`), drawn with the extension scene's pipeline.
    pub ghosts: &'a [TruckDraw],
    /// A mode's say over each truck's wheels and axles (combat-scene.js `setTire`, `setAxle`), by `FrameInput::trucks`.
    pub truck_looks: &'a [crate::extensions::combat_scene::TruckLook],
    /// The loose wheels (combat-scene.js: a truck's own tire drawn on its own).
    pub loose_tires: &'a [crate::extensions::combat_scene::LooseTire],
    /// The parts that came off destructible trucks (loose-parts.js).
    pub loose_parts: &'a [crate::extensions::combat_scene::LoosePart],
    /// The trucks' flags as they wave this frame (truck-flags.js).
    pub flags: &'a [FlagSheet],
    /// The 4x4 Evolution lens groups glowing this frame (truck-object.js `createEvoLampGlow` `update`).
    pub lamp_glows: &'a [LampGlow],
    /// OMC's wet and dirty trucks (omc-rules `truck_grime`), by `FrameInput::trucks`: none for clean, dry trucks.
    pub grime: &'a [TruckGrime],
}

/// A flag's cloth this frame: whose it is in `FrameInput::trucks`, which of its model's flags, and its vertices and their
/// normals in the body's scene frame (omc-rules `flag_cloth`'s order).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FlagSheet {
    pub truck: usize,
    pub flag: usize,
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
}

/// How dirty and wet a truck is drawn (OMC only; omc-rules `truck_grime::Grime`, world.wgsl's grime): how much of its
/// wheels and of its body the cover takes (0 to 1), its colour (sRGB), how wet the truck is (0 to 1), and the height
/// over its hubs, feet, above which the body is splashed less and less (the tops of its tires).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TruckGrime {
    pub wheels: f32,
    pub body: f32,
    pub tone: [f32; 3],
    pub wet: f32,
    pub line_ft: f32,
}

/// An instance world.wgsl draws with its truck's grime (`TruckGrime`), and one of them a wheel, wholly covered.
const GRIME_INSTANCE: u32 = 8;
const GRIME_WHEEL: u32 = 16;
/// A wheel whose inner side, toward the body, is its own +x.
const GRIME_INNER_PLUS_X: u32 = 32;

impl TruckGrime {
    /// A part's instance words: its flags, the cover's colour and amount (`info.y`, four bytes), the wetness and the
    /// line over the body's origin `hub_ft` below it (`info.w`: the low half the wetness in 65535ths, the high half the
    /// line plus 64 in 256ths of a foot).
    /// Every part of a truck with grime takes the flag, clean or not, so its shade (world.wgsl `grime_shade`) does not
    /// come and go with the dirt. `inner_plus_x` for a wheel whose inner side is its +x.
    fn words(&self, amount: f32, wheel: bool, inner_plus_x: bool, hub_ft: f32) -> (u32, u32, u32) {
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
        let y = byte(self.tone[0]) | byte(self.tone[1]) << 8 | byte(self.tone[2]) << 16 | byte(amount) << 24;
        let w = (self.wet.clamp(0.0, 1.0) * 65535.0).round() as u32 | (((self.line_ft + hub_ft + 64.0).clamp(0.0, 255.0) * 256.0) as u32).min(0xffff) << 16;
        let side = if wheel && inner_plus_x { GRIME_INNER_PLUS_X } else { 0 };
        (GRIME_INSTANCE | if wheel { GRIME_WHEEL } else { 0 } | side, y, w)
    }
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

/// A lamp's lens as drawn this frame: its place on the body (`at`, body feet in the game's axes), its aim there, its
/// brightness (the base look's opacity or "Truck lamps"' glow against white), and whether it is mirrored: a lamp on the
/// body's right (`x > 0`), as the game mirrors its flat bitmap decal (MONSTER_EXE_ANALYSIS.md 11b).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LensDraw {
    pub at: [f32; 3],
    pub aim: [f32; 3],
    pub strength: f32,
    pub mirror: bool,
}

/// A lamp of truck `truck` (its place in `FrameInput::trucks`), lamp `lamp` of its model's, as the base look draws it
/// this frame (render/truck-object.js `createLamps`), body feet in the game's axes: the lens and its brightness, the
/// beam's start, aim and intensity.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LampDraw {
    pub truck: usize,
    pub lamp: usize,
    /// A TRK kind-3 driving lamp, separate from the main headlights and flashing beacons.
    pub roof: bool,
    /// For an animated beacon, whether its reflector rotates. None for an ordinary lamp.
    pub beacon: Option<bool>,
    pub lens: Option<LensDraw>,
    pub beam: Option<([f32; 3], [f32; 3], f32)>,
    /// "Truck lamps" (truck-object.js `createRichLamps`): the lens glows in its colour (`lens.strength` its glow against
    /// white, a soft round glow in `tone` where the lamp has no bitmap) and the beam is light in the air (light-beam.js
    /// `shaftMaterial`, `beam.2` its intensity) in `tone`.
    pub rich: bool,
    pub tone: [f32; 3],
    /// A lamp on a part that came off its truck: the part's matrix in the scene, in the body's place.
    pub on: Option<Mat4>,
}

/// Up to four headlights, four roof banks, eight beacon pools, four rear lights, eight track lights, the gantry and spark.
/// Match every pool array in view.wgsl. Only the active entries are evaluated by the shaders.
pub const POOL_LIGHTS: usize = 32;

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
    /// Only vehicle light pools cast the optional ray-traced light shadows.
    pub vehicle: bool,
    /// A roof-driving-lamp fallback pool, including the extra bank on trucks with main headlights.
    pub roof_only: bool,
    /// Own roof lamp, blocked for direct illumination of the 3D cockpit only.
    pub cabin_blocked: bool,
    /// Rotating beacon: normal of the reflector's sweep plane, in scene axes; zero for an ordinary spot.
    pub beacon_up: [f32; 3],
}

/// Use fallback pools only when individual lamps cannot be mapped (including non-RT).
fn configured_headlight_pool(p: PoolLight, mapped: bool, lighting: omc_rules::settings::LightingSettings) -> Option<PoolLight> {
    if p.roof_only {
        // Juan's individual roof lamps replace this pool when mapped, not in addition to it.
        return (!mapped && p.intensity > 0.0).then_some(PoolLight {
            distance: p.distance * lighting.roof_range_scale(),
            intensity: p.intensity * lighting.roof_surface_scale(),
            ..p
        });
    }
    (!mapped && p.intensity > 0.0).then_some(PoolLight {
        distance: p.distance * lighting.range_scale(),
        ..p
    })
}

fn configured_beacon_pool(p: PoolLight, lighting: omc_rules::settings::LightingSettings) -> Option<PoolLight> {
    let intensity = p.intensity * lighting.beacon_scale();
    (intensity > 0.0).then_some(PoolLight { intensity, ..p })
}

/// Change the visible length without changing the lens radius or cone slope.
fn visible_headlight_beam(beam: crate::scene::Beam, scale: f32) -> crate::scene::Beam {
    if scale == 1.0 {
        return beam;
    }
    crate::scene::Beam { length: beam.length * scale, rim: (beam.base + (beam.rim - beam.base) * scale).max(0.0), ..beam }
}

/// Each bank of driving lamps uses only its own independent visible-beam settings.
fn lamp_beam_adjustment(roof: bool, lighting: omc_rules::settings::LightingSettings) -> (f32, f32) {
    if roof { (lighting.roof_beam_length_scale(), lighting.roof_beam_alpha()) } else { (lighting.beam_length_scale(), lighting.beam_alpha()) }
}

/// Calibrate the visible roof shaft against the truck's unsoftened main headlights,
/// without changing its native cone, surface strength or lens. At zero the ratio
/// matches the stock MTM2 roof coefficient (approximately 30.3%); at full it is 300%.
/// Use the authored model so blinking/damage never changes the reference.
fn roof_air_scale(beam: &crate::scene::Beam, lamps: &[crate::scene::TruckLamp], ratio: f32) -> f32 {
    let unit = |b: &crate::scene::Beam| crate::glow::lamp_strength(b, 1.0, 1.0);
    let native = unit(beam);
    if !native.is_finite() || native <= 0.0 { return 1.0; }
    let (sum, count) = lamps.iter()
        .filter(|l| l.main_headlight)
        .filter_map(|l| l.beam.as_ref())
        .map(unit)
        .filter(|v| v.is_finite() && *v > 0.0)
        .fold((0.0, 0usize), |(sum, n), v| (sum + v, n + 1));
    // Roof-only trucks have no headlight reference: use the standard MTM2 main headlight.
    let reference = if count > 0 { sum / count as f32 } else {
        unit(&crate::scene::Beam { length: 75.0, base: 0.7, rim: 11.0, fuzz: None })
    };
    let scale = ratio * reference / native;
    if scale.is_finite() { scale } else { 1.0 }
}

/// The non-RT shaft paths use a common opacity/intensity for both driving-lamp banks.
/// Apply the selected ratio directly; surface pools remain independent.
fn non_rt_beam_brightness(roof: bool, lighting: omc_rules::settings::LightingSettings) -> f32 {
    if roof { lighting.roof_beam_strength_ratio() } else { 1.0 }
}

/// Widen the individual lamp's surface cone toward the broad 2.81 pool angle without merging
/// sources or narrowing any unusually broad authored lamps. Its drawn air cone stays independent.
fn lamp_surface_spread(native: f32, width: f32) -> f32 {
    let native_angle = native.atan();
    let wide_angle = omc_rules::truck_lights::DEFAULT_POOL_ANGLE as f32;
    if width == 0.0 || native_angle >= wide_angle { return native; }
    (native_angle + (wide_angle - native_angle) * width).tan()
}

/// A mapped beam is built from its visible shaft. Restore its original reach and
/// photometric normalization separately from the user-controlled cutoff.
/// Juan's soft cap for model faces uses the native reference distance: changing
/// range must not lower that cap and make signs, walls or other models go dark.
fn configure_mapped_lamp(b: &mut crate::rt::BeamFrame, light: [f32; 3], mapped: bool, roof: bool, lighting: omc_rules::settings::LightingSettings) {
    let (range, length, width) = if roof {
        (lighting.roof_range_scale(), lighting.roof_beam_length_scale(), lighting.roof_width_mix())
    } else {
        (lighting.range_scale(), lighting.beam_length_scale(), lighting.width_mix())
    };
    let old_reach = b.shape[0] / length;
    let old_back = b.shape[1] / b.shape[3].max(1e-4);
    // z.w was unused. x.w/y.w hold the excluded truck instance indices.
    b.z[3] = 0.25 * old_reach + old_back;
    if range != 1.0 || length != 1.0 || (mapped && width != 0.0) {
        let reach = if length == range { b.shape[0] } else { old_reach * range };
        let spread = if mapped { lamp_surface_spread(b.shape[3], width) } else { b.shape[3] };
        b.shape[0] = reach;
        b.shape[2] = b.shape[1] + spread * reach;
        b.shape[3] = spread;
    }
    let strength = if roof { lighting.roof_surface_scale() } else { 1.0 };
    b.light = if mapped {
        [light[0] * strength, light[1] * strength, light[2] * strength, 1.0]
    } else {
        [0.0; 4]
    };
}

/// The exterior of the seated truck is deliberately absent from the RT scene.
/// Mark its roof light for cockpit receivers only; keep its world shadow map and beam.
fn shield_cockpit_roof(b: &mut crate::rt::BeamFrame, roof: bool, source: Option<usize>, cockpit: Option<usize>) {
    if b.light[3] >= 0.5 && roof && cockpit.is_some() && source == cockpit {
        b.light[3] = 2.0;
    }
}

/// Count one mapped roof source per truck when the optional optimization is enabled.
fn truck_beam_count(lamps: &[LampDraw], combine_roof: bool) -> usize {
    let mut roofs = std::collections::HashSet::new();
    lamps.iter().filter(|l| l.beam.is_some() && (!combine_roof || !l.roof || roofs.insert(l.truck))).count()
}

/// A roof driving lamp in truck-local scene axes. The color already includes its original strength.
#[derive(Clone, Copy, Debug)]
struct RtRoofBeam {
    at: Vec3,
    dir: Vec3,
    beam: crate::scene::Beam,
    light: [f32; 3],
    air_light: [f32; 3],
}

/// One approximate shared roof projection, conserving the sum of lamp strengths.
/// Use Iron Verdict's straight-ahead aim and long, wide cone as the combined-bank reference.
/// Keep the origin at the actual lamp bank on each truck, and cover its physical lateral span.
/// Single lamps and individual lens glows retain their original geometry.
fn combine_roof_beams(lamps: &[RtRoofBeam]) -> Option<RtRoofBeam> {
    let first = *lamps.first()?;
    if lamps.len() == 1 { return Some(first); }
    let at = lamps.iter().map(|l| l.at).sum::<Vec3>() / lamps.len() as f32;
    // The scene's forward axis is -Z. Iron Verdict's roof lamps point straight ahead (0 heading/pitch).
    let dir = Vec3::NEG_Z;
    // Reference shape in feet, before applying the independent length, ray length and width sliders.
    let length = 75.0;
    let base = 0.3;
    let span = lamps.iter().map(|l| {
        let offset = l.at - at;
        (offset - dir * offset.dot(dir)).length()
    }).fold(0.0_f32, f32::max);
    let rim = 11.0 + span;
    let light = std::array::from_fn(|k| lamps.iter().map(|l| l.light[k]).sum::<f32>());
    let air_light = std::array::from_fn(|k| lamps.iter().map(|l| l.air_light[k]).sum::<f32>());
    Some(RtRoofBeam { at, dir, beam: crate::scene::Beam { length, base, rim, fuzz: None }, light, air_light })
}

/// The 3D cockpit (render/cockpit3d.js), hung from truck `truck` of the frame: cockpit `cockpit` of the scene, each
/// moving part's turn (speedometer, tachometer, wheel, shifter: the axis in the scene and the angle, radians), the gear
/// lamp lit and the shift light.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CockpitDraw {
    pub instruments_on: bool,
    pub cockpit: usize,
    pub truck: usize,
    pub turns: [([f32; 3], f32); 4],
    pub gear_lamp: Option<usize>,
    pub shift_light: bool,
    /// Cockpit shadows: the cab throws the sun's shadow on itself.
    pub sun_shadows: bool,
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
pub(crate) struct Instance {
    pub(crate) model: [f32; 16],
    pub(crate) info: [u32; 4],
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
    pool_beacon_up: [[f32; 4]; POOL_LIGHTS],
    pool_colour: [[f32; 4]; POOL_LIGHTS],
    pools: [f32; 4],
    // The start gantry with "Truck lamps" (start_lamps.rs, world.wgsl `START_LAMPS`): the red and the green bar's face
    // and lit colour.
    gantry_face: [[f32; 4]; 2],
    gantry_lit: [[f32; 4]; 2],
    // Each bar's own box (start_lamps.rs `GantryFrame::bars`) and how many.
    gantry_bars: [[f32; 4]; crate::start_lamps::GANTRY_BARS * 2],
    gantry_bar_count: [f32; 4],
    // OMC: the backdrop's weather tint in rgb and its share of its own colour in w (`light_rig::backdrop_look`,
    // track-scene.js `BACKDROP_WEATHER`).
    backdrop: [f32; 4],
    // The track's own light tint (view.wgsl `tint`, `light_rig::tint_light`), rgb; w unused.
    tint: [f32; 4],
    // Hardware ray tracing (view.wgsl `rt`): x 1 where the temporal anti-aliasing gathers the frames, y the frame for the
    // rays' noise, z and w the picture's size in pixels.
    rt: [f32; 4],
    // The truck each light on the ground belongs to: centre (scene) and reach (`pool_owners`).
    pool_owner: [[f32; 4]; POOL_LIGHTS],
    // The lamps as lights (view.wgsl `lamps_air`): the race camera's view, the projection's depth terms, the air.
    lamps_air: [f32; 4],
    // PBR material layers (view.wgsl `pbr`, docs/PBR_MATERIALS.md): wetness, night factor, env strength, relief scale.
    pbr: [f32; 4],
    // Desktop cockpit only: precise camera-relative world transforms and clip matrices.
    // A cab's vertices never need to travel through the large track coordinates for rasterization.
    cab_relative: [[f32; 16]; 5],
    cab_clip: [[f32; 16]; 5],
    cab_enabled: [f32; 4],
    // Each texture cycle's frame now (view.wgsl `cycles`, `cycle_frames`).
    cycles: [[f32; 4]; 8],
    // The snow on props (view.wgsl `snow`).
    snow: [f32; 4],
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
/// its edge (three.js `coneCos`, `penumbraCos`) and its decay, its colour; how many are summed, the classic ground
/// lit, and their light on a model as a share of the ground's (`light_rig::model_glow`).
#[allow(clippy::type_complexity)]
fn pool_uniform(pools: &[PoolLight], ground_lit: bool, model_glow: f32) -> ([[f32; 4]; POOL_LIGHTS], [[f32; 4]; POOL_LIGHTS], [[f32; 4]; POOL_LIGHTS], [[f32; 4]; POOL_LIGHTS], [f32; 4]) {
    let (mut at, mut way, mut cone, mut colour) = ([[0.0; 4]; POOL_LIGHTS], [[0.0; 4]; POOL_LIGHTS], [[0.0; 4]; POOL_LIGHTS], [[0.0; 4]; POOL_LIGHTS]);
    for (i, p) in pools.iter().take(POOL_LIGHTS).enumerate() {
        let d = (Vec3::from(p.target) - Vec3::from(p.position)).normalize_or(Vec3::NEG_Y);
        at[i] = [p.position[0], p.position[1], p.position[2], p.intensity];
        way[i] = [d.x, d.y, d.z, p.distance];
        cone[i] = [p.angle.cos(), (p.angle * (1.0 - p.penumbra)).cos(), p.decay, if p.vehicle { 1.0 } else { 0.0 }];
        colour[i] = [p.colour[0], p.colour[1], p.colour[2], p.cabin_blocked as u32 as f32];
    }
    (at, way, cone, colour, [pools.len().min(POOL_LIGHTS) as f32, ground_lit as u32 as f32, model_glow, 0.0])
}

/// The rotating reflector sweeps in its own truck's horizontal plane in every view.
fn beacon_up_uniform(pools: &[PoolLight]) -> [[f32; 4]; POOL_LIGHTS] {
    let mut up = [[0.0; 4]; POOL_LIGHTS];
    for (i, p) in pools.iter().take(POOL_LIGHTS).enumerate() {
        let n = Vec3::from(p.beacon_up).normalize_or_zero();
        up[i] = [n.x, n.y, n.z, if n == Vec3::ZERO { 0.0 } else { 1.0 }];
    }
    up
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
pub(crate) struct PipeKey {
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
    /// A solid sheet drawn from both sides (the trucks' flags).
    pub(crate) fn two_sided() -> PipeKey {
        PipeKey { double_sided: true, ..Default::default() }
    }

    /// A key only some Community Patch 3 or PBR materials take: its pipelines are built for the track that has them
    /// (`Pipelines::need`), not with every set.
    fn rare(&self) -> bool {
        self.additive || self.zflip || self.cp3 || self.pbr
    }

    /// The key it is drawn with before the world for the ray-traced sun's rays (sun_pass.rs): solid parts that write
    /// depth. None for what is seen through or adds its light, and what writes no depth: those trace their own. `cp3`
    /// there stands for either shading with normal maps, which may turn a face to the sun.
    fn sun_key(self) -> Option<PipeKey> {
        (!self.blended && !self.additive && !self.zflip).then_some(PipeKey { cp3: self.cp3 || self.pbr, pbr: false, ..self })
    }
}

/// A run of indices drawn with one texture array and one pipeline.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Draw {
    pub(crate) array: usize,
    pub(crate) key: PipeKey,
    pub(crate) first_index: u32,
    pub(crate) index_count: u32,
    pub(crate) base_vertex: i32,
}

/// Instances a truck takes: the body, four wheels, two axles, two driveshafts.
const TRUCK_SLOTS: usize = 9;

/// How far off a ray-traced lamp's light in the air is still seen, feet: no farther than the weather's fog ends, nor than
/// the air thins its light to a twentieth (`LAMP_AIR` times `rt_air` a foot, lamps.wgsl `lamp_falloff`). A beam wholly
/// past it is not drawn: in the fogs every truck's beams were drawn over the screen though the fog had taken their light,
/// and Foggy ran at half Clear's frame rate (OMC, user 2026-12-18).
fn shaft_seen_ft(weather: i32, rt_air: f64) -> f32 {
    let thinned = if rt_air > 0.0 { 20f64.ln() / (LAMP_AIR * rt_air) } else { f64::INFINITY };
    let fog = omc_rules::weather::weather_look(weather).fog_end_ft.unwrap_or(f64::INFINITY);
    thinned.min(fog) as f32
}

/// How near the eye a beam's frustum comes (`SHAFT_VERTS` vertices, glow.rs `shaft_frame`: the lamp is vertex 6, the
/// end 9), feet: from the eye to its axis, less its radius at the end.
fn shaft_nearest_ft(v: &[crate::glow::ShaftVertex], eye: Vec3) -> f32 {
    let (lamp, end) = (Vec3::from(v[6].pos), Vec3::from(v[9].pos));
    let axis = end - lamp;
    let t = ((eye - lamp).dot(axis) / axis.length_squared().max(1e-6)).clamp(0.0, 1.0);
    ((lamp + axis * t) - eye).length() - v[0].shape[2].max(0.0)
}

/// Whether the weather shows the sky (weather-scene.js `skyShown`): not in the weathers without one (the fogs, Snow,
/// Pitch Black), with or without Volumetric weather. OpenMTM2 draws it behind the volume there, which on a far view did
/// not hide it: the sky's clouds and the track's backdrop showed through Foggy, and the realistic sky marched its deck
/// behind the fog every frame (OMC, user 2026-12-18; docs/OPENMTM2_BUGS.md).
pub(crate) fn sky_in_weather(weather: i32) -> bool {
    !omc_rules::weather::weather_look(weather).no_sky
}

/// The least air the ray-traced lamps' beams are seen in on the darkest night (truck_lights.rs `TRACED_BEAM_AIR`): a
/// clear day's haze (user 2026-12-18: at 0.1 Pitch Black's beams looked like fog), less as the weather's light grows,
/// none in full daylight.
const RT_AIR_FLOOR: f64 = 0.04;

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
    /// Its flags, drawn with the ribbons (`truck_parts::draw_flags`).
    flags: Vec<crate::scene::TruckFlag>,
    /// The body's vertices as loaded, which a dented body's own copy starts from.
    body_template: Vec<Vertex>,
    /// The lamps (`glow`).
    lamps: Vec<crate::scene::TruckLamp>,
    /// A 4x4 Evolution truck's lens groups' glow draws (`TruckModel::glows`).
    glows: Vec<Vec<Draw>>,
    /// A destructible truck's parts (`TruckModel::destructible`): each one's vertices in the body, and its draws.
    parts: Vec<(std::ops::Range<u32>, Vec<Draw>)>,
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
    /// The cab's middle in the body frame (scene axes) and its reach from there, feet.
    bound: (Vec3, f32),
    lit_cab: Vec<Draw>,
    lit_parts: [Option<Vec<Draw>>; 4],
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
    /// Its share of the snow (`prop_snow_word`), where props take any.
    snow: Option<u32>,
}

impl MovingSlot {
    /// Its instance's words once the simulation has moved it, at the snow's clock `now_s`: what lay on it has fallen off.
    fn moved_info(&self, now_s: f64) -> [u32; 4] {
        [self.facing as u32 | self.snow.map_or(0, |_| PROP_SNOW), 1, 0, self.snow.map_or(0, |w| (w & 255) | (((now_s * 4.0) as u32).max(1) << 8))]
    }
}

/// An instance flag (world.wgsl `PROP_SNOW`): an object of the track that snow lies on. Its `info.w` is `prop_snow_word`:
/// the share it keeps in the low byte, and over it when it was last moved, quarters of a second (0: never).
pub(crate) const PROP_SNOW: u32 = 64;

pub(crate) fn prop_snow_word(kept: f32) -> u32 {
    (kept.clamp(0.0, 1.0) * 255.0).round() as u32
}

/// `ViewUniform::snow`.
fn prop_snow_uniform(ground: Option<&crate::ground::Ground>) -> [f32; 4] {
    ground.map_or([0.0; 4], |g| [g.clock().down as f32, g.clock().run as f32, 0.0, 0.0])
}

/// A model's normals made to say how open to the sky each vertex is under the model's own roof (omc-rules
/// `open_to_sky`): the shaders take a normal's way, never its length, but for the snow. Upright faces, which hold none,
/// keep theirs.
pub(crate) fn mark_open(vertices: &mut [Vertex], open: &[f32]) {
    for (v, o) in vertices.iter_mut().zip(open) {
        let n = Vec3::from(v.normal).normalize_or(Vec3::Y);
        let long = if n.y.abs() > 0.3 { 0.3 + 0.7 * o } else { 1.0 };
        v.normal = (n * long).to_array();
    }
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
    /// The map's layer for a 3D cockpit, where the track has one and the look the sun's shadows, traced or not.
    cab_layer: Option<usize>,
    kept: wgpu::Texture,
    caster_buf: wgpu::Buffer,
    static_group: wgpu::BindGroup,
    truck_group: wgpu::BindGroup,
    restore_group: wgpu::BindGroup,
    /// What a cascade's kept copy holds: the placed objects, the ground boxes and the ground.
    casters: KeptCasters,
}

/// What never moves as it casts the sun's shadow, for a cascade's kept copy: each draw with its first instance, its
/// count and the box round its placements in the first copy of the world (None for what is always drawn), the ones that
/// share a pipeline and a texture together; and with Natural light the ground, in `copies` copies of the world.
struct KeptCasters {
    statics: Vec<(Draw, u32, u32, Option<crate::occlusion::Bounds>)>,
    ground: Vec<Draw>,
    copies: u32,
}

/// The cascade a kept copy is drawn for (`KeptCasters::draw`): its index and fit, the world copy the placed objects cast
/// in (`offset`, scene x and z), the copies its ground is in reach in (shadows.rs `ground_copies`), and the eye.
struct KeptView<'a> {
    cascade: usize,
    fit: &'a shadows::Fit,
    offset: [f32; 2],
    copies: [[f32; 4]; 9],
    eye: Vec3,
}

impl KeptCasters {
    /// Draws into cascade `v.cascade`'s kept copy what meets the cascade, as three.js culls each mesh for the light's
    /// camera too (`WebGLShadowMap`, `frustumCulled`): the near cascades hold a small part of a track.
    fn draw(&self, pass: &mut wgpu::RenderPass, pipelines: &Pipelines, t: &Track, v: &KeptView, stats: &mut FrameStats) {
        let frustum = crate::occlusion::Frustum::new(&v.fit.view_proj);
        let sh = &t.shadows;
        pass.set_bind_group(0, &sh.static_group, &[((SLOT_STATIC + v.cascade) as u64 * CASTER_STRIDE) as u32]);
        pass.set_vertex_buffer(0, t.vertices.slice(..));
        pass.set_index_buffer(t.indices.slice(..), wgpu::IndexFormat::Uint32);
        let at = Vec3::new(v.offset[0], 0.0, v.offset[1]);
        let mut last: Option<(bool, usize)> = None;
        for (dr, base, count, _) in self.statics.iter().filter(|c| c.3.is_none_or(|(mid, half)| frustum.meets_box(Vec3::from(mid) + at, Vec3::from(half)))) {
            if last != Some((dr.key.double_sided, dr.array)) {
                pass.set_pipeline(&pipelines.shadow_casters[dr.key.double_sided as usize]);
                pass.set_bind_group(1, &t.arrays[dr.array], &[]);
                last = Some((dr.key.double_sided, dr.array));
            }
            pass.draw_indexed(dr.first_index..dr.first_index + dr.index_count, dr.base_vertex, *base..*base + count);
            stats.draw_calls += 1;
            stats.triangles += (dr.index_count / 3) as u64 * *count as u64;
        }
        // The ground in each copy of the world (instance k its copy k), from behind.
        let Some(first) = self.ground.first() else { return };
        pass.set_bind_group(0, &sh.static_group, &[((SLOT_GROUND + v.cascade) as u64 * CASTER_STRIDE) as u32]);
        pass.set_pipeline(&pipelines.ground_caster);
        let mut run = |pass: &mut wgpu::RenderPass, first_index: u32, index_count: u32, base_vertex: i32, copies: std::ops::Range<u32>| {
            stats.draw_calls += 1;
            stats.triangles += (index_count / 3) as u64 * copies.len() as u64;
            pass.draw_indexed(first_index..first_index + index_count, base_vertex, copies);
        };
        if let Some(chunks) = t.ground.as_ref().filter(|_| self.ground.len() == 1).and_then(|g| g.casts(&frustum, &v.copies, v.eye, v.fit.margin())) {
            pass.set_bind_group(1, &t.arrays[first.array], &[]);
            for (r, k) in chunks {
                run(pass, r.first_index, r.index_count, r.base_vertex, k..k + 1);
            }
            return;
        }
        for dr in &self.ground {
            pass.set_bind_group(1, &t.arrays[dr.array], &[]);
            run(pass, dr.first_index, dr.index_count, dr.base_vertex, 0..self.copies);
        }
    }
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
    /// The track's own light tint (`TrackScene::light_tint`), 1 without one.
    light_tint: [f32; 3],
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
    /// The texture cycles its parts run through (`Geometry::cycles`).
    cycles: Vec<TextureCycle>,
    /// The keyframed placed models' poses (keyframed.rs).
    keyframed: Option<crate::keyframed::Keyframed>,
    /// GOLD's collision boxes (collision_overlay.rs), made when first asked for.
    collision: Option<crate::collision_overlay::CollisionOverlay>,
    /// The box round each placed model's placements, by its first instance (Skip hidden scenery, occlusion.rs).
    object_boxes: HashMap<u32, crate::occlusion::Bounds>,
    /// Skip hidden scenery (occlusion.rs) and the race camera's bundles it culls (solid, blended), with the setting.
    occlusion: Option<(crate::occlusion::Occlusion, Bundles, Bundles)>,
    /// The race camera's solid bundles again, culled the same way, as the ray-traced sun's pass draws them before the
    /// world (sun_pass.rs), and that pass, where the race traces the sun's shadows so.
    sun_solid: Bundles,
    sun_pass: Option<crate::sun_pass::SunPass>,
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

impl SetKey {
    /// The solid world reads the ray-traced sun's rays from their own pass (sun_pass.rs).
    fn sun_pass(&self) -> bool {
        self.defines.contains(&crate::sun_pass::SUN_PASS)
    }
}

/// The world's pipelines for one `SetKey`: built in `Renderer::new` for the base look, and in `load_track` for a race's
/// switches (kept for the next race that asks for the same).
#[derive(Clone)]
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
    /// The solid keys as the ray-traced sun's pass draws them before the world (sun_pass.rs), by `sun_key`; empty where
    /// the set's shaders trace their own rays, or none.
    sun: HashMap<(bool, PipeKey), wgpu::RenderPipeline>,
}

impl WorldSet {
    /// The pipeline that draws `key` before the world for the ray-traced sun's rays (sun_pass.rs); None for what traces
    /// its own (`PipeKey::sun_key`).
    fn sun(&self, copies: bool, key: PipeKey) -> Option<&wgpu::RenderPipeline> {
        let key = key.sun_key()?;
        self.sun.get(&(copies, key)).or_else(|| self.sun.get(&(copies, PipeKey { coverage: false, ..key })))
    }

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
        let mut modules: HashMap<(bool, bool, bool, bool, bool), wgpu::ShaderModule> = HashMap::new();
        for &(copies, pk) in needed {
            if self.world.contains_key(&(copies, pk)) {
                continue;
            }
            if let Some(k) = pk.sun_key().filter(|k| k.cp3 && self.key.sun_pass() && !self.sun.contains_key(&(copies, *k))) {
                match shaders.module(d, WORLD, &sun_defines(&self.key, copies, k)) {
                    Ok(module) => {
                        self.sun.insert((copies, k), sun_pipeline(d, layouts.plain, &module, k));
                    }
                    Err(e) => eprintln!("shader: {e}"),
                }
            }
            let m = (copies, pk.coverage, pk.cp3, pk.pbr, pk.sun_key().is_some());
            if let std::collections::hash_map::Entry::Vacant(e) = modules.entry(m) {
                match shaders.module(d, WORLD, &world_defines(&self.key, copies, pk, false)) {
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

#[derive(Clone)]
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
    /// The picture they are built for: the headset's eyes or the window, and the window's format (`track_for`'s).
    drawn_for: (Option<Eyes>, wgpu::TextureFormat),
    handle: std::thread::JoinHandle<Result<Prepared, String>>,
}

/// What `prepare_visuals`'s thread builds: the world's set (None where it is built already) and the race's passes.
type Prepared = (Option<WorldSet>, Option<crate::post::Post>);

pub struct Renderer {
    /// Options' Evo forest model distance, feet (`set_forest_model_ft`).
    forest_model_ft: f32,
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
    rt_empty: Option<std::sync::Arc<crate::rt::RtEmpty>>,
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
    /// A race loading on a thread of its own (`begin_race_load`).
    race_load: Option<renderer_load::RaceLoading>,
    /// The picture the loaded track was built for: a headset's eyes or the window, and the window's format
    /// (`drawn_for_other_picture`).
    track_for: Option<(Option<renderer_load::Eyes>, wgpu::TextureFormat)>,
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
    /// "Realistic water"'s mirror (OMC's own): `shown`'s smaller pictures, made after each pass (`make_mips`).
    mips: Option<MirrorMips>,
}

/// The smaller pictures of a mirror's picture (water_half.wgsl, each the mean of the four it covers): every level as
/// one view, and each pass from a level to the next.
struct MirrorMips {
    all: wgpu::TextureView,
    levels: u32,
    pipeline: wgpu::RenderPipeline,
    steps: Vec<(wgpu::BindGroup, wgpu::TextureView)>,
}

impl MirrorTarget {
    fn new(d: &wgpu::Device, format: wgpu::TextureFormat, samples: u32, size: [u32; 2]) -> MirrorTarget {
        Self::with_depth(d, format, samples, size, false)
    }

    fn with_depth(d: &wgpu::Device, format: wgpu::TextureFormat, samples: u32, size: [u32; 2], readable: bool) -> MirrorTarget {
        Self::build(d, None, format, samples, size, readable)
    }

    /// The water's mirror with its smaller pictures, down to about 16 texels across, for "Realistic water".
    fn with_mips(d: &wgpu::Device, shaders: &mut Shaders, format: wgpu::TextureFormat, samples: u32, size: [u32; 2]) -> MirrorTarget {
        let levels = (32 - size[0].min(size[1]).max(1).leading_zeros()).saturating_sub(4).clamp(1, 7);
        // Its depth is read too (water_real.wgsl `mirror_depth`: how far off what the water mirrors stands).
        Self::build(d, Some((shaders, levels)), format, samples, size, true)
    }

    fn build(d: &wgpu::Device, mips: Option<(&mut Shaders, u32)>, format: wgpu::TextureFormat, samples: u32, size: [u32; 2], readable: bool) -> MirrorTarget {
        let levels = mips.as_ref().map_or(1, |m| m.1);
        let extent = wgpu::Extent3d { width: size[0].max(1), height: size[1].max(1), depth_or_array_layers: 1 };
        let gamma_f = if format.is_srgb() { gamma_format(format) } else { format };
        let extra = [gamma_f];
        let views: &[wgpu::TextureFormat] = if gamma_f != format { &extra } else { &[] };
        let mut chain = None;
        let mut make = |samples: u32| {
            let mip_level_count = if samples == 1 { levels } else { 1 };
            let tex = d.create_texture(&wgpu::TextureDescriptor {
                label: Some("mirror"),
                size: extent,
                mip_level_count,
                sample_count: samples,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | if samples == 1 { wgpu::TextureUsages::TEXTURE_BINDING } else { wgpu::TextureUsages::empty() },
                view_formats: views,
            });
            let level = |mip: u32, f: Option<wgpu::TextureFormat>| tex.create_view(&wgpu::TextureViewDescriptor { format: f, base_mip_level: mip, mip_level_count: Some(1), ..Default::default() });
            if mip_level_count > 1 {
                chain = Some((tex.create_view(&wgpu::TextureViewDescriptor::default()), (1..mip_level_count).map(|m| (level(m - 1, None), level(m, None))).collect::<Vec<_>>()));
            }
            (level(0, None), level(0, Some(gamma_f)))
        };
        let (view, gamma) = make(samples);
        let (shown, shown_gamma) = if samples > 1 { make(1) } else { (view.clone(), gamma.clone()) };
        let mips = match (mips, chain) {
            (Some((shaders, levels)), Some((all, pairs))) => match shaders.module(d, crate::shader::WATER_HALF, &[]) {
                Ok(module) => {
                    let tex = wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false };
                    let fs = wgpu::ShaderStages::FRAGMENT;
                    let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                        label: Some("mirror halves"),
                        entries: &[
                            wgpu::BindGroupLayoutEntry { binding: 0, visibility: fs, ty: tex, count: None },
                            wgpu::BindGroupLayoutEntry { binding: 1, visibility: fs, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
                        ],
                    });
                    let sampler = d.create_sampler(&wgpu::SamplerDescriptor { label: Some("mirror halves"), mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() });
                    let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("mirror halves"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
                    let pipeline = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                        label: Some("mirror halves"),
                        layout: Some(&pl),
                        vertex: wgpu::VertexState { module: &module, entry_point: Some("vs_main"), compilation_options: Default::default(), buffers: &[] },
                        fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some("fs_main"), compilation_options: Default::default(), targets: &[Some(format.into())] }),
                        primitive: wgpu::PrimitiveState::default(),
                        depth_stencil: None,
                        multisample: wgpu::MultisampleState::default(),
                        multiview_mask: None,
                        cache: crate::pipeline_cache::get(d),
                    });
                    let steps = pairs
                        .into_iter()
                        .map(|(from, to)| {
                            let g = d.create_bind_group(&wgpu::BindGroupDescriptor {
                                label: Some("mirror half"),
                                layout: &layout,
                                entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&from) }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&sampler) }],
                            });
                            (g, to)
                        })
                        .collect();
                    Some(MirrorMips { all, levels, pipeline, steps })
                }
                Err(e) => {
                    eprintln!("mirror halves: {e}");
                    None
                }
            },
            _ => None,
        };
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
        MirrorTarget { size, format, samples, view, shown, gamma, shown_gamma, depth, readable, mips }
    }

    /// The smaller pictures of what the pass drew (`mips`), each from the one before.
    fn make_mips(&self, encoder: &mut wgpu::CommandEncoder) -> u32 {
        let Some(m) = &self.mips else { return 0 };
        for (group, to) in &m.steps {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("mirror half"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: to, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store } })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&m.pipeline);
            pass.set_bind_group(0, group, &[]);
            pass.draw(0..3, 0..1);
        }
        m.steps.len() as u32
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

/// The backends tried in order: the chosen one first, the other as the fallback.
fn backends() -> [wgpu::Backends; 2] {
    if cfg!(target_os = "macos") || cfg!(target_os = "ios") {
        [wgpu::Backends::METAL, wgpu::Backends::empty()]
    } else if cfg!(windows) {
        match BACKEND_CHOICE.get().copied().unwrap_or_default() {
            // Auto is Vulkan (user 2026-12-10): Direct3D 12 compiles its shaders with FXC unless the player brings
            // dxcompiler.dll, and FXC (shader model 5.1) gives no ray queries; under Wine or Proton its d3dcompiler
            // cannot build ours at all ("shadow casters" fails).
            BackendChoice::Auto | BackendChoice::Vulkan => [wgpu::Backends::VULKAN, wgpu::Backends::DX12],
            BackendChoice::Dx12 => [wgpu::Backends::DX12, wgpu::Backends::VULKAN],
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
            let mut features = adapter.features()
                & (wgpu::Features::TIMESTAMP_QUERY
                    | wgpu::Features::INDIRECT_FIRST_INSTANCE
                    | wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES);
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
            let mut features = adapter.features()
                & (wgpu::Features::TIMESTAMP_QUERY
                    | wgpu::Features::INDIRECT_FIRST_INSTANCE
                    | wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES);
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
        let rt_empty = traces.then(|| std::sync::Arc::new(crate::rt::RtEmpty::new(&device, &queue)));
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
            forest_model_ft: crate::forest::FOREST_MODEL_FT,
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
            race_load: None,
            track_for: None,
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
        chain_of(self.eyes(), &self.config, &self.sample_counts, visuals)
    }

    /// Starts building the pipelines `visuals` ask for on a thread of their own, as the next race begins to load
    /// (OpenMTM2 compiles its materials while the track is built: render/scenery.js `compile`), so `load_track` finds
    /// them made. Pipelines already built are not built again.
    pub fn prepare_visuals(&mut self, visuals: &RenderVisuals) {
        self.settle_race_load();
        let visuals = &self.traced(visuals);
        let (size, chain, key) = self.chain_for(visuals);
        // The ground's pipelines (ground.rs), on a thread of their own.
        let gk = crate::ground::GroundKey { format: key.format, samples: key.samples, defines: key.defines.clone(), detail: visuals.on.detail, box_grain: visuals.on.detail && visuals.box_grain, puddles: visuals.on.puddles, snow: visuals.on.snow, water_bed: visuals.on.water, water_real: visuals.water_real, ripples: visuals.on.puddles, fade: visuals.weather_level > 0 && visuals.backdrops, ssr: visuals.ssr && visuals.on.puddles && self.xr.is_none(), pbr: visuals.pbr };
        if self.ground_spare.as_ref().map(|g| &g.key) != Some(&gk) && self.ground_pending.as_ref().map(|g| &g.key) != Some(&gk) {
            self.ground_pending = Some(crate::ground::prepare(&self.device, &self.pipelines.view_layout, world_vertex_layout(), gk));
        }
        // The water's wave field and noise, made once a run (water_surface.rs).
        if visuals.on.water {
            crate::water_surface::warm(visuals.water_real);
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
        self.pending = Some(Pending { visuals: *visuals, size, drawn_for: (self.eyes(), self.config.format), handle });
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
        key.defines = crate::sun_pass::marked(lit.defines(), key.samples);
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
        key.defines = crate::sun_pass::marked(lit.visuals.defines(), key.samples);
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
            (*solid, *blend, t.sun_solid) = t.scenery.record_culled(&self.device, &self.pipelines.set, &t.static_group, (&t.vertices, &t.indices), &t.arrays, &o.args);
        }
    }

    /// The graphics chip's name as the driver gives it (wgpu `AdapterInfo::name`), for the graphics preset's Auto
    /// (OpenMTM2 src/app/graphics-hardware.js reads WebGL's `UNMASKED_RENDERER_WEBGL`).
    pub fn adapter_name(&self) -> &str {
        &self.adapter_info.name
    }

    /// The game draws with Direct3D 12, where ray queries need dxcompiler.dll beside the exe (`Options`' hint).
    pub fn is_dx12(&self) -> bool {
        self.adapter_info.backend == wgpu::Backend::Dx12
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

    /// Whether the last `run_ui` pass's picture differs from the one before it, and whether egui is animating (it wants
    /// the next pass at once): `(changed, busy)`.
    pub fn ui_changed(&self) -> (bool, bool) {
        self.hud.ui_changed()
    }

    /// Bytes of GPU memory the track's buffers and textures take (this renderer's own count).
    pub fn gpu_bytes(&self) -> u64 {
        self.track.as_ref().map(|t| t.bytes).unwrap_or(0) + self.sprites.gpu_bytes()
    }

    /// Lets the loaded track (or truck preview) go: the menus draw no world.
    pub fn unload_track(&mut self) {
        self.settle_race_load();
        self.keep_ground_pipelines();
        self.lit_pending = None;
        self.track = None;
        self.track_for = None;
        self.real_sky = None;
        // The race's passes and pictures go with it; the menus draw straight to the window.
        self.post = None;
        self.motion = None;
        self.ssr = None;
        self.visuals = RenderVisuals::default();
        self.truck_parts.dented.clear();
        self.truck_parts.loose.clear();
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

    /// Loose part `id`, part `part` of truck model `model`, with the places and normals it came off with (scene feet, in
    /// the order of its vertices in the body); one never given is drawn as built.
    pub fn set_loose_part(&mut self, id: u64, model: usize, part: usize, body: (&[f32], &[f32])) {
        let Some(m) = self.track.as_ref().and_then(|t| t.trucks.get(model)) else { return };
        let Some(template) = m.parts.get(part).and_then(|(v, _)| m.body_template.get(v.start as usize..v.end as usize)) else { return };
        self.truck_parts.set_loose(&self.device, &self.queue, id, template, body.0, body.1);
    }

    /// Lets go of the loose parts that are gone (`keep`: the numbers still there).
    pub fn keep_loose_parts(&mut self, keep: impl Fn(u64) -> bool) {
        self.truck_parts.loose.retain(|id, _| keep(*id));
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
        if let Some(r) = self.real_sky.as_mut() {
            r.set_track_sky(&self.device, sky.track.map(|_| crate::real_sky::TrackSky { view: view.clone(), tones: crate::real_sky::track_tones(sky) }));
        }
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
        let collision = match t.collision.as_mut() {
            Some(c) => {
                c.update(&self.device, &self.queue, boxes);
                c
            }
            None => t.collision.insert(crate::collision_overlay::CollisionOverlay::new(&self.device, boxes)),
        };
        Some(collision.cycle())
    }

    /// Move GOLD's collision boxes to this frame's poses (the simulation's moved boxes and leaned trees), once Ctrl+B
    /// has made the overlay.
    pub fn update_collision_overlay(&mut self, boxes: &[crate::collision_overlay::OverlayBox]) {
        let Some(t) = self.track.as_mut() else { return };
        let Some(c) = t.collision.as_mut() else { return };
        c.update(&self.device, &self.queue, boxes);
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

    /// A live placed model's vertices as they now are (`Keyframes::live`: a top-crush car's body or cab with Options'
    /// "Realistic car crushing"), before `render`.
    pub fn set_live_model(&mut self, id: u32, positions: &[f32], normals: &[f32]) {
        if let Some(k) = self.track.as_mut().and_then(|t| t.keyframed.as_mut()) {
            k.set_live(&self.queue, id, positions, normals);
        }
    }

    /// AI life's birds this frame (render/evo-life.js `update`), before `render`.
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
    /// Options' Evo forest model distance, feet, at once: chunks nearer are models, the rest flat pictures.
    pub fn set_forest_model_ft(&mut self, ft: f32) {
        self.forest_model_ft = ft;
    }

    /// A 4x4 Evolution tree drawn with `matrix` (column-major, scene feet) from now on: a touched one leans and springs
    /// back (omc-rules `falling_trees`). Its kept shadow, and what the rays see, stay the upright tree's: ten degrees
    /// at most, for a moment.
    pub fn lean_tree(&mut self, tree: usize, matrix: [f32; 16]) {
        let Some(t) = self.track.as_ref() else { return };
        let Some(slot) = t.forest.as_ref().and_then(|f| f.tree(tree)) else { return };
        self.queue.write_buffer(&t.instances, slot as u64 * std::mem::size_of::<Instance>() as u64, bytemuck::bytes_of(&matrix));
    }

    pub fn set_vsync(&mut self, vsync: bool) {
        if vsync == self.vsync {
            return;
        }
        self.vsync = vsync;
        self.present_as_asked();
    }

    /// The window presents with V-sync as asked, but never waits for the monitor while a headset's runtime paces the
    /// frames (`headset_paced`): the window then only mirrors the eyes, and waiting on its refresh too held the headset to
    /// the monitor's rate (a 90 Hz headset drawn at a 60 Hz monitor's, a hidden window's slower still) whenever V-sync was
    /// on. Configured again only when the mode changes.
    pub(crate) fn present_as_asked(&mut self) {
        let mode = if self.headset_paced() { mirror_present_mode(&self.present_modes) } else { present_mode(&self.present_modes, self.vsync) };
        if mode != self.config.present_mode {
            self.config.present_mode = mode;
            self.surface.configure(&self.device, &self.config);
        }
    }

    /// Whether V-sync is asked for.
    pub fn vsync(&self) -> bool {
        self.vsync
    }

    /// Keeps the loaded track's ground pipelines for the next race that asks for the same (ground.rs).
    fn keep_ground_pipelines(&mut self) {
        if let Some(g) = self.track.as_mut().and_then(|t| t.ground.take()) {
            self.ground_spare = Some(g.into_pipelines());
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
        crate::queue_gate::submit(&self.queue, std::iter::empty());
    }

    /// Draws a frame and presents it.
    pub fn render(&mut self, f: &FrameInput) -> FrameStats {
        let started = Instant::now();
        self.drop_track_for_other_picture();
        // The ray-traced lamps' beams read the scene's depth (glow.wgsl `scene_reach`): it is made readable.
        let glare_depth = f.layer.is_none() && f.race.sun.is_some_and(|s| s.flare)
            && crate::sun_flare::direct_sun(f.light.weather);
        if glare_depth || (self.visuals.rt.lamp_shadows && self.visuals.pools && self.track.as_ref().is_some_and(|t| t.rt.is_some())) {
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
        // From inside a small truck its cab is nearer than the usual half foot (race.js `CAMERA_NEAR_FT`).
        let near = NEAR_FT * f.race.inside.and_then(|k| f.trucks.get(k)).map_or(1.0, |t| t.pose.scale as f32);
        let mut proj = perspective_rh((c.fov_deg as f32).to_radians(), aspect, near, far);
        // The 3D cockpit's centre row (render/cockpit3d.js `placeCamera`: three.js `projectionMatrix.elements[9]`).
        proj.z_axis.y = f.race.centre_shift;
        // MTM2's water reflections (render/water-mirror.js): with the eye over the game's water, the world mirrored in the
        // water's plane is drawn first into a picture of its own, half the screen's size, cut at the plane by an oblique
        // near plane, without the water and the trucks' reflections; the game's water shows it at its own opacity.
        // "Realistic water" (OMC's own, docs/WATER.md) mirrors the same picture, with its smaller ones.
        let mirror_level = self.track.as_ref().and_then(|t| t.water.as_ref()).and_then(|w| w.mirror_level(f.light.weather)).filter(|l| (self.visuals.water_reflections || self.visuals.water_real) && f.layer.is_none() && eye.y > *l);
        let mut water_mirror_view = None;
        if let Some(level) = mirror_level {
            let (format, samples) = (self.pipelines.set.key.format, self.pipelines.set.key.samples);
            let size = [(self.config.width / 2).max(1), (self.config.height / 2).max(1)];
            if self.water_mirror.as_ref().is_none_or(|(t, _)| t.size != size || t.format != format || t.samples != samples) {
                let target = if self.visuals.water_real { MirrorTarget::with_mips(&self.device, &mut self.shaders, format, samples, size) } else { MirrorTarget::new(&self.device, format, samples, size) };
                let buf = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("water mirror view"), size: std::mem::size_of::<ViewUniform>() as u64, usage: wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
                if let Some(w) = self.track.as_mut().and_then(|t| t.water.as_mut()) {
                    let all = target.mips.as_ref().map_or((&target.shown, 1), |m| (&m.all, m.levels));
                    w.set_mirror(&self.device, Some(&target.shown), Some((all.0, &target.depth, size, all.1)));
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
            chunks_moved |= fo.frame(&self.queue, [e[0] as f32, e[1] as f32, -e[2] as f32], self.forest_model_ft);
        }
        // The vegetation's chunks at the copy of the world nearest the eye (vegetation.js `update`).
        if let Some(v) = self.track.as_mut().and_then(|t| t.vegetation.as_mut()) {
            let e = f.camera.position;
            // A caster that went to another copy of the world casts anew: the kept copies again (track-scene.js
            // `bumpShadowStatic`). The rest are in the copies as far as the eye goes before each is drawn afresh.
            let jumped = v.frame(&self.queue, [e[0] as f32, e[1] as f32, -e[2] as f32]);
            if !jumped.is_empty() {
                self.shadow_frames.cascades.bump_static(Some(jumped));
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
            // The start lights (track-scene.js `setStartLights`): during the countdown red takes its lit colour (palette
            // index 1, MTM1 0x9c) and green the off one (0); after it, red 0 and green its own (2, MTM1 0xd6): track.rs `START_LIGHT_INDICES`.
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
        // "Realistic water"'s mirror is drawn only within what of the picture its water can read (water.rs
        // `mirror_reach`), and not at all where none of it is in view. Its margin is the same turn either way.
        let mut mirror_within = None;
        if let (Some((mvp, _, _)), Some(level), true) = (water_mirror_view, mirror_level, self.visuals.water_real) {
            if let Some(w) = self.track.as_mut().and_then(|t| t.water.as_mut()) {
                let aspect = self.config.width as f32 / self.config.height.max(1) as f32;
                match w.mirror_reach(&mvp, eye, &copies, level, [MIRROR_MARGIN, MIRROR_MARGIN * aspect]) {
                    crate::water::MirrorReach::Whole => {}
                    crate::water::MirrorReach::Nothing => {
                        water_mirror_view = None;
                        w.mirror_matrix(&self.queue, None);
                    }
                    crate::water::MirrorReach::Within(r) => mirror_within = Some(r),
                }
            }
        }
        // Nor while the water is hidden behind the land (occlusion.rs `WaterWatch`).
        if let Some(t) = self.track.as_mut() {
            if let Some((o, _, _)) = t.occlusion.as_mut().filter(|(o, _, _)| o.active && o.queries && f.layer.is_none()) {
                if o.water.hidden(water_mirror_view.is_some().then_some((eye, fwd))) {
                    water_mirror_view = None;
                    if let Some(w) = t.water.as_mut() {
                        w.mirror_matrix(&self.queue, None);
                    }
                }
            }
        }
        // The lights this frame (render/light-rig.js with Natural light; race.js's white sun and ambient light
        // without), and what paint mirrors (render/gloss.js).
        let mut light_scene = self.track.as_ref().and_then(|t| t.light_scene);
        let mut level_sun = Vec3::from(sun);
        if omc_rules::weather::sunrise(f.light.weather) && !light_scene.is_some_and(|s| s.indoor) {
            level_sun = glam::DVec3::from_array(omc_rules::lighting::morning_sun(level_sun.as_dvec3().to_array())).as_vec3();
        }
        // The realistic sky (real_sky.rs): the sun where the weather has it (lighting `sun_direction`, Dusk's low sun)
        // with Natural light or without, so the sky, the shadows and the flare agree; the sky worked out for it, and
        // its colours in the painted sky's place for the lights and the paint.
        let sky_weather = sky_in_weather(f.light.weather);
        if let (Some(r), None) = (self.real_sky.as_mut(), f.layer) {
            let way = omc_rules::lighting::sun_direction(f.light.weather, level_sun.as_dvec3().to_array(), false);
            level_sun = Vec3::new(way[0] as f32, way[1] as f32, way[2] as f32);
            let size = self.post.as_ref().map(|_| crate::post::scene_size([self.config.width, self.config.height], self.visuals.render_scale)).unwrap_or([self.config.width, self.config.height]);
            let frame = crate::real_sky::SkyFrame { weather: f.light.weather, to_sun: level_sun, eye, forward: fwd, view, proj, size, time_s: f.time_s, dome_radius: 6000f32.min(far * 0.95), shown: sky_weather, night: self.visuals.night_sky };
            r.frame(&self.device, &self.queue, &frame, true);
            if let (Some(ls), Some(tones)) = (light_scene.as_mut(), r.tones()) {
                ls.tones = tones;
            }
        }
        let mut lit = match &light_scene {
            Some(ls) => crate::light_rig::frame_light(ls, self.visuals.light, level_sun, &f.light),
            None => crate::light_rig::FrameLight { to_sun: level_sun, sun_light: [f.light.sun; 3], sky: [f.light.ambient; 3], ground: [f.light.ambient; 3], shadow: 1.0 },
        };
        // The track's own light tint on every light, in every weather (weather-scene.js `applyLight`: the sun's colour,
        // the hemisphere's sky and ground colours or the ambient light's, times `tint`); the shaders' white lights
        // without Natural light and the classic look's unlit ground take it from `view.tint`.
        // Night's scenery darker (`light_rig::night_scene`), as a tint on every light.
        let night = crate::light_rig::night_scene(f.light.weather);
        let light_tint = self.track.as_ref().map_or([1.0; 3], |t| t.light_tint).map(|c| c * night);
        crate::light_rig::tint_light(&mut lit, light_tint);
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
        let glint = crate::light_rig::sun_glint(f.light.weather);
        // The materials apply the curve where they go to the screen themselves: not through the lens, whose final pass
        // applies it.
        let curve = (self.visuals.light && !self.visuals.on.lens) as u32 as f32;
        // TAAU shifts the projection for the world's draw (render/aa.js `begin`); the mirror is drawn unshifted.
        let size_now = self.post.as_ref().map(|_| crate::post::scene_size([self.config.width, self.config.height], self.visuals.render_scale));
        let drawn_proj = match (self.post.as_mut(), size_now) {
            (Some(p), Some(sz)) if p.chain.taau && f.layer.is_none() => p.taa.jitter_taau(proj, sz, self.visuals.render_scale as f64),
            (Some(p), Some(_)) if p.chain.taa && f.layer.is_none() => p.taa.native_projection(proj),
            _ => proj,
        };
        let mip_bias = if self.visuals.taau && f.layer.is_none() { omc_rules::aa::taau_mip_bias(self.visuals.render_scale as f64) as f32 } else { 0.0 };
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
        // trucks' lamps light what they fall on themselves (lamps.wgsl `lamps_light_of`), in place of their pools, while
        // every one of them is mapped.
        let traced_lamps = self.visuals.rt.lamp_shadows && self.visuals.pools && self.track.as_ref().is_some_and(|t| t.rt.is_some());
        let air = omc_rules::truck_lights::beam_air(f.light.weather);
        let rt_air = omc_rules::truck_lights::traced_beam_air(f.light.weather).max(RT_AIR_FLOOR * (1.0 - omc_rules::weather::weather_look(f.light.weather).light).clamp(0.0, 1.0));
        let lighting = self.visuals.lighting;
        let combine_roof = traced_lamps && lighting.combine_roof_lights;
        let truck_beams = truck_beam_count(f.race.lamps, combine_roof);
        let lamp_lights = traced_lamps && truck_beams <= crate::rt::BEAM_MAX && self.track.as_ref().and_then(|t| t.rt.as_ref()).is_some_and(|r| r.borrow().maps_beams());
        // Each mapped headlight retains its own light and shadows at any width.
        // Roof lamps may optionally share one map per truck. Pools are fallback only.
        // Beacons, sparks, rear lamps, track lamps and the gantry are independent.
        let pools: Vec<PoolLight> = f.race.pools.iter().copied()
            .filter_map(|p| configured_headlight_pool(p, lamp_lights, lighting))
            .chain(f.race.spark_pool)
            .chain(f.race.beacon_pools.iter().copied().filter_map(|p| configured_beacon_pool(p, lighting)))
            .chain(gantry.light)
            .chain(crate::track_lights::pools(&track_lights))
            .chain(f.race.rear_pools.iter().copied())
            .map(|p| PoolLight { intensity: p.intensity * night, ..p })
            .collect();
        let pool_u = pool_uniform(if self.visuals.pools { &pools } else { &[] }, self.visuals.pools && f.race.ground_lit, crate::light_rig::model_glow(self.visuals.night_glow));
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
            light: [f.light.ambient, 0.0, instance_count as f32, if omc_rules::weather::weather_look(f.light.weather).headlights { 1.0 } else { omc_rules::lightning::weather_light(f.light.weather, f.light.flash as f64).2 as f32 }],
            copies,
            shadow: ShadowUniform::default(),
            sun_light: [lit.sun_light[0], lit.sun_light[1], lit.sun_light[2], curve],
            // w: the sky dome's brightness in this weather (OMC only, `light_rig::sky_shade`).
            sky_light: [lit.sky[0], lit.sky[1], lit.sky[2], crate::light_rig::sky_shade(f.light.weather)],
            ground_light: [lit.ground[0], lit.ground[1], lit.ground[2], 0.0],
            gloss_zenith: gloss.map(|g| g.zenith).unwrap_or_default(),
            // horizon w and sun w: the sun's glint's tightness and strength in this weather (OMC only, `light_rig::sun_glint`).
            gloss_horizon: { let h = gloss.map(|g| g.horizon).unwrap_or_default(); [h[0], h[1], h[2], glint.1] },
            gloss_ground: gloss.map(|g| g.ground).unwrap_or_default(),
            gloss_sun: { let g = gloss.map(|g| g.sun).unwrap_or_default(); [g[0], g[1], g[2], glint.0] },
            pool_at: pool_u.0,
            pool_way: pool_u.1,
            pool_cone: pool_u.2,
            pool_beacon_up: beacon_up_uniform(&pools),
            pool_colour: pool_u.3,
            pools: pool_u.4,
            gantry_face: gantry.faces,
            gantry_lit: gantry.lit,
            gantry_bars: gantry.bars,
            gantry_bar_count: [gantry.bar_count as f32, 0.0, 0.0, 0.0],
            backdrop: {
                let (tint, saturation) = crate::light_rig::backdrop_look(f.light.weather);
                [tint[0], tint[1], tint[2], saturation]
            },
            tint: [light_tint[0], light_tint[1], light_tint[2], 0.0],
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
            cab_relative: [[0.0; 16]; 5],
            cab_clip: [[0.0; 16]; 5],
            cab_enabled: [0.0; 4],
            cycles: self.track.as_ref().map_or([[0.0; 4]; 8], |t| cycle_frames(&t.cycles, f.time_s)),
            snow: prop_snow_uniform(self.track.as_ref().and_then(|t| t.ground.as_ref())),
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
                backdrop: f.backdrops && sky_in_weather(f.light.weather) && !t.backdrops.is_empty(),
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
            // Follow the visible disc, including the realistic sky's sunset elevation.
            let disc_dir = if matches!(omc_rules::weather::time_of(f.light.weather), 1 | 2) {
                glam::DVec3::from_array(omc_rules::sky::visible_disc(f.light.weather, lit.to_sun.as_dvec3().to_array())).as_vec3()
            } else { lit.to_sun };
            let covered = f.race.sun.is_some()
                && f.race.cockpit.is_some_and(|cd| {
                    let (Some(cab), Some(d)) = (tw.cab_covers.get_mut(cd.cockpit), f.trucks.get(cd.truck)) else { return false };
                    let Some(model) = t.trucks.get(d.model) else { return false };
                    let body = truck_matrices(&d.pose, &model.hubs, &model.tire_lift).0;
                    cab.covers(&body, eye, disc_dir.normalize_or(Vec3::Y))
                });
            if let Some(fl) = tw.flare.as_mut() {
                match f.race.sun {
                    Some(sd) if t.sky.is_some() && !under && !light_scene.is_some_and(|s| s.indoor) => fl.frame(
                        &self.queue,
                        &crate::sun_flare::FlareFrame {
                            weather: f.light.weather,
                            show_flare: sd.flare && sky_weather,
                            to_sun: disc_dir,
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
                    _ => fl.hide(),
                }
            }
        }
        // The ground's levels of detail and its weather this frame (ground.rs).
        if let (Some(t), None) = (self.track.as_mut(), f.layer) {
            let sky_shown = sky_in_weather(f.light.weather);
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
                        // What the simulation moves is never left out: its box is where it was placed, not where it
                        // is drawn now. Pin it the frame it first moves, before this frame's picture is prepared.
                        for m in f.moved {
                            if let Some(slots) = t.moving.slots.get(&m.sit_index) {
                                for ms in slots {
                                    if !self.shadow_frames.loose.contains_key(&ms.slot) {
                                        o.pin_slot(ms.slot);
                                    }
                                }
                            }
                        }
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
        // Each truck's parts among `rt_parts`: its lamps' rays pass through them (rt_beams.wgsl).
        let mut rt_truck_parts: Vec<Option<(usize, usize)>> = vec![None; f.trucks.len()];
        // Each truck's body matrix, drawn or not (the 3D cockpit hangs from the one the view sits in), and the 3D
        // cockpit's draws (the cab, its parts, its lit lamps) with their instances.
        let mut bodies: Vec<Option<Mat4>> = vec![None; f.trucks.len()];
        let mut cockpit_draws: Vec<(&Draw, u32)> = Vec::new();
        // The sphere round the 3D cockpit drawn with cockpit shadows, scene feet (`shadows::cab_fit`).
        let mut cab_sphere: Option<(Vec3, f32)> = None;
        // Per-object motion draws for both temporal AA modes.
        let mut motion_draws: Vec<crate::motion::MotionDraw> = Vec::new();
        let mut dented_motion_draws: Vec<(usize, u32, u32, u32)> = Vec::new();
        let track_motion = self.motion.is_some() && f.layer.is_none();
        if let Some(mp) = self.motion.as_mut().filter(|_| track_motion) {
            mp.begin_frame();
        }
        let frames = &mut self.shadow_frames;
        if let Some(t) = &self.track {
            let stride = std::mem::size_of::<Instance>() as u64;
            let snow_now = t.ground.as_ref().map_or(0.0, |g| g.clock().run);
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
                                if ms.snow.is_some() {
                                    self.queue.write_buffer(&t.instances, ms.slot as u64 * stride + 64, bytemuck::bytes_of(&ms.moved_info(snow_now)));
                                }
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
                            let info = ms.moved_info(snow_now);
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
                // OMC's wet and dirty trucks: the wheels take the most, the axles and shafts as much as between the wheels
                // and the body, the body its own.
                let grime = f.race.grime.get(k_truck).copied();
                // The hubs' height over the body's origin as the wheels are drawn (`truck_matrices`' pivots).
                let hub_ft = (0..4).map(|i| (d.pose.axle(i / 2).1 + model.tire_lift[i]) as f32).sum::<f32>() / 4.0;
                let cover = |g: &TruckGrime, k: usize| match k {
                    0 => g.body,
                    1..=4 => g.wheels,
                    _ => (g.wheels + g.body) * 0.5,
                };
                for (k, m) in std::iter::once(body).chain(wheels).chain(axles).chain(shafts).enumerate() {
                    // A wheel's own x runs along the body's: a wheel on the body's -x side has its inner side at +x.
                    let inner_plus_x = (1..=4).contains(&k) && model.hubs[k - 1][0] < 0.0;
                    let (flags, y, w) = grime.map_or((0, 0, 0), |g| g.words(cover(&g, k), (1..=4).contains(&k), inner_plus_x, hub_ft));
                    inst.push(Instance { model: m.to_cols_array(), info: [flags, y, shine(k).to_bits(), w] });
                }
                if let Some(r) = fine {
                    for k in (0..2u32).filter(|&k| !look.hidden_axles[k as usize]) {
                        truck_draws.extend(model.shaft.iter().map(|dr| (dr, base + 7 + k)));
                    }
                    let (bars, shocks) = crate::truck_parts::ribbon_vertices(&d.pose, &model.hubs, &r, crate::truck_parts::eye_in_body(&body, eye), look.hidden_axles);
                    for ((mut verts, mat), pbr_idx) in [(bars, r.bar), (shocks, r.shock)].into_iter().zip(model.ribbon_pbr) {
                        if verts.is_empty() {
                            continue;
                        }
                        if let Some(idx) = pbr_idx {
                            verts.iter_mut().for_each(|v| v.ext = [idx, 0]);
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
                    let first = rt_parts.len();
                    rt_parts.push((body_part, body));
                    rt_parts.extend((0..4).filter(|&k| !look.hidden_tires.get(k).copied().unwrap_or(false)).map(|k| (RtPart::Wheel { model: d.model, wheel: k }, wheels[k])));
                    rt_parts.extend((0..2).filter(|&k| !look.hidden_axles.get(k).copied().unwrap_or(false)).map(|k| (RtPart::Axle { model: d.model, axle: k }, axles[k])));
                    rt_truck_parts[k_truck] = Some((first, rt_parts.len()));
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
            // The trucks' flags (truck-flags.js), in their bodies' frames.
            crate::truck_parts::draw_flags(f, &bodies, |d| t.trucks.get(d).map_or(&[][..], |m| &m.flags), t.truck_capacity, &mut inst, &mut ribbon_draws, &mut ribbon_verts);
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
            // The parts that came off destructible trucks (loose-parts.js), each as its truck's model has it, or from its own
            // vertices when it was dented. Like the loose wheels they are in no sun shadow map.
            self.truck_parts.loose_now.clear();
            for lp in f.race.loose_parts {
                let Some((_, draws)) = t.trucks.get(lp.model).and_then(|m| m.parts.get(lp.part)) else { continue };
                // Never on a body's place, which the truck reflections go by.
                if inst.len() % TRUCK_SLOTS == 0 {
                    inst.push(Instance { model: Mat4::ZERO.to_cols_array(), info: [0; 4] });
                }
                if inst.len() >= t.truck_capacity {
                    break;
                }
                if self.truck_parts.loose.contains_key(&lp.id) {
                    self.truck_parts.loose_now.push((inst.len() as u32, lp.id, lp.model, lp.part));
                } else {
                    truck_draws.extend(draws.iter().map(|dr| (dr, inst.len() as u32)));
                }
                inst.push(Instance { model: lp.matrix.to_cols_array(), info: [0, 0, crate::light_rig::GLOSS_BODY.to_bits(), 0] });
                if tracing {
                    rt_parts.push((crate::rt::RtPart::Part { model: lp.model, part: lp.part }, lp.matrix));
                }
            }
            // Time Attack's ghost (race.js `ghostTruck`): the player's truck at the ghost's pose, see-through, casting no
            // shadow; its body, wheels and axles.
            if !f.race.ghosts.is_empty() && self.extension.as_ref().and_then(|e| e.ghost_pipeline(false)).is_some() {
                for g in f.race.ghosts {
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
            }
            // The 3D cockpit (render/cockpit3d.js `pose`, `update`): the cab and the lamps hang from the body as they
            // are, each moving part stands at its pivot turned about its axis; it takes no sun shadow and casts none.
            if let Some((cd, lc, Some(body))) = f.race.cockpit.and_then(|cd| Some((cd, t.cockpits.get(cd.cockpit)?, bodies.get(cd.truck).copied().flatten()))) {
                // Subtract the camera from the chassis in f64 before any conversion to GPU floats.
                // Compose the camera's rotation and projection with each local part on the CPU.
                // Keep the original world matrix for lighting and secondary views.
                let (relative, rotation) = cockpit_camera_matrices(&f.trucks[cd.truck].pose, c);
                let mut current_clips = [Mat4::IDENTITY; 5];
                u.cab_enabled[0] = 1.0;
                cab_sphere = cd.sun_shadows.then(|| (body.transform_point3(lc.bound.0), lc.bound.1 * body.x_axis.truncate().length()));
                let mut place = |local: Mat4, part: usize, inst: &mut Vec<Instance>| {
                    let rel = relative * local.as_dmat4();
                    let mv = rotation * rel;
                    let drawn = (drawn_proj.as_dmat4() * mv).as_mat4();
                    current_clips[part] = (proj.as_dmat4() * mv).as_mat4();
                    u.cab_relative[part] = rel.as_mat4().to_cols_array();
                    u.cab_clip[part] = drawn.to_cols_array();
                    let slot = inst.len() as u32;
                    inst.push(Instance { model: (body * local).to_cols_array(), info: [2, 0, 0, part as u32 + 1] });
                    slot
                };
                let mut placed: Vec<(u32, &[Draw])> = vec![(place(Mat4::IDENTITY, 0, &mut inst), if cd.instruments_on { &lc.lit_cab } else { &lc.cab })];
                // Cockpit instances have no truck grime. Its unused y word carries the selected PRN123 row (1..6).
                inst[placed[0].0 as usize].info[1] = cd.gear_lamp.filter(|&k| k < 6).map_or(0, |k| k as u32 + 1);
                for (k, part) in lc.parts.iter().enumerate() {
                    if let Some((draws, pivot)) = part {
                        let (axis, angle) = cd.turns[k];
                        let turn = Quat::from_axis_angle(Vec3::from(axis).normalize_or(Vec3::Y), angle);
                        let draws = if cd.instruments_on { lc.lit_parts.get(k).and_then(|m| m.as_ref()).unwrap_or(draws) } else { draws };
                        let local = Mat4::from_rotation_translation(turn, *pivot);
                        placed.push((place(local, k + 1, &mut inst), draws));
                    }
                }
                // The stock plate is recoloured in its own material. Custom cockpits can still draw a separate lamp.
                let cab_slot = placed[0].0;
                if let Some(lamp) = cd.gear_lamp.and_then(|k| lc.gear_lamps.get(k)) {
                    placed.push((cab_slot, lamp));
                }
                if cd.shift_light {
                    placed.push((place(Mat4::IDENTITY, 0, &mut inst), &lc.shift_light));
                }
                for (slot, draws) in placed {
                    cockpit_draws.extend(draws.iter().map(|dr| (dr, slot)));
                }
                if let Some(mp) = self.motion.as_mut().filter(|_| track_motion) {
                    let cslot = mp.push_clip_instance(crate::motion::cockpit_part_key(0),
                        Mat4::from_cols_array(&u.cab_clip[0]), current_clips[0]);
                    for dr in lc.cab.iter().filter(|dr| !dr.key.blended) {
                        motion_draws.push(crate::motion::MotionDraw { index_start: dr.first_index, index_count: dr.index_count, base_vertex: dr.base_vertex, instance: cslot });
                    }
                    for (k, part) in lc.parts.iter().enumerate() {
                        if let Some((draws, _)) = part {
                            let pslot = mp.push_clip_instance(crate::motion::cockpit_part_key(1 + k as u32),
                                Mat4::from_cols_array(&u.cab_clip[k + 1]), current_clips[k + 1]);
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
                    for r in crate::heli::ROTORS.iter().filter(|_| !lh.blades.is_empty()) {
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

        // The beams, then one glow per lamp. A lamp can face the mirror and point away from the main camera,
        // so each view needs its own lens vertices (render/truck-object.js `createLamps`).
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
        // The truck of each of the trucks' beams, in order.
        let mut shaft_trucks: Vec<usize> = Vec::new();
        // Surface brightness for each truck beam, independent of the visible air brightness.
        let mut surface_lights: Vec<([f32; 3], bool)> = Vec::new();
        let mut pending_roofs = std::collections::BTreeMap::<usize, Vec<RtRoofBeam>>::new();
        if let Some(t) = &self.track {
            let axes = |v: &Mat4| (Vec3::new(v.x_axis.x, v.y_axis.x, v.z_axis.x), Vec3::new(v.x_axis.y, v.y_axis.y, v.z_axis.y));
            let (right, up_axis) = axes(&view);
            let mirror_axes = mirror_view.filter(|_| mirror_draws).map(|(me, _, v, _)| (me, axes(&v)));
            let scene_local = |p: [f32; 3]| Vec3::new(p[0], p[1], -p[2]);
            for l in f.race.lamps {
                // The truck the cockpit view sits in: only its lamps' lights, where they are lights (`race_pools`).
                let inside = l.on.is_none() && f.race.inside == Some(l.truck);
                if inside && !lamp_lights {
                    continue;
                }
                let (Some(Some(body)), Some(d)) = (bodies.get(l.truck), f.trucks.get(l.truck)) else { continue };
                let body = l.on.as_ref().unwrap_or(body);
                let Some(model) = t.trucks.get(d.model) else { continue };
                let Some(lamp) = model.lamps.get(l.lamp) else { continue };
                if let (Some((at, dir, intensity)), Some(beam)) = (l.beam, lamp.beam) {
                    let (length_scale, beam_alpha) = lamp_beam_adjustment(l.roof, lighting);
                    if traced_lamps {
                        // A "Truck lamps" beam's strength is its level times the air (race_looks.rs); a base look's its
                        // level times its cone's opacity: either as that level of its lamp's light (glow.rs `lamp_shaft`).
                        let level = if l.rich { intensity as f64 / (omc_rules::truck_lights::SHAFT_INTENSITY * air) } else { intensity as f64 / omc_rules::truck_lights::BEAM_INTENSITY };
                        let strength = level as f32 * crate::glow::lamp_strength(&beam, pool_strength(l.rich), crate::glow::LAMP_SHARE) * crate::light_rig::night_scene(f.light.weather);
                        // The truck the cockpit view sits in: its light, not its light in the air.
                        // A soft visible shaft never dims its actual surface light.
                        let light = l.tone.map(|c| c * strength);
                        let air_scale = if l.roof { roof_air_scale(&beam, &model.lamps, lighting.roof_beam_strength_ratio()) } else { 1.0 };
                        let air_light = if inside { [0.0; 3] } else { light.map(|c| c * air_scale * beam_alpha) };
                        if combine_roof && l.roof {
                            pending_roofs.entry(l.truck).or_default().push(RtRoofBeam { at: scene_local(at), dir: scene_local(dir), beam, light, air_light });
                        } else {
                            let visible = visible_headlight_beam(beam, length_scale);
                            shaft_verts.extend(crate::glow::lamp_shaft(body, scene_local(at), scene_local(dir), &visible, eye, air_light));
                            truck_shafts += 1;
                            shaft_trucks.push(l.truck);
                            surface_lights.push((light, l.roof));
                        }
                    } else if l.rich {
                        // The eye the shaft is aimed at is the frame's camera's, the mirror's too (`aimShaft`).
                        let beam = crate::scene::Beam { rim: beam.base + (beam.rim - beam.base).max(0.0) * 1.5, ..beam };
                        let beam = visible_headlight_beam(beam, length_scale);
                        shaft_verts.extend(crate::glow::shaft(body, scene_local(at), scene_local(dir), &beam, eye, l.tone.map(|c| c * intensity * beam_alpha * non_rt_beam_brightness(l.roof, lighting))).into_iter().map(|mut v| { v.shape[3] += 2.0; v }));
                    } else if let Some(fuzz) = beam.fuzz {
                        let beam = visible_headlight_beam(beam, length_scale);
                        let verts = crate::glow::beam_cone(body, scene_local(at), scene_local(dir), &beam, intensity * beam_alpha * non_rt_beam_brightness(l.roof, lighting));
                        crate::glow::push_run(&mut beam_runs, &mut beam_verts, fuzz.array as usize + 1, &verts);
                    }
                }
                if inside {
                    continue;
                }
                let Some(lens) = l.lens.filter(|_| lamp.radius > 0.0) else { continue };
                crate::glow::append_vehicle_lens(&mut lens_runs, &mut lens_verts, body,
                    scene_local(lens.at), scene_local(lens.aim), eye, right, up_axis, lamp,
                    lens.strength, l.tone, l.beacon, lens.mirror, l.rich);
                if let Some((me, (mr, mu))) = mirror_axes {
                    crate::glow::append_vehicle_lens(&mut mirror_lens_runs, &mut mirror_verts, body,
                        scene_local(lens.at), scene_local(lens.aim), me, mr, mu, lamp,
                        lens.strength, l.tone, l.beacon, lens.mirror, l.rich);
                }
            }
            // A combined roof bank uses one shaft and one mapped surface source, still in the
            // truck portion of the beam list. No headlight, beacon or individual lens is merged.
            for (truck, lamps) in pending_roofs {
                let (Some(Some(body)), Some(l)) = (bodies.get(truck), combine_roof_beams(&lamps)) else { continue };
                let (length_scale, _) = lamp_beam_adjustment(true, lighting);
                let visible = visible_headlight_beam(l.beam, length_scale);
                shaft_verts.extend(crate::glow::lamp_shaft(body, l.at, l.dir, &visible, eye, l.air_light));
                truck_shafts += 1;
                shaft_trucks.push(truck);
                surface_lights.push((l.light, true));
            }
            // The start gantry's glows (start-lamps.js), soft round lenses in the lit bar's colour.
            for g in &gantry.glows {
                let quad = crate::glow::lens_quad(Vec3::from(g.centre), g.half, right, up_axis, g.glow, 0, crate::glow::LensKind::Soft(g.tone));
                crate::glow::push_run(&mut lens_runs, &mut lens_verts, 0, &quad);
                if let Some((_, (mr, mu))) = mirror_axes {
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
        // The beams drawn, as runs of their vertices: with ray-traced lamps, not one wholly farther off than the eye sees
        // its light in the air (`shaft_seen_ft`). All stay in the buffer, whose beams the maps and the light read.
        let shaft_ranges: Vec<std::ops::Range<u32>> = if self.shafts.is_none() {
            Vec::new()
        } else if traced_lamps {
            let seen = shaft_seen_ft(f.light.weather, rt_air);
            let mut runs: Vec<std::ops::Range<u32>> = Vec::new();
            for (k, c) in shaft_verts.as_chunks::<{ crate::glow::SHAFT_VERTS }>().0.iter().enumerate() {
                if shaft_nearest_ft(c, eye) > seen {
                    continue;
                }
                let r = (k * crate::glow::SHAFT_VERTS) as u32..((k + 1) * crate::glow::SHAFT_VERTS) as u32;
                match runs.last_mut() {
                    Some(last) if last.end == r.start => last.end = r.end,
                    _ => runs.push(r),
                }
            }
            runs
        } else {
            vec![0..shaft_verts.len() as u32]
        };
        let shaft_count: u32 = shaft_ranges.iter().map(|r| r.end - r.start).sum();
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
                        eye,
                        veg: t.vegetation.as_ref(),
                        forest: t.forest.as_ref(),
                    },
                );
                // The beams' maps (rt_beams.wgsl), which their light in the air reads (glow.wgsl `fs_shaft`).
                if traced_lamps {
                    // A truck's beam's rays pass through its own truck (x.w and y.w its instances, first and past the last):
                    // a roof lamp's light met its own cab and hood, a dark arc on what stood ahead (user, 2026-12-17).
                    let own = |i: usize| shaft_trucks.get(i).and_then(|&t| rt_truck_parts.get(t).copied().flatten()).and_then(|(a, e)| rt.borrow().truck_instances(a..e));
                    let beams: Vec<crate::rt::BeamFrame> = shaft_verts
                        .as_chunks::<{ crate::glow::SHAFT_VERTS }>()
                        .0
                        .iter()
                        .take(crate::rt::BEAM_MAX)
                        .enumerate()
                        .map(|(i, c)| {
                            let mut b = crate::glow::shaft_frame(c, false);
                            if let Some(&(light, roof)) = surface_lights.get(i).filter(|_| i < truck_shafts) {
                                configure_mapped_lamp(&mut b, light, lamp_lights, roof, lighting);
                                shield_cockpit_roof(&mut b, roof, shaft_trucks.get(i).copied(), f.race.cockpit.map(|c| c.truck));
                            }
                            if let Some((first, end)) = own(i).filter(|_| i < truck_shafts) {
                                (b.x[3], b.y[3]) = (first as f32, end as f32);
                            }
                            b
                        })
                        .collect();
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
                    let cu = CasterUniform { view_proj: fit.view_proj.to_cols_array(), turn: [turn[0], turn[1], offset[0], offset[1]], mode: [skip, i as u32, if slot == SLOT_TRUCKS { shadows::MODE_TRUCK } else { 0 }, if slot == SLOT_STATIC { fit.margin().to_bits() } else { 0 }], copies: [[0.0; 4]; 9] };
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
                        if let Some(fit) = &frames.cascades.cascades[i].fit {
                            let copies = shadows::ground_copies(&copies, fit, t.world_ft as f32);
                            sh.casters.draw(&mut pass, &self.pipelines, t, &KeptView { cascade: i, fit, offset: frames.offset, copies, eye }, &mut stats);
                        }
                        // Community Patch 4's trees and grass that cast (vegetation.rs `draw_shadow`).
                        if let Some(v) = &t.vegetation {
                            let (calls, triangles) = v.draw_shadow(&mut pass, &sh.static_group, ((SLOT_STATIC + i) as u64 * CASTER_STRIDE) as u32, &t.arrays, &t.vertices, &t.indices, &frames.cascades.cast_view(i, far, to_sun));
                            stats.draw_calls += calls;
                            stats.triangles += triangles;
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
        // The 3D cockpit's own map, with the cascades or the rays.
        if let (Some(t), Some(sphere), true) = (self.track.as_ref(), cab_sphere, sun_up && !self.sun_shadows_held) {
            if let Some(fit) = self.draw_cab_shadow(&mut encoder, t, Vec3::from(sun), sphere, &cockpit_draws, &mut stats) {
                u.shadow.set_cab(&fit, t.shadows.cab_layer.unwrap_or(0));
            }
        }
        // The ray-traced sun's rays in a pass of their own before each picture of the world (sun_pass.rs). A picture they
        // cannot be traced for (larger than they are kept for; the menus' 2D layer) has no sun's shadow.
        let sun_pass = self.track.as_ref().filter(|_| self.pipelines.set.key.sun_pass()).and_then(|t| t.sun_pass.as_ref().zip(t.rt.as_ref()));
        let sun_size = [u.rt[2] as u32, u.rt[3] as u32];
        let sun_for = |picture: crate::sun_pass::Picture, size: [u32; 2]| sun_pass.is_some_and(|(p, rays)| p.prepare(&self.device, picture, size, &rays.borrow(), &self.view_buffer));
        if self.pipelines.set.key.sun_pass() && !(f.layer.is_none() && u.shadow.params[0] > 0.0 && sun_for(crate::sun_pass::Picture::Race, sun_size)) {
            u.shadow.params[0] = 0.0;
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
            let mut mu = ViewUniform {
                view_proj: (mproj * mview).to_cols_array(),
                eye: [me.x, me.y, me.z, 0.0],
                forward: [mf.x, mf.y, mf.z, 0.0],
                sun_light: [u.sun_light[0], u.sun_light[1], u.sun_light[2], 0.0],
                // Its beams are aimed at the race camera's eye: they do not stop at its depth.
                lamps_air: [0.0, u.lamps_air[1], u.lamps_air[2], u.lamps_air[3]],
                // These views have a different eye. Use the original world transform here.
                cab_enabled: [0.0; 4],
                ..u
            };
            // No temporal anti-aliasing gathers the mirror's frames: its rays go straight, with no noise.
            mu.rt[0] = 0.0;
            if self.pipelines.set.key.sun_pass() {
                (mu.rt[2], mu.rt[3]) = (m.size[0] as f32, m.size[1] as f32);
                if mu.shadow.params[0] > 0.0 && !sun_for(crate::sun_pass::Picture::Mirror, m.size) {
                    mu.shadow.params[0] = 0.0;
                }
            }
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
                    sky_weather: sky_in_weather(f.light.weather),
                    flare: t.weather.flare.as_ref().filter(|_| f.layer.is_none()),
                    truck_reflections: true,
                    ground_fine_ft: None,
                    view: Some(crate::vegetation::VegView { frustum: crate::occlusion::Frustum::new(&(mproj * mview)), grass_ft: f32::INFINITY }),
                    occlusion: None,
                    ssr: self.ssr.as_ref().map(|s| s.disabled_group()),
                    real_sky: self.real_sky.as_ref().filter(|_| f.layer.is_none()).map(|r| (r, false)),
                };
                if let Some((p, _)) = sun_pass.filter(|_| mu.shadow.params[0] > 0.0) {
                    p.trace(&self.queue, &mut encoder, crate::sun_pass::Picture::Mirror, mproj * mview, me, timer, crate::timing::MIRROR, |pass| draw_solid(&w, pass, scenery_seen(&w).as_deref(), true, &mut stats));
                }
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
                    let shafts = self.shafts.as_ref().map(|b| (&b.0, shaft_ranges.as_slice(), mapped_beams));
                    let beam_depth = (self.pipelines.set.shaft_depth && mt.readable).then(|| beam_depth_group(&self.device, &self.pipelines, &mt.depth));
                    draw_glow(&mut encoder, target, &self.pipelines, t, self.glow.as_ref().map(|g| &g.0), shafts, beam_depth.as_ref(), &mirror_glow, None, &mut stats);
                }
            }
            encoder.copy_buffer_to_buffer(&self.view_staging, 0, &self.view_buffer, 0, std::mem::size_of::<ViewUniform>() as u64);
        } else {
            self.queue.write_buffer(&self.view_buffer, 0, bytemuck::bytes_of(&u));
        }
        if let Some((mvp, me, mf)) = water_mirror_view {
            let mut wu = ViewUniform {
                view_proj: mvp.to_cols_array(),
                eye: [me.x, me.y, me.z, 0.0],
                forward: [mf.x, mf.y, mf.z, 0.0],
                sun_light: [u.sun_light[0], u.sun_light[1], u.sun_light[2], 0.0],
                // Its beams are aimed at the race camera's eye: they do not stop at its depth.
                lamps_air: [0.0, u.lamps_air[1], u.lamps_air[2], u.lamps_air[3]],
                // These views have a different eye. Use the original world transform here.
                cab_enabled: [0.0; 4],
                ..u
            };
            // "Realistic water" breaks up and blurs what it mirrors: the mirrored world is drawn without the sun's
            // shadows (with ray-traced shadows, a ray a texel saved).
            if self.visuals.water_real {
                wu.shadow.params[0] = 0.0;
            }
            if let Some(size) = self.water_mirror.as_ref().map(|(mt, _)| mt.size).filter(|_| self.pipelines.set.key.sun_pass()) {
                (wu.rt[2], wu.rt[3]) = (size[0] as f32, size[1] as f32);
                if wu.shadow.params[0] > 0.0 && !sun_for(crate::sun_pass::Picture::WaterMirror, size) {
                    wu.shadow.params[0] = 0.0;
                }
            }
            if let (Some(t), Some((mt, buf))) = (&self.track, &self.water_mirror) {
                // The part of the picture drawn (`mirror_within`), in texels, and the view cut down to it.
                let within = mirror_within.map(|r| {
                    let [w, h] = mt.size.map(|v| v as f32);
                    let (x0, x1) = (((r[0] * 0.5 + 0.5) * w).floor(), ((r[2] * 0.5 + 0.5) * w).ceil().min(w));
                    let (y0, y1) = (((0.5 - r[3] * 0.5) * h).floor(), ((0.5 - r[1] * 0.5) * h).ceil().min(h));
                    let (sx, sy) = (2.0 / (r[2] - r[0]), 2.0 / (r[3] - r[1]));
                    let crop = glam::Mat4::from_cols(glam::Vec4::new(sx, 0.0, 0.0, 0.0), glam::Vec4::new(0.0, sy, 0.0, 0.0), glam::Vec4::Z, glam::Vec4::new(-(r[0] + r[2]) * 0.5 * sx, -(r[1] + r[3]) * 0.5 * sy, 0.0, 1.0));
                    ([x0 as u32, y0 as u32, (x1 - x0).max(1.0) as u32, (y1 - y0).max(1.0) as u32], crop * mvp)
                });
                self.queue.write_buffer(buf, 0, bytemuck::bytes_of(&wu));
                self.queue.write_buffer(&self.view_staging, 0, bytemuck::bytes_of(&u));
                encoder.copy_buffer_to_buffer(buf, 0, &self.view_buffer, 0, std::mem::size_of::<ViewUniform>() as u64);
                {
                    let sampled = mt.samples > 1;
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
                        sky_weather: sky_in_weather(f.light.weather),
                        flare: None,
                        truck_reflections: false,
                        // Coarse far off only for "Realistic water", which blurs it; MTM2's own mirror keeps its ground.
                        ground_fine_ft: self.visuals.water_real.then_some(MIRROR_FINE_FT),
                        // What the mirrored camera sees: none of what is out of its view (or the part drawn) or under the
                        // water.
                        view: Some(crate::vegetation::VegView { frustum: crate::occlusion::Frustum::new(&within.map_or(mvp, |w| w.1)), grass_ft: if self.visuals.water_real { MIRROR_GRASS_FT } else { f32::INFINITY } }),
                        occlusion: None,
                        ssr: self.ssr.as_ref().map(|s| s.disabled_group()),
                        real_sky: self.real_sky.as_ref().filter(|_| f.layer.is_none()).map(|r| (r, false)),
                    };
                    if let Some((p, _)) = sun_pass.filter(|_| wu.shadow.params[0] > 0.0) {
                        p.trace(&self.queue, &mut encoder, crate::sun_pass::Picture::WaterMirror, mvp, me, timer, crate::timing::MIRROR, |pass| {
                            if let Some(([x, y, w, h], _)) = within {
                                pass.set_scissor_rect(x, y, w, h);
                            }
                            draw_solid(&w, pass, scenery_seen(&w).as_deref(), true, &mut stats);
                        });
                    }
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
                            depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: if mt.readable { wgpu::StoreOp::Store } else { wgpu::StoreOp::Discard } }),
                            stencil_ops: None,
                        }),
                        // Timed with the mirrors: it is drawn after the builds and the shadows (`timing::PASSES`).
                        timestamp_writes: timer.and_then(|t| t.begin(crate::timing::MIRROR)),
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                    if let Some(([x, y, w, h], _)) = within {
                        pass.set_scissor_rect(x, y, w, h);
                    }
                    draw_world(&w, &mut pass, &mut stats);
                }
                stats.draw_calls += mt.make_mips(&mut encoder);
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
            if p.chain.taa || p.chain.rtao || p.chain.v2() {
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
        let rt_history_depth = post.is_some_and(|p| p.chain.v2() || p.chain.rtao);
        // Skip the depth store when the sun is behind the driver or off screen.
        let glare_depth = glare_depth && self.track.as_ref().and_then(|t| t.weather.flare.as_ref())
            .is_some_and(|fl| fl.needs_scene_depth());
        let keep_depth = glare_depth || lamps_lit || after_lamps || rt_history_depth || post.is_some_and(|p| p.chain.taa || p.chain.gtao || p.chain.ssr);
        // The fog along every way from the eye, worked out just before the world is drawn (fog-state.js `prepare`).
        if let (Some(t), None) = (&self.track, f.layer) {
            stats.draw_calls += t.weather.atmosphere.dispatch(&mut encoder, timer);
        }
        // The copies of the world out of the race camera's view are not drawn (occlusion.rs `copy_seen`).
        let mut race_copies = copies;
        if let Some((o, _, _)) = self.track.as_ref().and_then(|t| t.occlusion.as_ref()).filter(|(o, _, _)| o.active && f.layer.is_none()) {
            for (k, c) in race_copies.iter_mut().enumerate().skip(1) {
                if !o.copy_seen(k) {
                    c[3] = 0.0;
                }
            }
        }
        let race = self.track.as_ref().map(|t| {
            WorldDraw {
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
                sky_weather: sky_in_weather(f.light.weather),
                flare: t.weather.flare.as_ref().filter(|_| f.layer.is_none()),
                truck_reflections: true,
                ground_fine_ft: None,
                view: Some(crate::vegetation::VegView { frustum: crate::occlusion::Frustum::new(&glam::Mat4::from_cols_array(&u.view_proj)), grass_ft: f32::INFINITY }),
                occlusion: t.occlusion.as_ref().filter(|(o, _, _)| o.active && f.layer.is_none()).map(|(o, solid, blend)| (o, solid, blend, asking)),
                ssr: self.ssr.as_ref().map(|s| s.read_group()),
                real_sky: self.real_sky.as_ref().filter(|_| f.layer.is_none()).map(|r| (r, true)),
            }
        });
        if let (Some((p, _)), Some(w), true) = (sun_pass, &race, u.shadow.params[0] > 0.0) {
            p.trace(&self.queue, &mut encoder, crate::sun_pass::Picture::Race, drawn_proj * view, eye, timer, crate::timing::SUN, |pass| draw_solid(w, pass, scenery_seen(w).as_deref(), true, &mut stats));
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
            if let (Some(t), Some(w)) = (&self.track, &race) {
                draw_world(w, &mut pass, &mut stats);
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
            let target = GlowTarget { view: glow_at.view, resolve: if after_lamps { None } else { glow_at.resolve }, depth: depth_view, keep_depth: glare_depth || after_lamps || rt_history_depth };
            let shafts = self.shafts.as_ref().map(|b| (&b.0, shaft_ranges.as_slice(), mapped_beams));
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
            let post_light = crate::post::PostLight {
                sun: [u.sun[0], u.sun[1], u.sun[2], u.shadow.params[0]],
                sun_light: [u.sun_light[0], u.sun_light[1], u.sun_light[2], self.visuals.light as u32 as f32],
                sky: [u.sky_light[0], u.sky_light[1], u.sky_light[2], u.light[3]],
                // Without Natural light the sun's and the ambient light's colours are the track's tint on the game's
                // white lights (`light_rig::tint_light`).
                ground: [u.ground_light[0], u.ground_light[1], u.ground_light[2], u.sun[3]],
                glow_cut: crate::light_rig::glow_cut(f.light.weather, self.visuals.night_glow),
            };
            let unshifted_clouds = f.layer.is_none() && self.real_sky.as_ref().is_some_and(|r| r.unshifted_clouds());
            p.write(&self.queue, drawn_proj, view, taa_frame, motion_valid, post_light, unshifted_clouds);
            let rays = self.track.as_ref().and_then(|t| t.rt_post.as_ref());
            stats.draw_calls += p.run(&mut encoder, &target, &hud_target, timer, rays);
        }
        // The sun's lens flare over the finished frame (sun-flare.js `render`), under the HUD.
        if let (Some(t), None) = (&self.track, f.layer) {
            if let Some(fl) = &t.weather.flare {
                let scene_depth = self.post.as_ref().filter(|_| post_on).map_or(&self.depth, |p| p.depth());
                fl.draw_layers(&self.device, scene_depth, &mut encoder, &hud_target, &t.truck_group, &mut stats);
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
        let submitted = crate::queue_gate::submit(&self.queue, std::iter::once(encoder.finish()));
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
        crate::queue_gate::submit(&self.queue, std::iter::once(enc.finish()));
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
        crate::queue_gate::submit(&self.queue, std::iter::once(encoder.finish()));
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
    /// How near the eye a ground chunk is drawn fine, feet (the water's mirror's); None as the eye's.
    ground_fine_ft: Option<f64>,
    /// What this picture sees. The plants' chunks out of it are left out (vegetation.rs), and in a picture without
    /// `occlusion` the placed models and the ground's chunks too, as three.js culls each mesh for whatever camera draws
    /// it (`frustumCulled`). None for all of them.
    view: Option<crate::vegetation::VegView>,
    /// The race camera's picture with Skip hidden scenery (occlusion.rs): the culled bundles, the chunks left out, and
    /// this frame's boxes asked after the solid scene.
    occlusion: Option<(&'a crate::occlusion::Occlusion, &'a Bundles, &'a Bundles, Option<crate::occlusion::Asking>)>,
    /// Screen-Space Reflections bind group (group 3 for water and rain puddles; disabled group in mirrors and VR).
    ssr: Option<&'a wgpu::BindGroup>,
    /// The realistic sky in the game's dome's place (real_sky.rs), and whether this is the eye's own picture (its own
    /// clouds) or another's (the mirrors', the headset's: the round picture's).
    real_sky: Option<(&'a crate::real_sky::RealSky, bool)>,
}

/// The trucks' solid or blended parts into `pass`: their bodies, wheels and loose parts, the dented ones from their own
/// vertices, the ribbons and the 3D cockpit. `sun`: as the ray-traced sun's pass draws them before the world (sun_pass.rs).
fn draw_trucks(w: &WorldDraw, pass: &mut wgpu::RenderPass, blended: bool, sun: bool, stats: &mut FrameStats) {
    let t = w.t;
    pass.set_bind_group(0, &t.truck_group, &[]);
    let pipeline = |key: PipeKey| if sun { w.pipelines.set.sun(false, key) } else { Some(w.pipelines.world(false, key)) };
    let bind_group2 = |pass: &mut wgpu::RenderPass, key: PipeKey| {
        if sun {
            // The plain pipelines' groups are enough (`sun_pipeline`).
        } else if key.pbr {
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
            let Some(p) = pipeline(dr.key) else { continue };
            pass.set_pipeline(p);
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
            let Some(p) = pipeline(dr.key) else { continue };
            pass.set_pipeline(p);
            pass.set_bind_group(1, &t.arrays[dr.array], &[]);
            bind_group2(pass, dr.key);
            pass.draw_indexed(dr.first_index..dr.first_index + dr.index_count, 0, slot..slot + 1);
            stats.draw_calls += 1;
            stats.triangles += (dr.index_count / 3) as u64;
        }
    }
    // The parts that came off dented, each from its own vertices, which start at its first in the body.
    for &(slot, id, model, part) in &w.parts.loose_now {
        let (Some(buf), Some((verts, draws))) = (w.parts.loose.get(&id), t.trucks.get(model).and_then(|m| m.parts.get(part))) else { continue };
        pass.set_vertex_buffer(0, buf.slice(..));
        for dr in draws.iter().filter(|dr| dr.key.blended == blended) {
            let Some(p) = pipeline(dr.key) else { continue };
            pass.set_pipeline(p);
            pass.set_bind_group(1, &t.arrays[dr.array], &[]);
            bind_group2(pass, dr.key);
            pass.draw_indexed(dr.first_index..dr.first_index + dr.index_count, -(verts.start as i32), slot..slot + 1);
            stats.draw_calls += 1;
            stats.triangles += (dr.index_count / 3) as u64;
        }
    }
    if !blended && !w.ribbon_draws.is_empty() {
        if let Some((buf, _)) = &w.parts.ribbons {
            pass.set_vertex_buffer(0, buf.slice(..));
            for &(array, key, first, count, slot) in w.ribbon_draws {
                let Some(p) = pipeline(key) else { continue };
                pass.set_pipeline(p);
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
            let Some(p) = pipeline(dr.key) else { continue };
            pass.set_pipeline(p);
            pass.set_bind_group(1, &t.arrays[dr.array], &[]);
            bind_group2(pass, dr.key);
            pass.draw_indexed(dr.first_index..dr.first_index + dr.index_count, dr.base_vertex, *slot..*slot + 1);
            stats.draw_calls += 1;
            stats.triangles += (dr.index_count / 3) as u64;
        }
    }
}

/// Which of the placed models a picture that is not the race camera's sees, by world copy (occlusion.rs `seen_by`); None
/// where the bundles are drawn.
fn scenery_seen(w: &WorldDraw) -> Option<Vec<Option<Vec<bool>>>> {
    let (v, o) = w.view.as_ref().filter(|_| w.occlusion.is_none()).zip(w.t.occlusion.as_ref().map(|o| &o.0))?;
    Some((0..w.t.solid.len()).map(|k| o.seen_by(&v.frustum, k, w.copies[k])).collect())
}

/// The solid world into `pass`: the placed models (those `seen`, `scenery_seen`), the trucks and the cockpit, the ground,
/// the plants. `sun`: as the ray-traced sun's pass draws them before the world (sun_pass.rs), what traces its own rays
/// left out and nothing faded.
fn draw_solid(w: &WorldDraw, pass: &mut wgpu::RenderPass, seen: Option<&[Option<Vec<bool>>]>, sun: bool, stats: &mut FrameStats) {
    let t = w.t;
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
    // Another picture (a mirror's, an eye's, a replay's) draws only the models it sees, one by one (`draw_seen`).
    let solid = if sun { &t.sun_solid } else { w.occlusion.map_or(&t.solid, |o| o.1) };
    let every = (sun && w.occlusion.is_none() && seen.is_none()).then(|| vec![true; t.scenery.statics.len()]);
    for k in (0..t.solid.len()).filter(|&k| shown(k)) {
        let one_by_one = match (seen, &every) {
            (Some(seen), _) => Some(seen[k].as_deref()),
            (None, Some(every)) => Some(Some(every.as_slice())),
            _ => None,
        };
        if let Some(seen) = one_by_one.filter(|_| sun || !fades(k)) {
            t.scenery.draw_seen(pass, &w.pipelines.set, t, false, k as u32, seen, sun, stats);
            continue;
        }
        let Some(b) = (if fades(k) && !sun { t.fading.get(k) } else { solid.get(k) }) else { continue };
        pass.execute_bundles(std::iter::once(&b.0));
        stats.draw_calls += b.1;
        stats.triangles += b.2;
    }
    draw_trucks(w, pass, false, sun, stats);
    // The ground after the rest of what is opaque (track-scene.js `GROUND_ORDER`), so it is not shaded under what stands
    // in front of it (ground.rs).
    if let Some(g) = &t.ground {
        let fade = w.fade_from.filter(|_| !t.fading.is_empty()).map(|(_, start, _)| (start as f64, std::array::from_fn(fades)));
        let hidden = w.occlusion.map(|o| move |c: usize, k: usize| o.0.chunk_hidden(c, k));
        let ground_seen = w.view.as_ref().filter(|_| w.occlusion.is_none()).map(|v| g.chunks_seen(&v.frustum, w.copies));
        let unseen = ground_seen.as_ref().map(|seen| move |c: usize, k: usize| seen.get(c).is_some_and(|m| m & (1 << k) == 0));
        let hidden: Option<&dyn Fn(usize, usize) -> bool> = match (&hidden, &unseen) {
            (Some(h), _) => Some(h),
            (None, Some(u)) => Some(u),
            (None, None) => None,
        };
        let (calls, triangles) = g.draw(pass, &t.static_group, &t.vertices, &t.indices, w.copies, t.water_bed.as_ref().map(|b| &b.group), w.ssr, fade, hidden, w.ground_fine_ft, sun);
        stats.draw_calls += calls;
        stats.triangles += triangles;
    }
    // 4x4 Evolution's trees after the ground (track-scene.js `FOREST_ORDER`), its grass and AI life's birds.
    if let Some(fo) = &t.forest {
        let (calls, triangles) = fo.draw(pass, &t.static_group, &t.arrays, &t.vertices, &t.indices, sun);
        stats.draw_calls += calls;
        stats.triangles += triangles;
    }
    // These trace their own rays (sun_pass.rs).
    if let Some(g) = t.evo_grass.as_ref().filter(|_| !sun) {
        let (calls, triangles) = g.draw(pass, &t.static_group);
        stats.draw_calls += calls;
        stats.triangles += triangles;
    }
    if let Some(l) = t.evo_life.as_ref().filter(|_| !sun) {
        let (calls, triangles) = l.draw(pass, &t.static_group, &t.arrays, &t.vertices, &t.indices);
        stats.draw_calls += calls;
        stats.triangles += triangles;
    }
    // The pterodactyl (heli.rs), by the birds' morph drawer.
    if let Some((l, _, _)) = t.heli.as_ref().and_then(|h| h.teryl.as_ref()).filter(|_| !sun) {
        let (calls, triangles) = l.draw(pass, &t.static_group, &t.arrays, &t.vertices, &t.indices);
        stats.draw_calls += calls;
        stats.triangles += triangles;
    }
    // Community Patch 4's trees and grass after the ground, as the forest (vegetation.js `VEGETATION_ORDER`).
    if let Some(v) = &t.vegetation {
        let (calls, triangles) = v.draw(pass, &t.static_group, &t.arrays, &t.vertices, &t.indices, w.view.as_ref(), sun);
        stats.draw_calls += calls;
        stats.triangles += triangles;
    }
}

/// The world into `pass`: the sky and backdrops, the solid world, the trucks and the 3D cockpit, what is seen through,
/// the drag strip's lines.
fn draw_world(w: &WorldDraw, pass: &mut wgpu::RenderPass, stats: &mut FrameStats) {
    let t = w.t;
    // Under the water there is no sky (race.js: `sky.visible = weatherScene.skyShown`).
    let sky_shown = !w.water.is_some_and(|x| x.eye_under()) && w.sky_weather;
    let sky = |pass: &mut wgpu::RenderPass, stats: &mut FrameStats| {
        // Fog and snow suppress the dome. Keep the diffuse patch behind
        // geometry without restoring a sky texture or distant backdrops.
        if !w.sky_weather && !w.water.is_some_and(|x| x.eye_under()) {
            if let Some(fl) = w.flare {
                fl.draw_disc(pass, &t.truck_group, stats);
            }
        }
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
    // Not in a weather without a sky (`sky_in_weather`): the fog hides the far land as it hides the sky.
    let backdrops_first = w.backdrops && w.sky_weather && !t.backdrops.is_empty();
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
    let seen = scenery_seen(w);
    draw_solid(w, pass, seen.as_deref(), false, stats);
    // Once the solid scene is drawn, the boxes asked of the GPU (occlusion.js `ask`, after `GROUND_ORDER`).
    if let Some((o, _, _, Some(a))) = w.occlusion {
        stats.draw_calls += o.ask(pass, &t.static_group, a);
    }
    // The water (water.rs), seen through, before the blended scenery.
    if let Some(water) = w.water {
        let mut draw = |pass: &mut wgpu::RenderPass| {
            let (calls, triangles) = water.draw(pass, &t.static_group, w.ssr, w.weather);
            stats.draw_calls += calls;
            stats.triangles += triangles;
        };
        match w.occlusion {
            Some((o, _, _, Some(a))) => o.ask_water(pass, a, draw),
            _ => draw(pass),
        }
    }
    // Then what is seen through: blended scenery, the trucks' glass.
    let blend = w.occlusion.map_or(&t.blend, |o| o.2);
    for (k, b) in blend.iter().enumerate().filter(|(k, b)| shown(*k) && b.1 > 0) {
        if let Some(seen) = &seen {
            t.scenery.draw_seen(pass, &w.pipelines.set, t, true, k as u32, seen[k].as_deref(), false, stats);
            continue;
        }
        pass.execute_bundles(std::iter::once(&b.0));
        stats.draw_calls += b.1;
        stats.triangles += b.2;
    }
    draw_trucks(w, pass, true, false, stats);
    // MTM2's truck reflections (truck-reflection.js): each body drawn again in CLOUDENV, but not in the weathers without.
    if let (Some(tr), false, true) = (&t.truck_reflection, crate::truck_reflection::no_truck_reflection(w.weather), w.truck_reflections) {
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
fn draw_glow(encoder: &mut wgpu::CommandEncoder, target: GlowTarget, pipelines: &Pipelines, t: &Track, buf: Option<&wgpu::Buffer>, shafts: Option<(&wgpu::Buffer, &[std::ops::Range<u32>], u32)>, beam_depth: Option<&wgpu::BindGroup>, runs: &[crate::glow::GlowRun], timer: Option<&GpuTimer>, stats: &mut FrameStats) {
    let beam_depth = beam_depth.filter(|_| pipelines.set.shaft_depth);
    let shafts = shafts.filter(|s| !s.1.is_empty() && (beam_depth.is_some() || !pipelines.set.shaft_depth));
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
    if let Some((sb, ranges, mapped)) = shafts {
        pass.set_bind_group(1, &t.arrays[0], &[]);
        if let Some(g) = beam_depth {
            pass.set_bind_group(2, g, &[]);
        }
        pass.set_vertex_buffer(0, sb.slice(..));
        // The beams with a map read it; those past them trace rays (glow.wgsl `RT_BEAM_MAPPED`).
        let split = if pipelines.set.shaft_mapped.is_some() { mapped * crate::glow::SHAFT_VERTS as u32 } else { 0 };
        for (pipe, lo, hi) in [(pipelines.set.shaft_mapped.as_ref(), 0, split), (Some(&pipelines.set.shaft), split, u32::MAX)] {
            let Some(p) = pipe else { continue };
            let mut set = false;
            for r in ranges {
                let (a, b) = (r.start.max(lo), r.end.min(hi));
                if a < b {
                    if !set {
                        pass.set_pipeline(p);
                        set = true;
                    }
                    pass.draw(a..b, 0..1);
                    stats.draw_calls += 1;
                    stats.triangles += ((b - a) / 3) as u64;
                }
            }
        }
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

/// For the desktop cockpit, camera-relative body and view rotation in double precision.
fn cockpit_camera_matrices(pose: &TruckPose, camera: &CameraInput) -> (DMat4, DMat4) {
    let m = pose.matrix.map(|v| v * pose.scale);
    let p = std::array::from_fn::<_, 3, _>(|i| pose.pos[i] - camera.position[i]);
    let relative = DMat4::from_cols_array_2d(&[
        [m[0], m[3], -m[6], 0.0],
        [m[1], m[4], -m[7], 0.0],
        [-m[2], -m[5], m[8], 0.0],
        [p[0], p[1], -p[2], 1.0],
    ]);
    let f = to_scene(camera.forward).normalize_or(DVec3::NEG_Z);
    let side = f.cross(to_scene(camera.up)).normalize_or(DVec3::X);
    let up = side.cross(f);
    let rotation = DMat4::from_cols_array_2d(&[
        [side.x, up.x, -f.x, 0.0],
        [side.y, up.y, -f.y, 0.0],
        [side.z, up.z, -f.z, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]);
    (relative, rotation)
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

/// The present mode of a window that mirrors a headset (`Renderer::present_as_asked`): one that never waits for the
/// display, Mailbox first (a mirror has no use for Immediate's lower latency, and Mailbox does not tear), then
/// Immediate, else `AutoNoVsync`.
fn mirror_present_mode(modes: &[wgpu::PresentMode]) -> wgpu::PresentMode {
    [wgpu::PresentMode::Mailbox, wgpu::PresentMode::Immediate].into_iter().find(|m| modes.contains(m)).unwrap_or(wgpu::PresentMode::AutoNoVsync)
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

pub(crate) fn downsample(src: &[u8], w: u32, h: u32, nw: u32, nh: u32) -> Vec<u8> {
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
    /// The texture cycles the parts run through, numbered from 1 in the vertices' flags.
    cycles: Vec<TextureCycle>,
}

/// A texture cycle (MRGL_TEXTURECYCLE): how many frames, and how long each lasts, seconds.
type TextureCycle = (u8, f32);

/// How long a frame lasts where the record gives none (track-scene.js `TEXTURE_CYCLE_FRAME_S`).
const TEXTURE_CYCLE_FRAME_S: f64 = 1.0 / 15.0;
/// How many cycles a scene tells apart: the vertices' five bits, 0 for none.
const TEXTURE_CYCLES: usize = 31;

/// The frame each cycle shows at `time_s`, four a vector, the first (0: no cycle) always 0.
pub(crate) fn cycle_frames(cycles: &[TextureCycle], time_s: f64) -> [[f32; 4]; 8] {
    let mut out = [[0.0; 4]; 8];
    for (i, &(frames, seconds)) in cycles.iter().take(TEXTURE_CYCLES).enumerate() {
        let seconds = if seconds > 0.0 { seconds as f64 } else { TEXTURE_CYCLE_FRAME_S };
        out[(i + 1) / 4][(i + 1) % 4] = ((time_s / seconds).floor() as u64 % frames.max(1) as u64) as f32;
    }
    out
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

    /// The number of a material's texture cycle, 0 for none. Past `TEXTURE_CYCLES`, one with as many frames, else still.
    fn register_cycle(&mut self, m: &Material) -> u32 {
        if m.frames < 2 {
            return 0;
        }
        let cycle = (m.frames, m.frame_seconds);
        let at = self.cycles.iter().position(|c| *c == cycle).or_else(|| {
            if self.cycles.len() < TEXTURE_CYCLES {
                self.cycles.push(cycle);
                return Some(self.cycles.len() - 1);
            }
            self.cycles.iter().position(|c| c.0 == m.frames)
        });
        at.map_or(0, |i| i as u32 + 1)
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
/// lighting packed in `flags` (its texture cycle's number is `Geometry::add`'s).
pub(crate) fn material_vertex(mat: &Material, pos: [f32; 3], uv: [f32; 2], normal: Option<[f32; 3]>, vc: [u8; 4]) -> Vertex {
    let color = std::array::from_fn(|k| ((vc[k] as u32 * mat.color[k] as u32) / 255) as u8);
    // A layer is under 256 (track_scene.rs `MAX_LAYERS`): bits 8 to 15 hold the alpha test and the emissive light.
    let layer = mat.texture.map(|t| t.layer).unwrap_or(0) & 0xff;
    // The fourth value in the lamp bits identifies the stock cockpit selector, not a start lamp.
    let lamp = if mat.gear_selector { 3 } else { match mat.lamp {
        None => 0,
        Some(StartLamp::Red) => 1,
        Some(StartLamp::Green) => 2,
    } };
    let (lit, smooth) = match mat.lighting {
        Lighting::Unlit => (0, 0),
        Lighting::Flat => (1, 0),
        Lighting::Smooth => (1, normal.is_some() as u32),
    };
    Vertex {
        pos,
        uv,
        color,
        ext: mat.cp3.map(|c| cp3_words(&c)).unwrap_or([0; 2]),
        flags: layer | ((mat.alpha_ref.min(15) as u32) << 8) | ((mat.emissive.min(15) as u32) << 12) | (lamp << 16) | ((mat.cutout as u32) << 18) | (lit << 19) | (smooth << 20) | ((mat.weather_shade as u32) << 26) | ((mat.translucency.min(16) as u32) << 27),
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
        let mut cycles = vec![0u32; n];
        for p in &m.parts {
            let pbr_id = p.material.pbr.as_ref().map(|pm| self.register_pbr(pm));
            let cycle = self.register_cycle(&p.material);
            for &i in &m.indices[p.first_index as usize..(p.first_index + p.index_count) as usize] {
                if let Some(slot) = material.get_mut(i as usize) {
                    *slot = p.material;
                    pbr_ids[i as usize] = pbr_id;
                    cycles[i as usize] = cycle;
                }
            }
        }
        for (i, mat) in material.iter().enumerate() {
            let vc = if m.colors.len() >= (i + 1) * 4 { [m.colors[i * 4], m.colors[i * 4 + 1], m.colors[i * 4 + 2], m.colors[i * 4 + 3]] } else { [255; 4] };
            let uv = if m.uvs.len() >= (i + 1) * 2 { [m.uvs[i * 2], m.uvs[i * 2 + 1]] } else { [0.0, 0.0] };
            let normal = (m.normals.len() >= (i + 1) * 3).then(|| [m.normals[i * 3], m.normals[i * 3 + 1], m.normals[i * 3 + 2]]);
            let mut v = material_vertex(mat, [m.positions[i * 3], m.positions[i * 3 + 1], m.positions[i * 3 + 2]], uv, normal, vc);
            v.flags |= cycles[i] << 21;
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

/// The chain of passes and the world's pipelines `visuals` ask for: at the window's size (`config`, its formats'
/// `sample_counts`), or at a headset's `eyes`.
fn chain_of(eyes: Option<Eyes>, config: &wgpu::SurfaceConfiguration, sample_counts: &[(wgpu::TextureFormat, wgpu::TextureFormatFeatureFlags); 2], visuals: &RenderVisuals) -> ([u32; 2], crate::post::Chain, SetKey) {
    if let Some(xr) = eyes {
        let mut vr_vis = visuals.traced(false);
        vr_vis.on.lens = false;
        vr_vis.gtao = false;
        vr_vis.ssr = false;
        vr_vis.taau = false;
        let key = SetKey { format: xr.eye_format(), samples: xr.eye_samples(), defines: vr_vis.defines() };
        let chain = crate::post::Chain { lens: false, samples: 1, taa: false, taau: false, gtao: false, rtao: false, rtgi: false, gi_quality: 0, ssr: false, rcas: false, spatial: None, scaled: false };
        return (xr.eye_size(), chain, key);
    }
    let (chain, key) = set_key(config, sample_counts, visuals);
    (crate::post::scene_size([config.width, config.height], visuals.render_scale), chain, key)
}

/// The chain of passes and the world's pipelines `visuals` ask for in a window configured so.
fn set_key(config: &wgpu::SurfaceConfiguration, counts: &[(wgpu::TextureFormat, wgpu::TextureFormatFeatureFlags); 2], visuals: &RenderVisuals) -> (crate::post::Chain, SetKey) {
    let size = crate::post::scene_size([config.width, config.height], visuals.render_scale);
    let supported = |f: wgpu::TextureFormat, n: u32| counts.iter().any(|(g, flags)| *g == f && flags.sample_count_supported(n));
    let chain = crate::post::Chain::new(visuals, size, supported, config.format);
    let key = SetKey { format: chain.scene_format(config.format), samples: chain.samples, defines: crate::sun_pass::marked(visuals.defines(), chain.samples) };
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
            // The sun's shadow cascades and their compared sampler (in the vertex stage too: the dust's light).
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Depth, view_dimension: wgpu::TextureViewDimension::D2Array, multisampled: false },
                count: None,
            },
            wgpu::BindGroupLayoutEntry { binding: 3, visibility: wgpu::ShaderStages::VERTEX_FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison), count: None },
        ]
        .into_iter()
        // The fog as a volume (atmosphere.rs): its state, noises, floor and the fog along every way.
        .chain(crate::atmosphere::layout_entries())
        // The scene the rays see (rt.rs), on a device that traces them (in the vertex stage too: the dust's light).
        .chain(if traces { crate::rt::layout_entries(wgpu::ShaderStages::VERTEX_FRAGMENT).into_iter().chain(crate::rt::beam_layout_entries(wgpu::ShaderStages::FRAGMENT)).chain([crate::sun_pass::layout_entry()]).collect() } else { Vec::new() })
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
    let mut modules: HashMap<(bool, bool, bool, bool), wgpu::ShaderModule> = HashMap::new();
    let mut out = HashMap::new();
    for pk in keys {
        let m = (pk.coverage, pk.cp3, pk.pbr, pk.sun_key().is_some());
        if let std::collections::hash_map::Entry::Vacant(e) = modules.entry(m) {
            e.insert(shaders.module(d, WORLD, &world_defines(key, copies, pk, true))?);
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
    /// scenery, occlusion.rs) each draw is indirect, its arguments in `args` at copy `copy`'s row of the statics. `sun`: as
    /// the ray-traced sun's pass draws it before the world (sun_pass.rs).
    #[allow(clippy::too_many_arguments)]
    fn record_one(&self, d: &wgpu::Device, set: &WorldSet, group: &wgpu::BindGroup, (vertices, indices): (&wgpu::Buffer, &wgpu::Buffer), arrays: &[wgpu::BindGroup], blended: bool, copy: u32, fading: Option<&HashMap<PipeKey, wgpu::RenderPipeline>>, args: Option<&wgpu::Buffer>, sun: bool) -> (wgpu::RenderBundle, u32, u64) {
        let mut enc = d.create_render_bundle_encoder(&wgpu::RenderBundleEncoderDescriptor {
            label: Some(if blended { "blended scenery" } else { "static scenery" }),
            color_formats: &[Some(if sun { crate::sun_pass::STARTS } else { set.key.format })],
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
            let before = if sun { set.sun(self.copies, dr.key) } else { None };
            if sun && before.is_none() {
                continue;
            }
            if last != Some((dr.key, dr.array)) {
                enc.set_pipeline(before.or_else(|| fading.and_then(|f| f.get(&dr.key).or_else(|| f.get(&PipeKey { coverage: false, ..dr.key })))).unwrap_or_else(|| set.world(self.copies, dr.key)));
                enc.set_bind_group(1, &arrays[dr.array], &[]);
                if sun {
                    // The plain pipelines' groups are enough (`sun_pipeline`).
                } else if let (true, Some(g)) = (dr.key.pbr, self.pbr_group.as_ref()) {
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
        if let (false, 0, Some((lb, n)), false) = (blended, copy, &self.lines, sun) {
            enc.set_pipeline(&set.line);
            enc.set_vertex_buffer(0, lb.slice(..));
            enc.draw(0..*n, 0..1);
            draws += 1;
        }
        (enc.finish(&wgpu::RenderBundleDescriptor { label: None }), draws, triangles)
    }

    /// One copy's scenery drawn as `record_one` records it, but only the statics `seen` says (occlusion.rs `seen_by`;
    /// None for none): for the pictures the race camera's bundles are not culled for. `sun`: as the ray-traced sun's pass
    /// draws it before the world (sun_pass.rs).
    #[allow(clippy::too_many_arguments)]
    fn draw_seen(&self, pass: &mut wgpu::RenderPass, set: &WorldSet, t: &Track, blended: bool, copy: u32, seen: Option<&[bool]>, sun: bool, stats: &mut FrameStats) {
        let Some(seen) = seen else { return };
        pass.set_bind_group(0, &t.static_group, &[]);
        pass.set_vertex_buffer(0, t.vertices.slice(..));
        pass.set_index_buffer(t.indices.slice(..), wgpu::IndexFormat::Uint32);
        let mut last: Option<(PipeKey, usize)> = None;
        for ((dr, base, count), _) in self.statics.iter().zip(seen).filter(|((dr, _, _), seen)| dr.key.blended == blended && **seen) {
            if last != Some((dr.key, dr.array)) {
                let Some(pipeline) = (if sun { set.sun(self.copies, dr.key) } else { Some(set.world(self.copies, dr.key)) }) else { continue };
                pass.set_pipeline(pipeline);
                pass.set_bind_group(1, &t.arrays[dr.array], &[]);
                if sun {
                    // The plain pipelines' groups are enough (`sun_pipeline`).
                } else if let (true, Some(g)) = (dr.key.pbr, self.pbr_group.as_ref()) {
                    pass.set_bind_group(2, g, &[]);
                } else if let (true, Some(g)) = (dr.key.cp3, self.cp3_group.as_ref()) {
                    pass.set_bind_group(2, g, &[]);
                }
                last = Some((dr.key, dr.array));
            }
            let at = copy * self.instance_count + base;
            pass.draw_indexed(dr.first_index..dr.first_index + dr.index_count, dr.base_vertex, at..at + count);
            stats.draw_calls += 1;
            stats.triangles += (dr.index_count / 3) as u64 * *count as u64;
        }
        if let (false, 0, Some((lb, n)), false) = (blended, copy, &self.lines, sun) {
            pass.set_pipeline(&set.line);
            pass.set_vertex_buffer(0, lb.slice(..));
            pass.draw(0..*n, 0..1);
            stats.draw_calls += 1;
        }
    }

    /// The bundles with `set`'s pipelines (`fade` the faded ones, with the dissolve): solid, blended, faded.
    fn record(&self, d: &wgpu::Device, set: &WorldSet, group: &wgpu::BindGroup, buffers: (&wgpu::Buffer, &wgpu::Buffer), arrays: &[wgpu::BindGroup], fade: Option<&HashMap<PipeKey, wgpu::RenderPipeline>>) -> (Bundles, Bundles, Bundles) {
        let record = |blended: bool, copy: u32, fading: Option<&HashMap<PipeKey, wgpu::RenderPipeline>>| self.record_one(d, set, group, buffers, arrays, blended, copy, fading, None, false);
        let n_copies = if self.copies { 9 } else { 1 };
        let solid = (0..n_copies).map(|k| record(false, k, None)).collect();
        let blend = (0..n_copies).map(|k| record(true, k, None)).collect();
        let fading = fade.map(|f| (0..n_copies).map(|k| record(false, k, Some(f))).collect()).unwrap_or_default();
        (solid, blend, fading)
    }

    /// The race camera's bundles with Skip hidden scenery (occlusion.rs): solid and blended, every draw indirect from
    /// `args`; and where the ray-traced sun has a pass of its own, the solid ones as it draws them.
    fn record_culled(&self, d: &wgpu::Device, set: &WorldSet, group: &wgpu::BindGroup, buffers: (&wgpu::Buffer, &wgpu::Buffer), arrays: &[wgpu::BindGroup], args: &wgpu::Buffer) -> (Bundles, Bundles, Bundles) {
        let n_copies = if self.copies { 9 } else { 1 };
        let record = |blended: bool, sun: bool| (0..n_copies).map(|k| self.record_one(d, set, group, buffers, arrays, blended, k, None, Some(args), sun)).collect();
        (record(false, false), record(true, false), if set.key.sun_pass() { record(false, true) } else { Vec::new() })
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
            // One ground map: the weather's where it made one (precipitation.rs, with or without the volume).
            shared_ground: precipitation.as_ref().and_then(|p| p.ground_view.as_ref()),
            detail: scene.water.as_ref().and_then(|w| w.detail.as_ref()),
            cloud: i.cloud.as_ref(),
            ground_tone,
            land_tones: scene.water.as_ref().and_then(|w| w.land_tones.as_deref()),
            wraps: !scene.single_copy,
            ssr: i.visuals.ssr,
            realistic: i.visuals.water_real,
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
/// the far fade (`fade`), and the ray-traced sun's rays from their own pass for what is solid (sun_pass.rs).
fn world_defines(key: &SetKey, copies: bool, pk: PipeKey, fade: bool) -> Vec<&'static str> {
    let PipeKey { coverage, cp3, pbr, .. } = pk;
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
    if key.sun_pass() && pk.sun_key().is_some() {
        defs.push("SUN_SEEN");
    }
    defs
}

/// The defines of world.wgsl for the pipeline that draws the solid key `k` (`PipeKey::sun_key`) before the world for the
/// ray-traced sun's rays (sun_pass.rs).
fn sun_defines(key: &SetKey, copies: bool, k: PipeKey) -> Vec<&'static str> {
    let mut defs = crate::sun_pass::pre_defines(&world_defines(key, copies, PipeKey { cp3: false, ..k }, false));
    if k.cp3 {
        defs.push("SUN_PRE_ALL");
    }
    defs
}

/// That pipeline. The plain world's groups (`layout`) are enough: neither Community Patch 3's shading nor a PBR
/// material's moves a vertex or cuts a texel out.
fn sun_pipeline(d: &wgpu::Device, layout: &wgpu::PipelineLayout, module: &wgpu::ShaderModule, k: PipeKey) -> wgpu::RenderPipeline {
    crate::sun_pass::PrePipeline { label: "world, the sun's rays", layout, module, vertex: world_vertex_layout(), double_sided: k.double_sided, bias: depth_bias(k) }.build(d)
}

/// Toward the eye, as three.js's polygonOffsetUnits -2 (the road over the ground it lies on).
fn depth_bias(pk: PipeKey) -> wgpu::DepthBiasState {
    if pk.bias { wgpu::DepthBiasState { constant: -2, slope_scale: -1.0, clamp: 0.0 } } else { Default::default() }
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
            bias: depth_bias(pk),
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
    // Where the ray-traced sun has a pass of its own (sun_pass.rs): the solid keys' shaders, which read it, and the ones
    // that draw them before the world for it, by (copies, coverage).
    let mut rays: HashMap<(bool, bool), (wgpu::ShaderModule, wgpu::ShaderModule)> = HashMap::new();
    if key.sun_pass() {
        for copies in [false, true] {
            for coverage in [false, true].into_iter().filter(|&c| !c || clean_edges) {
                let pk = PipeKey { coverage, ..Default::default() };
                let lit = shaders.module(d, WORLD, &world_defines(&key, copies, pk, false)).map_err(RenderError::Shader)?;
                let before = shaders.module(d, WORLD, &sun_defines(&key, copies, pk)).map_err(RenderError::Shader)?;
                rays.insert((copies, coverage), (lit, before));
            }
        }
    }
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
        Before(bool, PipeKey),
        Backdrop(bool),
        Sky,
        Line,
        Glow,
        Shaft,
        ShaftMapped,
    }
    let before: Vec<Job> = keys.iter().filter(|(c, k)| !k.blended && rays.contains_key(&(*c, k.coverage))).map(|&(c, k)| Job::Before(c, k)).collect();
    let jobs: Vec<Job> = keys
        .into_iter()
        .map(|(c, k)| Job::World(c, k))
        .chain(before)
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
        Job::World(copies, k) => *copies as u8 | ((!k.blended && !rays.is_empty()) as u8) << 4,
        Job::Before(copies, _) => *copies as u8 | 1 << 5,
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
                _ if !pk.blended && rays.contains_key(&(copies, pk.coverage)) => &rays[&(copies, pk.coverage)].0,
                (true, true) => clean_copies.as_ref().unwrap_or(&world_copies),
                (true, false) => clean_once.as_ref().unwrap_or(&world_once),
                (false, true) => &world_copies,
                (false, false) => &world_once,
            };
            (Some((copies, pk)), world_pipeline(d, &WorldLayouts { plain: world_layout, cp3: world_layout, pbr: world_layout }, module, &key, pk, false))
        }
        Job::Before(copies, pk) => (Some((copies, pk)), sun_pipeline(d, world_layout, &rays[&(copies, pk.coverage)].1, pk)),
        Job::Backdrop(blend) => (None, make(if blend { "backdrop blended" } else { "backdrop" }, world_layout, &backdrop, &world_vb, tl, None, blend, false, le, false, false)),
        Job::Sky => (None, make("sky", sky_pl, &sky, &sky_vb, tl, None, false, false, le, false, false)),
        Job::Line => (None, make("lines", line_pl, &line, &line_vb, wgpu::PrimitiveTopology::LineList, None, false, true, le, false, false)),
        Job::Glow => (None, glow_pipe()),
        Job::Shaft => (None, shaft_pipe(&glow)),
        Job::ShaftMapped => (None, shaft_pipe(glow_mapped.as_ref().unwrap_or(&glow))),
    });
    let (mut world, mut sun) = (HashMap::new(), HashMap::new());
    let mut rest = Vec::new();
    for (k, p) in built {
        match k {
            // The world's own come first (`jobs`), then the same keys drawn before it.
            Some(k) if world.contains_key(&k) => {
                sun.insert(k, p);
            }
            Some(k) => {
                world.insert(k, p);
            }
            None => rest.push(p),
        }
    }
    let shaft_mapped = if glow_mapped.is_some() { rest.pop() } else { None };
    let [backdrop, backdrop_blend, sky, line, glow, shaft]: [wgpu::RenderPipeline; 6] = rest.try_into().map_err(|_| RenderError::Shader("the world's pipelines".into()))?;
    Ok(WorldSet { key, glow, shaft, shaft_mapped, shaft_depth, world, backdrop, backdrop_blend, sky, line, sun })
}

#[cfg(test)]
mod present_mode_tests {
    use super::*;
    use wgpu::PresentMode::*;

    #[test]
    fn a_moved_prop_keeps_its_share_and_sheds_its_snow() {
        let ms = MovingSlot { slot: 3, scale: [1.0; 3], facing: false, object: 0, placed: Mat4::IDENTITY, snow: Some(prop_snow_word(0.5)) };
        assert_eq!(ms.moved_info(10.0), [PROP_SNOW, 1, 0, 128 | (40 << 8)]);
        // Moved at the very start, it is still told from one that never was.
        assert_eq!(ms.moved_info(0.0)[3] >> 8, 1);
        assert_eq!(MovingSlot { snow: None, facing: true, ..ms }.moved_info(10.0), [1, 1, 0, 0]);
    }

    #[test]
    fn a_normals_length_says_how_open_it_is() {
        let v = |n: [f32; 3]| Vertex { normal: n, ..Zeroable::zeroed() };
        let mut vs = [v([0.0, 2.0, 0.0]), v([0.0, 1.0, 0.0]), v([0.0, 0.0, 1.0]), v([0.0; 3])];
        mark_open(&mut vs, &[1.0, 0.0, 0.0, 0.0]);
        let long: Vec<f32> = vs.iter().map(|v| Vec3::from(v.normal).length()).collect();
        assert_eq!(long, [1.0, 0.3, 1.0, 0.3]);
    }

    #[test]
    fn own_roof_cockpit_shield_preserves_world_lighting() {
        let initial = crate::rt::BeamFrame { light: [3.0, 2.0, 1.0, 1.0], ..Default::default() };
        for (roof, source, cockpit, shielded) in [
            (true, Some(2), Some(2), true),
            (false, Some(2), Some(2), false),
            (true, Some(1), Some(2), false),
            (true, Some(2), None, false),
            (true, None, None, false),
        ] {
            let mut beam = initial;
            shield_cockpit_roof(&mut beam, roof, source, cockpit);
            assert_eq!(beam.light, [3.0, 2.0, 1.0, if shielded { 2.0 } else { 1.0 }]);
            assert_eq!(beam.shape, initial.shape);
            assert_eq!(crate::rt::surface_light_end(&[beam]), 1);
        }
        let mut inactive = crate::rt::BeamFrame::default();
        shield_cockpit_roof(&mut inactive, true, Some(2), Some(2));
        assert_eq!(inactive.light, [0.0; 4]);
        let pool = PoolLight { roof_only: true, cabin_blocked: true, intensity: 1.0, ..Default::default() };
        let fallback = configured_headlight_pool(pool, false, omc_rules::settings::LightingSettings::modern()).unwrap();
        assert!(fallback.cabin_blocked);
        let (_, _, _, colour, _) = pool_uniform(&[fallback, PoolLight::default()], true, 1.0);
        assert_eq!((colour[0][3], colour[1][3]), (1.0, 0.0));
    }

    #[test]
    fn lighting_blends_heads_without_affecting_beacons() {
        use omc_rules::settings::LightingSettings;
        let d = LightingSettings::default();
        let m = LightingSettings::modern();
        let l = LightingSettings { headlight_width: 50, headlight_range: 150, ..d };
        let p = PoolLight { distance: 300.0, intensity: 8.0, vehicle: true, ..Default::default() };
        assert_eq!(configured_headlight_pool(p, true, d), None);
        assert_eq!(configured_headlight_pool(p, false, d), Some(p));
        assert_eq!(configured_headlight_pool(p, true, l), None);
        assert_eq!(configured_headlight_pool(p, true, m), None);
        let fallback = configured_headlight_pool(p, false, l).unwrap();
        assert_eq!(fallback.distance, 450.0);
        assert_eq!(fallback.intensity, 8.0);
        assert!(fallback.vehicle);
        assert_eq!(configured_beacon_pool(p, d), Some(p));
        assert_eq!(configured_beacon_pool(p, LightingSettings { beacon_intensity: 0, ..d }), None);
        assert_eq!(configured_beacon_pool(p, m), Some(p));
        assert_eq!(configured_beacon_pool(p, LightingSettings { beacon_intensity: 50, ..l }), Some(p));
        let full = configured_beacon_pool(p, LightingSettings { beacon_intensity: 100, ..d }).unwrap();
        assert_eq!(full.intensity, 16.0);
        assert_eq!(full.distance, p.distance);
    }

    #[test]
    fn roof_lamps_retain_native_projection_at_every_headlight_width() {
        use omc_rules::settings::LightingSettings;
        let colour = [3.0, 2.0, 1.0];
        for width in [0, 50, 100] {
            for range in [100, 150, 200] {
                let l = LightingSettings { headlight_width: width, headlight_range: range, beam_softness: 100, ..LightingSettings::default() };
                assert_eq!(lamp_beam_adjustment(true, l), (1.0, 1.0));
                assert_eq!(lamp_beam_adjustment(false, l), (l.beam_length_scale(), l.beam_alpha()));
                let shape = [300.0, 1.0, 31.0, 0.1];
                let mut b = crate::rt::BeamFrame { shape, ..Default::default() };
                configure_mapped_lamp(&mut b, colour, true, true, l);
                assert_eq!(b.light, [3.0, 2.0, 1.0, 1.0]);
                assert_eq!(b.shape, shape);
                configure_mapped_lamp(&mut b, colour, false, true, l);
                assert_eq!(b.light, [0.0; 4]);
                let roof = PoolLight { roof_only: true, distance: 300.0, intensity: 8.0, ..Default::default() };
                assert_eq!(configured_headlight_pool(roof, true, l), None);
                assert_eq!(configured_headlight_pool(roof, false, l), Some(roof));
            }
        }
    }

    #[test]
    fn modern_headlights_do_not_hide_later_roof_lamps() {
        use omc_rules::settings::LightingSettings;
        use crate::rt::{BeamFrame, surface_light_end};
        let native = BeamFrame { shape: [300.0, 1.0, 31.0, 0.1], ..Default::default() };
        let no_surface = BeamFrame::default();
        let colour = [3.0, 2.0, 1.0];
        let mut previous_roof = None;
        for settings in [LightingSettings::default(), LightingSettings { headlight_width: 100, beam_softness: 100, ..LightingSettings::default() }] {
            let mut head = native;
            let mut roof = native;
            configure_mapped_lamp(&mut head, colour, true, false, settings);
            configure_mapped_lamp(&mut roof, colour, true, true, settings);
            let beams = [head, roof, no_surface];
            assert_eq!(surface_light_end(&beams), 2);
            assert_eq!(beams[1], roof);
            assert_eq!(roof.light[3], 1.0);
            if let Some(previous) = previous_roof {
                assert_eq!(roof, previous);
                assert!(head.shape[3] > native.shape[3]);
            }
            assert_eq!(head.light[3], 1.0);
            // Also test the original regression directly: an air-only beam before a mapped roof.
            assert_eq!(surface_light_end(&[no_surface, roof, no_surface]), 2);
            previous_roof = Some(roof);
            assert_eq!(surface_light_end(&[no_surface, no_surface]), 0);
            assert_eq!(surface_light_end(&[]), 0);
            assert_eq!(surface_light_end(&[roof, no_surface, roof]), 3);
        }
    }

    #[test]
    fn individual_headlights_remain_mapped_at_all_widths() {
        use omc_rules::settings::LightingSettings;
        let native = crate::rt::BeamFrame { lamp: [2.0, 3.0, 4.0, 0.0], shape: [300.0, 1.0, 31.0, 0.1], ..Default::default() };
        let mut previous = 0.0;
        for width in [0, 25, 50, 75, 100] {
            let l = LightingSettings { headlight_width: width, ..LightingSettings::default() };
            let mut head = native;
            configure_mapped_lamp(&mut head, [3.0, 2.0, 1.0], true, false, l);
            assert_eq!(head.light[3], 1.0);
            assert!(head.light[0] > 0.0 && head.light[1] > 0.0 && head.light[2] > 0.0);
            assert_eq!(head.lamp, native.lamp);
            assert_eq!(head.shape[0], native.shape[0]);
            assert!(head.shape[3] > previous);
            previous = head.shape[3];
            if width == 0 { assert_eq!(head.shape, native.shape); }
            if width == 100 {
                assert!((head.shape[3].atan() - omc_rules::truck_lights::DEFAULT_POOL_ANGLE as f32).abs() < 1e-6);
            }
        }
        assert_eq!(lamp_surface_spread(2.0, LightingSettings::modern().width_mix()), 2.0);
    }

    #[test]
    fn roof_range_and_ray_length_scale_up_to_3000_percent() {
        use omc_rules::settings::LightingSettings;
        use crate::scene::Beam;
        let d = LightingSettings::default();
        let l = LightingSettings { roof_light_range: 3000, roof_light_width: 40, roof_beam_length: 3000, roof_beam_softness: 100, ..d };
        let native = crate::rt::BeamFrame { shape: [160.0, 0.4, 27.44, 0.169], ..Default::default() };
        let colour = [3.0, 2.0, 1.0];
        let mut head = native;
        let mut head_default = native;
        configure_mapped_lamp(&mut head, colour, true, false, l);
        configure_mapped_lamp(&mut head_default, colour, true, false, d);
        assert_eq!(head, head_default);
        assert_eq!(lamp_beam_adjustment(false, l), (1.0, 1.0));
        let (length, alpha) = lamp_beam_adjustment(true, l);
        assert_eq!(length, 30.0);
        assert!((alpha - 0.2).abs() < 1e-6);
        let beam = Beam { length: 40.0, base: 0.4, rim: 3.0, fuzz: None };
        let drawn = visible_headlight_beam(beam, length);
        assert_eq!(drawn.length, 1200.0);
        // shaft_frame uses 1.5x shaft length and 4x surface reach.
        let mut roof = crate::rt::BeamFrame { lamp: [0.0, 0.0, 0.0, 1800.0], shape: [4800.0, 0.4, 811.6, 0.169], ..Default::default() };
        configure_mapped_lamp(&mut roof, colour, true, true, l);
        assert_eq!(roof.shape[0], 4800.0);
        assert!(roof.shape[3] > native.shape[3]);
        assert_eq!(roof.light[3], 1.0);
        assert!(roof.light.iter().all(|v| v.is_finite()));
        assert_eq!(roof.lamp[3], 1800.0);
        let pool = PoolLight { distance: 160.0, intensity: 8.0, roof_only: true, ..Default::default() };
        assert_eq!(configured_headlight_pool(pool, false, l).unwrap().distance, 4800.0);
        assert_eq!(configured_headlight_pool(pool, true, l), None);
        assert_eq!(configured_headlight_pool(PoolLight { roof_only: false, ..pool }, false, l).unwrap().distance, 160.0);
        // Modern uses exactly the requested roof values.
        let modern = LightingSettings::modern();
        assert_eq!(lamp_beam_adjustment(true, modern).0, 30.0);
        assert!((lamp_beam_adjustment(true, modern).1 - 0.6).abs() < 1e-6);
        assert_eq!(non_rt_beam_brightness(true, modern), 3.0);
    }

    #[test]
    fn headlight_range_and_visible_length_are_independent() {
        use omc_rules::settings::LightingSettings;
        use crate::scene::Beam;
        let d = LightingSettings::default();
        let colour = [3.0, 2.0, 1.0];
        let beam = Beam { length: 75.0, base: 1.0, rim: 8.5, fuzz: None };
        let head_pool = PoolLight { roof_only: false, distance: 300.0, intensity: 8.0, ..Default::default() };
        for range in [100, 150, 200] {
            let mut reference = None;
            for length in [100, 125, 150] {
                let heads = LightingSettings { headlight_range: range, beam_length: length, ..d };
                let (scale, alpha) = lamp_beam_adjustment(false, heads);
                assert_eq!((scale, alpha), (length as f32 / 100.0, 1.0));
                assert_eq!(lamp_beam_adjustment(true, heads), (1.0, 1.0));
                let visible = visible_headlight_beam(beam, scale);
                assert_eq!(visible.length, beam.length * scale);
                let initial_reach = 300.0 * scale;
                let visible_reach = 112.5 * scale;
                let mut head = crate::rt::BeamFrame {
                    shape: [initial_reach, 1.0, 1.0 + 0.1 * initial_reach, 0.1],
                    lamp: [0.0, 0.0, 0.0, visible_reach],
                    ..Default::default()
                };
                configure_mapped_lamp(&mut head, colour, true, false, heads);
                let expected_reach = 300.0 * heads.range_scale();
                assert_eq!(head.shape[0], expected_reach);
                assert_eq!(head.lamp[3], visible_reach);
                assert_eq!(configured_headlight_pool(head_pool, false, heads).unwrap().distance, expected_reach);
                if let Some((shape, light)) = reference {
                    assert_eq!((head.shape, head.light), (shape, light));
                }
                reference = Some((head.shape, head.light));
            }
        }
    }

    #[test]
    fn roof_range_and_visible_length_are_independent() {
        use omc_rules::settings::LightingSettings;
        use crate::scene::Beam;
        let d = LightingSettings::default();
        let colour = [3.0, 2.0, 1.0];
        let beam = Beam { length: 40.0, base: 1.0, rim: 5.0, fuzz: None };
        let roof_pool = PoolLight { roof_only: true, distance: 160.0, intensity: 8.0, ..Default::default() };
        for range in [100, 1500, 3000] {
            let mut reference = None;
            for length in [50, 100, 1500, 3000] {
                let roof = LightingSettings { roof_light_range: range, roof_beam_length: length, ..d };
                let (scale, alpha) = lamp_beam_adjustment(true, roof);
                assert_eq!((scale, alpha), (length as f32 / 100.0, 1.0));
                assert_eq!(lamp_beam_adjustment(false, roof), (1.0, 1.0));
                let visible = visible_headlight_beam(beam, scale);
                assert_eq!(visible.length, beam.length * scale);
                let initial_reach = 160.0 * scale;
                let visible_reach = 60.0 * scale;
                let mut frame = crate::rt::BeamFrame {
                    shape: [initial_reach, 1.0, 1.0 + 0.1 * initial_reach, 0.1],
                    lamp: [0.0, 0.0, 0.0, visible_reach],
                    ..Default::default()
                };
                configure_mapped_lamp(&mut frame, colour, true, true, roof);
                let expected_reach = 160.0 * roof.roof_range_scale();
                assert_eq!(frame.shape[0], expected_reach);
                assert_eq!(frame.lamp[3], visible_reach);
                assert_eq!(configured_headlight_pool(roof_pool, false, roof).unwrap().distance, expected_reach);
                if let Some((shape, light)) = reference {
                    assert_eq!((frame.shape, frame.light), (shape, light));
                }
                reference = Some((frame.shape, frame.light));
            }
        }
    }

    #[test]
    fn extending_lamp_range_does_not_dim_nearby_signs() {
        use omc_rules::settings::LightingSettings;
        use crate::rt::BeamFrame;
        // A face turned square to the lamp, on-axis, 20 ft ahead. The shader
        // uses a different soft cap for scenery than for the sloping ground.
        // Evaluate its normalized lighting term (without fog/shadow).
        let irradiance = |b: BeamFrame, model: bool| -> f32 {
            let back = b.shape[1] / b.shape[3];
            let distance = 20.0 + back;
            let fade = (1.0 - (20.0 / b.shape[0]).powi(4)).powi(2);
            let at = b.z[3];
            let x = fade * at / distance;
            let response = if model { 0.1 * (x / 0.1).min(10.0).tanh() } else { x };
            b.light[0] * response / (at * at)
        };
        let stock = BeamFrame { shape: [160.0, 0.4, 27.44, 0.169], ..Default::default() };
        let color = [1800.0; 3];
        let mut native = stock;
        configure_mapped_lamp(&mut native, color, true, true, LightingSettings::default());
        assert_eq!(native.shape, stock.shape);
        assert_eq!(native.light, [1800.0, 1800.0, 1800.0, 1.0]);
        assert_eq!(native.z[3], 0.25 * stock.shape[0] + stock.shape[1] / stock.shape[3]);
        let mut extended = stock;
        configure_mapped_lamp(&mut extended, color, true, true,
            LightingSettings { roof_light_range: 3000, ..Default::default() });
        assert_eq!(extended.z[3], native.z[3]);
        assert_eq!(extended.light, native.light);
        assert!(irradiance(extended, true) >= irradiance(native, true));
        assert!(irradiance(extended, false) >= irradiance(native, false));
        let mut modern = stock;
        configure_mapped_lamp(&mut modern, color, true, true,
            LightingSettings { roof_beam_length: 100, ..LightingSettings::modern() });
        assert_eq!(modern.z[3], native.z[3]);
        let ratio = LightingSettings::modern().roof_surface_scale();
        assert!(irradiance(modern, true) >= irradiance(native, true) * ratio * 0.9999);
        // Model and ground both retain positive roof contributions; the surface
        // cutoff and visible ray length are independent of the power reference.
        let mut long_ray = BeamFrame { shape: [4800.0, 0.4, 811.6, 0.169], ..stock };
        configure_mapped_lamp(&mut long_ray, color, true, true, LightingSettings::modern());
        assert_eq!(long_ray.z[3], modern.z[3]);
        assert_eq!(long_ray.shape, modern.shape);
        assert_eq!(long_ray.light, modern.light);
        assert!(include_str!("shaders/lamps.wgsl").contains("b.z.w, b.z.w > 0.0"));
    }

    #[test]
    fn roof_intensity_changes_both_air_and_surface_but_softness_changes_only_air() {
        use crate::scene::{Beam, TruckLamp};
        use omc_rules::settings::LightingSettings;
        let head = Beam { length: 75.0, base: 0.7, rim: 11.0, fuzz: None };
        let roof = Beam { length: 40.0, base: 0.4, rim: 3.0, fuzz: None };
        let lamps = [
            TruckLamp { main_headlight: true, lens: None, radius: 1.0, beam: Some(head) },
            TruckLamp { main_headlight: false, lens: None, radius: 0.5, beam: Some(roof) },
        ];
        let main = crate::glow::lamp_strength(&head, 1.0, 1.0);
        let surface = crate::glow::lamp_strength(&roof, 1.0, 1.0);
        assert!((surface / main - 0.303).abs() < 0.001);
        for (brightness, expected) in [(0, 0.303), (50, 1.6515), (100, 3.0)] {
            for softness in [0, 25, 50, 75, 100] {
                let settings = LightingSettings { roof_beam_brightness: brightness, roof_beam_softness: softness, ..Default::default() };
                let scale = roof_air_scale(&roof, &lamps, settings.roof_beam_strength_ratio());
                assert!((surface * scale / main - expected).abs() < 1e-6);
                assert_eq!(roof_air_scale(&roof, &lamps[1..], settings.roof_beam_strength_ratio()), scale);
                assert!((non_rt_beam_brightness(true, settings) - expected).abs() < 1e-6);
                assert_eq!(non_rt_beam_brightness(false, settings), 1.0);
                let air = surface * scale * settings.roof_beam_alpha();
                assert!((air / main - expected * settings.roof_beam_alpha()).abs() < 1e-6);
                let mut ground = crate::rt::BeamFrame { shape: [300.0, 1.0, 31.0, 0.1], ..Default::default() };
                let mut original = ground;
                configure_mapped_lamp(&mut ground, [1.0; 3], true, true, settings);
                configure_mapped_lamp(&mut original, [1.0; 3], true, true, LightingSettings::default());
                assert_eq!(ground.shape, original.shape);
                assert_eq!(ground.z, original.z);
                assert_eq!(ground.light[3], original.light[3]);
                let surface_ratio = expected / 0.303;
                assert!((ground.light[0] / original.light[0] - surface_ratio).abs() < 1e-5);
                assert_eq!(ground.light[0], ground.light[1]);
                let pool = PoolLight { roof_only: true, distance: 160.0, intensity: 8.0, ..Default::default() };
                assert!((configured_headlight_pool(pool, false, settings).unwrap().intensity / pool.intensity - surface_ratio).abs() < 1e-5);
                let head = PoolLight { roof_only: false, ..pool };
                assert_eq!(configured_headlight_pool(head, false, settings), Some(head));
            }
        }
    }

    #[test]
    fn roof_combination_is_per_truck_and_never_combines_headlights() {
        let lamp = LampDraw { truck: 0, lamp: 0, roof: false, beacon: None, lens: None, beam: Some(([0.0; 3], [0.0, 0.0, 1.0], 1.0)), rich: true, tone: [1.0; 3], on: None };
        let roof = LampDraw { roof: true, ..lamp };
        let lens_only = LampDraw { beam: None, ..roof };
        let lamps = [lamp, lamp, roof, roof, roof, LampDraw { truck: 1, ..roof }, LampDraw { truck: 1, ..roof }, lens_only];
        assert_eq!(truck_beam_count(&lamps, false), 7);
        assert_eq!(truck_beam_count(&lamps, true), 4); // 2 heads and one roof per truck
        let source = RtRoofBeam { at: Vec3::new(-2.0, 8.0, 0.0), dir: Vec3::NEG_Z,
            beam: crate::scene::Beam { length: 80.0, base: 0.5, rim: 8.5, fuzz: None }, light: [2.0, 3.0, 4.0], air_light: [6.0, 9.0, 12.0] };
        let one = combine_roof_beams(&[source]).unwrap();
        assert_eq!((one.at, one.dir, one.beam.length, one.beam.rim, one.light), (source.at, source.dir, 80.0, 8.5, source.light));
        assert!(combine_roof_beams(&[]).is_none());
        let merged = combine_roof_beams(&[source, RtRoofBeam { at: Vec3::new(2.0, 8.0, 0.0), ..source }]).unwrap();
        assert_eq!(merged.at, Vec3::new(0.0, 8.0, 0.0));
        assert_eq!(merged.dir, Vec3::NEG_Z);
        assert_eq!(merged.light, [4.0, 6.0, 8.0]);
        assert_eq!(merged.air_light, [12.0, 18.0, 24.0]);
        assert_eq!(one.air_light, source.air_light);
        assert_eq!(merged.beam.length, 75.0);
        assert_eq!(merged.beam.base, 0.3);
        assert!((merged.beam.rim - 13.0).abs() < 1e-4);
        // A different truck's shorter, angled lamps use the same reference direction and
        // cone, anchored to that truck's own roof bank instead of Iron Verdict's body coordinates.
        let angled = RtRoofBeam {
            at: Vec3::new(-2.0, 6.0, 1.0),
            dir: Vec3::new(-0.1, -0.07, -1.0).normalize(),
            beam: crate::scene::Beam { length: 40.0, base: 0.4, rim: 3.0, fuzz: None },
            ..source
        };
        let angled_bank = combine_roof_beams(&[
            angled,
            RtRoofBeam { at: Vec3::new(2.0, 6.0, 1.0), dir: Vec3::new(0.1, -0.07, -1.0).normalize(), ..angled }
        ]).unwrap();
        assert_eq!(angled_bank.at, Vec3::new(0.0, 6.0, 1.0));
        assert_eq!(angled_bank.dir, Vec3::NEG_Z);
        assert_eq!(angled_bank.beam, merged.beam);
        assert_eq!(angled_bank.light, merged.light);
        assert_eq!(angled_bank.air_light, merged.air_light);
    }

    #[test]
    fn beam_length_preserves_cone_angle() {
        let beam = crate::scene::Beam { length: 100.0, base: 1.0, rim: 11.0, fuzz: None };
        let short = visible_headlight_beam(beam, 0.5);
        assert_eq!(short.length, 50.0);
        assert_eq!(short.base, beam.base);
        assert_eq!(short.rim, 6.0);
    }

    #[test]
    fn only_rotating_beacons_supply_a_sweep_plane_in_pool_order() {
        let tilted = PoolLight { beacon_up: [0.0, 3.0, 4.0], ..Default::default() };
        let up = beacon_up_uniform(&[PoolLight::default(), tilted, PoolLight::default()]);
        assert_eq!(up[0], [0.0; 4]);
        assert_eq!(up[1], [0.0, 0.6, 0.8, 1.0]);
        assert!(up[2..].iter().all(|&n| n == [0.0; 4]));
    }

    #[test]
    fn pool_arrays_fit_all_lights_and_match_the_shader() {
        assert!(POOL_LIGHTS >= 30);
        let shader = include_str!("shaders/view.wgsl");
        for name in ["pool_at", "pool_way", "pool_cone", "pool_beacon_up", "pool_colour", "pool_owner"] {
            assert!(shader.contains(&format!("{name}: array<vec4<f32>, {POOL_LIGHTS}>")));
        }
    }

    #[test]
    fn vsync_off_takes_immediate_then_mailbox_else_wgpus_own() {
        assert_eq!(present_mode(&[Fifo, Immediate], true), Fifo);
        assert_eq!(present_mode(&[Fifo, Immediate], false), Immediate);
        assert_eq!(present_mode(&[Fifo, Mailbox], false), Mailbox);
        assert_eq!(present_mode(&[Fifo], false), AutoNoVsync);
    }

    #[test]
    fn a_headsets_mirror_never_waits_for_the_display() {
        assert_eq!(mirror_present_mode(&[Fifo, Immediate, Mailbox]), Mailbox);
        assert_eq!(mirror_present_mode(&[Fifo, Immediate]), Immediate);
        assert_eq!(mirror_present_mode(&[Fifo]), AutoNoVsync);
    }

    #[test]
    fn each_texture_cycle_runs_at_its_own_time() {
        let mut geo = Geometry::default();
        let part = |frames, frame_seconds| Material { frames, frame_seconds, ..Default::default() };
        let ids = [(1, 0.0), (8, 1.0 / 64.0), (3, 0.0), (8, 1.0 / 64.0)].map(|(n, s)| geo.register_cycle(&part(n, s)));
        assert_eq!(ids, [0, 1, 2, 1]);
        let at = cycle_frames(&geo.cycles, 0.5);
        // 32 frames in, back at the first of 8; seven fifteenths in, the second of 3.
        assert_eq!(at[0], [0.0, 0.0, 1.0, 0.0]);
        assert_eq!(cycle_frames(&geo.cycles, 5.0 / 64.0 + 1e-6)[0], [0.0, 5.0, 1.0, 0.0]);
        // ZooN MooN's track lights (0.4959 s a frame), lightning (0.248) and static (0.0496) over a minute, at any
        // frame rate: as often as Community Patch 4 changes them.
        for (frames, seconds, changes) in [(2, 0.4959, 120), (3, 0.248, 241), (2, 0.0496, 1209)] {
            for fps in [60, 144, 1000] {
                let at = |f: u32| cycle_frames(&[(frames, seconds)], f as f64 / fps as f64)[0][1];
                assert_eq!((1..=60 * fps).filter(|&f| at(f) != at(f - 1)).count(), changes, "{seconds} s at {fps} fps");
            }
        }
        // Past the 31st, one with as many frames.
        for k in 0..40 {
            geo.register_cycle(&part(2, 1.0 + k as f32));
        }
        assert_eq!(geo.cycles.len(), TEXTURE_CYCLES);
        assert_eq!(geo.register_cycle(&part(8, 9.0)), 1);
        assert_eq!(geo.register_cycle(&part(5, 9.0)), 0);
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
