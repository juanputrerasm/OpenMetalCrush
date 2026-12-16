//! The sun, the moon and MTM2's lens flare in the enhanced look, ported from OpenMTM2 `src/render/sun-flare.js`
//! (`SunFlare`, `sunBlocked`) and its use in `src/ui/screens/race.js` (`celestialFor`, the flare in Clear and Cloudy
//! with the Lens flare option on). The layout is the game's `DATA\SUN.TXT` (OpenPhotex `parse_mtm_sun`) and the art
//! its `ART\SUN*.RAW` and `MOON.RAW`, read by the app (`FlareArt`).
//!
//! - Sizes: a layer of radius r measures r / master radius of the lens's focal length (the TRI engine's fixed 512 pixel
//!   focal length, here the camera's), so the flare keeps its proportions at any window size and field of view.
//! - Placement: a layer's axis position runs along the line from the screen's centre (0) through the sun (1) and on past
//!   the centre (negative), where the ghost rings sit.
//! - The disc (SUN02, "drawn with the sky") or the moon at night stands in the sky after the dome, so the world covers
//!   it; the flare is drawn over the finished frame and fades with the share of the nine rays that reach the sun.

use crate::shader::Shaders;
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};
use std::collections::HashMap;

pub const FLARE: (&str, &str) = ("flare.wgsl", include_str!("shaders/flare.wgsl"));

/// SUN.TXT's texture rectangles are in 256ths, whatever the texture's real size (`TEXTURE_UNITS`).
const TEXTURE_UNITS: f32 = 256.0;
const SUN_DISC_RADIUS: f32 = 458.0;
/// Not in SUN.TXT; measured off the game's night sky at 1280x720 (`MOON_DISC_RADIUS`).
const MOON_DISC_RADIUS: f32 = 75.0;
/// How far past the screen's edge, in half-screens, the sun can be before the flare is gone (`EDGE_FADE`).
const EDGE_FADE: f32 = 0.35;
/// How far the eye moves, feet, before the flare's rays are marched over the ground again (`OCCLUSION_MOVE_FT`).
const OCCLUSION_MOVE_FT: f32 = 1.0;

/// An RGBA8 image, rows top first.
#[derive(Debug, Clone, Default)]
pub struct FlareImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// One layer of SUN.TXT: its texture's name (upper case, no extension), axis position, radius and rectangle (256ths).
#[derive(Debug, Clone, Default)]
pub struct FlareLayer {
    pub texture: String,
    pub axis: f32,
    pub radius: f32,
    pub tex: [f32; 4],
}

/// The flare's data (the asset worker's `flare`): the master radius, the layers, the rays' offsets (1/256 ft, x and y
/// across the eye) and the textures by name (SUN02 and MOON among them).
#[derive(Debug, Clone, Default)]
pub struct FlareArt {
    pub master_radius: f32,
    pub layers: Vec<FlareLayer>,
    pub rays: Vec<[f32; 2]>,
    pub textures: HashMap<String, FlareImage>,
}

/// What shows besides the weather's art (race.js `celestialFor`): the sun with its flare, the moon, or nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Celestial {
    Sun,
    Moon,
    None,
}

pub fn celestial_for(weather: i32) -> Celestial {
    match weather {
        w if w <= 1 => Celestial::Sun,
        7 => Celestial::Moon,
        _ => Celestial::None,
    }
}

/// Whether the ground between a point and the horizon toward the sun hides the sun (`sunBlocked`): scene frame in,
/// `height_at` the ground in game feet at a point inside a world `world_ft` a side. The reach is 12,000 ft.
pub fn sun_blocked(height_at: &dyn Fn(f64, f64) -> f64, origin: [f64; 3], direction: [f64; 3], wraps: bool, world_ft: f64) -> bool {
    let wrap = |v: f64| ((v % world_ft) + world_ft) % world_ft;
    let mut t = 16.0;
    while t < 12000.0 {
        let (x, y, z) = (origin[0] + direction[0] * t, origin[1] + direction[1] * t, -(origin[2] + direction[2] * t));
        // A level drawn once has nothing past its edges.
        if !wraps && (x < 0.0 || x >= world_ft || z < 0.0 || z >= world_ft) {
            return false;
        }
        if y < height_at(wrap(x), wrap(z)) {
            return true;
        }
        t += 16.0 + t * 0.02;
    }
    false
}

/// The ground the flare's rays are marched over (race.js `flareBlocked`): its height at game (x, z), whether the world
/// wraps, and its side.
#[derive(Clone, Copy)]
pub struct SunTest<'a> {
    pub height_at: &'a dyn Fn(f64, f64) -> f64,
    pub wraps: bool,
    pub world_ft: f64,
}

impl std::fmt::Debug for SunTest<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SunTest").field("wraps", &self.wraps).field("world_ft", &self.world_ft).finish()
    }
}

/// flare.wgsl `Flare`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable, Default)]
struct FlareUniform {
    a: [f32; 4],
    b: [f32; 4],
    c: [f32; 4],
    d: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable, Default)]
struct LayerInstance {
    place: [f32; 4],
    rect: [f32; 4],
    opacity: f32,
}

/// The rays' share kept from the last march (`_occlusion`).
struct Kept {
    sun: Vec3,
    eye: Vec3,
    clear: usize,
}

pub(crate) struct SunFlare {
    master_radius: f32,
    layers: Vec<FlareLayer>,
    rays: Vec<[f32; 2]>,
    /// By texture name: its view as the screen's encoding holds it (the layers) and as light (the disc).
    groups: HashMap<String, (wgpu::BindGroup, wgpu::BindGroup)>,
    disc_pipelines: [wgpu::RenderPipeline; 2],
    layer_pipeline: wgpu::RenderPipeline,
    uniforms: wgpu::Buffer,
    uniform_layout: wgpu::BindGroupLayout,
    uniform_group: wgpu::BindGroup,
    /// A white texel: all of the sun is seen through the sky (the game's sky, which has no clouds of its own in the way).
    seen_all: wgpu::TextureView,
    instances: wgpu::Buffer,
    kept: Option<Kept>,
    /// This frame: the disc (moon or not), the layers drawn (texture, first instance).
    disc: Option<bool>,
    drawn: Vec<(String, u32)>,
    pub bytes: u64,
}

/// What a frame's sun is made from.
pub struct FlareFrame<'a> {
    pub weather: i32,
    /// The Lens flare option (`sunFlare`).
    pub show_flare: bool,
    /// The way to the sun (scene), the eye, its unshifted lens and turn, its vertical field of view (radians).
    pub to_sun: Vec3,
    pub eye: Vec3,
    pub proj: Mat4,
    pub view: Mat4,
    pub fov_y: f32,
    pub far: f32,
    /// The window's picture, pixels.
    pub size: [u32; 2],
    pub test: Option<SunTest<'a>>,
    /// What stands at the eye (the 3D cockpit's cab) hides the sun's disc and the flare.
    pub covered: bool,
}

impl SunFlare {
    /// `world` the world's picture's format and samples (the disc); `screen` the window's view without the sRGB
    /// encoding (the layers).
    pub fn new(d: &wgpu::Device, q: &wgpu::Queue, shaders: &mut Shaders, art: &FlareArt, view_layout: &wgpu::BindGroupLayout, world: (wgpu::TextureFormat, u32), screen: wgpu::TextureFormat) -> Result<SunFlare, String> {
        let fs = wgpu::ShaderStages::FRAGMENT;
        let art_layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("flare art"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: fs,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry { binding: 1, visibility: fs, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ],
        });
        let uniform_layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("flare"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                // How much of the sun shows through the realistic sky's clouds (real_sky.rs `sun_seen_view`).
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: false }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                    count: None,
                },
            ],
        });
        let sampler = d.create_sampler(&wgpu::SamplerDescriptor { label: Some("flare"), mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() });
        let mut bytes = 0u64;
        let mut groups = HashMap::new();
        for (name, img) in &art.textures {
            if img.width == 0 || img.rgba.len() != (img.width * img.height * 4) as usize {
                continue;
            }
            let tex = d.create_texture(&wgpu::TextureDescriptor {
                label: Some("flare art"),
                size: wgpu::Extent3d { width: img.width, height: img.height, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[wgpu::TextureFormat::Rgba8UnormSrgb],
            });
            q.write_texture(
                wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                &img.rgba,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(img.width * 4), rows_per_image: Some(img.height) },
                wgpu::Extent3d { width: img.width, height: img.height, depth_or_array_layers: 1 },
            );
            bytes += img.rgba.len() as u64;
            let group = |format| {
                let view = tex.create_view(&wgpu::TextureViewDescriptor { format: Some(format), ..Default::default() });
                d.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("flare art"),
                    layout: &art_layout,
                    entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&sampler) }],
                })
            };
            groups.insert(name.to_uppercase(), (group(wgpu::TextureFormat::Rgba8Unorm), group(wgpu::TextureFormat::Rgba8UnormSrgb)));
        }
        let uniforms = d.create_buffer(&wgpu::BufferDescriptor { label: Some("flare"), size: std::mem::size_of::<FlareUniform>() as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let white = d.create_texture(&wgpu::TextureDescriptor {
            label: Some("flare, all of the sun seen"),
            size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        q.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &white, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            &[255; 4],
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4), rows_per_image: Some(1) },
            wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
        );
        let seen_all = white.create_view(&Default::default());
        let uniform_group = uniform_group_with(d, &uniform_layout, &uniforms, &seen_all);
        let instances = d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("flare layers"),
            size: (art.layers.len().max(1) * std::mem::size_of::<LayerInstance>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        bytes += instances.size();
        let module = shaders.module(d, FLARE, &[])?;
        let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("flare"), bind_group_layouts: &[Some(view_layout), Some(&art_layout), Some(&uniform_layout)], immediate_size: 0 });
        let add = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::SrcAlpha, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add };
        let keep = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add };
        let over = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::SrcAlpha, dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha, operation: wgpu::BlendOperation::Add };
        let layer_attrs = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32];
        let make = |vs: &str, format: wgpu::TextureFormat, samples: u32, color: wgpu::BlendComponent, depth: bool, instanced: bool| {
            let vb = [Some(wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<LayerInstance>() as u64, step_mode: wgpu::VertexStepMode::Instance, attributes: &layer_attrs })];
            d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("flare"),
                layout: Some(&pl),
                vertex: wgpu::VertexState { module: &module, entry_point: Some(vs), compilation_options: Default::default(), buffers: if instanced { &vb } else { &[] } },
                primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, cull_mode: None, ..Default::default() },
                depth_stencil: depth.then_some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState { count: samples, ..Default::default() },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("fs_main"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format, blend: Some(wgpu::BlendState { color, alpha: keep }), write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview_mask: None,
                cache: crate::pipeline_cache::get(d),
            })
        };
        let disc_pipelines = [make("vs_disc", world.0, world.1, add, true, false), make("vs_disc", world.0, world.1, over, true, false)];
        let layer_pipeline = make("vs_layer", screen, 1, add, false, true);
        Ok(SunFlare {
            master_radius: if art.master_radius > 0.0 { art.master_radius } else { 916.0 },
            layers: art.layers.clone(),
            rays: if art.rays.is_empty() { vec![[0.0, 0.0]] } else { art.rays.clone() },
            groups,
            disc_pipelines,
            layer_pipeline,
            uniforms,
            uniform_layout,
            uniform_group,
            seen_all,
            instances,
            kept: None,
            disc: None,
            drawn: Vec::new(),
            bytes,
        })
    }

    /// The realistic sky's texel of how much of the sun shows through its clouds (real_sky.rs `sun_seen_view`), which
    /// dims the flare's layers; None for the game's sky, which hides none of it.
    pub fn see_sun_through(&mut self, d: &wgpu::Device, seen: Option<&wgpu::TextureView>) {
        self.uniform_group = uniform_group_with(d, &self.uniform_layout, &self.uniforms, seen.unwrap_or(&self.seen_all));
    }

    /// Places everything for this frame (`update`, `render`'s sizes).
    pub fn frame(&mut self, q: &wgpu::Queue, f: &FlareFrame) {
        self.disc = None;
        self.drawn.clear();
        let mode = celestial_for(f.weather);
        let to_sun = f.to_sun.normalize_or(Vec3::Y);
        let distance = f.far * 0.85;
        let axes = |v: &Mat4| (Vec3::new(v.x_axis.x, v.y_axis.x, v.z_axis.x), Vec3::new(v.x_axis.y, v.y_axis.y, v.z_axis.y));
        let (right, up) = axes(&f.view);
        let mut u = FlareUniform::default();
        // The disc and the flare are drawn without a depth test; what stands at the eye (the 3D cab) hides both.
        if mode != Celestial::None && !f.covered {
            let moon = mode == Celestial::Moon;
            let name = if moon { "MOON" } else { "SUN02" };
            if self.groups.contains_key(name) {
                let radius = if moon { MOON_DISC_RADIUS } else { SUN_DISC_RADIUS };
                let at = f.eye + to_sun * distance;
                u.a = [at.x, at.y, at.z, distance * radius / self.master_radius];
                u.b = [right.x, right.y, right.z, 0.0];
                u.c = [up.x, up.y, up.z, 0.0];
                self.disc = Some(moon);
            }
        }
        // A sun below the horizon flares nowhere; nor one behind the eye.
        let forward = -Vec3::new(f.view.x_axis.z, f.view.y_axis.z, f.view.z_axis.z);
        let flare_on = mode == Celestial::Sun && f.show_flare && !f.covered && to_sun.y > 0.0 && forward.dot(to_sun) > 0.0;
        if flare_on {
            let clip = f.proj * f.view * (f.eye + to_sun * distance).extend(1.0);
            let screen = clip.truncate() / clip.w;
            let outside = screen.x.abs().max(screen.y.abs()) - 1.0;
            let edge = if outside <= 0.0 { 1.0 } else { (1.0 - outside / EDGE_FADE).max(0.0) };
            if edge > 0.0 && clip.w > 0.0 {
                // The share of the rays that reach the sun; the file's offsets are 1/256 ft. The rays sit within a foot of
                // the eye, so while the eye has moved less than that toward a sun in the same place, the share stands.
                let clear = match (&self.kept, f.test) {
                    (Some(k), _) if k.sun == to_sun && k.eye.distance_squared(f.eye) < OCCLUSION_MOVE_FT * OCCLUSION_MOVE_FT => k.clear,
                    (_, Some(test)) => {
                        let dir = [to_sun.x as f64, to_sun.y as f64, to_sun.z as f64];
                        let clear = self
                            .rays
                            .iter()
                            .filter(|[x, y]| {
                                let o = f.eye + right * (x / 256.0) + up * (y / 256.0);
                                !sun_blocked(test.height_at, [o.x as f64, o.y as f64, o.z as f64], dir, test.wraps, test.world_ft)
                            })
                            .count();
                        self.kept = Some(Kept { sun: to_sun, eye: f.eye, clear });
                        clear
                    }
                    (_, None) => self.rays.len(),
                };
                let visibility = clear as f32 / self.rays.len() as f32 * edge;
                if visibility > 0.0 {
                    let (half_w, half_h) = (f.size[0] as f32 / 2.0, f.size[1] as f32 / 2.0);
                    let focal = half_h / (f.fov_y / 2.0).tan();
                    let mut out = Vec::new();
                    for l in &self.layers {
                        let name = l.texture.trim_end_matches(".raw").trim_end_matches(".RAW").to_uppercase();
                        if !self.groups.contains_key(&name) {
                            continue;
                        }
                        let [x1, y1, x2, y2] = l.tex.map(|v| v / TEXTURE_UNITS);
                        self.drawn.push((name, out.len() as u32));
                        out.push(LayerInstance {
                            place: [screen.x * half_w * l.axis, screen.y * half_h * l.axis, 2.0 * focal * l.radius / self.master_radius, 0.0],
                            rect: [x1, y1, x2, y2],
                            opacity: visibility,
                        });
                    }
                    if !out.is_empty() {
                        q.write_buffer(&self.instances, 0, bytemuck::cast_slice(&out));
                    }
                    u.d = [half_w, half_h, 0.0, 0.0];
                }
            }
        }
        q.write_buffer(&self.uniforms, 0, bytemuck::bytes_of(&u));
    }

    /// Nothing this frame: not a race in the enhanced look.
    pub fn hide(&mut self) {
        self.disc = None;
        self.drawn.clear();
    }

    /// The disc in the world's pass, after the sky dome; `view_group` is the view's.
    pub fn draw_disc(&self, pass: &mut wgpu::RenderPass, view_group: &wgpu::BindGroup, stats: &mut crate::renderer::FrameStats) {
        let Some(moon) = self.disc else { return };
        let Some((_, light)) = self.groups.get(if moon { "MOON" } else { "SUN02" }) else { return };
        pass.set_pipeline(&self.disc_pipelines[moon as usize]);
        pass.set_bind_group(0, view_group, &[]);
        pass.set_bind_group(1, light, &[]);
        pass.set_bind_group(2, &self.uniform_group, &[]);
        pass.draw(0..6, 0..1);
        stats.draw_calls += 1;
        stats.triangles += 2;
    }

    /// The layers over the finished frame, into `target` (the window's view without the sRGB encoding).
    pub fn draw_layers(&self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, view_group: &wgpu::BindGroup, stats: &mut crate::renderer::FrameStats) {
        if self.drawn.is_empty() {
            return;
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("lens flare"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: target, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store } })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.layer_pipeline);
        pass.set_bind_group(0, view_group, &[]);
        pass.set_bind_group(2, &self.uniform_group, &[]);
        pass.set_vertex_buffer(0, self.instances.slice(..));
        for (name, k) in &self.drawn {
            let Some((screen, _)) = self.groups.get(name) else { continue };
            pass.set_bind_group(1, screen, &[]);
            pass.draw(0..6, *k..*k + 1);
            stats.draw_calls += 1;
            stats.triangles += 2;
        }
    }
}

/// The flare's group: its uniform, and the texel of how much of the sun shows through the sky.
fn uniform_group_with(d: &wgpu::Device, layout: &wgpu::BindGroupLayout, uniforms: &wgpu::Buffer, seen: &wgpu::TextureView) -> wgpu::BindGroup {
    d.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("flare"),
        layout,
        entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniforms.as_entire_binding() }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(seen) }],
    })
}

/// The cab is within this many feet of the eye; the flare's cover ray goes no further (cockpit3d.js `COVER_REACH_FT`).
const COVER_REACH_FT: f32 = 30.0;
/// cos(0.25 degree): the sun's move in the cab's frame below which the last cover test stands (`COVER_KEEP_COS`).
const COVER_KEEP_COS: f32 = 0.999_990_5;

/// The 3D cockpit's triangles in the truck's body frame (render/cockpit3d.js `covers`, its root's meshes), for the
/// lens flare's cover: the cab, and the parts as they stand at rest.
#[derive(Debug, Clone, Default)]
pub struct CabCover {
    pub triangles: Vec<[Vec3; 3]>,
    /// The last test: the sun's way and the eye in the cab's frame, and whether the cab stood in the way.
    kept: Option<(Vec3, Vec3, bool)>,
}

impl CabCover {
    /// The triangles of `meshes` (scene feet in the body frame), each moved by its offset.
    pub fn new(meshes: &[(&crate::scene::SceneMesh, Vec3)]) -> CabCover {
        let mut triangles = Vec::new();
        for (m, at) in meshes {
            let p = |i: u32| Vec3::new(m.positions[i as usize * 3], m.positions[i as usize * 3 + 1], m.positions[i as usize * 3 + 2]) + *at;
            if m.indices.is_empty() {
                for k in 0..m.positions.len() / 9 {
                    let k = k as u32 * 3;
                    triangles.push([p(k), p(k + 1), p(k + 2)]);
                }
            } else {
                for t in m.indices.as_chunks::<3>().0 {
                    triangles.push([p(t[0]), p(t[1]), p(t[2])]);
                }
            }
        }
        CabCover { triangles, kept: None }
    }

    /// Whether the cab stands between `origin` and the sun along `direction` (scene frame), the cab hung from `body`
    /// (`covers`): one ray through its triangles, both sides, kept while the sun stays within a quarter degree in the
    /// cab's own frame and the eye where it was.
    pub fn covers(&mut self, body: &Mat4, origin: Vec3, direction: Vec3) -> bool {
        let inverse = body.inverse();
        let dir = inverse.transform_vector3(direction).normalize_or_zero();
        let eye = inverse.transform_point3(origin);
        if let Some((d, e, hit)) = self.kept {
            if dir.dot(d) > COVER_KEEP_COS && eye.distance_squared(e) < 0.01 {
                return hit;
            }
        }
        // The ray's reach in the cab's frame (the body's scale is 1).
        let hit = self.triangles.iter().any(|[a, b, c]| {
            // Moller and Trumbore.
            let (e1, e2) = (*b - *a, *c - *a);
            let p = dir.cross(e2);
            let det = e1.dot(p);
            if det.abs() < 1e-9 {
                return false;
            }
            let inv = 1.0 / det;
            let t0 = eye - *a;
            let u = t0.dot(p) * inv;
            if !(0.0..=1.0).contains(&u) {
                return false;
            }
            let q = t0.cross(e1);
            let v = dir.dot(q) * inv;
            if v < 0.0 || u + v > 1.0 {
                return false;
            }
            let t = e2.dot(q) * inv;
            t > 0.0 && t <= COVER_REACH_FT
        });
        self.kept = Some((dir, eye, hit));
        hit
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cab_hides_the_sun_where_it_stands_in_the_way() {
        // A roof 4 ft over the eye, 2 ft either way.
        let roof = crate::scene::SceneMesh { positions: vec![-2.0, 4.0, -2.0, 2.0, 4.0, -2.0, 2.0, 4.0, 2.0, -2.0, 4.0, 2.0], indices: vec![0, 1, 2, 0, 2, 3], ..Default::default() };
        let mut cab = CabCover::new(&[(&roof, Vec3::ZERO)]);
        let body = Mat4::from_translation(Vec3::new(100.0, 5.0, -50.0));
        let eye = Vec3::new(100.0, 5.0, -50.0);
        assert!(cab.covers(&body, eye, Vec3::Y));
        assert!(!cab.covers(&body, eye, Vec3::new(1.0, 0.2, 0.0).normalize()));
        // A sun beyond the cover's reach is not hidden by a roof 40 ft up.
        let mut far = CabCover::new(&[(&roof, Vec3::new(0.0, 36.0, 0.0))]);
        assert!(!far.covers(&body, eye, Vec3::Y));
    }

    #[test]
    fn the_sky_shows_the_sun_by_day_the_moon_at_night() {
        assert_eq!(celestial_for(0), Celestial::Sun);
        assert_eq!(celestial_for(1), Celestial::Sun);
        assert_eq!(celestial_for(7), Celestial::Moon);
        for w in [2, 3, 4, 5, 6, 8] {
            assert_eq!(celestial_for(w), Celestial::None);
        }
    }

    #[test]
    fn a_hill_toward_the_sun_hides_it_and_a_level_drawn_once_has_nothing_past_its_edges() {
        // A wall 200 ft high at game x 1000 to 1200; the eye at x 500, 10 ft up, the sun low to the east (scene +x).
        let wall = |x: f64, _z: f64| if (1000.0..1200.0).contains(&x) { 200.0 } else { 0.0 };
        let dir = [0.98, 0.2, 0.0];
        assert!(sun_blocked(&wall, [500.0, 10.0, -500.0], dir, true, 8192.0));
        // High enough over it, the sun is clear.
        assert!(!sun_blocked(&wall, [500.0, 10.0, -500.0], [0.7, 0.71, 0.0], true, 8192.0));
        // Toward the west there is nothing until the wall comes round again, within the reach: the world wraps.
        assert!(sun_blocked(&wall, [500.0, 10.0, -500.0], [-0.995, 0.02, 0.0], true, 8192.0));
        assert!(!sun_blocked(&wall, [500.0, 10.0, -500.0], [-0.995, 0.02, 0.0], false, 8192.0));
    }
}
