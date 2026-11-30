//! Community Patch 4 2.0.52.4's twin props (docs/CP4_ENGINE_UPDATES.md 12). Ports OpenMTM2 `src/worker/twin-props.js`
//! (`twinPropsHidden`, `doubledShare`). Pure.
//!
//! Two static props are twins when their padded world boxes overlap by at least 80 % of the smaller box and at least
//! 10 % of the lower-priority prop's face area is doubled by same-texture faces of the other (within 10 degrees and
//! 0.5 ft). The higher-priority twin is then not drawn at Normal and Complex detail; it still collides.
//!
//! Kept as the JS has it: the props' mesh positions are the decoded model's (scene frame, z mirrored) turned by the
//! box's game-frame matrix.

use std::collections::{HashMap, HashSet};

const OVERLAP: f64 = 0.8;
const DOUBLED: f64 = 0.1;
const ANGLE_DEG: f64 = 10.0;
const DISTANCE_FT: f64 = 0.5;
const PAD_FT: f64 = 0.5;

/// A static prop: its meshes' triangle corners and texture names, its row-major matrix, place and priority.
pub struct Prop<'a> {
    pub meshes: Vec<(&'a [f32], &'a str)>,
    pub matrix: [f64; 9],
    pub pos: [f64; 3],
    pub priority: f64,
}

struct Face<'a> {
    texture: &'a str,
    area: f64,
    normal: [f64; 3],
    centroid: [f64; 3],
    corners: [[f64; 3]; 3],
}

fn world(p: &Prop, q: &[f32], i: usize) -> [f64; 3] {
    let m = &p.matrix;
    std::array::from_fn(|r| p.pos[r] + m[r * 3] * q[i] as f64 + m[r * 3 + 1] * q[i + 1] as f64 + m[r * 3 + 2] * q[i + 2] as f64)
}

fn world_faces<'a>(p: &Prop<'a>) -> Vec<Face<'a>> {
    let mut faces = Vec::new();
    for &(q, texture) in &p.meshes {
        let mut i = 0;
        while i + 8 < q.len() {
            let (a, b, c) = (world(p, q, i), world(p, q, i + 3), world(p, q, i + 6));
            i += 9;
            let e1 = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
            let e2 = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
            let n = [e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0]];
            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            if !(len > 1e-9) {
                continue;
            }
            faces.push(Face {
                texture,
                area: len / 2.0,
                normal: n.map(|x| x / len),
                centroid: std::array::from_fn(|k| (a[k] + b[k] + c[k]) / 3.0),
                corners: [a, b, c],
            });
        }
    }
    faces
}

fn volume(lo: &[f64; 3], hi: &[f64; 3]) -> f64 {
    (hi[0] - lo[0]).max(0.0) * (hi[1] - lo[1]).max(0.0) * (hi[2] - lo[2]).max(0.0)
}

fn over_triangle(p: &[f64; 3], t: &[[f64; 3]; 3], n: &[f64; 3]) -> bool {
    let side = |u: &[f64; 3], v: &[f64; 3]| {
        let e = [v[0] - u[0], v[1] - u[1], v[2] - u[2]];
        let q = [p[0] - u[0], p[1] - u[1], p[2] - u[2]];
        let x = [e[1] * q[2] - e[2] * q[1], e[2] * q[0] - e[0] * q[2], e[0] * q[1] - e[1] * q[0]];
        x[0] * n[0] + x[1] * n[1] + x[2] * n[2]
    };
    let (s1, s2, s3) = (side(&t[0], &t[1]), side(&t[1], &t[2]), side(&t[2], &t[0]));
    (s1 >= -1e-6 && s2 >= -1e-6 && s3 >= -1e-6) || (s1 <= 1e-6 && s2 <= 1e-6 && s3 <= 1e-6)
}

fn doubled_share(low: &[Face], high: &[Face]) -> f64 {
    let cos = (ANGLE_DEG * std::f64::consts::PI / 180.0).cos();
    let mut by_texture: HashMap<&str, Vec<&Face>> = HashMap::new();
    for g in high {
        by_texture.entry(g.texture).or_default().push(g);
    }
    let (mut total, mut doubled) = (0.0, 0.0);
    for f in low {
        total += f.area;
        for g in by_texture.get(f.texture).map(Vec::as_slice).unwrap_or(&[]) {
            let dot = f.normal[0] * g.normal[0] + f.normal[1] * g.normal[1] + f.normal[2] * g.normal[2];
            if dot < cos {
                continue;
            }
            let d = (0..3).map(|k| (f.centroid[k] - g.centroid[k]) * g.normal[k]).sum::<f64>();
            if d.abs() > DISTANCE_FT || !over_triangle(&f.centroid, &g.corners, &g.normal) {
                continue;
            }
            doubled += f.area;
            break;
        }
    }
    if total > 0.0 { doubled / total } else { 0.0 }
}

/// The indexes of the props not to draw (each pair's higher-priority twin) (`twinPropsHidden`).
pub fn twin_props_hidden(props: &[Prop]) -> HashSet<usize> {
    let shapes: Vec<(bool, [f64; 3], [f64; 3])> = props
        .iter()
        .map(|p| {
            let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
            for &(q, _) in &p.meshes {
                let mut i = 0;
                while i + 2 < q.len() {
                    let v = world(p, q, i);
                    for r in 0..3 {
                        lo[r] = lo[r].min(v[r]);
                        hi[r] = hi[r].max(v[r]);
                    }
                    i += 3;
                }
            }
            (lo[0].is_finite(), lo.map(|v| v - PAD_FT), hi.map(|v| v + PAD_FT))
        })
        .collect();
    let mut faces: HashMap<usize, Vec<Face>> = HashMap::new();
    const CELL: f64 = 256.0;
    let mut cells: Vec<((i64, i64), Vec<usize>)> = Vec::new();
    let mut cell_at: HashMap<(i64, i64), usize> = HashMap::new();
    for (i, s) in shapes.iter().enumerate() {
        if !s.0 {
            continue;
        }
        for cx in (s.1[0] / CELL).floor() as i64..=(s.2[0] / CELL).floor() as i64 {
            for cz in (s.1[2] / CELL).floor() as i64..=(s.2[2] / CELL).floor() as i64 {
                let k = *cell_at.entry((cx, cz)).or_insert_with(|| {
                    cells.push(((cx, cz), Vec::new()));
                    cells.len() - 1
                });
                cells[k].1.push(i);
            }
        }
    }
    let mut hidden = HashSet::new();
    let mut seen = HashSet::new();
    for (_, list) in &cells {
        for x in 0..list.len() {
            for y in x + 1..list.len() {
                let (i, j) = (list[x], list[y]);
                if !seen.insert((i.min(j), i.max(j))) {
                    continue;
                }
                let (pi, pj) = (props[i].priority, props[j].priority);
                if pi == pj {
                    continue;
                }
                let (a, b) = (&shapes[i], &shapes[j]);
                let lo: [f64; 3] = std::array::from_fn(|k| a.1[k].max(b.1[k]));
                let hi: [f64; 3] = std::array::from_fn(|k| a.2[k].min(b.2[k]));
                let smaller = volume(&a.1, &a.2).min(volume(&b.1, &b.2));
                if !(smaller > 0.0) || volume(&lo, &hi) < OVERLAP * smaller {
                    continue;
                }
                let (low, high) = if pi < pj { (i, j) } else { (j, i) };
                for k in [low, high] {
                    faces.entry(k).or_insert_with(|| world_faces(&props[k]));
                }
                if doubled_share(&faces[&low], &faces[&high]) >= DOUBLED {
                    hidden.insert(high);
                }
            }
        }
    }
    hidden
}
