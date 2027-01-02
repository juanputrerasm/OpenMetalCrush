//! Port of OpenMTM2's `src/game/course-repair.js`: the joins of a course that MTM2's arc rule cannot drive, rebuilt
//! (OpenMTM2's rule, not the game's; MTM2_PHYSICS.md 14.22a). Applied under the OMTM2 computer drivers only.
//!
//! The game joins two straights with a fillet tangent to both lines at the longer leg's distance from where they
//! cross (`build_arc`, `0x487c60`). On a course of short straights close together two things go wrong: a backwards
//! loop (two nearly parallel straights offset sideways cross behind the first one's end, and the fillet turns the
//! other way round), and an end line the truck never meets (a fillet's tangent further back than the straight is
//! long). Repairs keep the number and order of segments: a straight whose end line lies behind where it is entered
//! gets both joins rebuilt as fillets of equal legs; a join one arc cannot make becomes a straight from the first
//! straight's end to the next one's start. A course with no such join comes back as it was.

use openphotex_sim::mtm2::{
    build_arc, hypot2, hypot3, max, min, next_segment_index, segment_eta, wrap_angle, AutopilotContext, CourseArc,
    CourseBuildOptions, CourseSegment, CourseStraight, Mtm2TruckParams, Mtm2TruckState,
};
use std::f64::consts::PI;

/// An arc whose span differs from its straights' turn by more than this turns the wrong way round, radians.
const SPAN_SLACK: f64 = (5.0 * PI) / 180.0;
/// How many times the checks run over a course while repairs change it.
const PASSES: usize = 4;

fn heading(dx: f64, dz: f64) -> f64 {
    dx.atan2(dz)
}
fn unit2(dx: f64, dz: f64) -> [f64; 2] {
    let l = hypot2(dx, dz);
    if l == 0.0 { [0.0, 0.0] } else { [dx / l, dz / l] }
}
/// A straight's horizontal direction and length.
fn axis(s: &CourseStraight) -> ([f64; 2], f64) {
    let (dx, dz) = (s.end[0] - s.start[0], s.end[2] - s.start[2]);
    (unit2(dx, dz), hypot2(dx, dz))
}
/// How far along straight `s` (from its start, feet) point `p` lies.
fn along(s: &CourseStraight, p: &[f64; 3]) -> f64 {
    let (u, _) = axis(s);
    (p[0] - s.start[0]) * u[0] + (p[2] - s.start[2]) * u[1]
}
fn arc_exit(a: &CourseArc) -> [f64; 3] {
    [a.centre[0] + a.exit_angle.sin() * a.radius, a.centre[1], a.centre[2] + a.exit_angle.cos() * a.radius]
}
fn straight(course: &[CourseSegment], k: usize) -> Option<&CourseStraight> {
    course[k].as_straight()
}
/// Where the truck comes onto straight `k` from the segment before it, feet along the straight.
fn entry_along(course: &[CourseSegment], k: usize) -> f64 {
    let n = course.len();
    let s = straight(course, k).expect("a straight");
    match &course[(k + n - 1) % n] {
        CourseSegment::Arc(prev) => along(s, &arc_exit(prev)),
        CourseSegment::Straight(_) => 0.0,
    }
}
/// Where straight `k`'s end line crosses it (the autopilot's `distanceToEndLine`), feet along the straight.
fn end_line_along(course: &[CourseSegment], k: usize) -> f64 {
    let s = straight(course, k).expect("a straight");
    match &course[(k + 1) % course.len()] {
        CourseSegment::Arc(next) => along(s, &next.centre),
        CourseSegment::Straight(next) => along(s, &next.start),
    }
}
/// The arc at slot `k` turns the other way from its straights.
fn loops_back(course: &[CourseSegment], k: usize) -> bool {
    let CourseSegment::Arc(a) = &course[k] else { return false };
    let (Some(s), Some(t)) = (straight(course, k - 1), straight(course, (k + 1) % course.len())) else { return false };
    let turn = wrap_angle(heading(t.end[0] - t.start[0], t.end[2] - t.start[2]) - heading(s.end[0] - s.start[0], s.end[2] - s.start[2]));
    let span = wrap_angle(a.exit_angle - a.entry_angle);
    !(wrap_angle(span - turn).abs() <= SPAN_SLACK)
}
/// Straight `k`'s end line lies further behind where it is entered than its `dec_point`.
fn unreachable(course: &[CourseSegment], k: usize) -> bool {
    end_line_along(course, k) < entry_along(course, k) - course[k].dec_point()
}

/// An arc whose fillet radius dwarfs the gap it spans: two nearly parallel straights meet far away, so the game
/// builder returns a near-straight curve of tens of thousands of feet radius and a huge corner speed. Its tangent
/// points do not line up with the straights. A connector straight is the honest shape for that gap.
fn giant_arc(course: &[CourseSegment], k: usize) -> bool {
    let CourseSegment::Arc(a) = &course[k] else { return false };
    let n = course.len();
    let (Some(s), Some(t)) = (straight(course, k - 1), straight(course, (k + 1) % n)) else { return false };
    let chord = hypot2(t.start[0] - s.end[0], t.start[2] - s.end[2]);
    chord > 0.5 && a.radius > 500.0 && a.radius > chord * 16.0 && a.speed > 250.0 * 5280.0 / 3600.0
}

/// The joins the autopilot cannot drive (slot indices of the arcs, each once, in order).
pub fn course_faults(course: &[CourseSegment]) -> Vec<usize> {
    let n = course.len();
    if n < 2 || !n.is_multiple_of(2) {
        return Vec::new();
    }
    let mut out = Vec::new();
    for k in (1..n).step_by(2) {
        if loops_back(course, k) || giant_arc(course, k) {
            out.push(k);
        }
    }
    for k in (0..n).step_by(2) {
        if course[k].as_arc().is_some() || !unreachable(course, k) {
            continue;
        }
        if course[k + 1].as_arc().is_some() {
            out.push(k + 1);
        }
        let before = (k + n - 1) % n;
        if course[before].as_arc().is_some() {
            out.push(before);
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// Where lines AB and CD cross in x and z.
fn crossing(a: &[f64; 3], b: &[f64; 3], c: &[f64; 3], d: &[f64; 3]) -> Option<[f64; 3]> {
    let (rx, rz, sx, sz) = (b[0] - a[0], b[2] - a[2], d[0] - c[0], d[2] - c[2]);
    let den = rx * sz - rz * sx;
    if den.abs() < 1e-9 {
        return None;
    }
    let t = ((c[0] - a[0]) * sz - (c[2] - a[2]) * sx) / den;
    Some([a[0] + rx * t, 0.0, a[2] + rz * t])
}

/// The join at arc slot `k` as a fillet of equal legs, at most half of each straight; None when the lines do not
/// meet ahead.
fn even_fillet(course: &[CourseSegment], k: usize, ground: &dyn Fn(f64, f64) -> f64, options: &CourseBuildOptions) -> Option<CourseArc> {
    let s = straight(course, k - 1)?;
    let t = straight(course, (k + 1) % course.len())?;
    let (a, b, c, d) = (&s.start, &s.end, &t.start, &t.end);
    let p = crossing(a, b, c, d)?;
    let ((su, sl), (tu, tl)) = (axis(s), axis(t));
    // The lines must cross past the first straight's end and before the next one's start.
    let leg_from = (p[0] - b[0]) * su[0] + (p[2] - b[2]) * su[1];
    let leg_to = (c[0] - p[0]) * tu[0] + (c[2] - p[2]) * tu[1];
    if leg_from < 0.0 || leg_to < 0.0 {
        return None;
    }
    let dd = min(min(max(leg_from, leg_to), leg_from + sl / 2.0), leg_to + tl / 2.0);
    if !(dd > 0.5) {
        return None;
    }
    let from = [p[0] - su[0] * dd, b[1], p[2] - su[1] * dd];
    let to = [p[0] + tu[0] * dd, c[1], p[2] + tu[1] * dd];
    // The game's sharp-turn flag (`arc_between`).
    let turn = wrap_angle(heading(tu[0], tu[1]) - heading(su[0], su[1]));
    let gap_side = wrap_angle(heading(c[0] - b[0], c[2] - b[2]) - heading(su[0], su[1]));
    let far_side = if turn.abs() > PI / 2.0 { if gap_side <= 0.0 { turn >= 0.0 } else { turn <= 0.0 } } else { false };
    let arc = build_arc(&from, &p, &to, far_side, true, ground, options);
    Some(CourseArc { last_entry: course[k].last_entry(), ..arc })
}

/// The join at arc slot `k` as a straight from the first straight's end to the next one's start, and the speed the
/// straight before it reaches.
fn connector(course: &[CourseSegment], k: usize, ground: &dyn Fn(f64, f64) -> f64, options: &CourseBuildOptions) -> (CourseStraight, f64) {
    let s = straight(course, k - 1).expect("a straight before the join");
    let t = straight(course, (k + 1) % course.len()).expect("a straight after the join");
    let (b, c) = (s.end, t.start);
    // Each corner's speed by the game's touching-straights rule (build_arc's 30 ft default).
    let corner_b = build_arc(&s.start, &b, &c, false, false, ground, options);
    let corner_c = build_arc(&b, &c, &t.end, false, false, ground, options);
    (
        CourseStraight {
            ctype: 1,
            cspeed_type: 0,
            start: b,
            end: c,
            dec_point: s.dec_point,
            speed: corner_c.speed,
            speed_limit: 0.0,
            track_width: s.track_width,
            last_entry: course[k].last_entry(),
        },
        corner_b.speed,
    )
}

/// The course with the joins the autopilot cannot drive rebuilt, and the arc slots changed. `ground` is the ground
/// the course was built over, `options` the build's.
pub fn repair_course(course: Vec<CourseSegment>, ground: &dyn Fn(f64, f64) -> f64, options: &CourseBuildOptions) -> (Vec<CourseSegment>, Vec<usize>) {
    let n = course.len();
    if n < 4 || !n.is_multiple_of(2) || course_faults(&course).is_empty() {
        return (course, Vec::new());
    }
    let mut out = course;
    let mut connectors = vec![false; n];
    let mut repaired = Vec::new();
    // Straight `k - 1` reaches the speed of what follows it, as `build_course` has it.
    let set_in_speed = |out: &mut Vec<CourseSegment>, k: usize, speed: f64| {
        if let CourseSegment::Straight(s) = &mut out[k - 1] {
            s.speed = speed;
        }
    };
    for pass in 0..PASSES {
        let faults = course_faults(&out);
        if faults.is_empty() {
            break;
        }
        for k in faults {
            if out[k].as_arc().is_none() && connectors[k] {
                continue;
            }
            let before = out[k];
            let arc = if pass == 0 && !giant_arc(&out, k) && !loops_back(&out, k) { even_fillet(&out, k, ground, options) } else { None };
            if let Some(arc) = arc {
                out[k] = CourseSegment::Arc(arc);
                // Still turning the wrong way round, or no better: a straight instead.
                if !loops_back(&out, k) {
                    set_in_speed(&mut out, k, arc.speed);
                    repaired.push(k);
                    continue;
                }
                out[k] = before;
            }
            let (seg, speed_in) = connector(&out, k, ground, options);
            out[k] = CourseSegment::Straight(seg);
            connectors[k] = true;
            set_in_speed(&mut out, k, speed_in);
            repaired.push(k);
        }
    }
    fix_connector_speeds(&mut out, &connectors, ground, options);
    repaired.sort_unstable();
    repaired.dedup();
    (out, repaired)
}

/// The course with each join whose arc has no finite size (two straights running the same way side by side, whose lines
/// never cross: 4x4 Evolution 2's EGYPT and YUKON) made a straight across the gap, and the slots changed. Under every
/// computer driver: a course with such an arc is otherwise no course at all, and its trucks have nowhere to go.
pub fn bridge_broken_joins(course: Vec<CourseSegment>, ground: &dyn Fn(f64, f64) -> f64, options: &CourseBuildOptions) -> (Vec<CourseSegment>, Vec<usize>) {
    let n = course.len();
    let broken = |a: &CourseArc| {
        !(a.centre.iter().all(|v| v.is_finite()) && [a.entry_angle, a.exit_angle, a.radius, a.dec_point, a.speed, a.bank].iter().all(|v| v.is_finite()))
    };
    if n < 4 || !n.is_multiple_of(2) {
        return (course, Vec::new());
    }
    let slots: Vec<usize> = (1..n).step_by(2).filter(|&k| course[k].as_arc().is_some_and(broken)).collect();
    let mut out = course;
    for &k in &slots {
        let (seg, speed_in) = connector(&out, k, ground, options);
        out[k] = CourseSegment::Straight(seg);
        if let CourseSegment::Straight(s) = &mut out[k - 1] {
            s.speed = speed_in;
        }
    }
    (out, slots)
}

/// `connector` takes both corners with the touching-straights rule. When the connector continues in the same
/// direction as the straight beside it, the two legs are opposite rays, so the rule degenerates to a huge or
/// non-finite speed. A collinear join has no corner: the connector inherits the next straight's target speed and
/// the previous straight inherits the connector's.
fn fix_connector_speeds(
    out: &mut [CourseSegment], connectors: &[bool], ground: &dyn Fn(f64, f64) -> f64, options: &CourseBuildOptions,
) {
    const COLLINEAR: f64 = (2.0 * PI) / 180.0;
    let n = out.len();
    for _ in 0..2 {
        for k in (1..n).rev() {
            if !connectors[k] {
                continue;
            }
            let (Some(conn), Some(next)) = (out[k].as_straight().copied(), out[(k + 1) % n].as_straight().copied()) else { continue };
            let (cu, _) = axis(&conn);
            let (tu, _) = axis(&next);
            let turn_c = wrap_angle(heading(tu[0], tu[1]) - heading(cu[0], cu[1]));
            let conn_speed = if turn_c.abs() < COLLINEAR && next.speed.is_finite() && next.speed > 0.0 {
                next.speed
            } else if conn.speed.is_finite() && conn.speed > 0.0 {
                conn.speed
            } else {
                next.speed
            };
            if let CourseSegment::Straight(s) = &mut out[k] {
                s.speed = conn_speed;
            }
            let pk = (k + n - 1) % n;
            let Some(prev) = out[pk].as_straight().copied() else { continue };
            let (pu, _) = axis(&prev);
            let turn_b = wrap_angle(heading(cu[0], cu[1]) - heading(pu[0], pu[1]));
            let speed_in = if turn_b.abs() < COLLINEAR {
                conn_speed
            } else {
                let corner_b = build_arc(&prev.start, &prev.end, &conn.end, false, false, ground, options);
                if corner_b.speed.is_finite() && corner_b.speed > 0.0 { corner_b.speed } else { conn_speed }
            };
            if let CourseSegment::Straight(s) = &mut out[pk] {
                s.speed = speed_in;
            }
        }
    }
}

/// The game's `distanceToEndLine` with a normal for a straight followed by a straight that starts on its line
/// (a connector repaired from a bad arc). The original projection gives `F == n`, a zero vector, and returns
/// 999999, so the truck never advances. Use the line across the straight instead.
fn distance_to_end_line_fixed(seg: &CourseStraight, n: &[f64; 3], x: f64, z: f64) -> f64 {
    let (st, e) = (seg.start, seg.end);
    let d = [e[0] - st[0], e[1] - st[1], e[2] - st[2]];
    let l = hypot3(d[0], d[1], d[2]);
    let u = if l == 0.0 { [0.0, 1.0, 0.0] } else { [d[0] / l, d[1] / l, d[2] / l] };
    let t = u[0] * (n[0] - st[0]) + u[1] * (n[1] - st[1]) + u[2] * (n[2] - st[2]);
    let (fx, fz) = (u[0] * t + st[0], u[2] * t + st[2]);
    let (mut nx, mut nz) = (fx - n[0], fz - n[2]);
    let nl = hypot2(nx, nz);
    if nl == 0.0 {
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
    let (ax, az) = (fx + nx * 200.0, fz + nz * 200.0);
    let (bx, bz) = (fx - nx * 200.0 - ax, fz - nz * 200.0 - az);
    let (px, pz) = (x - ax, z - az);
    let bl = hypot2(bx, bz);
    if bl == 0.0 { 999999.0 } else { (px * bz - pz * bx).abs() / bl }
}

fn segment_gain(difficulty: i32) -> f64 {
    match difficulty {
        0 => 0.5,
        2 => 1.0,
        _ => 0.75,
    }
}

/// `advance_autopilot_segment` with the connector-straight end-line fix. Repaired courses may put two straights in a
/// row, so the next segment's start can lie exactly on the current straight's line.
pub fn advance_repair_autopilot_segment(s: &mut Mtm2TruckState, ctx: &AutopilotContext<'_>, p: Option<&Mtm2TruckParams>) -> bool {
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
                let l = hypot2(ex, ez);
                if l == 0.0 { 999999.0 } else { (rx * ez - rz * ex).abs() / l }
            }
        }
        CourseSegment::Straight(st) => {
            let ni = next_segment_index(course, s.ap.segment, ctx.reversed) % course.len();
            let next = ctx.segment(ni).expect("in range");
            let n = match &next {
                CourseSegment::Arc(a) => a.centre,
                CourseSegment::Straight(ns) => ns.start,
            };
            distance_to_end_line_fixed(st, &n, x, z)
        }
    };
    if !(distance < seg.dec_point()) {
        return false;
    }
    s.ap.integral = 0.0;
    s.ap.segments_passed += 1;
    s.ap.segment = next_segment_index(course, s.ap.segment, ctx.reversed);
    let Some(entered) = ctx.segment(s.ap.segment) else { return true };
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
#[cfg(test)]
mod tests {
    // From OpenMTM2's tests/course-repair.test.mjs.
    use super::*;
    use openphotex::mtm::sit::parse_mtm_sit;
    use openphotex::pod::{parse_pod, read_pod_entry};
    use openphotex_sim::mtm2::{build_course, SitStraightInput};
    use std::path::{Path, PathBuf};

    fn flat(_: f64, _: f64) -> f64 {
        0.0
    }
    fn options() -> CourseBuildOptions {
        CourseBuildOptions::default()
    }
    /// A SIT straight from (x, z) to (x, z), feet.
    fn straight(a: [f64; 2], b: [f64; 2]) -> SitStraightInput {
        SitStraightInput {
            start_ft: [a[0], 0.0, a[1]],
            end_ft: [b[0], 0.0, b[1]],
            ctype: 1,
            cspeed_type: 0,
            cdec_point: 30.0,
            cspeed: 0.0,
            speed_limit: 0.0,
            track_width_ft: 32.0,
        }
    }
    /// A closed loop of straights through the points, each from one point to near the next (a gap of `gap`).
    fn closed_loop(points: &[[f64; 2]], gap: f64) -> Vec<SitStraightInput> {
        (0..points.len())
            .map(|i| {
                let (p, q) = (points[i], points[(i + 1) % points.len()]);
                straight(
                    [p[0] + (q[0] - p[0]) * gap / 2.0, p[1] + (q[1] - p[1]) * gap / 2.0],
                    [q[0] - (q[0] - p[0]) * gap / 2.0, q[1] - (q[1] - p[1]) * gap / 2.0],
                )
            })
            .collect()
    }
    fn finite(course: &[CourseSegment]) -> bool {
        course.iter().all(|s| {
            let p = match s {
                CourseSegment::Straight(s) => s.start,
                CourseSegment::Arc(a) => a.centre,
            };
            p.iter().chain([s.speed()].iter()).all(|v| v.is_finite())
        })
    }

    #[test]
    fn a_stock_like_rectangle_has_no_faults_and_comes_back_as_it_was() {
        let built = build_course(&closed_loop(&[[0.0, 0.0], [2000.0, 0.0], [2000.0, 1200.0], [0.0, 1200.0]], 0.35), &flat, &options());
        assert_eq!(course_faults(&built), Vec::<usize>::new());
        let (course, repaired) = repair_course(built.clone(), &flat, &options());
        assert_eq!(course, built);
        assert!(repaired.is_empty());
    }

    #[test]
    fn an_s_bends_backwards_loop_becomes_a_straight_across_the_gap_the_count_kept() {
        // Two nearly parallel straights offset sideways against the way they turn: the lines cross behind the first's end.
        let straights = [
            straight([0.0, 0.0], [600.0, 0.0]),
            straight([800.0, 60.0], [1400.0, 20.0]),
            straight([1600.0, 600.0], [1600.0, 1200.0]),
            straight([1000.0, 1500.0], [0.0, 1500.0]),
            straight([-300.0, 1200.0], [-300.0, 300.0]),
        ];
        let built = build_course(&straights, &flat, &options());
        assert!(course_faults(&built).contains(&1), "the game's arc after straight 1 loops back");
        let (course, repaired) = repair_course(built.clone(), &flat, &options());
        assert_eq!(course.len(), built.len());
        assert!(repaired.contains(&1));
        let join = course[1].as_straight().expect("a straight at slot 1");
        assert_eq!(join.ctype, 1);
        assert_eq!(join.start, built[0].as_straight().unwrap().end);
        assert_eq!(join.end, built[2].as_straight().unwrap().start);
        assert!(course[1].speed() > 0.0 && course[0].speed() > 0.0);
        assert!(course_faults(&course).is_empty());
        assert!(course[course.len() - 1].last_entry());
        assert!(finite(&course));
    }

    #[test]
    fn a_short_straight_between_wide_gaps_gets_its_end_line_ahead_of_where_it_is_entered() {
        // Carmageddon II's Piste Off, course 2: a 54 ft straight on a bend, the gaps round it wider than it is long. The
        // game's fillets (tangent at the longer leg) put its end line 45 ft behind its start. Closed by a wide loop.
        let straights = [
            straight([3750.5, 3438.5], [3960.0, 3442.0]),
            straight([4132.0, 3406.5], [4181.0, 3384.0]),
            straight([4301.5, 3278.5], [4427.5, 3152.0]),
            straight([4536.0, 3090.0], [4682.0, 3052.0]),
            straight([5200.0, 3200.0], [5200.0, 4200.0]),
            straight([4800.0, 4600.0], [3600.0, 4600.0]),
            straight([3300.0, 4300.0], [3300.0, 3700.0]),
        ];
        let built = build_course(&straights, &flat, &options());
        assert!(!course_faults(&built).is_empty(), "the game's fillets leave straight 2 unreachable");
        let (course, repaired) = repair_course(built.clone(), &flat, &options());
        assert!(!repaired.is_empty());
        assert_eq!(course.len(), built.len());
        assert!(course_faults(&course).is_empty());
        assert!(finite(&course));
        // The straights themselves are the SIT's.
        for k in (0..course.len()).step_by(2) {
            let (a, b) = (course[k].as_straight().unwrap(), built[k].as_straight().unwrap());
            assert_eq!((a.start, a.end), (b.start, b.end));
        }
    }

    #[test]
    fn a_join_of_two_parallel_straights_is_bridged_under_every_driver() {
        // EGYPT's: the last straight and the first run the same way, 4 ft apart, so their lines never cross.
        let straights = [
            straight([4877.2, 6164.9], [4877.2, 6460.9]),
            straight([4709.2, 6643.7], [3653.2, 6643.7]),
            straight([3469.2, 6400.0], [3469.2, 5600.0]),
            straight([3600.0, 5400.0], [4700.0, 5400.0]),
            straight([4873.2, 5467.7], [4873.2, 6163.7]),
        ];
        let built = build_course(&straights, &flat, &options());
        assert!(!finite(&built), "the game's arc there has no size");
        let (course, slots) = bridge_broken_joins(built.clone(), &flat, &options());
        assert_eq!((course.len(), slots), (built.len(), vec![9]));
        assert!(finite(&course));
        let join = course[9].as_straight().expect("a straight");
        assert_eq!((join.start, join.end), (straights[4].end_ft, straights[0].start_ft));
        assert!(join.last_entry && join.speed > 0.0);
        // The other joins are the game's.
        for k in (0..9).filter(|k| *k != 8) {
            assert_eq!(course[k], built[k]);
        }
    }

    /// Every course 1 and 2 of the SITs in an archive, by name.
    fn pod_courses(path: &Path) -> Vec<(String, Vec<SitStraightInput>)> {
        let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let pod = parse_pod(&bytes).expect("a POD");
        let mut out = Vec::new();
        for e in &pod.entries {
            let name = e.title.to_ascii_uppercase();
            if !(name.ends_with(".SIT") || name.ends_with(".SI2") || name.ends_with(".SI3")) {
                continue;
            }
            let sit = parse_mtm_sit(read_pod_entry(&bytes, e.offset, e.length).expect("an entry"), "", 8192.0);
            let all: Vec<_> = sit.primary_course.iter().chain(sit.extended_courses.iter()).collect();
            for i in [1, 2] {
                let Some(c) = all.get(i).filter(|c| !c.segments.is_empty()) else { continue };
                let straights = c
                    .segments
                    .iter()
                    .map(|s| SitStraightInput {
                        start_ft: s.start_ft,
                        end_ft: s.end_ft,
                        ctype: s.ctype as i32,
                        cspeed_type: s.cspeed_type as i32,
                        cdec_point: s.cdec_point,
                        cspeed: s.cspeed,
                        speed_limit: s.speed_limit,
                        track_width_ft: s.track_width_ft,
                    })
                    .collect();
                out.push((format!("{name} course {i}"), straights));
            }
        }
        out
    }

    fn home() -> PathBuf {
        PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
    }
    /// The local MTM2 install (OPENMTM2_GAMES/mtm2, else ~/games/mtm2) as tests/helpers/stock.mjs has it.
    fn stock_path(name: &str) -> PathBuf {
        let games = std::env::var_os("OPENMTM2_GAMES").map(PathBuf::from).unwrap_or_else(|| home().join("games"));
        games.join("mtm2").join(name)
    }

    const RETAIL: [&str; 9] = ["ALASKA", "AZTEC", "BAJA", "CRAZY98", "JUNK", "OUTBACK", "ROCKQRY", "SNAKE", "TPARK"];

    #[test]
    fn no_stock_course_1_or_2_is_changed() {
        if !stock_path("TPARK.POD").is_file() {
            eprintln!("skipped: no local MTM2 install");
            return;
        }
        for pod in RETAIL {
            for (name, straights) in pod_courses(&stock_path(&format!("{pod}.POD"))) {
                let built = build_course(&straights, &flat, &options());
                assert_eq!(course_faults(&built), Vec::<usize>::new(), "{name}");
                let (course, repaired) = repair_course(built.clone(), &flat, &options());
                assert!(repaired.is_empty(), "{name}");
                assert_eq!(course, built, "{name}");
            }
        }
    }

    #[test]
    fn carmageddon_iis_mountain_courses_drive_after_the_repair() {
        let mountain = home().join("dev/carma2conversion/out/MOUNTAIN.POD");
        if !mountain.is_file() {
            eprintln!("skipped: {} is not present", mountain.display());
            return;
        }
        let mut repaired = 0;
        for (name, straights) in pod_courses(&mountain) {
            let built = build_course(&straights, &flat, &options());
            let (course, fixed) = repair_course(built.clone(), &flat, &options());
            repaired += fixed.len();
            assert_eq!(course.len(), built.len(), "{name}");
            assert!(course_faults(&course).is_empty(), "{name}");
            assert!(finite(&course), "{name}");
        }
        assert!(repaired > 0);
    }
    fn course_straight(a: [f64; 2], b: [f64; 2]) -> CourseStraight {
        CourseStraight {
            ctype: 1, cspeed_type: 0, start: [a[0], 0.0, a[1]], end: [b[0], 0.0, b[1]], dec_point: 30.0,
            speed: 30.0, speed_limit: 0.0, track_width: 32.0, last_entry: false,
        }
    }

    #[test]
    fn a_connector_straight_end_line_is_across_the_straight_not_999999() {
        let s0 = course_straight([0.0, 0.0], [100.0, 0.0]);
        let connector = course_straight([100.0, 0.0], [200.0, 0.0]);
        let at_start = distance_to_end_line_fixed(&s0, &connector.start, 0.0, 0.0);
        let at_end = distance_to_end_line_fixed(&s0, &connector.start, 95.0, 0.0);
        assert!((at_start - 100.0).abs() < 1e-6, "{at_start}");
        assert!((at_end - 5.0).abs() < 1e-6, "{at_end}");
    }

    #[test]
    fn a_connector_straight_advances_the_autopilot_at_its_end() {
        let s0 = course_straight([0.0, 0.0], [100.0, 0.0]);
        let connector = course_straight([100.0, 0.0], [200.0, 0.0]);
        let s1 = course_straight([200.0, 0.0], [300.0, 0.0]);
        let course = vec![CourseSegment::Straight(s0), CourseSegment::Straight(connector), CourseSegment::Straight(s1), CourseSegment::Straight(s0)];
        let mut state = openphotex_sim::mtm2::create_truck_state(&[95.0, 0.0, 0.0], 0.0, 0, None);
        state.ap.segment = 0;
        let flat = |_: f64, _: f64| 0.0;
        let ctx = AutopilotContext::new(&course, &flat, 1.0 / 60.0, 2);
        assert!(advance_repair_autopilot_segment(&mut state, &ctx, None));
        assert_eq!(state.ap.segment, 1);
    }

    #[test]
    fn a_near_parallel_gap_is_flagged_and_repaired_as_a_connector() {
        // Monte's near-parallel pair (straight 42 to straight 44): a 1,278 ft gap between almost collinear straights.
        let s0 = course_straight([7586.0, 5843.0], [7577.0, 6376.0]);
        let s1 = course_straight([7580.0, 7654.0], [7588.0, 8152.0]);
        let flat = |_: f64, _: f64| 0.0;
        let opts = CourseBuildOptions { sonic_track: false, grip_k: Some(1.75) };
        let giant = openphotex_sim::mtm2::arc_between(&s0, &s1, &flat, &opts);
        assert!(giant.radius > 5000.0, "near-parallel fillet radius {}", giant.radius);
        let course = vec![
            CourseSegment::Straight(s0), CourseSegment::Arc(giant),
            CourseSegment::Straight(s1), CourseSegment::Arc(giant),
        ];
        assert!(course_faults(&course).contains(&1));
        let (repaired, slots) = repair_course(course, &flat, &opts);
        assert!(slots.contains(&1));
        let join = repaired[1].as_straight().expect("connector straight");
        assert_eq!((join.start[0], join.start[2]), (7577.0, 6376.0));
        assert_eq!((join.end[0], join.end[2]), (7580.0, 7654.0));
    }

    #[test]
    fn a_collinear_connector_inherits_the_next_straights_speed() {
        let s0 = course_straight([0.0, 0.0], [100.0, 0.0]);
        let mut connector = course_straight([100.0, 0.0], [200.0, 0.0]);
        connector.speed = 9999.0;
        let s1 = course_straight([200.0, 0.0], [300.0, 0.0]);
        let mut course = vec![CourseSegment::Straight(s0), CourseSegment::Straight(connector), CourseSegment::Straight(s1), CourseSegment::Straight(s0)];
        // Make the next straight carry its own target speed (35 ft/s).
        if let CourseSegment::Straight(s) = &mut course[2] { s.speed = 35.0; }
        let flat = |_: f64, _: f64| 0.0;
        let opts = CourseBuildOptions { sonic_track: false, grip_k: Some(1.75) };
        fix_connector_speeds(&mut course, &[false, true, false, false], &flat, &opts);
        assert_eq!(course[1].speed(), 35.0);
        assert_eq!(course[0].speed(), 35.0);
    }

}
