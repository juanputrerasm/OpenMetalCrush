//! Ports `src/sim/cp4/fall-sheet.ts`: Community Patch 4 beta 0.53 hotfix 3's waterfall sheet (OpenMTM2
//! docs/CP4_EXE_ANALYSIS.md 16.3, read from monster.exe; its author published no source code), what the hotfix does
//! to the written grid of a fall after the 0.53 build pass (`falls`). In the engine's order:
//!
//! - the flow tubes (16.3.4): a column whose path step comes within 0.25 x spacing of a neighbour's polyline merges
//!   into the one nearer the crest's centre, ending at the junction; strips and junctions replace the 0.53 quads;
//! - the split (16.3.5): a triangle with a vertex torn from the other column (over 3 x spacing, past a dry end or
//!   behind a ridge 8 ft above both waters) is dropped;
//! - the lens counts, the merge weights, the ribbons (16.3.6) for the vertices no kept triangle uses;
//! - the per-vertex horizontal flow, the across arc and u (16.3.7), the spread factor, the normals (12.2.8);
//! - the ribbon vertices, the slab thickness (16.3.10), the speed ADVECT (16.3.8), the path and tau relaxation
//!   (16.3.9), the back face, the fold clamp, the zipper and the push of the front face.
//!
//! Everything is in feet (positions unwrapped, as `falls` holds them) and doubles; the caller writes the vertices.

// The TS tests `!(a < b)` on purpose: they hold for NaN, which `a >= b` does not.
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use openphotex::js::fround;
use std::collections::{HashMap, HashSet};

/// The vertex record, 16 numbers (`FALL_VERTEX`), positions in feet here.
const F: usize = 16;
const PX: usize = 0;
const PY: usize = 1;
const PZ: usize = 2;
const U: usize = 3;
const TAU: usize = 4;
const SPD: usize = 5;
const AIR: usize = 6;
const EDGE: usize = 7;
const END: usize = 8;
const KIND: usize = 9;
const FALL: usize = 10;
const DROP: usize = 11;
const NX: usize = 12;
const NY: usize = 13;
const NZ: usize = 14;
const PATH: usize = 15;

/// The hotfix's sheet constants (16.3). `FALL_SHEET`.
#[derive(Clone, Copy, Debug)]
pub struct FallSheet;

impl FallSheet {
    /// A column merges when its path step comes within this x spacing of a neighbour's polyline (16.3.4).
    pub const MERGE_SPACING: f64 = 0.25;
    /// ... measured over the neighbour's rows r +- this.
    pub const MERGE_ROWS: i64 = 64;
    /// A vertex further than this x spacing (3D) from the other column may be torn (16.3.5).
    pub const SPLIT_SPACING: f64 = 3.0;
    /// The ridge that tears a rung stands this far above both waters, ft, sampled every foot.
    pub const SPLIT_RISE_FT: f64 = 8.0;
    /// The strip zipper's tie, x spacing.
    pub const ZIP_TIE_SPACING: f64 = 1.0;
    /// Ribbon width: clamp(0.35 x weight x spacing, 2 ft, weight x spacing) (16.3.6).
    pub const RIBBON_SHARE: f64 = 0.35;
    pub const RIBBON_MIN_FT: f64 = 2.0;
    /// A ribbon end ties to a kept neighbour within this many ribbon widths.
    pub const RIBBON_TIE_WIDTHS: f64 = 2.0;
    /// A draped ribbon vertex is put back on the ground plus this.
    pub const RIBBON_DRAPE_FT: f64 = 0.3;
    /// The across arc's vertical allowance, ft (16.3.7).
    pub const ACROSS_SLACK_FT: f64 = 0.25;
    /// ADVECT: |dv / ds| at most this, 1/s (16.3.8).
    pub const ADVECT_SLOPE: f64 = 1.25;
    /// Relaxation: a neighbour's path further than this x spacing flags the vertex; rows +- 8 relax; 64 iterations.
    pub const RELAX_SPACING: f64 = 0.5;
    pub const RELAX_ROWS: i64 = 8;
    pub const RELAX_ITERATIONS: usize = 64;
    /// The spread factor: below this share of the crest spacing the water thickens, at most by 1 / 0.25.
    pub const SPREAD_SHARE: f64 = 0.95;
    pub const SPREAD_MIN: f64 = 0.25;
    /// Slab (16.3.10).
    pub const CREST_DEPTH_FT: f64 = 2.0;
    pub const DRAPE_MAX_FT: f64 = 2.5;
    pub const DRAPE_MIN_FT: f64 = 0.5;
    pub const BULK_FT: f64 = 25.0;
    pub const THICK_MIN_FT: f64 = 0.05;
    pub const THICK_MAX_FT: f64 = 8.0;
    pub const CREST_TAPER_FT: f64 = 1.0;
    pub const FOOT_TAPER_FT: f64 = 3.0;
    /// The fold clamp keeps at least this share of the gap between neighbours.
    pub const FOLD_KEEP: f64 = 0.5;
    /// The zipper's weight on the tie's distance, and its passes.
    pub const ZIP_WEIGHT: f64 = 1.75;
    pub const ZIP_PASSES: usize = 256;
    pub const ZIP_PAIRS: usize = 0x30000;
    /// The ribbon join pair table.
    pub const RIBBON_PAIRS: usize = 0x8000;
}
use FallSheet as S;

/// One column of the written grid (the build pass's rows, the sink last when `sink`), feet. `SheetColumn`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SheetColumn {
    pub x: Vec<f64>,
    pub y: Vec<f64>,
    pub z: Vec<f64>,
    pub tau: Vec<f64>,
    pub speed: Vec<f64>,
    pub air: Vec<f64>,
    pub path: Vec<f64>,
    pub end: Vec<f64>,
    pub drop: Vec<f64>,
    pub sink: bool,
    /// Crest arc position, flow dir and the vertex `edge`.
    pub s: f64,
    pub fx: f64,
    pub fz: f64,
    pub edge: f64,
}

/// `SheetOptions`.
pub struct SheetOptions<'a> {
    pub spacing: f64,
    pub crest_y: f64,
    /// Crest speed, ft/s.
    pub speed: f64,
    pub ground: &'a dyn Fn(f64, f64) -> f64,
    /// wfDepthScale / 100 and waterfallBulk / 100 (1 when <= 0).
    pub depth_scale: f64,
    pub bulk: f64,
    /// The fall's build slot (the vertex `fall` field).
    pub slot: f64,
}

/// `Sheet`.
#[derive(Clone, Debug, PartialEq)]
pub struct Sheet {
    /// Vertex records (16 numbers each, positions in feet): sheet column by column, ribbons, back face.
    pub verts: Vec<f64>,
    pub sheet_count: usize,
    pub ribbon_count: usize,
    pub back_count: usize,
    /// Triangles over the vertex ids: back face first (reversed), then the front (strips, junctions, ribbons).
    pub tris: Vec<i32>,
    pub back_tris: usize,
    pub front_tris: usize,
    pub ribbon_tris: usize,
    /// Per column after the tubes: written vertices, first id, merged into a neighbour, sink kept.
    pub rows: Vec<usize>,
    pub base: Vec<usize>,
    pub merged: Vec<bool>,
    pub sink: Vec<bool>,
    /// Per sheet vertex: the ribbon width when it has a ribbon, else 0.
    pub ribbon_width: Vec<f64>,
    pub merges: usize,
    pub dropped_tris: usize,
}

#[derive(Clone, Copy)]
struct Strip {
    l: usize,
    r: usize,
    s_l: i64,
    s_r: i64,
    e_l: i64,
    e_r: i64,
}

#[derive(Clone, Copy)]
struct Junc {
    l: usize,
    m: usize,
    r: usize,
    rl: i64,
    rm: i64,
    rr: i64,
}

fn clamp(v: f64, lo: f64, hi: f64) -> f64 {
    if v < lo {
        lo
    } else if v > hi {
        hi
    } else {
        v
    }
}

fn hypot3(a: f64, b: f64, c: f64) -> f64 {
    (a * a + b * b + c * c).sqrt()
}

/// Horizontal squared distance from (x, z) to a segment.
fn ps2(x: f64, z: f64, ax: f64, az: f64, bx: f64, bz: f64) -> f64 {
    let (dx, dz) = (bx - ax, bz - az);
    let l2 = dx * dx + dz * dz;
    let mut t = 0.0;
    if l2 > 1e-18 {
        t = clamp(((x - ax) * dx + (z - az) * dz) / l2, 0.0, 1.0);
    }
    let (ex, ez) = (ax + dx * t - x, az + dz * t - z);
    ex * ex + ez * ez
}

/// Horizontal squared distance between two segments, 0 when they cross strictly.
#[allow(clippy::too_many_arguments)]
fn ss2(ax: f64, az: f64, bx: f64, bz: f64, cx: f64, cz: f64, dx: f64, dz: f64) -> f64 {
    let o1 = (bx - ax) * (cz - az) - (bz - az) * (cx - ax);
    let o2 = (bx - ax) * (dz - az) - (bz - az) * (dx - ax);
    let o3 = (dx - cx) * (az - cz) - (dz - cz) * (ax - cx);
    let o4 = (dx - cx) * (bz - cz) - (dz - cz) * (bx - cx);
    if ((o1 > 0.0 && o2 < 0.0) || (o1 < 0.0 && o2 > 0.0)) && ((o3 > 0.0 && o4 < 0.0) || (o3 < 0.0 && o4 > 0.0)) {
        return 0.0;
    }
    ps2(ax, az, cx, cz, dx, dz).min(ps2(bx, bz, cx, cz, dx, dz)).min(ps2(cx, cz, ax, az, bx, bz)).min(ps2(dx, dz, ax, az, bx, bz))
}

/// Ribbon width W for a merge weight (16.3.6). `fallRibbonWidth`.
pub fn fall_ribbon_width(weight: f64, spacing: f64) -> f64 {
    (S::RIBBON_SHARE * weight * spacing).max(S::RIBBON_MIN_FT).min(weight * spacing)
}

/// The inputs of `fall_slab_thickness`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SlabInput {
    pub v0: f64,
    pub v_e: f64,
    pub air: f64,
    pub drop: f64,
    pub s: f64,
    pub l_end: f64,
    pub a: f64,
    pub b: f64,
    pub k: Option<f64>,
    pub columns: f64,
    pub ds: Option<f64>,
    pub bulk: Option<f64>,
}

/// The slab thickness at one sheet vertex, ft (16.3.10): `v0` the crest speed, `v_e` the vertex's speed, `air`,
/// `drop` (ft below the crest), `s` its path and `l_end` the column's last path, `a` and `b` its column counts to
/// the tube's two sides (the lens), `k` the spread factor times the merge weight, `columns` the fall's columns, `ds`
/// and `bulk` wfDepthScale / 100 and waterfallBulk / 100. `fallSlabThickness`.
pub fn fall_slab_thickness(o: &SlabInput) -> f64 {
    let ds = match o.ds {
        Some(d) if d > 0.0 => d,
        _ => 1.0,
    };
    let bulk = match o.bulk {
        Some(b) if b > 0.0 => b,
        _ => 1.0,
    };
    let h0 = (S::CREST_DEPTH_FT * ds).min((ds * o.v0 * o.v0) / 32.0);
    let pile = 2.0 * h0;
    let mut hc = if o.v_e > 1e-9 {
        (h0 * o.v0) / o.v_e
    } else if h0 * o.v0 > 0.0 {
        pile
    } else {
        0.0
    };
    hc *= o.k.unwrap_or(1.0);
    let h_drape = S::DRAPE_MAX_FT.min(pile).min(hc).max(S::DRAPE_MIN_FT * bulk);
    let h_air = h0 * (1.0 + (bulk * o.drop.max(0.0)) / S::BULK_FT);
    let h = clamp(h_drape + (h_air - h_drape) * clamp(o.air, 0.0, 1.0), S::THICK_MIN_FT, S::THICK_MAX_FT);
    let mut lens = 0.0;
    if o.a + o.b > 0.0 {
        let t = (o.a - o.b) / (o.a + o.b);
        lens = (1.0 - t * t).max(0.0).sqrt();
    }
    let along = clamp(o.s / S::CREST_TAPER_FT, 0.0, 1.0).min(clamp((o.l_end - o.s) / S::FOOT_TAPER_FT, 0.0, 1.0));
    if o.columns <= 2.0 { 0.0 } else { h * lens * along }
}

/// What `nearest_on_column` finds: the squared distance, the nearest point, whether it is the column's last row.
struct Nearest {
    best: f64,
    qx: f64,
    qy: f64,
    qz: f64,
    at_end: bool,
    x: f64,
    y: f64,
    z: f64,
}

/// The hotfix's sheet from the build pass's columns (`cols`, unchanged by the call). See the module header for the
/// stages. `buildFallSheet`.
pub fn build_fall_sheet(cols: &[SheetColumn], o: &SheetOptions) -> Sheet {
    let cn = cols.len();
    let ci = cn as i64;
    let sp = o.spacing;
    let rc: Vec<i64> = cols.iter().map(|c| c.x.len() as i64).collect();
    let sunk: Vec<bool> = cols.iter().map(|c| c.sink).collect();
    // A row outside the column reads as NaN, as an array past its end does in the TS.
    let get = |v: &[f64], r: i64| if r >= 0 { v.get(r as usize).copied().unwrap_or(f64::NAN) } else { f64::NAN };
    let px = |c: usize, r: i64| get(&cols[c].x, r);
    let py = |c: usize, r: i64| get(&cols[c].y, r);
    let pz = |c: usize, r: i64| get(&cols[c].z, r);

    // ---- flowMerge (16.3.4): rows down, columns across, the left neighbour before the right.
    let mut ln = vec![0i64; cn];
    let mut rn = vec![0i64; cn];
    let mut os_l = vec![0i64; cn];
    let mut os_r = vec![0i64; cn];
    let mut need = vec![0i64; cn];
    let mut end_r = vec![0i64; cn];
    let mut last_a = vec![0i64; cn];
    let mut surv = vec![-1i64; cn];
    let mut target = vec![-1i64; cn];
    let mut wt = vec![1.0f64; cn];
    let mut wt_m = vec![0.0f64; cn];
    let mut merged = vec![false; cn];
    let mut strips: Vec<Strip> = Vec::new();
    let mut juncs: Vec<Junc> = Vec::new();
    let mut max_r = 0i64;
    let mut merges = 0usize;
    for c in 0..cn {
        ln[c] = c as i64 - 1;
        rn[c] = if c + 1 < cn { c as i64 + 1 } else { -1 };
        end_r[c] = rc[c] - 1;
        last_a[c] = if sunk[c] { rc[c] - 2 } else { rc[c] - 1 };
        max_r = max_r.max(rc[c]);
    }
    let path_poly2 = |c: usize, n: usize, r: i64, a: i64, b: i64| {
        let (ax, az, bx, bz) = (px(c, r - 1), pz(c, r - 1), px(c, r), pz(c, r));
        if a == b {
            return ps2(px(n, a), pz(n, a), ax, az, bx, bz);
        }
        let mut best = f64::INFINITY;
        for k in a..b {
            let d = ss2(ax, az, bx, bz, px(n, k), pz(n, k), px(n, k + 1), pz(n, k + 1));
            if d < best {
                best = d;
            }
        }
        best
    };
    let nearest_row = |n: usize, a: i64, b: i64, x: f64, y: f64, z: f64| {
        let d2 = |k: i64| (px(n, k) - x).powi(2) + (py(n, k) - y).powi(2) + (pz(n, k) - z).powi(2);
        let (mut best, mut bd) = (a, d2(a));
        for k in a + 1..=b {
            let d = d2(k);
            if d < bd {
                bd = d;
                best = k;
            }
        }
        best
    };
    let thr2 = (S::MERGE_SPACING * sp).powi(2);
    for r in 1..max_r {
        for c in 0..cn {
            for side in 0..2 {
                if merged[c] || r > last_a[c] {
                    break;
                }
                let n = if side == 1 { rn[c] } else { ln[c] };
                if n < 0 || r > last_a[n as usize] {
                    continue;
                }
                let nu = n as usize;
                let a = (r - S::MERGE_ROWS).max(0);
                let b = (r + S::MERGE_ROWS).min(last_a[nu]);
                if !(path_poly2(c, nu, r, a, b) < thr2) {
                    continue;
                }
                let ka = (2 * c as i64 - (ci - 1)).abs();
                let kb = (2 * n - (ci - 1)).abs();
                let (sv, m) = if ka < kb || (ka == kb && (c as i64) < n) { (c, nu) } else { (nu, c) };
                let mut rm = r;
                if ln[m] >= 0 && os_r[ln[m] as usize] > rm {
                    rm = os_r[ln[m] as usize];
                }
                if rn[m] >= 0 && os_l[m] > rm {
                    rm = os_l[m];
                }
                if need[m] > rm {
                    rm = need[m];
                }
                if rm > rc[m] - 1 {
                    rm = rc[m] - 1;
                }
                let (x, y, z) = (px(m, rm), py(m, rm), pz(m, rm));
                let right = sv as i64 == rn[m];
                let zc = if right { ln[m] } else { rn[m] };
                let j_s = nearest_row(sv, if right { os_r[m] } else { os_l[sv] }, last_a[sv], x, y, z);
                let j_z = if zc >= 0 {
                    let zu = zc as usize;
                    nearest_row(zu, if zc == ln[m] { os_l[zu] } else { os_r[m] }, last_a[zu], x, y, z)
                } else {
                    0
                };
                if right {
                    strips.push(Strip { l: m, r: sv, s_l: os_l[m], s_r: os_r[m], e_l: rm, e_r: j_s });
                    if zc >= 0 {
                        let zu = zc as usize;
                        strips.push(Strip { l: zu, r: m, s_l: os_l[zu], s_r: os_r[zu], e_l: j_z, e_r: rm });
                        juncs.push(Junc { l: zu, m, r: sv, rl: j_z, rm, rr: j_s });
                        rn[zu] = sv as i64;
                        os_l[zu] = j_z;
                        os_r[zu] = j_s;
                    }
                    ln[sv] = zc;
                } else {
                    strips.push(Strip { l: sv, r: m, s_l: os_l[sv], s_r: os_r[sv], e_l: j_s, e_r: rm });
                    if zc >= 0 {
                        let zu = zc as usize;
                        strips.push(Strip { l: m, r: zu, s_l: os_l[m], s_r: os_r[m], e_l: rm, e_r: j_z });
                        juncs.push(Junc { l: sv, m, r: zu, rl: j_s, rm, rr: j_z });
                        ln[zu] = sv as i64;
                        os_l[sv] = j_s;
                        os_r[sv] = j_z;
                    }
                    rn[sv] = zc;
                }
                if j_s > need[sv] {
                    need[sv] = j_s;
                }
                if zc >= 0 && j_z > need[zc as usize] {
                    need[zc as usize] = j_z;
                }
                merged[m] = true;
                end_r[m] = rm;
                last_a[m] = rm;
                surv[m] = sv as i64;
                target[m] = j_s;
                wt_m[m] = wt[m];
                wt[sv] += wt[m];
                merges += 1;
                break;
            }
        }
    }
    for c in 0..cn {
        if !merged[c] && rn[c] >= 0 {
            let r = rn[c] as usize;
            strips.push(Strip { l: c, r, s_l: os_l[c], s_r: os_r[c], e_l: end_r[c], e_r: end_r[r] });
        }
    }
    // Stable by the left column.
    strips.sort_by_key(|s| s.l);

    // ---- The written grid: a merged column ends at its junction row (no sink), vertex ids column by column.
    let mut rows: Vec<usize> = Vec::with_capacity(cn);
    let mut base: Vec<usize> = Vec::with_capacity(cn);
    let mut sink_kept: Vec<bool> = Vec::with_capacity(cn);
    let mut sc = 0usize;
    for c in 0..cn {
        let n = (end_r[c] + 1).max(0) as usize;
        rows.push(n);
        base.push(sc);
        sc += n;
        sink_kept.push(sunk[c] && !merged[c]);
    }
    let mut col_of = vec![0usize; sc];
    let mut row_of = vec![0usize; sc];
    for c in 0..cn {
        for r in 0..rows[c] {
            col_of[base[c] + r] = c;
            row_of[base[c] + r] = r;
        }
    }
    let id = |c: usize, r: i64| (base[c] as i64 + r) as usize;

    // ---- The torn test (16.3.5).
    let s2 = (S::SPLIT_SPACING * sp).powi(2);
    let mut far_cache: HashMap<(usize, i64, usize), bool> = HashMap::new();
    let nearest_on_column = |c: usize, r: i64, n: usize| -> Nearest {
        let (x, y, z) = (px(c, r), py(c, r), pz(c, r));
        let mut a = (r - S::MERGE_ROWS).max(0);
        let b = (r + S::MERGE_ROWS).min(end_r[n]);
        if a > b {
            a = b;
        }
        let (mut qx, mut qy, mut qz) = (px(n, a), py(n, a), pz(n, a));
        let mut at_end = a == b && b == end_r[n];
        let mut best;
        if a == b {
            best = (qx - x).powi(2) + (qy - y).powi(2) + (qz - z).powi(2);
        } else {
            best = f64::INFINITY;
            for k in a..b {
                let (ax, ay, az) = (px(n, k), py(n, k), pz(n, k));
                let (dx, dy, dz) = (px(n, k + 1) - ax, py(n, k + 1) - ay, pz(n, k + 1) - az);
                let l2 = dx * dx + dy * dy + dz * dz;
                let t = if l2 > 1e-18 {
                    clamp(((x - ax) * dx + (y - ay) * dy + (z - az) * dz) / l2, 0.0, 1.0)
                } else {
                    0.0
                };
                let (ex, ey, ez) = (ax + dx * t - x, ay + dy * t - y, az + dz * t - z);
                let d = ex * ex + ey * ey + ez * ez;
                if d < best {
                    best = d;
                    qx = ax + dx * t;
                    qy = ay + dy * t;
                    qz = az + dz * t;
                    at_end = k + 1 == end_r[n] && t >= 1.0;
                }
            }
        }
        Nearest { best, qx, qy, qz, at_end, x, y, z }
    };
    let mut far = |c: usize, r: i64, n: usize| -> bool {
        if let Some(&hit) = far_cache.get(&(c, r, n)) {
            return hit;
        }
        let mut out = false;
        if r < 0 || r >= rc[c] || end_r[n] < 0 || end_r[n] >= rc[n] {
            out = true;
        } else {
            let q = nearest_on_column(c, r, n);
            if q.best > s2 {
                if q.at_end && !merged[n] && !sunk[n] {
                    out = true;
                } else {
                    let (dx, dz) = (q.qx - q.x, q.qz - q.z);
                    let steps = (dx * dx + dz * dz).sqrt().ceil();
                    let top = q.y.max(q.qy) + S::SPLIT_RISE_FT;
                    let mut k = 1.0;
                    while k < steps {
                        let t = k / steps;
                        if (o.ground)(q.x + dx * t, q.z + dz * t) > top {
                            out = true;
                            break;
                        }
                        k += 1.0;
                    }
                }
            }
        }
        far_cache.insert((c, r, n), out);
        out
    };

    // ---- flowTris: the strips zipped along the flow, then the junctions; a torn triangle is dropped.
    let mut front: Vec<usize> = Vec::new();
    let mut dropped = 0usize;
    let tie_base = S::ZIP_TIE_SPACING * sp;
    for q in &strips {
        let (mut ii, mut jj, mut last_r) = (q.s_l, q.s_r, false);
        if q.s_l < 0 || q.s_l > q.e_l || q.e_l > end_r[q.l] || q.s_r < 0 || q.s_r > q.e_r || q.e_r > end_r[q.r] {
            continue;
        }
        while ii < q.e_l || jj < q.e_r {
            let adv_r;
            if ii >= q.e_l {
                adv_r = true;
            } else if jj >= q.e_r {
                adv_r = false;
            } else {
                let (lx, ly, lz) = (px(q.l, ii + 1) - px(q.l, ii), py(q.l, ii + 1) - py(q.l, ii), pz(q.l, ii + 1) - pz(q.l, ii));
                let (rx, ry, rz) = (px(q.r, jj + 1) - px(q.r, jj), py(q.r, jj + 1) - py(q.r, jj), pz(q.r, jj + 1) - pz(q.r, jj));
                let (mut fx, mut fy, mut fz) = (lx + rx, ly + ry, lz + rz);
                let fl = hypot3(fx, fy, fz);
                let tie = tie_base.max(hypot3(lx, ly, lz)).max(hypot3(rx, ry, rz));
                if fl < 1e-12 {
                    adv_r = true;
                } else {
                    fx /= fl;
                    fy /= fl;
                    fz /= fl;
                    let ox = (px(q.l, ii) + px(q.r, jj)) / 2.0;
                    let oy = (py(q.l, ii) + py(q.r, jj)) / 2.0;
                    let oz = (pz(q.l, ii) + pz(q.r, jj)) / 2.0;
                    let pa = (px(q.l, ii + 1) - ox) * fx + (py(q.l, ii + 1) - oy) * fy + (pz(q.l, ii + 1) - oz) * fz;
                    let pb = (px(q.r, jj + 1) - ox) * fx + (py(q.r, jj + 1) - oy) * fy + (pz(q.r, jj + 1) - oz) * fz;
                    let mut a = !last_r;
                    if a && pb > pa + tie {
                        a = false;
                    }
                    if !a && pa > pb + tie {
                        a = true;
                    }
                    adv_r = a;
                }
            }
            if adv_r {
                if far(q.l, ii, q.r) || far(q.r, jj, q.l) || far(q.r, jj + 1, q.l) {
                    dropped += 1;
                } else {
                    front.extend([id(q.l, ii), id(q.r, jj), id(q.r, jj + 1)]);
                }
                jj += 1;
                last_r = true;
            } else {
                if far(q.l, ii, q.r) || far(q.r, jj, q.l) || far(q.l, ii + 1, q.r) {
                    dropped += 1;
                } else {
                    front.extend([id(q.l, ii), id(q.r, jj), id(q.l, ii + 1)]);
                }
                ii += 1;
                last_r = false;
            }
        }
    }
    for j in &juncs {
        if j.rl < 0 || j.rl > end_r[j.l] || j.rm < 0 || j.rm > end_r[j.m] || j.rr < 0 || j.rr > end_r[j.r] {
            continue;
        }
        if far(j.l, j.rl, j.m)
            || far(j.l, j.rl, j.r)
            || far(j.m, j.rm, j.l)
            || far(j.m, j.rm, j.r)
            || far(j.r, j.rr, j.l)
            || far(j.r, j.rr, j.m)
        {
            dropped += 1;
            continue;
        }
        front.extend([id(j.l, j.rl), id(j.m, j.rm), id(j.r, j.rr)]);
    }
    let n_front = front.len() / 3;

    // Cross-column edges of the kept sheet triangles, in triangle order.
    let mut edges: Vec<(usize, usize)> = Vec::new();
    for t in 0..n_front {
        for k in 0..3 {
            let (a, b) = (front[3 * t + k], front[3 * t + (k + 1) % 3]);
            if col_of[a] != col_of[b] {
                edges.push(if col_of[a] < col_of[b] { (a, b) } else { (b, a) });
            }
        }
    }

    // ---- Lens counts: columns from the tube's left side and from its right, over the kept triangles.
    const BIG: i32 = 0x3fffffff;
    let mut lens_a = vec![BIG; sc];
    let mut lens_b = vec![BIG; sc];
    let mut by_hi: Vec<Vec<usize>> = vec![Vec::new(); cn];
    let mut by_lo: Vec<Vec<usize>> = vec![Vec::new(); cn];
    for (i, &(lo, hi)) in edges.iter().enumerate() {
        by_hi[col_of[hi]].push(i);
        by_lo[col_of[lo]].push(i);
    }
    for c in 0..cn {
        for &i in &by_hi[c] {
            let (lo, hi) = edges[i];
            if lens_a[lo] + 1 < lens_a[hi] {
                lens_a[hi] = lens_a[lo] + 1;
            }
        }
        for r in 0..rows[c] {
            if lens_a[base[c] + r] == BIG {
                lens_a[base[c] + r] = 0;
            }
        }
    }
    for c in (0..cn).rev() {
        for &i in &by_lo[c] {
            let (lo, hi) = edges[i];
            if lens_b[hi] + 1 < lens_b[lo] {
                lens_b[lo] = lens_b[hi] + 1;
            }
        }
        for r in 0..rows[c] {
            if lens_b[base[c] + r] == BIG {
                lens_b[base[c] + r] = 0;
            }
        }
    }

    // ---- Merge weights down each column: a merged column's weight joins its survivor below the junction.
    let mut wf = vec![0.0f64; sc];
    for c in 0..cn {
        if !merged[c] {
            continue;
        }
        let (s, t) = (surv[c] as usize, target[c]);
        if t + 1 < rows[s] as i64 {
            wf[id(s, t + 1)] += wt_m[c];
        }
    }
    for c in 0..cn {
        let mut acc = 1.0;
        for r in 0..rows[c] {
            acc += wf[base[c] + r];
            wf[base[c] + r] = acc;
        }
    }

    // ---- Ribbons (16.3.6): the vertices no kept triangle uses.
    let mut used = vec![false; sc];
    for &v in &front {
        used[v] = true;
    }
    let mut lone_idx = vec![-1i64; sc];
    let mut n_lone = 0usize;
    for v in 0..sc {
        if !used[v] {
            lone_idx[v] = n_lone as i64;
            n_lone += 1;
        }
    }
    // Boundary edges (one kept triangle) and each vertex's nearest partner across them (horizontal).
    let mut edge_uses: HashMap<(usize, usize), u32> = HashMap::new();
    for &e in &edges {
        *edge_uses.entry(e).or_insert(0) += 1;
    }
    let mut part_lv = vec![-1i64; sc];
    let mut part_rv = vec![-1i64; sc];
    let mut part_ld = vec![0.0f64; sc];
    let mut part_rd = vec![0.0f64; sc];
    for &(lo, hi) in &edges {
        if edge_uses.get(&(lo, hi)) != Some(&1) {
            continue;
        }
        let (rh, rl) = (row_of[hi] as i64, row_of[lo] as i64);
        let d = (px(col_of[hi], rh) - px(col_of[lo], rl)).powi(2) + (pz(col_of[hi], rh) - pz(col_of[lo], rl)).powi(2);
        if part_lv[hi] < 0 || d < part_ld[hi] {
            part_ld[hi] = d;
            part_lv[hi] = lo as i64;
        }
        if part_rv[lo] < 0 || d < part_rd[lo] {
            part_rd[lo] = d;
            part_rv[lo] = hi as i64;
        }
    }
    let mut ribbon_width = vec![0.0f64; sc];
    for v in 0..sc {
        if lone_idx[v] >= 0 {
            ribbon_width[v] = fall_ribbon_width(wf[v], sp);
        }
    }
    let mut taken: HashSet<(usize, usize)> = HashSet::new();
    let mut anchor = |j: usize, partner: i64, part_d: f64, w: f64| -> usize {
        if partner < 0 || !(part_d <= (S::RIBBON_TIE_WIDTHS * w).powi(2)) {
            return j;
        }
        let p = partner as usize;
        let key = (j.min(p), j.max(p));
        if taken.contains(&key) {
            return j;
        }
        if taken.len() < S::RIBBON_PAIRS {
            taken.insert(key);
        }
        p
    };
    let mut rib_tris: Vec<usize> = Vec::new();
    let rl_of = |v: usize| sc + 2 * lone_idx[v] as usize;
    let rr_of = |v: usize| sc + 2 * lone_idx[v] as usize + 1;
    for c in 0..cn {
        let mut r = 0usize;
        while r < rows[c] {
            if lone_idx[base[c] + r] < 0 {
                r += 1;
                continue;
            }
            let mut r1 = r;
            while r1 + 1 < rows[c] && lone_idx[base[c] + r1 + 1] >= 0 {
                r1 += 1;
            }
            if r > 0 {
                let (j, v) = (base[c] + r - 1, base[c] + r);
                let w = ribbon_width[v];
                let t_l = anchor(j, part_lv[j], part_ld[j], w);
                let t_r = anchor(j, part_rv[j], part_rd[j], w);
                if t_l != j {
                    rib_tris.extend([t_l, j, v, t_l, v, rl_of(v)]);
                } else {
                    rib_tris.extend([j, v, rl_of(v)]);
                }
                if t_r != j {
                    rib_tris.extend([j, t_r, rr_of(v), j, rr_of(v), v]);
                } else {
                    rib_tris.extend([j, rr_of(v), v]);
                }
            }
            for i in r..r1 {
                let (a, b) = (base[c] + i, base[c] + i + 1);
                rib_tris.extend([rl_of(a), a, b, rl_of(a), b, rl_of(b), a, rr_of(a), rr_of(b), a, rr_of(b), b]);
            }
            if r1 + 1 < rows[c] {
                let (j, v) = (base[c] + r1 + 1, base[c] + r1);
                let w = ribbon_width[v];
                let b_l = anchor(j, part_lv[j], part_ld[j], w);
                let b_r = anchor(j, part_rv[j], part_rd[j], w);
                rib_tris.extend([rl_of(v), v, j]);
                if b_l != j {
                    rib_tris.extend([rl_of(v), j, b_l]);
                }
                if b_r != j {
                    rib_tris.extend([v, rr_of(v), b_r, v, b_r, j]);
                } else {
                    rib_tris.extend([v, rr_of(v), j]);
                }
            }
            r = r1 + 1;
        }
    }

    // ---- The sheet's vertices: the build pass's fields, merged columns' end 1 on every row.
    let nr = sc + 2 * n_lone;
    let mut vv = vec![0.0f64; nr * F];
    for c in 0..cn {
        let col = &cols[c];
        for r in 0..rows[c] {
            let o2 = (base[c] + r) * F;
            vv[o2 + PX] = col.x[r];
            vv[o2 + PY] = col.y[r];
            vv[o2 + PZ] = col.z[r];
            vv[o2 + U] = col.s;
            vv[o2 + TAU] = col.tau[r];
            vv[o2 + SPD] = col.speed[r];
            vv[o2 + AIR] = col.air[r];
            vv[o2 + EDGE] = col.edge;
            vv[o2 + END] = if merged[c] { 1.0 } else { col.end[r] };
            vv[o2 + KIND] = 0.0;
            vv[o2 + FALL] = o.slot;
            vv[o2 + DROP] = col.drop[r];
            vv[o2 + NX] = 0.0;
            vv[o2 + NY] = 1.0;
            vv[o2 + NZ] = 0.0;
            vv[o2 + PATH] = col.path[r];
        }
    }
    let has = |c: i64, r: i64| {
        c >= 0 && c < ci && r < rows[c as usize] as i64 && !(sink_kept[c as usize] && r == rows[c as usize] as i64 - 1)
    };

    // ---- Per-vertex horizontal flow and the (along, vertical) tangent.
    let mut flow_x = vec![0.0f64; sc];
    let mut flow_z = vec![0.0f64; sc];
    let mut tan_h = vec![0.0f64; sc];
    let mut tan_v = vec![0.0f64; sc];
    for c in 0..cn {
        let (mut fx, mut fz) = (cols[c].fx, cols[c].fz);
        let fl = fx.hypot(fz);
        if fl >= 1e-12 {
            fx /= fl;
            fz /= fl;
        } else {
            fx = 1.0;
            fz = 0.0;
        }
        let m = rows[c];
        for i in 0..m {
            let next = if i + 1 < m && (!sink_kept[c] || i + 2 != m) { i + 1 } else { i };
            let prev = if i == 0 { 0 } else { i - 1 };
            let (a, b) = ((base[c] + prev) * F, (base[c] + next) * F);
            let (dx, dy, dz) = (vv[b + PX] - vv[a + PX], vv[b + PY] - vv[a + PY], vv[b + PZ] - vv[a + PZ]);
            let h = dx.hypot(dz);
            // The engine tests in vertex units (1/256 ft): at least 1e-6, and not steeper than |h| < 0.1 |d|.
            if h * 256.0 >= 1e-6 && h.hypot(dy) * 0.1 <= h {
                let (mut nx, mut nz) = (dx / h, dz / h);
                if nx * fx + nz * fz < 0.0 {
                    nx = -nx;
                    nz = -nz;
                }
                fx = nx;
                fz = nz;
            }
            let v = base[c] + i;
            flow_x[v] = fx;
            flow_z[v] = fz;
            let along = dx * fx + dz * fz;
            let tl = along.hypot(dy);
            if tl * 256.0 >= 1e-9 {
                tan_h[v] = along / tl;
                tan_v[v] = dy / tl;
            } else {
                tan_h[v] = 1.0;
                tan_v[v] = 0.0;
            }
        }
    }
    {
        let mut sx = vec![0.0f64; sc];
        let mut sz = vec![0.0f64; sc];
        for c in 0..cn {
            for r in 0..rows[c] {
                let (mut ax, mut az) = (0.0, 0.0);
                for cc in c as i64 - 2..=c as i64 + 2 {
                    for rr in r as i64 - 2..=r as i64 + 2 {
                        if rr < 0 || !has(cc, rr) {
                            continue;
                        }
                        let w = id(cc as usize, rr);
                        ax += flow_x[w];
                        az += flow_z[w];
                    }
                }
                let l = ax.hypot(az);
                let v = base[c] + r;
                if l >= 1e-9 {
                    sx[v] = ax / l;
                    sz[v] = az / l;
                } else {
                    sx[v] = flow_x[v];
                    sz[v] = flow_z[v];
                }
            }
        }
        flow_x = sx;
        flow_z = sz;
    }

    // ---- The across arc per row and u (16.3.7).
    let mut across = vec![0.0f64; sc];
    let mut raw_u = vec![0.0f64; sc];
    for r in 0..max_r {
        let live: Vec<usize> = (0..cn).filter(|&c| has(c as i64, r)).collect();
        if live.is_empty() {
            continue;
        }
        let mut arc = vec![0.0f64; live.len()];
        for k in 1..live.len() {
            let (a, b) = (id(live[k - 1], r), id(live[k], r));
            let (mut fx, mut fz) = (flow_x[a] + flow_x[b], flow_z[a] + flow_z[b]);
            let mut l = fx.hypot(fz);
            if l < 1e-9 {
                fx = flow_x[b];
                fz = flow_z[b];
                l = 1.0;
            }
            fx /= l;
            fz /= l;
            let (dx, dy, dz) =
                (vv[b * F + PX] - vv[a * F + PX], vv[b * F + PY] - vv[a * F + PY], vv[b * F + PZ] - vv[a * F + PZ]);
            let along = dx * fx + dz * fz;
            let mut lateral = dz * fx - dx * fz;
            let off = (tan_v[a] * along - tan_h[a] * dy).abs().min((tan_v[b] * along - tan_h[b] * dy).abs()) - S::ACROSS_SLACK_FT;
            if off > 0.0 {
                lateral = (if lateral < 0.0 { -1.0 } else { 1.0 }) * (off * off + lateral * lateral).sqrt();
            }
            arc[k] = arc[k - 1] + lateral;
        }
        let mut mean = 0.0;
        for &v in &arc {
            mean += v;
        }
        mean /= live.len() as f64;
        for (k, &c) in live.iter().enumerate() {
            across[id(c, r)] = arc[k] - mean;
        }
        // The anchor: the column with this row nearest the middle (C / 2, then C / 2 - 1, C / 2 + 1, ...).
        let mid = ci / 2;
        let mut anc = -1i64;
        let mut k = 0;
        while k < ci && anc < 0 {
            if mid - k >= 0 && has(mid - k, r) {
                anc = mid - k;
            } else if mid + k < ci && has(mid + k, r) {
                anc = mid + k;
            }
            k += 1;
        }
        if anc < 0 {
            continue;
        }
        let au = anc as usize;
        let value = if anc == mid || r == 0 { cols[au].s } else { raw_u[id(au, r - 1)] };
        for &c in &live {
            raw_u[id(c, r)] = value + across[id(c, r)] - across[id(au, r)];
        }
    }
    for c in 0..cn {
        let m = rows[c] as i64 - if sink_kept[c] { 1 } else { 0 };
        const W: [f64; 5] = [1.0, 2.0, 3.0, 2.0, 1.0];
        for r in 0..m {
            let (mut sum, mut wsum) = (0.0, 0.0);
            for k in -2i64..=2 {
                let rr = r + k;
                if rr < 0 || rr >= m {
                    continue;
                }
                sum += W[(k + 2) as usize] * raw_u[id(c, rr)];
                wsum += W[(k + 2) as usize];
            }
            vv[id(c, r) * F + U] = sum / wsum;
        }
        if sink_kept[c] && rows[c] > 1 {
            let last = base[c] + rows[c] - 1;
            vv[last * F + U] = vv[(last - 1) * F + U];
        }
    }

    // ---- The spread factor: water squeezed across under 95 % of its crest spacing thickens.
    let mut spread = vec![1.0f64; sc];
    for c in 0..cn {
        let m = rows[c];
        for r in 0..m {
            let rr = if sink_kept[c] && r + 1 == m { r as i64 - 1 } else { r as i64 };
            let mut l = c as i64;
            while l > 0 && !has(l - 1, rr) {
                l -= 1;
            }
            let mut cl = if l >= 1 { l - 1 } else { l };
            let mut rt = c as i64;
            while rt < ci - 1 && !has(rt + 1, rr) {
                rt += 1;
            }
            let mut cr = if rt < ci - 1 { rt + 1 } else { rt };
            if !has(cl, rr) {
                cl = c as i64;
            }
            if !has(cr, rr) {
                cr = c as i64;
            }
            if cl == cr || rr < 0 {
                continue;
            }
            let (clu, cru) = (cl as usize, cr as usize);
            let du0 = vv[base[cru] * F + U] - vv[base[clu] * F + U];
            if !(du0 > 1e-6) {
                continue;
            }
            let ratio = ((vv[id(cru, rr) * F + U] - vv[id(clu, rr) * F + U]) / du0).max(S::SPREAD_MIN);
            if ratio < S::SPREAD_SHARE {
                spread[base[c] + r] = S::SPREAD_SHARE / ratio;
            }
        }
    }

    // ---- Normals (12.2.8) on the written grid; the sink takes the row above's.
    for c in 0..cn {
        let (m, col) = (rows[c], &cols[c]);
        for r in 0..m {
            let p = |cc: usize, rr: usize, k: usize| vv[(base[cc] + rr) * F + k];
            let (ra, rb) = ((r + 1).min(m - 1), r.saturating_sub(1));
            let (mut dx, mut dy, mut dz) = (p(c, ra, PX) - p(c, rb, PX), p(c, ra, PY) - p(c, rb, PY), p(c, ra, PZ) - p(c, rb, PZ));
            if (dx * dx + dy * dy + dz * dz) * 65536.0 < 1e-6 {
                dx = col.fx;
                dy = 0.0;
                dz = col.fz;
            }
            let cnx = if c + 1 < cn && rows[c + 1] > r { c + 1 } else { c };
            let cp = if c >= 1 && rows[c - 1] > r { c - 1 } else { c };
            let (mut ax, mut ay, mut az) =
                (p(cnx, r, PX) - p(cp, r, PX), p(cnx, r, PY) - p(cp, r, PY), p(cnx, r, PZ) - p(cp, r, PZ));
            if (ax * ax + ay * ay + az * az) * 65536.0 < 1e-6 {
                ax = -col.fz;
                ay = 0.0;
                az = col.fx;
            }
            let (mut nx, mut ny, mut nz) = (dy * az - dz * ay, dz * ax - dx * az, dx * ay - dy * ax);
            let l = hypot3(nx, ny, nz);
            if l < 1e-12 {
                nx = 0.0;
                ny = 1.0;
                nz = 0.0;
            } else {
                nx /= l;
                ny /= l;
                nz /= l;
            }
            if nx * col.fx + ny + nz * col.fz < 0.0 {
                nx = -nx;
                ny = -ny;
                nz = -nz;
            }
            let o2 = (base[c] + r) * F;
            vv[o2 + NX] = nx;
            vv[o2 + NY] = ny;
            vv[o2 + NZ] = nz;
        }
        if sink_kept[c] && m > 1 {
            let (a, b) = ((base[c] + m - 1) * F, (base[c] + m - 2) * F);
            vv[a + NX] = vv[b + NX];
            vv[a + NY] = vv[b + NY];
            vv[a + NZ] = vv[b + NZ];
        }
    }

    // ---- The ribbon vertices: two copies of each lone vertex, W / 2 either side across its flow.
    for v in 0..sc {
        let k = lone_idx[v];
        if k < 0 {
            continue;
        }
        let k = k as usize;
        let (c, r, w) = (col_of[v], row_of[v], ribbon_width[v]);
        let (mut fx, mut fz) = (flow_x[v], flow_z[v]);
        let mut fl = fx.hypot(fz);
        if fl < 1e-9 {
            fx = cols[c].fx;
            fz = cols[c].fz;
            fl = fx.hypot(fz);
            if fl == 0.0 || fl.is_nan() {
                fl = 1.0;
            }
        }
        let (qx, qz) = (-fz / fl, fx / fl);
        let draped = vv[v * F + AIR] == 0.0 && (!sink_kept[c] || r + 2 < rows[c]);
        for side in 0..2 {
            let off = if side == 1 { w / 2.0 } else { -w / 2.0 };
            let o2 = (sc + 2 * k + side) * F;
            vv.copy_within(v * F..v * F + F, o2);
            let x = vv[v * F + PX] + qx * off;
            let z = vv[v * F + PZ] + qz * off;
            let y = if draped { (o.ground)(x, z) + S::RIBBON_DRAPE_FT } else { vv[v * F + PY] };
            vv[o2 + PX] = x;
            vv[o2 + PY] = y;
            vv[o2 + PZ] = z;
            vv[o2 + U] = vv[v * F + U] + off;
            vv[o2 + EDGE] = 0.0;
            vv[o2 + KIND] = 0.0;
            vv[o2 + DROP] = o.crest_y - y;
        }
        vv[v * F + EDGE] = 1.0;
        lens_a[v] = 1;
        lens_b[v] = 1;
    }

    // ---- The air flags (row 0 takes row 1's; a ribbon its source's) and the slab thickness (16.3.10).
    let mut flag = vec![false; nr];
    let mut thick = vec![0.0f64; nr];
    for c in 0..cn {
        let m = rows[c];
        let l_end = if merged[c] { 1e30 } else { vv[(base[c] + m - 1) * F + PATH] };
        for r in 0..m {
            let v = base[c] + r;
            let o2 = v * F;
            thick[v] = fall_slab_thickness(&SlabInput {
                v0: o.speed,
                v_e: vv[o2 + SPD],
                air: vv[o2 + AIR],
                drop: vv[o2 + DROP],
                s: vv[o2 + PATH],
                l_end,
                a: lens_a[v] as f64,
                b: lens_b[v] as f64,
                k: Some(spread[v] * wf[v]),
                columns: cn as f64,
                ds: Some(o.depth_scale),
                bulk: Some(o.bulk),
            });
            flag[v] = vv[o2 + AIR] > 0.0;
        }
        if m > 1 {
            flag[base[c]] = flag[base[c] + 1];
        }
    }
    for v in 0..sc {
        if lone_idx[v] >= 0 {
            flag[rl_of(v)] = flag[v];
            flag[rr_of(v)] = flag[v];
        }
    }

    // ---- ADVECT (16.3.8): [1 2 1] across the row, then |dv / ds| <= 1.25 down the column.
    {
        let old: Vec<f64> = (0..sc).map(|v| vv[v * F + SPD]).collect();
        let mut across1 = old.clone();
        for r in 0..max_r {
            for c in 0..ci {
                if !has(c, r) {
                    continue;
                }
                let mut n = 0.0;
                let mut sum = 2.0 * old[id(c as usize, r)];
                for l in (0..c).rev() {
                    if has(l, r) {
                        sum += old[id(l as usize, r)];
                        n += 1.0;
                        break;
                    }
                }
                for rr in c + 1..ci {
                    if has(rr, r) {
                        sum += old[id(rr as usize, r)];
                        n += 1.0;
                        break;
                    }
                }
                across1[id(c as usize, r)] = sum / (2.0 + n);
            }
        }
        for c in 0..cn {
            for r in 0..rows[c] {
                let v = base[c] + r;
                let mut s = across1[v];
                if r > 0 {
                    let prev = vv[(v - 1) * F + SPD];
                    let ds = (vv[v * F + PATH] - vv[(v - 1) * F + PATH]).max(0.0);
                    s = clamp(s, prev - S::ADVECT_SLOPE * ds, prev + S::ADVECT_SLOPE * ds);
                }
                vv[v * F + SPD] = s;
            }
        }
        for v in 0..sc {
            if lone_idx[v] >= 0 {
                let s = vv[v * F + SPD];
                vv[rl_of(v) * F + SPD] = s;
                vv[rr_of(v) * F + SPD] = s;
            }
        }
    }

    // ---- Path and tau relaxation (16.3.9), with each vertex's nearest kept neighbours across.
    let mut part_l = vec![-1i64; sc];
    let mut part_r = vec![-1i64; sc];
    {
        let mut b_l = vec![1e300f64; sc];
        let mut b_r = vec![1e300f64; sc];
        for &(lo, hi) in &edges {
            let d = (vv[hi * F + PX] - vv[lo * F + PX]).powi(2)
                + (vv[hi * F + PY] - vv[lo * F + PY]).powi(2)
                + (vv[hi * F + PZ] - vv[lo * F + PZ]).powi(2);
            if d < b_l[hi] {
                b_l[hi] = d;
                part_l[hi] = lo as i64;
            }
            if d < b_r[lo] {
                b_r[lo] = d;
                part_r[lo] = hi as i64;
            }
        }
        // The last row of each column, and a water column's water row, stay where they are.
        let mut pinned = vec![false; sc];
        for c in 0..cn {
            if rows[c] >= 1 {
                pinned[base[c] + rows[c] - 1] = true;
            }
            if sink_kept[c] && rows[c] > 1 {
                pinned[base[c] + rows[c] - 2] = true;
            }
        }
        let mut path: Vec<f64> = (0..sc).map(|v| vv[v * F + PATH]).collect();
        let mut tau: Vec<f64> = (0..sc).map(|v| vv[v * F + TAU]).collect();
        let (p0, t0) = (path.clone(), tau.clone());
        let nb = |w: i64| if w < 0 || pinned[w as usize] { -1 } else { w };
        let mut flagged = vec![false; sc];
        let lim = S::RELAX_SPACING * sp;
        for v in 0..sc {
            if pinned[v] {
                continue;
            }
            let (l, r) = (nb(part_l[v]), nb(part_r[v]));
            if (l >= 0 && (path[l as usize] - path[v]).abs() > lim) || (r >= 0 && (path[r as usize] - path[v]).abs() > lim) {
                flagged[v] = true;
            }
        }
        let mut relax = vec![false; sc];
        let mut any = 0usize;
        for c in 0..cn {
            let m = rows[c] as i64;
            if m <= 1 {
                continue;
            }
            for r in 1..m {
                let v = id(c, r);
                if pinned[v] {
                    continue;
                }
                for k in r - S::RELAX_ROWS..=r + S::RELAX_ROWS {
                    if k >= 0 && k < m && flagged[id(c, k)] {
                        relax[v] = true;
                        any += 1;
                        break;
                    }
                }
            }
        }
        if any > 0 {
            let mut np = vec![0.0f64; sc];
            let mut nt = vec![0.0f64; sc];
            for _ in 0..S::RELAX_ITERATIONS {
                np.copy_from_slice(&path);
                nt.copy_from_slice(&tau);
                for c in 0..cn {
                    let m = rows[c];
                    for r in 1..m {
                        let v = base[c] + r;
                        if !relax[v] {
                            continue;
                        }
                        let (l, rr) = (nb(part_l[v]), nb(part_r[v]));
                        let mut n = 1.0;
                        let mut sp2 = path[v - 1] + (p0[v] - p0[v - 1]);
                        let mut st = tau[v - 1] + (t0[v] - t0[v - 1]);
                        if l >= 0 {
                            sp2 += path[l as usize];
                            st += tau[l as usize];
                            n += 1.0;
                        }
                        if rr >= 0 {
                            sp2 += path[rr as usize];
                            st += tau[rr as usize];
                            n += 1.0;
                        }
                        if r + 1 < m {
                            sp2 += path[v + 1] - (p0[v + 1] - p0[v]);
                            st += tau[v + 1] - (t0[v + 1] - t0[v]);
                            n += 1.0;
                        }
                        np[v] = sp2 / n;
                        nt[v] = st / n;
                    }
                }
                path.copy_from_slice(&np);
                tau.copy_from_slice(&nt);
            }
        }
        for c in 0..cn {
            for r in 0..rows[c] {
                let v = base[c] + r;
                let (mut p, mut t) = (fround(path[v]), fround(tau[v]));
                if r > 0 {
                    p = p.max(vv[(v - 1) * F + PATH]);
                    t = t.max(vv[(v - 1) * F + TAU]);
                }
                vv[v * F + PATH] = p;
                vv[v * F + TAU] = t;
            }
        }
        for v in 0..sc {
            if lone_idx[v] < 0 {
                continue;
            }
            for w in [rl_of(v), rr_of(v)] {
                vv[w * F + PATH] = vv[v * F + PATH];
                vv[w * F + TAU] = vv[v * F + TAU];
            }
        }
    }

    // ---- The back face (kind 2): the corners of every front triangle with an airborne corner, unpushed.
    let mut front_all = front;
    front_all.extend_from_slice(&rib_tris);
    let mut back_of = vec![-1i64; nr];
    let (mut n_back, mut n_back_tris) = (0usize, 0usize);
    if cn > 2 {
        let mut mark = vec![false; nr];
        for t in front_all.chunks_exact(3) {
            let (a, b, c) = (t[0], t[1], t[2]);
            if flag[a] || flag[b] || flag[c] {
                mark[a] = true;
                mark[b] = true;
                mark[c] = true;
                n_back_tris += 1;
            }
        }
        for v in 0..nr {
            if mark[v] {
                back_of[v] = (nr + n_back) as i64;
                n_back += 1;
            }
        }
    }
    let mut verts = vec![0.0f64; (nr + n_back) * F];
    verts[..nr * F].copy_from_slice(&vv);
    for v in 0..nr {
        let b = back_of[v];
        if b < 0 {
            continue;
        }
        let o2 = b as usize * F;
        verts[o2..o2 + F].copy_from_slice(&vv[v * F..v * F + F]);
        verts[o2 + KIND] = 2.0;
        verts[o2 + AIR] = if flag[v] { 1.0 } else { 0.0 };
        verts[o2 + NX] = -vv[v * F + NX];
        verts[o2 + NY] = -vv[v * F + NY];
        verts[o2 + NZ] = -vv[v * F + NZ];
    }

    // ---- The fold clamp: neighbours whose pushed faces would close more than half their gap are thinned.
    {
        let mut factor = vec![1.0f64; nr];
        let mut hit = false;
        for r in 0..max_r {
            let mut prev = -1i64;
            for c in 0..ci {
                if !has(c, r) {
                    continue;
                }
                if prev >= 0 {
                    let (a, b) = (id(prev as usize, r), id(c as usize, r));
                    let (sx, sz) = (flow_x[a] + flow_x[b], flow_z[a] + flow_z[b]);
                    let l = sx.hypot(sz);
                    if l >= 1e-9 {
                        let (qx, qz) = (-sz / l, sx / l);
                        let closing = (vv[b * F + NX] * thick[b] - vv[a * F + NX] * thick[a]) * qx
                            + (vv[b * F + NZ] * thick[b] - vv[a * F + NZ] * thick[a]) * qz;
                        if closing < 0.0 {
                            let gap = (vv[b * F + PX] - vv[a * F + PX]) * qx + (vv[b * F + PZ] - vv[a * F + PZ]) * qz;
                            if closing + gap < gap * S::FOLD_KEEP {
                                let k = if gap > 0.0 { (gap * S::FOLD_KEEP) / -closing } else { 0.0 };
                                if k < factor[a] {
                                    factor[a] = k;
                                }
                                if k < factor[b] {
                                    factor[b] = k;
                                }
                                hit = true;
                            }
                        }
                    }
                }
                prev = c;
            }
        }
        if hit {
            for (t, f) in thick.iter_mut().zip(&factor) {
                *t *= f;
            }
        }
    }

    // ---- The zipper: tied neighbours across the tubes differ in thickness by at most 1.75 x their distance.
    {
        let (mut pa, mut pb, mut pw): (Vec<usize>, Vec<usize>, Vec<f64>) = (Vec::new(), Vec::new(), Vec::new());
        let dist = |v: usize, n: usize| nearest_on_column(col_of[v], row_of[v] as i64, n).best.sqrt();
        for &(lo, hi) in &edges {
            if pa.len() >= S::ZIP_PAIRS {
                break;
            }
            let (l, h) = (lo as i64, hi as i64);
            if !(part_l[hi] == l || part_r[lo] == h || part_l[lo] == h || part_r[hi] == l) {
                continue;
            }
            pa.push(lo);
            pb.push(hi);
            pw.push(dist(hi, col_of[lo]).min(dist(lo, col_of[hi])) * S::ZIP_WEIGHT);
        }
        for _ in 0..S::ZIP_PASSES {
            let mut changed = false;
            for i in 0..pa.len() {
                let (a, b, w) = (pa[i], pb[i], pw[i]);
                if thick[b] + w < thick[a] {
                    thick[a] = thick[b] + w;
                    changed = true;
                }
                if thick[a] + w < thick[b] {
                    thick[b] = thick[a] + w;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    }

    // ---- The front face pushed out along its normal by the thickness (the ribbons' is 0).
    for (v, &h) in thick.iter().enumerate().take(sc) {
        let o2 = v * F;
        verts[o2 + PX] = vv[o2 + PX] + vv[o2 + NX] * h;
        verts[o2 + PY] = vv[o2 + PY] + vv[o2 + NY] * h;
        verts[o2 + PZ] = vv[o2 + PZ] + vv[o2 + NZ] * h;
    }

    // ---- Triangles: the back face (reversed), then the front.
    let mut tris: Vec<i32> = Vec::with_capacity(3 * n_back_tris + front_all.len());
    if n_back > 0 {
        for t in front_all.chunks_exact(3) {
            let (a, b, c) = (t[0], t[1], t[2]);
            if flag[a] || flag[b] || flag[c] {
                tris.extend([back_of[a] as i32, back_of[c] as i32, back_of[b] as i32]);
            }
        }
    }
    tris.extend(front_all.iter().map(|&v| v as i32));

    Sheet {
        verts,
        sheet_count: sc,
        ribbon_count: 2 * n_lone,
        back_count: n_back,
        tris,
        back_tris: n_back_tris,
        front_tris: n_front,
        ribbon_tris: rib_tris.len() / 3,
        rows,
        base,
        merged,
        sink: sink_kept,
        ribbon_width,
        merges,
        dropped_tris: dropped,
    }
}

/// The back-face vertices and triangles of the full grid cut at R rows. `fallCountBack`'s result.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct FallCountBack {
    pub verts: usize,
    pub tris: usize,
}

/// CountBack (16.3.3): the back-face vertices and triangles of the full grid cut at R rows, over the 12.2.9 pattern,
/// `rows[c]` the column's grid rows and `flags[c][r]` its air flags (row 0 taking row 1's, a sink the water row's).
/// None for fewer than 3 columns. `fallCountBack`.
pub fn fall_count_back<A: AsRef<[u8]>>(rows: &[usize], flags: &[A]) -> FallCountBack {
    let cn = rows.len();
    if cn <= 2 {
        return FallCountBack { verts: 0, tris: 0 };
    }
    let mut off = Vec::with_capacity(cn);
    let mut n = 0;
    for &m in rows {
        off.push(n);
        n += m;
    }
    let mut mark = vec![false; n];
    let mut tris = 0;
    // A flag past the column's own reads as 0 (undefined in the TS).
    let fl = |c: usize, r: usize| flags[c].as_ref().get(r).is_some_and(|&f| f != 0);
    let mut t = |c0: usize, r0: usize, c1: usize, r1: usize, c2: usize, r2: usize| {
        if !fl(c0, r0) && !fl(c1, r1) && !fl(c2, r2) {
            return;
        }
        mark[off[c0] + r0] = true;
        mark[off[c1] + r1] = true;
        mark[off[c2] + r2] = true;
        tris += 1;
    };
    for c in 0..cn - 1 {
        let (ra, rb) = (rows[c], rows[c + 1]);
        let m = ra.min(rb);
        for r in 0..m.saturating_sub(1) {
            t(c, r, c + 1, r, c + 1, r + 1);
            t(c, r, c + 1, r + 1, c, r + 1);
        }
        if m >= 1 {
            if ra < rb {
                for r in m - 1..rb - 1 {
                    t(c, m - 1, c + 1, r, c + 1, r + 1);
                }
            } else if rb < ra {
                for r in m - 1..ra - 1 {
                    t(c, r, c + 1, m - 1, c, r + 1);
                }
            }
        }
    }
    let verts = mark.iter().filter(|&&m| m).count();
    FallCountBack { verts, tris }
}
