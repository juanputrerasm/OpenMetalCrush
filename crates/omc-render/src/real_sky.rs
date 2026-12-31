//! The realistic sky and its clouds (docs/SKY.md): OpenMetalCrush's own, not in OpenMTM2, whose sky is the game's
//! painted dome (render/track-scene.js `createSky`, sky.rs here). With "Realistic sky" on, a track that has a sky has
//! this one in its place: the air's colour worked out from the sun (omc-rules `sky`, sky_model.wgsl `air`), the sun's
//! or the moon's disc, the stars at night, and with "Cloud quality" above Off the weather's clouds marched through as a layer
//! over the land. Each frame before the world (`encode`):
//!
//! - the air's colour for every way, a small picture the rest reads (`fs_air`);
//! - the sky's round picture, the air with the clouds over it, and its smaller pictures: what the water, the puddles,
//!   Community Patch 3's shiny materials and the dome seen from another eye (the mirror, the headset) show of the sky,
//!   in the painted sky's place (`round_view`);
//! - the clouds along every way the eye looks, at a fraction of the scene's size (the quality's `shrink`), each frame's
//!   march started at a point of its own so that gathered over the frames (`fs_gather`) the steps between fill in. In
//!   the headset, once for both eyes, through a lens as wide as the two together (xr `both_eyes_fov`).
//!
//! The dome itself is drawn where the game's is (renderer.rs `draw_world`), with the game's own rings.

use crate::shader::Shaders;
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};
use omc_rules::sky::{cloud_light, cloud_quality, cloud_shape, CloudOptions, sky_look, sky_sun, sky_tones, sun_or_moon, sunlight_at, CloudQuality, MOON_RADIUS, SUN_RADIUS};

/// The shared module (shader.rs `MODULES`), the passes, the dome and the noises' maker.
pub const SKY_MODEL: (&str, &str) = ("sky_model.wgsl", include_str!("shaders/sky_model.wgsl"));
pub const SKY_PASSES: (&str, &str) = ("sky_passes.wgsl", include_str!("shaders/sky_passes.wgsl"));
pub const SKY_DOME: (&str, &str) = ("sky_dome.wgsl", include_str!("shaders/sky_dome.wgsl"));
pub const SKY_NOISE: (&str, &str) = ("sky_noise.wgsl", include_str!("shaders/sky_noise.wgsl"));

/// The air's picture (bearing across, height down), the round picture and its smaller ones.
const AIR_SIZE: [u32; 2] = [256, 128];
const ROUND_SIZE: [u32; 2] = [512, 128];
const ROUND_MIPS: u32 = 8;
/// The pictures are light, in half floats.
const PICTURE: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// The noises' sides (sky_noise.wgsl).
const SHAPE_SIDE: u32 = 128;
const DETAIL_SIDE: u32 = 32;
/// This frame's share of the gathered clouds: about the last eight frames are in the picture.
const GATHER_SHARE: f32 = 0.12;
/// How far the march looks along a way, feet: some 25 miles, where the clouds are gone into the haze.
const MARCH_REACH_FT: f32 = 130_000.0;
/// The bearing the wind blows the clouds toward (scene x, z).
const WIND_WAY: [f64; 2] = [0.8, 0.6];
/// The moon's lit share: a waxing gibbous moon.
const MOON_PHASE: f32 = 0.8;
/// How bright the sun's disc is drawn through the lens (light); on an encoded picture it is as bright as it can be.
const DISC_LIGHT: f32 = 24.0;
/// An eye that moves this far in a frame, feet, or turns this much (the cosine), starts the clouds' picture again.
const CUT_FT: f32 = 300.0;
const CUT_TURN: f32 = 0.8;

/// sky_model.wgsl `SkyParams`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable, Default)]
struct SkyUniform {
    sun: [f32; 4],
    sun_light: [f32; 4],
    air: [f32; 4],
    layer: [f32; 4],
    cloud: [f32; 4],
    wind: [f32; 4],
    light_above: [f32; 4],
    light_below: [f32; 4],
    light_sun: [f32; 4],
    horizon: [f32; 4],
    disc: [f32; 4],
    eye: [f32; 4],
    inv_view_proj: [f32; 16],
    last_view_proj: [f32; 16],
    view_proj: [f32; 16],
    size: [f32; 4],
    march: [f32; 4],
    gather: [f32; 4],
    misc: [f32; 4],
    lights: [f32; 4],
    track: [f32; 4],
}

/// The clouds' noises (sky_noise.wgsl), made once on the graphics card for the renderer and kept across races.
pub(crate) struct CloudNoise {
    shape: wgpu::TextureView,
    detail: wgpu::TextureView,
    pub bytes: u64,
}

impl CloudNoise {
    pub fn new(d: &wgpu::Device, q: &wgpu::Queue, shaders: &mut Shaders) -> Result<CloudNoise, String> {
        let make = |label: &str, side: u32| {
            d.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: side, height: side, depth_or_array_layers: side },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D3,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
        };
        let (shape, detail) = (make("cloud shapes", SHAPE_SIDE), make("cloud detail", DETAIL_SIDE));
        let storage = |binding: u32| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::StorageTexture { access: wgpu::StorageTextureAccess::WriteOnly, format: wgpu::TextureFormat::Rgba8Unorm, view_dimension: wgpu::TextureViewDimension::D3 },
            count: None,
        };
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("cloud noise"), entries: &[storage(0), storage(1)] });
        let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("cloud noise"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        let module = shaders.module(d, SKY_NOISE, &[])?;
        let pipeline = |entry: &str| {
            d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("cloud noise"),
                layout: Some(&pl),
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: crate::pipeline_cache::get(d),
            })
        };
        let (shape_view, detail_view) = (shape.create_view(&Default::default()), detail.create_view(&Default::default()));
        let group = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cloud noise"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&shape_view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&detail_view) },
            ],
        });
        let mut encoder = d.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("cloud noise") });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("cloud noise"), timestamp_writes: None });
            pass.set_bind_group(0, &group, &[]);
            pass.set_pipeline(&pipeline("cs_shape"));
            pass.dispatch_workgroups(SHAPE_SIDE / 4, SHAPE_SIDE / 4, SHAPE_SIDE / 4);
            pass.set_pipeline(&pipeline("cs_detail"));
            pass.dispatch_workgroups(DETAIL_SIDE / 4, DETAIL_SIDE / 4, DETAIL_SIDE / 4);
        }
        crate::queue_gate::submit(q, [encoder.finish()]);
        let bytes = 4 * (SHAPE_SIDE.pow(3) + DETAIL_SIDE.pow(3)) as u64;
        Ok(CloudNoise { shape: shape_view, detail: detail_view, bytes })
    }
}

/// A track's own sky (omc-rules `ambience`: its .TXV's colours and picture), which Clear weather's sky takes in place of
/// the air: the painted sky's art, whose alpha is how much of it is the picture's.
pub(crate) struct TrackSky {
    pub view: wgpu::TextureView,
    /// Its colours overhead and at the horizon, where it has colours of its own (`track_tones`): the lights', the
    /// paint's and the clouds'. None: its picture alone, over the weather's air.
    pub tones: Option<omc_rules::lighting::SkyTones>,
}

/// The tones of a track's own sky (lighting `sky_tones`, as the painted sky's), where its colours cover the whole of it:
/// a picture alone leaves the air's.
pub(crate) fn track_tones(sky: &crate::scene::Sky) -> Option<omc_rules::lighting::SkyTones> {
    sky.track.filter(|t| t.colours).map(|_| omc_rules::lighting::sky_tones(Some((&sky.rgba, sky.width, sky.height))))
}

/// What the sky is drawn for this frame.
pub(crate) struct SkyFrame {
    pub weather: i32,
    /// The way to the sun (scene axes), as the lights have it.
    pub to_sun: Vec3,
    pub eye: Vec3,
    pub forward: Vec3,
    /// The eye's turn and lens, unshifted (the temporal anti-aliasing's shift is less than a pixel of the clouds'; TAA
    /// takes the sky with them in it from the frame before at the pixel's own place: `unshifted_clouds`).
    pub view: Mat4,
    pub proj: Mat4,
    /// The scene's picture, pixels.
    pub size: [u32; 2],
    /// The race's clock, seconds.
    pub time_s: f64,
    /// The dome's radius, feet (renderer.rs's sky uniform).
    pub dome_radius: f32,
    /// The weather shows the sky (weather-scene.js `skyShown`): without, nothing of it is worked out.
    pub shown: bool,
    /// Options' "Night sky brightness" (`light_rig::real_sky_shade`).
    pub night: f32,
}

/// The clouds' pictures at one size: this frame's march, and the two the frames are gathered in turn about.
struct CloudPictures {
    size: [u32; 2],
    now: wgpu::TextureView,
    gathered: [wgpu::TextureView; 2],
    /// The gather's group (this frame's, the other gathered) by which is written; the dome's by which was written.
    gather_groups: [wgpu::BindGroup; 2],
    dome_groups: [wgpu::BindGroup; 2],
    bytes: u64,
}

fn picture(d: &wgpu::Device, label: &str, size: [u32; 2], mips: u32) -> wgpu::Texture {
    d.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: size[0].max(1), height: size[1].max(1), depth_or_array_layers: 1 },
        mip_level_count: mips,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: PICTURE,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}

/// Two numbers from 0 to 1 for this race's clouds ("Random clouds"), from the clock: the sky is only drawn, never raced
/// on, so nothing else need roll the same.
fn race_roll() -> [f64; 2] {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
    let mut x = nanos ^ 0x9E37_79B9_7F4A_7C15;
    let mut next = || {
        // splitmix64
        x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = x;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    };
    [next(), next()]
}

/// The group the sky's passes and its dome read (sky_model.wgsl): the uniform, the noises (shapes, detail), the samplers
/// (repeating, clamped), and with `air` the air's picture and the track's own sky.
fn base_group(d: &wgpu::Device, layout: &wgpu::BindGroupLayout, buffer: &wgpu::Buffer, noises: &[wgpu::TextureView; 2], samplers: &[wgpu::Sampler; 2], air: Option<(&wgpu::TextureView, &wgpu::TextureView)>) -> wgpu::BindGroup {
    let mut entries = vec![
        wgpu::BindGroupEntry { binding: 0, resource: buffer.as_entire_binding() },
        wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&noises[0]) },
        wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&noises[1]) },
        wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&samplers[0]) },
        wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::Sampler(&samplers[1]) },
    ];
    if let Some((air, track)) = air {
        entries.push(wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(air) });
        entries.push(wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::TextureView(track) });
    }
    d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("realistic sky"), layout, entries: &entries })
}

/// The realistic sky of a loaded track.
pub(crate) struct RealSky {
    quality: Option<CloudQuality>,
    /// The clouds' options and this race's roll of them (two numbers from 0 to 1, new each race).
    cloud_options: CloudOptions,
    cloud_roll: [f64; 2],
    hdr: bool,
    buffer: wgpu::Buffer,
    uniform: SkyUniform,
    /// The sky's group with the air's picture, and without it for the pass that draws it.
    base: wgpu::BindGroup,
    /// What `base` is made from again when the track's own sky changes (`set_track_sky`): its layout, the noises, the
    /// two samplers.
    base_layout: wgpu::BindGroupLayout,
    noises: [wgpu::TextureView; 2],
    samplers: [wgpu::Sampler; 2],
    /// The track's own sky, and a clear texel in its place without one.
    track: Option<TrackSky>,
    no_track: wgpu::TextureView,
    base_air: wgpu::BindGroup,
    pass_layout: wgpu::BindGroupLayout,
    dome_layout: wgpu::BindGroupLayout,
    air_view: wgpu::TextureView,
    /// The round picture: each of its sizes to draw into, all of them as one picture (the dome's), and as a one-layer
    /// array (what the water, the puddles and Community Patch 3's materials bind in the painted sky's place).
    round_mips: Vec<wgpu::TextureView>,
    round_all: wgpu::TextureView,
    round_array: wgpu::TextureView,
    /// How much of the sun shows through the clouds: one texel, for the lens flare.
    sun_seen: wgpu::TextureView,
    /// The groups the passes bind first: the one before each smaller round picture, and the filler for the rest.
    halve_groups: Vec<wgpu::BindGroup>,
    filler_group: wgpu::BindGroup,
    /// The dome's group where there are no clouds of the eye's own (they are the round picture's).
    dome_round_group: wgpu::BindGroup,
    clouds: Option<CloudPictures>,
    air_pipe: wgpu::RenderPipeline,
    round_pipe: wgpu::RenderPipeline,
    sun_pipe: wgpu::RenderPipeline,
    halve_pipe: wgpu::RenderPipeline,
    clouds_pipe: Option<(wgpu::RenderPipeline, wgpu::RenderPipeline)>,
    dome: wgpu::RenderPipeline,
    dome_round: wgpu::RenderPipeline,
    /// Which gathered picture holds the clouds so far.
    written: usize,
    /// The clouds' picture starts again next frame.
    restart: bool,
    frame: u32,
    wind_ft: [f64; 2],
    last_time: Option<f64>,
    last: Option<(Mat4, Vec3, Vec3)>,
    /// The ground the layer's heights are over: under the eye on the first frame.
    ground_ft: Option<f32>,
    /// The weather and the sun the light was last worked out for, and the sky's tones then (for the lights and paint).
    lit_for: Option<(i32, [i32; 3])>,
    tones: Option<([f64; 3], [f64; 3])>,
    /// The eye's clouds were marched this frame (else the dome shows the round picture's).
    eye_clouds: bool,
    /// The weather shows the sky this frame: the passes are made.
    shown: bool,
    pub bytes: u64,
}

/// What the realistic sky is built for: the world's picture (its format and samples), its defines (VOLUMETRIC veils
/// the dome), and the clouds' step (0 none).
pub(crate) struct SkyBuild<'a> {
    pub format: wgpu::TextureFormat,
    pub samples: u32,
    /// The headset's two eyes: the clouds are marched once for both (xr `both_eyes_fov`) and each eye's dome finds its
    /// ways in that picture (sky_dome.wgsl `fs_both`).
    pub both_eyes: bool,
    pub volumetric: bool,
    pub cloud_level: u32,
    /// "Random clouds", "Cloud cover" and "Cloud size": the race's clouds are shaped by them (`sky::cloud_shape`).
    pub cloud_options: CloudOptions,
    pub view_layout: &'a wgpu::BindGroupLayout,
}

impl RealSky {
    pub fn new(d: &wgpu::Device, shaders: &mut Shaders, noise: &CloudNoise, build: &SkyBuild) -> Result<RealSky, String> {
        let quality = cloud_quality(build.cloud_level);
        let buffer = d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("realistic sky"),
            size: std::mem::size_of::<SkyUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let frag = wgpu::ShaderStages::FRAGMENT;
        let vf = wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT;
        let tex = |binding: u32, dim: wgpu::TextureViewDimension| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: frag,
            ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: dim, multisampled: false },
            count: None,
        };
        let sampler = |binding: u32| wgpu::BindGroupLayoutEntry { binding, visibility: frag, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None };
        let base_entries = |air: bool| {
            let mut e = vec![
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: vf,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                tex(1, wgpu::TextureViewDimension::D3),
                tex(2, wgpu::TextureViewDimension::D3),
                sampler(3),
                sampler(4),
            ];
            if air {
                e.push(tex(5, wgpu::TextureViewDimension::D2));
                e.push(tex(6, wgpu::TextureViewDimension::D2Array));
            }
            e
        };
        let base_layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("realistic sky"), entries: &base_entries(true) });
        let base_air_layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("realistic sky, the air's pass"), entries: &base_entries(false) });
        let pass_layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("realistic sky passes"),
            entries: &[tex(0, wgpu::TextureViewDimension::D2), tex(1, wgpu::TextureViewDimension::D2)],
        });
        let dome_layout = pass_layout.clone();

        let air_tex = picture(d, "the air", AIR_SIZE, 1);
        let air_view = air_tex.create_view(&Default::default());
        let round = picture(d, "the sky's round picture", ROUND_SIZE, ROUND_MIPS);
        let round_mips: Vec<wgpu::TextureView> = (0..ROUND_MIPS)
            .map(|m| round.create_view(&wgpu::TextureViewDescriptor { base_mip_level: m, mip_level_count: Some(1), ..Default::default() }))
            .collect();
        let round_all = round.create_view(&Default::default());
        let round_array = round.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() });
        let sun_seen = picture(d, "the sun seen through the clouds", [1, 1], 1).create_view(&Default::default());
        // A texel standing in for a picture a pass binds but does not read.
        let blank = picture(d, "realistic sky, blank", [1, 1], 1).create_view(&Default::default());

        let linear = |mode: wgpu::AddressMode| {
            d.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("realistic sky"),
                address_mode_u: mode,
                address_mode_v: mode,
                address_mode_w: mode,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                ..Default::default()
            })
        };
        let (repeat, clamp) = (linear(wgpu::AddressMode::Repeat), linear(wgpu::AddressMode::ClampToEdge));
        let (noises, samplers) = ([noise.shape.clone(), noise.detail.clone()], [repeat, clamp]);
        let no_track = picture(d, "no sky of the track's own", [1, 1], 1).create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() });
        let base = base_group(d, &base_layout, &buffer, &noises, &samplers, Some((&air_view, &no_track)));
        let base_air = base_group(d, &base_air_layout, &buffer, &noises, &samplers, None);
        let pair = |layout: &wgpu::BindGroupLayout, a: &wgpu::TextureView, b: &wgpu::TextureView| {
            d.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("realistic sky pass"),
                layout,
                entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(a) }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(b) }],
            })
        };
        let halve_groups = (1..ROUND_MIPS as usize).map(|m| pair(&pass_layout, &round_mips[m - 1], &blank)).collect();
        let filler_group = pair(&pass_layout, &blank, &blank);
        let dome_round_group = pair(&dome_layout, &blank, &round_all);

        let passes = shaders.module(d, SKY_PASSES, &[])?;
        let pl = |label: &str, base: &wgpu::BindGroupLayout| d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some(label), bind_group_layouts: &[Some(&pass_layout), Some(base)], immediate_size: 0 });
        let (pass_pl, air_pl) = (pl("realistic sky passes", &base_layout), pl("realistic sky, the air", &base_air_layout));
        let full = |label: &str, layout: &wgpu::PipelineLayout, entry: &str| {
            d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(layout),
                vertex: wgpu::VertexState { module: &passes, entry_point: Some("vs_full"), compilation_options: Default::default(), buffers: &[] },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &passes,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format: PICTURE, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview_mask: None,
                cache: crate::pipeline_cache::get(d),
            })
        };
        let air_pipe = full("the air", &air_pl, "fs_air");
        let round_pipe = full("the sky's round picture", &pass_pl, "fs_round");
        let sun_pipe = full("the sun seen through the clouds", &pass_pl, "fs_sun_seen");
        let halve_pipe = full("the sky's round picture, smaller", &pass_pl, "fs_halve");
        let clouds_pipe = quality.map(|_| (full("the clouds", &pass_pl, "fs_clouds"), full("the clouds gathered", &pass_pl, "fs_gather")));

        let defs: Vec<&'static str> = if build.volumetric { vec!["VOLUMETRIC"] } else { vec![] };
        let dome_module = shaders.module(d, SKY_DOME, &defs)?;
        let dome_pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("realistic sky dome"), bind_group_layouts: &[Some(build.view_layout), Some(&base_layout), Some(&dome_layout)], immediate_size: 0 });
        let attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2];
        let vb = [Some(wgpu::VertexBufferLayout { array_stride: 20, step_mode: wgpu::VertexStepMode::Vertex, attributes: &attrs })];
        let dome = |entry: &str| {
            d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("realistic sky dome"),
                layout: Some(&dome_pl),
                vertex: wgpu::VertexState { module: &dome_module, entry_point: Some("vs_main"), compilation_options: Default::default(), buffers: &vb },
                primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, front_face: wgpu::FrontFace::Ccw, cull_mode: None, ..Default::default() },
                // As the game's dome (renderer.rs `build_world_set_inner`'s sky): depth tested, not written.
                depth_stencil: Some(wgpu::DepthStencilState { format: crate::renderer::DEPTH, depth_write_enabled: Some(false), depth_compare: Some(wgpu::CompareFunction::Less), stencil: Default::default(), bias: Default::default() }),
                multisample: wgpu::MultisampleState { count: build.samples, ..Default::default() },
                fragment: Some(wgpu::FragmentState {
                    module: &dome_module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format: build.format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview_mask: None,
                cache: crate::pipeline_cache::get(d),
            })
        };
        let bytes = 8 * (AIR_SIZE[0] * AIR_SIZE[1]) as u64 + 8 * (ROUND_SIZE[0] * ROUND_SIZE[1]) as u64 * 4 / 3 + 8;
        Ok(RealSky {
            quality,
            cloud_options: build.cloud_options,
            cloud_roll: race_roll(),
            hdr: !build.format.is_srgb(),
            buffer,
            uniform: SkyUniform::default(),
            base,
            base_layout,
            noises,
            samplers,
            track: None,
            no_track,
            base_air,
            pass_layout,
            dome_layout,
            air_view,
            round_mips,
            round_all,
            round_array,
            sun_seen,
            halve_groups,
            filler_group,
            dome_round_group,
            clouds: None,
            air_pipe,
            round_pipe,
            sun_pipe,
            halve_pipe,
            clouds_pipe,
            dome: dome(if build.both_eyes { "fs_both" } else { "fs_main" }),
            dome_round: dome("fs_round"),
            written: 0,
            restart: true,
            frame: 0,
            wind_ft: [0.0; 2],
            last_time: None,
            last: None,
            ground_ft: None,
            lit_for: None,
            tones: None,
            eye_clouds: false,
            shown: false,
            bytes,
        })
    }

    /// The track's own sky (its .TXV's), drawn in Clear weather in the air's place; None for a weather's or a level's.
    pub fn set_track_sky(&mut self, d: &wgpu::Device, track: Option<TrackSky>) {
        let view = track.as_ref().map_or(&self.no_track, |t| &t.view);
        self.base = base_group(d, &self.base_layout, &self.buffer, &self.noises, &self.samplers, Some((&self.air_view, view)));
        self.track = track;
        // The light is worked out again for it.
        self.lit_for = None;
    }

    /// The texel of how much of the sun shows through the clouds (r), which dims the lens flare (sun_flare.rs).
    pub fn sun_seen_view(&self) -> &wgpu::TextureView {
        &self.sun_seen
    }

    /// The sky's round picture as a one-layer array, mirrored in the painted sky's place (the water's `sky_along`, the
    /// puddles', Community Patch 3's materials').
    pub fn round_view(&self) -> &wgpu::TextureView {
        &self.round_array
    }

    /// The eye's own clouds are in this frame's sky, drawn without TAA's shift: TAA takes the sky from the frame before
    /// where the pixel's own place was, else their steady picture moves with the shift (taa.wgsl `before`).
    pub fn unshifted_clouds(&self) -> bool {
        self.shown && self.eye_clouds
    }

    /// The sky's colours overhead and at the horizon as last drawn (linear), for the lights and the paint in the painted
    /// sky's place (lighting `SkyTones`); None before the first frame.
    pub fn tones(&self) -> Option<omc_rules::lighting::SkyTones> {
        self.tones.map(|(zenith, horizon)| omc_rules::lighting::SkyTones { zenith, horizon })
    }

    /// The clouds' pictures for a scene of `size`, made again when it changes.
    fn fit(&mut self, d: &wgpu::Device, scene: [u32; 2]) {
        let Some(q) = self.quality else { return };
        let size = [scene[0].div_ceil(q.shrink).max(1), scene[1].div_ceil(q.shrink).max(1)];
        if self.clouds.as_ref().is_some_and(|c| c.size == size) {
            return;
        }
        let view = |label: &str| picture(d, label, size, 1).create_view(&Default::default());
        let now = view("the clouds");
        let gathered = [view("the clouds gathered"), view("the clouds gathered")];
        let pair = |layout: &wgpu::BindGroupLayout, a: &wgpu::TextureView, b: &wgpu::TextureView| {
            d.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("the clouds"),
                layout,
                entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(a) }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(b) }],
            })
        };
        // Writing gathered[k] reads this frame's and the other; the dome reads gathered[k] once written.
        let gather_groups = [pair(&self.pass_layout, &now, &gathered[1]), pair(&self.pass_layout, &now, &gathered[0])];
        let dome_groups = [pair(&self.dome_layout, &gathered[0], &self.round_all), pair(&self.dome_layout, &gathered[1], &self.round_all)];
        self.clouds = Some(CloudPictures { size, now, gathered, gather_groups, dome_groups, bytes: 3 * 8 * (size[0] * size[1]) as u64 });
        self.restart = true;
    }

    /// This frame's sky: the weather's air and clouds lit by the sun where it stands, the wind's drift, the eye. The eye's
    /// own clouds are marched only for the frame's own picture (`eye`: the window's, or the headset's two eyes at once),
    /// not the mirror's nor the menus' preview windows in the headset.
    pub fn frame(&mut self, d: &wgpu::Device, q: &wgpu::Queue, f: &SkyFrame, eye: bool) {
        self.shown = f.shown;
        if !f.shown {
            // Shown again later, the clouds start afresh.
            self.restart = true;
            return;
        }
        let look = sky_look(f.weather);
        // The sky's own sun (Dusk's on the horizon) at the lights' bearing.
        let sun = sky_sun(f.weather, f.to_sun.normalize_or(Vec3::Y).as_dvec3().to_array());
        let to_sun = Vec3::new(sun[0] as f32, sun[1] as f32, sun[2] as f32);
        // The light is worked out again when the weather or the sun moves (a degree or so).
        let key = (f.weather, sun.map(|v| (v * 60.0).round() as i32));
        // The track's own sky in Clear weather (omc-rules `ambience`), and its tones where it has colours.
        let own = self.track.as_ref().filter(|_| f.weather == 0);
        let track = [own.is_some() as u32 as f32, own.is_some_and(|t| t.tones.is_some()) as u32 as f32, 0.0, 0.0];
        if self.lit_for != Some(key) {
            self.lit_for = Some(key);
            let mut light = cloud_light(f.weather, sun);
            // The lights and the paint take the tones as a painted sky holds them: at most white, the hue kept (the
            // sunset's horizon is far brighter than that toward the sun).
            let fit = |c: [f64; 3]| c.map(|v| v / c.iter().cloned().fold(1.0, f64::max));
            let (zenith, horizon) = sky_tones(f.weather, sun);
            self.tones = Some((fit(zenith), fit(horizon)));
            // Under the track's own colours the lights and the paint take them, and the clouds the light of that sky and
            // the haze of its horizon; the sun on them is the weather's.
            if let Some(t) = own.and_then(|t| t.tones) {
                self.tones = Some((t.zenith, t.horizon));
                light.above = std::array::from_fn(|i| (t.zenith[i] + t.horizon[i]) * 0.5);
                light.horizon = t.horizon;
            }
            let c = look.clouds.shaped(cloud_shape(self.cloud_options, f.weather, self.cloud_roll));
            let v3 = |a: [f64; 3], w: f32| [a[0] as f32, a[1] as f32, a[2] as f32, w];
            let exposure = look.air.exposure;
            let lit = sun_or_moon(&look).map(|v| v * exposure);
            let u = &mut self.uniform;
            u.sun_light = v3(lit, exposure as f32);
            u.layer = [c.base_ft as f32, c.top_ft as f32, c.coverage as f32, c.sheet as f32];
            u.cloud = [c.density_per_ft as f32, c.size_ft as f32, c.erosion as f32, c.ambient as f32];
            u.light_above = v3(light.above, 0.0);
            u.light_below = v3(light.below, 0.0);
            u.light_sun = v3(light.sun, 0.0);
            u.horizon = v3(light.horizon, look.air.distance_half_ft as f32);
            // The disc: the light that comes through the air to the eye, its hue kept on an encoded picture.
            let through = sunlight_at(0.0, sun, look.air.haze);
            let most = through.iter().cloned().fold(1e-6, f64::max);
            let (bright, radius) = if look.air.moon { (if self.hdr { 1.6 } else { 0.95 }, MOON_RADIUS) } else { (if self.hdr { DISC_LIGHT as f64 } else { 1.0 }, SUN_RADIUS) };
            let hue = if look.air.moon { [1.0, 0.97, 0.9] } else { [1.0; 3] };
            let lit_disc = [0, 1, 2].map(|i| through[i] / most * bright * hue[i] * (through[i] > 0.0) as u8 as f64);
            u.disc = v3(lit_disc, radius as f32);
        }
        let dt = self.last_time.map(|l| (f.time_s - l).clamp(0.0, 0.25)).unwrap_or(0.0);
        self.last_time = Some(f.time_s);
        let wind = look.clouds.wind_ft_per_s * dt;
        // The noises repeat every 7 heaps' sizes and more: keep the drift within one repeat of the broad one (the heaps'
        // size as this race shapes it, in the uniform).
        let wrap = self.uniform.cloud[1].max(1.0) as f64 * 7.0 * 4.0;
        self.wind_ft = [0, 1].map(|i| (self.wind_ft[i] + WIND_WAY[i] * wind) % wrap);
        let ground = *self.ground_ft.get_or_insert(f.eye.y - 10.0);
        // The clouds' picture needs only the ways from the eye: its turn and lens are taken from the eye, not from where it
        // stands. Scene feet run to tens of thousands, and a lens undone in single floats there turned each way by up to a
        // pixel or two, by a different amount as the eye turned: in the headset the clouds shook against the world
        // (user 2026-12-13).
        let turn_lens = f.proj * Mat4::from_mat3(glam::Mat3::from_mat4(f.view));
        if eye {
            self.fit(d, f.size);
            self.frame = (self.frame + 1) % 64;
            // A cut (a new view, a jump) starts the clouds' picture again.
            if let Some((_, at, fwd)) = self.last {
                if at.distance(f.eye) > CUT_FT || fwd.dot(f.forward) < CUT_TURN {
                    self.restart = true;
                }
            }
        }
        let quality = self.quality;
        let clouds_on = quality.is_some();
        let u = &mut self.uniform;
        u.sun = [to_sun.x, to_sun.y, to_sun.z, look.air.moon as u32 as f32];
        u.air = [look.air.haze as f32, look.air.stars as f32, (f.time_s % 3600.0) as f32, self.frame as f32];
        u.wind = [self.wind_ft[0] as f32, ground, self.wind_ft[1] as f32, look.clouds.dark as f32];
        u.eye = [f.eye.x, f.eye.y, f.eye.z, f.dome_radius];
        if eye {
            u.inv_view_proj = turn_lens.as_dmat4().inverse().as_mat4().to_cols_array();
            // Last frame's, for a point from this frame's eye: moved by how far the eye went since.
            u.last_view_proj = self.last.map_or(turn_lens, |(l, at, _)| l * Mat4::from_translation(f.eye - at)).to_cols_array();
            u.view_proj = turn_lens.to_cols_array();
            let pic = self.clouds.as_ref().map(|c| c.size).unwrap_or([1, 1]);
            u.size = [pic[0] as f32, pic[1] as f32, f.size[0] as f32, f.size[1] as f32];
        }
        let qd = quality.unwrap_or(CloudQuality { shrink: 1, steps: 0, light_steps: 0, detail: false, mirror_steps: 0 });
        u.march = [qd.steps as f32, qd.light_steps as f32, qd.detail as u32 as f32, MARCH_REACH_FT];
        u.gather = [self.restart as u32 as f32, GATHER_SHARE, qd.mirror_steps as f32, clouds_on as u32 as f32];
        // The weather's own heap size: the heaps' height is read against it, so bigger heaps spread wide, not tall.
        // w: the sky drawn darker at Dusk, Night and Pitch Black (`light_rig::real_sky_shade`).
        u.misc = [self.hdr as u32 as f32, MOON_PHASE, look.clouds.size_ft as f32, crate::light_rig::real_sky_shade(f.weather, f.night)];
        u.track = track;
        u.lights = [crate::light_rig::real_sky_lights(f.weather), 0.0, 0.0, 0.0];
        q.write_buffer(&self.buffer, 0, bytemuck::bytes_of(&self.uniform));
        if eye {
            self.last = Some((turn_lens, f.eye, f.forward));
        } else {
            // Another eye's frame (a preview window's in the headset): the eye's clouds wait, and start afresh when they
            // are marched again.
            self.restart = true;
        }
        self.eye_clouds = eye && clouds_on;
    }

    /// The frame's passes before the world: the air, the round picture and its smaller ones, the eye's clouds.
    pub fn encode(&mut self, encoder: &mut wgpu::CommandEncoder, timer: Option<&crate::timing::GpuTimer>) {
        if !self.shown {
            return;
        }
        let pass = |encoder: &mut wgpu::CommandEncoder, label: &str, target: &wgpu::TextureView, pipe: &wgpu::RenderPipeline, first: &wgpu::BindGroup, base: &wgpu::BindGroup, timed: bool| {
            let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(label),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: if timed { timer.and_then(|t| t.begin(crate::timing::SKY)) } else { None },
                occlusion_query_set: None,
                multiview_mask: None,
            });
            rp.set_pipeline(pipe);
            rp.set_bind_group(0, first, &[]);
            rp.set_bind_group(1, base, &[]);
            rp.draw(0..3, 0..1);
        };
        pass(encoder, "the air", &self.air_view, &self.air_pipe, &self.filler_group, &self.base_air, true);
        pass(encoder, "the sky's round picture", &self.round_mips[0], &self.round_pipe, &self.filler_group, &self.base, false);
        pass(encoder, "the sun seen through the clouds", &self.sun_seen, &self.sun_pipe, &self.filler_group, &self.base, false);
        for m in 1..ROUND_MIPS as usize {
            pass(encoder, "the sky's round picture, smaller", &self.round_mips[m], &self.halve_pipe, &self.halve_groups[m - 1], &self.base, false);
        }
        if let (Some((march, gather)), Some(c), true) = (&self.clouds_pipe, &self.clouds, self.eye_clouds) {
            pass(encoder, "the clouds", &c.now, march, &self.filler_group, &self.base, false);
            let k = 1 - self.written;
            pass(encoder, "the clouds gathered", &c.gathered[k], gather, &c.gather_groups[k], &self.base, false);
            self.written = k;
            self.restart = false;
        }
    }

    /// The dome in the game's dome's place (renderer.rs `draw_world`): the eye's own clouds (`eye`), else the round
    /// picture's. `view_group` is the view's group, `mesh` the game's dome.
    pub fn draw(&self, pass: &mut wgpu::RenderPass, view_group: &wgpu::BindGroup, mesh: &(wgpu::Buffer, wgpu::Buffer, u32), eye: bool) -> u64 {
        let own = self.clouds.as_ref().filter(|_| eye && self.eye_clouds);
        pass.set_pipeline(if own.is_some() { &self.dome } else { &self.dome_round });
        pass.set_bind_group(0, view_group, &[]);
        pass.set_bind_group(1, &self.base, &[]);
        pass.set_bind_group(2, own.map(|c| &c.dome_groups[self.written]).unwrap_or(&self.dome_round_group), &[]);
        pass.set_vertex_buffer(0, mesh.0.slice(..));
        pass.set_index_buffer(mesh.1.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..mesh.2, 0, 0..1);
        (mesh.2 / 3) as u64
    }

    /// The bytes it holds on the graphics card (the noises are the renderer's).
    pub fn gpu_bytes(&self) -> u64 {
        self.bytes + self.clouds.as_ref().map_or(0, |c| c.bytes)
    }
}
