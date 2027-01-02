//! OMTM2 extension to truck-box.ts. Sweep the body and each tire separately
//! so narrow posts cannot slip between radial hull probes.
//! The sweep uses translation at the current orientation.
use super::{
    r#box::SimBox,
    truck_pair::{last_hub, touched, Pair},
    truck_truck::half_axis,
};
use crate::mtm2::{
    math::{add, cross, dot, length, scale, sub, to_body_v, to_world_v, unit, Vec3 as V},
    truck::{
        params::Mtm2TruckParams as Params,
        state::{set_contact_vel, Mtm2TruckState as State},
    },
};

const AXES: [V; 3] = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
fn clamp_box(x: V, h: V) -> V {
    std::array::from_fn(|i| x[i].clamp(-h[i], h[i]))
}

// Parameter interval for which a moving shape overlaps the box on every
// tested axis. Entry normal for a sweep, least overlap for initial contact.
struct Sweep {
    start: V,
    end: V,
    half: V,
    enter: f64,
    exit: f64,
    depth: f64,
    normal: V,
    entry: V,
}
impl Sweep {
    fn new(start: V, end: V, half: V) -> Self {
        Self {
            start,
            end,
            half,
            enter: f64::NEG_INFINITY,
            exit: 1.,
            depth: f64::INFINITY,
            normal: [0.; 3],
            entry: [0.; 3],
        }
    }
    fn test(&mut self, n: V, r: f64) -> bool {
        let width = r + dot(&self.half, &n.map(f64::abs));
        let a = dot(&self.start, &n);
        let b = dot(&self.end, &n);
        let d = width - b.abs();
        if d < self.depth {
            self.depth = d;
            self.normal = scale(&n, b.signum());
        }
        let v = b - a;
        if v.abs() < 1e-10 {
            return d >= 0.;
        }
        let sign = -v.signum();
        let first = (sign * width - a) / v;
        if first > self.enter {
            self.enter = first;
            self.entry = scale(&n, sign);
        }
        self.exit = self.exit.min((-sign * width - a) / v);
        self.exit >= self.enter.max(0.)
    }
    fn result(&self) -> Option<(V, f64)> {
        if self.enter >= 0. {
            let d = dot(&sub(&self.start, &self.end), &self.entry) * (1. - self.enter);
            Some((self.entry, d.max(0.)))
        } else if self.depth >= 0. {
            Some((self.normal, self.depth))
        } else {
            None
        }
    }
}
fn save(s: &mut State, b: &SimBox, pair: &mut Pair, slot: usize, pt: V, n: V, d: f64) {
    let world = to_world_v(&b.matrix, &n);
    if world[1].abs() > 0.1 || d <= s.depths[slot] {
        return;
    }
    s.depths[slot] = d;
    s.set_normal(slot, &world);
    set_contact_vel(s, slot, None);
    if slot >= 12 {
        s.set_point(slot, &pt);
    } else {
        s.contact_points[3 * slot..3 * slot + 3].copy_from_slice(&pt);
    }
    touched(&mut pair.touch, s, b, &world);
}
fn sweep(s: &State, b: &SimBox, center: V, old: V) -> Sweep {
    let end = add(&sub(&s.pos, &b.pos), &to_world_v(&s.matrix, &center));
    let prev = sub(&old, &b.pos);
    // Spawn, recovery and torus wrapping are discontinuities.
    let start = if length(&sub(&prev, &end)) > length(&s.bvel) * 0.1 + 2. {
        end
    } else {
        prev
    };
    Sweep::new(
        to_body_v(&b.matrix, &start),
        to_body_v(&b.matrix, &end),
        b.half,
    )
}
fn tire_point(s: &State, p: &Params, i: usize, n: V, target: V) -> V {
    let axis = unit(&half_axis(s, p, i));
    let hub = s.tires[i].hub;
    let half = p.tire_width_ft * 0.5;
    let r = p.tire_radius_ft;
    let bead = 0.14 * half.min(r);
    let k = dot(&n, &axis);
    let v = sub(&n, &scale(&axis, k));
    let offset = sub(&target, &hub);
    let h = half - bead;
    let x = if k.abs() < 1e-6 {
        dot(&offset, &axis).clamp(-h, h)
    } else {
        -k.signum() * h
    };
    let radial = if length(&v) > 1e-6 {
        scale(&unit(&v), bead - r)
    } else {
        let q = sub(&offset, &scale(&axis, dot(&offset, &axis)));
        scale(&q, ((r - bead) / length(&q).max(1e-9)).min(1.))
    };
    add(
        &add(&hub, &scale(&axis, x)),
        &sub(&radial, &scale(&n, bead)),
    )
}
pub(super) fn wheel(s: &mut State, p: &Params, b: &SimBox, i: usize, pair: &mut Pair) {
    let mut sw = sweep(s, b, s.tires[i].hub, last_hub(s, i));
    let axis = unit(&to_body_v(
        &b.matrix,
        &to_world_v(&s.matrix, &half_axis(s, p, i)),
    ));
    let half = p.tire_width_ft * 0.5;
    let r = p.tire_radius_ft;
    let bead = 0.14 * half.min(r);
    // Exact support of a rounded finite cylinder on each candidate axis.
    let mut test = |n: V| {
        if length(&n) < 1e-9 {
            return true;
        }
        let n = unit(&n);
        let k = dot(&n, &axis).abs().min(1.);
        sw.test(
            n,
            (half - bead) * k + (r - bead) * (1. - k * k).sqrt() + bead,
        )
    };
    if !test(axis) {
        return;
    }
    for n in AXES {
        if !test(n) || !test(cross(&axis, &n)) {
            return;
        }
    }
    // Refine shoulder and edge normals using closest points on the
    // unrounded core and box, including corners of narrow posts.
    for _ in 0..8 {
        let center = add(
            &sw.start,
            &scale(&sub(&sw.end, &sw.start), sw.enter.max(0.)),
        );
        let mut q = clamp_box(center, b.half);
        for _ in 0..6 {
            let gap = sub(&q, &center);
            let ax = dot(&axis, &gap);
            let radial = sub(&gap, &scale(&axis, ax));
            let core = add(
                &add(&center, &scale(&axis, ax.clamp(bead - half, half - bead))),
                &scale(&radial, ((r - bead) / length(&radial).max(1e-9)).min(1.)),
            );
            q = clamp_box(core, b.half);
            let delta = sub(&core, &q);
            if length(&delta) < 1e-9 {
                break;
            }
            let n = unit(&delta);
            let k = dot(&n, &axis).abs().min(1.);
            if !sw.test(
                n,
                (half - bead) * k + (r - bead) * (1. - k * k).sqrt() + bead,
            ) {
                return;
            }
        }
        if sw.enter <= 0.
            || length(&sub(
                &center,
                &add(&sw.start, &scale(&sub(&sw.end, &sw.start), sw.enter)),
            )) < 1e-7
        {
            break;
        }
    }
    let Some((n, d)) = sw.result() else { return };
    let normal = to_body_v(&s.matrix, &to_world_v(&b.matrix, &n));
    let near = clamp_box(sw.end, b.half);
    let target = add(
        &s.tires[i].hub,
        &to_body_v(&s.matrix, &to_world_v(&b.matrix, &sub(&near, &sw.end))),
    );
    let point = tire_point(s, p, i, normal, target);
    save(s, b, pair, 12 + i, point, n, d);
}
fn block(s: &mut State, b: &SimBox, pair: &mut Pair, center: V, h: V, j: usize) {
    if h.iter().any(|&x| x <= 0.) {
        return;
    }
    let old = add(&s.prev_pos, &to_world_v(&s.prev_matrix, &center));
    let mut sw = sweep(s, b, center, old);
    let axes = AXES.map(|n| to_body_v(&b.matrix, &to_world_v(&s.matrix, &n)));
    let mut test = |n: V| {
        if length(&n) < 1e-9 {
            return true;
        }
        let n = unit(&n);
        sw.test(n, dot(&h, &axes.map(|a| dot(&n, &a).abs())))
    };
    for n in AXES {
        if !test(n) {
            return;
        }
    }
    for a in axes {
        if !test(a) {
            return;
        }
        for n in AXES {
            if !test(cross(&a, &n)) {
                return;
            }
        }
    }
    let Some((n, d)) = sw.result() else { return };
    let near = clamp_box(sw.end, b.half);
    let rel = sub(&near, &sw.end);
    let local = axes.map(|a| dot(&a, &rel));
    let mut pt = clamp_box(local, h);
    for k in 0..3 {
        let proj = dot(&axes[k], &n);
        if proj.abs() > 1e-5 {
            pt[k] = -proj.signum() * h[k];
        }
    }
    save(s, b, pair, j, add(&center, &pt), n, d);
}
// OMTM2 only. Radial hull rays can miss a post until the truck reference
// reaches it. Sweep the authored body envelope instead on upright pillars
// that span the chassis. Leave low obstacles and overhead signs to stock.
pub(super) fn post_body(s: &mut State, p: &Params, b: &SimBox, pair: &mut Pair) -> bool {
    if b.dynamic || b.mass != 0. || b.matrix[4].abs() < 0.99999
        || b.half[1] <= b.half[0].max(b.half[2]) || p.scrape_points.len() < 12
        || (s.pos[1] - b.pos[1]).abs() >= b.half[1] {
        return false;
    }
    let mut lo = s.point(0);
    let mut hi = lo;
    for i in 1..12 {
        let q = s.point(i);
        for k in 0..3 {
            lo[k] = lo[k].min(q[k]);
            hi[k] = hi[k].max(q[k]);
        }
    }
    let half = scale(&sub(&hi, &lo), 0.5);
    if half.iter().any(|&v| v <= 0.) || b.half[0].max(b.half[2]) >= half[0] {
        return false;
    }
    let center = scale(&add(&lo, &hi), 0.5);
    let slot = if s.depths[0] < s.depths[10] { 0 } else { 10 };
    block(s, b, pair, center, half, slot);
    true
}
