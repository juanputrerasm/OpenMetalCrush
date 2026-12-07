//! 4x4 Evolution's AI life drawn (OpenMTM2 `src/render/evo-life.js` `createEvoLifeScene`; the rules are omc-rules
//! `evo_life`): each bird the level's BIRD.SMF, turned along its flight, its wing frame a blend of the model's frames.
//! three.js blends them as morph targets; here the frames' positions and normals are a storage buffer read by
//! evo_life.wgsl, and every bird is one instance of one draw a part. The world wraps: a bird is drawn at the copy
//! nearest the eye (omc-rules `bird_pose`).

use crate::scene::SceneMesh;
use bytemuck::{Pod, Zeroable};

/// The bird as the renderer takes it: its mesh (as drawn, the world's materials) and each frame's positions and normals
/// in the mesh's vertex order, frame 0 the mesh's own.
#[derive(Debug, Clone, Default)]
pub struct EvoLifeScene {
    pub mesh: SceneMesh,
    pub frames: Vec<Frame>,
    /// How many birds there are (`FLOCKS * BIRDS`).
    pub birds: usize,
}

/// One frame's positions and normals.
type Frame = (Vec<f32>, Vec<f32>);

/// One bird this frame: its matrix (column-major, scene feet) and up to four frames with their weights, as three.js's
/// morph targets blend them (the pterodactyl's spline through four frames: shared/keyframe-spline.js).
#[derive(Debug, Clone, Copy)]
pub struct BirdDraw {
    pub matrix: [f32; 16],
    pub frames: [usize; 4],
    pub weights: [f32; 4],
}

impl BirdDraw {
    /// Between two frames, `t` of the way from the first to the second.
    pub fn between(matrix: [f32; 16], from: usize, to: usize, t: f32) -> BirdDraw {
        BirdDraw { matrix, frames: [from, to, to, to], weights: [1.0 - t, t, 0.0, 0.0] }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct BirdGpu {
    model: [f32; 16],
    frames: [f32; 4],
    weights: [f32; 4],
}

/// A part's draw: its texture array, whether it is drawn from both sides or blended, its run of the track's indices.
#[derive(Debug, Clone, Copy)]
pub struct LifeDraw {
    pub array: usize,
    pub double_sided: bool,
    pub blended: bool,
    /// MRGL_MATERIAL's ADDITIVE (three.js `AdditiveBlending`) and NOZWRITE turning the depth write over
    /// (renderer.rs `PipeKey::additive`, `PipeKey::zflip`).
    pub additive: bool,
    pub zflip: bool,
    pub first_index: u32,
    pub index_count: u32,
    pub base_vertex: i32,
}

pub struct EvoLife {
    /// By (double sided, blended), then the rare keys' (`rare`: ADDITIVE, NOZWRITE), built where a draw has one.
    pipelines: Vec<wgpu::RenderPipeline>,
    rare: std::collections::HashMap<(bool, bool, bool, bool), usize>,
    group: wgpu::BindGroup,
    birds: wgpu::Buffer,
    capacity: usize,
    count: u32,
    frames: usize,
    draws: Vec<LifeDraw>,
    pub bytes: u64,
}

impl EvoLife {
    /// The birds' pipelines (evo_life.wgsl), the frames' buffer and the birds', made with the track. `draws` are the
    /// mesh's parts in the track's buffers (all from one first vertex).
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        d: &wgpu::Device,
        shaders: &mut crate::shader::Shaders,
        view_layout: &wgpu::BindGroupLayout,
        art_layout: &wgpu::BindGroupLayout,
        vertex_layout: wgpu::VertexBufferLayout<'static>,
        target: crate::water::Target,
        defines: &[&'static str],
        scene: &EvoLifeScene,
        draws: Vec<LifeDraw>,
    ) -> Result<EvoLife, String> {
        use wgpu::util::DeviceExt;
        let n = scene.mesh.vertex_count();
        let first = draws.first().map(|dr| dr.base_vertex).ok_or("the bird has no parts")?;
        if n == 0 || scene.frames.is_empty() {
            return Err("the bird has no frames".into());
        }
        let defs: Vec<&'static str> = defines.iter().copied().filter(|d| matches!(*d, "NATURAL_LIGHT" | "VOLUMETRIC" | "RT_SHADOWS")).collect();
        let module = shaders.module(d, crate::shader::EVO_LIFE, &defs)?;
        // Every frame's positions, then every frame's normals, a vec4 a vertex; a frame short of the mesh's vertices
        // takes the mesh's own there.
        let vec4s = |pick: &dyn Fn(&Frame) -> &Vec<f32>, own: &Vec<f32>| -> Vec<[f32; 4]> {
            scene.frames.iter().flat_map(|f| (0..n).map(move |v| (pick(f), v))).map(|(a, v)| {
                let src = if a.len() >= (v + 1) * 3 { a } else { own };
                [src.get(v * 3).copied().unwrap_or(0.0), src.get(v * 3 + 1).copied().unwrap_or(0.0), src.get(v * 3 + 2).copied().unwrap_or(0.0), 0.0]
            }).collect()
        };
        let mut data = vec4s(&|f| &f.0, &scene.mesh.positions);
        data.extend(vec4s(&|f| &f.1, &scene.mesh.normals));
        let frames = d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("evo life frames"), contents: bytemuck::cast_slice(&data), usage: wgpu::BufferUsages::STORAGE });
        let capacity = scene.birds.max(1);
        let birds = d.create_buffer(&wgpu::BufferDescriptor { label: Some("evo life birds"), size: (capacity * std::mem::size_of::<BirdGpu>()) as u64, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let uniform = d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("evo life"), contents: bytemuck::cast_slice(&[first as u32, n as u32, capacity as u32, 0]), usage: wgpu::BufferUsages::UNIFORM });
        let storage = |binding: u32| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::VERTEX, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None }, count: None };
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("evo life"),
            entries: &[storage(0), storage(1), wgpu::BindGroupLayoutEntry { binding: 2, visibility: wgpu::ShaderStages::VERTEX, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }, count: None }],
        });
        let group = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("evo life"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: frames.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: birds.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: uniform.as_entire_binding() },
            ],
        });
        let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("evo life"), bind_group_layouts: &[Some(view_layout), Some(art_layout), Some(&layout)], immediate_size: 0 });
        let vb = [Some(vertex_layout)];
        let make = |double_sided: bool, blended: bool, additive: bool, zflip: bool| {
            d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("evo life"),
                layout: Some(&pl),
                vertex: wgpu::VertexState { module: &module, entry_point: Some("vs_main"), compilation_options: Default::default(), buffers: &vb },
                primitive: wgpu::PrimitiveState { front_face: wgpu::FrontFace::Ccw, cull_mode: if double_sided { None } else { Some(wgpu::Face::Back) }, ..Default::default() },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(blended == zflip),
                    depth_compare: Some(if blended { wgpu::CompareFunction::LessEqual } else { wgpu::CompareFunction::Less }),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState { count: target.samples, ..Default::default() },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("fs_main"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format: target.format, blend: if additive { Some(crate::renderer::ADDITIVE) } else { blended.then_some(wgpu::BlendState::ALPHA_BLENDING) }, write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview_mask: None,
                cache: crate::pipeline_cache::get(d),
            })
        };
        let mut pipelines = vec![make(false, false, false, false), make(false, true, false, false), make(true, false, false, false), make(true, true, false, false)];
        let mut rare = std::collections::HashMap::new();
        for dr in draws.iter().filter(|dr| dr.additive || dr.zflip) {
            let k = (dr.double_sided, dr.blended, dr.additive, dr.zflip);
            rare.entry(k).or_insert_with(|| {
                pipelines.push(make(k.0, k.1, k.2, k.3));
                pipelines.len() - 1
            });
        }
        let bytes = (data.len() * 16 + capacity * std::mem::size_of::<BirdGpu>() + 16) as u64;
        Ok(EvoLife { pipelines, rare, group, birds, capacity, count: 0, frames: scene.frames.len(), draws, bytes })
    }

    /// The frame's birds (render/evo-life.js `update`).
    pub fn frame(&mut self, q: &wgpu::Queue, birds: &[BirdDraw]) {
        let last = self.frames.max(1) - 1;
        let gpu: Vec<BirdGpu> = birds.iter().take(self.capacity).map(|b| BirdGpu { model: b.matrix, frames: b.frames.map(|f| f.min(last) as f32), weights: b.weights }).collect();
        if !gpu.is_empty() {
            q.write_buffer(&self.birds, 0, bytemuck::cast_slice(&gpu));
        }
        self.count = gpu.len() as u32;
    }

    /// The birds, in the world's pass. `vertices` and `indices` the track's, `arrays` its texture groups.
    pub fn draw(&self, pass: &mut wgpu::RenderPass, group0: &wgpu::BindGroup, arrays: &[wgpu::BindGroup], vertices: &wgpu::Buffer, indices: &wgpu::Buffer) -> (u32, u64) {
        if self.count == 0 {
            return (0, 0);
        }
        let (mut calls, mut tris) = (0u32, 0u64);
        pass.set_bind_group(0, group0, &[]);
        pass.set_bind_group(2, &self.group, &[]);
        pass.set_vertex_buffer(0, vertices.slice(..));
        pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
        for blended in [false, true] {
            for dr in self.draws.iter().filter(|d| d.blended == blended) {
                let p = (dr.additive || dr.zflip).then(|| self.rare.get(&(dr.double_sided, dr.blended, dr.additive, dr.zflip)).copied()).flatten();
                pass.set_pipeline(&self.pipelines[p.unwrap_or(dr.double_sided as usize * 2 + dr.blended as usize)]);
                pass.set_bind_group(1, &arrays[dr.array], &[]);
                pass.draw_indexed(dr.first_index..dr.first_index + dr.index_count, dr.base_vertex, 0..self.count);
                calls += 1;
                tris += (dr.index_count / 3) as u64 * self.count as u64;
            }
        }
        (calls, tris)
    }
}
