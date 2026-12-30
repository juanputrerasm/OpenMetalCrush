//! Port of `src/sim/mtm2/collide/truck-truck.ts`: a truck against a truck (MTM2_PHYSICS.md §7.4, §14.20): each
//! truck's hull points against the other's hull box, the faster truck pushed out along the axis the relative motion
//! leaves by soonest, and the inelastic force law with the lighter truck's mass; after each pass, the wheels against
//! the wheels (a rim point of one tire against the other's cylinder). As for boxes, each contact replaces the pair's
//! forces and only the last one is applied.
//!
//! The wheel contact's response is the one part Monster Truck Madness 1 does differently (`rules`, constants.rs): its
//! `0x467fd0` against MTM2's `0x491e20`.
//!
//! The TS tells the two trucks apart by identity (`O === slow`, `A === first`); here they are index 0 (the pair's
//! first, `a`) and 1 (`b`).

use crate::mtm2::collide::truck_pair::ForceMoment;
use crate::mtm2::constants::{Mtm2Rules, WheelImpact, INV_G};
use crate::mtm2::math::{add, cross, dot, hypot2, hypot3, js_sign, max, min, scale, sub, to_body_v, to_world_v, unit};
use crate::mtm2::truck::dynamics::truck_weight;
use crate::mtm2::truck::params::Mtm2TruckParams;
use crate::mtm2::truck::recovery::truck_radius;
use crate::mtm2::truck::state::Mtm2TruckState;
use crate::mtm2::world::wrap::with_nearest;

type V3 = [f64; 3];

/// A truck in a pair test: its state, mutated, and its parameters.
pub struct TruckBody<'a> {
    pub s: &'a mut Mtm2TruckState,
    pub p: &'a Mtm2TruckParams,
}

fn len(a: &V3) -> f64 {
    hypot3(a[0], a[1], a[2])
}

/// A body point's velocity, `bvel + omega x r` with omega = (q, r, p) on (x, y, z).
fn point_velocity(s: &Mtm2TruckState, r: &V3) -> V3 {
    let [p, q, w] = s.rates;
    [s.bvel[0] + (w * r[2] - p * r[1]), s.bvel[1] + (p * r[0] - q * r[2]), s.bvel[2] + (q * r[1] - w * r[0])]
}

/// Whether `r` (O's axes) is inside O's hull box: two half boxes of its hull points (§14.20).
fn inside_hull_box(hull: &[[f64; 3]], r: &V3) -> bool {
    let (p1, p2, p3, p9, p11, p12) = (hull[0], hull[1], hull[2], hull[8], hull[10], hull[11]);
    if r[2] >= 0.0 {
        return r[2] <= p1[2] && p1[0] <= r[0] && r[0] <= p2[0] && p1[1] <= r[1] && r[1] <= p3[1];
    }
    p11[2] <= r[2] && p11[0] <= r[0] && r[0] <= p12[0] && p11[1] <= r[1] && r[1] <= p9[1]
}

struct PairForces {
    masses: Option<[f64;2]>,
    impulse: f64,
    /// Each truck's force and moment in its own axes, from the last contact.
    a: Option<ForceMoment>,
    b: Option<ForceMoment>,
    /// Whether a hull point met the other's hull box, and whether a tire met a tire.
    hull: bool,
    wheels: bool,
}

/// What two trucks met with in a step: their hulls, their tires, both or neither.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TruckContact {
    pub hull: bool,
    pub wheels: bool,
}

/// The pair test of two trucks (§14.20). `a` is the pair's first truck. Pair forces go to each truck's `ext_force` /
/// `ext_moment`; the faster truck is moved out of the slower one. Returns what met (for a host's sounds and effects).
/// `rules`: MTM2_RULES and `world_ft`: 8192 in the TS defaults.
pub fn collide_trucks(a: TruckBody<'_>, b: TruckBody<'_>, dt: f64, rules: &Mtm2Rules, world_ft: f64) -> TruckContact {
    // Across the world's seam the two are a world apart by their numbers: `b` is tested as the copy nearest `a`.
    let (ax, az) = (a.s.pos[0], a.s.pos[2]);
    let bp = b.p;
    with_nearest(b.s, ax, az, world_ft, move |bs| {
        let mut bodies = [(a.s, a.p), (bs, bp)];
        collide_near(&mut bodies, dt, rules)
    })
}

type Bodies<'a, 'b> = [(&'a mut Mtm2TruckState, &'b Mtm2TruckParams); 2];

fn collide_near(t: &mut Bodies<'_, '_>, dt: f64, rules: &Mtm2Rules) -> TruckContact {
    if t[0].0.heli_timer > 0.0 || t[1].0.heli_timer > 0.0 {
        return TruckContact::default();
    }
    let (ra, rb) = (truck_radius(t[0].1), truck_radius(t[1].1));
    let (pa, pb) = (t[0].0.pos, t[1].0.pos);
    let d = hypot3(pa[0] - pb[0], pa[1] - pb[1], pa[2] - pb[2]);
    if d >= ra + rb {
        return TruckContact::default();
    }
    let speed = |s: &Mtm2TruckState| len(&to_world_v(&s.matrix, &s.bvel));
    let (slow, fast) = if speed(t[1].0) < speed(t[0].0) { (1, 0) } else { (0, 1) };
    let m_eff = min(truck_weight(t[0].1), truck_weight(t[1].1)) * INV_G;
    let mut out = PairForces { masses: None, impulse: 0., a: None, b: None, hull: false, wheels: false };
    pass(t, fast, slow, slow, m_eff, dt, &mut out);
    wheels(t, fast, slow, slow, m_eff, dt, &mut out, rules);
    pass(t, slow, fast, slow, m_eff, dt, &mut out);
    wheels(t, slow, fast, slow, m_eff, dt, &mut out, rules);
    for (k, f) in [(0usize, out.a), (1usize, out.b)] {
        let Some(f) = f else { continue };
        for i in 0..3 {
            t[k].0.ext_force[i] += f.f[i];
            t[k].0.ext_moment[i] += f.m[i];
        }
    }
    TruckContact { hull: out.hull, wheels: out.wheels }
}

/// The points of `T` against the hull box of `O`.
fn pass(bodies: &mut Bodies<'_, '_>, o: usize, t: usize, slow: usize, m_eff: f64, dt: f64, out: &mut PairForces) {
    let (mo, mt) = (bodies[o].0.matrix, bodies[t].0.matrix);
    let po = bodies[o].1;
    let hull = &po.scrape_points;
    let radius = truck_radius(po);
    // T's points as world offsets, formed once; the positions are read as they move.
    let mut offsets = [[0.0f64; 3]; 12];
    for (j, off) in offsets.iter_mut().enumerate() {
        *off = to_world_v(&mt, &bodies[t].0.point(j));
    }
    for (j, w) in offsets.iter().enumerate() {
        let (ts, os) = (&bodies[t].0.pos, &bodies[o].0.pos);
        let dw = [ts[0] + w[0] - os[0], ts[1] + w[1] - os[1], ts[2] + w[2] - os[2]];
        if !(dw[0] * dw[0] + dw[1] * dw[1] + dw[2] * dw[2] < radius * radius) {
            continue;
        }
        let r = to_body_v(&mo, &dw);
        if !inside_hull_box(hull, &r) {
            continue;
        }
        let pp = bodies[t].0.point(j);
        respond(bodies, o, t, slow, &pp, &r, m_eff, dt, out);
    }
}

fn respond(
    bodies: &mut Bodies<'_, '_>, o: usize, t: usize, slow: usize, pp: &V3, r: &V3, m_eff: f64, dt: f64,
    out: &mut PairForces,
) {
    let (mo, mt) = (bodies[o].0.matrix, bodies[t].0.matrix);
    let hull = &bodies[o].1.scrape_points;
    let vtw = to_world_v(&mt, &point_velocity(bodies[t].0, pp));
    let vt = to_body_v(&mo, &vtw);
    let vo = point_velocity(bodies[o].0, r);
    let v = [vo[0] - vt[0], vo[1] - vt[1], vo[2] - vt[2]];
    let (p1, p2, p3, p9, p11, p12) = (hull[0], hull[1], hull[2], hull[8], hull[10], hull[11]);
    let rear = v[2] <= 0.0;
    let dx = ((if v[0] <= 0.0 { if rear { p11 } else { p1 } } else if rear { p12 } else { p2 })[0] - r[0]).abs();
    let dy = ((if v[1] <= 0.0 { if rear { p11 } else { p1 } } else if rear { p9 } else { p3 })[1] - r[1]).abs();
    let dz = ((if rear { p11 } else { p1 })[2] - r[2]).abs();
    let tt = [
        if v[0] == 0.0 { 100.0 } else { dx / v[0] },
        if v[1] == 0.0 { 1e6 } else { dy / v[1] },
        if v[2] == 0.0 { 100.0 } else { dz / v[2] },
    ];
    // The axis the relative motion leaves by soonest (0x48c3d0).
    let mut k: Option<usize> = None;
    let aa = [tt[0].abs(), tt[1].abs(), tt[2].abs()];
    if aa[1] <= aa[0] {
        if aa[2] <= aa[1] {
            if tt[2] != 0.0 {
                k = Some(2);
            }
        } else if tt[1] != 0.0 {
            k = Some(1);
        }
    } else if aa[2] <= aa[0] {
        if tt[2] != 0.0 {
            k = Some(2);
        }
    } else if tt[0] != 0.0 {
        k = Some(0);
    }
    let Some(k) = k else { return };
    if out.masses.is_some() {
        let mut n=[0.;3];
        n[k]=if r[k]>=0. {1.} else {-1.};
        out.hull=true;
        impact(bodies,o,*r,*pp,n,[dx,dy,dz][k],out);
        return;
    }
    let tk = aa[k];
    let push = to_world_v(&mo, &[v[0] * tk, v[1] * tk, v[2] * tk]);
    // The faster truck moves.
    if o == slow {
        for i in 0..3 {
            bodies[t].0.pos[i] += push[i];
        }
    } else {
        for i in 0..3 {
            bodies[o].0.pos[i] -= push[i];
        }
    }
    let mut e = [0.0; 3];
    e[k] = js_sign(tt[k]);
    let f = ((v[0] * e[0] + v[1] * e[1] + v[2] * e[2]).abs() / dt) * m_eff;
    let fo = [-f * e[0], -f * e[1], -f * e[2]];
    let fw = to_world_v(&mo, &[f * e[0], f * e[1], f * e[2]]);
    let ft = to_body_v(&mt, &fw);
    out.hull = true;
    let for_o = ForceMoment { f: fo, m: cross(r, &fo) };
    let for_t = ForceMoment { f: ft, m: cross(pp, &ft) };
    if o == 0 {
        out.a = Some(for_o);
        out.b = Some(for_t);
    } else {
        out.a = Some(for_t);
        out.b = Some(for_o);
    }
}

/// A tire's half axis in body axes (§14.20): `(w/2)(cos d cos a, cos d sin a, sin d)`.
fn half_axis(s: &Mtm2TruckState, p: &Mtm2TruckParams, wheel: usize) -> V3 {
    let front = wheel < 2;
    let a = s.axles[if front { 0 } else { 1 }].articulation;
    let d = if front { s.controls.steer } else { s.controls.rear_steer };
    let k = p.tire_width_ft * 0.5;
    [a.cos() * d.cos() * k, a.sin() * d.cos() * k, d.sin() * k]
}

fn rho(p: &Mtm2TruckParams) -> f64 {
    hypot2(p.tire_width_ft * 0.5, p.tire_radius_ft)
}

fn hub_world(s: &Mtm2TruckState, k: usize) -> V3 {
    add(&s.pos, &to_world_v(&s.matrix, &s.tires[k].hub))
}

/// The wheels of `B` against the wheels of `A` (`0x491950`, §14.20).
fn wheels(
    bodies: &mut Bodies<'_, '_>, a: usize, b: usize, slow: usize, m_eff: f64, dt: f64, out: &mut PairForces,
    rules: &Mtm2Rules,
) {
    let ra = truck_radius(bodies[a].1);
    for bw in 0..4 {
        if !(len(&sub(&hub_world(bodies[b].0, bw), &bodies[a].0.pos)) < rho(bodies[b].1) + ra) {
            continue;
        }
        for aw in 0..4 {
            wheel_pair(bodies, a, aw, b, bw, slow, m_eff, dt, out, rules);
        }
    }
}

fn wheel_pair(
    bodies: &mut Bodies<'_, '_>, a: usize, aw: usize, b: usize, bw: usize, slow: usize, m_eff: f64, dt: f64,
    out: &mut PairForces, rules: &Mtm2Rules,
) {
    let (sa, pa) = (&*bodies[a].0, bodies[a].1);
    let (sb, pb) = (&*bodies[b].0, bodies[b].1);
    let (m_a, m_b) = (sa.matrix, sb.matrix);
    let (h_a, h_b) = (hub_world(sa, aw), hub_world(sb, bw));
    if !(len(&sub(&h_a, &h_b)) < rho(pa) + rho(pb)) {
        return;
    }
    // B's rim point nearest A's hub, in B's axes, then A's.
    let (c_b, ax_b) = (sb.tires[bw].hub, half_axis(sb, pb, bw));
    let db = unit(&scale(&ax_b, 2.0));
    let q = to_body_v(&m_b, &sub(&h_a, &h_b));
    let t = dot(&db, &q);
    let e = if t <= 0.0 { sub(&c_b, &ax_b) } else { add(&c_b, &ax_b) };
    let rb = add(&e, &scale(&unit(&sub(&q, &scale(&db, t))), pb.tire_radius_ft));
    let ra = to_body_v(&m_a, &sub(&add(&sb.pos, &to_world_v(&m_b, &rb)), &sa.pos));
    // Inside A's wheel: the axis from the inner face outward.
    let (c_a, ax_a) = (sa.tires[aw].hub, half_axis(sa, pa, aw));
    let left = pa.hubs[aw][0] < 1.0;
    let s_pt = if left { add(&c_a, &ax_a) } else { sub(&c_a, &ax_a) };
    let axis = if left { scale(&ax_a, -2.0) } else { scale(&ax_a, 2.0) };
    let al = len(&axis);
    let dist = if al == 0.0 { 999999.0 } else { len(&cross(&sub(&ra, &s_pt), &axis)) / al };
    if !(dist <= pa.tire_radius_ft) {
        return;
    }
    let rel = sub(&ra, &c_a);
    if !(max(0.0, dot(&rel, &rel) - dist * dist).sqrt() <= pa.tire_width_ft * 0.5) {
        return;
    }
    respond_wheels(bodies, a, aw, b, bw, slow, m_eff, dt, out, &ra, &rb, &e, &unit(&axis), rules);
}

/// The velocity a wheel contact's force is made from, in A's axes. MTM2: half the relative velocity. MTM1: axis by
/// axis, the larger in magnitude of the two points' velocities (B's on a tie), replaced by the relative velocity
/// when that is smaller in magnitude.
pub fn impact_velocity(v_a: &V3, v_b: &V3, rel: &V3, rules: &Mtm2Rules) -> V3 {
    if rules.wheel_impact == WheelImpact::Half {
        return scale(rel, 0.5);
    }
    let mut out = [0.0; 3];
    for k in 0..3 {
        let big = if v_b[k].abs() < v_a[k].abs() { v_a[k] } else { v_b[k] };
        out[k] = if rel[k].abs() < big.abs() { rel[k] } else { big };
    }
    out
}

/// The wheel contact's response (`0x491e20`, §14.20), in A's axes.
fn respond_wheels(
    bodies: &mut Bodies<'_, '_>, a: usize, aw: usize, b: usize, bw: usize, slow: usize, m_eff: f64, dt: f64,
    out: &mut PairForces, ra: &V3, rb: &V3, eb: &V3, d: &V3, rules: &Mtm2Rules,
) {
    let (sa, pa) = (&*bodies[a].0, bodies[a].1);
    let (sb, pb) = (&*bodies[b].0, bodies[b].1);
    let (m_a, m_b) = (sa.matrix, sb.matrix);
    let v_bw = to_world_v(&m_b, &point_velocity(sb, rb));
    let v_b = to_body_v(&m_a, &v_bw);
    let v_a = point_velocity(sa, ra);
    let v = sub(&v_b, &v_a);
    let nv = scale(&v, -1.0);
    let n = unit(&nv);
    let c_a = sa.tires[aw].hub;
    let (r_a, r_b) = (pa.tire_radius_ft, pb.tire_radius_ft);
    let off = sub(ra, &c_a);
    let k = dot(d, &off);
    let da = max(0.0, pa.tire_width_ft * 0.5 - k);
    let rad = sub(&off, &scale(d, k));
    let u = unit(&rad);
    let e_a = to_body_v(&m_a, &sub(&add(&sb.pos, &to_world_v(&m_b, eb)), &sa.pos));
    let w = unit(&sub(ra, &e_a));
    let cos_t = dot(&w, &u).abs();
    let ec = sub(&e_a, &c_a);
    let e = sub(&ec, &scale(d, dot(d, &ec)));
    let l = len(&e);
    let pv = sub(&nv, &scale(d, dot(d, &nv)));
    // The distance from A's axis to the line through e and rad - p.
    let c1 = sub(&sub(&rad, &pv), &e);
    let c1l = len(&c1);
    let delta = if c1l == 0.0 { 999999.0 } else { len(&cross(&scale(&e, -1.0), &c1)) / c1l };
    let lam = max(0.0, l * l - delta * delta).sqrt();
    let big_l = r_b * cos_t + r_a;
    let mu = max(0.0, big_l * big_l - delta * delta).sqrt();
    let dr = if dot(&n, &unit(&e)) >= 0.0 { mu - lam } else { lam + mu };
    let ta = if nv[0] == 0.0 { 100.0 } else { da / nv[0] };
    let tr = if nv[2] == 0.0 { 100.0 } else { dr / nv[2] };
    let (depth, nn, radial);
    if tr.abs() <= ta.abs() {
        if tr == 0.0 {
            return;
        }
        depth = dr;
        nn = unit(&pv);
        radial = true;
    } else {
        if ta == 0.0 {
            return;
        }
        depth = da;
        nn = *d;
        radial = false;
    }
    if out.masses.is_some() {
        out.wheels=true;
        if radial && l>1e-8 {
            impact(bodies,a,*ra,*rb,scale(&e,1./l),big_l-l,out);
        } else {
            impact(bodies,a,*ra,*rb,*d,da,out);
        }
        return;
    }
    let f_mag = (dot(&impact_velocity(&v_a, &v_b, &v, rules), &nn).abs() / dt) * m_eff;
    let mut f = scale(&nn, f_mag);
    if radial {
        // Spinning tyres climb.
        let mut sp = 0.0;
        let (ta_, tb) = (&sa.tires[aw], &sb.tires[bw]);
        if ta_.on_ground || !rules.wheel_spin_needs_ground {
            sp = r_a * ta_.spin;
        }
        if tb.on_ground || !rules.wheel_spin_needs_ground {
            sp += r_b * tb.spin;
        }
        let g = (sp / dt) * m_eff * rules.wheel_spin_climb;
        f[1] += -g * nn[2];
        f[2] += g * nn[1];
    }
    // The faster truck moves out.
    let push = to_world_v(&m_a, &scale(&nn, depth + 0.05));
    let f_a = scale(&f, -1.0);
    let fw = to_world_v(&m_a, &f);
    let f_b = to_body_v(&m_b, &fw);
    if a == slow {
        for i in 0..3 {
            bodies[b].0.pos[i] += push[i];
        }
    } else {
        for i in 0..3 {
            bodies[a].0.pos[i] -= push[i];
        }
    }
    out.wheels = true;
    let for_a = ForceMoment { f: f_a, m: cross(ra, &f_a) };
    let for_b = ForceMoment { f: f_b, m: cross(rb, &f_b) };
    if a == 0 {
        out.a = Some(for_a);
        out.b = Some(for_b);
    } else {
        out.a = Some(for_b);
        out.b = Some(for_a);
    }
}
// Offline Simulation uses the existing hull and cylinder contact queries.
// Solve each closing contact immediately so subsequent points see the change
// in contact speed. The stock per-frame force/acceleration caps are for
// continuous forces and would discard part of a short collision impulse.
pub fn simulation_pair(a: TruckBody<'_>, b: TruckBody<'_>, masses: [f64;2], rules: &Mtm2Rules, world_ft:f64) -> (TruckContact,f64) {
    let (x,z)=(a.s.pos[0],a.s.pos[2]);
    with_nearest(b.s,x,z,world_ft,move |bs| {

        if a.s.heli_timer>0. || bs.heli_timer>0. || len(&sub(&a.s.pos,&bs.pos)) >= truck_radius(a.p)+truck_radius(b.p) {
            return (TruckContact::default(),0.);
        }
        let mut bodies=[(a.s,a.p),(bs,b.p)];
        let mut out=PairForces {a:None,b:None,hull:false,wheels:false,masses:Some(masses),impulse:0.};
        for (o,t) in [(0,1),(1,0)] {
            pass(&mut bodies,o,t,0,0.,1.,&mut out);
            wheels(&mut bodies,o,t,0,0.,1.,&mut out,rules);
            wheel_hull(&mut bodies,o,t,&mut out);
        }
        (TruckContact{hull:out.hull,wheels:out.wheels},out.impulse)
    })
}

// Frictionless, zero restitution. Inertia is stored in roll/pitch/yaw order.
// The AI still drives on the race's original engine. Scale its rotational
// inertia by the same mass ratio, keeping the proxy's radii of gyration.
fn impact(t:&mut Bodies<'_, '_>, a:usize, ra:V3, rb:V3, n:V3, depth:f64, out:&mut PairForces) {
    let b=1-a;
    let masses=out.masses.unwrap();
    let world=to_world_v(&t[a].0.matrix,&n);
    let axes=[scale(&n,-1.),to_body_v(&t[b].0.matrix,&world)];
    let mut angular=[[0.;3];2];
    let mut closing=0.;
    let mut inverse=0.;
    for (i,(k,r)) in [(a,ra),(b,rb)].into_iter().enumerate() {
        let (s,p)=&t[k];
        let arm=sub(&r,&p.cg_offset);
        closing-=dot(&point_velocity(s,&arm),&axes[i]);
        let lever=cross(&arm,&axes[i]);
        let [roll,pitch,yaw]=p.inertia;
        for j in 0..3 {
            angular[i][j]=lever[j]*p.mass_slug/(masses[k]*[pitch,yaw,roll][j]);
        }
        inverse+=1./masses[k]+dot(&lever,&angular[i]);
    }
    if !(closing>0. && inverse>0.) {return;}
    let impulse=closing/inverse;
    out.impulse+=impulse;
    for (i,k) in [a,b].into_iter().enumerate() {
        let s=&mut t[k].0;
        let shift=depth.max(0.)*masses[1-k]/(masses[0]+masses[1]);
        for j in 0..3 {
            s.pos[j]+=world[j]*if i==0 {-shift} else {shift};
            s.bvel[j]+=axes[i][j]*impulse/masses[k];
            s.rates[(j+1)%3]+=angular[i][j]*impulse;
        }
    }
}

// A large tire can hit the side of a low body without either hull corner
// entering the other hull, or the two sets of tires touching each other.
// Test the tread against each half of the stock body box in its local axes.
fn wheel_hull(t:&mut Bodies<'_, '_>, a:usize, b:usize, out:&mut PairForces) {
    let (ma,mb)=(t[a].0.matrix,t[b].0.matrix);
    let h=&t[b].1.scrape_points;
    let boxes=[
        ([h[0][0],h[0][1],0.],[h[1][0],h[2][1],h[0][2]]),
        (h[10],[h[11][0],h[8][1],0.])
    ];
    for i in 0..4 {
        let axis=to_body_v(&mb,&to_world_v(&ma,&half_axis(t[a].0,t[a].1,i)));
        let length=len(&axis);
        if length<1e-8 {continue;}
        let dir=scale(&axis,1./length);
        for (lo,hi) in boxes {
            if (0..3).any(|k| !(lo[k]<=hi[k])) {continue;}
            let hub=to_body_v(&mb,&sub(&hub_world(t[a].0,i),&t[b].0.pos));
            let mut q=hub;
            // Alternating projection between the axle segment and the box.
            for _ in 0..3 {
                let p=std::array::from_fn(|k|q[k].clamp(lo[k],hi[k]));
                q=add(&hub,&scale(&dir,dot(&dir,&sub(&p,&hub)).clamp(-length,length)));
            }
            let rb=std::array::from_fn(|k|q[k].clamp(lo[k],hi[k]));
            let delta=sub(&rb,&q);
            let dist=len(&delta);
            if dist<1e-8 || dist>=t[a].1.tire_radius_ft {continue;}
            let axial=dot(&sub(&rb,&hub),&dir);
            if axial.abs()>length+1e-6 {continue;}
            let n=to_body_v(&ma,&to_world_v(&mb,&scale(&delta,1./dist)));
            let ra=to_body_v(&ma,&sub(&add(&t[b].0.pos,&to_world_v(&mb,&rb)),&t[a].0.pos));
            out.wheels=true;
            impact(t,a,ra,rb,n,t[a].1.tire_radius_ft-dist,out);
        }
    }
}
