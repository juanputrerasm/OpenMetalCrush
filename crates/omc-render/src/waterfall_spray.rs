//! Community Patch 4 beta 0.53 hotfix 3's waterfall droplets (OpenMTM2 `src/render/waterfall-spray.js`
//! `createWaterfallSpray`; docs/CP4_EXE_ANALYSIS.md 16.5; Options' "Waterfall droplets"): where each fall lands, the
//! bursts OpenPhotex's emitter throws (`step_fall_droplets`: per landing stream, near the player, out of a shared bank)
//! drawn as the renderer DLL's spray draws them (waterfall_spray.wgsl). One instanced draw: every burst a record of a
//! ring, its 83 sprites worked out in the vertex shader from the record and the clock. After the falls, before the fog
//! volumes.

use bytemuck::{Pod, Zeroable};
use openphotex_sim::cp4::fall_droplets::{create_fall_droplets, step_fall_droplets, FallDropletState, FallDropletStep, FallSpray};
use openphotex_sim::cp4::falls::BuiltFall;
use wgpu::util::DeviceExt;

/// Records kept: the emitter banks at most 500 bursts a second and a burst is drawn for 2.4 s.
const RING: usize = 1200;
const SPRITES: u32 = (FallSpray::DROPS + FallSpray::BLOBS) as u32;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
struct Burst {
    pos: [f32; 4],
    vel: [f32; 4],
    more: [f32; 4],
    seed: u32,
    _pad: [u32; 3],
}

pub struct WaterfallSpray {
    pipeline: wgpu::RenderPipeline,
    corners: wgpu::Buffer,
    indices: wgpu::Buffer,
    ring: wgpu::Buffer,
    uniform: wgpu::Buffer,
    group: wgpu::BindGroup,
    falls: Vec<BuiltFall>,
    state: FallDropletState,
    clock: f64,
    next: usize,
    written: usize,
    last_burst: f64,
    pub bytes: u64,
}

impl WaterfallSpray {
    /// The droplets of a track's falls (cp4-falls.js `droplets`), None without any.
    pub fn new(d: &wgpu::Device, shaders: &mut crate::shader::Shaders, falls: Vec<BuiltFall>, view_layout: &wgpu::BindGroupLayout, target: crate::water::Target, defines: &[&'static str]) -> Result<Option<WaterfallSpray>, String> {
        if falls.is_empty() {
            return Ok(None);
        }
        // The 83 sprites' quads: per vertex the corner and the sprite's index.
        let mut corners: Vec<f32> = Vec::with_capacity(SPRITES as usize * 12);
        let mut index: Vec<u32> = Vec::with_capacity(SPRITES as usize * 6);
        for s in 0..SPRITES {
            for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                corners.extend_from_slice(&[x, y, s as f32]);
            }
            let b = s * 4;
            index.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
        }
        let corners = d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("waterfall spray"), contents: bytemuck::cast_slice(&corners), usage: wgpu::BufferUsages::VERTEX });
        let indices = d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("waterfall spray"), contents: bytemuck::cast_slice(&index), usage: wgpu::BufferUsages::INDEX });
        let empty = vec![Burst { pos: [-1e9, -1e9, -1e9, -1e9], ..Default::default() }; RING];
        let ring = d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("waterfall spray ring"), contents: bytemuck::cast_slice(&empty), usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST });
        let uniform = d.create_buffer(&wgpu::BufferDescriptor { label: Some("waterfall spray"), size: 16, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("waterfall spray"),
            entries: &[wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }, count: None }],
        });
        let group = d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("waterfall spray"), layout: &layout, entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() }] });
        let module = shaders.module(d, crate::shader::WATERFALL_SPRAY, defines)?;
        let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("waterfall spray"), bind_group_layouts: &[Some(view_layout), Some(&layout)], immediate_size: 0 });
        let vb = [
            Some(wgpu::VertexBufferLayout { array_stride: 12, step_mode: wgpu::VertexStepMode::Vertex, attributes: &wgpu::vertex_attr_array![0 => Float32x3] }),
            Some(wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<Burst>() as u64, step_mode: wgpu::VertexStepMode::Instance, attributes: &wgpu::vertex_attr_array![1 => Float32x4, 2 => Float32x4, 3 => Float32x4, 4 => Uint32] }),
        ];
        let pipeline = crate::water::sheet_pipeline(d, &pl, &module, "waterfall spray", "vs_main", "fs_main", false, &vb, target);
        let state = create_fall_droplets(&falls);
        Ok(Some(WaterfallSpray {
            pipeline,
            corners,
            indices,
            ring,
            uniform,
            group,
            falls,
            state,
            clock: 0.0,
            next: 0,
            written: 0,
            last_burst: f64::NEG_INFINITY,
            bytes: (RING * std::mem::size_of::<Burst>()) as u64,
        }))
    }

    /// Once a frame (`update`): `dt` the frame's seconds (0 while paused), `eye` the player's view (game feet), the
    /// weather (Snow stops a FREEZE fall's), `ambient` the scene's ambient light, 0 to 1.
    pub fn frame(&mut self, q: &wgpu::Queue, dt: f64, eye: [f64; 3], weather: i32, ambient: f32) {
        self.clock += dt;
        let bursts = if dt > 0.0 {
            step_fall_droplets(&mut self.state, &self.falls, &FallDropletStep { dt, player: [eye[0], eye[2]], enabled: true, weather: u32::try_from(weather).ok(), droplets_pct: None })
        } else {
            Vec::new()
        };
        for b in &bursts {
            let i = self.next;
            self.next = (self.next + 1) % RING;
            self.written = (self.written + 1).min(RING);
            // Game feet to the scene's (z mirrored).
            let r = Burst {
                pos: [b.position[0] as f32, b.position[1] as f32, -b.position[2] as f32, self.clock as f32],
                vel: [b.velocity[0] as f32, b.velocity[1] as f32, -b.velocity[2] as f32, b.intensity as f32],
                more: [b.water_y as f32, b.half_width as f32, b.size_scale as f32, 0.0],
                seed: b.seed,
                _pad: [0; 3],
            };
            q.write_buffer(&self.ring, (i * std::mem::size_of::<Burst>()) as u64, bytemuck::bytes_of(&r));
        }
        if !bursts.is_empty() {
            self.last_burst = self.clock;
        }
        q.write_buffer(&self.uniform, 0, bytemuck::cast_slice(&[self.clock as f32, ambient.clamp(0.0, 1.0), 0.0, 0.0]));
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass, group0: &wgpu::BindGroup) -> (u32, u64) {
        if self.written == 0 || self.clock - self.last_burst >= FallSpray::RETENTION_SEC + 0.1 {
            return (0, 0);
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, group0, &[]);
        pass.set_bind_group(1, &self.group, &[]);
        pass.set_vertex_buffer(0, self.corners.slice(..));
        pass.set_vertex_buffer(1, self.ring.slice(..));
        pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..SPRITES * 6, 0, 0..self.written as u32);
        (1, (SPRITES * 2) as u64 * self.written as u64)
    }
}
