//! The water (docs/VISUALS.md, "Water" and the parts under it; docs/RENDER_HOOKS.md, "The water and the weather").
//!
//! With "Reflective water" off, the game's own water (OpenMTM2 `src/render/water-effects.js` `createWaterSurface` and
//! `createWaterEffects`'s ice): the eight `RIPPL` frames on a flat plane at the level, bobbing a quarter foot every
//! eight seconds (`game/weather.js` `waterOffsetFt`, or the simulation's tide under CP4's physics), held still in Snow
//! and overlaid there with the game's ice (`SNOW0-3`); Community Patch 4's lakes wear the same frames and do not bob
//! (`src/render/lakes.js`). Under the water the world is fogged to 320 ft in the weather's fog colour with no sky
//! (`src/render/weather-scene.js` `applyFog`). With it on, `crate::water_surface` draws the port's own water.
//!
//! It is drawn in the world's pass after the sky and before the blended scenery (`draw`), from both sides, not writing
//! depth, with pipelines of its own built in `load_track` for the race's picture (its format and samples).

use crate::renderer::FrameInput;
use bytemuck::{Pod, Zeroable};
use omc_rules::water as rules;
use wgpu::util::DeviceExt;

/// What a track's water is drawn from (the asset build's `RenderData::water_level_ft`, `water_art` and `lakes`).
#[derive(Debug, Clone, Default)]
pub struct WaterScene {
    /// The track's water level, feet; `None` for none (a track may still have lakes).
    pub level_ft: Option<f32>,
    /// The eight frames, each `frame_side` square, RGBA8 sRGB (cropped: `cropWaterFrame`); empty where one is missing.
    pub frames: Vec<Vec<u8>>,
    pub frame_side: u32,
    /// The ice's mosaic over the water in Snow (`iceMosaic`), its side and RGBA8 sRGB.
    pub ice: Option<(u32, Vec<u8>)>,
    /// A wheel's spray (`WAKEBLOB`) and a ripple's rings (`SPLATRIP`), 64 x 64 RGBA8 (water-effects.js).
    pub blob: Option<Vec<u8>>,
    pub ripple: Option<Vec<u8>>,
    /// Community Patch 4's lakes.
    pub lakes: Vec<LakeSheet>,
    /// The tile map the lakes lie on (`lakes.tileMap`), `lake_cells` a side, and each id's surface (`lakes.levelFt`):
    /// the eye's water is a lake's over its tiles (game/lakes.js `waterLevelAt`).
    pub lake_tiles: Vec<u8>,
    pub lake_cells: usize,
    pub lake_levels: Vec<f32>,
    /// The classic look samples the frames point by point, the enhanced one filters (water-effects.js `look`).
    pub filtered: bool,
    /// Community Patch 4's waterfalls (water_falls.rs), where the track has them and Options' "Waterfalls" is on.
    pub falls: Option<crate::water_falls::FallsScene>,
    /// The world repeats (false: a level drawn once): the falls are placed at the copy nearest the eye.
    pub wraps: bool,
    /// Community Patch 4's Normal-Water, where the track has its mask or the switch is on (`waterDetail`).
    pub detail: Option<WaterDetail>,
    /// Each of the 256 x 256 terrain cells' colour as the land in the water shows it (game/water.js `landTones`: the
    /// mean of the texture its `.CLR` word names), RGBA sRGB; None for the ground's colour everywhere.
    pub land_tones: Option<Vec<u8>>,
}

/// Community Patch 4's Normal-Water (track-build.js `loadWaterDetail`): its mask's red channel over the world once
/// (`width`, `height`, a byte a texel; the switch's default is a 4 x 4 black one), the track's own detail normal (RGBA8)
/// or None for the generated map, the strength (1 with the track's mask, else the slider's share), the world's side.
#[derive(Debug, Clone, Default)]
pub struct WaterDetail {
    pub mask: (u32, u32, Vec<u8>),
    pub normal: Option<(u32, u32, Vec<u8>)>,
    pub strength: f32,
    pub world_ft: f32,
}

/// A lake's sheet or its shore (worker/cp4-world.js `buildLakeSheets`, `lakeShore`): scene feet, flat at its surface.
#[derive(Debug, Clone, Default)]
pub struct LakeSheet {
    pub id: u8,
    pub level_ft: f32,
    /// The file marks it reflective (`reflective`).
    pub reflective: bool,
    pub positions: Vec<f32>,
    pub indices: Vec<u32>,
    /// A shore's: 0 at the lake's tiles to 1 at its reach, per vertex; empty for the lake's own sheet. A shore is drawn
    /// only by the Reflective water, which fades it (render/lakes.js `shoreMesh`).
    pub dry: Vec<f32>,
}

/// The water's input a frame besides the camera and the weather (`RaceDraw::water`).
#[derive(Clone, Copy, Default)]
pub struct WaterInput<'a> {
    /// The drawn ground's height at game (x, z), feet (race.js `ground`): where the base look's spray starts from.
    pub ground: Option<&'a dyn Fn(f64, f64) -> f64>,
    /// The track's water under CP4's physics, feet: it steps with the simulation's tide (CP4_ENGINE_UPDATES.md 7.4).
    pub tide_ft: Option<f64>,
    /// The race is paused: the trucks stir nothing (render/water-ripples.js `stir`'s `dt`).
    pub paused: bool,
    /// How fast each truck's wheels turn, radians a second, where the simulation says (by `FrameInput::trucks`).
    pub spins: &'a [[f64; 4]],
    /// Each truck's tire radius, feet, as the simulation seats it (race.js `seats[i].radius`), by `FrameInput::trucks`.
    pub radii: &'a [f64],
    /// Each truck's wheels on the ground, as the simulation says (a wheel in a puddle stands on its bed).
    pub on_ground: &'a [[bool; 4]],
    /// Each truck in the water, as the simulation says (its sound's `in_water`): it throws the base look's spray.
    pub in_water: &'a [bool],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GameUniform {
    at: [f32; 4],
    plane: [f32; 4],
    /// MTM2's water reflections: the mirrored camera's view and projection (water-mirror.js `uMirrorMatrix`), and x 1
    /// where its picture is drawn this frame (`uMirrorOn`).
    mirror: [f32; 16],
    mirror_on: [f32; 4],
}

/// Mipmaps for the frames of an animated texture that do not flicker far off (OpenMTM2 `src/shared/steady-mips.js`
/// `steadyMipmaps`): each frame's smaller pictures mixed toward the same pictures averaged over all the frames, wholly
/// from `full` halvings on, the colours averaged as light. Returns each frame's levels, the frame itself first.
pub fn steady_mipmaps(frames: &[Vec<u8>], side: u32, from: u32, full: u32) -> Vec<Vec<Vec<u8>>> {
    let to_light = |v: u8| {
        let c = v as f32 / 255.0;
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    let to_byte = |l: f32| (255.0 * if l <= 0.0031308 { l * 12.92 } else { 1.055 * l.powf(1.0 / 2.4) - 0.055 }).round().clamp(0.0, 255.0) as u8;
    let halved = |data: &[f32], w: usize, h: usize| -> (Vec<f32>, usize, usize) {
        let (nw, nh) = ((w >> 1).max(1), (h >> 1).max(1));
        let mut out = vec![0f32; nw * nh * 4];
        for y in 0..nh {
            for x in 0..nw {
                let (x0, x1, y0, y1) = ((x * 2).min(w - 1), (x * 2 + 1).min(w - 1), (y * 2).min(h - 1), (y * 2 + 1).min(h - 1));
                for c in 0..4 {
                    out[(y * nw + x) * 4 + c] = (data[(y0 * w + x0) * 4 + c] + data[(y0 * w + x1) * 4 + c] + data[(y1 * w + x0) * 4 + c] + data[(y1 * w + x1) * 4 + c]) / 4.0;
                }
            }
        }
        (out, nw, nh)
    };
    let chains: Vec<Vec<(Vec<f32>, usize, usize)>> = frames
        .iter()
        .map(|f| {
            let light: Vec<f32> = f.iter().enumerate().map(|(i, &v)| if i % 4 == 3 { v as f32 / 255.0 } else { to_light(v) }).collect();
            let mut levels = vec![(light, side as usize, side as usize)];
            while levels.last().is_some_and(|l| l.1 > 1 || l.2 > 1) {
                let l = levels.last().unwrap();
                let next = halved(&l.0, l.1, l.2);
                levels.push(next);
            }
            levels
        })
        .collect();
    let count = chains.first().map(|c| c.len()).unwrap_or(0);
    chains
        .iter()
        .enumerate()
        .map(|(f, levels)| {
            levels
                .iter()
                .enumerate()
                .map(|(n, level)| {
                    if n == 0 {
                        return frames[f].clone();
                    }
                    let share = ((n as f32 - from as f32 + 1.0) / (full as f32 - from as f32 + 1.0)).clamp(0.0, 1.0);
                    (0..level.0.len())
                        .map(|i| {
                            let common = if share > 0.0 { chains.iter().map(|o| o[n.min(count - 1)].0[i]).sum::<f32>() / chains.len() as f32 } else { 0.0 };
                            let value = level.0[i] * (1.0 - share) + common * share;
                            if i % 4 == 3 { (value * 255.0).round() as u8 } else { to_byte(value) }
                        })
                        .collect()
                })
                .collect()
        })
        .collect()
}

/// The water as drawn: its pipelines, its textures and its state from frame to frame.
pub struct Water {
    game: Option<GamePass>,
    /// "Reflective water" (water_surface.rs) in the game's look's place, the trucks' ripples on it (water_ripples.rs)
    /// and the land in it (water_land.rs).
    surface: Option<crate::water_surface::SurfacePass>,
    ripples: Option<crate::water_ripples::RipplePass>,
    land: Option<crate::water_land::LandPass>,
    /// The motes and the sun's shafts under the water (underwater.rs).
    underwater: Option<crate::underwater::Underwater>,
    /// The base look's spray and rings (water_sprites.rs), while "Rich particles" is off.
    sprites: Option<crate::water_sprites::WaterSprites>,
    /// Community Patch 4's waterfalls (water_falls.rs).
    falls: Option<crate::water_falls::Waterfalls>,
    /// The sky's cap colour (linear), for the falls' own water.
    sky_cap: [f32; 3],
    /// Each truck model as the ripples see it: its hubs and tire lift (body feet), its tire's radius, its hull points.
    models: Vec<StirModel>,
    land_on: bool,
    ripple_at: [f32; 4],
    /// The light this frame (`light`), for the surface's numbers once the ripples and the land are worked out.
    light: Option<FrameWaterLight>,
    level_ft: Option<f32>,
    lake_tiles: Vec<u8>,
    lake_cells: usize,
    lake_levels: Vec<f32>,
    world_ft: f32,
    /// The frames' clock (held still in Snow), the bob's clock, Snow's seconds for the ice, the last frame's clock.
    pub(crate) clock: f64,
    bob_clock: f64,
    ice_seconds: f64,
    last_time: Option<f64>,
    dt: f64,
    /// The track's plane this frame: its corner (scene x, z), side and level now.
    plane: [f32; 4],
    /// Where the track's water can show, for "Realistic water"'s mirror (`mirror_reach`); None where that is not known.
    wet: Option<WetTiles>,
    /// The track's water now (bob and all), the eye's water (a lake's over its tiles), how far the eye is under it.
    pub(crate) level_now: Option<f64>,
    eye_water: Option<f64>,
    eye_y: f64,
    under: bool,
    pub bytes: u64,
}

/// The bed's bind group layout (water_bed.wgsl group 2): its numbers, the waves' noise and its sampler.
pub fn bed_layout(d: &wgpu::Device) -> wgpu::BindGroupLayout {
    let f = wgpu::ShaderStages::FRAGMENT;
    d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("water bed"),
        entries: &[
            wgpu::BindGroupLayoutEntry { binding: 0, visibility: f, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }, count: None },
            wgpu::BindGroupLayoutEntry { binding: 1, visibility: f, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None },
            wgpu::BindGroupLayoutEntry { binding: 2, visibility: f, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            wgpu::BindGroupLayoutEntry { binding: 3, visibility: f, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None },
            wgpu::BindGroupLayoutEntry { binding: 4, visibility: f, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            wgpu::BindGroupLayoutEntry { binding: 5, visibility: f, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D3, multisampled: false }, count: None },
            wgpu::BindGroupLayoutEntry { binding: 6, visibility: f, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
        ],
    })
}

/// The bed's uniform (water_bed.wgsl `Bed`), floats.
const BED_FLOATS: usize = 20;

/// The ground under the water as its bed (water-surface.js `dressBed`, water_bed.wgsl): made with "Reflective water"
/// for the ground's shader (ground.rs `GroundKey::water_bed`), whether the track has water or not (no water: no bed).
pub struct Bed {
    uniform: wgpu::Buffer,
    pub group: wgpu::BindGroup,
}

impl Bed {
    /// `ripples` the ripples' field as the puddles read it (`Water::ripple_view`), where there is one; `caustics` with
    /// "Realistic water", whose bed takes the waves' light (water_surface.rs `caustic_levels`).
    pub fn new(d: &wgpu::Device, q: &wgpu::Queue, ripples: Option<&wgpu::TextureView>, caustics: bool) -> Bed {
        let noise = crate::water_surface::wave_noise();
        let tex = d.create_texture(&wgpu::TextureDescriptor {
            label: Some("wave noise"),
            size: wgpu::Extent3d { width: 256, height: 256, depth_or_array_layers: 1 },
            mip_level_count: 9,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let (mut level, mut side) = (noise.clone(), 256u32);
        for mip in 0..9 {
            q.write_texture(
                wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: mip, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                &level,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(side * 4), rows_per_image: Some(side) },
                wgpu::Extent3d { width: side, height: side, depth_or_array_layers: 1 },
            );
            if side > 1 {
                level = crate::water_surface::halve(&level, side);
                side /= 2;
            }
        }
        let sampler = d.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("water bed"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let uniform = d.create_buffer(&wgpu::BufferDescriptor { label: Some("water bed"), size: (BED_FLOATS * 4) as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let mut start = [0f32; BED_FLOATS];
        start[..3].copy_from_slice(&[-1e6, 0.0, 1.0]);
        q.write_buffer(&uniform, 0, bytemuck::cast_slice(&start));
        // The waves' light on the bed (water_surface.rs `caustic_levels`), a texel of the mean light without it.
        let caustic_view = crate::water_surface::caustic_texture(d, q, caustics);
        let caustic_sampler = d.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("water bed caustics"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let (blank, _) = crate::water_surface::ground_texture(d, q, None, 0.0);
        let ripple_sampler = d.create_sampler(&wgpu::SamplerDescriptor { label: Some("water bed ripples"), mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() });
        let view = tex.create_view(&Default::default());
        let group = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("water bed"),
            layout: &bed_layout(d),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&sampler) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(ripples.unwrap_or(&blank)) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::Sampler(&ripple_sampler) },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(&caustic_view) },
                wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::Sampler(&caustic_sampler) },
            ],
        });
        Bed { uniform, group }
    }

    /// The bed's numbers this frame (`uBed`): the water's level now (None: no water), the clock, whether it is open.
    pub fn write(&self, q: &wgpu::Queue, water: Option<&Water>, weather: i32) {
        let (level, clock) = water.map(|w| (w.level_now.map(|l| l as f32).unwrap_or(-1e6), w.clock as f32 % 4096.0)).unwrap_or((-1e6, 0.0));
        let r = water.map(|w| w.ripple_at).unwrap_or([0.0; 4]);
        let mut u = [0f32; BED_FLOATS];
        u[..8].copy_from_slice(&[level, clock, (omc_rules::weather::plain_weather(weather) != rules::SNOW) as u32 as f32, 0.0, r[0], r[1], r[2], r[3]]);
        if let Some(c) = water.and_then(|w| w.surface.as_ref()).filter(|s| s.realistic).map(|s| s.caustic_frame(weather)) {
            u[8..].copy_from_slice(bytemuck::cast_slice(&c));
        }
        q.write_buffer(&self.uniform, 0, bytemuck::cast_slice(&u));
    }
}

impl std::fmt::Debug for WaterInput<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WaterInput").field("tide_ft", &self.tide_ft).field("paused", &self.paused).field("ground", &self.ground.is_some()).finish()
    }
}

/// What `Water::light` was told this frame.
#[derive(Clone, Copy)]
struct FrameWaterLight {
    weather: i32,
    lit: crate::light_rig::FrameLight,
    natural: bool,
    ambient: f32,
    flash: f32,
    sky_on: bool,
    horizon: [f32; 3],
}

/// A truck model as the ripples see it (water-ripples.js `stir`'s trucks).
struct StirModel {
    hubs: [[f64; 3]; 4],
    tire_lift: [f64; 4],
    radius_ft: f64,
    hull: Vec<[f64; 3]>,
}

/// The game's look's pipelines and bind group.
struct GamePass {
    plane: wgpu::RenderPipeline,
    lake: wgpu::RenderPipeline,
    ice: Option<wgpu::RenderPipeline>,
    uniform: wgpu::Buffer,
    u: GameUniform,
    group: wgpu::BindGroup,
    /// What the group is made of, to make it again with the mirrored world's picture (`set_mirror`).
    parts: GameParts,
    /// Every lake sheet in one buffer: positions and indices, and each lake's index range.
    lake_mesh: Option<(wgpu::Buffer, wgpu::Buffer, u32)>,
}

struct GameParts {
    layout: wgpu::BindGroupLayout,
    frames: wgpu::TextureView,
    frame_sampler: wgpu::Sampler,
    ice: wgpu::TextureView,
    ice_sampler: wgpu::Sampler,
    mirror_sampler: wgpu::Sampler,
    no_mirror: wgpu::TextureView,
}

impl GameParts {
    fn group(&self, d: &wgpu::Device, uniform: &wgpu::Buffer, mirror: Option<&wgpu::TextureView>) -> wgpu::BindGroup {
        d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("water"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&self.frames) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.frame_sampler) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&self.ice) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::Sampler(&self.ice_sampler) },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(mirror.unwrap_or(&self.no_mirror)) },
                wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::Sampler(&self.mirror_sampler) },
            ],
        })
    }
}

/// The picture the world's pass draws into: its format and samples.
#[derive(Debug, Clone, Copy)]
pub struct Target {
    pub format: wgpu::TextureFormat,
    pub samples: u32,
}

/// A water sheet's pipeline: seen through and from both sides, not writing depth (`transparent`, `depthWrite: false`,
/// DoubleSide), blended over what is behind; a strip (the planes) or a list (the lakes).
#[allow(clippy::too_many_arguments)]
pub(crate) fn sheet_pipeline(d: &wgpu::Device, pl: &wgpu::PipelineLayout, module: &wgpu::ShaderModule, label: &str, vs: &str, fs: &str, strip: bool, buffers: &[Option<wgpu::VertexBufferLayout>], target: Target) -> wgpu::RenderPipeline {
    d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(pl),
        vertex: wgpu::VertexState { module, entry_point: Some(vs), compilation_options: Default::default(), buffers },
        primitive: wgpu::PrimitiveState { topology: if strip { wgpu::PrimitiveTopology::TriangleStrip } else { wgpu::PrimitiveTopology::TriangleList }, cull_mode: None, ..Default::default() },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: wgpu::MultisampleState { count: target.samples, ..Default::default() },
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some(fs),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState { format: target.format, blend: Some(wgpu::BlendState::ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })],
        }),
        multiview_mask: None,
        cache: crate::pipeline_cache::get(d),
    })
}

/// What of the mirror's picture "Realistic water" can read (`Water::mirror_reach`): the whole, none of it (the water is out
/// of view), or within a square of it (left, bottom, right, top, -1 to 1 up).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MirrorReach {
    Whole,
    Nothing,
    Within([f32; 4]),
}

/// The ground map's side, feet (water_surface.rs `ground_at`), and the squares a side it is taken in for where the water
/// can show (`WetTiles`), each 128 feet.
const WET_MAP_FT: f32 = 8192.0;
const WET_TILES: usize = 64;
/// How far over its lowest ground the water's level must be for a square to hold water, feet, and how far over the
/// level's own a texel's ground may stand and still be in a square's wet part.
const WET_MARGIN_FT: f32 = 1.0;
const WET_PART_FT: f32 = 3.0;

/// Where the track's water can show (OMC's own, for "Realistic water"'s mirror, docs/WATER.md): the ground map in
/// `WET_TILES` squares a side, row by row along game z, each with the lowest ground it reads (the map's texels about it,
/// as the water reads them filtered) and the part of it (game x from, to, z from, to) where the ground is under the
/// track's water's `level` and `WET_PART_FT`; each lake's square (scene x from, to, z from, to) and level.
struct WetTiles {
    low: Vec<f32>,
    part: Vec<[f32; 4]>,
    level: f32,
    lakes: Vec<[f32; 5]>,
}

impl WetTiles {
    /// From the ground map (`side` texels a side, feet, row by row along game z), the track's water's level and the
    /// lakes' sheets.
    fn new(side: usize, heights: &[f32], level: f32, lakes: &[LakeSheet]) -> WetTiles {
        let side = side.max(1);
        let per = side as f32 / WET_TILES as f32;
        let texel = WET_MAP_FT / side as f32;
        let mut low = vec![f32::MAX; WET_TILES * WET_TILES];
        let mut part = vec![[0.0f32; 4]; WET_TILES * WET_TILES];
        for (i, (l, w)) in low.iter_mut().zip(part.iter_mut()).enumerate() {
            let (tx, tz) = ((i % WET_TILES) as f32, (i / WET_TILES) as f32);
            // The texels whose middles lie within a texel of the square.
            let span = |t: f32| ((t * per - 1.0).floor().max(0.0) as usize, ((((t + 1.0) * per + 1.0).ceil()) as usize).min(side));
            let ((x0, x1), (z0, z1)) = (span(tx), span(tz));
            let mut b = [f32::MAX, f32::MIN, f32::MAX, f32::MIN];
            for z in z0..z1 {
                for x in x0..x1 {
                    let Some(h) = heights.get(z * side + x) else { continue };
                    *l = l.min(*h);
                    if *h < level + WET_PART_FT {
                        // The texel and a texel round it (the filtered map), feet.
                        b = [b[0].min((x as f32 - 1.0) * texel), b[1].max((x as f32 + 2.0) * texel), b[2].min((z as f32 - 1.0) * texel), b[3].max((z as f32 + 2.0) * texel)];
                    }
                }
            }
            let (s0, s1) = (tx * WET_MAP_FT / WET_TILES as f32, tz * WET_MAP_FT / WET_TILES as f32);
            let tile = WET_MAP_FT / WET_TILES as f32;
            *w = [b[0].max(s0), b[1].min(s0 + tile), b[2].max(s1), b[3].min(s1 + tile)];
        }
        let lakes = lakes
            .iter()
            .filter(|l| l.positions.len() >= 3)
            .map(|l| {
                let mut r = [f32::MAX, f32::MIN, f32::MAX, f32::MIN, l.level_ft];
                for p in l.positions.as_chunks::<3>().0 {
                    r = [r[0].min(p[0]), r[1].max(p[0]), r[2].min(p[2]), r[3].max(p[2]), r[4]];
                }
                r
            })
            .collect();
        WetTiles { low, part, level, lakes }
    }

    /// Whether the line from `eye` (game x, height, z) to the water at `to` (game x, z) and height `level` may pass over
    /// the ground: hidden only where it runs under a square's lowest ground. The squares are those of the copy whose
    /// corner is `under` (game x, z), repeated round it where the world `wraps`; past the map without, nothing hides.
    fn seen(&self, eye: [f32; 3], to: [f32; 2], level: f32, under: [f32; 2], wraps: bool) -> bool {
        let tile = WET_MAP_FT / WET_TILES as f32;
        let (dx, dz) = (to[0] - eye[0], to[1] - eye[2]);
        let steps = ((dx.hypot(dz) / (tile * 0.5)).ceil() as usize).clamp(1, 256);
        // Not the last half square: the water's own.
        for s in 1..steps {
            let t = s as f32 / steps as f32;
            let (mut x, mut z) = (eye[0] + dx * t - under[0], eye[2] + dz * t - under[1]);
            if wraps {
                (x, z) = (x.rem_euclid(WET_MAP_FT), z.rem_euclid(WET_MAP_FT));
            } else if !(0.0..WET_MAP_FT).contains(&x) || !(0.0..WET_MAP_FT).contains(&z) {
                continue;
            }
            let (i, j) = (((x / tile) as usize).min(WET_TILES - 1), ((z / tile) as usize).min(WET_TILES - 1));
            if eye[1] + (level - eye[1]) * t < self.low[j * WET_TILES + i] {
                return false;
            }
        }
        true
    }
}

/// Widens `b` (left, bottom, right, top, -1 to 1 up) to hold the square with corners `corners` (scene x, z) at height
/// `y` as `view_proj` shows it, cut where it passes behind the eye.
fn square_bounds(view_proj: &glam::Mat4, corners: [[f32; 2]; 4], y: f32, b: &mut [f32; 4]) {
    const NEAR_W: f32 = 1e-3;
    let c = corners.map(|[x, z]| *view_proj * glam::Vec4::new(x, y, z, 1.0));
    let mut take = |p: glam::Vec4| {
        let (x, y) = (p.x / p.w, p.y / p.w);
        *b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
    };
    for i in 0..4 {
        let (p, q) = (c[i], c[(i + 1) % 4]);
        if p.w >= NEAR_W {
            take(p);
        }
        if (p.w >= NEAR_W) != (q.w >= NEAR_W) {
            take(p + (q - p) * ((NEAR_W - p.w) / (q.w - p.w)));
        }
    }
}

impl Water {
    /// The water of `scene` (None where there is none) for a race's picture `target`: `view_layout` is the world's group 0
    /// (the view and the sun's shadows), `defines` the race's switches.
    /// `enhanced` is "Reflective water" (`surface` what it reads besides the scene): the game's look is not made then.
    #[allow(clippy::too_many_arguments)]
    pub fn new(d: &wgpu::Device, q: &wgpu::Queue, shaders: &mut crate::shader::Shaders, scene: &WaterScene, world_ft: f32, trucks: &[crate::scene::TruckModel], view_layout: &wgpu::BindGroupLayout, target: Target, defines: &[&'static str], surface: Option<&crate::water_surface::SurfaceInputs>, puddles: Option<(u32, &[u8])>, particles: bool, sky: Option<(&wgpu::TextureView, [f32; 3])>) -> Result<Option<Water>, String> {
        let lakes: Vec<LakeSheet> = scene.lakes.iter().filter(|l| !l.indices.is_empty()).cloned().collect();
        let has_water = scene.level_ft.is_some() || !lakes.is_empty();
        let has_falls = scene.falls.as_ref().is_some_and(|f| !f.list.is_empty());
        if !has_water && puddles.is_none() && !has_falls {
            return Ok(None);
        }
        let mut bytes = 0u64;
        let wet = surface.filter(|s| s.realistic).and_then(|s| s.ground.zip(scene.level_ft)).map(|((side, heights), level)| WetTiles::new(side, heights, level, &lakes));
        let (mut game, mut surface_pass, mut ripples, mut land, mut underwater) = (None, None, None, None, None);
        match surface.filter(|_| has_water) {
            Some(inputs) => {
                // The ground map, read by the water, the ripples and the land in it (render/scenery.js `groundTexture`).
                let (ground, b) = match (inputs.shared_ground, inputs.ground) {
                    (Some(v), Some(_)) => (v.clone(), 0),
                    _ => crate::water_surface::ground_texture(d, q, inputs.ground, inputs.reference_ft),
                };
                bytes += b;
                let (blank, _) = crate::water_surface::ground_texture(d, q, None, 0.0);
                // The waves the trucks stir, on the level's water and the lakes (scenery.js `createWaterRipples`).
                let r = crate::water_ripples::RipplePass::new(d, q, shaders, scene.level_ft, inputs.ground.map(|_| &ground), &blank, inputs.reference_ft, puddles)?;
                bytes += r.bytes;
                // The land in the water, where the level has water and a ground map (scenery.js `createWaterReflection`).
                if let (Some(map), Some(_)) = (inputs.ground, scene.level_ft) {
                    let tones = inputs.land_tones.map(|t| t.to_vec());
                    let l = crate::water_land::LandPass::new(d, q, shaders, map, &ground, inputs.reference_ft, tones.as_deref(), inputs.ground_tone, inputs.wraps)?;

                    bytes += l.bytes;
                    land = Some(l);
                }
                let fields = crate::water_surface::FieldViews { ground: &ground, land: land.as_ref().map(|l| &l.view), ripples: Some([&r.views[0], &r.views[1]]) };
                let s = crate::water_surface::SurfacePass::new(d, q, shaders, &lakes, scene.level_ft, inputs, &fields, view_layout, target, defines)?;
                bytes += s.bytes;
                surface_pass = Some(s);
                ripples = Some(r);
                underwater = Some(crate::underwater::Underwater::new(d, shaders, view_layout, target)?);
            }
            None => {
                if has_water && scene.frames.len() == 8 && scene.frame_side > 0 {
                    game = Some(GamePass::new(d, q, shaders, scene, &lakes, view_layout, target, defines, &mut bytes)?);
                }
                // "Rain puddles" without the port's own water on the level: a field for the puddles alone (scenery.js
                // `createWaterRipples` with the puddle map), the water everywhere none.
                if puddles.is_some() {
                    let (blank, _) = crate::water_surface::ground_texture(d, q, None, 0.0);
                    let r = crate::water_ripples::RipplePass::new(d, q, shaders, None, None, &blank, 0.0, puddles)?;
                    bytes += r.bytes;
                    ripples = Some(r);
                }
            }
        }
        // The base look's spray (no "Rich particles") and its rings (nor "Reflective water"): water-effects.js `blobs`,
        // `rings`.
        let sprites = match (&scene.blob, particles, has_water) {
            (Some(blob), false, true) => {
                // The lamps' picture: the target's format without the sRGB encoding (glow.wgsl's way).
                let after = Target { format: target.format.remove_srgb_suffix(), samples: target.samples };
                Some(crate::water_sprites::WaterSprites::new(d, q, shaders, blob, scene.ripple.as_deref(), true, surface.is_none(), view_layout, after, defines)?)
            }
            _ => None,
        };
        // The falls, in both looks, after the water and the lakes (render/waterfalls.js `createWaterfalls`).
        let falls = match scene.falls.as_ref().filter(|_| has_falls) {
            Some(fs) => {
                let wf = crate::water_falls::Waterfalls::new(d, q, shaders, fs, &scene.frames, scene.frame_side, scene.filtered, scene.wraps, view_layout, target, defines, sky.map(|s| s.0), surface_pass.as_ref().map(|s| s.detail_parts()))?;
                bytes += wf.bytes;
                Some(wf)
            }
            None => None,
        };
        let models = trucks
            .iter()
            .map(|t| {
                // The tire's radius: half its model's height (the simulation's own is not drawn with the truck).
                let ys = t.wheels[0].positions.iter().skip(1).step_by(3);
                let (lo, hi) = ys.fold((f32::INFINITY, f32::NEG_INFINITY), |(l, h), &y| (l.min(y), h.max(y)));
                let radius_ft = if hi > lo { ((hi - lo) / 2.0) as f64 } else { 2.75 };
                StirModel { hubs: t.hubs, tire_lift: t.tire_lift, radius_ft, hull: t.hull.clone() }
            })
            .collect();
        Ok(Some(Water {
            wet,
            game,
            surface: surface_pass,
            ripples,
            land,
            underwater,
            sprites,
            falls,
            sky_cap: sky.map_or([0.0; 3], |s| s.1),
            models,
            land_on: false,
            ripple_at: [0.0; 4],
            light: None,
            level_ft: scene.level_ft,
            lake_tiles: scene.lake_tiles.clone(),
            lake_cells: scene.lake_cells,
            lake_levels: scene.lake_levels.clone(),
            world_ft,
            clock: 0.0,
            bob_clock: 0.0,
            ice_seconds: 0.0,
            last_time: None,
            dt: 0.0,
            plane: [0.0; 4],
            level_now: scene.level_ft.map(|l| l as f64),
            eye_water: None,
            eye_y: 0.0,
            under: false,
            bytes,
        }))
    }

    fn lake_map(&self) -> Option<rules::LakeMap<'_>> {
        (!self.lake_tiles.is_empty()).then_some(rules::LakeMap { tile_map: &self.lake_tiles, cells: self.lake_cells, level_ft: &self.lake_levels })
    }

    /// Once a frame, before it is drawn (race.js's water each frame): the clocks, the bob, the eye's water, and what the
    /// shaders read. `eye` is the camera, game feet.
    pub fn frame(&mut self, q: &wgpu::Queue, f: &FrameInput) {
        let weather = f.light.weather;
        let dt = match self.last_time {
            Some(t) => (f.time_s - t).clamp(0.0, 0.1),
            None => 0.0,
        };
        self.last_time = Some(f.time_s);
        self.dt = dt;
        // The frames held still in Snow (water-effects.js `update`); the bob's clock runs on (race.js `waterClock`).
        if omc_rules::weather::plain_weather(weather) != rules::SNOW {
            self.clock += dt;
        }
        self.bob_clock += dt;
        self.ice_seconds = if omc_rules::weather::plain_weather(weather) == rules::SNOW { self.ice_seconds + dt } else { 0.0 };
        let bob = match (f.race.water.tide_ft, self.level_ft) {
            (Some(tide), Some(level)) => tide - level as f64,
            _ => rules::water_offset_ft(self.bob_clock, weather),
        };
        self.level_now = self.level_ft.map(|l| l as f64 + bob);
        let eye = f.camera.position;
        self.eye_water = rules::water_level_at(self.lake_map(), eye[0], eye[2], self.level_now);
        self.under = rules::is_underwater(eye[1], self.eye_water, weather);
        self.eye_y = eye[1];
        // Three worlds wide about the world the camera is over (`createWater` reach 3, `placeBlocks`).
        let w = self.world_ft as f64;
        let (kx, kz) = ((eye[0] / w).floor(), (eye[2] / w).floor());
        self.plane = [((kx - 1.0) * w) as f32, (-(kz + 2.0) * w) as f32, (3.0 * w) as f32, self.level_now.unwrap_or(-1e6) as f32];
        if let Some(g) = self.game.as_mut() {
            let layer = rules::WATER_FRAME_SEQUENCE[rules::water_frame_step(self.clock)] as f32;
            let u = GameUniform {
                at: [self.plane[3], rules::water_opacity(weather) as f32, layer, rules::ice_opacity(self.ice_seconds) as f32],
                plane: [self.plane[0], self.plane[1], self.plane[2], self.world_ft],
                // The mirror's camera, set for this frame before (`mirror_matrix`).
                mirror: g.u.mirror,
                mirror_on: g.u.mirror_on,
            };
            g.u = u;
            q.write_buffer(&g.uniform, 0, bytemuck::bytes_of(&u));
        }
    }

    /// The light on the water this frame, after `frame` (water-surface.js `update`, `mirrorSky`): `lit` the scene's
    /// lights, `natural` Natural light, `ambient` the white ambient light without it, `sky_on` whether the dome is shown,
    /// `horizon` the fog's colour (linear).
    #[allow(clippy::too_many_arguments)]
    pub fn light(&mut self, q: &wgpu::Queue, weather: i32, lit: &crate::light_rig::FrameLight, natural: bool, ambient: f32, flash: f32, sky_on: bool, horizon: [f32; 3]) {
        let _ = q;
        self.light = Some(FrameWaterLight { weather, lit: *lit, natural, ambient, flash, sky_on: sky_on && !self.under, horizon });
    }

    /// Before the world's pass (scenery.js `prepare`): the ripples stepped by the frame's wheels (`stir`, `step`), and
    /// the land in the water worked out for the eye (`water.prepare`), into `encoder`. The light of `light`'s call is
    /// the land's; `fade` the far fade (feet) of the classic fog.
    #[allow(clippy::too_many_arguments)]
    pub fn prepare(&mut self, d: &wgpu::Device, q: &wgpu::Queue, f: &FrameInput, lit: &crate::light_rig::FrameLight, natural: bool, fog: &crate::fog::Fog, haze: Option<[f32; 3]>, puddle_drop: Option<f64>, view_height: f32, timer: Option<&crate::timing::GpuTimer>) {
        let mut enc = d.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("water") });
        let encoder = &mut enc;
        let weather = f.light.weather;
        let frozen = omc_rules::weather::plain_weather(weather) == rules::SNOW;
        let lakes = (!self.lake_tiles.is_empty()).then_some(rules::LakeMap { tile_map: &self.lake_tiles, cells: self.lake_cells, level_ft: &self.lake_levels });
        if let Some(r) = self.ripples.as_mut() {
            let trucks: Vec<Option<crate::water_ripples::StirTruck>> = f
                .trucks
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    let m = self.models.get(t.model)?;
                    let (body, wheels, _) = crate::truck::truck_matrices(&t.pose, &m.hubs, &m.tire_lift);
                    let game = |v: glam::Vec3| [v.x as f64, v.y as f64, -v.z as f64];
                    let hubs = wheels.map(|w| game(w.w_axis.truncate()));
                    let hull = m.hull.iter().map(|p| game(body.transform_point3(glam::Vec3::new(p[0] as f32, p[1] as f32, -p[2] as f32)))).collect();
                    let radius_ft = f.race.water.radii.get(i).copied().filter(|r| *r > 0.0).unwrap_or(m.radius_ft);
                    Some(crate::water_ripples::StirTruck { hubs, radius_ft, spins: f.race.water.spins.get(i).copied(), on_ground: f.race.water.on_ground.get(i).copied(), hull })
                })
                .collect();
            let dt = if f.race.water.paused { 0.0 } else { self.dt };
            r.set_puddles(puddle_drop);
            r.stir(&trucks, dt, self.level_now, lakes, frozen);
            self.ripple_at = r.step(q, encoder, f.camera.position, self.eye_water, lakes.is_some(), frozen, timer);
        }
        // The base look's spray and rings (water-effects.js `update`): from each truck near the camera, its wheels' feet
        // where the simulation seats them.
        if self.sprites.is_some() {
            let trucks: Vec<crate::water_sprites::SprayTruck> = f
                .trucks
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    let m = &t.pose.matrix;
                    let radius = f.race.water.radii.get(i).copied().filter(|r| *r > 0.0).unwrap_or(2.75);
                    let ground_ft = match self.models.get(t.model) {
                        Some(sm) => {
                            let (_, wheels, _) = crate::truck::truck_matrices(&t.pose, &sm.hubs, &sm.tire_lift);
                            wheels.iter().map(|w| w.w_axis.y as f64).fold(f64::INFINITY, f64::min) - radius
                        }
                        None => t.pose.pos[1] - 3.0,
                    };
                    crate::water_sprites::SprayTruck { pos: t.pose.pos, yaw: m[2].atan2(m[8]), in_water: f.race.water.in_water.get(i).copied().unwrap_or(false), ground_ft }
                })
                .collect();
            let (level_now, lakes_map) = (self.level_now, lakes);
            let level_at = |x: f64, z: f64| rules::water_level_at(lakes_map, x, z, level_now);
            let dt = if f.race.water.paused { 0.0 } else { self.dt };
            if let Some(s) = self.sprites.as_mut() {
                s.frame(q, dt, &trucks, f.camera.position, &level_at, f.race.water.ground, omc_rules::weather::plain_weather(weather) == rules::RAIN, frozen);
            }
        }
        // The falls' clocks, places and light (waterfalls.js `update`): the scene's light on a matt face.
        if let Some(wf) = self.falls.as_mut() {
            let pi = std::f32::consts::PI;
            let (sky, ground) = if natural { (lit.sky.map(|c| c / pi), lit.ground.map(|c| c / pi)) } else { ([f.light.ambient / pi; 3], [f.light.ambient / pi; 3]) };
            let dt = if f.race.water.paused { 0.0 } else { self.dt };
            // The water the enhanced look is built on: the Reflective water's (its last frame's) while it is drawn, else
            // the falls' own from the scene's lights and sky (waterfalls.js `fillOwnWater`).
            let sun_light = lit.sun_light.map(|c| c / pi);
            let to_sun = lit.to_sun.normalize_or(glam::Vec3::Y);
            let (sky_on, horizon) = self.light.map_or((false, [0.6, 0.7, 0.8]), |l| (l.sky_on, l.horizon));
            let water = match self.surface.as_ref() {
                Some(s) => s.fall_water(),
                None => {
                    let height = to_sun.y.max(0.0);
                    crate::water_falls::FallWater {
                        daylight: [0, 1, 2].map(|i| sky[i] + sun_light[i] * height),
                        scatter: rules::WATER_SCATTER.map(|v| v as f32),
                        glint: sun_light.map(|c| if height > 0.0 { c * pi } else { 0.0 }),
                        sky_on,
                        cap: self.sky_cap,
                        horizon,
                        dark: omc_rules::atmosphere::backdrop_dark(weather).unwrap_or(0.0) as f32,
                        veil: 0.0,
                        // The falls' own water has no Normal-Water (waterfalls.js `uWaterDetailAt` x 0).
                        detail: [0.0, 1.0, 0.0, 8192.0],
                    }
                }
            };
            wf.frame(q, f.camera.position, dt, weather, sun_light, to_sun.to_array(), sky, ground, f.draw_distance_ft as f64, &water);
        }
        // The land in the water, but not from under it, nor on ice: the light as the water reckons its daylight. Not
        // where "Realistic water" mirrors the world's mirrored picture this frame, which shows the land itself.
        let mirrored = self.surface.as_ref().is_some_and(|s| s.mirrors());
        if mirrored {
            self.land_on = false;
        }
        if let Some(l) = self.land.as_mut().filter(|_| !mirrored) {
            let pi = std::f32::consts::PI;
            let sky = if natural { lit.sky.map(|c| c / pi) } else { [f.light.ambient / pi; 3] };
            let horizon = fog.color.map(|c| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) });
            let light = crate::water_land::LandLight {
                sun: lit.to_sun.normalize_or(glam::Vec3::Y).to_array(),
                sun_light: lit.sun_light.map(|c| c / pi),
                sky_light: sky,
                horizon,
                // The volume's haze where it is on, else the classic fog's ramp (water-surface.js `landLight`).
                fade: haze.map(|h| [h[1], h[2]]).unwrap_or([fog.near, fog.far]),
                haze: haze.map(|h| h[0]).unwrap_or(0.0),
            };
            let eye = crate::frame::to_scene(f.camera.position).as_vec3().to_array();
            self.land_on = l.render(q, encoder, eye, if frozen { None } else { self.level_now.map(|v| v as f32) }, &light, timer);
        }
        if self.ripples.is_some() || self.land.is_some() {
            crate::queue_gate::submit(q, Some(enc.finish()));
        }
        // The surface's numbers for the frame, with the ripples and the land as they now are.
        let (dt, plane, land_on, ripple_at) = (self.dt, self.plane, self.land_on, self.ripple_at);
        let (under, eye_water) = (self.under_amount(), self.eye_water.unwrap_or(0.0) as f32);
        if let (Some(s), Some(l)) = (self.surface.as_mut(), self.light) {
            s.frame(q, dt, l.weather, &l.lit, l.natural, l.ambient, l.flash, l.sky_on, l.horizon, plane, land_on, ripple_at);
            // What fills the water about the eye (scenery.js `underwater`), in the water's colour at the eye's depth.
            if let Some(u) = self.underwater.as_mut() {
                let (sun, to_sun) = s.shafting(l.weather);
                let fog_linear = fog.color.map(|c| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) });
                let dt = if f.race.water.paused { 0.0 } else { dt };
                u.frame(q, dt, under, eye_water, fog_linear, s.daylight(), sun, to_sun, view_height, f.camera.fov_deg as f32);
            }
        }
    }

    /// A blow at game (x, z) at `speed_ft_s` stars the ice of "Reflective water" in Snow (water-surface.js `strike`);
    /// how far its cracks will reach, feet (0 with no ice).
    pub fn strike_ice(&mut self, x: f64, z: f64, speed_ft_s: f64) -> f64 {
        self.surface.as_mut().map_or(0.0, |s| s.strike(x, z, speed_ft_s))
    }

    /// Truck `truck`'s body dragged over the ice, `points` of it down on it (water-surface.js `drag`).
    pub fn drag_ice(&mut self, truck: usize, points: &[[f64; 2]]) {
        if let Some(s) = self.surface.as_mut() {
            s.drag(truck, points);
        }
    }

    /// The base look's spray and rings have something to draw this frame (`draw_sprites`).
    pub fn sprites_any(&self) -> bool {
        self.sprites.as_ref().is_some_and(|s| s.any())
    }

    /// The base look's spray and rings, added to the picture in gamma space as three.js adds them on its canvas: in the
    /// pass on the lamps' picture without the sRGB encoding (or as light on the lens's half floats), with the game's
    /// own effects (renderer.rs, classic effects).
    pub fn draw_sprites(&self, pass: &mut wgpu::RenderPass, group0: &wgpu::BindGroup) -> u32 {
        self.sprites.as_ref().map(|s| s.draw(pass, group0).0).unwrap_or(0)
    }

    /// The ripples' field's picture the readers bind (the one each frame's steps end in: water_ripples.rs).
    pub fn ripple_view(&self) -> Option<&wgpu::TextureView> {
        self.ripples.as_ref().map(|r| &r.views[0])
    }

    /// The water's level now, bob and all (None: no track water): where the rain and snow stop (precipitation.rs).
    pub fn level_now(&self) -> Option<f64> {
        self.level_now
    }

    /// The ripples' field for the puddles' shader (ground-surface.js `uRipples`, `uRippleAt`): its two pictures, which
    /// one was stepped into last, and where it lies (its corner on the map in feet, 1 / its width, whether it runs).
    pub fn ripple_field(&self) -> Option<([&wgpu::TextureView; 2], usize, [f32; 4])> {
        self.ripples.as_ref().map(|r| ([&r.views[0], &r.views[1]], r.read, self.ripple_at))
    }

    /// How far under the water the eye is, 0 to 1: it comes on over the first half foot (race.js `scenery.underwater`).
    pub fn under_amount(&self) -> f32 {
        match (self.under, self.eye_water) {
            (true, Some(level)) => ((level - self.eye_y) / 0.5).clamp(0.0, 1.0) as f32,
            _ => 0.0,
        }
    }

    /// MTM2's water reflections (water-mirror.js): the level of the game's water to mirror the world in this frame, or
    /// None (no game's water, Snow's ice, "Reflective water" mirrors in its own way). "Realistic water" (OMC's own)
    /// mirrors the world's mirrored picture too.
    pub fn mirror_level(&self, weather: i32) -> Option<f32> {
        if self.game.is_none() && !self.realistic() {
            return None;
        }
        if omc_rules::weather::plain_weather(weather) == rules::SNOW || self.level_ft.is_none() {
            return None;
        }
        self.level_now.map(|l| l as f32)
    }

    /// What of the mirror's picture "Realistic water" can read this frame (renderer.rs "water mirror"): the water's
    /// squares and the lakes the view `view_proj` from `eye` (scene feet) meets and the ground does not wholly hide, at
    /// the track's water `level`, in each copy of the world drawn (`copies`, the first the one under the eye), cut at the
    /// eye's plane and taken onto the picture, with `margin` (in the picture's -1 to 1 across and up) round them for the
    /// waves' turn of what they mirror. The whole of it where the water runs off the ground map.
    pub fn mirror_reach(&self, view_proj: &glam::Mat4, eye: glam::Vec3, copies: &[[f32; 4]; 9], level: f32, margin: [f32; 2]) -> MirrorReach {
        let Some(wet) = &self.wet else { return MirrorReach::Whole };
        let frustum = crate::occlusion::Frustum::new(view_proj);
        let tile = WET_MAP_FT / WET_TILES as f32;
        // The ground the eye's lines are read over: the copy under the eye, the others its repeats.
        let wraps = copies.iter().skip(1).any(|c| c[3] != 0.0);
        let under = [copies[0][0], -copies[0][1]];
        // Left, bottom, right, top.
        let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        let mut add = |x: [f32; 2], z: [f32; 2], y: f32, ground: bool| {
            let mid = glam::Vec3::new((x[0] + x[1]) / 2.0, y, (z[0] + z[1]) / 2.0);
            let half = glam::Vec3::new((x[1] - x[0]) / 2.0, 1.0, (z[1] - z[0]) / 2.0);
            if !frustum.meets_box(mid, half) {
                return;
            }
            // Seen at its middle or near a corner past the ground (game x, z).
            let inset = 0.1 * (x[1] - x[0]);
            let points = [[mid.x, -mid.z], [x[0] + inset, -(z[0] + inset)], [x[1] - inset, -(z[0] + inset)], [x[0] + inset, -(z[1] - inset)], [x[1] - inset, -(z[1] - inset)]];
            if ground && !points.iter().any(|p| wet.seen([eye.x, eye.y, -eye.z], *p, y, under, wraps)) {
                return;
            }
            square_bounds(view_proj, [[x[0], z[0]], [x[1], z[0]], [x[1], z[1]], [x[0], z[1]]], y, &mut b);
        };
        for copy in copies.iter().enumerate().filter(|(k, c)| *k == 0 || c[3] != 0.0).map(|(_, c)| c) {
            for (i, low) in wet.low.iter().enumerate() {
                if *low >= level + WET_MARGIN_FT {
                    continue;
                }
                let (tx, tz) = (i % WET_TILES, i / WET_TILES);
                if tx == 0 || tz == 0 || tx == WET_TILES - 1 || tz == WET_TILES - 1 {
                    return MirrorReach::Whole;
                }
                // Its wet part while the water stands no higher than it was made for, else all of it; game x and z to
                // scene x and z (-game z), in the copy.
                let (gx, gz) = (tx as f32 * tile, tz as f32 * tile);
                let [x0, x1, z0, z1] = if level < wet.level + WET_PART_FT - WET_MARGIN_FT && wet.part[i][0] < wet.part[i][1] { wet.part[i] } else { [gx, gx + tile, gz, gz + tile] };
                add([x0 + copy[0], x1 + copy[0]], [copy[1] - z1, copy[1] - z0], level, true);
            }
            for l in &wet.lakes {
                add([l[0] + copy[0], l[1] + copy[0]], [l[2] + copy[1], l[3] + copy[1]], l[4], false);
            }
        }
        let r = [(b[0] - margin[0]).max(-1.0), (b[1] - margin[1]).max(-1.0), (b[2] + margin[0]).min(1.0), (b[3] + margin[1]).min(1.0)];
        if r[0] >= r[2] || r[1] >= r[3] {
            return MirrorReach::Nothing;
        }
        MirrorReach::Within(r)
    }

    /// "Realistic water" draws the open water (water_surface.rs `SurfaceInputs::realistic`).
    pub fn realistic(&self) -> bool {
        self.surface.as_ref().is_some_and(|s| s.realistic)
    }

    /// The mirrored world's picture the game's water shows (a new one when the screen's size changed), and "Realistic
    /// water"'s: the same picture with its smaller ones (`levels` of them, `size` texels the first).
    pub fn set_mirror(&mut self, d: &wgpu::Device, view: Option<&wgpu::TextureView>, all: Option<(&wgpu::TextureView, &wgpu::TextureView, [u32; 2], u32)>) {
        if let Some(g) = self.game.as_mut() {
            g.group = g.parts.group(d, &g.uniform, view);
        }
        if let Some(s) = self.surface.as_mut().filter(|s| s.realistic) {
            let (v, size, levels) = all.map_or((None, [1, 1], 1), |(v, depth, size, levels)| (Some((v, depth)), size, levels));
            s.set_mirror(d, v, size, levels);
        }
    }

    /// This frame's mirrored camera (its projection times its view), or None where the mirror is not drawn.
    pub fn mirror_matrix(&mut self, q: &wgpu::Queue, m: Option<glam::Mat4>) {
        if let Some(s) = self.surface.as_mut() {
            s.mirror_matrix(m);
        }
        if let Some(g) = self.game.as_mut() {
            if let Some(m) = m {
                g.u.mirror = m.to_cols_array();
            }
            g.u.mirror_on = [m.is_some() as u32 as f32, 0.0, 0.0, 0.0];
            q.write_buffer(&g.uniform, 0, bytemuck::bytes_of(&g.u));
        }
    }

    /// The weather changed in a race (`Renderer::set_sky`): the port's water mirrors the new sky.
    pub fn set_sky(&mut self, d: &wgpu::Device, sky: &wgpu::TextureView, cap: [f32; 3]) {
        if let Some(s) = self.surface.as_mut() {
            s.set_sky(d, sky, cap);
        }
    }

    /// The eye is under the water this frame (game/weather.js `isUnderwater`: never in Snow).
    pub fn eye_under(&self) -> bool {
        self.under
    }

    /// The fog under the water (weather-scene.js `applyFog`): the game's, 320 ft in the weather's fog colour (linear RGB),
    /// or None above it. The world's clear colour is the fog's.
    pub fn under_fog(&self, weather: i32) -> Option<crate::fog::Fog> {
        if !self.under {
            return None;
        }
        // With the port's own water the eye is in water: it sees as far as water lets it, in the water's colour as the
        // day lights it, darkened and reddened away with the eye's depth (`underColor`, `lightAtDepth`).
        if let Some(s) = &self.surface {
            let deep = rules::light_at_depth(self.eye_water.unwrap_or(0.0) - self.eye_y);
            let c = s.under_color();
            let linear = [0, 1, 2].map(|i| c[i] * deep[i] as f32);
            return Some(crate::fog::Fog { color: linear.map(linear_to_srgb), near: 0.0, far: rules::UNDERWATER.sight_ft as f32 });
        }
        let w = omc_rules::weather::weather_look(weather);
        let shade = w.fog_shade / 255.0;
        let color = w.fog_color.map(|c| (c as f64 * shade) as f32);
        Some(crate::fog::Fog { color, near: 0.0, far: rules::UNDERWATER_FOG_FT as f32 })
    }

    /// What is drawn after the blended scenery (`renderOrder` 4): the motes and the sun's shafts under the water.
    pub fn draw_after(&self, pass: &mut wgpu::RenderPass, group0: &wgpu::BindGroup) -> (u32, u64) {
        self.underwater.as_ref().map(|u| u.draw(pass, group0)).unwrap_or((0, 0))
    }

    /// Draws the water into the world's pass (`draw_world`, after the sky and before the blended scenery); `group0` is
    /// the world's view group.
    pub fn draw(&self, pass: &mut wgpu::RenderPass, group0: &wgpu::BindGroup, ssr: Option<&wgpu::BindGroup>, weather: i32) -> (u32, u64) {
        let (mut calls, mut triangles) = self.draw_water(pass, group0, ssr, weather);
        // The falls after the water and the lakes (waterfalls.js `WATERFALL_ORDER`).
        if let Some(wf) = &self.falls {
            let (c, t) = wf.draw(pass, group0);
            calls += c;
            triangles += t;
        }
        (calls, triangles)
    }

    fn draw_water(&self, pass: &mut wgpu::RenderPass, group0: &wgpu::BindGroup, ssr: Option<&wgpu::BindGroup>, weather: i32) -> (u32, u64) {
        let (mut calls, mut triangles) = (0u32, 0u64);
        if let Some(s) = &self.surface {
            return s.draw(pass, group0, ssr, omc_rules::weather::plain_weather(weather) == rules::SNOW, self.level_ft.is_some());
        }
        let Some(g) = &self.game else { return (0, 0) };
        pass.set_bind_group(0, group0, &[]);
        pass.set_bind_group(1, &g.group, &[]);
        if self.level_ft.is_some() {
            pass.set_pipeline(&g.plane);
            pass.draw(0..4, 0..1);
            calls += 1;
            triangles += 2;
        }
        if let Some((vb, ib, n)) = &g.lake_mesh {
            pass.set_pipeline(&g.lake);
            pass.set_vertex_buffer(0, vb.slice(..));
            pass.set_index_buffer(ib.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..*n, 0, 0..9);
            calls += 1;
            triangles += *n as u64 / 3 * 9;
        }
        // The game's ice over the track's water in Snow (water-effects.js: `ice.visible = snowing`).
        if let (Some(ice), true, true) = (&g.ice, omc_rules::weather::plain_weather(weather) == rules::SNOW, self.level_ft.is_some()) {
            pass.set_pipeline(ice);
            pass.draw(0..4, 0..1);
            calls += 1;
            triangles += 2;
        }
        (calls, triangles)
    }
}

impl GamePass {
    #[allow(clippy::too_many_arguments)]
    fn new(d: &wgpu::Device, q: &wgpu::Queue, shaders: &mut crate::shader::Shaders, scene: &WaterScene, lakes: &[LakeSheet], view_layout: &wgpu::BindGroupLayout, target: Target, defines: &[&'static str], bytes: &mut u64) -> Result<GamePass, String> {
        let side = scene.frame_side;
        // The frames' smaller pictures made the same far off (`steadyMipmaps`), where they are all one size.
        let levels = steady_mipmaps(&scene.frames, side, 1, 3);
        let mips = levels.first().map(|l| l.len() as u32).unwrap_or(1);
        let frames = d.create_texture(&wgpu::TextureDescriptor {
            label: Some("water frames"),
            size: wgpu::Extent3d { width: side, height: side, depth_or_array_layers: 8 },
            mip_level_count: mips,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        for (layer, chain) in levels.iter().enumerate() {
            let mut s = side;
            for (mip, px) in chain.iter().enumerate() {
                q.write_texture(
                    wgpu::TexelCopyTextureInfo { texture: &frames, mip_level: mip as u32, origin: wgpu::Origin3d { x: 0, y: 0, z: layer as u32 }, aspect: wgpu::TextureAspect::All },
                    px,
                    wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(s * 4), rows_per_image: Some(s) },
                    wgpu::Extent3d { width: s, height: s, depth_or_array_layers: 1 },
                );
                *bytes += px.len() as u64;
                s = (s / 2).max(1);
            }
        }
        // Mipmapped in either look; the classic one point by point near (water-effects.js: NearestFilter,
        // NearestMipmapLinearFilter), the enhanced one filtered.
        let filter = if scene.filtered { wgpu::FilterMode::Linear } else { wgpu::FilterMode::Nearest };
        let frame_sampler = d.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("water frames"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: filter,
            min_filter: filter,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        // The ice: linear, no mipmaps (`LinearFilter`).
        let (ice_side, ice_px) = scene.ice.clone().unwrap_or((1, vec![0; 4]));
        let ice_tex = d.create_texture_with_data(
            q,
            &wgpu::TextureDescriptor {
                label: Some("water ice"),
                size: wgpu::Extent3d { width: ice_side, height: ice_side, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &ice_px,
        );
        *bytes += ice_px.len() as u64;
        let ice_sampler = d.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("water ice"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let uniform = d.create_buffer(&wgpu::BufferDescriptor { label: Some("water"), size: std::mem::size_of::<GameUniform>() as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let fs = wgpu::ShaderStages::FRAGMENT;
        let vf = wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT;
        let tex2d = |dim| wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: dim, multisampled: false };
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("water"),
            entries: &[
                wgpu::BindGroupLayoutEntry { binding: 0, visibility: vf, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 1, visibility: fs, ty: tex2d(wgpu::TextureViewDimension::D2Array), count: None },
                wgpu::BindGroupLayoutEntry { binding: 2, visibility: fs, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
                wgpu::BindGroupLayoutEntry { binding: 3, visibility: fs, ty: tex2d(wgpu::TextureViewDimension::D2), count: None },
                wgpu::BindGroupLayoutEntry { binding: 4, visibility: fs, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
                // MTM2's water reflections: the mirrored world's picture.
                wgpu::BindGroupLayoutEntry { binding: 5, visibility: fs, ty: tex2d(wgpu::TextureViewDimension::D2), count: None },
                wgpu::BindGroupLayoutEntry { binding: 6, visibility: fs, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ],
        });
        let no_mirror = d
            .create_texture_with_data(
                q,
                &wgpu::TextureDescriptor {
                    label: Some("no mirror"),
                    size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                },
                wgpu::util::TextureDataOrder::LayerMajor,
                &[0, 0, 0, 255],
            )
            .create_view(&Default::default());
        let mirror_sampler = d.create_sampler(&wgpu::SamplerDescriptor { label: Some("water mirror"), mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() });
        let parts = GameParts {
            layout,
            frames: frames.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() }),
            frame_sampler,
            ice: ice_tex.create_view(&wgpu::TextureViewDescriptor::default()),
            ice_sampler,
            mirror_sampler,
            no_mirror,
        };
        let group = parts.group(d, &uniform, None);
        let layout = &parts.layout;
        let module = shaders.module(d, crate::shader::WATER_GAME, defines)?;
        let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("water"), bind_group_layouts: &[Some(view_layout), Some(layout)], immediate_size: 0 });
        let lake_vb = [Some(wgpu::VertexBufferLayout { array_stride: 12, step_mode: wgpu::VertexStepMode::Vertex, attributes: &wgpu::vertex_attr_array![0 => Float32x3] })];
        let make = |label: &str, vs: &str, fs: &str, strip: bool, buffers: &[Option<wgpu::VertexBufferLayout>]| sheet_pipeline(d, &pl, &module, label, vs, fs, strip, buffers, target);
        // Each on a thread of its own (shader.rs `parallel`).
        type Sheet<'a> = (&'a str, &'a str, &'a str, bool, &'a [Option<wgpu::VertexBufferLayout<'a>>]);
        let jobs: Vec<Sheet> =
            [("water plane", "vs_plane", "fs_main", true, &[][..]), ("water lakes", "vs_lake", "fs_main", false, &lake_vb[..])].into_iter().chain(scene.ice.as_ref().map(|_| ("water ice", "vs_ice", "fs_ice", true, &[][..]))).collect();
        let mut built = crate::shader::parallel(jobs, |(label, vs, fs, strip, buffers)| make(label, vs, fs, strip, buffers)).into_iter();
        let (plane, lake) = built.next().zip(built.next()).ok_or("the water's pipelines")?;
        let ice = built.next();
        // The lakes' own sheets (their shores are the Reflective water's).
        let (mut positions, mut indices) = (Vec::<f32>::new(), Vec::<u32>::new());
        for l in lakes.iter().filter(|l| l.dry.is_empty()) {
            let base = (positions.len() / 3) as u32;
            positions.extend_from_slice(&l.positions);
            indices.extend(l.indices.iter().map(|i| i + base));
        }
        let lake_mesh = (!indices.is_empty()).then(|| {
            *bytes += (positions.len() * 4 + indices.len() * 4) as u64;
            (
                d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("lakes"), contents: bytemuck::cast_slice(&positions), usage: wgpu::BufferUsages::VERTEX }),
                d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("lakes"), contents: bytemuck::cast_slice(&indices), usage: wgpu::BufferUsages::INDEX }),
                indices.len() as u32,
            )
        });
        Ok(GamePass { plane, lake, ice, uniform, u: GameUniform::zeroed(), group, parts, lake_mesh })
    }
}

/// A linear colour component as sRGB (the fog's colour is given encoded).
fn linear_to_srgb(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// tests/steady-mips.test.mjs's rule: far off every frame is the same water, near the eye each is itself.
    #[test]
    fn the_frames_far_mipmaps_are_one_picture_and_the_first_is_each_frames_own() {
        let side = 8u32;
        let frame = |v: u8| (0..side * side).flat_map(|_| [v, v, v, 255]).collect::<Vec<u8>>();
        let frames = vec![frame(40), frame(200)];
        let levels = steady_mipmaps(&frames, side, 1, 3);
        assert_eq!(levels[0].len(), 4);
        assert_eq!(levels[0][0], frames[0]);
        assert_eq!(levels[1][0], frames[1]);
        assert_eq!(levels[0][3], levels[1][3], "from the third halving on, one picture");
        assert_ne!(levels[0][1], levels[1][1], "the first halving is still mostly each frame's own");
        assert_eq!(levels[0][3][3], 255);
    }
}
