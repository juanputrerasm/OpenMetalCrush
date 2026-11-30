//! The land in the water (OpenMTM2 `src/render/water-reflection.js` `createWaterReflection`; docs/VISUALS.md, "The land
//! in it"): once a frame, before the scene is drawn, a pass works out what a level mirror shows as a map of directions
//! from the eye under the water (water_land.wgsl), which the water reads along each point's own line off its waves. The
//! map depends on where the eye is and not where it looks: an eye that has not moved under the same light keeps it, one
//! that moves works out half its columns a frame in blocks of sixteen, a jump of more than 30 ft or a change of the light
//! works it all out. It draws nothing of the scene and reads nothing back, and is the same size on any screen.

use bytemuck::{Pod, Zeroable};
use omc_rules::water::{highest_ground, land_tones, WATER_REFLECTION};

const MAP_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
struct LandUniform {
    eye: [f32; 4],
    map: [f32; 4],
    sun: [f32; 4],
    sun_light: [f32; 4],
    sky_light: [f32; 4],
    horizon: [f32; 4],
    fade: [f32; 4],
    half: [f32; 4],
}

/// The light on the land the water mirrors this frame, as the water reckons its daylight (`landLight`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LandLight {
    pub sun: [f32; 3],
    pub sun_light: [f32; 3],
    pub sky_light: [f32; 3],
    pub horizon: [f32; 3],
    /// Where the far fade starts and ends (feet), and how thick the haze is a foot.
    pub fade: [f32; 2],
    pub haze: f32,
}

pub struct LandPass {
    map: wgpu::Texture,
    /// The whole map's view (every level), which the water reads.
    pub view: wgpu::TextureView,
    pipeline: wgpu::RenderPipeline,
    half_pipeline: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    group: wgpu::BindGroup,
    /// Each smaller picture's pass: what it reads and where it writes.
    halves: Vec<(wgpu::BindGroup, wgpu::TextureView)>,
    level0: wgpu::TextureView,
    top_ft: f32,
    reference_ft: f32,
    edged: bool,
    /// What the map was last worked out for (the eye under the water, the light), which half was last, and whether the
    /// other half is a frame behind.
    last: Option<[f32; 14]>,
    half: u32,
    behind: bool,
    pub bytes: u64,
}

impl LandPass {
    /// `ground` the ground map (`side` a side, heights in feet) and its texture as the water reads it (against
    /// `reference_ft`); `tones` each terrain cell's colour (`landTones`, 256 x 256 RGBA sRGB), or `fallback` (linear) for
    /// every cell; `wraps` false for a level drawn once.
    #[allow(clippy::too_many_arguments)]
    pub fn new(d: &wgpu::Device, q: &wgpu::Queue, shaders: &mut crate::shader::Shaders, ground: (usize, &[f32]), ground_view: &wgpu::TextureView, reference_ft: f32, tones: Option<&[u8]>, fallback: [f32; 3], wraps: bool) -> Result<LandPass, String> {
        let mut bytes = 0u64;
        let (side, heights) = ground;
        // The highest ground in each cell, at every size down to one cell (read texel by texel).
        let high = highest_ground(heights, side, 8192.0, WATER_REFLECTION.cell_ft, 32, wraps);
        let highest = d.create_texture(&wgpu::TextureDescriptor {
            label: Some("highest ground"),
            size: wgpu::Extent3d { width: high.sides[0] as u32, height: high.sides[0] as u32, depth_or_array_layers: 1 },
            mip_level_count: high.levels.len() as u32,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        for (mip, (cells, n)) in high.levels.iter().zip(&high.sides).enumerate() {
            q.write_texture(
                wgpu::TexelCopyTextureInfo { texture: &highest, mip_level: mip as u32, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                bytemuck::cast_slice(cells),
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(*n as u32 * 4), rows_per_image: Some(*n as u32) },
                wgpu::Extent3d { width: *n as u32, height: *n as u32, depth_or_array_layers: 1 },
            );
            bytes += cells.len() as u64 * 4;
        }
        // Each terrain cell's colour, from the texture it wears (`landTones`).
        let tone_px = match tones.filter(|t| t.len() == 256 * 256 * 4) {
            Some(t) => t.to_vec(),
            None => land_tones(None, None, fallback.map(|v| v as f64), 256),
        };
        let tone_tex = wgpu::util::DeviceExt::create_texture_with_data(
            d,
            q,
            &wgpu::TextureDescriptor {
                label: Some("land tones"),
                size: wgpu::Extent3d { width: 256, height: 256, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &tone_px,
        );
        bytes += tone_px.len() as u64;
        let (columns, rows) = (WATER_REFLECTION.columns, WATER_REFLECTION.rows);
        let mips = 32 - columns.max(rows).leading_zeros();
        let map = d.create_texture(&wgpu::TextureDescriptor {
            label: Some("land in the water"),
            size: wgpu::Extent3d { width: columns, height: rows, depth_or_array_layers: 1 },
            mip_level_count: mips,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: MAP_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        bytes += (columns * rows * 8) as u64 * 4 / 3;
        let level_view = |mip: u32| map.create_view(&wgpu::TextureViewDescriptor { base_mip_level: mip, mip_level_count: Some(1), ..Default::default() });
        let sampler = d.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("land"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let fs = wgpu::ShaderStages::FRAGMENT;
        let e = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: fs, ty, count: None };
        let tex = |filterable| wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false };
        let samp = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering);
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("land"),
            entries: &[e(0, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }), e(1, tex(true)), e(2, tex(false)), e(3, tex(true)), e(4, samp)],
        });
        let uniform = d.create_buffer(&wgpu::BufferDescriptor { label: Some("land"), size: std::mem::size_of::<LandUniform>() as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let highest_view = highest.create_view(&Default::default());
        let tone_view = tone_tex.create_view(&Default::default());
        let group = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("land"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(ground_view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&highest_view) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&tone_view) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::Sampler(&sampler) },
            ],
        });
        let half_layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("land halves"), entries: &[e(0, tex(true)), e(1, samp)] });
        let halves = (1..mips)
            .map(|mip| {
                let from = level_view(mip - 1);
                let g = d.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("land half"),
                    layout: &half_layout,
                    entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&from) }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&sampler) }],
                });
                (g, level_view(mip))
            })
            .collect();
        let mut pipe = |label: &str, file, bgl: &wgpu::BindGroupLayout| -> Result<wgpu::RenderPipeline, String> {
            let module = shaders.module(d, file, &[])?;
            let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some(label), bind_group_layouts: &[Some(bgl)], immediate_size: 0 });
            Ok(d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pl),
                vertex: wgpu::VertexState { module: &module, entry_point: Some("vs_main"), compilation_options: Default::default(), buffers: &[] },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some("fs_main"), compilation_options: Default::default(), targets: &[Some(MAP_FORMAT.into())] }),
                multiview_mask: None,
                cache: crate::pipeline_cache::get(d),
            }))
        };
        let pipeline = pipe("land in the water", crate::shader::WATER_LAND, &layout)?;
        let half_pipeline = pipe("land halves", crate::shader::WATER_HALF, &half_layout)?;
        Ok(LandPass {
            view: map.create_view(&Default::default()),
            level0: level_view(0),
            map,
            pipeline,
            half_pipeline,
            uniform,
            group,
            halves,
            top_ft: high.top_ft,
            reference_ft,
            edged: !wraps,
            last: None,
            half: 0,
            behind: false,
            bytes,
        })
    }

    /// Before a frame is drawn (`render`): `eye` the eye in the scene (feet), `level_ft` the water's level now, or None
    /// for nothing to show (the eye under the water, the water frozen). Returns whether the map holds anything.
    pub fn render(&mut self, q: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, eye: [f32; 3], level_ft: Option<f32>, light: &LandLight, timer: Option<&crate::timing::GpuTimer>) -> bool {
        let Some(level) = level_ft.filter(|&l| eye[1] > l) else {
            self.last = None;
            return false;
        };
        let now = [
            eye[0],
            -eye[2],
            2.0 * level - eye[1],
            light.sun[0],
            light.sun[1],
            light.sun[2],
            light.sun_light.iter().sum(),
            light.sky_light[0],
            light.sky_light[1],
            light.sky_light[2],
            light.horizon.iter().sum(),
            light.fade[0],
            light.fade[1],
            light.haze * 1e4,
        ];
        let (mut whole, mut still) = (self.last.is_none(), self.last.is_some());
        if let Some(last) = &self.last {
            let moved = ((now[0] - last[0]).powi(2) + (now[1] - last[1]).powi(2) + (now[2] - last[2]).powi(2)).sqrt();
            let changed = (3..14).any(|i| (now[i] - last[i]).abs() > 1e-3 * last[i].abs().max(1.0));
            whole = changed || moved > 30.0;
            // (The water's bob alone moves the eye under it a few hundredths of a foot a frame: let it gather to a tenth.)
            still = !changed && moved < 0.1;
        }
        if still && !self.behind {
            return true;
        }
        self.last = Some(now);
        let half = if whole {
            -1.0
        } else {
            self.half ^= 1;
            self.half as f32
        };
        self.behind = !whole && !still;
        let u = LandUniform {
            eye: [eye[0], -eye[2], 2.0 * level - eye[1], level],
            map: [self.reference_ft, 1.0 / 8192.0, self.top_ft, self.edged as u32 as f32],
            sun: [light.sun[0], light.sun[1], light.sun[2], 0.0],
            sun_light: [light.sun_light[0], light.sun_light[1], light.sun_light[2], 0.0],
            sky_light: [light.sky_light[0], light.sky_light[1], light.sky_light[2], 0.0],
            horizon: [light.horizon[0], light.horizon[1], light.horizon[2], 0.0],
            fade: [light.fade[0], light.fade[1], light.haze, light.fade[1]],
            half: [half, 0.0, 0.0, 0.0],
        };
        q.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&u));
        // Over what is there, which the half not worked out keeps.
        fn attach(view: &wgpu::TextureView, load: wgpu::LoadOp<wgpu::Color>) -> wgpu::RenderPassColorAttachment<'_> {
            wgpu::RenderPassColorAttachment { view, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load, store: wgpu::StoreOp::Store } }
        }
        {
            let load = if whole { wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT) } else { wgpu::LoadOp::Load };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("land in the water"),
                color_attachments: &[Some(attach(&self.level0, load))],
                timestamp_writes: timer.and_then(|t| t.begin(crate::timing::WATER)),
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.group, &[]);
            pass.draw(0..3, 0..1);
        }
        for (group, to) in &self.halves {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some("land halves"), color_attachments: &[Some(attach(to, wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)))], ..Default::default() });
            pass.set_pipeline(&self.half_pipeline);
            pass.set_bind_group(0, group, &[]);
            pass.draw(0..3, 0..1);
        }
        let _ = &self.map;
        true
    }
}
