//! The video quad: a Smacker frame drawn over the whole window with the picture's shape kept, black around it, as
//! OpenMTM2's `src/ui/video-player.js` draws each frame to a canvas that fills the window. The app decodes (OpenPhotex's
//! Smacker reader) and hands each frame here as palette indices and the palette; nothing else is drawn meanwhile.

/// A frame of video: `pixels` one palette index a pixel, `width * height`, row by row; `palette` 256 RGB triples;
/// `tall` 2 when the lines are doubled (or interlaced) when shown.
pub struct VideoFrame<'a> {
    pub width: u32,
    pub height: u32,
    pub tall: u32,
    pub pixels: &'a [u8],
    pub palette: &'a [u8],
}

const SHADER: &str = r#"
struct Fit { scale: vec2<f32>, pad: vec2<f32> };
@group(0) @binding(0) var<uniform> fit: Fit;
@group(0) @binding(1) var picture: texture_2d<f32>;
@group(0) @binding(2) var pick: sampler;

struct Out { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> };

@vertex fn vs(@builtin(vertex_index) i: u32) -> Out {
    let corner = vec2<f32>(f32(i & 1u), f32(i >> 1u));
    var o: Out;
    o.pos = vec4<f32>((corner.x * 2.0 - 1.0) * fit.scale.x, (1.0 - corner.y * 2.0) * fit.scale.y, 0.0, 1.0);
    o.uv = corner;
    return o;
}

@fragment fn fs(o: Out) -> @location(0) vec4<f32> {
    return vec4<f32>(textureSample(picture, pick, o.uv).rgb, 1.0);
}
"#;

/// The quad's pipeline and its picture on the GPU, kept while a video plays.
pub struct VideoPass {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    fit: wgpu::Buffer,
    picture: Option<(u32, u32, wgpu::Texture, wgpu::BindGroup)>,
    rgba: Vec<u8>,
}

impl VideoPass {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> VideoPass {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("video"), source: wgpu::ShaderSource::Wgsl(SHADER.into()) });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("video"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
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
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("video"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("video"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            }),
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, ..Default::default() },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: crate::pipeline_cache::get(device),
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("video"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let fit = device.create_buffer(&wgpu::BufferDescriptor { label: Some("video fit"), size: 16, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        VideoPass { pipeline, layout, sampler, fit, picture: None, rgba: Vec::new() }
    }

    /// The frame into the picture: each index through the palette, each line `tall` times.
    pub fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, f: &VideoFrame) {
        let (w, h) = (f.width.max(1), (f.height * f.tall.max(1)).max(1));
        if !self.picture.as_ref().is_some_and(|p| p.0 == w && p.1 == h) {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("video"),
                size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("video"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: self.fit.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&view) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                ],
            });
            self.picture = Some((w, h, texture, bind));
        }
        let tall = f.tall.max(1) as usize;
        let width = f.width as usize;
        self.rgba.resize(w as usize * h as usize * 4, 0);
        for y in 0..f.height as usize {
            let row = &f.pixels[(y * width).min(f.pixels.len())..((y + 1) * width).min(f.pixels.len())];
            for copy in 0..tall {
                let o = (y * tall + copy) * width * 4;
                for (x, &p) in row.iter().enumerate() {
                    let c = p as usize * 3;
                    let px = &mut self.rgba[o + x * 4..o + x * 4 + 4];
                    px[0] = f.palette.get(c).copied().unwrap_or(0);
                    px[1] = f.palette.get(c + 1).copied().unwrap_or(0);
                    px[2] = f.palette.get(c + 2).copied().unwrap_or(0);
                    px[3] = 255;
                }
            }
        }
        let (_, _, texture, _) = self.picture.as_ref().expect("made");
        queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            &self.rgba,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
    }

    /// The picture drawn into `target` (`size` in pixels), letterboxed in black.
    pub fn draw(&self, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, size: (u32, u32)) {
        let mut scale = [1.0f32, 1.0];
        if let Some((w, h, _, _)) = &self.picture {
            let window = size.0.max(1) as f32 / size.1.max(1) as f32;
            let picture = *w as f32 / *h as f32;
            if window > picture {
                scale[0] = picture / window;
            } else {
                scale[1] = window / picture;
            }
        }
        queue.write_buffer(&self.fit, 0, bytemuck::cast_slice(&[scale[0], scale[1], 0.0, 0.0]));
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("video"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        if let Some((_, _, _, bind)) = &self.picture {
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, bind, &[]);
            pass.draw(0..4, 0..1);
        }
    }
}
