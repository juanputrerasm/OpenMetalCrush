//! Port of OpenMTM2's `src/game/cpr-driver.js`: CART Precision Racing's autopilot (CART.EXE 0x468620; CPR_PHYSICS.md
//! 14.2 and 14.3), for CPR cars under CPR physics.
//!
//! It drives the SIT course the track already has (straights with MTM2's arcs built between them, as CART.EXE builds
//! them, 0x412cd0): the corner speed of each arc from the car's own grip, wings and weight at 75% of its limit, a
//! braking curve to the next arc and a check of the arc after it, the game's throttle and brake law, and its steering
//! gains on straights and arcs. A car behind another holds to a speed it can stop from, and moves aside by 0.75 of the
//! room to pass. The same driver gives the player's aids: Auto-Brake, Auto-Throttle, Stay on track and Stay on Line.
//!
//! The JS's own parts (14.2): the road's width at the car comes from the .TRK centreline (`width_at`) in place of
//! 0x4b5920; the arc's understeer term (car word 0x555) is left out; a pass shifts the whole line rather than refitting
//! each corner's circle (0x467f00); the pits are not driven.

use openphotex_sim::mtm2::{hypot2, js_sign, max, min, ControlState, CourseSegment, Mtm2TruckState};
use std::f64::consts::PI;

const G_FT: f64 = 32.174;
const TWO_PI: f64 = PI * 2.0;
const HALF_PI: f64 = PI / 2.0;

/// The corner speed is this share of v^2 at the car's limit (0x5b1a98: 0.75 of the speed).
pub const CPR_AP_CORNER_SHARE: f64 = 0.5625;
/// The slowest corner speed squared, (ft/s)^2 (0x44610000: 30 ft/s).
pub const CPR_AP_MIN_V2: f64 = 900.0;
/// The aerodynamic share d of the corner speed law is held to this (0x5b1a80).
const AERO_SHARE_MAX: f64 = 0.95;
/// Next segment when this many seconds of speed from a straight's end (0x5ec5a0; the player's 0x5b1a28).
const ADVANCE_S: f64 = 0.1;
const ADVANCE_S_PLAYER: f64 = 0.2;
/// Throttle law (0x5b1b30, 0x5b1b38, 0x5b1b40, 0x5b1b48).
const SPEED_GAIN: f64 = 0.1;
const ACCEL_GAIN: f64 = 0.005;
const PEDAL_EASE: f64 = 12.0;
const PEDAL_EASE_MAX: f64 = 0.8;
/// Straight steering: the line gain (0x5ec5a8; the player's 0x5b1bc0), its hold (0x5b1bd0) and fade (0x5b1bf0).
const LINE_DIV: f64 = 100.0;
const LINE_DIV_PLAYER: f64 = 300.0;
const LINE_HOLD: f64 = 0.1745;
const FADE_FT_S: f64 = 250.0;
/// The heading gain on a straight (0x5ec5b4, 0x5ec5ac, 0x5ec5b0).
const HEAD_FT: f64 = 20.0;
const HEAD_CAP: f64 = 2.0;
const HEAD_MIN: f64 = 0.75;
/// Arc steering: the radius gain (0x5ec590; the player's 0x5b1a58 as a multiplier) and heading gain.
const ARC_DIV: f64 = 80.0;
const ARC_MUL_PLAYER: f64 = 0.01;
const ARC_HEAD_FT: f64 = 20.0;
const ARC_HEAD_CAP: f64 = 1.5;
const ARC_HEAD_FLOOR: f64 = -0.5;
const ARC_HEAD_MIN: f64 = 0.5;
/// The wheel eases to its target by min(10 dt, 0.75) a step (0x5b1b28, 0x5ec5b8, 0x5ec5a4).
const STEER_EASE: f64 = 10.0;
const STEER_EASE_MAX: f64 = 0.75;
/// Outside an arc's line the target drops by min(e, 15) x 1.75, or 26.25 past 15 ft (0x5b1b08, 0x5b1b18, 0x5b1b10).
const WIDE_FT: f64 = 15.0;
const WIDE_PER_FT: f64 = 1.75;
const WIDE_MAX: f64 = 26.25;
/// Behind a car: the gap kept, feet (0x5b1860), and the least deceleration assumed (0x5b1890).
const FOLLOW_GAP_FT: f64 = 26.2;
const FOLLOW_DECEL_MIN: f64 = -0.05;
/// A pass: the lane fraction (0x5b1948) toward the side away from the car ahead.
const PASS_LANE: f64 = 0.75;
/// The aids' window (14.3): its width toward the line, the edge gains on a straight and an arc, Stay on Line's room.
const AID_WINDOW: f64 = 0.1;
const AID_EDGE_STRAIGHT: f64 = 1.0 / 300.0;
const AID_EDGE_ARC: f64 = 1.0 / 75.0;
const AID_ARC_HEAD: f64 = 1.5;
const LINE_ROOM_FT: f64 = 6.0;
/// Spin Correction: a car this far off the course's heading with its velocity against it is turned round (0x5b1b70).
pub const CPR_SPIN_CORRECTION_RAD: f64 = 1.2566370616;

/// The JS's: the road's width when the track gives none, feet.
const DEFAULT_WIDTH_FT: f64 = 40.0;
/// The JS's: how fast the line moves across to pass, feet a second.
const LANE_RATE_FT_S: f64 = 10.0;
/// The JS's: a car ahead counts for following within this, feet ahead and across.
const AHEAD_FT: f64 = 200.0;
const AHEAD_ACROSS_FT: f64 = 7.0;

/// The game's angle wrap to [-pi, pi].
pub fn wrap_angle(a: f64) -> f64 {
    let mut w = a - (a / TWO_PI).trunc() * TWO_PI;
    if w > PI {
        w -= TWO_PI;
    }
    if w < -PI {
        w += TWO_PI;
    }
    w
}

/// The skill levels (0x5e7024).
pub const CPR_SKILL_LEVELS: [&str; 3] = ["rookie", "intermediate", "professional"];

/// The aids each skill level turns on (14.3; the game leaves them to the dialog).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CprAidLevel {
    pub skill: usize,
    /// 0 none, 1 Auto-Brake, 2 Auto-Throttle too (controlflag).
    pub control: u8,
    /// 0 none, 1 Stay on track, 2 Stay on Line (steeringHelp).
    pub steering_help: u8,
    pub abs: bool,
    pub traction_control: bool,
    pub spin_correction: bool,
    /// The player's grip (0x5e7334) and off-road grip on Professional (6.2).
    pub grip_scale: f64,
    pub offroad_grip: Option<f64>,
}

/// `cprAids`: an unknown level is Rookie's.
pub fn cpr_aids(level: Option<&str>) -> CprAidLevel {
    let i = level.and_then(|l| CPR_SKILL_LEVELS.iter().position(|&s| s == l)).unwrap_or(0);
    CprAidLevel {
        skill: i,
        control: if i == 0 { 1 } else { 0 },
        steering_help: if i < 2 { 1 } else { 0 },
        abs: i < 2,
        traction_control: i < 2,
        spin_correction: i < 2,
        grip_scale: if i == 0 { 1.0 } else { 0.8 },
        offroad_grip: if i == 2 { Some(0.4) } else { None },
    }
}

/// A course segment as the driver reads it (CART.EXE's records, 0x412cd0).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CprSeg {
    Straight { start: [f64; 3], end: [f64; 3], heading: f64, dir: [f64; 2], length: f64, rise: f64 },
    Arc { centre: [f64; 3], entry: f64, exit: f64, radius: f64, sweep: f64, length: f64 },
}

impl CprSeg {
    pub fn is_arc(&self) -> bool {
        matches!(self, CprSeg::Arc { .. })
    }
    fn length(&self) -> f64 {
        match *self {
            CprSeg::Straight { length, .. } | CprSeg::Arc { length, .. } => length,
        }
    }
}

fn straight(start: [f64; 3], end: [f64; 3]) -> CprSeg {
    let (dx, dz) = (end[0] - start[0], end[2] - start[2]);
    let h = hypot2(dx, dz);
    let length = if h == 0.0 || h.is_nan() { 1.0 } else { h };
    CprSeg::Straight { start, end, heading: dx.atan2(dz), dir: [dx / length, dz / length], length, rise: end[1] - start[1] }
}

/// `cprCourse`: each segment of the built course with its heading, direction and length (a straight) or sweep and
/// length (an arc).
pub fn cpr_course(course: &[CourseSegment]) -> Vec<CprSeg> {
    let n = course.len();
    course
        .iter()
        .enumerate()
        .map(|(i, s)| match s {
            CourseSegment::Arc(a) => {
                // An arc between parallel straights has no centre (the line crossing fails, as in the game): the JS
                // drives it as a straight from the one before to the one after.
                if !(a.radius.is_finite() && a.centre[0].is_finite() && a.centre[2].is_finite()) {
                    let end_of = |k: usize| match &course[k] {
                        CourseSegment::Straight(b) => b.end,
                        _ => a.centre,
                    };
                    let start_of = |k: usize| match &course[k] {
                        CourseSegment::Straight(b) => b.start,
                        _ => a.centre,
                    };
                    return straight(end_of((i + n - 1) % n), start_of((i + 1) % n));
                }
                let sweep = wrap_angle(a.exit_angle - a.entry_angle);
                CprSeg::Arc { centre: a.centre, entry: a.entry_angle, exit: a.exit_angle, radius: a.radius, sweep, length: sweep.abs() * a.radius }
            }
            CourseSegment::Straight(st) => straight(st.start, st.end),
        })
        .collect()
}

/// A point of the .TRK centreline: where it is, and the road's width to its left and right.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CprLinePoint {
    pub pos: [f64; 3],
    pub left: f64,
    pub right: f64,
}

/// `createWidthLookup`: the road's full width nearest a point (`DEFAULT_WIDTH_FT` without a centreline).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WidthLookup {
    points: Vec<CprLinePoint>,
}

pub fn create_width_lookup(points: &[CprLinePoint]) -> WidthLookup {
    WidthLookup { points: points.iter().copied().filter(|p| p.left.is_finite() && p.right.is_finite()).collect() }
}

impl WidthLookup {
    pub fn at(&self, pos: &[f64; 3]) -> f64 {
        let Some(first) = self.points.first() else { return DEFAULT_WIDTH_FT };
        let mut best = first;
        let mut best_d = f64::INFINITY;
        for p in &self.points {
            let d = (p.pos[0] - pos[0]).powi(2) + (p.pos[2] - pos[2]).powi(2);
            if d < best_d {
                best_d = d;
                best = p;
            }
        }
        let w = best.left + best.right;
        if w > 4.0 { w } else { DEFAULT_WIDTH_FT }
    }
}

/// The car's figures the autopilot reads (`cprCarFigures`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CprCarFigures {
    pub weight: f64,
    pub mass: f64,
    pub cl: f64,
    pub cd: f64,
    pub area: f64,
    pub rho: f64,
    pub steer_lock: f64,
    pub wheelbase: f64,
    pub half_width: f64,
}

/// `cprCarFigures(params, aero, refArea, airDensity)`.
pub fn cpr_car_figures(
    weight_lb: f64, front_axle_z: f64, rear_axle_z: f64, wheel_anchors: &[[f64; 3]], steering_lock: f64, cl: f64, cd: f64, ref_area: f64,
    air_density: f64,
) -> CprCarFigures {
    let half_width = if wheel_anchors.is_empty() {
        3.5
    } else {
        wheel_anchors.iter().map(|a| a[0].abs()).fold(f64::NEG_INFINITY, max) + 0.5
    };
    let wb = (front_axle_z - rear_axle_z).abs();
    CprCarFigures {
        weight: weight_lb,
        mass: weight_lb / G_FT,
        cl,
        cd,
        area: ref_area,
        rho: air_density,
        steer_lock: steering_lock,
        wheelbase: if wb == 0.0 || wb.is_nan() { 9.8 } else { wb },
        half_width,
    }
}

/// The distance squared from p to the segment a-b in x and z (0x466fe0).
fn segment_distance2(p: &[f64; 3], a: &[f64; 3], b: &[f64; 3]) -> f64 {
    let (ux, uz) = (b[0] - a[0], b[2] - a[2]);
    let len2 = ux * ux + uz * uz;
    let (wx, wz) = (p[0] - a[0], p[2] - a[2]);
    let t = if len2 > 0.0 { max(0.0, min(1.0, (wx * ux + wz * uz) / len2)) } else { 0.0 };
    (wx - ux * t).powi(2) + (wz - uz * t).powi(2)
}

/// The straight nearest to `pos`, as a course index.
pub fn nearest_straight(segs: &[CprSeg], pos: &[f64; 3]) -> usize {
    let mut best = 0;
    let mut best_d = f64::INFINITY;
    for (i, s) in segs.iter().enumerate() {
        if let CprSeg::Straight { start, end, .. } = s {
            let d = segment_distance2(pos, start, end);
            if d < best_d {
                best_d = d;
                best = i;
            }
        }
    }
    best
}

/// Another car, as the driver sees it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CprOther {
    pub pos: [f64; 3],
    pub speed: f64,
}

/// One step's context: the car's figures, the step, the load table (`cpr_mu`, x1.1875 already), the other cars,
/// whether this is the player's car (its gains) and whether the controls are only worked out (`dry_run`).
pub struct CprDriveContext<'a> {
    pub car: &'a CprCarFigures,
    pub dt: f64,
    pub mu: fn(f64, bool) -> f64,
    pub others: &'a [CprOther],
    pub player: bool,
    pub dry_run: bool,
}

/// What a step gives the aids.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CprAp {
    pub index: usize,
    pub target: f64,
    pub pedal: f64,
    pub steer: f64,
    pub e: f64,
    pub room: f64,
    pub aid_centre: f64,
    pub aid_edge: f64,
    pub course_heading: f64,
    pub passing: bool,
}

/// One car's autopilot (`createCprDriver`).
#[derive(Debug, Clone, PartialEq)]
pub struct CprDriver {
    segs: std::sync::Arc<Vec<CprSeg>>,
    width: std::sync::Arc<WidthLookup>,
    index: Option<usize>,
    v2corner: f64,
    accel: f64,
    last_forward: Option<f64>,
    steer: f64,
    pedal: f64,
    lane: f64,
    grade: f64,
}

pub fn create_cpr_driver(segs: std::sync::Arc<Vec<CprSeg>>, width: std::sync::Arc<WidthLookup>) -> CprDriver {
    CprDriver { segs, width, index: None, v2corner: CPR_AP_MIN_V2, accel: 0.0, last_forward: None, steer: 0.0, pedal: 0.0, lane: 0.0, grade: 0.0 }
}

impl CprDriver {
    /// The segment it drives, once it has stepped.
    pub fn index(&self) -> Option<usize> {
        self.index
    }

    /// One step: sets `state.controls` (or, with `dry_run`, only works them out) and returns what the aids need.
    /// `draft` is the car's draft factor (1 alone).
    pub fn step(&mut self, state: &mut Mtm2TruckState, draft: f64, ctx: &CprDriveContext<'_>) -> Option<CprAp> {
        let segs = self.segs.clone();
        let n = segs.len();
        let car = ctx.car;
        let (dt, mu_of, player) = (ctx.dt, ctx.mu, ctx.player);
        if n == 0 {
            return None;
        }
        let next = |i: usize, k: usize| (i + k) % n;
        let pos = state.pos;
        let mut index = match self.index {
            Some(i) => i,
            None => nearest_straight(&segs, &pos),
        };
        let heading = state.euler[2];
        let v = state.bvel[2];
        // The forward acceleration, smoothed by a quarter a step (word 0x396).
        if let Some(last) = self.last_forward {
            self.accel += ((v - last) / dt - self.accel) * 0.25;
        }
        self.last_forward = Some(v);
        let width = self.width.at(&pos);
        let room = max(0.0, width * 0.5 - car.half_width);

        // The segment: past a straight's end (less 0.1 s of speed), past an arc onto the next straight.
        for _ in 0..4 {
            match segs[index] {
                CprSeg::Straight { end, dir, .. } => {
                    let left = (end[0] - pos[0]) * dir[0] + (end[2] - pos[2]) * dir[1];
                    if left < max(0.0, v) * (if player { ADVANCE_S_PLAYER } else { ADVANCE_S }) {
                        index = next(index, 1);
                    } else {
                        break;
                    }
                }
                CprSeg::Arc { .. } => match segs[next(index, 1)] {
                    CprSeg::Arc { .. } => {
                        index = next(index, 1);
                        continue;
                    }
                    CprSeg::Straight { start, dir, .. } => {
                        let left = (start[0] - pos[0]) * dir[0] + (start[2] - pos[2]) * dir[1];
                        if left < 0.0 {
                            index = next(index, 1);
                        } else {
                            break;
                        }
                    }
                },
            }
        }

        // The car ahead (the one being drafted): nearest on the line in front.
        let (hx, hz) = (heading.sin(), heading.cos());
        let mut leader: Option<(f64, f64, f64)> = None;
        for o in ctx.others {
            let (dx, dz) = (o.pos[0] - pos[0], o.pos[2] - pos[2]);
            let along = dx * hx + dz * hz;
            let across = dx * hz - dz * hx;
            if along > 0.0 && along < AHEAD_FT && across.abs() < AHEAD_ACROSS_FT && leader.map_or(true, |l| along < l.0) {
                leader = Some((along, across, o.speed));
            }
        }

        // The grip of each axle at this speed (14.2), and the two axles' mean.
        let q = 0.5 * car.rho * car.area * draft;
        let load = (car.weight + q * car.cl * v * v) * 0.25;
        let tires = &state.tires;
        let on = |a: usize, b: usize| ((if tires[a].on_ground { 1.0 } else { 0.0 }) + (if tires[b].on_ground { 1.0 } else { 0.0 })) / 2.0;
        let (on_front, on_rear) = (on(0, 1), on(2, 3));
        let mu_f = mu_of(load, true) * on_front;
        let mu_r = mu_of(load, false) * on_rear;
        let mu_sum = mu_f + mu_r;
        let mu = mu_sum * 0.5;
        let corner_v2 = |r: f64| {
            let d = min(AERO_SHARE_MAX, (mu * car.cl * q * r) / car.mass);
            if d >= 1.0 { 4e6 } else { ((mu * r * G_FT) / (1.0 - d)) * CPR_AP_CORNER_SHARE }
        };
        let grade_now = self.grade;
        let decel_at = |u2: f64, grade: f64| (-mu_sum * (q * car.cl * u2 + car.weight) * 0.5 + grade - car.cd * q * u2) / car.mass;
        // The braking deceleration: at the corner speed, three quarters of the way to the one at this speed if less.
        let a_corner = decel_at(self.v2corner, grade_now);
        let a_now = (-mu_sum * (car.weight + q * car.cl * v * v) * 0.5 + grade_now - car.cd * q * v * v) / car.mass;
        let a_brake = a_corner + 0.75 * max(0.0, a_now - a_corner);

        let lane = self.lane;
        let s = segs[index];
        let (mut target2, e, steer_target, aid_centre, aid_edge);
        match s {
            CprSeg::Straight { start, end, heading: seg_heading, dir, length, rise } => {
                self.grade = -(rise / length) * car.weight;
                // The JS's `decelAt` reads `grade` as it is when called: the new one from here on.
                let grade = self.grade;
                let along = (end[0] - pos[0]) * dir[0] + (end[2] - pos[2]) * dir[1];
                let next_arc = segs[next(index, 1)];
                self.v2corner = max(
                    CPR_AP_MIN_V2,
                    match next_arc {
                        CprSeg::Arc { radius, sweep, .. } => corner_v2(radius + if sweep >= 0.0 { lane * room } else { -lane * room }),
                        _ => 4e6,
                    },
                );
                let mut cap2 = 4e6;
                // The arc after it (course 2 in the game: the same line).
                if let CprSeg::Arc { radius, .. } = segs[next(index, 3)] {
                    let v2after = corner_v2(radius);
                    if v2after < self.v2corner {
                        let a = decel_at(v2after, grade);
                        let need = (v2after - v * v) / (a * 2.0);
                        let room_ft = max(0.0, segs[next(index, 2)].length()) + next_arc.length() + max(0.0, along);
                        if room_ft < need {
                            cap2 = room_ft * a * -2.0 + v2after;
                        }
                    }
                }
                target2 = min(cap2, a_brake * max(0.0, along) * -2.0 + self.v2corner);
                // The line: the car's distance left of it, less the pass's shift.
                e = (pos[0] - start[0]) * -seg_heading.cos() + (pos[2] - start[2]) * seg_heading.sin() - lane * room;
                let heading_err = wrap_angle(seg_heading - heading);
                let k = max(HEAD_MIN, (HEAD_CAP - min(e.abs() / HEAD_FT, HEAD_CAP)) * 0.5);
                let line_term = max(-LINE_HOLD, min(LINE_HOLD, e / (if player { LINE_DIV_PLAYER } else { LINE_DIV })));
                steer_target = (FADE_FT_S / max(v, FADE_FT_S)) * line_term + heading_err * k;
                aid_centre = heading_err;
                aid_edge = AID_EDGE_STRAIGHT;
            }
            CprSeg::Arc { centre, exit, radius, sweep, .. } => {
                let grade = self.grade;
                let sign = if sweep >= 0.0 { 1.0 } else { -1.0 };
                let r = radius + sign * lane * room;
                self.v2corner = max(CPR_AP_MIN_V2, corner_v2(r));
                target2 = self.v2corner;
                let (dx, dz) = (pos[0] - centre[0], pos[2] - centre[2]);
                let phi = dx.atan2(dz);
                // The angle left to the arc's exit (word 0x515), and the next arc's check.
                let mut left_angle = wrap_angle(exit - phi);
                if left_angle * sweep < 0.0 && left_angle.abs() > sweep.abs() * 0.5 {
                    left_angle = sweep * 1.01;
                }
                if let CprSeg::Arc { radius: fr, .. } = segs[next(index, 2)] {
                    let v2n = corner_v2(fr);
                    if v2n < target2 {
                        let a = decel_at(v2n, grade);
                        let need = (v2n - target2) / (a * 2.0);
                        let room_ft = max(0.0, segs[next(index, 1)].length()) + left_angle.abs() * r;
                        if room_ft < need {
                            target2 = min(target2, room_ft * a * -2.0 + v2n);
                        }
                    }
                }
                target2 = max(CPR_AP_MIN_V2, target2);
                let radial = hypot2(dx, dz) - r;
                // Wide of the line through the arc: slower.
                let sw = if sweep == 0.0 || sweep.is_nan() { 1.0 } else { sweep };
                let progress = 1.0 - left_angle / sw;
                let mut target = target2.sqrt();
                if progress > 0.0 && radial > 0.0 {
                    target -= if radial <= WIDE_FT { radial * WIDE_PER_FT } else { WIDE_MAX };
                }
                target2 = max(0.0, target).powi(2);
                let tangent = wrap_angle(phi + sign * HALF_PI);
                let heading_err = wrap_angle(tangent - heading);
                let mut x = if player { radial * 0.1 } else { radial / ARC_HEAD_FT };
                x = min(x, ARC_HEAD_CAP);
                if x < ARC_HEAD_FLOOR {
                    x = ARC_HEAD_FLOOR;
                }
                let k = max(ARC_HEAD_MIN, ARC_HEAD_CAP - x.abs());
                let radius_term = (if player { radial * ARC_MUL_PLAYER } else { radial / ARC_DIV }) * sign;
                let own = (car.wheelbase / max(1.0, r)) * sign;
                steer_target = heading_err * k + radius_term + own;
                // e as the distance left of the line: outside is left on a right-hand arc.
                e = radial * sign;
                aid_centre = own + heading_err * AID_ARC_HEAD;
                aid_edge = AID_EDGE_ARC;
            }
        }

        // A car more than twice the road's width off the line picks the straight nearest to it next step.
        if e.abs() > width * 2.0 {
            index = nearest_straight(&segs, &pos);
        }
        let mut target = max(0.0, target2).sqrt();
        // Behind a car: no faster than it can stop from (0x4661a0).
        if let Some((along, _, speed)) = leader {
            let a = min(FOLLOW_DECEL_MIN, a_brake);
            let allowed2 = speed * speed - a * (along - FOLLOW_GAP_FT) * 2.0;
            target = min(target, if allowed2 > 0.0 { allowed2.sqrt() } else { 0.0 });
        }
        // Passing: a faster car moves 0.75 of the room toward the side away from the one ahead, back once clear.
        let want = match leader {
            Some((along, across, speed)) if along < 80.0 && max(0.0, target2).sqrt() > speed + 3.0 => {
                if across >= 0.0 { -PASS_LANE } else { PASS_LANE }
            }
            _ => 0.0,
        };
        let step = if room > 0.0 { (LANE_RATE_FT_S * dt) / room } else { 1.0 };
        self.lane += js_sign(want - self.lane) * min((want - self.lane).abs(), step);

        // Throttle and brakes.
        let command = SPEED_GAIN * (target - v) - ACCEL_GAIN * max(0.0, self.accel);
        self.pedal += (command - self.pedal) * min(PEDAL_EASE * dt, PEDAL_EASE_MAX);
        self.pedal = max(-1.0, min(1.0, self.pedal));
        // The wheel.
        let ease = if player { STEER_EASE_MAX } else { min(STEER_EASE * dt, STEER_EASE_MAX) };
        self.steer += (steer_target - self.steer) * ease;
        self.steer = max(-car.steer_lock, min(car.steer_lock, self.steer));
        self.index = Some(index);

        let course_heading = match s {
            CprSeg::Arc { centre, sweep, .. } => {
                wrap_angle((pos[0] - centre[0]).atan2(pos[2] - centre[2]) + if sweep >= 0.0 { HALF_PI } else { -HALF_PI })
            }
            CprSeg::Straight { heading, .. } => heading,
        };
        let out = CprAp {
            index,
            target,
            pedal: self.pedal,
            steer: self.steer,
            e,
            room,
            aid_centre,
            aid_edge,
            course_heading,
            passing: self.lane != 0.0,
        };
        if !ctx.dry_run {
            let c = &mut state.controls;
            c.steer = self.steer;
            c.throttle = if self.pedal > 0.0 { self.pedal } else { 0.0 };
            let b = if self.pedal < 0.0 { -self.pedal } else { 0.0 };
            c.brake_front = b;
            c.brake_rear = b;
        }
        Some(out)
    }
}

/// The player's aids on their own controls (14.3, `applyCprAids`), from the autopilot's dry run `ap`.
pub fn apply_cpr_aids(controls: &mut ControlState, ap: Option<&CprAp>, aids: &CprAidLevel) {
    let Some(ap) = ap else { return };
    if aids.control >= 2 {
        controls.throttle = if ap.pedal > 0.0 { ap.pedal } else { 0.0 };
        let b = if ap.pedal < 0.0 { -ap.pedal } else { 0.0 };
        controls.brake_front = b;
        controls.brake_rear = b;
    } else if aids.control == 1 && ap.pedal < 0.0 {
        let brake = max(controls.brake_front, controls.brake_rear);
        if brake < -ap.pedal {
            controls.throttle = 0.0;
            controls.brake_front = -ap.pedal;
            controls.brake_rear = -ap.pedal;
        }
    }
    if aids.steering_help != 0 {
        let room = if aids.steering_help == 2 && !ap.passing { LINE_ROOM_FT } else { ap.room };
        let usable = max(0.5, room - 1.0);
        let share = min(1.0, ap.e.abs() / usable);
        let past = if ap.e.abs() >= usable { (if ap.e > 0.0 { ap.e - usable } else { ap.e + usable }) * ap.aid_edge } else { 0.0 };
        let centre = ap.aid_centre + past;
        let near = (1.0 - share) * AID_WINDOW;
        // The window opens 0.1 rad toward the line and closes toward the near edge (e > 0: the car is left of it).
        let lo = if ap.e > 0.0 { centre - near } else { centre - AID_WINDOW };
        let hi = if ap.e > 0.0 { centre + AID_WINDOW } else { centre + near };
        if controls.steer < lo {
            controls.steer = lo;
        } else if controls.steer > hi {
            controls.steer = hi;
        }
    }
}

/// Spin Correction (14.3): the heading to turn the player's car to, or None.
pub fn spin_correction(state: &Mtm2TruckState, ap: Option<&CprAp>) -> Option<f64> {
    let ap = ap?;
    let heading = state.euler[2];
    let off = wrap_angle(ap.course_heading - heading);
    if off.abs() <= CPR_SPIN_CORRECTION_RAD {
        return None;
    }
    // The world velocity: the body's turned by the body-to-world matrix.
    let (m, b) = (&state.matrix, &state.bvel);
    let vx = m[0] * b[0] + m[1] * b[1] + m[2] * b[2];
    let vz = m[6] * b[0] + m[7] * b[1] + m[8] * b[2];
    if vx * ap.course_heading.sin() + vz * ap.course_heading.cos() < 0.0 { Some(ap.course_heading) } else { None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wrap_and_the_aids_levels() {
        assert!((wrap_angle(3.0 * PI) - PI).abs() < 1e-12);
        assert_eq!(cpr_aids(Some("rookie")).control, 1);
        assert_eq!(cpr_aids(Some("professional")).offroad_grip, Some(0.4));
        assert_eq!(cpr_aids(Some("nothing")).skill, 0);
        assert_eq!(js_sign(0.0), 0.0);
    }

    #[test]
    fn a_width_lookup_without_a_line_gives_the_default() {
        assert_eq!(create_width_lookup(&[]).at(&[0.0; 3]), 40.0);
        let w = create_width_lookup(&[CprLinePoint { pos: [0.0; 3], left: 20.0, right: 30.0 }]);
        assert_eq!(w.at(&[10.0, 0.0, 0.0]), 50.0);
    }
}
