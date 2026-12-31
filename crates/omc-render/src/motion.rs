//! Per-object motion vector pass for TAA and TAAU (`motion.wgsl`): renders only dynamic geometry (trucks,
//! wheels, axles, dented bodies, moved level objects, 3D cockpit, helicopters) into an `Rgba16Float`
//! velocity and depth texture, matching visible pixels against `scene_depth`. Static geometry leaves the
//! sentinel `(256.0, 256.0)` so `taa.wgsl` falls back to exact camera-depth reprojection.

use crate::post::HDR;
use crate::shader::{Shaders, MOTION};
use bytemuck::{Pod, Zeroable};
use glam::Mat4;
use std::collections::HashMap;

/// Sentinel value cleared into the `Rgba16Float` velocity buffer for static pixels.
pub const STATIC_SENTINEL: f64 = 256.0;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct MotionUniform {
    drawn_view_proj: [f32; 16],
    curr_view_proj: [f32; 16],
    prev_view_proj: [f32; 16],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct MotionInstance {
    curr_model: [f32; 16],
    prev_model: [f32; 16],
    // Cockpit: both model fields already contain unjittered local-to-clip transforms.
    drawn_clip: [f32; 16],
    clip_space: [u32; 4],
}

/// One indexed draw call for the motion pass, referencing a geometry slice and an instance slot.
#[derive(Clone, Copy)]
pub struct MotionDraw {
    pub index_start: u32,
    pub index_count: u32,
    pub base_vertex: i32,
    pub instance: u32,
}

/// Stable keys for previous-frame matrix lookup.
pub fn truck_part_key(truck: usize, part: u32) -> u64 {
    (1u64 << 48) | ((truck as u64) << 16) | (part as u64)
}

pub fn moved_object_key(sit_index: i64) -> u64 {
    (2u64 << 48) | (sit_index as u32 as u64)
}

pub fn cockpit_part_key(part: u32) -> u64 {
    (3u64 << 48) | (part as u64)
}

pub fn heli_part_key(flight: usize, part: u32) -> u64 {
    (4u64 << 48) | ((flight as u64) << 16) | (part as u64)
}

/// Tracks previous-frame model transforms of dynamic objects across frames.
#[derive(Default)]
pub struct MotionHistory {
    prev: HashMap<u64, Mat4>,
    next: HashMap<u64, Mat4>,
}

impl MotionHistory {
    pub fn reset(&mut self) {
        self.prev.clear();
        self.next.clear();
    }

    /// Records `curr` for `key` and returns the previous frame's model matrix (or `curr` on first sight).
    pub fn record(&mut self, key: u64, curr: Mat4) -> Mat4 {
        self.next.insert(key, curr);
        self.prev.get(&key).copied().unwrap_or(curr)
    }

    /// Advances history after all dynamic objects for this frame have been recorded.
    pub fn finish_frame(&mut self) {
        std::mem::swap(&mut self.prev, &mut self.next);
        self.next.clear();
    }
}

/// GPU pipeline and buffers for the dynamic motion vector pass.
pub struct MotionPass {
    pub depth_ms: bool,
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    instances: wgpu::Buffer,
    capacity: usize,
    pub history: MotionHistory,
    staged: Vec<MotionInstance>,
}

impl MotionPass {
    /// Creates the motion pipeline using the same vertex buffer stride as `world.wgsl`.
    pub fn new(d: &wgpu::Device, shaders: &mut Shaders, vertex_stride: u64, depth_ms: bool) -> Result<MotionPass, String> {
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("motion"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Depth, view_dimension: wgpu::TextureViewDimension::D2, multisampled: depth_ms },
                    count: None,
                },
            ],
        });
        let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("motion"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let module = shaders.module(d, MOTION, if depth_ms { &["DEPTH_MS"] } else { &[] })?;
        let attrs = [wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x3, offset: 0, shader_location: 0 }];
        let vb = wgpu::VertexBufferLayout { array_stride: vertex_stride, step_mode: wgpu::VertexStepMode::Vertex, attributes: &attrs };
        let targets = [Some(wgpu::ColorTargetState { format: HDR, blend: None, write_mask: wgpu::ColorWrites::ALL })];
        let pipeline = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("motion"),
            layout: Some(&pl),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs_main"), compilation_options: Default::default(), buffers: &[Some(vb)] },
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, front_face: wgpu::FrontFace::Ccw, cull_mode: None, ..Default::default() },
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some("fs_main"), compilation_options: Default::default(), targets: &targets }),
            multiview_mask: None,
            cache: crate::pipeline_cache::get(d),
        });
        let uniform = d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("motion uniform"),
            size: std::mem::size_of::<MotionUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let capacity = 256;
        let instances = d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("motion instances"),
            size: (capacity * std::mem::size_of::<MotionInstance>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Ok(MotionPass { depth_ms, layout, pipeline, uniform, instances, capacity, history: MotionHistory::default(), staged: Vec::with_capacity(128) })
    }

    pub fn begin_frame(&mut self) {
        self.staged.clear();
    }

    /// Pushes one dynamic instance and returns its slot index for `MotionDraw`.
    pub fn push_instance(&mut self, key: u64, curr_model: Mat4) -> u32 {
        let prev_model = self.history.record(key, curr_model);
        let slot = self.staged.len() as u32;
        self.staged.push(MotionInstance { curr_model: curr_model.to_cols_array(),
            prev_model: prev_model.to_cols_array(), drawn_clip: [0.0; 16], clip_space: [0; 4] });
        slot
    }

    /// Match the cockpit's stable projection exactly, with the preceding frame's unjittered
    /// local-to-clip matrix for reprojection. The keys are separate from the world's models.
    pub fn push_clip_instance(&mut self, key: u64, drawn_clip: Mat4, curr_clip: Mat4) -> u32 {
        let prev_clip = self.history.record(key, curr_clip);
        let slot = self.staged.len() as u32;
        self.staged.push(MotionInstance { curr_model: curr_clip.to_cols_array(),
            prev_model: prev_clip.to_cols_array(), drawn_clip: drawn_clip.to_cols_array(), clip_space: [1, 0, 0, 0] });
        slot
    }

    /// Runs the dynamic motion vector pass into `target` (`Rgba16Float`), reading `scene_depth`.
    #[allow(clippy::too_many_arguments)]
    pub fn run(
        &mut self,
        d: &wgpu::Device,
        q: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        scene_depth: &wgpu::TextureView,
        drawn_view_proj: Mat4,
        curr_view_proj: Mat4,
        prev_view_proj: Mat4,
        track_vb: &wgpu::Buffer,
        track_ib: &wgpu::Buffer,
        track_draws: &[MotionDraw],
        dented_draws: &[(&wgpu::Buffer, u32, u32, u32)],
    ) -> u32 {
        self.history.finish_frame();
        if self.staged.len() > self.capacity {
            self.capacity = self.staged.len().next_power_of_two();
            self.instances = d.create_buffer(&wgpu::BufferDescriptor {
                label: Some("motion instances"),
                size: (self.capacity * std::mem::size_of::<MotionInstance>()) as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        let u = MotionUniform {
            drawn_view_proj: drawn_view_proj.to_cols_array(),
            curr_view_proj: curr_view_proj.to_cols_array(),
            prev_view_proj: prev_view_proj.to_cols_array(),
        };
        q.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&u));
        if !self.staged.is_empty() {
            q.write_buffer(&self.instances, 0, bytemuck::cast_slice(&self.staged));
        }

        let clear = wgpu::Color { r: STATIC_SENTINEL, g: STATIC_SENTINEL, b: 0.0, a: 0.0 };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("motion vectors"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(clear), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        if self.staged.is_empty() || (track_draws.is_empty() && dented_draws.is_empty()) {
            return 0;
        }
        let bg = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("motion"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: self.instances.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(scene_depth) },
            ],
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &bg, &[]);
        pass.set_index_buffer(track_ib.slice(..), wgpu::IndexFormat::Uint32);
        let mut draw_calls = 0u32;
        if !track_draws.is_empty() {
            pass.set_vertex_buffer(0, track_vb.slice(..));
            for dr in track_draws {
                pass.draw_indexed(dr.index_start..dr.index_start + dr.index_count, dr.base_vertex, dr.instance..dr.instance + 1);
                draw_calls += 1;
            }
        }
        for &(vb, first_index, count, instance) in dented_draws {
            pass.set_vertex_buffer(0, vb.slice(..));
            pass.draw_indexed(first_index..first_index + count, 0, instance..instance + 1);
            draw_calls += 1;
        }
        draw_calls
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    #[test]
    fn history_returns_current_on_first_frame_and_previous_after() {
        let mut h = MotionHistory::default();
        let k = truck_part_key(0, 1);
        let m0 = Mat4::from_translation(Vec3::new(10.0, 0.0, 0.0));
        let m1 = Mat4::from_translation(Vec3::new(15.0, 0.0, 0.0));
        assert_eq!(h.record(k, m0), m0);
        h.finish_frame();
        assert_eq!(h.record(k, m1), m0);
        h.finish_frame();
        assert_eq!(h.record(k, m1), m1);
    }

    #[test]
    fn keys_do_not_collide_across_categories() {
        let a = truck_part_key(0, 0);
        let b = moved_object_key(0);
        let c = cockpit_part_key(0);
        let d = heli_part_key(0, 0);
        assert_ne!(a, b);
        assert_ne!(a, c);
        assert_ne!(a, d);
        assert_ne!(b, c);
        assert_ne!(b, d);
        assert_ne!(c, d);
    }
}
