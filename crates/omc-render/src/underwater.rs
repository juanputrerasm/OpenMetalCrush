//! What fills the water about the eye while it is under the level's water, with "Reflective water" (OpenMTM2
//! `src/render/underwater.js` `createUnderwater`; game/water.js `UNDERWATER_LOOK`): 4000 motes of silt in a box 56 ft
//! across about the eye and, by day, 90 shafts of the sun down through the waves in a square 110 ft across
//! (underwater.wgsl). Worked out on the graphics card about the eye that draws them; drawn only while the eye is under
//! the water. The lens takes the red out of the picture there (`under_amount`, the final pass's `post.texel.w`).

use bytemuck::{Pod, Zeroable};
use omc_rules::water::{sun_under_water, UNDERWATER_LOOK};
use wgpu::util::DeviceExt;

/// How much of the daylight on the water a mote sends back besides the water's own colour about it (`MOTE_PALE`).
const MOTE_PALE: f32 = 0.03;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
struct UnderUniform {
    at: [f32; 4],
    tone: [f32; 4],
    light: [f32; 4],
    way: [f32; 4],
    lens: [f32; 4],
}

pub struct Underwater {
    motes: wgpu::RenderPipeline,
    shafts: wgpu::RenderPipeline,
    mote_buf: wgpu::Buffer,
    shaft_buf: wgpu::Buffer,
    uniform: wgpu::Buffer,
    group: wgpu::BindGroup,
    clock: f64,
    shown: bool,
    shafts_shown: bool,
}

impl Underwater {
    pub fn new(d: &wgpu::Device, shaders: &mut crate::shader::Shaders, view_layout: &wgpu::BindGroupLayout, target: crate::water::Target) -> Result<Underwater, String> {
        let l = &UNDERWATER_LOOK;
        // Where each mote and shaft is, as Math.random gives them (a fixed sequence here).
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut random = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f32 / (1u64 << 53) as f32
        };
        let motes: Vec<f32> = (0..l.motes)
            .flat_map(|_| {
                let (x, y, z, w) = (random(), random(), random(), random());
                [x, y, z, (l.mote_ft[0] + (l.mote_ft[1] - l.mote_ft[0]) * (w as f64).powi(2)) as f32]
            })
            .collect();
        let shafts: Vec<f32> = (0..l.shafts)
            .flat_map(|_| {
                let (x, y, w, p) = (random(), random(), random(), random());
                [x, y, (l.shaft_ft[0] + (l.shaft_ft[1] - l.shaft_ft[0]) * w as f64) as f32, p]
            })
            .collect();
        let mote_buf = d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("motes"), contents: bytemuck::cast_slice(&motes), usage: wgpu::BufferUsages::VERTEX });
        let shaft_buf = d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("shafts"), contents: bytemuck::cast_slice(&shafts), usage: wgpu::BufferUsages::VERTEX });
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("underwater"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                count: None,
            }],
        });
        let uniform = d.create_buffer(&wgpu::BufferDescriptor { label: Some("underwater"), size: std::mem::size_of::<UnderUniform>() as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let group = d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("underwater"), layout: &layout, entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() }] });
        let module = shaders.module(d, crate::shader::UNDERWATER, &[])?;
        let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("underwater"), bind_group_layouts: &[Some(view_layout), Some(&layout)], immediate_size: 0 });
        let inst = [Some(wgpu::VertexBufferLayout { array_stride: 16, step_mode: wgpu::VertexStepMode::Instance, attributes: &wgpu::vertex_attr_array![0 => Float32x4] })];
        let make = |label: &str, vs: &str, fs: &str, blend: wgpu::BlendState| {
            d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pl),
                vertex: wgpu::VertexState { module: &module, entry_point: Some(vs), compilation_options: Default::default(), buffers: &inst },
                primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, cull_mode: None, ..Default::default() },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState { count: target.samples, ..Default::default() },
                fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some(fs), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format: target.format, blend: Some(blend), write_mask: wgpu::ColorWrites::ALL })] }),
                multiview_mask: None,
                cache: crate::pipeline_cache::get(d),
            })
        };
        let over = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha, operation: wgpu::BlendOperation::Add };
        let add = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add };
        let motes_p = make("motes", "vs_mote", "fs_mote", wgpu::BlendState { color: over, alpha: over });
        let shafts_p = make("shafts", "vs_shaft", "fs_shaft", wgpu::BlendState { color: add, alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add } });
        Ok(Underwater { motes: motes_p, shafts: shafts_p, mote_buf, shaft_buf, uniform, group, clock: 0.0, shown: false, shafts_shown: false })
    }

    /// Once a frame (`update`): `under` how far under the eye is (0 above), `level_ft` the water's level now, `fog` the
    /// water's colour as the eye sees it (linear), `daylight` the light on the water, `sun` its light coming into the
    /// water and `to_sun` the way to the sun, `view_height` the picture's height, `fov_deg` the camera's.
    #[allow(clippy::too_many_arguments)]
    pub fn frame(&mut self, q: &wgpu::Queue, dt: f64, under: f32, level_ft: f32, fog: [f32; 3], daylight: [f32; 3], sun: [f32; 3], to_sun: [f32; 3], view_height: f32, fov_deg: f32) {
        self.clock = (self.clock + dt) % 4096.0;
        self.shown = under > 0.0;
        if !self.shown {
            return;
        }
        let l = &UNDERWATER_LOOK;
        let tone = [0, 1, 2].map(|i| fog[i] * l.mote_bright as f32 + daylight[i] * MOTE_PALE);
        let way = sun_under_water([to_sun[0] as f64, to_sun[1] as f64, to_sun[2] as f64]);
        let k = l.shaft_share as f32 * (to_sun[1] * 4.0).clamp(0.0, 1.0);
        let light = sun.map(|c| c * k);
        self.shafts_shown = light.iter().sum::<f32>() > 1e-4;
        let u = UnderUniform {
            at: [level_ft, self.clock as f32, view_height, under.min(1.0)],
            tone: [tone[0], tone[1], tone[2], 0.0],
            light: [light[0], light[1], light[2], 0.0],
            way: [way[0] as f32, way[1] as f32, way[2] as f32, 0.0],
            lens: [1.0 / (fov_deg.to_radians() / 2.0).tan(), 0.0, 0.0, 0.0],
        };
        q.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&u));
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass, group0: &wgpu::BindGroup) -> (u32, u64) {
        if !self.shown {
            return (0, 0);
        }
        let l = &UNDERWATER_LOOK;
        pass.set_bind_group(0, group0, &[]);
        pass.set_bind_group(1, &self.group, &[]);
        pass.set_pipeline(&self.motes);
        pass.set_vertex_buffer(0, self.mote_buf.slice(..));
        pass.draw(0..4, 0..l.motes as u32);
        let mut calls = 1;
        if self.shafts_shown {
            pass.set_pipeline(&self.shafts);
            pass.set_vertex_buffer(0, self.shaft_buf.slice(..));
            pass.draw(0..4, 0..l.shafts as u32);
            calls += 1;
        }
        (calls, (l.motes * 2 + if self.shafts_shown { l.shafts * 2 } else { 0 }) as u64)
    }
}
