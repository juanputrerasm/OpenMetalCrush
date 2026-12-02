//! Port of `src/sim/mtm2/world/course.ts`: the course the autopilot drives (MTM2_PHYSICS.md §12).
//!
//! A SIT stores only the straights. When a level loads, the game inserts an arc between each straight and the next
//! (the last joining the first): the result alternates straight, arc, straight, arc..., numbered from 1, so straights
//! hold the odd numbers. Each straight's speed becomes the speed of the arc after it, and the last segment is flagged
//! `last_entry`.
//!
//! Arc construction (0x487c60), between straight i (A to B) and straight j (C to D), in x and z:
//! - If the gap C - B is at least 1 ft (in 3D), the corner P is where lines AB and CD cross, and the arc is a fillet
//!   tangent to both legs at the longer leg's distance from P. Otherwise the straights touch at B and the arc rounds
//!   the corner A, B, D with a 30 ft default.
//! - For turns sharper than 90 degrees, a flag picks the opposite side of the circle for the entry and exit angles,
//!   depending on which side of the first straight the gap lies.
//! - The centre's height and the bank come from the ground (terrain, boxes and ramp tops): the bank is
//!   atan((h(r + 5) - h(r - 5)) / 10) along the heading from the centre to the corner.
//! - The corner speed is sqrt(k · r · g · max(0.1, sin β + K cos β)), k = 0.725 (0.75 on Sonic tracks), K the tire
//!   grip factor (1.75).
//!
//! The TS tells an arc by `ctype === 2`; here a segment is an enum, so a straight is never an arc whatever its ctype.

use crate::mtm2::constants::{G, TIRE_GRIP_K};
use crate::mtm2::math::{hypot2, hypot3, max, min};
use serde::Deserialize;
use std::borrow::Cow;
use std::f64::consts::PI;

pub type Point3 = [f64; 3];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CourseStraight {
    pub ctype: i32,
    pub cspeed_type: i32,
    pub start: Point3,
    pub end: Point3,
    /// Distance before the end at which the truck starts slowing (ft).
    pub dec_point: f64,
    /// Target speed, ft/s: the next arc's corner speed once built.
    pub speed: f64,
    pub speed_limit: f64,
    pub track_width: f64,
    pub last_entry: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CourseArc {
    /// Centre x, ground height there, z.
    pub centre: Point3,
    /// Headings from the centre (atan2(dx, dz)) of the arc's start and end.
    pub entry_angle: f64,
    pub exit_angle: f64,
    pub radius: f64,
    pub dec_point: f64,
    pub speed: f64,
    /// Bank angle, rad (positive: the outside is higher).
    pub bank: f64,
    pub last_entry: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CourseSegment {
    Straight(CourseStraight),
    Arc(CourseArc),
}

impl CourseSegment {
    /// The SIT's type: the straight's own, 2 for an arc.
    pub fn ctype(&self) -> i32 {
        match self {
            CourseSegment::Straight(s) => s.ctype,
            CourseSegment::Arc(_) => 2,
        }
    }
    pub fn cspeed_type(&self) -> i32 {
        match self {
            CourseSegment::Straight(s) => s.cspeed_type,
            CourseSegment::Arc(_) => 1,
        }
    }
    pub fn speed(&self) -> f64 {
        match self {
            CourseSegment::Straight(s) => s.speed,
            CourseSegment::Arc(a) => a.speed,
        }
    }
    pub fn dec_point(&self) -> f64 {
        match self {
            CourseSegment::Straight(s) => s.dec_point,
            CourseSegment::Arc(a) => a.dec_point,
        }
    }
    pub fn last_entry(&self) -> bool {
        match self {
            CourseSegment::Straight(s) => s.last_entry,
            CourseSegment::Arc(a) => a.last_entry,
        }
    }
    fn set_last_entry(&mut self, v: bool) {
        match self {
            CourseSegment::Straight(s) => s.last_entry = v,
            CourseSegment::Arc(a) => a.last_entry = v,
        }
    }
    pub fn as_arc(&self) -> Option<&CourseArc> {
        match self {
            CourseSegment::Arc(a) => Some(a),
            CourseSegment::Straight(_) => None,
        }
    }
    pub fn as_straight(&self) -> Option<&CourseStraight> {
        match self {
            CourseSegment::Straight(s) => Some(s),
            CourseSegment::Arc(_) => None,
        }
    }
}

pub fn is_arc(s: &CourseSegment) -> bool {
    matches!(s, CourseSegment::Arc(_))
}

#[derive(Debug, Clone, Copy, Default)]
pub struct CourseBuildOptions {
    /// The level's track is named "Sonic": corner speeds use k = 0.75.
    pub sonic_track: bool,
    /// The tire grip factor K in the corner speed law (TIRE_GRIP_K when None).
    pub grip_k: Option<f64>,
}

const TWO_PI: f64 = 2.0 * PI;
const HALF_PI: f64 = PI / 2.0;

/// The game's angle wrap to [-π, π].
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

fn heading_of(dx: f64, dz: f64) -> f64 {
    dx.atan2(dz)
}

fn unit2(dx: f64, dz: f64) -> [f64; 2] {
    let len = hypot2(dx, dz);
    if len == 0.0 { [0.0, 0.0] } else { [dx / len, dz / len] }
}

/// Where lines AB and CD cross in x and z (0x468ee0), y = 0. Parallel lines give non-finite values, as in the game.
/// When either line has no extent in x, the game takes a shortcut that lands on the crossing only when the far line's
/// parameter comes out negative; it is kept.
pub fn line_intersection(a: &Point3, b: &Point3, c: &Point3, d: &Point3) -> Point3 {
    let dx1 = b[0] - a[0];
    let dx2 = d[0] - c[0];
    if dx1 == 0.0 || dx2 == 0.0 {
        if dx1 == 0.0 {
            let [ux, uz] = unit2(c[0] - d[0], c[2] - d[2]);
            let mut t = (d[0] - a[0]) / ux;
            if t < 0.0 {
                t = -t;
            }
            return [ux * t + d[0], 0.0, uz * t + d[2]];
        }
        let [ux, uz] = unit2(dx1, b[2] - a[2]);
        let mut t = (d[0] - a[0]) / ux;
        if t < 0.0 {
            t = -t;
        }
        return [ux * t + a[0], 0.0, uz * t + a[2]];
    }
    let neg_slope1 = (a[2] - b[2]) / dx1;
    let b1 = a[2] - ((b[2] - a[2]) / dx1) * a[0];
    let b2 = c[2] - ((d[2] - c[2]) / dx2) * c[0];
    let x = (b1 - b2) / (neg_slope1 - (c[2] - d[2]) / dx2);
    [x, 0.0, b1 - x * neg_slope1]
}

/// One arc (0x487c60): `from` and `to` are the ends of the two legs, `corner` the point they meet. `far_side` is the
/// sharp-turn flag; `fillet` false is the touching-straights case.
pub fn build_arc(
    from: &Point3, corner: &Point3, to: &Point3, far_side: bool, fillet: bool, ground: &dyn Fn(f64, f64) -> f64,
    options: &CourseBuildOptions,
) -> CourseArc {
    let leg_to = hypot2(to[0] - corner[0], to[2] - corner[2]);
    let leg_from = hypot2(from[0] - corner[0], from[2] - corner[2]);
    let ua = unit2(to[0] - corner[0], to[2] - corner[2]);
    let ub = unit2(from[0] - corner[0], from[2] - corner[2]);
    let dot = max(-1.0, min(1.0, ua[0] * ub[0] + ua[1] * ub[1]));
    let alpha = dot.acos() * 0.5;
    let bis = unit2(ua[0] + ub[0], ua[1] + ub[1]);

    let theta_c = if far_side { heading_of(bis[0], bis[1]) } else { heading_of(-bis[0], -bis[1]) };
    let reference = if far_side { heading_of(ub[0], ub[1]) } else { heading_of(-ub[0], -ub[1]) };
    let sense = wrap_angle(heading_of(ua[0], ua[1]) - reference);
    let half = HALF_PI - alpha;
    let entry_angle = wrap_angle(if sense > 0.0 { theta_c - half } else { theta_c + half });
    let exit_angle = wrap_angle(if sense > 0.0 { theta_c + half } else { theta_c - half });

    let (radius, cx, cz);
    if fillet {
        radius = alpha.tan() * max(leg_to, leg_from);
        let dist = radius / alpha.sin();
        cx = corner[0] + bis[0] * dist;
        cz = corner[2] + bis[1] * dist;
    } else {
        let r = 30.0 / alpha.cos();
        let r2 = r * r;
        if r2 >= 1800.0 {
            cx = corner[0] + bis[0] * r;
            cz = corner[2] + bis[1] * r;
            radius = max(0.0, r2 - 900.0).sqrt();
        } else {
            let dist = 30.0 / alpha.sin();
            cx = corner[0] + bis[0] * dist;
            cz = corner[2] + bis[1] * dist;
            radius = 30.0;
        }
    }

    let (sx, sz) = (theta_c.sin(), theta_c.cos());
    let outside = ground(sx * (radius + 5.0) + cx, sz * (radius + 5.0) + cz);
    let inside = ground(sx * (radius - 5.0) + cx, sz * (radius - 5.0) + cz);
    let bank = ((outside - inside) * 0.1).atan();
    let k = if options.sonic_track { 0.75 } else { 0.725 };
    let mut grip = bank.sin() + options.grip_k.unwrap_or(TIRE_GRIP_K) * bank.cos();
    if grip < 0.1 {
        grip = 0.1;
    }
    let v2 = k * radius * G * grip;
    let speed = if v2 < 0.0 { 0.0 } else { v2.sqrt() };
    let third = radius / 3.0;
    CourseArc {
        centre: [cx, ground(cx, cz), cz],
        entry_angle,
        exit_angle,
        radius,
        dec_point: if 20.0 <= third { 20.0 } else { third },
        speed,
        bank,
        last_entry: false,
    }
}

/// The arc that joins straight `s` to straight `t` (0x4e13b0's choice of case and flag).
pub fn arc_between(
    s: &CourseStraight, t: &CourseStraight, ground: &dyn Fn(f64, f64) -> f64, options: &CourseBuildOptions,
) -> CourseArc {
    let (a, b, c, d) = (&s.start, &s.end, &t.start, &t.end);
    let h1 = wrap_angle(heading_of(b[0] - a[0], b[2] - a[2]));
    let h2 = wrap_angle(heading_of(d[0] - c[0], d[2] - c[2]));
    let turn = wrap_angle(h2 - h1);
    let (gx, gz) = (c[0] - b[0], c[2] - b[2]);
    // The gap test is in 3D; everything else is horizontal.
    if hypot3(gx, c[1] - b[1], gz) < 1.0 {
        return build_arc(a, b, d, false, false, ground, options);
    }
    let gap_side = wrap_angle(heading_of(gx, gz) - h1);
    let corner = line_intersection(a, b, c, d);
    let mut far_side = false;
    if turn.abs() > HALF_PI {
        far_side = if gap_side <= 0.0 { turn >= 0.0 } else { turn <= 0.0 };
    }
    build_arc(b, &corner, c, far_side, true, ground, options)
}

/// Straights as the SIT reader gives them, in feet (the session's init `course` entries).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SitStraightInput {
    pub start_ft: [f64; 3],
    pub end_ft: [f64; 3],
    #[serde(default)]
    pub ctype: i32,
    #[serde(default)]
    pub cspeed_type: i32,
    #[serde(default)]
    pub cdec_point: f64,
    #[serde(default)]
    pub cspeed: f64,
    #[serde(default)]
    pub speed_limit: f64,
    #[serde(default)]
    pub track_width_ft: f64,
}

/// The driven course from the SIT straights: straight, arc, straight, arc..., index 0 being segment number 1.
pub fn build_course(
    straights: &[SitStraightInput], ground: &dyn Fn(f64, f64) -> f64, options: &CourseBuildOptions,
) -> Vec<CourseSegment> {
    let n = straights.len();
    let copies: Vec<CourseStraight> = straights
        .iter()
        .map(|s| CourseStraight {
            ctype: s.ctype,
            cspeed_type: s.cspeed_type,
            start: s.start_ft,
            end: s.end_ft,
            dec_point: s.cdec_point,
            speed: s.cspeed,
            speed_limit: s.speed_limit,
            track_width: s.track_width_ft,
            last_entry: false,
        })
        .collect();
    let mut out: Vec<CourseSegment> = Vec::with_capacity(n * 2);
    for i in 0..n {
        out.push(CourseSegment::Straight(copies[i]));
        out.push(CourseSegment::Arc(arc_between(&copies[i], &copies[(i + 1) % n], ground, options)));
    }
    if let Some(last) = out.last_mut() {
        last.set_last_entry(true);
    }
    let len = out.len();
    for i in 0..len {
        let next_speed = out[(i + 1) % len].speed();
        if let CourseSegment::Straight(s) = &mut out[i] {
            if s.ctype == 1 {
                s.speed = next_speed;
            }
        }
    }
    out
}

/// Segment `i` of the course as driven (see `oriented_course`), without building the whole turned course.
pub fn oriented_segment(course: &[CourseSegment], i: usize, reversed: bool) -> Option<CourseSegment> {
    let seg = *course.get(i)?;
    if !reversed {
        return Some(seg);
    }
    let speed = if i == 0 { course[course.len() - 1].speed() } else { seg.speed() };
    Some(match seg {
        CourseSegment::Arc(a) => {
            CourseSegment::Arc(CourseArc { entry_angle: a.exit_angle, exit_angle: a.entry_angle, speed, ..a })
        }
        CourseSegment::Straight(s) => CourseSegment::Straight(CourseStraight { start: s.end, end: s.start, speed, ..s }),
    })
}

/// The course as driven. On a reversed course (`0x647564`, MTM2_PHYSICS.md 14.22) each segment is turned round for
/// the autopilot: a straight's start and end swap, an arc's entry and exit angles swap, and segment 1 takes the speed
/// of the last segment. (The TS caches the turned course per course; this builds it on each call, so the hot paths
/// use `oriented_segment`.)
pub fn oriented_course(course: &[CourseSegment], reversed: bool) -> Cow<'_, [CourseSegment]> {
    if !reversed || course.is_empty() {
        return Cow::Borrowed(course);
    }
    Cow::Owned((0..course.len()).filter_map(|i| oriented_segment(course, i, true)).collect())
}

/// The segment the autopilot moves on to: the next, the first after the last entry; on a reversed course the one
/// before, the last one from the first.
pub fn next_segment_index(course: &[CourseSegment], i: usize, reversed: bool) -> usize {
    if reversed {
        return if i == 0 { course.len().wrapping_sub(1) } else { i - 1 };
    }
    if course.get(i).is_some_and(|s| s.last_entry()) { 0 } else { i + 1 }
}
