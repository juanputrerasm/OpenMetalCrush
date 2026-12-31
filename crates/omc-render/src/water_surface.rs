//! The port's own water, "Reflective water" (OpenMTM2 `src/render/water-surface.js` `createWaterSystem`; docs/VISUALS.md,
//! "Water", "Waves", "Ice"): the same plane at the same level with the same bob, and Community Patch 4's lakes with
//! their shores, drawn by water.wgsl (the open water) or water_ice.wgsl (the ice of Snow), two programs over one set of
//! numbers. The wave field (`omc_rules::water_waves::wave_tile`) and the cloud noise (`noise_textures::cloud_noise`)
//! are made once a run (OpenMTM2 makes them once a page), on a thread started as the race's switches are known
//! (`warm`), so the track's load does not wait for them.
//!
//! The land in the water (`crate::water_land`) and the trucks' ripples (`crate::water_ripples`) are textures this
//! water reads; where they are not worked out, it reads nothing of them.

use crate::light_rig::FrameLight;
use crate::water::{LakeSheet, Target};
use bytemuck::{Pod, Zeroable};
use omc_rules::water as rules;
use omc_rules::water_waves::{wave_loop_seconds, wave_tile, WATER_WAVES, WATER_WAVE_LAYOUT};
use omc_rules::weather::weather_look;
use std::sync::OnceLock;
use wgpu::util::DeviceExt;

/// The clock the waves run on wraps here, seconds (`CLOCK_SECONDS`).
const CLOCK_SECONDS: f64 = 4096.0;

/// The wave field's pictures and their smaller copies (3D, box filtered as `generateMipmaps`), made once.
fn wave_levels() -> &'static Vec<(u32, u32, Vec<u8>)> {
    static LEVELS: OnceLock<Vec<(u32, u32, Vec<u8>)>> = OnceLock::new();
    LEVELS.get_or_init(|| {
        let tile = wave_tile(&WATER_WAVES);
        let mut out = vec![(tile.side as u32, tile.frames as u32, tile.data)];
        loop {
            let (side, depth, data) = out.last().unwrap();
            if *side <= 1 && *depth <= 1 {
                break;
            }
            let (s, dz) = (*side as usize, *depth as usize);
            let (ns, nd) = ((s / 2).max(1), (dz / 2).max(1));
            let mut next = vec![0u8; ns * ns * nd * 4];
            for z in 0..nd {
                for y in 0..ns {
                    for x in 0..ns {
                        for c in 0..4 {
                            let mut sum = 0u32;
                            for (dx, dy, dzz) in [(0, 0, 0), (1, 0, 0), (0, 1, 0), (1, 1, 0), (0, 0, 1), (1, 0, 1), (0, 1, 1), (1, 1, 1)] {
                                let (sx, sy, sz) = ((x * 2 + dx).min(s - 1), (y * 2 + dy).min(s - 1), (z * 2 + dzz).min(dz - 1));
                                sum += data[((sz * s + sy) * s + sx) * 4 + c] as u32;
                            }
                            next[((z * ns + y) * ns + x) * 4 + c] = ((sum + 4) / 8) as u8;
                        }
                    }
                }
            }
            out.push((ns as u32, nd as u32, next));
        }
        out
    })
}

/// The cloud noise (render/noise-textures.js `cloudNoise`), made once.
fn cloud_bytes() -> &'static Vec<u8> {
    static CLOUD: OnceLock<Vec<u8>> = OnceLock::new();
    CLOUD.get_or_init(omc_rules::noise_textures::cloud_noise)
}

/// The waves' noise (render/noise-textures.js `waveNoise`): red and green the slope of a field of ripples, blue its
/// height; the bed's dancing light reads its height. Made once.
pub fn wave_noise() -> &'static Vec<u8> {
    static WAVES: OnceLock<Vec<u8>> = OnceLock::new();
    WAVES.get_or_init(|| {
        const SIDE: usize = 256;
        let tile = |x: usize, y: usize, periods: i32, seed: i32| {
            omc_rules::terrain_relief::world_noise(x as f64 / SIDE as f64 * 8192.0, y as f64 / SIDE as f64 * 8192.0, periods, seed)
        };
        let mut height = vec![0f64; SIDE * SIDE];
        for y in 0..SIDE {
            for x in 0..SIDE {
                height[y * SIDE + x] = tile(x, y, 6, 201) * 0.5 + tile(x, y, 13, 202) * 0.28 + tile(x, y, 27, 203) * 0.15 + tile(x, y, 55, 204) * 0.07;
            }
        }
        let at = |x: i64, y: i64| height[(((y + SIDE as i64) % SIDE as i64) as usize) * SIDE + ((x + SIDE as i64) % SIDE as i64) as usize];
        let byte = |v: f64| (v + 0.5).floor().clamp(0.0, 255.0) as u8;
        let mut data = vec![255u8; SIDE * SIDE * 4];
        for y in 0..SIDE as i64 {
            for x in 0..SIDE as i64 {
                let o = (y as usize * SIDE + x as usize) * 4;
                data[o] = byte(127.5 + (at(x + 1, y) - at(x - 1, y)) * 900.0);
                data[o + 1] = byte(127.5 + (at(x, y + 1) - at(x, y - 1)) * 900.0);
                data[o + 2] = byte((0.5 + at(x, y) * 0.5) * 255.0);
            }
        }
        data
    })
}

/// Starts making the wave field and the noise on a thread of their own (`Renderer::prepare_visuals` with the water on),
/// and with "Realistic water" (`caustics`) the waves' light on the bed.
pub fn warm(caustics: bool) {
    std::thread::spawn(move || {
        let _ = (wave_levels(), cloud_bytes(), wave_noise());
        if caustics {
            let _ = caustic_levels();
        }
    });
}

/// "Realistic water"'s light on the bed under each picture of the wave field (omc-rules `caustics`), and its smaller
/// copies (3D, box filtered as `wave_levels`), made once a run.
fn caustic_levels() -> &'static Vec<(u32, u32, Vec<u8>)> {
    static LEVELS: OnceLock<Vec<(u32, u32, Vec<u8>)>> = OnceLock::new();
    LEVELS.get_or_init(|| {
        let (side, frames, field) = &wave_levels()[0];
        let tile = omc_rules::caustics::caustic_tile(field, *side as usize, *frames as usize, WATER_WAVES.slope_range);
        let mut out = vec![(tile.side as u32, tile.frames as u32, tile.data)];
        loop {
            let (side, depth, data) = out.last().unwrap();
            if *side <= 1 && *depth <= 1 {
                break;
            }
            let (s, dz) = (*side as usize, *depth as usize);
            let (ns, nd) = ((s / 2).max(1), (dz / 2).max(1));
            let mut next = vec![0u8; ns * ns * nd];
            for z in 0..nd {
                for y in 0..ns {
                    for x in 0..ns {
                        let mut sum = 0u32;
                        for (dx, dy, dzz) in [(0, 0, 0), (1, 0, 0), (0, 1, 0), (1, 1, 0), (0, 0, 1), (1, 0, 1), (0, 1, 1), (1, 1, 1)] {
                            let (sx, sy, sz) = ((x * 2 + dx).min(s - 1), (y * 2 + dy).min(s - 1), (z * 2 + dzz).min(dz - 1));
                            sum += data[(sz * s + sy) * s + sx] as u32;
                        }
                        next[(z * ns + y) * ns + x] = ((sum + 4) / 8) as u8;
                    }
                }
            }
            out.push((ns as u32, nd as u32, next));
        }
        out
    })
}

/// The bed's texture of the waves' light (water_bed.wgsl `bed_caustics`): the whole field with "Realistic water"
/// (`on`), else one texel of the mean light.
pub fn caustic_texture(d: &wgpu::Device, q: &wgpu::Queue, on: bool) -> wgpu::TextureView {
    let mean = omc_rules::caustics::BYTE_MEAN.round() as u8;
    let blank = vec![(1, 1, vec![mean])];
    let levels = if on { caustic_levels() } else { &blank };
    let tex = d.create_texture(&wgpu::TextureDescriptor {
        label: Some("water bed caustics"),
        size: wgpu::Extent3d { width: levels[0].0, height: levels[0].0, depth_or_array_layers: levels[0].1 },
        mip_level_count: levels.len() as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D3,
        format: wgpu::TextureFormat::R8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (mip, (s, dz, data)) in levels.iter().enumerate() {
        q.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: mip as u32, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            data,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(*s), rows_per_image: Some(*s) },
            wgpu::Extent3d { width: *s, height: *s, depth_or_array_layers: *dz },
        );
    }
    tex.create_view(&Default::default())
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
struct SurfaceUniform {
    time: [f32; 4],
    sky: [f32; 4],
    sun: [f32; 4],
    sun_color: [f32; 4],
    daylight: [f32; 4],
    scatter: [f32; 4],
    sky_cap: [f32; 4],
    horizon: [f32; 4],
    ground_at: [f32; 4],
    ripple_at: [f32; 4],
    wave_ways: [[f32; 4]; 4],
    wave_loop: [f32; 4],
    wave_gain: [f32; 4],
    wave_rough: [f32; 4],
    gust_at: [f32; 4],
    sun_glint: [f32; 4],
    silt_tone: [f32; 4],
    land: [f32; 4],
    plane: [f32; 4],
    detail: [f32; 4],
    mirror: [[f32; 4]; 4],
    mirror_back: [[f32; 4]; 4],
    mirror_at: [f32; 4],
}

/// What "Reflective water" is made from besides the lakes: the sky's art and cap, the ground map, the ground's colour and
/// each terrain cell's colour for the land in the water.
pub struct SurfaceInputs<'a> {
    pub sky: Option<&'a wgpu::TextureView>,
    /// The sky art's cap colour, linear.
    pub sky_cap: [f32; 3],
    /// The ground map (`side`, heights in feet over the world, row by row along z), and the height its texture is
    /// kept against (the water's level: render/ground-textures.js).
    pub ground: Option<(usize, &'a [f32])>,
    pub reference_ft: f32,
    /// The ground's own colour taken broadly (`meanTone`), linear: the silt's.
    pub ground_tone: [f32; 3],
    /// Each of the 256 x 256 terrain cells' colour for the land in the water (`landTones`, RGBA sRGB), where known.
    pub land_tones: Option<&'a [u8]>,
    /// The level repeats (false: a stadium, drawn once).
    pub wraps: bool,
    /// Community Patch 4's Normal-Water (track-build.js `loadWaterDetail`), where the track's mask or the switch asks.
    pub detail: Option<&'a crate::water::WaterDetail>,
    /// The cloud noise the scenery shares (`Renderer::shared_noise`), where it was made.
    pub cloud: Option<&'a wgpu::TextureView>,
    /// The ground map's texture where another part made it (the weather's, Rg16Float, heights in red against
    /// `reference_ft`): the water reads that one and makes none.
    pub shared_ground: Option<&'a wgpu::TextureView>,
    /// Screen-Space Reflections enabled (`SSR` shader define and group 3 binding).
    pub ssr: bool,
    /// "Realistic water" (OMC's own, water_real.wgsl, docs/WATER.md): the open water drawn by its program, which mirrors
    /// the world's mirrored picture where the renderer draws one (`set_mirror`).
    pub realistic: bool,
}

/// The textures the water reads that other passes work out: the ground map, the land in the water and the ripples'
/// two fields (the one stepped into last is read).
pub struct FieldViews<'a> {
    pub ground: &'a wgpu::TextureView,
    pub land: Option<&'a wgpu::TextureView>,
    pub ripples: Option<[&'a wgpu::TextureView; 2]>,
}

/// The ground map as half floats against `reference_ft`, so that it is finest at the shore (render/ground-textures.js
/// `createGroundTexture`); a single texel without one. Returns its view and bytes.
pub fn ground_texture(d: &wgpu::Device, q: &wgpu::Queue, ground: Option<(usize, &[f32])>, reference_ft: f32) -> (wgpu::TextureView, u64) {
    let (side, px): (u32, Vec<u16>) = match ground {
        Some((side, heights)) => (side as u32, heights.iter().map(|h| f16_bits(h - reference_ft)).collect()),
        None => (1, vec![0]),
    };
    let tex = d.create_texture_with_data(
        q,
        &wgpu::TextureDescriptor {
            label: Some("water ground map"),
            size: wgpu::Extent3d { width: side, height: side, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        bytemuck::cast_slice(&px),
    );
    (tex.create_view(&Default::default()), px.len() as u64 * 2)
}

pub struct SurfacePass {
    water: wgpu::RenderPipeline,
    water_lakes: wgpu::RenderPipeline,
    ice: wgpu::RenderPipeline,
    ice_lakes: wgpu::RenderPipeline,
    ssr: bool,
    /// "Realistic water": its program draws the open water, and it mirrors the renderer's mirrored picture.
    pub realistic: bool,
    uniform: wgpu::Buffer,
    group: wgpu::BindGroup,
    layout: wgpu::BindGroupLayout,
    /// What the group is made of, to make it again with a new sky (`set_sky`: a weather that changes in a race).
    parts: SurfaceParts,
    lake_mesh: Option<(wgpu::Buffer, wgpu::Buffer, u32)>,
    u: SurfaceUniform,
    clock: f64,
    wave_loop: [f64; 4],
    gust_at: f64,
    snow_seconds: f64,
    snow_start: f64,
    begun: bool,
    was_frozen: bool,
    /// The marks the trucks leave in the ice (game/ice.js `createIceMarks`), each body's band over it, and the numbers
    /// a new star or band is given; the two lists go to `ice_textures` (water_ice.wgsl `ice_marks`, `ice_grid`).
    ice_marks: omc_rules::ice::IceMarks,
    ice_chains: Vec<omc_rules::ice::IceChain>,
    ice_seed: u64,
    ice_textures: (wgpu::Texture, wgpu::Texture),
    pub bytes: u64,
}

/// The weather whose waves a number has: its own, or its time of day's under a clear sky.
fn wave_weather(weather: i32) -> i32 {
    match omc_rules::weather::plain_weather(weather) {
        0 => omc_rules::weather::dark_of(weather),
        sky => sky,
    }
}

impl SurfacePass {
    #[allow(clippy::too_many_arguments)]
    pub fn new(d: &wgpu::Device, q: &wgpu::Queue, shaders: &mut crate::shader::Shaders, lakes: &[LakeSheet], level_ft: Option<f32>, inputs: &SurfaceInputs, fields: &FieldViews, view_layout: &wgpu::BindGroupLayout, target: Target, defines: &[&'static str]) -> Result<SurfacePass, String> {
        let mut bytes = 0u64;
        let rgba8 = wgpu::TextureFormat::Rgba8Unorm;
        // The cloud noise the scenery shares (ground.rs `SharedNoise`), or one of the water's own where none was made.
        let cloud_view = match inputs.cloud {
            Some(v) => v.clone(),
            None => {
                // The cloud noise: repeating, linear, mipmapped (noise-textures.js `texture`).
                let cloud = d.create_texture(&wgpu::TextureDescriptor {
                    label: Some("cloud noise"),
                    size: wgpu::Extent3d { width: 256, height: 256, depth_or_array_layers: 1 },
                    mip_level_count: 9,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: rgba8,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                });
                let mut level = cloud_bytes().clone();
                let mut side = 256u32;
                for mip in 0..9 {
                    q.write_texture(
                        wgpu::TexelCopyTextureInfo { texture: &cloud, mip_level: mip, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                        &level,
                        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(side * 4), rows_per_image: Some(side) },
                        wgpu::Extent3d { width: side, height: side, depth_or_array_layers: 1 },
                    );
                    bytes += level.len() as u64;
                    if side > 1 {
                        level = halve(&level, side);
                        side /= 2;
                    }
                }
                cloud.create_view(&Default::default())
            }
        };
        // The wave field: a 3D texture that repeats every way, filtered between pictures and mipmapped.
        let levels = wave_levels();
        let waves = d.create_texture(&wgpu::TextureDescriptor {
            label: Some("wave field"),
            size: wgpu::Extent3d { width: levels[0].0, height: levels[0].0, depth_or_array_layers: levels[0].1 },
            mip_level_count: levels.len() as u32,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: rgba8,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        for (mip, (s, dz, data)) in levels.iter().enumerate() {
            q.write_texture(
                wgpu::TexelCopyTextureInfo { texture: &waves, mip_level: mip as u32, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                data,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(s * 4), rows_per_image: Some(*s) },
                wgpu::Extent3d { width: *s, height: *s, depth_or_array_layers: *dz },
            );
            bytes += data.len() as u64;
        }
        let blank = |label: &str, format| {
            d.create_texture_with_data(
                q,
                &wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                },
                wgpu::util::TextureDataOrder::LayerMajor,
                &[0u8; 8],
            )
            .create_view(&Default::default())
        };
        let blank_sky = d
            .create_texture_with_data(
                q,
                &wgpu::TextureDescriptor {
                    label: Some("no sky"),
                    size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8UnormSrgb,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                },
                wgpu::util::TextureDataOrder::LayerMajor,
                &[0u8; 4],
            )
            .create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() });
        let no_ripples = blank("no ripples", wgpu::TextureFormat::Rgba16Float);
        let no_mirror = blank("no mirror", wgpu::TextureFormat::Rgba16Float);
        // The mirror's depth where there is none: a texel with the scene's samples (never read: the mirror is off then).
        let no_mirror_depth = d
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("no mirror depth"),
                size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: target.samples,
                dimension: wgpu::TextureDimension::D2,
                format: crate::renderer::DEPTH,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let no_land = blank("no land", wgpu::TextureFormat::Rgba16Float);
        let sampler = |label: &str, u: wgpu::AddressMode, v: wgpu::AddressMode, mip: bool| {
            d.create_sampler(&wgpu::SamplerDescriptor {
                label: Some(label),
                address_mode_u: u,
                address_mode_v: v,
                address_mode_w: wgpu::AddressMode::Repeat,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: if mip { wgpu::MipmapFilterMode::Linear } else { wgpu::MipmapFilterMode::Nearest },
                ..Default::default()
            })
        };
        let (rep, clamp) = (wgpu::AddressMode::Repeat, wgpu::AddressMode::ClampToEdge);
        let sky_sampler = sampler("water sky", rep, clamp, true);
        let noise_sampler = sampler("water noise", rep, rep, true);
        let land_sampler = sampler("water land", rep, clamp, true);
        let clamp_sampler = sampler("water fields", rep, rep, false);
        let fs = wgpu::ShaderStages::FRAGMENT;
        let vf = wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT;
        let tex = |dim, filterable: bool| wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable }, view_dimension: dim, multisampled: false };
        let samp = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering);
        let e = |binding, visibility, ty| wgpu::BindGroupLayoutEntry { binding, visibility, ty, count: None };
        use wgpu::TextureViewDimension as Dim;
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("water surface"),
            entries: &[
                e(0, vf, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }),
                e(1, fs, tex(Dim::D2Array, true)),
                e(2, fs, samp),
                e(3, fs, tex(Dim::D2, true)),
                e(4, fs, samp),
                e(5, fs, tex(Dim::D3, true)),
                e(6, fs, tex(Dim::D2, true)),
                e(7, fs, tex(Dim::D2, true)),
                e(8, fs, tex(Dim::D2, true)),
                e(9, fs, samp),
                e(10, fs, samp),
                e(11, fs, tex(Dim::D2, true)),
                e(12, fs, tex(Dim::D2, true)),
                e(13, fs, samp),
                e(14, fs, tex(Dim::D2, false)),
                e(15, fs, tex(Dim::D2, false)),
                e(16, fs, tex(Dim::D2, true)),
                e(17, fs, samp),
                e(18, fs, wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Depth, view_dimension: Dim::D2, multisampled: target.samples > 1 }),
            ],
        });
        let uniform = d.create_buffer(&wgpu::BufferDescriptor { label: Some("water surface"), size: std::mem::size_of::<SurfaceUniform>() as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let waves_view = waves.create_view(&Default::default());
        // Normal-Water's textures (`waterDetailTextures`): the detail normal (the track's, else the generated map) and the
        // mask over the world once, both wrapping and mipmapped, the normal read as the engine's eight-times anisotropic
        // sampler reads it.
        let (detail_view, mask_view, b2) = detail_textures(d, q, inputs.detail);
        bytes += b2;
        let detail_sampler = d.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("water detail"),
            address_mode_u: rep,
            address_mode_v: rep,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 8,
            ..Default::default()
        });
        // The marks in the ice as two small pictures of numbers (water-surface.js `uIceMarks`, `uIceGrid`): eight numbers a
        // mark, `ICE_MARKS_PER_ROW` to a row; each cell's list four to a texel.
        use omc_rules::ice::{ICE_MARKS_CELLS, ICE_MARKS_KEPT, ICE_MARKS_PER_CELL, ICE_MARKS_PER_ROW};
        let numbers = |label: &str, w: u32, h: u32| {
            d.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba32Float,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            })
        };
        let ice_textures = (
            numbers("ice marks", (ICE_MARKS_PER_ROW * 2) as u32, (ICE_MARKS_KEPT / ICE_MARKS_PER_ROW) as u32),
            numbers("ice grid", (ICE_MARKS_CELLS * ICE_MARKS_PER_CELL / 4) as u32, ICE_MARKS_CELLS as u32),
        );
        bytes += (ICE_MARKS_KEPT * 8 * 4 + ICE_MARKS_CELLS * ICE_MARKS_CELLS * ICE_MARKS_PER_CELL * 4) as u64;
        let parts = SurfaceParts {
            ice_marks: ice_textures.0.create_view(&Default::default()),
            ice_grid: ice_textures.1.create_view(&Default::default()),
            sky: inputs.sky.cloned().unwrap_or(blank_sky),
            sky_sampler,
            cloud: cloud_view,
            noise_sampler,
            waves: waves_view,
            ground: fields.ground.clone(),
            ripples: fields.ripples.map(|r| r[0].clone()).unwrap_or(no_ripples),
            land: fields.land.cloned().unwrap_or(no_land),
            land_sampler,
            clamp_sampler,
            detail: detail_view,
            mask: mask_view,
            detail_sampler,
            mirror: no_mirror.clone(),
            no_mirror,
            mirror_depth: no_mirror_depth.clone(),
            no_mirror_depth,
            // The mirror's picture is read within it, its smaller pictures blended.
            mirror_sampler: sampler("water mirror", clamp, clamp, true),
        };
        let group = parts.group(d, &layout, &uniform);
        let ssr_layout = inputs.ssr.then(|| crate::ssr::layout(d));
        let water_pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("water surface"),
            bind_group_layouts: &[Some(view_layout), Some(&layout), None, ssr_layout.as_ref()],
            immediate_size: 0,
        });
        let ice_pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("water ice"),
            bind_group_layouts: &[Some(view_layout), Some(&layout)],
            immediate_size: 0,
        });
        let lake_vb = [Some(wgpu::VertexBufferLayout { array_stride: 20, step_mode: wgpu::VertexStepMode::Vertex, attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2] })];
        let mut water_defs = defines.to_vec();
        if inputs.ssr {
            water_defs.push("SSR");
        }
        if target.samples > 1 {
            water_defs.push("MIRROR_DEPTH_MS");
        }
        let water_module = shaders.module(d, if inputs.realistic { crate::shader::WATER_REAL } else { crate::shader::WATER }, &water_defs)?;
        let ice_module = shaders.module(d, crate::shader::WATER_ICE, defines)?;
        let make = |label: &str, pl: &wgpu::PipelineLayout, module: &wgpu::ShaderModule, lake: bool| crate::water::sheet_pipeline(d, pl, module, label, if lake { "vs_lake" } else { "vs_plane" }, "fs_main", !lake, if lake { &lake_vb[..] } else { &[] }, target);
        // Each on a thread of its own (shader.rs `parallel`).
        let jobs = vec![("water", &water_pl, &water_module, false), ("water lakes", &water_pl, &water_module, true), ("ice", &ice_pl, &ice_module, false), ("ice lakes", &ice_pl, &ice_module, true)];
        let [water, water_lakes, ice, ice_lakes]: [wgpu::RenderPipeline; 4] = crate::shader::parallel(jobs, |(label, pl, module, lake)| make(label, pl, module, lake)).try_into().map_err(|_| "the water's pipelines".to_string())?;
        // Every lake's sheet and shore, each vertex with how dry it is and whether its lake mirrors the land: within 10 ft
        // of the base plane, as the engine shares that pass (game/lakes.js `lakeReflectionPlan`), and marked reflective.
        let levels: Vec<f64> = lakes.iter().map(|l| l.level_ft as f64).collect();
        let plan = rules::lake_reflection_plan(&levels, level_ft.map(|l| l as f64));
        let mut verts: Vec<f32> = Vec::new();
        let mut indices: Vec<u32> = Vec::new();
        for l in lakes {
            let land = (l.reflective && plan.shared.contains(&(l.level_ft as f64))) as u32 as f32;
            let base = (verts.len() / 5) as u32;
            for (v, p) in l.positions.chunks(3).enumerate() {
                verts.extend_from_slice(&[p[0], p[1], p[2], l.dry.get(v).copied().unwrap_or(0.0), land]);
            }
            indices.extend(l.indices.iter().map(|i| i + base));
        }
        let lake_mesh = (!indices.is_empty()).then(|| {
            bytes += (verts.len() * 4 + indices.len() * 4) as u64;
            (
                d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("water lakes"), contents: bytemuck::cast_slice(&verts), usage: wgpu::BufferUsages::VERTEX }),
                d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("water lakes"), contents: bytemuck::cast_slice(&indices), usage: wgpu::BufferUsages::INDEX }),
                indices.len() as u32,
            )
        });
        let mut u = SurfaceUniform {
            ground_at: [inputs.reference_ft, 1.0 / 8192.0, inputs.ground.is_some() as u32 as f32, 0.0],
            silt_tone: [inputs.ground_tone[0], inputs.ground_tone[1], inputs.ground_tone[2], 0.0],
            sky_cap: [inputs.sky_cap[0], inputs.sky_cap[1], inputs.sky_cap[2], 0.0],
            detail: match inputs.detail {
                Some(dt) => [1.0, dt.strength, 0.0, if dt.world_ft > 0.0 { dt.world_ft } else { 8192.0 }],
                None => [0.0, 1.0, 0.0, 8192.0],
            },
            ..Default::default()
        };
        // Each size's way on the map: the wind's, turned by its own amount; and 1 / its size.
        let [wx, wz] = WATER_WAVE_LAYOUT.wind_way;
        let length = wx.hypot(wz);
        for (i, size) in WATER_WAVE_LAYOUT.sizes_ft.iter().enumerate() {
            let turn = WATER_WAVE_LAYOUT.turns[i];
            u.wave_ways[i] = [((wx * turn.cos() - wz * turn.sin()) / length) as f32, ((wx * turn.sin() + wz * turn.cos()) / length) as f32, (1.0 / size) as f32, 0.0];
        }
        Ok(SurfacePass { water, water_lakes, ice, ice_lakes, ssr: inputs.ssr, realistic: inputs.realistic, uniform, group, layout, parts, lake_mesh, u, clock: 0.0, wave_loop: [0.0; 4], gust_at: 0.0, snow_seconds: 0.0, snow_start: 0.0, begun: false, was_frozen: false, ice_marks: omc_rules::ice::IceMarks::new(), ice_chains: Vec::new(), ice_seed: 0x9e37_79b9_7f4a_7c15, ice_textures, bytes })
    }

    /// Once a frame (`update`): the clocks, the waves and gusts, the light on the water, the sky it mirrors. `plane` is
    /// the track's plane (corner x, z, side, level now), `natural` Natural light, `sky_on` whether the dome is shown,
    /// `horizon` what veils it (the fog's colour, linear), `land_on` whether the land's map was worked out.
    #[allow(clippy::too_many_arguments)]
    pub fn frame(&mut self, q: &wgpu::Queue, dt: f64, weather: i32, lit: &FrameLight, natural: bool, ambient: f32, flash: f32, sky_on: bool, horizon: [f32; 3], plane: [f32; 4], land_on: bool, ripple_at: [f32; 4]) {
        let look = weather_look(weather);
        let frozen = omc_rules::weather::plain_weather(weather) == rules::SNOW;
        if !frozen {
            self.clock = (self.clock + dt) % CLOCK_SECONDS;
            // Normal-Water's layers drift on a clock that wraps at a whole number of each layer's repeats.
            self.u.detail[2] = ((self.u.detail[2] as f64 + dt) % 3600.0) as f32;
        }
        // A race that begins in Snow has some of it down already; snow that comes on later starts from nothing.
        if frozen && !self.was_frozen {
            self.snow_seconds = 0.0;
            self.snow_start = if self.begun { 0.0 } else { rules::SNOW_START };
        }
        self.snow_seconds = if frozen { self.snow_seconds + dt } else { 0.0 };
        self.was_frozen = frozen;
        self.begun = true;
        // The marks the ice has taken, each star as far as its cracks have run; a thaw heals them (water-surface.js
        // `update`).
        if !frozen && self.ice_marks.count() > 0 {
            self.ice_marks.clear();
        }
        let (marks, grid) = self.ice_marks.update(dt);
        let rows = |t: &wgpu::Texture, data: &[f32]| {
            let size = t.size();
            q.write_texture(
                wgpu::TexelCopyTextureInfo { texture: t, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                bytemuck::cast_slice(data),
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(size.width * 16), rows_per_image: Some(size.height) },
                size,
            );
        };
        if marks {
            rows(&self.ice_textures.0, &self.ice_marks.marks);
        }
        if grid {
            rows(&self.ice_textures.1, &self.ice_marks.grid);
        }
        let light = (look.light as f32 + flash).min(1.6);
        let u = &mut self.u;
        u.time = [
            self.clock as f32,
            light,
            if frozen { (rules::snow_down(self.snow_seconds, self.snow_start) * rules::ICE_SNOW_SHARE) as f32 } else { 0.0 },
            (omc_rules::weather::plain_weather(weather) == rules::RAIN) as u32 as f32,
        ];
        // The waves: each size through its loop, the gusts running on with the wind.
        let wind = WATER_WAVE_LAYOUT.weather.get(wave_weather(weather) as usize).copied().unwrap_or(1.0);
        let [wx, wz] = WATER_WAVE_LAYOUT.wind_way;
        if !frozen {
            for (i, size) in WATER_WAVE_LAYOUT.sizes_ft.iter().enumerate() {
                self.wave_loop[i] = (self.wave_loop[i] + dt / wave_loop_seconds(*size)) % 1.0;
            }
            self.gust_at = (self.gust_at + dt * WATER_WAVE_LAYOUT.gust_ft_per_s) % WATER_WAVE_LAYOUT.gust_ft;
        }
        u.wave_loop = self.wave_loop.map(|v| v as f32);
        u.gust_at = [(wx * self.gust_at) as f32, (wz * self.gust_at) as f32, (1.0 / WATER_WAVE_LAYOUT.gust_ft) as f32, 0.0];
        u.wave_gain = WATER_WAVE_LAYOUT.gains.map(|g| (g * wind) as f32);
        u.wave_rough = [(WATER_WAVE_LAYOUT.roughness * wind * wind) as f32, 0.0, 0.0, 0.0];
        let sun = lit.to_sun.normalize_or(glam::Vec3::Y);
        u.sun = [sun.x, sun.y, sun.z, 0.0];
        // The light that falls on the water: the sky's from all round (the ambient light, or Natural light's sky), and the
        // sun's by how high it stands (`daylight`), each over pi as three.js's lights reach a Lambert surface.
        let pi = std::f32::consts::PI;
        let sky_part: [f32; 3] = if natural { lit.sky.map(|c| c / pi) } else { [ambient / pi; 3] };
        let sun_part = lit.sun_light.map(|c| c / pi);
        let height = sun.y.max(0.0);
        let day = [0, 1, 2].map(|i| sky_part[i] + sun_part[i] * height);
        let lum = |c: [f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        let sun_share = 1.0 - lum(sky_part) / lum(day).max(1e-6);
        let shows = if look.sun > 0.0 { 1.0 } else { 0.0 };
        let mut sun_color = lit.sun_light.map(|c| c / lit.sun_light.iter().copied().fold(1e-6, f32::max) * (lit.sun_light.iter().copied().fold(0.0, f32::max) * 0.42).min(1.6) * if frozen { 1.0 } else { shows });
        let mut glint = lit.sun_light.map(|c| c * shows);
        // A sun below the horizon sends nothing off the water.
        if sun.y <= 0.0 {
            sun_color = [0.0; 3];
            glint = [0.0; 3];
        }
        u.sun_color = [sun_color[0], sun_color[1], sun_color[2], 0.0];
        u.sun_glint = [glint[0], glint[1], glint[2], 0.0];
        u.daylight = [day[0], day[1], day[2], 0.0];
        // Stirred and silted in Rain.
        let silt = if omc_rules::weather::plain_weather(weather) == rules::RAIN { rules::WATER_SILT } else { 0.0 };
        let scatter = [0, 1, 2].map(|i| (rules::WATER_SCATTER[i] + (rules::WATER_SILT_TONE[i] - rules::WATER_SCATTER[i]) * silt) as f32);
        u.scatter = [scatter[0], scatter[1], scatter[2], 0.0];
        // The sky it mirrors (water-common.js `mirrorSky`): without a sky to show the horizon stands for it, as bright as
        // the weather's light; the dark weathers darken its horizon.
        let k = if sky_on { 1.0 } else { light };
        u.horizon = [horizon[0] * k, horizon[1] * k, horizon[2] * k, 0.0];
        let dark = omc_rules::atmosphere::backdrop_dark(weather).unwrap_or(0.0) as f32;
        u.sky = [sky_on as u32 as f32, dark, sun_share, 0.0];
        u.plane = plane;
        u.land = [land_on as u32 as f32, 0.0, 0.0, 0.0];
        u.ripple_at = ripple_at;
        q.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&self.u));
    }

    /// The next of the ice's own numbers, 0 to 1 (a star's or a band's, water-surface.js `random()`).
    fn ice_random(&mut self) -> f64 {
        self.ice_seed ^= self.ice_seed << 13;
        self.ice_seed ^= self.ice_seed >> 7;
        self.ice_seed ^= self.ice_seed << 17;
        (self.ice_seed >> 11) as f64 / (1u64 << 53) as f64
    }

    /// A blow at game (x, z) coming down at `speed_ft_s` stars the ice (water-surface.js `strike`): how far its cracks
    /// will reach, feet, 0 while the water is not frozen.
    pub fn strike(&mut self, x: f64, z: f64, speed_ft_s: f64) -> f64 {
        if !self.was_frozen {
            return 0.0;
        }
        let seed = self.ice_random();
        self.ice_marks.strike(x, z, speed_ft_s, seed)
    }

    /// Truck `truck`'s body dragged over the ice, `points` of it down on it this frame (water-surface.js `drag`); none
    /// ends its band.
    pub fn drag(&mut self, truck: usize, points: &[[f64; 2]]) {
        if !self.was_frozen {
            return;
        }
        if self.ice_chains.len() <= truck {
            self.ice_chains.resize(truck + 1, Default::default());
        }
        let seed = self.ice_random();
        self.ice_marks.drag(&mut self.ice_chains[truck], points, seed);
    }

    /// "Realistic water"'s mirrored picture of the world (renderer.rs "water mirror", all its levels: `levels` of them,
    /// the first `size` texels) and its depth, or None for none: the open water then mirrors as "Reflective water" does.
    pub fn set_mirror(&mut self, d: &wgpu::Device, view: Option<(&wgpu::TextureView, &wgpu::TextureView)>, size: [u32; 2], levels: u32) {
        self.parts.mirror = view.map_or_else(|| self.parts.no_mirror.clone(), |v| v.0.clone());
        self.parts.mirror_depth = view.map_or_else(|| self.parts.no_mirror_depth.clone(), |v| v.1.clone());
        self.group = self.parts.group(d, &self.layout, &self.uniform);
        self.u.mirror_at[1] = levels.saturating_sub(1) as f32;
        self.u.mirror_at[2] = size[0] as f32;
        self.u.mirror_at[3] = size[1] as f32;
    }

    /// This frame's mirrored camera (its projection times its view), or None where the mirror is not drawn: written
    /// with the frame's numbers (`frame`).
    pub fn mirror_matrix(&mut self, m: Option<glam::Mat4>) {
        if let Some(m) = m {
            self.u.mirror = m.to_cols_array_2d();
            self.u.mirror_back = m.inverse().to_cols_array_2d();
        }
        self.u.mirror_at[0] = (m.is_some() && self.realistic) as u32 as f32;
    }

    /// The bed's numbers for the waves' light (water_bed.wgsl `caustic_fine`, `caustic_broad`, `sun_down`): the two finest
    /// sizes the field is laid at, each with its way, 1 / its size and how far through its loop; the way the sun's light
    /// runs down through the water and how strongly it falls there (as clear as the weather shows the sun, more with the
    /// wind, none from a sun below the horizon).
    pub fn caustic_frame(&self, weather: i32) -> [[f32; 4]; 3] {
        let laid = |i: usize| [self.u.wave_ways[i][0], self.u.wave_ways[i][1], self.u.wave_ways[i][2], self.u.wave_loop[i]];
        let sun = glam::Vec3::new(self.u.sun[0], self.u.sun[1], self.u.sun[2]);
        // The sun's light bent at a still surface (Snell's law, from air into water).
        let eta = 1.0 / 1.333f32;
        let cos_in = sun.y.max(0.0);
        let k = (1.0 - eta * eta * (1.0 - cos_in * cos_in)).max(0.0);
        let down = (-sun * eta + glam::Vec3::Y * (eta * cos_in - k.sqrt())).normalize_or(-glam::Vec3::Y);
        let (light, _) = self.shafting(weather);
        let clear = (light.iter().copied().fold(0.0f32, f32::max) / self.u.sun_glint[..3].iter().copied().fold(1e-6f32, f32::max)).clamp(0.0, 1.0);
        let wind = WATER_WAVE_LAYOUT.weather.get(wave_weather(weather) as usize).copied().unwrap_or(1.0) as f32;
        let falls = if sun.y > 0.0 { clear * (0.9 * wind).clamp(0.3, 1.0) * (sun.y * 4.0).min(1.0) } else { 0.0 };
        [laid(3), laid(2), [down.x, down.y, down.z, falls]]
    }

    /// Whether the open water mirrors the mirrored picture this frame (the land in the water is not needed then).
    pub fn mirrors(&self) -> bool {
        self.u.mirror_at[0] > 0.5
    }

    /// The sky's art and cap after a weather change in a race (`Renderer::set_sky`: the water mirrors the new sky).
    pub fn set_sky(&mut self, d: &wgpu::Device, sky: &wgpu::TextureView, cap: [f32; 3]) {
        self.parts.sky = sky.clone();
        self.group = self.parts.group(d, &self.layout, &self.uniform);
        self.u.sky_cap = [cap[0], cap[1], cap[2], 0.0];
    }

    /// The water's colour seen from inside it (`underColor`): what the depth sends back of the light that is.
    pub fn under_color(&self) -> [f32; 3] {
        [0, 1, 2].map(|i| self.u.scatter[i] * self.u.daylight[i] * 6.6)
    }

    /// The sun's light coming down into the water for its shafts (`under.sun`): where the weather shows the sun
    /// clearly, none through ice; and the way to the sun.
    pub fn shafting(&self, weather: i32) -> ([f32; 3], [f32; 3]) {
        let look = weather_look(weather);
        let clear = ((look.sun - 0.45) / 0.45).clamp(0.0, 1.0) as f32;
        let k = if omc_rules::weather::plain_weather(weather) == rules::SNOW { 0.0 } else { clear * clear * (3.0 - 2.0 * clear) };
        ([self.u.sun_glint[0] * k, self.u.sun_glint[1] * k, self.u.sun_glint[2] * k], [self.u.sun[0], self.u.sun[1], self.u.sun[2]])
    }

    /// What the falls' enhanced look reads of this water (waterfall-water.js `FALL_WATER_UNIFORMS`, Normal-Water aside).
    pub fn fall_water(&self) -> crate::water_falls::FallWater {
        let c = |v: [f32; 4]| [v[0], v[1], v[2]];
        crate::water_falls::FallWater {
            daylight: c(self.u.daylight),
            scatter: c(self.u.scatter),
            glint: c(self.u.sun_glint),
            sky_on: self.u.sky[0] > 0.5,
            cap: c(self.u.sky_cap),
            horizon: c(self.u.horizon),
            dark: self.u.sky[1],
            veil: self.u.sky[3],
            detail: self.u.detail,
        }
    }

    /// Normal-Water's detail normal, its mask and their sampler, which the falls' enhanced look reads as they are
    /// (waterfall-water.js `FALL_WATER_UNIFORMS`: `uWaterDetail`, `uWaterMask`).
    pub fn detail_parts(&self) -> (&wgpu::TextureView, &wgpu::TextureView, &wgpu::Sampler) {
        (&self.parts.detail, &self.parts.mask, &self.parts.detail_sampler)
    }

    pub fn daylight(&self) -> [f32; 3] {
        [self.u.daylight[0], self.u.daylight[1], self.u.daylight[2]]
    }

    /// Draws the track's plane (where there is one) and the lakes, open or frozen.
    pub fn draw(&self, pass: &mut wgpu::RenderPass, group0: &wgpu::BindGroup, ssr: Option<&wgpu::BindGroup>, frozen: bool, plane: bool) -> (u32, u64) {
        let (mut calls, mut triangles) = (0, 0);
        pass.set_bind_group(0, group0, &[]);
        pass.set_bind_group(1, &self.group, &[]);
        if let (Some(s), true) = (ssr, self.ssr && !frozen) {
            pass.set_bind_group(3, s, &[]);
        }
        if plane {
            pass.set_pipeline(if frozen { &self.ice } else { &self.water });
            pass.draw(0..4, 0..1);
            calls += 1;
            triangles += 2;
        }
        if let Some((vb, ib, n)) = &self.lake_mesh {
            pass.set_pipeline(if frozen { &self.ice_lakes } else { &self.water_lakes });
            pass.set_vertex_buffer(0, vb.slice(..));
            pass.set_index_buffer(ib.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..*n, 0, 0..9);
            calls += 1;
            triangles += *n as u64 / 3 * 9;
        }
        (calls, triangles)
    }
}

/// Normal-Water's detail normal and mask textures (mipmapped, RGBA8 and R8), blank where there is none.
fn detail_textures(d: &wgpu::Device, q: &wgpu::Queue, detail: Option<&crate::water::WaterDetail>) -> (wgpu::TextureView, wgpu::TextureView, u64) {
    let make = |label: &str, w: u32, h: u32, px: &[u8], format: wgpu::TextureFormat, texel: u32| {
        let mips = 32 - w.max(h).leading_zeros();
        let tex = d.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: mips,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let (mut level, mut lw, mut lh) = (px.to_vec(), w, h);
        for mip in 0..mips {
            q.write_texture(
                wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: mip, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                &level,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(lw * texel), rows_per_image: Some(lh) },
                wgpu::Extent3d { width: lw, height: lh, depth_or_array_layers: 1 },
            );
            let (nw, nh) = ((lw / 2).max(1), (lh / 2).max(1));
            let mut next = vec![0u8; (nw * nh * texel) as usize];
            for y in 0..nh {
                for x in 0..nw {
                    for c in 0..texel {
                        let at = |xx: u32, yy: u32| level[((yy.min(lh - 1) * lw + xx.min(lw - 1)) * texel + c) as usize] as u32;
                        next[((y * nw + x) * texel + c) as usize] = ((at(2 * x, 2 * y) + at(2 * x + 1, 2 * y) + at(2 * x, 2 * y + 1) + at(2 * x + 1, 2 * y + 1) + 2) / 4) as u8;
                    }
                }
            }
            (level, lw, lh) = (next, nw, nh);
        }
        tex.create_view(&Default::default())
    };
    match detail {
        Some(dt) => {
            let generated;
            let (nw, nh, normal) = match &dt.normal {
                Some((w, h, px)) => (*w, *h, px.as_slice()),
                None => {
                    generated = omc_rules::detail_normal::build_detail_normal();
                    (256, 256, generated.as_slice())
                }
            };
            let (mw, mh, mask) = (&dt.mask.0, &dt.mask.1, &dt.mask.2);
            let bytes = (normal.len() + mask.len()) as u64 * 4 / 3;
            (make("water detail", nw, nh, normal, wgpu::TextureFormat::Rgba8Unorm, 4), make("water mask", *mw, *mh, mask, wgpu::TextureFormat::R8Unorm, 1), bytes)
        }
        None => (make("water detail", 1, 1, &[128, 128, 255, 255], wgpu::TextureFormat::Rgba8Unorm, 4), make("water mask", 1, 1, &[0], wgpu::TextureFormat::R8Unorm, 1), 0),
    }
}

/// An f32 as the bits of the nearest half float (THREE.DataUtils.toHalfFloat), clamped to its range.
pub fn f16_bits(v: f32) -> u16 {
    let v = v.clamp(-65504.0, 65504.0);
    let bits = v.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xff) as i32 - 127 + 15;
    let mant = bits & 0x7f_ffff;
    if exp <= 0 {
        // Subnormal or zero.
        if exp < -10 {
            return sign;
        }
        let m = (mant | 0x80_0000) >> (1 - exp);
        return sign | ((m + 0x1000) >> 13) as u16;
    }
    let half = sign as u32 | ((exp as u32) << 10) | (mant >> 13);
    // Round to nearest (a carry into the exponent is the right next value).
    (half + ((mant >> 12) & 1)) as u16
}

/// The textures and samplers of the surface's group (water_common.wgsl group 1).
struct SurfaceParts {
    ice_marks: wgpu::TextureView,
    ice_grid: wgpu::TextureView,
    sky: wgpu::TextureView,
    sky_sampler: wgpu::Sampler,
    cloud: wgpu::TextureView,
    noise_sampler: wgpu::Sampler,
    waves: wgpu::TextureView,
    ground: wgpu::TextureView,
    ripples: wgpu::TextureView,
    land: wgpu::TextureView,
    land_sampler: wgpu::Sampler,
    clamp_sampler: wgpu::Sampler,
    detail: wgpu::TextureView,
    mask: wgpu::TextureView,
    detail_sampler: wgpu::Sampler,
    mirror: wgpu::TextureView,
    no_mirror: wgpu::TextureView,
    mirror_sampler: wgpu::Sampler,
    mirror_depth: wgpu::TextureView,
    no_mirror_depth: wgpu::TextureView,
}

impl SurfaceParts {
    fn group(&self, d: &wgpu::Device, layout: &wgpu::BindGroupLayout, uniform: &wgpu::Buffer) -> wgpu::BindGroup {
        use wgpu::BindingResource as R;
        let b = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("water surface"),
            layout,
            entries: &[
                b(0, uniform.as_entire_binding()),
                b(1, R::TextureView(&self.sky)),
                b(2, R::Sampler(&self.sky_sampler)),
                b(3, R::TextureView(&self.cloud)),
                b(4, R::Sampler(&self.noise_sampler)),
                b(5, R::TextureView(&self.waves)),
                b(6, R::TextureView(&self.ground)),
                b(7, R::TextureView(&self.ripples)),
                b(8, R::TextureView(&self.land)),
                b(9, R::Sampler(&self.land_sampler)),
                b(10, R::Sampler(&self.clamp_sampler)),
                b(11, R::TextureView(&self.detail)),
                b(12, R::TextureView(&self.mask)),
                b(13, R::Sampler(&self.detail_sampler)),
                b(14, R::TextureView(&self.ice_marks)),
                b(15, R::TextureView(&self.ice_grid)),
                b(16, R::TextureView(&self.mirror)),
                b(17, R::Sampler(&self.mirror_sampler)),
                b(18, R::TextureView(&self.mirror_depth)),
            ],
        })
    }
}

/// A picture half the size each way, each point the mean of the four it covers.
pub(crate) fn halve(src: &[u8], side: u32) -> Vec<u8> {
    let (s, n) = (side as usize, (side as usize / 2).max(1));
    let mut out = vec![0u8; n * n * 4];
    for y in 0..n {
        for x in 0..n {
            for c in 0..4 {
                let at = |xx: usize, yy: usize| src[((yy.min(s - 1)) * s + xx.min(s - 1)) * 4 + c] as u32;
                out[(y * n + x) * 4 + c] = ((at(2 * x, 2 * y) + at(2 * x + 1, 2 * y) + at(2 * x, 2 * y + 1) + at(2 * x + 1, 2 * y + 1) + 2) / 4) as u8;
            }
        }
    }
    out
}
