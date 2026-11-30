//! Ripples and wakes on the water (OpenMTM2 `src/render/water-ripples.js` `createWaterRipples`; game/water.js
//! `WATER_RIPPLES`, `wheelStir`, `hullStir`, `landingStir`; docs/VISUALS.md, "Ripples and wakes"), for "Reflective
//! water": a field of waves round the eye run on the graphics card as compute (water_ripples.wgsl, where OpenMTM2 draws
//! a quad into a half float picture), stepped by as much time as the frame's wheels were stirred for, at most four
//! sixtieths of a second a frame, kept round the eye by whole points. It rests until a wheel first stirs it, and again
//! once no wheel has for as long as its waves, foam and silt take to run down to nothing (`rippleQuietS`).
//!
//! The puddles of "Rain puddles" share this field (a wheel on the ground in a puddle, `puddleStir`): the puddle map
//! gives the depth there, and the ground's shader reads the field for its puddles (`Water::ripple_field`,
//! docs/RENDER_HOOKS.md, "The water").

use bytemuck::{Pod, Zeroable};
use omc_rules::water::{self as rules, hull_stir, landing_stir, puddle_stir, ripple_quiet_s, wheel_stir, LakeMap, Stir, WATER_RIPPLES};
use std::collections::HashMap;

const SIDE: u32 = 512;
/// Each step's numbers have a slot of their own in the uniform buffer (dynamic offsets): at most four steps a frame.
const SLOT: u64 = 1792;
/// A wheel that went further than this since the field last stepped was moved, not driven, feet.
const MOST_WAY_FT: f64 = 30.0;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct StepUniform {
    window: [f32; 4],
    ground_at: [f32; 4],
    counts: [f32; 4],
    decay: [f32; 4],
    stir: [[f32; 4]; 32],
    more: [[f32; 4]; 32],
    from: [[f32; 4]; 32],
}

/// A wheel's, a body corner's or a blow's stir this frame, game feet.
#[derive(Debug, Clone, Copy)]
struct Stirring {
    key: Option<i64>,
    x: f64,
    z: f64,
    from: [f64; 2],
    s: Stir,
    struck: bool,
    /// A wheel on a puddle's bed: no churning beat.
    steady: bool,
}

/// A truck as the field sees it this frame: its wheels' hubs (game feet), its tire radius, how fast each wheel turns
/// (where the simulation says), and its hull points (game feet).
pub struct StirTruck {
    pub hubs: [[f64; 3]; 4],
    pub radius_ft: f64,
    pub spins: Option<[f64; 4]>,
    /// Each wheel on the ground, as the simulation says (a wheel in a puddle stands on its bed).
    pub on_ground: Option<[bool; 4]>,
    pub hull: Vec<[f64; 3]>,
}

pub struct RipplePass {
    fields: [wgpu::Texture; 2],
    /// Each field's view, which the water reads (the one stepped into last is `read`).
    pub views: [wgpu::TextureView; 2],
    groups: [wgpu::BindGroup; 2],
    pipeline: wgpu::ComputePipeline,
    uniform: wgpu::Buffer,
    pub read: usize,
    level_ft: Option<f64>,
    reference_ft: f32,
    has_map: bool,
    /// The puddle map (`side`, a byte a sample), and how far under its full level a puddle stands now, or None where
    /// there are none to stir (`puddles`).
    puddles: Option<(usize, Vec<u8>)>,
    puddle_drop: Option<f64>,
    /// The window's corner in whole points, or None while the field is calm and not running.
    corner: Option<[i64; 2]>,
    clock: f64,
    time: f64,
    stirred_for: f64,
    since_stir: f64,
    before: HashMap<i64, [f64; 3]>,
    trail: HashMap<i64, [f64; 2]>,
    stirs: Vec<Stirring>,
    pub bytes: u64,
}

impl RipplePass {
    /// `level_ft` the track's water's resting level, or None for none (lakes alone); `ground` the ground map's texture
    /// (against `reference_ft`), or None: the water is everywhere deep.
    #[allow(clippy::too_many_arguments)]
    pub fn new(d: &wgpu::Device, q: &wgpu::Queue, shaders: &mut crate::shader::Shaders, level_ft: Option<f32>, ground: Option<&wgpu::TextureView>, blank_ground: &wgpu::TextureView, reference_ft: f32, puddles: Option<(u32, &[u8])>) -> Result<RipplePass, String> {
        // The puddle map as the field reads it (ground-textures.js `createPuddleTexture`: a byte a sample, linear).
        let (pside, ppx) = puddles.filter(|(s, p)| p.len() == (*s * *s) as usize).map(|(s, p)| (s, p.to_vec())).unwrap_or((1, vec![0]));
        let puddle_view = wgpu::util::DeviceExt::create_texture_with_data(
            d,
            q,
            &wgpu::TextureDescriptor {
                label: Some("ripples puddles"),
                size: wgpu::Extent3d { width: pside, height: pside, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::R8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &ppx,
        )
        .create_view(&Default::default());
        let field = |label| {
            d.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: SIDE, height: SIDE, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba16Float,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            })
        };
        let fields = [field("ripples a"), field("ripples b")];
        let views = [fields[0].create_view(&Default::default()), fields[1].create_view(&Default::default())];
        let c = wgpu::ShaderStages::COMPUTE;
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ripples"),
            entries: &[
                wgpu::BindGroupLayoutEntry { binding: 0, visibility: c, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: true, min_binding_size: std::num::NonZeroU64::new(std::mem::size_of::<StepUniform>() as u64) }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 1, visibility: c, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: false }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 2, visibility: c, ty: wgpu::BindingType::StorageTexture { access: wgpu::StorageTextureAccess::WriteOnly, format: wgpu::TextureFormat::Rgba16Float, view_dimension: wgpu::TextureViewDimension::D2 }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 3, visibility: c, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 4, visibility: c, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
                wgpu::BindGroupLayoutEntry { binding: 5, visibility: c, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None },
            ],
        });
        let uniform = d.create_buffer(&wgpu::BufferDescriptor { label: Some("ripples"), size: SLOT * WATER_RIPPLES.most_steps as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let sampler = d.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("ripples ground"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let group = |from: usize| {
            d.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("ripples"),
                layout: &layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &uniform, offset: 0, size: std::num::NonZeroU64::new(std::mem::size_of::<StepUniform>() as u64) }) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&views[from]) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&views[1 - from]) },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(ground.unwrap_or(blank_ground)) },
                    wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::Sampler(&sampler) },
                    wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(&puddle_view) },
                ],
            })
        };
        let groups = [group(0), group(1)];
        // Built with the rest before the race starts, not when a wheel first stirs the field (`warm`).
        let module = shaders.module(d, crate::shader::WATER_RIPPLES, &[])?;
        let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("ripples"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        let pipeline = d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some("ripples"), layout: Some(&pl), module: &module, entry_point: Some("cs_step"), compilation_options: Default::default(), cache: crate::pipeline_cache::get(d) });
        Ok(RipplePass {
            fields,
            views,
            groups,
            pipeline,
            uniform,
            read: 0,
            level_ft: level_ft.map(|l| l as f64),
            reference_ft,
            has_map: ground.is_some(),
            puddles: puddles.filter(|(s, p)| p.len() == (*s * *s) as usize).map(|(s, p)| (s as usize, p.to_vec())),
            puddle_drop: None,
            corner: None,
            clock: 0.0,
            time: 0.0,
            stirred_for: 0.0,
            since_stir: f64::INFINITY,
            before: HashMap::new(),
            trail: HashMap::new(),
            stirs: Vec::new(),
            bytes: (SIDE * SIDE * 8 * 2) as u64,
        })
    }

    /// This frame's wheels (`stir`), for `dt` seconds (none while paused): `level_now` the track's water now, `lakes`
    /// the lakes' map, `frozen` Snow's ice, on which nothing moves.
    /// The puddles now (`puddles`): how far under its full level a puddle stands, or None where there are none to stir.
    pub fn set_puddles(&mut self, drop_ft: Option<f64>) {
        self.puddle_drop = drop_ft.filter(|_| self.puddles.is_some());
    }

    /// A full puddle's depth at game (x, z), feet (ground-maps.js `puddleDepthAt`), read between the map's samples.
    fn puddle_depth_at(&self, x: f64, z: f64) -> f64 {
        let Some((side, map)) = &self.puddles else { return -0.25 };
        let n = *side as i64;
        let (u, v) = (x / 8192.0 * *side as f64 - 0.5, z / 8192.0 * *side as f64 - 0.5);
        let (i, j) = (u.floor(), v.floor());
        let (fu, fv) = (u - i, v - j);
        let at = |a: i64, b: i64| map[(((b % n + n) % n) * n + ((a % n + n) % n)) as usize] as f64;
        let (i, j) = (i as i64, j as i64);
        let byte = (at(i, j) * (1.0 - fu) + at(i + 1, j) * fu) * (1.0 - fv) + (at(i, j + 1) * (1.0 - fu) + at(i + 1, j + 1) * fu) * fv;
        (byte - 128.0) / 127.0 * 0.25
    }

    pub fn stir(&mut self, trucks: &[Option<StirTruck>], dt: f64, level_now: Option<f64>, lakes: Option<LakeMap>, frozen: bool) {
        self.stirs.clear();
        self.stirred_for += dt.max(0.0);
        let lake = (self.level_ft.is_some() || lakes.is_some()) && !frozen;
        let running = lake || self.puddle_drop.is_some();
        let level_at = |x: f64, z: f64| rules::water_level_at(lakes, x, z, level_now);
        for (i, truck) in trucks.iter().enumerate() {
            let Some(truck) = truck else { continue };
            for (k, hub) in truck.hubs.iter().enumerate() {
                let key = (i * 8 + k) as i64;
                let last = self.before.insert(key, *hub);
                let Some(last) = last else { continue };
                if dt <= 0.0 || !running {
                    continue;
                }
                let along = match self.trail.get(&key) {
                    Some(w) if (hub[0] - w[0]).hypot(hub[2] - w[1]) < MOST_WAY_FT => *w,
                    _ => [hub[0], hub[2]],
                };
                let (vx, vy, vz) = ((hub[0] - last[0]) / dt, (hub[1] - last[1]) / dt, (hub[2] - last[2]) / dt);
                let speed = vx.hypot(vz);
                if speed > 400.0 {
                    continue;
                }
                let r = truck.radius_ft;
                let mut stirred = false;
                if let Some(level) = level_at(hub[0], hub[2]).filter(|_| lake) {
                    // Coming down into the water this frame: a ring from where it struck.
                    if last[1] - r > level && hub[1] - r <= level {
                        if let Some(s) = landing_stir(-vy) {
                            self.stirs.push(Stirring { key: None, x: hub[0], z: hub[2], from: [hub[0], hub[2]], s, struck: true, steady: false });
                        }
                    }
                    let tread = truck.spins.map(|s| s[k] * r).filter(|t| t.is_finite()).unwrap_or(speed);
                    let held = wheel_stir(hub[1], r, level, speed, tread);
                    if held.depth_ft > 0.01 || held.foam > 0.01 || held.silt > 0.01 {
                        self.stirs.push(Stirring { key: Some(key), x: hub[0], z: hub[2], from: along, s: held, struck: false, steady: false });
                        stirred = true;
                    }
                }
                // A wheel on the ground in a puddle: it stands on the bed and holds the water down steadily (`puddleStir`).
                if let (false, Some(drop)) = (stirred, self.puddle_drop) {
                    let deep = self.puddle_depth_at(hub[0], hub[2]) - drop;
                    if deep > 0.01 && truck.on_ground.is_some_and(|g| g[k]) {
                        let held = puddle_stir(deep, speed);
                        if held.depth_ft > 0.005 {
                            self.stirs.push(Stirring { key: Some(key), x: hub[0], z: hub[2], from: along, s: held, struck: false, steady: true });
                            stirred = true;
                        }
                    }
                }
                if !stirred {
                    self.trail.remove(&key);
                }
            }
            // Its body where it goes through the surface (`hullStir`): a wave and foam about its four lowest corners.
            let hull: Vec<[f64; 3]> = truck.hull.iter().copied().filter(|p| p.iter().all(|v| v.is_finite())).collect();
            if hull.is_empty() || !lake {
                continue;
            }
            let (mut bottom, mut top, mut cx, mut cz) = (f64::INFINITY, f64::NEG_INFINITY, 0.0, 0.0);
            for p in &hull {
                bottom = bottom.min(p[1]);
                top = top.max(p[1]);
                cx += p[0] / hull.len() as f64;
                cz += p[2] / hull.len() as f64;
            }
            let middle_key = -(i as i64 + 1);
            let last_middle = self.before.insert(middle_key, [cx, 0.0, cz]);
            let level = level_at(cx, cz);
            let through = level.is_some_and(|l| bottom < l && top > l);
            if !through {
                for j in 0..4 {
                    self.trail.remove(&((i * 8 + 4 + j) as i64));
                }
                continue;
            }
            let (Some(level), Some(last_middle)) = (level, last_middle) else { continue };
            if dt <= 0.0 {
                continue;
            }
            let speed = (cx - last_middle[0]).hypot(cz - last_middle[2]) / dt;
            if speed > 400.0 {
                continue;
            }
            let mut low = hull.clone();
            low.sort_by(|a, b| a[1].total_cmp(&b[1]));
            for (j, corner) in low.iter().take(4).enumerate() {
                let key = (i * 8 + 4 + j) as i64;
                let along = match self.trail.get(&key) {
                    Some(w) if (corner[0] - w[0]).hypot(corner[2] - w[1]) < MOST_WAY_FT => *w,
                    _ => [corner[0], corner[2]],
                };
                let held = hull_stir(bottom, top, level, speed);
                if held.depth_ft > 0.01 || held.foam > 0.01 {
                    self.stirs.push(Stirring { key: Some(key), x: corner[0], z: corner[2], from: along, s: held, struck: false, steady: false });
                } else {
                    self.trail.remove(&key);
                }
            }
        }
        self.stirs.truncate(WATER_RIPPLES.stirs);
    }

    /// Before a frame is drawn (`step`): `eye` the eye, game feet; `eye_level` the water about the eye (a lake's over
    /// one) and `frozen`. Steps the field by the time its wheels were stirred for. Returns where the water reads it
    /// (`uRippleAt`: its corner on the map, 1 / its width, whether it runs).
    #[allow(clippy::too_many_arguments)]
    pub fn step(&mut self, q: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, eye: [f64; 3], eye_level: Option<f64>, has_lakes: bool, frozen: bool, timer: Option<&crate::timing::GpuTimer>) -> [f32; 4] {
        let dt = std::mem::take(&mut self.stirred_for);
        self.since_stir = if self.stirs.is_empty() { self.since_stir + dt } else { 0.0 };
        let running = ((self.level_ft.is_some() || has_lakes) && !frozen) || self.puddle_drop.is_some();
        if !running || self.since_stir > ripple_quiet_s(&WATER_RIPPLES) {
            self.corner = None;
            self.clock = 0.0;
            return [0.0; 4];
        }
        let texel = WATER_RIPPLES.texel_ft;
        let (cx, cz) = ((eye[0] / texel).round() as i64 - SIDE as i64 / 2, (eye[2] / texel).round() as i64 - SIDE as i64 / 2);
        let corner = match self.corner {
            Some(c) => c,
            None => {
                // A field that starts is calm.
                let zero = vec![0u8; (SIDE * SIDE * 8) as usize];
                for f in &self.fields {
                    q.write_texture(
                        wgpu::TexelCopyTextureInfo { texture: f, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                        &zero,
                        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(SIDE * 8), rows_per_image: Some(SIDE) },
                        wgpu::Extent3d { width: SIDE, height: SIDE, depth_or_array_layers: 1 },
                    );
                }
                self.corner = Some([cx, cz]);
                [cx, cz]
            }
        };
        let kind = if self.has_map { 1.0 } else { 2.0 };
        let level = eye_level.or(self.level_ft).unwrap_or(0.0) - self.reference_ft as f64;
        let r = &WATER_RIPPLES;
        let mut u = StepUniform {
            window: [(cx as f64 * texel) as f32, (cz as f64 * texel) as f32, (cx - corner[0]) as f32, (cz - corner[1]) as f32],
            ground_at: [self.reference_ft, 1.0 / 8192.0, level as f32, if frozen || (self.level_ft.is_none() && !has_lakes) { 0.0 } else { kind }],
            counts: [self.stirs.len() as f32, 0.5f64.powf(r.step_s / r.silt_half_life_s) as f32, self.puddle_drop.is_some() as u32 as f32, self.puddle_drop.unwrap_or(0.0) as f32],
            decay: [(-r.step_s / r.calm_s).exp() as f32, (1.0 - (-r.step_s / r.break_s).exp()) as f32, 0.5f64.powf(r.step_s / r.foam_linger_s) as f32, 0.5f64.powf(r.step_s / r.foam_collapse_s) as f32],
            stir: [[0.0; 4]; 32],
            more: [[0.0; 4]; 32],
            from: [[0.0; 4]; 32],
        };
        self.time += dt;
        for (i, s) in self.stirs.iter().enumerate() {
            // A wheel churns as it goes, so it sends out a train of waves and not one.
            let churn = if s.struck || s.steady { 1.0 } else { 1.0 + 0.45 * (self.time * std::f64::consts::TAU * 2.5 + i as f64 * 1.3).sin() };
            u.stir[i] = [s.x as f32, s.z as f32, s.s.radius_ft as f32, (s.s.depth_ft * churn) as f32];
            u.more[i] = [s.s.foam as f32, s.struck as u32 as f32, s.s.foam_ft as f32, s.s.silt as f32];
            u.from[i] = [s.from[0] as f32, s.from[1] as f32, 0.0, 0.0];
        }
        self.clock += dt.min(r.step_s * r.most_steps as f64);
        let mut steps = 0;
        let mut slots = vec![0u8; (SLOT * r.most_steps as u64) as usize];
        let due = {
            let (mut c, mut n) = (self.clock, 0);
            while c >= r.step_s && n < r.most_steps {
                c -= r.step_s;
                n += 1;
            }
            n
        };
        let mut pass = (due > 0).then(|| encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("ripples"), timestamp_writes: timer.and_then(|t| t.begin_compute(crate::timing::WATER)) }));
        while self.clock >= r.step_s && steps < r.most_steps {
            let at = steps as usize * SLOT as usize;
            slots[at..at + std::mem::size_of::<StepUniform>()].copy_from_slice(bytemuck::bytes_of(&u));
            let Some(p) = pass.as_mut() else { break };
            p.set_pipeline(&self.pipeline);
            p.set_bind_group(0, &self.groups[self.read], &[at as u32]);
            p.dispatch_workgroups(SIDE / 8, SIDE / 8, 1);
            self.read = 1 - self.read;
            // A wheel that struck strikes once, a wheel has stirred its way once, and the window has moved.
            for i in 0..self.stirs.len() {
                if self.stirs[i].struck {
                    u.stir[i][3] = 0.0;
                }
                u.from[i] = [u.stir[i][0], u.stir[i][1], 0.0, 0.0];
            }
            u.window[2] = 0.0;
            u.window[3] = 0.0;
            self.clock -= r.step_s;
            steps += 1;
        }
        drop(pass);
        // The readers bind the first picture: a frame that ended in the second copies it back.
        if self.read == 1 {
            fn tex(t: &wgpu::Texture) -> wgpu::TexelCopyTextureInfo<'_> {
                wgpu::TexelCopyTextureInfo { texture: t, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All }
            }
            encoder.copy_texture_to_texture(tex(&self.fields[1]), tex(&self.fields[0]), wgpu::Extent3d { width: SIDE, height: SIDE, depth_or_array_layers: 1 });
            self.read = 0;
        }
        if steps > 0 {
            q.write_buffer(&self.uniform, 0, &slots[..steps as usize * SLOT as usize]);
            self.corner = Some([cx, cz]);
            for s in &self.stirs {
                if let Some(k) = s.key {
                    self.trail.insert(k, [s.x, s.z]);
                }
            }
        }
        let [x, z] = self.corner.unwrap_or([cx, cz]);
        [(x as f64 * texel) as f32, (z as f64 * texel) as f32, (1.0 / (SIDE as f64 * texel)) as f32, 1.0]
    }
}
