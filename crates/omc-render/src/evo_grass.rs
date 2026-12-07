//! 4x4 Evolution's grass drawn around the camera (OpenMTM2 `src/render/evo-grass.js` `createEvoGrass`,
//! `updateEvoGrass`; docs/EVO2_EXE_ANALYSIS.md 2.4). Which tufts the cells around the camera draw is omc-rules
//! `evo_grass`, worked out by the app only when the camera moves into another cell and handed here (`upload`); each
//! frame takes only the camera's axes and the trucks that press the grass (`frame`), so a frame uploads no tufts.
//!
//! The port draws a tuft as an instance of six vertices (evo_grass.wgsl turns the quad to the camera and presses it
//! under the trucks), where three.js wrote its four corners into a mesh: the same quads, a quarter of the memory. The
//! tufts are lit in the enhanced look (`lit`) by the sun and the sky as flat ground facing up, with the sun's shadows
//! falling on them; in the classic look by the level's painted shade map. They cast no shadow, as a ground's cover.

use bytemuck::{Pod, Zeroable};
use omc_rules::evo_grass::{Tuft, CELL_FT, PRESSERS};

/// A level's grass as the renderer takes it.
#[derive(Debug, Clone, Default)]
pub struct EvoGrassScene {
    /// The grass texture, a 2 x 2 sheet of slots: its size and RGBA8 sRGB, rows top first.
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    /// Cells each way around the camera (`GRASS_RADII`).
    pub radius: u32,
    /// The enhanced look: lit and shadowed (`look !== "classic"`).
    pub lit: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct TuftGpu {
    centre: [f32; 3],
    tuft: [f32; 2],
    look: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GrassUniform {
    right: [f32; 4],
    up: [f32; 4],
    far: [f32; 4],
    pressers: [[f32; 4]; PRESSERS],
}

const TUFT_ATTRS: [wgpu::VertexAttribute; 3] = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Float32x2];

pub struct EvoGrass {
    pipeline: wgpu::RenderPipeline,
    group: wgpu::BindGroup,
    uniform: wgpu::Buffer,
    tufts: wgpu::Buffer,
    capacity: usize,
    count: u32,
    far: f32,
    pub bytes: u64,
}

/// The texture's smaller copies, each a box filter of the one above (`generateMipmaps`).
fn mip_chain(rgba: &[u8], w: u32, h: u32) -> Vec<(u32, u32, Vec<u8>)> {
    let mut out = vec![(w, h, rgba.to_vec())];
    loop {
        let (pw, ph, src) = out.last().map(|l| (l.0, l.1, &l.2)).expect("the first level");
        if pw <= 1 && ph <= 1 {
            break;
        }
        let (nw, nh) = ((pw / 2).max(1), (ph / 2).max(1));
        let mut next = vec![0u8; (nw * nh * 4) as usize];
        for y in 0..nh {
            for x in 0..nw {
                for k in 0..4 {
                    let s: u32 = [(0, 0), (1, 0), (0, 1), (1, 1)].iter().map(|&(dx, dy)| src[((((y * 2 + dy).min(ph - 1)) * pw + (x * 2 + dx).min(pw - 1)) * 4 + k) as usize] as u32).sum();
                    next[((y * nw + x) * 4 + k) as usize] = (s / 4) as u8;
                }
            }
        }
        out.push((nw, nh, next));
    }
    out
}

impl EvoGrass {
    /// Its pipeline (evo_grass.wgsl, `GRASS_LIT` in the enhanced look), its texture and the tufts' buffer, made with the
    /// track.
    pub fn new(d: &wgpu::Device, q: &wgpu::Queue, shaders: &mut crate::shader::Shaders, view_layout: &wgpu::BindGroupLayout, target: crate::water::Target, defines: &[&'static str], scene: &EvoGrassScene) -> Result<EvoGrass, String> {
        let defs: Vec<&'static str> = defines.iter().copied().filter(|d| matches!(*d, "NATURAL_LIGHT" | "VOLUMETRIC" | "RT_SHADOWS")).chain(scene.lit.then_some("GRASS_LIT")).collect();
        let module = shaders.module(d, crate::shader::EVO_GRASS, &defs)?;
        if scene.width == 0 || scene.height == 0 || scene.rgba.len() < (scene.width * scene.height * 4) as usize {
            return Err("the grass texture is empty".into());
        }
        let mips = mip_chain(&scene.rgba, scene.width, scene.height);
        let texture = d.create_texture(&wgpu::TextureDescriptor {
            label: Some("evo grass"),
            size: wgpu::Extent3d { width: scene.width, height: scene.height, depth_or_array_layers: 1 },
            mip_level_count: mips.len() as u32,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let mut bytes = 0u64;
        for (level, (w, h, data)) in mips.iter().enumerate() {
            q.write_texture(
                wgpu::TexelCopyTextureInfo { texture: &texture, mip_level: level as u32, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                data,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(*h) },
                wgpu::Extent3d { width: *w, height: *h, depth_or_array_layers: 1 },
            );
            bytes += data.len() as u64;
        }
        let sampler = d.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("evo grass"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let capacity = omc_rules::evo_grass::capacity(scene.radius).max(1);
        let tufts = d.create_buffer(&wgpu::BufferDescriptor { label: Some("evo grass tufts"), size: (capacity * std::mem::size_of::<TuftGpu>()) as u64, usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let uniform = d.create_buffer(&wgpu::BufferDescriptor { label: Some("evo grass"), size: std::mem::size_of::<GrassUniform>() as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("evo grass"),
            entries: &[
                wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 1, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
                wgpu::BindGroupLayoutEntry { binding: 2, visibility: wgpu::ShaderStages::VERTEX, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }, count: None },
            ],
        });
        let view = texture.create_view(&Default::default());
        let group = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("evo grass"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&sampler) },
                wgpu::BindGroupEntry { binding: 2, resource: uniform.as_entire_binding() },
            ],
        });
        let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("evo grass"), bind_group_layouts: &[Some(view_layout), Some(&layout)], immediate_size: 0 });
        let vb = [Some(wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<TuftGpu>() as u64, step_mode: wgpu::VertexStepMode::Instance, attributes: &TUFT_ATTRS })];
        let pipeline = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("evo grass"),
            layout: Some(&pl),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs_main"), compilation_options: Default::default(), buffers: &vb },
            // `side: THREE.DoubleSide`.
            primitive: wgpu::PrimitiveState { cull_mode: None, ..Default::default() },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState { count: target.samples, ..Default::default() },
            fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some("fs_main"), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format: target.format, blend: None, write_mask: wgpu::ColorWrites::ALL })] }),
            multiview_mask: None,
            cache: crate::pipeline_cache::get(d),
        });
        bytes += (capacity * std::mem::size_of::<TuftGpu>() + std::mem::size_of::<GrassUniform>()) as u64;
        Ok(EvoGrass { pipeline, group, uniform, tufts, capacity, count: 0, far: (scene.radius as f64 * CELL_FT) as f32, bytes })
    }

    /// The tufts of the cells around the camera (`refill`), game feet: written only when the camera has moved into
    /// another cell.
    pub fn upload(&mut self, q: &wgpu::Queue, tufts: &[Tuft]) {
        let gpu: Vec<TuftGpu> = tufts
            .iter()
            .take(self.capacity)
            .map(|t| TuftGpu { centre: [t.pos[0], t.pos[1], -t.pos[2]], tuft: [t.size, t.drop], look: [t.shade, t.slot as f32] })
            .collect();
        if !gpu.is_empty() {
            q.write_buffer(&self.tufts, 0, bytemuck::cast_slice(&gpu));
        }
        self.count = gpu.len() as u32;
    }

    /// Once a frame: the camera's right and up (scene axes) and each truck pressing the grass, game x, z and reach.
    pub fn frame(&self, q: &wgpu::Queue, right: [f32; 3], up: [f32; 3], pressers: &[[f64; 3]]) {
        let mut u = GrassUniform { right: [right[0], right[1], right[2], 0.0], up: [up[0], up[1], up[2], 0.0], far: [self.far, 0.0, 0.0, 0.0], pressers: [[0.0; 4]; PRESSERS] };
        for (o, p) in u.pressers.iter_mut().zip(pressers) {
            // The scene mirrors z.
            *o = [p[0] as f32, -p[1] as f32, p[2] as f32, 0.0];
        }
        q.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&u));
    }

    /// The tufts, in the world's pass after the forest. `group0` the view's group.
    pub fn draw(&self, pass: &mut wgpu::RenderPass, group0: &wgpu::BindGroup) -> (u32, u64) {
        if self.count == 0 {
            return (0, 0);
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, group0, &[]);
        pass.set_bind_group(1, &self.group, &[]);
        pass.set_vertex_buffer(0, self.tufts.slice(..));
        pass.draw(0..6, 0..self.count);
        (1, self.count as u64 * 2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_smaller_copies_go_down_to_one_texel() {
        let mips = mip_chain(&[255u8; 4 * 2 * 4], 4, 2);
        assert_eq!(mips.iter().map(|m| (m.0, m.1)).collect::<Vec<_>>(), vec![(4, 2), (2, 1), (1, 1)]);
        assert!(mips[2].2.iter().all(|&v| v == 255));
    }
}
