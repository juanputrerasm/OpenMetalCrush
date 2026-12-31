//! How a vehicle that crushes by its model's own record looks as trucks drive over it, ported from OpenMTM2
//! `src/game/model-crush.js` (Community Patch 4 beta 0.56's MCRU record, docs/CP4_056_FEATURES.md 5.1; the rules read from
//! its executable, its author published no source code).
//!
//! The record says where each vertex is once the vehicle is flat, so nothing here is made up: every vertex goes from its
//! own place toward its crushed one by an amount from 0 to 1. A map of cells about a foot wide over the vehicle keeps how
//! far each has been pressed, by the tires as drawn and by the truck's hull points, and only ever goes down.
//!
//! Works in the car's frame, as `car_crush`, whose cars this stands in for (`crush_effects::Shape`).

use crate::car_crush::{CrushMesh, Lost, NormalTurner, Tire};
use std::collections::HashMap;
use std::sync::Arc;

/// The figures (`MODEL_CRUSH`), feet unless said. The longest edge a car is split to (the ports').
pub const EDGE: f64 = 1.5;
/// The most cells a side; each is about a foot.
const MOST_CELLS: f64 = 32.0;
/// A cell with less than this between its two heights cannot be pressed; a press this shallow is none.
const LEAST: f64 = 0.05;
/// The least an amount grows by.
const STEP: f64 = 0.005;
/// A tire presses this far to each side of its lowest line, of its radius.
const REACH: f64 = 0.7;
/// How much of a cell's size is left out at each edge, and the least half of it that counts.
const CELL_EDGE: f64 = 0.05;
const CELL_HALF: f64 = 0.01;
/// Half the width of a hull point's press.
const POINT: f64 = 0.25;
/// A tire or point that went this far since the last picture was put there, and pressed nothing on the way.
const JUMP: f64 = 20.0;
const MOST_STEPS: f64 = 1000.0;
/// A cell takes at least this share of its deepest neighbour's amount.
const SPREAD: f64 = 0.5;
/// A triangle standing this far over a pressed cell is pushed down, to this far under what pressed it.
const OVER: f64 = 0.01;
const UNDER: f64 = 0.05;

fn place_key(p: &[f32; 3]) -> [i64; 3] {
    p.map(|v| (v as f64 * 512.0 + 0.5).floor() as i64)
}

/// Gives the meshes' vertices their crushed places, by where each is (`places`: a model's own places and crushed ones).
pub fn crushed_places(meshes: &mut [CrushMesh], places: &[([f32; 3], [f32; 3])]) {
    let mut by_place: HashMap<[i64; 3], [f32; 3]> = HashMap::new();
    for (own, flat) in places {
        by_place.entry(place_key(own)).or_insert(*flat);
    }
    for m in meshes {
        m.crushed = m.positions.as_chunks::<3>().0.iter().flat_map(|p| by_place.get(&place_key(p)).copied().unwrap_or(*p)).collect();
    }
}

/// A corner of a polygon: its place, and its shares of its triangle's three vertices.
type Corner = [f64; 6];

/// A polygon cut to the side of `at` along `axis` that `sign` says.
fn cut(polygon: &[Corner], axis: usize, at: f64, sign: f64) -> Vec<Corner> {
    let mut out = Vec::with_capacity(polygon.len() + 1);
    for (i, p) in polygon.iter().enumerate() {
        let q = &polygon[(i + 1) % polygon.len()];
        let (a, b) = ((p[axis] - at) * sign, (q[axis] - at) * sign);
        if a >= 0.0 {
            out.push(*p);
        }
        if (a > 0.0 && b < 0.0) || (a < 0.0 && b > 0.0) {
            let t = a / (a - b);
            out.push(std::array::from_fn(|k| p[k] + (q[k] - p[k]) * t));
        }
    }
    out
}

/// The cells over a car.
#[derive(Clone, Copy)]
struct Cells {
    min: [f64; 3],
    max: [f64; 3],
    nx: usize,
    nz: usize,
    dx: f64,
    dz: f64,
}

impl Cells {
    fn column(&self, x: f64) -> usize {
        ((x - self.min[0]) / self.dx).floor().clamp(0.0, self.nx as f64 - 1.0) as usize
    }
    fn row(&self, z: f64) -> usize {
        ((z - self.min[2]) / self.dz).floor().clamp(0.0, self.nz as f64 - 1.0) as usize
    }
    /// `visit(cell, piece)` for each cell a triangle reaches over; the outermost cells take what stands past them.
    fn over(&self, corners: [Corner; 3], mut visit: impl FnMut(usize, &[Corner])) {
        let range = |k: usize| corners.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), c| (lo.min(c[k]), hi.max(c[k])));
        let ((x0, x1), (z0, z1)) = (range(0), range(2));
        for k in self.row(z0)..=self.row(z1) {
            for i in self.column(x0)..=self.column(x1) {
                let mut piece = corners.to_vec();
                if i > 0 { piece = cut(&piece, 0, self.min[0] + i as f64 * self.dx, 1.0); }
                if i < self.nx - 1 { piece = cut(&piece, 0, self.min[0] + (i + 1) as f64 * self.dx, -1.0); }
                if k > 0 { piece = cut(&piece, 2, self.min[2] + k as f64 * self.dz, 1.0); }
                if k < self.nz - 1 { piece = cut(&piece, 2, self.min[2] + (k + 1) as f64 * self.dz, -1.0); }
                if piece.len() > 2 {
                    visit(k * self.nx + i, &piece);
                }
            }
        }
    }
}

/// A triangle's piece over a cell: its three places, and each corner's shares of them.
struct Piece {
    v: [u32; 3],
    corners: Vec<[f64; 3]>,
}

/// What never changes of a car: every car of one model shares it.
struct Fixed {
    cells: Cells,
    /// Each place's own and crushed position, and how much it takes of the cells round it.
    own: Vec<[f64; 3]>,
    flat: Vec<[f64; 3]>,
    shares: Vec<Vec<(u32, f64)>>,
    /// Each mesh's vertices' places, and its normals' turner.
    meshes: Vec<(Vec<u32>, NormalTurner)>,
    /// The highest surface in each cell, and how far it can go down.
    top: Vec<f64>,
    depth: Vec<f64>,
    pieces: Vec<Vec<Piece>>,
    whole: f64,
}

/// One car (`createModelCrush`): its refined meshes, each with `crushed`, whose `positions` and `normals` are rewritten.
#[derive(Clone)]
pub struct ModelCrush {
    pub meshes: Vec<CrushMesh>,
    fixed: Arc<Fixed>,
    /// How far each cell is pressed and each place moved, 0 to 1.
    pressed: Vec<f64>,
    amounts: Vec<f64>,
    /// The cells pressed since the last look, with what each was.
    changed: Vec<(usize, f64)>,
    touched: bool,
    back: bool,
    share: f64,
    lost: f64,
}

impl ModelCrush {
    /// `None` with nothing to draw, or a mesh without its crushed places.
    pub fn new(meshes: Vec<CrushMesh>) -> Option<ModelCrush> {
        if meshes.iter().any(|m| m.crushed.len() != m.positions.len()) {
            return None;
        }
        let (mut min, mut max) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for p in meshes.iter().flat_map(|m| m.positions.as_chunks::<3>().0) {
            for k in 0..3 {
                min[k] = min[k].min(p[k] as f64);
                max[k] = max[k].max(p[k] as f64);
            }
        }
        if min[0] > max[0] {
            return None;
        }
        let count = |k: usize| (max[k] - min[k] + 0.5).floor().clamp(1.0, MOST_CELLS);
        let side = |k: usize| if max[k] > min[k] { (max[k] - min[k]) / count(k) } else { 1.0 };
        let cells = Cells { min, max, nx: count(0) as usize, nz: count(2) as usize, dx: side(0), dz: side(2) };

        // The vertices, one of each place: moved together, so that nothing comes apart.
        let mut known: HashMap<[i64; 3], u32> = HashMap::new();
        let (mut own, mut flat) = (Vec::new(), Vec::new());
        let mut turned = Vec::new();
        for m in &meshes {
            let place: Vec<u32> = m
                .positions
                .as_chunks::<3>()
                .0
                .iter()
                .zip(m.crushed.as_chunks::<3>().0)
                .map(|(p, c)| {
                    *known.entry(place_key(p)).or_insert_with(|| {
                        own.push(p.map(f64::from));
                        flat.push(c.map(f64::from));
                        own.len() as u32 - 1
                    })
                })
                .collect();
            let turn = NormalTurner::new(m, &place);
            turned.push((place, turn));
        }

        // The cells: the highest surface in each, intact and crushed, and the triangles' pieces over it.
        let n = cells.nx * cells.nz;
        let (mut top, mut low) = (vec![f64::NEG_INFINITY; n], vec![f64::NEG_INFINITY; n]);
        let mut pieces: Vec<Vec<Piece>> = (0..n).map(|_| Vec::new()).collect();
        for (m, (place, _)) in meshes.iter().zip(&turned) {
            for t in m.indices.as_chunks::<3>().0 {
                let v = t.map(|i| place[i as usize]);
                let corners = |from: &[[f64; 3]]| -> [Corner; 3] {
                    std::array::from_fn(|k| {
                        let p = from[v[k] as usize];
                        [p[0], p[1], p[2], f64::from(k == 0), f64::from(k == 1), f64::from(k == 2)]
                    })
                };
                cells.over(corners(&flat), |c, piece| low[c] = piece.iter().fold(low[c], |y, p| y.max(p[1])));
                cells.over(corners(&own), |c, piece| {
                    top[c] = piece.iter().fold(top[c], |y, p| y.max(p[1]));
                    pieces[c].push(Piece { v, corners: piece.iter().map(|p| [p[3], p[4], p[5]]).collect() });
                });
            }
        }
        let depth: Vec<f64> = top.iter().zip(&low).map(|(t, l)| if *l > f64::NEG_INFINITY && t - l >= LEAST { t - l } else { 0.0 }).collect();

        // How much each vertex takes of the four cells round it: those that can be pressed share it.
        let shares = own
            .iter()
            .map(|p| {
                let (u, w) = ((p[0] - min[0]) / cells.dx - 0.5, (p[2] - min[2]) / cells.dz - 0.5);
                let (i, k) = (u.floor(), w.floor());
                let mut out: Vec<(u32, f64)> = Vec::new();
                for (a, b) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
                    let c = (k + b).clamp(0.0, cells.nz as f64 - 1.0) as usize * cells.nx + (i + a).clamp(0.0, cells.nx as f64 - 1.0) as usize;
                    let share = (if a > 0.0 { u - i } else { 1.0 - u + i }) * if b > 0.0 { w - k } else { 1.0 - w + k };
                    if depth[c] > 0.0 && share > 0.0 {
                        out.push((c as u32, share));
                    }
                }
                let sum: f64 = out.iter().map(|s| s.1).sum();
                out.iter_mut().for_each(|s| s.1 /= sum);
                out
            })
            .collect();
        let whole = depth.iter().sum::<f64>();
        let amounts = vec![0.0; own.len()];
        let fixed = Fixed { cells, own, flat, shares, meshes: turned, top, depth, pieces, whole: if whole > 0.0 { whole } else { 1.0 } };
        Some(ModelCrush { meshes, fixed: Arc::new(fixed), pressed: vec![0.0; n], amounts, changed: Vec::new(), touched: false, back: false, share: 0.0, lost: 0.0 })
    }

    /// The car's bounds before it was touched, its own frame.
    pub fn bounds(&self) -> ([f64; 3], [f64; 3]) {
        (self.fixed.cells.min, self.fixed.cells.max)
    }

    /// How much of what it can lose is gone, 0 to 1 (`cabLost`).
    pub fn cab_lost(&self) -> f64 {
        self.lost
    }

    fn press_cell(&mut self, n: usize, amount: f64) {
        let was = self.pressed[n];
        if amount > was + STEP || (amount >= 1.0 && was < 1.0) {
            if !self.changed.iter().any(|c| c.0 == n) {
                self.changed.push((n, was));
            }
            self.pressed[n] = amount;
        }
    }

    /// A cylinder lying along (`ax`, `az`), rising `lean` a foot of it, over the cells: `half` its half width, `radius` 0
    /// for a point.
    fn press_at(&mut self, at: [f64; 3], [ax, az, lean]: [f64; 3], half: f64, radius: f64) {
        let fixed = self.fixed.clone();
        let g = &fixed.cells;
        let (hx, hz) = ((g.dx / 2.0 - CELL_EDGE).max(CELL_HALF), (g.dz / 2.0 - CELL_EDGE).max(CELL_HALF));
        let (cell_along, cell_across) = (ax.abs() * hx + az.abs() * hz, az.abs() * hx + ax.abs() * hz);
        let reach = half + radius + g.dx + g.dz;
        if [0, 2].iter().any(|&k| at[k] < g.min[k] - reach || at[k] > g.max[k] + reach) {
            return;
        }
        for k in g.row(at[2] - reach)..=g.row(at[2] + reach) {
            for i in g.column(at[0] - reach)..=g.column(at[0] + reach) {
                let n = k * g.nx + i;
                if fixed.depth[n] <= 0.0 {
                    continue;
                }
                let (x, z) = (g.min[0] + (i as f64 + 0.5) * g.dx - at[0], g.min[2] + (k as f64 + 0.5) * g.dz - at[2]);
                let (along, across) = (x * ax + z * az, (x * az - z * ax).abs());
                if along.abs() > half + cell_along || across > REACH * radius + cell_across {
                    continue;
                }
                // Its lowest place over the cell.
                let off = (across - cell_across).max(0.0);
                let end = if lean > 0.0 { (along - cell_along).max(-half) } else { (along + cell_along).min(half) };
                let y = at[1] - (radius * radius - off * off).max(0.0).sqrt() + lean * end;
                self.touched |= y < fixed.top[n];
                if fixed.top[n] - y >= LEAST {
                    self.press_cell(n, ((fixed.top[n] - y) / fixed.depth[n]).clamp(0.0, 1.0));
                }
            }
        }
    }

    /// `press_at` at each place from `from` to `to`, no farther apart than half a cell.
    fn press_along(&mut self, from: Option<[f64; 3]>, to: [f64; 3], axis: [f64; 3], half: f64, radius: f64) {
        let from = from.unwrap_or(to);
        let gone = (0..3).map(|k| (to[k] - from[k]).powi(2)).sum::<f64>().sqrt();
        let half_cell = self.fixed.cells.dx.min(self.fixed.cells.dz) / 2.0;
        let steps = if gone < JUMP { (gone / half_cell).ceil().clamp(1.0, MOST_STEPS) } else { 1.0 };
        for s in 1..=steps as usize {
            let t = s as f64 / steps;
            self.press_at(std::array::from_fn(|k| if t < 1.0 { from[k] + (to[k] - from[k]) * t } else { to[k] }), axis, half, radius);
        }
    }

    /// A tire as drawn, this frame (`press`).
    pub fn press(&mut self, t: &Tire) {
        let level = t.axle[0].hypot(t.axle[2]);
        // Not a wheel lying on its side.
        if level >= 0.3 {
            self.press_along(t.from, t.hub, [t.axle[0] / level, t.axle[2] / level, t.axle[1] / level], t.width / 2.0 * level, t.radius);
        }
    }

    /// A hull point, this frame (`pressPoint`).
    pub fn press_point(&mut self, at: [f64; 3], from: Option<[f64; 3]>) {
        self.press_along(from, at, [1.0, 0.0, 0.0], POINT, 0.0);
    }

    /// Whole again at the next `update`, but for the crush it gives (`reset`).
    pub fn reset(&mut self) {
        self.back |= self.share > 0.0 || self.lost > 0.0;
    }

    /// The crush the simulation says, 0 to 1 (`update`): rewrites the meshes where anything changed, and what was lost
    /// since the last call; `None` when nothing changed.
    pub fn update(&mut self, share: f64) -> Option<Lost> {
        let now = share.clamp(0.0, 1.0);
        if self.back || now < self.share - 1e-6 {
            // Back in time, or a new race: whole again, but for what the simulation says, evenly.
            self.back = false;
            self.pressed.fill(now);
            self.amounts.fill(0.0);
            self.changed = (0..self.pressed.len()).map(|n| (n, now)).collect();
        } else if now > self.share + 1e-6 && !self.touched {
            // Crushed with nothing seen on it (a film skipped forward): evenly too.
            for n in 0..self.pressed.len() {
                self.press_cell(n, now);
            }
        }
        self.share = now;
        self.touched = false;
        if self.changed.is_empty() {
            return None;
        }
        self.settle();
        self.write();
        let (f, g) = (&self.fixed, &self.fixed.cells);
        let middle = (g.min[1] + g.max[1]) / 2.0;
        let mut lost = Lost { volume: 0.0, cab_volume: 0.0, pos: [0.0; 3] };
        for (n, was) in std::mem::take(&mut self.changed) {
            if f.depth[n] <= 0.0 {
                continue;
            }
            let v = (self.pressed[n] - was) * f.depth[n] * g.dx * g.dz;
            lost.volume += v;
            if f.top[n] > middle {
                lost.cab_volume += v;
            }
            lost.pos[0] += (g.min[0] + ((n % g.nx) as f64 + 0.5) * g.dx) * v;
            lost.pos[1] += (f.top[n] - self.pressed[n] * f.depth[n]) * v;
            lost.pos[2] += (g.min[2] + ((n / g.nx) as f64 + 0.5) * g.dz) * v;
        }
        if lost.volume > 0.0 {
            lost.pos = lost.pos.map(|v| v / lost.volume);
        }
        self.lost = self.pressed.iter().zip(&f.depth).map(|(p, d)| p * d).sum::<f64>() / f.whole;
        Some(lost)
    }

    /// The amounts of the vertices from the cells', and what stands over a pressed cell pushed down.
    fn settle(&mut self) {
        let f = &*self.fixed;
        let (nx, nz) = (f.cells.nx, f.cells.nz);
        let smooth: Vec<f64> = (0..nx * nz)
            .map(|n| {
                let (i, k) = (n % nx, n / nx);
                let mut most = 0.0f64;
                for b in k.saturating_sub(1)..=(k + 1).min(nz - 1) {
                    for a in i.saturating_sub(1)..=(i + 1).min(nx - 1) {
                        most = most.max(self.pressed[b * nx + a]);
                    }
                }
                self.pressed[n].max(SPREAD * most)
            })
            .collect();
        for (amount, shares) in self.amounts.iter_mut().zip(&f.shares) {
            let a: f64 = shares.iter().map(|&(n, share)| smooth[n as usize] * share).sum();
            *amount = amount.max(a.min(1.0));
        }
        for &(n, _) in &self.changed {
            let roof = f.top[n] - self.pressed[n] * f.depth[n];
            for piece in &f.pieces[n] {
                let v = piece.v.map(|p| p as usize);
                for _ in 0..3 {
                    let y = v.map(|p| f.own[p][1] + (f.flat[p][1] - f.own[p][1]) * self.amounts[p]);
                    let (mut high, mut w) = (f64::NEG_INFINITY, [0.0f64; 3]);
                    for c in &piece.corners {
                        let h = c[0] * y[0] + c[1] * y[1] + c[2] * y[2];
                        if h > high {
                            (high, w) = (h, *c);
                        }
                    }
                    if high <= roof + OVER {
                        break;
                    }
                    // The corners nearest the highest place go farthest.
                    let most = w[0].max(w[1]).max(w[2]);
                    let pull = w.map(|c| c * c / (most * most));
                    let gain: f64 = (0..3).filter(|&k| self.amounts[v[k]] < 1.0).map(|k| w[k] * pull[k] * (f.own[v[k]][1] - f.flat[v[k]][1])).sum();
                    if gain.is_nan() || gain <= 1e-6 {
                        break;
                    }
                    let push = (high - roof + UNDER) / gain;
                    for k in 0..3 {
                        self.amounts[v[k]] = (self.amounts[v[k]] + push * pull[k]).min(1.0);
                    }
                }
            }
        }
    }

    fn write(&mut self) {
        let f = &*self.fixed;
        for (mesh, (place, turn)) in self.meshes.iter_mut().zip(&f.meshes) {
            for (p, &at) in mesh.positions.as_chunks_mut::<3>().0.iter_mut().zip(place) {
                let (a, b, t) = (f.own[at as usize], f.flat[at as usize], self.amounts[at as usize]);
                *p = std::array::from_fn(|k| if t > 0.0 { (a[k] + (b[k] - a[k]) * t) as f32 } else { a[k] as f32 });
            }
            turn.turn(mesh);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::car_crush::{refine_car_to, tests::cuboid};

    /// A 6 by 5 by 16 ft box whose top goes down to 1.5 ft.
    pub(crate) fn car() -> ModelCrush {
        let mut mesh = [cuboid([-3.0, 0.0, -8.0], [3.0, 5.0, 8.0])];
        let corners = |y: f32| [-3.0f32, 3.0].into_iter().flat_map(move |x| [-8.0f32, 8.0].map(|z| [x, y, z]));
        let places: Vec<_> = corners(0.0).map(|p| (p, p)).chain(corners(5.0).map(|p| (p, [p[0], 1.5, p[2]]))).collect();
        crushed_places(&mut mesh, &places);
        ModelCrush::new(refine_car_to(&[mesh.to_vec()], 1, EDGE).pop().unwrap()).unwrap()
    }
    fn top_at(c: &ModelCrush, x: f32, z: f32, r: f32) -> f32 {
        c.meshes.iter().flat_map(|m| m.positions.as_chunks::<3>().0).filter(|p| (p[0] - x).abs() < r && (p[2] - z).abs() < r).map(|p| p[1]).fold(f32::MIN, f32::max)
    }
    fn tire(bottom: f64, z: f64, from: Option<[f64; 3]>) -> Tire {
        Tire { hub: [0.0, bottom + 3.0, z], axle: [1.0, 0.0, 0.0], radius: 3.0, width: 2.0, from }
    }

    #[test]
    fn splitting_a_mesh_splits_its_crushed_places_alike() {
        let c = car();
        assert_eq!(c.meshes[0].crushed.len(), c.meshes[0].positions.len());
        for (p, f) in c.meshes[0].positions.as_chunks::<3>().0.iter().zip(c.meshes[0].crushed.as_chunks::<3>().0) {
            assert!((f[1] - p[1] / 5.0 * 1.5).abs() < 1e-5);
        }
    }

    #[test]
    fn a_tire_presses_the_metal_down_to_itself_and_the_dent_stays() {
        let mut c = car();
        assert_eq!(c.update(0.0), None);
        c.press(&tire(3.0, 5.0, None));
        let lost = c.update(0.0).unwrap();
        assert!(lost.volume > 0.0 && (lost.pos[2] - 5.0).abs() < 1.0);
        let under = top_at(&c, 0.0, 5.0, 0.8);
        assert!(under < 3.3 && under > 2.5, "{under}");
        assert_eq!(top_at(&c, 0.0, -6.0, 0.8), 5.0);
        for bottom in [3.0, 4.5] {
            c.press(&tire(bottom, 5.0, None));
            assert_eq!(c.update(0.0), None);
        }
        assert!(c.cab_lost() > 0.0 && c.cab_lost() < 0.5);
    }

    #[test]
    fn a_tires_whole_way_is_pressed_and_never_past_the_crushed_shape() {
        let mut c = car();
        c.press(&tire(-2.0, 7.0, Some([0.0, 1.0, -7.0])));
        c.update(1.0);
        for z in [-6.0, -2.0, 2.0, 6.0] {
            assert!((top_at(&c, 0.0, z, 0.5) - 1.5).abs() < 0.05);
        }
        assert!(c.meshes[0].positions.iter().zip(&c.meshes[0].crushed).skip(1).step_by(3).all(|(p, f)| *p >= f - 1e-5));
        let mut put = car();
        put.press(&tire(1.0, 6.0, Some([0.0, 1.0, -20.0])));
        put.update(0.0);
        assert_eq!(top_at(&put, 0.0, -6.0, 0.8), 5.0);
    }

    #[test]
    fn a_hull_point_presses_a_narrow_place() {
        let mut c = car();
        c.press_point([0.5, 3.0, 0.5], None);
        assert!(c.update(0.0).unwrap().volume > 0.0);
        assert!(top_at(&c, 0.5, 0.5, 0.8) < 4.5);
        assert_eq!(top_at(&c, 0.0, 6.0, 0.8), 5.0);
    }

    #[test]
    fn crushed_unseen_it_goes_down_evenly_and_back_in_time_it_is_whole() {
        let mut c = car();
        let first = c.meshes.clone();
        c.update(0.5);
        assert!((top_at(&c, 0.0, 0.0, 0.8) - 3.25).abs() < 1e-4 && (c.cab_lost() - 0.5).abs() < 1e-9);
        c.update(0.0);
        assert_eq!(c.meshes[0].positions, first[0].positions);
    }
}
