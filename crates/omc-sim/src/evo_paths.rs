//! Port of OpenMTM2's `src/game/evo-paths.js`: 4x4 Evolution 2's object paths (docs/EVO2_EXE_ANALYSIS.md 6.7;
//! `CObjectPath`, 4x42.exe 0x4f2840 read, 0x4f3680 stepped): a .SIT placement moved through its path's points
//! (OpenPhotex `EvoSit.paths`). Game feet, y up; orientations are the boxes' (pitch, roll, heading) and matrices
//! row-major, body to world.
//!
//! The path's parameter `t` is the segment (its whole part, `0x4f3cf0`: modulo the points, or back and forth with
//! `direction` 1) and the place along it (its fraction, by length: a curve is measured over 64 samples, `0x4f4950`).
//! Each step, unless stopped (`stopFlag`, which a script's startPathObject and stopPathObject clear and set):
//!   - the object is put at `t` (`0x4f3e30`): a cardinal spline through the segment's two points and their
//!     neighbours, of the path's tension (`0x5c7780`, Catmull-Rom at 0), or with `segmentFlag` a straight line; with
//!     `followTerrainFlag` on the ground, its bottom on it;
//!   - it is turned (`0x4f3ee0`): with `orientFlag` from the point's orientation to the next's, else along its way (the
//!     curve's tangent or the line), with `followTerrainFlag` to the ground's slope;
//!   - `t` moves on (`0x4f39a0`): with a path `time` over its pauses, the path's length over that time; else with a
//!     point `time`, a segment in that time; else at the point's `vel` (mph, 1.46667 ft/s each), blended to the next
//!     point's unless `velFlag`. A point with a `pauseTime` holds the object there that long first. Reaching a point,
//!     the step's rest carries on from it.
//!
//! A path going round (`direction` 0) closes from its last point back to its first; type 1 (every stock path) goes
//! round for ever, type 0 `cycles` times and stops. A segment of no length does not move on. A path needs 4 points or
//! more. `animationFlag`, `lightFlag` and `AIFlag` are never read by 4x42.exe (editor data); the point sounds are not
//! played.
//!
//! The JS reads the path's numbers as they come (a missing one is `undefined`): its tests (`=== 0`, `> 0`, `??`) are
//! kept as written over `Option<f64>`.

use openphotex_sim::mtm2::{euler_to_matrix, hypot3};
use serde::Deserialize;

const MPH: f64 = 1.46667;
const SAMPLES: usize = 64;

/// One point of a path (OpenPhotex `EvoPathPoint`).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EvoPathPoint {
    pub position: [f64; 3],
    #[serde(default)]
    pub orient: [f64; 3],
    #[serde(default)]
    pub vel: Option<f64>,
    #[serde(default)]
    pub time: Option<f64>,
    #[serde(default)]
    pub pause_time: Option<f64>,
    #[serde(default)]
    pub segment_flag: Option<f64>,
    #[serde(default)]
    pub orient_flag: Option<f64>,
    #[serde(default)]
    pub vel_flag: Option<f64>,
    #[serde(default)]
    pub follow_terrain_flag: Option<f64>,
}

/// A path (OpenPhotex `EvoPath`).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EvoPath {
    #[serde(default, rename = "type")]
    pub path_type: Option<f64>,
    #[serde(default)]
    pub direction: Option<f64>,
    #[serde(default)]
    pub cycles: Option<f64>,
    #[serde(default)]
    pub time: Option<f64>,
    #[serde(default)]
    pub pause_time_elapsed: Option<f64>,
    #[serde(default)]
    pub t: Option<f64>,
    #[serde(default)]
    pub tension: Option<f64>,
    #[serde(default)]
    pub stop_flag: Option<f64>,
    #[serde(default)]
    pub points: Vec<EvoPathPoint>,
}

/// What a path follows the ground with: its height and normal (the session's ground).
pub trait PathGround {
    fn height(&self, x: f64, z: f64) -> f64;
    fn normal(&self, x: f64, z: f64) -> [f64; 3];
}

/// A JS truthy number: neither undefined, 0 nor NaN.
fn truthy(v: Option<f64>) -> bool {
    v.is_some_and(|x| x != 0.0 && !x.is_nan())
}

/// `v ?? 0`.
fn or0(v: Option<f64>) -> f64 {
    v.unwrap_or(0.0)
}

/// `v > 0` with undefined as NaN (false).
fn above(v: Option<f64>, w: f64) -> bool {
    v.is_some_and(|x| x > w)
}

/// A (pitch, roll, heading) orientation as the simulation's matrix.
fn euler_matrix(e: &[f64; 3]) -> [f64; 9] {
    let mut m = [0.0; 9];
    euler_to_matrix(e[0], e[1], e[2], &mut m);
    m
}

fn quat_from_matrix(m: &[f64; 9]) -> [f64; 4] {
    let tr = m[0] + m[4] + m[8];
    if tr > 0.0 {
        let s = (tr + 1.0).sqrt() * 2.0;
        [0.25 * s, (m[7] - m[5]) / s, (m[2] - m[6]) / s, (m[3] - m[1]) / s]
    } else if m[0] > m[4] && m[0] > m[8] {
        let s = (1.0 + m[0] - m[4] - m[8]).sqrt() * 2.0;
        [(m[7] - m[5]) / s, 0.25 * s, (m[1] + m[3]) / s, (m[2] + m[6]) / s]
    } else if m[4] > m[8] {
        let s = (1.0 + m[4] - m[0] - m[8]).sqrt() * 2.0;
        [(m[2] - m[6]) / s, (m[1] + m[3]) / s, 0.25 * s, (m[5] + m[7]) / s]
    } else {
        let s = (1.0 + m[8] - m[0] - m[4]).sqrt() * 2.0;
        [(m[3] - m[1]) / s, (m[2] + m[6]) / s, (m[5] + m[7]) / s, 0.25 * s]
    }
}

fn matrix_from_quat(q: &[f64; 4]) -> [f64; 9] {
    let [w, x, y, z] = *q;
    [
        1.0 - 2.0 * (y * y + z * z),
        2.0 * (x * y - w * z),
        2.0 * (x * z + w * y),
        2.0 * (x * y + w * z),
        1.0 - 2.0 * (x * x + z * z),
        2.0 * (y * z - w * x),
        2.0 * (x * z - w * y),
        2.0 * (y * z + w * x),
        1.0 - 2.0 * (x * x + y * y),
    ]
}

/// `Math.hypot` of four, `|| 1`.
fn norm4_or_1(q: &[f64; 4]) -> f64 {
    let l = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    if l == 0.0 || l.is_nan() { 1.0 } else { l }
}

fn slerp(a: &[f64; 4], b: &[f64; 4], t: f64) -> [f64; 4] {
    let mut d = a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3];
    let bb = if d < 0.0 { b.map(|v| -v) } else { *b };
    d = d.abs();
    if d > 0.9995 {
        let q: [f64; 4] = std::array::from_fn(|i| a[i] + (bb[i] - a[i]) * t);
        let l = norm4_or_1(&q);
        return q.map(|v| v / l);
    }
    let th = d.acos();
    let s = th.sin();
    let (ka, kb) = (((1.0 - t) * th).sin() / s, (t * th).sin() / s);
    std::array::from_fn(|i| a[i] * ka + bb[i] * kb)
}

/// The cardinal basis at u for `tension` (0x5c7780): weights of the four points and of their tangent.
fn basis(u: f64, tension: f64) -> ([f64; 4], [f64; 4]) {
    let s = (1.0 - tension) * 0.5;
    let (u2, u3) = (u * u, u * u * u);
    (
        [
            -s * u3 + 2.0 * s * u2 - s * u,
            (2.0 - s) * u3 + (s - 3.0) * u2 + 1.0,
            (s - 2.0) * u3 + (3.0 - 2.0 * s) * u2 + s * u,
            s * u3 - s * u2,
        ],
        [
            -3.0 * s * u2 + 4.0 * s * u - s,
            3.0 * (2.0 - s) * u2 + 2.0 * (s - 3.0) * u,
            3.0 * (s - 2.0) * u2 + 2.0 * (3.0 - 2.0 * s) * u + s,
            3.0 * s * u2 - 2.0 * s * u,
        ],
    )
}

/// Pitch (nose up negative) and heading of a direction (0x5e98a0).
fn angles_of(d: &[f64; 3]) -> [f64; 3] {
    if d[0] == 0.0 && d[2] == 0.0 {
        return [if d[1] > 0.0 { -std::f64::consts::FRAC_PI_2 } else { std::f64::consts::FRAC_PI_2 }, 0.0, 0.0];
    }
    [-d[1].atan2(d[0].hypot(d[2])), 0.0, d[0].atan2(d[2])]
}

fn cross(a: &[f64; 3], b: &[f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn len_or_1(v: &[f64; 3]) -> f64 {
    let l = hypot3(v[0], v[1], v[2]);
    if l == 0.0 || l.is_nan() { 1.0 } else { l }
}

/// One path's runner (`createEvoPathRunner`).
#[derive(Debug, Clone, PartialEq)]
pub struct EvoPathRunner {
    path: EvoPath,
    bottom: f64,
    lengths: Vec<f64>,
    tables: Vec<Option<Vec<f64>>>,
    total_length: f64,
    total_pause: f64,
    end: f64,
    t: f64,
    pause: f64,
    stopped: bool,
    /// The ground's normal as the object feels it, smoothed over about a second (0x4f4e20).
    normal: Option<[f64; 3]>,
}

/// A pose: where the object is and how it is turned.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PathPose {
    pub pos: [f64; 3],
    pub matrix: [f64; 9],
}

/// A path's runner; None for a path that cannot run (under 4 points). `bottom`: how far the object's bottom is under
/// its origin (for `followTerrainFlag`).
pub fn create_evo_path_runner(path: &EvoPath, bottom: f64) -> Option<EvoPathRunner> {
    let n = path.points.len();
    if n < 4 {
        return None;
    }
    let mut r = EvoPathRunner {
        path: path.clone(),
        bottom,
        lengths: vec![0.0; n],
        tables: vec![None; n],
        total_length: 0.0,
        total_pause: 0.0,
        end: 0.0,
        t: or0(path.t),
        pause: or0(path.pause_time_elapsed),
        stopped: truthy(path.stop_flag),
        normal: None,
    };
    // Segment lengths and the curves' length tables (0x4f2840, 0x4f4950, 0x4f44e0): every segment of a path going
    // round (`direction` 0), the last back to the first; all but the last (which stays 0) of one going back and forth.
    let measured = if path.direction == Some(0.0) { n } else { n - 1 };
    for i in 0..measured {
        if path.points[i].segment_flag == Some(0.0) {
            let mut table = vec![0.0; SAMPLES + 1];
            let mut prev = r.spline_at(i, 0.0);
            let mut sum = 0.0;
            for k in 1..=SAMPLES {
                let p = r.spline_at(i, k as f64 / SAMPLES as f64);
                sum += hypot3(p[0] - prev[0], p[1] - prev[1], p[2] - prev[2]);
                table[k] = sum;
                prev = p;
            }
            r.tables[i] = Some(table);
            r.lengths[i] = sum;
        } else {
            let (a, b) = (path.points[i].position, path.points[r.wrap(i as i64 + 1)].position);
            r.lengths[i] = hypot3(b[0] - a[0], b[1] - a[1], b[2] - a[2]);
        }
    }
    r.total_length = r.lengths.iter().sum();
    r.total_pause = path.points.iter().map(|p| or0(p.pause_time)).sum();
    // The end of a type 0 path (0x4f3c90).
    let segs = if path.direction == Some(1.0) { ((n - 1) * 2) as f64 } else { n as f64 };
    r.end = segs * if path.path_type == Some(0.0) { path.cycles.unwrap_or(f64::NAN) } else { 1.0 };
    Some(r)
}

impl EvoPathRunner {
    fn n(&self) -> usize {
        self.path.points.len()
    }

    fn wrap(&self, i: i64) -> usize {
        let n = self.n() as i64;
        (if i < 0 {
            n - 1
        } else if i > n - 1 {
            i % n
        } else {
            i
        }) as usize
    }

    fn seg_points(&self, i: usize) -> [&EvoPathPoint; 4] {
        let p = &self.path.points;
        let i = i as i64;
        [&p[self.wrap(i - 1)], &p[self.wrap(i)], &p[self.wrap(i + 1)], &p[self.wrap(i + 2)]]
    }

    fn spline_at(&self, i: usize, u: f64) -> [f64; 3] {
        let (w, _) = basis(u, or0(self.path.tension));
        let p = self.seg_points(i);
        std::array::from_fn(|a| p[0].position[a] * w[0] + p[1].position[a] * w[1] + p[2].position[a] * w[2] + p[3].position[a] * w[3])
    }

    fn tangent_at(&self, i: usize, u: f64) -> [f64; 3] {
        let (_, d) = basis(u, or0(self.path.tension));
        let p = self.seg_points(i);
        std::array::from_fn(|a| p[0].position[a] * d[0] + p[1].position[a] * d[1] + p[2].position[a] * d[2] + p[3].position[a] * d[3])
    }

    /// The curve's parameter at a distance along segment i (0x4f3d60).
    fn param_at(&self, i: usize, distance: f64) -> f64 {
        let Some(table) = &self.tables[i] else { return 0.0 };
        let mut k = 0;
        while k < SAMPLES && table[k + 1] <= distance {
            k += 1;
        }
        let span = if k < SAMPLES { table[k + 1] - table[k] } else { 0.0 };
        if span > 0.0 { (k as f64 + (distance - table[k]) / span) / SAMPLES as f64 } else { k as f64 / SAMPLES as f64 }
    }

    fn segment_of(&self, t: f64) -> usize {
        let n = self.n() as f64;
        if self.path.direction == Some(0.0) {
            return (t.floor() % n) as usize;
        }
        if self.path.direction == Some(1.0) {
            let span = (n - 1.0) * 2.0;
            let i = t.floor() % span;
            return (if i > n - 1.0 { span - i } else { i }) as usize;
        }
        0
    }

    pub fn stopped(&self) -> bool {
        self.stopped
    }
    pub fn start(&mut self) {
        self.stopped = false;
    }
    pub fn stop(&mut self) {
        self.stopped = true;
    }
    pub fn toggle(&mut self) {
        self.stopped = !self.stopped;
    }

    /// The object's position and orientation at `t` (0x4f3e30, 0x4f3ee0).
    pub fn pose(&self, ground: Option<&dyn PathGround>) -> PathPose {
        let t = self.t;
        let i = self.segment_of(t);
        let frac = t - t.floor();
        let point = &self.path.points[i];
        let next = &self.path.points[self.wrap(i as i64 + 1)];
        let curve = point.segment_flag == Some(0.0);
        let u = if curve { self.param_at(i, frac * self.lengths[i]) } else { frac };
        let mut pos = if curve {
            self.spline_at(i, u)
        } else {
            std::array::from_fn(|a| point.position[a] + (next.position[a] - point.position[a]) * frac)
        };
        let follow = truthy(point.follow_terrain_flag);
        if let (true, Some(g)) = (follow, ground) {
            pos[1] = g.height(pos[0], pos[2]) + self.bottom;
        }
        let matrix = if point.orient_flag == Some(1.0) {
            let qa = quat_from_matrix(&euler_matrix(&point.orient));
            let qb = quat_from_matrix(&euler_matrix(&next.orient));
            matrix_from_quat(&slerp(&qa, &qb, frac))
        } else {
            let dir = if curve { self.tangent_at(i, u) } else { std::array::from_fn(|a| next.position[a] - point.position[a]) };
            match (follow, ground) {
                (true, Some(g)) => {
                    // Along its way over the ground's slope, smoothed (0x4f4e20): up the smoothed normal, forward its
                    // way laid on it.
                    let up = self.normal.unwrap_or_else(|| g.normal(pos[0], pos[2]));
                    let along = len_or_1(&dir);
                    let f = dir.map(|v| v / along);
                    let r = cross(&up, &f);
                    let lr = len_or_1(&r);
                    let r = r.map(|v| v / lr);
                    let fw = cross(&r, &up);
                    [r[0], up[0], fw[0], r[1], up[1], fw[1], r[2], up[2], fw[2]]
                }
                _ => euler_matrix(&angles_of(&dir)),
            }
        };
        PathPose { pos, matrix }
    }

    /// How far `t` moves in `dt` from segment i at fraction `frac` (0x4f39a0).
    fn advance(&mut self, i: usize, frac: f64, dt: f64) {
        let point = &self.path.points[i];
        let len = self.lengths[i];
        if above(self.path.time, self.total_pause) {
            if len > 0.0 {
                self.t += ((self.total_length / (self.path.time.expect("above") - self.total_pause)) * dt) / len;
            }
        } else if above(point.time, 0.0) {
            self.t += dt / point.time.expect("above");
        } else {
            let vel = point.vel.unwrap_or(f64::NAN);
            let next_vel = self.path.points[self.wrap(i as i64 + 1)].vel.unwrap_or(f64::NAN);
            let v = (if point.vel_flag == Some(0.0) { vel + (next_vel - vel) * frac } else { vel }) * MPH;
            if len > 0.0 {
                self.t += (v * dt) / len;
            }
        }
    }

    /// One step of `dt` seconds (0x4f3680); false when the path does not move.
    pub fn step(&mut self, dt: f64, ground: Option<&dyn PathGround>) -> bool {
        if self.path.path_type == Some(0.0) && self.end <= self.t {
            self.stopped = true;
        }
        if self.stopped {
            return false;
        }
        // The ground's normal followed at the rate of dt a second (0x4f4e20: now * dt + before * (1 - dt), made unit).
        // The game keeps one such normal for every path that follows the ground; here each path keeps its own.
        if let Some(g) = ground {
            if truthy(self.path.points[self.segment_of(self.t)].follow_terrain_flag) {
                let pos = self.pose(Some(g)).pos;
                let now = g.normal(pos[0], pos[2]);
                let k = dt.min(1.0);
                let s = match self.normal {
                    Some(v) => std::array::from_fn(|a| now[a] * k + v[a] * (1.0 - k)),
                    None => now,
                };
                let l = len_or_1(&s);
                self.normal = Some(s.map(|v| v / l));
            }
        }
        let before = self.t;
        let whole = before.floor();
        let i = self.segment_of(before);
        let frac = before - whole;
        let pause_time = or0(self.path.points[i].pause_time);
        if pause_time > 0.0 && frac == 0.0 {
            self.pause += dt;
            let rest = self.pause - pause_time;
            if rest > 0.0 {
                self.advance(i, frac, rest);
            }
        } else {
            self.advance(i, frac, dt);
        }
        // Reaching the next point: the object starts from it with the step's rest, or waits there.
        if whole + 1.0 <= self.t && self.t != before {
            let rest = dt * ((self.t - (whole + 1.0)) / (self.t - before));
            self.t = whole + 1.0;
            let j = self.segment_of(self.t);
            if or0(self.path.points[j].pause_time) <= 0.0 {
                self.pause = 0.0;
                self.advance(j, 0.0, rest);
            } else {
                self.pause = rest;
            }
        }
        self.t != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(segment_flag: f64) -> EvoPath {
        let corners = [[0.0, 0.0, 0.0], [100.0, 0.0, 0.0], [100.0, 0.0, 100.0], [0.0, 0.0, 100.0]];
        EvoPath {
            path_type: Some(1.0),
            direction: Some(0.0),
            points: corners
                .iter()
                .map(|&position| EvoPathPoint { position, vel: Some(10.0), segment_flag: Some(segment_flag), ..Default::default() })
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn a_path_needs_four_points() {
        let mut p = square(1.0);
        p.points.pop();
        assert!(create_evo_path_runner(&p, 0.0).is_none());
    }

    #[test]
    fn a_straight_path_moves_at_its_speed_and_goes_round() {
        let mut r = create_evo_path_runner(&square(1.0), 0.0).unwrap();
        for _ in 0..60 {
            assert!(r.step(1.0 / 60.0, None));
        }
        let p = r.pose(None).pos;
        assert!((p[0] - 14.6667).abs() < 1e-3 && p[2].abs() < 1e-9, "{p:?}");
        r.stop();
        assert!(!r.step(1.0 / 60.0, None));
    }

    #[test]
    fn a_curve_is_measured_by_its_samples() {
        let r = create_evo_path_runner(&square(0.0), 0.0).unwrap();
        assert!(r.lengths.iter().all(|&l| l > 100.0 && l < 130.0), "{:?}", r.lengths);
        let start = r.pose(None).pos;
        assert!(start[0].abs() < 1e-9 && start[2].abs() < 1e-9);
    }
}
