//! The port's own particles drawn, with "Rich particles": the drawing half of OpenMTM2 `src/render/particles.js` (the
//! moving half is `particle_pool`) and `src/render/over-scene.js`, the puffs' noise from `src/render/puff-noise.js`.
//! The shaders are `shaders/particles.wgsl`.
//!
//! Both are one draw each however many there are, after the lamps and before the passes over the picture
//! (docs/RENDER_HOOKS.md). The puffs are drawn one of two ways by how much of the picture their squares cover between
//! them (`omc_rules::particles::OVER`, "Where the puffs are drawn"):
//!
//! - Light, at the picture's own size, straight over the scene: hidden by what stands in front of each square at its
//!   near side, or through the lens reading the scene's depth and stopping where the scene stands in it. OpenMTM2 draws
//!   them through the lens into a picture of their own, laid on as the lens's passes read the scene; laid over the
//!   scene's picture here before those passes read it, the picture is the same (one picture over another is the same
//!   whichever is laid first).
//! - Heavy, from 3 pictures' worth and until they are back under 2: into a picture a quarter the size each way, its
//!   depth filled from the scene's (or reading the scene's through the lens), then brought back to the picture's size
//!   by the scene's depth (`UPSIZE`).
//!
//! The scene's depth is read as a texture (it is made so while the switch is on); where OpenMTM2's plain screen must
//! copy its depth for the heavy way, wgpu reads it where it is, so neither copy nor second picture of the scene is made.

use crate::particle_pool::{ParticlePool, PuffInstance, StreakInstance};
use crate::shader::{Shaders, PARTICLES};
use bytemuck::{Pod, Zeroable};
use glam::Mat4;
use omc_rules::particles::{over_is_heavy, OVER, PUFF_POOL, STREAK_POOL};

const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// The heavy puffs' picture: their light, already times how much they hide.
const SMALL: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const NOISE_SIDE: u32 = 64;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
struct OverUniform {
    size: [f32; 4],
    eye_velocity: [f32; 4],
    right: [f32; 4],
    up: [f32; 4],
    back: [f32; 4],
    lens: [f32; 4],
}

/// Bytes between the two uniform slots (the scene's pass and the small picture's).
const SLOT: u64 = 256;
/// Where the headset's second eye's two slots start: after the first eye's (the scene's) and the mirror's.
const SECOND_EYE: u64 = SLOT * 3;

/// What a picture the particles draw over is: its format (without the sRGB encoding where it has one), samples, and
/// whether it is the lens's half floats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParticleTarget {
    pub format: wgpu::TextureFormat,
    pub samples: u32,
    pub lens: bool,
}

/// The small picture of the heavy way, at one size.
struct Small {
    size: [u32; 2],
    color: wgpu::TextureView,
    depth: wgpu::TextureView,
}

/// The particles' pipelines and buffers for a race (made in `Renderer::load_track` while the switch is on).
pub struct Particles {
    target: ParticleTarget,
    layout: wgpu::BindGroupLayout,
    puff_light: wgpu::RenderPipeline,
    streak: wgpu::RenderPipeline,
    upsize: wgpu::RenderPipeline,
    depth_fill: wgpu::RenderPipeline,
    puff_heavy: wgpu::RenderPipeline,
    puffs: wgpu::Buffer,
    streaks: wgpu::Buffer,
    uniform: wgpu::Buffer,
    noise: wgpu::TextureView,
    noise_sampler: wgpu::Sampler,
    small_sampler: wgpu::Sampler,
    blank: wgpu::TextureView,
    small: Option<Small>,
    /// Drawn the heavy way last frame (`overIsHeavy`); the first frame of a race is (the pictures made then, as
    /// OpenMTM2 makes them while the race loads).
    heavy: bool,
    /// What `upload` sent for the next frame: the puffs and streaks, how fast the eye moved, the puffs' clock.
    puff_count: u32,
    streak_count: u32,
    eye_velocity: [f64; 3],
    clock: f64,
    /// Bytes of GPU memory this takes.
    pub bytes: u64,
}


impl Particles {
    pub fn new(d: &wgpu::Device, q: &wgpu::Queue, shaders: &mut Shaders, view_layout: &wgpu::BindGroupLayout, defines: &[&'static str], target: ParticleTarget) -> Result<Particles, String> {
        let frag_vert = wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT;
        let multisampled = target.samples > 1;
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("particles"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: frag_vert,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: true, min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<OverUniform>() as u64) },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D3, multisampled: false },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry { binding: 2, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Depth, view_dimension: wgpu::TextureViewDimension::D2, multisampled },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry { binding: 5, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ],
        });
        let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("particles"), bind_group_layouts: &[Some(view_layout), Some(&layout)], immediate_size: 0 });
        let mut defs: Vec<&'static str> = defines.to_vec();
        if multisampled {
            defs.push("DEPTH_MS");
        }
        if target.lens {
            defs.push("LINEAR_OUT");
        }
        let hard = shaders.module(d, PARTICLES, &defs)?;
        let soft = if target.lens {
            let mut s = defs.clone();
            s.push("SOFT");
            Some(shaders.module(d, PARTICLES, &s)?)
        } else {
            None
        };
        let puff_module = soft.as_ref().unwrap_or(&hard);
        // three.js's NormalBlending: its colour over what is there by its opacity, and into a clear picture its colour
        // already times how much it hides.
        let normal = wgpu::BlendState {
            color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::SrcAlpha, dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha, operation: wgpu::BlendOperation::Add },
            alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha, operation: wgpu::BlendOperation::Add },
        };
        let premultiplied = wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING;
        let f4 = |n: u32| wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: n as u64 * 16, shader_location: n };
        let puff_attrs = [f4(0), f4(1), f4(2), f4(3), f4(4)];
        let streak_attrs = [f4(0), f4(1), f4(2), f4(3)];
        let puff_vb = [Some(wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<PuffInstance>() as u64, step_mode: wgpu::VertexStepMode::Instance, attributes: &puff_attrs })];
        let streak_vb = [Some(wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<StreakInstance>() as u64, step_mode: wgpu::VertexStepMode::Instance, attributes: &streak_attrs })];
        let make = |label: &str,
                    module: &wgpu::ShaderModule,
                    vs: &str,
                    fs: &str,
                    buffers: &[Option<wgpu::VertexBufferLayout>],
                    format: wgpu::TextureFormat,
                    samples: u32,
                    blend: Option<wgpu::BlendState>,
                    write: wgpu::ColorWrites,
                    depth: (bool, wgpu::CompareFunction)| {
            d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pl),
                vertex: wgpu::VertexState { module, entry_point: Some(vs), compilation_options: Default::default(), buffers },
                primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, cull_mode: None, ..Default::default() },
                depth_stencil: Some(wgpu::DepthStencilState { format: DEPTH, depth_write_enabled: Some(depth.0), depth_compare: Some(depth.1), stencil: Default::default(), bias: Default::default() }),
                multisample: wgpu::MultisampleState { count: samples, ..Default::default() },
                fragment: Some(wgpu::FragmentState { module, entry_point: Some(fs), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format, blend, write_mask: write })] }),
                multiview_mask: None,
                cache: crate::pipeline_cache::get(d),
            })
        };
        use wgpu::CompareFunction::{Always, LessEqual};
        let puff_test = if target.lens { Always } else { LessEqual };
        let all = wgpu::ColorWrites::ALL;
        let (fmt, n) = (target.format, target.samples);
        // Each on a thread of its own (shader.rs `parallel`).
        let jobs = vec![
            ("puffs", puff_module, "vs_puff", "fs_puff", &puff_vb[..], fmt, n, Some(normal), all, (false, puff_test)),
            ("streaks", &hard, "vs_streak", "fs_streak", &streak_vb[..], fmt, n, Some(premultiplied), all, (false, LessEqual)),
            ("puffs upsized", &hard, "vs_quad", "fs_upsize", &[][..], fmt, n, Some(premultiplied), all, (false, Always)),
            ("puffs depth", &hard, "vs_quad", "fs_depth", &[][..], SMALL, 1, None, wgpu::ColorWrites::empty(), (true, Always)),
            ("puffs heavy", puff_module, "vs_puff", "fs_puff", &puff_vb[..], SMALL, 1, Some(normal), all, (false, puff_test)),
        ];
        let [puff_light, streak, upsize, depth_fill, puff_heavy]: [wgpu::RenderPipeline; 5] =
            crate::shader::parallel(jobs, |(label, m, vs, fs, vb, f, samples, blend, write, depth)| make(label, m, vs, fs, vb, f, samples, blend, write, depth)).try_into().map_err(|_| "the particles' pipelines".to_string())?;

        let mut bytes = 0u64;
        let mut buf = |label: &str, size: u64, usage: wgpu::BufferUsages| {
            bytes += size;
            d.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false })
        };
        let vertex = wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST;
        let puffs = buf("puffs", (PUFF_POOL * std::mem::size_of::<PuffInstance>()) as u64, vertex);
        let streaks = buf("streaks", (STREAK_POOL * std::mem::size_of::<StreakInstance>()) as u64, vertex);
        // The scene's, the small picture's and the rear-view mirror's, then the headset's second eye's two.
        let uniform = buf("particles uniform", SECOND_EYE + SLOT * 2, wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST);
        let noise_tex = d.create_texture(&wgpu::TextureDescriptor {
            label: Some("puff noise"),
            size: wgpu::Extent3d { width: NOISE_SIDE, height: NOISE_SIDE, depth_or_array_layers: NOISE_SIDE },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: wgpu::TextureFormat::Rg8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        q.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &noise_tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            &puff_noise_bytes(),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(NOISE_SIDE * 2), rows_per_image: Some(NOISE_SIDE) },
            wgpu::Extent3d { width: NOISE_SIDE, height: NOISE_SIDE, depth_or_array_layers: NOISE_SIDE },
        );
        bytes += (NOISE_SIDE * NOISE_SIDE * NOISE_SIDE * 2) as u64;
        let noise_sampler = d.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("puff noise"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let small_sampler = d.create_sampler(&wgpu::SamplerDescriptor { label: Some("puffs small"), mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() });
        let blank = d
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("particles blank"),
                size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: SMALL,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        Ok(Particles {
            target,
            layout,
            puff_light,
            streak,
            upsize,
            depth_fill,
            puff_heavy,
            puffs,
            streaks,
            uniform,
            noise: noise_tex.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D3), ..Default::default() }),
            noise_sampler,
            small_sampler,
            blank,
            small: None,
            heavy: true,
            puff_count: 0,
            streak_count: 0,
            eye_velocity: [0.0; 3],
            clock: 0.0,
            bytes,
        })
    }

    /// The picture these pipelines draw over.
    pub fn target(&self) -> ParticleTarget {
        self.target
    }

    /// Sends the frame's particles (`pool`, moved on for this frame) to the GPU, for the next `draw`; the way the puffs
    /// are drawn follows how much of the picture they cover (`overIsHeavy`).
    pub fn upload(&mut self, q: &wgpu::Queue, pool: &ParticlePool) {
        let puffs = pool.puff_instances.len().min(PUFF_POOL);
        let streaks = pool.streak_instances.len().min(STREAK_POOL);
        if puffs > 0 {
            q.write_buffer(&self.puffs, 0, bytemuck::cast_slice(&pool.puff_instances[..puffs]));
        }
        if streaks > 0 {
            q.write_buffer(&self.streaks, 0, bytemuck::cast_slice(&pool.streak_instances[..streaks]));
        }
        self.heavy = puffs > 0 && over_is_heavy(self.heavy, pool.cover);
        self.puff_count = puffs as u32;
        self.streak_count = streaks as u32;
        self.eye_velocity = pool.eye_velocity;
        self.clock = pool.clock;
    }

    /// Whether `upload` sent anything to draw.
    pub fn any(&self) -> bool {
        self.puff_count > 0 || self.streak_count > 0
    }

    fn small_at(&mut self, d: &wgpu::Device, size: [u32; 2]) {
        let want = size.map(|v| v.div_ceil(OVER.shrink).max(1));
        if self.small.as_ref().is_some_and(|s| s.size == want) {
            return;
        }
        let tex = |label: &str, format: wgpu::TextureFormat, usage: wgpu::TextureUsages| {
            d.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: want[0], height: want[1], depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
            .create_view(&Default::default())
        };
        self.small = Some(Small {
            size: want,
            color: tex("puffs small", SMALL, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING),
            depth: tex("puffs small depth", DEPTH, wgpu::TextureUsages::RENDER_ATTACHMENT),
        });
    }

    /// Draws the frame's particles over the scene's picture (`view`, its samples resolving into `resolve` at the end,
    /// as the lamps' pass would), on its depth (`depth`, read as a texture too), the scene's picture `size` points.
    /// `view_group` is the world's view bind group. Returns the draws.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        d: &wgpu::Device,
        q: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        (view_m, proj): (Mat4, Mat4),
        size: [u32; 2],
        view: &wgpu::TextureView,
        resolve: Option<&wgpu::TextureView>,
        depth: &wgpu::TextureView,
        view_group: &wgpu::BindGroup,
        timer: Option<&crate::timing::GpuTimer>,
    ) -> u32 {
        let draws = self.draw_view(d, q, encoder, (view_m, proj), size, view, resolve, depth, view_group, timer, 0);
        self.drawn();
        draws
    }

    /// `draw` for one of the headset's eyes (`eye` 0 or 1), each with uniform slots of its own: both eyes draw the
    /// frame's particles, and `drawn` ends the frame after the second.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_eye(
        &mut self,
        d: &wgpu::Device,
        q: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        (view_m, proj): (Mat4, Mat4),
        size: [u32; 2],
        view: &wgpu::TextureView,
        resolve: Option<&wgpu::TextureView>,
        depth: &wgpu::TextureView,
        view_group: &wgpu::BindGroup,
        eye: usize,
    ) -> u32 {
        let base = if eye == 0 { 0 } else { SECOND_EYE };
        self.draw_view(d, q, encoder, (view_m, proj), size, view, resolve, depth, view_group, None, base)
    }

    /// Drawn once: the next frame draws what is uploaded for it.
    pub fn drawn(&mut self) {
        self.puff_count = 0;
        self.streak_count = 0;
    }

    /// One view's particles, its uniforms in the two slots from byte `base`.
    #[allow(clippy::too_many_arguments)]
    fn draw_view(
        &mut self,
        d: &wgpu::Device,
        q: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        (view_m, proj): (Mat4, Mat4),
        size: [u32; 2],
        view: &wgpu::TextureView,
        resolve: Option<&wgpu::TextureView>,
        depth: &wgpu::TextureView,
        view_group: &wgpu::BindGroup,
        timer: Option<&crate::timing::GpuTimer>,
        base: u64,
    ) -> u32 {
        let (puffs, streaks) = (self.puff_count as usize, self.streak_count as usize);
        let heavy = self.heavy && puffs > 0;
        if heavy {
            self.small_at(d, size);
        }
        // The camera's axes in the scene (the inverse view's columns) and the projection.
        let world = view_m.inverse();
        let p = proj;
        let lens = [p.x_axis.x, p.y_axis.y, p.z_axis.z, p.w_axis.z];
        let ev = self.eye_velocity;
        let scene = OverUniform {
            size: [size[0] as f32, size[1] as f32, 1.0, (self.clock % 1000.0) as f32],
            eye_velocity: [ev[0] as f32, ev[1] as f32, ev[2] as f32, size[1] as f32],
            right: world.x_axis.to_array(),
            up: world.y_axis.to_array(),
            back: world.z_axis.to_array(),
            lens,
        };
        let mut slots = [0u8; (SLOT * 2) as usize];
        slots[..std::mem::size_of::<OverUniform>()].copy_from_slice(bytemuck::bytes_of(&scene));
        let small_u = OverUniform { size: [size[0] as f32 / OVER.shrink as f32, size[1] as f32 / OVER.shrink as f32, OVER.shrink as f32, scene.size[3]], ..scene };
        slots[SLOT as usize..SLOT as usize + std::mem::size_of::<OverUniform>()].copy_from_slice(bytemuck::bytes_of(&small_u));
        q.write_buffer(&self.uniform, base, &slots);
        // Two groups: the small picture's pass reads none (it draws into it), the scene's pass reads it.
        let group_with = |small: &wgpu::TextureView| {
            d.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("particles"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &self.uniform, offset: 0, size: wgpu::BufferSize::new(std::mem::size_of::<OverUniform>() as u64) }) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&self.noise) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.noise_sampler) },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(depth) },
                    wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(small) },
                    wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::Sampler(&self.small_sampler) },
                ],
            })
        };
        let small_view = self.small.as_ref().filter(|_| heavy).map(|s| &s.color).unwrap_or(&self.blank);
        let group = group_with(small_view);
        let small_group = heavy.then(|| group_with(&self.blank));
        let mut draws = 0;
        let mut stamp = timer.and_then(|t| t.begin(crate::timing::PARTICLES));
        // The heavy way: the small picture, cleared, its depth the scene's, the puffs into it.
        if heavy {
            let s = self.small.as_ref().expect("made");
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("puffs small"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &s.color,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &s.depth,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }),
                    stencil_ops: None,
                }),
                timestamp_writes: stamp.take(),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, view_group, &[]);
            pass.set_bind_group(1, small_group.as_ref(), &[(base + SLOT) as u32]);
            if !self.target.lens {
                pass.set_pipeline(&self.depth_fill);
                pass.draw(0..3, 0..1);
                draws += 1;
            }
            pass.set_pipeline(&self.puff_heavy);
            pass.set_vertex_buffer(0, self.puffs.slice(..));
            pass.draw(0..6, 0..puffs as u32);
            draws += 1;
        }
        // Over the scene: the streaks, then the puffs (light, or the small picture brought back up).
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("particles"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: resolve,
                ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: if resolve.is_some() { wgpu::StoreOp::Discard } else { wgpu::StoreOp::Store } },
            })],
            // Read only: the same depth is read as a texture in this pass.
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment { view: depth, depth_ops: None, stencil_ops: None }),
            timestamp_writes: stamp.take(),
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_bind_group(0, view_group, &[]);
        pass.set_bind_group(1, &group, &[base as u32]);
        if streaks > 0 {
            pass.set_pipeline(&self.streak);
            pass.set_vertex_buffer(0, self.streaks.slice(..));
            pass.draw(0..6, 0..streaks as u32);
            draws += 1;
        }
        if heavy {
            pass.set_pipeline(&self.upsize);
            pass.draw(0..3, 0..1);
            draws += 1;
        } else if puffs > 0 {
            pass.set_pipeline(&self.puff_light);
            pass.set_vertex_buffer(0, self.puffs.slice(..));
            pass.draw(0..6, 0..puffs as u32);
            draws += 1;
        }
        draws
    }
}

impl Particles {
    /// The frame's particles in the rear-view mirror's picture (race.js `renderMirror` draws the one scene again from the
    /// mirror's camera): the streaks and the puffs the light way over the mirror's world, read only against its depth
    /// (`depth`, readable). Drawn before `draw`, which then draws them for the scene. Returns the draws.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_mirror(&self, d: &wgpu::Device, q: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, (view_m, proj): (Mat4, Mat4), size: [u32; 2], view: &wgpu::TextureView, resolve: Option<&wgpu::TextureView>, depth: &wgpu::TextureView, view_group: &wgpu::BindGroup) -> u32 {
        let (puffs, streaks) = (self.puff_count, self.streak_count);
        if puffs + streaks == 0 {
            return 0;
        }
        let world = view_m.inverse();
        let p = proj;
        let ev = self.eye_velocity;
        let u = OverUniform {
            size: [size[0] as f32, size[1] as f32, 1.0, (self.clock % 1000.0) as f32],
            eye_velocity: [ev[0] as f32, ev[1] as f32, ev[2] as f32, size[1] as f32],
            right: world.x_axis.to_array(),
            up: world.y_axis.to_array(),
            back: world.z_axis.to_array(),
            lens: [p.x_axis.x, p.y_axis.y, p.z_axis.z, p.w_axis.z],
        };
        q.write_buffer(&self.uniform, SLOT * 2, bytemuck::bytes_of(&u));
        let group = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("mirror particles"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &self.uniform, offset: 0, size: wgpu::BufferSize::new(std::mem::size_of::<OverUniform>() as u64) }) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&self.noise) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.noise_sampler) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(depth) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(&self.blank) },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::Sampler(&self.small_sampler) },
            ],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("mirror particles"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: resolve,
                ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: if resolve.is_some() { wgpu::StoreOp::Discard } else { wgpu::StoreOp::Store } },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment { view: depth, depth_ops: None, stencil_ops: None }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_bind_group(0, view_group, &[]);
        pass.set_bind_group(1, &group, &[(SLOT * 2) as u32]);
        let mut draws = 0;
        if streaks > 0 {
            pass.set_pipeline(&self.streak);
            pass.set_vertex_buffer(0, self.streaks.slice(..));
            pass.draw(0..6, 0..streaks);
            draws += 1;
        }
        if puffs > 0 {
            pass.set_pipeline(&self.puff_light);
            pass.set_vertex_buffer(0, self.puffs.slice(..));
            pass.draw(0..6, 0..puffs);
            draws += 1;
        }
        draws
    }
}

/// Gradient index (0 to 15) at every lattice point of a cube that repeats every `period` cells (puff-noise.js
/// `latticeGradients`).
fn lattice_gradients(period: u32, seed: u32) -> Vec<u8> {
    let mut grads = vec![0u8; (period * period * period) as usize];
    for iz in 0..period {
        for iy in 0..period {
            let row = (iz * period + iy) * period;
            for ix in 0..period {
                let mut h = ix.wrapping_mul(0x8da6b343) ^ iy.wrapping_mul(0xd8163841) ^ iz.wrapping_mul(0xcb1ab31f) ^ seed.wrapping_mul(0x27d4eb2d);
                h = (h ^ (h >> 15)).wrapping_mul(0x85ebca6b);
                h ^= h >> 13;
                grads[(row + ix) as usize] = (h & 15) as u8;
            }
        }
    }
    grads
}

/// Gradient noise in a repeating cube, about -1 to 1, at lattice coordinates (`cubeAt`).
fn cube_at(grads: &[u8], period: u32, x: f64, y: f64, z: f64) -> f64 {
    let (bx, by, bz) = (x.floor(), y.floor(), z.floor());
    let (tx, ty, tz) = (x - bx, y - by, z - bz);
    let fade = |t: f64| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let (sx, sy, sz) = (fade(tx), fade(ty), fade(tz));
    let (bx, by, bz) = (bx as u32, by as u32, bz as u32);
    let mut total = 0.0;
    for corner in 0..8u32 {
        let (cx, cy, cz) = (corner & 1, (corner >> 1) & 1, corner >> 2);
        let g = grads[((((bz + cz) % period) * period + ((by + cy) % period)) * period + ((bx + cx) % period)) as usize];
        let (fx, fy, fz) = (cx as f64, cy as f64, cz as f64);
        let u = if g < 8 { tx - fx } else { ty - fy };
        let v = if g < 4 {
            ty - fy
        } else if g == 12 || g == 14 {
            tx - fx
        } else {
            tz - fz
        };
        let dot = (if g & 1 != 0 { -u } else { u }) + (if g & 2 != 0 { -v } else { v });
        total += dot * (if cx == 1 { sx } else { 1.0 - sx }) * (if cy == 1 { sy } else { 1.0 - sy }) * (if cz == 1 { sz } else { 1.0 - sz });
    }
    total
}

/// The puffs' noise, RG bytes, 64 texels a side (`puffNoiseBytes`): red broad (periods 4 and 8), green finer (8, 16).
pub fn puff_noise_bytes() -> Vec<u8> {
    let side = NOISE_SIDE;
    let broad = lattice_gradients(4, 501);
    let mid = lattice_gradients(8, 502);
    let fine = lattice_gradients(8, 511);
    let finer = lattice_gradients(16, 512);
    let byte = |v: f64| ((0.5 + v * 0.55) * 255.0).round().clamp(0.0, 255.0) as u8;
    let mut data = Vec::with_capacity((side * side * side * 2) as usize);
    let s = side as f64;
    for z in 0..side {
        let (z4, z8, z16) = (z as f64 * 4.0 / s, z as f64 * 8.0 / s, z as f64 * 16.0 / s);
        for y in 0..side {
            let (y4, y8, y16) = (y as f64 * 4.0 / s, y as f64 * 8.0 / s, y as f64 * 16.0 / s);
            for x in 0..side {
                let (x4, x8, x16) = (x as f64 * 4.0 / s, x as f64 * 8.0 / s, x as f64 * 16.0 / s);
                data.push(byte(cube_at(&broad, 4, x4, y4, z4) * 0.65 + cube_at(&mid, 8, x8, y8, z8) * 0.35));
                data.push(byte(cube_at(&fine, 8, x8, y8, z8) * 0.6 + cube_at(&finer, 16, x16, y16, z16) * 0.4));
            }
        }
    }
    data
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_puff_noise_is_about_a_half_and_repeats() {
        let n = puff_noise_bytes();
        assert_eq!(n.len(), 64 * 64 * 64 * 2);
        let mean = n.iter().map(|b| *b as f64).sum::<f64>() / n.len() as f64;
        assert!((mean - 127.5).abs() < 12.0, "{mean}");
        assert!(n.iter().any(|b| *b < 80) && n.iter().any(|b| *b > 175));
        // The lattice points are zero: a half there.
        assert_eq!(n[0], 128);
    }
}
