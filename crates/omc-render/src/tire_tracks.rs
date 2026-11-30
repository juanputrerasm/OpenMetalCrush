//! The tires' ruts, with "Rich particles", ported from OpenMTM2 `src/render/tire-tracks.js` (`createTireTracks`: `lay`,
//! `lift`, `drawOn`, `writePiece`, `update`); the shader is `shaders/tracks.wgsl`. A track is a ribbon `TRACK_WIDTH_FT`
//! wide laid behind a tire, a piece every `TRACK_STEP_FT`, each joined to the last along a shared edge; the pieces are
//! kept in a ring of `TRACK_POOL` and fade over its oldest eighth, and a straight piece is drawn on instead of a new one
//! begun (`TRACK_LONGEST_FT`). Only what was laid or drawn on since the last frame is sent to the GPU.
//!
//! Under standing water a rut is seen through it, the less the deeper it lies (`TRACK_POOLS`: the ground's puddle map
//! and cloud noise, ground.rs `Ground::pools`).
//!
//! Departure, for now: deep snow is not ploughed (no ridges, no trench, no ploughed snow's map, no hollows a body
//! leaves: `PLOUGH`, `PLOUGH_MAP`; game/snow-scour.js's rules are omc-rules `snow_scour`). A rut in snow is drawn as one
//! cut through thin snow, and pieces are four points, the rut alone.

use crate::shader::{Shaders, TRACKS};
use bytemuck::{Pod, Zeroable};
use omc_rules::particles::{TrackKind, TRACK_FADE_FT, TRACK_WIDTH_FT, TREAD_REPEAT_FT};
use omc_rules::tire_effects::{edge_holds, track_level, TRACK_BREAK_FT, TRACK_FADE_PIECES, TRACK_LONGEST_FT, TRACK_POOL, TRACK_PRESS_SAME, TRACK_STEP_FT, TRACK_TRUE_FT};

const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Each piece is four points: its near edge's left and right, its far edge's left and right.
const EACH: usize = 4;

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable, Default, PartialEq)]
pub struct RutVertex {
    pub pos: [f32; 3],
    pub uv: [f32; 2],
    /// The kind (`TrackKind`), how hard the tire pressed, 1 on the ice, unused.
    pub mark: [f32; 4],
    /// The ground's lie under the piece (scene axes).
    pub lie: [f32; 4],
}

/// One point of an edge: game x, the ground's height, game z, the snow's depth (none yet), and whether it is on the ice.
type Point = [f64; 4];

/// The piece a strip is laying, while it may be drawn on.
#[derive(Debug, Clone)]
struct Open {
    q: usize,
    from: [Point; 2],
    to: [Point; 2],
    passed: Vec<[Point; 2]>,
    start: [f64; 2],
    v0: f64,
    kind: TrackKind,
    press: f64,
    icy: bool,
}

/// A tire's own track (`strip`).
#[derive(Debug, Clone, Default)]
pub struct Strip {
    last: Option<[f64; 2]>,
    edge: Option<[Point; 2]>,
    icy_edge: bool,
    way: Option<[f64; 2]>,
    along: f64,
    kind: Option<TrackKind>,
    open: Option<Open>,
    tread: f64,
}

/// What the ruts stand on: `ground(x, z, y)` the height a rut lies at under a tire at height `y` (a bridge's deck it is
/// over, else the ground); `on_ice(x, z, y)` whether that is the ice over the level's water.
pub struct RutGround<'a> {
    pub ground: &'a dyn Fn(f64, f64, f64) -> f64,
    pub on_ice: &'a dyn Fn(f64, f64, f64) -> bool,
}

/// The ring of pieces (CPU side): where its next place is, and what was written since the last frame.
pub struct RutRing {
    head: usize,
    wrapped: bool,
    /// The pieces written since the last frame, and their vertices.
    dirty: Vec<(usize, [RutVertex; EACH])>,
}

impl Default for RutRing {
    /// An empty ring. Its first place is written as a point, over whatever an earlier ring left there (the GPU's
    /// buffer is the race's and its replays' in turn), since it is drawn from the first frame.
    fn default() -> Self {
        RutRing { head: 0, wrapped: false, dirty: vec![(0, [RutVertex::default(); EACH])] }
    }
}

fn edge_across(x: f64, z: f64, px: f64, pz: f64, y: f64, tread: f64, g: &RutGround) -> ([Point; 2], bool) {
    let half = TRACK_WIDTH_FT / 2.0 * tread;
    let point = |x: f64, z: f64| [x, (g.ground)(x, z, y), z, 0.0];
    let (lx, lz) = (x + px * half, z + pz * half);
    let (rx, rz) = (x - px * half, z - pz * half);
    let icy = (g.on_ice)(lx, lz, y) || (g.on_ice)(rx, rz, y);
    ([point(lx, lz), point(rx, rz)], icy)
}

impl RutRing {
    /// The ring's next place.
    pub fn head(&self) -> usize {
        self.head
    }

    /// How many pieces are drawn: all once the ring has been round, else those laid (at least the first place, which is a
    /// point until a rut is laid there: OpenMTM2's `FIRST_DRAW`).
    pub fn pieces(&self) -> usize {
        if self.wrapped {
            TRACK_POOL
        } else {
            self.head.max(1)
        }
    }

    /// A new tire's track.
    pub fn strip(&self) -> Strip {
        Strip { tread: 1.0, ..Default::default() }
    }

    /// The tire of `strip` left the ground, or ground that takes a track (`lift`).
    pub fn lift(strip: &mut Strip) {
        strip.last = None;
        strip.edge = None;
        strip.open = None;
    }

    #[allow(clippy::too_many_arguments)]
    fn write_piece(&mut self, q: usize, from: &[Point; 2], to: &[Point; 2], v0: f64, v1: f64, kind: TrackKind, press: f64, icy: bool) {
        // The ground's own lie under the rut: square to its width and its length (the scene mirrors z).
        let (ax, ay, az) = (from[1][0] - from[0][0], from[1][1] - from[0][1], -(from[1][2] - from[0][2]));
        let (bx, by, bz) = (to[0][0] - from[0][0], to[0][1] - from[0][1], -(to[0][2] - from[0][2]));
        let (mut ux, mut uy, mut uz) = (ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx);
        let size = (ux * ux + uy * uy + uz * uz).sqrt().max(1e-9);
        if uy < 0.0 {
            ux = -ux;
            uy = -uy;
            uz = -uz;
        }
        let lie = [(ux / size) as f32, (uy / size) as f32, (uz / size) as f32, 0.0];
        let mark = [kind as u8 as f32, press as f32, icy as u8 as f32, 0.0];
        let vertex = |p: &Point, u: f32, v: f64| RutVertex { pos: [p[0] as f32, p[1] as f32, -p[2] as f32], uv: [u, v as f32], mark, lie };
        let verts = [vertex(&from[0], 0.0, v0), vertex(&from[1], 1.0, v0), vertex(&to[0], 0.0, v1), vertex(&to[1], 1.0, v1)];
        match self.dirty.iter_mut().find(|(at, _)| *at == q) {
            Some(d) => d.1 = verts,
            None => self.dirty.push((q, verts)),
        }
    }

    /// Draw the piece `strip` is laying on to (x, z) instead of beginning another, if it may be (`drawOn`).
    #[allow(clippy::too_many_arguments)]
    fn draw_on(&mut self, strip: &mut Strip, x: f64, z: f64, kind: TrackKind, press: f64, y: f64, g: &RutGround) -> bool {
        let Some(open) = strip.open.as_mut() else { return false };
        if open.kind != kind || (open.press - press).abs() > TRACK_PRESS_SAME {
            return false;
        }
        // (Never one the ring is coming round to.)
        if (self.head + TRACK_POOL - 1 - open.q) % TRACK_POOL > TRACK_POOL / 2 {
            return false;
        }
        let (lx, lz) = (x - open.start[0], z - open.start[1]);
        let long = lx.hypot(lz);
        if !(long <= TRACK_LONGEST_FT && long > 1e-6) {
            return false;
        }
        let (px, pz) = (-lz / long, lx / long);
        let (to, icy) = edge_across(x, z, px, pz, y, strip.tread, g);
        if !track_level(&to, (g.ground)(x, z, y)) || !edge_holds(&open.from, &to, &open.to, TRACK_TRUE_FT) || !open.passed.iter().all(|e| edge_holds(&open.from, &to, e, TRACK_TRUE_FT)) {
            return false;
        }
        let passed = open.to;
        open.passed.push(passed);
        open.to = to;
        open.icy |= icy;
        let v1 = open.v0 + long / TREAD_REPEAT_FT;
        let way = [-px, pz];
        let (q, from, v0, open_press, all_icy) = (open.q, open.from, open.v0, open.press, open.icy);
        self.write_piece(q, &from, &to, v0, v1, kind, open_press, all_icy);
        strip.last = Some([x, z]);
        strip.edge = Some(to);
        strip.icy_edge = icy;
        strip.way = Some(way);
        strip.along = v1 % 64.0;
        true
    }

    /// The tire of `strip` stands at game (x, z) on ground that takes a track of `kind`, pressing `press` hard, its hub at
    /// height `y`, `tread` how wide its tire is against a stock truck's; lays a piece when it has gone far enough (`lay`).
    #[allow(clippy::too_many_arguments)]
    pub fn lay(&mut self, strip: &mut Strip, x: f64, z: f64, kind: TrackKind, press: f64, y: f64, tread: f64, g: &RutGround) {
        // A change of width begins a new piece: the last one's edge is the old width.
        if strip.tread != tread {
            strip.tread = tread;
            strip.edge = None;
            strip.open = None;
        }
        let Some(last) = strip.last else {
            strip.last = Some([x, z]);
            strip.edge = None;
            strip.open = None;
            return;
        };
        let (dx, dz) = (x - last[0], z - last[1]);
        let length = dx.hypot(dz);
        if length > TRACK_BREAK_FT {
            strip.last = Some([x, z]);
            strip.edge = None;
            strip.open = None;
            return;
        }
        if length < TRACK_STEP_FT {
            return;
        }
        let (px, pz) = (-dz / length, dx / length);
        if self.draw_on(strip, x, z, kind, press, y, g) {
            return;
        }
        strip.open = None;
        // The piece starts on the last one's far edge, so the two share it; a strip's first starts square to its own way.
        let joined = strip.edge.filter(|_| strip.kind == Some(kind));
        let (from, from_icy) = match joined {
            Some(e) => (e, strip.icy_edge),
            None => edge_across(last[0], last[1], px, pz, y, tread, g),
        };
        let (to, to_icy) = edge_across(x, z, px, pz, y, tread, g);
        // Never off a deck's edge or across a ledge: the strip ends, and begins again where the ground is level.
        if !track_level(&to, (g.ground)(x, z, y)) || (joined.is_none() && !track_level(&from, (g.ground)(last[0], last[1], y))) {
            strip.last = Some([x, z]);
            strip.edge = None;
            return;
        }
        let v0 = strip.along;
        let v1 = v0 + length / TREAD_REPEAT_FT;
        let q = self.head;
        self.head = (self.head + 1) % TRACK_POOL;
        if self.head == 0 {
            self.wrapped = true;
        }
        let icy = from_icy || to_icy;
        self.write_piece(q, &from, &to, v0, v1, kind, press, icy);
        strip.open = Some(Open { q, from, to, passed: Vec::new(), start: last, v0, kind, press, icy });
        strip.last = Some([x, z]);
        strip.edge = Some(to);
        strip.icy_edge = to_icy;
        strip.kind = Some(kind);
        strip.way = Some([-px, pz]);
        strip.along = v1 % 64.0;
    }

    /// The pieces written since the last frame, taken.
    pub fn take_dirty(&mut self) -> Vec<(usize, [RutVertex; EACH])> {
        std::mem::take(&mut self.dirty)
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct TracksUniform {
    ring: [f32; 4],
    more: [f32; 4],
}

/// The ruts on the GPU: the ring's vertices, its indices, its pipeline (the world's picture's format and samples).
/// While a replay plays the film has a ring of its own (replay.js draws the film in a scene of its own, with its own
/// `createTireEffects`: closing it leaves the race's ruts as they were); the indices, the pipeline and the tread shared.
pub struct Ruts {
    pipeline: wgpu::RenderPipeline,
    indices: wgpu::Buffer,
    layout: wgpu::BindGroupLayout,
    resources: RingResources,
    race: GpuRing,
    film: Option<GpuRing>,
    pub bytes: u64,
}

/// A ring of ruts on the GPU: its vertices, its uniform and bind group, how many pieces are laid.
struct GpuRing {
    vertices: wgpu::Buffer,
    uniform: wgpu::Buffer,
    group: wgpu::BindGroup,
    pieces: usize,
}

/// What every ring's bind group shares: the tread and its sampler, the pools' sampler and maps (`TRACK_POOLS`).
type RingResources = (wgpu::TextureView, wgpu::Sampler, wgpu::Sampler, Option<(wgpu::TextureView, wgpu::TextureView)>);

/// The tread as a texture: 1 where a lug presses (`treadTexture`), from the game's `TREAD` art (RGBA, `side` square), or
/// chevrons of the port's own without it.
pub fn tread_texels(art: Option<(&[u8], u32)>) -> (Vec<u8>, u32) {
    let side = art.map(|a| a.1).unwrap_or(64);
    let mut data = vec![0u8; (side * side * 4) as usize];
    for y in 0..side {
        for x in 0..side {
            let o = ((y * side + x) * 4) as usize;
            let lug = match art {
                Some((rgba, _)) => (rgba[o].max(rgba[o + 1]).max(rgba[o + 2]) as u32 * 3).min(255) as u8,
                None => {
                    if ((y as f64 / side as f64) * 4.0 + (x as f64 / side as f64 - 0.5).abs() * 1.5) % 1.0 < 0.45 {
                        255
                    } else {
                        0
                    }
                }
            };
            data[o] = lug;
            data[o + 1] = lug;
            data[o + 2] = lug;
            data[o + 3] = 255;
        }
    }
    (data, side)
}

/// A square picture and its smaller copies down to one texel, each the mean of four of the last (`generateMipmaps`).
fn tread_mips(texels: &[u8], side: u32) -> Vec<(Vec<u8>, u32)> {
    let mut out = vec![(texels.to_vec(), side)];
    while out.last().is_some_and(|(_, s)| *s > 1) {
        let (px, s) = out.last().expect("one");
        let h = (s / 2).max(1);
        let mut next = vec![0u8; (h * h * 4) as usize];
        for y in 0..h {
            for x in 0..h {
                for c in 0..4 {
                    let at = |xx: u32, yy: u32| px[((yy.min(s - 1) * s + xx.min(s - 1)) * 4 + c) as usize] as u32;
                    next[((y * h + x) * 4 + c) as usize] = ((at(2 * x, 2 * y) + at(2 * x + 1, 2 * y) + at(2 * x, 2 * y + 1) + at(2 * x + 1, 2 * y + 1) + 2) / 4) as u8;
                }
            }
        }
        out.push((next, h));
    }
    out
}

impl Ruts {
    /// The ruts' pipeline and buffers for pictures of `format` (with its sRGB encoding, as the world draws) and `samples`.
    /// `pools` is where water stands (the ground's puddle map and cloud noise, ground.rs `Ground::pools`), which a rut
    /// goes under (tire-tracks.js `TRACK_POOLS`), or none.
    #[allow(clippy::too_many_arguments)]
    pub fn new(d: &wgpu::Device, q: &wgpu::Queue, shaders: &mut Shaders, view_layout: &wgpu::BindGroupLayout, defines: &[&'static str], format: wgpu::TextureFormat, samples: u32, tread: Option<(&[u8], u32)>, pools: Option<(&wgpu::TextureView, &wgpu::TextureView)>) -> Result<Ruts, String> {
        let mut defines = defines.to_vec();
        if pools.is_some() {
            defines.push("TRACK_POOLS");
        }
        let module = shaders.module(d, TRACKS, &defines)?;
        let pool_tex = |binding: u32| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
            count: None,
        };
        let pool_entries = [pool_tex(3), pool_tex(4), wgpu::BindGroupLayoutEntry { binding: 5, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None }];
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("tracks"),
            entries: &[
                &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry { binding: 2, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
                ][..],
                if pools.is_some() { &pool_entries[..] } else { &[] },
            ]
            .concat(),
        });
        let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("tracks"), bind_group_layouts: &[Some(view_layout), Some(&layout)], immediate_size: 0 });
        let attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Float32x4, 3 => Float32x4];
        let vb = [Some(wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<RutVertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &attrs })];
        // Its own colour plus what is there times its alpha (`OUTPUT`); the alpha left as it was.
        let blend = wgpu::BlendState {
            color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::SrcAlpha, operation: wgpu::BlendOperation::Add },
            alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
        };
        let pipeline = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("tracks"),
            layout: Some(&pl),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs_main"), compilation_options: Default::default(), buffers: &vb },
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, cull_mode: None, ..Default::default() },
            // three.js's polygonOffset(-2, -2): drawn over the ground it lies on.
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: wgpu::DepthBiasState { constant: -2, slope_scale: -2.0, clamp: 0.0 },
            }),
            multisample: wgpu::MultisampleState { count: samples, ..Default::default() },
            fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some("fs_main"), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format, blend: Some(blend), write_mask: wgpu::ColorWrites::ALL })] }),
            multiview_mask: None,
            cache: crate::pipeline_cache::get(d),
        });
        let vsize = (TRACK_POOL * EACH * std::mem::size_of::<RutVertex>()) as u64;
        let index: Vec<u32> = (0..TRACK_POOL as u32).flat_map(|p| {
            let o = p * EACH as u32;
            [o, o + 1, o + 3, o, o + 3, o + 2]
        }).collect();
        let indices = wgpu::util::DeviceExt::create_buffer_init(d, &wgpu::util::BufferInitDescriptor { label: Some("tracks"), contents: bytemuck::cast_slice(&index), usage: wgpu::BufferUsages::INDEX });
        let (texels, side) = tread_texels(tread);
        // Its smaller copies (`generateMipmaps`), so a track far off does not shimmer.
        let mips = tread_mips(&texels, side);
        let tex = d.create_texture(&wgpu::TextureDescriptor {
            label: Some("tread"),
            size: wgpu::Extent3d { width: side, height: side, depth_or_array_layers: 1 },
            mip_level_count: mips.len() as u32,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        for (level, (px, s)) in mips.iter().enumerate() {
            q.write_texture(
                wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: level as u32, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                px,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(s * 4), rows_per_image: Some(*s) },
                wgpu::Extent3d { width: *s, height: *s, depth_or_array_layers: 1 },
            );
        }
        let sampler = d.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("tread"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 8,
            ..Default::default()
        });
        let view = tex.create_view(&Default::default());
        // The ground's maps' and noises' sampling (ground.rs: repeating, filtered).
        let map_sampler = d.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("tracks' pools"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let resources = (view, sampler, map_sampler, pools.map(|(a, b)| (a.clone(), b.clone())));
        let race = gpu_ring(d, &layout, &resources);
        let bytes = vsize + (index.len() * 4) as u64 + texels.len() as u64;
        Ok(Ruts { pipeline, indices, layout, resources, race, film: None, bytes })
    }

    /// A replay's film opens with a ring of its own (`open`), let go as it closes; the race's is kept.
    pub fn film(&mut self, d: &wgpu::Device, open: bool) {
        self.film = open.then(|| gpu_ring(d, &self.layout, &self.resources));
    }

    /// Once a frame before the world's pass (`update`): what was laid since the last frame goes to the GPU, into the
    /// race's ring or with `film` the replay's; `ice` whether the level's water is ice, `filled` how full the puddles
    /// are (the ground's `uGfx.y`, 0 while dry).
    pub fn update(&mut self, q: &wgpu::Queue, ring: &mut RutRing, ice: bool, filled: f32, film: bool) {
        let Some(gpu) = (if film { self.film.as_mut() } else { Some(&mut self.race) }) else { return };
        let stride = std::mem::size_of::<RutVertex>() * EACH;
        for (at, verts) in ring.take_dirty() {
            q.write_buffer(&gpu.vertices, (at * stride) as u64, bytemuck::cast_slice(&verts));
        }
        gpu.pieces = ring.pieces();
        let u = TracksUniform { ring: [ring.head() as f32, 0.0, TRACK_FADE_FT[0] as f32, TRACK_FADE_FT[1] as f32], more: [ice as u8 as f32, TRACK_POOL as f32, TRACK_FADE_PIECES as f32, filled] };
        q.write_buffer(&gpu.uniform, 0, bytemuck::bytes_of(&u));
    }

    /// The ruts into the world's pass (the film's while a replay plays, else the race's); `view_group` the world's view
    /// bind group. Returns the triangles drawn.
    pub fn draw(&self, pass: &mut wgpu::RenderPass, view_group: &wgpu::BindGroup) -> u64 {
        let gpu = self.film.as_ref().unwrap_or(&self.race);
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, view_group, &[]);
        pass.set_bind_group(1, &gpu.group, &[]);
        pass.set_vertex_buffer(0, gpu.vertices.slice(..));
        pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..(gpu.pieces * 6) as u32, 0, 0..1);
        (gpu.pieces * 2) as u64
    }
}

/// A ring's buffers and bind group over the shared tread and pools (`Ruts::new`).
fn gpu_ring(d: &wgpu::Device, layout: &wgpu::BindGroupLayout, r: &RingResources) -> GpuRing {
    let vsize = (TRACK_POOL * EACH * std::mem::size_of::<RutVertex>()) as u64;
    let vertices = d.create_buffer(&wgpu::BufferDescriptor { label: Some("tracks"), size: vsize, usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
    let uniform = d.create_buffer(&wgpu::BufferDescriptor { label: Some("tracks"), size: std::mem::size_of::<TracksUniform>() as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
    let mut entries = vec![
        wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
        wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&r.0) },
        wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&r.1) },
    ];
    if let Some((puddles, cloud)) = &r.3 {
        entries.push(wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(puddles) });
        entries.push(wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(cloud) });
        entries.push(wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::Sampler(&r.2) });
    }
    let group = d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("tracks"), layout, entries: &entries });
    GpuRing { vertices, uniform, group, pieces: 1 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level(_: f64, _: f64, _: f64) -> f64 {
        10.0
    }
    fn dry(_: f64, _: f64, _: f64) -> bool {
        false
    }

    #[test]
    fn a_straight_track_is_drawn_on_up_to_15_ft_and_a_bend_begins_a_piece() {
        let (h, ice) = (level, dry);
        let g = RutGround { ground: &h, on_ice: &ice };
        let mut ring = RutRing::default();
        let mut s = ring.strip();
        for k in 0..=20 {
            ring.lay(&mut s, 0.0, k as f64, TrackKind::Dust, 1.0, 12.0, 1.0, &g);
        }
        // 20 ft in a straight line: one piece drawn on to 15 ft (from 0, laid at 3), then a second.
        assert_eq!(ring.head(), 2);
        let dirty = ring.take_dirty();
        assert_eq!(dirty.len(), 2);
        let first = dirty.iter().find(|d| d.0 == 0).unwrap().1;
        assert!((first[2].pos[2] + 15.0).abs() < 1e-4, "{:?}", first[2].pos);
        assert_eq!(first[0].uv[0], 0.0);
        assert_eq!(first[1].uv[0], 1.0);
        assert_eq!(first[0].lie[1], 1.0);
        // A bend begins a new piece every step.
        for k in 0..6 {
            ring.lay(&mut s, (k as f64 * 0.9).powi(2), 21.0 + 3.0 * k as f64, TrackKind::Dust, 1.0, 12.0, 1.0, &g);
        }
        assert!(ring.head() >= 5);
    }

    #[test]
    fn a_jump_or_a_ledge_breaks_the_strip() {
        let (h, ice) = (level, dry);
        let g = RutGround { ground: &h, on_ice: &ice };
        let mut ring = RutRing::default();
        let mut s = ring.strip();
        ring.lay(&mut s, 0.0, 0.0, TrackKind::Mud, 1.0, 12.0, 1.0, &g);
        ring.lay(&mut s, 0.0, 30.0, TrackKind::Mud, 1.0, 12.0, 1.0, &g);
        assert_eq!(ring.head(), 0);
        let ledge = |x: f64, _: f64, _: f64| if x.abs() > 1.0 { 20.0 } else { 10.0 };
        let g = RutGround { ground: &ledge, on_ice: &ice };
        ring.lay(&mut s, 0.0, 34.0, TrackKind::Mud, 1.0, 12.0, 1.0, &g);
        assert_eq!(ring.head(), 0);
        RutRing::lift(&mut s);
        assert_eq!(ring.pieces(), 1, "the ring's first place is drawn from the start");
    }

    #[test]
    fn the_tread_without_art_is_chevrons() {
        let (t, side) = tread_texels(None);
        assert_eq!(side, 64);
        assert!(t.chunks(4).any(|p| p[0] == 255) && t.chunks(4).any(|p| p[0] == 0));
    }
}
