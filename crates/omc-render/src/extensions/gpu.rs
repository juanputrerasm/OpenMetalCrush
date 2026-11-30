//! The extension modes' drawing on the GPU (OpenMTM2 `src/render/extensions/`, three.js's meshes and sprites there):
//! the lit meshes (party-scene.js's boards and rails, combat-scene.js's shards, parts and loose wheels), the glass
//! (Soccer's ball walls), the sprites (combat-scene.js's smoke, flames and flashes), the arrow over a truck
//! (it-marker.js) and Time Attack's see-through ghost truck (race.js `ghostTruck`). Each pipeline is built while the
//! track loads and only when the race's mode draws it (`Needs`); a race without a mode builds none. Drawn in the world's
//! pass after the tire debris: the solid meshes, the ghost, the glass and the sprites, then the arrow over everything.

use crate::shader::{Shaders, EXTENSIONS};
use bytemuck::{Pod, Zeroable};

const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// The ghost laid over what is behind it at its opacity (race.js `opacity: 0.35`), the blend constant, whatever the
/// material's own alpha.
const GHOST: wgpu::BlendState = wgpu::BlendState {
    color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Constant, dst_factor: wgpu::BlendFactor::OneMinusConstant, operation: wgpu::BlendOperation::Add },
    alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
};
/// The ghost's opacity.
pub const GHOST_OPACITY: f64 = 0.35;
/// Most lit instances a frame (combat-scene.js `MOST_SHARDS` 700, `MOST_PARTS` 24, the boards and loose wheels).
pub const MOST_LIT: usize = 1024;
/// Most sprites a frame (`MOST_PUFFS` 160 and the flashes).
pub const MOST_SPRITES: usize = 256;
/// Most arrow vertices (the outline's triangles twice).
pub const MOST_MARKER: usize = 64;

/// What a race's mode draws, so only those pipelines are built (render/extensions/loader.js `createExtensionScene`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Needs {
    /// Hockey's boards and Soccer's walls (party-scene.js).
    pub boards: bool,
    /// Soccer's ball walls as glass.
    pub glass: bool,
    /// Combat's (and Loose Wheels') debris, parts, wheels and smoke (combat-scene.js).
    pub combat: bool,
    /// The arrow over a truck (it-marker.js).
    pub marker: bool,
    /// Time Attack's ghost truck.
    pub ghost: bool,
}

impl Needs {
    pub fn any(&self) -> bool {
        self.boards || self.glass || self.combat || self.marker || self.ghost
    }
}

/// The meshes the lit pipeline draws, each made once (three.js's geometries in party-scene.js and combat-scene.js).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Mesh {
    /// `BoxGeometry(1, 1, 1)`, scaled by its matrix (the boards and rails).
    Box,
    /// `PlaneGeometry(1, 1)` in the XY plane (a shard).
    Plane,
    /// A shock: `CylinderGeometry(0.22, 0.22, 3.2, 8)` turned to lie along x.
    Shock,
    /// A piece of axle bar: `BoxGeometry(4.5, 0.4, 0.4)`.
    Bar,
    /// A whole axle beam: `CylinderGeometry(0.35, 0.35, 8.5, 10)` along x.
    Axle,
    /// Its differential: `SphereGeometry(0.9, 10, 8)`.
    Diff,
    /// A loose wheel with no tire model to copy: `CylinderGeometry(3, 3, 1.5, 12)` along x.
    Wheel,
}

const MESHES: [Mesh; 7] = [Mesh::Box, Mesh::Plane, Mesh::Shock, Mesh::Bar, Mesh::Axle, Mesh::Diff, Mesh::Wheel];

/// A lit mesh's vertex.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable, Default, PartialEq)]
pub struct LitVertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
}

/// A lit instance: its matrix (scene feet, column-major) and colour (linear RGB, opacity).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable, Default, PartialEq)]
pub struct LitInstance {
    pub model: [f32; 16],
    pub colour: [f32; 4],
}

/// A sprite: its middle (scene feet) and side, its colour (linear) and opacity.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable, Default, PartialEq)]
pub struct SpriteInstance {
    pub place: [f32; 4],
    pub colour: [f32; 4],
}

/// An arrow's vertex: scene feet and colour (linear, opacity).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable, Default, PartialEq)]
pub struct MarkerVertex {
    pub pos: [f32; 3],
    pub colour: [f32; 4],
}

/// One frame of what the mode draws (scene feet), as the app's extension scene gives it.
#[derive(Debug, Clone, Default)]
pub struct ExtensionFrame {
    /// The solid lit meshes, by mesh.
    pub lit: Vec<(Mesh, LitInstance)>,
    /// The glass boxes (unlit, see-through, both sides).
    pub glass: Vec<LitInstance>,
    /// Smoke drawn over what is behind it, and flames and flashes added to it (`AdditiveBlending`).
    pub sprites: Vec<SpriteInstance>,
    pub glows: Vec<SpriteInstance>,
    /// The arrow's triangles, its dark rim first.
    pub marker: Vec<MarkerVertex>,
}

fn cylinder(r: f32, h: f32, segs: u32) -> Vec<LitVertex> {
    // Along y, then turned to lie along x (`rotateZ(Math.PI / 2)`: y goes to -x).
    let mut out = Vec::new();
    let turn = |p: [f32; 3]| [-p[1], p[0], p[2]];
    for k in 0..segs {
        let a0 = k as f32 / segs as f32 * std::f32::consts::TAU;
        let a1 = (k + 1) as f32 / segs as f32 * std::f32::consts::TAU;
        let (s0, c0, s1, c1) = (a0.sin(), a0.cos(), a1.sin(), a1.cos());
        let side = |s: f32, c: f32, y: f32| LitVertex { pos: turn([r * s, y, r * c]), normal: turn([s, 0.0, c]) };
        let (h2, l2) = (h / 2.0, -h / 2.0);
        out.extend([side(s0, c0, h2), side(s0, c0, l2), side(s1, c1, l2), side(s0, c0, h2), side(s1, c1, l2), side(s1, c1, h2)]);
        let cap = |y: f32, n: f32| {
            let v = |p: [f32; 3]| LitVertex { pos: turn(p), normal: turn([0.0, n, 0.0]) };
            [v([0.0, y, 0.0]), v([r * s0, y, r * c0]), v([r * s1, y, r * c1])]
        };
        out.extend(cap(h2, 1.0));
        let mut b = cap(l2, -1.0);
        b.swap(1, 2);
        out.extend(b);
    }
    out
}

fn cuboid(w: f32, h: f32, d: f32) -> Vec<LitVertex> {
    let (x, y, z) = (w / 2.0, h / 2.0, d / 2.0);
    let mut out = Vec::new();
    // Each face: its normal and two axes across it (counter-clockwise seen from outside).
    let faces: [([f32; 3], [f32; 3], [f32; 3]); 6] = [
        ([1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]),
        ([-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
        ([0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
        ([0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
        ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        ([0.0, 0.0, -1.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
    ];
    for (n, u, v) in faces {
        let p = |a: f32, b: f32| LitVertex { pos: [(n[0] + u[0] * a + v[0] * b) * x, (n[1] + u[1] * a + v[1] * b) * y, (n[2] + u[2] * a + v[2] * b) * z], normal: n };
        out.extend([p(-1.0, -1.0), p(1.0, -1.0), p(1.0, 1.0), p(-1.0, -1.0), p(1.0, 1.0), p(-1.0, 1.0)]);
    }
    out
}

fn sphere(r: f32, w: u32, h: u32) -> Vec<LitVertex> {
    let at = |i: u32, j: u32| {
        let (u, v) = (i as f32 / w as f32 * std::f32::consts::TAU, j as f32 / h as f32 * std::f32::consts::PI);
        let n = [-(u.cos()) * v.sin(), v.cos(), u.sin() * v.sin()];
        LitVertex { pos: [n[0] * r, n[1] * r, n[2] * r], normal: n }
    };
    let mut out = Vec::new();
    for j in 0..h {
        for i in 0..w {
            let (a, b, c, d) = (at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1));
            out.extend([a, d, b, b, d, c]);
        }
    }
    out
}

pub(crate) fn mesh_vertices(m: Mesh) -> Vec<LitVertex> {
    match m {
        Mesh::Box => cuboid(1.0, 1.0, 1.0),
        Mesh::Plane => {
            let v = |x: f32, y: f32| LitVertex { pos: [x, y, 0.0], normal: [0.0, 0.0, 1.0] };
            vec![v(-0.5, -0.5), v(0.5, -0.5), v(0.5, 0.5), v(-0.5, -0.5), v(0.5, 0.5), v(-0.5, 0.5)]
        }
        Mesh::Shock => cylinder(0.22, 3.2, 8),
        Mesh::Bar => cuboid(4.5, 0.4, 0.4),
        Mesh::Axle => cylinder(0.35, 8.5, 10),
        Mesh::Diff => sphere(0.9, 10, 8),
        Mesh::Wheel => cylinder(3.0, 1.5, 12),
    }
}

/// The extension scene's pipelines and buffers for one race.
pub struct ExtensionGpu {
    lit: Option<wgpu::RenderPipeline>,
    glass: Option<wgpu::RenderPipeline>,
    sprite: Option<wgpu::RenderPipeline>,
    glow: Option<wgpu::RenderPipeline>,
    marker: Option<wgpu::RenderPipeline>,
    ghost: Option<wgpu::RenderPipeline>,
    ghost_two_sided: Option<wgpu::RenderPipeline>,
    meshes: wgpu::Buffer,
    /// Each mesh's first vertex and count in `meshes`.
    ranges: Vec<(Mesh, u32, u32)>,
    lit_buf: wgpu::Buffer,
    sprite_buf: wgpu::Buffer,
    marker_buf: wgpu::Buffer,
    /// This frame's runs: lit (mesh, first instance, count), the glass's, the sprites', the glows', the arrow's.
    lit_runs: Vec<(Mesh, u32, u32)>,
    glass_run: (u32, u32),
    sprite_count: u32,
    glow_count: u32,
    marker_count: u32,
    /// The meshes' vertices until `write_meshes` sends them.
    pending: Option<Vec<LitVertex>>,
}

impl ExtensionGpu {
    /// For the world's pictures (`format`, `samples`, `defines`), with the world's layouts (`view_layout` alone for the
    /// mode's own meshes, `world_layout` the view and the art for the ghost). Only what `needs` asks is built, each
    /// pipeline on a thread of its own (`shader::parallel`).
    #[allow(clippy::too_many_arguments)]
    pub fn new(d: &wgpu::Device, shaders: &mut Shaders, view_layout: &wgpu::BindGroupLayout, world_layout: &wgpu::PipelineLayout, defines: &[&'static str], world_defines: &[&'static str], format: wgpu::TextureFormat, samples: u32, needs: Needs) -> Result<ExtensionGpu, String> {
        let module = shaders.module(d, EXTENSIONS, defines)?;
        // The ghost is the trucks' own world shader (gloss, pools and all), its colour laid over at 0.35 (`opacity`).
        let world = if needs.ghost { Some(shaders.module(d, crate::shader::WORLD, world_defines)?) } else { None };
        let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("extension scene"), bind_group_layouts: &[Some(view_layout)], immediate_size: 0 });
        #[derive(Clone, Copy, PartialEq)]
        enum Kind {
            Lit,
            Glass,
            Sprite,
            Glow,
            Marker,
            Ghost,
            GhostTwoSided,
        }
        let mut kinds = Vec::new();
        if needs.boards || needs.combat {
            kinds.push(Kind::Lit);
        }
        if needs.glass {
            kinds.push(Kind::Glass);
        }
        if needs.combat {
            kinds.extend([Kind::Sprite, Kind::Glow]);
        }
        if needs.marker {
            kinds.push(Kind::Marker);
        }
        if needs.ghost {
            kinds.extend([Kind::Ghost, Kind::GhostTwoSided]);
        }
        static LIT_V: [wgpu::VertexAttribute; 2] = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3];
        static LIT_I: [wgpu::VertexAttribute; 5] = wgpu::vertex_attr_array![2 => Float32x4, 3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4];
        static SPRITE: [wgpu::VertexAttribute; 2] = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4];
        static MARKER: [wgpu::VertexAttribute; 2] = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x4];
        let over = wgpu::BlendState::ALPHA_BLENDING;
        let make = |k: Kind| {
            let lit_vb = [
                Some(wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<LitVertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &LIT_V }),
                Some(wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<LitInstance>() as u64, step_mode: wgpu::VertexStepMode::Instance, attributes: &LIT_I }),
            ];
            let sprite_vb = [Some(wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<SpriteInstance>() as u64, step_mode: wgpu::VertexStepMode::Instance, attributes: &SPRITE })];
            let marker_vb = [Some(wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<MarkerVertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &MARKER })];
            let world_vb = [Some(crate::renderer::world_vertex_layout())];
            let (label, vs, fs, buffers, layout, blend, write, compare, cull): (_, _, _, &[Option<wgpu::VertexBufferLayout>], _, _, _, _, _) = match k {
                Kind::Lit => ("extension meshes", "vs_lit", "fs_lit", &lit_vb, &pl, None, true, wgpu::CompareFunction::Less, None),
                Kind::Glass => ("extension glass", "vs_lit", "fs_glass", &lit_vb, &pl, Some(over), false, wgpu::CompareFunction::LessEqual, None),
                Kind::Sprite => ("extension smoke", "vs_sprite", "fs_sprite", &sprite_vb, &pl, Some(over), false, wgpu::CompareFunction::LessEqual, None),
                Kind::Glow => ("extension flames", "vs_sprite", "fs_sprite", &sprite_vb, &pl, Some(crate::renderer::ADDITIVE), false, wgpu::CompareFunction::LessEqual, None),
                // `depthTest: false, depthWrite: false`: over everything.
                Kind::Marker => ("extension arrow", "vs_marker", "fs_marker", &marker_vb, &pl, Some(over), false, wgpu::CompareFunction::Always, None),
                // The truck's materials cloned see-through (`transparent`, `depthWrite: false`), their own sides.
                Kind::Ghost => ("time attack ghost", "vs_main", "fs_main", &world_vb, world_layout, Some(GHOST), false, wgpu::CompareFunction::LessEqual, Some(wgpu::Face::Back)),
                Kind::GhostTwoSided => ("time attack ghost, two-sided", "vs_main", "fs_main", &world_vb, world_layout, Some(GHOST), false, wgpu::CompareFunction::LessEqual, None),
            };
            let module = if matches!(k, Kind::Ghost | Kind::GhostTwoSided) { world.as_ref().unwrap_or(&module) } else { &module };
            d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(layout),
                vertex: wgpu::VertexState { module, entry_point: Some(vs), compilation_options: Default::default(), buffers },
                primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, front_face: wgpu::FrontFace::Ccw, cull_mode: cull, ..Default::default() },
                depth_stencil: Some(wgpu::DepthStencilState { format: DEPTH, depth_write_enabled: Some(write), depth_compare: Some(compare), stencil: Default::default(), bias: Default::default() }),
                multisample: wgpu::MultisampleState { count: samples, ..Default::default() },
                fragment: Some(wgpu::FragmentState { module, entry_point: Some(fs), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format, blend, write_mask: wgpu::ColorWrites::ALL })] }),
                multiview_mask: None,
                cache: crate::pipeline_cache::get(d),
            })
        };
        let built: Vec<(Kind, wgpu::RenderPipeline)> = crate::shader::parallel(kinds.clone(), |k| (k, make(k)));
        let take = |k: Kind| built.iter().find(|(b, _)| *b == k).map(|(_, p)| p.clone());
        let mut verts = Vec::new();
        let mut ranges = Vec::new();
        if needs.boards || needs.combat || needs.glass {
            for m in MESHES {
                let v = mesh_vertices(m);
                ranges.push((m, verts.len() as u32, v.len() as u32));
                verts.extend(v);
            }
        }
        let buf = |label: &str, size: usize, usage: wgpu::BufferUsages| d.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size: size.max(16) as u64, usage: usage | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let v = wgpu::BufferUsages::VERTEX;
        let meshes = buf("extension meshes", verts.len() * std::mem::size_of::<LitVertex>(), v);
        let lit_n = if needs.boards || needs.combat || needs.glass { MOST_LIT } else { 0 };
        let lit_buf = buf("extension instances", lit_n * std::mem::size_of::<LitInstance>(), v);
        let sprite_buf = buf("extension sprites", if needs.combat { MOST_SPRITES * 2 } else { 0 } * std::mem::size_of::<SpriteInstance>(), v);
        let marker_buf = buf("extension arrow", if needs.marker { MOST_MARKER } else { 0 } * std::mem::size_of::<MarkerVertex>(), v);
        Ok(ExtensionGpu {
            lit: take(Kind::Lit),
            glass: take(Kind::Glass),
            sprite: take(Kind::Sprite),
            glow: take(Kind::Glow),
            marker: take(Kind::Marker),
            ghost: take(Kind::Ghost),
            ghost_two_sided: take(Kind::GhostTwoSided),
            meshes,
            ranges,
            lit_buf,
            sprite_buf,
            marker_buf,
            lit_runs: Vec::new(),
            glass_run: (0, 0),
            sprite_count: 0,
            glow_count: 0,
            marker_count: 0,
            pending: Some(verts),
        })
    }

    /// Writes the meshes, which never change, once after `new`.
    pub fn write_meshes(&mut self, q: &wgpu::Queue) {
        if let Some(v) = self.pending.take().filter(|v| !v.is_empty()) {
            q.write_buffer(&self.meshes, 0, bytemuck::cast_slice(&v));
        }
    }

    /// Sends a frame to the GPU for the next draw.
    pub fn upload(&mut self, q: &wgpu::Queue, f: &ExtensionFrame) {
        let mut lit: Vec<(Mesh, LitInstance)> = if self.lit.is_some() { f.lit.clone() } else { Vec::new() };
        lit.sort_by_key(|(m, _)| *m);
        let glass: &[LitInstance] = if self.glass.is_some() { &f.glass } else { &[] };
        let room = MOST_LIT.saturating_sub(glass.len());
        lit.truncate(room);
        self.lit_runs.clear();
        let mut all: Vec<LitInstance> = Vec::with_capacity(lit.len() + glass.len());
        for (m, inst) in &lit {
            match self.lit_runs.last_mut() {
                Some(r) if r.0 == *m => r.2 += 1,
                _ => self.lit_runs.push((*m, all.len() as u32, 1)),
            }
            all.push(*inst);
        }
        self.glass_run = (all.len() as u32, glass.len().min(MOST_LIT - all.len()) as u32);
        all.extend(glass.iter().take(self.glass_run.1 as usize));
        if !all.is_empty() {
            q.write_buffer(&self.lit_buf, 0, bytemuck::cast_slice(&all));
        }
        if self.sprite.is_some() {
            let s = f.sprites.len().min(MOST_SPRITES);
            let g = f.glows.len().min(MOST_SPRITES);
            let mut both: Vec<SpriteInstance> = f.sprites[..s].to_vec();
            both.extend_from_slice(&f.glows[..g]);
            if !both.is_empty() {
                q.write_buffer(&self.sprite_buf, 0, bytemuck::cast_slice(&both));
            }
            self.sprite_count = s as u32;
            self.glow_count = g as u32;
        }
        if self.marker.is_some() {
            let n = f.marker.len().min(MOST_MARKER) / 3 * 3;
            if n > 0 {
                q.write_buffer(&self.marker_buf, 0, bytemuck::cast_slice(&f.marker[..n]));
            }
            self.marker_count = n as u32;
        }
    }

    fn range(&self, m: Mesh) -> Option<(u32, u32)> {
        self.ranges.iter().find(|r| r.0 == m).map(|r| (r.1, r.2))
    }

    /// The solid meshes (boards, shards, parts, loose wheels), in the world's pass (`view_group` the world's view bind
    /// group); returns the draws.
    pub fn draw_solid(&self, pass: &mut wgpu::RenderPass, view_group: &wgpu::BindGroup) -> u32 {
        let Some(p) = &self.lit else { return 0 };
        if self.lit_runs.is_empty() {
            return 0;
        }
        pass.set_pipeline(p);
        pass.set_bind_group(0, view_group, &[]);
        pass.set_vertex_buffer(0, self.meshes.slice(..));
        pass.set_vertex_buffer(1, self.lit_buf.slice(..));
        let mut draws = 0;
        for &(m, first, count) in &self.lit_runs {
            if let Some((v0, vn)) = self.range(m) {
                pass.draw(v0..v0 + vn, first..first + count);
                draws += 1;
            }
        }
        draws
    }

    /// What is seen through (the glass, the smoke, then the flames and flashes), after the ghost.
    pub fn draw_blended(&self, pass: &mut wgpu::RenderPass, view_group: &wgpu::BindGroup) -> u32 {
        let mut draws = 0;
        pass.set_bind_group(0, view_group, &[]);
        if let (Some(p), (first, count)) = (&self.glass, self.glass_run) {
            if count > 0 {
                if let Some((v0, vn)) = self.range(Mesh::Box) {
                    pass.set_pipeline(p);
                    pass.set_vertex_buffer(0, self.meshes.slice(..));
                    pass.set_vertex_buffer(1, self.lit_buf.slice(..));
                    pass.draw(v0..v0 + vn, first..first + count);
                    draws += 1;
                }
            }
        }
        if let (Some(p), true) = (&self.sprite, self.sprite_count > 0) {
            pass.set_pipeline(p);
            pass.set_vertex_buffer(0, self.sprite_buf.slice(..));
            pass.draw(0..6, 0..self.sprite_count);
            draws += 1;
        }
        if let (Some(p), true) = (&self.glow, self.glow_count > 0) {
            pass.set_pipeline(p);
            pass.set_vertex_buffer(0, self.sprite_buf.slice(..));
            pass.draw(0..6, self.sprite_count..self.sprite_count + self.glow_count);
            draws += 1;
        }
        draws
    }

    /// The arrow, last, over everything (`renderOrder` 998 and 999).
    pub fn draw_marker(&self, pass: &mut wgpu::RenderPass, view_group: &wgpu::BindGroup) -> u32 {
        let (Some(p), true) = (&self.marker, self.marker_count > 0) else { return 0 };
        pass.set_pipeline(p);
        pass.set_bind_group(0, view_group, &[]);
        pass.set_vertex_buffer(0, self.marker_buf.slice(..));
        pass.draw(0..self.marker_count, 0..1);
        1
    }

    /// The ghost's pipeline for a part (its sides, `double_sided`), where the race has one.
    pub fn ghost_pipeline(&self, double_sided: bool) -> Option<&wgpu::RenderPipeline> {
        if double_sided { self.ghost_two_sided.as_ref() } else { self.ghost.as_ref() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_meshes_are_whole_triangles() {
        for m in MESHES {
            let v = mesh_vertices(m);
            assert!(!v.is_empty() && v.len().is_multiple_of(3), "{m:?}");
            assert!(v.iter().all(|p| (p.normal[0].powi(2) + p.normal[1].powi(2) + p.normal[2].powi(2) - 1.0).abs() < 1e-4), "{m:?}");
        }
        // A cylinder lies along x once turned.
        let shock = mesh_vertices(Mesh::Shock);
        let reach = shock.iter().map(|p| p.pos[0].abs()).fold(0.0, f32::max);
        assert!((reach - 1.6).abs() < 1e-5);
    }
}
