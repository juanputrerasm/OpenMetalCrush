//! Port of `src/sim/cp4/coll-shape.ts`: Community Patch 4's collision shapes (OpenMTM2 docs/CP4_EXE_ANALYSIS.md
//! 11.2, 11.3; its author published no source code): a model's triangle soup in its own frame (the box frame), a
//! 26-direction k-DOP that decides whether the model is solid enough for the triangle path, a uniform grid, and the
//! three queries the solver makes: the nearest ray hit, the deepest tire cylinder and a point's distance.
//!
//! The grid only makes queries faster; its sizing follows CP4 so the same models fall back to classic boxes.
//!
//! The TS marks the triangles a query has tried so a triangle listed in several cells is tried once; that is speed
//! only (a triangle tried again gives the same hit), so the queries here keep no state and take `&CollShape`. The
//! phantom-corner cache (`corners`) is filled once, by the first box that asks, as in the TS.

use crate::cp4::kf_shape::{KfPosed, KfShape};
use crate::mtm2::math::{hypot3, js_round, max, min};
use std::collections::HashSet;
use std::ops::Deref;
use std::sync::{OnceLock, RwLockReadGuard};

pub type V3 = [f64; 3];

#[derive(Debug, Clone)]
pub struct CollGrid {
    pub origin: V3,
    pub cell: V3,
    pub dims: [usize; 3],
    /// Triangles of cell c are items[start[c] .. start[c + 1]). Cells run x fastest, then y, then z.
    pub start: Vec<i32>,
    pub items: Vec<i32>,
}

/// Box corners against the triangles, cached by corner layout (phantom corners, 11.8).
#[derive(Debug, Clone)]
pub struct ShapeCorners {
    pub layout: Vec<f64>,
    pub dist: [f64; 8],
}

#[derive(Debug)]
pub struct CollShape {
    /// Nine numbers per triangle, box frame, feet. Empty for a keyframed shape, whose triangles move: the queries read
    /// them through `shape_tris`.
    pub tris: Vec<f64>,
    pub count: usize,
    pub min: V3,
    pub max: V3,
    /// The k-DOP is flat or failed: the model keeps its classic box (11.2).
    pub degenerate: bool,
    /// The k-DOP's volume, ft^3, and its vertex count.
    pub hull_volume: f64,
    pub hull_vertices: usize,
    /// None when the grid overflowed CP4's limits: the model keeps its classic box.
    pub grid: Option<CollGrid>,
    /// Surface type code per triangle (type id x 100) from the model's .SRF, -2 untyped; None without a .SRF.
    pub surface_types: Option<Vec<i16>>,
    /// Box corners against the triangles, set by the first box laid out against it (11.8).
    pub corners: OnceLock<ShapeCorners>,
    /// Community Patch 4 beta 0.54 hotfix 2's keyframed shape (cp4/kf_shape.rs): an animated model's frames and its
    /// pose, shared by every box of the model and posed in place each tick. None for a still model.
    pub kf: Option<KfShape>,
}

/// A shape's triangles as the queries read them: a still shape's, or a keyframed shape's current pose.
pub enum ShapeTris<'a> {
    Still(&'a [f64]),
    Posed(RwLockReadGuard<'a, KfPosed>),
}

impl Deref for ShapeTris<'_> {
    type Target = [f64];
    fn deref(&self) -> &[f64] {
        match self {
            ShapeTris::Still(t) => t,
            ShapeTris::Posed(g) => &g.tris,
        }
    }
}

/// The triangles a query reads (nine numbers each, box frame): for a keyframed shape, the pose of this tick.
pub fn shape_tris(s: &CollShape) -> ShapeTris<'_> {
    match &s.kf {
        Some(kf) => ShapeTris::Posed(kf.posed()),
        None => ShapeTris::Still(&s.tris),
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RayHit {
    pub t: f64,
    /// Unit geometric normal turned to face the ray's origin.
    pub normal: V3,
    pub point: V3,
    pub tri: usize,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CylinderHit {
    /// r - distance, positive when the triangle is inside the cylinder.
    pub penetration: f64,
    /// The closest point on the triangle and the unit triangle normal turned toward the axis.
    pub point: V3,
    pub normal: V3,
    pub tri: usize,
}

const MAX_DIM: usize = 96;
const MAX_CELLS: usize = 32768;
const MAX_ITEMS: usize = 262144;
const MAX_VISITS: usize = 8388608;

#[inline]
fn sub(a: &V3, b: &V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
#[inline]
fn add(a: &V3, b: &V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
#[inline]
fn scale(a: &V3, k: f64) -> V3 {
    [a[0] * k, a[1] * k, a[2] * k]
}
#[inline]
fn dot(a: &V3, b: &V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
#[inline]
fn cross(a: &V3, b: &V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
#[inline]
fn len(a: &V3) -> f64 {
    hypot3(a[0], a[1], a[2])
}

fn corner(s: &CollShape, t: usize, k: usize) -> V3 {
    corner_in(&s.tris, t, k)
}

fn corner_in(tris: &[f64], t: usize, k: usize) -> V3 {
    let o = t * 9 + k * 3;
    [tris[o], tris[o + 1], tris[o + 2]]
}

// ---------- k-DOP ----------

/// The 13 directions of a 26-DOP: 3 axes, 6 edge diagonals, 4 corner diagonals; each gives two planes.
const KDOP_DIRS: [V3; 13] = [
    [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0],
    [1.0, 1.0, 0.0], [1.0, -1.0, 0.0], [1.0, 0.0, 1.0], [1.0, 0.0, -1.0], [0.0, 1.0, 1.0], [0.0, 1.0, -1.0],
    [1.0, 1.0, 1.0], [1.0, 1.0, -1.0], [1.0, -1.0, 1.0], [-1.0, 1.0, 1.0],
];

/// Clip a convex polytope (outward, counter-clockwise faces) by the half space n.p <= d.
fn clip_polytope(faces: &[Vec<V3>], n: &V3, d: f64) -> Vec<Vec<V3>> {
    let eps = 1e-9 * max(1.0, d.abs());
    let mut out: Vec<Vec<V3>> = Vec::new();
    let mut cap: Vec<V3> = Vec::new();
    for poly in faces {
        let mut res: Vec<V3> = Vec::new();
        for i in 0..poly.len() {
            let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
            let (da, db) = (dot(n, &a) - d, dot(n, &b) - d);
            if da <= eps {
                res.push(a);
            }
            if (da <= eps) != (db <= eps) {
                let t = da / (da - db);
                let p = add(&a, &scale(&sub(&b, &a), t));
                res.push(p);
                cap.push(p);
            }
        }
        if res.len() >= 3 {
            out.push(res);
        }
    }
    if cap.len() >= 3 {
        let sum = cap.iter().fold([0.0; 3], |s, p| add(&s, p));
        let c = scale(&sum, 1.0 / cap.len() as f64);
        let nn = scale(n, 1.0 / len(n));
        let reference: V3 = if nn[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
        let u = cross(&nn, &reference);
        let ul = len(&u);
        let uu = scale(&u, 1.0 / ul);
        let vv = cross(&nn, &uu);
        let mut pts: Vec<(V3, f64)> =
            cap.iter().map(|p| (*p, dot(&sub(p, &c), &vv).atan2(dot(&sub(p, &c), &uu)))).collect();
        pts.sort_by(|x, y| x.1.partial_cmp(&y.1).unwrap_or(std::cmp::Ordering::Equal));
        let mut ring: Vec<V3> = Vec::new();
        for (p, _) in pts {
            if ring.is_empty() || len(&sub(&p, ring.last().unwrap())) > 1e-9 {
                ring.push(p);
            }
        }
        if ring.len() >= 3 {
            out.push(ring);
        }
    }
    out
}

fn polytope_volume(faces: &[Vec<V3>]) -> f64 {
    let mut v = 0.0;
    for f in faces {
        for i in 1..f.len().saturating_sub(1) {
            v += dot(&f[0], &cross(&f[i], &f[i + 1]));
        }
    }
    (v / 6.0).abs()
}

fn polytope_vertices(faces: &[Vec<V3>]) -> usize {
    let mut seen: HashSet<[i64; 3]> = HashSet::new();
    for f in faces {
        for p in f {
            seen.insert([js_round(p[0] * 1e5) as i64, js_round(p[1] * 1e5) as i64, js_round(p[2] * 1e5) as i64]);
        }
    }
    seen.len()
}

/// The 26-DOP of a set of points: its volume and vertex count.
pub fn kdop_hull(points: &[f64]) -> (f64, usize) {
    let n = points.len() / 3;
    if n == 0 {
        return (0.0, 0);
    }
    let mut lo = [f64::INFINITY; 13];
    let mut hi = [f64::NEG_INFINITY; 13];
    for i in 0..n {
        let p: V3 = [points[i * 3], points[i * 3 + 1], points[i * 3 + 2]];
        for (k, d) in KDOP_DIRS.iter().enumerate() {
            let s = dot(d, &p);
            if s < lo[k] {
                lo[k] = s;
            }
            if s > hi[k] {
                hi[k] = s;
            }
        }
    }
    let (x0, y0, z0, x1, y1, z1) = (lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]);
    if x1 - x0 <= 0.0 || y1 - y0 <= 0.0 || z1 - z0 <= 0.0 {
        return (0.0, if n < 4 { n } else { 4 });
    }
    let mut faces: Vec<Vec<V3>> = vec![
        vec![[x0, y0, z0], [x0, y0, z1], [x0, y1, z1], [x0, y1, z0]],
        vec![[x1, y0, z0], [x1, y1, z0], [x1, y1, z1], [x1, y0, z1]],
        vec![[x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1]],
        vec![[x0, y1, z0], [x0, y1, z1], [x1, y1, z1], [x1, y1, z0]],
        vec![[x0, y0, z0], [x0, y1, z0], [x1, y1, z0], [x1, y0, z0]],
        vec![[x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1]],
    ];
    for k in 3..13 {
        let d = KDOP_DIRS[k];
        faces = clip_polytope(&faces, &d, hi[k]);
        faces = clip_polytope(&faces, &scale(&d, -1.0), -lo[k]);
    }
    (polytope_volume(&faces), polytope_vertices(&faces))
}

// ---------- grid ----------

fn tri_plane_box_overlap(s: &CollShape, t: usize, centre: &V3, cell: &V3) -> bool {
    let (a, b, c) = (corner(s, t, 0), corner(s, t, 1), corner(s, t, 2));
    let n = cross(&sub(&b, &a), &sub(&c, &a));
    let d = dot(&n, &a);
    let r = 0.5 * (n[0].abs() * cell[0] + n[1].abs() * cell[1] + n[2].abs() * cell[2]);
    (dot(&n, centre) - d).abs() <= r + len(&n) * 1e-4 * (cell[0] + cell[1] + cell[2])
}

fn build_grid(s: &CollShape) -> Option<CollGrid> {
    let ext = sub(&s.max, &s.min);
    let max_ext = max(max(ext[0], ext[1]), ext[2]);
    let mut origin: V3 = [0.0; 3];
    let mut size: V3 = [0.0; 3];
    let mut active = [false; 3];
    let (mut prod, mut k) = (1.0, 0);
    for i in 0..3 {
        let pad = ext[i] * 1e-4 + 1e-3;
        origin[i] = s.min[i] - pad;
        size[i] = ext[i] + 2.0 * pad;
        if ext[i] > 0.001 * max_ext {
            active[i] = true;
            prod *= size[i];
            k += 1;
        }
    }
    let cell_len = if k == 0 { 1.0 } else { (prod / max(1.0, 2.0 * s.count as f64)).powf(1.0 / k as f64) };
    let mut dims = [1usize; 3];
    for i in 0..3 {
        if active[i] {
            dims[i] = max(1.0, min(MAX_DIM as f64, (size[i] / cell_len).ceil())) as usize;
        }
    }
    while dims[0] * dims[1] * dims[2] > MAX_CELLS {
        let j = if dims[0] >= dims[1] && dims[0] >= dims[2] {
            0
        } else if dims[1] >= dims[2] {
            1
        } else {
            2
        };
        dims[j] = 1.max((dims[j] * 3) / 4);
    }
    let mut cell: V3 = [0.0; 3];
    for i in 0..3 {
        cell[i] = max(0.001, size[i] / dims[i] as f64);
    }
    let n_cell = dims[0] * dims[1] * dims[2];
    if !(1..=MAX_CELLS).contains(&n_cell) {
        return None;
    }
    let mut counts = vec![0i32; n_cell + 1];
    let mut lists: Vec<Vec<usize>> = Vec::with_capacity(s.count);
    let (mut visits, mut total) = (0usize, 0usize);
    for t in 0..s.count {
        let mut lo: V3 = [f64::INFINITY; 3];
        let mut hi: V3 = [f64::NEG_INFINITY; 3];
        for c in 0..3 {
            let p = corner(s, t, c);
            for i in 0..3 {
                if p[i] < lo[i] {
                    lo[i] = p[i];
                }
                if p[i] > hi[i] {
                    hi[i] = p[i];
                }
            }
        }
        let mut r0 = [0i64; 3];
        let mut r1 = [0i64; 3];
        for i in 0..3 {
            let g = cell[i] * 1e-4;
            let top = dims[i] as f64 - 1.0;
            r0[i] = max(0.0, min(top, ((lo[i] - g - origin[i]) / cell[i]).floor())) as i64;
            r1[i] = max(0.0, min(top, ((hi[i] + g - origin[i]) / cell[i]).floor())) as i64;
        }
        let mut mine: Vec<usize> = Vec::new();
        for z in r0[2]..=r1[2] {
            for y in r0[1]..=r1[1] {
                for x in r0[0]..=r1[0] {
                    visits += 1;
                    if visits > MAX_VISITS {
                        return None;
                    }
                    let centre: V3 = [
                        origin[0] + (x as f64 + 0.5) * cell[0],
                        origin[1] + (y as f64 + 0.5) * cell[1],
                        origin[2] + (z as f64 + 0.5) * cell[2],
                    ];
                    if tri_plane_box_overlap(s, t, &centre, &cell) {
                        mine.push(x as usize + dims[0] * (y as usize + dims[1] * z as usize));
                    }
                }
            }
        }
        total += mine.len();
        if total > MAX_ITEMS {
            return None;
        }
        for &c in &mine {
            counts[c + 1] += 1;
        }
        lists.push(mine);
    }
    for c in 0..n_cell {
        counts[c + 1] += counts[c];
    }
    let mut items = vec![0i32; total];
    let mut fill: Vec<i32> = counts[..n_cell].to_vec();
    for (t, mine) in lists.iter().enumerate() {
        for &c in mine {
            items[fill[c] as usize] = t as i32;
            fill[c] += 1;
        }
    }
    Some(CollGrid { origin, cell, dims, start: counts, items })
}

/// A shape from a soup (nine numbers per triangle, box frame).
pub fn build_coll_shape<T: Copy + Into<f64>>(positions: &[T], surface_types: Option<Vec<i16>>) -> CollShape {
    let count = positions.len() / 9;
    let tris: Vec<f64> = positions[..count * 9].iter().map(|&v| v.into()).collect();
    let mut mn: V3 = [f64::INFINITY; 3];
    let mut mx: V3 = [f64::NEG_INFINITY; 3];
    for i in 0..count * 3 {
        for k in 0..3 {
            let v = tris[i * 3 + k];
            if v < mn[k] {
                mn[k] = v;
            }
            if v > mx[k] {
                mx[k] = v;
            }
        }
    }
    let (hull_volume, hull_vertices) = kdop_hull(&tris);
    let mut shape = CollShape {
        tris,
        count,
        min: mn,
        max: mx,
        degenerate: count == 0 || hull_vertices <= 3 || hull_volume < 1e-4,
        hull_volume,
        hull_vertices,
        grid: None,
        surface_types,
        corners: OnceLock::new(),
        kf: None,
    };
    if !shape.degenerate {
        shape.grid = build_grid(&shape);
    }
    shape
}

/// Whether CP4 would collide with this shape by its triangles (11.2).
pub fn shape_usable(s: Option<&CollShape>) -> bool {
    s.is_some_and(|s| !s.degenerate && s.grid.is_some() && s.count > 0)
}

// ---------- queries ----------

/// The nearest triangle a ray meets within `max_len` (11.2): `dir` a unit vector, box frame. Ties go to the lower
/// triangle index. None for none.
///
/// The segment is clipped to the grid's box (slab method; a component under 1e-20 is parallel) and the cells it
/// crosses are visited in order; each triangle listed in them is tried (Moller-Trumbore, double-sided, det eps 1e-8).
pub fn ray_query(s: &CollShape, origin: &V3, dir: &V3, max_len: f64) -> Option<RayHit> {
    let g = s.grid.as_ref()?;
    if !(max_len >= 0.0) {
        return None;
    }
    let (g_origin, g_cell, dims) = (&g.origin, &g.cell, &g.dims);
    let (mut t0, mut t1) = (0.0f64, max_len);
    for i in 0..3 {
        let lo = g_origin[i];
        let hi = lo + g_cell[i] * dims[i] as f64;
        if dir[i].abs() < 1e-20 {
            if origin[i] < lo || origin[i] > hi {
                return None;
            }
        } else {
            let mut a = (lo - origin[i]) / dir[i];
            let mut b = (hi - origin[i]) / dir[i];
            if a > b {
                std::mem::swap(&mut a, &mut b);
            }
            if a > t0 {
                t0 = a;
            }
            if b < t1 {
                t1 = b;
            }
            if t0 > t1 {
                return None;
            }
        }
    }
    let mut walk_idx = [0i64; 3];
    let mut walk_step = [0i64; 3];
    let mut walk_max = [0.0f64; 3];
    let mut walk_delta = [0.0f64; 3];
    for i in 0..3 {
        let p = origin[i] + dir[i] * t0;
        walk_idx[i] = max(0.0, min(dims[i] as f64 - 1.0, ((p - g_origin[i]) / g_cell[i]).floor())) as i64;
        if dir[i].abs() < 1e-20 {
            walk_step[i] = 0;
            walk_max[i] = f64::INFINITY;
            walk_delta[i] = f64::INFINITY;
            continue;
        }
        walk_step[i] = if dir[i] > 0.0 { 1 } else { -1 };
        let edge = g_origin[i] + (walk_idx[i] + if walk_step[i] > 0 { 1 } else { 0 }) as f64 * g_cell[i];
        walk_max[i] = (edge - origin[i]) / dir[i];
        walk_delta[i] = g_cell[i] / dir[i].abs();
    }
    let tris = shape_tris(s);
    let (ox, oy, oz, dx, dy, dz) = (origin[0], origin[1], origin[2], dir[0], dir[1], dir[2]);
    let mut best: Option<usize> = None;
    let mut best_t = f64::INFINITY;
    let guard = dims[0] + dims[1] + dims[2] + 3;
    for _ in 0..guard {
        let c = walk_idx[0] as usize + dims[0] * (walk_idx[1] as usize + dims[1] * walk_idx[2] as usize);
        for i in g.start[c]..g.start[c + 1] {
            let t = g.items[i as usize] as usize;
            let o = t * 9;
            let (ax, ay, az) = (tris[o], tris[o + 1], tris[o + 2]);
            let (e1x, e1y, e1z) = (tris[o + 3] - ax, tris[o + 4] - ay, tris[o + 5] - az);
            let (e2x, e2y, e2z) = (tris[o + 6] - ax, tris[o + 7] - ay, tris[o + 8] - az);
            let (px, py, pz) = (dy * e2z - dz * e2y, dz * e2x - dx * e2z, dx * e2y - dy * e2x);
            let det = e1x * px + e1y * py + e1z * pz;
            if det.abs() < 1e-8 {
                continue;
            }
            let inv = 1.0 / det;
            let (tx, ty, tz) = (ox - ax, oy - ay, oz - az);
            let u = (tx * px + ty * py + tz * pz) * inv;
            if u < 0.0 || u > 1.0 {
                continue;
            }
            let (qx, qy, qz) = (ty * e1z - tz * e1y, tz * e1x - tx * e1z, tx * e1y - ty * e1x);
            let v = (dx * qx + dy * qy + dz * qz) * inv;
            if v < 0.0 || u + v > 1.0 {
                continue;
            }
            let h = (e2x * qx + e2y * qy + e2z * qz) * inv;
            if h < 0.0 || h > max_len {
                continue;
            }
            if h < best_t || (h == best_t && best.is_some_and(|b| t < b)) {
                best_t = h;
                best = Some(t);
            }
        }
        let j = if walk_max[0] <= walk_max[1] && walk_max[0] <= walk_max[2] {
            0
        } else if walk_max[1] <= walk_max[2] {
            1
        } else {
            2
        };
        if walk_max[j] > t1 {
            break;
        }
        walk_idx[j] += walk_step[j];
        if walk_idx[j] < 0 || walk_idx[j] >= dims[j] as i64 {
            break;
        }
        walk_max[j] += walk_delta[j];
    }
    let best = best?;
    let a = corner_in(&tris, best, 0);
    let mut n = cross(&sub(&corner_in(&tris, best, 1), &a), &sub(&corner_in(&tris, best, 2), &a));
    let l = len(&n);
    n = if l == 0.0 { [0.0, 1.0, 0.0] } else { scale(&n, 1.0 / l) };
    if dot(&n, dir) > 0.0 {
        n = scale(&n, -1.0);
    }
    Some(RayHit { t: best_t, normal: n, point: add(origin, &scale(dir, best_t)), tri: best })
}

/// The closest point on triangle abc to p (Ericson, Real-Time Collision Detection 5.1.5).
pub fn closest_on_triangle(p: &V3, a: &V3, b: &V3, c: &V3) -> V3 {
    let (ab, ac, ap) = (sub(b, a), sub(c, a), sub(p, a));
    let (d1, d2) = (dot(&ab, &ap), dot(&ac, &ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return *a;
    }
    let bp = sub(p, b);
    let (d3, d4) = (dot(&ab, &bp), dot(&ac, &bp));
    if d3 >= 0.0 && d4 <= d3 {
        return *b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return add(a, &scale(&ab, d1 / (d1 - d3)));
    }
    let cp = sub(p, c);
    let (d5, d6) = (dot(&ab, &cp), dot(&ac, &cp));
    if d6 >= 0.0 && d5 <= d6 {
        return *c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return add(a, &scale(&ac, d2 / (d2 - d6)));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0 {
        return add(b, &scale(&sub(c, b), (d4 - d3) / (d4 - d3 + (d5 - d6))));
    }
    let den = 1.0 / (va + vb + vc);
    add(a, &add(&scale(&ab, vb * den), &scale(&ac, vc * den)))
}

/// The closest points of segments p1q1 and p2q2 (Ericson 5.1.9).
fn closest_seg_seg(p1: &V3, q1: &V3, p2: &V3, q2: &V3) -> (V3, V3) {
    let (d1, d2, r) = (sub(q1, p1), sub(q2, p2), sub(p1, p2));
    let (a, e, f) = (dot(&d1, &d1), dot(&d2, &d2), dot(&d2, &r));
    let (s, t);
    if a <= 1e-12 && e <= 1e-12 {
        return (*p1, *p2);
    }
    if a <= 1e-12 {
        s = 0.0;
        t = max(0.0, min(1.0, f / e));
    } else {
        let c = dot(&d1, &r);
        if e <= 1e-12 {
            t = 0.0;
            s = max(0.0, min(1.0, -c / a));
        } else {
            let b = dot(&d1, &d2);
            let den = a * e - b * b;
            let s0 = if den != 0.0 { max(0.0, min(1.0, (b * f - c * e) / den)) } else { 0.0 };
            let t0 = (b * s0 + f) / e;
            if t0 < 0.0 {
                t = 0.0;
                s = max(0.0, min(1.0, -c / a));
            } else if t0 > 1.0 {
                t = 1.0;
                s = max(0.0, min(1.0, (b - c) / a));
            } else {
                t = t0;
                s = s0;
            }
        }
    }
    (add(p1, &scale(&d1, s)), add(p2, &scale(&d2, t)))
}

/// The closest points of segment pq and triangle abc: (on the segment, on the triangle).
fn closest_seg_tri(p: &V3, q: &V3, a: &V3, b: &V3, c: &V3) -> (V3, V3) {
    // Crossing the triangle: distance 0.
    let d = sub(q, p);
    let (e1, e2) = (sub(b, a), sub(c, a));
    let h = cross(&d, &e2);
    let det = dot(&e1, &h);
    if det.abs() > 1e-12 {
        let sv = sub(p, a);
        let u = dot(&sv, &h) / det;
        let qq = cross(&sv, &e1);
        let v = dot(&d, &qq) / det;
        let t = dot(&e2, &qq) / det;
        if u >= 0.0 && v >= 0.0 && u + v <= 1.0 && t >= 0.0 && t <= 1.0 {
            let x = add(p, &scale(&d, t));
            return (x, x);
        }
    }
    let mut best = (*p, closest_on_triangle(p, a, b, c));
    let mut bd = len(&sub(&best.0, &best.1));
    let mut consider = |pair: (V3, V3)| {
        let dd = len(&sub(&pair.0, &pair.1));
        if dd < bd {
            bd = dd;
            best = pair;
        }
    };
    consider((*q, closest_on_triangle(q, a, b, c)));
    consider(closest_seg_seg(p, q, a, b));
    consider(closest_seg_seg(p, q, b, c));
    consider(closest_seg_seg(p, q, c, a));
    best
}

/// A small polygon on the stack: a triangle clipped by two planes has at most 5 corners.
#[derive(Clone, Copy)]
struct Poly {
    v: [V3; 8],
    n: usize,
}

impl Poly {
    fn push(&mut self, p: V3) {
        if self.n < 8 {
            self.v[self.n] = p;
        }
        self.n += 1;
    }
}

/// Clip a polygon to |(v - c).axis| <= h.
fn clip_slab(poly: Poly, c: &V3, axis: &V3, h: f64) -> Poly {
    let mut out = poly;
    for sign in [1.0, -1.0] {
        let mut res = Poly { v: [[0.0; 3]; 8], n: 0 };
        let n = out.n.min(8);
        for i in 0..n {
            let (a, b) = (out.v[i], out.v[(i + 1) % n]);
            let da = sign * dot(&sub(&a, c), axis) - h;
            let db = sign * dot(&sub(&b, c), axis) - h;
            if da <= 0.0 {
                res.push(a);
            }
            if (da <= 0.0) != (db <= 0.0) {
                res.push(add(&a, &scale(&sub(&b, &a), da / (da - db))));
            }
        }
        out = res;
        if out.n < 3 {
            return out;
        }
    }
    out
}

/// The deepest triangle inside a tire cylinder (11.3): centre `c`, unit `axis`, radius `r`, half width `half_w`,
/// extra reach `slack`; with `tread_clip` the cylinder is cut at its sidewalls, otherwise a capsule. Box frame. Ties
/// go to the lower triangle index.
pub fn cylinder_query(
    s: &CollShape, c: &V3, axis: &V3, r: f64, half_w: f64, slack: f64, tread_clip: bool,
) -> Option<CylinderHit> {
    let g = s.grid.as_ref()?;
    let reach = r + half_w + slack;
    let mut r0 = [0i64; 3];
    let mut r1 = [0i64; 3];
    for i in 0..3 {
        let a = ((c[i] - reach - g.origin[i]) / g.cell[i]).floor();
        let b = ((c[i] + reach - g.origin[i]) / g.cell[i]).floor();
        if b < 0.0 || a >= g.dims[i] as f64 {
            return None;
        }
        r0[i] = max(0.0, a) as i64;
        r1[i] = min(g.dims[i] as f64 - 1.0, b) as i64;
    }
    let p = sub(c, &scale(axis, half_w));
    let q = add(c, &scale(axis, half_w));
    let tris = shape_tris(s);
    let mut best: Option<CylinderHit> = None;
    for z in r0[2]..=r1[2] {
        for y in r0[1]..=r1[1] {
            for x in r0[0]..=r1[0] {
                let cell = x as usize + g.dims[0] * (y as usize + g.dims[1] * z as usize);
                for i in g.start[cell]..g.start[cell + 1] {
                    let t = g.items[i as usize] as usize;
                    let (a, b, cc) = (corner_in(&tris, t, 0), corner_in(&tris, t, 1), corner_in(&tris, t, 2));
                    let mut tri = Poly { v: [[0.0; 3]; 8], n: 3 };
                    tri.v[0] = a;
                    tri.v[1] = b;
                    tri.v[2] = cc;
                    let poly = if tread_clip { clip_slab(tri, c, axis, half_w) } else { tri };
                    if poly.n < 3 {
                        continue;
                    }
                    let mut best_pair: Option<(V3, V3)> = None;
                    let mut bd = f64::INFINITY;
                    for k in 1..poly.n.min(8) - 1 {
                        let pair = closest_seg_tri(&p, &q, &poly.v[0], &poly.v[k], &poly.v[k + 1]);
                        let dd = len(&sub(&pair.0, &pair.1));
                        if dd < bd {
                            bd = dd;
                            best_pair = Some(pair);
                        }
                    }
                    let Some(pair) = best_pair else { continue };
                    if !(bd < r + slack) {
                        continue;
                    }
                    let pen = r - bd;
                    if let Some(bh) = &best {
                        if pen < bh.penetration || (pen == bh.penetration && t > bh.tri) {
                            continue;
                        }
                    }
                    let mut n = cross(&sub(&b, &a), &sub(&cc, &a));
                    let l = len(&n);
                    n = if l == 0.0 { [0.0, 1.0, 0.0] } else { scale(&n, 1.0 / l) };
                    if dot(&n, &sub(&pair.0, &pair.1)) < 0.0 {
                        n = scale(&n, -1.0);
                    }
                    best = Some(CylinderHit { penetration: pen, point: pair.1, normal: n, tri: t });
                }
            }
        }
    }
    best
}

/// The distance from a point to the nearest triangle (box frame).
pub fn point_distance(s: &CollShape, p: &V3) -> f64 {
    let mut best = f64::INFINITY;
    let tris = shape_tris(s);
    for t in 0..s.count {
        let d = len(&sub(p, &closest_on_triangle(p, &corner_in(&tris, t, 0), &corner_in(&tris, t, 1), &corner_in(&tris, t, 2))));
        if d < best {
            best = d;
        }
    }
    best
}

/// A shape's triangle normal (unit), box frame.
pub fn triangle_normal(s: &CollShape, t: usize) -> V3 {
    let tris = shape_tris(s);
    let a = corner_in(&tris, t, 0);
    let n = cross(&sub(&corner_in(&tris, t, 1), &a), &sub(&corner_in(&tris, t, 2), &a));
    let l = len(&n);
    if l == 0.0 { [0.0, 1.0, 0.0] } else { scale(&n, 1.0 / l) }
}
