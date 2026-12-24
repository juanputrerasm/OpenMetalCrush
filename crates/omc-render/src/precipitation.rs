//! Rain and snow (docs/VISUALS.md "Rain and snow"). With "Volumetric weather", OpenMTM2 `src/render/precipitation.js`
//! and the fields' coming and going of `src/render/weather-volume.js`: a near field and a far one of each kind, and
//! rain's splashes, every particle placed by the graphics card from its seed and the clock (precipitation.wgsl). Without
//! it, the game's own sprites of `src/render/weather-scene.js` (`fall`): 1800 raindrops or 1600 flakes in a 90 ft box
//! round the eye, moved here each frame and drawn added to the picture, stopped at the ground, the cover and the water
//! as the fields are; without that art, the plain streaks and points
//! weather-scene.js draws instead. The fields are drawn after the lamps (`renderOrder` 4, on the lamps' picture in the
//! screen's encoding, as three.js blends on its canvas); in the mirror's picture, with the world.

use crate::atmosphere::{CoverMap, GroundMap, Sheet, WeatherScene};
use crate::shader::Shaders;
use bytemuck::{Pod, Zeroable};
use glam::Vec3;
use omc_rules::atmosphere::{precipitation_of, Field as FieldSpec, Precipitation as Spec};
use omc_rules::weather::weather_look;

pub const PRECIPITATION: (&str, &str) = ("precipitation.wgsl", include_str!("shaders/precipitation.wgsl"));

/// Rain and snow come and go over this long, seconds, when the weather changes in a race (`ONSET_SECONDS`).
const ONSET_SECONDS: f32 = 2.5;
/// The clock the particles run on wraps here, seconds (`CLOCK_SECONDS`).
const CLOCK_SECONDS: f32 = 512.0;
/// The game's sprites' box and counts (weather-scene.js `BOX_FT`, `RAIN_COUNT`, `SNOW_COUNT`).
const BOX_FT: f32 = 90.0;
const RAIN_COUNT: usize = 1800;
const SNOW_COUNT: usize = 1600;
/// A uniform slot (wgpu's alignment of dynamic offsets), and the slots: two kinds' three fields while one weather gives
/// way to the other, and the game's sprites in the last.
const SLOT: u64 = 256;
const SLOTS: u64 = 8;

/// precipitation.wgsl `Field`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable, Default)]
struct FieldUniform {
    box_size: [f32; 4],
    fall: [f32; 4],
    eye_velocity: [f32; 4],
    look: [f32; 4],
    near: [f32; 4],
    ground_at: [f32; 4],
    color: [f32; 4],
}

/// One of the game's sprites (precipitation.wgsl `Sprite`).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable, Default)]
struct SpriteInstance {
    pos: [f32; 4],
    size_cell: [f32; 4],
}

/// The fields of one kind that fall (weather-volume.js `falling`): their seeds (near, far, splashes) and how hard it
/// falls now, 0 to 1.
struct Falling {
    spec: &'static Spec,
    seeds: wgpu::Buffer,
    amount: f32,
}

/// The game's sprites of one kind (weather-scene.js `rain`, `snow`): where each began in the box, its cell.
struct Classic {
    heads: Vec<f32>,
    cells: Vec<f32>,
    count: usize,
    /// The sheet's group; None without the game's art (streaks of rain, points of snow).
    group: Option<wgpu::BindGroup>,
    grid: [f32; 2],
}

/// A colour as three.js's `setHex` gives it: the sRGB bytes made light.
fn hex_light(rgb: [u8; 3]) -> [f32; 3] {
    rgb.map(|c| crate::fog::srgb_to_linear(c as f32 / 255.0))
}

/// A flake's size without the art (weather-scene.js `SNOW_SIZE` over `FLAT_FOCAL`): three.js sizes a point by the
/// view's focal length, so in feet it is the same at any field of view.
const SNOW_POINT_FT: f32 = 1.1 * 0.577_350_3;

/// What a frame's rain and snow are made from.
pub struct PrecipFrame {
    pub weather: i32,
    /// Seconds since the last frame (0 while paused).
    pub dt: f32,
    pub eye: Vec3,
    /// Lightning's extra light (`flashLevel`).
    pub flash: f32,
    /// The picture's height in pixels and the lens's focal length (projection [1][1]).
    pub view_height: f32,
    pub focal: f32,
    /// The picture holds light (the lens's half floats), not encoded colours.
    pub hdr: bool,
}

/// One of the rain's and snow's pipelines (`classic`: the game's sprites, the streaks and the points, by instance).
#[allow(clippy::too_many_arguments)]
fn pipeline(d: &wgpu::Device, pl: &wgpu::PipelineLayout, module: &wgpu::ShaderModule, format: wgpu::TextureFormat, samples: u32, (vs, fs): (&str, &str), classic: bool, topology: wgpu::PrimitiveTopology, additive: bool) -> wgpu::RenderPipeline {
    let seed_attrs = wgpu::vertex_attr_array![0 => Float32x4];
    let sprite_attrs = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4];
    let vb = if classic {
        [Some(wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<SpriteInstance>() as u64, step_mode: wgpu::VertexStepMode::Instance, attributes: &sprite_attrs })]
    } else {
        [Some(wgpu::VertexBufferLayout { array_stride: 16, step_mode: wgpu::VertexStepMode::Instance, attributes: &seed_attrs })]
    };
    // three.js's NormalBlending for the fields, the streaks and the points; the game's sprites added
    // (`AdditiveBlending`, alpha 1).
    let blend = if additive {
        let add = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add };
        let keep = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add };
        wgpu::BlendState { color: add, alpha: keep }
    } else {
        wgpu::BlendState::ALPHA_BLENDING
    };
    d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("precipitation"),
        layout: Some(pl),
        vertex: wgpu::VertexState { module, entry_point: Some(vs), compilation_options: Default::default(), buffers: &vb },
        primitive: wgpu::PrimitiveState { topology, cull_mode: None, ..Default::default() },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: wgpu::MultisampleState { count: samples, ..Default::default() },
        fragment: Some(wgpu::FragmentState { module, entry_point: Some(fs), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format, blend: Some(blend), write_mask: wgpu::ColorWrites::ALL })] }),
        multiview_mask: None,
        cache: crate::pipeline_cache::get(d),
    })
}

/// The fields' pipelines (rain, snow, splash) in the world's picture and on the lamps' picture after them.
type FieldPipelines = [[wgpu::RenderPipeline; 3]; 2];

/// What the fields' pipelines are built from, kept where the race begins in a dry weather: they are built on a thread
/// when a weather first needs them (weather-volume.js makes a field as its weather first comes).
struct FieldRecipe {
    d: wgpu::Device,
    pl: wgpu::PipelineLayout,
    modules: [wgpu::ShaderModule; 2],
    formats: [wgpu::TextureFormat; 2],
    samples: u32,
}

impl FieldRecipe {
    fn build(&self) -> FieldPipelines {
        let jobs: Vec<(usize, &str, &str)> = (0..2).flat_map(|k| [(k, "vs_rain", "fs_rain"), (k, "vs_snow", "fs_snow"), (k, "vs_splash", "fs_splash")]).collect();
        let mut built = crate::shader::parallel(jobs, |(k, vs, fs)| pipeline(&self.d, &self.pl, &self.modules[k], self.formats[k], self.samples, (vs, fs), false, wgpu::PrimitiveTopology::TriangleList, false)).into_iter();
        let mut three = || [(); 3].map(|_| built.next().expect("three fields"));
        [three(), three()]
    }
}

pub(crate) struct Precipitation {
    /// The switch: the fields, not the game's sprites.
    volume: bool,
    /// The fields' pipelines in the world's picture (the mirror's) and on the lamps' picture after them.
    pipelines: Option<[wgpu::RenderPipeline; 3]>,
    after: Option<[wgpu::RenderPipeline; 3]>,
    /// The fields' pipelines not built yet, and being built.
    fields_later: Option<FieldRecipe>,
    fields_building: Option<std::thread::JoinHandle<FieldPipelines>>,
    /// The game's sprites, and without its art the streaks and the points.
    classic_pipeline: Option<wgpu::RenderPipeline>,
    lines_pipeline: Option<wgpu::RenderPipeline>,
    points_pipeline: Option<wgpu::RenderPipeline>,
    /// The water's level (`floorFt`), where nothing falls further.
    floor_ft: f32,
    uniforms: wgpu::Buffer,
    /// The fields' bind group (the ground map, no sheet).
    group: wgpu::BindGroup,
    ground_at: [f32; 4],
    /// The ground map's texture where there is one: the fields, the game's sprites and the water read it, so the card
    /// holds one ground map.
    pub ground_view: Option<wgpu::TextureView>,
    falling: Vec<Falling>,
    rain: Option<Classic>,
    snow: Option<Classic>,
    sprites: Option<(wgpu::Buffer, usize)>,
    /// What is drawn this frame: (pipeline 0 rain, 1 snow, 2 splash; uniform slot; the seeds; instances).
    draws: Vec<(usize, u32, usize, u32, u32)>,
    classic_draw: Option<(bool, u32)>,
    started: bool,
    time: f32,
    classic_time: f32,
    previous: Vec3,
    velocity: Vec3,
    seen: bool,
    rng: u64,
    pub bytes: u64,
}

fn xorshift(s: &mut u64) -> f32 {
    *s ^= *s << 13;
    *s ^= *s >> 7;
    *s ^= *s << 17;
    ((*s >> 40) as f32) / (1u64 << 24) as f32
}

/// A sheet's texture, filtered, not mipmapped (billboards.js `sheetTexture`).
fn sheet_view(d: &wgpu::Device, q: &wgpu::Queue, s: &Sheet) -> wgpu::TextureView {
    crate::atmosphere::texture_with_mips(d, q, "weather sprites", s.width.max(1), s.height.max(1), &s.rgba, false).0
}

impl Precipitation {
    /// The water's level now, bob and all (water.rs `Water::level_now`): where nothing falls further (`floorFt`).
    pub fn set_floor(&mut self, floor_ft: Option<f64>) {
        if let Some(f) = floor_ft {
            self.floor_ft = f as f32;
        }
    }

    /// For a track: `volume` the switch; `format` and `samples` the world's picture; `after` the format of the lamps'
    /// picture (the window's without the sRGB encoding, or the lens's half floats); `view_layout` the view's group;
    /// `floor_ft` the water's level.
    #[allow(clippy::too_many_arguments)]
    pub fn new(d: &wgpu::Device, q: &wgpu::Queue, shaders: &mut Shaders, weather: &WeatherScene, volume: bool, format: wgpu::TextureFormat, after: wgpu::TextureFormat, samples: u32, view_layout: &wgpu::BindGroupLayout, floor_ft: Option<f32>, fields_now: bool) -> Result<Precipitation, String> {
        let vf = wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT;
        let tex = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: vf,
            ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
            count: None,
        };
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("precipitation"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: vf,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: true, min_binding_size: std::num::NonZeroU64::new(std::mem::size_of::<FieldUniform>() as u64) },
                    count: None,
                },
                tex(1),
                wgpu::BindGroupLayoutEntry { binding: 2, visibility: vf, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
                tex(3),
            ],
        });
        let uniforms = d.create_buffer(&wgpu::BufferDescriptor { label: Some("precipitation"), size: SLOT * SLOTS, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let sampler = d.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("precipitation"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let mut bytes = uniforms.size();
        // The ground map (ground-textures.js `createGroundTexture`): heights against the reference, with the coarse
        // cover as the second number (upsampled to the ground map's samples) where both exist. Without a ground map the
        // coarse cover alone is bound in the same channel, with `ground_at.z` 0 and `ground_at.w` 1.
        let gm = weather.ground_map.as_ref().filter(|g| g.side > 0 && g.heights.len() == (g.side * g.side) as usize);
        let cv = weather.cover.as_ref().filter(|c| c.side > 0 && c.top.len() == (c.side * c.side) as usize);
        let (ground, ground_at, ground_tex) = if let Some(GroundMap { side, heights, reference_ft }) = gm {
            let side = *side;
            let each = if cv.is_some() { 2 } else { 1 };
            let mut data = vec![0u16; heights.len() * each];
            let c = cv.map(|c| (c.side, c.top.as_slice()));
            for (i, h) in heights.iter().enumerate() {
                data[i * each] = crate::atmosphere::half(h - reference_ft);
                if let Some((cs, top)) = c {
                    let col = i as u32 % side;
                    let row = i as u32 / side;
                    let ci = (((col as f64 + 0.5) * cs as f64 / side as f64) as u32).min(cs - 1);
                    let cj = (((row as f64 + 0.5) * cs as f64 / side as f64) as u32).min(cs - 1);
                    data[i * each + 1] = crate::atmosphere::half((top[(cj * cs + ci) as usize] - reference_ft).max(-60000.0));
                }
            }
            bytes += data.len() as u64 * 2;
            (crate::atmosphere::half_texture(d, q, "ground map", side, &data, each as u32), [*reference_ft, 1.0 / 8192.0, 1.0, c.is_some() as u32 as f32], true)
        } else if let Some(CoverMap { side, top, reference_ft }) = cv {
            let data: Vec<u16> = top.iter().map(|t| crate::atmosphere::half((t - reference_ft).max(-60000.0))).collect();
            bytes += data.len() as u64 * 2;
            (crate::atmosphere::half_texture(d, q, "ground map", *side, &data, 1), [*reference_ft, 1.0 / 8192.0, 0.0, 1.0], true)
        } else {
            (crate::atmosphere::half_texture(d, q, "ground map", 1, &[0], 1), [0.0, 1.0 / 8192.0, 0.0, 0.0], false)
        };
        let blank = sheet_view(d, q, &Sheet { width: 1, height: 1, rgba: vec![0; 4], cells: [1, 1] });
        let group_with = |sheet: &wgpu::TextureView| {
            d.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("precipitation"),
                layout: &layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &uniforms, offset: 0, size: std::num::NonZeroU64::new(std::mem::size_of::<FieldUniform>() as u64) }) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&ground) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&sampler) },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(sheet) },
                ],
            })
        };
        let group = group_with(&blank);
        let mut rng = 0x2545_f491_4f6c_dd1du64;
        // The game's sprites, where its art is there (weather-scene.js: the snowflake sheet and the raindrops).
        let classic = |s: &Option<Sheet>, count: usize, rng: &mut u64| {
            let s = s.as_ref().filter(|s| !volume && s.rgba.len() == (s.width * s.height * 4) as usize && s.width > 0)?;
            let cells = (s.cells[0] * s.cells[1]).max(1);
            Some(Classic {
                heads: (0..count * 3).map(|_| xorshift(rng) * BOX_FT).collect(),
                cells: (0..count).map(|_| ((xorshift(rng) * cells as f32).floor()).min(cells as f32 - 1.0)).collect(),
                count,
                group: Some(group_with(&sheet_view(d, q, s))),
                grid: [s.cells[0] as f32, s.cells[1] as f32],
            })
        };
        // Without the art, the streaks and points (`fall`'s `positions`), no cells.
        let plain = |count: usize, rng: &mut u64| Classic { heads: (0..count * 3).map(|_| xorshift(rng) * BOX_FT).collect(), cells: vec![0.0; count], count, group: None, grid: [1.0, 1.0] };
        let rain = if volume { None } else { classic(&weather.drops, RAIN_COUNT, &mut rng).or_else(|| Some(plain(RAIN_COUNT, &mut rng))) };
        let snow = if volume { None } else { classic(&weather.flakes, SNOW_COUNT, &mut rng).or_else(|| Some(plain(SNOW_COUNT, &mut rng))) };
        let module = shaders.module(d, PRECIPITATION, &[])?;
        // On the lamps' picture without the sRGB encoding the fields write their colour encoded, as three.js does.
        let encoded = format.is_srgb();
        let after_module = if encoded { shaders.module(d, PRECIPITATION, &["ENCODED"])? } else { module.clone() };
        let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("precipitation"), bind_group_layouts: &[Some(view_layout), Some(&layout)], immediate_size: 0 });
        let make_with = |module: &wgpu::ShaderModule, format: wgpu::TextureFormat, vs: &str, fs: &str, classic: bool, topology: wgpu::PrimitiveTopology, additive: bool| {
            pipeline(d, &pl, module, format, samples, (vs, fs), classic, topology, additive)
        };
        let tl = wgpu::PrimitiveTopology::TriangleList;
        let arted = |c: &Option<Classic>| c.as_ref().is_some_and(|c| c.group.is_some());
        // Every pipeline asked for, each built on a thread of its own (shader.rs `parallel`): the fields for the world's
        // picture and for the lamps' (3 each), then the sprites, the streaks and the points.
        type Job<'m> = (&'m wgpu::ShaderModule, wgpu::TextureFormat, &'static str, &'static str, bool, wgpu::PrimitiveTopology, bool);
        let field_jobs = |m: &'static str, module| -> Vec<Job> {
            let f = if m == "after" { after } else { format };
            [("vs_rain", "fs_rain"), ("vs_snow", "fs_snow"), ("vs_splash", "fs_splash")].into_iter().map(|(vs, fs)| (module, f, vs, fs, false, tl, false)).collect()
        };
        let mut jobs: Vec<Job> = Vec::new();
        // The fields at once only where the race begins in rain or snow (`fields_now`); else when a weather first
        // needs them (`FieldRecipe`).
        let fields_now = volume && fields_now;
        if fields_now {
            jobs.extend(field_jobs("world", &module));
            jobs.extend(field_jobs("after", &after_module));
        }
        let with_classic = arted(&rain) || arted(&snow);
        let with_lines = rain.as_ref().is_some_and(|c| c.group.is_none());
        let with_points = snow.as_ref().is_some_and(|c| c.group.is_none());
        if with_classic {
            jobs.push((&module, format, "vs_classic", "fs_classic", true, tl, true));
        }
        if with_lines {
            jobs.push((&module, format, "vs_line", "fs_plain", true, wgpu::PrimitiveTopology::LineList, false));
        }
        if with_points {
            jobs.push((&module, format, "vs_point", "fs_point", true, tl, false));
        }
        let mut built = crate::shader::parallel(jobs, |(m, f, vs, fs, classic, topology, additive)| make_with(m, f, vs, fs, classic, topology, additive)).into_iter();
        let mut three = || -> Option<[wgpu::RenderPipeline; 3]> { Some([built.next()?, built.next()?, built.next()?]) };
        let pipelines = if fields_now { three() } else { None };
        let after_pipelines = if fields_now { three() } else { None };
        let classic_pipeline = if with_classic { built.next() } else { None };
        let lines_pipeline = if with_lines { built.next() } else { None };
        let points_pipeline = if with_points { built.next() } else { None };
        Ok(Precipitation {
            volume,
            fields_later: (volume && !fields_now).then(|| FieldRecipe { d: d.clone(), pl: pl.clone(), modules: [module.clone(), after_module.clone()], formats: [format, after], samples }),
            fields_building: None,
            pipelines,
            after: after_pipelines,
            classic_pipeline,
            lines_pipeline,
            points_pipeline,
            floor_ft: floor_ft.unwrap_or(-1e6),
            uniforms,
            group,
            ground_at,
            ground_view: ground_tex.then(|| ground.clone()),
            falling: Vec::new(),
            rain,
            snow,
            sprites: None,
            draws: Vec::new(),
            classic_draw: None,
            started: false,
            time: 0.0,
            classic_time: 0.0,
            previous: Vec3::ZERO,
            velocity: Vec3::ZERO,
            seen: false,
            rng,
            bytes,
        })
    }

    /// Once a frame (weather-volume.js `set`, `update`; precipitation.js `update`; weather-scene.js `fall`).
    pub fn frame(&mut self, d: &wgpu::Device, q: &wgpu::Queue, f: &PrecipFrame) {
        self.draws.clear();
        self.classic_draw = None;
        let look = weather_look(f.weather);
        if !self.volume {
            self.classic(d, q, f, look.rain, look.snow);
            return;
        }
        let kind = precipitation_of(f.weather);
        // The fields' pipelines, built on a thread as a weather first needs them, drawn once built.
        if kind.is_some() && self.pipelines.is_none() && self.fields_building.is_none() {
            if let Some(recipe) = self.fields_later.take() {
                self.fields_building = Some(std::thread::spawn(move || recipe.build()));
            }
        }
        if self.fields_building.as_ref().is_some_and(|h| h.is_finished()) {
            if let Some(Ok([world, after])) = self.fields_building.take().map(|h| h.join()) {
                self.pipelines = Some(world);
                self.after = Some(after);
            }
        }
        // The fields that fall, made when a weather first needs them.
        if let Some(spec) = kind {
            if !self.falling.iter().any(|x| std::ptr::eq(x.spec, spec)) {
                let n = (spec.near.count + spec.far.count + spec.splashes) as usize;
                let seeds: Vec<f32> = (0..n * 4).map(|_| xorshift(&mut self.rng)).collect();
                let seeds = wgpu::util::DeviceExt::create_buffer_init(d, &wgpu::util::BufferInitDescriptor { label: Some("precipitation seeds"), contents: bytemuck::cast_slice(&seeds), usage: wgpu::BufferUsages::VERTEX });
                self.bytes += seeds.size();
                self.falling.push(Falling { spec, seeds, amount: 0.0 });
            }
        }
        // At a race's start the weather has been as it is all along; a change during one comes on.
        let instant = !self.started;
        self.started = true;
        // The eye's own velocity, eased, and none across a cut from one place to another.
        if self.seen && f.dt > 1e-4 {
            let mut step = (f.eye - self.previous) / f.dt;
            if step.length() > 400.0 {
                step = Vec3::ZERO;
            }
            self.velocity = self.velocity.lerp(step, 1.0 - (-f.dt * 8.0).exp());
        } else {
            self.velocity = Vec3::ZERO;
        }
        self.previous = f.eye;
        self.time = (self.time + f.dt) % CLOCK_SECONDS;
        let light = (look.light as f32 * (1.0 + f.flash)).min(1.6);
        let mut slot = 0u32;
        let mut any = false;
        for (k, entry) in self.falling.iter_mut().enumerate() {
            let target = if kind.is_some_and(|s| std::ptr::eq(s, entry.spec)) { 1.0 } else { 0.0 };
            if instant {
                entry.amount = target;
            } else {
                entry.amount += (target - entry.amount).signum() * (target - entry.amount).abs().min(f.dt / ONSET_SECONDS);
            }
            if entry.amount <= 0.01 {
                continue;
            }
            any = true;
            let spec = entry.spec;
            // Rain is seen by the sky's light it bends toward the eye, which a storm's gloom dims less than the ground.
            let l = if spec.rain { light.max(0.85) } else { light };
            let color = if spec.rain { [0.74, 0.8, 0.88] } else { [0.96, 0.97, 1.0] };
            let near = if spec.rain { [3.0, 10.0] } else { [2.5, 11.0] };
            // The scene mirrors z: the wind's z turns with it.
            let fall = [spec.wind_ft_per_s[0] as f32, -spec.fall_ft_per_s as f32, -spec.wind_ft_per_s[1] as f32];
            let amount = entry.amount;
            let opacity = |o: f64| o as f32 * (amount * 1.5).min(1.0);
            let count = |c: u32| (c as f32 * amount.min(1.0)).round() as u32;
            let layers: [(usize, FieldUniform, u32, u32); 3] = [
                (if spec.rain { 0 } else { 1 }, Self::uniform(&spec.near, fall, f, l, color, near, opacity(spec.near.opacity), 0.0), 0, count(spec.near.count)),
                (if spec.rain { 0 } else { 1 }, Self::uniform(&spec.far, fall, f, l, color, near, opacity(spec.far.opacity), 0.0), spec.near.count, count(spec.far.count)),
                (
                    2,
                    FieldUniform {
                        box_size: [spec.splash_box_ft as f32, 1.0, spec.splash_box_ft as f32, 0.0],
                        look: [0.55, 0.0, opacity(0.45), l],
                        near: [near[0], near[1], -1e6, 3.2],
                        ..Self::uniform(&spec.near, fall, f, l, color, near, 0.0, 0.0)
                    },
                    spec.near.count + spec.far.count,
                    count(spec.splashes),
                ),
            ];
            for (pipe, mut u, first, n) in layers {
                if n == 0 || slot as u64 >= SLOTS - 1 {
                    continue;
                }
                u.ground_at = self.ground_at;
                u.eye_velocity = [self.velocity.x, self.velocity.y, self.velocity.z, f.focal];
                u.color[3] = f.hdr as u32 as f32;
                u.box_size[3] = self.time;
                u.near[2] = self.floor_ft;
                q.write_buffer(&self.uniforms, slot as u64 * SLOT, bytemuck::bytes_of(&u));
                self.draws.push((pipe, slot, k, first, n));
                slot += 1;
            }
        }
        self.seen = any;
    }

    #[allow(clippy::too_many_arguments)]
    fn uniform(layer: &FieldSpec, fall: [f32; 3], f: &PrecipFrame, light: f32, color: [f32; 3], near: [f32; 2], opacity: f32, rate: f32) -> FieldUniform {
        FieldUniform {
            box_size: [layer.box_ft as f32, layer.height_ft as f32, layer.box_ft as f32, 0.0],
            fall: [fall[0], fall[1], fall[2], f.view_height],
            eye_velocity: [0.0, 0.0, 0.0, f.focal],
            look: [layer.size_ft as f32, layer.length_ft as f32, opacity, light],
            near: [near[0], near[1], -1e6, rate],
            ground_at: [0.0; 4],
            color: [color[0], color[1], color[2], 0.0],
        }
    }

    /// The game's sprites (weather-scene.js `fall`): moved in their box and placed round the eye.
    fn classic(&mut self, d: &wgpu::Device, q: &wgpu::Queue, f: &PrecipFrame, rain: bool, snow: bool) {
        self.classic_time += f.dt;
        let time = self.classic_time;
        let rng = &mut self.rng;
        let (group, speed, drift, streak, sprite, tint) = match (rain, snow) {
            (true, _) => (self.rain.as_mut(), 70.0, 12.0, true, [0.32, 0.7], [0.78, 0.84, 0.95]),
            (_, true) => (self.snow.as_mut(), 9.0, 2.0, false, [0.7, 0.7], [1.0, 1.0, 1.0]),
            _ => (None, 0.0, 0.0, false, [0.0; 2], [1.0; 3]),
        };
        let Some(g) = group else { return };
        let c = f.eye;
        let wrap = |v: f32, cv: f32| cv + ((((v - cv) % BOX_FT) + BOX_FT * 1.5) % BOX_FT) - BOX_FT / 2.0;
        let mut out = Vec::with_capacity(g.count);
        for i in 0..g.count {
            let (mut x, mut y, mut z) = (g.heads[i * 3], g.heads[i * 3 + 1] - speed * f.dt, g.heads[i * 3 + 2]);
            x += drift * f.dt * if streak { 1.0 } else { (time + i as f32).sin() };
            if y < 0.0 {
                y += BOX_FT;
                x = xorshift(rng) * BOX_FT;
                z = xorshift(rng) * BOX_FT;
            }
            g.heads[i * 3] = x;
            g.heads[i * 3 + 1] = y;
            g.heads[i * 3 + 2] = z;
            let size = if g.group.is_some() { sprite } else { [SNOW_POINT_FT; 2] };
            out.push(SpriteInstance {
                pos: [wrap(x, c.x), c.y - BOX_FT / 2.0 + y, wrap(z, c.z), 0.0],
                size_cell: [size[0], size[1], g.cells[i], if streak { 0.85 } else { 1.0 }],
            });
        }
        let bytes: &[u8] = bytemuck::cast_slice(&out);
        if self.sprites.as_ref().is_none_or(|s| s.1 < bytes.len()) {
            let buf = d.create_buffer(&wgpu::BufferDescriptor { label: Some("weather sprites"), size: bytes.len() as u64, usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
            self.bytes += buf.size();
            self.sprites = Some((buf, bytes.len()));
        }
        if let Some((buf, _)) = &self.sprites {
            q.write_buffer(buf, 0, bytes);
        }
        // Without the art: the streaks a blue grey at 0.45 (`LineBasicMaterial` 0xb8c4d0), the points white.
        let (tint, opacity) = match (&g.group, streak) {
            (Some(_), _) => (tint, 1.0),
            (None, true) => (hex_light([0xb8, 0xc4, 0xd0]), 0.45),
            (None, false) => ([1.0; 3], 1.0),
        };
        let u = FieldUniform {
            look: [0.0, 0.0, g.grid[0], g.grid[1]],
            near: [0.0, 0.0, self.floor_ft, opacity],
            ground_at: self.ground_at,
            color: [tint[0], tint[1], tint[2], f.hdr as u32 as f32],
            ..Default::default()
        };
        q.write_buffer(&self.uniforms, (SLOTS - 1) * SLOT, bytemuck::bytes_of(&u));
        self.classic_draw = Some((rain, g.count as u32));
    }

    /// Whether the fields fall this frame (the pass after the lamps is drawn for them).
    pub fn falls(&self) -> bool {
        !self.draws.is_empty()
    }

    /// Draws this frame's rain and snow: `fields` the fields, on the lamps' picture (`after`) or in the world's pass
    /// (the mirror's); `classic` the game's sprites, streaks or points, in the world's pass with what is seen through.
    pub fn draw(&self, pass: &mut wgpu::RenderPass, view_group: &wgpu::BindGroup, stats: &mut crate::renderer::FrameStats, fields: Option<bool>, classic: bool) {
        let pipes = match fields {
            Some(true) => self.after.as_ref(),
            Some(false) => self.pipelines.as_ref(),
            None => None,
        };
        if let (Some(pipes), false) = (pipes, self.draws.is_empty()) {
            pass.set_bind_group(0, view_group, &[]);
            for &(pipe, slot, k, first, n) in &self.draws {
                pass.set_pipeline(&pipes[pipe]);
                pass.set_bind_group(1, &self.group, &[(slot as u64 * SLOT) as u32]);
                pass.set_vertex_buffer(0, self.falling[k].seeds.slice(first as u64 * 16..));
                pass.draw(0..6, 0..n);
                stats.draw_calls += 1;
                stats.triangles += n as u64 * 2;
            }
        }
        if let (true, Some((rain, n)), Some((buf, _))) = (classic, self.classic_draw, &self.sprites) {
            let g = if rain { self.rain.as_ref() } else { self.snow.as_ref() };
            let drawn = g.and_then(|g| match (&g.group, rain) {
                (Some(sheet), _) => self.classic_pipeline.as_ref().map(|p| (p, sheet, 6)),
                (None, true) => self.lines_pipeline.as_ref().map(|p| (p, &self.group, 2)),
                (None, false) => self.points_pipeline.as_ref().map(|p| (p, &self.group, 6)),
            });
            if let Some((pipe, group, verts)) = drawn {
                pass.set_bind_group(0, view_group, &[]);
                pass.set_pipeline(pipe);
                pass.set_bind_group(1, group, &[((SLOTS - 1) * SLOT) as u32]);
                pass.set_vertex_buffer(0, buf.slice(..));
                pass.draw(0..verts, 0..n);
                stats.draw_calls += 1;
                stats.triangles += n as u64 * 2;
            }
        }
    }

}

#[cfg(test)]
mod tests {
    #[test]
    fn classic_sprites_stop_at_the_ground_cover_and_water() {
        let src = super::PRECIPITATION.1;
        assert!(src.contains("out.alpha = s.size_cell.w * step(ground_under(s.pos.xyz), s.pos.y);"));
        assert!(src.contains("let visible = step(ground_under(p), p.y);"));
        assert!(src.contains("out.alpha = visible;"));
        assert!(src.contains("return vec4<f32>(field.color.rgb, field.near.w * in.alpha);"));
        assert!(src.contains("out.alpha = step(ground_under(s.pos.xyz), s.pos.y);"));
        assert!(src.contains("return vec4<f32>(field.color.rgb, a * in.alpha);"));
    }
}
