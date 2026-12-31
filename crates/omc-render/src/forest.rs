//! 4x4 Evolution's trees (OpenMTM2 `src/render/track-scene.js` `createForest`, `placeForest`;
//! docs/EVO2_EXE_ANALYSIS.md 2.2): thousands of them, one instanced draw a model part and chunk of 1024 ft, holding the
//! original world's trees only. Each frame a chunk is moved to the copy of the world nearest the eye, so every tree is
//! drawn once. A tree with a card (the build's `far`) is drawn as its model in the chunks whose nearest edge is within
//! 512 ft of the eye (64 ft more to turn back, so a chunk at the edge does not flip back and forth) and as its card,
//! turned to the camera, in the rest: a forest of models is millions of triangles, nearly all of them far off. Drawn
//! after the ground, which hides most of a forest from most places (`FOREST_ORDER`).
//!
//! The instances are the track's own (renderer.rs puts them in its instance buffer, `info.y` the chunk); the pipelines
//! are world.wgsl's with `VEG_FADE` over a band that shows everything, so the chunks' shifts reach the shader as the
//! vegetation's do (vegetation.rs), and nothing is faded.

use crate::scene::SceneMesh;

/// The side of a forest chunk, feet (`FOREST_CHUNK_FT`).
pub const FOREST_CHUNK_FT: f32 = 1024.0;
/// How near the eye a chunk's nearest edge is when its trees are drawn as models, feet (`FOREST_MODEL_FT`), and the
/// play that keeps one at the edge from flipping (`FOREST_LOD_PLAY_FT`).
pub const FOREST_MODEL_FT: f32 = 512.0;
pub const FOREST_LOD_PLAY_FT: f32 = 64.0;
/// A band's open end (vegetation.rs `FAR`).
const FAR: f32 = 1e9;

/// Which of a carded tree's two a chunk's instances are (`lod`): none for a tree without a card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ForestLod {
    #[default]
    Always,
    Model,
    Card,
}

/// One model of the forest: its mesh, and whether it is a card (turned to the camera).
#[derive(Debug, Clone, Default)]
pub struct ForestModel {
    pub mesh: SceneMesh,
    pub card: bool,
}

/// One chunk of one model: its instances' matrices (column-major, scene feet) and its middle (scene x, z).
#[derive(Debug, Clone, Default)]
pub struct ForestChunk {
    pub model: usize,
    pub lod: ForestLod,
    pub centre: [f32; 2],
    pub matrices: Vec<[f32; 16]>,
    /// Each instance's tree (the build's number), where it is one that leans when touched.
    pub trees: Vec<Option<usize>>,
}

/// A track's forest as the renderer takes it.
#[derive(Debug, Clone, Default)]
pub struct ForestScene {
    pub models: Vec<ForestModel>,
    pub chunks: Vec<ForestChunk>,
    pub world_ft: f32,
    pub wraps: bool,
    /// Each chunk by its model, lod and key, while the trees are added.
    index: std::collections::HashMap<(usize, ForestLod, [i64; 2]), usize>,
}

impl ForestScene {
    pub fn new(world_ft: f32, wraps: bool) -> ForestScene {
        ForestScene { world_ft, wraps, ..Default::default() }
    }

    /// A tree, by chunk and model (`createForest`'s `add`): `model` (an index into `models`) and `matrix` the tree's,
    /// `card` its far card's model and matrix, `tree` its number where a touch leans it.
    pub fn add(&mut self, model: usize, matrix: [f32; 16], card: Option<(usize, [f32; 16])>, tree: Option<usize>) {
        let key = [(matrix[12] / FOREST_CHUNK_FT).floor(), (-matrix[14] / FOREST_CHUNK_FT).floor()];
        let centre = [(key[0] + 0.5) * FOREST_CHUNK_FT, -(key[1] + 0.5) * FOREST_CHUNK_FT];
        let (chunks, index) = (&mut self.chunks, &mut self.index);
        let mut put = |model: usize, lod: ForestLod, matrix: [f32; 16]| {
            let k = *index.entry((model, lod, key.map(|v| v as i64))).or_insert_with(|| {
                chunks.push(ForestChunk { model, lod, centre, ..Default::default() });
                chunks.len() - 1
            });
            chunks[k].matrices.push(matrix);
            chunks[k].trees.push(tree);
        };
        match card {
            Some((c, m)) => {
                put(model, ForestLod::Model, matrix);
                put(c, ForestLod::Card, m);
            }
            None => put(model, ForestLod::Always, matrix),
        }
    }
}

/// A model part's draw: its texture array, whether it is drawn from both sides or blended, its run of the track's
/// indices.
#[derive(Debug, Clone, Copy)]
pub struct ForestDraw {
    pub array: usize,
    pub double_sided: bool,
    pub blended: bool,
    /// A cut-out drawn with alpha to coverage (renderer.rs `PipeKey::coverage`: Natural light's clean edges under MSAA).
    pub coverage: bool,
    /// MRGL_MATERIAL's ADDITIVE (three.js `AdditiveBlending`) and NOZWRITE turning the depth write over
    /// (renderer.rs `PipeKey::additive`, `PipeKey::zflip`).
    pub additive: bool,
    pub zflip: bool,
    pub first_index: u32,
    pub index_count: u32,
    pub base_vertex: i32,
}

/// A chunk as loaded: its model, lod, middle and its instances in the track's instance buffer.
#[derive(Debug, Clone, Copy)]
pub struct ForestRun {
    pub model: usize,
    pub lod: ForestLod,
    pub centre: [f32; 2],
    pub first_instance: u32,
    pub count: u32,
}

/// Where each tree that leans is drawn as its model: its instance.
pub fn tree_slots(scene: &ForestScene, runs: &[ForestRun]) -> std::collections::HashMap<usize, u32> {
    let mut out = std::collections::HashMap::new();
    for (c, run) in scene.chunks.iter().zip(runs).filter(|(c, _)| c.lod != ForestLod::Card) {
        for (i, tree) in c.trees.iter().enumerate() {
            if let Some(t) = tree {
                out.insert(*t, run.first_instance + i as u32);
            }
        }
    }
    out
}

/// The chunks' instances (`push(matrix, facing, chunk)`, in order from instance `first`), and the runs they make.
pub fn chunk_runs(scene: &ForestScene, first: u32, push: &mut dyn FnMut([f32; 16], bool, u32)) -> Vec<ForestRun> {
    let mut next = first;
    scene
        .chunks
        .iter()
        .enumerate()
        .map(|(k, c)| {
            let card = scene.models.get(c.model).is_some_and(|m| m.card);
            for m in &c.matrices {
                push(*m, card, k as u32);
            }
            let run = ForestRun { model: c.model, lod: c.lod, centre: c.centre, first_instance: next, count: c.matrices.len() as u32 };
            next += run.count;
            run
        })
        .collect()
}

/// Whether a chunk is drawn (`placeForest`): `edge` how far its nearest edge is from the eye, `was_near` whether it
/// was near last frame, `model_ft` the distance within which it is models (Options, `FOREST_MODEL_FT` by default).
/// Returns (drawn, near).
pub fn chunk_shown(lod: ForestLod, edge: f32, was_near: bool, model_ft: f32) -> (bool, bool) {
    let near = edge < model_ft + if was_near { FOREST_LOD_PLAY_FT } else { 0.0 };
    match lod {
        ForestLod::Always => (true, near),
        ForestLod::Model => (near, near),
        ForestLod::Card => (!near, near),
    }
}

pub struct Forest {
    /// By (double sided, blended).
    /// By `pipe`: double sided, blended, then with alpha to coverage where the set has it.
    pipelines: Vec<wgpu::RenderPipeline>,
    /// How many of `pipelines` are the common ones (`pipe`); the rare keys' follow (`rare`).
    base: usize,
    rare: std::collections::HashMap<(bool, bool, bool, bool, bool), usize>,
    /// The solid ones as the ray-traced sun's pass draws them before the world (sun_pass.rs), where it does.
    sun: crate::sun_pass::PlantPipelines,
    group: wgpu::BindGroup,
    shifts: wgpu::Buffer,
    /// Each model's draws.
    draws: Vec<Vec<ForestDraw>>,
    runs: Vec<ForestRun>,
    /// `tree_slots`.
    trees: std::collections::HashMap<usize, u32>,
    /// Each chunk's shift now (scene x, z), whether it is drawn, and whether it was near.
    now: Vec<([f32; 2], bool, bool)>,
    world_ft: f32,
    wraps: bool,
    pub bytes: u64,
}

/// `blockShift`: the whole worlds from (x, z) to the copy nearest the camera.
fn block_shift(x: f32, z: f32, cx: f32, cz: f32, world_ft: f32) -> [f32; 2] {
    let r = |v: f32| (v + 0.5).floor();
    [r((cx - x) / world_ft) * world_ft, r((cz - z) / world_ft) * world_ft]
}

impl Forest {
    /// The forest's pipelines (world.wgsl with `VEG_FADE`, drawn once, not in the world's copies) and its group.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        d: &wgpu::Device,
        shaders: &mut crate::shader::Shaders,
        view_layout: &wgpu::BindGroupLayout,
        art_layout: &wgpu::BindGroupLayout,
        vertex_layout: wgpu::VertexBufferLayout<'static>,
        target: crate::water::Target,
        defines: &[&'static str],
        scene: &ForestScene,
        draws: Vec<Vec<ForestDraw>>,
        runs: Vec<ForestRun>,
    ) -> Result<Forest, String> {
        use wgpu::util::DeviceExt;
        // Glossy paint is the trucks' alone (renderer.rs `build_world_set_with`).
        let defs: Vec<&'static str> = defines.iter().copied().filter(|d| *d != "GLOSS").chain(["VEG_FADE"]).collect();
        let module = shaders.module(d, crate::shader::WORLD, &defs)?;
        // Natural light's clean edges on the models' cut-outs (track-scene.js `createModelLibrary` `cleanEdges`): world.wgsl's
        // CLEAN_EDGES variant for the draws with coverage, spread over the samples under MSAA.
        let clean_edges = defines.contains(&"NATURAL_LIGHT");
        let clean = if clean_edges { Some(shaders.module(d, crate::shader::WORLD, &defs.iter().copied().chain(["CLEAN_EDGES"]).collect::<Vec<_>>())?) } else { None };
        // Where the ray-traced sun has a pass of its own, the solid parts read it, and are drawn before the world for it.
        let rays = crate::sun_pass::PlantShaders::new(d, shaders, defines, &defs, clean_edges)?;
        let storage = |binding: u32| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::VERTEX, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None }, count: None };
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("forest"), entries: &[storage(0), storage(1)] });
        // One band, open at both ends: every instance shown whole.
        let bands = d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("forest band"), contents: bytemuck::cast_slice(&[[0.0f32, 0.0, FAR, FAR]]), usage: wgpu::BufferUsages::STORAGE });
        let shifts = d.create_buffer(&wgpu::BufferDescriptor { label: Some("forest shifts"), size: (runs.len().max(1) * 16) as u64, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let group = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("forest"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: bands.as_entire_binding() }, wgpu::BindGroupEntry { binding: 1, resource: shifts.as_entire_binding() }],
        });
        let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("forest"), bind_group_layouts: &[Some(view_layout), Some(art_layout), Some(&layout)], immediate_size: 0 });
        let vb = [Some(vertex_layout.clone())];
        let make = |double_sided: bool, blended: bool, coverage: bool, additive: bool, zflip: bool| {
            let module = rays.lit(coverage).filter(|_| !blended && !additive && !zflip).unwrap_or(if coverage { clean.as_ref().unwrap_or(&module) } else { &module });
            d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("forest"),
                layout: Some(&pl),
                vertex: wgpu::VertexState { module, entry_point: Some("vs_main"), compilation_options: Default::default(), buffers: &vb },
                primitive: wgpu::PrimitiveState { front_face: wgpu::FrontFace::Ccw, cull_mode: if double_sided { None } else { Some(wgpu::Face::Back) }, ..Default::default() },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(blended == zflip),
                    depth_compare: Some(if blended { wgpu::CompareFunction::LessEqual } else { wgpu::CompareFunction::Less }),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState { count: target.samples, alpha_to_coverage_enabled: coverage && target.samples > 1, ..Default::default() },
                fragment: Some(wgpu::FragmentState {
                    module,
                    entry_point: Some("fs_main"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format: target.format, blend: if additive { Some(crate::renderer::ADDITIVE) } else { blended.then_some(wgpu::BlendState::ALPHA_BLENDING) }, write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview_mask: None,
                cache: crate::pipeline_cache::get(d),
            })
        };
        // With Natural light, the same four for the clean-edged cut-outs.
        let pipelines: Vec<wgpu::RenderPipeline> = [false, true]
            .into_iter()
            .filter(|&c| !c || clean_edges)
            .flat_map(|c| [(false, false), (false, true), (true, false), (true, true)].map(|(s, b)| (s, b, c)))
            .map(|(s, b, c)| make(s, b, c, false, false))
            .collect();
        let sun = rays.pipelines(d, "forest, the sun's rays", &pl, vertex_layout);
        // The rare keys the draws take (ADDITIVE, NOZWRITE), after the common ones, built only where a draw has one.
        let base = pipelines.len();
        let mut pipelines = pipelines;
        let mut rare = std::collections::HashMap::new();
        for dr in draws.iter().flatten().filter(|dr| dr.additive || dr.zflip) {
            let k = (dr.double_sided, dr.blended, dr.coverage && clean_edges, dr.additive, dr.zflip);
            rare.entry(k).or_insert_with(|| {
                pipelines.push(make(k.0, k.1, k.2, k.3, k.4));
                pipelines.len() - 1
            });
        }
        let n = runs.len();
        Ok(Forest {
            trees: tree_slots(scene, &runs),
            pipelines,
            sun,
            base,
            rare,
            group,
            shifts,
            draws,
            runs,
            now: vec![([f32::NAN; 2], false, false); n],
            world_ft: if scene.world_ft > 0.0 { scene.world_ft } else { 8192.0 },
            wraps: scene.wraps,
            bytes: (n * 16 + 16) as u64,
        })
    }

    /// Once a frame (`placeForest`): each chunk at the copy of the world nearest the eye (scene feet), as its models or
    /// its cards by how near it is. Whether anything moved or turned on or off.
    pub fn frame(&mut self, q: &wgpu::Queue, eye: [f32; 3], model_ft: f32) -> bool {
        let (ex, ez) = (eye[0], eye[2]);
        let half = FOREST_CHUNK_FT / 2.0;
        let mut moved = false;
        for (k, c) in self.runs.iter().enumerate() {
            let [x, z] = c.centre;
            let shift = if self.wraps { block_shift(x, z, ex, ez, self.world_ft) } else { [0.0, 0.0] };
            let edge = ((x + shift[0] - ex).abs() - half).max(0.0).hypot(((z + shift[1] - ez).abs() - half).max(0.0));
            let (was, shown, was_near) = self.now[k];
            let (visible, near) = chunk_shown(c.lod, edge, was_near, model_ft);
            if was != shift {
                q.write_buffer(&self.shifts, k as u64 * 16, bytemuck::cast_slice(&[shift[0], shift[1], 0.0, 0.0]));
                moved = true;
            }
            moved |= shown != visible;
            self.now[k] = (shift, visible, near);
        }
        moved
    }

    /// Where tree `n` is drawn as its model: its instance.
    pub fn tree(&self, n: usize) -> Option<u32> {
        self.trees.get(&n).copied()
    }

    /// Run `k`'s shift now (scene x, z), as `frame` left it (the rays' scene, rt.rs).
    pub fn run_shift(&self, k: usize) -> Option<[f32; 2]> {
        self.now.get(k).map(|n| n.0)
    }

    /// The chunks drawn this frame, after the ground. `vertices` and `indices` the track's, `arrays` its texture groups.
    pub fn draw(&self, pass: &mut wgpu::RenderPass, group0: &wgpu::BindGroup, arrays: &[wgpu::BindGroup], vertices: &wgpu::Buffer, indices: &wgpu::Buffer, sun: bool) -> (u32, u64) {
        let (mut calls, mut tris) = (0u32, 0u64);
        pass.set_bind_group(0, group0, &[]);
        pass.set_bind_group(2, &self.group, &[]);
        pass.set_vertex_buffer(0, vertices.slice(..));
        pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
        let mut last: Option<(usize, usize)> = None;
        for blended in [false, true] {
            for (k, c) in self.runs.iter().enumerate() {
                if !self.now[k].1 {
                    continue;
                }
                for dr in self.draws[c.model].iter().filter(|d| d.blended == blended) {
                    let (p, pipeline) = if sun {
                        // What is seen through, and what adds its light or writes no depth, traces its own rays.
                        let Some(found) = self.sun.get(dr.double_sided, dr.coverage).filter(|_| !dr.blended && !dr.additive && !dr.zflip) else { continue };
                        found
                    } else {
                        let p = match (dr.additive || dr.zflip).then(|| self.rare.get(&(dr.double_sided, dr.blended, dr.coverage && self.base > 4, dr.additive, dr.zflip))).flatten() {
                            Some(&p) => p,
                            None => pipe(dr.double_sided, dr.blended, dr.coverage, self.base),
                        };
                        (p, &self.pipelines[p])
                    };
                    if last != Some((p, dr.array)) {
                        pass.set_pipeline(pipeline);
                        pass.set_bind_group(1, &arrays[dr.array], &[]);
                        last = Some((p, dr.array));
                    }
                    pass.draw_indexed(dr.first_index..dr.first_index + dr.index_count, dr.base_vertex, c.first_instance..c.first_instance + c.count);
                    calls += 1;
                    tris += (dr.index_count / 3) as u64 * c.count as u64;
                }
            }
        }
        (calls, tris)
    }
}

/// A draw's pipeline in `pipelines` (`len` of them): double sided, blended, and with alpha to coverage where built.
fn pipe(double_sided: bool, blended: bool, coverage: bool, len: usize) -> usize {
    let p = double_sided as usize * 2 + blended as usize;
    if coverage && len > 4 { p + 4 } else { p }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f32, z: f32) -> [f32; 16] {
        let mut m = [0.0; 16];
        m[0] = 1.0;
        m[5] = 1.0;
        m[10] = 1.0;
        m[15] = 1.0;
        m[12] = x;
        m[14] = z;
        m
    }

    #[test]
    fn trees_are_chunked_by_model_and_lod() {
        let mut s = ForestScene { models: vec![ForestModel::default(), ForestModel { card: true, ..Default::default() }], ..Default::default() };
        s.add(0, at(10.0, -10.0), Some((1, at(10.0, -10.0))), Some(4));
        s.add(0, at(20.0, -30.0), Some((1, at(20.0, -30.0))), Some(5));
        s.add(0, at(1500.0, -10.0), None, None);
        assert_eq!(s.chunks.len(), 3);
        assert_eq!((s.chunks[0].lod, s.chunks[0].matrices.len(), s.chunks[0].centre), (ForestLod::Model, 2, [512.0, -512.0]));
        assert_eq!(s.chunks[1].lod, ForestLod::Card);
        assert_eq!((s.chunks[2].lod, s.chunks[2].centre), (ForestLod::Always, [1536.0, -512.0]));
        let mut got = Vec::new();
        let runs = chunk_runs(&s, 7, &mut |_, facing, chunk| got.push((facing, chunk)));
        assert_eq!((runs[1].first_instance, runs[1].count), (9, 2));
        // A tree leans where it is drawn as its model, never as its card.
        assert_eq!(tree_slots(&s, &runs), [(4, 7), (5, 8)].into());
        assert_eq!(got, vec![(false, 0), (false, 0), (true, 1), (true, 1), (false, 2)]);
    }

    #[test]
    fn a_chunk_shows_its_models_near_and_its_cards_far_with_play_at_the_edge() {
        assert_eq!(chunk_shown(ForestLod::Model, 100.0, false, FOREST_MODEL_FT), (true, true));
        assert_eq!(chunk_shown(ForestLod::Card, 100.0, false, FOREST_MODEL_FT), (false, true));
        assert_eq!(chunk_shown(ForestLod::Model, 540.0, false, FOREST_MODEL_FT), (false, false));
        assert_eq!(chunk_shown(ForestLod::Card, 540.0, false, FOREST_MODEL_FT), (true, false));
        // Once near, it stays near for 64 ft more.
        assert_eq!(chunk_shown(ForestLod::Model, 540.0, true, FOREST_MODEL_FT), (true, true));
        assert_eq!(chunk_shown(ForestLod::Model, 580.0, true, FOREST_MODEL_FT), (false, false));
        assert!(chunk_shown(ForestLod::Always, 9000.0, false, FOREST_MODEL_FT).0);
        assert_eq!(block_shift(100.0, 0.0, 8000.0, 0.0, 8192.0), [8192.0, 0.0]);
    }
}
