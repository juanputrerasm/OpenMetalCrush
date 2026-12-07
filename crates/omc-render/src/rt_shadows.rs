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
//! texture, so its draws stay in the cascades, as do the camera-facing models, the keyframed ones, Community Patch 4's
//! vegetation and 4x4 Evolution's forest. The cascades then hold only those (`Renderer::load_track_with`), and the
//! picture takes the darker of the two.
//!
//! Each mesh's bottom level structure is built once, in the first frame's encoder; the top level is built again every
//! frame from the instances' matrices (a few thousand at most: the GPU's work is small beside the picture's).

use glam::{Mat4, Vec3};

/// One run of the track's indices in a mesh: as a `Draw` has it, with how many vertices its indices reach.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Run {
    pub first_index: u32,
    pub index_count: u32,
    pub base_vertex: u32,
    /// The largest index in the run, plus one.
    pub vertex_count: u32,
}

/// A mesh for the acceleration structures, by its runs; the track's runs index the one vertex buffer.
pub type MeshRuns = Vec<Run>;

/// What a track gives the ray-traced shadows as it loads (`RtScene::new`).
#[derive(Debug, Default)]
pub struct RtInput {
    /// The meshes; the others refer to them by index.
    pub meshes: Vec<MeshRuns>,
    /// Each placed model's instances: the mesh and the instance slot with its matrix in the world's first copy.
    pub statics: Vec<(u32, u32, Mat4)>,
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
    statics: Vec<(u32, u32, Mat4)>,
    ground: Option<(Option<u32>, u32)>,
    trucks: Vec<[Option<u32>; 7]>,
    /// The bottom levels are built (the first frame's encoder).
    built: bool,
    /// Instances placed last frame, to clear those no longer placed.
    placed: usize,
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
    (index_count >= 3 && base_vertex >= 0).then_some(Run { first_index, index_count: index_count - index_count % 3, base_vertex: base_vertex as u32, vertex_count: max + 1 })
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
                        flags: wgpu::AccelerationStructureGeometryFlags::OPAQUE,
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
        RtScene { blases, sizes, meshes: input.meshes, tlas, statics: input.statics, ground: input.ground, trucks: input.trucks, built: false, placed: 0, bytes }
    }

    /// This frame's top level, into `encoder` before the passes that read it; the bottom levels with it the first time.
    /// `offset` is the copy of the world whose models cast (the cascades' own), `copies` the world's copies (x, z, w 1
    /// where drawn), `ground` whether the ground casts (Natural light), `loose` where each moved instance now stands
    /// (world's first copy), `trucks` the trucks' parts.
    #[allow(clippy::too_many_arguments)]
    pub fn build(
        &mut self, encoder: &mut wgpu::CommandEncoder, (vertices, indices, layout): (&wgpu::Buffer, &wgpu::Buffer, &VertexLayout), offset: [f32; 2], copies: &[[f32; 4]; 9], ground: bool,
        loose: &dyn Fn(u32) -> Option<Mat4>, trucks: &[PlacedPart],
    ) {
        let max = self.tlas.get().len();
        let mut n = 0usize;
        let shift = Mat4::from_translation(Vec3::new(offset[0], 0.0, offset[1]));
        let mut place = |tlas: &mut wgpu::Tlas, blas: &wgpu::Blas, m: Mat4| {
            if n < max {
                tlas[n] = Some(wgpu::TlasInstance::new(blas, rows(m), 0, 0xff));
                n += 1;
            }
        };
        for &(mesh, slot, model) in &self.statics {
            let m = loose(slot).unwrap_or(model);
            place(&mut self.tlas, &self.blases[mesh as usize], shift * m);
        }
        if let Some((fine, coarse)) = self.ground.filter(|_| ground) {
            for (k, c) in copies.iter().enumerate().filter(|(_, c)| c[3] > 0.0) {
                let mesh = if k == 0 { fine.unwrap_or(coarse) } else { coarse };
                place(&mut self.tlas, &self.blases[mesh as usize], Mat4::from_translation(Vec3::new(c[0], 0.0, c[1])));
            }
        }
        for &(model, part, m) in trucks {
            if let Some(mesh) = self.trucks.get(model).and_then(|p| p[part]) {
                place(&mut self.tlas, &self.blases[mesh as usize], m);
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
        assert_eq!(run_of(&idx, 0, 6, 40), Some(Run { first_index: 0, index_count: 6, base_vertex: 40, vertex_count: 8 }));
        assert_eq!(run_of(&idx, 0, 7, 0).unwrap().index_count, 6);
        assert_eq!(run_of(&idx, 6, 2, 0), None, "no whole triangle");
        assert_eq!(run_of(&idx, 6, 9, 0), None, "past the indices");
    }

    /// On a graphics card with ray queries (skipped elsewhere): a quad 10 ft up, placed at x 100 through an instance,
    /// from runs that start past other vertices and indices, shades what is under it and nothing beside it.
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
        let input = RtInput { meshes: vec![vec![run]], statics: vec![(0, 0, Mat4::from_translation(Vec3::new(100.0, 0.0, 0.0)))], ..Default::default() };
        let mut scene = RtScene::new(&d, input);
        let src = r#"
enable wgpu_ray_query;
@group(0) @binding(0) var scene: acceleration_structure;
@group(0) @binding(1) var<storage, read_write> out: array<u32, 3>;
fn shadowed(at: vec3<f32>) -> u32 {
    var rq: ray_query;
    rayQueryInitialize(&rq, scene, RayDesc(0x5u, 0xffu, 0.05, 10240.0, at, normalize(vec3<f32>(0.2, 1.0, 0.1))));
    rayQueryProceed(&rq);
    return rayQueryGetCommittedIntersection(&rq).kind;
}
@compute @workgroup_size(1)
fn main() {
    out[0] = shadowed(vec3<f32>(100.0, 0.0, 0.0));
    out[1] = shadowed(vec3<f32>(0.0, 0.0, 0.0));
    out[2] = shadowed(vec3<f32>(100.0, 20.0, 0.0));
}
"#;
        let module = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: None, source: wgpu::ShaderSource::Wgsl(src.into()) });
        let pipe = d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: None, layout: None, module: &module, entry_point: Some("main"), compilation_options: Default::default(), cache: None });
        let out = d.create_buffer(&wgpu::BufferDescriptor { label: None, size: 12, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false });
        let read = d.create_buffer(&wgpu::BufferDescriptor { label: None, size: 12, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let mut enc = d.create_command_encoder(&Default::default());
        scene.build(&mut enc, (&vb, &ib, &VertexLayout { stride }), [0.0, 0.0], &[[0.0; 4]; 9], false, &|_| None, &[]);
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
        enc.copy_buffer_to_buffer(&out, 0, &read, 0, 12);
        q.submit(Some(enc.finish()));
        read.slice(..).map_async(wgpu::MapMode::Read, |_| ());
        d.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let bytes = read.slice(..).get_mapped_range().unwrap().to_vec();
        let got: Vec<u32> = bytemuck::cast_slice(&bytes).to_vec();
        assert_eq!(got, [1, 0, 0], "under the quad, beside it, above it");
    }

    /// The top level's matrix is the first three rows: the translation in the last column.
    #[test]
    fn rows_put_the_translation_last() {
        let r = rows(Mat4::from_translation(Vec3::new(1.0, 2.0, 3.0)) * Mat4::from_scale(Vec3::splat(2.0)));
        assert_eq!(r, [2.0, 0.0, 0.0, 1.0, 0.0, 2.0, 0.0, 2.0, 0.0, 0.0, 2.0, 3.0]);
    }
}
