//! Port of OpenMTM2's `src/game/cpx-walls.js`: Community Patch 4 2.0.52.4's `.CPX` walls (CP4_ENGINE_UPDATES.md
//! 8.4), contact and penalties. Drawing them (`wallGeometry`) is the renderer's.
//!
//! A wall is a path of points, each stretch to the next straight or bent (its midpoint pushed sideways by `bend`), a
//! ribbon `thickness` wide centred on the path and `height` tall above each point's base. Contact is swept: a truck
//! point touches a wall when, this step, it entered the ribbon or crossed the path, at a height between the base and
//! the top. In a drag any contact disqualifies; in a Parallel race each contact adds `penaltyMs`, and the same wall
//! cannot penalise the same truck again until the truck has been clear of it for `rearmMs`.

use crate::cpx_rules::CpxWall;
use openphotex_sim::mtm2::{hypot2, js_sign, max, min, to_int32};
use std::collections::HashMap;

/// How many straight pieces a bent stretch is tested as.
pub const WALL_ARC_PIECES: usize = 8;

/// A straight piece of a wall, feet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WallPiece {
    pub wall: usize,
    pub ax: f64,
    pub az: f64,
    pub bx: f64,
    pub bz: f64,
    pub base_a: f64,
    pub base_b: f64,
    pub half: f64,
    pub height: f64,
}

/// The stretches of the walls as straight pieces.
pub fn wall_pieces(walls: &[CpxWall]) -> Vec<WallPiece> {
    let mut pieces = Vec::new();
    for (wall, w) in walls.iter().enumerate() {
        let pts = &w.points;
        let n = if w.closed { pts.len() } else { pts.len().saturating_sub(1) };
        for i in 0..n {
            let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
            if a.gap {
                continue;
            }
            let (dx, dz) = (b.x - a.x, b.z - a.z);
            let chord = hypot2(dx, dz);
            if !(chord > 0.0) {
                continue;
            }
            let bend = max(-chord / 2.0, min(chord / 2.0, a.bend_ft));
            // The stretch through a, its bent midpoint and b: a quadratic when bent, sampled; else the chord.
            let at = |t: f64| -> (f64, f64) {
                if bend == 0.0 || bend.is_nan() {
                    return (a.x + dx * t, a.z + dz * t);
                }
                let mx = (a.x + b.x) / 2.0 + (-dz / chord) * bend;
                let mz = (a.z + b.z) / 2.0 + (dx / chord) * bend;
                let u = 1.0 - t;
                let cx = 2.0 * mx - (a.x + b.x) / 2.0;
                let cz = 2.0 * mz - (a.z + b.z) / 2.0;
                (u * u * a.x + 2.0 * u * t * cx + t * t * b.x, u * u * a.z + 2.0 * u * t * cz + t * t * b.z)
            };
            let k = if bend == 0.0 || bend.is_nan() { 1 } else { WALL_ARC_PIECES };
            for j in 0..k {
                let (ax, az) = at(j as f64 / k as f64);
                let (bx, bz) = at((j + 1) as f64 / k as f64);
                pieces.push(WallPiece {
                    wall,
                    ax,
                    az,
                    bx,
                    bz,
                    base_a: a.base_ft + ((b.base_ft - a.base_ft) * j as f64) / k as f64,
                    base_b: a.base_ft + ((b.base_ft - a.base_ft) * (j + 1) as f64) / k as f64,
                    half: w.thickness_ft / 2.0,
                    height: w.height_ft,
                });
            }
        }
    }
    pieces
}

/// Where on piece `p` the closest point to (x, z) lies: (t, d), t in 0..1 along it, d the distance.
fn nearest(p: &WallPiece, x: f64, z: f64) -> (f64, f64) {
    let (dx, dz) = (p.bx - p.ax, p.bz - p.az);
    let len2 = dx * dx + dz * dz;
    let t = if len2 > 0.0 { max(0.0, min(1.0, ((x - p.ax) * dx + (z - p.az) * dz) / len2)) } else { 0.0 };
    (t, hypot2(x - (p.ax + dx * t), z - (p.az + dz * t)))
}

/// Which side of piece `p` (x, z) is on: the sign of the cross product.
fn side(p: &WallPiece, x: f64, z: f64) -> f64 {
    js_sign((p.bx - p.ax) * (z - p.az) - (p.bz - p.az) * (x - p.ax))
}

/// The pieces by 64 ft cells, for `point_touches`.
#[derive(Debug, Clone)]
pub struct WallGrid {
    pub pieces: Vec<WallPiece>,
    cells: HashMap<i64, Vec<usize>>,
    cell_ft: f64,
    n: i64,
}

impl WallGrid {
    fn key(&self, cx: i64, cz: i64) -> i64 {
        (((cx % self.n) + self.n) % self.n) * 65536 + (((cz % self.n) + self.n) % self.n)
    }
    /// The pieces in the cell of (x, z).
    pub fn near(&self, x: f64, z: f64) -> &[usize] {
        let k = self.key((x / self.cell_ft).floor() as i64, (z / self.cell_ft).floor() as i64);
        self.cells.get(&k).map_or(&[], |v| v.as_slice())
    }
}

pub fn wall_grid(pieces: Vec<WallPiece>, cell_ft: f64, world_ft: f64) -> WallGrid {
    let n = max(1.0, openphotex_sim::mtm2::js_round(world_ft / cell_ft)) as i64;
    let mut g = WallGrid { pieces: Vec::new(), cells: HashMap::new(), cell_ft, n };
    for (i, p) in pieces.iter().enumerate() {
        let pad = p.half + 8.0;
        let x0 = ((min(p.ax, p.bx) - pad) / cell_ft).floor() as i64;
        let x1 = ((max(p.ax, p.bx) + pad) / cell_ft).floor() as i64;
        let z0 = ((min(p.az, p.bz) - pad) / cell_ft).floor() as i64;
        let z1 = ((max(p.az, p.bz) + pad) / cell_ft).floor() as i64;
        for cx in x0..=x1 {
            for cz in z0..=z1 {
                let k = g.key(cx, cz);
                g.cells.entry(k).or_default().push(i);
            }
        }
    }
    g.pieces = pieces;
    g
}

/// The walls a moving point touches this step, from `from` to `to` (`wrap(d)` the world's short way of a
/// difference), added to `out` (wall indexes, each once, in the order first touched).
pub fn point_touches(grid: &WallGrid, from: &[f64; 3], to: &[f64; 3], out: &mut Vec<usize>, wrap: impl Fn(f64) -> f64) {
    let (x1, z1, y1) = (to[0], to[2], to[1]);
    let add = |w: usize, out: &mut Vec<usize>| {
        if !out.contains(&w) {
            out.push(w);
        }
    };
    for &pi in grid.near(x1, z1) {
        let p = &grid.pieces[pi];
        // The piece in the point's own copy of the world.
        let ox = wrap(p.ax - x1) - (p.ax - x1);
        let oz = wrap(p.az - z1) - (p.az - z1);
        let q = WallPiece { ax: p.ax + ox, bx: p.bx + ox, az: p.az + oz, bz: p.bz + oz, ..*p };
        let (t, d) = nearest(&q, x1, z1);
        let base = q.base_a + (q.base_b - q.base_a) * t;
        if y1 < base || y1 > base + q.height {
            continue;
        }
        if d <= q.half {
            add(p.wall, out);
            continue;
        }
        // Crossed the path between the steps: the two ends on either side, the crossing within the piece.
        let x0 = from[0] + (wrap(from[0] - x1) - (from[0] - x1));
        let z0 = from[2] + (wrap(from[2] - z1) - (from[2] - z1));
        let (s0, s1) = (side(&q, x0, z0), side(&q, x1, z1));
        if s0 != 0.0 && s1 != 0.0 && !s0.is_nan() && !s1.is_nan() && s0 != s1 {
            let (t0, _) = nearest(&q, x0, z0);
            if (t0 > 0.0 && t0 < 1.0) || (t > 0.0 && t < 1.0) {
                add(p.wall, out);
            }
        }
    }
}

/// A Parallel race's penalties: each truck's total, ms, and the walls disarmed for it with when each was last
/// touched.
#[derive(Debug, Clone)]
pub struct Penalties {
    pub totals: Vec<f64>,
    touched: Vec<Vec<(usize, f64)>>,
    penalty_ms: f64,
    rearm_ms: f64,
}

pub fn create_penalties(count: usize, penalty_ms: f64, rearm_ms: f64) -> Penalties {
    Penalties { totals: vec![0.0; count], touched: vec![Vec::new(); count], penalty_ms, rearm_ms }
}

impl Penalties {
    /// The walls a truck touches this tick: `penalty_ms` for each wall armed for it, which is disarmed until the
    /// truck has been clear of it for `rearm_ms`. Returns what was added.
    pub fn touch(&mut self, truck: usize, walls: &[usize], now_ms: f64) -> f64 {
        let Some(mine) = self.touched.get_mut(truck) else { return 0.0 };
        let mut added = 0.0;
        for &w in walls {
            match mine.iter_mut().find(|(x, _)| *x == w) {
                Some(e) => e.1 = now_ms,
                None => {
                    self.totals[truck] += self.penalty_ms;
                    added += self.penalty_ms;
                    mine.push((w, now_ms));
                }
            }
        }
        let rearm = self.rearm_ms;
        mine.retain(|&(w, at)| walls.contains(&w) || now_ms - at < rearm);
        added
    }

    /// A remote owner's total for a truck.
    pub fn set(&mut self, truck: usize, ms: f64) {
        if truck < self.totals.len() {
            self.totals[truck] = max(0.0, to_int32(ms) as f64);
        }
    }
}

/// A row of a Parallel race's order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParallelRow {
    pub i: usize,
    pub finished: bool,
    pub time: f64,
    pub penalty_ms: f64,
    pub progress: f64,
}

/// A Parallel race's order: by finish time plus penalties; unfinished trucks after, by progress.
pub fn parallel_order(rows: &[ParallelRow]) -> Vec<ParallelRow> {
    let mut out = rows.to_vec();
    out.sort_by(|a, b| {
        let key = if a.finished != b.finished {
            if a.finished { -1.0 } else { 1.0 }
        } else if a.finished {
            a.time + a.penalty_ms / 1000.0 - (b.time + b.penalty_ms / 1000.0)
        } else {
            b.progress - a.progress
        };
        key.partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal)
    });
    out
}

/// Whether a truck lost on penalties: it crossed first but its penalties put another truck ahead.
pub fn lost_on_penalties(rows: &[ParallelRow], row: &ParallelRow) -> bool {
    if !row.finished {
        return false;
    }
    let order = parallel_order(rows);
    let at = order.iter().position(|r| r.i == row.i);
    let mut by_time: Vec<ParallelRow> = rows.iter().filter(|r| r.finished).copied().collect();
    by_time.sort_by(|a, b| (a.time - b.time).partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal));
    let crossed = by_time.iter().position(|r| r.i == row.i);
    match (at, crossed) {
        (Some(a), Some(c)) => a > c,
        (Some(_), None) => true,
        _ => false,
    }
}
