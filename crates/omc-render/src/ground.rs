//! The ground and the ground boxes, drawn by a material of their own (ground.wgsl) after the rest of what is opaque
//! (OpenMTM2 render/track-scene.js `GROUND_ORDER`), at every preset:
//!
//! - **Its tiles from a stack** (OpenMTM2 `src/render/ground-detail.js` `createGroundTiles`, `stackLayers`): in an atlas
//!   a tile's neighbours are other tiles, so it cannot be shrunk for the distance without their colours running in.
//!   The stack has a layer a tile, each filtered down by itself (its own smaller copies, sixteen samples across a slant).
//!   A level with no atlas layout, or more slots than the card holds layers, keeps its atlas, unfiltered for the
//!   distance (track-scene.js `createTerrainAtlas`: no smaller copies, clamped at its edges).
//! - **The drawn ground's two levels** (Smooth terrain, snow with depth: worker/relief-mesh.js), each chunk fine within
//!   `FINE_RANGE_FT` of the eye and coarse beyond (track-scene.js `updateTrackWorld`).
//! - **"Ground detail"** (`createGroundDetail`), **"Rain puddles"** and **"Snow cover"** (render/ground-surface.js):
//!   compiled in by their switches (`GroundKey`), each Off drawing the ground without them. The weather's clocks are
//!   ground-surface.js `set` and `update` (`GroundClock`).
//! - **PBR material layers** (docs/PBR_MATERIALS.md): an OpenMetalCrush desktop addition with no OpenMTM2
//!   counterpart. Each slot's values (rows 1 and 2 of `place`) and, where a material pack gives its ground texture
//!   maps, a normal and an ORM map from one texture array (row 3, `upload_terrain_maps`), laid over the tile or over
//!   the world. The ground boxes' faces take both as the ground does. The ground (not the boxes) also takes the ruts
//!   the tires leave in soft ground as ground pressed down, from the soft ground's map (tire_tracks.rs `SoftMap`, bound
//!   by `set_ruts`; docs/PBR_MATERIALS.md, "Ruts in soft ground").
//!
//! The pipelines are built on a thread while the track loads (`prepare`), as the world's are.

use crate::fog::srgb_to_linear;
use crate::scene::{GroundChunk, GroundStack, GroundStacks, GroundTiles, TextureArray, TrackScene};
use crate::shader::Shaders;
use bytemuck::{Pod, Zeroable};
use omc_rules::ground_weather::{ground_wetness, puddles_filled, snow_down, SNOW_START};
use omc_rules::weather::weather_look;

pub const GROUND: (&str, &str) = ("ground.wgsl", include_str!("shaders/ground.wgsl"));
/// The shade under a truck with Natural light (render/contact-shade.js).
pub const CONTACT: (&str, &str) = ("contact_shade.wgsl", include_str!("shaders/contact_shade.wgsl"));
/// The patch reaches this far beyond the truck's wheels, feet, and lies this far over the ground (contact-shade.js
/// `MARGIN_FT`, `LIFT_FT`).
const SHADE_MARGIN_FT: f64 = 2.5;
const SHADE_LIFT_FT: f64 = 0.12;
/// The trucks a frame's patches are kept for.
const SHADE_TRUCKS: usize = 16;

/// A truck's shade patch this frame (contact-shade.js `update`): its four corners in the scene (uv (0,0), (1,0), (0,1),
/// (1,1)), and how far the wheels' undersides are off the ground under it, feet.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ContactPatch {
    pub corners: [[f32; 3]; 4],
    pub clear_ft: f32,
}

/// The patch under a truck with wheel anchors `hubs` (body feet, game axes) and tires of `radius_ft`, drawn at `pose`,
/// over `ground` (the height of what is drawn under a point, game feet: the ice in Snow over the water).
pub fn contact_patch(hubs: &[Option<[f64; 3]>; 4], radius_ft: f64, pose: &crate::truck::TruckPose, ground: &dyn Fn(f64, f64) -> f64) -> Option<ContactPatch> {
    let hubs: Vec<[f64; 3]> = hubs.iter().flatten().copied().collect();
    if hubs.is_empty() {
        return None;
    }
    let max_x = hubs.iter().map(|h| h[0].abs()).fold(f64::MIN, f64::max);
    let (min_z, max_z) = hubs.iter().fold((f64::MAX, f64::MIN), |(a, b), h| (a.min(h[2]), b.max(h[2])));
    let width = max_x * 2.0 + radius_ft + SHADE_MARGIN_FT * 2.0;
    let length = max_z - min_z + radius_ft * 2.0 + SHADE_MARGIN_FT * 2.0;
    let middle = (max_z + min_z) / 2.0;
    let hub_y = hubs.iter().map(|h| h[1]).fold(f64::MAX, f64::min) - radius_ft;
    let reach = width.max(length) / 2.0;
    // The heading: the body's forward axis over the ground (`euler[2]`).
    let m = &pose.matrix;
    let (fx, fz) = (m[2], m[8]);
    let h = fx.hypot(fz).max(1e-9);
    let (sin, cos) = (fx / h, fz / h);
    // The patch's middle is under the middle of the wheels; the ground's lie there from a point ahead and one to the side.
    let (x, z) = (pose.pos[0] + sin * middle, pose.pos[2] + cos * middle);
    let y = ground(x, z);
    let d = reach * 0.6;
    let ahead = ground(x + sin * d, z + cos * d) - ground(x - sin * d, z - cos * d);
    let across = ground(x + cos * d, z - sin * d) - ground(x - cos * d, z + sin * d);
    let norm = |v: [f64; 3]| {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-12);
        [v[0] / l, v[1] / l, v[2] / l]
    };
    let crossv = |a: [f64; 3], b: [f64; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    // Game axes to the scene's: z is mirrored.
    let forward = norm([sin * 2.0 * d, ahead, -cos * 2.0 * d]);
    let side = norm([cos * 2.0 * d, across, sin * 2.0 * d]);
    let mut up = norm(crossv(side, forward));
    if up[1] < 0.0 {
        up = up.map(|v| -v);
    }
    let side = norm(crossv(forward, up));
    let centre = [x, y + SHADE_LIFT_FT, -z];
    let corner = |u: f64, v: f64| -> [f32; 3] {
        let (lx, lz) = ((u - 0.5) * width, (v - 0.5) * length);
        std::array::from_fn(|k| (centre[k] + side[k] * lx + forward[k] * lz) as f32)
    };
    Some(ContactPatch { corners: [corner(0.0, 0.0), corner(1.0, 0.0), corner(0.0, 1.0), corner(1.0, 1.0)], clear_ft: (pose.pos[1] + hub_y - y) as f32 })
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ShadeVertex {
    pos: [f32; 3],
    uv: [f32; 2],
    opacity: f32,
}

/// The drawn ground's chunks are drawn fine within this distance of the eye, with this much play (track-scene.js
/// `FINE_RANGE_FT`, `FINE_PLAY_FT`).
pub const FINE_RANGE_FT: f64 = 2400.0;
pub const FINE_PLAY_FT: f64 = 160.0;
/// A chunk's side, cells (worker/relief-mesh.js `CHUNK_CELLS`).
const CHUNK_FT: f64 = 64.0 * 32.0;
/// When the weather turns, the ground dries and the snow goes over this long, seconds (ground-surface.js `DRY_SECONDS`,
/// `MELT_SECONDS`).
const DRY_SECONDS: f64 = 45.0;
const MELT_SECONDS: f64 = 12.0;
const RAIN: i32 = 4;
const SNOW: i32 = 5;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// What the ground's pipelines are built for: the world's picture and switches (`RenderVisuals::defines`), and the
/// ground's own switches.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GroundKey {
    pub format: wgpu::TextureFormat,
    pub samples: u32,
    /// The world's defines the ground takes (NATURAL_LIGHT, VOLUMETRIC).
    pub defines: Vec<&'static str>,
    pub detail: bool,
    /// With `detail`, the grain on the boxes too (`groundBoxGrain`); without, the boxes take their tiles plain.
    pub box_grain: bool,
    pub puddles: bool,
    pub snow: bool,
    /// "Reflective water" dresses the ground (not the boxes) as the water's bed (water.rs `Bed`, group 2).
    pub water_bed: bool,
    /// The puddles read the waves the trucks stir (water_ripples.rs through water.rs `Bed`, group 2: `GFX_RIPPLES`).
    pub ripples: bool,
    /// With the volume and the backdrops drawn, the ground and the boxes faded into them too (`FADE_SOLID`).
    pub fade: bool,
    /// Screen-Space Reflections on Rain puddles (`SSR` define and group 3 binding).
    pub ssr: bool,
    /// Physically based terrain material layers (`GROUND_PBR` define, per-slot properties in rows 1 to 3 of `place`, the
    /// terrain maps at binding 17, the soft ground's map at binding 18).
    pub pbr: bool,
}

impl GroundKey {
    /// The shader's defines for the ground (`boxes` false) or the ground boxes.
    pub fn shader_defines(&self, boxes: bool) -> Vec<&'static str> {
        let mut d: Vec<&'static str> = self.defines.iter().copied().filter(|d| matches!(*d, "NATURAL_LIGHT" | "VOLUMETRIC" | "POOLS" | "REALISTIC_SKY" | "RT_LAMP_SHADOWS")).collect();
        if self.detail && (!boxes || self.box_grain) {
            d.push("GROUND_DETAIL");
        }
        if self.pbr {
            d.push("GROUND_PBR");
        }
        if self.puddles {
            d.push("GROUND_WET");
        }
        if self.snow {
            d.push("GROUND_SNOW");
        }
        if self.puddles || self.snow {
            d.push("GROUND_WEATHER");
        }
        if boxes {
            d.push("BOXES");
        } else {
            if self.water_bed {
                d.push("WATER_BED");
            }
            if self.ripples && self.puddles {
                d.push("GROUND_RIPPLES");
            }
            if self.ssr && self.puddles {
                d.push("SSR");
            }
        }
        d
    }
}

/// The ground's uniform (ground.wgsl `Ground`).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
struct GroundUniform {
    atlas: [f32; 4],
    tile: [f32; 4],
    det_sun: [f32; 4],
    gfx: [f32; 4],
    gfx_sun: [f32; 4],
    gfx_sky: [f32; 4],
    gfx_has: [f32; 4],
    sky_cap: [f32; 4],
    horizon: [f32; 4],
    mud: [f32; 4],
    stack_sides: [f32; 4],
    /// The grain's share map over the ground (`share_map`): its corner (scene x, z), and 1 over its width and depth in
    /// feet; all 0 where there is none.
    share_map: [f32; 4],
    /// With PBR material layers, the soft ground's map (`set_ruts`): its corner (scene x, z), 1 while it is drawn, 1
    /// over its width (feet); all 0 where there is none.
    ruts: [f32; 4],
}

/// The ground's bind group layout (ground.wgsl group 1); with `pbr` (PBR material layers, `GROUND_PBR`) also the terrain
/// maps' array (binding 17), bound whether or not the track has maps, and the soft ground's map (binding 18), bound
/// whether or not it is made, so that the layout is the key's alone. Without them the ground reads 16 sampled textures
/// in its fragment stage at the least (5 in the view's group, 11 here: wgpu's default
/// `max_sampled_textures_per_shader_stage`), and the two maps make 18 (2 more each with Reflective water's bed and
/// Screen-Space Reflections): a desktop adapter's limits, which the renderer asks for, hold them.
pub fn bind_layout(d: &wgpu::Device, pbr: bool) -> wgpu::BindGroupLayout {
    d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("ground"), entries: &layout_entries(pbr) })
}

/// The entries of `bind_layout`.
fn layout_entries(pbr: bool) -> Vec<wgpu::BindGroupLayoutEntry> {
    let f = wgpu::ShaderStages::FRAGMENT;
    let vf = wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT;
    let tex = |binding: u32, dim: wgpu::TextureViewDimension| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: f,
        ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: dim, multisampled: false },
        count: None,
    };
    let sampler = |binding: u32| wgpu::BindGroupLayoutEntry { binding, visibility: f, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None };
    let d2 = wgpu::TextureViewDimension::D2;
    let arr = wgpu::TextureViewDimension::D2Array;
    let mut entries = vec![
        tex(0, arr),
        sampler(1),
        wgpu::BindGroupLayoutEntry {
            binding: 2,
            visibility: vf,
            ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        },
        tex(3, d2),
        tex(4, d2),
        sampler(5),
        sampler(6),
        tex(7, d2),
        tex(8, d2),
        tex(9, d2),
        sampler(10),
        tex(11, arr),
        sampler(12),
        // The other stacks (`uDetTiles1` to 3) and the table of which stack and layer a slot is in (`uDetPlace`).
        tex(13, arr),
        tex(14, arr),
        tex(15, arr),
        tex(16, d2),
    ];
    if pbr {
        // The terrain maps (`GroundPbrMaps`): a normal and an ORM a pair.
        entries.push(tex(TERRAIN_MAPS_BINDING, arr));
        // The soft ground's map (tire_tracks.rs `SoftMap`).
        entries.push(tex(RUT_MAP_BINDING, d2));
    }
    entries
}

/// The terrain maps' binding in group 1 (ground.wgsl `terrain_maps`), with `GROUND_PBR`.
const TERRAIN_MAPS_BINDING: u32 = 17;
/// The soft ground's map's binding in group 1 (ground.wgsl `rut_map`), with `GROUND_PBR`.
const RUT_MAP_BINDING: u32 = 18;
/// The rows of the table of slots (`place`): where each slot's tile is; with PBR material layers its values in rows 1
/// and 2 and its terrain maps in row 3.
const PLACE_ROWS_PBR: u32 = 4;

/// The terrain maps as a texture array with their smaller copies, each made on the CPU from the one above (`map_mip`),
/// and the pairs it holds: the track's maps, or a 1 x 1 pair of nothing (0 pairs) where there are none or they do not
/// fit the card.
fn upload_terrain_maps(d: &wgpu::Device, q: &wgpu::Queue, maps: Option<&crate::scene::GroundPbrMaps>) -> (wgpu::TextureView, u64, u32) {
    let limits = d.limits();
    let usable = maps.filter(|m| {
        let bytes = m.side as usize * m.side as usize * 4;
        m.side > 0 && !m.layers.is_empty() && m.layers.len() % 2 == 0 && m.side <= limits.max_texture_dimension_2d && m.layers.len() as u32 <= limits.max_texture_array_layers && m.layers.iter().all(|l| l.len() == bytes)
    });
    let blank = [vec![128, 128, 255, 255], vec![255, 255, 0, 0]];
    let (side, layers): (u32, Vec<&[u8]>) = match usable {
        Some(m) => (m.side, m.layers.iter().map(|l| l.as_slice()).collect()),
        None => (1, blank.iter().map(|l| l.as_slice()).collect()),
    };
    let mips = 32 - side.leading_zeros();
    let tex = d.create_texture(&wgpu::TextureDescriptor {
        label: Some("terrain maps"),
        size: wgpu::Extent3d { width: side, height: side, depth_or_array_layers: layers.len() as u32 },
        mip_level_count: mips,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let mut bytes = 0u64;
    for (layer, px) in layers.iter().enumerate() {
        let normal = layer % 2 == 0;
        let mut level = px.to_vec();
        let mut s = side;
        for mip in 0..mips {
            q.write_texture(
                wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: mip, origin: wgpu::Origin3d { x: 0, y: 0, z: layer as u32 }, aspect: wgpu::TextureAspect::All },
                &level,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(s * 4), rows_per_image: Some(s) },
                wgpu::Extent3d { width: s, height: s, depth_or_array_layers: 1 },
            );
            bytes += level.len() as u64;
            if mip + 1 < mips {
                level = map_mip(&level, s, normal);
                s = (s / 2).max(1);
            }
        }
    }
    let pairs = if usable.is_some() { (layers.len() / 2) as u32 } else { 0 };
    (tex.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() }), bytes, pairs)
}

/// A square map layer `side` across halved: each texel the mean of the four under it, a normal's put back to unit
/// length and kept facing out (`upload_terrain_maps`).
fn map_mip(level: &[u8], side: u32, normal: bool) -> Vec<u8> {
    let (s, n) = (side as usize, (side as usize / 2).max(1));
    let mut out = vec![0u8; n * n * 4];
    for y in 0..n {
        for x in 0..n {
            let mut sum = [0f32; 4];
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (sx, sy) = ((x * 2 + dx).min(s - 1), (y * 2 + dy).min(s - 1));
                for (c, v) in sum.iter_mut().enumerate() {
                    *v += level[(sy * s + sx) * 4 + c] as f32 / 4.0;
                }
            }
            if normal {
                let [nx, ny, nz] = [sum[0], sum[1], sum[2]].map(|v| v / 255.0 * 2.0 - 1.0);
                let nz = nz.max(0.01);
                let inv = 1.0 / (nx * nx + ny * ny + nz * nz).sqrt();
                for (c, v) in [nx, ny, nz].into_iter().enumerate() {
                    sum[c] = (v * inv * 0.5 + 0.5) * 255.0;
                }
            }
            for c in 0..4 {
                out[(y * n + x) * 4 + c] = sum[c].round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

/// The ground's two pipelines (the ground, the ground boxes) for one `GroundKey`.
pub struct GroundPipelines {
    pub key: GroundKey,
    layout: wgpu::BindGroupLayout,
    ground: wgpu::RenderPipeline,
    boxes: wgpu::RenderPipeline,
    /// The shade under the trucks, with Natural light.
    contact: Option<wgpu::RenderPipeline>,
    /// With the volume, the ground and the boxes drawn blended where the far fade dissolves them into a drawn backdrop
    /// (atmosphere.js `fadesToBackdrop`, `solidWhenNear`; ground.wgsl `FADE_SOLID`).
    fading: Option<(wgpu::RenderPipeline, wgpu::RenderPipeline)>,
}

impl GroundPipelines {
    /// Builds them; `view_layout` is the world's group 0 and `vertex` its vertex layout.
    pub fn new(d: &wgpu::Device, shaders: &mut Shaders, view_layout: &wgpu::BindGroupLayout, vertex: wgpu::VertexBufferLayout, key: GroundKey) -> Result<GroundPipelines, String> {
        let since = std::time::Instant::now();
        let built = Self::build(d, shaders, view_layout, vertex, key);
        crate::shader::trace("ground", since);
        built
    }

    fn build(d: &wgpu::Device, shaders: &mut Shaders, view_layout: &wgpu::BindGroupLayout, vertex: wgpu::VertexBufferLayout, key: GroundKey) -> Result<GroundPipelines, String> {
        let layout = bind_layout(d, key.pbr);
        let bed = crate::water::bed_layout(d);
        let ssr = (key.ssr && key.puddles).then(|| crate::ssr::layout(d));
        let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("ground"), bind_group_layouts: &[Some(view_layout), Some(&layout), (key.water_bed || key.ripples).then_some(&bed), ssr.as_ref()], immediate_size: 0 });
        // Faded: source alpha over what is there, the picture's alpha kept (`fadesToBackdrop`).
        let over = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::SrcAlpha, dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha, operation: wgpu::BlendOperation::Add };
        let keep = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add };
        // The modules first (naga_oil), then each pipeline on a thread of its own (shader.rs `parallel`).
        let fades: &[bool] = if key.fade { &[false, true] } else { &[false] };
        let mut variants = Vec::new();
        for &fade in fades {
            for boxes in [false, true] {
                let mut defs = key.shader_defines(boxes);
                if fade {
                    defs.push("FADE_SOLID");
                }
                variants.push((boxes, fade, shaders.module(d, GROUND, &defs)?));
            }
        }
        let make_with = |boxes: bool, fade: bool, module: &wgpu::ShaderModule| -> wgpu::RenderPipeline {
            let targets = [Some(wgpu::ColorTargetState { format: key.format, blend: fade.then_some(wgpu::BlendState { color: over, alpha: keep }), write_mask: wgpu::ColorWrites::ALL })];
            d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(if boxes { "ground boxes" } else { "ground" }),
                layout: Some(&pl),
                vertex: wgpu::VertexState { module, entry_point: Some("vs_main"), compilation_options: Default::default(), buffers: &[Some(vertex.clone())] },
                primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, front_face: wgpu::FrontFace::Ccw, cull_mode: Some(wgpu::Face::Back), ..Default::default() },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState { count: key.samples, ..Default::default() },
                fragment: Some(wgpu::FragmentState { module, entry_point: Some("fs_main"), compilation_options: Default::default(), targets: &targets }),
                multiview_mask: None,
                cache: crate::pipeline_cache::get(d),
            })
        };
        let contact_module = if key.defines.contains(&"NATURAL_LIGHT") {
            let defs: Vec<&'static str> = key.defines.iter().copied().filter(|d| *d == "VOLUMETRIC").collect();
            Some(shaders.module(d, CONTACT, &defs)?)
        } else {
            None
        };
        // The contact shade's pipeline is the last job (None), built beside the ground's.
        let jobs: Vec<Option<(bool, bool, wgpu::ShaderModule)>> = variants.into_iter().map(Some).chain(contact_module.is_some().then_some(None)).collect();
        let mut built = crate::shader::parallel(jobs, |job| match job {
            Some((boxes, fade, module)) => Some(make_with(boxes, fade, &module)),
            None => contact_module.as_ref().map(|module| contact_pipeline(d, view_layout, module, key.format, key.samples)),
        })
        .into_iter();
        let mut next = || built.next().flatten().ok_or_else(|| "the ground's pipelines".to_string());
        let ground = next()?;
        let boxes = next()?;
        let fading = if fades.len() > 1 { Some((next()?, next()?)) } else { None };
        let contact = if contact_module.is_some() { Some(next()?) } else { None };
        Ok(GroundPipelines { key, layout, ground, boxes, contact, fading })
    }
}

/// The shade under the trucks' pipeline (contact-shade.js), with Natural light.
fn contact_pipeline(d: &wgpu::Device, view_layout: &wgpu::BindGroupLayout, module: &wgpu::ShaderModule, format: wgpu::TextureFormat, samples: u32) -> wgpu::RenderPipeline {
    let cpl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("contact shade"), bind_group_layouts: &[Some(view_layout)], immediate_size: 0 });
    let attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Float32];
    let vb = wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<ShadeVertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &attrs };
    let targets = [Some(wgpu::ColorTargetState { format, blend: Some(wgpu::BlendState::ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })];
    d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("contact shade"),
        layout: Some(&cpl),
        vertex: wgpu::VertexState { module, entry_point: Some("vs_main"), compilation_options: Default::default(), buffers: &[Some(vb)] },
        primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, ..Default::default() },
        // Not writing depth, drawn a little toward the eye (`polygonOffsetFactor` -2, `polygonOffsetUnits` -2).
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: Default::default(),
            bias: wgpu::DepthBiasState { constant: -2, slope_scale: -2.0, clamp: 0.0 },
        }),
        multisample: wgpu::MultisampleState { count: samples, ..Default::default() },
        fragment: Some(wgpu::FragmentState { module, entry_point: Some("fs_main"), compilation_options: Default::default(), targets: &targets }),
        multiview_mask: None,
        cache: crate::pipeline_cache::get(d),
    })
}

/// The pipelines being built on a thread while the track loads.
pub struct PendingGround {
    pub key: GroundKey,
    handle: std::thread::JoinHandle<Result<GroundPipelines, String>>,
}

/// Starts building the ground's pipelines for `key` (`Renderer::prepare_visuals`).
pub fn prepare(d: &wgpu::Device, view_layout: &wgpu::BindGroupLayout, vertex: wgpu::VertexBufferLayout<'static>, key: GroundKey) -> PendingGround {
    let (d, view_layout, k) = (d.clone(), view_layout.clone(), key.clone());
    let handle = std::thread::spawn(move || {
        let mut shaders = Shaders::new()?;
        GroundPipelines::new(&d, &mut shaders, &view_layout, vertex, k)
    });
    PendingGround { key, handle }
}

impl PendingGround {
    pub fn join(self) -> Result<GroundPipelines, String> {
        self.handle.join().unwrap_or_else(|_| Err("the ground's pipelines' thread stopped".into()))
    }
}

/// The ground's weather (ground-surface.js `set`, `update`): how wet it is, how full its puddles, how much of the snow
/// is down, and its clock.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct GroundClock {
    pub puddles: bool,
    pub snow: bool,
    pub weather: i32,
    pub wet: f64,
    pub filled: f64,
    pub down: f64,
    rain_seconds: f64,
    snow_seconds: f64,
    snow_start: f64,
    pub seconds: f64,
}

impl GroundClock {
    pub fn new(puddles: bool, snow: bool) -> GroundClock {
        GroundClock { puddles, snow, weather: -1, ..Default::default() }
    }

    /// The weather changed (or began). `instant` at a race's start: in Rain the ground is wet and its puddles full
    /// already, and in Snow part of the snow is already down; a change during a race comes on from nothing.
    pub fn set(&mut self, next: i32, instant: bool) {
        if next == SNOW && self.weather != SNOW {
            self.snow_seconds = 0.0;
            self.snow_start = if instant { SNOW_START } else { self.down };
        }
        if instant {
            let raining = self.puddles && next == RAIN;
            self.rain_seconds = if raining { 600.0 } else { 0.0 };
            self.wet = if raining { 1.0 } else { 0.0 };
            self.filled = self.wet;
            self.down = if self.snow && next == SNOW { SNOW_START } else { 0.0 };
        }
        self.weather = next;
    }

    /// `dt` seconds on (`update`).
    pub fn update(&mut self, dt: f64) {
        if self.puddles && self.weather == RAIN {
            self.rain_seconds += dt;
            self.wet = self.wet.max(ground_wetness(self.rain_seconds));
            self.filled = self.filled.max(puddles_filled(self.rain_seconds));
        } else {
            self.rain_seconds = 0.0;
            self.wet = (self.wet - dt / DRY_SECONDS).max(0.0);
            self.filled = (self.filled - dt / DRY_SECONDS).max(0.0);
        }
        if self.snow && self.weather == SNOW {
            self.snow_seconds += dt;
            self.down = snow_down(self.snow_seconds, self.snow_start);
        } else {
            self.down = (self.down - dt / MELT_SECONDS).max(0.0);
        }
        self.seconds = (self.seconds + dt) % 4096.0;
    }

    /// `uGfx`: wet, puddles filled (none while dry), snow down, seconds.
    pub fn uniform(&self) -> [f32; 4] {
        [self.wet as f32, if self.wet > 0.0 { self.filled as f32 } else { 0.0 }, self.down as f32, self.seconds as f32]
    }
}

/// A run of the world's indices (renderer.rs `Draw`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct IndexRun {
    pub first_index: u32,
    pub index_count: u32,
    pub base_vertex: i32,
}

/// What the ground draws, in the world's vertex and index buffers: the ground itself (one run, or the drawn ground's
/// chunks at two levels), the ground boxes.
#[derive(Debug, Clone, Default)]
pub struct GroundRuns {
    pub plain: Option<IndexRun>,
    /// Each chunk's fine and coarse run, its centre (game x, z) and its lowest and highest point.
    pub chunks: Vec<ChunkRuns>,
    pub boxes: Option<IndexRun>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChunkRuns {
    pub fine: IndexRun,
    pub coarse: IndexRun,
    pub x: f64,
    pub z: f64,
    pub radius: f64,
    /// Its lowest and highest point at either level, scene feet (its box for Skip hidden scenery, occlusion.rs).
    pub low: f32,
    pub high: f32,
}

impl ChunkRuns {
    /// Chunk `fine` with its coarse twin `coarse` (the same cells), each level's mesh at `fine_base` / `coarse_base`.
    pub fn of(fine: &GroundChunk, fine_base: IndexRun, coarse: &GroundChunk, coarse_base: IndexRun) -> ChunkRuns {
        let run = |c: &GroundChunk, b: IndexRun| IndexRun { first_index: b.first_index + c.first_index, index_count: c.index_count, base_vertex: b.base_vertex };
        let half = CHUNK_FT / 2.0;
        let rise = ((fine.high.max(coarse.high) - fine.low.min(coarse.low)) / 2.0) as f64;
        ChunkRuns {
            fine: run(fine, fine_base),
            coarse: run(coarse, coarse_base),
            x: (fine.col as f64 + 0.5) * CHUNK_FT,
            z: (fine.row as f64 + 0.5) * CHUNK_FT,
            radius: (half * half * 2.0 + rise * rise).sqrt(),
            low: fine.low.min(coarse.low),
            high: fine.high.max(coarse.high),
        }
    }
}

/// The game's own ground (two triangles a cell, one part) with its triangles put in order of the chunk of `CHUNK_FT`
/// their middle lies in, and those chunks, so the plain ground is drawn and left out of view chunk by chunk as the drawn
/// ground is. None for a mesh of more than one part, or none at all.
pub fn chunk_plain(mesh: &crate::scene::SceneMesh) -> Option<(crate::scene::SceneMesh, Vec<GroundChunk>)> {
    let [part] = mesh.parts.as_slice() else { return None };
    if part.first_index != 0 || part.index_count as usize != mesh.indices.len() || mesh.indices.is_empty() {
        return None;
    }
    let pos = |v: u32| {
        let i = v as usize * 3;
        [mesh.positions[i], mesh.positions[i + 1], mesh.positions[i + 2]]
    };
    // Each triangle's chunk: column by scene x, row by game z (scene z mirrored).
    let mut by_chunk: std::collections::BTreeMap<(i64, i64), Vec<[u32; 3]>> = std::collections::BTreeMap::new();
    for t in mesh.indices.as_chunks::<3>().0 {
        let [a, b, c] = t.map(pos);
        let (x, z) = ((a[0] + b[0] + c[0]) as f64 / 3.0, -(a[2] + b[2] + c[2]) as f64 / 3.0);
        by_chunk.entry(((z / CHUNK_FT).floor() as i64, (x / CHUNK_FT).floor() as i64)).or_default().push(*t);
    }
    if by_chunk.keys().any(|&(r, c)| r < 0 || c < 0) {
        return None;
    }
    let mut out = mesh.clone();
    out.indices.clear();
    let mut chunks = Vec::with_capacity(by_chunk.len());
    for ((row, col), tris) in by_chunk {
        let first_index = out.indices.len() as u32;
        let (mut low, mut high) = (f32::MAX, f32::MIN);
        for t in &tris {
            for &v in t {
                let y = pos(v)[1];
                low = low.min(y);
                high = high.max(y);
            }
            out.indices.extend_from_slice(t);
        }
        chunks.push(GroundChunk { row: row as u32, col: col as u32, first_index, index_count: (tris.len() * 3) as u32, low, high });
    }
    Some((out, chunks))
}

/// One frame's input (`Renderer::render`).
pub struct GroundFrame {
    /// The eye, game feet (z not mirrored), for the levels of detail.
    pub eye_game: [f64; 3],
    /// The world copies this frame (view.copies: scene offsets, w 1 when drawn).
    pub copies: [[f32; 4]; 9],
    pub draw_distance_ft: f64,
    pub time_s: f64,
    pub weather: i32,
    pub flash: f32,
    /// The way to the sun (scene).
    pub to_sun: [f32; 3],
    /// The fog's colour, linear (`scene.fog.color`).
    pub fog: [f32; 3],
    /// The sky's dome is drawn this frame.
    pub sky_shown: bool,
}

/// A loaded track's ground.
pub struct Ground {
    pipelines: GroundPipelines,
    group: wgpu::BindGroup,
    uniform_buf: wgpu::Buffer,
    uniform: GroundUniform,
    runs: GroundRuns,
    /// Each chunk drawn fine in each copy (`chunk.near`).
    near: Vec<[bool; 9]>,
    clock: GroundClock,
    last_time: Option<f64>,
    single_copy: bool,
    /// The eye (game feet) and the view's range this frame, for the chunks' levels and their range.
    eye_game: [f64; 3],
    draw_distance_ft: f64,
    /// The sky's cap colour (linear), where the level has a dome.
    sky_cap: Option<[f32; 3]>,
    /// The sky art's mean colour, linear (`skyAverage`).
    sky_average: [f32; 3],
    /// The trucks' shade patches (two triangles each) and how many vertices are drawn this frame.
    shade_buf: Option<wgpu::Buffer>,
    shade_count: u32,
    /// The puddle map and the cloud noise, for what goes under the puddles (ground-surface.js `pools`: the ruts), with
    /// "Rain puddles" on a level that has puddles. The same textures the ground reads.
    pools: Option<(wgpu::TextureView, wgpu::TextureView)>,
    /// What its bind group binds, kept to make it again over another soft ground's map (`set_ruts`), and which map it
    /// binds now (0: none).
    parts: GroupParts,
    rut_map: u64,
    pub bytes: u64,
}

/// What the ground's bind group binds (`Ground::new`): its views and samplers by binding, and with PBR material layers
/// what stands in the soft ground's map's place until it is made (a texel of untouched ground).
struct GroupParts {
    views: Vec<(u32, wgpu::TextureView)>,
    samplers: Vec<(u32, wgpu::Sampler)>,
    no_ruts: Option<wgpu::TextureView>,
}

impl GroupParts {
    /// The bind group over `uniform` and the soft ground's map `ruts` (or none, the stand-in).
    fn group(&self, d: &wgpu::Device, layout: &wgpu::BindGroupLayout, uniform: &wgpu::Buffer, ruts: Option<&wgpu::TextureView>) -> wgpu::BindGroup {
        let mut entries: Vec<wgpu::BindGroupEntry> = vec![wgpu::BindGroupEntry { binding: 2, resource: uniform.as_entire_binding() }];
        entries.extend(self.views.iter().map(|(b, v)| wgpu::BindGroupEntry { binding: *b, resource: wgpu::BindingResource::TextureView(v) }));
        entries.extend(self.samplers.iter().map(|(b, s)| wgpu::BindGroupEntry { binding: *b, resource: wgpu::BindingResource::Sampler(s) }));
        if let Some(blank) = &self.no_ruts {
            entries.push(wgpu::BindGroupEntry { binding: RUT_MAP_BINDING, resource: wgpu::BindingResource::TextureView(ruts.unwrap_or(blank)) });
        }
        entries.sort_by_key(|e| e.binding);
        d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("ground"), layout, entries: &entries })
    }
}

/// The grain's share map's texel, feet: a cell of the game's ground (`share_map`).
const SHARE_CELL_FT: f32 = 32.0;
/// The share map's widest side, texels; a wider world takes wider texels.
const SHARE_MAP_MAX: f32 = 1024.0;

/// OMC only (user, 2026-12-05; OpenMTM2 takes each tile's share as it is, docs/OPENMTM2_BUGS.md): the grain's share
/// over the ground `mesh`, a texel a 32 ft cell, so that ground.wgsl blends it across a cell between two kinds of
/// ground (snow beside dirt) instead of changing it at the cell's edge. Each texel holds the mean share of the
/// triangles whose middle falls in it, red the share times green, green 1 where any does (0 round the edge and in the
/// holes, which the blend leaves out). `slot_share` is each atlas slot's share, 0 to 255. Returns the texels' width,
/// depth, bytes, and the uniform's `share_map`.
fn share_map(mesh: &crate::scene::SceneMesh, tiles: &GroundTiles, slot_share: &[u8]) -> Option<(u32, u32, Vec<u8>, [f32; 4])> {
    let (pos, uv) = (&mesh.positions, &mesh.uvs);
    let n = pos.len() / 3;
    if n == 0 || uv.len() < n * 2 || slot_share.is_empty() || tiles.width == 0 || tiles.height == 0 {
        return None;
    }
    let (mut lo, mut hi) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
    for v in 0..n {
        let (x, z) = (pos[v * 3], pos[v * 3 + 2]);
        if x.is_finite() && z.is_finite() {
            lo = [lo[0].min(x), lo[1].min(z)];
            hi = [hi[0].max(x), hi[1].max(z)];
        }
    }
    if !(lo[0] < hi[0] && lo[1] < hi[1]) {
        return None;
    }
    let mut cell = SHARE_CELL_FT;
    while ((hi[0] - lo[0]).max(hi[1] - lo[1]) / cell) + 2.0 > SHARE_MAP_MAX {
        cell *= 2.0;
    }
    // A texel of nothing round the edge, so the map's repeat brings in nothing from the far side.
    let origin = [(lo[0] / cell).floor() * cell - cell, (lo[1] / cell).floor() * cell - cell];
    let (w, h) = (((hi[0] - origin[0]) / cell).ceil() as usize + 1, ((hi[1] - origin[1]) / cell).ceil() as usize + 1);
    let (atlas_u, tile_u) = atlas_uniforms(tiles);
    let cols = tile_u[1].max(1.0) as usize;
    let mut sum = vec![0u32; w * h];
    let mut count = vec![0u32; w * h];
    let tri = |i: usize| -> usize { mesh.indices.get(i).map_or(i, |&k| k as usize) };
    let tris = if mesh.indices.is_empty() { n / 3 } else { mesh.indices.len() / 3 };
    for t in 0..tris {
        let (a, b, c) = (tri(t * 3), tri(t * 3 + 1), tri(t * 3 + 2));
        if a.max(b).max(c) >= n {
            continue;
        }
        let mid = |o: usize, stride: usize, data: &[f32]| (data[a * stride + o] + data[b * stride + o] + data[c * stride + o]) / 3.0;
        let (x, z) = (mid(0, 3, pos), mid(2, 3, pos));
        let (u, v) = (mid(0, 2, uv), mid(1, 2, uv));
        let (px, py) = (u * atlas_u[0], v * atlas_u[1]);
        if !(px >= 0.0 && py >= 0.0 && x.is_finite() && z.is_finite()) {
            continue;
        }
        let slot = (py / atlas_u[2]).floor() as usize * cols + (px / atlas_u[2]).floor() as usize;
        let Some(&share) = slot_share.get(slot) else { continue };
        let (i, j) = (((x - origin[0]) / cell) as usize, ((z - origin[1]) / cell) as usize);
        if i < w && j < h {
            sum[j * w + i] += share as u32;
            count[j * w + i] += 1;
        }
    }
    let mut texels = vec![0u8; w * h * 2];
    for k in 0..w * h {
        if count[k] > 0 {
            texels[k * 2] = ((sum[k] as f32 / count[k] as f32).round()).min(255.0) as u8;
            texels[k * 2 + 1] = 255;
        }
    }
    Some((w as u32, h as u32, texels, [origin[0], origin[1], 1.0 / (cell * w as f32), 1.0 / (cell * h as f32)]))
}

/// The most stacks the ground reads (ground-detail.js `MAX_STACKS`).
pub const MAX_STACKS: usize = 4;

/// The ground's tiles in one stack, a layer a slot in slot order (`stackLayers` without the worker's own stacks), from
/// the atlas.
pub fn stack_layers(atlas: &TextureArray, tiles: &GroundTiles) -> Option<GroundStacks> {
    let (side, slots, pad) = (tiles.tile_side as usize, tiles.slots as usize, tiles.padding as usize);
    let px = atlas.layers.first()?;
    if side == 0 || slots == 0 || atlas.width != tiles.width || px.len() < (atlas.width * atlas.height * 4) as usize {
        return None;
    }
    let width = atlas.width as usize;
    let pitch = side + pad * 2;
    let cols = ((width as f64 / pitch as f64).round() as usize).max(1);
    let mut data = vec![0u8; side * side * 4 * slots];
    let mut place = vec![0u8; slots * 4];
    for slot in 0..slots {
        place[slot * 4 + 1] = (slot & 255) as u8;
        place[slot * 4 + 2] = (slot >> 8) as u8;
        let (ox, oy) = ((slot % cols) * pitch + pad, (slot / cols) * pitch + pad);
        for y in 0..side {
            let from = ((oy + y) * width + ox) * 4;
            if let Some(row) = px.get(from..from + side * 4) {
                let to = (slot * side + y) * side * 4;
                data[to..to + side * 4].copy_from_slice(row);
            }
        }
    }
    Some(GroundStacks { stacks: vec![GroundStack { side: side as u32, slots: slots as u32, data }], place })
}

/// Whether the card holds `stacks` (`stackTextures`): at most `MAX_STACKS`, no more layers or texels than it allows.
pub fn stacks_fit(stacks: &GroundStacks, limits: &wgpu::Limits) -> bool {
    !stacks.stacks.is_empty()
        && stacks.stacks.len() <= MAX_STACKS
        && (stacks.place.len() / 4) as u32 <= limits.max_texture_dimension_2d
        && stacks.stacks.iter().all(|s| s.slots <= limits.max_texture_array_layers && s.side <= limits.max_texture_dimension_2d && s.data.len() as u64 >= s.side as u64 * s.side as u64 * 4 * s.slots as u64)
}

/// A stack as a texture array with its smaller copies (box filtered, as `generateMipmaps`).
fn upload_stack(d: &wgpu::Device, q: &wgpu::Queue, s: &GroundStack) -> (wgpu::TextureView, u64) {
    let (side, layers) = (s.side.max(1), s.slots.max(1));
    let mips = 32 - side.leading_zeros();
    let tex = d.create_texture(&wgpu::TextureDescriptor {
        label: Some("ground tiles"),
        size: wgpu::Extent3d { width: side, height: side, depth_or_array_layers: layers },
        mip_level_count: mips,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let layer_bytes = (side * side * 4) as usize;
    let mut bytes = 0;
    for (layer, px) in s.data.chunks_exact(layer_bytes).take(layers as usize).enumerate() {
        bytes += crate::renderer::write_layer(q, &tex, layer as u32, side, side, mips, px);
    }
    (tex.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() }), bytes)
}

/// What a shader needs to find a point's tile in the atlas (`atlasUniforms`): the atlas's size, a slot's pitch and the
/// padding; the tile's side and slots a row.
fn atlas_uniforms(t: &GroundTiles) -> ([f32; 4], [f32; 2]) {
    let side = if t.tile_side > 0 { t.tile_side } else { 64 };
    let pitch = side + t.padding * 2;
    let cols = ((t.width as f64 / pitch as f64).round()).max(1.0);
    ([t.width as f32, t.height as f32, pitch as f32, t.padding as f32], [side as f32, cols as f32])
}

/// The noises the port's scenery shares (render/noise-textures.js `cloudNoise`, `detailNoise`, `sharedNoiseUniforms`):
/// made once a run, the first time a part asks, and read by every part that wants them (`Renderer::shared_noise`), as
/// OpenMTM2 makes each once and shares it. Repeating, filtered, with their smaller copies.
pub struct SharedNoise {
    pub cloud: wgpu::TextureView,
    pub detail: wgpu::TextureView,
    pub bytes: u64,
}

impl SharedNoise {
    pub fn new(d: &wgpu::Device, q: &wgpu::Queue) -> SharedNoise {
        let side = omc_rules::noise_textures::NOISE_SIDE as u32;
        let (cloud, b1) = crate::atmosphere::texture_with_mips(d, q, "cloud noise", side, side, &omc_rules::noise_textures::cloud_noise(), true);
        let (detail, b2) = crate::atmosphere::texture_with_mips(d, q, "detail noise", side, side, &omc_rules::noise_textures::detail_noise(), true);
        SharedNoise { cloud, detail, bytes: b1 + b2 }
    }
}

/// What `Ground::new` takes from the renderer.
pub struct GroundInput<'a> {
    pub scene: &'a TrackScene,
    pub runs: GroundRuns,
    /// The classic look (point sampled up close) or the enhanced one.
    pub classic: bool,
    /// The sky's art as the dome draws it, for what the puddles mirror.
    pub sky: Option<&'a wgpu::TextureView>,
    /// The ground's atlas as the renderer uploaded it, read where its tiles are not stacked (its first level only).
    pub atlas_texture: Option<&'a wgpu::Texture>,
    /// The shared noises, where the ground's switches read them.
    pub noise: Option<&'a SharedNoise>,
    /// The tiles' stacks (the track's own, or `stack_layers`), where the card holds them (`stacks_fit`).
    pub stacks: Option<&'a GroundStacks>,
}

fn texture_2d(d: &wgpu::Device, q: &wgpu::Queue, label: &str, w: u32, h: u32, format: wgpu::TextureFormat, data: &[u8]) -> wgpu::TextureView {
    let bpp = format.block_copy_size(None).unwrap_or(4);
    let tex = d.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    q.write_texture(
        wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        data,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * bpp), rows_per_image: Some(h) },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    tex.create_view(&Default::default())
}

impl Ground {
    pub fn new(d: &wgpu::Device, q: &wgpu::Queue, pipelines: GroundPipelines, input: GroundInput) -> Ground {
        let scene = input.scene;
        let key = pipelines.key.clone();
        let mut bytes = 0u64;
        let blank_tiles = GroundTiles::default();
        let tiles = scene.ground_tiles.as_ref().unwrap_or(&blank_tiles);
        // The stacks (`stackTextures`), else the atlas.
        let stacks = input.stacks;
        let mut stack_sides = [1.0f32; 4];
        // Each slot's share of the grain (`grainShare`), 0 to 255.
        let shares: Vec<u8> = if key.detail {
            (0..tiles.slots.max(1)).map(|s| (omc_rules::ground_detail::grain_share(tiles.slot_values.get(s as usize).copied().unwrap_or(0) as f64) * 255.0).round() as u8).collect()
        } else {
            vec![0]
        };
        // The terrain maps (PBR material layers), and how many pairs of them the card took.
        let (terrain_maps, map_pairs) = if key.pbr {
            let (view, b, pairs) = upload_terrain_maps(d, q, tiles.pbr_maps.as_ref());
            bytes += b;
            (Some(view), pairs)
        } else {
            (None, 0)
        };
        // The table of where each slot's tile is (row 0: red stack, green+blue layer, alpha grain share), plus per-slot
        // PBR parameters in rows 1 and 2 and its terrain maps in row 3 (`ground.wgsl` `GROUND_PBR`).
        let places = |d: &wgpu::Device, q: &wgpu::Queue, place: &[u8]| {
            let slots = (place.len() / 4).max(shares.len()).max(tiles.slots as usize).max(1);
            let rows: u32 = if key.pbr { PLACE_ROWS_PBR } else { 1 };
            let mut texels = vec![0u8; slots * rows as usize * 4];
            let copy_len = (place.len() / 4 * 4).min(slots * 4);
            texels[..copy_len].copy_from_slice(&place[..copy_len]);
            for (k, &v) in shares.iter().enumerate().take(slots) {
                texels[k * 4 + 3] = v;
            }
            if key.pbr {
                let to_b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
                let row1_base = slots * 4;
                let row2_base = slots * 8;
                for s in 0..slots {
                    let slot_pbr = tiles.pbr_slots.get(s).copied().unwrap_or_else(|| {
                        let tty = tiles.slot_values.get(s).copied().unwrap_or(0) as i32;
                        let preset = omc_rules::materials::tty_surface_preset(tty);
                        let m = omc_rules::materials::ResolvedMaterial::from_preset(preset);
                        crate::scene::GroundSlotPbr {
                            roughness: m.roughness,
                            metallic: m.metallic,
                            clearcoat: m.clearcoat,
                            normal_strength: m.normal_strength,
                            wet_roughness: m.wet_roughness,
                            wet_darken: m.wet_darken,
                            ao_strength: m.ao_strength,
                            reflectance: m.reflectance,
                            map: None,
                        }
                    });
                    let o1 = row1_base + s * 4;
                    texels[o1] = to_b(slot_pbr.roughness);
                    texels[o1 + 1] = to_b(slot_pbr.metallic);
                    texels[o1 + 2] = to_b(slot_pbr.clearcoat);
                    texels[o1 + 3] = to_b(slot_pbr.normal_strength * 0.5);
                    let o2 = row2_base + s * 4;
                    texels[o2] = to_b(slot_pbr.wet_roughness);
                    texels[o2 + 1] = to_b(slot_pbr.wet_darken / 0.6);
                    texels[o2 + 2] = to_b(slot_pbr.ao_strength);
                    texels[o2 + 3] = to_b(slot_pbr.reflectance);
                    // Row 3: the slot's pair of maps, which of the two it has (1 normal, 2 ORM) and 4 over the world,
                    // then the feet a world map repeats over in 64ths, low byte first. Flags 0: no maps.
                    if let Some(m) = slot_pbr.map.filter(|m| m.pair < map_pairs && (m.normal || m.orm)) {
                        let o3 = slots * 12 + s * 4;
                        let feet = (m.feet.max(0.0) * 64.0).round().clamp(1.0, 65535.0) as u32;
                        texels[o3] = m.pair as u8;
                        texels[o3 + 1] = m.normal as u8 | (m.orm as u8) << 1 | (m.world as u8) << 2;
                        texels[o3 + 2] = (feet & 255) as u8;
                        texels[o3 + 3] = (feet >> 8) as u8;
                    }
                }
            }
            texture_2d(d, q, "ground tile places", slots as u32, rows, wgpu::TextureFormat::Rgba8Unorm, &texels)
        };
        let (tile_views, place, tile_sampler) = match (stacks, input.atlas_texture) {
            (Some(s), _) => {
                let mut views = Vec::new();
                for (k, st) in s.stacks.iter().enumerate() {
                    let (view, b) = upload_stack(d, q, st);
                    bytes += b;
                    views.push(view);
                    stack_sides[k] = st.side as f32;
                }
                let place = places(d, q, &s.place);
                // The classic look keeps its square texels close up (ground.wgsl `tile_read`); either look is
                // filtered down for the distance, across a slant by sixteen samples (`anisotropy`).
                let sampler = d.create_sampler(&wgpu::SamplerDescriptor {
                    label: Some("ground tiles"),
                    address_mode_u: wgpu::AddressMode::ClampToEdge,
                    address_mode_v: wgpu::AddressMode::ClampToEdge,
                    mag_filter: wgpu::FilterMode::Linear,
                    min_filter: wgpu::FilterMode::Linear,
                    mipmap_filter: wgpu::MipmapFilterMode::Linear,
                    anisotropy_clamp: 16,
                    ..Default::default()
                });
                (views, place, sampler)
            }
            (None, atlas) => {
                // The atlas itself: no smaller copies (they would blend neighbouring tiles together), clamped, point
                // sampled in the classic look (`createTerrainAtlas`).
                let view = match atlas {
                    Some(t) => t.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), mip_level_count: Some(1), ..Default::default() }),
                    None => crate::renderer::upload_array(d, q, &TextureArray { width: 1, height: 1, layers: vec![vec![255; 4]] }).0,
                };
                let filter = if input.classic { wgpu::FilterMode::Nearest } else { wgpu::FilterMode::Linear };
                let sampler = d.create_sampler(&wgpu::SamplerDescriptor {
                    label: Some("ground atlas"),
                    address_mode_u: wgpu::AddressMode::ClampToEdge,
                    address_mode_v: wgpu::AddressMode::ClampToEdge,
                    mag_filter: filter,
                    min_filter: filter,
                    ..Default::default()
                });
                (vec![view], places(d, q, &[]), sampler)
            }
        };
        let spare_tiles = if tile_views.len() < MAX_STACKS { Some(crate::renderer::upload_array(d, q, &TextureArray { width: 1, height: 1, layers: vec![vec![255; 4]] }).0) } else { None };
        let tile_view = |k: usize| tile_views.get(k).or(spare_tiles.as_ref()).expect("a tile view");
        let (atlas_u, tile_u) = atlas_uniforms(tiles);
        let weathered = key.puddles || key.snow;
        // The noises (render/noise-textures.js): repeating, filtered, with their smaller copies; the detail noise read
        // across a slant by eight samples.
        let (cloud, detail) = if let Some(n) = input.noise.filter(|_| key.detail || weathered || key.pbr) {
            (n.cloud.clone(), n.detail.clone())
        } else {
            let one = texture_2d(d, q, "ground no noise", 1, 1, wgpu::TextureFormat::Rgba8Unorm, &[128; 4]);
            (one.clone(), one)
        };
        let repeat = |label: &str, aniso: u16| {
            d.create_sampler(&wgpu::SamplerDescriptor {
                label: Some(label),
                address_mode_u: wgpu::AddressMode::Repeat,
                address_mode_v: wgpu::AddressMode::Repeat,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                anisotropy_clamp: aniso,
                ..Default::default()
            })
        };
        let noise_sampler = repeat("ground noise", 1);
        let detail_sampler = repeat("ground detail noise", 8);
        // The grain's share over the ground, blended across the cells (`share_map`).
        let map_of_shares = scene.ground.and_then(|g| scene.terrain.get(g)).filter(|_| key.detail).and_then(|m| share_map(m, tiles, &shares));
        let (shares_view, share_map_u) = match &map_of_shares {
            Some((w, h, texels, u)) => {
                bytes += texels.len() as u64;
                (texture_2d(d, q, "ground grain share map", *w, *h, wgpu::TextureFormat::Rg8Unorm, texels), *u)
            }
            None => (texture_2d(d, q, "ground grain share map", 1, 1, wgpu::TextureFormat::Rg8Unorm, &[0, 0]), [0.0; 4]),
        };
        let gw = &scene.ground_weather;
        let map = |label: &str, m: Option<&(u32, Vec<u8>)>| match m.filter(|(s, v)| *s > 0 && v.len() == (*s * *s) as usize) {
            Some((s, v)) => texture_2d(d, q, label, *s, *s, wgpu::TextureFormat::R8Unorm, v),
            None => texture_2d(d, q, label, 1, 1, wgpu::TextureFormat::R8Unorm, &[0]),
        };
        let puddles = map("puddle map", gw.puddles.as_ref().filter(|_| key.puddles));
        let shelter = map("shelter map", gw.shelter.as_ref().filter(|_| weathered));
        if key.puddles {
            bytes += gw.puddles.as_ref().map_or(0, |p| p.1.len() as u64);
        }
        if weathered {
            bytes += gw.shelter.as_ref().map_or(0, |p| p.1.len() as u64);
        }
        let map_sampler = d.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("ground maps"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let blank_sky;
        let sky_view = match input.sky.filter(|_| key.puddles || key.pbr) {
            Some(v) => v,
            None => {
                let (v, _, _) = crate::renderer::upload_array(d, q, &TextureArray { width: 1, height: 1, layers: vec![vec![0; 4]] });
                blank_sky = v;
                &blank_sky
            }
        };
        let sky_sampler = d.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("ground sky"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let uniform = GroundUniform {
            atlas: atlas_u,
            tile: [tile_u[0], tile_u[1], stacks.is_some() as u32 as f32, input.classic as u32 as f32],
            stack_sides,
            gfx_has: [0.0, gw.snow_depth as u32 as f32, (gw.puddles.is_some() && key.puddles) as u32 as f32, gw.shelter.is_some() as u32 as f32],
            mud: [gw.ground_tone[0], gw.ground_tone[1], gw.ground_tone[2], 0.0],
            share_map: share_map_u,
            ..Default::default()
        };
        let uniform_buf = d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ground"),
            size: std::mem::size_of::<GroundUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        q.write_buffer(&uniform_buf, 0, bytemuck::bytes_of(&uniform));
        let mut views = vec![
            (0, tile_view(0).clone()),
            (3, cloud.clone()),
            (4, detail.clone()),
            (7, shares_view),
            (8, puddles.clone()),
            (9, shelter),
            (11, sky_view.clone()),
            (13, tile_view(1).clone()),
            (14, tile_view(2).clone()),
            (15, tile_view(3).clone()),
            (16, place),
        ];
        views.extend(terrain_maps.map(|v| (TERRAIN_MAPS_BINDING, v)));
        // With PBR material layers, untouched ground where the soft ground's map is not yet made (pbr_ruts.rs
        // `SOFT_MAP`: no cut, no berm, no mud, all the light left).
        let no_ruts = key.pbr.then(|| texture_2d(d, q, "no ruts", 1, 1, wgpu::TextureFormat::Rgba8Unorm, &[0, 0, 0, 255]));
        let parts = GroupParts { views, samplers: vec![(1, tile_sampler), (5, noise_sampler), (6, detail_sampler), (10, map_sampler), (12, sky_sampler)], no_ruts };
        let group = parts.group(d, &pipelines.layout, &uniform_buf, None);
        let contact_on = pipelines.contact.is_some();
        let pools = (key.puddles && gw.puddles.as_ref().is_some_and(|(s, v)| *s > 0 && v.len() == (*s * *s) as usize)).then(|| (puddles.clone(), cloud.clone()));
        let mut clock = GroundClock::new(key.puddles, key.snow);
        clock.set(scene.ground_weather.weather, true);
        let near = vec![[false; 9]; input.runs.chunks.len()];
        Ground {
            pipelines,
            group,
            uniform_buf,
            uniform,
            runs: input.runs,
            near,
            clock,
            last_time: None,
            eye_game: [0.0; 3],
            draw_distance_ft: f64::INFINITY,
            single_copy: scene.single_copy,
            // A flat sky has no dome, so no cap (track-scene.js: only the dome keeps `userData.cap`).
            sky_cap: scene.sky.as_ref().filter(|s| s.flat.is_none()).map(|s| s.cap_color.map(|c| srgb_to_linear(c as f32 / 255.0))),
            sky_average: scene.ground_weather.sky_average.map(srgb_to_linear),
            shade_buf: contact_on.then(|| {
                d.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("contact shade"),
                    size: (SHADE_TRUCKS * 6 * std::mem::size_of::<ShadeVertex>()) as u64,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                })
            }),
            shade_count: 0,
            pools,
            parts,
            rut_map: 0,
            bytes,
        }
    }

    /// With PBR material layers, the soft ground's map the ruts drew (tire_tracks.rs `Ruts::soft_map`: its view and
    /// which map it is), or none, and where it lies (`Ruts::soft_uniform`: its corner, scene x and z, 1 while it is drawn,
    /// 1 over its width): its bind group made again when the map is another. Without them, nothing.
    pub fn set_ruts(&mut self, d: &wgpu::Device, map: Option<(&wgpu::TextureView, u64)>, at: [f32; 4]) {
        if !self.pipelines.key.pbr {
            return;
        }
        let id = map.map_or(0, |m| m.1);
        if id != self.rut_map {
            self.group = self.parts.group(d, &self.pipelines.layout, &self.uniform_buf, map.map(|m| m.0));
            self.rut_map = id;
        }
        self.uniform.ruts = if map.is_some() { at } else { [0.0; 4] };
    }

    /// The sky the ground's light reflects (its puddles' mirror, its PBR light): the dome's art, or a texel of nothing.
    pub fn sky_view(&self) -> &wgpu::TextureView {
        self.parts.views.iter().find(|(b, _)| *b == 11).map(|(_, v)| v).expect("the sky is bound")
    }

    /// The sky's colour over its top this frame (`uGfxSkyCap`), linear.
    pub fn sky_cap(&self) -> [f32; 4] {
        self.uniform.sky_cap
    }

    /// Its pipelines, kept for the next race (`Renderer::load_track`).
    pub fn into_pipelines(self) -> GroundPipelines {
        self.pipelines
    }

    /// Takes `pipelines` in place of its own, built for the same picture with other defines (a weather change:
    /// `Renderer::light_weather`); the bind groups' layout is the same.
    pub fn set_pipelines(&mut self, pipelines: GroundPipelines) {
        self.pipelines = pipelines;
    }

    /// What the pipelines were built for.
    pub fn key(&self) -> &GroundKey {
        &self.pipelines.key
    }

    /// The ground's weather now (for what lies on it and what reads the puddles: `puddleAt`, `snowDown`).
    pub fn clock(&self) -> &GroundClock {
        &self.clock
    }

    /// Where water stands, for what lies on the ground and goes under it (ground-surface.js `pools`): the puddle map and
    /// the cloud noise, or none without puddles.
    pub fn pools(&self) -> Option<(&wgpu::TextureView, &wgpu::TextureView)> {
        self.pools.as_ref().map(|(p, c)| (p, c))
    }

    /// Once a frame: the levels of detail by the eye, the weather's clocks and what it shows.
    pub fn frame(&mut self, q: &wgpu::Queue, f: &GroundFrame) {
        let dt = self.last_time.map(|l| (f.time_s - l).clamp(0.0, 0.25)).unwrap_or(0.0);
        self.last_time = Some(f.time_s);
        self.eye_game = f.eye_game;
        self.draw_distance_ft = f.draw_distance_ft;
        if f.weather != self.clock.weather {
            self.clock.set(f.weather, false);
        }
        self.clock.update(dt);
        let w = weather_look(f.weather);
        let u = &mut self.uniform;
        let sun = f.to_sun;
        u.det_sun = [sun[0], sun[1], sun[2], (2.2 * w.sun) as f32];
        u.gfx = self.clock.uniform();
        u.gfx_sun = [sun[0], sun[1], sun[2], w.sun as f32];
        // The weather's brightness (weather-scene.js: `min(1.6, w.light + lightning)`).
        let light = (w.light as f32 + if w.lightning { f.flash } else { 0.0 }).min(1.6);
        // What wet ground and puddles mirror (water-common.js `mirrorSky`): without a dome to show it, the sky's colour
        // overhead, greyed toward the fog.
        let sky_on = f.sky_shown && self.sky_cap.is_some();
        let horizon = f.fog.map(|c| c * if sky_on { 1.0 } else { light });
        let dark = omc_rules::atmosphere::backdrop_dark(f.weather).unwrap_or(0.0) as f32;
        // The dome's cap where there is a dome (shown or not); without one, the sky's mean colour greyed toward the fog in
        // the weathers that have one (scenery.js `background: skyAverage`).
        let cap = match self.sky_cap {
            Some(c) => c,
            None => {
                let k = if w.fog_end_ft.is_some() { 0.6 } else { 0.0 };
                std::array::from_fn(|i| self.sky_average[i] + (f.fog[i] - self.sky_average[i]) * k)
            }
        };
        u.gfx_sky = [light, sky_on as u32 as f32, dark, 0.0];
        u.gfx_has[0] = (f.weather == RAIN) as u32 as f32;
        u.sky_cap = [cap[0], cap[1], cap[2], 0.0];
        u.horizon = [horizon[0], horizon[1], horizon[2], 0.0];
        q.write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(&self.uniform));

        // Each chunk fine within range of its nearest edge in each copy, with play (`updateTrackWorld`). A copy's offset
        // is `copies[k]` (scene x, -game z).
        let half = CHUNK_FT / 2.0;
        for (c, near) in self.runs.chunks.iter().zip(self.near.iter_mut()) {
            for (k, copy) in f.copies.iter().enumerate() {
                let dx = (c.x + copy[0] as f64 - f.eye_game[0]).abs();
                let dz = (c.z - copy[1] as f64 - f.eye_game[2]).abs();
                let edge = (dx - half).max(0.0).hypot((dz - half).max(0.0));
                near[k] = edge < FINE_RANGE_FT + if near[k] { FINE_PLAY_FT } else { 0.0 };
            }
        }
    }

    /// This frame's shade patches (contact-shade.js `update`), each as dark as `contact_shade` says for how far its
    /// truck is off the ground and how dark the sun's own shadows are (`sun_shadow`).
    pub fn contact(&mut self, q: &wgpu::Queue, patches: &[ContactPatch], sun_shadow: f32) {
        let Some(buf) = &self.shade_buf else { return };
        let mut verts: Vec<ShadeVertex> = Vec::with_capacity(patches.len() * 6);
        for p in patches.iter().take(SHADE_TRUCKS) {
            let opacity = omc_rules::lighting::contact_shade(p.clear_ft as f64, sun_shadow as f64) as f32;
            if opacity <= 0.0 {
                continue;
            }
            let uv = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]];
            for k in [0usize, 2, 1, 1, 2, 3] {
                verts.push(ShadeVertex { pos: p.corners[k], uv: uv[k], opacity });
            }
        }
        if !verts.is_empty() {
            q.write_buffer(buf, 0, bytemuck::cast_slice(&verts));
        }
        self.shade_count = verts.len() as u32;
    }

    /// The trucks' shade, after what is seen through (`renderOrder` 1).
    pub fn draw_contact(&self, pass: &mut wgpu::RenderPass, group0: &wgpu::BindGroup) -> (u32, u64) {
        match (&self.pipelines.contact, &self.shade_buf) {
            (Some(p), Some(buf)) if self.shade_count > 0 => {
                pass.set_pipeline(p);
                pass.set_bind_group(0, group0, &[]);
                pass.set_vertex_buffer(0, buf.slice(..));
                pass.draw(0..self.shade_count, 0..1);
                (1, (self.shade_count / 3) as u64)
            }
            _ => (0, 0),
        }
    }

    /// The ground boxes, then the ground, in each copy of the world drawn (`group0` the world's view group, the copy
    /// being the instance).
    /// `bed` the water's bed group (water.rs `Bed`) where the key dresses the ground as the water's bed. `fade`: with the
    /// volume and a drawn backdrop, where the far fade starts (feet from the eye) and which copies reach it: a chunk (or
    /// a copy's boxes and plain ground) reaching it is drawn blended, dissolving into the backdrop (atmosphere.js
    /// `solidWhenNear`, by mesh).
    #[allow(clippy::too_many_arguments)]
    /// Each chunk's box (track-scene.js `geometry.userData.box`): its middle and half its size, scene feet.
    pub fn chunk_boxes(&self) -> Vec<crate::occlusion::Bounds> {
        let half = (CHUNK_FT / 2.0) as f32;
        self.runs.chunks.iter().map(|c| ([c.x as f32, (c.low + c.high) / 2.0, -c.z as f32], [half, (c.high - c.low) / 2.0, half])).collect()
    }

    /// Whether chunk `c` is drawn in copy `k` this frame: within the view's range (`seen`).
    pub fn chunk_drawn(&self, c: usize, k: usize, copies: &[[f32; 4]; 9]) -> bool {
        let (Some(ch), Some(copy)) = (self.runs.chunks.get(c), copies.get(k)) else { return false };
        let (dx, dz) = (ch.x + copy[0] as f64 - self.eye_game[0], ch.z - copy[1] as f64 - self.eye_game[2]);
        dx.hypot(dz) < self.draw_distance_ft + ch.radius
    }

    /// `hidden(chunk, copy)`: a chunk left out of the race camera's picture (Skip hidden scenery, occlusion.rs).
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&self, pass: &mut wgpu::RenderPass, group0: &wgpu::BindGroup, vertices: &wgpu::Buffer, indices: &wgpu::Buffer, copies: &[[f32; 4]; 9], bed: Option<&wgpu::BindGroup>, ssr: Option<&wgpu::BindGroup>, fade: Option<(f64, [bool; 9])>, hidden: Option<&dyn Fn(usize, usize) -> bool>) -> (u32, u64) {
        let (eye_game, draw_distance_ft) = (self.eye_game, self.draw_distance_ft);
        let (mut calls, mut tris) = (0u32, 0u64);
        let shown: Vec<u32> = (0..if self.single_copy { 1 } else { 9 }).filter(|&k| k == 0 || copies[k as usize][3] != 0.0).collect();
        pass.set_bind_group(0, group0, &[]);
        pass.set_bind_group(1, &self.group, &[]);
        if let (Some(b), true) = (bed, self.pipelines.key.water_bed || self.pipelines.key.ripples) {
            pass.set_bind_group(2, b, &[]);
        }
        if let (Some(s), true) = (ssr, self.pipelines.key.ssr && self.pipelines.key.puddles) {
            pass.set_bind_group(3, s, &[]);
        }
        pass.set_vertex_buffer(0, vertices.slice(..));
        pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
        let mut run = |pass: &mut wgpu::RenderPass, r: &IndexRun, k: u32| {
            pass.draw_indexed(r.first_index..r.first_index + r.index_count, r.base_vertex, k..k + 1);
            calls += 1;
            tris += (r.index_count / 3) as u64;
        };
        let fading = self.pipelines.fading.as_ref().zip(fade);
        let pl = &self.pipelines;
        // Which pipeline a run takes (0 the ground, 1 the boxes, 2 and 3 the same faded), set only where it changes.
        let pipe = |which: u8| match (which, fading) {
            (2, Some((f, _))) => &f.0,
            (3, Some((f, _))) => &f.1,
            (1, _) | (3, None) => &pl.boxes,
            _ => &pl.ground,
        };
        let mut set = u8::MAX;
        let mut use_pipe = |pass: &mut wgpu::RenderPass, which: u8| {
            if set != which {
                pass.set_pipeline(pipe(which));
                set = which;
            }
        };
        let reaches = |k: u32| fading.is_some_and(|(_, (_, reach))| reach[k as usize]);
        if let Some(b) = &self.runs.boxes {
            for &k in &shown {
                use_pipe(pass, if reaches(k) { 3 } else { 1 });
                run(pass, b, k);
            }
        }
        if let Some(p) = &self.runs.plain {
            for &k in &shown {
                use_pipe(pass, if reaches(k) { 2 } else { 0 });
                run(pass, p, k);
            }
        }
        for (i, (c, near)) in self.runs.chunks.iter().zip(&self.near).enumerate() {
            for &k in &shown {
                if hidden.is_some_and(|h| h(i, k as usize)) {
                    continue;
                }
                let copy = copies[k as usize];
                // Out of the view's range: not seen (`seen`).
                let (dx, dz) = (c.x + copy[0] as f64 - eye_game[0], c.z - copy[1] as f64 - eye_game[2]);
                let away = dx.hypot(dz);
                if away >= draw_distance_ft + c.radius {
                    continue;
                }
                // A chunk any of which lies where the far fade is: blended (`reachesFade`).
                use_pipe(pass, if fading.is_some_and(|(_, (start, _))| away + c.radius >= start) { 2 } else { 0 });
                run(pass, if near[k as usize] { &c.fine } else { &c.coarse }, k);
            }
        }
        (calls, tris)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_grain_share_map_holds_each_cells_share_and_none_round_it() {
        // Two cells side by side, x 0 to 32 on slot 0 (share 255), 32 to 64 on slot 1 (share 51); a 2 by 1 atlas of
        // 64-texel tiles without padding.
        let tiles = GroundTiles { width: 128, height: 64, tile_side: 64, padding: 0, slots: 2, ..Default::default() };
        let quad = |x: f32, u: f32| -> (Vec<f32>, Vec<f32>) {
            (vec![x, 0.0, 0.0, x + 32.0, 0.0, 0.0, x, 0.0, -32.0, x + 32.0, 0.0, -32.0], vec![u + 0.05, 0.1, u + 0.45, 0.1, u + 0.05, 0.9, u + 0.45, 0.9])
        };
        let (mut positions, mut uvs, mut indices) = (Vec::new(), Vec::new(), Vec::new());
        for (k, (x, u)) in [(0.0, 0.0), (32.0, 0.5)].into_iter().enumerate() {
            let (p, t) = quad(x, u);
            positions.extend(p);
            uvs.extend(t);
            let b = k as u32 * 4;
            indices.extend([b, b + 1, b + 2, b + 1, b + 3, b + 2]);
        }
        let mesh = crate::scene::SceneMesh { positions, uvs, indices, ..Default::default() };
        let (w, h, texels, u) = share_map(&mesh, &tiles, &[255, 51]).expect("a map");
        assert_eq!((w, h), (4, 3), "the two cells and a texel of nothing round them");
        assert_eq!((u[0], u[1]), (-32.0, -64.0));
        let at = |i: usize, j: usize| [texels[(j * w as usize + i) * 2], texels[(j * w as usize + i) * 2 + 1]];
        assert_eq!(at(1, 1), [255, 255]);
        assert_eq!(at(2, 1), [51, 255]);
        assert_eq!(at(0, 1), [0, 0]);
        assert_eq!(at(1, 0), [0, 0]);
    }

    #[test]
    fn the_plain_ground_is_cut_into_chunks_by_each_triangles_middle() {
        // Two cells' quads: one in chunk (row 0, col 0), one in (row 1, col 2); scene z is the game's mirrored.
        let quad = |x: f32, z: f32, y: f32| [[x, y, -z], [x + 32.0, y, -z], [x, y + 5.0, -(z + 32.0)], [x + 32.0, y, -(z + 32.0)]];
        let mut positions = Vec::new();
        for q in [quad(0.0, 0.0, 1.0), quad(2.0 * CHUNK_FT as f32 + 64.0, CHUNK_FT as f32 + 64.0, 7.0)] {
            positions.extend(q.iter().flatten());
        }
        let indices = vec![4, 5, 6, 0, 1, 2, 6, 5, 7, 2, 1, 3];
        let mesh = crate::scene::SceneMesh { positions, indices, parts: vec![crate::scene::MeshPart { first_index: 0, index_count: 12, material: Default::default() }], ..Default::default() };
        let (out, chunks) = chunk_plain(&mesh).unwrap();
        assert_eq!(out.indices, vec![0, 1, 2, 2, 1, 3, 4, 5, 6, 6, 5, 7]);
        assert_eq!(chunks.iter().map(|c| (c.row, c.col, c.first_index, c.index_count)).collect::<Vec<_>>(), vec![(0, 0, 0, 6), (1, 2, 6, 6)]);
        assert_eq!((chunks[1].low, chunks[1].high), (7.0, 12.0));
        let two = crate::scene::SceneMesh { parts: vec![mesh.parts[0].clone(), mesh.parts[0].clone()], ..mesh };
        assert!(chunk_plain(&two).is_none());
    }

    #[test]
    fn a_race_begun_in_rain_is_wet_and_full_and_dries_over_45_s() {
        let mut c = GroundClock::new(true, true);
        c.set(RAIN, true);
        assert_eq!((c.wet, c.filled), (1.0, 1.0));
        c.update(0.1);
        assert_eq!(c.uniform()[0], 1.0);
        c.set(0, false);
        c.update(22.5);
        assert!((c.wet - 0.5).abs() < 1e-9 && (c.filled - 0.5).abs() < 1e-9);
        c.update(30.0);
        assert_eq!(c.uniform()[..2], [0.0, 0.0]);
    }

    #[test]
    fn rain_that_comes_on_wets_the_ground_from_dry() {
        let mut c = GroundClock::new(true, false);
        c.set(0, true);
        c.set(RAIN, false);
        c.update(4.0);
        assert!((c.wet - ground_wetness(4.0)).abs() < 1e-12);
        assert!((c.filled - puddles_filled(4.0)).abs() < 1e-12);
        // Without Rain puddles the ground stays dry.
        let mut off = GroundClock::new(false, false);
        off.set(RAIN, true);
        off.update(5.0);
        assert_eq!(off.wet, 0.0);
    }

    #[test]
    fn snow_begins_three_tenths_down_and_goes_in_12_s() {
        let mut c = GroundClock::new(false, true);
        c.set(SNOW, true);
        assert_eq!(c.down, SNOW_START);
        c.update(10.0);
        assert!((c.down - snow_down(10.0, SNOW_START)).abs() < 1e-12);
        let before = c.down;
        c.set(0, false);
        c.update(3.0);
        assert!((c.down - (before - 0.25).max(0.0)).abs() < 1e-9, "{before} {}", c.down);
        c.update(12.0);
        assert_eq!(c.down, 0.0);
        // Snow that GOLD mode brings on starts from what is down.
        let mut g = GroundClock::new(false, true);
        g.set(0, true);
        g.set(SNOW, false);
        c.update(0.0);
        g.update(1.0);
        assert!((g.down - snow_down(1.0, 0.0)).abs() < 1e-12);
    }

    #[test]
    fn the_stack_is_the_atlas_tiles_without_their_padding() {
        // Two slots of 2 px with 1 px of padding, side by side: the atlas 8 x 4.
        let mut px = vec![0u8; 8 * 4 * 4];
        for y in 0..4 {
            for x in 0..8 {
                px[(y * 8 + x) * 4] = (y * 8 + x) as u8;
            }
        }
        let atlas = TextureArray { width: 8, height: 4, layers: vec![px] };
        let tiles = GroundTiles { width: 8, height: 4, tile_side: 2, padding: 1, slots: 2, slot_values: vec![], pbr_slots: vec![], pbr_maps: None, stacks: None };
        let s = stack_layers(&atlas, &tiles).unwrap();
        assert_eq!((s.stacks.len(), s.stacks[0].side, s.stacks[0].slots), (1, 2, 2));
        assert_eq!(s.stacks[0].data.iter().step_by(4).copied().collect::<Vec<_>>(), [9, 10, 17, 18, 13, 14, 21, 22]);
        assert_eq!(s.place, [0, 0, 0, 0, 0, 1, 0, 0]);
        let (a, t) = atlas_uniforms(&tiles);
        assert_eq!((a, t), ([8.0, 4.0, 4.0, 1.0], [2.0, 2.0]));
    }

    #[test]
    fn the_switches_compile_in_their_parts() {
        let key = GroundKey { format: wgpu::TextureFormat::Bgra8UnormSrgb, samples: 1, defines: vec!["GLOSS", "NATURAL_LIGHT"], detail: false, box_grain: false, puddles: false, snow: false, water_bed: false, ripples: false, fade: false, ssr: false, pbr: false };
        assert_eq!(key.shader_defines(false), ["NATURAL_LIGHT"]);
        let pbr_key = GroundKey { pbr: true, ..key.clone() };
        assert_eq!(pbr_key.shader_defines(false), ["NATURAL_LIGHT", "GROUND_PBR"]);
        let all = GroundKey { detail: true, puddles: true, snow: true, ..key };
        assert_eq!(all.shader_defines(true), ["NATURAL_LIGHT", "GROUND_WET", "GROUND_SNOW", "GROUND_WEATHER", "BOXES"]);
        let all = GroundKey { box_grain: true, ..all };
        assert_eq!(all.shader_defines(true), ["NATURAL_LIGHT", "GROUND_DETAIL", "GROUND_WET", "GROUND_SNOW", "GROUND_WEATHER", "BOXES"]);
    }

    #[test]
    fn a_terrain_maps_smaller_copies_keep_its_normals_whole() {
        // Two normals leaning opposite ways (x -0.6 and +0.6) in a 2 x 2 normal map: their average is straight up, of
        // length 0.8, made whole again; an ORM map is averaged as it is.
        let n = |x: f32| [((x * 0.5 + 0.5) * 255.0).round() as u8, 128, ((0.8f32 * 0.5 + 0.5) * 255.0).round() as u8, 255];
        let level: Vec<u8> = [n(-0.6), n(0.6), n(-0.6), n(0.6)].concat();
        let down = map_mip(&level, 2, true);
        assert_eq!(down.len(), 4);
        assert!((down[0] as i32 - 128).abs() <= 1 && (down[1] as i32 - 128).abs() <= 1 && down[2] >= 254, "{down:?}");
        let orm: Vec<u8> = [[200, 100, 0, 255], [100, 50, 255, 255], [200, 100, 0, 255], [100, 50, 255, 255]].concat();
        assert_eq!(map_mip(&orm, 2, false), [150, 75, 128, 255]);
    }

    /// Without PBR material layers the ground binds what it always did; with them the terrain maps and the soft ground's
    /// map besides, and its shader reads the soft ground's map only then.
    #[test]
    fn the_soft_grounds_map_is_bound_only_with_pbr() {
        let bindings = |pbr: bool| layout_entries(pbr).iter().map(|e| e.binding).collect::<Vec<_>>();
        assert_eq!(bindings(false), (0..=16).collect::<Vec<u32>>());
        assert_eq!(bindings(true), (0..=18).collect::<Vec<u32>>());
        let src = GROUND.1;
        let maps = src.find("@group(1) @binding(17)").unwrap();
        let (begins, ends) = (src[..maps].rfind("#ifdef GROUND_PBR").unwrap(), maps + src[maps..].find("#endif").unwrap());
        let ruts = src.find("@group(1) @binding(18) var rut_map").unwrap();
        assert!(begins < ruts && ruts < ends && !src[begins..ruts].contains("#endif"), "the soft ground's map is GROUND_PBR's alone");
    }

    /// The numbers ground.wgsl's ruts in soft ground take are the rules' (`const NAME: f32 = value;`).
    #[test]
    fn the_shader_has_the_ruts_numbers() {
        use omc_rules::particles::{PLOUGH_MAP, RUT};
        use omc_rules::pbr_ruts::{SOFT_LOOK, SOFT_MAP};
        let src = GROUND.1;
        let get = |name: &str| -> f64 {
            let key = format!("const {name}: ");
            let line = src.lines().find(|l| l.starts_with(&key)).unwrap_or_else(|| panic!("no {name}"));
            line.split('=').nth(1).unwrap().trim().trim_end_matches(';').parse().unwrap_or_else(|_| panic!("{name}"))
        };
        let close = |name: &str, want: f64| assert!((get(name) - want).abs() < 1e-6, "{name}: {} against {want}", get(name));
        close("RUT_CUT_FT", SOFT_MAP.cut_ft);
        close("RUT_BERM_FT", SOFT_MAP.berm_ft);
        close("RUT_TEXEL_FT", SOFT_MAP.texel_ft);
        close("RUT_EDGE", PLOUGH_MAP.edge);
        close("RUT_AO_PER_FT", SOFT_LOOK.ao_per_ft);
        close("RUT_SMOOTHER", SOFT_LOOK.smoother);
        close("RUT_PRESSED_DARK", SOFT_LOOK.pressed_dark);
        close("RUT_MUD_WET", SOFT_LOOK.mud_wet);
        close("RUT_POOL_RAMP", SOFT_LOOK.pool_ramp);
        close("RUT_UNDER_WATER_0", RUT.under_water[0]);
        close("RUT_UNDER_WATER_1", RUT.under_water[1]);
        close("RUT_UNDER_WATER_FT", RUT.under_water_ft);
        // The relief fades as the ground's own (`pbr_fade`).
        assert!(src.contains(&format!("let pbr_fade = 1.0 - smoothstep({:.1}, {:.1}, pbr_dist);", SOFT_LOOK.relief_ft[0], SOFT_LOOK.relief_ft[1])));
    }
}
