//! Realistic car crushing, ported from OpenMTM2 `src/game/car-crush.js`: what a top-crush car looks like as trucks drive
//! over it. The shapes and figures here are the ports' own. The game plays a two-frame model by how far the cab is
//! crushed (`keyframe_spline::crush_weights`); the simulation keeps that crush, a height for the whole roof, and nothing
//! here changes it.
//!
//! A car's body and cab are split into small triangles (`refine_meshes`), and a map over the car keeps how low the tires
//! as drawn have pressed each place. From it and from the simulation's crush, `CarCrush` moves the vertices: the cab is
//! squashed down to what pressed it, the body dents by at most half its height, sides bulge and metal creases where
//! height was lost. It only ever goes down, until the crush itself goes back (a replay played backwards).
//!
//! Works in the car's frame: the body model's own, as the scene has it (feet, x right, y up, z to the car's rear).

use std::collections::HashMap;

/// The figures (`CAR_CRUSH`), feet unless said. The longest edge a car is split to, the most triangles a car, and all the
/// cars of a track together.
pub const EDGE: f64 = 0.75;
pub const MOST_TRIANGLES: f64 = 4000.0;
pub const ALL_TRIANGLES: f64 = 160_000.0;
/// The press map's spacing, and how steeply the metal rises away from where a tire pressed it (feet a foot).
const CELL: f64 = 0.5;
const SLOPE: f64 = 0.7;
/// The simulation's roof stops this far over the body (MTM2_PHYSICS.md 14.27.5), and the cab's lowest is this far.
const ROOF_GAP: f64 = 0.25;
const CAB_FLOOR: f64 = 0.12;
/// The share of the roof's fall that every place of it takes under a tire; the rest is where the tire is.
const SAG: f64 = 0.5;
/// How far a tire bites into the metal, below its own bottom, and how near over it counts as standing there: the
/// simulation's flat roof (`ROOF_GAP`) keeps a truck's tires that much over the body.
const BITE: f64 = 0.5;
/// How far the sides go out and the metal creases, a foot of height lost.
const BULGE: f64 = 0.35;
const SPREAD: f64 = 0.12;
const CREASE: f64 = 0.22;
/// A tire moving more than this between two pictures is taken at places between.
const STEP: f64 = 1.0;

/// The most of its height a cab can lose (`crushMost`): the roof stops 0.25 ft over the body (MTM2_PHYSICS.md 14.27.5).
pub fn crush_most(body_height: f64, cab_height: f64) -> f64 {
    if cab_height > 0.0 { (1.0 - (body_height + ROOF_GAP) / cab_height).max(0.0) } else { 0.0 }
}

/// A mesh of a car: x, y, z and u, v a vertex.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CrushMesh {
    pub positions: Vec<f32>,
    pub normals: Vec<f32>,
    pub uvs: Vec<f32>,
    /// Where each vertex is once the car is crushed, of a model that says so (`model_crush`); else empty.
    pub crushed: Vec<f32>,
    pub indices: Vec<u32>,
}

impl CrushMesh {
    /// A decoded model's loose triangles with each vertex once (`indexed`).
    pub fn from_loose(positions: &[f32], normals: &[f32], uvs: &[f32]) -> CrushMesh {
        let mut out = CrushMesh::default();
        let mut known: HashMap<[u32; 8], u32> = HashMap::new();
        for v in 0..positions.len() / 3 {
            let all = [positions[v * 3], positions[v * 3 + 1], positions[v * 3 + 2], normals[v * 3], normals[v * 3 + 1], normals[v * 3 + 2], uvs[v * 2], uvs[v * 2 + 1]];
            // -0 is 0, as the JS's text of a number has it.
            let index = *known.entry(all.map(|x| (x + 0.0).to_bits())).or_insert_with(|| {
                out.positions.extend_from_slice(&all[..3]);
                out.normals.extend_from_slice(&all[3..6]);
                out.uvs.extend_from_slice(&all[6..]);
                (out.positions.len() / 3 - 1) as u32
            });
            out.indices.push(index);
        }
        out
    }

    fn at(&self, v: u32) -> [f64; 3] {
        let i = v as usize * 3;
        [self.positions[i] as f64, self.positions[i + 1] as f64, self.positions[i + 2] as f64]
    }
}

fn split(mesh: &CrushMesh, edge: f64) -> CrushMesh {
    let long = edge * edge;
    let mut m = mesh.clone();
    for _ in 0..12 {
        let tris = std::mem::take(&mut m.indices);
        let mut middles: HashMap<(u32, u32), u32> = HashMap::new();
        let mut next = Vec::with_capacity(tris.len() * 2);
        for &[a, b, c] in tris.as_chunks::<3>().0 {
            let far = |m: &CrushMesh, a: u32, b: u32| {
                let (p, q) = (m.at(a), m.at(b));
                (p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2) > long
            };
            let (ab, bc, ca) = (far(&m, a, b), far(&m, b, c), far(&m, c, a));
            let mut middle = |a: u32, b: u32| {
                *middles.entry((a.min(b), a.max(b))).or_insert_with(|| {
                    let (i, j) = (a as usize, b as usize);
                    for k in 0..3 {
                        // The same number whichever triangle asks for it.
                        let p = ((m.positions[i * 3 + k] as f64 + m.positions[j * 3 + k] as f64) / 2.0) as f32;
                        m.positions.push(p);
                        let n = (m.normals[i * 3 + k] + m.normals[j * 3 + k]) / 2.0;
                        m.normals.push(n);
                    }
                    for k in 0..2 {
                        let t = (m.uvs[i * 2 + k] + m.uvs[j * 2 + k]) / 2.0;
                        m.uvs.push(t);
                    }
                    if !m.crushed.is_empty() {
                        for k in 0..3 {
                            let c = ((m.crushed[i * 3 + k] as f64 + m.crushed[j * 3 + k] as f64) / 2.0) as f32;
                            m.crushed.push(c);
                        }
                    }
                    (m.positions.len() / 3 - 1) as u32
                })
            };
            match u8::from(ab) + u8::from(bc) + u8::from(ca) {
                0 => next.extend([a, b, c]),
                3 => {
                    let (p, q, r) = (middle(a, b), middle(b, c), middle(c, a));
                    next.extend([a, p, r, p, b, q, r, q, c, p, q, r]);
                }
                1 => {
                    // Turned so that the long edge is the first.
                    let (x, y, z) = if ab { (a, b, c) } else if bc { (b, c, a) } else { (c, a, b) };
                    let k = middle(x, y);
                    next.extend([x, k, z, k, y, z]);
                }
                _ => {
                    // Turned so that the short edge is the last.
                    let (x, y, z) = if !ca { (a, b, c) } else if !ab { (b, c, a) } else { (c, a, b) };
                    let (p, q) = (middle(x, y), middle(y, z));
                    next.extend([p, y, q, x, p, q, x, q, z]);
                }
            }
        }
        m.indices = next;
        if middles.is_empty() {
            break;
        }
    }
    m
}

/// The meshes with every edge longer than `edge` split at its middle, over and over (`refineMeshes`). An edge is split by
/// its length alone, so two triangles that share one, in one mesh or two, still meet.
pub fn refine_meshes(meshes: &[CrushMesh], edge: f64) -> Vec<CrushMesh> {
    meshes.iter().map(|m| split(m, edge)).collect()
}

/// A car's parts (each a list of meshes) split as finely as `cars` cars on the track allow (`refineCar`).
pub fn refine_car(parts: &[Vec<CrushMesh>], cars: usize) -> Vec<Vec<CrushMesh>> {
    refine_car_to(parts, cars, EDGE)
}

/// `refine_car` with the longest edge to begin at.
pub fn refine_car_to(parts: &[Vec<CrushMesh>], cars: usize, edge: f64) -> Vec<Vec<CrushMesh>> {
    let most = MOST_TRIANGLES.min(ALL_TRIANGLES / cars.max(1) as f64);
    let mut edge = edge;
    loop {
        let out: Vec<Vec<CrushMesh>> = parts.iter().map(|m| refine_meshes(m, edge)).collect();
        let triangles: usize = out.iter().flatten().map(|m| m.indices.len() / 3).sum();
        if triangles as f64 <= most || edge > 20.0 {
            return out;
        }
        edge *= 1.4;
    }
}

/// A steady number from 0 to 1 at a whole place.
fn hash(x: i32, y: i32, z: i32) -> f64 {
    let mut h = x.wrapping_mul(374_761_393).wrapping_add(y.wrapping_mul(668_265_263)).wrapping_add(z.wrapping_mul(2_147_483_647));
    h = (h ^ ((h as u32) >> 13) as i32).wrapping_mul(1_274_126_177);
    f64::from((h ^ ((h as u32) >> 16) as i32) as u32) / 4_294_967_296.0
}

/// Smooth noise from 0 to 1, about a foot across.
fn noise(x: f64, y: f64, z: f64) -> f64 {
    let (i, j, k) = (x.floor(), y.floor(), z.floor());
    let s = |t: f64| t * t * (3.0 - 2.0 * t);
    let (u, v, w) = (s(x - i), s(y - j), s(z - k));
    let (i, j, k) = (i as i32, j as i32, k as i32);
    let mix = |a: f64, b: f64, t: f64| a + (b - a) * t;
    let row = |b: i32, c: i32| mix(hash(i, j + b, k + c), hash(i + 1, j + b, k + c), u);
    mix(mix(row(0, 0), row(1, 0), v), mix(row(0, 1), row(1, 1), v), w)
}

/// A tire as drawn, in the car's frame: `axle` a unit vector along its axle, `from` its hub at the last picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tire {
    pub hub: [f64; 3],
    pub axle: [f64; 3],
    pub radius: f64,
    pub width: f64,
    pub from: Option<[f64; 3]>,
}

/// What a car lost since the last look: cubic feet, those of the cab, and where in the car's frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lost {
    pub volume: f64,
    pub cab_volume: f64,
    pub pos: [f64; 3],
}

/// The press map's nodes over a car.
#[derive(Clone)]
struct Grid {
    min: [f64; 3],
    max: [f64; 3],
    nx: usize,
    nz: usize,
    dx: f64,
    dz: f64,
}

impl Grid {
    fn at(&self, field: &[f64], x: f64, z: f64) -> f64 {
        let u = ((x - self.min[0]) / self.dx).max(0.0).min(self.nx as f64 - 1.000001);
        let w = ((z - self.min[2]) / self.dz).max(0.0).min(self.nz as f64 - 1.000001);
        let (i, k) = (u as usize, w as usize);
        let (fu, fw, n) = (u - i as f64, w - k as f64, k * self.nx + i);
        (field[n] * (1.0 - fu) + field[n + 1] * fu) * (1.0 - fw) + (field[n + self.nx] * (1.0 - fu) + field[n + self.nx + 1] * fu) * fw
    }

    /// A part's top at each node (its own shape), -infinity off it; and the same with the nearest one there.
    fn tops(&self, meshes: &[CrushMesh], offset: [f64; 3]) -> Tops {
        let (nx, nz) = (self.nx, self.nz);
        let mut top = vec![f64::NEG_INFINITY; nx * nz];
        for mesh in meshes {
            for t in mesh.indices.as_chunks::<3>().0 {
                let [a, b, c] = t.map(|v| {
                    let p = mesh.at(v);
                    [p[0] + offset[0], p[1] + offset[1], p[2] + offset[2]]
                });
                let area = (b[0] - a[0]) * (c[2] - a[2]) - (c[0] - a[0]) * (b[2] - a[2]);
                if area.abs() < 1e-9 {
                    continue;
                }
                let range = |k: usize, d: f64, n: usize| {
                    let (lo, hi) = (a[k].min(b[k]).min(c[k]), a[k].max(b[k]).max(c[k]));
                    let first = ((lo - self.min[k]) / d - 1e-6).ceil().max(0.0) as usize;
                    let last = ((hi - self.min[k]) / d + 1e-6).floor().min(n as f64 - 1.0);
                    first..(last + 1.0).max(0.0) as usize
                };
                for k in range(2, self.dz, nz) {
                    for i in range(0, self.dx, nx) {
                        let (x, z) = (self.min[0] + i as f64 * self.dx, self.min[2] + k as f64 * self.dz);
                        let u = ((x - a[0]) * (c[2] - a[2]) - (c[0] - a[0]) * (z - a[2])) / area;
                        let w = ((b[0] - a[0]) * (z - a[2]) - (x - a[0]) * (b[2] - a[2])) / area;
                        if u < -1e-4 || w < -1e-4 || u + w > 1.0 + 1e-4 {
                            continue;
                        }
                        let n = k * nx + i;
                        top[n] = top[n].max(a[1] + u * (b[1] - a[1]) + w * (c[1] - a[1]));
                    }
                }
            }
        }
        let mut filled = top.clone();
        let none = |y: f64| y == f64::NEG_INFINITY;
        let mut again = filled.iter().any(|y| !none(*y));
        while again {
            again = false;
            let was = filled.clone();
            for n in 0..was.len() {
                if !none(was[n]) {
                    continue;
                }
                let (i, k) = (n % nx, n / nx);
                let mut near = f64::NEG_INFINITY;
                if i > 0 { near = near.max(was[n - 1]); }
                if i < nx - 1 { near = near.max(was[n + 1]); }
                if k > 0 { near = near.max(was[n - nx]); }
                if k < nz - 1 { near = near.max(was[n + nx]); }
                if !none(near) {
                    filled[n] = near;
                    again = true;
                }
            }
        }
        Tops { top, filled }
    }
}

#[derive(Clone)]
struct Tops {
    top: Vec<f64>,
    filled: Vec<f64>,
}

/// One place of a part, whose vertices are moved together so that nothing comes apart.
#[derive(Clone)]
struct Place {
    at: [f64; 3],
    /// The way out from the car there, level (0 where it faces up or down).
    out: [f64; 2],
}

/// A mesh's own vertices, and which place each is.
#[derive(Clone)]
struct Dented {
    first: Vec<f32>,
    place: Vec<u32>,
    turn: NormalTurner,
}

/// A mesh whose vertices are about to move, by the place each is at (vertices at one place move together): `turn` after
/// they have rewrites its normals, each turned as the faces round it turned (`normalTurner`). Where nothing moved it is
/// the model's own.
#[derive(Clone)]
pub(crate) struct NormalTurner {
    first: Vec<f32>,
    /// Which of the faces' directions at its place each vertex has, and how many there are.
    facing: Vec<u32>,
    facings: usize,
    flat: Vec<[f64; 3]>,
}

impl NormalTurner {
    pub(crate) fn new(mesh: &CrushMesh, place: &[u32]) -> NormalTurner {
        let mut facings: HashMap<(u32, [i64; 3]), u32> = HashMap::new();
        let facing: Vec<u32> = place
            .iter()
            .zip(mesh.normals.as_chunks::<3>().0)
            .map(|(&at, m)| {
                let next = facings.len() as u32;
                *facings.entry((at, m.map(|v| (v as f64 * 32.0 + 0.5).floor() as i64))).or_insert(next)
            })
            .collect();
        let flat = face_normals(&mesh.positions, &mesh.indices, &facing, facings.len());
        NormalTurner { first: mesh.normals.clone(), facing, facings: facings.len(), flat }
    }

    pub(crate) fn turn(&self, mesh: &mut CrushMesh) {
        let now = face_normals(&mesh.positions, &mesh.indices, &self.facing, self.facings);
        for (v, n) in mesh.normals.as_chunks_mut::<3>().0.iter_mut().enumerate() {
            let f = self.facing[v] as usize;
            let own: [f32; 3] = std::array::from_fn(|k| self.first[v * 3 + k]);
            let t: [f64; 3] = std::array::from_fn(|k| own[k] as f64 + now[f][k] - self.flat[f][k]);
            let l = (t[0] * t[0] + t[1] * t[1] + t[2] * t[2]).sqrt();
            *n = if l > 1e-6 { t.map(|v| (v / l) as f32) } else { own };
        }
    }
}

fn face_normals(positions: &[f32], indices: &[u32], facing: &[u32], facings: usize) -> Vec<[f64; 3]> {
    let mut out = vec![[0.0f64; 3]; facings];
    let at = |v: u32, k: usize| positions[v as usize * 3 + k] as f64;
    for t in indices.as_chunks::<3>().0 {
        let u: [f64; 3] = std::array::from_fn(|k| at(t[1], k) - at(t[0], k));
        let v: [f64; 3] = std::array::from_fn(|k| at(t[2], k) - at(t[0], k));
        let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        for &c in t {
            let f = &mut out[facing[c as usize] as usize];
            for k in 0..3 {
                f[k] += n[k];
            }
        }
    }
    for n in &mut out {
        let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if l > 0.0 {
            *n = n.map(|v| v / l);
        }
    }
    out
}

#[derive(Clone)]
struct Part {
    is_cab: bool,
    places: Vec<Place>,
    dented: Vec<Dented>,
}

/// One car (`createCarCrush`): its two parts' refined meshes, whose `positions` and `normals` are rewritten as it is
/// crushed.
#[derive(Clone)]
pub struct CarCrush {
    pub body: Vec<CrushMesh>,
    pub cab: Vec<CrushMesh>,
    grid: Grid,
    body_top: f64,
    body_mid: f64,
    cab_top: f64,
    cab_floor: f64,
    /// How much of a cab's height above the body is left at the full crush.
    flat: f64,
    body_tops: Option<Tops>,
    cab_tops: Option<Tops>,
    /// The lowest a tire has pressed each node, and how far each part is pressed there (0 as it is, 1 to its floor).
    pressed: Vec<f64>,
    body_press: Vec<f64>,
    cab_press: Vec<f64>,
    /// The drawn top at each node, for the volume lost.
    height: Vec<f64>,
    parts: Vec<Part>,
    share: f64,
    sag: f64,
    dirty: bool,
    /// A tire stands on the cab, not only on the body.
    tire_on_it: bool,
    back: bool,
    touched: bool,
    cab_lost: f64,
}

fn bounds_of(meshes: &[CrushMesh], offset: [f64; 3]) -> Option<([f64; 3], [f64; 3])> {
    let (mut min, mut max) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for p in meshes.iter().flat_map(|m| m.positions.as_chunks::<3>().0) {
        for k in 0..3 {
            min[k] = min[k].min(p[k] as f64 + offset[k]);
            max[k] = max[k].max(p[k] as f64 + offset[k]);
        }
    }
    (min[0] <= max[0]).then_some((min, max))
}

impl CarCrush {
    /// A car from its parts (either may be empty), `cab_offset` the cab's model's place in the body's frame. `None` with
    /// nothing to draw.
    pub fn new(body: Vec<CrushMesh>, cab: Vec<CrushMesh>, cab_offset: [f64; 3]) -> Option<CarCrush> {
        let (bb, cb) = (bounds_of(&body, [0.0; 3]), bounds_of(&cab, cab_offset));
        let any = bb.or(cb)?;
        let (a, b) = (bb.unwrap_or(any), cb.unwrap_or(any));
        let min: [f64; 3] = std::array::from_fn(|k| a.0[k].min(b.0[k]));
        let max: [f64; 3] = std::array::from_fn(|k| a.1[k].max(b.1[k]));
        let body_top = bb.map_or(b.0[1], |b| b.1[1]);
        let body_mid = bb.map_or(body_top, |b| (b.0[1] + b.1[1]) / 2.0);
        let cab_top = cb.map_or(body_top, |b| b.1[1]);
        let count = |k: usize| ((((max[k] - min[k]) / CELL).ceil() + 1.0) as usize).max(2);
        let (nx, nz) = (count(0), count(2));
        let grid = Grid { min, max, nx, nz, dx: (max[0] - min[0]) / (nx - 1) as f64, dz: (max[2] - min[2]) / (nz - 1) as f64 };
        let body_tops = bb.map(|_| grid.tops(&body, [0.0; 3]));
        let cab_tops = cb.map(|_| grid.tops(&cab, cab_offset));
        let mut parts = Vec::new();
        for (meshes, offset, is_cab) in [(&body, [0.0; 3], false), (&cab, cab_offset, true)] {
            if meshes.is_empty() {
                continue;
            }
            let mut places: Vec<Place> = Vec::new();
            let mut known: HashMap<[i64; 3], u32> = HashMap::new();
            let mut dented = Vec::new();
            for mesh in meshes {
                let n = mesh.positions.len() / 3;
                let mut place = Vec::with_capacity(n);
                for (p, m) in mesh.positions.as_chunks::<3>().0.iter().zip(mesh.normals.as_chunks::<3>().0) {
                    let key = p.map(|v| (v as f64 * 512.0 + 0.5).floor() as i64);
                    let at = *known.entry(key).or_insert_with(|| {
                        places.push(Place { at: std::array::from_fn(|k| p[k] as f64 + offset[k]), out: [0.0; 2] });
                        places.len() as u32 - 1
                    });
                    place.push(at);
                    let o = &mut places[at as usize].out;
                    o[0] += m[0] as f64;
                    o[1] += m[2] as f64;
                }
                let turn = NormalTurner::new(mesh, &place);
                dented.push(Dented { first: mesh.positions.clone(), place, turn });
            }
            for p in &mut places {
                let l = p.out[0].hypot(p.out[1]);
                p.out = if l > 1e-3 { p.out.map(|v| v / l) } else { [0.0; 2] };
            }
            parts.push(Part { is_cab, places, dented });
        }
        let nodes = nx * nz;
        let mut car = CarCrush {
            body, cab, grid, body_top, body_mid, cab_top,
            cab_floor: body_top + CAB_FLOOR,
            flat: if cab_top > body_top { (ROOF_GAP / (cab_top - body_top)).min(1.0) } else { 1.0 },
            body_tops, cab_tops,
            pressed: vec![f64::INFINITY; nodes],
            body_press: vec![0.0; nodes],
            cab_press: vec![0.0; nodes],
            height: Vec::new(),
            parts,
            share: 0.0, sag: 0.0, dirty: false, tire_on_it: false, back: false, touched: false, cab_lost: 0.0,
        };
        car.height = car.node_heights();
        Some(car)
    }

    /// The car's bounds before it was touched, its own frame.
    pub fn bounds(&self) -> ([f64; 3], [f64; 3]) {
        (self.grid.min, self.grid.max)
    }

    /// How much of the cab's height is gone, over all of it, 0 to 1 (`cabLost`).
    pub fn cab_lost(&self) -> f64 {
        self.cab_lost
    }

    fn cab_left(&self) -> f64 {
        1.0 - self.sag * (1.0 - self.flat)
    }

    /// The cab's height at `y` after the roof's fall, and before the tires.
    fn fallen(&self, y: f64) -> f64 {
        if y > self.body_top { self.body_top + (y - self.body_top) * self.cab_left() } else { y }
    }

    fn node_heights(&self) -> Vec<f64> {
        (0..self.pressed.len())
            .map(|n| {
                let under = self.body_tops.as_ref().map_or(0.0, |t| self.body_press[n] * (t.filled[n] - self.body_mid).max(0.0));
                let mut y = self.body_tops.as_ref().map_or(f64::NEG_INFINITY, |t| t.top[n] - under);
                if let Some(t) = self.cab_tops.as_ref().filter(|t| t.top[n] > self.body_top) {
                    let top = self.fallen(t.top[n]);
                    y = y.max(top - (top - self.cab_floor).max(0.0) * self.cab_press[n] - under);
                }
                y
            })
            .collect()
    }

    /// A tire as drawn, this frame (`press`).
    pub fn press(&mut self, t: &Tire) {
        let (g, reach) = (&self.grid, t.radius + t.width / 2.0);
        if (0..3).step_by(2).any(|k| t.hub[k] < g.min[k] - reach || t.hub[k] > g.max[k] + reach) {
            return;
        }
        let gone = t.from.map_or(0.0, |f| (0..3).map(|k| (t.hub[k] - f[k]).powi(2)).sum::<f64>().sqrt());
        // A jump (put back on the track) is not a drive over what is between.
        let steps = if gone > STEP && gone < 20.0 { (gone / STEP).ceil() as usize } else { 1 };
        let level = t.axle[0].hypot(t.axle[2]);
        if level < 0.3 {
            return;
        }
        let (ax, az, lean, half) = (t.axle[0] / level, t.axle[2] / level, t.axle[1] / level, t.width / 2.0 * level);
        for s in 1..=steps {
            let part = s as f64 / steps as f64;
            let h = match t.from.filter(|_| steps > 1) {
                Some(f) => std::array::from_fn(|k| f[k] + (t.hub[k] - f[k]) * part),
                None => t.hub,
            };
            // A tire beside the car, or standing on the ground against it, presses nothing down.
            if h[1] - t.radius > self.cab_top || h[1] - t.radius < self.body_mid {
                continue;
            }
            for k in 0..g.nz {
                for i in 0..g.nx {
                    let (x, z) = (g.min[0] + i as f64 * g.dx - h[0], g.min[2] + k as f64 * g.dz - h[2]);
                    let (along, across) = (x * ax + z * az, x * az - z * ax);
                    if along.abs() > half || across.abs() >= t.radius {
                        continue;
                    }
                    let y = h[1] - (t.radius * t.radius - across * across).sqrt() + along * lean;
                    let n = k * g.nx + i;
                    if y > self.height[n] + BITE {
                        continue;
                    }
                    if self.cab_tops.as_ref().is_some_and(|t| t.top[n] > self.body_top) {
                        self.tire_on_it = true;
                    }
                    if y - BITE < self.pressed[n] - 0.01 {
                        self.pressed[n] = y - BITE;
                        self.dirty = true;
                        self.touched = true;
                    }
                }
            }
        }
    }

    /// Whole again at the next `update`, but for the crush it gives (`reset`).
    pub fn reset(&mut self) {
        self.back = self.touched || self.share > 0.0;
    }

    /// The crush the simulation says, 0 to 1 (`update`): rewrites the meshes where anything changed, and what was lost
    /// since the last call; `None` when nothing changed.
    pub fn update(&mut self, share: f64) -> Option<Lost> {
        let now = share.clamp(0.0, 1.0);
        if self.back || now < self.share - 1e-6 {
            // Back in time, or a new race: whole again, but for what the simulation says.
            self.back = false;
            self.touched = false;
            self.pressed.fill(f64::INFINITY);
            self.sag = now;
            self.dirty = true;
        } else if now > self.share {
            // Under a tire the roof falls by part of it and the tire does the rest; under a belly, or with nothing drawn
            // on it, by all.
            self.sag += (now - self.share) * if self.tire_on_it { SAG } else { 1.0 };
            self.dirty = true;
        }
        self.share = now;
        self.tire_on_it = false;
        if !std::mem::take(&mut self.dirty) {
            return None;
        }
        self.spread();
        self.write();
        let was = std::mem::take(&mut self.height);
        self.height = self.node_heights();
        let g = &self.grid;
        let mut lost = Lost { volume: 0.0, cab_volume: 0.0, pos: [0.0; 3] };
        for (n, (was, now)) in was.iter().zip(&self.height).enumerate() {
            let gone = was - now;
            // Off the car both are -infinity, and their difference is no number.
            if gone.is_nan() || gone <= 0.0 {
                continue;
            }
            let v = gone * g.dx * g.dz;
            lost.volume += v;
            if self.cab_tops.as_ref().is_some_and(|t| t.top[n] > self.body_top) {
                lost.cab_volume += v;
            }
            lost.pos[0] += (g.min[0] + (n % g.nx) as f64 * g.dx) * v;
            lost.pos[1] += now * v;
            lost.pos[2] += (g.min[2] + (n / g.nx) as f64 * g.dz) * v;
        }
        if lost.volume > 0.0 {
            lost.pos = lost.pos.map(|v| v / lost.volume);
        }
        Some(lost)
    }

    /// How far each part is pressed at each node: the metal round a pressed place is drawn down with it.
    fn spread(&mut self) {
        let g = &self.grid;
        let (nx, nz) = (g.nx, g.nz);
        let (diagonal, sideways, along) = (g.dx.hypot(g.dz) * SLOPE, g.dx * SLOPE, g.dz * SLOPE);
        let mut low = self.pressed.clone();
        let mut take = |n: usize, m: usize, rise: f64| low[n] = low[n].min(low[m] + rise);
        for n in 0..nx * nz {
            let (i, k) = (n % nx, n / nx);
            if i > 0 { take(n, n - 1, sideways); }
            if k > 0 {
                take(n, n - nx, along);
                if i > 0 { take(n, n - nx - 1, diagonal); }
                if i < nx - 1 { take(n, n - nx + 1, diagonal); }
            }
        }
        for n in (0..nx * nz).rev() {
            let (i, k) = (n % nx, n / nx);
            if i < nx - 1 { take(n, n + 1, sideways); }
            if k < nz - 1 {
                take(n, n + nx, along);
                if i > 0 { take(n, n + nx - 1, diagonal); }
                if i < nx - 1 { take(n, n + nx + 1, diagonal); }
            }
        }
        for (n, low) in low.iter().enumerate() {
            if let Some(t) = &self.body_tops {
                let top = t.filled[n];
                self.body_press[n] = if top > self.body_mid { ((top - low) / (top - self.body_mid)).clamp(0.0, 1.0) } else { 0.0 };
            }
            if let Some(t) = &self.cab_tops {
                let top = self.fallen(t.filled[n]);
                self.cab_press[n] = if top > self.cab_floor { ((top - low) / (top - self.cab_floor)).clamp(0.0, 1.0) } else { 0.0 };
            }
        }
    }

    /// Writes the vertices from the press map and the roof's fall.
    fn write(&mut self) {
        let (mut lost_now, mut lost_of) = (0.0, 0.0);
        for part in &self.parts {
            let mut moved = Vec::with_capacity(part.places.len());
            for p in &part.places {
                let o = p.at;
                let under = self.body_tops.as_ref().map_or(0.0, |t| self.grid.at(&self.body_press, o[0], o[2]) * (self.grid.at(&t.filled, o[0], o[2]) - self.body_mid).max(0.0));
                let ([mut x, mut y, mut z], mut h) = (o, 0.0);
                let over = part.is_cab && o[1] > self.body_top + 1e-6;
                if over {
                    let top = self.cab_tops.as_ref().map_or(self.body_top, |t| self.fallen(self.grid.at(&t.filled, o[0], o[2])));
                    y = self.fallen(o[1]);
                    if y > self.cab_floor {
                        y -= (y - self.cab_floor) * self.grid.at(&self.cab_press, o[0], o[2]) * 0.95;
                    }
                    y -= under;
                    h = ((o[1] - self.body_top) / ((top - self.body_top) / self.cab_left()).max(0.1)).clamp(0.0, 1.0);
                } else if let (false, true, Some(t)) = (part.is_cab, o[1] > self.body_mid + 1e-6, &self.body_tops) {
                    let top = self.grid.at(&t.filled, o[0], o[2]).max(self.body_mid + 0.1);
                    h = ((o[1] - self.body_mid) / (top - self.body_mid)).clamp(0.0, 1.0);
                    y -= under * h;
                }
                let lost = o[1] - y;
                if over {
                    lost_now += lost;
                    lost_of += o[1] - self.body_top;
                }
                if lost > 1e-4 {
                    // Out at the sides, most half way up, and a little at the top; and creased, more the more it lost.
                    let out = lost * (BULGE * 4.0 * h * (1.0 - h) + SPREAD * h) * (0.6 + 0.8 * noise(o[0] * 0.8, 3.0, o[2] * 0.8));
                    x += p.out[0] * out;
                    z += p.out[1] * out;
                    let fold = CREASE * lost.min(1.0);
                    let n1 = noise(o[0] * 1.3, o[1] * 1.3 + 17.0, o[2] * 1.3);
                    let n2 = noise(o[0] * 1.3 + 31.0, o[1] * 1.3, o[2] * 1.3);
                    let n3 = noise(o[0] * 1.3, o[1] * 1.3, o[2] * 1.3 + 47.0);
                    x += (n1 - 0.5) * fold;
                    z += (n3 - 0.5) * fold;
                    // A crease is a sharp line: the noise's middle, folded down.
                    y -= fold * (1.0 - (2.0 * n2 - 1.0).abs()) * h;
                    y = y.max(if part.is_cab { self.body_top - under + 0.04 } else { self.body_mid });
                }
                moved.push([x - o[0], y - o[1], z - o[2]]);
            }
            let meshes = if part.is_cab { &mut self.cab } else { &mut self.body };
            for (mesh, d) in meshes.iter_mut().zip(&part.dented) {
                for (v, p) in mesh.positions.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                    let m = moved[d.place[v] as usize];
                    *p = std::array::from_fn(|k| (d.first[v * 3 + k] as f64 + m[k]) as f32);
                }
                d.turn.turn(mesh);
            }
        }
        self.cab_lost = if lost_of > 0.0 { (lost_now / lost_of).clamp(0.0, 1.0) } else { 0.0 };
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A box as six faces with their own normals.
    pub(crate) fn cuboid(min: [f32; 3], max: [f32; 3]) -> CrushMesh {
        let mut m = CrushMesh::default();
        for axis in 0..3 {
            for side in [-1.0f32, 1.0] {
                let (u, v, first) = ((axis + 1) % 3, (axis + 2) % 3, m.positions.len() as u32 / 3);
                for (a, b) in [(0, 0), (1, 0), (1, 1), (0, 1)] {
                    let (mut p, mut n) = ([0.0; 3], [0.0; 3]);
                    p[axis] = if side > 0.0 { max[axis] } else { min[axis] };
                    p[u] = if a == 1 { max[u] } else { min[u] };
                    p[v] = if b == 1 { max[v] } else { min[v] };
                    n[axis] = side;
                    m.positions.extend(p);
                    m.normals.extend(n);
                    m.uvs.extend([a as f32, b as f32]);
                }
                m.indices.extend(if side > 0.0 { [0, 1, 2, 0, 2, 3] } else { [0, 2, 1, 0, 3, 2] }.map(|i| first + i));
            }
        }
        m
    }

    /// The stock wreck's sizes: a body 6.26 by 2 by 15 ft, and a cab that stands 1.66 ft over it.
    fn car() -> CarCrush {
        let mut parts = refine_car(&[vec![cuboid([-3.13, -1.0, -7.5], [3.13, 1.0, 7.5])], vec![cuboid([-2.7, -2.34, -3.0], [2.7, 1.66, 3.0])]], 1);
        let cab = parts.pop().unwrap();
        CarCrush::new(parts.pop().unwrap(), cab, [0.0, 1.0, 0.0]).unwrap()
    }

    fn top(meshes: &[CrushMesh], inside: impl Fn([f32; 3]) -> bool) -> f64 {
        meshes.iter().flat_map(|m| m.positions.as_chunks::<3>().0).filter(|p| inside(**p)).map(|p| p[1] as f64).fold(f64::NEG_INFINITY, f64::max)
    }

    /// A tire whose tread is at `y`, its axle across the car.
    fn tire(x: f64, y: f64, z: f64) -> Tire {
        Tire { hub: [x, y + 3.0, z], axle: [1.0, 0.0, 0.0], radius: 3.0, width: 2.0, from: None }
    }

    #[test]
    fn the_most_a_cab_can_lose() {
        assert_eq!(crush_most(2.0, 4.0), 0.4375);
        assert_eq!(crush_most(4.0, 4.0), 0.0);
        assert_eq!(crush_most(2.0, 0.0), 0.0);
    }

    #[test]
    fn a_split_mesh_has_no_long_edge_and_no_gaps() {
        let m = &refine_meshes(&[cuboid([-3.0, -1.0, -7.0], [3.0, 1.0, 7.0])], 0.75)[0];
        let mut edges: HashMap<[[i64; 3]; 2], u32> = HashMap::new();
        let mut area = 0.0;
        for t in m.indices.as_chunks::<3>().0 {
            let p = t.map(|v| m.at(v));
            let (u, w): ([f64; 3], [f64; 3]) = (std::array::from_fn(|k| p[1][k] - p[0][k]), std::array::from_fn(|k| p[2][k] - p[0][k]));
            area += ((u[1] * w[2] - u[2] * w[1]).powi(2) + (u[2] * w[0] - u[0] * w[2]).powi(2) + (u[0] * w[1] - u[1] * w[0]).powi(2)).sqrt() / 2.0;
            for k in 0..3 {
                let (a, b) = (p[k], p[(k + 1) % 3]);
                assert!((0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>().sqrt() <= 0.75 + 1e-6);
                let mut e = [a, b].map(|p| p.map(|v| (v * 1e4).round() as i64));
                e.sort();
                *edges.entry(e).or_default() += 1;
            }
        }
        assert!((area - 2.0 * (12.0 + 84.0 + 28.0)).abs() < 1e-3);
        assert!(edges.values().all(|n| *n == 2));
        let many = refine_car(&[vec![cuboid([-3.0, -1.0, -7.0], [3.0, 1.0, 7.0])]], 1000);
        assert!(many[0][0].indices.len() / 3 <= 160);
    }

    #[test]
    fn a_car_nothing_touched_keeps_its_shape() {
        let mut c = car();
        let was = c.cab.clone();
        c.press(&tire(0.0, 5.0, 0.0));
        assert_eq!(c.update(0.0), None);
        // Nor does a tire on the ground against it.
        c.press(&tire(4.0, -1.0, 0.0));
        assert_eq!(c.update(0.0), None);
        assert_eq!(c.cab, was);
    }

    #[test]
    fn the_full_crush_alone_brings_the_roof_to_a_quarter_foot() {
        let mut c = car();
        let whole = c.cab.clone();
        let lost = c.update(1.0).unwrap();
        assert!(lost.volume > 20.0 && (lost.volume - lost.cab_volume).abs() < 1e-9);
        let roof = top(&c.cab, |_| true) + 1.0;
        assert!(roof <= 1.25 + 1e-6 && roof > 1.05, "the roof is at {roof}");
        assert!(c.cab_lost() > 0.8);
        assert_eq!(c.update(1.0), None);
        assert!(c.update(0.0).is_some());
        assert_eq!(c.cab, whole);
    }

    #[test]
    fn one_wheel_leaves_a_track() {
        let mut c = car();
        let mut last = None;
        for k in 0..=15 {
            let z = -6.0 + 0.8 * k as f64;
            let t = Tire { from: last, ..tire(-1.8, 1.1, z) };
            last = Some(t.hub);
            c.press(&t);
            c.update((z + 6.0) / 12.0);
        }
        let under = top(&c.cab, |p| p[0] > -2.4 && p[0] < -1.2) + 1.0;
        let beside = top(&c.cab, |p| p[0] > 1.8) + 1.0;
        assert!(under < 1.25 && beside > under + 0.5, "{under} under it, {beside} beside it");
        for k in 0..=15 {
            c.press(&tire(1.8, 1.1, -6.0 + 0.8 * k as f64));
            c.update(1.0);
        }
        assert!(top(&c.cab, |p| p[0] > 1.8) + 1.0 < 1.25);
    }

    #[test]
    fn the_body_dents_where_a_tire_sinks_into_it_and_reset_takes_it_out() {
        let mut c = car();
        let whole = c.body.clone();
        c.press(&tire(0.0, 0.6, 5.5));
        let lost = c.update(0.0).unwrap();
        assert!(lost.volume > 0.0 && lost.pos[2] > 3.0);
        let dent = top(&c.body, |p| p[0].abs() < 0.5 && (p[2] - 5.5).abs() < 0.4);
        assert!(dent < 0.4 && dent >= 0.0, "the dent is at {dent}");
        assert!((top(&c.body, |p| p[2] < -5.0) - 1.0).abs() < 1e-6);
        assert!(c.body.iter().flat_map(|m| m.normals.as_chunks::<3>().0).all(|n| ((n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt() - 1.0).abs() < 1e-3));
        c.reset();
        c.update(0.0);
        assert_eq!(c.body, whole);
        c.reset();
        assert_eq!(c.update(0.0), None);
    }

    #[test]
    fn it_says_what_openmtm2_says() {
        // The same drive under Node (tests/car-crush.test.mjs's car): `NODE` is what it gives there.
        let mut c = car();
        c.press(&tire(-1.0, 1.1, 0.5));
        let lost = c.update(0.4).unwrap();
        let got = [lost.volume, lost.cab_volume, lost.pos[0], lost.pos[1], lost.pos[2], c.cab_lost(), top(&c.cab, |p| p[0] > 1.8)];
        for (a, b) in got.iter().zip(NODE) {
            assert!((a - b).abs() < 1e-5, "{got:?} against {NODE:?}");
        }
    }
    const NODE: [f64; 7] = [35.80477811751557, 35.80477811751557, -0.5638919214108102, 1.377220176546369, 0.31591532952513574, 0.4724101237488882, 1.3499325513839722];
}
