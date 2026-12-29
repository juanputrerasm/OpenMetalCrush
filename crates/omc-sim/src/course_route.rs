//! Port of OpenMTM2's `src/game/course-route.js`: a computer racer off its course with an unmovable obstacle in its
//! way (an addition, not the game's).
//!
//! The level's courses are the source of truth for where a truck can drive, so it takes another of the SIT's courses
//! that passes within reach and follows it until that course meets the one it races; with none in reach it calls the
//! helicopter. The obstacles counted are the unmovable ones: a rise of the ground steeper than `WALL_SLOPE`, a ground
//! box standing up as a wall and a solid level box that does not move (obstacle_avoid.rs gives the last two as
//! circles).

use crate::course_torus::segment_near;
use crate::heli_flight::spot_on_segment;
use crate::obstacle_avoid::Circle;
use openphotex_sim::mtm2::{max, CourseSegment};

/// The game's off-course distance (MTM2_PHYSICS.md 14.24, `0x486630`): this far from its segment a truck is off it.
pub const OFF_COURSE_FT: f64 = 160.0;
/// How far along its way a truck looks for an obstacle, and the steps of the look (feet).
pub const PROBE_FT: f64 = 60.0;
pub const PROBE_STEP_FT: f64 = 8.0;
/// A rise of the ground steeper than this (rise over run) is a wall, not a slope a truck climbs.
pub const WALL_SLOPE: f64 = 1.0;
/// Half a truck's width and the room beside it, feet: a thing nearer the way than this is in it.
pub const HALF_WIDTH_FT: f64 = 7.0;
/// Within this of an obstacle and slower than the game's stuck speed with no course to take: the helicopter.
pub const CLOSE_FT: f64 = 25.0;
pub const STOPPED_FT_S: f64 = 15.0;

/// Whether `pos` is off course segment `seg`: more than `OFF_COURSE_FT` from it (x and z). No segment: not off it.
pub fn off_course(seg: Option<&CourseSegment>, pos: &[f64; 3]) -> bool {
    let Some(seg) = seg else { return false };
    spot_on_segment(seg, pos).is_some_and(|s| s.distance > OFF_COURSE_FT)
}

/// `off_course` with the segment at the world copy nearest `pos`.
pub fn off_course_wrapped(seg: Option<&CourseSegment>, pos: &[f64; 3], world_ft: f64) -> bool {
    let Some(seg) = seg else { return false };
    spot_on_segment(&segment_near(seg, pos, world_ft), pos).is_some_and(|s| s.distance > OFF_COURSE_FT)
}

/// The distance along `heading` from `pos` to the first unmovable obstacle within PROBE_FT, or None: a ground rise
/// steeper than `WALL_SLOPE` between two samples (`height(x, z)`), or a circle within `HALF_WIDTH_FT` of the way.
pub fn obstacle_ahead(pos: &[f64; 3], heading: f64, height: Option<&dyn Fn(f64, f64) -> f64>, circles: &[Circle]) -> Option<f64> {
    let (probe_ft, step_ft) = (PROBE_FT, PROBE_STEP_FT);
    let (sin, cos) = (heading.sin(), heading.cos());
    let mut nearest: Option<f64> = None;
    for o in circles {
        let (rx, rz) = (o.pos[0] - pos[0], o.pos[2] - pos[2]);
        let (along, across) = (rx * sin + rz * cos, rx * cos - rz * sin);
        if along <= 0.0 || across.abs() >= o.radius + HALF_WIDTH_FT {
            continue;
        }
        // Where the way meets the circle's edge, at its nearest.
        let reach = o.radius + HALF_WIDTH_FT;
        let d = max(0.0, along - max(0.0, reach.powi(2) - across * across).sqrt());
        if d <= probe_ft && nearest.map_or(true, |n| d < n) {
            nearest = Some(d);
        }
    }
    if let Some(height) = height {
        let mut before = height(pos[0], pos[2]);
        let mut d = step_ft;
        while d <= probe_ft && nearest.map_or(true, |n| d < n) {
            let h = height(pos[0] + sin * d, pos[2] + cos * d);
            if h - before > WALL_SLOPE * step_ft {
                nearest = Some(d - step_ft);
                break;
            }
            before = h;
            d += step_ft;
        }
    }
    nearest
}

/// The course to take from `pos`: among `routes` (built courses), the one with a segment nearest `pos` within
/// `OFF_COURSE_FT`, as (route, segment); None when none is in reach. A straight is picked, so the autopilot starts
/// along it.
pub fn pick_route(routes: &[Vec<CourseSegment>], pos: &[f64; 3]) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize, f64)> = None;
    for (route, course) in routes.iter().enumerate() {
        for (segment, seg) in course.iter().enumerate() {
            if seg.ctype() == 2 {
                continue;
            }
            if let Some(near) = spot_on_segment(seg, pos) {
                if near.distance <= OFF_COURSE_FT && best.map_or(true, |b| near.distance < b.2) {
                    best = Some((route, segment, near.distance));
                }
            }
        }
    }
    best.map(|b| (b.0, b.1))
}

/// `pick_route` with every segment at its copy nearest `pos`.
pub fn pick_route_wrapped(routes: &[Vec<CourseSegment>], pos: &[f64; 3], world_ft: f64) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize, f64)> = None;
    for (route, course) in routes.iter().enumerate() {
        for (segment, seg) in course.iter().enumerate() {
            if seg.ctype() == 2 {
                continue;
            }
            if let Some(near) = spot_on_segment(&segment_near(seg, pos, world_ft), pos) {
                if near.distance <= OFF_COURSE_FT && best.map_or(true, |b| near.distance < b.2) {
                    best = Some((route, segment, near.distance));
                }
            }
        }
    }
    best.map(|b| (b.0, b.1))
}

/// Where a truck at `pos` meets the course it races: the index of a straight whose way it is on (within the
/// straight's track width of it), or None.
pub fn joined_segment(course: &[CourseSegment], pos: &[f64; 3]) -> Option<usize> {
    for (i, seg) in course.iter().enumerate() {
        let CourseSegment::Straight(s) = seg else { continue };
        if s.ctype == 2 {
            continue;
        }
        if let Some(near) = spot_on_segment(seg, pos) {
            if near.distance <= s.track_width {
                return Some(i);
            }
        }
    }
    None
}

/// `joined_segment` with each straight at its copy nearest `pos`.
pub fn joined_segment_wrapped(course: &[CourseSegment], pos: &[f64; 3], world_ft: f64) -> Option<usize> {
    for (i, seg) in course.iter().enumerate() {
        let CourseSegment::Straight(s) = seg else { continue };
        if s.ctype == 2 {
            continue;
        }
        if let Some(near) = spot_on_segment(&segment_near(seg, pos, world_ft), pos) {
            if near.distance <= s.track_width {
                return Some(i);
            }
        }
    }
    None
}
