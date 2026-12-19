//! The 2D layer: textured, tinted quads in window pixels, for the game's bitmap menus (the skin art, the bitmap
//! fonts' glyphs, flat panels). It stands where OpenMTM2's menu screens are the page's own `<img>`, `<canvas>` and CSS
//! boxes (`src/ui/frame.js`, `src/render/bitmap-text.js`): the UI (`omc-ui`) says what to draw as plain data, this
//! draws it. A font sheet comes as a white image whose alpha is its mask, tinted by the quad's colour.
//!
//! `under` is drawn first, then the world (when a track or a truck preview is loaded) inside `world_viewport`, then
//! `over`, then the HUD and the egui panels: a menu draws its backdrop under a truck preview and its widgets over it,
//! and Options opens over the menu.

use std::collections::HashMap;
use std::sync::Arc;

/// An image the layer may draw: `id` names it for as long as it is the same picture; RGBA8, sRGB, rows top first.
#[derive(Clone)]
pub struct SpriteImage {
    pub id: u64,
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<Vec<u8>>,
}

/// The image of a flat colour: no texture, the quad's colour alone.
pub const SOLID: u64 = 0;

/// One quad: `src` the part of the image in its pixels `[x, y, w, h]`, `dst` where it goes in window pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sprite {
    pub image: u64,
    pub src: [f32; 4],
    pub dst: [f32; 4],
    /// sRGB tint and opacity.
    pub color: [u8; 4],
    /// Filtered when scaled (the art); off, each texel a block (the bitmap fonts).
    pub smooth: bool,
    /// Turn the sampled image a quarter turn counterclockwise inside dst.
    pub rotate_ccw: bool,
    /// Drawn only inside this window rectangle `[x, y, w, h]` (a list's rows).
    pub clip: Option<[f32; 4]>,
}

impl Sprite {
    pub fn solid(dst: [f32; 4], color: [u8; 4]) -> Sprite {
        Sprite { rotate_ccw: false, image: SOLID, src: [0.0, 0.0, 1.0, 1.0], dst, color, smooth: false, clip: None }
    }
}

/// A frame's 2D layer.
#[derive(Clone, Default)]
pub struct Layer2d {
    /// Every image the sprites name (cheap: shared). Images the renderer holds that are not here are let go.
    pub images: Vec<SpriteImage>,
    pub under: Vec<Sprite>,
    pub over: Vec<Sprite>,
    /// Where the world is drawn, window pixels `[x, y, w, h]`; `None` the whole window.
    pub world_viewport: Option<[f32; 4]>,
    /// The colour behind everything when `under` leaves the window uncovered (sRGB).
    pub clear: [u8; 3],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Vertex {
    pos: [f32; 2],
    uv: [f32; 2],
    color: [f32; 4],
}

const SHADER: &str = r#"
struct Screen { size: vec2<f32>, srgb: f32, pad: f32 };
@group(0) @binding(0) var<uniform> screen: Screen;
@group(1) @binding(0) var art: texture_2d<f32>;
@group(2) @binding(0) var pick: sampler;

struct Out { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32>, @location(1) color: vec4<f32> };

fn to_linear(c: vec3<f32>) -> vec3<f32> {
    return select(pow((c + 0.055) / 1.055, vec3<f32>(2.4)), c / 12.92, c <= vec3<f32>(0.04045));
}

@vertex fn vs(@location(0) pos: vec2<f32>, @location(1) uv: vec2<f32>, @location(2) color: vec4<f32>) -> Out {
    var o: Out;
    o.pos = vec4<f32>(pos.x / screen.size.x * 2.0 - 1.0, 1.0 - pos.y / screen.size.y * 2.0, 0.0, 1.0);
    o.uv = uv;
    var c = color.rgb;
    if (screen.srgb > 0.5) { c = to_linear(c); }
    o.color = vec4<f32>(c, color.a);
    return o;
}

@fragment fn fs(i: Out) -> @location(0) vec4<f32> {
    return textureSample(art, pick, i.uv) * i.color;
}
"#;

struct Held {
    size: [u32; 2],
    group: wgpu::BindGroup,
    bytes: u64,
}

pub(crate) struct SpritePass {
    pipeline: wgpu::RenderPipeline,
    screen: wgpu::Buffer,
    screen_group: wgpu::BindGroup,
    art_layout: wgpu::BindGroupLayout,
    samplers: [wgpu::BindGroup; 2],
    textures: HashMap<u64, Held>,
    vertices: Option<(wgpu::Buffer, u64)>,
    srgb: bool,
}

/// The draws of one list: a run of quads with one image, one filter and one clip.
pub(crate) struct Batch {
    image: u64,
    smooth: bool,
    clip: Option<[u32; 4]>,
    first: u32,
    count: u32,
}

impl SpritePass {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> SpritePass {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("sprites"), source: wgpu::ShaderSource::Wgsl(SHADER.into()) });
        let screen_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sprites screen"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                count: None,
            }],
        });
        let art_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sprites art"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                count: None,
            }],
        });
        let sampler_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sprites sampler"),
            entries: &[wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("sprites"),
            bind_group_layouts: &[Some(&screen_layout), Some(&art_layout), Some(&sampler_layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("sprites"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x4],
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format, blend: Some(wgpu::BlendState::ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: crate::pipeline_cache::get(device),
        });
        let screen = device.create_buffer(&wgpu::BufferDescriptor { label: Some("sprites screen"), size: 16, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let screen_group = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("sprites screen"), layout: &screen_layout, entries: &[wgpu::BindGroupEntry { binding: 0, resource: screen.as_entire_binding() }] });
        let sampler = |filter: wgpu::FilterMode| {
            let s = device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("sprites"),
                address_mode_u: wgpu::AddressMode::ClampToEdge,
                address_mode_v: wgpu::AddressMode::ClampToEdge,
                mag_filter: filter,
                min_filter: filter,
                ..Default::default()
            });
            device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("sprites sampler"), layout: &sampler_layout, entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::Sampler(&s) }] })
        };
        SpritePass { pipeline, screen, screen_group, art_layout, samplers: [sampler(wgpu::FilterMode::Nearest), sampler(wgpu::FilterMode::Linear)], textures: HashMap::new(), vertices: None, srgb: format.is_srgb() }
    }

    fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, id: u64, w: u32, h: u32, rgba: &[u8]) {
        let (w, h) = (w.max(1), h.max(1));
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("sprite"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let need = (w * h * 4) as usize;
        let data: std::borrow::Cow<[u8]> = if rgba.len() >= need { rgba[..need].into() } else { vec![255; need].into() };
        queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            &data,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("sprite"), layout: &self.art_layout, entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) }] });
        self.textures.insert(id, Held { size: [w, h], group, bytes: need as u64 });
    }

    /// The bytes the layer's images hold on the GPU.
    pub fn gpu_bytes(&self) -> u64 {
        self.textures.values().map(|t| t.bytes).sum()
    }

    /// Uploads the layer's new images, lets go of those it no longer names, and writes its quads; the two lists'
    /// batches.
    pub fn prepare(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, layer: &Layer2d, size: [u32; 2]) -> (Vec<Batch>, Vec<Batch>) {
        if !self.textures.contains_key(&SOLID) {
            self.upload(device, queue, SOLID, 1, 1, &[255; 4]);
        }
        let keep: std::collections::HashSet<u64> = layer.images.iter().map(|i| i.id).chain([SOLID]).collect();
        self.textures.retain(|id, _| keep.contains(id));
        for img in &layer.images {
            if !self.textures.contains_key(&img.id) {
                self.upload(device, queue, img.id, img.width, img.height, &img.rgba);
            }
        }
        queue.write_buffer(&self.screen, 0, bytemuck::cast_slice(&[size[0] as f32, size[1] as f32, if self.srgb { 1.0 } else { 0.0 }, 0.0]));
        let mut verts: Vec<Vertex> = Vec::with_capacity((layer.under.len() + layer.over.len()) * 6);
        let batches = |list: &[Sprite], verts: &mut Vec<Vertex>| -> Vec<Batch> {
            let mut out: Vec<Batch> = Vec::new();
            for s in list {
                let Some(t) = self.textures.get(&s.image).or_else(|| self.textures.get(&SOLID)) else { continue };
                let image = if self.textures.contains_key(&s.image) { s.image } else { SOLID };
                let clip = s.clip.and_then(|c| clip_rect(c, size));
                if s.clip.is_some() && clip.is_none() {
                    continue;
                }
                let [tw, th] = t.size.map(|v| v as f32);
                let (u0, v0, u1, v1) = if image == SOLID { (0.0, 0.0, 1.0, 1.0) } else { (s.src[0] / tw, s.src[1] / th, (s.src[0] + s.src[2]) / tw, (s.src[1] + s.src[3]) / th) };
                let [x, y, w, h] = s.dst;
                let c = s.color.map(|v| v as f32 / 255.0);
                let v = |px: f32, py: f32, u: f32, vv: f32| Vertex { pos: [px, py], uv: [u, vv], color: c };
                let first = verts.len() as u32;
                let [tl, tr, br, bl] = if s.rotate_ccw {
                    [v(x, y, u1, v0), v(x + w, y, u1, v1), v(x + w, y + h, u0, v1), v(x, y + h, u0, v0)]
                } else {
                    [v(x, y, u0, v0), v(x + w, y, u1, v0), v(x + w, y + h, u1, v1), v(x, y + h, u0, v1)]
                };
                verts.extend([tl, tr, br, tl, br, bl]);
                match out.last_mut() {
                    Some(b) if b.image == image && b.smooth == s.smooth && b.clip == clip && b.first + b.count == first => b.count += 6,
                    _ => out.push(Batch { image, smooth: s.smooth, clip, first, count: 6 }),
                }
            }
            out
        };
        let under = batches(&layer.under, &mut verts);
        let over = batches(&layer.over, &mut verts);
        if !verts.is_empty() {
            let bytes: &[u8] = bytemuck::cast_slice(&verts);
            let need = bytes.len() as u64;
            if self.vertices.as_ref().is_none_or(|(_, cap)| *cap < need) {
                let cap = need.next_power_of_two().max(4096);
                self.vertices = Some((device.create_buffer(&wgpu::BufferDescriptor { label: Some("sprites"), size: cap, usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false }), cap));
            }
            if let Some((b, _)) = &self.vertices {
                queue.write_buffer(b, 0, bytes);
            }
        }
        (under, over)
    }

    /// Draws one list's batches into a pass over the whole target.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, batches: &[Batch], size: [u32; 2]) -> u32 {
        let Some((vb, _)) = &self.vertices else { return 0 };
        if batches.is_empty() {
            return 0;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.screen_group, &[]);
        pass.set_vertex_buffer(0, vb.slice(..));
        for b in batches {
            let Some(t) = self.textures.get(&b.image) else { continue };
            let [x, y, w, h] = b.clip.unwrap_or([0, 0, size[0], size[1]]);
            pass.set_scissor_rect(x, y, w, h);
            pass.set_bind_group(1, &t.group, &[]);
            pass.set_bind_group(2, &self.samplers[b.smooth as usize], &[]);
            pass.draw(b.first..b.first + b.count, 0..1);
        }
        pass.set_scissor_rect(0, 0, size[0], size[1]);
        batches.len() as u32
    }
}

/// A clip rectangle in whole pixels, held inside the target; `None` when nothing of it is on it.
pub(crate) fn clip_rect(c: [f32; 4], size: [u32; 2]) -> Option<[u32; 4]> {
    let x0 = c[0].max(0.0).floor() as u32;
    let y0 = c[1].max(0.0).floor() as u32;
    let x1 = ((c[0] + c[2]).ceil().max(0.0) as u32).min(size[0]);
    let y1 = ((c[1] + c[3]).ceil().max(0.0) as u32).min(size[1]);
    (x1 > x0 && y1 > y0).then(|| [x0, y0, x1 - x0, y1 - y0])
}

#[cfg(test)]
mod tests {
    #[test]
    fn clips_stay_on_the_target() {
        assert_eq!(super::clip_rect([-5.0, 10.0, 20.0, 5.5], [100, 100]), Some([0, 10, 15, 6]));
        assert_eq!(super::clip_rect([120.0, 0.0, 10.0, 10.0], [100, 100]), None);
    }
}
