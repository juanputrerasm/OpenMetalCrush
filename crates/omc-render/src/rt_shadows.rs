//! OMC only (user, 2026-12-07; not in OpenMTM2): the sun's shadows of solid things by ray queries, where the graphics
//! card has them (wgpu's `EXPERIMENTAL_RAY_QUERY`: Vulkan, Direct3D 12 and Metal alike, no code per vendor). Options,
//! Display, "Ray-traced shadows"; off by default, from the next start (the device is asked for ray queries as it opens).
//!
//! The lit materials' `sun_shadow` (view.wgsl, `RT_SHADOWS`) casts one ray from each point toward the sun into the
//! acceleration structures built here and multiplies its answer into the cascades' (shadows.rs). What goes in is what
//! the cascades would draw and is solid:
//!
//! - the placed models that are not turned to the camera nor keyframed, in the copy of the world the camera is over
//!   (the cascades' `offset`), and what the simulation moved where it now stands;
//! - with Natural light the ground, in every copy of the world drawn, by its fine level in the camera's copy;
//! - the trucks' bodies, wheels and axles.
//!
//! A cut-out (a texture's see-through texels: trees, fences, signs) has no shape a ray could see without reading its
//! texture, so for the sun its draws stay in the cascades, as do the keyframed models, Community Patch 4's vegetation
//! and 4x4 Evolution's forest. The cascades then hold only those (`Renderer::load_track_with`), and the picture takes
//! the darker of the two.
//!
//! The occlusion, the bounced light and the reflections see the cut-outs too (user, 2026-12-08): a placed model's
//! cut-out runs, and every run of a model turned to the camera, are a mesh of their own (`Run::cut`: not opaque), on
//! the instance mask `MASK_CUT`; the shadow rays trace `MASK_SOLID` alone, the others both, and a candidate hit on a
//! cut-out counts only where the atlas's texel there is not see-through (view.wgsl `rt_cut_solid`). A model turned to
//! the camera is turned so each frame (`RtScene::build`'s `eye`), as world.wgsl `facing_turn` turns it.
//!
//! Each mesh's bottom level structure is built once, in the first frame's encoder; the top level is built again every
//! frame from the instances' matrices (a few thousand at most: the GPU's work is small beside the picture's).
//!
//! Ray-traced global illumination and reflections (user, 2026-12-07; view.wgsl `RT_HIT`) read the surface a ray hits:
//! each instance's custom data is its mesh's first entry in the run table (`run_table`), the hit's geometry index the
//! run in it, which gives the triangle's indices and vertices in the track's own buffers and the run's texture array's
//! first layer in the atlas (`atlas`): every texture of the track shrunk to 256, 128 or 64 texels a side, the largest
//! that fits `ATLAS_BUDGET` (sharper reflections where the track's textures are few).

use glam::{Mat4, Vec3};

/// One run of the track's indices in a mesh: as a `Draw` has it, with how many vertices its indices reach.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Run {
    pub first_index: u32,
    pub index_count: u32,
    pub base_vertex: u32,
    /// The largest index in the run, plus one.
    pub vertex_count: u32,
    /// The texture array its draw takes (renderer.rs `Draw::array`: 0 the white one), for the run table.
    pub array: u32,
    /// A cut-out's run (or one of a model turned to the camera): not opaque, its texture's alpha read at each hit.
    pub cut: bool,
}

/// The instance masks: what is solid (every ray, the shadows' too) and the cut-outs (all but the shadows').
pub const MASK_SOLID: u8 = 1;
pub const MASK_CUT: u8 = 2;

/// A mesh for the acceleration structures, by its runs; the track's runs index the one vertex buffer.
pub type MeshRuns = Vec<Run>;

/// What a track gives the ray-traced shadows as it loads (`RtScene::new`).
#[derive(Debug, Default)]
pub struct RtInput {
    /// The meshes; the others refer to them by index.
    pub meshes: Vec<MeshRuns>,
    /// Each placed model's instances: the mesh and the instance slot with its matrix in the world's first copy, and
    /// whether it turns to the camera.
    pub statics: Vec<(u32, u32, Mat4, bool)>,
    /// The ground: its fine level's mesh (the camera's copy), and its own (the other copies).
    pub ground: Option<(Option<u32>, u32)>,
    /// Each truck model's parts: body, four wheels, two axles.
    pub trucks: Vec<[Option<u32>; 7]>,
    /// How many trucks' parts a frame can place.
    pub truck_capacity: usize,
}

/// A truck part placed this frame: the truck model, its part (0 body, 1 to 4 the wheels, 5 and 6 the axles), its
/// matrix in the scene.
pub type PlacedPart = (usize, usize, Mat4);

/// The acceleration structures of a track.
pub struct RtScene {
    blases: Vec<wgpu::Blas>,
    sizes: Vec<Vec<wgpu::BlasTriangleGeometrySizeDescriptor>>,
    meshes: Vec<MeshRuns>,
    pub tlas: wgpu::Tlas,
    statics: Vec<(u32, u32, Mat4, bool)>,
    /// Each mesh's instance mask (`MASK_CUT` where its runs are cut-outs).
    masks: Vec<u8>,
    ground: Option<(Option<u32>, u32)>,
    trucks: Vec<[Option<u32>; 7]>,
    /// The bottom levels are built (the first frame's encoder).
    built: bool,
    /// Instances placed last frame, to clear those no longer placed.
    placed: usize,
    /// Each mesh's first entry in the run table (`run_table`), its instances' custom data.
    firsts: Vec<u32>,
    /// The surfaces' tables, where the race reads hits (global illumination, reflections).
    pub hit: Option<HitTables>,
    pub bytes: u64,
}

/// Whether `adapter` can trace rays from the lit materials.
pub fn supported(adapter: &wgpu::Adapter) -> bool {
    adapter.features().contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY)
}

/// The run of `indices` a draw covers, with the vertices it reaches (None for an empty one).
pub fn run_of(indices: &[u32], first_index: u32, index_count: u32, base_vertex: i32) -> Option<Run> {
    let slice = indices.get(first_index as usize..(first_index + index_count) as usize)?;
    let max = slice.iter().copied().max()?;
    (index_count >= 3 && base_vertex >= 0).then_some(Run { first_index, index_count: index_count - index_count % 3, base_vertex: base_vertex as u32, vertex_count: max + 1, array: 0, cut: false })
}

/// A matrix as the top level takes it: its first three rows.
pub fn rows(m: Mat4) -> [f32; 12] {
    let t = m.transpose().to_cols_array();
    let mut r = [0.0; 12];
    r.copy_from_slice(&t[..12]);
    r
}

/// The vertex buffer's stride and the place of the position in it (`renderer::Vertex`: the position first).
pub struct VertexLayout {
    pub stride: u64,
}

impl RtScene {
    /// A track's structures from `input`, over the track's `vertices` and `indices` (made with `BLAS_INPUT`).
    pub fn new(d: &wgpu::Device, input: RtInput) -> RtScene {
        let mut bytes = 0u64;
        let sizes: Vec<Vec<wgpu::BlasTriangleGeometrySizeDescriptor>> = input
            .meshes
            .iter()
            .map(|runs| {
                runs.iter()
                    .map(|r| wgpu::BlasTriangleGeometrySizeDescriptor {
                        vertex_format: wgpu::VertexFormat::Float32x3,
                        vertex_count: r.vertex_count,
                        index_format: Some(wgpu::IndexFormat::Uint32),
                        index_count: Some(r.index_count),
                        // A cut-out's hits are offered to the shader as candidates (`rt_cut_solid`).
                        flags: if r.cut { wgpu::AccelerationStructureGeometryFlags::empty() } else { wgpu::AccelerationStructureGeometryFlags::OPAQUE },
                    })
                    .collect()
            })
            .collect();
        let blases: Vec<wgpu::Blas> = sizes
            .iter()
            .map(|s| {
                // A rough count for the load report: a node of 64 bytes a triangle.
                bytes += s.iter().map(|g| g.index_count.unwrap_or(0) as u64 / 3 * 64).sum::<u64>();
                d.create_blas(
                    &wgpu::CreateBlasDescriptor { label: Some("rt mesh"), flags: wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE, update_mode: wgpu::AccelerationStructureUpdateMode::Build },
                    wgpu::BlasGeometrySizeDescriptors::Triangles { descriptors: s.clone() },
                )
            })
            .collect();
        let max_instances = (input.statics.len() + 9 + input.truck_capacity * 7).max(1) as u32;
        bytes += max_instances as u64 * 64 * 2;
        let tlas = d.create_tlas(&wgpu::CreateTlasDescriptor {
            label: Some("rt scene"),
            max_instances,
            flags: wgpu::AccelerationStructureFlags::PREFER_FAST_BUILD,
            update_mode: wgpu::AccelerationStructureUpdateMode::Build,
        });
        let firsts = firsts(&input.meshes);
        let masks = input.meshes.iter().map(|runs| if runs.iter().any(|r| r.cut) { MASK_CUT } else { MASK_SOLID }).collect();
        RtScene { blases, sizes, meshes: input.meshes, tlas, statics: input.statics, masks, ground: input.ground, trucks: input.trucks, built: false, placed: 0, firsts, hit: None, bytes }
    }

    /// This frame's top level, into `encoder` before the passes that read it; the bottom levels with it the first time.
    /// `offset` is the copy of the world whose models cast (the cascades' own), `copies` the world's copies (x, z, w 1
    /// where drawn), `ground` whether the ground casts (Natural light), `loose` where each moved instance now stands
    /// (world's first copy), `trucks` the trucks' parts, `eye` the camera (scene feet), which a model turned to it faces.
    #[allow(clippy::too_many_arguments)]
    pub fn build(
        &mut self, encoder: &mut wgpu::CommandEncoder, (vertices, indices, layout): (&wgpu::Buffer, &wgpu::Buffer, &VertexLayout), offset: [f32; 2], copies: &[[f32; 4]; 9], ground: bool,
        loose: &dyn Fn(u32) -> Option<Mat4>, trucks: &[PlacedPart], eye: Vec3,
    ) {
        let max = self.tlas.get().len();
        let mut n = 0usize;
        let shift = Mat4::from_translation(Vec3::new(offset[0], 0.0, offset[1]));
        let (blases, firsts, masks) = (&self.blases, &self.firsts, &self.masks);
        let mut place = |tlas: &mut wgpu::Tlas, mesh: u32, m: Mat4| {
            if n < max {
                tlas[n] = Some(wgpu::TlasInstance::new(&blases[mesh as usize], rows(m), firsts[mesh as usize], masks[mesh as usize]));
                n += 1;
            }
        };
        for &(mesh, slot, model, facing) in &self.statics {
            let m = shift * loose(slot).unwrap_or(model);
            place(&mut self.tlas, mesh, if facing { m * facing_turn(m.w_axis.truncate(), eye) } else { m });
        }
        if let Some((fine, coarse)) = self.ground.filter(|_| ground) {
            for (k, c) in copies.iter().enumerate().filter(|(_, c)| c[3] > 0.0) {
                let mesh = if k == 0 { fine.unwrap_or(coarse) } else { coarse };
                place(&mut self.tlas, mesh, Mat4::from_translation(Vec3::new(c[0], 0.0, c[1])));
            }
        }
        for &(model, part, m) in trucks {
            if let Some(mesh) = self.trucks.get(model).and_then(|p| p[part]) {
                place(&mut self.tlas, mesh, m);
            }
        }
        for i in n..self.placed {
            self.tlas[i] = None;
        }
        self.placed = n;
        if self.built {
            encoder.build_acceleration_structures(std::iter::empty(), std::iter::once(&self.tlas));
            return;
        }
        let entries: Vec<wgpu::BlasBuildEntry> = self
            .blases
            .iter()
            .zip(&self.sizes)
            .zip(&self.meshes)
            .filter(|(_, runs)| !runs.is_empty())
            .map(|((blas, sizes), runs)| wgpu::BlasBuildEntry {
                blas,
                geometry: wgpu::BlasGeometries::TriangleGeometries(
                    sizes
                        .iter()
                        .zip(runs)
                        .map(|(size, r)| wgpu::BlasTriangleGeometry {
                            size,
                            vertex_buffer: vertices,
                            first_vertex: r.base_vertex,
                            vertex_stride: layout.stride,
                            index_buffer: Some(indices),
                            first_index: Some(r.first_index),
                            transform_buffer: None,
                            transform_buffer_offset: None,
                        })
                        .collect(),
                ),
            })
            .collect();
        encoder.build_acceleration_structures(entries.iter(), std::iter::once(&self.tlas));
        self.built = true;
    }
}

/// The turn of a model at `place` toward `eye` about the upright (world.wgsl `facing_turn` and `face`), its own frame's.
pub fn facing_turn(place: Vec3, eye: Vec3) -> Mat4 {
    let to = glam::Vec2::new(eye.x - place.x, eye.z - place.z);
    let d = to.length();
    let (s, c) = if d > 1e-4 { (to.x / d, to.y / d) } else { (0.0, 1.0) };
    Mat4::from_cols(glam::Vec4::new(c, 0.0, -s, 0.0), glam::Vec4::Y, glam::Vec4::new(s, 0.0, c, 0.0), glam::Vec4::W)
}

/// Each mesh's first entry in the run table: the runs of the meshes before it.
fn firsts(meshes: &[MeshRuns]) -> Vec<u32> {
    meshes.iter().scan(0u32, |next, runs| {
        let first = *next;
        *next += runs.len() as u32;
        Some(first)
    })
    .collect()
}

/// Texels a side of each atlas layer, the largest first: as sharp as the reflections get, as fine as a fence's wires
/// stay solid; the smallest still carries the colour a bounce brings.
pub const ATLAS_SIDES: [u32; 3] = [256, 128, 64];
/// The most the atlas may take, bytes: the largest side whose layers fit.
pub const ATLAS_BUDGET: u64 = 96 << 20;

/// The atlas's side for `layers` layers (`ATLAS_SIDES`, `ATLAS_BUDGET`).
pub fn atlas_side(layers: usize) -> u32 {
    ATLAS_SIDES.into_iter().find(|&s| layers as u64 * (s as u64 * s as u64 * 4) <= ATLAS_BUDGET).unwrap_or(ATLAS_SIDES[2])
}

/// Every texture of a track at `side` texels a side, sRGB as the art: layer 0 white, then each array's layers in turn.
pub struct Atlas {
    pub side: u32,
    pub layers: Vec<Vec<u8>>,
    /// Each array's first layer (by `Draw::array`: 0 the white one); None for one past the device's layers, read white.
    pub bases: Vec<Option<u32>>,
}

/// The atlas of the arrays the draws take (`arrays[0]` the white one), within `max_layers`.
pub fn atlas(arrays: &[&crate::scene::TextureArray], max_layers: u32) -> Atlas {
    let total = 1 + arrays.iter().skip(1).map(|a| a.layers.len()).sum::<usize>().min(max_layers as usize);
    let side = atlas_side(total) as usize;
    let mut layers = vec![vec![255u8; side * side * 4]];
    let mut bases = vec![Some(0)];
    for a in arrays.iter().skip(1) {
        if (layers.len() + a.layers.len()) as u32 > max_layers || a.width == 0 || a.height == 0 {
            bases.push(None);
            continue;
        }
        bases.push(Some(layers.len() as u32));
        layers.extend(a.layers.iter().map(|px| shrink(px, a.width as usize, a.height as usize, side)));
    }
    Atlas { side: side as u32, layers, bases }
}

/// `px` (`w` by `h`, RGBA8) at `side` a side: each texel the mean of the texels it covers (at least the one under it).
fn shrink(px: &[u8], w: usize, h: usize, side: usize) -> Vec<u8> {
    let mut out = vec![255u8; side * side * 4];
    if px.len() < w * h * 4 {
        return out;
    }
    for y in 0..side {
        let (y0, y1) = (y * h / side, ((y + 1) * h / side).max(y * h / side + 1).min(h));
        for x in 0..side {
            let (x0, x1) = (x * w / side, ((x + 1) * w / side).max(x * w / side + 1).min(w));
            let mut sum = [0u32; 4];
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let at = (sy * w + sx) * 4;
                    for c in 0..4 {
                        sum[c] += px[at + c] as u32;
                    }
                }
            }
            let count = ((y1 - y0) * (x1 - x0)).max(1) as u32;
            for c in 0..4 {
                out[(y * side + x) * 4 + c] = (sum[c] / count) as u8;
            }
        }
    }
    out
}

/// The run table view.wgsl's `rt_runs` reads: for each mesh's runs in turn, the first index, the base vertex, the
/// first layer of its array in the atlas, and 1 where it has no texture to read (the white array, or one left out of
/// the atlas), so the vertex colour alone colours it.
pub fn run_table(meshes: &[MeshRuns], bases: &[Option<u32>]) -> Vec<[u32; 4]> {
    meshes
        .iter()
        .flatten()
        .map(|r| match bases.get(r.array as usize).copied().flatten().filter(|_| r.array > 0) {
            Some(base) => [r.first_index, r.base_vertex, base, 0],
            None => [r.first_index, r.base_vertex, 0, 1],
        })
        .collect()
}

/// The surfaces' tables a hit reads (view.wgsl `RT_HIT`, bindings 7, 16 and 17 of the view's group; 5 and 6 are the
/// track's vertices and indices).
pub struct HitTables {
    runs: wgpu::Buffer,
    atlas: wgpu::TextureView,
    sampler: wgpu::Sampler,
    pub bytes: u64,
}

impl HitTables {
    pub fn new(d: &wgpu::Device, q: &wgpu::Queue, atlas: &Atlas, table: &[[u32; 4]]) -> HitTables {
        use wgpu::util::DeviceExt;
        let words: Vec<[u32; 4]> = if table.is_empty() { vec![[0, 0, 0, 1]] } else { table.to_vec() };
        let runs = d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("rt runs"), contents: bytemuck::cast_slice(&words), usage: wgpu::BufferUsages::STORAGE });
        let side = atlas.side;
        let texture = d.create_texture_with_data(
            q,
            &wgpu::TextureDescriptor {
                label: Some("rt atlas"),
                size: wgpu::Extent3d { width: side, height: side, depth_or_array_layers: atlas.layers.len().max(1) as u32 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &atlas.layers.concat(),
        );
        let atlas_view = texture.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() });
        let sampler = d.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("rt atlas"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let bytes = (words.len() * 16) as u64 + (side * side * 4) as u64 * atlas.layers.len() as u64;
        HitTables { runs, atlas: atlas_view, sampler, bytes }
    }

    /// One white layer and one untextured run: for the view's group where a race reads no hits.
    pub fn empty(d: &wgpu::Device, q: &wgpu::Queue) -> HitTables {
        HitTables::new(d, q, &Atlas { side: 1, layers: vec![vec![255; 4]], bases: vec![Some(0)] }, &[])
    }

    /// The view group's entries for these tables over the track's `vertices` and `indices`.
    pub fn entries<'a>(&'a self, vertices: &'a wgpu::Buffer, indices: &'a wgpu::Buffer) -> [wgpu::BindGroupEntry<'a>; 5] {
        [
            wgpu::BindGroupEntry { binding: 5, resource: vertices.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 6, resource: indices.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 7, resource: self.runs.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 16, resource: wgpu::BindingResource::TextureView(&self.atlas) },
            wgpu::BindGroupEntry { binding: 17, resource: wgpu::BindingResource::Sampler(&self.sampler) },
        ]
    }

    /// The view group layout's entries for them (where the device has ray queries).
    pub fn layout_entries() -> [wgpu::BindGroupLayoutEntry; 5] {
        let storage = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        };
        [
            storage(5),
            storage(6),
            storage(7),
            wgpu::BindGroupLayoutEntry {
                binding: 16,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2Array, multisampled: false },
                count: None,
            },
            wgpu::BindGroupLayoutEntry { binding: 17, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
        ]
    }
}

/// The placeholders of the view group's hit bindings where a race reads no hits: a word for the vertices and the
/// indices, and `HitTables::empty`.
pub struct HitEmpty {
    pub words: wgpu::Buffer,
    pub tables: HitTables,
}

impl HitEmpty {
    pub fn new(d: &wgpu::Device, q: &wgpu::Queue) -> HitEmpty {
        let words = d.create_buffer(&wgpu::BufferDescriptor { label: Some("rt hit (none)"), size: 64, usage: wgpu::BufferUsages::STORAGE, mapped_at_creation: false });
        HitEmpty { words, tables: HitTables::empty(d, q) }
    }
}

/// An empty top level for the view's group where the device has ray queries but the race draws without them (the
/// group's layout holds the binding either way: `Renderer::new`).
pub fn empty_tlas(d: &wgpu::Device, q: &wgpu::Queue) -> wgpu::Tlas {
    let tlas = d.create_tlas(&wgpu::CreateTlasDescriptor {
        label: Some("rt scene (none)"),
        max_instances: 1,
        flags: wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,
        update_mode: wgpu::AccelerationStructureUpdateMode::Build,
    });
    let mut enc = d.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("rt scene (none)") });
    enc.build_acceleration_structures(std::iter::empty(), std::iter::once(&tlas));
    q.submit(Some(enc.finish()));
    tlas
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A run reaches the vertices its indices name, from its base, in whole triangles.
    #[test]
    fn a_run_reaches_its_largest_index() {
        let idx = [0, 1, 2, 2, 1, 7, 9, 9];
        assert_eq!(run_of(&idx, 0, 6, 40), Some(Run { first_index: 0, index_count: 6, base_vertex: 40, vertex_count: 8, array: 0, cut: false }));
        assert_eq!(run_of(&idx, 0, 7, 0).unwrap().index_count, 6);
        assert_eq!(run_of(&idx, 6, 2, 0), None, "no whole triangle");
        assert_eq!(run_of(&idx, 6, 9, 0), None, "past the indices");
    }

    /// On a graphics card with ray queries (skipped elsewhere): a quad 10 ft up, placed at x 100 through an instance,
    /// from runs that start past other vertices and indices, shades what is under it and nothing beside it. The same quad
    /// as a cut-out at x 200 is offered as a candidate: hit where the shader confirms it, missed where it does not, and
    /// never seen by a shadow's ray (`MASK_SOLID`).
    #[test]
    fn a_ray_finds_a_placed_quad() {
        use wgpu::util::DeviceExt;
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let Some(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok().filter(supported) else {
            eprintln!("no ray queries here: skipped");
            return;
        };
        let (d, q) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_features: wgpu::Features::EXPERIMENTAL_RAY_QUERY,
            required_limits: adapter.limits(),
            experimental_features: unsafe { wgpu::ExperimentalFeatures::enabled() },
            ..Default::default()
        }))
        .unwrap();
        // 48-byte vertices, the position first, as renderer::Vertex; four unused ones before the quad's.
        let stride = 48u64;
        let mut verts = vec![0f32; 8 * 12];
        for (k, [x, z]) in [[-5.0f32, -5.0], [5.0, -5.0], [5.0, 5.0], [-5.0, 5.0]].iter().enumerate() {
            let at = (4 + k) * 12;
            verts[at..at + 3].copy_from_slice(&[*x, 10.0, *z]);
        }
        let indices: Vec<u32> = vec![0, 1, 2, 0, 1, 2, 0, 1, 2, 0, 2, 3];
        let usage = wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::BLAS_INPUT;
        let vb = d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::cast_slice(&verts), usage });
        let ib = d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::cast_slice(&indices), usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::BLAS_INPUT });
        let run = run_of(&indices, 6, 6, 4).unwrap();
        let cut = Run { cut: true, ..run };
        let input = RtInput {
            meshes: vec![vec![run], vec![cut]],
            statics: vec![(0, 0, Mat4::from_translation(Vec3::new(100.0, 0.0, 0.0)), false), (1, 0, Mat4::from_translation(Vec3::new(200.0, 0.0, 0.0)), false)],
            ..Default::default()
        };
        let mut scene = RtScene::new(&d, input);
        let src = r#"
enable wgpu_ray_query;
@group(0) @binding(0) var scene: acceleration_structure;
@group(0) @binding(1) var<storage, read_write> out: array<u32, 6>;
fn shadowed(at: vec3<f32>) -> u32 {
    var rq: ray_query;
    rayQueryInitialize(&rq, scene, RayDesc(0x5u, 0x1u, 0.05, 10240.0, at, normalize(vec3<f32>(0.2, 1.0, 0.1))));
    rayQueryProceed(&rq);
    return rayQueryGetCommittedIntersection(&rq).kind;
}
fn seen(at: vec3<f32>, confirm: bool) -> u32 {
    var rq: ray_query;
    rayQueryInitialize(&rq, scene, RayDesc(0x0u, 0x3u, 0.05, 10240.0, at, normalize(vec3<f32>(0.2, 1.0, 0.1))));
    loop {
        if !rayQueryProceed(&rq) {
            break;
        }
        if confirm && rayQueryGetCandidateIntersection(&rq).kind == 1u {
            rayQueryConfirmIntersection(&rq);
        }
    }
    return rayQueryGetCommittedIntersection(&rq).kind;
}
@compute @workgroup_size(1)
fn main() {
    out[0] = shadowed(vec3<f32>(100.0, 0.0, 0.0));
    out[1] = shadowed(vec3<f32>(0.0, 0.0, 0.0));
    out[2] = shadowed(vec3<f32>(100.0, 20.0, 0.0));
    out[3] = seen(vec3<f32>(200.0, 0.0, 0.0), true);
    out[4] = seen(vec3<f32>(200.0, 0.0, 0.0), false);
    out[5] = shadowed(vec3<f32>(200.0, 0.0, 0.0));
}
"#;
        let module = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: None, source: wgpu::ShaderSource::Wgsl(src.into()) });
        let pipe = d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: None, layout: None, module: &module, entry_point: Some("main"), compilation_options: Default::default(), cache: None });
        let out = d.create_buffer(&wgpu::BufferDescriptor { label: None, size: 24, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false });
        let read = d.create_buffer(&wgpu::BufferDescriptor { label: None, size: 24, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let mut enc = d.create_command_encoder(&Default::default());
        scene.build(&mut enc, (&vb, &ib, &VertexLayout { stride }), [0.0, 0.0], &[[0.0; 4]; 9], false, &|_| None, &[], Vec3::ZERO);
        let group = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipe.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: scene.tlas.as_binding() }, wgpu::BindGroupEntry { binding: 1, resource: out.as_entire_binding() }],
        });
        {
            let mut pass = enc.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipe);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(1, 1, 1);
        }
        enc.copy_buffer_to_buffer(&out, 0, &read, 0, 24);
        q.submit(Some(enc.finish()));
        read.slice(..).map_async(wgpu::MapMode::Read, |_| ());
        d.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let bytes = read.slice(..).get_mapped_range().unwrap().to_vec();
        let got: Vec<u32> = bytemuck::cast_slice(&bytes).to_vec();
        assert_eq!(got, [1, 0, 0, 1, 0, 0], "under the quad, beside it, above it; under the cut-out confirmed, not confirmed, by a shadow's ray");
    }

    /// The run table lists each mesh's runs in turn, with its array's first layer; the meshes' firsts point into it.
    #[test]
    fn the_run_table_finds_each_runs_texture() {
        let run = |first_index, array| Run { first_index, index_count: 3, base_vertex: 10, vertex_count: 3, array, cut: false };
        let meshes = vec![vec![run(0, 1), run(3, 0)], vec![run(6, 2), run(9, 3)]];
        assert_eq!(firsts(&meshes), [0, 2]);
        let bases = [Some(0), Some(1), Some(5), None];
        assert_eq!(run_table(&meshes, &bases), [[0, 10, 1, 0], [3, 10, 0, 1], [6, 10, 5, 0], [9, 10, 0, 1]]);
    }

    /// The atlas shrinks each layer by its texels' mean, puts white first and leaves out what passes the limit.
    #[test]
    fn the_atlas_takes_each_layer_shrunk() {
        use crate::scene::TextureArray;
        let white = TextureArray { width: 1, height: 1, layers: vec![vec![255; 4]] };
        // Two columns, black and red: the mean is half red.
        let mut px = Vec::new();
        for _ in 0..128 {
            for x in 0..128 {
                px.extend_from_slice(if x < 64 { &[0, 0, 0, 255] } else { &[200, 0, 0, 255] });
            }
        }
        let big = TextureArray { width: 128, height: 128, layers: vec![px.clone(), px] };
        let small = TextureArray { width: 8, height: 8, layers: vec![[10u8, 20, 30, 255].repeat(64)] };
        let a = atlas(&[&white, &big, &small], 4);
        assert_eq!(a.bases, [Some(0), Some(1), Some(3)]);
        assert_eq!(a.layers.len(), 4);
        let side = a.side as usize;
        assert_eq!(side, 256, "few layers: the sharpest");
        assert_eq!(&a.layers[1][..4], &[0, 0, 0, 255], "the black half");
        assert_eq!(&a.layers[1][(side - 1) * 4..side * 4], &[200, 0, 0, 255], "the red half");
        assert_eq!(&a.layers[3][..4], &[10, 20, 30, 255], "a small one grown");
        assert_eq!(atlas(&[&white, &big, &small], 3).bases, [Some(0), Some(1), None], "past the limit");
    }

    /// The atlas keeps the largest side whose layers fit the budget.
    #[test]
    fn the_atlas_side_fits_the_budget() {
        assert_eq!(atlas_side(100), 256);
        assert_eq!(atlas_side(1000), 128);
        assert_eq!(atlas_side(5000), 64);
        assert_eq!(atlas_side(100_000), 64);
    }

    /// A model turned to the camera faces it as world.wgsl turns it: its +z toward the eye.
    #[test]
    fn a_facing_model_turns_its_front_to_the_eye() {
        let m = facing_turn(Vec3::ZERO, Vec3::new(10.0, 3.0, 0.0));
        assert!((m.transform_vector3(Vec3::Z) - Vec3::X).length() < 1e-6);
        let m = facing_turn(Vec3::ZERO, Vec3::new(0.0, 3.0, 5.0));
        assert!((m.transform_vector3(Vec3::Z) - Vec3::Z).length() < 1e-6);
    }

    /// The top level's matrix is the first three rows: the translation in the last column.
    #[test]
    fn rows_put_the_translation_last() {
        let r = rows(Mat4::from_translation(Vec3::new(1.0, 2.0, 3.0)) * Mat4::from_scale(Vec3::splat(2.0)));
        assert_eq!(r, [2.0, 0.0, 0.0, 1.0, 0.0, 2.0, 0.0, 2.0, 0.0, 0.0, 2.0, 3.0]);
    }
}
