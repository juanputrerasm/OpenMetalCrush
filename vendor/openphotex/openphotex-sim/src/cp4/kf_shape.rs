//! Port of `src/sim/cp4/kf-shape.ts`: Community Patch 4 beta 0.54 hotfix 2's keyframed collision shapes (OpenMTM2
//! docs/CP4_EXE_ANALYSIS.md 20; its author published no source code, this is our reading of the binary).
//!
//! An animated model collides by its triangles where its key frames put them: one shape a model, posed once a tick on
//! the race clock (CP4's Catmull-Rom blend of four frames with 16.16 weights), with one grid over every pose. The
//! queries of cp4/coll_shape.rs read the current pose (`shape_tris`); this module adds the surface's velocity, the
//! swept and inside tests, and the entry trackers that keep a probe that went into a closed part on the face it came
//! in by.
//!
//! The TS poses the shape object in place, and every box of the model reads it. Here the shape is shared the same way
//! (`Arc<CollShape>`), and its pose sits behind a lock inside it (`KfShape::posed`): only the session's pose writes it.

use crate::cp4::coll_shape::{CollGrid, CollShape};
use crate::mtm2::math::hypot3;
use std::collections::HashMap;
use std::sync::{OnceLock, RwLock, RwLockReadGuard};

pub type V3 = [f64; 3];

/// One 40 ms tick on CP4's 16.16 clock (0xa3d).
pub const KF_TICK: f64 = 2621.0;
/// The tick the surface velocity divides by, seconds (CP4 0x1409a9dac).
const KF_DT: f64 = 0.04;
/// A vertex's swept range is widened by this, or this share of the range when more, ft (0x140991a90).
const KF_PAD: f64 = 0.25;
/// Frames an ANIMATED_BIN record (type 0x20) holds (0x140055fa0).
pub const KF_MAX_FRAMES: usize = 16;

fn sub(a: &V3, b: &V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: &V3, b: &V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: &V3, b: &V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn corner(t: &[f64], tri: usize, k: usize) -> V3 {
    let o = tri * 9 + k * 3;
    [t[o], t[o + 1], t[o + 2]]
}

/// The pose at a clock: the four frames and their 16.16 weights.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KeyframePose {
    pub counter: f64,
    pub frames: [usize; 4],
    pub weights: [i32; 4],
}

const REST_POSE: KeyframePose = KeyframePose { counter: 0.0, frames: [0, 0, 0, 0], weights: [0, 0x10000, 0, 0] };

/// What a pose changes: the triangles now and a tick before, the pose, the clock it was posed at (None before the
/// first) and the pose count (`generation`).
#[derive(Debug, Clone)]
pub struct KfPosed {
    pub tris: Vec<f64>,
    pub prev_tris: Vec<f64>,
    pub pose: KeyframePose,
    pub clock: Option<f64>,
    pub generation: i64,
}

/// A keyframed shape's frames and parts (the TS shape's keyframed fields), and its pose.
#[derive(Debug)]
pub struct KfShape {
    /// Each frame's nine numbers a triangle, single precision as the TS's Float32Arrays.
    pub frames: Vec<Vec<f32>>,
    /// The time one frame lasts, 16.16 s.
    pub frame_ticks: f64,
    /// Each triangle's box over every frame, padded (three numbers a triangle).
    pub tri_min: Vec<f64>,
    pub tri_max: Vec<f64>,
    /// Each triangle's part, the part count, which parts are closed, and the caps of the parts closed by capping
    /// (corner references `tri * 3 + k`, three a cap) with their parts.
    pub parts: Vec<i32>,
    pub part_count: usize,
    pub part_closed: Vec<u8>,
    pub caps: Vec<i32>,
    pub cap_parts: Vec<i32>,
    pub posed: RwLock<KfPosed>,
}

impl KfShape {
    /// The pose of this tick, to read.
    pub fn posed(&self) -> RwLockReadGuard<'_, KfPosed> {
        self.posed.read().unwrap_or_else(|e| e.into_inner())
    }
}

fn kf(s: &CollShape) -> &KfShape {
    s.kf.as_ref().expect("a keyframed shape")
}

// ---------- the pose ----------

/// The frames and 16.16 weights at `clock` (16.16 s) for `frame_count` frames of `frame_ticks` each (CP4
/// 0x140056690): the frame index and the fraction in 16 bits, the Catmull-Rom cubic in single precision, each weight
/// truncated.
pub fn keyframe_pose(clock: f64, frame_count: usize, frame_ticks: f64) -> KeyframePose {
    if frame_count < 1 || !(frame_ticks > 0.0) {
        return REST_POSE;
    }
    let span = frame_count as f64 * frame_ticks;
    let counter = ((clock.trunc() % span) + span) % span;
    let q = (0x7fff as f64).min((counter / frame_ticks).floor()) as i64;
    let frac = ((((counter % frame_ticks) * 65536.0) / frame_ticks).floor() as i64) & 0xffff;
    let t = (frac as f64 * 1.52587890625e-5) as f32;
    let (t2, th) = (t * t, t * 0.5);
    let t3 = t2 * t;
    let (t3a, t3h, t2b) = (t3 * 1.5, t3 * 0.5, t2 * 2.5);
    let w = |x: f32| (x as f64 * 65536.0).trunc() as i32;
    let weights = [w((t2 - t3h) - th), w((t3a - t2b) + 1.0), w(((t2 + t2) - t3a) + th), w(t3h - t2 * 0.5)];
    let n = frame_count as i64;
    let i2 = if q + 1 < n { q + 2 } else { 1 };
    let frames = [
        if q > 0 { q - 1 } else { n - 1 },
        q,
        if q + 1 < n { q + 1 } else { 0 },
        if i2 < n { i2 } else { 0 },
    ];
    KeyframePose { counter, frames: frames.map(|f| f as usize), weights }
}

/// Write the pose's triangles into `out`.
fn blend(frames: &[Vec<f32>], pose: &KeyframePose, out: &mut [f64]) {
    let [a, b, c, d] = pose.frames.map(|k| &frames[k]);
    let [wa, wb, wc, wd] = pose.weights.map(|x| x as f64 / 65536.0);
    for i in 0..out.len() {
        out[i] = a[i] as f64 * wa + b[i] as f64 * wb + c[i] as f64 * wc + d[i] as f64 * wd;
    }
}

/// Pose the shape at `clock` (16.16 s) for this tick (CP4 0x1401e4f80): the triangles now become the previous ones,
/// the new ones are the spline's. When the clock did not move on by exactly one tick (the first pose, a restart) the
/// previous triangles are made the new ones too, so a jump carries no surface velocity (0x1401e4ef0).
pub fn pose_keyframed_shape(shape: &CollShape, clock: f64) {
    let k = kf(shape);
    let mut guard = k.posed.write().unwrap_or_else(|e| e.into_inner());
    let st = &mut *guard;
    let continuous = st.clock.is_some_and(|c| clock == c + KF_TICK);
    st.prev_tris.copy_from_slice(&st.tris);
    st.pose = keyframe_pose(clock, k.frames.len(), k.frame_ticks);
    blend(&k.frames, &st.pose, &mut st.tris);
    st.generation += 1;
    if !continuous {
        st.prev_tris.copy_from_slice(&st.tris);
        st.generation += 1;
    }
    st.clock = Some(clock);
}

// ---------- the build ----------

/// The grid over the triangles' swept boxes: 11.2's sizing, a triangle in every cell its swept box reaches.
fn swept_grid(min: &V3, max: &V3, count: usize, tri_min: &[f64], tri_max: &[f64]) -> Option<CollGrid> {
    const MAX_DIM: usize = 96;
    const MAX_CELLS: usize = 32768;
    const MAX_ITEMS: usize = 262144;
    let ext = sub(max, min);
    let max_ext = ext[0].max(ext[1]).max(ext[2]);
    let (mut origin, mut size) = ([0.0; 3], [0.0; 3]);
    let mut active = [false; 3];
    let (mut prod, mut k) = (1.0, 0);
    for i in 0..3 {
        let pad = ext[i] * 1e-4 + 1e-3;
        origin[i] = min[i] - pad;
        size[i] = ext[i] + 2.0 * pad;
        if ext[i] > 0.001 * max_ext {
            active[i] = true;
            prod *= size[i];
            k += 1;
        }
    }
    let cell_len = if k == 0 { 1.0 } else { (prod / 1f64.max(2.0 * count as f64)).powf(1.0 / k as f64) };
    let mut dims = [1usize; 3];
    for i in 0..3 {
        if active[i] {
            dims[i] = 1f64.max((MAX_DIM as f64).min((size[i] / cell_len).ceil())) as usize;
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
    let mut cell = [0.0; 3];
    for i in 0..3 {
        cell[i] = 0.001f64.max(size[i] / dims[i] as f64);
    }
    let n_cell = dims[0] * dims[1] * dims[2];
    let mut counts = vec![0i32; n_cell + 1];
    let mut lists: Vec<Vec<usize>> = Vec::with_capacity(count);
    let mut total = 0usize;
    for t in 0..count {
        let (mut r0, mut r1) = ([0usize; 3], [0usize; 3]);
        for i in 0..3 {
            let top = dims[i] as f64 - 1.0;
            r0[i] = 0f64.max(top.min(((tri_min[t * 3 + i] - origin[i]) / cell[i]).floor())) as usize;
            r1[i] = 0f64.max(top.min(((tri_max[t * 3 + i] - origin[i]) / cell[i]).floor())) as usize;
        }
        let mut mine = Vec::new();
        for z in r0[2]..=r1[2] {
            for y in r0[1]..=r1[1] {
                for x in r0[0]..=r1[0] {
                    mine.push(x + dims[0] * (y + dims[1] * z));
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

/// A corner's position key: its three single-precision values, -0 as 0 (the TS keys by their text).
type PosKey = [u32; 3];

fn pos_key(t: &[f32], o: usize) -> PosKey {
    [(t[o] + 0.0).to_bits(), (t[o + 1] + 0.0).to_bits(), (t[o + 2] + 0.0).to_bits()]
}

/// A map that keeps its keys in insertion order, as a JavaScript Map.
struct Ordered<K, V> {
    index: HashMap<K, usize>,
    entries: Vec<(K, V)>,
}

impl<K: std::hash::Hash + Eq + Copy, V> Ordered<K, V> {
    fn new() -> Self {
        Ordered { index: HashMap::new(), entries: Vec::new() }
    }
    fn get_mut(&mut self, k: &K) -> Option<&mut V> {
        self.index.get(k).map(|&i| &mut self.entries[i].1)
    }
    fn get(&self, k: &K) -> Option<&V> {
        self.index.get(k).map(|&i| &self.entries[i].1)
    }
    fn get_or_insert_with(&mut self, k: K, f: impl FnOnce() -> V) -> &mut V {
        let i = match self.index.get(&k) {
            Some(&i) => i,
            None => {
                self.entries.push((k, f()));
                self.index.insert(k, self.entries.len() - 1);
                self.entries.len() - 1
            }
        };
        &mut self.entries[i].1
    }
    fn set(&mut self, k: K, v: V) {
        match self.index.get(&k) {
            Some(&i) => self.entries[i].1 = v,
            None => {
                self.entries.push((k, v));
                self.index.insert(k, self.entries.len() - 1);
            }
        }
    }
}

struct Edge {
    count: u32,
    a: PosKey,
    b: PosKey,
    ref_a: i32,
    ref_b: i32,
}

/// The parts (CP4 0x1401de8f0): triangles that share a corner position exactly (frame 0) are one part, numbered in the
/// order of their first triangle. A part is closed when its edges pair up, or when its open edges form simple loops,
/// which are capped by a fan from each loop's first corner (a simplification of CP4's capping walk, 20.2).
fn build_parts(f0: &[f32], n: usize) -> (Vec<i32>, usize, Vec<u8>, Vec<i32>, Vec<i32>) {
    let mut root: Vec<usize> = (0..n).collect();
    fn find(root: &mut [usize], mut i: usize) -> usize {
        while root[i] != i {
            root[i] = root[root[i]];
            i = root[i];
        }
        i
    }
    let mut first_at: HashMap<PosKey, usize> = HashMap::new();
    for t in 0..n {
        for k in 0..3 {
            let key = pos_key(f0, t * 9 + k * 3);
            let Some(&other) = first_at.get(&key) else {
                first_at.insert(key, t);
                continue;
            };
            let (a, b) = (find(&mut root, t), find(&mut root, other));
            if a != b {
                root[a.max(b)] = a.min(b);
            }
        }
    }
    let mut id: HashMap<usize, i32> = HashMap::new();
    let mut parts = vec![0i32; n];
    for t in 0..n {
        let r = find(&mut root, t);
        let next = id.len() as i32;
        parts[t] = *id.entry(r).or_insert(next);
    }
    let part_count = id.len();
    let mut part_closed = vec![0u8; part_count];
    let (mut caps, mut cap_parts) = (Vec::new(), Vec::new());
    'parts: for part in 0..part_count {
        // Edges by their two corner positions; exact duplicate triangles count once.
        let mut seen: std::collections::HashSet<[PosKey; 3]> = std::collections::HashSet::new();
        let mut edges: Ordered<(PosKey, PosKey), Edge> = Ordered::new();
        for t in 0..n {
            if parts[t] != part as i32 {
                continue;
            }
            let keys = [0, 1, 2].map(|k| pos_key(f0, t * 9 + k * 3));
            let mut sorted = keys;
            sorted.sort();
            if !seen.insert(sorted) {
                continue;
            }
            for k in 0..3 {
                let (a, b) = (keys[k], keys[(k + 1) % 3]);
                if a == b {
                    continue;
                }
                let key = if a < b { (a, b) } else { (b, a) };
                match edges.get_mut(&key) {
                    Some(e) => e.count += 1,
                    None => edges.set(
                        key,
                        Edge { count: 1, a, b, ref_a: (t * 3 + k) as i32, ref_b: (t * 3 + (k + 1) % 3) as i32 },
                    ),
                }
            }
        }
        if edges.entries.iter().any(|(_, e)| e.count > 2 && e.count % 2 == 1) {
            continue;
        }
        let open: Vec<&Edge> = edges.entries.iter().map(|(_, e)| e).filter(|e| e.count % 2 == 1).collect();
        if open.is_empty() {
            part_closed[part] = 1;
            continue;
        }
        // Open edges must form simple loops: every open corner on exactly two of them.
        let mut next: Ordered<PosKey, Vec<PosKey>> = Ordered::new();
        let mut ref_of: HashMap<PosKey, i32> = HashMap::new();
        for e in &open {
            next.get_or_insert_with(e.a, Vec::new).push(e.b);
            next.get_or_insert_with(e.b, Vec::new).push(e.a);
            ref_of.insert(e.a, e.ref_a);
            ref_of.insert(e.b, e.ref_b);
        }
        if next.entries.iter().any(|(_, l)| l.len() != 2) {
            continue;
        }
        let mut done: std::collections::HashSet<PosKey> = std::collections::HashSet::new();
        let mut part_caps: Vec<i32> = Vec::new();
        for (start, _) in &next.entries {
            let start = *start;
            if done.contains(&start) {
                continue;
            }
            let mut lp = vec![start];
            done.insert(start);
            let (mut prev, mut at) = (start, next.get(&start).expect("a corner")[0]);
            while at != start {
                if done.contains(&at) {
                    continue 'parts;
                }
                lp.push(at);
                done.insert(at);
                let l = next.get(&at).expect("a corner");
                let step = if l[0] == prev { l[1] } else { l[0] };
                prev = at;
                at = step;
            }
            if lp.len() < 3 {
                continue 'parts;
            }
            for k in 1..lp.len() - 1 {
                part_caps.extend([ref_of[&lp[0]], ref_of[&lp[k]], ref_of[&lp[k + 1]]]);
            }
        }
        part_closed[part] = 1;
        for c in part_caps.chunks(3) {
            caps.extend_from_slice(c);
            cap_parts.push(part as i32);
        }
    }
    (parts, part_count, part_closed, caps, cap_parts)
}

/// A keyframed shape from its key frames (CP4 0x1401e6e30): each frame a soup with the same triangles in the same
/// order, `frame_ticks` the time one frame lasts (16.16 s). None when there are no frames or triangles, the frames
/// disagree, the frame time is not positive, frames x frame time reaches 2^31, or the grid overflows. Posed at frame 0
/// until `pose_keyframed_shape`.
pub fn build_keyframed_shape<F: AsRef<[f32]>>(frames: &[F], frame_ticks: f64) -> Option<CollShape> {
    if frames.is_empty() || !(frame_ticks > 0.0) || frames.len() as f64 * frame_ticks >= 2147483648.0 {
        return None;
    }
    let len = frames[0].as_ref().len();
    if len < 9 || len % 9 != 0 || frames.iter().any(|f| f.as_ref().len() != len) {
        return None;
    }
    let count = len / 9;
    let own: Vec<Vec<f32>> = frames.iter().map(|f| f.as_ref().to_vec()).collect();
    let mut tri_min = vec![f64::INFINITY; count * 3];
    let mut tri_max = vec![f64::NEG_INFINITY; count * 3];
    for c in 0..count * 3 {
        for a in 0..3 {
            let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
            for f in &own {
                let v = f[c * 3 + a] as f64;
                if v < lo {
                    lo = v;
                }
                if v > hi {
                    hi = v;
                }
            }
            let pad = KF_PAD.max((hi - lo) * KF_PAD);
            let t = c / 3;
            if lo - pad < tri_min[t * 3 + a] {
                tri_min[t * 3 + a] = lo - pad;
            }
            if hi + pad > tri_max[t * 3 + a] {
                tri_max[t * 3 + a] = hi + pad;
            }
        }
    }
    let (mut mn, mut mx) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for t in 0..count {
        for a in 0..3 {
            if tri_min[t * 3 + a] < mn[a] {
                mn[a] = tri_min[t * 3 + a];
            }
            if tri_max[t * 3 + a] > mx[a] {
                mx[a] = tri_max[t * 3 + a];
            }
        }
    }
    let tris: Vec<f64> = own[0].iter().map(|&v| v as f64).collect();
    let grid = swept_grid(&mn, &mx, count, &tri_min, &tri_max)?;
    let (parts, part_count, part_closed, caps, cap_parts) = build_parts(&own[0], count);
    Some(CollShape {
        tris: Vec::new(),
        count,
        min: mn,
        max: mx,
        degenerate: false,
        hull_volume: 0.0,
        hull_vertices: 0,
        grid: Some(grid),
        surface_types: None,
        corners: OnceLock::new(),
        kf: Some(KfShape {
            frames: own,
            frame_ticks,
            tri_min,
            tri_max,
            parts,
            part_count,
            part_closed,
            caps,
            cap_parts,
            posed: RwLock::new(KfPosed {
                prev_tris: tris.clone(),
                tris,
                pose: REST_POSE,
                clock: None,
                generation: 0,
            }),
        }),
    })
}

pub fn is_keyframed_shape(s: Option<&CollShape>) -> bool {
    s.is_some_and(|s| s.kf.is_some())
}

// ---------- queries ----------

/// A triangle's unit normal, or None when it is degenerate (|n| <= 1e-12, CP4 0x1401ec560).
fn unit_normal(t: &[f64], tri: usize) -> Option<V3> {
    let a = corner(t, tri, 0);
    let n = cross(&sub(&corner(t, tri, 1), &a), &sub(&corner(t, tri, 2), &a));
    let l = hypot3(n[0], n[1], n[2]);
    if l > 1e-12 { Some([n[0] / l, n[1] / l, n[2] / l]) } else { None }
}

/// The surface's velocity at `p` on triangle `tri` (CP4 0x1401e14e0), box frame, ft/s: the point's barycentric place
/// on the triangle now, and the same place on the triangle of the tick before, over 0.04 s. Zero for a degenerate
/// triangle.
pub fn keyframed_point_velocity(s: &CollShape, tri: usize, p: &V3) -> V3 {
    if tri >= s.count {
        return [0.0; 3];
    }
    let st = kf(s).posed();
    let (a, b, c) = (corner(&st.tris, tri, 0), corner(&st.tris, tri, 1), corner(&st.tris, tri, 2));
    let (e1, e2) = (sub(&b, &a), sub(&c, &a));
    let (d11, d12, d22) = (dot(&e1, &e1), dot(&e2, &e1), dot(&e2, &e2));
    let det = d22 * d11 - d12 * d12;
    if !(det > 1e-12) {
        return [0.0; 3];
    }
    let v = sub(p, &a);
    let (r1, r2) = (dot(&v, &e1), dot(&v, &e2));
    let u = (r1 * d22 - r2 * d12) / det;
    let w = (r2 * d11 - r1 * d12) / det;
    let o = 1.0 - u - w;
    let (pa, pb, pc) = (corner(&st.prev_tris, tri, 0), corner(&st.prev_tris, tri, 1), corner(&st.prev_tris, tri, 2));
    let mut out = [0.0; 3];
    for k in 0..3 {
        out[k] = ((b[k] * u + a[k] * o + c[k] * w) - (pb[k] * u + pa[k] * o + pc[k] * w)) / KF_DT;
    }
    out
}

/// A crossing found by `keyframed_sweep`: the triangle, the side the point came from (+1 or -1) and the share of the
/// way it crossed at.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KfSweepHit {
    pub tri: usize,
    pub side: f64,
    pub s: f64,
}

/// The first triangle a point moving from `p0` to `p1` goes through (collShapeSweep, CP4 0x1401e5360 and
/// 0x1401ec100): `p0` against the triangles of the tick before when `moved`, else against today's, `p1` against
/// today's; the planes' signed distances must change sign, and at that share the interpolated point must be inside the
/// interpolated triangle (barycentric >= -1e-4). Only part `part` when it is Some. The nearest wins, ties the lower
/// index.
pub fn keyframed_sweep(s: &CollShape, p0: &V3, p1: &V3, moved: bool, part: Option<i32>) -> Option<KfSweepHit> {
    let lo = [p0[0].min(p1[0]), p0[1].min(p1[1]), p0[2].min(p1[2])];
    let hi = [p0[0].max(p1[0]), p0[1].max(p1[1]), p0[2].max(p1[2])];
    for k in 0..3 {
        if hi[k] < s.min[k] || lo[k] > s.max[k] {
            return None;
        }
    }
    let k = kf(s);
    let st = k.posed();
    let before: &[f64] = if moved { &st.prev_tris } else { &st.tris };
    let now: &[f64] = &st.tris;
    let (mut best, mut best_s) = (None, 2.0);
    for t in 0..s.count {
        let mut in_box = true;
        for a in 0..3 {
            if k.tri_min[t * 3 + a] > hi[a] || k.tri_max[t * 3 + a] < lo[a] {
                in_box = false;
                break;
            }
        }
        if !in_box || part.is_some_and(|pt| k.parts[t] != pt) {
            continue;
        }
        let (Some(n0), Some(n1)) = (unit_normal(before, t), unit_normal(now, t)) else { continue };
        let d0 = dot(&sub(p0, &corner(before, t, 0)), &n0);
        let d1 = dot(&sub(p1, &corner(now, t, 0)), &n1);
        if !((d0 > 0.0 && d1 < 0.0) || (d0 < 0.0 && d1 > 0.0)) {
            continue;
        }
        let at = d0 / (d0 - d1);
        let lerp = |c: usize| {
            let (x, y) = (corner(before, t, c), corner(now, t, c));
            [x[0] + (y[0] - x[0]) * at, x[1] + (y[1] - x[1]) * at, x[2] + (y[2] - x[2]) * at]
        };
        let a = lerp(0);
        let (e1, e2) = (sub(&lerp(1), &a), sub(&lerp(2), &a));
        let q = sub(&[p0[0] + (p1[0] - p0[0]) * at, p0[1] + (p1[1] - p0[1]) * at, p0[2] + (p1[2] - p0[2]) * at], &a);
        let (d11, d12, d22) = (dot(&e1, &e1), dot(&e2, &e1), dot(&e2, &e2));
        let det = d22 * d11 - d12 * d12;
        if !(det > 1e-12) {
            continue;
        }
        let (r1, r2) = (dot(&q, &e1), dot(&q, &e2));
        let u = (r1 * d22 - r2 * d12) / det;
        let w = (r2 * d11 - r1 * d12) / det;
        if !(1.0 - u - w >= -1e-4 && u >= -1e-4 && w >= -1e-4) {
            continue;
        }
        if at < best_s {
            best_s = at;
            best = Some(KfSweepHit { tri: t, side: if d0 > 0.0 { 1.0 } else { -1.0 }, s: at });
        }
    }
    best
}

/// The three directions of the inside test, (1, 2, 3), (-3, 1, 2), (2, -3, 1) over sqrt 14 (0x1409aae18).
fn inside_rays() -> [V3; 3] {
    let r = 14f64.sqrt();
    [[1.0 / r, 2.0 / r, 3.0 / r], [-3.0 / r, 1.0 / r, 2.0 / r], [2.0 / r, -3.0 / r, 1.0 / r]]
}

/// Where a ray from `o` along `d` meets triangle abc (double-sided), within 1e5 ft, or None.
fn ray_tri(o: &V3, d: &V3, a: &V3, b: &V3, c: &V3) -> Option<f64> {
    let (e1, e2) = (sub(b, a), sub(c, a));
    let pv = cross(d, &e2);
    let det = dot(&e1, &pv);
    if det.abs() < 1e-12 {
        return None;
    }
    let tv = sub(o, a);
    let u = dot(&tv, &pv) / det;
    if u < 0.0 || u > 1.0 {
        return None;
    }
    let qv = cross(&tv, &e1);
    let v = dot(d, &qv) / det;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = dot(&e2, &qv) / det;
    if t >= 0.0 && t <= 1e5 { Some(t) } else { None }
}

/// Whether `p` is inside part `part` (CP4 0x1401e6050): three rays against the part's triangles and caps (the tick
/// before's when `before`); hits 1e-4 ft or less from the last one, or nearly parallel and at most 0.05 ft apart along
/// the normal, count once; inside when at least two of the three counts are odd.
pub fn keyframed_inside(s: &CollShape, part: i32, p: &V3, before: bool) -> bool {
    let k = kf(s);
    if !(part >= 0 && (part as usize) < k.part_count) {
        return false;
    }
    let st = k.posed();
    let t9: &[f64] = if before { &st.prev_tris } else { &st.tris };
    let mut votes = 0;
    for dir in inside_rays() {
        let mut hits: Vec<(f64, Option<V3>)> = Vec::new();
        let mut add = |a: V3, b: V3, c: V3| {
            let Some(t) = ray_tri(p, &dir, &a, &b, &c) else { return };
            let n = cross(&sub(&b, &a), &sub(&c, &a));
            let l = hypot3(n[0], n[1], n[2]);
            hits.push((t, if l > 0.0 { Some([n[0] / l, n[1] / l, n[2] / l]) } else { None }));
        };
        for t in 0..s.count {
            if k.parts[t] == part {
                add(corner(t9, t, 0), corner(t9, t, 1), corner(t9, t, 2));
            }
        }
        for c in 0..k.cap_parts.len() {
            if k.cap_parts[c] != part {
                continue;
            }
            let rf = |r: i32| corner(t9, (r / 3) as usize, (r % 3) as usize);
            add(rf(k.caps[c * 3]), rf(k.caps[c * 3 + 1]), rf(k.caps[c * 3 + 2]));
        }
        hits.sort_by(|x, y| x.0.partial_cmp(&y.0).unwrap_or(std::cmp::Ordering::Equal));
        let mut count = 0;
        for i in 0..hits.len() {
            if i > 0 {
                let (h, g) = (hits[i], hits[i - 1]);
                let gap = h.0 - g.0;
                if gap <= 1e-4 {
                    continue;
                }
                if let (Some(hn), Some(gn)) = (h.1, g.1) {
                    if dot(&hn, &gn).abs() >= 0.999 {
                        let slant = dot(&hn, &dir).abs().max(dot(&gn, &dir).abs());
                        if gap * slant <= 0.05 {
                            continue;
                        }
                    }
                }
            }
            count += 1;
        }
        if count % 2 == 1 {
            votes += 1;
        }
    }
    votes >= 2
}

/// How thick part `part` is along unit `n`: the spread of its corners (CP4 0x1401e64b0).
pub fn keyframed_part_extent(s: &CollShape, part: i32, n: &V3) -> Option<f64> {
    let k = kf(s);
    let st = k.posed();
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for t in 0..s.count {
        if k.parts[t] != part {
            continue;
        }
        for c in 0..3 {
            let d = dot(&corner(&st.tris, t, c), n);
            if d < lo {
                lo = d;
            }
            if d > hi {
                hi = d;
            }
        }
    }
    if hi >= lo { Some(hi - lo) } else { None }
}

/// An entry plane at a point: the face's normal turned to the side it was entered from, the point's foot on it and
/// how deep the point is behind it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KfEntry {
    pub normal: V3,
    pub foot: V3,
    pub depth: f64,
}

/// The entry plane of triangle `tri` from `side` (+1 or -1) at `p` (CP4 0x1401e5df0), or None.
pub fn keyframed_entry_plane(s: &CollShape, tri: i64, side: f64, p: &V3) -> Option<KfEntry> {
    if !(tri >= 0 && (tri as usize) < s.count) || (side != 1.0 && side != -1.0) {
        return None;
    }
    let st = kf(s).posed();
    let n0 = unit_normal(&st.tris, tri as usize)?;
    let n = [n0[0] * side, n0[1] * side, n0[2] * side];
    let d = dot(&sub(p, &corner(&st.tris, tri as usize, 0)), &n);
    let foot = [p[0] - n[0] * d, p[1] - n[1] * d, p[2] - n[2] * d];
    Some(KfEntry { normal: n, foot, depth: dot(&sub(&foot, p), &n) })
}

/// The entry plane capped at the part's thickness along it (CP4 0x1405727f0): the foot moves with the depth.
pub fn keyframed_entry_contact(s: &CollShape, tri: i64, side: f64, part: i32, p: &V3) -> Option<KfEntry> {
    let mut e = keyframed_entry_plane(s, tri, side, p)?;
    if let Some(ext) = keyframed_part_extent(s, part, &e.normal) {
        if ext < e.depth {
            e.depth = ext;
            e.foot = [p[0] + e.normal[0] * ext, p[1] + e.normal[1] * ext, p[2] + e.normal[2] * ext];
        }
    }
    Some(e)
}

/// A probe's entry tracker (20.6): the face, side and part it went in by (tri -1: outside), and its last update.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KfTracker {
    pub tri: i64,
    pub side: f64,
    pub part: i32,
    pub valid: bool,
    pub frame: f64,
    pub generation: i64,
    pub last: V3,
}

pub fn create_kf_tracker() -> KfTracker {
    KfTracker { tri: -1, side: 0.0, part: -1, valid: false, frame: 0.0, generation: 0, last: [0.0; 3] }
}

/// Bring a tracker to physics frame `frame` with its point `p` now (box frame), once a frame (CP4 0x1401e56d0).
/// Outside a part: when it was updated the frame before and the shape moved at most one pose since, the swept test
/// from its last point; a crossing into a closed part it was not inside before and is inside now, behind the face,
/// records the face, side and part. Inside: kept while the point stays inside and behind the face. Returns whether it
/// is inside one.
pub fn update_kf_tracker(s: &CollShape, tr: &mut KfTracker, frame: f64, p: &V3) -> bool {
    if tr.valid && tr.frame == frame {
        return tr.tri >= 0;
    }
    let k = kf(s);
    let generation = k.posed().generation;
    let moved = tr.generation == generation - 1;
    let continuous = tr.valid && tr.frame == frame - 1.0 && (moved || tr.generation == generation);
    if tr.tri < 0 {
        if continuous {
            if let Some(hit) = keyframed_sweep(s, &tr.last, p, moved, None) {
                let part = k.parts[hit.tri];
                if k.part_closed[part as usize] != 0
                    && !keyframed_inside(s, part, &tr.last, moved)
                    && keyframed_inside(s, part, p, false)
                {
                    if let Some(e) = keyframed_entry_plane(s, hit.tri as i64, hit.side, p) {
                        if e.depth > 0.0 {
                            tr.tri = hit.tri as i64;
                            tr.side = hit.side;
                            tr.part = part;
                        }
                    }
                }
            }
        }
    } else {
        if !keyframed_inside(s, tr.part, p, false) {
            tr.tri = -1;
        }
        if tr.tri >= 0 {
            let e = keyframed_entry_plane(s, tr.tri, tr.side, p);
            if !e.is_some_and(|e| e.depth > 0.0) {
                tr.tri = -1;
            }
        }
        if tr.tri < 0 {
            tr.part = -1;
        }
    }
    tr.last = *p;
    tr.frame = frame;
    tr.valid = true;
    tr.generation = generation;
    tr.tri >= 0
}

/// One entry plane for a part (CP4 0x140572db0, 0x1401e5c70): of the trackers inside it, the face and side whose worst
/// depth over all their points is smallest; ties go to the lower triangle. None when none is inside it.
pub fn keyframed_part_entry<'a>(
    s: &CollShape, trackers: impl IntoIterator<Item = &'a KfTracker>, part: i32,
) -> Option<(i64, f64)> {
    let inside: Vec<&KfTracker> =
        trackers.into_iter().filter(|t| t.valid && t.tri >= 0 && t.part == part).take(64).collect();
    let (mut best, mut best_worst): (Option<(i64, f64)>, f64) = (None, 0.0);
    for c in &inside {
        let (mut worst, mut ok) = (-1e30, true);
        for o in &inside {
            let Some(e) = keyframed_entry_plane(s, c.tri, c.side, &o.last) else {
                ok = false;
                break;
            };
            if e.depth > worst {
                worst = e.depth;
            }
        }
        if !ok {
            continue;
        }
        if best.map_or(true, |b| worst < best_worst || (worst == best_worst && c.tri < b.0)) {
            best = Some((c.tri, c.side));
            best_worst = worst;
        }
    }
    best
}
