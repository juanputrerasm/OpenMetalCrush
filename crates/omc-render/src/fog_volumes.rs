//! Community Patch 4's fog volumes (OpenMTM2 `src/render/fog-volumes.js` `createFogVolumes`; docs/CP4_EXE_ANALYSIS.md
//! 4, 15.11; VISUALS.md "Fog volumes"): a track's type 14 boxes and the waterfalls' mist (omc-rules `fog_volumes`),
//! each a box of fog. Each frame the nearest 16 the weather allows are drawn (`fogVolumesShown`) at the copy of the
//! world nearest the eye, see-through, after what is seen through; fog_volumes.wgsl sums the fog along each line of
//! sight. OpenMTM2's stand-in for the renderer DLL's scene depth: outside a box its faces toward the eye are drawn with
//! the depth test, inside it its far faces over everything, and the line ends at the ground under the box (its map).

use bytemuck::{Pod, Zeroable};
use omc_rules::fog_volumes::{fog_drift_phase, fog_noise_volume, fog_volume_light, fog_volumes_shown, FogVolume, FOG_GROUND_SIDE, FOG_NOISE_SIDE, FOG_VOLUMES_DRAWN};
use wgpu::util::DeviceExt;

/// Ground maps a row of the atlas.
const GROUND_PER_ROW: usize = 8;
const SLOT: u64 = 256;

/// A track's fog volumes as the renderer takes them.
#[derive(Debug, Clone, Default)]
pub struct FogVolumesScene {
    pub volumes: Vec<FogVolume>,
    /// The world repeats every `world_ft` (false: a level drawn once).
    pub wraps: bool,
    pub world_ft: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
struct VolumeUniform {
    centre: [f32; 4],
    half: [f32; 4],
    color: [f32; 4],
    turn: [f32; 4],
    shape: [f32; 4],
    soft: [f32; 4],
    wisp: [f32; 4],
    ground_tile: [f32; 4],
}

pub struct FogVolumes {
    /// From outside a box (its near faces, depth tested) and from inside (its far faces, over everything).
    outside: wgpu::RenderPipeline,
    inside: wgpu::RenderPipeline,
    cube: wgpu::Buffer,
    uniform: wgpu::Buffer,
    group: wgpu::BindGroup,
    volumes: Vec<FogVolume>,
    /// Each volume's tile in the ground maps' atlas.
    tiles: Vec<Option<[f32; 4]>>,
    /// This frame's: the uniform slot drawn and whether the eye is inside.
    shown: Vec<bool>,
    wraps: bool,
    world_ft: f64,
    seconds: f64,
    last_time: Option<f64>,
    pub bytes: u64,
}

/// The unit box, 36 vertices wound outward (counter-clockwise seen from outside).
fn cube() -> Vec<f32> {
    let mut out = Vec::with_capacity(36 * 3);
    for axis in 0..3 {
        for sign in [-1.0f32, 1.0] {
            let mut n = [0.0f32; 3];
            n[axis] = sign;
            // u x v = n.
            let (mut u, mut v) = ([0.0f32; 3], [0.0f32; 3]);
            u[(axis + 1) % 3] = 1.0;
            v[(axis + 2) % 3] = 1.0;
            if sign < 0.0 {
                std::mem::swap(&mut u, &mut v);
            }
            let at = |a: f32, b: f32| [n[0] + a * u[0] + b * v[0], n[1] + a * u[1] + b * v[1], n[2] + a * u[2] + b * v[2]];
            for (a, b) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                out.extend_from_slice(&at(a, b));
            }
        }
    }
    out
}

impl FogVolumes {
    /// The volumes of `scene`, None for a track without any; `target` the race's picture.
    pub fn new(d: &wgpu::Device, q: &wgpu::Queue, shaders: &mut crate::shader::Shaders, scene: &FogVolumesScene, view_layout: &wgpu::BindGroupLayout, target: crate::water::Target, defines: &[&'static str]) -> Result<Option<FogVolumes>, String> {
        if scene.volumes.is_empty() {
            return Ok(None);
        }
        let mut bytes = 0u64;
        // The wisps' noise (`noiseMap`): 64 cubed bytes that tile.
        let side = FOG_NOISE_SIDE as u32;
        let noise = d.create_texture_with_data(
            q,
            &wgpu::TextureDescriptor {
                label: Some("fog volumes noise"),
                size: wgpu::Extent3d { width: side, height: side, depth_or_array_layers: side },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D3,
                format: wgpu::TextureFormat::R8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            fog_noise_volume(),
        );
        bytes += (side * side * side) as u64;
        // The volumes' ground maps in one texture, 8 a row (`groundAtlas`).
        let gs = FOG_GROUND_SIDE;
        let rows = scene.volumes.len().div_ceil(GROUND_PER_ROW).max(1);
        let (width, height) = (gs * GROUND_PER_ROW, gs * rows);
        let mut data = vec![0u8; width * height];
        let mut tiles = Vec::with_capacity(scene.volumes.len());
        for (n, v) in scene.volumes.iter().enumerate() {
            match v.ground.as_ref().filter(|g| g.len() == gs * gs) {
                Some(g) => {
                    let (ox, oy) = ((n % GROUND_PER_ROW) * gs, (n / GROUND_PER_ROW) * gs);
                    for j in 0..gs {
                        data[(oy + j) * width + ox..(oy + j) * width + ox + gs].copy_from_slice(&g[j * gs..(j + 1) * gs]);
                    }
                    tiles.push(Some([ox as f32 / width as f32, oy as f32 / height as f32, gs as f32 / width as f32, gs as f32 / height as f32]));
                }
                None => tiles.push(None),
            }
        }
        let ground = d.create_texture_with_data(
            q,
            &wgpu::TextureDescriptor {
                label: Some("fog volumes ground"),
                size: wgpu::Extent3d { width: width as u32, height: height as u32, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::R8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &data,
        );
        bytes += data.len() as u64;
        let linear = |mode: wgpu::AddressMode| {
            d.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("fog volumes"),
                address_mode_u: mode,
                address_mode_v: mode,
                address_mode_w: mode,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            })
        };
        let (repeat, clamp) = (linear(wgpu::AddressMode::Repeat), linear(wgpu::AddressMode::ClampToEdge));
        let fs = wgpu::ShaderStages::FRAGMENT;
        let tex = |binding: u32, dim: wgpu::TextureViewDimension| wgpu::BindGroupLayoutEntry { binding, visibility: fs, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: dim, multisampled: false }, count: None };
        let samp = |binding: u32| wgpu::BindGroupLayoutEntry { binding, visibility: fs, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None };
        let size = std::num::NonZeroU64::new(std::mem::size_of::<VolumeUniform>() as u64);
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fog volumes"),
            entries: &[
                wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::VERTEX | fs, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: true, min_binding_size: size }, count: None },
                tex(1, wgpu::TextureViewDimension::D3),
                samp(2),
                tex(3, wgpu::TextureViewDimension::D2),
                samp(4),
            ],
        });
        let uniform = d.create_buffer(&wgpu::BufferDescriptor { label: Some("fog volumes"), size: SLOT * FOG_VOLUMES_DRAWN as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let (noise_view, ground_view) = (noise.create_view(&Default::default()), ground.create_view(&Default::default()));
        let group = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fog volumes"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &uniform, offset: 0, size }) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&noise_view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&repeat) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&ground_view) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::Sampler(&clamp) },
            ],
        });
        let module = shaders.module(d, crate::shader::FOG_VOLUMES, defines)?;
        let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("fog volumes"), bind_group_layouts: &[Some(view_layout), Some(&layout)], immediate_size: 0 });
        let pipeline = |inside: bool| {
            d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("fog volumes"),
                layout: Some(&pl),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout { array_stride: 12, step_mode: wgpu::VertexStepMode::Vertex, attributes: &wgpu::vertex_attr_array![0 => Float32x3] })],
                },
                // Outside: the faces toward the eye (FrontSide), depth tested; inside: the far faces (BackSide), over everything.
                primitive: wgpu::PrimitiveState { front_face: wgpu::FrontFace::Ccw, cull_mode: Some(if inside { wgpu::Face::Front } else { wgpu::Face::Back }), ..Default::default() },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(if inside { wgpu::CompareFunction::Always } else { wgpu::CompareFunction::LessEqual }),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState { count: target.samples, ..Default::default() },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("fs_main"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format: target.format, blend: Some(wgpu::BlendState::ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview_mask: None,
                cache: crate::pipeline_cache::get(d),
            })
        };
        let cube = d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("fog volumes"), contents: bytemuck::cast_slice(&cube()), usage: wgpu::BufferUsages::VERTEX });
        Ok(Some(FogVolumes {
            outside: pipeline(false),
            inside: pipeline(true),
            cube,
            uniform,
            group,
            volumes: scene.volumes.clone(),
            tiles,
            shown: Vec::new(),
            wraps: scene.wraps,
            world_ft: if scene.world_ft > 0.0 { scene.world_ft } else { 8192.0 },
            seconds: 0.0,
            last_time: None,
            bytes,
        }))
    }

    /// Once a frame (`update`): `eye` game feet, `time_s` the race's clock (the wisps drift with it), the weather and
    /// the world's reach.
    pub fn frame(&mut self, q: &wgpu::Queue, eye: [f64; 3], time_s: f64, weather: i32, draw_distance_ft: f64) {
        let dt = self.last_time.map_or(0.0, |t| (time_s - t).clamp(0.0, 0.1));
        self.last_time = Some(time_s);
        self.seconds = (self.seconds + dt) % 86400.0;
        let (gx, gz) = (eye[0], eye[2]);
        let shown = fog_volumes_shown(&self.volumes, [gx, gz], weather, draw_distance_ft, self.world_ft);
        let light = fog_volume_light(weather);
        self.shown.clear();
        if shown.is_empty() {
            return;
        }
        let mut out = vec![0u8; SLOT as usize * shown.len()];
        for (i, pick) in shown.iter().enumerate() {
            let v = &self.volumes[pick.index];
            // At the copy of the world nearest the eye.
            let (x, z) = if self.wraps { (gx + pick.dx, gz + pick.dz) } else { (v.centre[0], v.centre[2]) };
            let (c, s) = ((-v.heading).cos(), (-v.heading).sin());
            // Inside the box its far faces are drawn, over everything; outside, its near ones.
            let (ex, ey, ez) = (eye[0] - x, eye[1] - v.centre[1], -eye[2] + z);
            let (lx, lz) = (c * ex - s * ez, s * ex + c * ez);
            let inside = lx.abs() < v.half[0] && ey.abs() < v.half[1] && lz.abs() < v.half[2];
            let tile = self.tiles[pick.index];
            let srgb = |c: f64| crate::fog::srgb_to_linear((c * light) as f32);
            let u = VolumeUniform {
                centre: [x as f32, v.centre[1] as f32, -z as f32, 0.0],
                half: [v.half[0] as f32, v.half[1] as f32, v.half[2] as f32, 0.0],
                color: [srgb(v.color[0]), srgb(v.color[1]), srgb(v.color[2]), 1.0],
                turn: [c as f32, s as f32, 0.0, 0.0],
                shape: [v.extinction as f32, v.falloff as f32, v.max_opacity as f32, v.round as f32],
                soft: [v.edge as f32, v.top as f32, v.bottom as f32, inside as u32 as f32],
                wisp: [v.wisp as f32, (1.0 / v.noise_tile_ft) as f32, fog_drift_phase(v, self.seconds) as f32, tile.is_some() as u32 as f32],
                ground_tile: tile.unwrap_or_default(),
            };
            out[i * SLOT as usize..i * SLOT as usize + std::mem::size_of::<VolumeUniform>()].copy_from_slice(bytemuck::bytes_of(&u));
            self.shown.push(inside);
        }
        q.write_buffer(&self.uniform, 0, &out);
    }

    /// The volumes shown this frame, after what is seen through.
    pub fn draw(&self, pass: &mut wgpu::RenderPass, group0: &wgpu::BindGroup) -> (u32, u64) {
        if self.shown.is_empty() {
            return (0, 0);
        }
        pass.set_bind_group(0, group0, &[]);
        pass.set_vertex_buffer(0, self.cube.slice(..));
        for (i, &inside) in self.shown.iter().enumerate() {
            pass.set_pipeline(if inside { &self.inside } else { &self.outside });
            pass.set_bind_group(1, &self.group, &[(i as u64 * SLOT) as u32]);
            pass.draw(0..36, 0..1);
        }
        (self.shown.len() as u32, self.shown.len() as u64 * 12)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_box_is_wound_outward() {
        let c = super::cube();
        assert_eq!(c.len(), 36 * 3);
        for t in c.chunks(9) {
            let p = |k: usize| glam::Vec3::new(t[k * 3], t[k * 3 + 1], t[k * 3 + 2]);
            let n = (p(1) - p(0)).cross(p(2) - p(0));
            let mid = (p(0) + p(1) + p(2)) / 3.0;
            assert!(n.dot(mid) > 0.0, "a face wound inward");
        }
    }
}
