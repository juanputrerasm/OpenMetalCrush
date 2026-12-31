//! Community Patch 4's waterfalls (OpenMTM2 `src/render/waterfalls.js` `createWaterfalls`, `src/game/waterfalls.js`;
//! docs/VISUALS.md, "Waterfalls"): every fall's slab and foam strip as OpenPhotex built them at load (omc-assets
//! `falls`), one vertex and index buffer for the track, each fall drawn over its range of the indices at the copy of the
//! world nearest the eye, left out beyond the draw range plus a tile; look 0, or look 3 (the ice) on a FREEZE fall in
//! Snow (waterfalls.wgsl). See-through, after the water and the lakes. The texture is the game's ripple (`RIPPL100` ..
//! `RIPPL800` and back, a quarter second a frame, held in Snow).

use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

/// One fall as drawn: its range of the indices, its anchor (game feet), its bounds (1/256 ft from the anchor, game
/// axes), its opacity (0 to 1), its crest speed (ft/s) and flags (1 FREEZE, 2 SPLASH), the world it wraps at (feet).
#[derive(Debug, Clone, Copy, Default)]
pub struct FallDraw {
    pub first_index: u32,
    pub index_count: u32,
    pub anchor_ft: [f64; 3],
    pub bounds: [[f64; 3]; 2],
    pub opacity: f32,
    pub crest_speed: f32,
    pub flags: u16,
    pub world_ft: f64,
    /// Its own texture in `FallsScene::textures`, or None for the ripple.
    pub texture: Option<usize>,
    /// The record's roughFrom (16.2.2): 0 default, 1..250 ft/s, 255 off.
    pub rough_from: u8,
}

/// A fall's roughFrom as the enhanced look takes it (`waterfallRough`): the speed where its speed whitewater starts
/// (ft/s) and 0 when the drop and speed whitewater are off.
pub fn waterfall_rough(rough_from: f64) -> [f32; 2] {
    const ROUGH_FROM: f32 = 25.0;
    if rough_from > 254.5 {
        return [ROUGH_FROM, 0.0];
    }
    [if rough_from > 0.5 && rough_from < 250.5 { rough_from as f32 } else { ROUGH_FROM }, 1.0]
}

/// The water the enhanced look is built on (waterfall-water.js `FALL_WATER_UNIFORMS`), linear: the daylight on the
/// water, the water's own colour, the sun's light for the glint, whether the sky is shown and the sky's cap and horizon,
/// how far the dark weathers darken the horizon, the fog's veil over the sky. The Reflective water's while it is drawn,
/// else the falls' own from the scene's lights (waterfalls.js `fillOwnWater`).
#[derive(Debug, Clone, Copy, Default)]
pub struct FallWater {
    pub daylight: [f32; 3],
    pub scatter: [f32; 3],
    pub glint: [f32; 3],
    pub sky_on: bool,
    pub cap: [f32; 3],
    pub horizon: [f32; 3],
    pub dark: f32,
    pub veil: f32,
    /// Normal-Water (`uWaterDetailAt`): on, the strength, the detail's clock, the mask's period in feet; off (x 0)
    /// without the Reflective water, whose detail and mask the falls read.
    pub detail: [f32; 4],
}

/// A track's falls (cp4-falls.js `buildTrackFalls`'s `falls`): 16 floats a vertex, the indices, each fall.
#[derive(Debug, Clone, Default)]
pub struct FallsScene {
    pub vertices: Vec<f32>,
    pub indices: Vec<u32>,
    pub list: Vec<FallDraw>,
    /// The falls' own textures (`fallTexture`: its values as they are).
    pub textures: Vec<FallTex>,
    /// What the droplets' emitter needs of each fall (cp4-falls.js `droplets`), empty with Options' "Waterfall
    /// droplets" off.
    pub droplets: Vec<openphotex_sim::cp4::falls::BuiltFall>,
}

/// A fall's own texture: its frames (width, height, RGBA8 as stored) and the delay a frame in the engine's ticks (0 for
/// a still), as the engine plays the track's animations (12.8.2).
#[derive(Debug, Clone, Default)]
pub struct FallTex {
    pub frames: Vec<(u32, u32, Vec<u8>)>,
    pub delay: f64,
}

/// The frame an animated texture shows (`waterfallAnimationFrame`): clock / delay modulo the frames, in ticks.
pub fn animation_frame(clock_ticks: f64, frames: usize, delay_ticks: f64) -> usize {
    (clock_ticks / delay_ticks).floor() as usize % frames.max(1)
}

/// An animation's clock after `seconds` more, wrapping at frames * delay (`advanceWaterfallClock`).
pub fn advance_clock(clock_ticks: f64, seconds: f64, frames: usize, delay_ticks: f64) -> f64 {
    (clock_ticks + seconds * TICKS) % (frames as f64 * delay_ticks)
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
struct FallUniform {
    anchor: [f32; 4],
    look: [f32; 4],
    tuning: [f32; 4],
    sun: [f32; 4],
    sun_way: [f32; 4],
    sky: [f32; 4],
    ground: [f32; 4],
    daylight: [f32; 4],
    scatter: [f32; 4],
    glint: [f32; 4],
    sky_cap: [f32; 4],
    horizon: [f32; 4],
    rough: [f32; 4],
    detail: [f32; 4],
}

const SLOT: u64 = 256;
/// The renderer DLL's tuning keys at their defaults (`WATERFALL_TUNING`): wfEdge 100, wfLift 40, wfDepthPull 4.
const EDGE: f32 = 1.0;
const LIFT_FT: f32 = 0.4;
const DEPTH_PULL: f32 = 0.004;
/// The engine's clock: 65536 ticks a second; the shader's time a tick, wrapped at 600 s (`waterfallShaderTime`).
const TICKS: f64 = 65536.0;
const TIME_PER_TICK: f64 = 1.5254237e-05;

/// The shader's time after `seconds` of play (`waterfallShaderTime`).
pub fn shader_time(seconds: f64) -> f64 {
    ((seconds * TICKS).floor() * TIME_PER_TICK) % 600.0
}

/// Whether a fall is near enough to draw (`waterfallInRange`).
pub fn in_range(dx: f64, dz: f64, bounds: &[[f64; 3]; 2], range_ft: f64) -> bool {
    let [a, b] = bounds;
    let half = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2) + (b[2] - a[2]).powi(2)).sqrt() / 256.0 / 2.0;
    dx.hypot(dz) - half < range_ft + 32.0
}

pub struct Waterfalls {
    pipeline: wgpu::RenderPipeline,
    /// The enhanced look (waterfall-water.js), in the enhanced picture.
    water_pipeline: Option<wgpu::RenderPipeline>,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    uniform: wgpu::Buffer,
    /// The ripple's group first, then each of the falls' own textures' frames.
    groups: Vec<wgpu::BindGroup>,
    /// Each own texture's first group, frames, delay (ticks) and clock (ticks), and the group it shows now.
    animations: Vec<(usize, usize, f64, f64, usize)>,
    list: Vec<FallDraw>,
    /// The landings' droplets (waterfall_spray.rs).
    spray: Option<crate::waterfall_spray::WaterfallSpray>,
    /// Each fall drawn this frame, by its uniform slot, and whether it wears the enhanced look.
    shown: Vec<(usize, bool)>,
    seconds: f64,
    ripple_seconds: f64,
    wraps: bool,
    pub bytes: u64,
}

impl Waterfalls {
    /// `frames` the eight `RIPPL` frames (`side` square, RGBA8), or none: the water's own colour, flat; `filtered`
    /// the enhanced look (the classic keeps the texels sharp), whose falls wear the enhanced look built on the water,
    /// mirroring `sky` (the sky's art as an array, else the horizon alone), with the Reflective water's Normal-Water
    /// (`detail`: its detail normal, mask and sampler, read where they are, never copied).
    #[allow(clippy::too_many_arguments)]
    pub fn new(d: &wgpu::Device, q: &wgpu::Queue, shaders: &mut crate::shader::Shaders, falls: &FallsScene, frames: &[Vec<u8>], side: u32, filtered: bool, wraps: bool, view_layout: &wgpu::BindGroupLayout, target: crate::water::Target, defines: &[&'static str], sky: Option<&wgpu::TextureView>, detail: Option<(&wgpu::TextureView, &wgpu::TextureView, &wgpu::Sampler)>) -> Result<Waterfalls, String> {
        // The ripple's eight frames, or without them the water's own colour, flat; then each fall's own still.
        let (w, layers, px): (u32, u32, Vec<u8>) = if frames.len() == 8 && side > 0 { (side, 8, frames.concat()) } else { (1, 1, vec![60, 110, 140, 255]) };
        let mut bytes = 0u64;
        let mut views = vec![array_view(d, q, w, w, layers, &px, &mut bytes)];
        let mut animations = Vec::new();
        for t in &falls.textures {
            animations.push((views.len(), t.frames.len(), t.delay, 0.0, views.len()));
            for (tw, th, tpx) in &t.frames {
                views.push(array_view(d, q, *tw, *th, 1, tpx, &mut bytes));
            }
        }
        let filter = if filtered { wgpu::FilterMode::Linear } else { wgpu::FilterMode::Nearest };
        let sampler = d.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("waterfalls"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: filter,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let vf = wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT;
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("waterfalls"),
            entries: &[
                wgpu::BindGroupLayoutEntry { binding: 0, visibility: vf, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: true, min_binding_size: std::num::NonZeroU64::new(std::mem::size_of::<FallUniform>() as u64) }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 1, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2Array, multisampled: false }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 2, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
                wgpu::BindGroupLayoutEntry { binding: 3, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2Array, multisampled: false }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 4, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
                wgpu::BindGroupLayoutEntry { binding: 5, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 6, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 7, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ],
        });
        // Normal-Water's textures where the Reflective water has them, else a texel standing in (the detail is off then).
        let no_detail = detail.is_none().then(|| {
            let tex = d.create_texture(&wgpu::TextureDescriptor { label: Some("waterfalls no detail"), size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: wgpu::TextureFormat::Rgba8Unorm, usage: wgpu::TextureUsages::TEXTURE_BINDING, view_formats: &[] });
            (tex.create_view(&Default::default()), d.create_sampler(&Default::default()))
        });
        let (detail_view, mask_view, detail_sampler) = match (detail, no_detail.as_ref()) {
            (Some(x), _) => x,
            (None, Some((v, s))) => (v, v, s),
            (None, None) => unreachable!("a stand-in is made without the detail"),
        };
        // The sky the enhanced look mirrors, or a texel standing in where there is none (the horizon is mirrored then).
        let no_sky = (sky.is_none()).then(|| array_view(d, q, 1, 1, 1, &[0, 0, 0, 255], &mut bytes));
        let sky_view = sky.or(no_sky.as_ref()).expect("a sky view");
        let sky_sampler = d.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("waterfalls sky"),
            address_mode_u: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let n = falls.list.len().max(1) as u64;
        let uniform = d.create_buffer(&wgpu::BufferDescriptor { label: Some("waterfalls"), size: SLOT * n, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let groups: Vec<wgpu::BindGroup> = views
            .iter()
            .map(|view| {
                d.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("waterfalls"),
                    layout: &layout,
                    entries: &[
                        wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &uniform, offset: 0, size: std::num::NonZeroU64::new(std::mem::size_of::<FallUniform>() as u64) }) },
                        wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(view) },
                        wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&sampler) },
                        wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(sky_view) },
                        wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::Sampler(&sky_sampler) },
                        wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(detail_view) },
                        wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::TextureView(mask_view) },
                        wgpu::BindGroupEntry { binding: 7, resource: wgpu::BindingResource::Sampler(detail_sampler) },
                    ],
                })
            })
            .collect();
        let module = shaders.module(d, crate::shader::WATERFALLS, defines)?;
        let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("waterfalls"), bind_group_layouts: &[Some(view_layout), Some(&layout)], immediate_size: 0 });
        // 16 floats a vertex (OpenPhotex `FallVertex`): position, flow (u, tau, speed, air), sheet (edge, end, kind,
        // fall), drop, normal, path.
        let vb = [Some(wgpu::VertexBufferLayout {
            array_stride: 64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x4, 2 => Float32x4, 3 => Float32, 4 => Float32x3, 5 => Float32],
        })];
        let pipeline = crate::water::sheet_pipeline(d, &pl, &module, "waterfalls", "vs_main", "fs_main", false, &vb, target);
        // In the enhanced picture a fall that is not frozen wears the enhanced look (`waterfallLook`).
        let water_pipeline = filtered.then(|| crate::water::sheet_pipeline(d, &pl, &module, "waterfalls enhanced", "vs_main", "fs_water", false, &vb, target));
        let vertices = d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("waterfalls"), contents: bytemuck::cast_slice(&falls.vertices), usage: wgpu::BufferUsages::VERTEX });
        let indices = d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("waterfalls"), contents: bytemuck::cast_slice(&falls.indices), usage: wgpu::BufferUsages::INDEX });
        bytes += (falls.vertices.len() * 4 + falls.indices.len() * 4) as u64;
        let spray = crate::waterfall_spray::WaterfallSpray::new(d, shaders, falls.droplets.clone(), view_layout, target, defines)?;
        bytes += spray.as_ref().map_or(0, |s| s.bytes);
        Ok(Waterfalls { pipeline, water_pipeline, spray, vertices, indices, uniform, groups, animations, list: falls.list.clone(), shown: Vec::new(), seconds: 0.0, ripple_seconds: 0.0, wraps, bytes })
    }

    /// Once a frame (`update`): `eye` game feet, `dt` seconds (none while paused), the weather, the scene's light on a
    /// matt face (sun over pi, the way to it, the sky's and the ground's), the draw range, and the water the enhanced
    /// look is built on.
    #[allow(clippy::too_many_arguments)]
    pub fn frame(&mut self, q: &wgpu::Queue, eye: [f64; 3], dt: f64, weather: i32, sun: [f32; 3], sun_way: [f32; 3], sky: [f32; 3], ground: [f32; 3], range_ft: f64, water: &FallWater) {
        self.seconds += dt;
        // The ripple holds still in Snow (12.8.1): 1..8 then 7..2, a quarter second each.
        if omc_rules::weather::plain_weather(weather) != 5 {
            self.ripple_seconds += dt;
        }
        // The track's animations run on (12.8.2).
        for (first, frames, delay, clock, now) in self.animations.iter_mut() {
            if *delay > 0.0 && *frames > 0 {
                *clock = advance_clock(*clock, dt, *frames, *delay);
                *now = *first + animation_frame(*clock, *frames, *delay);
            }
        }
        let step = (self.ripple_seconds / 0.25).floor() as usize % 14;
        let layer = omc_rules::water::WATER_FRAME_SEQUENCE[step] as f32;
        let time = shader_time(self.seconds) as f32;
        self.shown.clear();
        let mut out = vec![0u8; SLOT as usize * self.list.len().max(1)];
        for (i, f) in self.list.iter().enumerate() {
            let [mut x, y, mut z] = f.anchor_ft;
            if self.wraps {
                x += f.world_ft * ((eye[0] - x) / f.world_ft).round();
                z += f.world_ft * ((eye[2] - z) / f.world_ft).round();
            }
            let [a, b] = f.bounds;
            if !in_range(x + (a[0] + b[0]) / 512.0 - eye[0], z + (a[2] + b[2]) / 512.0 - eye[2], &f.bounds, range_ft) {
                continue;
            }
            // A fall's look (`waterfallLook`): the ice in Snow on a FREEZE fall, else look 0.
            let ice = omc_rules::weather::plain_weather(weather) == 5 && f.flags & 1 != 0;
            let enhanced = !ice && self.water_pipeline.is_some();
            let v4 = |c: [f32; 3], w: f32| [c[0], c[1], c[2], w];
            let rough = waterfall_rough(f.rough_from as f64);
            let u = FallUniform {
                daylight: v4(water.daylight, water.sky_on as u32 as f32),
                scatter: v4(water.scatter, water.dark),
                glint: v4(water.glint, water.veil),
                sky_cap: v4(water.cap, 0.0),
                horizon: v4(water.horizon, 0.0),
                rough: [rough[0], rough[1], 0.0, 0.0],
                detail: water.detail,
                anchor: [x as f32, y as f32, -z as f32, time],
                look: [f.opacity, f.crest_speed, (f.flags & 2 != 0) as u32 as f32, ice as u32 as f32],
                tuning: [EDGE, LIFT_FT, DEPTH_PULL, if f.texture.is_some() { 0.0 } else { layer }],
                sun: [sun[0], sun[1], sun[2], 0.0],
                sun_way: [sun_way[0], sun_way[1], sun_way[2], 0.0],
                sky: [sky[0], sky[1], sky[2], 0.0],
                ground: [ground[0], ground[1], ground[2], 0.0],
            };
            out[i * SLOT as usize..i * SLOT as usize + std::mem::size_of::<FallUniform>()].copy_from_slice(bytemuck::bytes_of(&u));
            self.shown.push((i, enhanced));
        }
        if !self.shown.is_empty() {
            q.write_buffer(&self.uniform, 0, &out);
        }
        // The droplets' light: the scene's ambient, as the sky and the ground give it to a matt face.
        if let Some(s) = self.spray.as_mut() {
            let tone = [0, 1, 2].map(|i| (sky[i] + ground[i]) * std::f32::consts::PI / 2.0);
            s.frame(q, dt, eye, weather, 0.2126 * tone[0] + 0.7152 * tone[1] + 0.0722 * tone[2]);
        }
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass, group0: &wgpu::BindGroup) -> (u32, u64) {
        let (calls, tris) = self.draw_falls(pass, group0);
        // The droplets after the falls (waterfall-spray.js `SPRAY_ORDER`).
        let (sc, st) = self.spray.as_ref().map_or((0, 0), |s| s.draw(pass, group0));
        (calls + sc, tris + st)
    }

    fn draw_falls(&self, pass: &mut wgpu::RenderPass, group0: &wgpu::BindGroup) -> (u32, u64) {
        if self.shown.is_empty() {
            return (0, 0);
        }
        pass.set_bind_group(0, group0, &[]);
        pass.set_vertex_buffer(0, self.vertices.slice(..));
        pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
        let (mut calls, mut tris) = (0, 0);
        let mut last = None;
        for &(i, enhanced) in &self.shown {
            let f = &self.list[i];
            if last != Some(enhanced) {
                pass.set_pipeline(if enhanced { self.water_pipeline.as_ref().unwrap_or(&self.pipeline) } else { &self.pipeline });
                last = Some(enhanced);
            }
            let g = f.texture.and_then(|t| self.animations.get(t)).map_or(0, |a| a.4);
            pass.set_bind_group(1, &self.groups[g], &[(i as u64 * SLOT) as u32]);
            pass.draw_indexed(f.first_index..f.first_index + f.index_count, 0, 0..1);
            calls += 1;
            tris += f.index_count as u64 / 3;
        }
        (calls, tris)
    }
}

/// A texture array of `layers` pictures `w` x `h` (RGBA8, its values as they are), mipmapped.
fn array_view(d: &wgpu::Device, q: &wgpu::Queue, w: u32, h: u32, layers: u32, px: &[u8], bytes: &mut u64) -> wgpu::TextureView {
    let mips = 32 - w.max(h).leading_zeros();
    let tex = d.create_texture(&wgpu::TextureDescriptor {
        label: Some("waterfalls"),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: layers },
        mip_level_count: mips,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let each = (w * h * 4) as usize;
    for layer in 0..layers {
        let (mut level, mut lw, mut lh) = (px[layer as usize * each..(layer as usize + 1) * each].to_vec(), w, h);
        for mip in 0..mips {
            q.write_texture(
                wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: mip, origin: wgpu::Origin3d { x: 0, y: 0, z: layer }, aspect: wgpu::TextureAspect::All },
                &level,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(lw * 4), rows_per_image: Some(lh) },
                wgpu::Extent3d { width: lw, height: lh, depth_or_array_layers: 1 },
            );
            *bytes += level.len() as u64;
            let (nw, nh) = ((lw / 2).max(1), (lh / 2).max(1));
            let mut next = vec![0u8; (nw * nh * 4) as usize];
            for y in 0..nh {
                for x in 0..nw {
                    for c in 0..4 {
                        let at = |xx: u32, yy: u32| level[((yy.min(lh - 1) * lw + xx.min(lw - 1)) * 4 + c) as usize] as u32;
                        next[((y * nw + x) * 4 + c) as usize] = ((at(2 * x, 2 * y) + at(2 * x + 1, 2 * y) + at(2 * x, 2 * y + 1) + at(2 * x + 1, 2 * y + 1) + 2) / 4) as u8;
                    }
                }
            }
            (level, lw, lh) = (next, nw, nh);
        }
    }
    tex.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// tests/cp4-falls-enhanced.test.mjs's clock and range rules (game/waterfalls.js).
    #[test]
    fn the_falls_clock_wraps_at_600_s_and_a_far_fall_is_left_out() {
        assert_eq!(shader_time(0.0), 0.0);
        assert!((shader_time(1.0) - 65536.0 * TIME_PER_TICK).abs() < 1e-9);
        assert!(shader_time(1e6) < 600.0);
        let b = [[0.0, 0.0, 0.0], [256.0 * 10.0, 0.0, 0.0]];
        assert!(in_range(1000.0, 0.0, &b, 1000.0));
        assert!(!in_range(1100.0, 0.0, &b, 1000.0));
    }

    /// game/waterfalls.js `waterfallAnimationFrame`, `advanceWaterfallClock`: a frame a delay, wrapping.
    #[test]
    fn an_animated_texture_steps_a_frame_a_delay_and_wraps() {
        assert_eq!(animation_frame(0.0, 4, 16384.0), 0);
        assert_eq!(animation_frame(16384.0 * 5.5, 4, 16384.0), 1);
        let c = advance_clock(0.0, 1.0, 4, 16384.0);
        assert_eq!(c, 0.0);
        assert_eq!(animation_frame(advance_clock(0.0, 0.3, 4, 16384.0), 4, 16384.0), 1);
    }
}
