//! Port of `src/sim/mtm2/truck/autopilot.ts`: the autopilot (MTM2_PHYSICS.md §12, §14.22, §14.23): CPU trucks, and
//! the player with autopilot on, follow the course. Each tick the truck may move on to the next segment; then, at the
//! start of its step, the segment becomes a line to follow, which gives the steering and a target speed, and the
//! speed controller turns the target into throttle and brakes.
//!
//! Traffic (`0x483600`, §14.25, passing and following other trucks) is in `traffic.rs`. The TS passes the trucks in
//! the context (`traffic`); here `apply_autopilot_traffic` takes them, with the truck's index among them.

use crate::mtm2::constants::{Mtm2Rules, ENGINE, G, INV_G};
use crate::mtm2::math::{hypot2, hypot3, max, min, to_world};
use crate::mtm2::truck::drivetrain::gear_ratio;
use crate::mtm2::truck::dynamics::truck_weight;
use crate::mtm2::truck::params::Mtm2TruckParams;
use crate::mtm2::truck::state::Mtm2TruckState;
use crate::mtm2::truck::traffic::{apply_traffic_with, Others, TrafficTruck, TruckEntry};
use crate::mtm2::world::course::{next_segment_index, oriented_segment, CourseSegment, CourseStraight};
use std::f64::consts::PI;

type V3 = [f64; 3];
const TWO_PI: f64 = PI * 2.0;

/// The game's angle wrap: `a - trunc(a / 2 pi) 2 pi`, then into [-pi, pi].
pub fn wrap_game(a: f64) -> f64 {
    let mut w = a - (a / TWO_PI).trunc() * TWO_PI;
    if w > PI {
        w -= TWO_PI;
    }
    if w < -PI {
        w += TWO_PI;
    }
    w
}

/// The game's heading, `atan2(dx, dz)`, with its special cases for a zero component.
pub fn heading_of(dx: f64, dz: f64) -> f64 {
    if dx == 0.0 {
        return if dz < 0.0 { PI } else { 0.0 };
    }
    if dz == 0.0 {
        return if dx >= 0.0 { PI / 2.0 } else { -PI / 2.0 };
    }
    dx.atan2(dz)
}

/// What the autopilot reads of the course and the race.
#[derive(Clone, Copy)]
pub struct AutopilotContext<'a> {
    pub course: &'a [CourseSegment],
    /// The height query with box and ramp tops (`0x550090`).
    pub height: &'a dyn Fn(f64, f64) -> f64,
    pub dt: f64,
    /// The frame time the game's frame-dependent autopilot terms assume (the steering command, the air integrator,
    /// the look-ahead and the speed controller all scale with the frame time); the port's fixed step is shorter.
    /// AUTOPILOT_FRAME_DT when None.
    pub frame_dt: Option<f64>,
    /// 0 Rookie, 1 Intermediate, 2 Professional.
    pub difficulty: i32,
    /// The SIT's `Sonic` flag (§6.5).
    pub sonic_track: bool,
    /// Drag mode: no 17 ft/s floor, rear steer x1.25.
    pub drag_mode: bool,
    /// Another game's rules: Community Patch 4's Sonic values and drag steering. MTM2's when None.
    pub rules: Option<&'a Mtm2Rules>,
    /// The course is driven the other way round (GOLD mode, `0x647564`).
    pub reversed: bool,
    /// Rubber-banding (§14.23): this truck's place, and whether it is a CPU truck while the player is not first.
    pub place: Option<f64>,
    pub rubber_band: bool,
    /// Community Patch 3's AI Speed for a computer truck: the target speed is multiplied by it last, after the 17
    /// ft/s floor and the speed limit. None or 1: none.
    pub ai_speed: Option<f64>,
}

impl<'a> AutopilotContext<'a> {
    /// A context with every option off.
    pub fn new(course: &'a [CourseSegment], height: &'a dyn Fn(f64, f64) -> f64, dt: f64, difficulty: i32) -> Self {
        AutopilotContext {
            course,
            height,
            dt,
            frame_dt: None,
            difficulty,
            sonic_track: false,
            drag_mode: false,
            rules: None,
            reversed: false,
            place: None,
            rubber_band: false,
            ai_speed: None,
        }
    }

    /// Segment `i` as driven (turned round on a reversed course).
    pub fn segment(&self, i: usize) -> Option<CourseSegment> {
        oriented_segment(self.course, i, self.reversed)
    }
}

/// **Hypothesis** (MTM2_PHYSICS.md 14.22): the game was tuned at about 30 frames per second, and the autopilot's
/// frame-dependent terms use that frame time rather than the port's step.
pub const AUTOPILOT_FRAME_DT: f64 = 1.0 / 30.0;

const K_DEFAULT: f64 = 1.75;
const K_SONIC: f64 = 2.0;
const SLOPE_K_DEFAULT: f64 = 0.45;
const SLOPE_K_SONIC: f64 = 1.0;

fn segment_gain(difficulty: i32) -> f64 {
    match difficulty {
        0 => 0.5,
        2 => 1.0,
        _ => 0.75,
    }
}

/// The average of the four tires' forward speeds (`v_fwd`, tire +0x50), ft/s.
pub fn tire_forward_speed(s: &Mtm2TruckState, p: &Mtm2TruckParams) -> f64 {
    let t = &s.tires;
    (t[0].spin + t[1].spin + t[2].spin + t[3].spin) * p.tire_radius_ft * 0.25
}

/// The estimated time to the end of the truck's segment (`0x480ba0`, §14.24): on a straight, accelerating then
/// braking into the next corner's speed; on an arc, the arc left at the current speed.
pub fn segment_eta(s: &mut Mtm2TruckState, p: &Mtm2TruckParams, seg: &CourseSegment, height: &dyn Fn(f64, f64) -> f64) -> f64 {
    let v = tire_forward_speed(s, p);
    let (x, z) = (s.pos[0], s.pos[2]);
    let seg = match seg {
        CourseSegment::Arc(a) => {
            let left = wrap_game(heading_of(x - a.centre[0], z - a.centre[2]) - a.exit_angle).abs();
            return (a.radius * left) / (if v < 0.1 { 0.1 } else { v });
        }
        CourseSegment::Straight(st) => st,
    };
    let e = seg.end;
    let (dx, dy, dz) = (e[0] - x, e[1] - height(x, z), e[2] - z);
    let d = (dx * dx + dy * dy + dz * dz).sqrt();
    let b = if s.ap.accel < 0.1 { 0.1 } else { s.ap.accel };
    if s.ap.decel < 0.1 {
        s.ap.decel = 0.1;
    }
    let (a, vc) = (s.ap.decel, seg.speed);
    let run = (a * (d - seg.dec_point) * 2.0 + (vc * vc - v * v)) / ((a + b) * 2.0);
    let (mut vp, mut t1) = (v, 0.0);
    if run > 0.0 {
        vp = max(0.0, b * run * 2.0 + v * v).sqrt();
        t1 = (vp - v) / b;
    }
    t1 + (vp - vc) / a
}

/// The next segment (§14.23): when the truck is closer to the segment's end line than its `cdec_point`, it moves on.
/// Returns whether it did. With the truck's parameters, the time to the new segment's end is set too (§14.24).
pub fn advance_autopilot_segment(s: &mut Mtm2TruckState, ctx: &AutopilotContext<'_>, p: Option<&Mtm2TruckParams>) -> bool {
    let course = ctx.course;
    if course.is_empty() {
        return false;
    }
    let Some(seg) = ctx.segment(s.ap.segment) else { return false };
    let (x, z) = (s.pos[0], s.pos[2]);
    let distance = match &seg {
        CourseSegment::Arc(a) => {
            let (ex, ez) = (a.exit_angle.sin() * a.radius * 2.0, a.exit_angle.cos() * a.radius * 2.0);
            let (rx, rz) = (x - a.centre[0], z - a.centre[2]);
            if ex * rx + ez * rz <= 0.0 {
                a.dec_point * 2.0
            } else {
                // Distance from the line through the centre along the exit direction.
                let l = hypot2(ex, ez);
                if l == 0.0 { 999999.0 } else { (rx * ez - rz * ex).abs() / l }
            }
        }
        CourseSegment::Straight(st) => {
            let ni = next_segment_index(course, s.ap.segment, ctx.reversed) % course.len();
            let next = ctx.segment(ni).expect("in range");
            let n: V3 = match &next {
                CourseSegment::Arc(a) => a.centre,
                CourseSegment::Straight(ns) => ns.start,
            };
            distance_to_end_line(st, &n, x, z)
        }
    };
    if !(distance < seg.dec_point()) {
        return false;
    }
    s.ap.integral = 0.0;
    s.ap.segments_passed += 1;
    s.ap.segment = next_segment_index(course, s.ap.segment, ctx.reversed);
    let Some(entered) = ctx.segment(s.ap.segment) else {
        // The TS reads `course[segment]` as undefined here and fails on it; a course always holds its next index.
        return true;
    };
    if let CourseSegment::Straight(_) = entered {
        let mut bonus = 0.0;
        if ctx.rubber_band && ctx.difficulty != 2 && ctx.place.unwrap_or(99.0) <= 2.0 {
            let vz = s.bvel[2];
            bonus = (((vz - vz.trunc()) * 5.0) / ctx.place.unwrap_or(1.0)).trunc() * 0.1;
        }
        s.ap.gain = segment_gain(ctx.difficulty) - bonus;
    }
    if let Some(p) = p {
        s.ap.eta = segment_eta(s, p, &entered, ctx.height);
    }
    true
}

/// The truck's distance (x, z) from a straight's end line: across it, where the next arc begins.
fn distance_to_end_line(seg: &CourseStraight, n: &V3, x: f64, z: f64) -> f64 {
    let (st, e) = (seg.start, seg.end);
    let d = [e[0] - st[0], e[1] - st[1], e[2] - st[2]];
    let l = hypot3(d[0], d[1], d[2]);
    let u = if l == 0.0 { [0.0, 1.0, 0.0] } else { [d[0] / l, d[1] / l, d[2] / l] };
    let t = u[0] * (n[0] - st[0]) + u[1] * (n[1] - st[1]) + u[2] * (n[2] - st[2]);
    let (fx, fz) = (u[0] * t + st[0], u[2] * t + st[2]);
    let (mut nx, mut nz) = (fx - n[0], fz - n[2]);
    let nl = hypot2(nx, nz);
    if nl == 0.0 {
        // Repaired courses can join two straights with a shared point (a connector straight in place of an arc).
        // Use the end line itself (perpendicular to the current straight) instead of a degenerate zero line.
        let hl = hypot2(u[0], u[2]);
        if hl > 1e-9 {
            nx = -u[2] / hl;
            nz = u[0] / hl;
        } else {
            nx = 1.0;
            nz = 0.0;
        }
    } else {
        nx /= nl;
        nz /= nl;
    }
    // The line from F - 200 n to F + 200 n.
    let (ax, az) = (fx + nx * 200.0, fz + nz * 200.0);
    let (bx, bz) = (fx - nx * 200.0 - ax, fz - nz * 200.0 - az);
    let (px, pz) = (x - ax, z - az);
    let bl = hypot2(bx, bz);
    if bl == 0.0 { 999999.0 } else { (px * bz - pz * bx).abs() / bl }
}

/// The line the truck follows on a segment (§14.22).
fn segment_line(s: &Mtm2TruckState, seg: &CourseSegment, dt: f64) -> (V3, V3) {
    let arc = match seg {
        CourseSegment::Straight(st) => return (st.start, st.end),
        CourseSegment::Arc(a) => a,
    };
    let iv = to_world(&s.matrix, s.bvel[0], s.bvel[1], s.bvel[2]);
    let l = [
        s.pos[0] + iv[0] * dt * 2.0 - arc.centre[0],
        s.pos[1] + iv[1] * dt * 2.0 - arc.centre[1],
        s.pos[2] + iv[2] * dt * 2.0 - arc.centre[2],
    ];
    let ll = hypot3(l[0], l[1], l[2]);
    let mut u = if ll == 0.0 { [0.0, 1.0, 0.0] } else { [l[0] / ll, l[1] / ll, l[2] / ll] };
    let theta = if u[0] != 0.0 && u[2] != 0.0 { u[0].atan2(u[2]) } else { heading_of(u[0], u[2]) };
    let span = wrap_game(arc.exit_angle - arc.entry_angle);
    let f = wrap_game(theta - arc.entry_angle) / span;
    if f < 0.0 || f > 1.0 {
        let a = if f <= 1.0 { arc.entry_angle } else { arc.exit_angle };
        u[0] = a.sin();
        u[2] = a.cos();
    }
    let t: V3 = if span > 0.0 { [u[2], 0.0, -u[0]] } else { [-u[2], 0.0, u[0]] };
    let pp = [arc.centre[0] + arc.radius * u[0], arc.centre[1] + arc.radius * u[1], arc.centre[2] + arc.radius * u[2]];
    (
        [pp[0] - t[0] * 100.0, pp[1] - t[1] * 100.0, pp[2] - t[2] * 100.0],
        [pp[0] + t[0] * 100.0, pp[1] + t[1] * 100.0, pp[2] + t[2] * 100.0],
    )
}

/// The autopilot's controls for this step (§14.22): steering, then throttle and brakes, written into `s.controls`.
/// Run at the start of the step, before `step_truck`. No traffic (see `apply_autopilot_traffic`).
pub fn apply_autopilot(s: &mut Mtm2TruckState, p: &Mtm2TruckParams, ctx: &AutopilotContext<'_>) {
    apply_autopilot_with::<TruckEntry>(s, p, ctx, None);
}

/// `apply_autopilot` for truck `i` of `trucks`, with traffic (§14.25) among all of them (the TS's `ctx.traffic`,
/// this truck included).
pub fn apply_autopilot_traffic<T: TrafficTruck>(trucks: &mut [T], i: usize, ctx: &AutopilotContext<'_>) {
    let (before, rest) = trucks.split_at_mut(i);
    let (me, after) = rest.split_first_mut().expect("truck index in range");
    let (s, p) = me.parts_mut();
    let others = Others { before, after, me: i };
    apply_autopilot_with(s, p, ctx, Some(&others));
}

pub(crate) fn apply_autopilot_with<T: TrafficTruck>(
    s: &mut Mtm2TruckState, p: &Mtm2TruckParams, ctx: &AutopilotContext<'_>, traffic: Option<&Others<'_, T>>,
) {
    let dt = ctx.dt;
    let fdt = ctx.frame_dt.unwrap_or(AUTOPILOT_FRAME_DT);
    if ctx.course.is_empty() {
        return;
    }
    let Some(seg) = ctx.segment(s.ap.segment) else { return };
    let arc = seg.as_arc().copied();
    let sonic_pro = ctx.sonic_track && ctx.difficulty == 2;
    let k_grip = if sonic_pro { ctx.rules.and_then(|r| r.sonic_tire_cf).unwrap_or(K_SONIC) } else { K_DEFAULT };
    let k_slope = if sonic_pro { ctx.rules.and_then(|r| r.sonic_straight_brake).unwrap_or(SLOPE_K_SONIC) } else { SLOPE_K_DEFAULT };
    let (sp, ep) = segment_line(s, &seg, fdt);
    let (x, y, z) = (s.pos[0], s.pos[1], s.pos[2]);

    // Bearing and cross-track error.
    let hs = heading_of(ep[0] - sp[0], ep[2] - sp[2]);
    let (dx, dz, dy) = (ep[0] - x, ep[2] - z, ep[1] - (ctx.height)(x, z));
    let d = (dx * dx + dy * dy + dz * dz).sqrt();
    let b = wrap_game(heading_of(dx, dz) - hs);
    let e = b.sin() * d;
    let mut c = if d > 50.0 { max(-1.0, min(1.0, 0.02 * e)).asin() } else { b };
    s.ap.cross_track = e;
    s.ap.correction = c;
    let cl = if arc.is_some() { 0.5 } else { 0.125 };
    c = max(-cl, min(cl, c));

    // Target speed.
    let h_e = (ctx.height)(ep[0], ep[2]);
    let (wx, wy, wz) = (ep[0] - x, h_e - y + 6.0, ep[2] - z);
    let wl = hypot3(wx, wy, wz);
    let wy_u = if wl == 0.0 { 1.0 } else { wy / wl };
    let t = &s.tires;
    let mu = (t[0].mu + t[1].mu + t[2].mu + t[3].mu) * 0.25;
    let decel = G * wy_u + mu * max(0.0, 1.0 - wy_u * wy_u).sqrt() * k_slope * G;
    s.ap.decel = decel;
    let g_ = s.ap.gain;
    let mut target;
    if let Some(a) = &arc {
        let (rx, rz) = (x - a.centre[0], z - a.centre[2]);
        let th = heading_of(rx, rz);
        let h_out = (ctx.height)(a.centre[0] + th.sin() * (a.radius + 5.0), a.centre[2] + th.cos() * (a.radius + 5.0));
        let h_in = (ctx.height)(a.centre[0] + th.sin() * (a.radius - 5.0), a.centre[2] + th.cos() * (a.radius - 5.0));
        let b_here = ((h_out - h_in) * 0.1).atan();
        let mut ratio = (b_here.sin() + b_here.cos() * k_grip) / (a.bank.sin() + a.bank.cos() * k_grip);
        let wide = hypot2(rx, rz) - a.radius;
        if wide > 0.0 {
            let k2 = if ctx.sonic_track { ctx.rules.and_then(|r| r.sonic_curve_speed).unwrap_or(0.75) } else { 0.725 };
            ratio *= min(max(0.0, (k2 * wide + a.radius) / a.radius).sqrt(), 1.2);
        }
        if ratio < 0.1 {
            ratio = 0.1;
        }
        target = a.speed * max(0.0, g_).sqrt() * max(0.0, mu / k_grip).sqrt() * ratio.sqrt();
    } else {
        let v0 = seg.speed() * max(0.0, g_).sqrt();
        target = max(0.0, v0 * v0 + decel * d * 2.0).sqrt() * max(0.0, mu / k_grip).sqrt();
    }

    // Traffic (§14.25) may lower the target and replace the correction.
    if let Some(others) = traffic {
        (c, target) = apply_traffic_with(s, p, ctx, others, hs, c, target);
    }

    // Steering.
    let err = wrap_game(hs - s.euler[2] + c);
    let mut cmd = 22.0 * fdt * err;
    if e.abs() > 32.0 && arc.is_none() {
        cmd *= min(e.abs() * 0.03125, 1.5);
    }
    let iv = to_world(&s.matrix, s.bvel[0], s.bvel[1], s.bvel[2]);
    let speed = hypot3(iv[0], iv[1], iv[2]);
    if speed > 14.67 && s.tires.iter().all(|t| !t.on_ground) {
        // Per frame the integrator gains clamp(err): `/ dt * gain * dt` in the code.
        s.ap.integral += max(-0.5, min(0.5, err)) * 1.0 * (dt / fdt);
        cmd += s.ap.integral;
    }
    if d < 30.0 {
        cmd *= d * (1.0 / 30.0);
    }
    if arc.is_none() {
        cmd *= min((20.0 / s.bvel[2]).abs().sqrt(), 1.0);
    }
    cmd = max(-0.45, min(0.45, cmd));
    let slew = if ctx.drag_mode { ctx.rules.and_then(|r| r.drag_cpu_steer_slew).unwrap_or(1.0) } else { 1.0 };
    {
        let ctl = &mut s.controls;
        ctl.steer -= (ctl.steer - cmd) * 6.66 * slew * dt;
        ctl.steer = max(-0.45, min(0.45, ctl.steer));
        ctl.rear_steer = -ctl.steer * 0.33 * (if ctx.drag_mode { 1.25 } else { 1.0 });
    }

    // Speed control (0x4805d0).
    let ctl = s.controls;
    let t = &s.tires;
    let drag = (ctl.brake_rear * 0.8 + 0.02) * (t[2].grip + t[3].grip) + (ctl.brake_front * 0.8 + 0.02) * (t[0].grip + t[1].grip);
    let rpm = s.rpm;
    let torque = ((ENGINE.a * rpm + ENGINE.b) * rpm + ENGINE.c) * ctl.throttle;
    let mass = truck_weight(p) * INV_G;
    let acc = (torque / p.tire_radius_ft) * gear_ratio(ctl.gear) * p.transfer_ratio - drag;
    let wheels = tire_forward_speed(s, p);
    let predicted = (acc / mass) * fdt * 0.05 + wheels;
    if !ctx.drag_mode && target < 17.0 {
        target = 17.0;
    }
    if let CourseSegment::Straight(st) = &seg {
        if st.ctype == 1 && st.speed_limit >= 10.0 && st.speed_limit < target {
            target = st.speed_limit;
        }
    }
    if let Some(ai) = ctx.ai_speed {
        if ai != 1.0 {
            target *= ai;
        }
    }
    let u = 1.2 * fdt * (target - predicted);
    let ctl = &mut s.controls;
    if u >= 0.0 {
        ctl.throttle = min(u, 1.0);
        ctl.brake_front = 0.0;
        ctl.brake_rear = 0.0;
    } else {
        let brake = min(-u, 1.0);
        ctl.throttle = 0.0;
        ctl.brake_front = brake;
        ctl.brake_rear = brake;
    }
    s.ap.target = target;
}
