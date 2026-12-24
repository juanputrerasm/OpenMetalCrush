//! The fog as a volume on the GPU (OpenMTM2 `src/render/atmosphere.js` `atmosphere`, `src/render/weather-volume.js`
//! `fog` and `update`, `src/render/fog-state.js`), for "Volumetric weather" (docs/VISUALS.md "Fog"). The state is one
//! uniform every material reads (atmosphere.wgsl `Atmos`), set once a frame from the weather (omc-rules `atmosphere`
//! `fog_volume`); with the fog's noises and its floor it is bound in the view's group (bindings 8 to 14), so the world's
//! bundles read it as they read the view. Before the world is drawn, a compute pass works out the fog along every way
//! the eye looks (fog_state.wgsl), which the materials read their whole slices from.
//!
//! With the switch off every binding is a texel and nothing is worked out: the shaders compiled without `VOLUMETRIC`
//! read none of it.

use crate::shader::Shaders;
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};
use omc_rules::atmosphere::{backdrop_dark, backdrop_hazed, fog_top_lit, fog_volume, ClearRange, VolumeOptions, FOG_BANKS, FOG_TOP};
use omc_rules::weather::weather_look;

pub const FOG_STATE: (&str, &str) = ("fog_state.wgsl", include_str!("shaders/fog_state.wgsl"));
/// How many times smaller the picture of the ways is than the screen, each way (`FOG_STATE_SHRINK`).
pub const FOG_STATE_SHRINK: u32 = 16;
/// The picture of the ways is made for a screen at least this large: its bands are cut from it (bigger, the picture is
/// a little coarser than a sixteenth), so a resized window never needs it made again.
const STATE_FOR: [u32; 2] = [2560, 1440];
/// The sun's light in the fog: a warm white, by how much of the sun the weather lets through (weather-volume.js `GLOW`).
const GLOW: [f32; 3] = [1.0, 0.94, 0.82];

/// The view group's bindings this part takes (atmosphere.wgsl, fog.wgsl).
pub const BINDINGS: std::ops::RangeInclusive<u32> = 8..=14;

/// What the app hands the renderer for the weather, with the track (TrackScene `weather`).
#[derive(Debug, Clone, Default)]
pub struct WeatherScene {
    /// The fog's floor (omc-rules `fog_floor`), `fog_floor::SIDE` squared samples, feet; None where the world is not
    /// 8192 ft (scenery.js leaves it out there: the fog lies at the height the eye starts over).
    pub fog_floor: Option<Vec<f32>>,
    /// The drawn ground's height, where rain and snow stop (render/ground-textures.js `createGroundTexture`).
    pub ground_map: Option<GroundMap>,
    /// The coarse cover map, one sample a 32 ft terrain cell, where rain and snow stop under bridges and large models
    /// (`buildCoverMap`); built even without a ground map.
    pub cover: Option<CoverMap>,
    /// The game's rain and snow sprites (`NDROP1-3` joined in halves, `SNOFLAKS`), for the weather without the volume.
    pub drops: Option<Sheet>,
    pub flakes: Option<Sheet>,
    /// The sun, the moon and the lens flare (`DATA\SUN.TXT`), the enhanced look's.
    pub flare: Option<crate::sun_flare::FlareArt>,
    /// The track's backdrop will be drawn (Track backdrops): with the volume the far world dissolves into it.
    pub backdrops: bool,
}

/// The ground map (game/ground-maps.js `buildGroundMap`): `side` squared samples, feet, the first at the world's
/// corner, row by row along z.
#[derive(Debug, Clone, Default)]
pub struct GroundMap {
    pub side: u32,
    pub heights: Vec<f32>,
    pub reference_ft: f32,
}

/// The coarse cover map (`buildCoverMap`): `side` squared samples (one per 32 ft terrain cell), feet against
/// `reference_ft`, `NO_COVER_FT` where nothing stands.
#[derive(Debug, Clone, Default)]
pub struct CoverMap {
    pub side: u32,
    pub top: Vec<f32>,
    pub reference_ft: f32,
}

/// An RGBA8 sheet of `cells` across and `rows` down, rows top first.
#[derive(Debug, Clone, Default)]
pub struct Sheet {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub cells: [u32; 2],
}

/// atmosphere.wgsl `Atmos`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable, Default)]
pub struct AtmosUniform {
    pub s: [[f32; 4]; 9],
    pub state_view: [f32; 16],
    pub state_eye: [f32; 4],
    pub from_view: [f32; 16],
    pub band: [f32; 4],
    pub backdrop_veil: [f32; 4],
    pub misc: [f32; 4],
}

/// What a frame's fog is made from.
pub struct AtmosFrame {
    pub weather: i32,
    /// The scene's fog colour, linear (weather-scene.js `applyFog`).
    pub fog_color: [f32; 3],
    /// Lightning's extra light this frame (`flashLevel`).
    pub flash: f32,
    /// The way to the sun (scene axes), as the light stands.
    pub to_sun: Vec3,
    pub draw_distance_ft: f32,
    /// The track's backdrop is drawn (a clear day's haze is thinner with it).
    pub backdrop: bool,
    pub eye: Vec3,
    /// The eye's lens unshifted, and its turn.
    pub proj: Mat4,
    pub view: Mat4,
    /// The scene's picture, pixels.
    pub size: [u32; 2],
    pub time_s: f64,
    /// The picture is the screen's encoding (no lens): the fog is mixed in it, as three.js mixes its fog after the
    /// colours are encoded for the screen; through the lens, as light (atmosphere.js `output`, `screenColor`).
    pub encoded: bool,
}

/// A colour as the screen's encoding holds it (three.js `getRGB(.., SRGBColorSpace)`).
fn encode(c: [f32; 3]) -> [f32; 3] {
    c.map(|v| if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.max(0.0).powf(1.0 / 2.4) - 0.055 })
}

/// The fog's GPU state for a loaded track.
pub(crate) struct Atmosphere {
    /// The switch: the world's shaders take `VOLUMETRIC`.
    pub on: bool,
    /// The world's far fade dissolves it into the drawn backdrop (`mtmFogDissolve`): the renderer has the world's
    /// opaque scenery drawn blended where it reaches the fade (`fadesToBackdrop`).
    pub dissolve: bool,
    amount: f64,
    indoor: bool,
    buffer: wgpu::Buffer,
    noise: wgpu::TextureView,
    billow: wgpu::TextureView,
    floor: wgpu::TextureView,
    state: wgpu::TextureView,
    state_size: [u32; 2],
    sampler: wgpu::Sampler,
    state_sampler: wgpu::Sampler,
    compute: Option<(wgpu::ComputePipeline, wgpu::BindGroup)>,
    floor_cpu: Option<omc_rules::fog_floor::FogFloor>,
    /// Without a floor, the height the eye started over (`flat`).
    flat: Option<f32>,
    pub uniform: AtmosUniform,
    /// The picture of the ways is worked out this frame.
    work: bool,
    pub bytes: u64,
}

/// A float as a half float's bits (round to nearest), for the floor's texture.
pub(crate) fn half(v: f32) -> u16 {
    let bits = v.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xff) as i32;
    let man = bits & 0x7f_ffff;
    if exp == 0xff {
        return sign | 0x7c00 | if man != 0 { 0x200 } else { 0 };
    }
    let e = exp - 127 + 15;
    if e >= 0x1f {
        return sign | 0x7c00;
    }
    if e <= 0 {
        if e < -10 {
            return sign;
        }
        let m = (man | 0x80_0000) >> (1 - e);
        return sign | ((m + 0x1000) >> 13) as u16;
    }
    let h = ((e as u32) << 10) | (man >> 13);
    let round = (man >> 12) & 1;
    sign | (h + round) as u16
}

/// A 2D texture with its mips, box filtered (three.js `generateMipmaps`).
pub(crate) fn texture_with_mips(d: &wgpu::Device, q: &wgpu::Queue, label: &str, w: u32, h: u32, rgba: &[u8], mips: bool) -> (wgpu::TextureView, u64) {
    let levels = if mips { 32 - w.max(h).leading_zeros() } else { 1 };
    let tex = d.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let mut level = rgba.to_vec();
    let (mut lw, mut lh) = (w, h);
    let mut bytes = 0u64;
    for mip in 0..levels {
        q.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: mip, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            &level,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(lw * 4), rows_per_image: Some(lh) },
            wgpu::Extent3d { width: lw, height: lh, depth_or_array_layers: 1 },
        );
        bytes += level.len() as u64;
        if mip + 1 < levels {
            let (nw, nh) = ((lw / 2).max(1), (lh / 2).max(1));
            let mut next = vec![0u8; (nw * nh * 4) as usize];
            for y in 0..nh {
                for x in 0..nw {
                    for c in 0..4 {
                        let at = |dx: u32, dy: u32| level[((((y * 2 + dy).min(lh - 1)) * lw + (x * 2 + dx).min(lw - 1)) * 4 + c) as usize] as u32;
                        next[((y * nw + x) * 4 + c) as usize] = ((at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1) + 2) / 4) as u8;
                    }
                }
            }
            level = next;
            (lw, lh) = (nw, nh);
        }
    }
    (tex.create_view(&wgpu::TextureViewDescriptor::default()), bytes)
}

/// A half float texture of `channels` (1 or 2) a texel, filtered, repeating.
pub(crate) fn half_texture(d: &wgpu::Device, q: &wgpu::Queue, label: &str, side: u32, data: &[u16], channels: u32) -> wgpu::TextureView {
    let format = if channels == 2 { wgpu::TextureFormat::Rg16Float } else { wgpu::TextureFormat::R16Float };
    let tex = d.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: side, height: side, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    q.write_texture(
        wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        bytemuck::cast_slice(data),
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(side * 2 * channels), rows_per_image: Some(side) },
        wgpu::Extent3d { width: side, height: side, depth_or_array_layers: 1 },
    );
    tex.create_view(&wgpu::TextureViewDescriptor::default())
}

/// The view layout's entries for bindings 8 to 14 (atmosphere.wgsl, fog.wgsl).
pub(crate) fn layout_entries() -> Vec<wgpu::BindGroupLayoutEntry> {
    let vf = wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT;
    let tex = |binding| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: vf,
        ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
        count: None,
    };
    vec![
        wgpu::BindGroupLayoutEntry { binding: 8, visibility: vf, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }, count: None },
        tex(9),
        tex(10),
        tex(11),
        tex(12),
        wgpu::BindGroupLayoutEntry { binding: 13, visibility: vf, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
        wgpu::BindGroupLayoutEntry { binding: 14, visibility: vf, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
    ]
}

impl Atmosphere {
    /// The fog for a track: `on` the switch (`visuals.weather_level` > 0), `amount` its share (`FOG_AMOUNTS`).
    /// `cloud` the cloud noise the scenery shares (ground.rs `SharedNoise`), read for the banks.
    pub fn new(d: &wgpu::Device, q: &wgpu::Queue, shaders: &mut Shaders, scene: &crate::scene::TrackScene, on: bool, amount: f64, cloud: Option<&wgpu::TextureView>) -> Result<Atmosphere, String> {
        let buffer = d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("atmosphere"),
            size: std::mem::size_of::<AtmosUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut bytes = buffer.size();
        let repeat = wgpu::SamplerDescriptor {
            label: Some("fog"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        };
        let sampler = d.create_sampler(&repeat);
        let state_sampler = d.create_sampler(&wgpu::SamplerDescriptor { label: Some("fog state"), mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() });
        let texel = |label| texture_with_mips(d, q, label, 1, 1, &[128, 128, 128, 255], false).0;
        let floor_cpu = if on { scene.weather.fog_floor.clone().filter(|f| f.len() == omc_rules::fog_floor::SIDE * omc_rules::fog_floor::SIDE).map(|data| omc_rules::fog_floor::FogFloor { side: omc_rules::fog_floor::SIDE, data }) } else { None };
        let (noise, billow, floor) = if on {
            let n = omc_rules::noise_textures::NOISE_SIDE as u32;
            let (noise, a) = match cloud {
                Some(c) => (c.clone(), 0),
                None => texture_with_mips(d, q, "fog banks", n, n, &omc_rules::noise_textures::cloud_noise(), true),
            };
            let (billow, b) = texture_with_mips(d, q, "fog billows", n, n, &omc_rules::atmosphere::billow_noise(), true);
            bytes += a + b;
            // A floor at height nothing, until a track gives the fog its own (atmosphere.js `NO_FLOOR`).
            let floor = match &floor_cpu {
                Some(f) => {
                    let side = omc_rules::fog_floor::SIDE as u32;
                    bytes += (side * side * 2) as u64;
                    half_texture(d, q, "fog floor", side, &f.data.iter().map(|&v| half(v)).collect::<Vec<_>>(), 1)
                }
                None => half_texture(d, q, "fog floor", 1, &[0], 1),
            };
            (noise, billow, floor)
        } else {
            (texel("fog banks"), texel("fog billows"), half_texture(d, q, "fog floor", 1, &[0], 1))
        };
        let state_size = if on { [STATE_FOR[0].div_ceil(FOG_STATE_SHRINK) * 3, STATE_FOR[1].div_ceil(FOG_STATE_SHRINK)] } else { [1, 1] };
        let state_tex = d.create_texture(&wgpu::TextureDescriptor {
            label: Some("fog state"),
            size: wgpu::Extent3d { width: state_size[0], height: state_size[1], depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING,
            view_formats: &[],
        });
        bytes += (state_size[0] * state_size[1] * 8) as u64;
        let state = state_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let compute = if on {
            let module = shaders.module(d, FOG_STATE, &[])?;
            let cs = wgpu::ShaderStages::COMPUTE;
            let tex = |binding| wgpu::BindGroupLayoutEntry {
                binding,
                visibility: cs,
                ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                count: None,
            };
            let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("fog state"),
                entries: &[
                    wgpu::BindGroupLayoutEntry { binding: 8, visibility: cs, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }, count: None },
                    tex(9),
                    tex(10),
                    tex(11),
                    wgpu::BindGroupLayoutEntry { binding: 13, visibility: cs, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
                    wgpu::BindGroupLayoutEntry {
                        binding: 15,
                        visibility: cs,
                        ty: wgpu::BindingType::StorageTexture { access: wgpu::StorageTextureAccess::WriteOnly, format: wgpu::TextureFormat::Rgba16Float, view_dimension: wgpu::TextureViewDimension::D2 },
                        count: None,
                    },
                ],
            });
            let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("fog state"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
            let pipeline = d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("fog state"),
                layout: Some(&pl),
                module: &module,
                entry_point: Some("cs_main"),
                compilation_options: Default::default(),
                cache: crate::pipeline_cache::get(d),
            });
            let group = d.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("fog state"),
                layout: &layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 8, resource: buffer.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 9, resource: wgpu::BindingResource::TextureView(&noise) },
                    wgpu::BindGroupEntry { binding: 10, resource: wgpu::BindingResource::TextureView(&billow) },
                    wgpu::BindGroupEntry { binding: 11, resource: wgpu::BindingResource::TextureView(&floor) },
                    wgpu::BindGroupEntry { binding: 13, resource: wgpu::BindingResource::Sampler(&sampler) },
                    wgpu::BindGroupEntry { binding: 15, resource: wgpu::BindingResource::TextureView(&state) },
                ],
            });
            Some((pipeline, group))
        } else {
            None
        };
        Ok(Atmosphere {
            on,
            dissolve: false,
            amount,
            indoor: scene.indoor,
            buffer,
            noise,
            billow,
            floor,
            state,
            state_size,
            sampler,
            state_sampler,
            compute,
            floor_cpu,
            flat: None,
            uniform: AtmosUniform::default(),
            work: false,
            bytes,
        })
    }

    /// The view group's entries for bindings 8 to 14.
    pub fn entries(&self) -> Vec<wgpu::BindGroupEntry<'_>> {
        vec![
            wgpu::BindGroupEntry { binding: 8, resource: self.buffer.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 9, resource: wgpu::BindingResource::TextureView(&self.noise) },
            wgpu::BindGroupEntry { binding: 10, resource: wgpu::BindingResource::TextureView(&self.billow) },
            wgpu::BindGroupEntry { binding: 11, resource: wgpu::BindingResource::TextureView(&self.floor) },
            wgpu::BindGroupEntry { binding: 12, resource: wgpu::BindingResource::TextureView(&self.state) },
            wgpu::BindGroupEntry { binding: 13, resource: wgpu::BindingResource::Sampler(&self.sampler) },
            wgpu::BindGroupEntry { binding: 14, resource: wgpu::BindingResource::Sampler(&self.state_sampler) },
        ]
    }

    /// The fog's floor where the eye stands (weather-volume.js `floorUnderEye`): a place in the world, game (x, z).
    fn floor_under(&mut self, eye: Vec3) -> f32 {
        match &self.floor_cpu {
            Some(f) => f.at(eye.x as f64, -eye.z as f64) as f32,
            None => *self.flat.get_or_insert(eye.y),
        }
    }

    /// The frame's state (weather-volume.js `fog` and `update`, atmosphere.js `set`, `update`, fog-state.js `prepare`).
    pub fn frame(&mut self, f: &AtmosFrame) {
        if !self.on {
            return;
        }
        let look = weather_look(f.weather);
        let dd = f.draw_distance_ft as f64;
        let range = ClearRange { start_ft: 2500f64.min(dd * 0.35), end_ft: 7000f64.min(dd * 0.9) };
        let volume = fog_volume(f.weather, range, VolumeOptions { indoor: self.indoor, amount: self.amount, backdrop: f.backdrop });
        // The light the port drew from the start is dimmed by the fog with the switch on (`setLightsInFog`).
        // misc.w: the weathers that draw no sky fill the picture behind the world with the fog's colour, which what the
        // fog hides wholly takes (atmosphere.wgsl `over_from`; weather-scene.js `fills`).
        let fills = if look.no_sky { 1.0 } else { 0.0 };
        let mut u = AtmosUniform { misc: [if backdrop_hazed(f.weather) { 1.0 } else { 0.0 }, 1.0, f.encoded as u32 as f32, fills], ..Default::default() };
        let screen = |c: [f32; 3]| if f.encoded { encode(c) } else { c };
        let floor = self.floor_under(f.eye);
        let Some(v) = volume else {
            // The dark weathers: no volume (`atmosphere.clear`), and their darkness veils the backdrop.
            if let Some(dark) = backdrop_dark(f.weather) {
                let c = screen(f.fog_color);
                u.backdrop_veil = [c[0], c[1], c[2], dark as f32];
            }
            self.uniform = u;
            self.work = false;
            return;
        };
        let sun = f.to_sun.normalize_or(Vec3::Y);
        // Lightning lights the fog itself.
        let flash = f.flash;
        let lit = screen(f.fog_color.map(|c| c * (1.0 + flash * 1.2) + flash * 0.12));
        let flat = sun.x.hypot(sun.z);
        let glow = screen(GLOW.map(|c| c * look.light as f32));
        u.s = [
            [1.0, v.density_per_ft as f32, 1.0 / v.scale_height_ft as f32, floor + v.deck_ft as f32],
            [v.fade_start_ft as f32, v.far_ft as f32, v.drift as f32, (f.time_s % 3600.0) as f32],
            [sun.x, sun.y, sun.z, (v.glow * look.sun) as f32],
            [glow[0], glow[1], glow[2], v.sky_depth as f32],
            [lit[0], lit[1], lit[2], FOG_BANKS.slices as f32],
            // The banks move with the wind, a little across it.
            [(v.wind_ft_per_s * 0.93) as f32, (v.wind_ft_per_s * 0.37) as f32, (1.0 / FOG_BANKS.broad_ft) as f32, v.deck_ft as f32],
            // The top, lit as the sun that gets through and how high it stands let it be.
            [v.reach_ft as f32, FOG_TOP.steps as f32, fog_top_lit(v.lit, look.sun * (sun.y as f64 / 0.25).clamp(0.0, 1.0)) as f32, v.light_ft as f32],
            // With the backdrop drawn the far fade dissolves the world into it (`mtmFogDissolve`), where the renderer draws
            // the world so (`dissolve`).
            [v.billow_ft as f32, (1.0 / (v.billow_size_ft * 5.0)) as f32, (sun.y / flat.max(1e-3)).clamp(0.05, 3.0), if v.dissolve && self.dissolve { 1.0 } else { 0.0 }],
            [v.shape.cap as f32, v.shape.cap_ft as f32, v.shape.crisp_ft as f32, v.shape.wisps as f32],
        ];
        // The picture of the ways, for this eye (fog-state.js `prepare`): not for a fog with billows, which each
        // fragment steps through its own way.
        self.work = self.compute.is_some() && v.billow_ft <= 0.0;
        if self.work {
            let band = [f.size[0].div_ceil(FOG_STATE_SHRINK).clamp(1, self.state_size[0] / 3), f.size[1].div_ceil(FOG_STATE_SHRINK).clamp(1, self.state_size[1])];
            let state_view = f.proj * f.view;
            u.state_view = state_view.to_cols_array();
            u.from_view = state_view.inverse().to_cols_array();
            u.state_eye = [f.eye.x, f.eye.y, f.eye.z, 1.0];
            u.band = [band[0] as f32, band[1] as f32, self.state_size[0] as f32, self.state_size[1] as f32];
        }
        self.uniform = u;
    }

    /// Writes the frame's state.
    pub fn write(&self, q: &wgpu::Queue) {
        if self.on {
            q.write_buffer(&self.buffer, 0, bytemuck::bytes_of(&self.uniform));
        }
    }

    /// The pass that works out the picture of the ways, before the world (fog-state.js `work`).
    pub fn dispatch(&self, encoder: &mut wgpu::CommandEncoder, timer: Option<&crate::timing::GpuTimer>) -> u32 {
        let (Some((pipeline, group)), true) = (&self.compute, self.work) else { return 0 };
        let [bw, bh] = [self.uniform.band[0] as u32, self.uniform.band[1] as u32];
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("fog state"), timestamp_writes: timer.and_then(|t| t.begin_compute(crate::timing::WEATHER)) });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, group, &[]);
        pass.dispatch_workgroups((bw * 3).div_ceil(8), bh.div_ceil(8), 1);
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_floats_round_as_three_js_does() {
        assert_eq!(half(0.0), 0);
        assert_eq!(half(1.0), 0x3c00);
        assert_eq!(half(-2.0), 0xc000);
        assert_eq!(half(65504.0), 0x7bff);
        assert_eq!(half(1e6), 0x7c00);
        assert_eq!(half(0.5), 0x3800);
        // 100.06 rounds to the nearest step of a sixteenth.
        assert_eq!(half(100.06), 0x5641);
    }

    #[test]
    fn the_uniform_is_the_shaders() {
        // 9 vec4s, two matrices, four vec4s.
        assert_eq!(std::mem::size_of::<AtmosUniform>(), 9 * 16 + 64 + 16 + 64 + 3 * 16);
    }
}
