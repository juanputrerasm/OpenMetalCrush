//! Port of `src/sim/mtm2/truck/contacts.ts`: hull contacts with the ground (MTM2_PHYSICS.md §6, §14.12):
//! force-based quasi-statics, not impulses. The support is gravity and drag pushed into the contact plane, split among
//! up to four contacts by the game's lever rules, raised to the recovery force that would stop the points sinking,
//! then each contact gets its friction.
//!
//! The game's two-contact split is the reverse of the lever rule, and its sliding friction uses |vt + v| rather than
//! |vt|; both are kept (§14.12).

use crate::mtm2::collide::r#box::SimBox;
use crate::mtm2::math::{add, cross, dot, hypot3, max, min, scale, sub, to_body_v, to_world_v, unit};
use crate::mtm2::truck::state::Mtm2TruckState;
use crate::mtm2::world::ground::{ground_weather_grip, Mtm2Ground};
use crate::mtm2::world::surface::{surface_mu, surface_type};

type V = [f64; 3];

/// What the solver reads and writes: a truck (16 points) or a box (8 corners, §14.16). Points are body feet; depths
/// and normals (world) are the stored contacts; `contact_count` 0 means none.
pub trait ContactBody {
    fn pos(&self) -> &[f64; 3];
    fn matrix(&self) -> &[f64; 9];
    fn bvel(&self) -> &[f64; 3];
    /// p, q, r.
    fn rates(&self) -> &[f64; 3];
    fn points(&self) -> &[f64];
    /// A truck's contact-point slots (+0x670), which the solver reads instead of `points` when given (§14.26.6).
    fn contact_points(&self) -> Option<&[f64]>;
    fn depths(&self) -> &[f64];
    fn normals(&self) -> &[f64];
    fn contact_count(&self) -> u32;
    fn set_impact_force(&mut self, f: f64);
    /// The moving surface's velocity at each contact (world, three a point; CP4 beta 0.54 hotfix 2, 20.5): a truck's
    /// `contact_vel`, None for a box or a truck no keyframed box has touched.
    fn contact_vel(&self) -> Option<&[f64]> {
        None
    }
    /// A prop turning about its own centre of gravity (`Mtm2Rules::hit_spin`): two contacts share the weight by the
    /// lever rule.
    fn cog_on(&self) -> bool {
        false
    }
}

impl ContactBody for Mtm2TruckState {
    fn pos(&self) -> &[f64; 3] {
        &self.pos
    }
    fn matrix(&self) -> &[f64; 9] {
        &self.matrix
    }
    fn bvel(&self) -> &[f64; 3] {
        &self.bvel
    }
    fn rates(&self) -> &[f64; 3] {
        &self.rates
    }
    fn points(&self) -> &[f64] {
        &self.points
    }
    fn contact_points(&self) -> Option<&[f64]> {
        Some(&self.contact_points)
    }
    fn depths(&self) -> &[f64] {
        &self.depths
    }
    fn normals(&self) -> &[f64] {
        &self.normals
    }
    fn contact_count(&self) -> u32 {
        self.contact_count
    }
    fn set_impact_force(&mut self, f: f64) {
        self.impact_force = f;
    }
    fn contact_vel(&self) -> Option<&[f64]> {
        self.contact_vel.as_ref().map(|a| &a[..])
    }
}

impl ContactBody for SimBox {
    fn pos(&self) -> &[f64; 3] {
        &self.pos
    }
    fn matrix(&self) -> &[f64; 9] {
        &self.matrix
    }
    fn bvel(&self) -> &[f64; 3] {
        &self.bvel
    }
    fn rates(&self) -> &[f64; 3] {
        &self.rates
    }
    fn points(&self) -> &[f64] {
        &self.points
    }
    fn contact_points(&self) -> Option<&[f64]> {
        None
    }
    fn depths(&self) -> &[f64] {
        &self.depths
    }
    fn normals(&self) -> &[f64] {
        &self.normals
    }
    fn contact_count(&self) -> u32 {
        self.contact_count
    }
    fn set_impact_force(&mut self, f: f64) {
        self.impact_force = f;
    }
    fn cog_on(&self) -> bool {
        self.cog_on
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ContactResult {
    /// Contact force and moment (about the body origin), body axes.
    pub force: [f64; 3],
    pub moment: [f64; 3],
    /// Contacts in this step's list (before keeping four).
    pub count: u32,
    /// The surface friction coefficient under the last contact in use (0 with none).
    pub mu: f64,
}

#[derive(Clone, Copy, Default)]
struct Contact {
    body: V,
    world: V,
    normal: V,
    /// The contact's slot, for its surface velocity.
    j: usize,
}

/// The foot of point q on the line from a in direction u (unit), and its distance from a.
fn foot(a: &V, u: &V, q: &V) -> (V, f64) {
    let t = dot(u, &sub(q, a));
    (add(a, &scale(u, t)), t)
}

/// Q: the body origin moved straight down onto the plane through `c` with normal `n`.
fn origin_on_plane(pos: &V, c: &V, n: &V) -> V {
    let d = dot(n, &sub(pos, c)).abs();
    [pos[0], pos[1] - d / n[1], pos[2]]
}

/// Where the line from `from` through `q` meets the edge through `edge_foot` with direction `u`: |QX| from the
/// foot's distance and the angle, then along the edge by Pythagoras (§14.12). Returns (qx, x, |q - from|).
fn edge_crossing(from: &V, q: &V, edge_foot: &V, u: &V) -> (f64, V, f64) {
    let mut v = unit(&sub(q, from));
    if dot(&v, &sub(edge_foot, from)) < 0.0 {
        v = scale(&v, -1.0);
    }
    let w = sub(edge_foot, q);
    let wl = hypot3(w[0], w[1], w[2]);
    let cos_angle = dot(&unit(&w), &v).abs();
    let qx = wl / cos_angle;
    let (big, small) = (max(qx, wl), min(qx, wl));
    let mut along = if big * big - small * small >= 0.0 { (big * big - small * small).sqrt() } else { 0.0 };
    if dot(u, &v) < 0.0 {
        along = -along;
    }
    (qx, add(edge_foot, &scale(u, along)), hypot3(q[0] - from[0], q[1] - from[1], q[2] - from[2]))
}

/// The friction a solver gives a contact, when not MTM2's (`inertia` is I1, I2, I3, about z, x, y).
pub struct HullFriction<'a> {
    /// The friction limit's factor on the support (MTM2 0.5, `HULL_FRICTION_K`).
    pub factor: f64,
    /// The surface's friction coefficient by ground type.
    pub mu: &'a dyn Fn(i32) -> f64,
}

fn len(a: &V) -> f64 {
    hypot3(a[0], a[1], a[2])
}

pub fn solve_hull_contacts<B: ContactBody + ?Sized>(
    s: &mut B, inertia: &[f64; 3], ground: &dyn Mtm2Ground, external: &V, mass: f64, weight: f64, dt: f64,
    friction: Option<&HullFriction<'_>>,
) -> ContactResult {
    let mut out = ContactResult::default();
    // This step's contact force only: a step with no contact has none, not the last one met.
    s.set_impact_force(0.0);
    if s.contact_count() == 0 {
        return out;
    }
    let m = *s.matrix();
    let to_world = |v: &V| to_world_v(&m, v);
    let to_body = |v: &V| to_body_v(&m, v);
    let pos: V = *s.pos();
    let bvel: V = *s.bvel();
    let rates: V = *s.rates();

    let mut all = [Contact::default(); 16];
    let mut all_n = 0usize;
    {
        let depths = s.depths();
        let normals = s.normals();
        let cp = s.contact_points().unwrap_or(s.points());
        for j in 0..depths.len() {
            if !(depths[j] >= -0.25) {
                continue;
            }
            let body: V = [cp[j * 3], cp[j * 3 + 1], cp[j * 3 + 2]];
            let normal: V = [normals[j * 3], normals[j * 3 + 1], normals[j * 3 + 2]];
            let world = add(&add(&pos, &to_world(&body)), &scale(&normal, depths[j]));
            if all_n < all.len() {
                all[all_n] = Contact { body, world, normal, j };
            }
            all_n += 1;
        }
    }
    out.count = all_n as u32;
    if all_n == 0 {
        return out;
    }
    let k = all_n.min(4);
    let used = &all[..k];
    let g = to_world(external);

    // Support shares (§14.12).
    let mut plane_n: V;
    let mut shares = [0.0f64; 4];
    shares[0] = 1.0;
    let c1 = used[0];
    if k == 1 {
        plane_n = c1.normal;
    } else if k == 2 {
        plane_n = unit(&add(&c1.normal, &used[1].normal));
    } else {
        plane_n = unit(&cross(&sub(&used[1].world, &c1.world), &sub(&used[2].world, &c1.world)));
        if plane_n[1] < 0.0 {
            plane_n = scale(&plane_n, -1.0);
        }
    }
    if k >= 2 && plane_n[1] == 0.0 {
        // A vertical plane has no point below the origin: the game gives every contact nothing.
        shares = [0.0; 4];
    } else if k == 2 {
        let c2 = used[1];
        let q = origin_on_plane(&pos, &c1.world, &plane_n);
        let u = unit(&sub(&c2.world, &c1.world));
        let a = dot(&u, &sub(&q, &c1.world)).abs();
        let b = (len(&sub(&c2.world, &c1.world)) - a).abs();
        if a + b == 0.0 {
            shares[0] = 0.5;
            shares[1] = 0.5;
        } else {
            shares[0] = a / (a + b);
            shares[1] = b / (a + b);
        }
        if s.cog_on() {
            shares.swap(0, 1);
        }
    } else if k >= 3 {
        let (c2, c3) = (used[1], used[2]);
        let q = origin_on_plane(&pos, &c1.world, &plane_n);
        let e12 = sub(&c2.world, &c1.world);
        let (u12, l12) = (unit(&e12), len(&e12));
        if k == 3 {
            let f = foot(&c1.world, &u12, &q).0;
            let (qx, x, from_q) = edge_crossing(&c3.world, &q, &f, &u12);
            let s3 = qx / (qx + from_q);
            let r = min(1.0, len(&sub(&x, &c2.world)) / l12);
            shares[0] = (1.0 - s3) * r;
            shares[1] = (1.0 - s3) - (1.0 - s3) * r;
            shares[2] = s3;
        } else {
            let c4 = used[3];
            let e34 = sub(&c4.world, &c3.world);
            let (u34, l34) = (unit(&e34), len(&e34));
            let (f_point, f_along) = foot(&c1.world, &u12, &q);
            let g34 = foot(&c3.world, &u34, &q).0;
            let (qx, x, from_q) = edge_crossing(&f_point, &q, &g34, &u34);
            let s_a = qx / (from_q + qx);
            let s_b = 1.0 - s_a;
            let s2 = s_a * (f_along / l12);
            let s3 = s_b * (len(&sub(&x, &c4.world)) / l34);
            shares = [s_a - s2, s2, s3, s_b - s3];
        }
    }
    let n0 = max(0.0, -dot(&g, &plane_n));
    let mut n = [0.0f64; 4];
    for i in 0..k {
        n[i] = n0 * shares[i];
    }

    // Recovery (§14.12).
    let (p_roll, q_pitch, r_yaw) = (rates[0], rates[1], rates[2]);
    let omega: V = [q_pitch, r_yaw, p_roll];
    // The surface under a contact (CP4 20.5): world, and in body axes; zero for one that does not move.
    let sv: Option<[f64; 48]> = s.contact_vel().map(|a| {
        let mut o = [0.0; 48];
        let n = a.len().min(48);
        o[..n].copy_from_slice(&a[..n]);
        o
    });
    let sv_world = |c: &Contact| -> V {
        match &sv {
            Some(a) => [a[c.j * 3], a[c.j * 3 + 1], a[c.j * 3 + 2]],
            None => [0.0, 0.0, 0.0],
        }
    };
    let (i1, i2, i3) = (inertia[0], inertia[1], inertia[2]);
    let sum_n = |n: &[f64; 4]| n[..k].iter().fold(0.0, |a, x| a + x.abs());
    let recovery = |c: &Contact, share: f64, total: f64| {
        // The body's velocity less the surface's sets the factor and the point velocity it scales (CP4 0x14054d6c0).
        let vrel = sub(&bvel, &to_body(&sv_world(c)));
        let v_scale = min(len(&vrel) / 3.0, 1.0) * 0.75;
        let vp = scale(&add(&vrel, &cross(&omega, &c.body)), v_scale);
        let lever = len(&c.body);
        let ax = unit(&cross(&c.body, &c.normal));
        let inertia = i2 * ax[0] * ax[0] + i3 * ax[1] * ax[1] + i1 * ax[2] * ax[2];
        let mut r = if lever == 0.0 { 0.0 } else { -(inertia * dot(&c.normal, &to_world(&vp))) / (dt * lever * lever) };
        if total != 0.0 {
            r *= share.abs() / total;
        }
        if r < 0.0 { 0.0 } else { r }
    };
    let before = sum_n(&n);
    let mut rec = [0.0f64; 4];
    for i in 0..k {
        rec[i] = recovery(&used[i], n[i], before);
    }
    // Community Patch 4 caps each recovery at the force that just stops the closing speed (impulseCap, 11.7).
    if ground.rules().is_some_and(|r| r.impulse_cap == Some(true)) {
        // Against a moving surface the closing speed is the mean surface's of the contacts in use (CP4 0x140581ed0).
        let mut iv = to_world(&bvel);
        if sv.is_some() {
            let mut mean = [0.0; 3];
            for c in used {
                let w = sv_world(c);
                for a in 0..3 {
                    mean[a] += w[a] / k as f64;
                }
            }
            iv = sub(&iv, &mean);
        }
        for i in 0..k {
            rec[i] = min(rec[i], (mass * max(0.0, -dot(&used[i].normal, &iv))) / dt);
        }
    }
    if k == 1 {
        if n[0] < rec[0] {
            n[0] = rec[0];
        }
    } else if before < rec[..k].iter().fold(0.0, |a, r| a + r) {
        n[..k].copy_from_slice(&rec[..k]);
    }

    let apply = |out: &mut ContactResult, c: &Contact, fw: &V| {
        let fb = to_body(fw);
        for j in 0..3 {
            out.force[j] += fb[j];
        }
        let mo = cross(&c.body, &fb);
        for j in 0..3 {
            out.moment[j] += mo[j];
        }
    };
    for i in 0..k {
        apply(&mut out, &used[i], &scale(&used[i].normal, n[i]));
    }

    // Friction (§14.12).
    let total = sum_n(&n);
    let weather = ground_weather_grip(ground);
    for i in 0..k {
        let c = &used[i];
        let share = if total != 0.0 { n[i].abs() / total } else { 1.0 };
        let mut vb: V = bvel;
        if all_n < 3 {
            vb = add(&vb, &cross(&omega, &c.body));
        }
        // Sliding against the surface under it (CP4 0x1405837b0, 20.5).
        let v = sub(&to_world(&vb), &sv_world(c));
        let vt = sub(&v, &scale(&c.normal, dot(&v, &c.normal)));
        let u = add(&vt, &v);
        // The game samples the surface at the truck position plus the unrotated body point.
        let t = surface_type(ground.surface(pos[0] + c.body[0], pos[1] + c.body[1], pos[2] + c.body[2]));
        let factor = match friction {
            Some(f) => {
                out.mu = (f.mu)(t);
                f.factor
            }
            None => {
                out.mu = surface_mu(t);
                0.5
            }
        };
        let mut limit = n[i] * factor * out.mu * weather;
        if limit < 0.0 {
            limit = 0.0;
        }
        let sp = len(&u);
        let f: V = if sp == 0.0 {
            let gv: V = [0.0, weight, 0.0];
            let mut gt = sub(&gv, &scale(&c.normal, dot(&gv, &c.normal)));
            gt = scale(&gt, share);
            let gl = len(&gt);
            if gl <= limit { gt } else { scale(&gt, limit / gl) }
        } else {
            let dir = scale(&u, 1.0 / sp);
            let gpart = dot(&dir, &[0.0, weight, 0.0]) * share;
            let stop = mass * (sp / dt) * share;
            limit = min(limit, stop - gpart);
            scale(&dir, -limit)
        };
        apply(&mut out, c, &f);
    }
    s.set_impact_force(len(&out.force));
    out
}
