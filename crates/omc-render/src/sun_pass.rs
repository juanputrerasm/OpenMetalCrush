//! The ray-traced sun's rays in a pass of their own (docs/RAY_TRACING.md "Sun shadows"), OpenMetalCrush's alone as the
//! ray tracing is. Before a picture of the world is drawn, its solid part is drawn once with no light, into a
//! distance and a normal a pixel (`SUN_PRE`); then a compute pass traces one ray a pixel from what is seen there (sun_pass.wgsl), and
//! the world's shaders read its answer (`SUN_SEEN`, view.wgsl `sun_shadow_at`) instead of asking for a ray for all they
//! draw, what is hidden after too. What is seen through (blended and additive parts, the water), and what is drawn by
//! shaders of its own (4x4 Evolution's grass and birds, the ruts, an extension's meshes), still traces its own.
//!
//! Only for a picture of one sample a pixel: with MSAA an edge's samples lie on several surfaces, each with a shadow of
//! its own, so there the world's shaders trace as before (`RT_SHADOWS` alone).

/// Where the bits are in the view's group (view.wgsl), after the rays' bindings and the beams' (rt.rs).
pub const BITS_BINDING: u32 = 29;
/// What the set of pipelines carries where its solid parts read the pass (`Renderer`'s `SetKey`); no shader reads it.
pub const SUN_PASS: &str = "SUN_PASS";
/// Where the rays start: how far a pixel's surface is, its normal, and whether its shadow is read (view.wgsl `sun_from`).
pub const STARTS: wgpu::TextureFormat = wgpu::TextureFormat::Rg32Uint;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// A tile of the picture is a word of bits: this many pixels across and down (sun_pass.wgsl's workgroup).
const TILE: [u32; 2] = [8, 4];
/// The words kept: a bit a pixel for 8192 by 4096 pixels (4 MB). Bound in the groups the world's bundles are recorded
/// with, so it holds any window's picture from the start.
const WORDS: u64 = 8192 * 4096 / 32;

/// The pictures of the world that are traced for, each with where its own rays start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Picture {
    Race,
    Mirror,
    WaterMirror,
}

/// Whether the pass is used where it can be: a dev check (not stored), `OMC_SUN_PASS=0` has every shader trace its own
/// rays, to compare the picture and the time.
pub fn allowed() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("OMC_SUN_PASS").map_or(true, |v| v != "0"))
}

/// `defines` for a set of pipelines at `samples` samples a pixel: with `SUN_PASS` where its solid parts read the pass.
pub fn marked(mut defines: Vec<&'static str>, samples: u32) -> Vec<&'static str> {
    if defines.contains(&"RT_SHADOWS") && samples == 1 && allowed() {
        defines.push(SUN_PASS);
    }
    defines
}

/// The defines of a solid part drawn before the world (`SUN_PRE`), from those it is drawn with: only what moves its
/// vertices, cuts its texels out or says whether it is lit.
pub fn pre_defines(defines: &[&'static str]) -> Vec<&'static str> {
    let keep = ["WORLD_COPIES", "VEG_FADE", "CLEAN_EDGES", "POOLS", "GROUND_SNOW", "GROUND_WEATHER", "BOXES"];
    defines.iter().copied().filter(|d| keep.contains(d)).chain(["SUN_PRE"]).collect()
}

/// The bits' place in the view's group's layout.
pub fn layout_entry() -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry { binding: BITS_BINDING, visibility: wgpu::ShaderStages::FRAGMENT, ty: storage(true), count: None }
}

fn storage(read_only: bool) -> wgpu::BindingType {
    wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only }, has_dynamic_offset: false, min_binding_size: None }
}

/// The bits, for a race that traces the sun's shadows so: bound in its view's groups.
pub fn bits(d: &wgpu::Device) -> wgpu::Buffer {
    d.create_buffer(&wgpu::BufferDescriptor { label: Some("sun rays"), size: WORDS * 4, usage: wgpu::BufferUsages::STORAGE, mapped_at_creation: false })
}

/// The words a picture of this size takes.
fn words(size: [u32; 2]) -> u64 {
    size[0].div_ceil(TILE[0]) as u64 * size[1].div_ceil(TILE[1]) as u64
}

/// A depth-tested, depth-writing solid pipeline of the part drawn before the world, from its own `module` (`SUN_PRE`).
pub struct PrePipeline<'a> {
    pub label: &'static str,
    pub layout: &'a wgpu::PipelineLayout,
    pub module: &'a wgpu::ShaderModule,
    pub vertex: wgpu::VertexBufferLayout<'a>,
    pub double_sided: bool,
    pub bias: wgpu::DepthBiasState,
}

impl PrePipeline<'_> {
    pub fn build(self, d: &wgpu::Device) -> wgpu::RenderPipeline {
        d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(self.label),
            layout: Some(self.layout),
            vertex: wgpu::VertexState { module: self.module, entry_point: Some("vs_main"), compilation_options: Default::default(), buffers: &[Some(self.vertex)] },
            primitive: wgpu::PrimitiveState { front_face: wgpu::FrontFace::Ccw, cull_mode: if self.double_sided { None } else { Some(wgpu::Face::Back) }, ..Default::default() },
            depth_stencil: Some(wgpu::DepthStencilState { format: DEPTH, depth_write_enabled: Some(true), depth_compare: Some(wgpu::CompareFunction::Less), stencil: Default::default(), bias: self.bias }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState { module: self.module, entry_point: Some("fs_main"), compilation_options: Default::default(), targets: &[Some(STARTS.into())] }),
            multiview_mask: None,
            cache: crate::pipeline_cache::get(d),
        })
    }
}

/// The plants' shaders where the pass is used (vegetation.rs, forest.rs: world.wgsl with `VEG_FADE`): lit, reading its
/// bits, and drawn before the world; each plain and with clean edges.
pub struct PlantShaders {
    lit: [Option<wgpu::ShaderModule>; 2],
    before: [Option<wgpu::ShaderModule>; 2],
}

impl PlantShaders {
    /// `set` the world's pipelines' defines, `defs` the plants' own; `clean_edges`: with the clean-edged ones.
    pub fn new(d: &wgpu::Device, shaders: &mut crate::shader::Shaders, set: &[&'static str], defs: &[&'static str], clean_edges: bool) -> Result<PlantShaders, String> {
        let mut out = PlantShaders { lit: [None, None], before: [None, None] };
        if !set.contains(&SUN_PASS) {
            return Ok(out);
        }
        for clean in [false, true].into_iter().filter(|&c| !c || clean_edges) {
            let defs: Vec<&'static str> = defs.iter().copied().chain(clean.then_some("CLEAN_EDGES")).collect();
            out.before[clean as usize] = Some(shaders.module(d, crate::shader::WORLD, &pre_defines(&defs))?);
            out.lit[clean as usize] = Some(shaders.module(d, crate::shader::WORLD, &defs.into_iter().chain(["SUN_SEEN"]).collect::<Vec<_>>())?);
        }
        Ok(out)
    }

    /// The solid parts' shader, `clean` with clean edges where there is one; None where the pass is not used.
    pub fn lit(&self, clean: bool) -> Option<&wgpu::ShaderModule> {
        self.lit[1].as_ref().filter(|_| clean).or(self.lit[0].as_ref())
    }

    /// The pipelines that draw them before the world.
    pub fn pipelines(&self, d: &wgpu::Device, label: &'static str, layout: &wgpu::PipelineLayout, vertex: wgpu::VertexBufferLayout) -> PlantPipelines {
        let jobs: Vec<_> = self.before.iter().flatten().flat_map(|module| [(module, false), (module, true)]).collect();
        PlantPipelines(crate::shader::parallel(jobs, |(module, double_sided)| PrePipeline { label, layout, module, vertex: vertex.clone(), double_sided, bias: Default::default() }.build(d)))
    }
}

/// The plants' pipelines before the world: one-sided and double-sided, then the same with clean edges.
pub struct PlantPipelines(Vec<wgpu::RenderPipeline>);

impl PlantPipelines {
    /// The pipeline for a solid draw, and its number; None where the pass is not used.
    pub fn get(&self, double_sided: bool, clean: bool) -> Option<(usize, &wgpu::RenderPipeline)> {
        let i = double_sided as usize + if clean && self.0.len() > 2 { 2 } else { 0 };
        self.0.get(i).map(|p| (i, p))
    }
}

/// Where a picture's sun rays start (sun_pass.wgsl `Place`).
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Place {
    corner: [f32; 4],
    across: [f32; 4],
    down: [f32; 4],
    size: [u32; 4],
}

impl Place {
    /// For a picture of `size` pixels drawn with `view_proj` from `eye`.
    fn new(view_proj: glam::Mat4, eye: glam::Vec3, size: [u32; 2]) -> Place {
        // About the eye, so a pixel's place keeps its precision far from the world's origin.
        let m = view_proj.as_dmat4() * glam::DMat4::from_translation(eye.as_dvec3());
        let (x, y, forward) = (m.row(0).truncate(), m.row(1).truncate(), m.row(3).truncate());
        // What is seen at `(u, v)` of the clip space: along both planes, a foot of view depth away.
        let through = |u: f64, v: f64| {
            let way = (x - forward * u).cross(y - forward * v);
            way * (forward.length() / way.dot(forward))
        };
        let corner = through(-1.0, 1.0);
        let row = |v: glam::DVec3| v.as_vec3().extend(0.0).to_array();
        Place { corner: row(corner), across: row((through(1.0, 1.0) - corner) / size[0] as f64), down: row((through(-1.0, -1.0) - corner) / size[1] as f64), size: [size[0], size[1], 0, 0] }
    }
}

/// One picture's targets, and its group of the compute pass.
struct Seen {
    size: [u32; 2],
    depth: wgpu::TextureView,
    starts: wgpu::TextureView,
    place: wgpu::Buffer,
    group: wgpu::BindGroup,
}

/// A race's sun rays: the pass and its pictures (each made the first time it is drawn, and again at another size).
pub struct SunPass {
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
    bits: wgpu::Buffer,
    /// Made as they are drawn, while the frame's draws hold the track.
    pictures: std::cell::RefCell<[Option<Seen>; 3]>,
}

impl SunPass {
    pub fn new(d: &wgpu::Device, shaders: &mut crate::shader::Shaders, bits: wgpu::Buffer) -> Result<SunPass, String> {
        let module = shaders.module(d, crate::shader::SUN_PASS, &["RT_SHADOWS"])?;
        let c = wgpu::ShaderStages::COMPUTE;
        let uniform = wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None };
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: c, ty, count: None };
        let entries: Vec<_> = crate::rt::layout_entries(c)
            .into_iter()
            .chain([
                entry(0, uniform),
                entry(BITS_BINDING, storage(false)),
                entry(BITS_BINDING + 1, wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Uint, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }),
                entry(BITS_BINDING + 2, uniform),
            ])
            .collect();
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("sun rays"), entries: &entries });
        let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("sun rays"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        let pipeline = d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some("sun rays"), layout: Some(&pl), module: &module, entry_point: Some("trace"), compilation_options: Default::default(), cache: crate::pipeline_cache::get(d) });
        Ok(SunPass { pipeline, layout, bits, pictures: Default::default() })
    }

    /// Makes `picture`'s targets at `size` where they are not, for the scene `rays` and the view's uniform.
    /// Whether it can be traced: it fits the bits kept.
    pub fn prepare(&self, d: &wgpu::Device, picture: Picture, size: [u32; 2], rays: &crate::rt::RtScene, view: &wgpu::Buffer) -> bool {
        let slot = &mut self.pictures.borrow_mut()[picture as usize];
        if words(size) > WORDS || size.contains(&0) {
            *slot = None;
            return false;
        }
        if slot.as_ref().is_some_and(|s| s.size == size) {
            return true;
        }
        let target = |label: &str, format, read| {
            let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | read;
            let extent = wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 };
            d.create_texture(&wgpu::TextureDescriptor { label: Some(label), size: extent, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format, usage, view_formats: &[] }).create_view(&Default::default())
        };
        // The depth is only the drawing's own: no memory for it where the graphics card draws in tiles.
        let (depth, starts) = (target("sun rays: depth", DEPTH, wgpu::TextureUsages::TRANSIENT_ATTACHMENT), target("sun rays: starts", STARTS, wgpu::TextureUsages::TEXTURE_BINDING));
        let place = d.create_buffer(&wgpu::BufferDescriptor { label: Some("sun rays: place"), size: std::mem::size_of::<Place>() as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let entries: Vec<_> = rays
            .entries()
            .into_iter()
            .chain([
                wgpu::BindGroupEntry { binding: 0, resource: view.as_entire_binding() },
                wgpu::BindGroupEntry { binding: BITS_BINDING, resource: self.bits.as_entire_binding() },
                wgpu::BindGroupEntry { binding: BITS_BINDING + 1, resource: wgpu::BindingResource::TextureView(&starts) },
                wgpu::BindGroupEntry { binding: BITS_BINDING + 2, resource: place.as_entire_binding() },
            ])
            .collect();
        let group = d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("sun rays"), layout: &self.layout, entries: &entries });
        *slot = Some(Seen { size, depth, starts, place, group });
        true
    }

    /// `picture`'s rays into `encoder`, just before it is drawn and after the scene the rays see is made: `draw` draws
    /// its solid part (`SUN_PRE`) in the pass it is given. The view's uniform holds this picture's view by then
    /// (`view_proj` its matrix, `eye`), its `rt.zw` this picture's size. `phase`: what its time counts to (timing.rs).
    #[allow(clippy::too_many_arguments)]
    pub fn trace(&self, q: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, picture: Picture, view_proj: glam::Mat4, eye: glam::Vec3, timer: Option<&crate::timing::GpuTimer>, phase: usize, draw: impl FnOnce(&mut wgpu::RenderPass)) {
        let pictures = self.pictures.borrow();
        let Some(s) = &pictures[picture as usize] else { return };
        q.write_buffer(&s.place, 0, bytemuck::bytes_of(&Place::new(view_proj, eye, s.size)));
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("sun rays: what is seen"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &s.starts, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store } })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment { view: &s.depth, depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }), stencil_ops: None }),
                timestamp_writes: timer.and_then(|t| t.begin(phase)),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            draw(&mut pass);
        }
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("sun rays"), timestamp_writes: None });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &s.group, &[]);
        pass.dispatch_workgroups(s.size[0].div_ceil(TILE[0]), s.size[1].div_ceil(TILE[1]), 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bits_hold_any_windows_picture() {
        assert_eq!(words([8, 4]), 1);
        assert_eq!(words([9, 5]), 4);
        for size in [[1280, 720], [2560, 1440], [3840, 2160], [5120, 2880], [7680, 4320]] {
            assert!(words(size) <= WORDS, "{size:?}");
        }
    }

    #[test]
    fn a_far_wall_is_found_where_it_stands() {
        use glam::Vec3;
        let (eye, size) = (Vec3::new(6100.5, 212.25, -7033.75), [2560u32, 1440]);
        let forward = Vec3::new(0.6, -0.12, 0.79).normalize();
        // The lens with its centre moved, as the cockpit's.
        let mut lens = crate::renderer::perspective_rh(0.9, 16.0 / 9.0, 0.5, 20000.0);
        lens.z_axis.y += 0.2;
        let view_proj = lens * crate::renderer::look_to_rh(eye, forward, Vec3::Y);
        let place = Place::new(view_proj, eye, size);
        for at in [Vec3::new(3.0, -1.0, 6.0), Vec3::new(700.0, 40.0, 1100.0), Vec3::new(2900.0, -300.0, 2500.0)] {
            let world = eye + at;
            let clip = view_proj.as_dmat4() * world.as_dvec3().extend(1.0);
            let px = [(clip.x / clip.w * 0.5 + 0.5) * size[0] as f64, (0.5 - clip.y / clip.w * 0.5) * size[1] as f64];
            let depth = (world - eye).dot(forward);
            let way = |k: usize| place.corner[k] + place.across[k] * px[0] as f32 + place.down[k] * px[1] as f32;
            let found = eye + Vec3::new(way(0), way(1), way(2)) * depth;
            assert!(found.distance(world) < 0.01, "{world} found at {found}");
        }
    }

    #[test]
    fn only_a_single_sampled_picture_with_the_traced_sun_reads_the_pass() {
        assert!(marked(vec!["RT_SHADOWS"], 1).contains(&SUN_PASS));
        assert!(!marked(vec!["RT_SHADOWS"], 4).contains(&SUN_PASS));
        assert!(!marked(vec!["RT_REFLECTIONS"], 1).contains(&SUN_PASS));
    }

    #[test]
    fn what_is_drawn_before_the_world_keeps_what_shapes_it() {
        let of = |d: &[&'static str]| pre_defines(d);
        assert_eq!(of(&["WORLD_COPIES", "NATURAL_LIGHT", "RT_SHADOWS", "RT_REFLECTIONS", "SUN_SEEN", "CLEAN_EDGES"]), ["WORLD_COPIES", "CLEAN_EDGES", "SUN_PRE"]);
        assert_eq!(of(&["GROUND_SNOW", "GROUND_WEATHER", "GROUND_DETAIL", "SSR"]), ["GROUND_SNOW", "GROUND_WEATHER", "SUN_PRE"]);
    }
}
