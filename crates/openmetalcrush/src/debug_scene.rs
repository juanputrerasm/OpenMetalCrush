//! The `--fixture` dev path's picture: a debug view built from a recorded session's init payload until the asset build
//! (omc-assets, the port of OpenMTM2's `src/worker/track-build.js`) is wired in. The height field as a terrain mesh
//! coloured by height, the level boxes as solid cuboids, trucks as a box with four wheels, the course as a line. It
//! fills the same scene types the real build will. Not a port: OpenMTM2 has no such view.

use omc_render::frame::to_scene_matrix;
use omc_render::{Material, MeshPart, PlacedModel, Placement, SceneLine, SceneMesh, TrackScene, TruckModel};
use omc_sim::{Session, SessionInit};
use openphotex_sim::mtm2::{create_level_box, terrain_height_at, Mtm2Terrain};

const CELL_FT: f64 = 32.0;
const CHUNK_CELLS: usize = 64;

/// The ground the cameras read on the main thread: the session's terrain, built again from the init.
pub fn terrain_of(init: &SessionInit) -> Option<Mtm2Terrain> {
    let cells = if init.world_cells == Some(512) { 512 } else { 256 };
    match (&init.heights_ft, &init.heights) {
        (Some(h), _) => openphotex_sim::mtm2::create_terrain_ft(h.clone(), init.water_level_ft, init.fine_ft.clone(), cells).ok(),
        (None, Some(h)) => openphotex_sim::mtm2::create_terrain(h.clone(), init.water_level_ft, 256).ok(),
        _ => None,
    }
}

fn height_colour(h: f64, lo: f64, hi: f64, water: Option<f64>) -> [f32; 3] {
    if water.is_some_and(|w| h < w) {
        return [0.55, 0.62, 0.45];
    }
    let t = ((h - lo) / (hi - lo).max(1.0)).clamp(0.0, 1.0) as f32;
    // Low green, middle brown, high grey-white.
    let stops = [[0.30, 0.52, 0.22], [0.55, 0.47, 0.30], [0.62, 0.58, 0.52], [0.92, 0.92, 0.92]];
    let x = t * 3.0;
    let i = (x.floor() as usize).min(2);
    let f = x - i as f32;
    std::array::from_fn(|k| stops[i][k] + (stops[i + 1][k] - stops[i][k]) * f)
}

fn push_tri(m: &mut SceneMesh, a: u32, b: u32, c: u32) {
    let p = |i: u32| [m.positions[i as usize * 3], m.positions[i as usize * 3 + 1], m.positions[i as usize * 3 + 2]];
    let (pa, pb, pc) = (p(a), p(b), p(c));
    let u = [pb[0] - pa[0], pb[1] - pa[1], pb[2] - pa[2]];
    let v = [pc[0] - pa[0], pc[1] - pa[1], pc[2] - pa[2]];
    // Counter-clockwise seen from above (+y in the scene).
    if u[2] * v[0] - u[0] * v[2] >= 0.0 {
        m.indices.extend_from_slice(&[a, b, c]);
    } else {
        m.indices.extend_from_slice(&[a, c, b]);
    }
}

/// The terrain in 64-cell chunks, each cell split along the sim's checkerboard diagonal.
fn terrain_meshes(t: &Mtm2Terrain, water: Option<f64>) -> Vec<SceneMesh> {
    let n = t.cells;
    let h = |col: usize, row: usize| terrain_height_at(t, (col % n) as f64 * CELL_FT, (row % n) as f64 * CELL_FT);
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for r in (0..n).step_by(4) {
        for c in (0..n).step_by(4) {
            let v = h(c, r);
            lo = lo.min(v);
            hi = hi.max(v);
        }
    }
    let sun = [0.45f64, 0.8, 0.4];
    let mut out = Vec::new();
    for cz in (0..n).step_by(CHUNK_CELLS) {
        for cx in (0..n).step_by(CHUNK_CELLS) {
            let mut m = SceneMesh::default();
            let side = CHUNK_CELLS + 1;
            for r in 0..side {
                for c in 0..side {
                    let (col, row) = (cx + c, cz + r);
                    let y = h(col, row);
                    m.positions.extend_from_slice(&[(col as f64 * CELL_FT) as f32, y as f32, -(row as f64 * CELL_FT) as f32]);
                    // A little light from the slope, so the shape reads.
                    let (dx, dz) = (h(col + 1, row) - h(col + n - 1, row), h(col, row + 1) - h(col, row + n - 1));
                    let nrm = [-dx / (2.0 * CELL_FT), 1.0, -dz / (2.0 * CELL_FT)];
                    let l = (nrm[0] * nrm[0] + 1.0 + nrm[2] * nrm[2]).sqrt();
                    let shade = (0.55 + 0.45 * ((nrm[0] * sun[0] + nrm[1] * sun[1] + nrm[2] * sun[2]) / l).max(0.0)) as f32;
                    let col3 = height_colour(y, lo, hi, water);
                    m.colors.extend_from_slice(&[(col3[0] * shade * 255.0) as u8, (col3[1] * shade * 255.0) as u8, (col3[2] * shade * 255.0) as u8, 255]);
                }
            }
            let at = |c: usize, r: usize| (r * side + c) as u32;
            for r in 0..CHUNK_CELLS {
                for c in 0..CHUNK_CELLS {
                    let (a, b, cc, d) = (at(c, r), at(c + 1, r), at(c + 1, r + 1), at(c, r + 1));
                    if (cx + c + cz + r) % 2 == 0 {
                        push_tri(&mut m, a, b, cc);
                        push_tri(&mut m, a, cc, d);
                    } else {
                        push_tri(&mut m, a, b, d);
                        push_tri(&mut m, b, cc, d);
                    }
                }
            }
            m.parts.push(MeshPart { first_index: 0, index_count: m.indices.len() as u32, material: Material::default() });
            out.push(m);
        }
    }
    if let Some(w) = water {
        // The water as one flat sheet over the world.
        let s = (n as f64 * CELL_FT) as f32;
        let y = w as f32;
        out.push(SceneMesh {
            positions: vec![0.0, y, 0.0, s, y, 0.0, s, y, -s, 0.0, y, -s],
            colors: [40u8, 90, 140, 255].repeat(4),
            indices: vec![0, 1, 2, 0, 2, 3],
            parts: vec![MeshPart { first_index: 0, index_count: 6, material: Material { double_sided: true, ..Default::default() } }],
            ..Default::default()
        });
    }
    out
}

/// A unit cube about the origin, each face shaded a little differently.
pub fn cube(color: [u8; 3]) -> SceneMesh {
    let mut m = SceneMesh::default();
    // Each face: its centre, its two edge directions, and its shade.
    type Face = ([f32; 3], [f32; 3], [f32; 3], f32);
    let faces: [Face; 6] = [
        ([0.0, 0.5, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0], 1.0),
        ([0.0, -0.5, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], 0.45),
        ([0.5, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0], 0.8),
        ([-0.5, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0], 0.65),
        ([0.0, 0.0, 0.5], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], 0.9),
        ([0.0, 0.0, -0.5], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], 0.7),
    ];
    for (c, u, v, shade) in faces {
        let base = (m.positions.len() / 3) as u32;
        for (su, sv) in [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)] {
            m.positions.extend_from_slice(&[c[0] + u[0] * su + v[0] * sv, c[1] + u[1] * su + v[1] * sv, c[2] + u[2] * su + v[2] * sv]);
            m.colors.extend_from_slice(&[(color[0] as f32 * shade) as u8, (color[1] as f32 * shade) as u8, (color[2] as f32 * shade) as u8, 255]);
        }
        m.indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    m.parts.push(MeshPart { first_index: 0, index_count: 36, material: Material { double_sided: true, ..Default::default() } });
    m
}

/// A box of `size` (x, y, z, feet) about `centre` in the truck's own scene frame.
fn block(size: [f32; 3], centre: [f32; 3], color: [u8; 3]) -> SceneMesh {
    let mut m = cube(color);
    for p in m.positions.as_chunks_mut::<3>().0 {
        for k in 0..3 {
            p[k] = p[k] * size[k] + centre[k];
        }
    }
    m
}

/// A wheel: an eight-sided drum about the x axis.
fn wheel(radius: f32, width: f32) -> SceneMesh {
    let mut m = SceneMesh::default();
    let sides = 8;
    for i in 0..sides {
        let a = i as f32 / sides as f32 * std::f32::consts::TAU;
        let shade = if i % 2 == 0 { 40 } else { 70 };
        for x in [-width / 2.0, width / 2.0] {
            m.positions.extend_from_slice(&[x, a.cos() * radius, a.sin() * radius]);
            m.colors.extend_from_slice(&[shade, shade, shade, 255]);
        }
    }
    let n = sides as u32;
    for i in 0..n {
        let (a0, a1, b0, b1) = (i * 2, i * 2 + 1, ((i + 1) % n) * 2, ((i + 1) % n) * 2 + 1);
        m.indices.extend_from_slice(&[a0, b0, b1, a0, b1, a1]);
    }
    for i in 1..n - 1 {
        m.indices.extend_from_slice(&[0, i * 2, (i + 1) * 2, 1, (i + 1) * 2 + 1, i * 2 + 1]);
    }
    m.parts.push(MeshPart { first_index: 0, index_count: m.indices.len() as u32, material: Material { double_sided: true, ..Default::default() } });
    m
}

fn box_colour(t: i32) -> [u8; 3] {
    match t {
        6 => [220, 60, 50],
        7..=9 => [60, 140, 60],
        11 => [200, 160, 60],
        _ => [170, 170, 185],
    }
}

/// The debug scene and its trucks.
pub fn build(init: &SessionInit, session: &Session, terrain: Option<&Mtm2Terrain>) -> (TrackScene, Vec<TruckModel>) {
    let world_ft = session.world.world_ft;
    let mut scene = TrackScene { world_ft: world_ft as f32, sun_dir: [-0.707, 0.707, 0.0], ..Default::default() };
    if let Some(t) = terrain {
        scene.terrain = terrain_meshes(t, init.water_level_ft);
    }
    // The level boxes, one cube scaled to each.
    let mut by_type: std::collections::BTreeMap<i32, PlacedModel> = Default::default();
    for (k, b) in init.boxes.iter().enumerate() {
        let solid = omc_sim::session::solid_bounds(b.bounds.as_ref());
        let Some(sb) = create_level_box(&b.src, solid.as_ref()) else { continue };
        let size = sb.half.map(|h| (h * 2.0).max(0.5) as f32);
        let model = by_type.entry(b.src.box_type).or_insert_with(|| PlacedModel { mesh: cube(box_colour(b.src.box_type)), ..Default::default() });
        model.placements.push(Placement {
            matrix: to_scene_matrix(&sb.matrix, sb.pos).to_cols_array(),
            sit_index: Some(b.sit_index.unwrap_or(k as i64)),
            local_scale: size,
        });
    }
    scene.objects = by_type.into_values().collect();
    // The course, 2 ft over its ends.
    if let Some(course) = &init.course {
        let points: Vec<[f32; 3]> = course.iter().flat_map(|s| [s.start_ft, s.end_ft]).map(|p| [p[0] as f32, p[1] as f32 + 2.0, -p[2] as f32]).collect();
        scene.lines.push(SceneLine { points, color: [250, 230, 40, 255], closed: true });
    }
    let trucks = session
        .trucks
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let p = &t.params;
            let hubs = p.draw_hubs;
            let (r, w) = (p.tire_radius_ft as f32, p.tire_width_ft as f32);
            let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
            for h in &hubs {
                for k in 0..3 {
                    lo[k] = lo[k].min(h[k]);
                    hi[k] = hi[k].max(h[k]);
                }
            }
            let colour = if i == 0 { [220, 40, 30] } else { [[40, 90, 220], [240, 190, 30], [40, 170, 80], [160, 60, 200], [240, 120, 30], [60, 200, 210], [200, 200, 200]][(i - 1) % 7] };
            // The body over the axles: as wide as the track, as long as the wheelbase and a tire's diameter more.
            let size = [((hi[0] - lo[0]) as f32 - w).max(3.0), r * 1.3, (hi[2] - lo[2]) as f32 + r * 2.0];
            let centre = [((hi[0] + lo[0]) / 2.0) as f32, r * 0.9, -((hi[2] + lo[2]) / 2.0) as f32];
            TruckModel { body: block(size, centre, colour), wheels: std::array::from_fn(|_| wheel(r, w)), axles: Default::default(), hubs, tire_lift: [0.0; 4], ..Default::default() }
        })
        .collect();
    (scene, trucks)
}
