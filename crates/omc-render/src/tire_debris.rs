//! 4x4 Evolution's and MTM1's tire debris drawn (OpenMTM2 `src/render/evo-particles.js` and
//! `src/render/mtm1-particles.js`; the rules are omc-rules `evo_particles` and `mtm1_particles`, the app's
//! `tire_debris` throws them): the Evo particles as squares facing the camera (one draw), MTM1's particles as points
//! of a fixed pixel size (one instanced draw) and its marks on the ground, a 32 by 32 texture a marked cell (the layers
//! of one array) over a 5 by 5 grid that follows the ground (one draw). Drawn in the world's pass after the ruts, made
//! only for a race that throws them ("Evo particles" on a 4x4 Evolution track, "MTM1 particles").

use crate::shader::{Shaders, TIRE_DEBRIS};
use bytemuck::{Pod, Zeroable};

const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// The Evo pools' size (game/evo-particles.js `POOL_SIZE` + `LEAF_POOL_SIZE`), four corners each.
pub const SQUARES: usize = 340;
/// MTM1's pool (`PARTICLE_POOL`) and its marked cells (`MARKED_CELLS`), 32 texels a side.
pub const POINTS: usize = 256;
pub const CELLS: usize = 32;
pub const CELL_TEXELS: u32 = 32;
/// A cell's mark follows its ground in this many squares a side (render/mtm1-particles.js `MARK_STEPS`).
pub const MARK_STEPS: usize = 4;
pub const MARK_VERTICES: usize = (MARK_STEPS + 1) * (MARK_STEPS + 1);

/// An Evo square's corner: scene feet, its colour (linear), its corner in -1 to 1 and 1 in z for a leaf.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable, Default, PartialEq)]
pub struct SquareVertex {
    pub pos: [f32; 3],
    pub colour: [f32; 3],
    pub shape: [f32; 3],
}

/// An MTM1 point: scene feet (w unused) and its colour (linear).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable, Default, PartialEq)]
pub struct DebrisPoint {
    pub place: [f32; 4],
    pub colour: [f32; 4],
}

/// A mark's vertex: scene feet, the cell's texel coordinates (0 to 1), its layer.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable, Default, PartialEq)]
pub struct MarkVertex {
    pub pos: [f32; 3],
    pub uv: [f32; 2],
    pub layer: u32,
}

/// A frame of debris, as the app writes it.
#[derive(Default)]
pub struct DebrisFrame {
    /// Four corners a square, the spent ones left out.
    pub squares: Vec<SquareVertex>,
    pub points: Vec<DebrisPoint>,
    /// Each marked cell's grid this frame (at the copy nearest the eye).
    pub marks: Vec<[MarkVertex; MARK_VERTICES]>,
    /// The cells whose texels changed: their layer and 32 by 32 RGBA (sRGB).
    pub texels: Vec<(u32, Vec<u8>)>,
    /// An MTM1 point's side, pixels (the picture's height over 480, at least 1).
    pub point_px: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct DebrisUniform {
    size: [f32; 4],
}

/// The pipelines and buffers for a race's debris.
pub struct TireDebris {
    square: Option<wgpu::RenderPipeline>,
    point: Option<wgpu::RenderPipeline>,
    mark: Option<wgpu::RenderPipeline>,
    group: wgpu::BindGroup,
    uniform: wgpu::Buffer,
    squares: wgpu::Buffer,
    square_indices: wgpu::Buffer,
    points: wgpu::Buffer,
    marks: wgpu::Buffer,
    mark_indices: wgpu::Buffer,
    texture: wgpu::Texture,
    counts: (u32, u32, u32),
}

impl TireDebris {
    /// For the world's pictures (`format`, `samples`, `defines`): `evo` makes the squares' pipeline, `mtm1` the points'
    /// and the marks'. The pipelines are built on threads of their own (`shader::parallel`).
    #[allow(clippy::too_many_arguments)]
    pub fn new(d: &wgpu::Device, shaders: &mut Shaders, view_layout: &wgpu::BindGroupLayout, defines: &[&'static str], format: wgpu::TextureFormat, samples: u32, evo: bool, mtm1: bool) -> Result<TireDebris, String> {
        let module = shaders.module(d, TIRE_DEBRIS, defines)?;
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("tire debris"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2Array, multisampled: false },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry { binding: 2, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ],
        });
        // The marks' cells (MTM1 particles), nearest and without smaller copies (`NearestFilter`, no mipmaps).
        let layers = if mtm1 { CELLS as u32 } else { 1 };
        let texture = d.create_texture(&wgpu::TextureDescriptor {
            label: Some("tire marks"),
            size: wgpu::Extent3d { width: if mtm1 { CELL_TEXELS } else { 1 }, height: if mtm1 { CELL_TEXELS } else { 1 }, depth_or_array_layers: layers },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let sampler = d.create_sampler(&wgpu::SamplerDescriptor { label: Some("tire marks"), ..Default::default() });
        let uniform = d.create_buffer(&wgpu::BufferDescriptor { label: Some("tire debris"), size: std::mem::size_of::<DebrisUniform>() as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let group = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("tire debris"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&texture.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() })) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&sampler) },
            ],
        });
        let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("tire debris"), bind_group_layouts: &[Some(view_layout), Some(&layout)], immediate_size: 0 });
        // three.js's normal blending for the marks, the alpha left as it was.
        let blend = wgpu::BlendState {
            color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::SrcAlpha, dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha, operation: wgpu::BlendOperation::Add },
            alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
        };
        struct Recipe {
            label: &'static str,
            vs: &'static str,
            fs: &'static str,
            stride: u64,
            step: wgpu::VertexStepMode,
            attrs: &'static [wgpu::VertexAttribute],
            marks: bool,
        }
        static SQ: [wgpu::VertexAttribute; 3] = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x3];
        static PT: [wgpu::VertexAttribute; 2] = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4];
        static MK: [wgpu::VertexAttribute; 3] = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Uint32];
        let mut recipes = Vec::new();
        if evo {
            recipes.push(Recipe { label: "evo particles", vs: "vs_square", fs: "fs_square", stride: std::mem::size_of::<SquareVertex>() as u64, step: wgpu::VertexStepMode::Vertex, attrs: &SQ, marks: false });
        }
        if mtm1 {
            recipes.push(Recipe { label: "mtm1 particles", vs: "vs_point", fs: "fs_point", stride: std::mem::size_of::<DebrisPoint>() as u64, step: wgpu::VertexStepMode::Instance, attrs: &PT, marks: false });
            recipes.push(Recipe { label: "mtm1 marks", vs: "vs_mark", fs: "fs_mark", stride: std::mem::size_of::<MarkVertex>() as u64, step: wgpu::VertexStepMode::Vertex, attrs: &MK, marks: true });
        }
        let make = |r: Recipe| {
            let vb = [Some(wgpu::VertexBufferLayout { array_stride: r.stride, step_mode: r.step, attributes: r.attrs })];
            d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(r.label),
                layout: Some(&pl),
                vertex: wgpu::VertexState { module: &module, entry_point: Some(r.vs), compilation_options: Default::default(), buffers: &vb },
                primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, cull_mode: None, ..Default::default() },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH,
                    // The squares and points are opaque (an alpha test); the marks lie over the ground
                    // (three.js's polygonOffset(-2, -2)) without writing the depth.
                    depth_write_enabled: Some(!r.marks),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: if r.marks { wgpu::DepthBiasState { constant: -2, slope_scale: -2.0, clamp: 0.0 } } else { Default::default() },
                }),
                multisample: wgpu::MultisampleState { count: samples, ..Default::default() },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(r.fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format, blend: r.marks.then_some(blend), write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview_mask: None,
                cache: crate::pipeline_cache::get(d),
            })
        };
        let mut built = crate::shader::parallel(recipes, make).into_iter();
        let square = if evo { built.next() } else { None };
        let (point, mark) = if mtm1 { (built.next(), built.next()) } else { (None, None) };
        let buf = |label: &str, size: usize, usage: wgpu::BufferUsages| d.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size: size.max(16) as u64, usage: usage | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let v = wgpu::BufferUsages::VERTEX;
        let i = wgpu::BufferUsages::INDEX;
        let squares = buf("evo particles", if evo { SQUARES * 4 * std::mem::size_of::<SquareVertex>() } else { 0 }, v);
        let square_indices = buf("evo particle indices", if evo { SQUARES * 6 * 4 } else { 0 }, i);
        let points = buf("mtm1 particles", if mtm1 { POINTS * std::mem::size_of::<DebrisPoint>() } else { 0 }, v);
        let marks = buf("mtm1 marks", if mtm1 { CELLS * MARK_VERTICES * std::mem::size_of::<MarkVertex>() } else { 0 }, v);
        let mark_indices = buf("mtm1 mark indices", if mtm1 { CELLS * MARK_STEPS * MARK_STEPS * 6 * 4 } else { 0 }, i);
        Ok(TireDebris { square, point, mark, group, uniform, squares, square_indices, points, marks, mark_indices, texture, counts: (0, 0, 0) })
    }

    /// The indices that never change, written once after `new`.
    pub fn write_indices(&self, q: &wgpu::Queue) {
        if self.square.is_some() {
            let index: Vec<u32> = (0..SQUARES as u32).flat_map(|s| [s * 4, s * 4 + 1, s * 4 + 2, s * 4, s * 4 + 2, s * 4 + 3]).collect();
            q.write_buffer(&self.square_indices, 0, bytemuck::cast_slice(&index));
        }
        if self.mark.is_some() {
            let n = MARK_STEPS as u32 + 1;
            let index: Vec<u32> = (0..CELLS as u32)
                .flat_map(|c| {
                    let base = c * MARK_VERTICES as u32;
                    (0..MARK_STEPS as u32).flat_map(move |j| (0..MARK_STEPS as u32).flat_map(move |i| {
                        let at = base + j * n + i;
                        [at, at + n, at + 1, at + 1, at + n, at + n + 1]
                    }))
                })
                .collect();
            q.write_buffer(&self.mark_indices, 0, bytemuck::cast_slice(&index));
        }
    }

    /// Sends a frame to the GPU for the next draw; `size` is the picture's, pixels.
    pub fn upload(&mut self, q: &wgpu::Queue, f: &mut DebrisFrame, size: [u32; 2]) {
        let squares = (f.squares.len() / 4).min(SQUARES);
        if self.square.is_some() && squares > 0 {
            q.write_buffer(&self.squares, 0, bytemuck::cast_slice(&f.squares[..squares * 4]));
        }
        let points = f.points.len().min(POINTS);
        if self.point.is_some() && points > 0 {
            q.write_buffer(&self.points, 0, bytemuck::cast_slice(&f.points[..points]));
        }
        let cells = f.marks.len().min(CELLS);
        if self.mark.is_some() {
            if cells > 0 {
                q.write_buffer(&self.marks, 0, bytemuck::cast_slice(&f.marks[..cells]));
            }
            for (layer, rgba) in f.texels.drain(..).filter(|(l, px)| (*l as usize) < CELLS && px.len() == (CELL_TEXELS * CELL_TEXELS * 4) as usize) {
                q.write_texture(
                    wgpu::TexelCopyTextureInfo { texture: &self.texture, mip_level: 0, origin: wgpu::Origin3d { x: 0, y: 0, z: layer }, aspect: wgpu::TextureAspect::All },
                    &rgba,
                    wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(CELL_TEXELS * 4), rows_per_image: Some(CELL_TEXELS) },
                    wgpu::Extent3d { width: CELL_TEXELS, height: CELL_TEXELS, depth_or_array_layers: 1 },
                );
            }
        }
        f.texels.clear();
        let u = DebrisUniform { size: [size[0] as f32, size[1] as f32, f.point_px.max(1.0), 0.0] };
        q.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&u));
        self.counts = (if self.square.is_some() { squares as u32 } else { 0 }, if self.point.is_some() { points as u32 } else { 0 }, if self.mark.is_some() { cells as u32 } else { 0 });
    }

    /// The frame's draws in the world's pass (`view_group` the world's view bind group); returns the draws.
    pub fn draw(&self, pass: &mut wgpu::RenderPass, view_group: &wgpu::BindGroup) -> u32 {
        let (squares, points, cells) = self.counts;
        if squares + points + cells == 0 {
            return 0;
        }
        let mut draws = 0;
        pass.set_bind_group(0, view_group, &[]);
        pass.set_bind_group(1, &self.group, &[]);
        if let (Some(p), true) = (&self.square, squares > 0) {
            pass.set_pipeline(p);
            pass.set_vertex_buffer(0, self.squares.slice(..));
            pass.set_index_buffer(self.square_indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..squares * 6, 0, 0..1);
            draws += 1;
        }
        if let (Some(p), true) = (&self.point, points > 0) {
            pass.set_pipeline(p);
            pass.set_vertex_buffer(0, self.points.slice(..));
            pass.draw(0..6, 0..points);
            draws += 1;
        }
        if let (Some(p), true) = (&self.mark, cells > 0) {
            pass.set_pipeline(p);
            pass.set_vertex_buffer(0, self.marks.slice(..));
            pass.set_index_buffer(self.mark_indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..cells * (MARK_STEPS * MARK_STEPS * 6) as u32, 0, 0..1);
            draws += 1;
        }
        draws
    }
}
