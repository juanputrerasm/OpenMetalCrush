//! Port of `src/sim/cp4/surface-mesh.ts`: Community Patch 4's surface meshes (OpenMTM2 docs/CP4_EXE_ANALYSIS.md 5 and
//! 11.9; its author published no source code): a model with a .SRF gives its faces a surface type, and a tire on them
//! grips by that type.
//!
//! The lookup casts a ray from 4 ft above the queried point 10 ft down into the surface boxes, keeps up to four hits
//! on faces whose up component is at least 0.25 (untyped faces are skipped), and takes the hit nearest the queried
//! height. The terrain wins when that hit is more than 1/4 ft below the terrain and the terrain is nearer. The host
//! chooses the boxes (CP4: at most 64 static boxes; section 5).
//!
//! The TS sets `tireSurface` on the ground in place; here `SurfaceMeshGround` wraps the ground and keeps its own copy
//! of the boxes (static props: they never move; their shapes are shared).

use crate::mtm2::collide::ramp::SimRamp;
use crate::mtm2::collide::r#box::SimBox;
use crate::mtm2::constants::Mtm2Rules;
use crate::cp4::coll_shape::{ray_query, shape_usable, V3};
use crate::mtm2::math::to_body;
use crate::mtm2::world::ground::Mtm2Ground;

/// Untyped faces (no .SRF entry matched): skipped by the lookup.
pub const UNTYPED_SURFACE: i16 = -2;
/// CP4 keeps at most this many surface boxes (64 until beta 0.54 hotfix 4, 8,192 since; sections 5 and 21).
pub const MAX_SURFACE_BOXES: usize = 8192;

/// The typed face under (x, y, z): its type value and height, or None.
pub fn surface_mesh_hit(boxes: &[SimBox], x: f64, y: f64, z: f64) -> Option<(i32, f64)> {
    let mut best: Option<(i32, f64)> = None;
    for b in boxes {
        let Some(sh) = b.shape.as_deref() else { continue };
        if !shape_usable(Some(sh)) {
            continue;
        }
        let Some(types) = &sh.surface_types else { continue };
        let (dx, dz) = (x - b.pos[0], z - b.pos[2]);
        if dx * dx + dz * dz > b.radius * b.radius {
            continue;
        }
        let bm = &b.matrix;
        let mut o: V3 = to_body(bm, dx, y + 4.0 - b.pos[1], dz);
        let dir = to_body(bm, 0.0, -1.0, 0.0);
        let mut left = 10.0;
        let mut k = 0;
        while k < 4 && left > 0.0 {
            let Some(hit) = ray_query(sh, &o, &dir, left) else { break };
            let t = types.get(hit.tri).copied().unwrap_or(0);
            // The up component of the face, in the world.
            let ny = bm[3] * hit.normal[0] + bm[4] * hit.normal[1] + bm[5] * hit.normal[2];
            let hy = y + 4.0 - (10.0 - left) - hit.t;
            if t != UNTYPED_SURFACE && ny.abs() >= 0.25 && best.map_or(true, |bst| (hy - y).abs() < (bst.1 - y).abs()) {
                best = Some((t as i32, hy));
            }
            // Step past this face and look again.
            let step_t = hit.t + 0.05;
            o = [o[0] + dir[0] * step_t, o[1] + dir[1] * step_t, o[2] + dir[2] * step_t];
            left -= step_t;
            k += 1;
        }
    }
    best
}

/// A ground with CP4's surface meshes for the tires' grip (`withSurfaceMeshes`).
#[derive(Debug, Clone)]
pub struct SurfaceMeshGround<G: Mtm2Ground> {
    pub base: G,
    pub boxes: Vec<SimBox>,
}

/// Whether a box can be a surface box: a usable shape with surface types.
fn surface_candidate(b: &SimBox) -> bool {
    shape_usable(b.shape.as_deref()) && b.shape.as_ref().is_some_and(|s| s.surface_types.is_some())
}

/// Give a ground CP4's surface meshes. `limit`: how many of the usable typed boxes count, in their order; CP4 takes
/// the first 8,192 (MAX_SURFACE_BOXES; 64 before beta 0.54 hotfix 4) and ignores the rest. A host may pass more. The
/// boxes are copied: mark the host's own with `register_surface_boxes` first (the TS marks them here).
pub fn with_surface_meshes<G: Mtm2Ground>(base: G, boxes: &[SimBox], limit: usize) -> SurfaceMeshGround<G> {
    let list: Vec<SimBox> = boxes.iter().filter(|b| surface_candidate(b)).take(limit).cloned().collect();
    SurfaceMeshGround { base, boxes: list }
}

/// Mark the boxes `with_surface_meshes` keeps (the same `limit`) as surface boxes (`SimBox::surface_box`), the others
/// not: a tire on one gets beta 0.54 hotfix 4's full support (21). The TS's `withSurfaceMeshes` does this itself.
pub fn register_surface_boxes(boxes: &mut [SimBox], limit: usize) {
    let mut left = limit;
    for b in boxes.iter_mut() {
        b.surface_box = left > 0 && surface_candidate(b);
        if b.surface_box {
            left -= 1;
        }
    }
}

impl<G: Mtm2Ground> Mtm2Ground for SurfaceMeshGround<G> {
    fn height(&self, x: f64, z: f64) -> f64 {
        self.base.height(x, z)
    }
    fn normal(&self, x: f64, z: f64, out: &mut [f64; 3]) {
        self.base.normal(x, z, out)
    }
    fn surface(&self, x: f64, y: f64, z: f64) -> i32 {
        self.base.surface(x, y, z)
    }
    fn tire_surface(&self, x: f64, y: f64, z: f64) -> Option<i32> {
        if self.boxes.is_empty() {
            return None;
        }
        let Some((value, hy)) = surface_mesh_hit(&self.boxes, x, y, z) else { return Some(self.surface(x, y, z)) };
        let h = self.height(x, z);
        if hy < h - 0.25 && (h - y).abs() < (hy - y).abs() {
            return Some(self.surface(x, y, z));
        }
        Some(value)
    }
    fn water_level_ft(&self) -> Option<f64> {
        self.base.water_level_ft()
    }
    fn water_level_at(&self, x: f64, z: f64) -> Option<f64> {
        self.base.water_level_at(x, z)
    }
    fn weather(&self) -> i32 {
        self.base.weather()
    }
    fn ramps(&self) -> &[SimRamp] {
        self.base.ramps()
    }
    fn rules(&self) -> Option<&Mtm2Rules> {
        self.base.rules()
    }
    fn world_ft(&self) -> Option<f64> {
        self.base.world_ft()
    }
}
