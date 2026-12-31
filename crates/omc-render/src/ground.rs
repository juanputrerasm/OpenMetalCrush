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
//!   the world. The ground boxes' faces take both as the ground does. The ground (not the boxes) blends the materials
//!   of neighbouring cells across their edges (`cell_map`; docs/PBR_MATERIALS.md, "Where materials meet"), and takes
//!   the ruts the tires leave in soft ground as ground pressed down, from the soft ground's map (tire_tracks.rs
//!   `SoftMap`, bound by `set_ruts`; docs/PBR_MATERIALS.md, "Ruts in soft ground").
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
const SHADE_TRUCKS: usize = omc_rules::extensions::format::MOST_TRUCKS;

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
pub const CHUNK_FT: f64 = 64.0 * 32.0;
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
    /// "Realistic water"'s bed: clearer water over it and the waves' light on it (`WATER_BED_REAL`).
    pub water_real: bool,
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
        let mut d: Vec<&'static str> = self.defines.iter().copied().filter(|d| matches!(*d, "NATURAL_LIGHT" | "VOLUMETRIC" | "POOLS" | "REALISTIC_SKY" | "RT_SHADOWS" | "RT_REFLECTIONS" | "RT_LAMP_SHADOWS")).collect();
        if self.detail && (!boxes || self.box_grain) {
            d.push("GROUND_DETAIL");
        }
        // The ray-traced sun's rays from their own pass (sun_pass.rs).
        if self.defines.contains(&crate::sun_pass::SUN_PASS) {
            d.push("SUN_SEEN");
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
                if self.water_real {
                    d.push("WATER_BED_REAL");
                }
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
    /// The cells' map over the ground (`cell_map`): its corner (scene x, z), and 1 over its width and depth in feet; all 0
    /// where there is none.
    share_map: [f32; 4],
    /// With PBR material layers, the soft ground's map (`set_ruts`): its corner (scene x, z), 1 while it is drawn, 1
    /// over its width (feet); all 0 where there is none.
    ruts: [f32; 4],
    /// With PBR material layers, how the ground's materials blend across its cells (`cell_map`): how much of its cell a
    /// tile spans, 1 where the cells' map names the cells' slots, 1 where `place` holds the materials' looks; all 0
    /// where it does not.
    cells: [f32; 4],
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
/// and 2, its terrain maps in row 3, its material's look in row 4 (`material_looks`) and its material in row 5
/// (`SlotMaterials`).
const PLACE_ROWS_PBR: u32 = 6;

/// The slope variance a terrain normal map's alpha holds at its fullest (ground.wgsl `MAP_VAR_MAX`): alpha 255 is none,
/// 0 this much.
pub const MAP_VAR_MAX: f32 = 4.0;

/// The terrain maps as a texture array with their smaller copies, each made on the CPU from the one above (`map_mip`),
/// and the pairs it holds: the track's maps, or a 1 x 1 pair of nothing (0 pairs) where there are none or they do not
/// fit the card. A normal map's alpha is its own (OMC only): how much its slopes vary within a texel, which its smaller
/// copies average away and the ground's shader puts back as roughness; none in the map itself.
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
        if normal {
            for t in level.as_chunks_mut::<4>().0 {
                t[3] = 255;
            }
        }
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
/// length and kept facing out (`upload_terrain_maps`). A normal's alpha keeps the variance of the slopes it stands
/// for: the mean of the four's own and how far their slopes spread about their mean (as LEAN mapping keeps it), so a
/// bumpy map seen far off is drawn as rough as its bumps make it, not as a smooth face.
fn map_mip(level: &[u8], side: u32, normal: bool) -> Vec<u8> {
    let (s, n) = (side as usize, (side as usize / 2).max(1));
    let mut out = vec![0u8; n * n * 4];
    for y in 0..n {
        for x in 0..n {
            let mut sum = [0f32; 4];
            let mut slopes = [[0f32; 2]; 4];
            let mut variance = 0.0;
            for (k, (dx, dy)) in [(0, 0), (1, 0), (0, 1), (1, 1)].into_iter().enumerate() {
                let (sx, sy) = ((x * 2 + dx).min(s - 1), (y * 2 + dy).min(s - 1));
                let t = &level[(sy * s + sx) * 4..(sy * s + sx) * 4 + 4];
                for (c, v) in sum.iter_mut().enumerate() {
                    *v += t[c] as f32 / 4.0;
                }
                if normal {
                    let [nx, ny, nz] = [t[0], t[1], t[2]].map(|v| v as f32 / 255.0 * 2.0 - 1.0);
                    slopes[k] = [nx / nz.max(0.1), ny / nz.max(0.1)];
                    variance += (1.0 - t[3] as f32 / 255.0) * MAP_VAR_MAX / 4.0;
                }
            }
            if normal {
                let mean = [0, 1].map(|c| slopes.iter().map(|sl| sl[c]).sum::<f32>() / 4.0);
                variance += slopes.iter().map(|sl| (sl[0] - mean[0]).powi(2) + (sl[1] - mean[1]).powi(2)).sum::<f32>() / 4.0;
                sum[3] = (1.0 - (variance / MAP_VAR_MAX).min(1.0)) * 255.0;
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
    /// The ground and the boxes as the ray-traced sun's pass draws them before the world (sun_pass.rs), where it does.
    sun: Option<(wgpu::RenderPipeline, wgpu::RenderPipeline)>,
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
        // Before the world, for the ray-traced sun's rays (sun_pass.rs).
        let before = if key.defines.contains(&crate::sun_pass::SUN_PASS) {
            let mut of = |boxes: bool| shaders.module(d, GROUND, &crate::sun_pass::pre_defines(&key.shader_defines(boxes)));
            vec![of(false)?, of(true)?]
        } else {
            Vec::new()
        };
        enum Job {
            Lit(bool, bool, wgpu::ShaderModule),
            Before(wgpu::ShaderModule),
            Contact,
        }
        // The contact shade's pipeline is the last job, built beside the ground's.
        let sun_rays = !before.is_empty();
        let jobs: Vec<Job> = variants.into_iter().map(|(b, f, m)| Job::Lit(b, f, m)).chain(before.into_iter().map(Job::Before)).chain(contact_module.is_some().then_some(Job::Contact)).collect();
        let mut built = crate::shader::parallel(jobs, |job| match job {
            Job::Lit(boxes, fade, module) => Some(make_with(boxes, fade, &module)),
            Job::Before(module) => Some(crate::sun_pass::PrePipeline { label: "ground, the sun's rays", layout: &pl, module: &module, vertex: vertex.clone(), double_sided: false, bias: Default::default() }.build(d)),
            Job::Contact => contact_module.as_ref().map(|module| contact_pipeline(d, view_layout, module, key.format, key.samples)),
        })
        .into_iter();
        let mut next = || built.next().flatten().ok_or_else(|| "the ground's pipelines".to_string());
        let ground = next()?;
        let boxes = next()?;
        let fading = if fades.len() > 1 { Some((next()?, next()?)) } else { None };
        let sun = if sun_rays { Some((next()?, next()?)) } else { None };
        let contact = if contact_module.is_some() { Some(next()?) } else { None };
        Ok(GroundPipelines { key, layout, ground, boxes, contact, fading, sun })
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
    /// All the seconds it has run, for the snow a moved prop has shed (renderer.rs `MovingSlot`).
    pub run: f64,
}

impl GroundClock {
    pub fn new(puddles: bool, snow: bool) -> GroundClock {
        GroundClock { puddles, snow, weather: -1, ..Default::default() }
    }

    /// The weather changed (or began). `instant` at a race's start: in Rain the ground is wet and its puddles full
    /// already, and in Snow part of the snow is already down; a change during a race comes on from nothing.
    pub fn set(&mut self, next: i32, instant: bool) {
        if next == SNOW && omc_rules::weather::plain_weather(self.weather) != SNOW {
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
        if self.puddles && omc_rules::weather::plain_weather(self.weather) == RAIN {
            self.rain_seconds += dt;
            self.wet = self.wet.max(ground_wetness(self.rain_seconds));
            self.filled = self.filled.max(puddles_filled(self.rain_seconds));
        } else {
            self.rain_seconds = 0.0;
            self.wet = (self.wet - dt / DRY_SECONDS).max(0.0);
            self.filled = (self.filled - dt / DRY_SECONDS).max(0.0);
        }
        if self.snow && omc_rules::weather::plain_weather(self.weather) == SNOW {
            self.snow_seconds += dt;
            self.down = snow_down(self.snow_seconds, self.snow_start);
        } else {
            self.down = (self.down - dt / MELT_SECONDS).max(0.0);
        }
        self.seconds = (self.seconds + dt) % 4096.0;
        self.run += dt;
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
    /// Half its side, feet.
    pub half: f64,
    pub radius: f64,
    /// Its lowest and highest point at either level, scene feet (its box for Skip hidden scenery, occlusion.rs).
    pub low: f32,
    pub high: f32,
}

impl ChunkRuns {
    /// Chunk `fine` with its coarse twin `coarse` (the same cells), each level's mesh at `fine_base` / `coarse_base`, a
    /// chunk `side_ft` a side.
    pub fn of(fine: &GroundChunk, fine_base: IndexRun, coarse: &GroundChunk, coarse_base: IndexRun, side_ft: f64) -> ChunkRuns {
        let run = |c: &GroundChunk, b: IndexRun| IndexRun { first_index: b.first_index + c.first_index, index_count: c.index_count, base_vertex: b.base_vertex };
        let half = side_ft / 2.0;
        let rise = ((fine.high.max(coarse.high) - fine.low.min(coarse.low)) / 2.0) as f64;
        ChunkRuns {
            fine: run(fine, fine_base),
            coarse: run(coarse, coarse_base),
            x: (fine.col as f64 + 0.5) * side_ft,
            z: (fine.row as f64 + 0.5) * side_ft,
            half,
            radius: (half * half * 2.0 + rise * rise).sqrt(),
            low: fine.low.min(coarse.low),
            high: fine.high.max(coarse.high),
        }
    }

    /// How far its nearest edge is from the eye (game x, z) in the world copy `copy` (scene x, -game z), feet.
    fn edge(&self, copy: &[f32; 4], x: f64, z: f64) -> f64 {
        let (dx, dz) = ((self.x + copy[0] as f64 - x).abs(), (self.z - copy[1] as f64 - z).abs());
        (dx - self.half).max(0.0).hypot((dz - self.half).max(0.0))
    }

    /// Its box in the first copy: its middle and half its size each way, scene feet.
    fn bounds(&self) -> crate::occlusion::Bounds {
        ([self.x as f32, (self.low + self.high) / 2.0, -self.z as f32], [self.half as f32, (self.high - self.low) / 2.0, self.half as f32])
    }
}

/// The game's own ground in chunks (`chunk_plain`): its mesh, whose one part is every fine triangle, with the coarse
/// level's after them; each chunk at both levels (the same runs where there is no coarse level) and a chunk's side.
pub struct PlainChunks {
    pub mesh: crate::scene::SceneMesh,
    pub fine: Vec<GroundChunk>,
    pub coarse: Vec<GroundChunk>,
    pub side_ft: f64,
}

/// The game's own ground (one part) with its triangles put in order of the chunk their middle lies in, and those chunks,
/// so the plain ground is drawn and left out of view chunk by chunk as the drawn ground is. None for a mesh of more than
/// one part, or none at all.
///
/// OMC only: `sub` cells of a fine grid a side of each 32 ft cell (terrain_mesh.rs `build_fine_terrain_mesh`; 0 or 1 for
/// two triangles a cell). Such a ground is 32 triangles a cell, two million on a whole track, which OpenMTM2 draws whole.
/// Here its chunks are half the side and have a coarse level too (`coarse_cell`), drawn beyond `FINE_RANGE_FT` as the
/// drawn ground's is, from the same vertices.
pub fn chunk_plain(mesh: &crate::scene::SceneMesh, sub: usize) -> Option<PlainChunks> {
    let [part] = mesh.parts.as_slice() else { return None };
    if part.first_index != 0 || part.index_count as usize != mesh.indices.len() || mesh.indices.is_empty() {
        return None;
    }
    let side_ft = if sub > 1 { CHUNK_FT / 2.0 } else { CHUNK_FT };
    let pos = |v: u32| {
        let i = v as usize * 3;
        [mesh.positions[i], mesh.positions[i + 1], mesh.positions[i + 2]]
    };
    // Each triangle's chunk: column by scene x, row by game z (scene z mirrored).
    let mut by_chunk: std::collections::BTreeMap<(i64, i64), Vec<[u32; 3]>> = std::collections::BTreeMap::new();
    for t in mesh.indices.as_chunks::<3>().0 {
        // A cell a ground box holds: nothing (`build_fine_terrain_mesh`).
        if t[0] == t[1] && t[1] == t[2] {
            continue;
        }
        let [a, b, c] = t.map(pos);
        let (x, z) = ((a[0] + b[0] + c[0]) as f64 / 3.0, -(a[2] + b[2] + c[2]) as f64 / 3.0);
        by_chunk.entry(((z / side_ft).floor() as i64, (x / side_ft).floor() as i64)).or_default().push(*t);
    }
    if by_chunk.is_empty() || by_chunk.keys().any(|&(r, c)| r < 0 || c < 0) {
        return None;
    }
    let mut out = mesh.clone();
    out.indices.clear();
    let level = |chunks: std::collections::BTreeMap<(i64, i64), Vec<[u32; 3]>>, indices: &mut Vec<u32>| -> Vec<GroundChunk> {
        let mut out = Vec::with_capacity(chunks.len());
        for ((row, col), tris) in chunks {
            let first_index = indices.len() as u32;
            let (mut low, mut high) = (f32::MAX, f32::MIN);
            for t in &tris {
                for &v in t {
                    let y = pos(v)[1];
                    low = low.min(y);
                    high = high.max(y);
                }
                indices.extend_from_slice(t);
            }
            out.push(GroundChunk { row: row as u32, col: col as u32, first_index, index_count: (tris.len() * 3) as u32, low, high });
        }
        out
    };
    let coarse = (sub > 1).then(|| coarse_chunks(mesh, sub, side_ft)).flatten().filter(|c| c.len() == by_chunk.len() && c.keys().eq(by_chunk.keys()));
    let fine = level(by_chunk, &mut out.indices);
    out.parts[0].index_count = out.indices.len() as u32;
    let coarse = coarse.map_or_else(|| fine.clone(), |c| level(c, &mut out.indices));
    Some(PlainChunks { mesh: out, fine, coarse, side_ft })
}

/// The coarse level of a fine grid (`chunk_plain`): each 32 ft cell as two triangles, but along a chunk's border and
/// beside a cell a ground box holds every one of the fine level's points kept, so a coarse chunk meets a fine one without
/// a gap (relief_mesh.rs keeps the borders of its coarse level the same way). None for a mesh that is not a fine grid's.
fn coarse_chunks(mesh: &crate::scene::SceneMesh, sub: usize, side_ft: f64) -> Option<std::collections::BTreeMap<(i64, i64), Vec<[u32; 3]>>> {
    let (points, per) = ((sub + 1) * (sub + 1), sub * sub * 6);
    let cells = mesh.positions.len() / 3 / points;
    let grid = cells.isqrt();
    if grid == 0 || grid * grid != cells || mesh.indices.len() != cells * per || mesh.positions.len() != cells * points * 3 {
        return None;
    }
    let held: Vec<bool> = mesh.indices.chunks_exact(per).map(|i| i[0] == i[1]).collect();
    let chunk_cells = (side_ft / 32.0) as usize;
    let height = |v: u32| mesh.positions[v as usize * 3 + 1];
    let mut out: std::collections::BTreeMap<(i64, i64), Vec<[u32; 3]>> = std::collections::BTreeMap::new();
    for (cell, _) in held.iter().enumerate().filter(|(_, h)| !**h) {
        let (row, col) = (cell / grid, cell % grid);
        // Whether the side toward the cell `dr`, `dc` away keeps its points.
        let side = |dr: i64, dc: i64| {
            let (r, c) = (row as i64 + dr, col as i64 + dc);
            let k = chunk_cells as i64;
            let inside = r.div_euclid(k) == row as i64 / k && c.div_euclid(k) == col as i64 / k && r < grid as i64 && c < grid as i64;
            !inside || held[r as usize * grid + c as usize]
        };
        let tris = out.entry(((row / chunk_cells) as i64, (col / chunk_cells) as i64)).or_default();
        match coarse_cell((cell * points) as u32, sub, [side(-1, 0), side(0, 1), side(1, 0), side(0, -1)], &height) {
            Some(t) => tris.extend(t),
            None => tris.extend_from_slice(mesh.indices[cell * per..(cell + 1) * per].as_chunks::<3>().0),
        }
    }
    Some(out)
}

/// A fine grid's cell (its `(sub + 1)^2` vertices from `base`, row by row) as the fewest triangles that keep every point
/// of the sides `kept` (row 0, last column, last row, column 0), wound as the fine ones: a fan from a corner on none of
/// them, or the two triangles whose diagonal lies nearer the cell's middle. None where every corner is on a kept side.
fn coarse_cell(base: u32, sub: usize, kept: [bool; 4], height: &dyn Fn(u32) -> f32) -> Option<Vec<[u32; 3]>> {
    let at = |row: usize, col: usize| base + (row * (sub + 1) + col) as u32;
    // Corner k lies between side k - 1 and side k.
    let corners = [at(0, 0), at(0, sub), at(sub, sub), at(sub, 0)];
    let free = |k: usize| !kept[k] && !kept[(k + 3) % 4];
    let mut from = (0..4).find(|&k| free(k))?;
    if kept == [false; 4] {
        let middle = height(at(sub / 2, sub / 2));
        let off = |a: u32, b: u32| ((height(a) + height(b)) / 2.0 - middle).abs();
        from = (off(corners[1], corners[3]) < off(corners[0], corners[2])) as usize;
    }
    // Round the cell from that corner.
    let mut ring = Vec::with_capacity(4 * sub);
    for side in (0..4).map(|k| (from + k) % 4) {
        for i in (0..sub).filter(|&i| i == 0 || kept[side]) {
            ring.push(match side {
                0 => at(0, i),
                1 => at(i, sub),
                2 => at(sub, sub - i),
                _ => at(sub - i, 0),
            });
        }
    }
    Some(ring[1..].windows(2).map(|w| [ring[0], w[0], w[1]]).collect())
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

/// The cells' map's texel, feet: a cell of the game's ground (`cell_map`).
const CELL_FT: f32 = 32.0;
/// The cells' map's widest side, texels; a wider world takes wider texels.
const CELL_MAP_MAX: f32 = 1024.0;
/// A cell's slot where ground.wgsl blends none (`NO_MAT`): no ground, or a tile that lies in a way the shader cannot
/// follow past its cell. Also the most slots a cell can name (13 bits).
const NO_MATERIAL: u16 = 8191;
/// A triangle's tile that lies over its cell in none of the eight ways (`tile_turn`).
const UNKNOWN_TURN: u8 = 8;
/// The texels a tile's side has at the level of its stack ground.wgsl reads its colour from where materials meet
/// (`ground_mat_blend`: a texel about 2 ft).
const BROAD_TEXELS: usize = 16;

/// OMC only: each slot's material for ground.wgsl's blend between the cells' materials (row 5 of `place`): the first
/// slot whose PBR values and terrain maps (rows 1 to 3) are the slot's own (`NO_MATERIAL` past the slots a cell can
/// name), and whether its maps lie over the tile, so that how a cell turns the tile matters to them.
struct SlotMaterials {
    rep: Vec<u16>,
    tile_mapped: Vec<bool>,
}

/// Each slot's material from its rows 1 to 3 of `place` (`slot_pbr_rows`).
fn slot_materials(rows: &[[u8; 12]]) -> SlotMaterials {
    let mut first: std::collections::HashMap<[u8; 12], u16> = std::collections::HashMap::new();
    let rep = rows.iter().enumerate().map(|(s, r)| *first.entry(*r).or_insert(s.min(NO_MATERIAL as usize) as u16)).collect();
    let tile_mapped = rows.iter().map(|r| r[9] & 3 != 0 && r[9] & 4 == 0).collect();
    SlotMaterials { rep, tile_mapped }
}

/// The cells' map (`cell_map`).
struct CellMap {
    width: u32,
    height: u32,
    /// Four bytes a texel (ground.wgsl `shares`).
    texels: Vec<u8>,
    /// The uniform's `share_map`.
    at: [f32; 4],
    /// A texel's side, feet.
    cell_ft: f32,
    /// How much of its cell a tile spans, the mean of the triangles whose tile lies in one of the eight ways (MTM2's
    /// tiles span 60 of their 64 texels over a cell); 1 where none does.
    span: f32,
    /// Each slot's cells: those whose ground it is the most of.
    slot_cells: Vec<u32>,
}

/// Twice a triangle's area in its cell, from its corners' places there (0 to 1 a side): under `TINY_AREA`, no
/// triangle to fit a tile's turn to, or to count toward its cell's slot.
fn cell_area(f: [[f32; 2]; 3]) -> f32 {
    ((f[1][0] - f[0][0]) * (f[2][1] - f[0][1]) - (f[2][0] - f[0][0]) * (f[1][1] - f[0][1])).abs()
}
const TINY_AREA: f32 = 1e-6;

/// How a triangle's tile lies over its cell (ground.wgsl `cell_local`), from its corners' places in the cell `f` (0 to
/// 1 along scene x and z) and on the tile `l`: the place on the tile is 0.5 + turn((f - 0.5) * span), turn one of the
/// eight ways a square goes onto itself (bit 1 the axes swapped, 2 the tile's first axis mirrored, 4 its second).
/// Returns the turn and the span, or None where the tile lies some other way (turned part way, or off its cell's
/// middle).
fn tile_turn(f: [[f32; 2]; 3], l: [[f32; 2]; 3]) -> Option<(u8, f32)> {
    let e = [[f[1][0] - f[0][0], f[1][1] - f[0][1]], [f[2][0] - f[0][0], f[2][1] - f[0][1]]];
    let g = [[l[1][0] - l[0][0], l[1][1] - l[0][1]], [l[2][0] - l[0][0], l[2][1] - l[0][1]]];
    let det = e[0][0] * e[1][1] - e[1][0] * e[0][1];
    if det.abs() < TINY_AREA || !det.is_finite() {
        return None;
    }
    // The tile's place per the cell's: m[r][c] how the tile's axis r runs along the cell's axis c.
    let m = [
        [(g[0][0] * e[1][1] - g[1][0] * e[0][1]) / det, (g[1][0] * e[0][0] - g[0][0] * e[1][0]) / det],
        [(g[0][1] * e[1][1] - g[1][1] * e[0][1]) / det, (g[1][1] * e[0][0] - g[0][1] * e[1][0]) / det],
    ];
    let swap = m[0][1].abs() + m[1][0].abs() > m[0][0].abs() + m[1][1].abs();
    let (a, b, off) = if swap { (m[0][1], m[1][0], m[0][0].abs() + m[1][1].abs()) } else { (m[0][0], m[1][1], m[0][1].abs() + m[1][0].abs()) };
    let span = (a.abs() + b.abs()) / 2.0;
    if !(0.5..=1.1).contains(&span) || off > 0.05 * span || (a.abs() - b.abs()).abs() > 0.05 * span {
        return None;
    }
    let turn = swap as u8 | ((a < 0.0) as u8) << 1 | ((b < 0.0) as u8) << 2;
    // Centred on the cell: the middle's place on the tile as the turn and span put it.
    let mid = |v: [[f32; 2]; 3], k: usize| (v[0][k] + v[1][k] + v[2][k]) / 3.0;
    let d = [(mid(f, 0) - 0.5) * span, (mid(f, 1) - 0.5) * span];
    let d = if swap { [d[1], d[0]] } else { d };
    let at = [0.5 + d[0] * a.signum(), 0.5 + d[1] * b.signum()];
    ((at[0] - mid(l, 0)).abs() < 0.05 && (at[1] - mid(l, 1)).abs() < 0.05).then_some((turn, span))
}

/// OMC only, a map a texel a 32 ft cell over the ground `mesh`, of what lies in each cell: from the triangles whose
/// middle falls in it, red the mean of their slots' grain shares (`slot_share`, 0 to 255; user, 2026-12-05: OpenMTM2
/// takes each tile's share as it is, docs/OPENMTM2_BUGS.md) times green, green 1 where any does (0 round the edge and in
/// the holes). So ground.wgsl blends the grain across a cell between two kinds of ground (snow beside dirt) instead of
/// changing it at the cell's edge. With `slots` (PBR material layers; docs/PBR_MATERIALS.md, "Where materials meet")
/// blue and alpha name the slot most of the cell's triangles take (13 bits, `NO_MATERIAL` where none) and how its tile
/// turns over the cell (alpha's top 3 bits, `tile_turn`), so that ground.wgsl can read a cell's tile, its material's
/// maps too, past the cell's edge: `NO_MATERIAL` also where the tile lies in none of the eight ways, or the texels are
/// wider than a cell. A triangle of no area counts toward its cell's grain share only.
fn cell_map(mesh: &crate::scene::SceneMesh, tiles: &GroundTiles, slot_share: &[u8], slots_named: bool) -> Option<CellMap> {
    let (pos, uv) = (&mesh.positions, &mesh.uvs);
    let n = pos.len() / 3;
    let slots = (tiles.slots as usize).max(slot_share.len());
    if n == 0 || uv.len() < n * 2 || slots == 0 || tiles.width == 0 || tiles.height == 0 {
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
    let mut cell = CELL_FT;
    while ((hi[0] - lo[0]).max(hi[1] - lo[1]) / cell) + 2.0 > CELL_MAP_MAX {
        cell *= 2.0;
    }
    // A texel of nothing round the edge, so the map's repeat brings in nothing from the far side.
    let origin = [(lo[0] / cell).floor() * cell - cell, (lo[1] / cell).floor() * cell - cell];
    let (w, h) = (((hi[0] - origin[0]) / cell).ceil() as usize + 1, ((hi[1] - origin[1]) / cell).ceil() as usize + 1);
    let (atlas_u, tile_u) = atlas_uniforms(tiles);
    let cols = tile_u[1].max(1.0) as usize;
    // Only a game's cell has a tile whose turn the shader follows.
    let turns = slots_named && cell == CELL_FT;
    let mut sum = vec![0u32; w * h];
    let mut count = vec![0u32; w * h];
    // Each cell's slot and turn most of its triangles take (slot * 16 + turn), by a running majority (Boyer and
    // Moore's): a cell holds one or two; and how many triangles of some area it has.
    let mut lead = vec![0u32; w * h];
    let mut votes = vec![0u32; w * h];
    let mut voters = vec![0u32; w * h];
    let (mut span_sum, mut spans) = (0.0f64, 0u32);
    let tri = |i: usize| -> usize { mesh.indices.get(i).map_or(i, |&k| k as usize) };
    let tris = if mesh.indices.is_empty() { n / 3 } else { mesh.indices.len() / 3 };
    for t in 0..tris {
        let corners = [tri(t * 3), tri(t * 3 + 1), tri(t * 3 + 2)];
        if corners.iter().any(|&c| c >= n) {
            continue;
        }
        let mid = |o: usize, stride: usize, data: &[f32]| corners.iter().map(|&c| data[c * stride + o]).sum::<f32>() / 3.0;
        let (x, z) = (mid(0, 3, pos), mid(2, 3, pos));
        let (px, py) = (mid(0, 2, uv) * atlas_u[0], mid(1, 2, uv) * atlas_u[1]);
        if !(px >= 0.0 && py >= 0.0 && x.is_finite() && z.is_finite()) {
            continue;
        }
        let (cx, cy) = ((px / atlas_u[2]).floor(), (py / atlas_u[2]).floor());
        let slot = cy as usize * cols + cx as usize;
        if slot >= slots {
            continue;
        }
        let (i, j) = (((x - origin[0]) / cell) as usize, ((z - origin[1]) / cell) as usize);
        if i >= w || j >= h {
            continue;
        }
        let k = j * w + i;
        sum[k] += slot_share.get(slot).copied().unwrap_or(0) as u32;
        count[k] += 1;
        let (x0, z0) = (origin[0] + i as f32 * cell, origin[1] + j as f32 * cell);
        let f = corners.map(|c| [(pos[c * 3] - x0) / cell, (pos[c * 3 + 2] - z0) / cell]);
        let area = cell_area(f);
        if area.is_nan() || area < TINY_AREA {
            continue;
        }
        let mut turn = 0;
        if turns {
            let l = corners.map(|c| [(uv[c * 2] * atlas_u[0] - cx * atlas_u[2] - atlas_u[3]) / tile_u[0], (uv[c * 2 + 1] * atlas_u[1] - cy * atlas_u[2] - atlas_u[3]) / tile_u[0]]);
            turn = match tile_turn(f, l) {
                Some((t, span)) => {
                    span_sum += span as f64;
                    spans += 1;
                    t
                }
                None => UNKNOWN_TURN,
            };
        }
        let key = (slot as u32) << 4 | turn as u32;
        voters[k] += 1;
        if votes[k] == 0 {
            lead[k] = key;
            votes[k] = 1;
        } else if lead[k] == key {
            votes[k] += 1;
        } else {
            votes[k] -= 1;
        }
    }
    let mut slot_cells = vec![0u32; slots];
    let mut texels = vec![0u8; w * h * 4];
    for k in 0..w * h {
        let (mut named, mut turn) = (NO_MATERIAL, 0u8);
        if count[k] > 0 {
            texels[k * 4] = ((sum[k] as f32 / count[k] as f32).round()).min(255.0) as u8;
            texels[k * 4 + 1] = 255;
        }
        if voters[k] > 0 {
            let (slot, t) = ((lead[k] >> 4) as usize, (lead[k] & 15) as u8);
            slot_cells[slot] += 1;
            if turns && t != UNKNOWN_TURN && slot < NO_MATERIAL as usize {
                (named, turn) = (slot as u16, t);
            }
        }
        texels[k * 4 + 2] = (named & 255) as u8;
        texels[k * 4 + 3] = (named >> 8) as u8 | turn << 5;
    }
    Some(CellMap {
        width: w as u32,
        height: h as u32,
        texels,
        at: [origin[0], origin[1], 1.0 / (cell * w as f32), 1.0 / (cell * h as f32)],
        cell_ft: cell,
        span: if spans > 0 { (span_sum / spans as f64) as f32 } else { 1.0 },
        slot_cells,
    })
}

/// A slot's PBR values and terrain maps, rows 1 to 3 of `place` (ground.wgsl `ground_mat`): row 1 its roughness, metal,
/// clear coat and half its normal strength; row 2 its wet roughness, its wet darkening over 0.6, its AO strength and its
/// reflectance; row 3 its pair of maps, which of the two it has (1 normal, 2 ORM) and 4 over the world,
/// with how much of rain's shine it holds in 31sts in the five bits over them, then the feet a
/// world map repeats over in 64ths, low byte first (neither: no maps). A slot with no values of its own takes its
/// `.TTY`'s preset's.
fn slot_pbr_rows(tiles: &GroundTiles, map_pairs: u32, s: usize) -> [u8; 12] {
    let to_b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let p = tiles.pbr_slots.get(s).copied().unwrap_or_else(|| {
        let tty = tiles.slot_values.get(s).copied().unwrap_or(0) as i32;
        let m = omc_rules::materials::ResolvedMaterial::ground_preset(omc_rules::materials::tty_surface_preset(tty));
        crate::scene::GroundSlotPbr {
            roughness: m.roughness,
            metallic: m.metallic,
            clearcoat: m.clearcoat,
            normal_strength: m.normal_strength,
            wet_roughness: m.wet_roughness,
            wet_darken: m.wet_darken,
            ao_strength: m.ao_strength,
            reflectance: m.reflectance,
            rain_sheen: m.preset.rain_sheen(),
            map: None,
        }
    });
    let mut r = [0u8; 12];
    r[..8].copy_from_slice(&[
        to_b(p.roughness),
        to_b(p.metallic),
        to_b(p.clearcoat),
        to_b(p.normal_strength * 0.5),
        to_b(p.wet_roughness),
        to_b(p.wet_darken / 0.6),
        to_b(p.ao_strength),
        to_b(p.reflectance),
    ]);
    let sheen = ((p.rain_sheen.clamp(0.0, 1.0) * 31.0).round() as u8) << 3;
    r[9] = sheen;
    if let Some(m) = p.map.filter(|m| m.pair < map_pairs && (m.normal || m.orm)) {
        let feet = (m.feet.max(0.0) * 64.0).round().clamp(1.0, 65535.0) as u32;
        r[8..].copy_from_slice(&[m.pair as u8, sheen | m.normal as u8 | (m.orm as u8) << 1 | (m.world as u8) << 2, (feet & 255) as u8, (feet >> 8) as u8]);
    }
    r
}

/// Each slot's material's look (row 4 of `place`, ground.wgsl `ground_mat_blend`), as the shader reads its tiles'
/// colour where materials meet, `BROAD_TEXELS` a side (their stack's smaller copies, `renderer::downsample`), linear: rgb
/// the mean, a byte a channel, and alpha four times how far its colours spread about it (the root of the mean squared
/// distance), each tile weighed by the cells it covers (`CellMap::slot_cells`; a material that covers none, its tiles
/// evenly). None where the tiles are not stacked.
fn material_looks(stacks: &GroundStacks, materials: &SlotMaterials, slot_cells: &[u32]) -> Option<Vec<[u8; 4]>> {
    let lut: [f32; 256] = std::array::from_fn(|i| srgb_to_linear(i as f32 / 255.0));
    // A tile's broad texels' mean colour and mean squared colour.
    let tile_look = |s: usize| -> Option<([f64; 3], f64)> {
        let at = stacks.place.get(s * 4..s * 4 + 3)?;
        let st = stacks.stacks.get(at[0] as usize)?;
        let mut side = st.side as usize;
        let layer = at[1] as usize | (at[2] as usize) << 8;
        let mut px = st.data.get(layer * side * side * 4..(layer + 1) * side * side * 4)?.to_vec();
        while side > BROAD_TEXELS {
            px = crate::renderer::downsample(&px, side as u32, side as u32, (side / 2) as u32, (side / 2) as u32);
            side /= 2;
        }
        let (mut sum, mut sq) = ([0f64; 3], 0f64);
        for t in px.as_chunks::<4>().0 {
            for (c, v) in sum.iter_mut().enumerate() {
                let l = lut[t[c] as usize] as f64;
                *v += l;
                sq += l * l;
            }
        }
        let n = (px.len() / 4).max(1) as f64;
        Some((sum.map(|v| v / n), sq / n))
    };
    if stacks.stacks.is_empty() {
        return None;
    }
    let mut by_rep: std::collections::HashMap<u16, ([f64; 3], f64, f64)> = std::collections::HashMap::new();
    for (s, &rep) in materials.rep.iter().enumerate() {
        if let Some((mean, sq)) = tile_look(s) {
            let w = slot_cells.get(s).copied().unwrap_or(0) as f64 + 1e-3;
            let e = by_rep.entry(rep).or_insert(([0.0; 3], 0.0, 0.0));
            for c in 0..3 {
                e.0[c] += mean[c] * w;
            }
            e.1 += sq * w;
            e.2 += w;
        }
    }
    Some(
        materials
            .rep
            .iter()
            .map(|rep| match by_rep.get(rep) {
                Some((sum, sq, w)) => {
                    let mean = sum.map(|v| v / w);
                    let spread = (sq / w - mean.iter().map(|v| v * v).sum::<f64>()).max(0.0).sqrt();
                    let b = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
                    [b(mean[0]), b(mean[1]), b(mean[2]), b(spread * 4.0)]
                }
                None => [0; 4],
            })
            .collect(),
    )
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
        // How many slots the table of slots holds, and with PBR material layers each one's values and maps (rows 1 to 3)
        // and material.
        let slot_count = stacks.map_or(0, |s| s.place.len() / 4).max(shares.len()).max(tiles.slots as usize).max(1);
        let pbr_rows: Vec<[u8; 12]> = if key.pbr { (0..slot_count).map(|s| slot_pbr_rows(tiles, map_pairs, s)).collect() } else { Vec::new() };
        let materials = key.pbr.then(|| slot_materials(&pbr_rows));
        // What lies in each cell of the ground: the grain's share, blended across the cells, and with PBR material layers
        // the cell's material, blended across their edges (`cell_map`).
        let cells = scene.ground.and_then(|g| scene.terrain.get(g)).filter(|_| key.detail || key.pbr).and_then(|m| cell_map(m, tiles, &shares, key.pbr));
        let looks = match (&materials, &cells, stacks) {
            (Some(m), Some(c), Some(s)) => material_looks(s, m, &c.slot_cells),
            _ => None,
        };
        // The table of where each slot's tile is (row 0: red stack, green+blue layer, alpha grain share), plus with PBR
        // material layers its values and maps in rows 1 to 3 (`slot_pbr_rows`), its material's look in row 4
        // (`material_looks`), and in row 5 its material, low byte first, and 1 where its maps lie over the tile
        // (`SlotMaterials`).
        let places = |d: &wgpu::Device, q: &wgpu::Queue, place: &[u8]| {
            let slots = slot_count;
            let rows: u32 = if key.pbr { PLACE_ROWS_PBR } else { 1 };
            let mut texels = vec![0u8; slots * rows as usize * 4];
            let copy_len = (place.len() / 4 * 4).min(slots * 4);
            texels[..copy_len].copy_from_slice(&place[..copy_len]);
            for (k, &v) in shares.iter().enumerate().take(slots) {
                texels[k * 4 + 3] = v;
            }
            if let Some(m) = &materials {
                for (s, r) in pbr_rows.iter().enumerate().take(slots) {
                    for row in 0..3 {
                        let o = (row + 1) * slots * 4 + s * 4;
                        texels[o..o + 4].copy_from_slice(&r[row * 4..row * 4 + 4]);
                    }
                    if let Some(c) = looks.as_ref().and_then(|c| c.get(s)) {
                        texels[slots * 16 + s * 4..slots * 16 + s * 4 + 4].copy_from_slice(c);
                    }
                    let rep = m.rep[s];
                    texels[slots * 20 + s * 4..slots * 20 + s * 4 + 3].copy_from_slice(&[(rep & 255) as u8, (rep >> 8) as u8, m.tile_mapped[s] as u8]);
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
        // The cells' map (`cell_map`), or a texel of no ground.
        let (shares_view, share_map_u) = match &cells {
            Some(c) => {
                bytes += c.texels.len() as u64;
                (texture_2d(d, q, "ground cells", c.width, c.height, wgpu::TextureFormat::Rgba8Unorm, &c.texels), c.at)
            }
            None => (texture_2d(d, q, "ground cells", 1, 1, wgpu::TextureFormat::Rgba8Unorm, &[0, 0, 255, 31]), [0.0; 4]),
        };
        // With PBR material layers, the materials blended across the cells' edges where the map names the game's cells'
        // slots (ground.wgsl `ground_mat_blend`), by their looks where `place` holds them.
        let cells_u = match &cells {
            Some(c) if key.pbr && c.cell_ft == CELL_FT => [c.span, 1.0, looks.is_some() as u32 as f32, 0.0],
            _ => [0.0; 4],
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
            cells: cells_u,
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
        u.gfx_has[0] = (omc_rules::weather::plain_weather(f.weather) == RAIN) as u32 as f32;
        u.sky_cap = [cap[0], cap[1], cap[2], 0.0];
        u.horizon = [horizon[0], horizon[1], horizon[2], 0.0];
        q.write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(&self.uniform));

        // Each chunk fine within range of its nearest edge in each copy, with play (`updateTrackWorld`). A copy's offset
        // is `copies[k]` (scene x, -game z).
        for (c, near) in self.runs.chunks.iter().zip(self.near.iter_mut()) {
            for (k, copy) in f.copies.iter().enumerate() {
                near[k] = c.edge(copy, f.eye_game[0], f.eye_game[2]) < FINE_RANGE_FT + if near[k] { FINE_PLAY_FT } else { 0.0 };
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
        self.runs.chunks.iter().map(|c| c.bounds()).collect()
    }

    /// The ground as it casts into a cascade's kept copy (renderer.rs `KeptCasters`): the chunks that meet the cascade
    /// (`frustum`) in the world copies it can reach (`copies`, w 0 for the rest), each with its copy. Fine wherever the
    /// ground may be drawn fine before the copy is made again (the eye, scene feet, gone `margin` further), so the ground
    /// casts the shape it shows (sun-shadows.js: each chunk by the level it shows). None for a ground not in chunks.
    pub fn casts(&self, frustum: &crate::occlusion::Frustum, copies: &[[f32; 4]; 9], eye: glam::Vec3, margin: f32) -> Option<Vec<(IndexRun, u32)>> {
        if self.runs.chunks.is_empty() {
            return None;
        }
        let mut out = Vec::new();
        for (k, copy) in copies.iter().enumerate().take(if self.single_copy { 1 } else { 9 }).filter(|(_, c)| c[3] != 0.0) {
            for c in &self.runs.chunks {
                let (mid, half) = c.bounds();
                if frustum.meets_box(glam::Vec3::from(mid) + glam::Vec3::new(copy[0], 0.0, copy[1]), half.into()) {
                    let fine = c.edge(copy, eye.x as f64, -eye.z as f64) < FINE_RANGE_FT + FINE_PLAY_FT + margin as f64;
                    out.push((if fine { c.fine } else { c.coarse }, k as u32));
                }
            }
        }
        Some(out)
    }

    /// Which copies of each chunk a view (`frustum`) can see any of, a bit a copy (`copies` the frame's world copies): for
    /// a picture with no Skip hidden scenery of its own (the mirrors', the headset's; the water's mirror is cut at the
    /// water's plane, where a chunk wholly under the water is left out too).
    pub fn chunks_seen(&self, frustum: &crate::occlusion::Frustum, copies: &[[f32; 4]; 9]) -> Vec<u16> {
        self.runs
            .chunks
            .iter()
            .map(|c| {
                let (mid, size) = c.bounds();
                let (mid, size) = (glam::Vec3::from(mid), glam::Vec3::from(size));
                copies.iter().enumerate().filter(|(_, copy)| frustum.meets_box(mid + glam::Vec3::new(copy[0], 0.0, copy[1]), size)).fold(0u16, |m, (k, _)| m | 1 << k)
            })
            .collect()
    }

    /// Whether chunk `c` is drawn in copy `k` this frame: within the view's range (`seen`).
    pub fn chunk_drawn(&self, c: usize, k: usize, copies: &[[f32; 4]; 9]) -> bool {
        let (Some(ch), Some(copy)) = (self.runs.chunks.get(c), copies.get(k)) else { return false };
        let (dx, dz) = (ch.x + copy[0] as f64 - self.eye_game[0], ch.z - copy[1] as f64 - self.eye_game[2]);
        dx.hypot(dz) < self.draw_distance_ft + ch.radius
    }

    /// `hidden(chunk, copy)`: a chunk left out of the race camera's picture (Skip hidden scenery, occlusion.rs). `sun`: as
    /// the ray-traced sun's pass draws it before the world (sun_pass.rs).
    /// `fine_within`: a chunk is drawn fine only where its nearest edge is this near the eye too, feet (a mirror's).
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&self, pass: &mut wgpu::RenderPass, group0: &wgpu::BindGroup, vertices: &wgpu::Buffer, indices: &wgpu::Buffer, copies: &[[f32; 4]; 9], bed: Option<&wgpu::BindGroup>, ssr: Option<&wgpu::BindGroup>, fade: Option<(f64, [bool; 9])>, hidden: Option<&dyn Fn(usize, usize) -> bool>, fine_within: Option<f64>, sun: bool) -> (u32, u64) {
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
        let pl = &self.pipelines;
        if sun && pl.sun.is_none() {
            return (0, 0);
        }
        let fading = pl.fading.as_ref().zip(fade).filter(|_| !sun);
        let (ground, boxes) = pl.sun.as_ref().filter(|_| sun).map_or((&pl.ground, &pl.boxes), |s| (&s.0, &s.1));
        // Which pipeline a run takes (0 the ground, 1 the boxes, 2 and 3 the same faded), set only where it changes.
        let pipe = |which: u8| match (which, fading) {
            (2, Some((f, _))) => &f.0,
            (3, Some((f, _))) => &f.1,
            (1, _) | (3, None) => boxes,
            _ => ground,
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
                let fine = near[k as usize] && fine_within.is_none_or(|r| c.edge(&copy, eye_game[0], eye_game[2]) < r);
                run(pass, if fine { &c.fine } else { &c.coarse }, k);
            }
        }
        (calls, tris)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two cells side by side, x 0 to 32 on slot 0, 32 to 64 on slot 1, each its tile's texels `0.1` to `0.9` (the first
    /// axis along scene x, the second against scene z); a 2 by 1 atlas of 64-texel tiles without padding.
    fn two_cells() -> (GroundTiles, crate::scene::SceneMesh) {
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
        (tiles, crate::scene::SceneMesh { positions, uvs, indices, ..Default::default() })
    }

    #[test]
    fn the_cells_map_holds_each_cells_grain_share_and_none_round_it() {
        let (tiles, mesh) = two_cells();
        let c = cell_map(&mesh, &tiles, &[255, 51], false).expect("a map");
        let w = c.width as usize;
        assert_eq!((c.width, c.height, c.cell_ft), (4, 3, 32.0), "the two cells and a texel of nothing round them");
        assert_eq!((c.at[0], c.at[1]), (-32.0, -64.0));
        let at = |i: usize, j: usize| <[u8; 4]>::try_from(&c.texels[(j * w + i) * 4..(j * w + i) * 4 + 4]).unwrap();
        // Without PBR material layers, no slots.
        assert_eq!(at(1, 1), [255, 255, 255, 31]);
        assert_eq!(at(2, 1), [51, 255, 255, 31]);
        assert_eq!(at(0, 1), [0, 0, 255, 31]);
        assert_eq!(at(1, 0), [0, 0, 255, 31]);
        assert_eq!(c.slot_cells, vec![1, 1]);
    }

    #[test]
    fn the_cells_map_names_each_cells_slot_and_how_its_tile_turns() {
        let (tiles, mesh) = two_cells();
        let c = cell_map(&mesh, &tiles, &[0], true).expect("a map");
        let w = c.width as usize;
        let at = |i: usize, j: usize| <[u8; 4]>::try_from(&c.texels[(j * w + i) * 4..(j * w + i) * 4 + 4]).unwrap();
        // The tiles span 0.8 of their cells, the second axis against the cell's (scene z): turn 4.
        assert!((c.span - 0.8).abs() < 1e-4, "{}", c.span);
        assert_eq!(at(1, 1), [0, 255, 0, 4 << 5]);
        assert_eq!(at(2, 1), [0, 255, 1, 4 << 5]);
        assert_eq!(at(0, 1), [0, 0, 255, 31]);
        // A world too wide for 32 ft texels names no slots.
        let mut far = mesh.clone();
        far.positions[0] = -40_000.0;
        let c = cell_map(&far, &tiles, &[0], true).expect("a map");
        assert!(c.cell_ft > CELL_FT && c.texels.chunks(4).all(|t| t[2..] == [255, 31]));
    }

    #[test]
    fn a_triangle_of_no_area_does_not_name_its_cells_slot() {
        // One cell: first a triangle of no area on slot 1, then half the cell on slot 0.
        let (tiles, _) = two_cells();
        let positions = vec![0.0, 0.0, 0.0, 16.0, 0.0, -16.0, 32.0, 0.0, -32.0, 0.0, 0.0, 0.0, 32.0, 0.0, 0.0, 0.0, 0.0, -32.0];
        let uvs = vec![0.6, 0.2, 0.7, 0.5, 0.8, 0.8, 0.05, 0.1, 0.45, 0.1, 0.05, 0.9];
        let mesh = crate::scene::SceneMesh { positions, uvs, ..Default::default() };
        let c = cell_map(&mesh, &tiles, &[0], true).expect("a map");
        let k = (c.width as usize + 1) * 4;
        assert_eq!(c.texels[k..k + 4], [0, 255, 0, 4 << 5]);
        assert_eq!(c.slot_cells, vec![1, 0]);
    }

    #[test]
    fn a_tiles_turn_over_its_cell_is_one_of_eight_or_none() {
        // A triangle's corners in its cell, and where each lands on the tile under each of the eight turns.
        let f = [[0.1f32, 0.2], [0.9, 0.3], [0.4, 0.8]];
        for turn in 0u8..8 {
            let span = 0.9375;
            let l = f.map(|p| {
                let d = [(p[0] - 0.5) * span, (p[1] - 0.5) * span];
                let d = if turn & 1 != 0 { [d[1], d[0]] } else { d };
                [0.5 + d[0] * if turn & 2 != 0 { -1.0 } else { 1.0 }, 0.5 + d[1] * if turn & 4 != 0 { -1.0 } else { 1.0 }]
            });
            let (t, s) = tile_turn(f, l).expect("a turn");
            assert_eq!(t, turn);
            assert!((s - span).abs() < 1e-5);
        }
        // Turned part way round, or off the cell's middle: none.
        let a = 0.3f32;
        let turned = f.map(|p| [0.5 + ((p[0] - 0.5) * a.cos() - (p[1] - 0.5) * a.sin()), 0.5 + ((p[0] - 0.5) * a.sin() + (p[1] - 0.5) * a.cos())]);
        assert_eq!(tile_turn(f, turned), None);
        assert_eq!(tile_turn(f, f.map(|p| [p[0] + 0.2, p[1]])), None);
        assert_eq!(tile_turn([[0.0, 0.0], [0.5, 0.5], [1.0, 1.0]], f), None);
    }

    #[test]
    fn slots_of_one_material_name_the_first_of_them() {
        let world = [100, 0, 0, 80, 120, 100, 200, 97, 0, 7, 0, 8];
        let tile = [100, 0, 0, 80, 120, 100, 200, 97, 1, 3, 0, 8];
        let m = slot_materials(&[world, tile, world, [0; 12], tile]);
        assert_eq!(m.rep, vec![0, 1, 0, 3, 1]);
        assert_eq!(m.tile_mapped, vec![false, true, false, false, true]);
    }

    #[test]
    fn a_materials_look_is_its_tiles_read_broadly_weighed_by_their_cells() {
        // Slots 0 and 2 one material, two flat greys over 3 cells and 1; slot 1 another covering none, a checkerboard of
        // 32 texels a side that the broad read takes as one grey.
        let flat = |v: u8| [v, v, v, 255].repeat(4);
        let checker: Vec<u8> = (0..32 * 32).flat_map(|i| if (i % 32 + i / 32) % 2 == 0 { [0, 0, 0, 255] } else { [255; 4] }).collect();
        let stacks = GroundStacks {
            stacks: vec![GroundStack { side: 2, slots: 2, data: [flat(100), flat(140)].concat() }, GroundStack { side: 32, slots: 1, data: checker }],
            place: vec![0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0],
        };
        let m = SlotMaterials { rep: vec![0, 1, 0], tile_mapped: vec![false; 3] };
        let c = material_looks(&stacks, &m, &[3, 0, 1]).expect("looks");
        assert_eq!(c[0], c[2]);
        let (a, b) = (srgb_to_linear(100.0 / 255.0) as f64, srgb_to_linear(140.0 / 255.0) as f64);
        let mean = (3.0 * a + b) / 4.0;
        let spread = (3.0 * (0.75 * (a - mean).powi(2) + 0.25 * (b - mean).powi(2))).sqrt();
        assert!((c[0][0] as f64 - mean * 255.0).abs() <= 1.0, "{:?} {mean}", c[0]);
        assert!((c[0][3] as f64 - spread * 4.0 * 255.0).abs() <= 1.0, "{:?} {spread}", c[0]);
        let grey = (srgb_to_linear(127.0 / 255.0) * 255.0).round() as u8;
        assert_eq!(c[1], [grey, grey, grey, 0]);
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
        let PlainChunks { mesh: out, fine: chunks, coarse, side_ft } = chunk_plain(&mesh, 1).unwrap();
        assert_eq!((side_ft, &coarse), (CHUNK_FT, &chunks));
        assert_eq!(out.indices, vec![0, 1, 2, 2, 1, 3, 4, 5, 6, 6, 5, 7]);
        assert_eq!(chunks.iter().map(|c| (c.row, c.col, c.first_index, c.index_count)).collect::<Vec<_>>(), vec![(0, 0, 0, 6), (1, 2, 6, 6)]);
        assert_eq!((chunks[1].low, chunks[1].high), (7.0, 12.0));
        let two = crate::scene::SceneMesh { parts: vec![mesh.parts[0], mesh.parts[0]], ..mesh };
        assert!(chunk_plain(&two, 1).is_none());
    }

    /// A fine grid of `grid` cells a side, 4 a cell (terrain_mesh.rs `build_fine_terrain_mesh`), its heights `h`(x, z), the
    /// cells `held` left out.
    fn fine_grid(grid: usize, h: &dyn Fn(f32, f32) -> f32, held: &dyn Fn(usize, usize) -> bool) -> crate::scene::SceneMesh {
        let (mut positions, mut indices) = (Vec::new(), Vec::new());
        for cell in 0..grid * grid {
            let (row, col, base) = (cell / grid, cell % grid, (cell * 25) as u32);
            for v in 0..25 {
                let (x, z) = ((col * 32 + v % 5 * 8) as f32, (row * 32 + v / 5 * 8) as f32);
                positions.extend([x, h(x, z), -z]);
            }
            for q in 0..16u32 {
                let v = base + q / 4 * 5 + q % 4;
                indices.extend(if held(row, col) { [base; 6] } else { [v, v + 1, v + 6, v, v + 6, v + 5] });
            }
        }
        let part = crate::scene::MeshPart { first_index: 0, index_count: indices.len() as u32, material: Default::default() };
        crate::scene::SceneMesh { positions, indices, parts: vec![part], ..Default::default() }
    }

    #[test]
    fn a_fine_grid_has_a_coarse_level_that_covers_the_same_ground_and_keeps_its_chunks_borders() {
        // Two chunks a side, a cell in the middle of one held by a ground box.
        let mesh = fine_grid(64, &|x, z| (x * 0.013).sin() * 20.0 + z * 0.1, &|r, c| (r, c) == (10, 40));
        let p = chunk_plain(&mesh, 4).unwrap();
        assert_eq!((p.side_ft, p.fine.len(), p.coarse.len()), (1024.0, 4, 4));
        assert_eq!(p.mesh.parts[0].index_count, (64 * 64 - 1) * 96);
        assert_eq!(p.fine.last().map(|c| c.first_index + c.index_count), p.coarse.first().map(|c| c.first_index));
        let at = |v: u32| glam::Vec3::from_slice(&p.mesh.positions[v as usize * 3..][..3]);
        for (f, c) in p.fine.iter().zip(&p.coarse) {
            assert_eq!((f.row, f.col), (c.row, c.col));
            assert!(c.index_count * 10 < f.index_count, "{} of {}", c.index_count, f.index_count);
            // The same area seen from above, every triangle facing up as the fine ones do.
            let area = |g: &GroundChunk| -> f32 {
                p.mesh.indices[g.first_index as usize..][..g.index_count as usize]
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .map(|t| {
                        let up = (at(t[1]) - at(t[0])).cross(at(t[2]) - at(t[0])).y / 2.0;
                        assert!(up > 0.0, "{t:?} faces down or is a line");
                        up
                    })
                    .sum()
            };
            assert!((area(f) - area(c)).abs() < 1.0, "{} {}", area(f), area(c));
            // Every point of the fine level on the chunk's border is the coarse level's too.
            let border = |g: &GroundChunk| -> std::collections::BTreeSet<[i32; 2]> {
                p.mesh.indices[g.first_index as usize..][..g.index_count as usize].iter().map(|&v| [at(v).x as i32, -at(v).z as i32]).filter(|q| q.iter().any(|v| v % 1024 == 0)).collect()
            };
            assert_eq!(border(f), border(c));
        }
    }

    #[test]
    fn a_coarse_cell_takes_the_diagonal_nearer_its_middle() {
        // A ridge from the first corner to the last: the diagonal along it.
        let ridge = |v: u32| if v / 5 == v % 5 { 10.0 } else { 0.0 };
        assert_eq!(coarse_cell(0, 4, [false; 4], &ridge).unwrap(), vec![[0, 4, 24], [0, 24, 20]]);
        let across = |v: u32| if v / 5 + v % 5 == 4 { 10.0 } else { 0.0 };
        assert_eq!(coarse_cell(0, 4, [false; 4], &across).unwrap(), vec![[4, 24, 20], [4, 20, 0]]);
        // One side kept: a fan of six points' five triangles. Opposite sides kept leave no corner to fan from.
        assert_eq!(coarse_cell(0, 4, [true, false, false, false], &ridge).unwrap().len(), 5);
        assert!(coarse_cell(0, 4, [true, false, true, false], &ridge).is_none());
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
        let key = GroundKey { format: wgpu::TextureFormat::Bgra8UnormSrgb, samples: 1, defines: vec!["GLOSS", "NATURAL_LIGHT"], detail: false, box_grain: false, puddles: false, snow: false, water_bed: false, water_real: false, ripples: false, fade: false, ssr: false, pbr: false };
        assert_eq!(key.shader_defines(false), ["NATURAL_LIGHT"]);
        let bed = GroundKey { water_bed: true, water_real: true, ..key.clone() };
        assert_eq!(bed.shader_defines(false), ["NATURAL_LIGHT", "WATER_BED", "WATER_BED_REAL"]);
        assert_eq!(bed.shader_defines(true), ["NATURAL_LIGHT", "BOXES"], "the boxes are no bed");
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
        // What the average smoothed away it keeps as variance: slopes of -0.75 and +0.75 about a mean of 0, so 0.5625,
        // in the alpha as a share of MAP_VAR_MAX; a copy of that copy keeps it, its texels all alike.
        let variance = |t: &[u8]| (1.0 - t[3] as f32 / 255.0) * MAP_VAR_MAX;
        assert!((variance(&down) - 0.5625).abs() < 0.02, "{down:?}");
        let again = map_mip(&[down.clone(), down.clone(), down.clone(), down].concat(), 2, true);
        assert!((variance(&again) - 0.5625).abs() < 0.03, "{again:?}");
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
