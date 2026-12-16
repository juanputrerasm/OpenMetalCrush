//! The truck parts that change as it is drawn, ported from OpenMTM2 `src/render/truck-object.js`: the bars and shocks
//! drawn as ribbons facing the eye and the driveshafts stretched between the transfer case and each axle
//! (`ribbons`, the suspension part of `update`, with game/suspension.js), and a body's own vertices once crash damage
//! has dented it (`dent`, `repair`: the dents are made by the app, the body is uploaded again only when it changes).

use crate::renderer::{material_vertex, Vertex};
use crate::scene::TruckRibbons;
use crate::truck::TruckPose;
use glam::{Mat4, Quat, Vec3};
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
    std::array::from_fn(|k| AxleNow { z: hubs[k * 2][2], travel: pose.axles[k].1, articulation: pose.axles[k].0 })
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
/// the bars' then the shocks'.
pub(crate) fn ribbon_vertices(pose: &TruckPose, hubs: &[[f64; 3]; 4], r: &TruckRibbons, eye: [f64; 3]) -> (Vec<Vertex>, Vec<Vertex>) {
    let parts = suspension_parts(&axles_now(pose, hubs), r.axlebar, r.driveshaft);
    const UV: [[f32; 2]; 4] = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    let strip = |list: &[[[f64; 3]; 2]], half: f64, mat: &crate::scene::Material| -> Vec<Vertex> {
        let mut out = Vec::with_capacity(list.len() * 6);
        for &[a, b] in list {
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

/// The frame's ribbons in one vertex buffer, and the dented bodies, by the truck's place in the frame's list.
#[derive(Default)]
pub(crate) struct TruckParts {
    pub ribbons: Option<(wgpu::Buffer, u64)>,
    /// A dented truck's body: its model and its vertices on the GPU.
    pub dented: HashMap<usize, (usize, wgpu::Buffer)>,
    /// Each dented body's generation, counted up as it is dented again (the rays' structure of it, rt.rs).
    pub dent_gens: HashMap<usize, u64>,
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
        let mut verts = template.to_vec();
        for (i, v) in verts.iter_mut().enumerate() {
            if let Some(p) = positions.get(i * 3..i * 3 + 3) {
                v.pos = [p[0], p[1], p[2]];
            }
            if let Some(n) = normals.get(i * 3..i * 3 + 3) {
                v.normal = [n[0], n[1], n[2]];
            }
        }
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::Material;

    #[test]
    fn ribbons_and_shafts_of_a_truck_at_rest() {
        let pose = TruckPose { axles: [(0.0, -3.8), (0.0, -3.8)], matrix: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0], ..Default::default() };
        let hubs = [[3.0, -3.8, 6.1], [-3.0, -3.8, 6.1], [3.0, -3.8, -5.5], [-3.0, -3.8, -5.5]];
        let r = TruckRibbons { axlebar: [1.28125, -3.15625, -0.113281], driveshaft: [0.0, -2.45625, -0.113281], bar: Material::default(), shock: Material::default() };
        let (bars, shocks) = ribbon_vertices(&pose, &hubs, &r, [0.0, 8.0, -30.0]);
        assert_eq!((bars.len(), shocks.len()), (24, 48));
        let [front, _] = shaft_matrices(&pose, &hubs, &r);
        // The front shaft reaches from the transfer case to the axle: its middle between them, mirrored in z.
        let mid = front.transform_point3(Vec3::ZERO);
        assert!((mid.z + (6.1 - 0.113281) as f32 / 2.0).abs() < 1e-4);
        let tip = front.transform_point3(Vec3::new(0.0, 0.0, 0.5));
        assert!((tip.z + 6.1).abs() < 1e-3 && (tip.y + 3.8).abs() < 1e-3);
    }
}
