//! Screen-Space Reflections (`ssr.wgsl`, `ssr_capture.wgsl`) for Reflective water and Rain puddles.
//! Maintains double-buffered linear color (`Rgba16Float`) and linear view depth (`R16Float`) snapshots
//! of the previous race frame so `water.wgsl` and `ground.wgsl` can trace local reflections with zero
//! read/write hazards, falling back seamlessly to `land_map` and `sky_along` on miss or camera cuts.

use crate::shader::{Shaders, SSR_CAPTURE};
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Quat, Vec3};
use omc_rules::aa::aa_resets;

const COLOR_FMT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const DEPTH_FMT: wgpu::TextureFormat = wgpu::TextureFormat::R16Float;
const MAX_DIST_FT: f32 = 320.0;
const MIN_THICKNESS_FT: f32 = 2.5;
const ROUGHNESS_CUTOFF: f32 = 0.28;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
struct SsrUniform {
    prev_view_proj: [f32; 16],
    prev_view: [f32; 16],
    params: [f32; 4],
    size: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
struct CaptureUniform {
    inv_proj: [f32; 16],
}

/// Group 3 bind group layout shared by `omc::ssr`, `water_surface.rs`, and `ground.rs`.
pub fn layout(d: &wgpu::Device) -> wgpu::BindGroupLayout {
    let fs = wgpu::ShaderStages::FRAGMENT;
    d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("ssr"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: fs,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: fs,
                ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: fs,
                ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 3,
                visibility: fs,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    })
}

struct Snapshot {
    color: wgpu::TextureView,
    depth: wgpu::TextureView,
    read_group: wgpu::BindGroup,
}

/// Manages the SSR snapshot ring, capture pass, and camera reprojection history.
pub struct SsrState {
    read_layout: wgpu::BindGroupLayout,
    read_uniform: wgpu::Buffer,
    disabled_group: wgpu::BindGroup,
    sampler: wgpu::Sampler,
    capture_layout: wgpu::BindGroupLayout,
    capture_pipe: wgpu::RenderPipeline,
    capture_uniform: wgpu::Buffer,
    pub depth_ms: bool,
    size: [u32; 2],
    snapshots: Option<[Snapshot; 2]>,
    slot: usize,
    have_history: bool,
    prev_pos: Vec3,
    prev_turn: Quat,
    prev_view_proj: Mat4,
    prev_view: Mat4,
}

impl SsrState {
    pub fn new(d: &wgpu::Device, q: &wgpu::Queue, shaders: &mut Shaders, depth_ms: bool) -> Result<SsrState, String> {
        let read_layout = layout(d);
        let sampler = d.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("ssr"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let make_uniform = |label: &str, size: u64| {
            d.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false })
        };
        let read_uniform = make_uniform("ssr uniform", std::mem::size_of::<SsrUniform>() as u64);
        let disabled_uniform = make_uniform("ssr disabled", std::mem::size_of::<SsrUniform>() as u64);
        q.write_buffer(&disabled_uniform, 0, bytemuck::bytes_of(&SsrUniform::default()));

        let blank_tex = |label: &str, format: wgpu::TextureFormat| {
            d.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            })
            .create_view(&Default::default())
        };
        let blank_color = blank_tex("ssr blank color", COLOR_FMT);
        let blank_depth = blank_tex("ssr blank depth", DEPTH_FMT);
        let disabled_group = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ssr disabled"),
            layout: &read_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: disabled_uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&blank_color) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&blank_depth) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&sampler) },
            ],
        });

        let fs = wgpu::ShaderStages::FRAGMENT;
        let capture_layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ssr capture"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: fs,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: fs,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: fs,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Depth, view_dimension: wgpu::TextureViewDimension::D2, multisampled: depth_ms },
                    count: None,
                },
            ],
        });
        let capture_pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ssr capture"),
            bind_group_layouts: &[Some(&capture_layout)],
            immediate_size: 0,
        });
        let defs: &[&str] = if depth_ms { &["DEPTH_MS"] } else { &[] };
        let module = shaders.module(d, SSR_CAPTURE, defs)?;
        let targets = [
            Some(wgpu::ColorTargetState { format: COLOR_FMT, blend: None, write_mask: wgpu::ColorWrites::ALL }),
            Some(wgpu::ColorTargetState { format: DEPTH_FMT, blend: None, write_mask: wgpu::ColorWrites::ALL }),
        ];
        let capture_pipe = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("ssr capture"),
            layout: Some(&capture_pl),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs_main"), compilation_options: Default::default(), buffers: &[] },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some("fs_main"), compilation_options: Default::default(), targets: &targets }),
            multiview_mask: None,
            cache: crate::pipeline_cache::get(d),
        });
        let capture_uniform = make_uniform("ssr capture uniform", std::mem::size_of::<CaptureUniform>() as u64);
        Ok(SsrState {
            read_layout,
            read_uniform,
            disabled_group,
            sampler,
            capture_layout,
            capture_pipe,
            capture_uniform,
            depth_ms,
            size: [0, 0],
            snapshots: None,
            slot: 0,
            have_history: false,
            prev_pos: Vec3::ZERO,
            prev_turn: Quat::IDENTITY,
            prev_view_proj: Mat4::IDENTITY,
            prev_view: Mat4::IDENTITY,
        })
    }

    pub fn reset(&mut self) {
        self.have_history = false;
    }

    /// Allocates or resizes the double-buffered snapshot targets to match the scene picture size.
    pub fn prepare(&mut self, d: &wgpu::Device, size: [u32; 2]) {
        if self.snapshots.is_some() && self.size == size {
            return;
        }
        self.size = size;
        self.have_history = false;
        let make = |label: &str, format: wgpu::TextureFormat| {
            d.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: size[0].max(1), height: size[1].max(1), depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default())
        };
        let snap = || {
            let color = make("ssr snapshot color", COLOR_FMT);
            let depth = make("ssr snapshot depth", DEPTH_FMT);
            let read_group = d.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("ssr read"),
                layout: &self.read_layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: self.read_uniform.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&color) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&depth) },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                ],
            });
            Snapshot { color, depth, read_group }
        };
        self.snapshots = Some([snap(), snap()]);
    }

    /// Updates the uniform read by water and ground during `draw_world` for this frame.
    pub fn begin_frame(&mut self, q: &wgpu::Queue, view: Mat4) {
        let cam_world = view.inverse();
        let (_, turn, pos) = cam_world.to_scale_rotation_translation();
        let reset = !self.have_history || aa_resets(pos.distance(self.prev_pos) as f64, turn.angle_between(self.prev_turn) as f64);
        let u = SsrUniform {
            prev_view_proj: self.prev_view_proj.to_cols_array(),
            prev_view: self.prev_view.to_cols_array(),
            params: [if reset { 0.0 } else { 1.0 }, MAX_DIST_FT, MIN_THICKNESS_FT, ROUGHNESS_CUTOFF],
            size: [self.size[0].max(1) as f32, self.size[1].max(1) as f32, 1.0 / self.size[0].max(1) as f32, 1.0 / self.size[1].max(1) as f32],
        };
        q.write_buffer(&self.read_uniform, 0, bytemuck::bytes_of(&u));
    }

    /// Bind group for reading the previous frame's snapshot during the main race camera pass.
    pub fn read_group(&self) -> &wgpu::BindGroup {
        match &self.snapshots {
            Some(snaps) => &snaps[1 - self.slot].read_group,
            None => &self.disabled_group,
        }
    }

    /// Bind group with `valid = 0` for mirror passes and VR passes.
    pub fn disabled_group(&self) -> &wgpu::BindGroup {
        &self.disabled_group
    }

    /// Captures the current frame's resolved scene color and depth for the next frame's SSR traces.
    #[allow(clippy::too_many_arguments)]
    pub fn capture(
        &mut self,
        d: &wgpu::Device,
        q: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        scene_color: &wgpu::TextureView,
        scene_depth: &wgpu::TextureView,
        drawn_proj: Mat4,
        view: Mat4,
        proj: Mat4,
    ) -> u32 {
        let Some(snaps) = &self.snapshots else { return 0 };
        let dst = &snaps[self.slot];
        let u = CaptureUniform { inv_proj: drawn_proj.inverse().to_cols_array() };
        q.write_buffer(&self.capture_uniform, 0, bytemuck::bytes_of(&u));
        let bg = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ssr capture"),
            layout: &self.capture_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.capture_uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(scene_color) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(scene_depth) },
            ],
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("ssr capture"),
                color_attachments: &[
                    Some(wgpu::RenderPassColorAttachment {
                        view: &dst.color,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                    }),
                    Some(wgpu::RenderPassColorAttachment {
                        view: &dst.depth,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r: 60000.0, g: 0.0, b: 0.0, a: 0.0 }), store: wgpu::StoreOp::Store },
                    }),
                ],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.capture_pipe);
            pass.set_bind_group(0, &bg, &[]);
            pass.draw(0..3, 0..1);
        }
        let cam_world = view.inverse();
        let (_, turn, pos) = cam_world.to_scale_rotation_translation();
        self.prev_pos = pos;
        self.prev_turn = turn;
        self.prev_view_proj = proj * view;
        self.prev_view = view;
        self.have_history = true;
        self.slot = 1 - self.slot;
        1
    }
}
