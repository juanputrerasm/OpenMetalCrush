//! Community Patch 4's vegetation (OpenMTM2 `src/render/vegetation.js` `createVegetation`; docs/CP4_EXE_ANALYSIS.md 3;
//! VISUALS.md "Vegetation"): the .VEG's trees and grass by species (omc-rules `vegetation`), each species' model, and
//! its far card where it has one, cut into square chunks of the world (512 ft for models and grass, 2048 ft for the
//! cards), one instanced draw a chunk and model part. Each frame a chunk is moved to the copy of the world nearest the
//! eye and one wholly beyond its band is not drawn; within a chunk each instance is shown by its own distance from the
//! eye (world.wgsl `VEG_FADE`), a fade drawn as a dither of its pixels. Drawn after the ground, as the forest.
//!
//! The instances are the track's own (renderer.rs puts them in its instance buffer, `info.y` the chunk, `info.w` the
//! band); the chunks' shifts and the bands are this part's group 2.
//!
//! Shadows, where the sun casts them: a species' model casts with its "cast shadow" flag and its card with "far
//! shadow" (`castShadow`, `cardShadow`), into the cascades' kept copies (shadow.wgsl `VEG_SHADOW`), only where the eye
//! draws the instance, at half its fade. A chunk that moves or turns on or off draws the kept copies again.

use crate::scene::SceneMesh;

const MODEL_CHUNK_FT: f32 = 512.0;
const CARD_CHUNK_FT: f32 = 2048.0;
/// A band's open end (`FAR`).
const FAR: f32 = 1e9;

/// One species' model or card as drawn: its mesh, band, chunk size and the instances it stands at.
#[derive(Debug, Clone, Default)]
pub struct VegLayer {
    pub mesh: SceneMesh,
    /// [in0, in1, out0, out1], feet; an open end is infinite.
    pub band: [f32; 4],
    pub card: bool,
    /// It casts the sun's shadow (the species' "cast shadow" flag for its model, "far shadow" for its card).
    pub casts: bool,
    /// Its instances: an index into `VegetationScene::places`.
    pub place: usize,
}

/// A track's vegetation as the renderer takes it.
#[derive(Debug, Clone, Default)]
pub struct VegetationScene {
    pub layers: Vec<VegLayer>,
    /// Each species' instances, `omc_rules::vegetation::VEG_PLACE_STRIDE` numbers each (a model and its card share one).
    pub places: Vec<Vec<f32>>,
    pub world_ft: f32,
    pub wraps: bool,
}

/// One chunk of a layer: where its instances are in the track's instance buffer, its middle (scene x, z), its half
/// side and how far its band reaches.
#[derive(Debug, Clone, Copy)]
pub struct VegChunk {
    pub layer: usize,
    pub first_instance: u32,
    pub count: u32,
    pub centre: [f32; 2],
    pub half: f32,
    pub reach: f32,
}

/// One instance: its matrix (column-major, scene feet), its chunk and its band.
pub struct VegInstance {
    pub matrix: [f32; 16],
    pub chunk: u32,
    pub band: u32,
}

/// The layers cut into chunks (`addLayer`): `push(matrix, chunk, band)` takes each instance in order, the chunks
/// returned with the instance index `first` their first one takes.
pub fn chunk_layers(scene: &VegetationScene, first: u32, push: &mut dyn FnMut(VegInstance)) -> Vec<VegChunk> {
    let stride = omc_rules::vegetation::VEG_PLACE_STRIDE;
    let mut chunks = Vec::new();
    let mut next = first;
    for (li, layer) in scene.layers.iter().enumerate() {
        let Some(place) = scene.places.get(layer.place) else { continue };
        let chunk_ft = if layer.card { CARD_CHUNK_FT } else { MODEL_CHUNK_FT };
        // The instances by chunk (game x and z, the scene's z mirrored), in the order each chunk is first met.
        let mut order: Vec<(i64, i64)> = Vec::new();
        let mut by: std::collections::HashMap<(i64, i64), Vec<usize>> = std::collections::HashMap::new();
        for i in (0..place.len() / stride).map(|k| k * stride) {
            let key = ((place[i] / chunk_ft).floor() as i64, (-place[i + 2] / chunk_ft).floor() as i64);
            by.entry(key).or_insert_with(|| {
                order.push(key);
                Vec::new()
            });
            by.get_mut(&key).expect("the chunk").push(i);
        }
        let reach = if layer.band[3].is_finite() { layer.band[3] } else { FAR };
        for key in order {
            let at = &by[&key];
            let chunk = chunks.len() as u32;
            for &i in at {
                let s = place[i + 7];
                let matrix = [place[i + 3] * s, 0.0, place[i + 4] * s, 0.0, 0.0, s, 0.0, 0.0, place[i + 5] * s, 0.0, place[i + 6] * s, 0.0, place[i], place[i + 1], place[i + 2], 1.0];
                push(VegInstance { matrix, chunk, band: li as u32 });
            }
            chunks.push(VegChunk { layer: li, first_instance: next, count: at.len() as u32, centre: [(key.0 as f32 + 0.5) * chunk_ft, -(key.1 as f32 + 0.5) * chunk_ft], half: chunk_ft / 2.0, reach });
            next += at.len() as u32;
        }
    }
    chunks
}

/// A layer's draw: its texture array, whether it is drawn from both sides or blended, its run of the track's indices.
#[derive(Debug, Clone, Copy)]
pub struct VegDraw {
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

pub struct Vegetation {
    /// By (double sided, blended).
    /// By `pipe`: double sided, blended, then with alpha to coverage where the set has it.
    pipelines: Vec<wgpu::RenderPipeline>,
    /// How many of `pipelines` are the common ones (`pipe`); the rare keys' follow (`rare`).
    base: usize,
    rare: std::collections::HashMap<(bool, bool, bool, bool, bool), usize>,
    /// The casters' pipelines (one-sided, double-sided), where a layer casts.
    shadow: Option<[wgpu::RenderPipeline; 2]>,
    /// Which layers cast.
    casts: Vec<bool>,
    group: wgpu::BindGroup,
    shifts: wgpu::Buffer,
    /// Each layer's draws.
    draws: Vec<Vec<VegDraw>>,
    chunks: Vec<VegChunk>,
    /// Each chunk's shift now (scene x, z) and whether it is drawn.
    now: Vec<([f32; 2], bool)>,
    world_ft: f32,
    wraps: bool,
    pub bytes: u64,
}

/// `blockShift`: the whole worlds from (x, z) to the copy nearest the camera.
fn block_shift(x: f32, z: f32, cx: f32, cz: f32, world_ft: f32) -> [f32; 2] {
    let r = |v: f32| (v + 0.5).floor();
    [r((cx - x) / world_ft) * world_ft, r((cz - z) / world_ft) * world_ft]
}

impl Vegetation {
    /// The vegetation's pipelines (world.wgsl with `VEG_FADE`, drawn once, not in the world's copies) and its group.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        d: &wgpu::Device,
        shaders: &mut crate::shader::Shaders,
        view_layout: &wgpu::BindGroupLayout,
        art_layout: &wgpu::BindGroupLayout,
        caster_layout: Option<&wgpu::BindGroupLayout>,
        vertex_layout: wgpu::VertexBufferLayout<'static>,
        target: crate::water::Target,
        defines: &[&'static str],
        scene: &VegetationScene,
        draws: Vec<Vec<VegDraw>>,
        chunks: Vec<VegChunk>,
    ) -> Result<Vegetation, String> {
        use wgpu::util::DeviceExt;
        // Glossy paint is the trucks' alone (renderer.rs `build_world_set_with`).
        let defs: Vec<&'static str> = defines.iter().copied().filter(|d| *d != "GLOSS").chain(["VEG_FADE"]).collect();
        let module = shaders.module(d, crate::shader::WORLD, &defs)?;
        // Natural light's clean edges on the models' cut-outs (track-scene.js `createModelLibrary` `cleanEdges`): world.wgsl's
        // CLEAN_EDGES variant for the draws with coverage, spread over the samples under MSAA.
        let clean_edges = defines.contains(&"NATURAL_LIGHT");
        let clean = if clean_edges { Some(shaders.module(d, crate::shader::WORLD, &defs.iter().copied().chain(["CLEAN_EDGES"]).collect::<Vec<_>>())?) } else { None };
        let storage = |binding: u32| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::VERTEX, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None }, count: None };
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("vegetation"), entries: &[storage(0), storage(1)] });
        let bands: Vec<[f32; 4]> = scene.layers.iter().map(|l| l.band.map(|v| if v.is_finite() { v } else { FAR })).chain(std::iter::once([0.0; 4])).collect();
        let bands = d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("vegetation bands"), contents: bytemuck::cast_slice(&bands), usage: wgpu::BufferUsages::STORAGE });
        // Each chunk's shift, then the eye (for the casters).
        let shifts = d.create_buffer(&wgpu::BufferDescriptor { label: Some("vegetation shifts"), size: ((chunks.len() + 1) * 16) as u64, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let group = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("vegetation"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: bands.as_entire_binding() }, wgpu::BindGroupEntry { binding: 1, resource: shifts.as_entire_binding() }],
        });
        let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("vegetation"), bind_group_layouts: &[Some(view_layout), Some(art_layout), Some(&layout)], immediate_size: 0 });
        let vb = [Some(vertex_layout)];
        let make = |double_sided: bool, blended: bool, coverage: bool, additive: bool, zflip: bool| {
            let module = if coverage { clean.as_ref().unwrap_or(&module) } else { &module };
            d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("vegetation"),
                layout: Some(&pl),
                vertex: wgpu::VertexState { module, entry_point: Some("vs_main"), compilation_options: Default::default(), buffers: &vb },
                primitive: wgpu::PrimitiveState { front_face: wgpu::FrontFace::Ccw, cull_mode: if double_sided { None } else { Some(wgpu::Face::Back) }, ..Default::default() },
                // A fade writes depth as a solid does; a blended part leaves the depth to what is solid.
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
        // The casters (render/vegetation.js `fadeDepthMaterial`): depth only, on the side drawn, as the world's casters.
        let casts: Vec<bool> = scene.layers.iter().map(|l| l.casts).collect();
        let shadow = match caster_layout.filter(|_| casts.iter().any(|&c| c)) {
            None => None,
            Some(cl) => {
                let module = shaders.module(d, crate::shader::SHADOW, &["VEG_SHADOW"])?;
                let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("vegetation casters"), bind_group_layouts: &[Some(cl), Some(art_layout), Some(&layout)], immediate_size: 0 });
                let make = |cull: Option<wgpu::Face>| {
                    d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                        label: Some("vegetation casters"),
                        layout: Some(&pl),
                        vertex: wgpu::VertexState { module: &module, entry_point: Some("vs_main"), compilation_options: Default::default(), buffers: &vb },
                        primitive: wgpu::PrimitiveState { front_face: wgpu::FrontFace::Ccw, cull_mode: cull, ..Default::default() },
                        depth_stencil: Some(wgpu::DepthStencilState { format: wgpu::TextureFormat::Depth32Float, depth_write_enabled: Some(true), depth_compare: Some(wgpu::CompareFunction::Less), stencil: Default::default(), bias: Default::default() }),
                        multisample: Default::default(),
                        fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some("fs_main"), compilation_options: Default::default(), targets: &[] }),
                        multiview_mask: None,
                        cache: crate::pipeline_cache::get(d),
                    })
                };
                Some([make(Some(wgpu::Face::Back)), make(None)])
            }
        };
        let n = chunks.len();
        Ok(Vegetation {
            pipelines,
            base,
            rare,
            shadow,
            casts,
            group,
            shifts,
            draws,
            chunks,
            now: vec![([f32::NAN; 2], false); n],
            world_ft: if scene.world_ft > 0.0 { scene.world_ft } else { 8192.0 },
            wraps: scene.wraps,
            bytes: ((n + 1) * 16 + (scene.layers.len() + 1) * 16) as u64,
        })
    }

    /// Once a frame (`update`): each chunk at the copy of the world nearest the eye (scene feet), and left out when
    /// wholly beyond its band. Whether anything moved or turned on or off.
    pub fn frame(&mut self, q: &wgpu::Queue, eye: [f32; 3]) -> bool {
        let (ex, ez) = (eye[0], eye[2]);
        let mut moved = false;
        if self.shadow.is_some() {
            q.write_buffer(&self.shifts, self.chunks.len() as u64 * 16, bytemuck::cast_slice(&[eye[0], eye[1], eye[2], 0.0]));
        }
        for (k, c) in self.chunks.iter().enumerate() {
            let [x, z] = c.centre;
            let shift = if self.wraps { block_shift(x, z, ex, ez, self.world_ft) } else { [0.0, 0.0] };
            let edge = ((x + shift[0] - ex).abs() - c.half).max(0.0).hypot(((z + shift[1] - ez).abs() - c.half).max(0.0));
            let visible = edge <= c.reach;
            let (was, shown) = self.now[k];
            if was != shift {
                q.write_buffer(&self.shifts, k as u64 * 16, bytemuck::cast_slice(&[shift[0], shift[1], 0.0, 0.0]));
                moved = true;
            }
            moved |= shown != visible;
            self.now[k] = (shift, visible);
        }
        moved
    }

    /// Chunk `k`'s shift now (scene x, z) and whether it is drawn, as `frame` left it (the rays' scene, rt.rs).
    pub fn chunk_now(&self, k: usize) -> Option<([f32; 2], bool)> {
        self.now.get(k).copied()
    }

    /// The chunks drawn this frame, after the ground. `vertices` and `indices` the track's, `arrays` its texture groups.
    pub fn draw(&self, pass: &mut wgpu::RenderPass, group0: &wgpu::BindGroup, arrays: &[wgpu::BindGroup], vertices: &wgpu::Buffer, indices: &wgpu::Buffer) -> (u32, u64) {
        let (mut calls, mut tris) = (0u32, 0u64);
        pass.set_bind_group(0, group0, &[]);
        pass.set_bind_group(2, &self.group, &[]);
        pass.set_vertex_buffer(0, vertices.slice(..));
        pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
        let mut last: Option<(usize, usize)> = None;
        for blended in [false, true] {
            for (k, c) in self.chunks.iter().enumerate() {
                if !self.now[k].1 {
                    continue;
                }
                for dr in self.draws[c.layer].iter().filter(|d| d.blended == blended) {
                    let p = match (dr.additive || dr.zflip).then(|| self.rare.get(&(dr.double_sided, dr.blended, dr.coverage && self.base > 4, dr.additive, dr.zflip))).flatten() {
                        Some(&p) => p,
                        None => pipe(dr.double_sided, dr.blended, dr.coverage, self.base),
                    };
                    if last != Some((p, dr.array)) {
                        pass.set_pipeline(&self.pipelines[p]);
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

impl Vegetation {
    /// Whether any layer casts the sun's shadow.
    pub fn casts(&self) -> bool {
        self.shadow.is_some()
    }

    /// The casting chunks shown this frame into a cascade's kept copy: `casters` the shadows' static group at its
    /// cascade's slot (`offset`), `arrays` the track's texture groups. Blended parts cast nothing, as the world's.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_shadow(&self, pass: &mut wgpu::RenderPass, casters: &wgpu::BindGroup, offset: u32, arrays: &[wgpu::BindGroup], vertices: &wgpu::Buffer, indices: &wgpu::Buffer) -> u32 {
        let Some(pipelines) = &self.shadow else { return 0 };
        let mut calls = 0u32;
        pass.set_bind_group(0, casters, &[offset]);
        pass.set_bind_group(2, &self.group, &[]);
        pass.set_vertex_buffer(0, vertices.slice(..));
        pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
        let mut last: Option<(usize, usize)> = None;
        for (k, c) in self.chunks.iter().enumerate() {
            if !self.now[k].1 || !self.casts[c.layer] {
                continue;
            }
            for dr in self.draws[c.layer].iter().filter(|d| !d.blended) {
                let p = dr.double_sided as usize;
                if last != Some((p, dr.array)) {
                    pass.set_pipeline(&pipelines[p]);
                    pass.set_bind_group(1, &arrays[dr.array], &[]);
                    last = Some((p, dr.array));
                }
                pass.draw_indexed(dr.first_index..dr.first_index + dr.index_count, dr.base_vertex, c.first_instance..c.first_instance + c.count);
                calls += 1;
            }
        }
        calls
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

    #[test]
    fn instances_are_cut_into_chunks_and_chunks_shift_to_the_nearest_copy() {
        let place = vec![10.0, 0.0, -10.0, 1.0, 0.0, 0.0, 1.0, 2.0, 600.0, 0.0, -10.0, 1.0, 0.0, 0.0, 1.0, 1.0, 20.0, 0.0, -20.0, 1.0, 0.0, 0.0, 1.0, 1.0];
        let scene = VegetationScene { layers: vec![VegLayer { band: [0.0, 0.0, 750.0, 1000.0], place: 0, ..Default::default() }], places: vec![place], world_ft: 8192.0, wraps: true };
        let mut got = Vec::new();
        let chunks = chunk_layers(&scene, 5, &mut |i| got.push(i));
        assert_eq!(chunks.len(), 2);
        assert_eq!((chunks[0].first_instance, chunks[0].count), (5, 2));
        assert_eq!((chunks[1].first_instance, chunks[1].count), (7, 1));
        assert_eq!(chunks[0].centre, [256.0, -256.0]);
        assert_eq!(got[0].matrix[0], 2.0);
        assert_eq!(got[0].matrix[12..15], [10.0, 0.0, -10.0]);
        assert_eq!(block_shift(100.0, 0.0, 8000.0, 0.0, 8192.0), [8192.0, 0.0]);
        assert_eq!(block_shift(100.0, 0.0, 300.0, 0.0, 8192.0), [0.0, 0.0]);
    }
}
