//! The course maps' rules: the labels (OpenMTM2 `src/game/course-map-labels.js`), MTM2's map geometry
//! (`src/render/minimap.js`: the road loop and its outlines, the world fold, the turning frame), the OpenMTM2 map's
//! (`src/render/open-map.js`: zoom steps, eased turn, tilted view, fades) and the smooth course line
//! (`src/game/course-shape.js`). Points are `[x, z]` feet.

pub type P2 = [f64; 2];

pub const WORLD_FT: f64 = 8192.0;

// ---- course-map-labels.js ----

pub const MAP_OFF: u32 = 0;
pub const MAP_PLACES: u32 = 1;
pub const MAP_TRUCKS: u32 = 2;
pub const MAP_DRIVERS: u32 = 3;
pub const MAP_MODES: u32 = 4;
/// Dark red, the stock palettes' colour 1: the player's label.
pub const MAP_PLAYER_COLOR: [u8; 3] = [0x80, 0, 0];
/// Light grey, colour 7: everyone else's.
pub const MAP_OTHER_COLOR: [u8; 3] = [0xc0, 0xc0, 0xc0];

pub fn map_mode(value: u32) -> u32 {
    if value < MAP_MODES {
        value
    } else {
        MAP_OFF
    }
}

pub fn next_map_mode(mode: u32) -> u32 {
    (map_mode(mode) + 1) % MAP_MODES
}

/// A truck as a label names it; `place` `None` for a truck with none (a Race & Rumble blocker).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MapTruck<'a> {
    pub truck: &'a str,
    pub driver: &'a str,
    pub place: Option<u32>,
    pub summit: bool,
}

/// `mapLabel`.
pub fn map_label(mode: u32, t: &MapTruck) -> String {
    let name = match mode {
        MAP_TRUCKS => t.truck,
        MAP_DRIVERS if !t.driver.is_empty() => t.driver,
        MAP_DRIVERS => t.truck,
        _ => "",
    };
    let placed = if t.summit { None } else { t.place };
    match mode {
        MAP_PLACES => placed.map(|p| p.to_string()).unwrap_or_default(),
        MAP_TRUCKS | MAP_DRIVERS => match (name.is_empty(), placed) {
            (false, Some(p)) => format!("{name} ({p})"),
            (false, None) => name.to_string(),
            (true, Some(p)) => p.to_string(),
            (true, None) => String::new(),
        },
        _ => String::new(),
    }
}

pub fn map_label_color(index: usize, player: Option<usize>) -> [u8; 3] {
    if Some(index) == player {
        MAP_PLAYER_COLOR
    } else {
        MAP_OTHER_COLOR
    }
}

const OPEN_MAP_CYCLE: [u32; 4] = [MAP_PLACES, MAP_DRIVERS, MAP_TRUCKS, MAP_OFF];

/// `openMapMode`: 0 is off; anything unreadable shows the map with no names.
pub fn open_map_mode(value: u32) -> u32 {
    if value == 0 {
        MAP_OFF
    } else if map_mode(value) == MAP_OFF {
        MAP_PLACES
    } else {
        value
    }
}

pub fn next_open_map_mode(mode: u32) -> u32 {
    let i = OPEN_MAP_CYCLE.iter().position(|m| *m == open_map_mode(mode)).unwrap_or(0);
    OPEN_MAP_CYCLE[(i + 1) % OPEN_MAP_CYCLE.len()]
}

pub fn open_map_label(mode: u32, t: &MapTruck) -> String {
    match open_map_mode(mode) {
        MAP_PLACES | MAP_OFF => String::new(),
        m => map_label(m, t),
    }
}

// ---- minimap.js ----

/// Half the road's drawn width, feet.
pub const MAP_HALF_WIDTH_FT: f64 = 48.0;
/// Map pixels per foot at 480 lines.
pub const MAP_PIXELS_PER_FOOT: f64 = 0.09;
/// Where the player sits on the screen, fractions of its width and height.
pub const MAP_ORIGIN: [f64; 2] = [0.75, 0.52];
const MAX_POINTS: usize = 512;
/// A Parallel race's lane 2: palette colour 253, magenta.
pub const LANE2_COLOR: [u8; 4] = [255, 0, 255, 255];
pub const CHECKPOINT_COLOR: [u8; 4] = [90, 170, 255, 230];
pub const NEXT_CHECKPOINT_COLOR: [u8; 4] = [0xff, 0xe0, 0x40, 255];
pub const MAP_LINE_MIN: f64 = 0.25;
pub const MAP_LINE_MAX: f64 = 1.75;
pub const MAP_TRANSPARENCY_MAX: f64 = 0.9;
pub const NAME_TRANSPARENCY_MAX: f64 = 0.9;

pub fn map_line_scale(v: f64) -> f64 {
    if v.is_finite() {
        v.clamp(MAP_LINE_MIN, MAP_LINE_MAX)
    } else {
        1.0
    }
}

pub fn map_transparency(v: f64) -> f64 {
    if v.is_finite() {
        v.clamp(0.0, MAP_TRANSPARENCY_MAX)
    } else {
        0.0
    }
}

pub fn name_transparency(v: f64) -> f64 {
    if v.is_finite() {
        v.clamp(0.0, NAME_TRANSPARENCY_MAX)
    } else {
        0.0
    }
}

/// `mapWrap`: a difference folded the short way across the world, in [-world/2, world/2).
pub fn map_wrap(d: f64, world: f64) -> f64 {
    let half = world / 2.0;
    (d + half).rem_euclid(world) - half
}

/// A course entry as the maps read it: its type and its straight's ends (feet).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CourseEntry {
    pub ctype: Option<i32>,
    pub start: [f64; 3],
    pub end: [f64; 3],
}

fn straights(course: &[CourseEntry]) -> impl Iterator<Item = &CourseEntry> {
    course.iter().filter(|g| g.ctype.is_none_or(|t| t == 1))
}

pub fn unwrap_path(points: &[P2], world: f64) -> Vec<P2> {
    let mut out: Vec<P2> = Vec::with_capacity(points.len());
    for p in points {
        let next = match out.last() {
            Some(q) => [q[0] + map_wrap(p[0] - q[0], world), q[1] + map_wrap(p[1] - q[1], world)],
            None => *p,
        };
        out.push(next);
    }
    out
}

/// `courseLoop`: each straight's start then end, in course order, unwrapped.
pub fn course_loop(course: &[CourseEntry], world: f64) -> Vec<P2> {
    let mut points = Vec::new();
    for g in straights(course) {
        points.push([g.start[0], g.start[2]]);
        points.push([g.end[0], g.end[2]]);
        if points.len() >= MAX_POINTS {
            break;
        }
    }
    unwrap_path(&points, world)
}

/// Where along a checkpoint gate the course passes (OMC; the Windows tester's report, 2026-12-07): the offset in
/// feet from the gate's centre along its width (the way `(cos psi, -sin psi)`, as the maps draw the bar), within
/// `-half..=half`, of the gate's point nearest the course line `points` (closed unless `open`). 0 with no course or
/// no width. A map that shortens a wide gate's bar centres it here, so the bar sits on the line, not off it.
pub fn gate_crossing(pos: [f64; 3], psi: f64, half: f64, points: &[P2], open: bool, world: f64) -> f64 {
    if points.len() < 2 || half.is_nan() || half <= 0.0 {
        return 0.0;
    }
    let (ax, az) = (psi.cos(), -psi.sin());
    let edges = if open { points.len() - 1 } else { points.len() };
    // A point's squared distance to the course, each edge at the copy nearest the gate.
    let dist = |x: f64, z: f64| -> f64 {
        let mut best = f64::INFINITY;
        for i in 0..edges {
            let a = points[i];
            let b = points[(i + 1) % points.len()];
            let (sx, sz) = (map_wrap(a[0] - x, world), map_wrap(a[1] - z, world));
            let (ex, ez) = (sx + map_wrap(b[0] - a[0], world), sz + map_wrap(b[1] - a[1], world));
            let (dx, dz) = (ex - sx, ez - sz);
            let l = dx * dx + dz * dz;
            let t = if l > 0.0 { (-(sx * dx + sz * dz) / l).clamp(0.0, 1.0) } else { 0.0 };
            let (px, pz) = (sx + dx * t, sz + dz * t);
            best = best.min(px * px + pz * pz);
        }
        best
    };
    // The gate sampled every 2 ft or so (at most 257 points), then the best sample refined between its neighbours.
    let n = ((half / 1.0).ceil() as usize).clamp(8, 256);
    let at = |k: f64| -half + 2.0 * half * k / n as f64;
    let mut best = (f64::INFINITY, 0.0);
    for k in 0..=n {
        let t = at(k as f64);
        let d = dist(pos[0] + ax * t, pos[2] + az * t);
        if d < best.0 {
            best = (d, t);
        }
    }
    let step = 2.0 * half / n as f64;
    let (mut lo, mut hi) = ((best.1 - step).max(-half), (best.1 + step).min(half));
    for _ in 0..24 {
        let (m1, m2) = (lo + (hi - lo) / 3.0, hi - (hi - lo) / 3.0);
        if dist(pos[0] + ax * m1, pos[2] + az * m1) <= dist(pos[0] + ax * m2, pos[2] + az * m2) {
            hi = m2;
        } else {
            lo = m1;
        }
    }
    (lo + hi) / 2.0
}

/// The span of a gate's bar on a map that draws at most `limit` feet either side: `(from, to)` offsets from the
/// gate's centre, `limit` either side of `crossing` and kept inside the gate (the whole gate when it is shorter).
pub fn gate_bar_span(half: f64, crossing: f64, limit: f64) -> (f64, f64) {
    if limit >= half {
        return (-half, half);
    }
    let mid = crossing.clamp(-half + limit, half - limit);
    (mid - limit, mid + limit)
}

pub fn nearest_to_player(x: f64, z: f64, px: f64, pz: f64, world: f64) -> P2 {
    [px + map_wrap(x - px, world), pz + map_wrap(z - pz, world)]
}

/// A point of a run: where it is drawn and the path point it stands for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RunPoint {
    pub x: f64,
    pub z: f64,
    pub i: usize,
}

/// `wrapRuns`: each edge at the copy whose midpoint is nearest the player, edges that meet joined into runs.
pub fn wrap_runs(points: &[P2], closed: bool, px: f64, pz: f64, world: f64) -> Vec<Vec<RunPoint>> {
    let n = points.len();
    let mut runs: Vec<Vec<RunPoint>> = Vec::new();
    let edges = if closed { n } else { n.saturating_sub(1) };
    for i in 0..edges {
        let j = (i + 1) % n;
        let (a, b) = (points[i], points[j]);
        let (dx, dz) = (map_wrap(b[0] - a[0], world), map_wrap(b[1] - a[1], world));
        let (mx, mz) = (a[0] + dx / 2.0, a[1] + dz / 2.0);
        let [nx, nz] = nearest_to_player(mx, mz, px, pz, world);
        let pa = RunPoint { x: a[0] + nx - mx, z: a[1] + nz - mz, i };
        let pb = RunPoint { x: pa.x + dx, z: pa.z + dz, i: j };
        match runs.last_mut() {
            Some(run) if run.last().is_some_and(|l| l.i == i && (l.x - pa.x).abs() < 1e-6 && (l.z - pa.z).abs() < 1e-6) => run.push(pb),
            _ => runs.push(vec![pa, pb]),
        }
    }
    if closed && runs.len() > 1 {
        let first = runs[0][0];
        let end = *runs.last().and_then(|r| r.last()).expect("a run");
        if end.i == first.i && (end.x - first.x).abs() < 1e-6 && (end.z - first.z).abs() < 1e-6 {
            let mut last = runs.pop().expect("a run");
            last.extend_from_slice(&runs[0][1..]);
            runs[0] = last;
        }
    }
    runs
}

fn unit(x: f64, z: f64) -> P2 {
    let l = x.hypot(z);
    if l > 0.0 {
        [x / l, z / l]
    } else {
        [0.0, 0.0]
    }
}

/// `edgeOffsets`: each point's offset, the bisector of its edges (or the normal when almost in line), one side.
pub fn edge_offsets(points: &[P2], half: f64, open: bool, world: f64) -> Vec<P2> {
    let n = points.len();
    points
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let near = |q: P2| [p[0] + map_wrap(q[0] - p[0], world), p[1] + map_wrap(q[1] - p[1], world)];
            let mut prev = near(points[(i + n - 1) % n]);
            let mut next = near(points[(i + 1) % n]);
            if open && i == 0 {
                prev = [2.0 * p[0] - next[0], 2.0 * p[1] - next[1]];
            }
            if open && i == n - 1 {
                next = [2.0 * p[0] - prev[0], 2.0 * p[1] - prev[1]];
            }
            let a = unit(prev[0] - p[0], prev[1] - p[1]);
            let b = unit(next[0] - p[0], next[1] - p[1]);
            let dot = a[0] * b[0] + a[1] * b[1];
            let mut v = unit(a[0] + b[0], a[1] + b[1]);
            if dot.abs() > 0.98 || (v[0] == 0.0 && v[1] == 0.0) {
                let along = unit(next[0] - prev[0], next[1] - prev[1]);
                v = [-along[1], along[0]];
            }
            let turn = v[0].atan2(v[1]) - (prev[0] - p[0]).atan2(prev[1] - p[1]);
            let pi = std::f64::consts::PI;
            let signed = (turn + pi * 3.0).rem_euclid(pi * 2.0) - pi;
            if signed < 0.0 {
                v = [-v[0], -v[1]];
            }
            [v[0] * half, v[1] * half]
        })
        .collect()
}

/// `toMapFrame`: `[right, up]` feet for a player at (px, pz) heading `psi`; `wrap` takes the copy nearest the player.
pub fn to_map_frame(x: f64, z: f64, px: f64, pz: f64, psi: f64, wrap: bool, world: f64) -> P2 {
    let (dx, dz) = if wrap { (map_wrap(x - px, world), map_wrap(z - pz, world)) } else { (x - px, z - pz) };
    let (s, c) = psi.sin_cos();
    [dx * c - dz * s, dx * s + dz * c]
}

/// `boxCorners`: a box's four corners from its centre and half sizes.
pub fn box_corners(pos: [f64; 3], half: [f64; 3]) -> [P2; 4] {
    [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]].map(|[sx, sz]| [pos[0] + sx * half[0], pos[2] + sz * half[2]])
}

// ---- open-map.js ----

pub const OPEN_MAP_SPAN_FT: f64 = 1100.0;
pub const OPEN_MAP_ZOOMS: [f64; 12] = [0.1, 0.14, 0.2, 0.28, 0.4, 0.5, 0.7, 1.0, 1.4, 2.0, 2.8, 4.0];
pub const OPEN_MAP_DEFAULT_ZOOM: f64 = 2.0;
pub const OPEN_MAP_ORIGIN: [f64; 2] = [0.62, 0.74];
pub const OPEN_MAP_TILT: f64 = 1.05;
pub const OPEN_MAP_EYE: f64 = 1.0;
pub const OPEN_MAP_TURN_S: f64 = 0.3;
pub const OPEN_MAP_ZOOM_S: f64 = 0.2;
pub const OPEN_MAP_SNAP_FT: f64 = 150.0;
pub const FADE_TOP: f64 = 0.3;
pub const FADE_BOTTOM: f64 = 0.12;
pub const FADE_SIDE: f64 = 0.15;

/// `openMapZoom`: a stored zoom as the nearest step.
pub fn open_map_zoom(v: f64) -> f64 {
    if !v.is_finite() || v <= 0.0 {
        return OPEN_MAP_DEFAULT_ZOOM;
    }
    OPEN_MAP_ZOOMS.iter().copied().fold(OPEN_MAP_ZOOMS[0], |best, z| if (z / v).ln().abs() < (best / v).ln().abs() { z } else { best })
}

pub fn step_open_map_zoom(v: f64, dir: i32) -> f64 {
    let i = OPEN_MAP_ZOOMS.iter().position(|z| *z == open_map_zoom(v)).unwrap_or(0) as i32;
    OPEN_MAP_ZOOMS[(i + dir.signum()).clamp(0, OPEN_MAP_ZOOMS.len() as i32 - 1) as usize]
}

/// The zoom steps by their index (the setting `openMapZoom` keeps the step's value).
pub fn wrap_angle(a: f64) -> f64 {
    let pi = std::f64::consts::PI;
    (a + pi).rem_euclid(pi * 2.0) - pi
}

/// `easeAngle`: `current` toward `target` over `dt`, the short way round.
pub fn ease_angle(current: f64, target: f64, dt: f64, tau: f64) -> f64 {
    if dt.is_nan() || dt <= 0.0 {
        return current;
    }
    if tau.is_nan() || tau <= 0.0 {
        return wrap_angle(target);
    }
    wrap_angle(current + wrap_angle(target - current) * (1.0 - (-dt / tau).exp()))
}

/// `tiltProject`: `[right, up]` at the truck's own scale, or `None` too near the eye or behind it.
pub fn tilt_project(right: f64, ahead: f64, tilt: f64, eye: f64) -> Option<P2> {
    let depth = eye + ahead * tilt.sin();
    if depth < eye * 0.2 {
        return None;
    }
    let f = eye / depth;
    Some([right * f, ahead * f])
}

/// `stripFade`.
pub fn strip_fade(f: f64, lead: f64, tail: f64) -> f64 {
    if f <= 0.0 || f >= 1.0 {
        0.0
    } else if f < lead {
        f / lead
    } else if f > 1.0 - tail {
        (1.0 - f) / tail
    } else {
        1.0
    }
}

// ---- course-shape.js ----

pub const COURSE_CORNER_RADIUS_FT: f64 = 240.0;
pub const COURSE_CURVE_STEPS: usize = 16;
const MAX_SEGMENTS: usize = 256;

/// `courseSegments`: the straights as runs, unwrapped point by point.
pub fn course_segments(course: &[CourseEntry], world: f64) -> Vec<[P2; 2]> {
    let mut out = Vec::new();
    let mut last: Option<P2> = None;
    let near = |p: P2, last: Option<P2>| match last {
        Some(l) => [l[0] + map_wrap(p[0] - l[0], world), l[1] + map_wrap(p[1] - l[1], world)],
        None => p,
    };
    for g in straights(course) {
        let start = near([g.start[0], g.start[2]], last);
        last = Some(start);
        let end = near([g.end[0], g.end[2]], last);
        last = Some(end);
        out.push([start, end]);
        if out.len() >= MAX_SEGMENTS {
            break;
        }
    }
    out
}

fn lerp(a: P2, b: P2, f: f64) -> P2 {
    [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f]
}

fn quad(p0: P2, p1: P2, p2: P2, t: f64) -> P2 {
    let u = 1.0 - t;
    [u * u * p0[0] + 2.0 * u * t * p1[0] + t * t * p2[0], u * u * p0[1] + 2.0 * u * t * p1[1] + t * t * p2[1]]
}

fn cubic(p0: P2, p1: P2, p2: P2, p3: P2, t: f64) -> P2 {
    let u = 1.0 - t;
    let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
    [a * p0[0] + b * p1[0] + c * p2[0] + d * p3[0], a * p0[1] + b * p1[1] + c * p2[1] + d * p3[1]]
}

fn inner(at: impl Fn(f64) -> P2) -> Vec<P2> {
    (1..COURSE_CURVE_STEPS).map(|i| at(i as f64 / COURSE_CURVE_STEPS as f64)).collect()
}

/// `courseJoin`: where the curve leaves run a, where it joins run b, and the points between.
pub fn course_join(a: [P2; 2], b: [P2; 2]) -> (P2, P2, Vec<P2>) {
    let r = COURSE_CORNER_RADIUS_FT;
    let ([a_start, a_end], [b_start, b_end]) = (a, b);
    let mut d0 = [a_end[0] - a_start[0], a_end[1] - a_start[1]];
    let mut d1 = [b_end[0] - b_start[0], b_end[1] - b_start[1]];
    let (len_a, len_b) = (d0[0].hypot(d0[1]), d1[0].hypot(d1[1]));
    let straight = (a_end, b_start, Vec::new());
    if len_a < 1e-3 || len_b < 1e-3 {
        return straight;
    }
    d0 = [d0[0] / len_a, d0[1] / len_a];
    d1 = [d1[0] / len_b, d1[1] / len_b];
    let gap = [b_start[0] - a_end[0], b_start[1] - a_end[1]];
    let cross = d0[0] * d1[1] - d0[1] * d1[0];
    let on_a = |along: f64| lerp(a_start, a_end, along / len_a);
    let on_b = |along: f64| lerp(b_start, b_end, along / len_b);
    if cross.abs() > 0.05 {
        let s = (gap[0] * d1[1] - gap[1] * d1[0]) / cross;
        let t = (d0[0] * gap[1] - d0[1] * gap[0]) / cross;
        if s > -len_a / 2.0 && t > -len_b / 2.0 && s < 4.0 * r && t < 4.0 * r {
            let lo = s.max(t).max(0.0);
            let hi = (s + len_a / 2.0).min(t + len_b / 2.0);
            let even = (lo <= hi).then(|| r.max(lo).min(hi));
            let ra = even.unwrap_or_else(|| r.max(s).max(0.0).min(s + len_a / 2.0));
            let rb = even.unwrap_or_else(|| r.max(t).max(0.0).min(t + len_b / 2.0));
            let (from, to, corner) = (on_a(len_a + s - ra), on_b(rb - t), on_a(len_a + s));
            return (from, to, inner(|f| quad(from, corner, to, f)));
        }
    }
    let g = gap[0].hypot(gap[1]);
    if g < 1.0 {
        return straight;
    }
    let ahead0 = |k: f64| [a_end[0] + d0[0] * k, a_end[1] + d0[1] * k];
    let behind1 = |k: f64| [b_start[0] - d1[0] * k, b_start[1] - d1[1] * k];
    if d0[0] * d1[0] + d0[1] * d1[1] < 0.0 {
        let ahead = gap[0] * d0[0] + gap[1] * d0[1];
        let width = (gap[0] * d0[1] - gap[1] * d0[0]).abs();
        let (c0, c1) = (ahead0(ahead.max(0.0) + width * 0.66), behind1((-ahead).max(0.0) + width * 0.66));
        return (a_end, b_start, inner(|f| cubic(a_end, c0, c1, b_start, f)));
    }
    let (c0, c1) = (ahead0(g / 3.0), behind1(g / 3.0));
    (a_end, b_start, inner(|f| cubic(a_end, c0, c1, b_start, f)))
}

/// `smoothCoursePath`: each run with its joins rounded; a loop ends where it began.
pub fn smooth_course_path(segments: &[[P2; 2]], looped: bool, world: f64) -> Vec<P2> {
    let n = segments.len();
    if n == 0 {
        return Vec::new();
    }
    let mut starts: Vec<P2> = segments.iter().map(|s| s[0]).collect();
    let mut ends: Vec<P2> = segments.iter().map(|s| s[1]).collect();
    let mut curves: Vec<Vec<P2>> = vec![Vec::new(); n];
    for i in 0..(if looped { n } else { n - 1 }) {
        let j = (i + 1) % n;
        let end = segments[i][1];
        let next = segments[j];
        let sx = map_wrap(next[0][0] - end[0], world) - (next[0][0] - end[0]);
        let sz = map_wrap(next[0][1] - end[1], world) - (next[0][1] - end[1]);
        let shifted = sx != 0.0 || sz != 0.0;
        let moved = if shifted { next.map(|p| [p[0] + sx, p[1] + sz]) } else { next };
        let (from, to, points) = course_join(segments[i], moved);
        ends[i] = from;
        starts[j] = if shifted { [to[0] - sx, to[1] - sz] } else { to };
        curves[i] = points;
    }
    let mut out = Vec::new();
    for i in 0..n {
        out.push(starts[i]);
        out.push(ends[i]);
        out.extend_from_slice(&curves[i]);
    }
    if looped {
        out.push(starts[0]);
    }
    out
}

#[cfg(test)]
mod tests {
    // OpenMTM2 tests/minimap.test.mjs, open-map.test.mjs, course-shape.test.mjs, course-map-labels.test.mjs.
    use super::*;

    fn near(a: f64, b: f64, e: f64) {
        assert!((a - b).abs() < e, "{a} vs {b}");
    }

    fn entry(s: [f64; 3], e: [f64; 3]) -> CourseEntry {
        CourseEntry { ctype: Some(1), start: s, end: e }
    }

    #[test]
    fn loop_and_offsets() {
        let course = [entry([0.0, 0.0, 0.0], [100.0, 5.0, 0.0]), entry([120.0, 0.0, 20.0], [120.0, 0.0, 100.0])];
        assert_eq!(course_loop(&course, WORLD_FT), [[0.0, 0.0], [100.0, 0.0], [120.0, 20.0], [120.0, 100.0]]);
        let square = [[0.0, 0.0], [100.0, 0.0], [100.0, 100.0], [0.0, 100.0]];
        let o = edge_offsets(&square, MAP_HALF_WIDTH_FT, false, WORLD_FT);
        o.iter().for_each(|o| near(o[0].hypot(o[1]), MAP_HALF_WIDTH_FT, 1e-6));
        near(o[0][0].abs(), MAP_HALF_WIDTH_FT * std::f64::consts::FRAC_1_SQRT_2, 1e-6);
        let s = [[0.0, 0.0], [100.0, 0.0], [200.0, 50.0], [300.0, 50.0], [400.0, 0.0], [500.0, 0.0]];
        let o = edge_offsets(&s, MAP_HALF_WIDTH_FT, false, WORLD_FT);
        let side = |i: usize| {
            let (a, b) = (s[(i + s.len() - 1) % s.len()], s[(i + 1) % s.len()]);
            ((b[0] - a[0]) * o[i][1] - (b[1] - a[1]) * o[i][0]).signum()
        };
        let sides: Vec<f64> = (1..5).map(side).collect();
        assert!(sides.iter().all(|x| *x == sides[0]));
        let o = edge_offsets(&[[0.0, 0.0], [100.0, 0.0], [200.0, 0.0], [300.0, 1000.0]], MAP_HALF_WIDTH_FT, false, WORLD_FT)[1];
        near(o[0].hypot(o[1]), MAP_HALF_WIDTH_FT, 1e-6);
        let a = edge_offsets(&[[8142.0, 0.0], [8242.0, 0.0], [8242.0, 100.0], [8142.0, 100.0]], MAP_HALF_WIDTH_FT, false, WORLD_FT);
        let b = edge_offsets(&[[8142.0, 0.0], [50.0, 0.0], [50.0, 100.0], [8142.0, 100.0]], MAP_HALF_WIDTH_FT, false, WORLD_FT);
        a.iter().zip(&b).for_each(|(x, y)| {
            near(x[0], y[0], 1e-6);
            near(x[1], y[1], 1e-6)
        });
    }

    #[test]
    fn frames_boxes_and_folds() {
        let [r, u] = to_map_frame(0.0, 100.0, 0.0, 0.0, 0.0, true, WORLD_FT);
        near(r, 0.0, 1e-9);
        near(u, 100.0, 1e-9);
        let pi2 = std::f64::consts::FRAC_PI_2;
        let a = to_map_frame(100.0, 0.0, 0.0, 0.0, pi2, true, WORLD_FT);
        near(a[0], 0.0, 1e-9);
        near(a[1], 100.0, 1e-9);
        let s = to_map_frame(0.0, 100.0, 0.0, 0.0, pi2, true, WORLD_FT);
        near(s[0], -100.0, 1e-9);
        near(s[1], 0.0, 1e-9);
        assert_eq!(box_corners([100.0, 50.0, 200.0], [20.0, 5.0, 10.0]), [[80.0, 190.0], [120.0, 190.0], [120.0, 210.0], [80.0, 210.0]]);
        assert_eq!(map_line_scale(f64::NAN), 1.0);
        assert_eq!(map_line_scale(0.0), MAP_LINE_MIN);
        assert_eq!(map_line_scale(99.0), MAP_LINE_MAX);
        assert_eq!(map_transparency(-1.0), 0.0);
        assert_eq!(map_transparency(5.0), MAP_TRANSPARENCY_MAX);
        assert_eq!([100.0, 8000.0, -8000.0, 4096.0, -4096.0].map(|d| map_wrap(d, WORLD_FT)), [100.0, -192.0, 192.0, -4096.0, -4096.0]);
        let m = to_map_frame(8100.0, 0.0, 50.0, 0.0, 0.0, true, WORLD_FT);
        near(m[0], -142.0, 1e-9);
        near(to_map_frame(8100.0, 0.0, 50.0, 0.0, 0.0, false, WORLD_FT)[0], 8050.0, 1e-9);
    }

    #[test]
    fn world_edge() {
        let course = [entry([8000.0, 0.0, 100.0], [8150.0, 0.0, 100.0]), entry([100.0, 0.0, 100.0], [200.0, 0.0, 300.0]), entry([100.0, 0.0, 500.0], [7950.0, 0.0, 400.0])];
        assert_eq!(course_loop(&course, WORLD_FT), [[8000.0, 100.0], [8150.0, 100.0], [8292.0, 100.0], [8392.0, 300.0], [8292.0, 500.0], [7950.0, 400.0]]);
        let pts = [[8100.0, 0.0], [8300.0, 0.0], [8300.0, 200.0], [8192.0 + 8100.0, 200.0]];
        let runs = wrap_runs(&pts, true, 50.0, 100.0, WORLD_FT);
        for run in &runs {
            for w in run.windows(2) {
                assert!((w[1].x - w[0].x).hypot(w[1].z - w[0].z) <= 200.0 + 1e-9);
            }
            for p in run {
                assert!((p.x - 50.0).abs() <= 4096.0 && (p.z - 100.0).abs() <= 4096.0);
            }
        }
        assert!(runs.iter().flatten().any(|p| p.x < 50.0 && p.x > -200.0));
        let runs = wrap_runs(&[[0.0, 0.0], [100.0, 0.0], [100.0, 100.0]], false, 0.0, 0.0, WORLD_FT);
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].iter().map(|p| (p.x, p.z, p.i)).collect::<Vec<_>>(), [(0.0, 0.0, 0), (100.0, 0.0, 1), (100.0, 100.0, 2)]);
    }

    #[test]
    fn open_map() {
        assert_eq!(ease_angle(0.2, 1.0, 0.0, 0.3), 0.2);
        let step = ease_angle(0.0, 1.0, 0.1, 0.3);
        assert!(step > 0.0 && step < 1.0);
        let mut a = 0.0;
        for _ in 0..300 {
            a = ease_angle(a, 1.0, 1.0 / 60.0, 0.3);
        }
        assert!((a - 1.0).abs() < 1e-6);
        let a = ease_angle(3.0, -3.0, 0.1, 0.3);
        assert!(!(-3.0..=3.0).contains(&a));
        assert_eq!(strip_fade(0.0, 0.3, 0.1), 0.0);
        assert_eq!(strip_fade(1.0, 0.3, 0.1), 0.0);
        assert_eq!(strip_fade(0.5, 0.3, 0.1), 1.0);
        near(strip_fade(0.15, 0.3, 0.1), 0.5, 1e-9);
        assert_eq!(open_map_zoom(f64::NAN), OPEN_MAP_DEFAULT_ZOOM);
        assert_eq!(open_map_zoom(1.1), 1.0);
        assert_eq!(step_open_map_zoom(4.0, 1), 4.0);
        assert_eq!(step_open_map_zoom(0.1, -1), 0.1);
        assert_eq!(step_open_map_zoom(1.0, 1), 1.4);
        assert_eq!(tilt_project(50.0, 0.0, 0.85, 1000.0), Some([50.0, 0.0]));
        let (n, f) = (tilt_project(0.0, 500.0, 0.85, 1000.0).unwrap(), tilt_project(0.0, 1000.0, 0.85, 1000.0).unwrap());
        assert!(n[1] < 500.0 && f[1] < 1000.0 && f[1] > n[1]);
        assert!(tilt_project(100.0, 1000.0, 0.85, 1000.0).unwrap()[0] < 100.0);
        assert_eq!(tilt_project(0.0, -5000.0, 0.85, 1000.0), None);
    }

    #[test]
    fn course_shape() {
        let course = [
            entry([0.0, 5.0, 0.0], [10.0, 5.0, 20.0]),
            CourseEntry { ctype: Some(2), start: [0.0; 3], end: [1.0, 0.0, 1.0] },
            CourseEntry { ctype: None, start: [10.0, 0.0, 20.0], end: [30.0, 0.0, 40.0] },
        ];
        assert_eq!(course_segments(&course, WORLD_FT), [[[0.0, 0.0], [10.0, 20.0]], [[10.0, 20.0], [30.0, 40.0]]]);
        let square = [[[0.0, 0.0], [1000.0, 0.0]], [[1000.0, 0.0], [1000.0, 1000.0]], [[1000.0, 1000.0], [0.0, 1000.0]], [[0.0, 1000.0], [0.0, 0.0]]];
        let path = smooth_course_path(&square, true, WORLD_FT);
        assert!(path.len() > 8);
        assert_eq!(path[0], *path.last().unwrap());
        assert!(!path.iter().any(|p| p[0] == 1000.0 && p[1] == 0.0));
        assert!(path.iter().any(|p| (p[0] - (1000.0 - COURSE_CORNER_RADIUS_FT)).abs() < 1e-6 && p[1].abs() < 1e-6));
        assert!(path.iter().all(|p| p[0] >= -1e-6 && p[0] <= 1000.0 + 1e-6 && p[1] >= -1e-6 && p[1] <= 1000.0 + 1e-6));
        let open = smooth_course_path(&square[..2], false, WORLD_FT);
        assert_eq!(open[0], [0.0, 0.0]);
        assert_eq!(*open.last().unwrap(), [1000.0, 1000.0]);
        let short = [[[0.0, 0.0], [100.0, 0.0]], [[100.0, 0.0], [100.0, 100.0]], [[100.0, 100.0], [0.0, 100.0]], [[0.0, 100.0], [0.0, 0.0]]];
        assert!(smooth_course_path(&short, true, WORLD_FT).iter().any(|p| (p[0] - 50.0).abs() < 1e-6 && p[1].abs() < 1e-6));
        let segs = course_segments(&[entry([8000.0, 0.0, 0.0], [8150.0, 0.0, 0.0]), entry([100.0, 0.0, 0.0], [100.0, 0.0, 400.0])], WORLD_FT);
        assert_eq!(segs, [[[8000.0, 0.0], [8150.0, 0.0]], [[8292.0, 0.0], [8292.0, 400.0]]]);
        let path = smooth_course_path(&segs, true, WORLD_FT);
        for i in 1..path.len() - 1 {
            assert!((path[i][0] - path[i - 1][0]).hypot(path[i][1] - path[i - 1][1]) < 600.0, "step {i}");
        }
    }

    #[test]
    fn labels() {
        assert_eq!([0, 1, 2, 3].map(next_map_mode), [MAP_PLACES, MAP_TRUCKS, MAP_DRIVERS, MAP_OFF]);
        assert_eq!(map_mode(9), MAP_OFF);
        let t = MapTruck { truck: "Bigfoot", driver: "Sam", place: Some(3), summit: false };
        assert_eq!([MAP_OFF, MAP_PLACES, MAP_TRUCKS, MAP_DRIVERS].map(|m| map_label(m, &t)), ["", "3", "Bigfoot (3)", "Sam (3)"]);
        let s = MapTruck { summit: true, place: Some(1), ..t.clone() };
        assert_eq!([MAP_PLACES, MAP_TRUCKS, MAP_DRIVERS].map(|m| map_label(m, &s)), ["", "Bigfoot", "Sam"]);
        let b = MapTruck { truck: "Blocker", driver: "", place: None, summit: false };
        assert_eq!(map_label(MAP_TRUCKS, &b), "Blocker");
        assert_eq!(map_label(MAP_PLACES, &b), "");
        assert_eq!(map_label_color(0, Some(0)), MAP_PLAYER_COLOR);
        assert_eq!(map_label_color(2, Some(0)), MAP_OTHER_COLOR);
        assert_eq!(map_label_color(0, None), MAP_OTHER_COLOR);
        assert_eq!([MAP_PLACES, MAP_DRIVERS, MAP_TRUCKS, MAP_OFF].map(next_open_map_mode), [MAP_DRIVERS, MAP_TRUCKS, MAP_OFF, MAP_PLACES]);
        assert_eq!(open_map_mode(MAP_OFF), MAP_OFF);
        assert_eq!(open_map_mode(7), MAP_PLACES);
        let t5 = MapTruck { place: Some(5), ..t.clone() };
        assert_eq!([MAP_PLACES, MAP_OFF, MAP_DRIVERS, MAP_TRUCKS].map(|m| open_map_label(m, &t5)), ["", "", "Sam (5)", "Bigfoot (5)"]);
        assert_eq!(open_map_label(MAP_TRUCKS, &MapTruck { summit: true, ..t5 }), "Bigfoot");
    }

    #[test]
    fn a_wide_gates_bar_is_centred_where_the_course_crosses_it() {
        // A course along x at z = 100; a gate 400 ft wide (half 200) centred at (500, 0), its width along -z
        // (psi = pi/2: the bar's way is (0, -1)), so the line crosses it 100 ft to the +z side: offset -100.
        let points = vec![[0.0, 100.0], [1000.0, 100.0], [1000.0, 300.0], [0.0, 300.0]];
        let t = gate_crossing([500.0, 0.0, 0.0], std::f64::consts::FRAC_PI_2, 200.0, &points, false, 8192.0);
        assert!((t + 100.0).abs() < 0.05, "{t}");
        // A 60 ft bar each way sits on that crossing, inside the gate.
        assert_eq!(gate_bar_span(200.0, t, 60.0).0.round(), -160.0);
        assert_eq!(gate_bar_span(200.0, -190.0, 60.0), (-200.0, -80.0));
        // A narrow gate is drawn whole.
        assert_eq!(gate_bar_span(40.0, 30.0, 60.0), (-40.0, 40.0));
        // Across the world's edge the course's copy nearest the gate counts.
        let t = gate_crossing([8180.0, 0.0, 0.0], std::f64::consts::FRAC_PI_2, 200.0, &[[0.0, -50.0], [100.0, -50.0]], true, 8192.0);
        assert!((t - 50.0).abs() < 0.05, "{t}");
    }
}
