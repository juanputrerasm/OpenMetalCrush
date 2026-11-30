//! Where the fog lies, for "Volumetric weather" (docs/VISUALS.md, "Where the fog lies"), ported from OpenMTM2
//! `src/game/fog-floor.js`.
//!
//! Fog is a layer on the land: thick up to some height and thinning above it. That height has to be somewhere in the
//! world, not wherever the eye happens to be, and it has to follow the land as a whole. So the fog has a floor: a map
//! of heights over the world, far smoother than the ground.
//!
//! - Without a course it is the land's own lie taken broadly, leaning toward its low places, where fog gathers.
//! - Along the course it is the course's own height averaged along the course, over about a quarter of a mile of it.
//! - Fog lies level and fills what lies below it: the course's height runs on out over the land about it.

use crate::terrain_relief::WORLD_FT;

/// The map is `SIDE` samples across the world (128 ft apart). The land's lie is the ground averaged over
/// `LAND_RADIUS_FT` either way, `LOW` of the way from its mean to its lowest; the course's height is averaged over
/// `COURSE_WINDOW_FT` of its own length, a point every `COURSE_STEP_FT` (`FOG_FLOOR`).
pub const SIDE: usize = 64;
pub const LAND_RADIUS_FT: f64 = 640.0;
pub const LOW: f64 = 0.35;
pub const COURSE_STEP_FT: f64 = 32.0;
pub const COURSE_WINDOW_FT: f64 = 1400.0;

fn wrap(v: f64) -> f64 {
    let w = v % WORLD_FT;
    if w < 0.0 { w + WORLD_FT } else { w }
}

/// The shorter way round the wrapped world from `a` to `b`, feet.
fn across(a: f64, b: f64) -> f64 {
    let d = (wrap(a) - wrap(b)).abs();
    d.min(WORLD_FT - d)
}

/// A square map averaged over `radius` samples either way, wrapping at its edges.
fn averaged(map: &[f32], side: usize, radius: usize) -> Vec<f32> {
    let pass = |from: &[f32], stride: usize, other: usize| {
        let mut out = vec![0f32; side * side];
        let r = radius as isize;
        let s = side as isize;
        for line in 0..side {
            let mut sum = 0f32;
            for k in -r..=r {
                sum += from[line * other + (((k + s) % s) as usize) * stride];
            }
            for i in 0..side as isize {
                out[line * other + i as usize * stride] = sum / (2 * radius + 1) as f32;
                sum += from[line * other + (((i + r + 1) % s) as usize) * stride] - from[line * other + (((i - r + s) % s) as usize) * stride];
            }
        }
        out
    };
    pass(&pass(map, 1, side), side, 1)
}

/// A course's straight, game feet (`{ startFt, endFt }`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Segment {
    pub start_ft: [f64; 3],
    pub end_ft: [f64; 3],
}

/// A point of the course with the ground there and the course's height averaged along it (`courseProfile`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CoursePoint {
    pub x: f64,
    pub z: f64,
    pub ground: f64,
    pub height: f64,
}

/// The course as points every `COURSE_STEP_FT`, each with the course's height there averaged along the course.
pub fn course_profile(segments: &[Segment], height_at: &dyn Fn(f64, f64) -> f64) -> Vec<CoursePoint> {
    let mut points = Vec::new();
    for s in segments {
        let ([x0, _, z0], [x1, _, z1]) = (s.start_ft, s.end_ft);
        let length = (x1 - x0).hypot(z1 - z0);
        let steps = ((length / COURSE_STEP_FT).round() as usize).max(1);
        for i in 0..steps {
            let x = x0 + (x1 - x0) * i as f64 / steps as f64;
            let z = z0 + (z1 - z0) * i as f64 / steps as f64;
            points.push(CoursePoint { x, z, ground: height_at(x, z), height: 0.0 });
        }
    }
    if points.is_empty() {
        return points;
    }
    // A circuit comes back to where it began, and its average runs round the join.
    let (first, last) = (points[0], points[points.len() - 1]);
    let loops = across(first.x, last.x).hypot(across(first.z, last.z)) < 4.0 * COURSE_STEP_FT + 200.0;
    let half = ((COURSE_WINDOW_FT / COURSE_STEP_FT / 2.0).round() as isize).max(1);
    let n = points.len() as isize;
    let grounds: Vec<f64> = points.iter().map(|p| p.ground).collect();
    for i in 0..n {
        let (mut sum, mut count) = (0.0, 0usize);
        for k in -half..=half {
            let j = if loops { ((i + k) % n + n) % n } else { i + k };
            if j < 0 || j >= n {
                continue;
            }
            sum += grounds[j as usize];
            count += 1;
        }
        points[i as usize].height = sum / count as f64;
    }
    points
}

/// The fog's floor over the world: `SIDE` x `SIDE` samples, row by row along z, the first at the world's corner.
#[derive(Debug, Clone, PartialEq)]
pub struct FogFloor {
    pub side: usize,
    pub data: Vec<f32>,
}

impl FogFloor {
    /// The floor between its samples, wrapping with the world (`at`).
    pub fn at(&self, x: f64, z: f64) -> f64 {
        let side = self.side;
        let step = WORLD_FT / side as f64;
        let (u, v) = (wrap(x) / step, wrap(z) / step);
        let (col, row) = (u.floor() as usize % side, v.floor() as usize % side);
        let (col1, row1) = ((col + 1) % side, (row + 1) % side);
        let (fu, fv) = (u - u.floor(), v - v.floor());
        let d = |r: usize, c: usize| self.data[r * side + c] as f64;
        (d(row, col) * (1.0 - fu) + d(row, col1) * fu) * (1.0 - fv) + (d(row1, col) * (1.0 - fu) + d(row1, col1) * fu) * fv
    }
}

/// The fog's floor (`buildFogFloor`): `height_at` the ground's height at game (x, z), feet; `segments` the course's
/// straights.
pub fn build_fog_floor(height_at: &dyn Fn(f64, f64) -> f64, segments: &[Segment]) -> FogFloor {
    let side = SIDE;
    let step = WORLD_FT / side as f64;
    let mut floor = vec![0f32; side * side];
    let course = course_profile(segments, height_at);
    if !course.is_empty() {
        // The course's own level, run on out over the land; every point of the course counts by how near it is.
        for row in 0..side {
            for col in 0..side {
                let (x, z) = (col as f64 * step, row as f64 * step);
                let (mut sum, mut weights) = (0.0, 0.0);
                for p in &course {
                    let d2 = across(x, p.x).powi(2) + across(z, p.z).powi(2);
                    let w = 1.0 / (d2 + 150.0 * 150.0).powi(2);
                    sum += p.height * w;
                    weights += w;
                }
                floor[row * side + col] = (sum / weights) as f32;
            }
        }
    } else {
        // The land: each sample's own mean and lowest ground, from a few places about it, taken broadly.
        let mut mean = vec![0f32; side * side];
        let mut lowest = vec![0f32; side * side];
        for row in 0..side {
            for col in 0..side {
                let (mut sum, mut low) = (0.0, f64::INFINITY);
                for j in 0..4 {
                    for i in 0..4 {
                        let h = height_at((col as f64 + (i as f64 - 1.5) / 4.0) * step, (row as f64 + (j as f64 - 1.5) / 4.0) * step);
                        sum += h;
                        low = low.min(h);
                    }
                }
                mean[row * side + col] = (sum / 16.0) as f32;
                lowest[row * side + col] = low as f32;
            }
        }
        let radius = ((LAND_RADIUS_FT / step).round() as usize).max(1);
        let (broad_mean, broad_low) = (averaged(&mean, side, radius), averaged(&lowest, side, radius));
        for i in 0..floor.len() {
            floor[i] = broad_mean[i] + (broad_low[i] - broad_mean[i]) * LOW as f32;
        }
    }
    FogFloor { side, data: averaged(&floor, side, 1) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::atmosphere::{fog_at_height, fog_volume, ClearRange, VolumeOptions};

    const WORLD: f64 = 8192.0;

    fn course() -> Vec<Segment> {
        (0..7).map(|i| Segment { start_ft: [500.0 + i as f64 * 1000.0, 0.0, 4000.0], end_ft: [1500.0 + i as f64 * 1000.0, 0.0, 4000.0] }).collect()
    }
    fn bump(x: f64, z: f64, cx: f64, cz: f64, radius: f64, height: f64) -> f64 {
        height * (1.0 - (x - cx).hypot(z - cz) / radius).max(0.0)
    }
    fn foggy(over: f64) -> f64 {
        fog_at_height(fog_volume(2, ClearRange::default(), VolumeOptions::default()).as_ref(), over)
    }

    #[test]
    fn the_floor_is_a_smooth_map_read_between_its_samples_and_wrapping() {
        assert_eq!(SIDE, 64);
        let level = build_fog_floor(&|_, _| 42.0, &[]);
        assert_eq!(level.data.len(), 64 * 64);
        for (x, z) in [(0.0, 0.0), (1000.0, 3000.0), (8100.0, 8150.0)] {
            assert!((level.at(x, z) - 42.0).abs() < 1e-4);
        }
        let hilly = build_fog_floor(&|x, z| bump(x, z, 2000.0, 2000.0, 1500.0, 300.0), &[]);
        assert!((hilly.at(2000.0 + WORLD, 2000.0 - WORLD) - hilly.at(2000.0, 2000.0)).abs() < 1e-9);
        let step = WORLD / 64.0;
        let (a, b) = (hilly.at(10.0 * step, 10.0 * step), hilly.at(11.0 * step, 10.0 * step));
        assert!((hilly.at(10.5 * step, 10.0 * step) - (a + b) / 2.0).abs() < 1e-4);
    }

    #[test]
    fn without_a_course_the_floor_is_the_land_taken_broadly_and_a_peak_stands_out() {
        let peak = build_fog_floor(&|x, z| bump(x, z, 2000.0, 2000.0, 700.0, 300.0), &[]);
        assert!(peak.at(2000.0, 2000.0) < 100.0);
        assert!(peak.at(2000.0, 2000.0) > peak.at(6000.0, 6000.0));
        assert!(foggy(300.0 - peak.at(2000.0, 2000.0)) < 0.02);
        let massif = build_fog_floor(&|x, z| bump(x, z, 2000.0, 2000.0, 1500.0, 300.0), &[]);
        let m = massif.at(2000.0, 2000.0);
        assert!(m > peak.at(2000.0, 2000.0) * 2.0 && m < 300.0 - 60.0);
        let over = foggy(300.0 - m);
        assert!(over > 0.02 && over < 0.5, "over the massif: {over}");
    }

    #[test]
    fn along_the_course_a_crest_comes_out_of_the_fog_and_a_long_ridge_road_does_not() {
        let over_crest = build_fog_floor(&|x, z| bump(x, z, 4000.0, 4000.0, 120.0, 100.0), &course()).at(4000.0, 4000.0);
        assert!(over_crest < 20.0, "over the crest: {over_crest}");
        assert!(foggy(100.0 - over_crest) < 0.4);
        let ridge = |x: f64, z: f64| if x > 2000.0 && x < 6000.0 && (z - 4000.0).abs() < 120.0 { 100.0 } else { 0.0 };
        let on_ridge = build_fog_floor(&ridge, &course()).at(4000.0, 4000.0);
        assert!(on_ridge > 85.0, "on the ridge: {on_ridge}");
        assert!(foggy(100.0 - on_ridge) >= 1.0);
    }

    #[test]
    fn fog_lies_level_and_fills_what_lies_below_it() {
        let land = |_: f64, z: f64| if (z - 4900.0).abs() < 400.0 { 50.0 } else { 200.0 };
        let floor = build_fog_floor(&land, &course());
        assert!((floor.at(4000.0, 4000.0) - 200.0).abs() < 1.0);
        assert!(floor.at(4000.0, 4900.0) > 190.0);
        let massif = build_fog_floor(&|x, z| bump(x, z, 4000.0, 400.0, 1500.0, 600.0), &course());
        assert!(massif.at(4000.0, 400.0).abs() < 5.0);
        assert!(foggy(600.0 - massif.at(4000.0, 400.0)) < 0.01);
    }

    #[test]
    fn the_courses_height_is_averaged_over_a_quarter_mile_round_the_join() {
        assert_eq!(COURSE_WINDOW_FT, 1400.0);
        let profile = course_profile(&course(), &|x, _| if x < 4000.0 { 0.0 } else { 100.0 });
        assert!(profile.len() > 200);
        let at = |x: f64| profile.iter().fold(profile[0], |best, p| if (p.x - x).abs() < (best.x - x).abs() { *p } else { best }).height;
        assert!((at(4000.0) - 50.0).abs() < 5.0);
        assert_eq!(at(2000.0), 0.0);
        assert_eq!(at(6000.0), 100.0);
        assert_eq!(at(500.0), 0.0);
        let square = [[1000.0, 1000.0], [3000.0, 1000.0], [3000.0, 3000.0], [1000.0, 3000.0], [1000.0, 1000.0]];
        let lp: Vec<Segment> = (0..4).map(|i| Segment { start_ft: [square[i][0], 0.0, square[i][1]], end_ft: [square[i + 1][0], 0.0, square[i + 1][1]] }).collect();
        let around = course_profile(&lp, &|x, z| if x < 1300.0 && z < 1300.0 { 100.0 } else { 0.0 });
        assert!(around[0].height > 0.0 && (around[0].height - around[around.len() - 1].height).abs() < 10.0);
        assert!(course_profile(&[], &|_, _| 0.0).is_empty());
    }
}
