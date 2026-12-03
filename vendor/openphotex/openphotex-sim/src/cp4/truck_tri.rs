//! Port of `src/sim/cp4/truck-tri.ts`: Community Patch 4's truck against a box's triangles (OpenMTM2
//! docs/CP4_EXE_ANALYSIS.md 11.4-11.8; its author published no source code, this is our reading of the binary).
//!
//! CP4 keeps MTM2's contact model (the deepest support wins at the tire, contacts 13 to 16, the push-out and the hull
//! solver) and swaps the four box-face routines of collide/truck_box.rs for queries against the model's triangles:
//! hull points, the wheel's support (nine spokes, a cylinder, a short hold), the tire's wall contact and the box's
//! corners against the wheels. Everything is in the game frame: feet, body x right, y up, z forward; a box's
//! triangles are in its own frame about its position.
//!
//! The TS keeps the cylinder's hold slots in a module-level WeakMap keyed by the box and the tire object. Here each
//! box keeps its slots (`SimBox::holds`), keyed by the tire's address: a truck state that is moved in memory between
//! ticks (not the usual case: trucks stay in their Vec) starts its holds afresh. Beta 0.54 hotfix 2's entry trackers
//! on a keyframed shape (`SimBox::kf_trackers`) are kept the same way, keyed by the truck state's address.

use crate::mtm2::collide::faces::{depth_inside, face_normal, nearest_face, HULL_ORDER};
use crate::mtm2::collide::r#box::{Hold, SimBox};
pub use crate::mtm2::collide::truck_pair::truck_mass;
use crate::mtm2::collide::truck_pair::{last_hub, push_point, touched, Pair, Touch, V3};
use crate::mtm2::constants::{Mtm2Rules, TriangleCollisionRules};
use crate::cp4::coll_shape::{
    cylinder_query, point_distance, ray_query, shape_usable, CollShape, ShapeCorners,
};
use crate::cp4::kf_shape::{
    create_kf_tracker, keyframed_entry_contact, keyframed_part_entry, keyframed_point_velocity, update_kf_tracker,
    KfTracker,
};
use crate::mtm2::truck::state::{set_contact_vel, set_support_vel};
use std::sync::Arc;
use crate::mtm2::math::{hypot2, hypot3, max, min, to_body, to_world, unit};
use crate::mtm2::truck::params::Mtm2TruckParams;
use crate::mtm2::truck::state::Mtm2TruckState;

fn dot(a: &[f64; 3], b: &[f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn sub3(a: &V3, b: &V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// Whether a box takes the triangle path under these rules (11.2).
pub fn triangle_box(b: &SimBox, rules: Option<&Mtm2Rules>) -> bool {
    let Some(rules) = rules else { return false };
    rules.collision_mode == Some(1)
        && rules.triangles.is_some()
        && !b.ground
        && b.box_type != -1
        && shape_usable(b.shape.as_deref())
}

fn shape_of(b: &SimBox) -> &CollShape {
    b.shape.as_deref().expect("a triangle box has a shape")
}

/// The box's height, ft (box +0x6C), and whether it is a small prop for a tire of radius `r` (11.1).
fn box_height(b: &SimBox) -> f64 {
    b.half[1] * 2.0
}

fn small_prop(b: &SimBox, rules: &Mtm2Rules, r: f64) -> bool {
    let h = box_height(b);
    h > 0.0 && h < rules.small_prop_ratio.unwrap_or(2.0) * r
}

// ---------- keyframed boxes (beta 0.54 hotfix 2, section 20) ----------

/// The box's keyframed shape when it has one (a handle, so the box stays free to borrow).
fn kf_shape(b: &SimBox) -> Option<Arc<CollShape>> {
    b.shape.as_ref().filter(|s| s.kf.is_some()).cloned()
}

/// The surface's world velocity at `cur` (box frame) on triangle `tri` of a keyframed box (CP4 0x140572530, 20.5): the
/// box's rotation of the shape's own motion there, plus the box's velocity and turn at the point when the box moves.
/// None when there is none.
fn surface_velocity(b: &SimBox, kf: &CollShape, tri: usize, cur: &V3) -> Option<V3> {
    let mut own = keyframed_point_velocity(kf, tri, cur);
    let moving = b.vel[0] != 0.0 || b.vel[1] != 0.0 || b.vel[2] != 0.0;
    let [p, q, r] = b.rates;
    if moving {
        own[0] += q * cur[2] - r * cur[1];
        own[1] += r * cur[0] - p * cur[2];
        own[2] += p * cur[1] - q * cur[0];
    }
    let mut w = to_world(&b.matrix, own[0], own[1], own[2]);
    if moving {
        for k in 0..3 {
            w[k] += b.vel[k];
        }
    }
    if w[0] != 0.0 || w[1] != 0.0 || w[2] != 0.0 { Some(w) } else { None }
}

/// The key a truck's trackers are kept by on a box: the truck state's address.
fn truck_key(s: &Mtm2TruckState) -> usize {
    s as *const Mtm2TruckState as usize
}

/// Each truck's entry trackers on this box (20.6), by probe: 0 the reference point, 1..12 the hull points, 13..16 the
/// hubs.
fn trackers_of(b: &mut SimBox, truck: usize) -> &mut Vec<(u32, KfTracker)> {
    let i = match b.kf_trackers.iter().position(|(k, _)| *k == truck) {
        Some(i) => i,
        None => {
            b.kf_trackers.push((truck, Vec::new()));
            b.kf_trackers.len() - 1
        }
    };
    &mut b.kf_trackers[i].1
}

/// Bring probe `key`'s tracker to this physics frame at `p` (box frame); the tracker, inside a part or not.
fn track(s: &Mtm2TruckState, b: &mut SimBox, kf: &CollShape, key: u32, p: &V3) -> KfTracker {
    let frame = s.collision_frame;
    let map = trackers_of(b, truck_key(s));
    let i = match map.iter().position(|(k, _)| *k == key) {
        Some(i) => i,
        None => {
            map.push((key, create_kf_tracker()));
            map.len() - 1
        }
    };
    update_kf_tracker(kf, &mut map[i].1, frame, p);
    map[i].1
}

/// An entry contact: the entry plane at the point, and the face it belongs to.
#[derive(Clone, Copy)]
struct EntryAt {
    normal: V3,
    foot: V3,
    depth: f64,
    tri: i64,
}

/// The entry plane of the part tracker `tr` is in (the part's one plane, else its own), at `p`, capped by the part's
/// thickness.
fn entry_at(s: &Mtm2TruckState, b: &mut SimBox, kf: &CollShape, tr: &KfTracker, p: &V3) -> Option<EntryAt> {
    let map = trackers_of(b, truck_key(s));
    let (tri, side) = keyframed_part_entry(kf, map.iter().map(|(_, t)| t), tr.part).unwrap_or((tr.tri, tr.side));
    let e = keyframed_entry_contact(kf, tri, side, tr.part, p)?;
    Some(EntryAt { normal: e.normal, foot: e.foot, depth: e.depth, tri })
}

/// Whether rules ask for the entry side on this pair: a keyframed shape, an immovable box (20.6).
fn entry_side(kf: Option<&Arc<CollShape>>, rules: Option<&Mtm2Rules>, pushable: bool) -> bool {
    kf.is_some() && rules.and_then(|r| r.triangles.as_ref()).is_some_and(|t| t.kf_entry_side) && !pushable
}

// ---------- hull points 1-12 (11.7) ----------

/// Hull points 1 to 12 against the triangles: a ray from last step's reference point to each point now.
pub fn tri_hull_points(s: &mut Mtm2TruckState, b: &mut SimBox, pair: &mut Pair, dt: f64, rules: Option<&Mtm2Rules>) {
    let m = s.matrix;
    let kf = kf_shape(b);
    let kf_vel = kf.is_some() && rules.and_then(|r| r.triangles.as_ref()).is_some_and(|t| t.kf_surface_vel);
    let kf_side = entry_side(kf.as_ref(), rules, pair.pushable);
    let iv = to_world(&m, s.bvel[0], s.bvel[1], s.bvel[2]);
    let lift = to_world(&m, 0.0, s.points[2 * 3 + 1] * 0.5, 0.0);
    let reference = |s: &Mtm2TruckState, b: &SimBox| -> (V3, V3) {
        let rel = [s.pos[0] - b.pos[0], s.pos[1] - b.pos[1], s.pos[2] - b.pos[2]];
        let prev_ref = to_body(
            &b.matrix,
            rel[0] - (iv[0] - b.vel[0]) * dt + lift[0],
            rel[1] - (iv[1] - b.vel[1]) * dt + lift[1],
            rel[2] - (iv[2] - b.vel[2]) * dt + lift[2],
        );
        (rel, prev_ref)
    };
    let (mut rel, mut prev_ref) = reference(s, b);
    // The truck's reference point now, tracked with the first hull point (20.6).
    let ref_tracker = match &kf {
        Some(k) if kf_side => {
            let at = to_body(&b.matrix, rel[0] + lift[0], rel[1] + lift[1], rel[2] + lift[2]);
            Some(track(s, b, k, 0, &at))
        }
        _ => None,
    };
    for j in 0..12 {
        let bm = b.matrix;
        let body = s.point(j);
        let w = to_world(&m, body[0], body[1], body[2]);
        let cur = to_body(&bm, rel[0] + w[0], rel[1] + w[1], rel[2] + w[2]);
        let ray = [cur[0] - prev_ref[0], cur[1] - prev_ref[1], cur[2] - prev_ref[2]];
        let l = hypot3(ray[0], ray[1], ray[2]);
        let own = match &kf {
            Some(k) if kf_side => Some(track(s, b, k, j as u32 + 1, &cur)),
            _ => None,
        };
        let (n, depth);
        // The triangle and point the contact is on, for the surface velocity of a keyframed box.
        let (mut on_tri, mut on_point): (Option<usize>, V3) = (None, cur);
        if l == 0.0 {
            // A zero-length ray takes the box faces, as MTM2 (11.7).
            let Some(face) = nearest_face(&b.half, &prev_ref, &unit(&ray), true, &HULL_ORDER) else { continue };
            depth = depth_inside(&b.half, &cur, face);
            n = face_normal(face);
        } else {
            let hit = ray_query(shape_of(b), &prev_ref, &[ray[0] / l, ray[1] / l, ray[2] / l], l);
            // CP4's entry side (20.6): a point inside a part it went into, or a hit on the part the reference point
            // is in, is a contact on the face it came in by; a miss inside the part is one too.
            let tr = match (&kf, own, ref_tracker) {
                (Some(_), Some(o), _) if o.tri >= 0 => Some(o),
                (Some(k), _, Some(rt))
                    if hit.is_some_and(|h| rt.tri >= 0 && k.kf.as_ref().expect("keyframed").parts[h.tri] == rt.part) =>
                {
                    Some(rt)
                }
                _ => None,
            };
            if let (Some(tr), Some(k)) = (tr, &kf) {
                let Some(e) = entry_at(s, b, k, &tr, &cur) else { continue };
                if !(e.depth > 0.0) {
                    continue;
                }
                n = e.normal;
                depth = e.depth;
                // The surface moves as it does where the ray met it, or at the foot on the entry face.
                (on_tri, on_point) = match hit {
                    Some(h) => (Some(h.tri), h.point),
                    None => (usize::try_from(e.tri).ok(), e.foot),
                };
            } else {
                let Some(hit) = hit else { continue };
                n = hit.normal;
                depth = dot(&n, &[hit.point[0] - cur[0], hit.point[1] - cur[1], hit.point[2] - cur[2]]);
                on_tri = Some(hit.tri);
                on_point = hit.point;
            }
        }
        if depth <= s.depths[j] {
            continue;
        }
        let nw = to_world(&bm, n[0], n[1], n[2]);
        if depth > 0.0 {
            touched(&mut pair.touch, s, b, &nw);
        }
        let k_on = if kf_vel { kf.as_ref().zip(on_tri) } else { None };
        let sv = k_on.and_then(|(k, t)| surface_velocity(b, k, t, &on_point));
        if !pair.pushable {
            s.depths[j] = depth;
            s.set_normal(j, &nw);
            set_contact_vel(s, j, sv.as_ref());
        } else if depth > 0.0 && {
            let own_vel = k_on.map(|(k, t)| keyframed_point_velocity(k, t, &on_point));
            push_point(s, b, &body, &cur, &n, depth, pair, dt, own_vel.as_ref())
        } {
            (rel, prev_ref) = reference(s, b);
        }
    }
}

// ---------- the wheel's support (11.4, 11.5) ----------

/// The nine spokes: cos and sin of the angle below the hub, and the sidewall (0, +1, -1).
const SPOKES: [[f64; 3]; 9] = [
    [1.0, 0.0, 0.0],
    [0.9239, 0.3827, 0.0], [0.9239, -0.3827, 0.0],
    [0.7071, 0.7071, 0.0], [0.7071, -0.7071, 0.0],
    [1.0, 0.0, 1.0], [1.0, 0.0, -1.0],
    [0.7071, 0.0, 1.0], [0.7071, 0.0, -1.0],
];

/// Clear every hold this box keeps (a box removed or reset).
pub fn clear_holds(b: &mut SimBox) {
    b.holds.clear();
}

#[derive(Clone, Copy)]
struct Support {
    normal_world: V3,
    penetration: f64,
    t: f64,
    /// The triangle and point (box frame) the support is on; None for a hold.
    on: Option<(usize, V3)>,
}

/// A support candidate from a hit on the triangles: the face's normal (box frame, facing the hub) and the point hit
/// (box frame). None when the face does not point up in the truck's frame or the profile rejects it.
fn support_from(
    s: &Mtm2TruckState, p: &Mtm2TruckParams, b: &SimBox, i: usize, side: f64, tr: &TriangleCollisionRules,
    n_box: &V3, hit_box: &V3,
) -> Option<(V3, f64)> {
    let (m, bm) = (&s.matrix, &b.matrix);
    let [ax, ay, az] = p.hubs[i];
    let (r, w) = (p.tire_radius_ft, p.tire_width_ft);
    let nw = to_world(bm, n_box[0], n_box[1], n_box[2]);
    let nt = to_body(m, nw[0], nw[1], nw[2]);
    // The face must point up at least 60 degrees in the truck's frame (n_in.y < -0.5).
    if !(nt[1] > 0.5) {
        return None;
    }
    let (in_y, in_z) = (-nt[1], -nt[2]);
    let l = hypot2(in_y, in_z);
    let (ny, nz) = if l == 0.0 { (1.0, 0.0) } else { (in_y / l, in_z / l) };
    let pp = [ax + side * w * 0.5, ay + r * ny, az + r * nz];
    let pw = to_world(m, pp[0], pp[1], pp[2]);
    let hw = to_world(bm, hit_box[0], hit_box[1], hit_box[2]);
    let hit_w = [b.pos[0] + hw[0], b.pos[1] + hw[1], b.pos[2] + hw[2]];
    let d = [hit_w[0] - (s.pos[0] + pw[0]), hit_w[1] - (s.pos[1] + pw[1]), hit_w[2] - (s.pos[2] + pw[2])];
    let mut pen = dot(&d, &nw) / nt[1];
    if tr.support_profile {
        // The wheel's own circle at the hit: within the tread (plus 0.5 ft) and inside the radius along z.
        let ht = to_body(m, hit_w[0] - s.pos[0], hit_w[1] - s.pos[1], hit_w[2] - s.pos[2]);
        let dz = ht[2] - az;
        if (ht[0] - ax).abs() > w * 0.5 + 0.5 || !(dz * dz < r * r) {
            return None;
        }
        pen = min(pen, ht[1] - ay + (r * r - dz * dz).sqrt());
    }
    Some((nw, pen))
}

/// The wheel's support from the box's triangles (11.4, 11.5): the nine spokes, then the cylinder, then the hold; the
/// winner goes to the tire under MTM2's rule that the deepest support wins.
pub fn tri_wheel_support(
    s: &mut Mtm2TruckState, p: &Mtm2TruckParams, b: &mut SimBox, i: usize, side: f64, touch: &mut Touch,
    rules: &Mtm2Rules,
) {
    let tr = rules.triangles.as_ref().expect("triangle rules");
    let (m, bm) = (s.matrix, b.matrix);
    let tire_key = &s.tires[i] as *const _ as usize;
    let [ax, ay, az] = p.hubs[i];
    let (r, w) = (p.tire_radius_ft, p.tire_width_ft);
    let from = last_hub(s, i);
    let art = s.axles[if i < 2 { 0 } else { 1 }].articulation;
    let off = to_world(&m, art.cos() * w * side * 0.5, art.sin() * w * side * 0.5, 0.0);
    // The inner sidewall plane, as MTM2's box support (11.4).
    let origin = to_body(&bm, from[0] - b.pos[0] + off[0], from[1] - b.pos[1] + off[1], from[2] - b.pos[2] + off[2]);
    // CP4's entry side (20.6): a face of the part the hub went into that faces against the face it came in by holds
    // nothing up (spokes, cylinder and hold alike); a keyframed surface moves (20.5).
    let kf = kf_shape(b);
    let kf_vel = kf.is_some() && tr.kf_surface_vel;
    let mut entry: Option<(V3, i32)> = None;
    if let (Some(k), true) = (&kf, entry_side(kf.as_ref(), Some(rules), b.mass != 0.0 && b.mass < truck_mass(p))) {
        let h = s.tires[i].hub;
        let hw = to_world(&m, h[0], h[1], h[2]);
        let hub = to_body(&bm, s.pos[0] + hw[0] - b.pos[0], s.pos[1] + hw[1] - b.pos[1], s.pos[2] + hw[2] - b.pos[2]);
        let tk = track(s, b, k, 13 + i as u32, &hub);
        let e = if tk.tri >= 0 { entry_at(s, b, k, &tk, &hub) } else { None };
        if let Some(e) = e {
            entry = Some((e.normal, tk.part));
        }
    }
    let parts = kf.as_ref().map(|k| &k.kf.as_ref().expect("keyframed").parts);
    let against = |tri: usize, n: &V3| match (entry, parts) {
        (Some((en, part)), Some(parts)) => parts[tri] == part && dot(n, &en) < 0.0,
        _ => false,
    };

    let mut best: Option<Support> = None;
    let spokes = max(1.0, min(9.0, tr.support_spokes.trunc())) as usize;
    for spoke in SPOKES.iter().take(spokes) {
        let [cy, cz, sx] = *spoke;
        let e = to_world(&m, ax + sx * w * 0.5, ay - r * cy, az + r * cz);
        let vec = [s.pos[0] + e[0] - from[0], s.pos[1] + e[1] - from[1], s.pos[2] + e[2] - from[2]];
        let l = hypot3(vec[0], vec[1], vec[2]);
        if l == 0.0 {
            continue;
        }
        let dir = to_body(&bm, vec[0] / l, vec[1] / l, vec[2] / l);
        let Some(hit) = ray_query(shape_of(b), &origin, &dir, l) else { continue };
        if against(hit.tri, &hit.normal) {
            continue;
        }
        let Some((nw, pen)) = support_from(s, p, b, i, side, tr, &hit.normal, &hit.point) else { continue };
        let Some(cur) = best else {
            best = Some(Support { normal_world: nw, penetration: pen, t: hit.t, on: Some((hit.tri, hit.point)) });
            continue;
        };
        let pick = if tr.support_profile { 0 } else { tr.support_pick };
        let better = match pick {
            1 => hit.t < cur.t,
            2 => pen < cur.penetration,
            _ => pen > cur.penetration,
        };
        if better {
            best = Some(Support { normal_world: nw, penetration: pen, t: hit.t, on: Some((hit.tri, hit.point)) });
        }
    }

    if best.is_none() && tr.support_cylinder {
        let axis = to_body(&bm, m[0], m[3], m[6]);
        let hit = cylinder_query(shape_of(b), &origin, &axis, r, w * 0.5, tr.support_slack_ft, tr.cylinder_tread_clip);
        if let Some(hit) = hit.filter(|h| h.penetration > 0.0 && !against(h.tri, &h.normal)) {
            if let Some((nw, pen)) = support_from(s, p, b, i, side, tr, &hit.normal, &hit.point).filter(|c| c.1 > 0.0) {
                best = Some(Support { normal_world: nw, penetration: pen, t: 0.0, on: Some((hit.tri, hit.point)) });
                if tr.support_cyl_hold_ticks > 0.0 {
                    let hold = Hold { normal: nw, penetration: pen, pos: s.pos, ticks: tr.support_cyl_hold_ticks };
                    match b.holds.iter_mut().find(|(k, _)| *k == tire_key) {
                        Some(slot) => slot.1 = hold,
                        None => b.holds.push((tire_key, hold)),
                    }
                }
            }
        }
        if best.is_none() && tr.support_cyl_hold_ticks > 0.0 {
            if let Some((_, h)) = b.holds.iter_mut().find(|(k, _)| *k == tire_key) {
                let hn = to_body(&bm, h.normal[0], h.normal[1], h.normal[2]);
                if h.ticks > 0.0
                    && hypot3(s.pos[0] - h.pos[0], s.pos[1] - h.pos[1], s.pos[2] - h.pos[2]) <= r
                    && !entry.is_some_and(|(en, _)| dot(&hn, &en) < 0.0)
                {
                    best = Some(Support {
                        normal_world: h.normal,
                        penetration: (h.penetration * h.ticks) / tr.support_cyl_hold_ticks,
                        t: 0.0,
                        on: None,
                    });
                    h.ticks -= 1.0;
                }
            }
        }
    }
    let Some(best) = best else { return };

    let mut pen = best.penetration;
    if tr.support_compr_max_ft > 0.0
        && pen > tr.support_compr_max_ft
        && (!tr.support_clamp_small || small_prop(b, rules, r))
    {
        pen = tr.support_compr_max_ft;
    }
    if !(s.tires[i].penetration < pen) {
        return;
    }
    if pen > 0.0 {
        let t = &mut s.tires[i];
        t.normal = best.normal_world;
        t.on_ground = true;
        t.prop_height = box_height(b);
        t.support_source = Some(3);
        t.support_surface = b.surface_box;
        touched(touch, s, b, &best.normal_world);
    }
    s.tires[i].penetration = pen;
    let sv = match (&kf, best.on) {
        (Some(k), Some((tri, at))) if pen > 0.0 && kf_vel => surface_velocity(b, k, tri, &at),
        _ => None,
    };
    set_support_vel(s, i, sv.as_ref());
    s.tires[i].lever = hypot2(r, ax + side * w * 0.5);
}

// ---------- the tire's wall contact (11.6) ----------

/// The nine wall rays: down, forward, sidewall (times r, r, w/2) in the articulated axle frame.
const WALL_RAYS: [[f64; 3]; 9] = [
    [1.0, 0.0, 0.0],
    [0.7071, 0.7071, 0.0], [0.7071, -0.7071, 0.0],
    [0.0, 1.0, 0.0], [0.0, -1.0, 0.0],
    [1.0, 0.0, 1.0], [1.0, 0.0, -1.0],
    [0.0, 0.0, 1.0], [0.0, 0.0, -1.0],
];

fn smoothstep(x: f64) -> f64 {
    if x <= 0.0 {
        0.0
    } else if x >= 1.0 {
        1.0
    } else {
        (3.0 - 2.0 * x) * x * x
    }
}

#[derive(Clone, Copy)]
struct WallContact {
    n_box: V3,
    nw: V3,
    n_truck: V3,
    point: V3,
    p_world: V3,
    pb: V3,
    hit_w: V3,
    depth: f64,
    /// The triangle the wall was met on (None: none) and where, box frame.
    tri: Option<usize>,
    at: V3,
}

/// Tire `i`'s wall contact (point 13 + i) against the box's triangles.
pub fn tri_tire_wall(
    s: &mut Mtm2TruckState, p: &Mtm2TruckParams, b: &mut SimBox, i: usize, pair: &mut Pair, dt: f64,
    rules: &Mtm2Rules,
) {
    let tr = rules.triangles.as_ref().expect("triangle rules");
    let (m, bm) = (s.matrix, b.matrix);
    let (r, w) = (p.tire_radius_ft, p.tire_width_ft);
    let hub = s.tires[i].hub;
    let hub_w = to_world(&m, hub[0], hub[1], hub[2]);
    let hub_now = [s.pos[0] + hub_w[0], s.pos[1] + hub_w[1], s.pos[2] + hub_w[2]];
    let from = last_hub(s, i);
    let box_last = [b.pos[0] - b.vel[0] * dt, b.pos[1] - b.vel[1] * dt, b.pos[2] - b.vel[2] * dt];
    let origin = to_body(&bm, from[0] - box_last[0], from[1] - box_last[1], from[2] - box_last[2]);
    let art = s.axles[if i < 2 { 0 } else { 1 }].articulation;
    let (ca, sa) = (art.cos(), art.sin());
    let pushable = pair.pushable;
    let (spos, bpos) = (s.pos, b.pos);

    // The tire's contact point for a face normal (box frame, facing the hub): MTM2's rule with r_eff (11.6).
    let contact_for = |n_box: &V3, hit_box: &V3| -> WallContact {
        let nw = to_world(&bm, n_box[0], n_box[1], n_box[2]);
        let n = to_body(&m, nw[0], nw[1], nw[2]);
        let reach = r * max(n[2].atan2(n[1]).sin().abs(), n[0].atan2(n[1]).sin().abs());
        let side = if -n[0] > 0.0 { 1.0 } else { -1.0 };
        let l = hypot2(n[1], n[2]);
        let (ny, nz) = if l == 0.0 { (1.0, 0.0) } else { (-n[1] / l, -n[2] / l) };
        let point = [hub[0] + w * side * 0.5, hub[1] + ny * reach, hub[2] + nz * reach];
        let pw = to_world(&m, point[0], point[1], point[2]);
        let p_world = [spos[0] + pw[0], spos[1] + pw[1], spos[2] + pw[2]];
        let hw = to_world(&bm, hit_box[0], hit_box[1], hit_box[2]);
        let hit_w = [bpos[0] + hw[0], bpos[1] + hw[1], bpos[2] + hw[2]];
        let depth = dot(&[hit_w[0] - p_world[0], hit_w[1] - p_world[1], hit_w[2] - p_world[2]], &nw);
        let pb = to_body(&bm, p_world[0] - bpos[0], p_world[1] - bpos[1], p_world[2] - bpos[2]);
        WallContact { n_box: *n_box, nw, n_truck: n, point, p_world, pb, hit_w, depth, tri: None, at: *hit_box }
    };
    // CP4's entry side (20.6): the hub inside a part it went into meets that part only on the face it came in by.
    let kf = kf_shape(b);
    let kf_vel = kf.is_some() && tr.kf_surface_vel;
    let mut entry: Option<(EntryAt, i32)> = None;
    let hub_box = to_body(&bm, hub_now[0] - bpos[0], hub_now[1] - bpos[1], hub_now[2] - bpos[2]);
    if let (Some(k), true) = (&kf, entry_side(kf.as_ref(), Some(rules), pushable)) {
        let tk = track(s, b, k, 13 + i as u32, &hub_box);
        let e = if tk.tri >= 0 { entry_at(s, b, k, &tk, &hub_box) } else { None };
        if let Some(e) = e {
            entry = Some((e, tk.part));
        }
    }
    let parts = kf.as_ref().map(|k| &k.kf.as_ref().expect("keyframed").parts);

    let penetration = s.tires[i].penetration;
    let mut wall: Option<WallContact> = None;
    // A tenth candidate: the entry face under the hub, when the hub is behind it (CP4 0x14058f040).
    if let Some((e, _)) = entry {
        if dot(&sub3(&e.foot, &hub_box), &e.normal) > 0.0 {
            wall = Some(WallContact { tri: usize::try_from(e.tri).ok(), ..contact_for(&e.normal, &e.foot) });
        }
    }
    for &[d, f, x] in &WALL_RAYS {
        // r D down + r F forward + (w/2) X along the axle, in the articulated axle frame.
        let ob = [r * d * sa + (w * 0.5) * x * ca, -r * d * ca + (w * 0.5) * x * sa, r * f];
        let ow = to_world(&m, ob[0], ob[1], ob[2]);
        let vec = [hub_now[0] + ow[0] - from[0], hub_now[1] + ow[1] - from[1], hub_now[2] + ow[2] - from[2]];
        let l = hypot3(vec[0], vec[1], vec[2]);
        if l == 0.0 {
            continue;
        }
        let dir = to_body(&bm, vec[0] / l, vec[1] / l, vec[2] / l);
        let Some(hit) = ray_query(shape_of(b), &origin, &dir, l) else { continue };
        let (mut n_hit, mut p_hit, mut on_entry) = (hit.normal, hit.point, false);
        // A hit on the hub's part that faces against the entry face, or with the hub behind it, moves onto the entry
        // face.
        if let (Some((e, part)), Some(parts)) = (entry, parts) {
            if parts[hit.tri] == part
                && (dot(&sub3(&hub_box, &hit.point), &e.normal) < 0.0 || dot(&hit.normal, &e.normal) < 0.0)
            {
                let dd = dot(&sub3(&hit.point, &e.foot), &e.normal);
                n_hit = e.normal;
                p_hit = [hit.point[0] - e.normal[0] * dd, hit.point[1] - e.normal[1] * dd, hit.point[2] - e.normal[2] * dd];
                on_entry = true;
            }
        }
        let c = WallContact { tri: Some(hit.tri), at: hit.point, ..contact_for(&n_hit, &p_hit) };
        // A drivable face under a supported tire is a spring, not a wall (wallSkipDrivable); not the entry face
        // (INFERRED).
        let drivable = c.n_truck[1] > 0.5 || (tr.wall_short_prop_pct > 0.0 && box_height(b) < tr.wall_short_prop_pct * r);
        if !on_entry && tr.wall_skip_drivable && drivable && penetration > 0.0 && c.depth > 0.0 {
            continue;
        }
        if wall.map_or(true, |wc| c.depth > wc.depth) {
            wall = Some(c);
        }
    }
    if wall.is_none() && tr.wall_cylinder && pushable {
        let axis = to_body(&bm, m[0], m[3], m[6]);
        let so = to_body(&bm, from[0] - b.pos[0], from[1] - b.pos[1], from[2] - b.pos[2]);
        let hit = cylinder_query(shape_of(b), &so, &axis, r, w * 0.5, tr.support_slack_ft, tr.cylinder_tread_clip);
        if let Some(hit) = hit.filter(|h| h.penetration > 0.0) {
            wall = Some(WallContact { tri: Some(hit.tri), at: hit.point, ..contact_for(&hit.normal, &hit.point) });
        }
    }
    let Some(wall) = wall else { return };
    let j = 12 + i;
    if !(s.depths[j] < wall.depth) {
        return;
    }
    if wall.depth > 0.0 {
        touched(&mut pair.touch, s, b, &wall.nw);
    }
    // The moving surface where the wall was met (20.5).
    let k_on = if kf_vel { kf.as_ref().zip(wall.tri) } else { None };
    let own = k_on.map(|(k, t)| keyframed_point_velocity(k, t, &wall.at));
    if pushable {
        if wall.depth > 0.0 {
            push_point(s, b, &wall.point, &wall.pb, &wall.n_box, wall.depth, pair, dt, own.as_ref());
        }
        return;
    }
    let sv = k_on.and_then(|(k, t)| surface_velocity(b, k, t, &wall.at));
    let mut n = wall.nw;
    if tr.climb_blend {
        // Round the edge: a hub above the hit climbs (11.6 step 2).
        let rr = if tr.drop_from_hit { wall.hit_w } else { wall.p_world };
        let f = max(0.0, min(1.0, (hub_now[1] - rr[1]) / r));
        let u = unit(&[hub_now[0] - rr[0], hub_now[1] - rr[1], hub_now[2] - rr[2]]);
        let allowed = !tr.climb_lift_guard || n[1] < u[1];
        if allowed && dot(&u, &n) > 0.0 {
            let bl = smoothstep((f - tr.climb_blend_lo) / (tr.climb_blend_hi - tr.climb_blend_lo));
            n = unit(&[
                (1.0 - bl) * n[0] + bl * u[0],
                (1.0 - bl) * n[1] + bl * u[1],
                (1.0 - bl) * n[2] + bl * u[2],
            ]);
        }
    }
    let mut depth = min(wall.depth, tr.wall_compr_max_ft);
    if tr.wall_damp_ref_ft_per_sec > 0.0 {
        let mut iv = to_world(&m, s.bvel[0], s.bvel[1], s.bvel[2]);
        if let Some(sv) = sv {
            for k in 0..3 {
                iv[k] -= sv[k];
            }
        }
        let vn = dot(&iv, &n);
        if vn > 0.0 {
            depth *= max(0.0, 1.0 - vn / tr.wall_damp_ref_ft_per_sec);
        }
    }
    depth *= tr.wall_correct;
    s.depths[j] = depth;
    s.set_normal(j, &n);
    s.set_point(j, &wall.point);
    set_contact_vel(s, j, sv.as_ref());
}

// ---------- box corners against the wheels: phantom corners (11.8) ----------

/// Whether box corner `c` is near enough the triangles to be tested against the tires. The distances are cached on
/// the shape by the first box's corner layout; a box laid out differently tests every corner.
pub fn corner_near_triangles(b: &SimBox, c: usize, rules: &Mtm2Rules) -> bool {
    let limit = rules.triangles.as_ref().expect("triangle rules").phantom_corner_ft;
    if !(limit > 0.0) || !(b.mass > 0.0) {
        return true;
    }
    let sh = shape_of(b);
    let layout = &b.points;
    let cache = match sh.corners.get() {
        Some(cache) => {
            let stale = cache.layout.len() != layout.len()
                || cache.layout.iter().zip(layout.iter()).any(|(v, l)| (v - l).abs() > 0.01);
            if stale {
                return true;
            }
            cache
        }
        None => sh.corners.get_or_init(|| {
            let mut dist = [0.0; 8];
            for (k, d) in dist.iter_mut().enumerate() {
                *d = point_distance(sh, &[layout[k * 3], layout[k * 3 + 1], layout[k * 3 + 2]]);
            }
            ShapeCorners { layout: layout.to_vec(), dist }
        }),
    };
    cache.dist[c] <= limit
}
