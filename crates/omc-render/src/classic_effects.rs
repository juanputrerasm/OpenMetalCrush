//! What the trucks throw up and leave behind with "Rich particles" off, drawn as OpenMTM2 draws it (the classic half of
//! `src/render/tire-effects.js`: `dustPrint`, `treadPrint`, the puffs' instanced square, the tracks' ring, the sparks'
//! and the drops' points); the shader is `shaders/classic_effects.wgsl` and what moves them is the app's
//! (`openmetalcrush` `classic_effects`). Four draws at most, in a pass of their own after the lamps (on the lamps'
//! picture without the sRGB encoding, so they blend in gamma space as on three.js's canvas, or as light through the
//! lens): the tracks, then the puffs (all of them one instanced draw, the frames the layers of one texture), the drops
//! and the sparks.

use crate::shader::{Shaders, CLASSIC_EFFECTS};
use bytemuck::{Pod, Zeroable};

const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// The pools (game/tire-effects.js `PUFF_POOL`, `SPARK_POOL`; tire-effects.js `DROP_POOL`; `CLASSIC_TRACK_POOL`).
pub const PUFF_POOL: usize = 640;
pub const SPARK_POOL: usize = 320;
pub const DROP_POOL: usize = 1600;
pub const TRACK_POOL: usize = 30000;
/// The puffs' frames, and the kinds (dust, the smoke of a hit, the grey dust off Cement), two pictures each.
pub const PUFF_FRAMES: usize = 12;
pub const PUFF_KINDS: usize = 6;

/// A puff for the GPU: its middle (scene axes) and side, feet; its frame's layer.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable, Default, PartialEq)]
pub struct ClassicPuff {
    pub place: [f32; 4],
    pub layer: [u32; 4],
}

/// A tread ribbon's point: where (scene axes), along and across the tread, when its quad was laid (the tracks' clock).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable, Default, PartialEq)]
pub struct TrackVertex {
    pub pos: [f32; 3],
    pub uv: [f32; 2],
    pub born: f32,
}

/// A spark or a drop: where (scene axes) and its size, feet; its colour and opacity (linear).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable, Default, PartialEq)]
pub struct PointInstance {
    pub place: [f32; 4],
    pub color: [f32; 4],
}

/// The game's art for them: the twelve frames of `PUFF2` and of `PUFF3` and the `TREAD`, RGBA (none where missing),
/// all one side; `grey` draws dust and smoke in the art's own grey ("MTM2 classic dust").
pub struct ClassicArt<'a> {
    pub side: u32,
    pub puff2: Vec<Option<&'a [u8]>>,
    pub puff3: Vec<Option<&'a [u8]>>,
    pub tread: Option<(&'a [u8], u32)>,
    pub grey: bool,
}

impl ClassicArt<'_> {
    /// The art kept by value, for a race loaded on a thread of its own (renderer_load.rs `RaceLoad`).
    pub fn to_owned_art(&self) -> OwnedClassicArt {
        let frames = |f: &[Option<&[u8]>]| f.iter().map(|f| f.map(<[u8]>::to_vec)).collect();
        OwnedClassicArt { side: self.side, puff2: frames(&self.puff2), puff3: frames(&self.puff3), tread: self.tread.map(|(t, side)| (t.to_vec(), side)), grey: self.grey }
    }
}

/// `ClassicArt` kept by value (`ClassicArt::to_owned_art`).
pub struct OwnedClassicArt {
    side: u32,
    puff2: Vec<Option<Vec<u8>>>,
    puff3: Vec<Option<Vec<u8>>>,
    tread: Option<(Vec<u8>, u32)>,
    grey: bool,
}

impl OwnedClassicArt {
    /// The art as `ClassicEffects::new` reads it.
    pub fn art(&self) -> ClassicArt<'_> {
        fn frames(f: &[Option<Vec<u8>>]) -> Vec<Option<&[u8]>> {
            f.iter().map(|f| f.as_deref()).collect()
        }
        ClassicArt { side: self.side, puff2: frames(&self.puff2), puff3: frames(&self.puff3), tread: self.tread.as_ref().map(|(t, side)| (t.as_slice(), *side)), grey: self.grey }
    }
}

/// A puff frame as tinted dust (`dustPrint`): the art's brightness its opacity (at most `top`), its colour `tint`, or
/// with none the art's own grey brought up to its brightest.
fn dust_print(rgba: &[u8], tint: Option<[u8; 3]>, top: f32) -> Vec<u8> {
    let most = if tint.is_none() { rgba.chunks(4).map(|p| p[0].max(p[1]).max(p[2])).max().unwrap_or(1).max(1) as f32 } else { 1.0 };
    let mut out = vec![0u8; rgba.len()];
    for (o, p) in out.chunks_mut(4).zip(rgba.chunks(4)) {
        let lum = p[0].max(p[1]).max(p[2]) as f32;
        let c = tint.unwrap_or([(p[0] as f32 * 255.0 / most) as u8, (p[1] as f32 * 255.0 / most) as u8, (p[2] as f32 * 255.0 / most) as u8]);
        o[..3].copy_from_slice(&c);
        o[3] = top.min(lum * 0.9) as u8;
    }
    out
}

/// The tread art as a dark print (`treadPrint`): the lines opaque brown, the black about them clear.
fn tread_print(rgba: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; rgba.len()];
    for (o, p) in out.chunks_mut(4).zip(rgba.chunks(4)) {
        let lum = p[0].max(p[1]).max(p[2]) as u32;
        o.copy_from_slice(&[38, 30, 22, (lum * 3).min(255) as u8]);
    }
    out
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ClassicUniform {
    clock: [f32; 4],
    right: [f32; 4],
    up: [f32; 4],
}

/// A frame's classic effects, as the app's `classic_effects` writes them.
#[derive(Default)]
pub struct ClassicFrame {
    pub puffs: Vec<ClassicPuff>,
    pub sparks: Vec<PointInstance>,
    pub drops: Vec<PointInstance>,
    /// The tracks laid since the last frame: their place in the ring and their four points.
    pub new_tracks: Vec<(usize, [TrackVertex; 4])>,
    /// The quads laid so far (all once the ring has been round), the tracks' clock, the puffs' brightness.
    pub tracks: usize,
    pub clock: f64,
    pub light: f32,
}

/// The defines the classic effects' shader is made with: the light functions read as Natural light has them (the puffs
/// take them only where `upload`'s `lit` says).
/// `traced`: the sun's shadow is a ray (`RT_SHADOWS`), the cascades not drawn.
fn defines(linear: bool, traced: bool) -> Vec<&'static str> {
    let mut d = vec!["NATURAL_LIGHT"];
    if linear {
        d.push("LINEAR_OUT");
    }
    if traced {
        d.push("RT_SHADOWS");
    }
    d
}

/// The classic effects' pipelines, art and buffers for a race.
pub struct ClassicEffects {
    puff: Option<wgpu::RenderPipeline>,
    track: Option<wgpu::RenderPipeline>,
    drop: wgpu::RenderPipeline,
    spark: wgpu::RenderPipeline,
    group: wgpu::BindGroup,
    uniform: wgpu::Buffer,
    puffs: wgpu::Buffer,
    sparks: wgpu::Buffer,
    drops: wgpu::Buffer,
    track_vertices: wgpu::Buffer,
    /// A replay's own tread ring while it plays (replay.js: the film's own `createTireEffects`), drawn in place of the race's.
    film_tracks: Option<wgpu::Buffer>,
    track_indices: wgpu::Buffer,
    /// Each kind's frames' layers, where the art has them.
    layers: [[Option<u32>; PUFF_FRAMES]; PUFF_KINDS],
    counts: (u32, u32, u32, u32),
    pub bytes: u64,
}

impl ClassicEffects {
    /// For pictures of `format` and `samples` (the world's).
    #[allow(clippy::too_many_arguments)]
    pub fn new(d: &wgpu::Device, q: &wgpu::Queue, shaders: &mut Shaders, view_layout: &wgpu::BindGroupLayout, format: wgpu::TextureFormat, samples: u32, linear: bool, traced: bool, art: &ClassicArt) -> Result<ClassicEffects, String> {
        let module = shaders.module(d, CLASSIC_EFFECTS, &defines(linear, traced))?;
        let side = art.side.max(1);
        // The frames as layers: dust and the smoke of a hit tinted, the grey dust off Cement in the art's grey (all
        // grey with "MTM2 classic dust").
        let tints: [(Option<[u8; 3]>, f32); 3] = if art.grey { [(None, 128.0); 3] } else { [(Some([128, 112, 92]), 128.0), (Some([54, 54, 58]), 110.0), (None, 128.0)] };
        let mut layers = [[None; PUFF_FRAMES]; PUFF_KINDS];
        let mut data: Vec<u8> = Vec::new();
        let mut n = 0u32;
        for (t, (tint, top)) in tints.iter().enumerate() {
            for (j, list) in [&art.puff2, &art.puff3].iter().enumerate() {
                for (f, frame) in list.iter().enumerate().take(PUFF_FRAMES) {
                    if let Some(rgba) = frame.filter(|r| r.len() == (side * side * 4) as usize) {
                        data.extend(dust_print(rgba, *tint, *top));
                        layers[t * 2 + j][f] = Some(n);
                        n += 1;
                    }
                }
            }
        }
        let frames_n = n.max(1);
        if n == 0 {
            data = vec![0u8; (side * side * 4) as usize];
        }
        let tex = |label: &str, w: u32, layers_n: u32, mips: u32| {
            d.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: w, height: w, depth_or_array_layers: layers_n },
                mip_level_count: mips,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            })
        };
        let frames = tex("puff frames", side, frames_n, 1);
        q.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &frames, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            &data,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(side * 4), rows_per_image: Some(side) },
            wgpu::Extent3d { width: side, height: side, depth_or_array_layers: frames_n },
        );
        let (tread_px, tside) = match art.tread {
            Some((rgba, s)) => (tread_print(rgba), s),
            None => (vec![0u8; 4], 1),
        };
        let tread = tex("tread print", tside, 1, 1);
        q.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &tread, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            &tread_px,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(tside * 4), rows_per_image: Some(tside) },
            wgpu::Extent3d { width: tside, height: tside, depth_or_array_layers: 1 },
        );
        let sampler = d.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("classic effects"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let fs = wgpu::ShaderStages::FRAGMENT;
        let tex_entry = |binding: u32, dim: wgpu::TextureViewDimension| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: fs,
            ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: dim, multisampled: false },
            count: None,
        };
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("classic effects"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | fs,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                tex_entry(1, wgpu::TextureViewDimension::D2Array),
                tex_entry(2, wgpu::TextureViewDimension::D2),
                wgpu::BindGroupLayoutEntry { binding: 3, visibility: fs, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ],
        });
        let uniform = d.create_buffer(&wgpu::BufferDescriptor { label: Some("classic effects"), size: std::mem::size_of::<ClassicUniform>() as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let group = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("classic effects"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&frames.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() })) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&tread.create_view(&Default::default())) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&sampler) },
            ],
        });
        let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("classic effects"), bind_group_layouts: &[Some(view_layout), Some(&layout)], immediate_size: 0 });
        let normal = wgpu::BlendState {
            color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::SrcAlpha, dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha, operation: wgpu::BlendOperation::Add },
            alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha, operation: wgpu::BlendOperation::Add },
        };
        // three.js's AdditiveBlending: the source by its alpha, plus what is there.
        let additive = wgpu::BlendState {
            color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::SrcAlpha, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
            alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
        };
        let make = |label: &str, vs: &str, fs: &str, buffers: &[Option<wgpu::VertexBufferLayout>], blend: wgpu::BlendState, bias: wgpu::DepthBiasState| {
            d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pl),
                vertex: wgpu::VertexState { module: &module, entry_point: Some(vs), compilation_options: Default::default(), buffers },
                primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, cull_mode: None, ..Default::default() },
                depth_stencil: Some(wgpu::DepthStencilState { format: DEPTH, depth_write_enabled: Some(false), depth_compare: Some(wgpu::CompareFunction::LessEqual), stencil: Default::default(), bias }),
                multisample: wgpu::MultisampleState { count: samples, ..Default::default() },
                fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some(fs), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format, blend: Some(blend), write_mask: wgpu::ColorWrites::ALL })] }),
                multiview_mask: None,
                cache: crate::pipeline_cache::get(d),
            })
        };
        let puff_attrs = wgpu::vertex_attr_array![0 => Float32x4, 1 => Uint32x4];
        let track_attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Float32];
        let point_attrs = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4];
        let puff_vb = [Some(wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<ClassicPuff>() as u64, step_mode: wgpu::VertexStepMode::Instance, attributes: &puff_attrs })];
        let point_vb = [Some(wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<PointInstance>() as u64, step_mode: wgpu::VertexStepMode::Instance, attributes: &point_attrs })];
        let none = wgpu::DepthBiasState::default();
        let puff = (n > 0).then(|| make("classic puffs", "vs_puff", "fs_puff", &puff_vb, normal, none));
        let track_vb = [Some(wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<TrackVertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &track_attrs })];
        // three.js's polygonOffset(-2, -2): over the ground it lies on.
        let track = art.tread.is_some().then(|| make("classic tracks", "vs_track", "fs_track", &track_vb, normal, wgpu::DepthBiasState { constant: -2, slope_scale: -2.0, clamp: 0.0 }));
        let drop = make("classic drops", "vs_point", "fs_drop", &point_vb, normal, none);
        let spark = make("classic sparks", "vs_point", "fs_spark", &point_vb, additive, none);
        let mut bytes = (data.len() + tread_px.len()) as u64;
        let mut buf = |label: &str, size: usize, usage: wgpu::BufferUsages| {
            bytes += size as u64;
            d.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size: size as u64, usage: usage | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false })
        };
        let v = wgpu::BufferUsages::VERTEX;
        let puffs = buf("classic puffs", PUFF_POOL * std::mem::size_of::<ClassicPuff>(), v);
        let sparks = buf("classic sparks", SPARK_POOL * std::mem::size_of::<PointInstance>(), v);
        let drops = buf("classic drops", DROP_POOL * std::mem::size_of::<PointInstance>(), v);
        let track_vertices = buf("classic tracks", TRACK_POOL * 4 * std::mem::size_of::<TrackVertex>(), v);
        let index: Vec<u32> = (0..TRACK_POOL as u32).flat_map(|q| [q * 4, q * 4 + 1, q * 4 + 2, q * 4, q * 4 + 2, q * 4 + 3]).collect();
        let track_indices = buf("classic track indices", index.len() * 4, wgpu::BufferUsages::INDEX);
        q.write_buffer(&track_indices, 0, bytemuck::cast_slice(&index));
        Ok(ClassicEffects { puff, track, drop, spark, group, uniform, puffs, sparks, drops, track_vertices, film_tracks: None, track_indices, layers, counts: (0, 0, 0, 0), bytes })
    }

    /// A replay's film opens (`open`) with a tread ring of its own, let go as it closes; the race's is kept.
    pub fn film(&mut self, d: &wgpu::Device, open: bool) {
        self.film_tracks = open.then(|| {
            let size = (TRACK_POOL * 4 * std::mem::size_of::<TrackVertex>()) as u64;
            d.create_buffer(&wgpu::BufferDescriptor { label: Some("classic film tracks"), size, usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false })
        });
    }

    /// Whether `upload` sent anything to draw.
    pub fn any(&self) -> bool {
        let (p, s, d, t) = self.counts;
        p + s + d + t > 0
    }

    /// The layer of `kind`'s frame `frame` (`frames[kind][frame]`), where the art has it.
    pub fn layer(&self, kind: usize, frame: usize) -> Option<u32> {
        self.layers.get(kind).and_then(|k| k.get(frame)).copied().flatten()
    }

    /// The layers of every kind's frames, for the app's puffs to pick from.
    pub fn layers(&self) -> [[Option<u32>; PUFF_FRAMES]; PUFF_KINDS] {
        self.layers
    }

    /// Sends a frame (`f`) to the GPU for the next `draw`: the camera's right and up (scene axes) face the puffs, and
    /// `aspect` is the picture's width over its height.
    /// `film`: the frame is a replay's, whose tracks go into its own ring (`film`). `lit`: the puffs take the scene's
    /// light, its colour and the sun's shadows (Natural light).
    pub fn upload(&mut self, q: &wgpu::Queue, f: &mut ClassicFrame, right: [f32; 3], up: [f32; 3], aspect: f32, film: bool, lit: bool) {
        let puffs = f.puffs.len().min(PUFF_POOL);
        let sparks = f.sparks.len().min(SPARK_POOL);
        let drops = f.drops.len().min(DROP_POOL);
        if puffs > 0 {
            q.write_buffer(&self.puffs, 0, bytemuck::cast_slice(&f.puffs[..puffs]));
        }
        if sparks > 0 {
            q.write_buffer(&self.sparks, 0, bytemuck::cast_slice(&f.sparks[..sparks]));
        }
        if drops > 0 {
            q.write_buffer(&self.drops, 0, bytemuck::cast_slice(&f.drops[..drops]));
        }
        let stride = 4 * std::mem::size_of::<TrackVertex>();
        // A replay's frame (`film`) into its own ring; a race's into the race's.
        let ring = if film { self.film_tracks.as_ref().unwrap_or(&self.track_vertices) } else { &self.track_vertices };
        for (at, v) in f.new_tracks.drain(..) {
            q.write_buffer(ring, (at * stride) as u64, bytemuck::cast_slice(&v));
        }
        let u = ClassicUniform {
            clock: [f.clock as f32, TRACK_LIFE_S, TRACK_FADE_S, f.light],
            right: [right[0], right[1], right[2], if lit { 1.0 } else { 0.0 }],
            up: [up[0], up[1], up[2], 1.0 / aspect.max(1e-3)],
        };
        q.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&u));
        self.counts = (puffs as u32, sparks as u32, drops as u32, f.tracks.min(TRACK_POOL) as u32);
    }

    /// The frame's draws into the world's pass (`view_group` the world's view bind group): the tracks, the puffs, the
    /// drops, the sparks. Returns the draws.
    pub fn draw(&self, pass: &mut wgpu::RenderPass, view_group: &wgpu::BindGroup) -> u32 {
        let (puffs, sparks, drops, tracks) = self.counts;
        let mut draws = 0;
        pass.set_bind_group(0, view_group, &[]);
        pass.set_bind_group(1, &self.group, &[]);
        if let (Some(p), true) = (&self.track, tracks > 0) {
            pass.set_pipeline(p);
            pass.set_vertex_buffer(0, self.film_tracks.as_ref().unwrap_or(&self.track_vertices).slice(..));
            pass.set_index_buffer(self.track_indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..tracks * 6, 0, 0..1);
            draws += 1;
        }
        if let (Some(p), true) = (&self.puff, puffs > 0) {
            pass.set_pipeline(p);
            pass.set_vertex_buffer(0, self.puffs.slice(..));
            pass.draw(0..6, 0..puffs);
            draws += 1;
        }
        if drops > 0 {
            pass.set_pipeline(&self.drop);
            pass.set_vertex_buffer(0, self.drops.slice(..));
            pass.draw(0..6, 0..drops);
            draws += 1;
        }
        if sparks > 0 {
            pass.set_pipeline(&self.spark);
            pass.set_vertex_buffer(0, self.sparks.slice(..));
            pass.draw(0..6, 0..sparks);
            draws += 1;
        }
        draws
    }
}

/// A classic track lasts this long and fades over the end of it (game/tire-effects.js `TRACK_LIFE_S`, `TRACK_FADE_S`).
pub const TRACK_LIFE_S: f32 = 70.0;
pub const TRACK_FADE_S: f32 = 25.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_prints_are_tinted_dust_and_a_dark_tread() {
        let art = [200u8, 100, 50, 255, 0, 0, 0, 255];
        let p = dust_print(&art, Some([128, 112, 92]), 128.0);
        assert_eq!(&p[..4], &[128, 112, 92, 128]);
        assert_eq!(p[7], 0);
        let g = dust_print(&art, None, 128.0);
        assert_eq!(&g[..3], &[255, 127, 63]);
        let t = tread_print(&[40, 10, 0, 255, 0, 0, 0, 255]);
        assert_eq!(&t[..4], &[38, 30, 22, 120]);
        assert_eq!(t[7], 0);
    }
}
