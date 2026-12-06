//! 3D VR overlays (HUD boards, menu boards, laser beams, idle-stage grid) and the desktop
//! companion mirror blit (`vr_overlay.wgsl`).

use crate::xr::{XrBeam, XrBoard};
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Quat, Vec3};
use omc_rules::vr::FEET_PER_METRE;
use std::collections::HashMap;
use wgpu::util::DeviceExt;

const SHADER: &str = include_str!("../shaders/vr_overlay.wgsl");
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct SolidVertex {
    pub pos: [f32; 3],
    pub color: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct QuadVertex {
    pub pos: [f32; 3],
    pub uv: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct OverlayUniform {
    view_proj: [f32; 16],
    tint: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct MirrorUniform {
    params: [f32; 4],
}

struct CachedBoard {
    width: u32,
    height: u32,
    version: u64,
    _texture: wgpu::Texture,
    bind_group: wgpu::BindGroup,
}

/// GPU pipelines and texture cache for VR 3D boards, beams, idle grid, cab, and companion mirror.
pub struct VrOverlayPass {
    eye_format: wgpu::TextureFormat,
    eye_samples: u32,
    _uniform_layout: wgpu::BindGroupLayout,
    tex_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    uniform_buf: wgpu::Buffer,
    uniform_bg: wgpu::BindGroup,
    /// Depth-tested solid mesh pipeline (modelled VR cab, idle floor grid).
    solid_depth_pipe: wgpu::RenderPipeline,
    /// Overlay solid mesh pipeline (no depth test: laser beams, hit dot).
    solid_over_pipe: wgpu::RenderPipeline,
    /// Depth-tested textured quad pipeline (stock 4-panel cab).
    quad_depth_pipe: wgpu::RenderPipeline,
    /// Overlay textured quad pipeline (no depth test: VR HUD and VR menus).
    quad_over_pipe: wgpu::RenderPipeline,
    /// Desktop companion window mirror pipeline.
    mirror_layout: wgpu::BindGroupLayout,
    mirror_pipe: wgpu::RenderPipeline,
    mirror_buf: wgpu::Buffer,
    /// Cached textures for boards (keyed by board id).
    boards: HashMap<u32, CachedBoard>,
    /// Idle stage floor grid mesh (lines rendered as thin quads).
    grid_verts: wgpu::Buffer,
    grid_count: u32,
}

impl VrOverlayPass {
    pub fn new(device: &wgpu::Device, eye_format: wgpu::TextureFormat, eye_samples: u32, surface_format: wgpu::TextureFormat) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("vr overlay"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let uniform_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("vr overlay uniform"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                count: None,
            }],
        });
        let tex_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("vr board tex"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("vr board sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("vr overlay uniform"),
            size: std::mem::size_of::<OverlayUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let uniform_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("vr overlay uniform"),
            layout: &uniform_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() }],
        });

        let solid_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("vr solid"),
            bind_group_layouts: &[Some(&uniform_layout)],
            immediate_size: 0,
        });
        let quad_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("vr quad"),
            bind_group_layouts: &[Some(&uniform_layout), Some(&tex_layout)],
            immediate_size: 0,
        });

        let solid_attr = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x4];
        let solid_vb = wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<SolidVertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &solid_attr };
        let quad_attr = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2];
        let quad_vb = wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<QuadVertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &quad_attr };

        let make_solid = |label: &str, depth_test: bool| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&solid_layout),
                vertex: wgpu::VertexState { module: &module, entry_point: Some("vs_solid"), buffers: &[Some(solid_vb.clone())], compilation_options: Default::default() },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("fs_solid"),
                    targets: &[Some(wgpu::ColorTargetState { format: eye_format, blend: Some(wgpu::BlendState::ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, cull_mode: None, ..Default::default() },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(depth_test),
                    depth_compare: Some(if depth_test { wgpu::CompareFunction::LessEqual } else { wgpu::CompareFunction::Always }),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState { count: eye_samples, ..Default::default() },
                multiview_mask: None,
                cache: None,
            })
        };

        let make_quad = |label: &str, depth_test: bool| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&quad_layout),
                vertex: wgpu::VertexState { module: &module, entry_point: Some("vs_quad"), buffers: &[Some(quad_vb.clone())], compilation_options: Default::default() },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("fs_quad"),
                    targets: &[Some(wgpu::ColorTargetState { format: eye_format, blend: Some(wgpu::BlendState::ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, cull_mode: None, ..Default::default() },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(depth_test),
                    depth_compare: Some(if depth_test { wgpu::CompareFunction::LessEqual } else { wgpu::CompareFunction::Always }),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState { count: eye_samples, ..Default::default() },
                multiview_mask: None,
                cache: None,
            })
        };

        let solid_depth_pipe = make_solid("vr solid depth", true);
        let solid_over_pipe = make_solid("vr solid overlay", false);
        let quad_depth_pipe = make_quad("vr quad depth", true);
        let quad_over_pipe = make_quad("vr quad overlay", false);

        let mirror_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("vr mirror"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let mirror_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("vr mirror"),
            bind_group_layouts: &[Some(&mirror_layout)],
            immediate_size: 0,
        });
        let mirror_pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("vr mirror"),
            layout: Some(&mirror_pl),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs_mirror"), buffers: &[], compilation_options: Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_mirror"),
                targets: &[Some(wgpu::ColorTargetState { format: surface_format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let mirror_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("vr mirror uniform"),
            size: std::mem::size_of::<MirrorUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let grid = build_idle_grid();
        let grid_count = grid.len() as u32;
        let grid_verts = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("vr idle grid"),
            contents: bytemuck::cast_slice(&grid),
            usage: wgpu::BufferUsages::VERTEX,
        });

        VrOverlayPass {
            eye_format,
            eye_samples,
            _uniform_layout: uniform_layout,
            tex_layout,
            sampler,
            uniform_buf,
            uniform_bg,
            solid_depth_pipe,
            solid_over_pipe,
            quad_depth_pipe,
            quad_over_pipe,
            mirror_layout,
            mirror_pipe,
            mirror_buf,
            boards: HashMap::new(),
            grid_verts,
            grid_count,
        }
    }

    pub fn matches(&self, eye_format: wgpu::TextureFormat, eye_samples: u32) -> bool {
        self.eye_format == eye_format && self.eye_samples == eye_samples
    }

    /// Ensures each board's GPU texture matches its latest `version`.
    pub fn sync_boards(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, boards: &[XrBoard<'_>]) {
        for b in boards {
            let Some(rgba) = b.rgba else { continue };
            if b.width == 0 || b.height == 0 || rgba.len() < (b.width * b.height * 4) as usize {
                continue;
            }
            let same = self.boards.get(&b.id).is_some_and(|c| c.width == b.width && c.height == b.height && c.version == b.version);
            if same {
                continue;
            }
            let size = wgpu::Extent3d { width: b.width, height: b.height, depth_or_array_layers: 1 };
            let needs_new = self.boards.get(&b.id).is_none_or(|c| c.width != b.width || c.height != b.height);
            if needs_new {
                let texture = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("vr board"),
                    size,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8UnormSrgb,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                });
                let view = texture.create_view(&Default::default());
                let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("vr board"),
                    layout: &self.tex_layout,
                    entries: &[
                        wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                        wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                    ],
                });
                self.boards.insert(b.id, CachedBoard { width: b.width, height: b.height, version: b.version, _texture: texture, bind_group });
            }
            if let Some(entry) = self.boards.get_mut(&b.id) {
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo { texture: &entry._texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                    &rgba[..(b.width * b.height * 4) as usize],
                    wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(b.width * 4), rows_per_image: Some(b.height) },
                    size,
                );
                entry.version = b.version;
            }
        }
    }

    pub fn write_uniform(&self, queue: &wgpu::Queue, view_proj: Mat4, tint: [f32; 4]) {
        let u = OverlayUniform { view_proj: view_proj.to_cols_array(), tint };
        queue.write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(&u));
    }

    /// Draws the dark floor grid (idle stage between races) in seat space.
    pub fn draw_idle_grid(&self, pass: &mut wgpu::RenderPass, seat_to_scene: Mat4, view_proj: Mat4, queue: &wgpu::Queue) {
        self.write_uniform(queue, view_proj * seat_to_scene, [1.0; 4]);
        pass.set_pipeline(&self.solid_depth_pipe);
        pass.set_bind_group(0, &self.uniform_bg, &[]);
        pass.set_vertex_buffer(0, self.grid_verts.slice(..));
        pass.draw(0..self.grid_count, 0..1);
    }

    /// Draws depth-tested solid vertices (e.g. modelled VR roll cage).
    pub fn draw_solid_depth(&self, device: &wgpu::Device, pass: &mut wgpu::RenderPass, verts: &[SolidVertex]) {
        if verts.is_empty() {
            return;
        }
        let buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("vr cab verts"),
            contents: bytemuck::cast_slice(verts),
            usage: wgpu::BufferUsages::VERTEX,
        });
        pass.set_pipeline(&self.solid_depth_pipe);
        pass.set_bind_group(0, &self.uniform_bg, &[]);
        pass.set_vertex_buffer(0, buf.slice(..));
        pass.draw(0..verts.len() as u32, 0..1);
    }

    /// Draws depth-tested textured quads (e.g. stock 4-panel cab sides).
    pub fn draw_quad_depth(&self, device: &wgpu::Device, pass: &mut wgpu::RenderPass, board_id: u32, verts: &[QuadVertex]) {
        let Some(cached) = self.boards.get(&board_id) else { return };
        if verts.is_empty() {
            return;
        }
        let buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("vr panel quad"),
            contents: bytemuck::cast_slice(verts),
            usage: wgpu::BufferUsages::VERTEX,
        });
        pass.set_pipeline(&self.quad_depth_pipe);
        pass.set_bind_group(0, &self.uniform_bg, &[]);
        pass.set_bind_group(1, &cached.bind_group, &[]);
        pass.set_vertex_buffer(0, buf.slice(..));
        pass.draw(0..verts.len() as u32, 0..1);
    }

    /// Draws all seat-space overlay boards (HUD + menu), controller laser beams, and hit dot over the scene.
    pub fn draw_overlays(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pass: &mut wgpu::RenderPass,
        seat_pos_scene: [f64; 3],
        seat_quat: [f64; 4],
        view_proj: Mat4,
        boards: &[XrBoard<'_>],
        beams: &[XrBeam],
        hit_dot_m: Option<[f32; 3]>,
    ) {
        let seat_rot = Quat::from_xyzw(seat_quat[0] as f32, seat_quat[1] as f32, seat_quat[2] as f32, seat_quat[3] as f32);
        let seat_pos = Vec3::new(seat_pos_scene[0] as f32, seat_pos_scene[1] as f32, seat_pos_scene[2] as f32);
        let scale = FEET_PER_METRE as f32;
        let seat_m_to_scene = Mat4::from_scale_rotation_translation(Vec3::splat(scale), seat_rot, seat_pos);

        self.write_uniform(queue, view_proj * seat_m_to_scene, [1.0; 4]);
        pass.set_pipeline(&self.quad_over_pipe);
        pass.set_bind_group(0, &self.uniform_bg, &[]);

        for b in boards {
            let Some(cached) = self.boards.get(&b.id) else { continue };
            let center = Vec3::from(b.place_m);
            let rot = if b.face_origin && center.length_squared() > 1e-6 {
                let fwd = (-center).normalize();
                let right = Vec3::Y.cross(fwd).normalize_or(Vec3::X);
                let up = fwd.cross(right);
                glam::Mat3::from_cols(right, up, fwd)
            } else {
                glam::Mat3::IDENTITY
            };
            let hw = b.size_m[0] * 0.5;
            let hh = b.size_m[1] * 0.5;
            let [u0, v0, u1, v1] = b.uv;
            let p00 = center + rot * Vec3::new(-hw, hh, 0.0);
            let p10 = center + rot * Vec3::new(hw, hh, 0.0);
            let p11 = center + rot * Vec3::new(hw, -hh, 0.0);
            let p01 = center + rot * Vec3::new(-hw, -hh, 0.0);
            let verts = [
                QuadVertex { pos: p00.to_array(), uv: [u0, v0] },
                QuadVertex { pos: p01.to_array(), uv: [u0, v1] },
                QuadVertex { pos: p10.to_array(), uv: [u1, v0] },
                QuadVertex { pos: p10.to_array(), uv: [u1, v0] },
                QuadVertex { pos: p01.to_array(), uv: [u0, v1] },
                QuadVertex { pos: p11.to_array(), uv: [u1, v1] },
            ];
            let buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("vr board quad"),
                contents: bytemuck::cast_slice(&verts),
                usage: wgpu::BufferUsages::VERTEX,
            });
            pass.set_bind_group(1, &cached.bind_group, &[]);
            pass.set_vertex_buffer(0, buf.slice(..));
            pass.draw(0..6, 0..1);
        }

        // Laser beams and hit dot.
        let mut solid: Vec<SolidVertex> = Vec::new();
        for beam in beams {
            let a = Vec3::from(beam.origin_m);
            let d = Vec3::from(beam.dir).normalize_or(Vec3::NEG_Z);
            let b = a + d * beam.length_m;
            let side = d.cross(Vec3::Y).normalize_or(Vec3::X) * 0.0025;
            let up = d.cross(side).normalize_or(Vec3::Y) * 0.0025;
            let c0 = [0.95, 0.65, 0.10, 0.90];
            let c1 = [0.95, 0.65, 0.10, 0.25];
            for off in [side, up] {
                solid.extend_from_slice(&[
                    SolidVertex { pos: (a - off).to_array(), color: c0 },
                    SolidVertex { pos: (a + off).to_array(), color: c0 },
                    SolidVertex { pos: (b + off).to_array(), color: c1 },
                    SolidVertex { pos: (a - off).to_array(), color: c0 },
                    SolidVertex { pos: (b + off).to_array(), color: c1 },
                    SolidVertex { pos: (b - off).to_array(), color: c1 },
                ]);
            }
        }
        if let Some(dot) = hit_dot_m {
            let c = Vec3::from(dot) + Vec3::new(0.0, 0.0, 0.004);
            let r = 0.009;
            let col = [1.0, 1.0, 1.0, 1.0];
            for i in 0..12 {
                let a0 = (i as f32 / 12.0) * std::f32::consts::TAU;
                let a1 = ((i + 1) as f32 / 12.0) * std::f32::consts::TAU;
                solid.push(SolidVertex { pos: c.to_array(), color: col });
                solid.push(SolidVertex { pos: (c + Vec3::new(a0.cos() * r, a0.sin() * r, 0.0)).to_array(), color: col });
                solid.push(SolidVertex { pos: (c + Vec3::new(a1.cos() * r, a1.sin() * r, 0.0)).to_array(), color: col });
            }
        }
        if !solid.is_empty() {
            let buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("vr beams"),
                contents: bytemuck::cast_slice(&solid),
                usage: wgpu::BufferUsages::VERTEX,
            });
            pass.set_pipeline(&self.solid_over_pipe);
            pass.set_bind_group(0, &self.uniform_bg, &[]);
            pass.set_vertex_buffer(0, buf.slice(..));
            pass.draw(0..solid.len() as u32, 0..1);
        }
    }

    /// Blits the rendered VR eye(s) to the desktop companion window surface.
    pub fn draw_mirror(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        left_eye: &wgpu::TextureView,
        right_eye: &wgpu::TextureView,
        side_by_side: bool,
    ) {
        let u = MirrorUniform { params: [if side_by_side { 1.0 } else { 0.0 }, 0.0, 0.0, 0.0] };
        queue.write_buffer(&self.mirror_buf, 0, bytemuck::bytes_of(&u));
        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("vr mirror bg"),
            layout: &self.mirror_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.mirror_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(left_eye) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(right_eye) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&self.sampler) },
            ],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("vr desktop mirror"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.mirror_pipe);
        pass.set_bind_group(0, &bg, &[]);
        pass.draw(0..3, 0..1);
    }
}

/// Builds the idle-stage dark floor grid in feet (`idle-stage.js`), 4.5 ft below the eyes.
fn build_idle_grid() -> Vec<SolidVertex> {
    let mut out = Vec::new();
    let y = -4.5f32;
    let half = 48.0f32;
    let step = 3.0f32;
    let w = 0.04f32;
    let n = (half / step) as i32;
    for i in -n..=n {
        let c = i as f32 * step;
        let alpha = (1.0 - (c.abs() / half)).max(0.08) * 0.55;
        let col = if i == 0 { [0.95, 0.65, 0.10, alpha] } else { [0.22, 0.30, 0.44, alpha] };
        // Line along Z at x = c
        out.extend_from_slice(&[
            SolidVertex { pos: [c - w, y, -half], color: col },
            SolidVertex { pos: [c + w, y, -half], color: col },
            SolidVertex { pos: [c + w, y, half], color: col },
            SolidVertex { pos: [c - w, y, -half], color: col },
            SolidVertex { pos: [c + w, y, half], color: col },
            SolidVertex { pos: [c - w, y, half], color: col },
        ]);
        // Line along X at z = c
        out.extend_from_slice(&[
            SolidVertex { pos: [-half, y, c - w], color: col },
            SolidVertex { pos: [half, y, c - w], color: col },
            SolidVertex { pos: [half, y, c + w], color: col },
            SolidVertex { pos: [-half, y, c - w], color: col },
            SolidVertex { pos: [half, y, c + w], color: col },
            SolidVertex { pos: [-half, y, c + w], color: col },
        ]);
    }
    out
}
