//! The base look's spray and ripples on the water (OpenMTM2 `src/render/water-effects.js` `createWaterEffects`): a
//! wheel in the water, or any wheel in Rain, throws `WAKEBLOB` blobs (a three second life, gravity 32 ft/s squared,
//! moving about as fast as the truck, with an upward kick), and a blob that falls back to the water leaves a `SPLATRIP`
//! ring that widens and fades over 0.9 s. The blobs are drawn while "Rich particles" is off, the rings while it and
//! "Reflective water" are off (the port's own water and particles stir rings of their own). In Snow the water is ice:
//! nothing there throws blobs. Added to the picture in gamma space (water_sprites.wgsl), in the pass of the game's own
//! effects on the lamps' picture without the sRGB encoding.
//!
//! What the game knows that the renderer does not, the app tells: whether a truck is in the water (its sound's
//! `in_water`) and the drawn ground's height (`WaterInput::ground`), read under each wheel and each blob as OpenMTM2's
//! `ground(x, z)` is.

use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

const GRAVITY: f64 = 32.0;
const BLOB_LIFE: f64 = 3.0;
const RIPPLE_LIFE: f64 = 0.9;
const BLOBS: usize = 256;
const RIPPLES: usize = 64;
const SPAWN_EVERY: f64 = 0.045;
const MIN_SPEED: f64 = 4.0;
const NEAR_FT: f64 = 700.0;
/// A wheel's place on the truck, feet: right, forward (`WHEELS`).
const WHEELS: [[f64; 2]; 4] = [[3.5, 6.0], [-3.5, 6.0], [3.5, -6.0], [-3.5, -6.0]];

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
struct Sprite {
    place: [f32; 4],
    size: [f32; 4],
}

struct Blob {
    pos: [f64; 3],
    vel: [f64; 3],
    life: f64,
    level: Option<f64>,
    floor: f64,
}

/// A truck as the spray sees it this frame: its place and yaw (game feet, radians), whether it is in the water, how
/// high its wheels' feet are.
pub struct SprayTruck {
    pub pos: [f64; 3],
    pub yaw: f64,
    pub in_water: bool,
    pub ground_ft: f64,
}

pub struct WaterSprites {
    pipeline: wgpu::RenderPipeline,
    group: wgpu::BindGroup,
    buffer: wgpu::Buffer,
    blobs_on: bool,
    rings_on: bool,
    spray: Vec<Blob>,
    rings: Vec<([f64; 3], f64)>,
    previous: Vec<Option<[f64; 3]>>,
    last_spawn: Vec<f64>,
    wheel: usize,
    seed: u64,
    count: u32,
}

impl WaterSprites {
    #[allow(clippy::too_many_arguments)]
    pub fn new(d: &wgpu::Device, q: &wgpu::Queue, shaders: &mut crate::shader::Shaders, blob: &[u8], ripple: Option<&[u8]>, blobs_on: bool, rings_on: bool, view_layout: &wgpu::BindGroupLayout, target: crate::water::Target, defines: &[&'static str]) -> Result<WaterSprites, String> {
        let mut px = blob.to_vec();
        px.extend_from_slice(ripple.unwrap_or(&[0u8; 64 * 64 * 4]));
        // The sheets as they are (NoColorSpace, linear, no mipmaps: billboards.js `sheetTexture`).
        let tex = d.create_texture_with_data(
            q,
            &wgpu::TextureDescriptor {
                label: Some("water sprites"),
                size: wgpu::Extent3d { width: 64, height: 64, depth_or_array_layers: 2 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &px,
        );
        let view = tex.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() });
        let sampler = d.create_sampler(&wgpu::SamplerDescriptor { label: Some("water sprites"), mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() });
        let fs = wgpu::ShaderStages::FRAGMENT;
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("water sprites"),
            entries: &[
                wgpu::BindGroupLayoutEntry { binding: 0, visibility: fs, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2Array, multisampled: false }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 1, visibility: fs, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ],
        });
        let group = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("water sprites"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&sampler) }],
        });
        let module = shaders.module(d, crate::shader::WATER_SPRITES, defines)?;
        let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("water sprites"), bind_group_layouts: &[Some(view_layout), Some(&layout)], immediate_size: 0 });
        let add = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add };
        let keep = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add };
        let inst = [Some(wgpu::VertexBufferLayout { array_stride: 32, step_mode: wgpu::VertexStepMode::Instance, attributes: &wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4] })];
        let pipeline = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("water sprites"),
            layout: Some(&pl),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs_main"), compilation_options: Default::default(), buffers: &inst },
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, cull_mode: None, ..Default::default() },
            depth_stencil: Some(wgpu::DepthStencilState { format: wgpu::TextureFormat::Depth32Float, depth_write_enabled: Some(false), depth_compare: Some(wgpu::CompareFunction::LessEqual), stencil: Default::default(), bias: Default::default() }),
            multisample: wgpu::MultisampleState { count: target.samples, ..Default::default() },
            fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some("fs_main"), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format: target.format, blend: Some(wgpu::BlendState { color: add, alpha: keep }), write_mask: wgpu::ColorWrites::ALL })] }),
            multiview_mask: None,
            cache: crate::pipeline_cache::get(d),
        });
        let buffer = d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("water sprites"), contents: &vec![0u8; (BLOBS + RIPPLES) * 32], usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST });
        Ok(WaterSprites { pipeline, group, buffer, blobs_on, rings_on: rings_on && ripple.is_some(), spray: Vec::new(), rings: Vec::new(), previous: Vec::new(), last_spawn: Vec::new(), wheel: 0, seed: 0x2545_f491_4f6c_dd1d, count: 0 })
    }

    fn random(&mut self) -> f64 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        (self.seed >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Once a frame (`update`): `level` the track's water now (bob and all) or None, `level_at` the water at a point (a
    /// lake's there), `rain` and `snow` the weather, `camera` game feet.
    #[allow(clippy::too_many_arguments)]
    pub fn frame(&mut self, q: &wgpu::Queue, dt: f64, trucks: &[SprayTruck], camera: [f64; 3], level_at: &dyn Fn(f64, f64) -> Option<f64>, ground: Option<&dyn Fn(f64, f64) -> f64>, rain: bool, snow: bool) {
        self.previous.resize(trucks.len(), None);
        self.last_spawn.resize(trucks.len(), 0.0);
        for (i, t) in trucks.iter().enumerate() {
            let before = self.previous[i].replace(t.pos);
            let Some(before) = before else { continue };
            if dt <= 0.0 {
                continue;
            }
            let vel = [(t.pos[0] - before[0]) / dt, (t.pos[1] - before[1]) / dt, (t.pos[2] - before[2]) / dt];
            let speed = vel[0].hypot(vel[2]);
            if speed < MIN_SPEED || (t.pos[0] - camera[0]).hypot(t.pos[2] - camera[2]) > NEAR_FT {
                continue;
            }
            let due = self.last_spawn[i] + dt;
            if due < SPAWN_EVERY {
                self.last_spawn[i] = due;
                continue;
            }
            self.last_spawn[i] = due - SPAWN_EVERY;
            // A blob from one wheel after another (`spawn`).
            let [right, forward] = WHEELS[self.wheel % 4];
            self.wheel += 1;
            let (s, c) = (t.yaw.sin(), t.yaw.cos());
            let (x, z) = (t.pos[0] + right * c + forward * s, t.pos[2] - right * s + forward * c);
            // The ground under that wheel (`ground(x, z)`); the wheel's foot where the app gives no ground.
            let bed = ground.map(|g| g(x, z)).unwrap_or(t.ground_ft);
            let level = level_at(x, z);
            let in_water = t.in_water && level.is_some_and(|l| bed < l) && !snow;
            if !in_water && !rain {
                continue;
            }
            if t.pos[1] - bed > 8.0 {
                continue;
            }
            let lateral = (self.random() - 0.5) * 6.0;
            let (k1, k2, up) = (0.9 + self.random() * 0.2, 0.9 + self.random() * 0.2, self.random());
            self.spray.push(Blob {
                pos: [x, if in_water { level.unwrap_or(bed) } else { bed + 0.3 }, z],
                vel: [vel[0] * k1 + lateral * c, 4.0 + up * 8.0 + (speed * 0.05).min(6.0), vel[2] * k2 - lateral * s],
                life: BLOB_LIFE,
                level: if in_water { level } else { None },
                floor: bed,
            });
            if self.spray.len() > BLOBS {
                self.spray.remove(0);
            }
        }
        // Blobs fly; one that falls to the water leaves a ripple.
        let mut new_rings = Vec::new();
        // A blob not over the water falls back to the ground under it where it is now (`ground(p.x, p.z)`).
        if let Some(g) = ground {
            for p in &mut self.spray {
                if p.level.is_none() {
                    p.floor = g(p.pos[0], p.pos[2]);
                }
            }
        }
        self.spray.retain_mut(|p| {
            p.vel[1] -= GRAVITY * dt;
            for k in 0..3 {
                p.pos[k] += p.vel[k] * dt;
            }
            p.life -= dt;
            let floor = p.level.unwrap_or(p.floor);
            if p.vel[1] < 0.0 && p.pos[1] < floor {
                if p.level.is_some() {
                    new_rings.push([p.pos[0], floor, p.pos[2]]);
                }
                p.life = 0.0;
            }
            p.life > 0.0
        });
        if self.rings_on {
            for r in new_rings {
                if self.rings.len() < RIPPLES {
                    self.rings.push((r, 0.0));
                }
            }
        }
        for r in &mut self.rings {
            r.1 += dt;
        }
        self.rings.retain(|r| r.1 < RIPPLE_LIFE);
        let mut out: Vec<Sprite> = Vec::new();
        if self.blobs_on {
            for p in &self.spray {
                let size = (1.4 + (BLOB_LIFE - p.life) * 0.7) as f32;
                out.push(Sprite { place: [p.pos[0] as f32, p.pos[1] as f32, -p.pos[2] as f32, (0.55 * p.life.min(1.0)) as f32], size: [size, size, 0.0, 0.0] });
            }
        }
        for (r, age) in &self.rings {
            let k = age / RIPPLE_LIFE;
            let size = (2.0 + 5.0 * k) as f32;
            out.push(Sprite { place: [r[0] as f32, (r[1] + 0.06) as f32, -r[2] as f32, (0.9 * (1.0 - k).powf(1.5)) as f32], size: [size, size, 1.0, 1.0] });
        }
        self.count = out.len() as u32;
        if !out.is_empty() {
            q.write_buffer(&self.buffer, 0, bytemuck::cast_slice(&out));
        }
    }

    pub fn any(&self) -> bool {
        self.count > 0
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass, group0: &wgpu::BindGroup) -> (u32, u64) {
        if self.count == 0 {
            return (0, 0);
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, group0, &[]);
        pass.set_bind_group(1, &self.group, &[]);
        pass.set_vertex_buffer(0, self.buffer.slice(..));
        pass.draw(0..4, 0..self.count);
        (1, self.count as u64 * 2)
    }
}
