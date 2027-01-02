//! The simple torus lift shared by the course map and the AI course builder.
//!
//! Every straight keeps the vector the SIT stores (`end - start`). Only the gap from one straight's end to the
//! next one's start is folded across the world edge to the copy nearest the previous end. A closed loop that
//! still winds around the world has a long straight stored the wrong way round: fold long straights against the
//! winding until the loop closes flat. A loop that genuinely winds (Monte Carlo) stays one lifted period; the AI
//! reads each segment at the world copy nearest its truck.

use openphotex_sim::mtm2::{arc_between, build_course, wrap_delta, CourseArc, CourseBuildOptions, CourseSegment, CourseStraight, SitStraightInput};

/// The short way across the world, keeping an already-short difference bit for bit.
fn short_delta(d: f64, world: f64) -> f64 {
    if d >= -world / 2.0 && d < world / 2.0 { d } else { wrap_delta(d, world) }
}

fn raw_straights(straights: &[SitStraightInput]) -> Vec<([f64; 2], [f64; 2])> {
    straights
        .iter()
        .take(256)
        .map(|s| ([s.start_ft[0], s.start_ft[2]], [s.end_ft[0], s.end_ft[2]]))
        .collect()
}

#[derive(Clone)]
struct Built {
    start: [f64; 2],
    end: [f64; 2],
}

fn build(raw: &[([f64; 2], [f64; 2])], fold_x: &[bool], fold_z: &[bool], world: f64) -> Vec<Built> {
    let mut out = Vec::with_capacity(raw.len());
    let mut last: Option<[f64; 2]> = None;
    for (i, (rs, re)) in raw.iter().enumerate() {
        let mut start = *rs;
        if let Some(l) = last {
            let dx = rs[0] - l[0];
            let sx = short_delta(dx, world);
            if sx != dx {
                start[0] = l[0] + sx;
            }
            let dz = rs[1] - l[1];
            let sz = short_delta(dz, world);
            if sz != dz {
                start[1] = l[1] + sz;
            }
        }
        let raw_dx = re[0] - rs[0];
        let raw_dz = re[1] - rs[1];
        let dx = if fold_x[i] { short_delta(raw_dx, world) } else { raw_dx };
        let dz = if fold_z[i] { short_delta(raw_dz, world) } else { raw_dz };
        let end = [
            if start[0] == rs[0] && dx == raw_dx { re[0] } else { start[0] + dx },
            if start[1] == rs[1] && dz == raw_dz { re[1] } else { start[1] + dz },
        ];
        out.push(Built { start, end });
        last = Some(end);
    }
    out
}

/// Lift the SIT straights into one continuous copy of the plane.
pub fn lift_straights(straights: &[SitStraightInput], world: f64) -> Vec<SitStraightInput> {
    let raw = raw_straights(straights);
    let n = raw.len();
    let mut fold_x = vec![false; n];
    let mut fold_z = vec![false; n];
    if n > 1 {
        for _ in 0..n {
            let segs = build(&raw, &fold_x, &fold_z, world);
            let first = segs[0].start;
            let last = segs[n - 1].end;
            let cx = last[0] + short_delta(first[0] - last[0], world);
            let cz = last[1] + short_delta(first[1] - last[1], world);
            let wx = ((cx - first[0]) / world).round() as i32;
            let wz = ((cz - first[1]) / world).round() as i32;
            if wx == 0 && wz == 0 {
                break;
            }
            let mut changed = false;
            for (axis, w, fold) in [(0usize, wx, &mut fold_x), (1usize, wz, &mut fold_z)] {
                if w == 0 {
                    continue;
                }
                for i in 0..n {
                    let d = raw[i].1[axis] - raw[i].0[axis];
                    if !fold[i] && d.abs() > world / 2.0 && d.signum() as i32 == w.signum() {
                        fold[i] = true;
                        changed = true;
                        break;
                    }
                }
            }
            if !changed {
                break;
            }
        }
    }
    let lifted = build(&raw, &fold_x, &fold_z, world);
    straights
        .iter()
        .take(256)
        .enumerate()
        .map(|(i, s)| {
            let mut out = s.clone();
            out.start_ft[0] = lifted[i].start[0];
            out.start_ft[2] = lifted[i].start[1];
            out.end_ft[0] = lifted[i].end[0];
            out.end_ft[2] = lifted[i].end[1];
            out
        })
        .collect()
}

/// The whole-world shift that moves the first straight's start to the copy nearest the last straight's end.
/// Zero on an ordinary flat-closing course; on a winding loop like Monte it is the winding vector times the world.
pub fn closing_shift(straights: &[SitStraightInput], world: f64) -> [f64; 2] {
    let (Some(first), Some(last)) = (straights.first(), straights.last()) else { return [0.0, 0.0] };
    if straights.len() < 2 {
        return [0.0, 0.0];
    }
    let dx = first.start_ft[0] - last.end_ft[0];
    let dz = first.start_ft[2] - last.end_ft[2];
    [short_delta(dx, world) - dx, short_delta(dz, world) - dz]
}

/// Build the AI course from lifted straights and close its final arc across the world edge: the last straight joins
/// the whole-world copy of the first straight nearest its end, not the first straight's raw start. Without this,
/// a winding loop like Monte gets one giant closing arc in the lifted plane.
pub fn build_lifted_course(
    straights: &[SitStraightInput],
    ground: &dyn Fn(f64, f64) -> f64,
    options: &CourseBuildOptions,
    world: f64,
) -> Vec<CourseSegment> {
    let mut course = build_course(straights, ground, options);
    close_lifted_loop(&mut course, straights, ground, options, world);
    course
}

fn close_lifted_loop(
    course: &mut [CourseSegment],
    straights: &[SitStraightInput],
    ground: &dyn Fn(f64, f64) -> f64,
    options: &CourseBuildOptions,
    world: f64,
) {
    let n = course.len();
    if straights.len() < 2 || n < 4 || !n.is_multiple_of(2) {
        return;
    }
    let [sx, sz] = closing_shift(straights, world);
    if sx == 0.0 && sz == 0.0 {
        return;
    }
    let (Some(first), Some(last)) = (course[0].as_straight().copied(), course[n - 2].as_straight().copied()) else { return };
    let first_near = CourseStraight {
        start: [first.start[0] + sx, first.start[1], first.start[2] + sz],
        end: [first.end[0] + sx, first.end[1], first.end[2] + sz],
        ..first
    };
    let closing = CourseSegment::Arc(CourseArc { last_entry: true, ..arc_between(&last, &first_near, ground, options) });
    let speed = closing.speed();
    course[n - 1] = closing;
    if let Some(CourseSegment::Straight(s)) = course.get_mut(n - 2) {
        if s.ctype == 1 {
            s.speed = speed;
        }
    }
}

/// Shift a segment by whole worlds (x, z).
pub fn translate_segment(seg: &CourseSegment, sx: f64, sz: f64) -> CourseSegment {
    match seg {
        CourseSegment::Straight(s) => {
            let mut s = *s;
            s.start[0] += sx;
            s.start[2] += sz;
            s.end[0] += sx;
            s.end[2] += sz;
            CourseSegment::Straight(s)
        }
        CourseSegment::Arc(a) => {
            let mut a = *a;
            a.centre[0] += sx;
            a.centre[2] += sz;
            CourseSegment::Arc(a)
        }
    }
}

/// The whole-world shift that moves a segment's anchor (its middle, or an arc's centre) nearest `pos`.
pub fn segment_shift(seg: &CourseSegment, pos: &[f64; 3], world: f64) -> [f64; 2] {
    let [ax, az] = match seg {
        CourseSegment::Straight(s) => [(s.start[0] + s.end[0]) * 0.5, (s.start[2] + s.end[2]) * 0.5],
        CourseSegment::Arc(a) => [a.centre[0], a.centre[2]],
    };
    let dx = ax - pos[0];
    let dz = az - pos[2];
    [short_delta(dx, world) - dx, short_delta(dz, world) - dz]
}

pub fn segment_near(seg: &CourseSegment, pos: &[f64; 3], world: f64) -> CourseSegment {
    let [sx, sz] = segment_shift(seg, pos, world);
    translate_segment(seg, sx, sz)
}

/// A copy of the whole lifted course shifted by whole worlds so `segment` is nearest `pos`.
pub fn align_course(course: &[CourseSegment], segment: usize, pos: &[f64; 3], world: f64) -> Vec<CourseSegment> {
    let Some(seg) = course.get(segment).or_else(|| course.first()) else { return Vec::new() };
    let [sx, sz] = segment_shift(seg, pos, world);
    translate_course(course, sx, sz)
}

pub fn translate_course(course: &[CourseSegment], sx: f64, sz: f64) -> Vec<CourseSegment> {
    course.iter().map(|s| translate_segment(s, sx, sz)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use openphotex_sim::mtm2::CourseStraight;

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

    #[test]
    fn a_normal_track_is_left_bit_for_bit_alone() {
        let course = vec![straight([100.0, 200.0], [500.0, 200.0]), straight([600.0, 210.0], [600.0, 900.0])];
        let lifted = lift_straights(&course, 8192.0);
        for (a, b) in course.iter().zip(&lifted) {
            assert_eq!((a.start_ft[0], a.start_ft[2], a.end_ft[0], a.end_ft[2]), (b.start_ft[0], b.start_ft[2], b.end_ft[0], b.end_ft[2]));
        }
    }

    #[test]
    fn a_gap_across_the_world_edge_folds_short_but_the_straight_keeps_its_direction() {
        let course = vec![straight([8000.0, 0.0], [8150.0, 0.0]), straight([100.0, 10.0], [200.0, 10.0])];
        let lifted = lift_straights(&course, 8192.0);
        assert_eq!(lifted[0].end_ft[0] - lifted[0].start_ft[0], 150.0);
        let gap = (lifted[1].start_ft[0] - lifted[0].end_ft[0]).hypot(lifted[1].start_ft[2] - lifted[0].end_ft[2]);
        assert!(gap < 200.0, "gap {gap} folded short");
        assert_eq!(lifted[1].end_ft[0] - lifted[1].start_ft[0], 100.0);
    }

    #[test]
    fn a_long_straight_keeps_its_own_vector_and_a_segment_aligns_to_the_nearest_world_copy() {
        let course = vec![
            straight([0.0, 0.0], [5000.0, 0.0]),
            straight([5000.0, 0.0], [5000.0, 1000.0]),
            straight([5000.0, 1000.0], [0.0, 1000.0]),
            straight([0.0, 1000.0], [0.0, 0.0]),
        ];
        let lifted = lift_straights(&course, 8192.0);
        assert_eq!(lifted[0].end_ft[0], 5000.0);
        let built: Vec<CourseSegment> = (0..2).map(|i| {
            let s = &lifted[i];
            CourseSegment::Straight(CourseStraight {
                ctype: 1, cspeed_type: 0, start: s.start_ft, end: s.end_ft, dec_point: 30.0, speed: 0.0,
                speed_limit: 0.0, track_width: 32.0, last_entry: false,
            })
        }).collect();
        let aligned = align_course(&built, 0, &[200.0, 0.0, 20.0], 8192.0);
        assert_eq!(aligned[0].as_straight().unwrap().start[0], 0.0);
    }


    #[test]
    fn a_winding_loop_closes_to_the_world_shifted_first_straight_not_a_giant_arc() {
        let world = 1000.0;
        let mut s0 = straight([100.0, 100.0], [400.0, 100.0]);
        let mut s1 = straight([400.0, 100.0], [400.0, 400.0]);
        let mut s2 = straight([400.0, 400.0], [800.0, 400.0]);
        let mut s3 = straight([800.0, 400.0], [1100.0, 400.0]);
        let mut s4 = straight([1100.0, 400.0], [1100.0, 100.0]);
        for s in [&mut s0, &mut s1, &mut s2, &mut s3, &mut s4] {
            s.track_width_ft = 32.0;
        }
        let straights = vec![s0, s1, s2, s3, s4];
        assert_eq!(closing_shift(&straights, world), [world, 0.0]);
        let options = CourseBuildOptions { sonic_track: false, grip_k: Some(1.75) };
        let flat = |_: f64, _: f64| 0.0;
        let fixed = build_lifted_course(&straights, &flat, &options, world);
        let closing = fixed.last().and_then(|s| s.as_arc()).expect("closing arc");
        assert!(closing.radius < 100.0, "closing arc radius {}", closing.radius);
        assert!(closing.last_entry);
        let exit = [
            closing.centre[0] + closing.exit_angle.sin() * closing.radius,
            closing.centre[2] + closing.exit_angle.cos() * closing.radius,
        ];
        let shift = [100.0 + world, 100.0];
        assert!((exit[0] - shift[0]).hypot(exit[1] - shift[1]) < 60.0, "closing arc exits near the shifted first start: {exit:?}");
        assert!((exit[0] - 100.0).abs() > 500.0, "not the raw first start");
        let last_straight = fixed[fixed.len() - 2].as_straight().unwrap();
        assert!((last_straight.speed - closing.speed).abs() < 1e-9);
        let unfixed = build_course(&straights, &flat, &options);
        assert_ne!(unfixed.last().unwrap().speed(), closing.speed);
    }
}
