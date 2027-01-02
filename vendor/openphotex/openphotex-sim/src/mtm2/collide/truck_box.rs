//! Port of `src/sim/mtm2/collide/truck-box.ts`: a truck against a box (MTM2_PHYSICS.md §7.3, §14.14).
//!
//! Anything that does not move is ground: hull points, tire contact points and the wheels' suspension take their
//! contacts from the box's faces exactly as they would from the terrain, and the post-step pushes the truck out.
//! Runs after the truck step and before the post-step.
//!
//! Every test casts a ray from where the truck was last step (in the box frame) and looks for the nearest box face it
//! crosses inside the face, so a fast truck cannot pass through a thin box. The hull points' rays start at the
//! truck's reference point, the wheels' at the hub (`last_hub`).

use crate::mtm2::collide::faces::{depth_inside, face_normal, nearest_face, HULL_ORDER, WHEEL_ORDER};
use crate::mtm2::collide::r#box::SimBox;
pub use crate::mtm2::collide::truck_pair::BoxTouch;
use crate::mtm2::collide::truck_pair::{
    last_hub, push_point, set_box_force, set_truck_force, touched, truck_mass, Pair, Touch, V3,
};
use crate::mtm2::constants::Mtm2Rules;
use crate::cp4::box_loops::on_loop_side;
use crate::cp4::hit_spin::share_hit_spin;
use crate::cp4::truck_tri::{
    corner_near_triangles, triangle_box, tri_hull_points, tri_tire_wall, tri_wheel_support,
};
use crate::mtm2::math::{hypot2, hypot3, max, min, to_body, to_world, unit};
use crate::mtm2::truck::params::Mtm2TruckParams;
use crate::mtm2::truck::recovery::truck_radius;
use crate::mtm2::truck::state::{set_contact_vel, set_support_vel, Mtm2TruckState};

/// The sphere and separating-axis early out (§14.14 step 1). A box that takes Community Patch 4's triangle path
/// (`rules`, `triangle_box`) is separated only past both its own faces and its model's triangles: CP4 widens each
/// slab to the shape's bounds in the box frame (OpenMTM2 docs/CP4_EXE_ANALYSIS.md 11.2, `FUN_1403af350` with
/// `FUN_1401815f0`), so a model that stands above its origin is still met above the box's top. Its pair sphere is
/// CP4's too: twice the truck's radius and the box's (`FUN_1403767f0`).
pub fn truck_box_separated(
    s: &Mtm2TruckState, p: &Mtm2TruckParams, b: &SimBox, dt: f64, rules: Option<&Mtm2Rules>,
) -> bool {
    let r = truck_radius(p);
    let tri = triangle_box(b, rules);
    let (dx, dy, dz) = (s.pos[0] - b.pos[0], s.pos[1] - b.pos[1], s.pos[2] - b.pos[2]);
    let reach = if tri { 2.0 * (r + b.radius) } else { r + b.radius };
    if dx * dx + dy * dy + dz * dz >= reach * reach {
        return true;
    }
    let d = to_body(&b.matrix, dx, dy, dz);
    let iv = to_world(&s.matrix, s.bvel[0], s.bvel[1], s.bvel[2]);
    let v = to_body(&b.matrix, iv[0] - b.vel[0], iv[1] - b.vel[1], iv[2] - b.vel[2]);
    let shape = if tri { b.shape.as_deref() } else { None };
    for k in 0..3 {
        let lo = match shape {
            Some(sh) => min(-b.half[k], sh.min[k]),
            None => -b.half[k],
        };
        let hi = match shape {
            Some(sh) => max(b.half[k], sh.max[k]),
            None => b.half[k],
        };
        if d[k] <= 0.0 {
            let vk = if v[k] < 0.0 { 0.0 } else { v[k] };
            if d[k] + r + vk * dt < lo {
                return true;
            }
        } else {
            let vk = if v[k] > 0.0 { 0.0 } else { v[k] };
            if d[k] - r + vk * dt > hi {
                return true;
            }
        }
    }
    false
}

/// A truck against a box (§14.14, §14.17): hull points, wheels and tire contact points, then the box's corners
/// against the wheels. An immovable box becomes ground for the truck; a pushable one is pushed out and gets the
/// inelastic force law, the truck the opposite force. Pair forces go to `s.ext_force` / `s.ext_moment` (truck body
/// axes) and `b.force` / `b.moment` (box axes). `s.prev_pos` and `s.prev_matrix` are the truck's pose before this
/// step's move. Returns the contact for the box's sound.
pub fn collide_truck_box(
    s: &mut Mtm2TruckState, p: &Mtm2TruckParams, b: &mut SimBox, dt: f64, rules: Option<&Mtm2Rules>,
) -> Option<BoxTouch> {
    if truck_box_separated(s, p, b, dt, rules) {
        return None;
    }
    let mt = truck_mass(p);
    let pushable = b.mass != 0.0 && b.mass < mt;
    let mut pair = Pair { pushable, touch: None, m_eff: if pushable { b.mass } else { mt }, on_box: None, on_truck: None };
    // Community Patch 4 tests a box with a usable shape by its triangles (cp4/truck_tri.rs).
    let tri = triangle_box(b, rules);
    let post = !tri && rules.is_some_and(|r| r.swept_posts)
        && super::post::post_body(s, p, b, &mut pair);
    if tri {
        tri_hull_points(s, b, &mut pair, dt, rules);
    } else if !post {
        hull_points(s, b, &mut pair, dt);
    }
    // Wheels, tires 13 to 16 (FR, FL, RR, RL), sides -1, +1, -1, +1.
    for i in 0..4 {
        let side = if i % 2 == 0 { -1.0 } else { 1.0 };
        if tri {
            let rules = rules.expect("triangle boxes need rules");
            tri_wheel_support(s, p, b, i, side, &mut pair.touch, rules);
            tri_tire_wall(s, p, b, i, &mut pair, dt, rules);
        } else {
            wheel_suspension(s, p, b, i, side, &mut pair.touch);
            if post {
                super::post::wheel(s, p, b, i, &mut pair);
            } else {
                tire_contact_point(s, p, b, i, &mut pair, dt);
            }
        }
    }
    if b.mass > 0.0 && !truck_box_separated(s, p, b, dt, rules) {
        for c in 0..8 {
            if tri && !corner_near_triangles(b, c, rules.expect("triangle boxes need rules")) {
                continue;
            }
            for i in 0..4 {
                corner_against_wheel(s, p, b, c, i, &mut pair, dt);
            }
        }
    }
    if rules.is_some_and(|r| r.hit_spin == Some(true)) {
        share_hit_spin(s, p, b, &mut pair, dt);
    }
    if let Some(fm) = pair.on_box {
        for k in 0..3 {
            b.force[k] += fm.f[k];
            b.moment[k] += fm.m[k];
        }
    }
    if let Some(fm) = pair.on_truck {
        for k in 0..3 {
            s.ext_force[k] += fm.f[k];
            s.ext_moment[k] += fm.m[k];
        }
    }
    pair.touch
}

/// The immovable case only, whatever the box's mass (ground boxes have none). Returns the contact, as
/// `collide_truck_box`.
pub fn collide_truck_immovable_box(
    s: &mut Mtm2TruckState, p: &Mtm2TruckParams, b: &mut SimBox, dt: f64, rules: Option<&Mtm2Rules>,
) -> Option<BoxTouch> {
    if truck_box_separated(s, p, b, dt, rules) {
        return None;
    }
    let tri = triangle_box(b, rules);
    let mut hull = Pair { pushable: false, touch: None, m_eff: truck_mass(p), on_box: None, on_truck: None };
    let post = !tri && rules.is_some_and(|r| r.swept_posts)
        && super::post::post_body(s, p, b, &mut hull);
    if tri {
        tri_hull_points(s, b, &mut hull, dt, rules);
    } else if !post {
        hull_points(s, b, &mut hull, dt);
    }
    let mut touch: Touch = hull.touch;
    for i in 0..4 {
        let side = if i % 2 == 0 { -1.0 } else { 1.0 };
        let mut pair = Pair { pushable: false, touch, m_eff: 0.0, on_box: None, on_truck: None };
        if tri {
            let rules = rules.expect("triangle boxes need rules");
            tri_wheel_support(s, p, b, i, side, &mut pair.touch, rules);
            tri_tire_wall(s, p, b, i, &mut pair, dt, rules);
        } else {
            wheel_suspension(s, p, b, i, side, &mut pair.touch);
            if post {
                super::post::wheel(s, p, b, i, &mut pair);
            } else {
                tire_contact_point(s, p, b, i, &mut pair, dt);
            }
        }
        touch = pair.touch;
    }
    touch
}

/// Hull points 1 to 12: rays from last step's reference point through each point now.
fn hull_points(s: &mut Mtm2TruckState, b: &mut SimBox, pair: &mut Pair, dt: f64) {
    let m = s.matrix;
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
    for j in 0..12 {
        let body = s.point(j);
        let bm = b.matrix;
        let w = to_world(&m, body[0], body[1], body[2]);
        let cur = to_body(&bm, rel[0] + w[0], rel[1] + w[1], rel[2] + w[2]);
        let dir = unit(&[cur[0] - prev_ref[0], cur[1] - prev_ref[1], cur[2] - prev_ref[2]]);
        let Some(face) = nearest_face(&b.half, &prev_ref, &dir, true, &HULL_ORDER) else { continue };
        let depth = depth_inside(&b.half, &cur, face);
        if depth <= s.depths[j] {
            continue;
        }
        let n = face_normal(face);
        // A hull point deeper inside the box than its last contact (`0x4aad00`).
        if depth > 0.0 {
            touched(&mut pair.touch, s, b, &to_world(&bm, n[0], n[1], n[2]));
        }
        if !pair.pushable {
            s.depths[j] = depth;
            set_contact_vel(s, j, None);
            s.set_normal(j, &to_world(&bm, n[0], n[1], n[2]));
        } else if depth > 0.0 && push_point(s, b, &body, &cur, &n, depth, pair, dt, None) {
            (rel, prev_ref) = reference(s, b);
        }
    }
}

/// The wheel's suspension against the box: driving on its top (§14.14 step 3).
fn wheel_suspension(s: &mut Mtm2TruckState, p: &Mtm2TruckParams, b: &SimBox, i: usize, side: f64, touch: &mut Touch) {
    let (m, bm, half) = (s.matrix, &b.matrix, &b.half);
    let [ax, ay, az] = p.hubs[i];
    let (r, w) = (p.tire_radius_ft, p.tire_width_ft);
    // Toward the bottom of the wheel at its static anchor now, from the hub last step.
    let bottom = to_world(&m, ax, ay - r, az);
    let from = last_hub(s, i);
    let to_bottom = [s.pos[0] + bottom[0] - from[0], s.pos[1] + bottom[1] - from[1], s.pos[2] + bottom[2] - from[2]];
    let dir = unit(&to_body(bm, to_bottom[0], to_bottom[1], to_bottom[2]));
    let art = s.axles[if i < 2 { 0 } else { 1 }].articulation;
    let off = to_world(&m, art.cos() * w * side * 0.5, art.sin() * w * side * 0.5, 0.0);
    // Moved half the tire's width out along the axle.
    let origin = to_body(bm, from[0] - b.pos[0] + off[0], from[1] - b.pos[1] + off[1], from[2] - b.pos[2] + off[2]);
    let Some(face) = nearest_face(half, &origin, &dir, false, &WHEEL_ORDER) else { return };
    let out = face_normal(face);
    let out_world = to_world(bm, out[0], out[1], out[2]);
    let out_truck = to_body(&m, out_world[0], out_world[1], out_world[2]);
    // Only a face that is mostly up or down in the truck frame counts; only up gives contact.
    if out_truck[1].abs() <= 0.5 || out_truck[1] <= 0.5 {
        return;
    }
    let (in_y, in_z) = (-out_truck[1], -out_truck[2]);
    let l = hypot2(in_y, in_z);
    let (ny, nz) = if l == 0.0 { (1.0, 0.0) } else { (in_y / l, in_z / l) };
    let px = w * side * 0.5 + ax;
    let point = [px, ay + r * ny, az + r * nz];
    let pw = to_world(&m, point[0], point[1], point[2]);
    let pb = to_body(bm, s.pos[0] + pw[0] - b.pos[0], s.pos[1] + pw[1] - b.pos[1], s.pos[2] + pw[2] - b.pos[2]);
    let pen = -(depth_inside(half, &pb, face) / in_y);
    if !(s.tires[i].penetration < pen) {
        return;
    }
    if pen > 0.0 {
        // A loop's side holds the tire as a surface model's does, and nothing bottoms out on it (cp4/box_loops.rs).
        let on_loop = on_loop_side(b, &out_world);
        let t = &mut s.tires[i];
        t.normal = out_world;
        t.on_ground = true;
        // Community Patch 4 records the prop for its bottoming rule (CP4_EXE_ANALYSIS.md 11.5); unused otherwise.
        t.support_loop = on_loop;
        t.prop_height = if on_loop { 0.0 } else { b.half[1] * 2.0 };
        t.support_source = Some(2);
        touched(touch, s, b, &out_world); // `0x4a5da0`
    }
    let t = &mut s.tires[i];
    t.penetration = pen;
    set_support_vel(s, i, None);
    s.tires[i].lever = hypot2(r, px);
}

/// A tire contact point (13 to 16) against the box (§14.14 step 3, §14.17).
fn tire_contact_point(s: &mut Mtm2TruckState, p: &Mtm2TruckParams, b: &mut SimBox, i: usize, pair: &mut Pair, dt: f64) {
    let (m, bm, half) = (s.matrix, b.matrix, b.half);
    let hub = s.tires[i].hub;
    let hub_w = to_world(&m, hub[0], hub[1], hub[2]);
    // Along the hub's own move: from where it was last step, relative to the box's last position, to where it is now.
    let from = last_hub(s, i);
    let origin = to_body(
        &bm,
        from[0] - (b.pos[0] - b.vel[0] * dt),
        from[1] - (b.pos[1] - b.vel[1] * dt),
        from[2] - (b.pos[2] - b.vel[2] * dt),
    );
    let ray = to_body(&bm, s.pos[0] + hub_w[0] - from[0], s.pos[1] + hub_w[1] - from[1], s.pos[2] + hub_w[2] - from[2]);
    if ray[0] == 0.0 && ray[1] == 0.0 && ray[2] == 0.0 {
        return;
    }
    let Some(face) = nearest_face(&half, &origin, &unit(&ray), false, &WHEEL_ORDER) else { return };
    // The tire's contact point for a face: the face's normals, the point on the truck and in the box frame.
    let out = face_normal(face);
    let out_world = to_world(&bm, out[0], out[1], out[2]);
    let n = to_body(&m, out_world[0], out_world[1], out_world[2]);
    let reach = p.tire_radius_ft * max(n[2].atan2(n[1]).sin().abs(), n[0].atan2(n[1]).sin().abs());
    let side = if -n[0] > 0.0 { 1.0 } else { -1.0 };
    let l = hypot2(n[1], n[2]);
    let (ny, nz) = if l == 0.0 { (1.0, 0.0) } else { (-n[1] / l, -n[2] / l) };
    let point = [hub[0] + p.tire_width_ft * side * 0.5, hub[1] + ny * reach, hub[2] + nz * reach];
    let pw = to_world(&m, point[0], point[1], point[2]);
    let pb = to_body(&bm, s.pos[0] + pw[0] - b.pos[0], s.pos[1] + pw[1] - b.pos[1], s.pos[2] + pw[2] - b.pos[2]);
    let depth = depth_inside(&half, &pb, face);
    let j = 12 + i;
    if !(s.depths[j] < depth) {
        return;
    }
    if depth > 0.0 {
        touched(&mut pair.touch, s, b, &out_world); // `0x4a7fc0`
    }
    if pair.pushable {
        if depth > 0.0 {
            push_point(s, b, &point, &pb, &out, depth, pair, dt, None);
        }
        return;
    }
    s.depths[j] = depth;
    set_contact_vel(s, j, None);
    s.set_normal(j, &out_world);
    s.set_point(j, &point);
}

/// A box corner against a wheel (§14.17, `0x49f920`): the corner's move this step, relative to the truck, is cast
/// against the wheel's two caps and its side. On a hit the box is moved so the corner sits on the wheel, and the
/// force law pushes box and truck apart.
fn corner_against_wheel(
    s: &Mtm2TruckState, p: &Mtm2TruckParams, b: &mut SimBox, c: usize, i: usize, pair: &mut Pair, dt: f64,
) {
    let (m, pm, bm) = (&s.matrix, &s.prev_matrix, b.matrix);
    let cb = [b.points[c * 3], b.points[c * 3 + 1], b.points[c * 3 + 2]];
    let cw = to_world(&bm, cb[0], cb[1], cb[2]);
    let wpt = [b.pos[0] + cw[0], b.pos[1] + cw[1], b.pos[2] + cw[2]];
    // The corner relative to the truck as it was last step, and as it is now (truck axes).
    let a = to_body(pm, wpt[0] - s.prev_pos[0], wpt[1] - s.prev_pos[1], wpt[2] - s.prev_pos[2]);
    let bb = to_body(m, wpt[0] - s.pos[0], wpt[1] - s.pos[1], wpt[2] - s.pos[2]);
    let d = [bb[0] - a[0], bb[1] - a[1], bb[2] - a[2]];
    let l = hypot3(d[0], d[1], d[2]);
    if l == 0.0 {
        return;
    }
    let u = [d[0] / l, d[1] / l, d[2] / l];
    let h = s.tires[i].hub;
    let (r, hw) = (p.tire_radius_ft, p.tire_width_ft * 0.5);
    const BACK: f64 = 0.1;
    let mut hits = [(0.0f64, [0.0f64; 3]); 4];
    let mut nh = 0usize;
    let at = |t: f64| [a[0] + u[0] * t, a[1] + u[1] * t, a[2] + u[2] * t];

    // The caps: planes across the axle (x) at the hub -+ half the width.
    if u[0] != 0.0 {
        for cx in [h[0] - hw, h[0] + hw] {
            let mut t = (cx - a[0]) / u[0];
            if !(t < l && t > 0.0) {
                continue;
            }
            t -= BACK;
            let pp = at(t);
            if hypot3(cx - pp[0], h[1] - pp[1], h[2] - pp[2]) > r {
                continue;
            }
            hits[nh] = (t, pp);
            nh += 1;
        }
    }
    // The side: the circle of radius r about the axle, in the plane across it.
    let dl = hypot2(u[1], u[2]);
    if dl > 0.0 {
        let (n_y, n_z) = (u[1] / dl, u[2] / dl);
        let (m_y, m_z) = (h[1] - a[1], h[2] - a[2]);
        let s_along = n_y * m_y + n_z * m_z;
        if s_along >= 0.0 {
            let disc = r * r - (m_y * m_y + m_z * m_z - s_along * s_along);
            if disc >= 0.0 {
                let root = disc.sqrt();
                let denom = u[1] * n_y + u[2] * n_z;
                for t0 in [(s_along - root) / denom, (s_along + root) / denom] {
                    if !(t0 < l) {
                        continue;
                    }
                    let t = t0 - BACK;
                    let pp = at(t);
                    if (pp[0] - h[0]).abs() > hw {
                        continue;
                    }
                    hits[nh] = (t, pp);
                    nh += 1;
                }
            }
        }
    }
    let mut best: Option<(f64, [f64; 3])> = None;
    for &hit in &hits[..nh] {
        if hit.0 > -BACK && best.map_or(true, |bst| hit.0 < bst.0) {
            best = Some(hit);
        }
    }
    let Some((_, best_at)) = best else { return };

    // Move the box so the corner sits on the wheel.
    let move_b = [best_at[0] - bb[0], best_at[1] - bb[1], best_at[2] - bb[2]];
    let mv = to_world(m, move_b[0], move_b[1], move_b[2]);
    b.pos[0] += mv[0];
    b.pos[1] += mv[1];
    b.pos[2] += mv[2];
    let ml = hypot3(mv[0], mv[1], mv[2]);
    let nw = if ml == 0.0 { [0.0, 1.0, 0.0] } else { [mv[0] / ml, mv[1] / ml, mv[2] / ml] };
    let n = to_body(&bm, nw[0], nw[1], nw[2]);
    // A corner against a wheel (`0x49f920`): the box was pushed along `nw`, so its face looks the other way.
    touched(&mut pair.touch, s, b, &[-nw[0], -nw[1], -nw[2]]);

    // The hub's velocity against the corner's, box axes.
    let [pr, qr, rr] = s.rates;
    let vh = [
        s.bvel[0] + (rr * h[2] - pr * h[1]),
        s.bvel[1] + (pr * h[0] - qr * h[2]),
        s.bvel[2] + (qr * h[1] - rr * h[0]),
    ];
    let vhw = to_world(m, vh[0], vh[1], vh[2]);
    let vhb = to_body(&bm, vhw[0], vhw[1], vhw[2]);
    let [pb, qb, rb] = b.rates;
    let vc = [
        b.bvel[0] + (rb * cb[2] - pb * cb[1]),
        b.bvel[1] + (pb * cb[0] - qb * cb[2]),
        b.bvel[2] + (qb * cb[1] - rb * cb[0]),
    ];
    let closing = (vhb[0] - vc[0]) * n[0] + (vhb[1] - vc[1]) * n[1] + (vhb[2] - vc[2]) * n[2];
    if closing < 0.0 {
        // Nothing but a nudge, which wakes the box for its next step.
        b.force[1] += 0.01;
        return;
    }
    let f = (closing / dt) * pair.m_eff;
    set_box_force(pair, &cb, &[f * n[0], f * n[1], f * n[2]]);
    let fw = to_world(&bm, -f * n[0], -f * n[1], -f * n[2]);
    set_truck_force(pair, &h, &to_body(m, fw[0], fw[1], fw[2]));
}
