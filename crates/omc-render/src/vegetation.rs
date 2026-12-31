//! Community Patch 4's vegetation (OpenMTM2 `src/render/vegetation.js` `createVegetation`; docs/CP4_EXE_ANALYSIS.md 3;
//! VISUALS.md "Vegetation"): the .VEG's trees and grass by species (omc-rules `vegetation`), each species' model, and
//! its far card where it has one, cut into square chunks of the world (256 ft for models and grass, 1024 ft for the
//! cards). Each frame a chunk is moved to the copy of the world nearest the eye and one wholly beyond its band is not
//! drawn; within a chunk each instance is shown by its own distance from the eye (world.wgsl `VEG_FADE`), a fade drawn
//! as a dither of its pixels, a card's the ones its model leaves. A chunk fades too before it goes to the copy on the
//! world's other side. Drawn after the ground, as the forest.
//!
//! A picture draws only the chunks its own view meets (`VegView`), as three.js leaves out each mesh out of view: a track
//! with a thick .VEG (OOPSTERR: 570,000 clumps of grass) spent most of its frame on the vertices of what stood behind and
//! beside the eye. The chunks of a layer lie in the instance buffer row by row, so neighbours in view are one draw.
//!
//! The instances are the track's own (renderer.rs puts them in its instance buffer, `info.y` the chunk, `info.w` the
//! band); the chunks' shifts and the bands are this part's group 2.
//!
//! Shadows, where the sun casts them: a species' model casts with its "cast shadow" flag and its card with "far
//! shadow" (`castShadow`, `cardShadow`), into the cascades' kept copies (shadow.wgsl `VEG_SHADOW`), only where the eye
//! draws the instance, at half its fade, and as far past that as the eye goes before the copy is drawn afresh
//! (`CastView::margin`), so a chunk coming into its band asks for no copy anew. A copy takes only the chunks its light
//! reaches and whose shadow can fall in its band, and grass only out to `GRASS_SHADOW_FT`: past it a clump is smaller
//! than a texel of the map. Options' "Vegetation shadows" off, none casts (`Vegetation::new` without a caster layout).

use crate::occlusion::Frustum;
use crate::scene::SceneMesh;
use glam::Vec3;

const MODEL_CHUNK_FT: f32 = 256.0;
const CARD_CHUNK_FT: f32 = 1024.0;
/// A band's open end (`FAR`).
pub const FAR: f32 = 1e9;
/// How far from the eye grass casts, in the shadow maps and among what the rays see (rt.rs), feet.
pub const GRASS_SHADOW_FT: f32 = 500.0;
/// A sun lower than this lengthens no shadow further where a copy's casters are chosen (its sine over its cosine).
const LOWEST_SUN: f32 = 0.05;

/// One species' model or card as drawn: its mesh, band, chunk size and the instances it stands at.
#[derive(Debug, Clone, Default)]
pub struct VegLayer {
    pub mesh: SceneMesh,
    /// [in0, in1, out0, out1], feet; an open end is infinite.
    pub band: [f32; 4],
    pub card: bool,
    /// It is grass (a ground-cover species).
    pub grass: bool,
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

/// One chunk of a layer: where its instances are in the track's instance buffer, the middle of its square (scene x, z),
/// the rectangle its instances stand in (middle, half size), the box round them as drawn, and how far its band reaches.
#[derive(Debug, Clone, Copy)]
pub struct VegChunk {
    pub layer: usize,
    pub first_instance: u32,
    pub count: u32,
    pub centre: [f32; 2],
    pub stands: [f32; 2],
    pub half: [f32; 2],
    pub mid: Vec3,
    pub ext: Vec3,
    pub reach: f32,
}

impl VegChunk {
    /// How far the nearest of its instances can be from (x, z), its square moved by `shift`.
    pub fn edge(&self, shift: [f32; 2], x: f32, z: f32) -> f32 {
        let gap = |k: usize, at: f32| ((self.stands[k] + shift[k] - at).abs() - self.half[k]).max(0.0);
        gap(0, x).hypot(gap(1, z))
    }
}

/// What one picture sees of the plants (`Vegetation::draw`): its view, and how far off it draws grass (the water's
/// mirror, which "Realistic water" blurs, only what stands by the eye).
#[derive(Debug, Clone, Copy)]
pub struct VegView {
    pub frustum: Frustum,
    pub grass_ft: f32,
}

/// One cascade's kept copy as the plants cast into it (`Vegetation::draw_shadow`).
#[derive(Debug, Clone, Copy)]
pub struct CastView {
    /// The light's view of the cascade.
    pub frustum: Frustum,
    /// How far the eye may go before the copy is drawn afresh (shadows.rs `Fit::margin`), which the bands reach further.
    pub margin: f32,
    /// Where the cascade's band of view depth begins, feet from the eye.
    pub band_near: f32,
    pub to_sun: Vec3,
}

/// A mesh's reach across from its origin, its lowest and its highest point.
fn mesh_reach(m: &SceneMesh) -> [f32; 3] {
    let mut r = [0.0f32, f32::MAX, f32::MIN];
    for p in m.positions.as_chunks::<3>().0 {
        r = [r[0].max(p[0].hypot(p[2])), r[1].min(p[1]), r[2].max(p[1])];
    }
    if r[1] > r[2] { [0.0; 3] } else { r }
}

/// One instance: its matrix (column-major, scene feet), its chunk and its band.
pub struct VegInstance {
    pub matrix: [f32; 16],
    pub chunk: u32,
    pub band: u32,
}

/// The layers cut into chunks (`addLayer`), each layer's row by row: `push(matrix, chunk, band)` takes each instance in
/// order, the chunks returned with the instance index `first` their first one takes.
pub fn chunk_layers(scene: &VegetationScene, first: u32, push: &mut dyn FnMut(VegInstance)) -> Vec<VegChunk> {
    let stride = omc_rules::vegetation::VEG_PLACE_STRIDE;
    let mut chunks = Vec::new();
    let mut next = first;
    for (li, layer) in scene.layers.iter().enumerate() {
        let Some(place) = scene.places.get(layer.place) else { continue };
        let chunk_ft = if layer.card { CARD_CHUNK_FT } else { MODEL_CHUNK_FT };
        // The instances by chunk (game z and x, the scene's z mirrored).
        let mut by: std::collections::BTreeMap<(i64, i64), Vec<usize>> = std::collections::BTreeMap::new();
        for i in (0..place.len() / stride).map(|k| k * stride) {
            by.entry(((-place[i + 2] / chunk_ft).floor() as i64, (place[i] / chunk_ft).floor() as i64)).or_default().push(i);
        }
        let reach = if layer.band[3].is_finite() { layer.band[3] } else { FAR };
        let [across, low, high] = mesh_reach(&layer.mesh);
        for ((kz, kx), at) in by {
            let chunk = chunks.len() as u32;
            let (mut stand_lo, mut stand_hi) = ([f32::MAX; 2], [f32::MIN; 2]);
            let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
            for &i in &at {
                let s = place[i + 7];
                let p = Vec3::new(place[i], place[i + 1], place[i + 2]);
                stand_lo = [stand_lo[0].min(p.x), stand_lo[1].min(p.z)];
                stand_hi = [stand_hi[0].max(p.x), stand_hi[1].max(p.z)];
                let r = across * s.abs();
                lo = lo.min(p + Vec3::new(-r, (low * s).min(high * s), -r));
                hi = hi.max(p + Vec3::new(r, (low * s).max(high * s), r));
                let matrix = [place[i + 3] * s, 0.0, place[i + 4] * s, 0.0, 0.0, s, 0.0, 0.0, place[i + 5] * s, 0.0, place[i + 6] * s, 0.0, place[i], place[i + 1], place[i + 2], 1.0];
                push(VegInstance { matrix, chunk, band: li as u32 });
            }
            chunks.push(VegChunk {
                layer: li,
                first_instance: next,
                count: at.len() as u32,
                centre: [(kx as f32 + 0.5) * chunk_ft, -(kz as f32 + 0.5) * chunk_ft],
                stands: [(stand_lo[0] + stand_hi[0]) / 2.0, (stand_lo[1] + stand_hi[1]) / 2.0],
                half: [(stand_hi[0] - stand_lo[0]) / 2.0, (stand_hi[1] - stand_lo[1]) / 2.0],
                mid: (lo + hi) * 0.5,
                ext: (hi - lo) * 0.5,
                reach,
            });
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
    /// The solid ones as the ray-traced sun's pass draws them before the world (sun_pass.rs), where it does.
    sun: crate::sun_pass::PlantPipelines,
    /// The casters' pipelines (one-sided, double-sided), where a layer casts.
    shadow: Option<[wgpu::RenderPipeline; 2]>,
    /// Each layer as it casts.
    casts: Vec<Casts>,
    group: wgpu::BindGroup,
    shifts: wgpu::Buffer,
    /// Each layer's draws.
    draws: Vec<Vec<VegDraw>>,
    chunks: Vec<VegChunk>,
    /// Which layers are grass.
    grass: Vec<bool>,
    now: Vec<ChunkNow>,
    /// The chunks' shifts with the middles of their squares, then the eye and half the world, as the card has them
    /// (`shifts`, world.wgsl `veg_shifts`).
    shift_data: Vec<[f32; 4]>,
    world_ft: f32,
    wraps: bool,
    pub bytes: u64,
}

/// A chunk this frame: its shift (scene x, z), how far its nearest instance is from the eye, whether its band reaches it.
#[derive(Debug, Clone, Copy)]
struct ChunkNow {
    shift: [f32; 2],
    edge: f32,
    visible: bool,
}

/// How a layer casts: at all, how far from the eye, how tall it stands.
#[derive(Debug, Clone, Copy)]
struct Casts {
    on: bool,
    reach: f32,
    tall: f32,
}

/// The band a layer casts in: its own, but grass only out to `GRASS_SHADOW_FT`.
fn cast_band(l: &VegLayer) -> [f32; 4] {
    let b = l.band.map(|v| if v.is_finite() { v } else { FAR });
    if l.grass { [b[0], b[1], b[2].min(GRASS_SHADOW_FT), b[3].min(GRASS_SHADOW_FT)] } else { b }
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
        // Where the ray-traced sun has a pass of its own, the solid parts read it, and are drawn before the world for it.
        let rays = crate::sun_pass::PlantShaders::new(d, shaders, defines, &defs, clean_edges)?;
        let storage = |binding: u32| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::VERTEX, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None }, count: None };
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("vegetation"), entries: &[storage(0), storage(1)] });
        // Each layer's band as drawn, then as cast (shadow.wgsl).
        let bands: Vec<[f32; 4]> = scene.layers.iter().map(|l| l.band.map(|v| if v.is_finite() { v } else { FAR })).chain(scene.layers.iter().map(cast_band)).collect();
        let bands = d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("vegetation bands"), contents: bytemuck::cast_slice(&bands), usage: wgpu::BufferUsages::STORAGE });
        // Each chunk's shift, then the eye (for the casters).
        let shifts = d.create_buffer(&wgpu::BufferDescriptor { label: Some("vegetation shifts"), size: ((chunks.len() + 1) * 16) as u64, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let group = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("vegetation"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: bands.as_entire_binding() }, wgpu::BindGroupEntry { binding: 1, resource: shifts.as_entire_binding() }],
        });
        let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("vegetation"), bind_group_layouts: &[Some(view_layout), Some(art_layout), Some(&layout)], immediate_size: 0 });
        let vb = [Some(vertex_layout.clone())];
        let make = |double_sided: bool, blended: bool, coverage: bool, additive: bool, zflip: bool| {
            let module = rays.lit(coverage).filter(|_| !blended && !additive && !zflip).unwrap_or(if coverage { clean.as_ref().unwrap_or(&module) } else { &module });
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
        let sun = rays.pipelines(d, "vegetation, the sun's rays", &pl, vertex_layout);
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
        let mut casts: Vec<Casts> = scene.layers.iter().map(|l| Casts { on: l.casts, reach: cast_band(l)[3], tall: mesh_reach(&l.mesh)[2].max(0.0) }).collect();
        for c in &chunks {
            // As tall as its tallest instance stands over the lowest of its chunk.
            let l = &mut casts[c.layer];
            l.tall = l.tall.max(c.ext.y * 2.0);
        }
        let shadow = match caster_layout.filter(|_| casts.iter().any(|c| c.on)) {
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
        let world_ft = if scene.world_ft > 0.0 { scene.world_ft } else { 8192.0 };
        let shift_data = chunks.iter().map(|c| [0.0, 0.0, c.centre[0], c.centre[1]]).chain([[0.0, 0.0, 0.0, if scene.wraps { world_ft / 2.0 } else { 0.0 }]]).collect();
        Ok(Vegetation {
            pipelines,
            sun,
            base,
            rare,
            shadow,
            casts,
            group,
            shifts,
            draws,
            chunks,
            grass: scene.layers.iter().map(|l| l.grass).collect(),
            now: vec![ChunkNow { shift: [f32::NAN; 2], edge: 0.0, visible: false }; n],
            shift_data,
            world_ft,
            wraps: scene.wraps,
            bytes: ((n + 1) * 16 + scene.layers.len() * 2 * 16) as u64,
        })
    }

    /// Once a frame (`update`): each chunk at the copy of the world nearest the eye (scene feet), and left out when
    /// wholly beyond its band. Returns the spheres (`[x, y, z, r]`, scene feet) of the casters without an end to their
    /// band that went to another copy of the world: the shadows' kept copies hold those where they stood. The others
    /// change copies far out of their band.
    pub fn frame(&mut self, q: &wgpu::Queue, eye: [f32; 3]) -> Vec<[f32; 4]> {
        let (ex, ez) = (eye[0], eye[2]);
        let n = self.chunks.len();
        let mut jumped = Vec::new();
        // The run of the shifts that changed, written at once.
        let mut dirty: Option<(usize, usize)> = None;
        for (k, c) in self.chunks.iter().enumerate() {
            let shift = if self.wraps { block_shift(c.centre[0], c.centre[1], ex, ez, self.world_ft) } else { [0.0, 0.0] };
            let edge = c.edge(shift, ex, ez);
            let was = self.now[k].shift;
            if was != shift {
                self.shift_data[k] = [shift[0], shift[1], c.centre[0], c.centre[1]];
                dirty = Some((dirty.map_or(k, |d| d.0), k));
                if self.shadow.is_some() && self.casts[c.layer].on && self.casts[c.layer].reach >= FAR && was[0].is_finite() {
                    let r = c.ext.length();
                    jumped.extend([was, shift].map(|s| [c.mid.x + s[0], c.mid.y, c.mid.z + s[1], r]));
                }
            }
            self.now[k] = ChunkNow { shift, edge, visible: edge <= c.reach };
        }
        self.shift_data[n][..3].copy_from_slice(&eye);
        q.write_buffer(&self.shifts, n as u64 * 16, bytemuck::bytes_of(&self.shift_data[n]));
        if let Some((a, b)) = dirty {
            q.write_buffer(&self.shifts, a as u64 * 16, bytemuck::cast_slice(&self.shift_data[a..=b]));
        }
        jumped
    }

    /// Chunk `k`'s shift now (scene x, z) and how far its nearest instance is from the eye, as `frame` left them (the
    /// rays' scene, rt.rs).
    pub fn chunk_now(&self, k: usize) -> Option<([f32; 2], f32)> {
        self.now.get(k).map(|c| (c.shift, c.edge))
    }

    /// The runs of instances to draw: each layer's chunks that `shown` lets by, neighbours joined.
    fn runs(&self, shown: &dyn Fn(&VegChunk, &ChunkNow) -> bool) -> Vec<(usize, u32, u32)> {
        let mut runs: Vec<(usize, u32, u32)> = Vec::new();
        for (c, now) in self.chunks.iter().zip(&self.now) {
            if !shown(c, now) {
                continue;
            }
            match runs.last_mut() {
                Some(r) if r.0 == c.layer && r.1 + r.2 == c.first_instance => r.2 += c.count,
                _ => runs.push((c.layer, c.first_instance, c.count)),
            }
        }
        runs
    }

    /// The chunks drawn this frame, after the ground: with `view` only those it sees, else all in reach. `vertices` and
    /// `indices` the track's, `arrays` its texture groups.
    pub fn draw(&self, pass: &mut wgpu::RenderPass, group0: &wgpu::BindGroup, arrays: &[wgpu::BindGroup], vertices: &wgpu::Buffer, indices: &wgpu::Buffer, view: Option<&VegView>, sun: bool) -> (u32, u64) {
        let (mut calls, mut tris) = (0u32, 0u64);
        let runs = self.runs(&|c, now| {
            now.visible && view.is_none_or(|v| (!self.grass[c.layer] || now.edge <= v.grass_ft) && v.frustum.meets_box(c.mid + Vec3::new(now.shift[0], 0.0, now.shift[1]), c.ext))
        });
        pass.set_bind_group(0, group0, &[]);
        pass.set_bind_group(2, &self.group, &[]);
        pass.set_vertex_buffer(0, vertices.slice(..));
        pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
        let mut last: Option<(usize, usize)> = None;
        for blended in [false, true] {
            for of_layer in runs.chunk_by(|a, b| a.0 == b.0) {
                for dr in self.draws[of_layer[0].0].iter().filter(|d| d.blended == blended) {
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
                    for &(_, first, count) in of_layer {
                        pass.draw_indexed(dr.first_index..dr.first_index + dr.index_count, dr.base_vertex, first..first + count);
                        calls += 1;
                        tris += (dr.index_count / 3) as u64 * count as u64;
                    }
                }
            }
        }
        (calls, tris)
    }
}

/// Whether what stands `edge` feet from the eye or further can cast into a cascade as `view` has it: within its band's
/// `reach` before the copy is drawn afresh, and its shadow long enough to fall where the cascade is read.
fn casts_into(c: &Casts, edge: f32, view: &CastView) -> bool {
    let flat = view.to_sun.x.hypot(view.to_sun.z);
    let long = c.tall * flat / view.to_sun.y.max(LOWEST_SUN * flat).max(1e-6);
    c.on && edge <= c.reach + view.margin && c.reach + view.margin + long >= view.band_near
}

impl Vegetation {
    /// The casting chunks in reach into a cascade's kept copy: `casters` the shadows' static group at its cascade's slot
    /// (`offset`), `arrays` the track's texture groups, `view` the cascade. Blended parts cast nothing, as the world's.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_shadow(&self, pass: &mut wgpu::RenderPass, casters: &wgpu::BindGroup, offset: u32, arrays: &[wgpu::BindGroup], vertices: &wgpu::Buffer, indices: &wgpu::Buffer, view: &CastView) -> (u32, u64) {
        let Some(pipelines) = &self.shadow else { return (0, 0) };
        let (mut calls, mut tris) = (0u32, 0u64);
        // Grass only where the near cascades are read (`GRASS_SHADOW_FT`).
        let runs = self.runs(&|c, now| {
            (!self.grass[c.layer] || view.band_near < GRASS_SHADOW_FT)
                && casts_into(&self.casts[c.layer], now.edge, view)
                && view.frustum.meets_box(c.mid + Vec3::new(now.shift[0], 0.0, now.shift[1]), c.ext)
        });
        if runs.is_empty() {
            return (0, 0);
        }
        pass.set_bind_group(0, casters, &[offset]);
        pass.set_bind_group(2, &self.group, &[]);
        pass.set_vertex_buffer(0, vertices.slice(..));
        pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
        let mut last: Option<(usize, usize)> = None;
        for of_layer in runs.chunk_by(|a, b| a.0 == b.0) {
            for dr in self.draws[of_layer[0].0].iter().filter(|d| !d.blended) {
                let p = dr.double_sided as usize;
                if last != Some((p, dr.array)) {
                    pass.set_pipeline(&pipelines[p]);
                    pass.set_bind_group(1, &arrays[dr.array], &[]);
                    last = Some((p, dr.array));
                }
                for &(_, first, count) in of_layer {
                    pass.draw_indexed(dr.first_index..dr.first_index + dr.index_count, dr.base_vertex, first..first + count);
                    calls += 1;
                    tris += (dr.index_count / 3) as u64 * count as u64;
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

    #[test]
    fn instances_are_cut_into_chunks_and_chunks_shift_to_the_nearest_copy() {
        let place = vec![10.0, 0.0, -10.0, 1.0, 0.0, 0.0, 1.0, 2.0, 600.0, 0.0, -10.0, 1.0, 0.0, 0.0, 1.0, 1.0, 20.0, 0.0, -20.0, 1.0, 0.0, 0.0, 1.0, 1.0];
        let scene = VegetationScene { layers: vec![VegLayer { band: [0.0, 0.0, 750.0, 1000.0], place: 0, ..Default::default() }], places: vec![place], world_ft: 8192.0, wraps: true };
        let mut got = Vec::new();
        let chunks = chunk_layers(&scene, 5, &mut |i| got.push(i));
        assert_eq!(chunks.len(), 2);
        assert_eq!((chunks[0].first_instance, chunks[0].count), (5, 2));
        assert_eq!((chunks[1].first_instance, chunks[1].count), (7, 1));
        assert_eq!(chunks[0].centre, [128.0, -128.0]);
        assert_eq!((chunks[0].stands, chunks[0].half), ([15.0, -15.0], [5.0, 5.0]));
        assert_eq!(got[0].matrix[0], 2.0);
        assert_eq!(got[0].matrix[12..15], [10.0, 0.0, -10.0]);
        assert_eq!(block_shift(100.0, 0.0, 8000.0, 0.0, 8192.0), [8192.0, 0.0]);
        assert_eq!(block_shift(100.0, 0.0, 300.0, 0.0, 8192.0), [0.0, 0.0]);
        assert_eq!(chunks[0].edge([0.0; 2], 110.0, -15.0), 90.0);
    }

    /// A chunk's box holds its instances as drawn, whichever way each is turned.
    #[test]
    fn a_chunk_s_box_holds_its_plants() {
        let place = vec![10.0, 5.0, -10.0, 1.0, 0.0, 0.0, 1.0, 2.0];
        let mesh = SceneMesh { positions: vec![-3.0, -1.0, 0.0, 3.0, 20.0, 4.0], ..Default::default() };
        let scene = VegetationScene { layers: vec![VegLayer { mesh, ..Default::default() }], places: vec![place], world_ft: 8192.0, wraps: true };
        let c = chunk_layers(&scene, 0, &mut |_| {})[0];
        assert_eq!((c.mid - c.ext, c.mid + c.ext), (Vec3::new(0.0, 3.0, -20.0), Vec3::new(20.0, 45.0, 0.0)));
    }

    /// Grass casts no further than its shadows can be told apart, and a plant casts into a cascade only where its shadow
    /// can fall in the cascade's band.
    #[test]
    fn plants_cast_only_where_a_cascade_shows_it() {
        let grass = VegLayer { band: [0.0, 0.0, 750.0, 1000.0], grass: true, ..Default::default() };
        assert_eq!(cast_band(&grass), [0.0, 0.0, 500.0, 500.0]);
        assert_eq!(cast_band(&VegLayer { band: [0.0, 0.0, 900.0, f32::INFINITY], ..Default::default() }), [0.0, 0.0, 900.0, FAR]);
        let tree = Casts { on: true, reach: 1000.0, tall: 60.0 };
        let any = Frustum::new(&glam::Mat4::IDENTITY);
        let view = |band_near: f32| CastView { frustum: any, margin: 100.0, band_near, to_sun: Vec3::new(1.0, 1.0, 0.0).normalize() };
        assert!(casts_into(&tree, 1050.0, &view(560.0)) && !casts_into(&tree, 1150.0, &view(560.0)));
        assert!(!casts_into(&tree, 0.0, &view(1900.0)), "no shadow of it reaches so far");
        assert!(!casts_into(&Casts { on: false, ..tree }, 0.0, &view(0.0)));
    }
}
