//! The truck parts that change as it is drawn, ported from OpenMTM2 `src/render/truck-object.js`: the bars and shocks
//! drawn as ribbons facing the eye and the driveshafts stretched between the transfer case and each axle
//! (`ribbons`, the suspension part of `update`, with game/suspension.js), and a body's own vertices once crash damage
//! has dented it (`dent`, `repair`: the dents are made by the app, the body is uploaded again only when it changes).

use crate::renderer::{material_vertex, Draw, FrameInput, Instance, PipeKey, Vertex};
use crate::scene::{TruckFlag, TruckRibbons};
use crate::truck::TruckPose;
use glam::{Mat4, Quat, Vec3};
use omc_rules::evo_suspension::{evo_suspension_quads, quad_normal, EvoSuspension};
use omc_rules::suspension::{ribbon_corners, ribbon_normal, suspension_parts, AxleNow, BAR_HALF_WIDTH_FT, SHOCK_HALF_WIDTH_FT};
use std::collections::HashMap;

/// How near the eye a truck's bars, shocks and driveshafts are drawn, feet: past it they are under a point wide on a
/// 1080 line picture (`FINE_PARTS_FT`).
pub const FINE_PARTS_FT: f32 = 300.0;

/// The eye in the body's own game axes (the scene's z mirrored), from the body's scene matrix.
pub(crate) fn eye_in_body(body: &Mat4, eye: Vec3) -> [f64; 3] {
    let l = body.inverse().transform_point3(eye);
    [l.x as f64, l.y as f64, -l.z as f64]
}

fn axles_now(pose: &TruckPose, hubs: &[[f64; 3]; 4]) -> [AxleNow; 2] {
    std::array::from_fn(|k| AxleNow { z: hubs[k * 2][2], travel: pose.axle(k).1, articulation: pose.axle(k).0 })
}

/// Each driveshaft's matrix in the body's scene frame: at the shaft's middle, its +z turned along it, stretched to its
/// length.
pub(crate) fn shaft_matrices(pose: &TruckPose, hubs: &[[f64; 3]; 4], r: &TruckRibbons) -> [Mat4; 2] {
    let parts = suspension_parts(&axles_now(pose, hubs), r.axlebar, r.driveshaft);
    std::array::from_fn(|k| {
        let s = parts.shafts[k];
        let mid = Vec3::new(((s.from[0] + s.to[0]) / 2.0) as f32, ((s.from[1] + s.to[1]) / 2.0) as f32, (-(s.from[2] + s.to[2]) / 2.0) as f32);
        let up = Vec3::new((s.to[0] - s.from[0]) as f32, (s.to[1] - s.from[1]) as f32, (-(s.to[2] - s.from[2])) as f32).normalize_or(Vec3::Z);
        Mat4::from_scale_rotation_translation(Vec3::new(1.0, 1.0, s.length.max(0.01) as f32), Quat::from_rotation_arc(Vec3::Z, up), mid)
    })
}

/// The bars' and shocks' ribbons in the body's scene frame, seen from `eye` (body game axes): six vertices a ribbon,
/// the bars' then the shocks'. A `lost` axle's (front, rear) are folded to nothing.
pub(crate) fn ribbon_vertices(pose: &TruckPose, hubs: &[[f64; 3]; 4], r: &TruckRibbons, eye: [f64; 3], lost: [bool; 2]) -> (Vec<Vertex>, Vec<Vertex>) {
    if let Some(evo) = &r.evo {
        return evo_vertices(pose, hubs, r, evo, eye, lost);
    }
    let parts = suspension_parts(&axles_now(pose, hubs), r.axlebar, r.driveshaft);
    const UV: [[f32; 2]; 4] = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    let strip = |list: &[[[f64; 3]; 2]], half: f64, mat: &crate::scene::Material| -> Vec<Vertex> {
        let mut out = Vec::with_capacity(list.len() * 6);
        // The parts come axle by axle, front first.
        for (i, &[a, b]) in list.iter().enumerate() {
            if lost[usize::from(i >= list.len() / 2)] {
                continue;
            }
            let c = ribbon_corners(a, b, half, eye);
            let n = ribbon_normal(a, b, eye);
            let normal = Some([n[0] as f32, n[1] as f32, -n[2] as f32]);
            let v = |k: usize| material_vertex(mat, [c[k][0] as f32, c[k][1] as f32, -c[k][2] as f32], UV[k], normal, [255; 4]);
            out.extend([v(0), v(1), v(2), v(0), v(2), v(3)]);
        }
        out
    };
    (strip(&parts.bars, BAR_HALF_WIDTH_FT, &r.bar), strip(&parts.shocks, SHOCK_HALF_WIDTH_FT, &r.shock))
}

/// A 4x4 Evolution truck's suspension in the body's scene frame, as `ribbon_vertices` gives an MTM truck's: its bars'
/// pieces, then all the others.
fn evo_vertices(pose: &TruckPose, hubs: &[[f64; 3]; 4], r: &TruckRibbons, evo: &EvoSuspension, eye: [f64; 3], lost: [bool; 2]) -> (Vec<Vertex>, Vec<Vertex>) {
    let (mut bars, mut rest) = (Vec::new(), Vec::new());
    for q in evo_suspension_quads(evo, &axles_now(pose, hubs)) {
        if q.axle.is_some_and(|k| lost[k]) {
            continue;
        }
        let n = quad_normal(&q, eye);
        let normal = Some([n[0] as f32, n[1] as f32, -n[2] as f32]);
        let mat = if q.bar { &r.bar } else { &r.shock };
        let v = |k: usize| material_vertex(mat, [q.corners[k][0] as f32, q.corners[k][1] as f32, -q.corners[k][2] as f32], q.uv[k], normal, [255; 4]);
        let out = if q.bar { &mut bars } else { &mut rest };
        out.extend([v(0), v(1), v(2), v(0), v(2), v(3)]);
    }
    (bars, rest)
}

/// The frame's flags (`RaceDraw::flags`; truck-flags.js) with the ribbons: each truck's in its body's frame, in an instance
/// of their own (neither the body's gloss nor its grime), those of one picture one draw. `flags_of` gives a model's.
pub(crate) fn draw_flags<'a>(f: &FrameInput, bodies: &[Option<Mat4>], flags_of: impl Fn(usize) -> &'a [TruckFlag], capacity: usize, inst: &mut Vec<Instance>, draws: &mut Vec<(usize, PipeKey, u32, u32, u32)>, verts: &mut Vec<Vertex>) {
    let mut on: Option<(usize, u32)> = None;
    for s in f.race.flags {
        let Some(body) = bodies.get(s.truck).copied().flatten().filter(|_| f.race.inside != Some(s.truck)) else { continue };
        let Some(flag) = f.trucks.get(s.truck).and_then(|d| flags_of(d.model).get(s.flag)) else { continue };
        let slot = match on {
            Some((truck, slot)) if truck == s.truck => slot,
            _ if inst.len() >= capacity => return,
            _ => {
                inst.push(Instance { model: body.to_cols_array(), info: [0; 4] });
                inst.len() as u32 - 1
            }
        };
        on = Some((s.truck, slot));
        let first = verts.len() as u32;
        verts.extend(flag_vertices(flag, &s.positions, &s.normals));
        let count = verts.len() as u32 - first;
        let array = flag.material.texture.map_or(0, |t| t.array as usize + 1);
        let key = PipeKey::two_sided();
        match draws.last_mut() {
            Some(d) if (d.0, d.1, d.4) == (array, key, slot) && d.2 + d.3 == first => d.3 += count,
            _ => draws.push((array, key, first, count, slot)),
        }
    }
}

/// A flag's triangles from its sheet's vertices.
fn flag_vertices(flag: &TruckFlag, positions: &[[f32; 3]], normals: &[[f32; 3]]) -> Vec<Vertex> {
    use omc_rules::flag_cloth::{triangles, uv, VERTICES};
    if positions.len() != VERTICES || normals.len() != VERTICES {
        return Vec::new();
    }
    let vertex = |i: usize| {
        let at = uv(i);
        material_vertex(&flag.material, positions[i], std::array::from_fn(|k| flag.inset[k] + at[k] * (1.0 - 2.0 * flag.inset[k])), Some(normals[i]), [255; 4])
    };
    triangles().map(vertex).collect()
}

/// The frame's ribbons in one vertex buffer, and the dented bodies, by the truck's place in the frame's list.
#[derive(Default)]
pub(crate) struct TruckParts {
    pub ribbons: Option<(wgpu::Buffer, u64)>,
    /// A dented truck's body: its model and its vertices on the GPU.
    pub dented: HashMap<usize, (usize, wgpu::Buffer)>,
    /// Each dented body's generation, counted up as it is dented again (the rays' structure of it, rt.rs).
    pub dent_gens: HashMap<usize, u64>,
    /// The parts that came off dented (`Renderer::set_loose_part`), by their number: their own vertices.
    pub loose: HashMap<u64, wgpu::Buffer>,
    /// This frame's loose parts drawn from those: the instance, the number, the truck model and the part.
    pub loose_now: Vec<(u32, u64, usize, usize)>,
    /// The dented bodies' vertices are read by the rays' structures (rt.rs): with `BLAS_INPUT`.
    pub blas_input: bool,
}

impl TruckParts {
    /// Writes the frame's ribbon vertices, growing the buffer when they do not fit.
    pub fn write_ribbons(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, verts: &[Vertex]) {
        if verts.is_empty() {
            return;
        }
        let bytes: &[u8] = bytemuck::cast_slice(verts);
        let need = bytes.len() as u64;
        if self.ribbons.as_ref().is_none_or(|(_, cap)| *cap < need) {
            let cap = need.next_power_of_two().max(16 * 1024);
            let b = device.create_buffer(&wgpu::BufferDescriptor { label: Some("truck ribbons"), size: cap, usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
            self.ribbons = Some((b, cap));
        }
        if let Some((b, _)) = &self.ribbons {
            queue.write_buffer(b, 0, bytes);
        }
    }

    /// Truck `index`'s body as dented (`positions` and `normals`, scene feet), from its model's vertices as loaded
    /// (`template`); `None` puts it back as built.
    pub fn set_body(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, index: usize, model: usize, template: &[Vertex], body: Option<(&[f32], &[f32])>) {
        let Some((positions, normals)) = body else {
            self.dented.remove(&index);
            return;
        };
        let verts = moved(template, positions, normals);
        let bytes: &[u8] = bytemuck::cast_slice(&verts);
        *self.dent_gens.entry(index).or_default() += 1;
        match self.dented.get(&index) {
            Some((m, b)) if *m == model && b.size() == bytes.len() as u64 => queue.write_buffer(b, 0, bytes),
            _ => {
                let usage = wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST | if self.blas_input { wgpu::BufferUsages::BLAS_INPUT } else { wgpu::BufferUsages::empty() };
                let b = device.create_buffer(&wgpu::BufferDescriptor { label: Some("dented body"), size: bytes.len().max(4) as u64, usage, mapped_at_creation: false });
                queue.write_buffer(&b, 0, bytes);
                self.dented.insert(index, (model, b));
            }
        }
    }

    /// Loose part `id` with the vertices it came off with (`template` its own as loaded).
    pub fn set_loose(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, id: u64, template: &[Vertex], positions: &[f32], normals: &[f32]) {
        let verts = moved(template, positions, normals);
        let bytes: &[u8] = bytemuck::cast_slice(&verts);
        if bytes.is_empty() {
            return;
        }
        let b = device.create_buffer(&wgpu::BufferDescriptor { label: Some("loose part"), size: bytes.len() as u64, usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        queue.write_buffer(&b, 0, bytes);
        self.loose.insert(id, b);
    }
}

/// `template` with its places and normals replaced.
fn moved(template: &[Vertex], positions: &[f32], normals: &[f32]) -> Vec<Vertex> {
    let mut verts = template.to_vec();
    for (i, v) in verts.iter_mut().enumerate() {
        if let Some(p) = positions.get(i * 3..i * 3 + 3) {
            v.pos = [p[0], p[1], p[2]];
        }
        if let Some(n) = normals.get(i * 3..i * 3 + 3) {
            v.normal = [n[0], n[1], n[2]];
        }
    }
    verts
}

/// The draws of indices `part` (in the body's mesh) among the body's (`body`, whose neighbours were joined as one).
pub(crate) fn part_draws(body: &[Draw], part: &std::ops::Range<u32>) -> Vec<Draw> {
    let Some(first) = body.iter().map(|dr| dr.first_index).min() else { return Vec::new() };
    let (from, to) = (first + part.start, first + part.end);
    body.iter()
        .filter_map(|dr| {
            let (a, b) = (dr.first_index.max(from), (dr.first_index + dr.index_count).min(to));
            (a < b).then(|| Draw { first_index: a, index_count: b - a, ..*dr })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::Material;

    #[test]
    fn a_parts_draws_are_cut_from_the_bodys() {
        let dr = |first_index, index_count, array| Draw { array, key: Default::default(), first_index, index_count, base_vertex: 7 };
        // The body starts at index 100: its frame 0..30 and a part 30..60, the first draw over both.
        let body = [dr(100, 45, 1), dr(145, 15, 2)];
        let cut: Vec<_> = part_draws(&body, &(30..60)).iter().map(|d| (d.array, d.first_index, d.index_count, d.base_vertex)).collect();
        assert_eq!(cut, vec![(1, 130, 15, 7), (2, 145, 15, 7)]);
        assert!(part_draws(&body, &(30..30)).is_empty());
        assert!(part_draws(&[], &(0..3)).is_empty());
    }

    #[test]
    fn ribbons_and_shafts_of_a_truck_at_rest() {
        let pose = TruckPose { axles: [(0.0, -3.8), (0.0, -3.8)], matrix: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0], ..Default::default() };
        let hubs = [[3.0, -3.8, 6.1], [-3.0, -3.8, 6.1], [3.0, -3.8, -5.5], [-3.0, -3.8, -5.5]];
        let r = TruckRibbons { axlebar: [1.28125, -3.15625, -0.113281], driveshaft: [0.0, -2.45625, -0.113281], bar: Material::default(), shock: Material::default(), evo: None };
        let (bars, shocks) = ribbon_vertices(&pose, &hubs, &r, [0.0, 8.0, -30.0], [false; 2]);
        assert_eq!((bars.len(), shocks.len()), (24, 48));
        // Without its front axle, half of them.
        let (bars, shocks) = ribbon_vertices(&pose, &hubs, &r, [0.0, 8.0, -30.0], [true, false]);
        assert_eq!((bars.len(), shocks.len()), (12, 24));
        // A 4x4 Evolution truck's own: all with the shock's texture.
        let types = omc_rules::evo_suspension::SuspensionTypes::default();
        let evo = TruckRibbons { evo: Some(omc_rules::evo_suspension::own_suspension(types, &hubs, 1.0, None)), ..r };
        let (bars, rest) = ribbon_vertices(&pose, &hubs, &evo, [0.0, 8.0, -30.0], [false; 2]);
        assert_eq!((bars.len(), rest.len()), (0, 29 * 6));
        let [front, _] = shaft_matrices(&pose, &hubs, &r);
        // The front shaft reaches from the transfer case to the axle: its middle between them, mirrored in z.
        let mid = front.transform_point3(Vec3::ZERO);
        assert!((mid.z + (6.1 - 0.113281) as f32 / 2.0).abs() < 1e-4);
        let tip = front.transform_point3(Vec3::new(0.0, 0.0, 0.5));
        assert!((tip.z + 6.1).abs() < 1e-3 && (tip.y + 3.8).abs() < 1e-3);
    }
}
