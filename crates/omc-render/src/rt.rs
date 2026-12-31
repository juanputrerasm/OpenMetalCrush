//! Hardware ray tracing (an OpenMetalCrush desktop addition, docs/RAY_TRACING.md). OpenMTM2 draws through WebGPU,
//! which has no ray queries, so this ports no file of it: it gives the desktop's graphics cards that have ray tracing
//! the sun's shadow, the reflections on the water and in the puddles, the ambient occlusion and the lamps' shadows by
//! rays (rt.wgsl, rt_shade.wgsl) where OpenMTM2 has its cascades (render/sun-shadows.js), the land map and the screen's
//! own picture.
//!
//! The rays see the race as two scenes (top-level structures). What stands still: the ground and the boxes, the placed
//! models in each copy of the world in reach, Community Patch 4's casting plants and 4x4 Evolution's trees at the copy
//! nearest the eye; made again only as that changes (a copy comes into reach, a chunk moves, a model comes loose).
//! What moves: the trucks and their wheels and axles, the loose wheels, the helicopters, the placed models that came
//! loose and the keyframed ones; made every frame. A camera-facing card stands turned to the sun, so its shadow is its
//! whole face; a card is then not shadowed by the cards (view.wgsl `sun_shadow_of`). Each model's own structure
//! (bottom level) is made once as the track loads, from the track's own vertices and indices; a keyframed model's again
//! as its pose changes and a dented body's (its own vertices, truck_parts.rs) as it is dented. A part's see-through
//! texels let rays through (rt.wgsl `rt_cut_away`): a part with none is marked opaque, which the card never asks about.
//!
//! The rays read the art from a copy of their own (`Texels`, rt_texels.wgsl): every layer of the track's texture arrays
//! resampled once to one square side in a storage buffer, as wgpu keeps a bind group with an array of textures apart from
//! the view's uniform buffer.

use glam::{Mat4, Vec3};
use std::collections::HashMap;

/// The largest side the rays' atlas takes a layer to, and the video memory it may take: a track with more layers
/// takes a smaller side (`Texels::side`).
const TEXEL_SIDE: u32 = 256;
const TEXEL_BUDGET: u64 = 96 << 20;
/// The instances' masks (rt.wgsl `RT_MASK_*`): the world, the camera-facing cards, the trucks, with "Ray-traced
/// vegetation shadows" off the plants and trees, which only the reflections' rays then meet, and the grass that casts.
pub const MASK_WORLD: u8 = 1;
pub const MASK_CARDS: u8 = 2;
pub const MASK_TRUCKS: u8 = 4;
pub const MASK_UNCAST: u8 = 8;
pub const MASK_GRASS: u8 = 16;
/// A geometry's flags (rt.wgsl `RT_GEOM_*`): some of its texels are cut out; it is the ground.
pub const GEOM_CUTOUT: u32 = 1;
pub const GEOM_GROUND: u32 = 4;
/// The bindings the rays take (rt.wgsl), in the view's group or the ray-traced ambient occlusion's group 1.
pub const FIRST_BINDING: u32 = 20;
/// The beams' maps (rt_beams.wgsl, lamps.wgsl), the view's group's binding after the rays': for each beam of the frame,
/// how far its lamp's light gets along each way it goes, `BEAM_SIDE` texels square, for at most `BEAM_MAX` beams
/// (any further beam traces its own rays). A beam's light in the air reads its map at each of its steps instead of
/// tracing a ray back to the lamp from each (at 4K, with six steps a point of the picture, those rays were most of a
/// night's frame), and so does the light its lamp throws on what it falls on. The beams themselves (`BeamFrame`) are
/// the binding after.
pub const BEAM_BINDING: u32 = FIRST_BINDING + 7;
pub const BEAM_SIDE: u32 = 256;
pub const BEAM_MAX: usize = 64;
/// The words before the maps (lamps.wgsl `LAMP_HEAD`): the mapped beam count and one past the last mapped beam that
/// lights what it falls on (individual beams may be disabled).
const BEAM_HEAD: u64 = 4;

/// A beam the maps are traced for (rt_beams.wgsl, lamps.wgsl `Beam`): its lamp and its own frame's axes in the scene
/// (the beam along `z`); its shape (how far its light reaches, its lens's radius, the radius its light fills at that
/// reach, as glow.rs `lamp_shaft` makes it, and the slope of its light, the widest way its map holds, glow.rs
/// `shaft_frame`); its light (colour times strength; w 1 where it lights what it falls on, 2 where its own cockpit is shielded: glow.rs `shaft_frame`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct BeamFrame {
    /// xyz: lens center; w: visible shaft reach, independent of the surface reach.
    pub lamp: [f32; 4],
    pub x: [f32; 4],
    pub y: [f32; 4],
    /// xyz: beam direction; w: native surface normalization distance (0 uses the current reach).
    pub z: [f32; 4],
    pub shape: [f32; 4],
    pub light: [f32; 4],
}
/// The surface-light loop must include later enabled lamps even when an earlier mapped beam is air-only.
pub(crate) fn surface_light_end(beams: &[BeamFrame]) -> usize {
    beams.iter().rposition(|b| b.light[3] >= 0.5).map_or(0, |i| i + 1)
}

/// A vertex's bytes (renderer.rs `Vertex`); its position is its first 12.
const VERTEX_BYTES: u64 = 48;
/// The world's copies (renderer.rs `WORLD_COPIES`).
const COPIES: usize = 9;
/// Triangles a load's build takes at once, so its scratch memory stays small.
const BUILD_BATCH_TRIANGLES: u64 = 2_000_000;
/// The bytes a triangle's structure takes, about: for the video memory the race reports.
const BYTES_A_TRIANGLE: u64 = 64;
/// How far the eye goes before the plants about it are chosen again, feet, and so how far past their reach they stand in
/// the scene.
const PLANTS_STEP_FT: f32 = 160.0;
/// The squares the eye may be in for which the plants in reach are counted (`plants_room`), feet.
const PLANTS_ROOM_FT: f32 = 512.0;
/// How far the sun turns before the cards turned to it are turned again, radians.
const SUN_TURN_RAD: f32 = 0.02;

/// What naga checks the composed shaders against besides its defaults (shader.rs): ray queries.
pub fn shader_capabilities() -> wgpu::naga::valid::Capabilities {
    wgpu::naga::valid::Capabilities::default() | wgpu::naga::valid::Capabilities::RAY_QUERY
}

/// The device features the rays need.
pub fn features() -> wgpu::Features {
    wgpu::Features::EXPERIMENTAL_RAY_QUERY
}

/// Whether a graphics card with the features `has` and `limits` can trace the race's rays.
pub fn can_trace(has: wgpu::Features, limits: &wgpu::Limits) -> bool {
    has.contains(features())
        && limits.max_acceleration_structures_per_shader_stage >= 2
        && limits.max_storage_buffers_per_shader_stage >= 8
        && limits.max_tlas_instance_count >= 1 << 16
}

/// Whether `adapter` can (its features and limits), for the device asked of it.
pub fn adapter_traces(adapter: &wgpu::Adapter) -> bool {
    can_trace(adapter.features(), &adapter.limits())
}

/// The bindings the rays take (rt.wgsl, 20 to 26), seen by `visibility`: what stands still, what moves, the
/// geometries' records, the track's vertices and indices, the hardware texture atlas and its sampler.
pub fn layout_entries(visibility: wgpu::ShaderStages) -> Vec<wgpu::BindGroupLayoutEntry> {
    let entry = |binding: u32, ty: wgpu::BindingType| wgpu::BindGroupLayoutEntry { binding: FIRST_BINDING + binding, visibility, ty, count: None };
    let storage = wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None };
    let structure = wgpu::BindingType::AccelerationStructure { vertex_return: false };
    let atlas = wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2Array, multisampled: false };
    let sampler = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering);
    vec![entry(0, structure), entry(1, structure), entry(2, storage), entry(3, storage), entry(4, storage), entry(5, atlas), entry(6, sampler)]
}

/// The beams' maps' binding in the view's group and the beams' after it (`BEAM_BINDING`), read by the lamps' light
/// (lamps.wgsl).
pub fn beam_layout_entries(visibility: wgpu::ShaderStages) -> [wgpu::BindGroupLayoutEntry; 2] {
    [BEAM_BINDING, BEAM_BINDING + 1].map(|binding| wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None },
        count: None,
    })
}

/// The ray-traced ambient occlusion's group 1 (post.rs, gtao.wgsl `RT_IN_POST`).
pub fn post_layout(d: &wgpu::Device) -> wgpu::BindGroupLayout {
    d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("rays (post)"), entries: &layout_entries(wgpu::ShaderStages::FRAGMENT) })
}

/// A transform as an instance takes it: 3 rows of 4, row by row.
fn rows(m: &Mat4) -> [f32; 12] {
    let c = m.to_cols_array_2d();
    [c[0][0], c[1][0], c[2][0], c[3][0], c[0][1], c[1][1], c[2][1], c[3][1], c[0][2], c[1][2], c[2][2], c[3][2]]
}

/// A camera-facing model turned to the sun instead (world.wgsl `face`, the camera's place the sun's way): its +z along
/// the sun's way across the ground, as placed where the sun stands overhead.
pub fn sun_facing(to_sun: Vec3) -> Mat4 {
    let flat = glam::Vec2::new(to_sun.x, to_sun.z);
    let (s, c) = if flat.length() > 1e-4 {
        let t = flat.normalize();
        (t.x, t.y)
    } else {
        (0.0, 1.0)
    };
    Mat4::from_cols(glam::Vec4::new(c, 0.0, -s, 0.0), glam::Vec4::Y, glam::Vec4::new(s, 0.0, c, 0.0), glam::Vec4::W)
}

/// One geometry's record (rt.wgsl `RtGeom`).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GeomRecord {
    pub first_index: u32,
    pub base_vertex: i32,
    /// Its texture array's first layer among the rays' texels (`Texels::firsts`); the draw array until `finish`.
    pub texels: u32,
    pub flags: u32,
}

/// A run of the track's indices a model is made of (renderer.rs `Draw`): its texture array (0 the white one) and
/// whether it is the ground's.
#[derive(Debug, Clone, Copy)]
pub struct RtDraw {
    pub first_index: u32,
    pub index_count: u32,
    pub base_vertex: i32,
    pub array: usize,
    pub ground: bool,
}

/// One geometry of a model as built: its size, where its vertices start, its first index.
struct Geom {
    size: wgpu::BlasTriangleGeometrySizeDescriptor,
    first_vertex: u32,
    first_index: u32,
}

/// A model's own structure, its geometries and its first record.
struct Model {
    blas: wgpu::Blas,
    geoms: Vec<Geom>,
    record: u32,
    triangles: u64,
}

impl Model {
    fn entry<'a>(&'a self, vertices: &'a wgpu::Buffer, indices: &'a wgpu::Buffer, vertex_shift: u32) -> wgpu::BlasBuildEntry<'a> {
        wgpu::BlasBuildEntry {
            blas: &self.blas,
            geometry: wgpu::BlasGeometries::TriangleGeometries(
                self.geoms
                    .iter()
                    .map(|g| wgpu::BlasTriangleGeometry {
                        size: &g.size,
                        vertex_buffer: vertices,
                        first_vertex: g.first_vertex - vertex_shift,
                        vertex_stride: VERTEX_BYTES,
                        index_buffer: Some(indices),
                        first_index: Some(g.first_index),
                        transform_buffer: None,
                        transform_buffer_offset: None,
                    })
                    .collect(),
            ),
        }
    }
}

/// A truck model's parts' models (none where a part has nothing solid), and where its body's vertices start.
#[derive(Debug, Clone, Default)]
pub struct TruckModels {
    pub body: Option<usize>,
    pub wheels: [Option<usize>; 4],
    pub axles: [Option<usize>; 2],
    /// A destructible truck's parts, for when they are loose (as built: a dent does not show in the rays).
    pub parts: Vec<Option<usize>>,
    pub body_first_vertex: u32,
}

/// A part of what moves this frame (renderer.rs, as the trucks are placed).
#[derive(Debug, Clone, Copy)]
pub enum RtPart {
    /// A truck model's body, wheel or axle (by the model's place among the loaded trucks).
    Body { model: usize },
    /// The body of the frame's truck `truck`, dented: from its own vertices (truck_parts.rs).
    Dented { truck: usize, model: usize },
    Wheel { model: usize, wheel: usize },
    Axle { model: usize, axle: usize },
    /// A part that came off a destructible truck.
    Part { model: usize, part: usize },
    /// A recovery helicopter's airframe.
    Heli,
}

/// What the scene of what stands still was last made for.
#[derive(Debug, Clone, PartialEq)]
struct StillKey {
    copies: [[f32; 4]; 9],
    sun: Vec3,
    loose: usize,
    /// The eye the plants were chosen about.
    eye: Vec3,
}

/// A chunk of Community Patch 4's plants (vegetation.rs `VegChunk`): its model, how far from the eye it is in the scene,
/// grass or trees, the rectangle it stands in and each plant's transform (`rows`) in the world's first copy.
struct Plants {
    chunk: usize,
    model: usize,
    reach: f32,
    grass: bool,
    stands: [f32; 2],
    half: [f32; 2],
    rows: Vec<[f32; 12]>,
}

/// The most plants in reach at once, wherever the eye is in a world `world_ft` across: for each square the eye may be in,
/// those of the chunks whose reach meets it (the world repeating round it).
fn plants_room(plants: &[Plants], world_ft: f32) -> usize {
    let side = ((world_ft / PLANTS_ROOM_FT).ceil() as usize).max(1);
    let mut near = vec![0usize; side * side];
    let half = PLANTS_ROOM_FT / 2.0;
    for p in plants {
        let reach = p.reach + PLANTS_STEP_FT;
        // How far the chunk's reach goes round its middle, in squares.
        let span = |k: usize| ((reach + p.half[k]) / PLANTS_ROOM_FT).ceil() + 1.0;
        if span(0) * 2.0 + 1.0 >= side as f32 || span(1) * 2.0 + 1.0 >= side as f32 {
            near.iter_mut().for_each(|n| *n += p.rows.len());
            continue;
        }
        let at = [0, 1].map(|k| (p.stands[k] / PLANTS_ROOM_FT).floor() as i64);
        for i in -(span(0) as i64)..=span(0) as i64 {
            for j in -(span(1) as i64)..=span(1) as i64 {
                let gap = |k: usize, c: i64| (((at[k] + c) as f32 * PLANTS_ROOM_FT + half - p.stands[k]).abs() - half - p.half[k]).max(0.0);
                if gap(0, i).hypot(gap(1, j)) <= reach {
                    let cell = |v: i64| v.rem_euclid(side as i64) as usize;
                    near[cell(at[1] + j) * side + cell(at[0] + i)] += p.rows.len();
                }
            }
        }
    }
    near.into_iter().max().unwrap_or(0)
}

/// The track's models as the rays see them, made as it loads (`RtBuilder::finish`).
pub(crate) struct RtBuilder<'a> {
    vertices: &'a [crate::renderer::Vertex],
    indices: &'a [u32],
    models: Vec<(Vec<Geom>, u64, bool)>,
    records: Vec<GeomRecord>,
    terrain: Option<usize>,
    objects: Vec<(usize, Mat4, u32, bool)>,
    movable: HashMap<u32, (usize, bool)>,
    keyframed: Vec<usize>,
    plants: Vec<Plants>,
    plants_cast: bool,
    world_ft: f32,
    forest: Vec<(usize, usize, bool, Vec<Mat4>)>,
    trucks: Vec<TruckModels>,
    heli: Option<usize>,
    moving_room: usize,
}

impl<'a> RtBuilder<'a> {
    /// A builder over the track's vertices and indices as uploaded, of a world `world_ft` across; `plants_cast` whether
    /// the plants and trees cast shadows by rays ("Ray-traced vegetation shadows").
    pub(crate) fn new(vertices: &'a [crate::renderer::Vertex], indices: &'a [u32], world_ft: f32, plants_cast: bool) -> RtBuilder<'a> {
        RtBuilder {
            vertices,
            indices,
            models: Vec::new(),
            records: Vec::new(),
            terrain: None,
            objects: Vec::new(),
            movable: HashMap::new(),
            keyframed: Vec::new(),
            plants: Vec::new(),
            plants_cast,
            world_ft,
            forest: Vec::new(),
            trucks: Vec::new(),
            heli: None,
            moving_room: 0,
        }
    }

    /// A model of `draws` (the solid ones: blended and added parts cast nothing and mirror nothing), its records, and
    /// whether it is made again as the race runs; None where nothing of it is solid.
    pub fn model(&mut self, draws: &[RtDraw], dynamic: bool) -> Option<usize> {
        let record = self.records.len() as u32;
        let mut geoms = Vec::new();
        let mut triangles = 0u64;
        for d in draws.iter().filter(|d| d.index_count >= 3 && d.base_vertex >= 0) {
            let count = d.index_count - d.index_count % 3;
            let Some(run) = self.indices.get(d.first_index as usize..(d.first_index + count) as usize) else { continue };
            let mut top = 0u32;
            let mut cutout = false;
            for &i in run {
                top = top.max(i);
                if let Some(v) = self.vertices.get(d.base_vertex as usize + i as usize) {
                    cutout |= (v.flags >> 18) & 1 != 0;
                }
            }
            if d.base_vertex as usize + top as usize >= self.vertices.len() {
                continue;
            }
            let flags = if cutout { GEOM_CUTOUT } else { 0 } | if d.ground { GEOM_GROUND } else { 0 };
            self.records.push(GeomRecord { first_index: d.first_index, base_vertex: d.base_vertex, texels: d.array as u32, flags });
            geoms.push(Geom {
                size: wgpu::BlasTriangleGeometrySizeDescriptor {
                    vertex_format: wgpu::VertexFormat::Float32x3,
                    vertex_count: top + 1,
                    index_format: Some(wgpu::IndexFormat::Uint32),
                    index_count: Some(count),
                    flags: if cutout { wgpu::AccelerationStructureGeometryFlags::empty() } else { wgpu::AccelerationStructureGeometryFlags::OPAQUE },
                },
                first_vertex: d.base_vertex as u32,
                first_index: d.first_index,
            });
            triangles += count as u64 / 3;
        }
        if geoms.is_empty() {
            self.records.truncate(record as usize);
            return None;
        }
        // A geometry's record is its instance's custom data plus its own place in the model (`geometry_index`).
        debug_assert_eq!(self.records.len() - record as usize, geoms.len());
        self.models.push((geoms, triangles, dynamic));
        Some(self.models.len() - 1)
    }

    /// The ground and its boxes, in every copy of the world in reach.
    pub fn terrain(&mut self, draws: &[RtDraw]) {
        self.terrain = self.model(draws, false);
    }

    /// A placed model's placements (instance slot, matrix as placed), turned to the sun where it faces the camera; one
    /// whose pose is keyframed is made again as it moves, and stands with what moves.
    pub fn object(&mut self, draws: &[RtDraw], placements: &[(u32, Mat4)], facing: bool, keyframed: bool, movable: &dyn Fn(u32) -> bool) {
        let Some(model) = self.model(draws, keyframed) else { return };
        if keyframed {
            self.keyframed.push(model);
        }
        for &(slot, m) in placements {
            if keyframed || movable(slot) {
                self.movable.insert(slot, (model, facing));
                self.moving_room += COPIES;
            }
            if !keyframed {
                self.objects.push((model, m, slot, facing));
            }
        }
    }

    /// Community Patch 4's casting plants: a layer's chunk `k` (vegetation.rs), in the scene out to `reach` feet from the
    /// eye, `grass` or trees, its instances' matrices.
    pub fn veg_chunk(&mut self, model: Option<usize>, k: usize, c: &crate::vegetation::VegChunk, reach: f32, grass: bool, matrices: impl Iterator<Item = Mat4>) {
        if let Some(model) = model {
            self.plants.push(Plants { chunk: k, model, reach, grass, stands: c.stands, half: c.half, rows: matrices.map(|m| rows(&m)).collect() });
        }
    }

    /// 4x4 Evolution's trees: a chunk of a model's (forest.rs `ForestRun` `run`), as cards turned to the sun or not.
    pub fn forest_run(&mut self, model: Option<usize>, run: usize, card: bool, matrices: Vec<Mat4>) {
        if let Some(model) = model {
            self.forest.push((run, model, card, matrices));
        }
    }

    /// A loaded truck model's parts.
    pub fn truck(&mut self, t: TruckModels) {
        self.trucks.push(t);
    }

    /// The recovery helicopter's airframe.
    pub fn heli(&mut self, draws: &[RtDraw]) {
        self.heli = self.model(draws, false);
    }

    /// Room among what moves for `n` more instances (the trucks' parts, the loose wheels, the helicopters).
    pub fn moving_room(&mut self, n: usize) {
        self.moving_room += n;
    }

    /// The structures on the card, each model's built: `vertices` and `indices` the track's (with `BLAS_INPUT` and
    /// `STORAGE`), `texels` its art as the rays read it.
    pub fn finish(mut self, d: &wgpu::Device, q: &wgpu::Queue, vertices: &wgpu::Buffer, indices: &wgpu::Buffer, texels: Texels) -> RtScene {
        for r in &mut self.records {
            r.texels = texels.firsts.get(r.texels as usize).copied().unwrap_or(0);
        }
        let mut record = 0u32;
        let models: Vec<Model> = self
            .models
            .into_iter()
            .map(|(geoms, triangles, dynamic)| {
                let blas = d.create_blas(
                    &wgpu::CreateBlasDescriptor {
                        label: Some("rays: model"),
                        flags: if dynamic { wgpu::AccelerationStructureFlags::PREFER_FAST_BUILD } else { wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE },
                        update_mode: wgpu::AccelerationStructureUpdateMode::Build,
                    },
                    wgpu::BlasGeometrySizeDescriptors::Triangles { descriptors: geoms.iter().map(|g| g.size.clone()).collect() },
                );
                let m = Model { blas, record, geoms, triangles };
                record += m.geoms.len() as u32;
                m
            })
            .collect();
        // Every model built as the track loads, a batch at a time.
        let mut start = 0;
        while start < models.len() {
            let mut end = start;
            let mut tris = 0u64;
            while end < models.len() && (end == start || tris + models[end].triangles <= BUILD_BATCH_TRIANGLES) {
                tris += models[end].triangles;
                end += 1;
            }
            let mut enc = d.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("rays: models") });
            let entries: Vec<wgpu::BlasBuildEntry> = models[start..end].iter().map(|m| m.entry(vertices, indices, 0)).collect();
            enc.build_acceleration_structures(entries.iter(), std::iter::empty());
            crate::queue_gate::submit(q, [enc.finish()]);
            start = end;
        }
        let still_room = self.terrain.map_or(0, |_| COPIES)
            + self.objects.len() * COPIES
            + plants_room(&self.plants, self.world_ft)
            + self.forest.iter().map(|f| f.3.len()).sum::<usize>();
        let limit = d.limits().max_tlas_instance_count as usize;
        let tlas = |label: &str, room: usize| {
            d.create_tlas(&wgpu::CreateTlasDescriptor {
                label: Some(label),
                max_instances: room.clamp(1, limit) as u32,
                flags: wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,
                update_mode: wgpu::AccelerationStructureUpdateMode::Build,
            })
        };
        let still = tlas("rays: what stands still", still_room);
        let moving = tlas("rays: what moves", self.moving_room + 64);
        use wgpu::util::DeviceExt;
        let none = [<GeomRecord as bytemuck::Zeroable>::zeroed()];
        let records = d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("rays: records"),
            contents: bytemuck::cast_slice(if self.records.is_empty() { &none[..] } else { &self.records[..] }),
            usage: wgpu::BufferUsages::STORAGE,
        });
        // The beams' maps, none mapped until `trace_beams` says so.
        let beam_map = d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("rays: beams' maps"),
            size: (BEAM_HEAD + (BEAM_SIDE as u64).pow(2) * BEAM_MAX as u64) * 4,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let beam_records = d.create_buffer(&wgpu::BufferDescriptor { label: Some("rays: beams"), size: (BEAM_MAX * std::mem::size_of::<BeamFrame>()) as u64, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let triangles: u64 = models.iter().map(|m| m.triangles).sum();
        let summary = format!(
            "{} models of {} triangles, room for {} instances standing still and {} moving, art at {} texels",
            models.len(),
            triangles,
            still_room,
            self.moving_room + 64,
            texels.side
        );
        RtScene {
            summary,
            bytes: triangles * BYTES_A_TRIANGLE + records.size() + (still_room + self.moving_room) as u64 * 64 + texels.bytes + beam_map.size(),
            beam_map,
            beam_records,
            beams: None,
            still,
            moving,
            records,
            vertices: vertices.clone(),
            indices: indices.clone(),
            atlas: texels.view,
            atlas_sampler: texels.sampler,
            models,
            terrain: self.terrain,
            objects: self.objects,
            movable: self.movable,
            keyframed: self.keyframed,
            plants: self.plants,
            plants_cast: self.plants_cast,
            forest: self.forest,
            trucks: self.trucks,
            heli: self.heli,
            dented: HashMap::new(),
            still_key: None,
            still_count: 0,
            moving_count: 0,
            part_instances: Vec::new(),
            first: true,
        }
    }
}

/// The track's art as the rays read it (rt_texels.wgsl): each texture array's layers resampled on the GPU once, as the
/// track loads, into a single `texture_2d_array` (`Rgba8UnormSrgb`) for hardware bilinear filtering and sRGB decode.
pub struct Texels {
    view: wgpu::TextureView,
    sampler: wgpu::Sampler,
    firsts: Vec<u32>,
    side: u32,
    bytes: u64,
}

impl Texels {
    /// The side a track of `layers` layers takes: the largest power of two to `TEXEL_SIDE` within the budget.
    pub fn side(layers: u64, limit: u64) -> u32 {
        let room = TEXEL_BUDGET.min(limit);
        let mut side = TEXEL_SIDE;
        while side > 8 && layers * (side as u64).pow(2) * 4 > room {
            side /= 2;
        }
        side
    }

    /// The hardware atlas of `arrays` (by draw array, the white one first: each texture, its width and height and its mips).
    pub fn new(d: &wgpu::Device, q: &wgpu::Queue, shaders: &mut crate::shader::Shaders, arrays: &[(wgpu::Texture, u32, u32, u32)]) -> Result<Texels, String> {
        let max_layers = d.limits().max_texture_array_layers.max(1);
        let layers: Vec<u32> = arrays.iter().map(|a| a.0.depth_or_array_layers()).collect();
        let mut firsts = Vec::with_capacity(arrays.len());
        let mut at = 0u32;
        for &n in &layers {
            if at.saturating_add(n) <= max_layers {
                firsts.push(at);
                at += n;
            } else {
                // Past the device's layer limit: fall back to layer 0 (white).
                firsts.push(0);
            }
        }
        let total = at.max(1);
        let side = Self::side(total as u64, TEXEL_BUDGET);
        let bytes = total as u64 * (side as u64).pow(2) * 4;
        let tex = d.create_texture(&wgpu::TextureDescriptor {
            label: Some("rays: atlas"),
            size: wgpu::Extent3d { width: side, height: side, depth_or_array_layers: total },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING,
            view_formats: &[wgpu::TextureFormat::Rgba8UnormSrgb],
        });
        // Each view says what it is for: a view takes the texture's usages otherwise, and the sRGB one cannot be stored to
        // (wgpu's validation stopped every ray-traced race as it loaded).
        let storage_view = tex.create_view(&wgpu::TextureViewDescriptor {
            format: Some(wgpu::TextureFormat::Rgba8Unorm),
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            usage: Some(wgpu::TextureUsages::STORAGE_BINDING),
            ..Default::default()
        });
        let read_view = tex.create_view(&wgpu::TextureViewDescriptor {
            format: Some(wgpu::TextureFormat::Rgba8UnormSrgb),
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            usage: Some(wgpu::TextureUsages::TEXTURE_BINDING),
            ..Default::default()
        });
        let module = shaders.module(d, crate::shader::RT_TEXELS, &[])?;
        let entry = |binding: u32, ty: wgpu::BindingType| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::COMPUTE, ty, count: None };
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("rays: atlas"),
            entries: &[
                entry(0, wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2Array, multisampled: false }),
                entry(1, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
                entry(2, wgpu::BindingType::StorageTexture { access: wgpu::StorageTextureAccess::WriteOnly, format: wgpu::TextureFormat::Rgba8Unorm, view_dimension: wgpu::TextureViewDimension::D2Array }),
                entry(3, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }),
            ],
        });
        let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("rays: atlas"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        let pipeline = d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some("rays: atlas"), layout: Some(&pl), module: &module, entry_point: Some("resample"), compilation_options: Default::default(), cache: crate::pipeline_cache::get(d) });
        let sampler = d.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("rays: atlas"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let mut enc = d.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("rays: atlas") });
        {
            use wgpu::util::DeviceExt;
            let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("rays: atlas"), timestamp_writes: None });
            pass.set_pipeline(&pipeline);
            let mut written = 0u32;
            for ((src, w, h, mips), (&first, &n)) in arrays.iter().zip(firsts.iter().zip(&layers)) {
                if n == 0 || (first == 0 && written > 0) || first + n > total {
                    continue;
                }
                written += n;
                let level = ((*w.max(h) as f32) / side as f32).log2().clamp(0.0, mips.saturating_sub(1) as f32);
                let job: [u32; 4] = [first, n, side, level.to_bits()];
                let uniform = d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("rays: atlas job"), contents: bytemuck::cast_slice(&job), usage: wgpu::BufferUsages::UNIFORM });
                let view = src.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() });
                let group = d.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("rays: atlas"),
                    layout: &layout,
                    entries: &[
                        wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                        wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&sampler) },
                        wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&storage_view) },
                        wgpu::BindGroupEntry { binding: 3, resource: uniform.as_entire_binding() },
                    ],
                });
                pass.set_bind_group(0, &group, &[]);
                pass.dispatch_workgroups(side.div_ceil(8), side.div_ceil(8), n);
            }
        }
        crate::queue_gate::submit(q, [enc.finish()]);
        Ok(Texels { view: read_view, sampler, firsts, side, bytes })
    }
}

/// The bindings over the given resources (`layout_entries`).
fn entries<'a>(
    still: &'a wgpu::Tlas,
    moving: &'a wgpu::Tlas,
    records: &'a wgpu::Buffer,
    vertices: &'a wgpu::Buffer,
    indices: &'a wgpu::Buffer,
    atlas: &'a wgpu::TextureView,
    atlas_sampler: &'a wgpu::Sampler,
) -> Vec<wgpu::BindGroupEntry<'a>> {
    vec![
        wgpu::BindGroupEntry { binding: FIRST_BINDING, resource: still.as_binding() },
        wgpu::BindGroupEntry { binding: FIRST_BINDING + 1, resource: moving.as_binding() },
        wgpu::BindGroupEntry { binding: FIRST_BINDING + 2, resource: records.as_entire_binding() },
        wgpu::BindGroupEntry { binding: FIRST_BINDING + 3, resource: vertices.as_entire_binding() },
        wgpu::BindGroupEntry { binding: FIRST_BINDING + 4, resource: indices.as_entire_binding() },
        wgpu::BindGroupEntry { binding: FIRST_BINDING + 5, resource: wgpu::BindingResource::TextureView(atlas) },
        wgpu::BindGroupEntry { binding: FIRST_BINDING + 6, resource: wgpu::BindingResource::Sampler(atlas_sampler) },
    ]
}

/// What the rays read where a race traces none (a card that can trace, its switches off, the menus): an empty scene, so
/// the view's group has its bindings.
pub struct RtEmpty {
    tlas: wgpu::Tlas,
    records: wgpu::Buffer,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    atlas: wgpu::TextureView,
    atlas_sampler: wgpu::Sampler,
    /// The beams' maps' head alone: no beam mapped; and one beam, never read.
    beam_map: wgpu::Buffer,
    beam_records: wgpu::Buffer,
}

impl RtEmpty {
    pub fn new(d: &wgpu::Device, q: &wgpu::Queue) -> RtEmpty {
        let tlas = d.create_tlas(&wgpu::CreateTlasDescriptor { label: Some("rays: none"), max_instances: 1, flags: wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE, update_mode: wgpu::AccelerationStructureUpdateMode::Build });
        let mut enc = d.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("rays: none") });
        enc.build_acceleration_structures(std::iter::empty(), std::iter::once(&tlas));
        crate::queue_gate::submit(q, [enc.finish()]);
        let buf = |label: &str, size: u64| d.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage: wgpu::BufferUsages::STORAGE, mapped_at_creation: false });
        // One 1x1 white layer in the hardware texture array.
        let tex = d.create_texture(&wgpu::TextureDescriptor {
            label: Some("rays: no atlas"),
            size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        q.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            &[255, 255, 255, 255],
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4), rows_per_image: Some(1) },
            wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
        );
        let atlas = tex.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() });
        let atlas_sampler = d.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("rays: no atlas"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        use wgpu::util::DeviceExt;
        let beam_map = d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("rays: no beams"), contents: &[0u8; BEAM_HEAD as usize * 4], usage: wgpu::BufferUsages::STORAGE });
        let beam_records = buf("rays: no beams", std::mem::size_of::<BeamFrame>() as u64);
        RtEmpty { tlas, records: buf("rays: no records", 16), vertices: buf("rays: no vertices", VERTEX_BYTES), indices: buf("rays: no indices", 12), atlas, atlas_sampler, beam_map, beam_records }
    }

    /// A buffer for a storage binding nothing reads where a race traces none.
    pub fn unread(&self) -> &wgpu::Buffer {
        &self.records
    }

    /// The rays' entries for it (`layout_entries`).
    pub fn entries(&self) -> Vec<wgpu::BindGroupEntry<'_>> {
        entries(&self.tlas, &self.tlas, &self.records, &self.vertices, &self.indices, &self.atlas, &self.atlas_sampler)
    }

    /// The view's group's entries for it: the rays', the beams' maps and the beams.
    pub fn view_entries(&self) -> Vec<wgpu::BindGroupEntry<'_>> {
        let mut e = self.entries();
        e.push(wgpu::BindGroupEntry { binding: BEAM_BINDING, resource: self.beam_map.as_entire_binding() });
        e.push(wgpu::BindGroupEntry { binding: BEAM_BINDING + 1, resource: self.beam_records.as_entire_binding() });
        e
    }
}

/// A race's scenes as the rays see them (`RtBuilder`), made again as they change (`frame`).
pub struct RtScene {
    still: wgpu::Tlas,
    moving: wgpu::Tlas,
    records: wgpu::Buffer,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    atlas: wgpu::TextureView,
    atlas_sampler: wgpu::Sampler,
    models: Vec<Model>,
    terrain: Option<usize>,
    /// The placed models that stand still as placed: model, matrix, instance slot, facing.
    objects: Vec<(usize, Mat4, u32, bool)>,
    /// The slots that may move (come loose, or keyframed): their model and whether it faces the camera.
    movable: HashMap<u32, (usize, bool)>,
    keyframed: Vec<usize>,
    /// The casting plants, and whether they and the trees cast by rays (else only the reflections' rays meet them).
    plants: Vec<Plants>,
    plants_cast: bool,
    /// The trees: run, model, card, instances.
    forest: Vec<(usize, usize, bool, Vec<Mat4>)>,
    trucks: Vec<TruckModels>,
    heli: Option<usize>,
    /// The dented bodies' own structures, by the frame's truck: the generation built, its model, the structure.
    dented: HashMap<usize, (u64, usize, wgpu::Blas)>,
    still_key: Option<StillKey>,
    still_count: usize,
    moving_count: usize,
    /// Where each of the frame's parts (`RtFrame::parts`) went among what moves this frame, `u32::MAX` for none: a
    /// truck's lamps' rays pass through its own parts (`truck_instances`, rt_beams.wgsl).
    part_instances: Vec<u32>,
    first: bool,
    /// The beams' maps (`BEAM_BINDING`), the frame's beams, and the pass that traces them (`make_beams`, `trace_beams`).
    beam_map: wgpu::Buffer,
    beam_records: wgpu::Buffer,
    beams: Option<BeamPass>,
    /// The video memory it takes, about.
    pub bytes: u64,
    /// What it holds, for the load's report.
    pub summary: String,
}

/// The pass that traces the beams' maps (rt_beams.wgsl), of the frame's beams (`RtScene::beam_records`).
struct BeamPass {
    pipeline: wgpu::ComputePipeline,
    group: wgpu::BindGroup,
}

/// What the scenes are made from this frame (renderer.rs `render`).
pub struct RtFrame<'a> {
    /// The world's copies (view.wgsl `copies`): x, z offset, scene feet; w 1 where drawn.
    pub copies: &'a [[f32; 4]; 9],
    /// The way to the sun (scene).
    pub sun: Vec3,
    /// The placed models that came loose and the keyframed ones (renderer.rs `ShadowFrames::loose`): by slot, its matrix.
    pub loose: &'a HashMap<u32, (Mat4, usize, f32)>,
    /// What moves of the trucks and helicopters, each with its matrix (scene).
    pub parts: &'a [(RtPart, Mat4)],
    /// The dented bodies' vertices (truck_parts.rs `dented`), and each one's generation.
    pub dented: &'a HashMap<usize, (usize, wgpu::Buffer)>,
    pub dent_gens: &'a HashMap<usize, u64>,
    /// A keyframed model's pose changed.
    pub keyframes_moved: bool,
    /// A trees' chunk moved or turned on or off.
    pub chunks_moved: bool,
    /// The race camera (scene), which the plants are chosen about.
    pub eye: Vec3,
    pub veg: Option<&'a crate::vegetation::Vegetation>,
    pub forest: Option<&'a crate::forest::Forest>,
}

impl RtScene {
    /// The rays' entries for it (`layout_entries`): the view's group's, or the post passes' group 1's.
    pub fn entries(&self) -> Vec<wgpu::BindGroupEntry<'_>> {
        entries(&self.still, &self.moving, &self.records, &self.vertices, &self.indices, &self.atlas, &self.atlas_sampler)
    }

    /// The view's group's entries for it: the rays', the beams' maps and the beams.
    pub fn view_entries(&self) -> Vec<wgpu::BindGroupEntry<'_>> {
        let mut e = self.entries();
        e.push(wgpu::BindGroupEntry { binding: BEAM_BINDING, resource: self.beam_map.as_entire_binding() });
        e.push(wgpu::BindGroupEntry { binding: BEAM_BINDING + 1, resource: self.beam_records.as_entire_binding() });
        e
    }

    /// The pass that traces the beams' maps, for a race whose lamps' light is traced. Where it cannot be made, every
    /// beam traces its own rays, as it did before.
    pub fn make_beams(&mut self, d: &wgpu::Device, shaders: &mut crate::shader::Shaders) {
        let built = (|| -> Result<BeamPass, String> {
            let module = shaders.module(d, crate::shader::RT_BEAMS, &[])?;
            let storage = |read_only: bool| wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only }, has_dynamic_offset: false, min_binding_size: None };
            let entries: Vec<wgpu::BindGroupLayoutEntry> = layout_entries(wgpu::ShaderStages::COMPUTE)
                .into_iter()
                .chain([
                    wgpu::BindGroupLayoutEntry { binding: BEAM_BINDING, visibility: wgpu::ShaderStages::COMPUTE, ty: storage(false), count: None },
                    wgpu::BindGroupLayoutEntry { binding: BEAM_BINDING + 1, visibility: wgpu::ShaderStages::COMPUTE, ty: storage(true), count: None },
                ])
                .collect();
            let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("rays: beams"), entries: &entries });
            let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("rays: beams"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
            let pipeline = d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some("rays: beams"), layout: Some(&pl), module: &module, entry_point: Some("trace"), compilation_options: Default::default(), cache: crate::pipeline_cache::get(d) });
            let group = d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("rays: beams"), layout: &layout, entries: &self.view_entries() });
            Ok(BeamPass { pipeline, group })
        })();
        match built {
            Ok(p) => self.beams = Some(p),
            Err(e) => eprintln!("ray tracing: the beams' maps: {e}"),
        }
    }

    /// This frame's beams' maps into `encoder`, after the scenes are made (`frame`) and before the beams are drawn; the
    /// beams past `BEAM_MAX` (or all, where the pass could not be made) trace their own rays. Returns how many are
    /// mapped: the first of `beams`.
    pub fn trace_beams(&self, q: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, beams: &[BeamFrame], timer: Option<&crate::timing::GpuTimer>) -> usize {
        let n = if self.beams.is_some() { beams.len().min(BEAM_MAX) } else { 0 };
        let lighting = surface_light_end(&beams[..n]);
        q.write_buffer(&self.beam_map, 0, bytemuck::cast_slice(&[n as u32, lighting as u32]));
        let Some(p) = self.beams.as_ref().filter(|_| n > 0) else { return 0 };
        q.write_buffer(&self.beam_records, 0, bytemuck::cast_slice(&beams[..n]));
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("rays: beams"), timestamp_writes: timer.and_then(|t| t.begin_compute(crate::timing::RAYS)) });
        pass.set_pipeline(&p.pipeline);
        pass.set_bind_group(0, &p.group, &[]);
        pass.dispatch_workgroups(BEAM_SIDE.div_ceil(8), BEAM_SIDE.div_ceil(8), n as u32);
        n
    }

    /// The instances among what moves this frame that the frame's parts `parts` went to (one truck's, which come
    /// together), first and past the last; None where none went in.
    pub fn truck_instances(&self, parts: std::ops::Range<usize>) -> Option<(u32, u32)> {
        let placed = self.part_instances.get(parts)?.iter().copied().filter(|&i| i != u32::MAX);
        let (lo, hi) = placed.fold((u32::MAX, 0), |(lo, hi), i| (lo.min(i), hi.max(i + 1)));
        (lo < hi).then_some((lo, hi))
    }

    /// Whether the beams' maps are traced (`make_beams`): then the trucks' lamps can light what they fall on.
    pub fn maps_beams(&self) -> bool {
        self.beams.is_some()
    }

    /// How many instances each scene holds now (still, moving).
    pub fn counts(&self) -> (usize, usize) {
        (self.still_count, self.moving_count)
    }

    /// This frame's scenes into `encoder`, before the passes that read them: what moves always, what stands still where
    /// it changed; a keyframed model's structure again as its pose changed, a dented body's as it was dented.
    pub fn frame(&mut self, d: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, f: &RtFrame) {
        let key = StillKey { copies: *f.copies, sun: f.sun, loose: f.loose.len(), eye: f.eye };
        let still_changed = match &self.still_key {
            None => true,
            Some(k) => {
                let went = !self.plants.is_empty() && (k.eye.x - f.eye.x).hypot(k.eye.z - f.eye.z) > PLANTS_STEP_FT;
                k.copies != key.copies || k.loose != key.loose || k.sun.angle_between(key.sun) > SUN_TURN_RAD || f.chunks_moved || went
            }
        };
        if still_changed {
            self.fill_still(&key, f);
            self.still_key = Some(key);
        }
        // The dented bodies' structures, made again as they were dented; those no longer dented let go.
        self.dented.retain(|truck, _| f.dented.contains_key(truck));
        let mut dented_now: Vec<usize> = Vec::new();
        for (part, _) in f.parts {
            let RtPart::Dented { truck, model } = *part else { continue };
            let Some(body) = self.trucks.get(model).and_then(|t| t.body) else { continue };
            let gen = f.dent_gens.get(&truck).copied().unwrap_or(0);
            let fresh = self.dented.get(&truck).is_none_or(|(g, m, _)| *g != gen || *m != model);
            if fresh {
                let blas = d.create_blas(
                    &wgpu::CreateBlasDescriptor { label: Some("rays: dented body"), flags: wgpu::AccelerationStructureFlags::PREFER_FAST_BUILD, update_mode: wgpu::AccelerationStructureUpdateMode::Build },
                    wgpu::BlasGeometrySizeDescriptors::Triangles { descriptors: self.models[body].geoms.iter().map(|g| g.size.clone()).collect() },
                );
                self.dented.insert(truck, (gen, model, blas));
                dented_now.push(truck);
            }
        }
        self.fill_moving(f);
        let mut entries: Vec<wgpu::BlasBuildEntry> = Vec::new();
        if f.keyframes_moved || self.first {
            entries.extend(self.keyframed.iter().map(|&m| self.models[m].entry(&self.vertices, &self.indices, 0)));
        }
        for truck in &dented_now {
            let (Some((_, model, blas)), Some((_, buf))) = (self.dented.get(truck), f.dented.get(truck)) else { continue };
            let Some(t) = self.trucks.get(*model) else { continue };
            let Some(body) = t.body.map(|b| &self.models[b]) else { continue };
            entries.push(wgpu::BlasBuildEntry {
                blas,
                geometry: wgpu::BlasGeometries::TriangleGeometries(
                    body.geoms
                        .iter()
                        .map(|g| wgpu::BlasTriangleGeometry {
                            size: &g.size,
                            vertex_buffer: buf,
                            first_vertex: g.first_vertex.saturating_sub(t.body_first_vertex),
                            vertex_stride: VERTEX_BYTES,
                            index_buffer: Some(&self.indices),
                            first_index: Some(g.first_index),
                            transform_buffer: None,
                            transform_buffer_offset: None,
                        })
                        .collect(),
                ),
            });
        }
        if still_changed {
            encoder.build_acceleration_structures(entries.iter(), [&self.still, &self.moving]);
        } else {
            encoder.build_acceleration_structures(entries.iter(), [&self.moving]);
        }
        self.first = false;
    }

    /// What stands still: the ground and the placed models in every copy in reach, the plants and the trees at theirs.
    fn fill_still(&mut self, key: &StillKey, f: &RtFrame) {
        let facing = sun_facing(key.sun);
        let room = self.still.get().len();
        let mut n = 0usize;
        let models = &self.models;
        let still = &mut self.still;
        let mut put = |model: usize, m: Mat4, mask: u8| {
            if n < room {
                let md = &models[model];
                still[n] = Some(wgpu::TlasInstance::new(&md.blas, rows(&m), md.record, mask));
                n += 1;
            }
        };
        for c in key.copies.iter().filter(|c| c[3] > 0.5) {
            let shift = Mat4::from_translation(Vec3::new(c[0], 0.0, c[1]));
            if let Some(t) = self.terrain {
                put(t, shift, MASK_WORLD);
            }
            for &(model, m, slot, faces) in &self.objects {
                if f.loose.contains_key(&slot) {
                    continue;
                }
                if faces {
                    put(model, shift * m * facing, MASK_CARDS);
                } else {
                    put(model, shift * m, MASK_WORLD);
                }
            }
        }
        if let Some(fo) = f.forest {
            for (run, model, card, matrices) in &self.forest {
                let shift = fo.run_shift(*run).filter(|s| s.iter().all(|v| v.is_finite())).unwrap_or([0.0; 2]);
                let shift = Mat4::from_translation(Vec3::new(shift[0], 0.0, shift[1]));
                for m in matrices {
                    let cast = |mask: u8| if self.plants_cast { mask } else { MASK_UNCAST };
                    if *card {
                        put(*model, shift * *m * facing, cast(MASK_CARDS));
                    } else {
                        put(*model, shift * *m, cast(MASK_WORLD));
                    }
                }
            }
        }
        if let Some(v) = f.veg {
            for p in &self.plants {
                let mask = if !self.plants_cast { MASK_UNCAST } else if p.grass { MASK_GRASS } else { MASK_WORLD };
                let Some((shift, _)) = v.chunk_now(p.chunk).filter(|(s, edge)| *edge <= p.reach + PLANTS_STEP_FT && s[0].is_finite()) else { continue };
                let md = &models[p.model];
                for r in &p.rows {
                    if n >= room {
                        break;
                    }
                    let mut r = *r;
                    r[3] += shift[0];
                    r[11] += shift[1];
                    still[n] = Some(wgpu::TlasInstance::new(&md.blas, r, md.record, mask));
                    n += 1;
                }
            }
        }
        for k in n..self.still_count.min(room) {
            self.still[k] = None;
        }
        self.still_count = n;
    }

    /// What moves this frame: the trucks' parts and the helicopters, then the loose and keyframed models in every copy
    /// in reach.
    fn fill_moving(&mut self, f: &RtFrame) {
        let facing = sun_facing(f.sun);
        let room = self.moving.get().len();
        let mut n = 0usize;
        let models = &self.models;
        let moving = &mut self.moving;
        let mut put = |blas: &wgpu::Blas, record: u32, m: Mat4, mask: u8| -> u32 {
            if n < room {
                moving[n] = Some(wgpu::TlasInstance::new(blas, rows(&m), record, mask));
                n += 1;
                (n - 1) as u32
            } else {
                u32::MAX
            }
        };
        let mut part_instances = Vec::with_capacity(f.parts.len());
        for &(part, m) in f.parts {
            let model = match part {
                RtPart::Body { model } => self.trucks.get(model).and_then(|t| t.body),
                RtPart::Wheel { model, wheel } => self.trucks.get(model).and_then(|t| t.wheels.get(wheel).copied().flatten()),
                RtPart::Axle { model, axle } => self.trucks.get(model).and_then(|t| t.axles.get(axle).copied().flatten()),
                RtPart::Part { model, part } => self.trucks.get(model).and_then(|t| t.parts.get(part).copied().flatten()),
                RtPart::Heli => self.heli,
                RtPart::Dented { truck, model } => {
                    let placed = match (self.dented.get(&truck), self.trucks.get(model).and_then(|t| t.body)) {
                        (Some((_, _, blas)), Some(body)) => put(blas, models[body].record, m, MASK_TRUCKS),
                        _ => u32::MAX,
                    };
                    part_instances.push(placed);
                    continue;
                }
            };
            part_instances.push(model.map_or(u32::MAX, |k| put(&models[k].blas, models[k].record, m, MASK_TRUCKS)));
        }
        for c in f.copies.iter().filter(|c| c[3] > 0.5) {
            let shift = Mat4::from_translation(Vec3::new(c[0], 0.0, c[1]));
            for (slot, (m, _, _)) in f.loose {
                let Some(&(model, faces)) = self.movable.get(slot) else { continue };
                let md = &models[model];
                if faces {
                    put(&md.blas, md.record, shift * *m * facing, MASK_CARDS);
                } else {
                    put(&md.blas, md.record, shift * *m, MASK_WORLD);
                }
            }
        }
        for k in n..self.moving_count.min(room) {
            self.moving[k] = None;
        }
        self.moving_count = n;
        self.part_instances = part_instances;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A card turned to the sun shows it its face: its +z along the sun's way across the ground, its up kept.
    #[test]
    fn a_card_turns_its_face_to_the_sun() {
        let to_sun = Vec3::new(0.6, 0.64, -0.48).normalize();
        let m = sun_facing(to_sun);
        let z = m.transform_vector3(Vec3::Z);
        let flat = Vec3::new(to_sun.x, 0.0, to_sun.z).normalize();
        assert!((z - flat).length() < 1e-5, "{z:?}");
        assert!((m.transform_vector3(Vec3::Y) - Vec3::Y).length() < 1e-6);
        // As world.wgsl `face` turns a vertex toward the camera.
        let (s, c) = (flat.x, flat.z);
        let v = Vec3::new(0.3, 1.0, -2.0);
        let faced = Vec3::new(v.x * c + v.z * s, v.y, v.z * c - v.x * s);
        assert!((m.transform_vector3(v) - faced).length() < 1e-5);
        // The sun overhead leaves it as placed.
        assert_eq!(sun_facing(Vec3::Y), Mat4::IDENTITY);
    }

    /// The room for the plants is the most in reach of any one place, not all the track's.
    #[test]
    fn the_masks_are_the_shaders() {
        let wgsl = include_str!("shaders/rt.wgsl");
        for (name, mask) in [("WORLD", MASK_WORLD), ("CARDS", MASK_CARDS), ("TRUCKS", MASK_TRUCKS), ("UNCAST", MASK_UNCAST), ("GRASS", MASK_GRASS)] {
            assert!(wgsl.contains(&format!("const RT_MASK_{name}: u32 = {mask}u;")), "{name}");
        }
    }

    #[test]
    fn the_plants_room_is_what_one_place_reaches() {
        let at = |x: f32, z: f32, count: usize, reach: f32| Plants { chunk: 0, model: 0, reach, grass: false, stands: [x, z], half: [100.0, 100.0], rows: vec![[0.0; 12]; count] };
        // Two thickets a world's half apart, never in reach together; two by one another are.
        assert_eq!(plants_room(&[at(100.0, -100.0, 5, 500.0), at(4200.0, -4200.0, 7, 500.0)], 8192.0), 7);
        assert_eq!(plants_room(&[at(100.0, -100.0, 5, 500.0), at(400.0, -100.0, 7, 500.0)], 8192.0), 12);
        // Across the world's edge, where it repeats; and with no end to its reach, always.
        assert_eq!(plants_room(&[at(100.0, -100.0, 5, 500.0), at(8100.0, -8100.0, 7, 500.0)], 8192.0), 12);
        assert_eq!(plants_room(&[at(100.0, -100.0, 5, 500.0), at(4200.0, -4200.0, 7, 1e9)], 8192.0), 12);
        assert_eq!(plants_room(&[], 8192.0), 0);
    }

    /// An instance's transform is the matrix's top three rows.
    #[test]
    fn a_transform_is_three_rows() {
        let m = Mat4::from_translation(Vec3::new(1.0, 2.0, 3.0)) * Mat4::from_rotation_y(0.5);
        let r = rows(&m);
        let p = Vec3::new(4.0, -1.0, 2.0);
        let q = m.transform_point3(p);
        for k in 0..3 {
            let row = &r[k * 4..k * 4 + 4];
            assert!((row[0] * p.x + row[1] * p.y + row[2] * p.z + row[3] - q[k]).abs() < 1e-5);
        }
    }

    /// A card without what the rays need traces nothing; one with all of it does.
    #[test]
    fn tracing_needs_the_features_and_the_room() {
        let mut limits = wgpu::Limits { max_acceleration_structures_per_shader_stage: 16, max_tlas_instance_count: 1 << 24, ..Default::default() };
        assert!(can_trace(features(), &limits));
        assert!(!can_trace(wgpu::Features::empty(), &limits));
        limits.max_tlas_instance_count = 1 << 10;
        assert!(!can_trace(features(), &limits));
    }

    /// The rays' texels keep the largest side that fits the budget and the card's buffers.
    #[test]
    fn the_texels_shrink_to_fit() {
        assert_eq!(Texels::side(300, u64::MAX), 256);
        assert_eq!(Texels::side(1000, u64::MAX), 128);
        assert_eq!(Texels::side(300, 8 << 20), 64);
        assert_eq!(Texels::side(1 << 30, u64::MAX), 8);
    }
}
