//! What a race's picture goes through after the world is drawn, in order (OpenMTM2 `src/render/scenery.js` `aa`,
//! `lens`; `src/render/lens.js` `render`, `src/render/aa.js` `renderFlat`): the scene's picture and depth, TAA, the
//! lens's glow and final pass, FXAA or SMAA, and the stretch of a picture drawn smaller (Options, Picture size). Which of
//! them a race runs is its `Chain`, decided when it loads; `passes` is the ordered list.
//!
//! - Off and MSAA without the lens, at the full picture size, draw the world straight onto the window as before (the
//!   chain is `direct`); MSAA resolves its samples into the window, or into the smaller picture.
//! - FXAA and SMAA without the lens: the world is drawn once a point into an encoded picture, and the pass puts it on
//!   the window (render/aa.js draws a half float picture and grades it into the encoded one: the materials here already
//!   apply the curve and the encoding does the cut at white, so that picture is drawn directly).
//! - TAA without the lens: the world into an encoded picture with its depth; the one TAA pass writes the steady
//!   picture and the window together.
//! - The lens: the world into half floats (with MSAA's samples, resolved), then TAA if chosen, the bright pass, five
//!   blurs, the composite and the final pass, into the window or into the encoded picture FXAA or SMAA read.
//!
//! Hooks for the other parts (docs/RENDER_HOOKS.md): the passes that clean the scene read `t2` as the particles'
//! picture over it (`Post.taa.z`), and the final pass reads `Post.texel.w` as how far under water the eye is.

use crate::aa::{Taa, TaaFrame};
use crate::shader::GI_V2;
use crate::lens::{bloom_factors, gaussian, glow_sizes, lens_numbers, GLOW_RADIUS, GLOW_STRENGTH, KERNELS, MIPS};
use crate::shader::{Shaders, BLIT, FXAA, GTAO, LENS, RCAS, RTGI, SMAA, TAA};
use crate::visuals::RenderVisuals;
use bytemuck::{Pod, Zeroable};
use glam::Mat4;
use omc_rules::aa::{aa_samples, AaChoice, TAA_DEPTH_FT, TAA_DEPTH_SHARE};

/// The half float picture the lens draws the scene into (`HalfFloatType`), and TAA's steady pictures.
pub const HDR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Half-resolution GTAO output (visibility, linear depth).
pub const RG16F: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// SMAA's edges and weights.
const SMAA_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const SMAA_AREA: &[u8] = include_bytes!("shaders/smaa_area.bin");
const SMAA_SEARCH: &[u8] = include_bytes!("shaders/smaa_search.bin");

/// The pass over the encoded picture FXAA or SMAA asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Spatial {
    Fxaa,
    Smaa,
}

/// One pass over the picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PostPass {
    /// Half-resolution GTAO horizon integration (`gtao.wgsl` `fs_gtao`).
    Gtao,
    /// Full-resolution depth-aware bilateral GTAO apply (`gtao.wgsl` `fs_gtao_apply`); with TAA its pass lays the
    /// occlusion on instead (`Chain::ao_in_taa`).
    GtaoApply,
    /// Half-resolution temporal one-bounce global illumination (`rtgi.wgsl` `fs_rtgi`).
    Rtgi,
    GiDenoise,
    /// Full-resolution depth-aware bilateral RTGI apply (`rtgi.wgsl` `fs_rtgi_apply`).
    RtgiApply,
    /// TAA / TAAU resolve pass (aa.js `settle`, `taa.wgsl`).
    Taa,
    /// The glow's bright pass, each blur (`mip`, across then down) and the composite (UnrealBloomPass).
    Bright,
    Blur { mip: u8, vertical: bool },
    Composite,
    /// The lens's final pass (lens.js `FINAL`).
    Final,
    Fxaa,
    SmaaEdges,
    SmaaWeights,
    SmaaBlend,
    /// Robust Contrast Adaptive Sharpening (`rcas.wgsl`) after TAAU.
    Rcas,
    /// The smaller picture stretched over the window (or offscreen copy when SSR holds the scene).
    Blit,
}

/// What a race's picture goes through (scenery.js: `createAntiAlias`, `createLens`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Chain {
    pub lens: bool,
    /// The scene's samples a point (1: none).
    pub samples: u32,
    pub taa: bool,
    /// Temporal upscaling (native-resolution history, motion vectors, Catmull-Rom + variance clip).
    pub taau: bool,
    /// Ground-Truth Ambient Occlusion.
    pub gtao: bool,
    /// The ambient occlusion by rays (rt.rs, gtao.wgsl `fs_rtao`) in GTAO's half-resolution pass, applied as GTAO's.
    pub rtao: bool,
    /// Half-resolution temporal one-bounce global illumination by rays (rt.rs, rtgi.wgsl).
    pub rtgi: bool,
    pub gi_quality: u8,
    /// Screen-Space Reflections require readable scene color and depth.
    pub ssr: bool,
    /// RCAS sharpening pass after TAAU.
    pub rcas: bool,
    pub spatial: Option<Spatial>,
    /// Drawn smaller than the window and stretched (`renderScale` under 1).
    pub scaled: bool,
}

impl Chain {
    pub fn v2(&self) -> bool {
        self.rtgi && self.gi_quality > 0
    }

    /// Scale the sample grid with screen size. Preserve the original grid at quality zero.
    fn gi_plan(&self, size: [u32; 2]) -> ([u32; 2], u32) {
        let base = rtgi_divisor(size);
        let (div, rays) = match self.gi_quality {
            1 => (base.max(4), 1),
            2 => (base.max(4), 2),
            3 => ((base - 1).max(3), 3),
            4 => ((base / 2).max(2), 4),
            _ => (base, 1),
        };
        (size.map(|n| n.div_ceil(div)), rays)
    }

    /// The chain for `v` at a scene picture of `size` (`aaSamples`). `supported` says whether the scene's format takes a
    /// sample count; where MSAA's count is not offered, four, else none.
    pub fn new(v: &RenderVisuals, size: [u32; 2], supported: impl Fn(wgpu::TextureFormat, u32) -> bool, surface: wgpu::TextureFormat) -> Chain {
        let lens = v.on.lens;
        let taau = v.taau;
        let format = if lens { HDR } else { surface };
        let wanted = aa_samples(v.aa, size[0], size[1]).max(1);
        let samples = [wanted, 4].into_iter().find(|&n| n == 1 || supported(format, n)).unwrap_or(1);
        Chain {
            lens,
            samples: if v.aa == AaChoice::Msaa && !taau { samples } else { 1 },
            taa: v.aa == AaChoice::Taa || taau,
            taau,
            gtao: v.gtao || v.rt.ambient_occlusion,
            rtao: v.rt.ambient_occlusion,
            rtgi: v.rt.gi,
            gi_quality: v.rt.gi_quality,
            ssr: v.ssr,
            rcas: taau && v.sharpness > 0.0,
            spatial: if taau {
                None
            } else {
                match v.aa {
                    AaChoice::Fxaa => Some(Spatial::Fxaa),
                    AaChoice::Smaa | AaChoice::Taa => Some(Spatial::Smaa),
                    _ => None,
                }
            },
            scaled: v.render_scale < 1.0,
        }
    }

    /// The world is drawn straight onto the window, as before: no pass, no picture of its own.
    pub fn direct(&self) -> bool {
        !self.lens && self.samples == 1 && !self.taa && !self.gtao && !self.rtgi && !self.ssr && !self.rcas && self.spatial.is_none() && !self.scaled
    }

    pub fn needs_motion(&self) -> bool {
        self.taa || self.rtao || self.v2()
    }

    fn ao_phase(&self, frame: u32) -> f32 {
        if self.rtao { (frame % 32) as f32 } else { 0.0 }
    }

    /// Whether the scene's depth texture is multisampled and read by post passes (GTAO or RTGI with MSAA).
    pub fn depth_ms(&self) -> bool {
        self.samples > 1 && (self.gtao || self.rtgi)
    }

    /// TAA's pass lays the ambient occlusion on (taa.wgsl `TAA_AO`), not `GtaoApply` before it: one pass over the whole
    /// picture fewer, its write and TAA's read of it.
    pub fn ao_in_taa(&self) -> bool {
        self.gtao && self.taa
    }

    /// Whether another pass follows `GtaoApply` (so `GtaoApply` writes to an intermediate scene texture).
    fn has_after_gtao(&self) -> bool {
        self.rtgi || self.taa || self.lens || self.spatial.is_some() || self.rcas
    }

    /// Whether another pass follows `RtgiApply` (so `RtgiApply` writes to an intermediate scene texture).
    fn has_after_rtgi(&self) -> bool {
        self.taa || self.lens || self.spatial.is_some() || self.rcas
    }

    /// The scene's picture's format: half floats through the lens, else the window's.
    pub fn scene_format(&self, surface: wgpu::TextureFormat) -> wgpu::TextureFormat {
        if self.lens {
            HDR
        } else {
            surface
        }
    }

    /// The passes, in order.
    pub fn passes(&self) -> Vec<PostPass> {
        let mut p = Vec::new();
        if self.gtao {
            p.push(PostPass::Gtao);
            if !self.ao_in_taa() {
                p.push(PostPass::GtaoApply);
            }
        }
        if self.rtgi {
            p.push(PostPass::Rtgi);
            if self.v2() { p.push(PostPass::GiDenoise); }
            p.push(PostPass::RtgiApply);
        }
        if self.taa {
            p.push(PostPass::Taa);
        }
        if self.lens {
            p.push(PostPass::Bright);
            for mip in 0..MIPS as u8 {
                p.push(PostPass::Blur { mip, vertical: false });
                p.push(PostPass::Blur { mip, vertical: true });
            }
            p.push(PostPass::Composite);
            p.push(PostPass::Final);
        }
        match self.spatial {
            Some(Spatial::Fxaa) => p.push(PostPass::Fxaa),
            Some(Spatial::Smaa) => p.extend([PostPass::SmaaEdges, PostPass::SmaaWeights, PostPass::SmaaBlend]),
            None => {}
        }
        if self.rcas {
            p.push(PostPass::Rcas);
        }
        if (self.scaled && !self.taau) || (self.ssr && p.is_empty()) {
            p.push(PostPass::Blit);
        }
        p
    }
}

/// How many pixels the scene has to one ray-traced GI sample: one per 2x2 at small pictures, coarser on
/// high-resolution displays where tracing every 2x2 pixel would dominate the frame.
fn rtgi_divisor(size: [u32; 2]) -> u32 {
    let pixels = size[0] as u64 * size[1] as u64;
    if pixels > 7_000_000 {
        8
    } else if pixels > 4_000_000 {
        6
    } else if pixels > 1_200_000 {
        4
    } else {
        2
    }
}

/// The scene picture's size for a window of `size` drawn at `scale` (`drawnPixelRatio`'s share).
pub fn scene_size(size: [u32; 2], scale: f32) -> [u32; 2] {
    let s = if scale > 0.0 && scale < 1.0 { scale } else { 1.0 };
    size.map(|v| ((v as f32 * s).round() as u32).max(1))
}

/// Scene lighting handed to half-resolution temporal RTGI (`Post::write`, rtgi.wgsl).
#[derive(Clone, Copy, Default)]
pub struct PostLight {
    /// Unit sun direction (xyz) and shadow strength (w).
    pub sun: [f32; 4],
    /// Sun radiance (rgb; without Natural light the classic sun in the track's tint) and Natural light flag (w: 1.0 or
    /// 0.0).
    pub sun_light: [f32; 4],
    /// Sky hemisphere light (rgb) and classic unlit ground brightness (w).
    pub sky: [f32; 4],
    /// Ground hemisphere light (rgb; without Natural light the classic ambient in the track's tint) and classic sun
    /// strength (w).
    pub ground: [f32; 4],
    /// How much less the lens glows in this weather, 0 none (`light_rig::glow_cut`): the glow's strength is
    /// `GLOW_STRENGTH` times one less it.
    pub glow_cut: f32,
}

/// The frame's numbers every pass reads (post.wgsl `Post`).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct PostUniform {
    pub flags: [f32; 4],
    pub glow: [f32; 4],
    pub texel: [f32; 4],
    pub taa: [f32; 4],
    pub inv_proj: [f32; 16],
    pub cam_world: [f32; 16],
    pub prev_view_proj: [f32; 16],
    pub prev_view: [f32; 16],
    pub proj: [f32; 16],
    pub extra: [f32; 4],
    pub out_texel: [f32; 4],
    pub gi_sun: [f32; 4],
    pub gi_sun_light: [f32; 4],
    pub gi_sky: [f32; 4],
    pub gi_ground: [f32; 4],
    pub sky: [f32; 4],
}

/// A pass's own numbers (post.wgsl `Stage`).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct StageUniform {
    size: [f32; 4],
    kernel: [u32; 4],
    weights: [[f32; 4]; 3],
    factors: [[f32; 4]; 2],
}

/// Bytes between the stage slots (WebGPU's `minUniformBufferOffsetAlignment`).
const STAGE_STRIDE: u64 = 256;
/// The stage slots: none, the ten blurs, the composite.
const STAGES: u64 = 2 + 2 * MIPS as u64;

fn stage_slot(pass: PostPass) -> u64 {
    match pass {
        PostPass::Blur { mip, vertical } => 1 + 2 * mip as u64 + vertical as u64,
        PostPass::Composite => 1 + 2 * MIPS as u64,
        _ => 0,
    }
}

/// A picture of the chain's and its views (with and without the sRGB encoding).
struct Picture {
    view: wgpu::TextureView,
    gamma: wgpu::TextureView,
}

fn picture(d: &wgpu::Device, label: &str, size: [u32; 2], format: wgpu::TextureFormat, samples: u32, read: bool) -> Picture {
    let gamma_format = format.remove_srgb_suffix();
    let extra = [gamma_format];
    let tex = d.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: size[0].max(1), height: size[1].max(1), depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: samples,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | if read { wgpu::TextureUsages::TEXTURE_BINDING } else { wgpu::TextureUsages::empty() },
        view_formats: if gamma_format != format { &extra } else { &[] },
    });
    Picture { view: tex.create_view(&Default::default()), gamma: tex.create_view(&wgpu::TextureViewDescriptor { format: Some(gamma_format), ..Default::default() }) }
}

/// The chain's pictures at one size.
struct Targets {
    size: [u32; 2],
    output_size: [u32; 2],
    color: Picture,
    /// Through the lens, GTAO or SSR with MSAA: the scene's samples resolved, which the passes read.
    resolved: Option<Picture>,
    depth: wgpu::TextureView,
    /// Motion vectors and previous and current depths (`Rgba16Float`, `scene_size`) for TAA and TAAU.
    motion: Option<Picture>,
    /// Half-resolution GTAO output (`Rg16Float`: visibility, linear depth); with `Chain::rtao`, two
    /// (`Rgba16Float`: visibility, linear depth, history length, packed world normal), alternating each frame.
    ao_half: Vec<Picture>,
    /// Scene color after GTAO modulation when further passes follow.
    ao_out: Option<Picture>,
    /// Half-resolution temporal RTGI history (`Rgba16Float`: gi_rgb, frames) and linear depth (`Rg16Float`).
    gi_hist: Option<[Picture; 2]>,
    gi_depth: Option<[Picture; 2]>,
    gi_raw: Option<Picture>,
    /// Scene color after RTGI apply when further passes follow.
    gi_out: Option<Picture>,
    /// The smaller picture the last pass writes, then stretched (`scaled && !taau`).
    picture: Option<Picture>,
    /// The encoded picture the lens's final pass (or TAAU without lens) writes for FXAA, SMAA or RCAS.
    encoded: Option<Picture>,
    history: Option<[Picture; 2]>,
    bright: Option<Picture>,
    blur: Vec<[Picture; 2]>,
    edges: Option<Picture>,
    weights: Option<Picture>,
    /// Each pass's bind group, for each of TAA's two steady pictures written.
    groups: Vec<(PostPass, [wgpu::BindGroup; 2])>,
}

/// The pipelines of the chain's passes, built when the track loads.
struct Pipes {
    layout: wgpu::BindGroupLayout,
    pipes: Vec<(PostPass, wgpu::RenderPipeline)>,
    linear: wgpu::Sampler,
    nearest: wgpu::Sampler,
    /// Stand-ins for the pictures a pass does not read, and SMAA's lookup textures.
    blank: wgpu::TextureView,
    blank_depth: wgpu::TextureView,
    area: Option<wgpu::TextureView>,
    search: Option<wgpu::TextureView>,
    post_buf: wgpu::Buffer,
    stage_buf: wgpu::Buffer,
}

/// The chain of a race: its pipelines, its pictures (made at the first frame and again when the size changes) and TAA's
/// state.
pub struct Post {
    pub chain: Chain,
    passes: Vec<PostPass>,
    surface: wgpu::TextureFormat,
    pipes: Pipes,
    targets: Option<Targets>,
    pub taa: Taa,
    /// The pixels a point the glow is worked out at (`glowSize`).
    dense: f32,
    /// Natural light: the final pass applies the curve.
    tone: bool,
    /// The scene's depth is read as a texture besides TAA's ("Rich particles": `read_depth`).
    depth_read: bool,
    /// How far under the water the eye is, 0 to 1 (water.rs `under_amount`): the final pass takes the red out of the
    /// picture and darkens its corners further (lens.js `uUnder`).
    pub under: f32,
    /// RCAS sharpening strength (0.0 to 1.0) when `chain.rcas` is on.
    pub sharpness: f32,
    /// Frame counter for GTAO / RTGI temporal noise rotation.
    frame: u32,
    /// Ping-pong slot for temporal RTGI history when TAA is off.
    gi_slot: usize,
    /// Previous frame's unjittered `(view_proj, view)` for RTGI reprojection when TAA is off.
    prev_cam: Option<(Mat4, Mat4)>,
}

/// Where the world's pass and the lamps' pass draw.
pub struct Attach<'a> {
    pub view: &'a wgpu::TextureView,
    pub resolve: Option<&'a wgpu::TextureView>,
}

impl Post {
    /// The chain's pipelines (`createScenery`'s `aa` and `lens`), `tone` with Natural light. `rays` is the ray-traced
    /// ambient occlusion's group 1 (rt.rs `post_layout`), where the device traces rays.
    #[allow(clippy::too_many_arguments)]
    pub fn new(d: &wgpu::Device, q: &wgpu::Queue, shaders: &mut Shaders, chain: Chain, surface: wgpu::TextureFormat, tone: bool, sharpness: f32, rays: Option<&wgpu::BindGroupLayout>) -> Result<Post, String> {
        let chain = Chain { rtao: chain.rtao && rays.is_some(), rtgi: chain.rtgi && rays.is_some(), ..chain };
        let passes = chain.passes();
        let depth_ms = chain.depth_ms();
        let tex_entry = |binding: u32| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
            count: None,
        };
        let uniform = |binding: u32| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        };
        let mut entries = vec![
            uniform(0),
            uniform(1),
            wgpu::BindGroupLayoutEntry { binding: 2, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            wgpu::BindGroupLayoutEntry { binding: 3, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
        ];
        entries.extend((4..10).map(tex_entry));
        entries.push(wgpu::BindGroupLayoutEntry {
            binding: 10,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Depth, view_dimension: wgpu::TextureViewDimension::D2, multisampled: depth_ms },
            count: None,
        });
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("post"), entries: &entries });
        let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("post"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        // The ray-traced post passes' layout (RTAO and RTGI), their rays in group 1.
        let rt_pl = rays.filter(|_| chain.rtao || chain.rtgi).map(|r| d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("post: rays"), bind_group_layouts: &[Some(&layout), Some(r)], immediate_size: 0 }));
        let gamma = surface.remove_srgb_suffix();
        let scene_fmt = chain.scene_format(surface);
        let mut modules: Vec<(&str, Vec<&str>, wgpu::ShaderModule)> = Vec::new();
        let mut module = |src: (&'static str, &'static str), defs: &[&'static str]| -> Result<wgpu::ShaderModule, String> {
            if let Some((_, _, m)) = modules.iter().find(|(f, dd, _)| *f == src.0 && dd.as_slice() == defs) {
                return Ok(m.clone());
            }
            let m = shaders.module(d, src, defs)?;
            modules.push((src.0, defs.to_vec(), m.clone()));
            Ok(m)
        };
        // What each pass is drawn with, then each pipeline on a thread of its own (shader.rs `parallel`).
        let mut jobs: Vec<(PostPass, wgpu::ShaderModule, &'static str, Vec<wgpu::TextureFormat>)> = Vec::new();
        let taa_defs: Vec<&'static str> = [(chain.taau, "TAAU"), (!chain.lens, "TAA_OUT"), (chain.ao_in_taa(), "TAA_AO")].iter().filter(|(on, _)| *on).map(|(_, d)| *d).collect();
        for &pass in &passes {
            let (src, defs, entry, formats): (_, &[&'static str], _, Vec<wgpu::TextureFormat>) = match pass {
                PostPass::Gtao if chain.rtao => (GTAO, if depth_ms { &["DEPTH_MS", "RTAO", "RT_IN_POST"] } else { &["RTAO", "RT_IN_POST"] }, "fs_rtao", vec![HDR]),
                PostPass::Gtao => (GTAO, if depth_ms { &["DEPTH_MS"] } else { &[] }, "fs_gtao", vec![RG16F]),
                PostPass::GtaoApply => (GTAO, if depth_ms { &["DEPTH_MS"] } else { &[] }, "fs_gtao_apply", vec![scene_fmt]),
                PostPass::Rtgi if chain.v2() => (GI_V2, if depth_ms { &["DEPTH_MS", "GI_TRACE", "RT_IN_POST"] } else { &["GI_TRACE", "RT_IN_POST"] }, "trace_gi", vec![HDR, HDR]),
                PostPass::GiDenoise => (GI_V2, if depth_ms { &["DEPTH_MS"] } else { &[] }, "filter_gi", vec![HDR]),
                PostPass::RtgiApply if chain.v2() => (GI_V2, if depth_ms { &["DEPTH_MS"] } else { &[] }, "compose_gi", vec![scene_fmt]),
                PostPass::Rtgi => (RTGI, if depth_ms { &["DEPTH_MS", "RTGI", "RT_IN_POST"] } else { &["RTGI", "RT_IN_POST"] }, "fs_rtgi", vec![HDR, RG16F]),
                PostPass::RtgiApply => (RTGI, if depth_ms { &["DEPTH_MS"] } else { &[] }, "fs_rtgi_apply", vec![scene_fmt]),
                PostPass::Taa => (TAA, &taa_defs[..], "fs_main", if chain.lens { vec![HDR] } else { vec![HDR, surface] }),
                PostPass::Bright => (LENS, &[], "fs_bright", vec![HDR]),
                PostPass::Blur { .. } => (LENS, &[], "fs_blur", vec![HDR]),
                PostPass::Composite => (LENS, &[], "fs_composite", vec![HDR]),
                PostPass::Final => (LENS, &[], "fs_final", vec![surface]),
                PostPass::Fxaa => (FXAA, &[], "fs_main", vec![gamma]),
                PostPass::SmaaEdges => (SMAA, &[], "fs_edges", vec![SMAA_FORMAT]),
                PostPass::SmaaWeights => (SMAA, &[], "fs_weights", vec![SMAA_FORMAT]),
                PostPass::SmaaBlend => (SMAA, &[], "fs_blend", vec![gamma]),
                PostPass::Rcas => (RCAS, &[], "fs_main", vec![gamma]),
                PostPass::Blit => (BLIT, &[], "fs_main", vec![gamma]),
            };
            if jobs.iter().any(|(p, ..)| std::mem::discriminant(p) == std::mem::discriminant(&pass)) {
                continue;
            }
            jobs.push((pass, module(src, defs)?, entry, formats));
        }
        let pipes: Vec<(PostPass, wgpu::RenderPipeline)> = crate::shader::parallel(jobs, |(pass, m, entry, formats)| {
            let targets: Vec<Option<wgpu::ColorTargetState>> = formats.iter().map(|&format| Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })).collect();
            let pipe = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("post"),
                layout: Some(match (&pass, &rt_pl) {
                    (PostPass::Gtao, Some(rt)) if chain.rtao => rt,
                    (PostPass::Rtgi, Some(rt)) if chain.rtgi => rt,
                    _ => &pl,
                }),
                vertex: wgpu::VertexState { module: &m, entry_point: Some("vs_main"), compilation_options: Default::default(), buffers: &[] },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState { module: &m, entry_point: Some(entry), compilation_options: Default::default(), targets: &targets }),
                multiview_mask: None,
                cache: crate::pipeline_cache::get(d),
            });
            (pass, pipe)
        });
        let sampler = |filter: wgpu::FilterMode| {
            d.create_sampler(&wgpu::SamplerDescriptor { label: Some("post"), mag_filter: filter, min_filter: filter, ..Default::default() })
        };
        let small = |label: &str, format: wgpu::TextureFormat, w: u32, h: u32, px: &[u8]| {
            let t = d.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let bpp = px.len() as u32 / (w * h);
            q.write_texture(
                wgpu::TexelCopyTextureInfo { texture: &t, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                px,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * bpp), rows_per_image: Some(h) },
                wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            );
            t.create_view(&Default::default())
        };
        let smaa = chain.spatial == Some(Spatial::Smaa);
        let blank_depth = d
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("post blank depth"),
                size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: if depth_ms { chain.samples } else { 1 },
                dimension: wgpu::TextureDimension::D2,
                format: DEPTH,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | if depth_ms { wgpu::TextureUsages::RENDER_ATTACHMENT } else { wgpu::TextureUsages::empty() },
                view_formats: &[],
            })
            .create_view(&Default::default());
        let buffer = |label: &str, size: u64| {
            d.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false })
        };
        let pipes = Pipes {
            layout,
            pipes,
            linear: sampler(wgpu::FilterMode::Linear),
            nearest: sampler(wgpu::FilterMode::Nearest),
            blank: small("post blank", wgpu::TextureFormat::Rgba8Unorm, 1, 1, &[0, 0, 0, 0]),
            blank_depth,
            area: smaa.then(|| small("smaa area", wgpu::TextureFormat::Rg8Unorm, 160, 560, SMAA_AREA)),
            search: smaa.then(|| small("smaa search", wgpu::TextureFormat::R8Unorm, 66, 33, SMAA_SEARCH)),
            post_buf: buffer("post", std::mem::size_of::<PostUniform>() as u64),
            stage_buf: buffer("post stages", STAGES * STAGE_STRIDE),
        };
        Ok(Post { chain, passes, surface, pipes, targets: None, taa: Taa::default(), dense: 1.0, tone, depth_read: false, under: 0.0, sharpness, frame: 0, gi_slot: 0, prev_cam: None })
    }

    /// The scene's pictures for a scene of `size` and window of `output_size`, `dense` the pixels a point for the glow;
    /// made again when any changes (TAA then drops its kept frame).
    pub fn prepare(&mut self, d: &wgpu::Device, q: &wgpu::Queue, size: [u32; 2], output_size: [u32; 2], dense: f32) {
        if self.targets.as_ref().is_some_and(|t| t.size == size && t.output_size == output_size) && self.dense == dense {
            return;
        }
        self.dense = dense;
        self.taa.reset();
        self.prev_cam = None;
        let c = self.chain;
        let format = c.scene_format(self.surface);
        let post_size = if c.taau { output_size } else { size };
        let read_color = c.samples == 1;
        let color = picture(d, "scene", size, format, c.samples, read_color);
        let needs_resolved = c.samples > 1 && (c.lens || c.gtao || c.rtgi || c.ssr);
        let resolved = needs_resolved.then(|| picture(d, "scene resolved", size, format, 1, true));
        let depth = d
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("scene depth"),
                size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: c.samples,
                dimension: wgpu::TextureDimension::D2,
                format: DEPTH,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | if c.taa || c.gtao || c.rtgi || c.ssr || self.depth_read { wgpu::TextureUsages::TEXTURE_BINDING } else { wgpu::TextureUsages::empty() },
                view_formats: &[],
            })
            .create_view(&Default::default());
        let motion = c.needs_motion().then(|| picture(d, "motion vectors", size, HDR, 1, true));
        let half = [size[0].div_ceil(2), size[1].div_ceil(2)];
        // Ray-traced global illumination is the heaviest pass on high-resolution displays: cap its traced rays by
        // tracing at a coarser fraction of the scene when the picture is large, and let the bilateral upscale
        // reconstruct the full-resolution colour.
        let (gi_size, _) = c.gi_plan(size);
        let gi_raw = c.v2().then(|| {
            picture(d, "V2 raw bounce", gi_size, HDR, 1, true)
        });
        let guide_format = if c.v2() { HDR } else { RG16F };
        let ao_half: Vec<Picture> = match (c.gtao, c.rtao) {
            (false, _) => Vec::new(),
            (true, false) => vec![picture(d, "gtao half", half, RG16F, 1, true)],
            (true, true) => vec![picture(d, "rtao kept", half, HDR, 1, true), picture(d, "rtao kept", half, HDR, 1, true)],
        };
        let ao_out = (c.gtao && !c.ao_in_taa() && c.has_after_gtao()).then(|| picture(d, "gtao scene", size, format, 1, true));
        let gi_hist = c.rtgi.then(|| [picture(d, "rtgi half", gi_size, HDR, 1, true), picture(d, "rtgi half", gi_size, HDR, 1, true)]);
        let gi_depth = c.rtgi.then(|| [picture(d, "rtgi depth", gi_size, guide_format, 1, true), picture(d, "rtgi depth", gi_size, guide_format, 1, true)]);
        let gi_out = (c.rtgi && c.has_after_rtgi()).then(|| picture(d, "rtgi scene", size, format, 1, true));
        let pic = (c.scaled && !c.taau).then(|| picture(d, "picture", size, self.surface, 1, true));
        let needs_encoded = (c.lens || c.taa) && (c.spatial.is_some() || c.rcas);
        let encoded = needs_encoded.then(|| picture(d, "encoded", post_size, self.surface, 1, true));
        let history = c.taa.then(|| [picture(d, "taa steady", post_size, HDR, 1, true), picture(d, "taa steady", post_size, HDR, 1, true)]);
        let glow = glow_sizes(post_size[0], post_size[1], dense);
        let bright = c.lens.then(|| picture(d, "glow bright", glow[0], HDR, 1, true));
        let blur: Vec<[Picture; 2]> = if c.lens { glow.iter().map(|&s| [picture(d, "glow across", s, HDR, 1, true), picture(d, "glow down", s, HDR, 1, true)]).collect() } else { Vec::new() };
        let edges = (c.spatial == Some(Spatial::Smaa)).then(|| picture(d, "smaa edges", post_size, SMAA_FORMAT, 1, true));
        let weights = (c.spatial == Some(Spatial::Smaa)).then(|| picture(d, "smaa weights", post_size, SMAA_FORMAT, 1, true));

        // The stages' numbers: each blur's texel, direction and weights, the composite's factors.
        let mut stages = vec![0u8; (STAGES * STAGE_STRIDE) as usize];
        if c.lens {
            for (mip, s) in glow.iter().enumerate() {
                let g = gaussian(KERNELS[mip]);
                let mut weights = [[0f32; 4]; 3];
                for (i, w) in g.iter().enumerate() {
                    weights[i / 4][i % 4] = *w;
                }
                for vertical in [false, true] {
                    let dir = if vertical { [0.0, 1.0] } else { [1.0, 0.0] };
                    let su = StageUniform { size: [1.0 / s[0] as f32, 1.0 / s[1] as f32, dir[0], dir[1]], kernel: [KERNELS[mip], 0, 0, 0], weights, factors: [[0.0; 4]; 2] };
                    let at = (stage_slot(PostPass::Blur { mip: mip as u8, vertical }) * STAGE_STRIDE) as usize;
                    stages[at..at + std::mem::size_of::<StageUniform>()].copy_from_slice(bytemuck::bytes_of(&su));
                }
            }
            let f = bloom_factors(GLOW_RADIUS);
            let su = StageUniform { size: [0.0; 4], kernel: [0; 4], weights: [[0.0; 4]; 3], factors: [[f[0], f[1], f[2], f[3]], [f[4], 0.0, 0.0, 0.0]] };
            let at = (stage_slot(PostPass::Composite) * STAGE_STRIDE) as usize;
            stages[at..at + std::mem::size_of::<StageUniform>()].copy_from_slice(bytemuck::bytes_of(&su));
        }
        q.write_buffer(&self.pipes.stage_buf, 0, &stages);

        // The bind groups: what each pass reads, for each of the two ping-pong history slots being written.
        let p = &self.pipes;
        let scene_pic = resolved.as_ref().unwrap_or(&color);
        let after_ao_pic = ao_out.as_ref().unwrap_or(scene_pic);
        let after_gi_pic = gi_out.as_ref().unwrap_or(after_ao_pic);
        let group = |pass: PostPass, written: usize| {
            let ao_at = |slot: usize| &ao_half.get(slot % ao_half.len().max(1)).expect("GTAO half").view;
            let steady = history.as_ref().map(|h| &h[written].view);
            let lit = steady.unwrap_or(&after_gi_pic.view);
            let mut t: [&wgpu::TextureView; 6] = [&p.blank; 6];
            let mut depth_view = &p.blank_depth;
            match pass {
                PostPass::Gtao => {
                    // What the frames before found, and the trucks' motion vectors to find it by.
                    if c.rtao {
                        t[0] = ao_at(1 - written);
                        if let Some(m) = motion.as_ref() {
                            t[2] = &m.view;
                        }
                    }
                    depth_view = &depth;
                }
                PostPass::GtaoApply => {
                    t[0] = &scene_pic.view;
                    t[1] = ao_at(written);
                    depth_view = &depth;
                }
                PostPass::Rtgi if c.v2() => {
                    depth_view = &depth;
                }
                PostPass::GiDenoise => {
                    t[0] = &gi_raw.as_ref().unwrap().view;
                    t[1] = &gi_depth.as_ref().unwrap()[written].view;
                    t[2] = &gi_hist.as_ref().unwrap()[1 - written].view;
                    t[3] = &gi_depth.as_ref().unwrap()[1 - written].view;
                    t[4] = &motion.as_ref().unwrap().view;
                    depth_view = &depth;
                }
                PostPass::Rtgi => {
                    t[0] = &gi_hist.as_ref().expect("RTGI history")[1 - written].view;
                    t[1] = &gi_depth.as_ref().expect("RTGI depth")[1 - written].view;
                    if let Some(m) = motion.as_ref() {
                        t[2] = &m.view;
                    }
                    depth_view = &depth;
                }
                PostPass::RtgiApply => {
                    t[0] = &after_ao_pic.view;
                    t[1] = &gi_hist.as_ref().expect("RTGI history")[written].view;
                    t[2] = &gi_depth.as_ref().expect("RTGI depth")[written].view;
                    depth_view = &depth;
                }
                PostPass::Taa => {
                    t[0] = &after_gi_pic.view;
                    t[1] = &history.as_ref().expect("TAA's pictures")[1 - written].view;
                    if let Some(m) = motion.as_ref() {
                        t[2] = &m.view;
                    }
                    if c.ao_in_taa() {
                        t[3] = ao_at(written);
                    }
                    depth_view = &depth;
                }
                PostPass::Bright | PostPass::Final => {
                    t[0] = lit;
                    if pass == PostPass::Final {
                        t[1] = &blur[0][0].view;
                    }
                }
                PostPass::Blur { mip, vertical } => {
                    let m = mip as usize;
                    t[0] = match (m, vertical) {
                        (_, true) => &blur[m][0].view,
                        (0, false) => &bright.as_ref().expect("the bright pass").view,
                        (_, false) => &blur[m - 1][1].view,
                    };
                }
                PostPass::Composite => {
                    let v = |i: usize| &blur[i][1].view;
                    t = [v(0), v(1), &p.blank, v(2), v(3), v(4)];
                }
                PostPass::Fxaa | PostPass::SmaaEdges | PostPass::SmaaBlend => {
                    t[0] = encoded.as_ref().map(|e| &e.gamma).unwrap_or(&after_gi_pic.gamma);
                    if pass == PostPass::SmaaBlend {
                        t[1] = &weights.as_ref().expect("SMAA's weights").view;
                    }
                }
                PostPass::SmaaWeights => {
                    t[0] = &edges.as_ref().expect("SMAA's edges").view;
                    t[3] = p.area.as_ref().expect("SMAA's area texture");
                    t[4] = p.search.as_ref().expect("SMAA's search texture");
                }
                PostPass::Rcas => {
                    t[0] = &encoded.as_ref().expect("RCAS encoded input").gamma;
                }
                PostPass::Blit => {
                    t[0] = pic.as_ref().map(|p| &p.gamma).unwrap_or(&after_gi_pic.gamma);
                }
            }
            let slot = stage_slot(pass) * STAGE_STRIDE;
            let mut e = vec![
                wgpu::BindGroupEntry { binding: 0, resource: p.post_buf.as_entire_binding() },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &p.stage_buf, offset: slot, size: std::num::NonZeroU64::new(std::mem::size_of::<StageUniform>() as u64) }),
                },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&p.linear) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&p.nearest) },
            ];
            for (k, v) in t.iter().enumerate() {
                e.push(wgpu::BindGroupEntry { binding: 4 + k as u32, resource: wgpu::BindingResource::TextureView(v) });
            }
            e.push(wgpu::BindGroupEntry { binding: 10, resource: wgpu::BindingResource::TextureView(depth_view) });
            d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("post"), layout: &p.layout, entries: &e })
        };
        let groups = self.passes.iter().map(|&pass| (pass, [group(pass, 0), group(pass, 1)])).collect();
        self.targets = Some(Targets { size, output_size, color, resolved, depth, motion, ao_half, ao_out, gi_hist, gi_depth, gi_raw, gi_out, picture: pic, encoded, history, bright, blur, edges, weights, groups });
    }

    /// The scene's depth is read as a texture by the particles (renderer_particles.rs): the pictures are made again.
    pub fn read_depth(&mut self) {
        if !self.depth_read {
            self.depth_read = true;
            self.targets = None;
        }
    }

    /// The scene picture's depth (with the scene's samples).
    pub fn depth(&self) -> &wgpu::TextureView {
        &self.targets.as_ref().expect("prepared").depth
    }

    /// Single-sample readable scene color view (for SSR capture).
    pub fn scene_color_view(&self) -> &wgpu::TextureView {
        let t = self.targets.as_ref().expect("prepared");
        t.resolved.as_ref().map(|r| &r.view).unwrap_or(&t.color.view)
    }

    /// Per-object motion vector target view (`Rgba16Float`, `scene_size`) for both temporal modes.
    pub fn motion_view(&self) -> Option<&wgpu::TextureView> {
        self.targets.as_ref()?.motion.as_ref().map(|m| &m.view)
    }

    /// The scene picture's size.
    pub fn size(&self) -> [u32; 2] {
        self.targets.as_ref().map(|t| t.size).unwrap_or([1, 1])
    }

    /// The native output picture's size.
    pub fn output_size(&self) -> [u32; 2] {
        self.targets.as_ref().map(|t| t.output_size).unwrap_or([1, 1])
    }

    /// Where the world's pass and then the lamps' pass draw (`lamps`: the lamps are drawn after it), `out` and
    /// `out_gamma` the window's picture with and without the encoding. MSAA's samples resolve at the end of the last
    /// of the two: into the resolved picture when post/SSR reads it, else into the picture the window shows.
    pub fn attachments<'a>(&'a self, out: &'a wgpu::TextureView, out_gamma: &'a wgpu::TextureView, lamps: bool) -> (Attach<'a>, Attach<'a>) {
        let t = self.targets.as_ref().expect("prepared");
        let hdr = self.chain.lens;
        let world_view = &t.color.view;
        let lamp_view = if hdr { &t.color.view } else { &t.color.gamma };
        let (resolve, resolve_gamma) = if self.chain.samples == 1 {
            (None, None)
        } else if let Some(r) = &t.resolved {
            (Some(&r.view), Some(if hdr { &r.view } else { &r.gamma }))
        } else if let Some(p) = &t.picture {
            (Some(&p.view), Some(&p.gamma))
        } else {
            (Some(out), Some(out_gamma))
        };
        (Attach { view: world_view, resolve: if lamps { None } else { resolve } }, Attach { view: lamp_view, resolve: resolve_gamma })
    }

    /// The frame's numbers (`settle`'s, the lens's, GTAO's, TAAU/RCAS's): `proj` the current projection, `taa` TAA's
    /// matrices this frame, `motion_valid` whether the dynamic motion vector target holds this frame's velocities.
    /// `view` is the camera's, for the ray-traced ambient occlusion's points in the world (`cam_world`) where TAA does
    /// not give it. `unshifted_clouds`: the realistic sky's clouds, drawn without TAA's shift, are in the sky.
    #[allow(clippy::too_many_arguments)]
    pub fn write(&mut self, q: &wgpu::Queue, proj: Mat4, view: Mat4, taa: Option<TaaFrame>, motion_valid: bool, light: PostLight, unshifted_clouds: bool) {
        self.frame = self.frame.wrapping_add(1);
        if !self.chain.taa {
            self.gi_slot = 1 - self.gi_slot;
        }
        let size = self.size();
        let out_size = self.output_size();
        let [glow_from, glow_width, corners, brightest] = lens_numbers();
        let clean = self.chain.lens && !self.chain.taa;
        let taa_clean = self.chain.lens;
        let f = match taa {
            Some(tf) => {
                self.prev_cam = Some((proj * view, view));
                tf
            }
            None => {
                let (prev_view_proj, prev_view, keep) = match self.prev_cam {
                    Some((vp, v)) => (vp, v, 1.0),
                    None => (Mat4::IDENTITY, Mat4::IDENTITY, 0.0),
                };
                self.prev_cam = Some((proj * view, view));
                TaaFrame { inv_proj: proj.inverse(), cam_world: view.inverse(), prev_view_proj, prev_view, keep, shift: [0.0; 2] }
            }
        };
        let render_scale = (size[0] as f32 / out_size[0].max(1) as f32).clamp(0.25, 1.0);
        let temporal_frame = if self.chain.taa || self.chain.rtgi { (self.frame % 64) as f32 } else { 0.0 };
        let u = PostUniform {
            // The TAA pass cleans the raw scene through the lens; the lens's passes clean it where TAA has not.
            flags: [if self.chain.taa { taa_clean as u32 as f32 } else { clean as u32 as f32 }, self.tone as u32 as f32, corners, brightest],
            glow: [glow_from, glow_width, GLOW_STRENGTH * (1.0 - light.glow_cut), GLOW_RADIUS],
            texel: [1.0 / size[0] as f32, 1.0 / size[1] as f32, f.keep, self.under],
            taa: [TAA_DEPTH_FT as f32, TAA_DEPTH_SHARE as f32, 0.0, if self.chain.v2() { self.chain.gi_plan(size).1 as f32 } else { 0.0 }],
            inv_proj: f.inv_proj.to_cols_array(),
            cam_world: f.cam_world.to_cols_array(),
            prev_view_proj: f.prev_view_proj.to_cols_array(),
            prev_view: f.prev_view.to_cols_array(),
            proj: proj.to_cols_array(),
            extra: [self.sharpness, render_scale, temporal_frame, if motion_valid { 1.0 } else { 0.0 }],
            out_texel: [1.0 / out_size[0] as f32, 1.0 / out_size[1] as f32, out_size[0] as f32, out_size[1] as f32],
            gi_sun: light.sun,
            gi_sun_light: light.sun_light,
            gi_sky: light.sky,
            gi_ground: light.ground,
            sky: [f.shift[0], f.shift[1], unshifted_clouds as u32 as f32, self.chain.ao_phase(self.frame)],
        };
        q.write_buffer(&self.pipes.post_buf, 0, bytemuck::bytes_of(&u));
    }

    /// The passes, in order, into `out` (`out_gamma` without the encoding): the window's picture. Returns the draws.
    /// `rays` is the ray-traced passes' group 1 (rt.rs), for a chain with RTAO or RTGI.
    pub fn run(&self, encoder: &mut wgpu::CommandEncoder, out: &wgpu::TextureView, out_gamma: &wgpu::TextureView, timer: Option<&crate::timing::GpuTimer>, rays: Option<&wgpu::BindGroup>) -> u32 {
        let Some(t) = self.targets.as_ref() else { return 0 };
        let c = self.chain;
        let written = if c.taa { self.taa.slot } else { self.gi_slot };
        let mut draws = 0;
        for (pass, groups) in &t.groups {
            let pipe = self.pipes.pipes.iter().find(|(p, _)| std::mem::discriminant(p) == std::mem::discriminant(pass)).map(|(_, p)| p).expect("the pass's pipeline");
            let screen = |gamma: bool| -> &wgpu::TextureView {
                match &t.picture {
                    Some(p) => if gamma { &p.gamma } else { &p.view },
                    None => if gamma { out_gamma } else { out },
                }
            };
            let mut colour: Vec<&wgpu::TextureView> = Vec::new();
            match pass {
                PostPass::Gtao => colour.push(&t.ao_half[written % t.ao_half.len()].view),
                PostPass::GtaoApply => colour.push(t.ao_out.as_ref().map(|a| &a.view).unwrap_or_else(|| screen(false))),
                PostPass::Rtgi if c.v2() => {
                    colour.push(&t.gi_raw.as_ref().unwrap().view);
                    colour.push(&t.gi_depth.as_ref().unwrap()[written].view);
                }
                PostPass::GiDenoise => colour.push(&t.gi_hist.as_ref().unwrap()[written].view),
                PostPass::Rtgi => {
                    colour.push(&t.gi_hist.as_ref().expect("RTGI history")[written].view);
                    colour.push(&t.gi_depth.as_ref().expect("RTGI depth")[written].view);
                }
                PostPass::RtgiApply => colour.push(t.gi_out.as_ref().map(|g| &g.view).unwrap_or_else(|| screen(false))),
                PostPass::Taa => {
                    colour.push(&t.history.as_ref().expect("TAA's pictures")[written].view);
                    if !c.lens {
                        colour.push(t.encoded.as_ref().map(|e| &e.view).unwrap_or_else(|| screen(false)));
                    }
                }
                PostPass::Bright => colour.push(&t.bright.as_ref().expect("the bright pass").view),
                PostPass::Blur { mip, vertical } => colour.push(&t.blur[*mip as usize][*vertical as usize].view),
                PostPass::Composite => colour.push(&t.blur[0][0].view),
                PostPass::Final => colour.push(t.encoded.as_ref().map(|e| &e.view).unwrap_or_else(|| screen(false))),
                PostPass::Fxaa | PostPass::SmaaBlend => colour.push(screen(true)),
                PostPass::SmaaEdges => colour.push(&t.edges.as_ref().expect("SMAA's edges").view),
                PostPass::SmaaWeights => colour.push(&t.weights.as_ref().expect("SMAA's weights").view),
                PostPass::Rcas => colour.push(out_gamma),
                PostPass::Blit => colour.push(out_gamma),
            }
            let attachments: Vec<Option<wgpu::RenderPassColorAttachment>> = colour
                .iter()
                .map(|view| {
                    Some(wgpu::RenderPassColorAttachment {
                        view,
                        depth_slice: None,
                        resolve_target: None,
                        // Every point is written (SMAA's edges where there are any: the rest must start clear), so a clear costs
                        // the least on a tiled chip.
                        // The occlusion's picture starts open (1, far), so a pass with nothing drawn shuts nothing off.
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(if matches!(pass, PostPass::Gtao) { wgpu::Color { r: 1.0, g: 1.0e4, b: 0.0, a: 1.0 } } else { wgpu::Color::TRANSPARENT }),
                            store: wgpu::StoreOp::Store,
                        },
                    })
                })
                .collect();
            let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("post"),
                color_attachments: &attachments,
                depth_stencil_attachment: None,
                timestamp_writes: timer.and_then(|t| {
                    t.begin(match pass {
                        PostPass::Gtao => crate::timing::AO,
                        PostPass::GtaoApply => crate::timing::AO_APPLY,
                        PostPass::Taa => crate::timing::TAA,
                        PostPass::Bright | PostPass::Blur { .. } | PostPass::Composite => crate::timing::GLOW,
                        PostPass::Final => crate::timing::FINAL,
                        _ => crate::timing::POST,
                    })
                }),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            rp.set_pipeline(pipe);
            rp.set_bind_group(0, &groups[written], &[]);
            if (c.rtao && matches!(pass, PostPass::Gtao)) || (c.rtgi && matches!(pass, PostPass::Rtgi)) {
                let Some(r) = rays else { continue };
                rp.set_bind_group(1, r, &[]);
            }
            rp.draw(0..3, 0..1);
            draws += 1;
        }
        draws
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use omc_rules::settings::Settings;

    #[test]
    fn gi_modes_round_trip_and_schedule() {
        for quality in 0..=4 {
            for aa in [AaChoice::Msaa, AaChoice::Taa, AaChoice::Smaa, AaChoice::Off] {
                let settings = Settings { aa, rt_gi: true, rt_gi_quality: quality, ..Default::default() };
                let mut loaded = Settings::from_json(&settings.to_json());
                let c = chain(loaded.clone());
                assert!(c.rtgi && c.gi_quality == quality);
                assert_eq!(c.passes().contains(&PostPass::GiDenoise), quality > 0);
                if quality > 0 {
                    assert!(c.passes().starts_with(&[PostPass::Rtgi, PostPass::GiDenoise, PostPass::RtgiApply]));
                    assert_eq!(c.gi_plan([2880, 1620]).1, quality as u32);
                }
                loaded.rt_gi = false;
                assert!(!chain(loaded).passes().contains(&PostPass::Rtgi));
            }
        }
    }

    fn chain(s: Settings) -> Chain {
        Chain::new(&RenderVisuals::from_settings(&s, true), [1920, 1080], |_, _| true, wgpu::TextureFormat::Bgra8UnormSrgb)
    }

    #[test]
    fn ao_has_independent_history_with_and_without_gi() {
        for aa in [AaChoice::Off, AaChoice::Msaa, AaChoice::Taa, AaChoice::Smaa] {
            for rt_gi in [false, true] {
                let c = chain(Settings { aa, rt_gi, rt_ambient_occlusion: true, ..Default::default() });
                assert!(c.rtao && c.needs_motion());
                assert_eq!(c.ao_phase(31), 31.0);
                assert_eq!(c.ao_phase(32), 0.0);
                assert_eq!(c.ao_phase(33), 1.0);
            }
        }
        let raster = chain(Settings { aa: AaChoice::Off, ambient_occlusion: true, ..Default::default() });
        assert!(!raster.needs_motion());
        assert_eq!(raster.ao_phase(7), 0.0);
    }

    /// The ambient occlusion by rays runs in GTAO's passes, in their place.
    #[test]
    fn ray_traced_occlusion_takes_gtaos_passes() {
        let rt = chain(Settings { aa: AaChoice::Off, rt_ambient_occlusion: true, ..Default::default() });
        assert!(rt.gtao && rt.rtao && !rt.direct());
        assert_eq!(rt.passes(), [PostPass::Gtao, PostPass::GtaoApply]);
        let both = chain(Settings { aa: AaChoice::Off, ambient_occlusion: true, rt_ambient_occlusion: true, ..Default::default() });
        assert_eq!(both.passes(), [PostPass::Gtao, PostPass::GtaoApply]);
        let plain = Chain::new(&RenderVisuals::from_settings(&Settings { aa: AaChoice::Off, rt_ambient_occlusion: true, ..Default::default() }, true).traced(false), [1920, 1080], |_, _| true, wgpu::TextureFormat::Bgra8UnormSrgb);
        assert!(both.rtao && !plain.gtao && !plain.rtao && plain.direct());
    }

    #[test]
    fn off_and_msaa_draw_straight_and_the_rest_in_order() {
        let off = chain(Settings { aa: AaChoice::Off, ..Default::default() });
        assert!(off.direct());
        assert!(off.passes().is_empty());
        let msaa = chain(Settings::default());
        assert_eq!(msaa.samples, 4);
        assert!(!msaa.direct() && msaa.passes().is_empty());
        assert_eq!(chain(Settings { aa: AaChoice::Fxaa, ..Default::default() }).passes(), [PostPass::Fxaa]);
        assert_eq!(chain(Settings { aa: AaChoice::Smaa, render_scale: 0.5, ..Default::default() }).passes(), [PostPass::SmaaEdges, PostPass::SmaaWeights, PostPass::SmaaBlend, PostPass::Blit]);
        let lens = chain(Settings { aa: AaChoice::Taa, lens_effects: true, ..Default::default() }).passes();
        assert_eq!(lens.len(), 1 + 1 + 2 * MIPS + 2 + 3);
        assert_eq!(chain(Settings { aa: AaChoice::Taa, ..Default::default() }).passes(),
            [PostPass::Taa, PostPass::SmaaEdges, PostPass::SmaaWeights, PostPass::SmaaBlend]);
        assert!(lens.ends_with(&[PostPass::SmaaEdges, PostPass::SmaaWeights, PostPass::SmaaBlend]));
        assert_eq!((lens[0], lens[1], lens[lens.len() - 4]), (PostPass::Taa, PostPass::Bright, PostPass::Final));
        // Auto through the lens is FXAA after the final pass.
        let auto = chain(Settings { lens_effects: true, ..Default::default() });
        assert_eq!(auto.samples, 1);
        assert_eq!(auto.passes().last(), Some(&PostPass::Fxaa));
        // MSAA through the lens: the half float picture with four samples.
        assert_eq!(chain(Settings { aa: AaChoice::Msaa, lens_effects: true, ..Default::default() }).samples, 4);
        // A format that does not take two samples takes four.
        let big = Chain::new(&RenderVisuals::from_settings(&Settings::default(), true), [3840, 2160], |_, n| n != 2, wgpu::TextureFormat::Bgra8UnormSrgb);
        assert_eq!(big.samples, 4);
        assert_eq!(scene_size([1920, 1080], 0.66), [1267, 713]);
        assert_eq!(scene_size([1920, 1080], 1.0), [1920, 1080]);
    }

    #[test]
    fn rtgi_ray_density_scales_down_on_large_pictures() {
        assert_eq!(rtgi_divisor([1280, 720]), 2);
        assert_eq!(rtgi_divisor([1920, 1080]), 4);
        assert_eq!(rtgi_divisor([2560, 1600]), 6);
        assert_eq!(rtgi_divisor([3024, 1964]), 6);
        assert_eq!(rtgi_divisor([3840, 2160]), 8);
    }

    #[test]
    fn gtao_taau_rcas_and_ssr_chains_wire_in_order() {
        // GTAO alone runs half-res horizon integration then bilateral apply.
        let gtao = chain(Settings { aa: AaChoice::Off, ambient_occlusion: true, ..Default::default() });
        assert!(!gtao.direct() && !gtao.depth_ms());
        assert_eq!(gtao.passes(), [PostPass::Gtao, PostPass::GtaoApply]);

        // GTAO with MSAA uses multisampled depth.
        let gtao_msaa = chain(Settings { aa: AaChoice::Msaa, ambient_occlusion: true, ..Default::default() });
        assert_eq!(gtao_msaa.samples, 4);
        assert!(gtao_msaa.depth_ms());
        assert_eq!(gtao_msaa.passes(), [PostPass::Gtao, PostPass::GtaoApply]);

        // TAAU replaces MSAA/spatial AA and bilinear Blit with native-res TAA + RCAS.
        let taau = chain(Settings { aa: AaChoice::Msaa, taau: true, render_scale: 0.66, sharpness: 50, ..Default::default() });
        assert_eq!(taau.samples, 1);
        assert!(taau.taa && taau.taau && taau.rcas && taau.spatial.is_none());
        assert_eq!(taau.passes(), [PostPass::Taa, PostPass::Rcas]);

        // TAAU with sharpness 0 omits RCAS.
        let taau_unsharp = chain(Settings { taau: true, render_scale: 0.75, sharpness: 0, ..Default::default() });
        assert!(!taau_unsharp.rcas);
        assert_eq!(taau_unsharp.passes(), [PostPass::Taa]);

        // Full stack: GTAO + TAAU + Lens + RCAS + SSR. TAA lays the occlusion on: no pass of its own.
        let full = chain(Settings { ambient_occlusion: true, taau: true, lens_effects: true, enhanced_water: true, screen_space_reflections: true, render_scale: 0.75, sharpness: 60, ..Default::default() });
        assert!(full.ao_in_taa());
        let passes = full.passes();
        assert_eq!(passes[0], PostPass::Gtao);
        assert_eq!(passes[1], PostPass::Taa);
        assert_eq!(passes[2], PostPass::Bright);
        assert!(!passes.contains(&PostPass::GtaoApply));
        assert_eq!(passes[passes.len() - 2], PostPass::Final);
        assert_eq!(passes[passes.len() - 1], PostPass::Rcas);
        assert!(!passes.contains(&PostPass::Blit));

        // SSR alone (with water on) keeps scene offscreen and copies out via Blit.
        let ssr_only = chain(Settings { aa: AaChoice::Off, enhanced_water: true, screen_space_reflections: true, ..Default::default() });
        assert!(!ssr_only.direct() && ssr_only.ssr);
        assert_eq!(ssr_only.passes(), [PostPass::Blit]);

        // SSR with neither Reflective water nor Rain puddles pays nothing.
        let ssr_noop = chain(Settings { aa: AaChoice::Off, screen_space_reflections: true, ..Default::default() });
        assert!(ssr_noop.direct() && !ssr_noop.ssr);
        assert!(ssr_noop.passes().is_empty());
    }
}
