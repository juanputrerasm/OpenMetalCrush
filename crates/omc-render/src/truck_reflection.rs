//! MTM2's truck reflections, "MTM2 Classic truck reflections" in Options, Advanced (OpenMTM2 `src/render/truck-reflection.js`;
//! VISUALS.md "MTM2's reflections"): each truck body drawn again over itself in CLOUDENV (`ART\CLOUDENV.RAW`, the sky's
//! sixteen colours in Rain, Dusk and Night: omc-assets `effects_art::truck_env_map`), translucent at 128 of 255, the
//! texel from the view. None in Foggy, Dense Fog and Pitch Black, and none in the game's water mirror.

/// The weathers in which the game draws no truck reflection (`NO_TRUCK_REFLECTION`).
const NO_TRUCK_REFLECTION: [i32; 3] = [2, 3, 8];

/// Whether `weather`, by either of its halves, is one of them.
pub fn no_truck_reflection(weather: i32) -> bool {
    use omc_rules::weather::{dark_of, plain_weather};
    NO_TRUCK_REFLECTION.contains(&plain_weather(weather)) || NO_TRUCK_REFLECTION.contains(&dark_of(weather))
}

pub struct TruckReflection {
    pipeline: wgpu::RenderPipeline,
    group: wgpu::BindGroup,
}

impl TruckReflection {
    /// `env` the CLOUDENV picture for the race's weather (`side` square, RGBA8 sRGB); `view_layout` the world's group 0.
    pub fn new(d: &wgpu::Device, q: &wgpu::Queue, shaders: &mut crate::shader::Shaders, env: &(u32, Vec<u8>), view_layout: &wgpu::BindGroupLayout, target: crate::water::Target, defines: &[&'static str]) -> Result<TruckReflection, String> {
        let (side, px) = env;
        let mips = 32 - side.leading_zeros();
        let tex = d.create_texture(&wgpu::TextureDescriptor {
            label: Some("cloudenv"),
            size: wgpu::Extent3d { width: *side, height: *side, depth_or_array_layers: 1 },
            mip_level_count: mips,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let (mut level, mut s) = (px.clone(), *side);
        for mip in 0..mips {
            q.write_texture(
                wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: mip, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                &level,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(s * 4), rows_per_image: Some(s) },
                wgpu::Extent3d { width: s, height: s, depth_or_array_layers: 1 },
            );
            if s > 1 {
                level = crate::water_surface::halve(&level, s);
                s /= 2;
            }
        }
        let sampler = d.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("cloudenv"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let fs = wgpu::ShaderStages::FRAGMENT;
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("truck reflection"),
            entries: &[
                wgpu::BindGroupLayoutEntry { binding: 0, visibility: fs, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 1, visibility: fs, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ],
        });
        let view = tex.create_view(&Default::default());
        let group = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("truck reflection"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&sampler) }],
        });
        let module = shaders.module(d, crate::shader::TRUCK_REFLECTION, defines)?;
        let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("truck reflection"), bind_group_layouts: &[Some(view_layout), Some(&layout)], immediate_size: 0 });
        let vb = crate::renderer::world_vertex_layout();
        let screen = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::OneMinusSrc, operation: wgpu::BlendOperation::Add };
        let pipeline = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("truck reflection"),
            layout: Some(&pl),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs_main"), compilation_options: Default::default(), buffers: &[Some(vb)] },
            primitive: wgpu::PrimitiveState { cull_mode: Some(wgpu::Face::Back), ..Default::default() },
            // Drawn a little toward the eye over the body (`polygonOffset` -1, -1), not writing depth.
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: wgpu::DepthBiasState { constant: -1, slope_scale: -1.0, clamp: 0.0 },
            }),
            multisample: wgpu::MultisampleState { count: target.samples, ..Default::default() },
            fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some("fs_main"), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format: target.format, blend: Some(wgpu::BlendState { color: screen, alpha: screen }), write_mask: wgpu::ColorWrites::ALL })] }),
            multiview_mask: None,
            cache: crate::pipeline_cache::get(d),
        });
        Ok(TruckReflection { pipeline, group })
    }

    /// Readies the pass for the bodies' draws (`dress`), which the caller then issues with its own buffers.
    pub fn begin(&self, pass: &mut wgpu::RenderPass, group0: &wgpu::BindGroup) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, group0, &[]);
        pass.set_bind_group(1, &self.group, &[]);
    }
}
