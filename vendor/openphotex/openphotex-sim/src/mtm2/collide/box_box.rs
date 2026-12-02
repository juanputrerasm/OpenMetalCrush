//! Port of `src/sim/mtm2/collide/box-box.ts`: a box against a box (MTM2_PHYSICS.md §14.21): the mover's corners
//! against the base's faces. The base is ground for the mover; nothing pushes it and no force passes between them.

use crate::mtm2::collide::faces::{depth_inside, face_normal, nearest_face, HULL_ORDER};
use crate::mtm2::collide::r#box::SimBox;
use crate::mtm2::constants::Mtm2Rules;
use crate::cp4::coll_shape::ray_query;
use crate::cp4::truck_tri::triangle_box;
use crate::mtm2::math::{hypot3, to_body, to_world};

/// The pair test of two boxes, `first` listed before `second` (§14.21). The mover is `second` when it is dynamic,
/// else `first`; nothing happens when neither is.
pub fn collide_boxes(first: &mut SimBox, second: &mut SimBox, dt: f64, rules: Option<&Mtm2Rules>) {
    if !first.dynamic && !second.dynamic {
        return;
    }
    let (dx, dy, dz) = (first.pos[0] - second.pos[0], first.pos[1] - second.pos[1], first.pos[2] - second.pos[2]);
    let reach = first.radius + second.radius;
    if dx * dx + dy * dy + dz * dz >= reach * reach {
        return;
    }
    let (mv, base) = if second.dynamic { (second, &*first) } else { (first, &*second) };
    let bm = base.matrix;
    let rel = [mv.pos[0] - base.pos[0], mv.pos[1] - base.pos[1], mv.pos[2] - base.pos[2]];
    let origin = to_body(&bm, rel[0] - mv.vel[0] * dt, rel[1] - mv.vel[1] * dt, rel[2] - mv.vel[2] * dt);
    // Community Patch 4 casts the corners at the base's triangles (boxOnTri, CP4_EXE_ANALYSIS.md 11.8).
    let tri = if rules.is_some_and(|r| r.triangles.as_ref().is_some_and(|t| t.box_on_tri)) && triangle_box(base, rules) {
        base.shape.as_deref()
    } else {
        None
    };
    for i in 0..8 {
        let c = to_world(&mv.matrix, mv.points[i * 3], mv.points[i * 3 + 1], mv.points[i * 3 + 2]);
        let cur = to_body(&bm, rel[0] + c[0], rel[1] + c[1], rel[2] + c[2]);
        let d = [cur[0] - origin[0], cur[1] - origin[1], cur[2] - origin[2]];
        let l = hypot3(d[0], d[1], d[2]);
        let dir = if l == 0.0 { [0.0, 1.0, 0.0] } else { [d[0] / l, d[1] / l, d[2] / l] };
        if let (Some(shape), true) = (tri, l > 0.0) {
            let Some(hit) = ray_query(shape, &origin, &dir, l) else { continue };
            let depth = hit.normal[0] * (hit.point[0] - cur[0])
                + hit.normal[1] * (hit.point[1] - cur[1])
                + hit.normal[2] * (hit.point[2] - cur[2]);
            if !(mv.depths[i] < depth) {
                continue;
            }
            mv.depths[i] = depth;
            mv.normals[i * 3..i * 3 + 3].copy_from_slice(&to_world(&bm, hit.normal[0], hit.normal[1], hit.normal[2]));
            mv.force[1] += 0.01;
            continue;
        }
        let Some(face) = nearest_face(&base.half, &origin, &dir, true, &HULL_ORDER) else { continue };
        let depth = depth_inside(&base.half, &cur, face);
        if !(mv.depths[i] < depth) {
            continue;
        }
        mv.depths[i] = depth;
        let n = face_normal(face);
        mv.normals[i * 3..i * 3 + 3].copy_from_slice(&to_world(&bm, n[0], n[1], n[2]));
        mv.force[1] += 0.01;
    }
}
