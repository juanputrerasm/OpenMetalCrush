//! The terrain mesh for the drawn ground (omc-rules `terrain_relief`; docs/VISUALS.md, "Terrain"), in scene
//! coordinates like terrain_mesh.rs, whose textures and baked shade it keeps. Ports OpenMTM2
//! `src/worker/relief-mesh.js` (`buildReliefMesh`, `viewDistances`, `cutStandoff`, `cellCounts`).
//!
//! A cell is cut as finely as its ground needs: the drawn surface is sampled across the cell every 4 ft, and the cell
//! takes the coarsest cut (its side in 1, 2, 4 or 8 parts) that stays within a tolerance of those samples. The tolerance
//! is the tightest whose mesh fits a budget of vertices. Two cells share an edge, cut as finely as the finer of them
//! wants, joined by strips of triangles to each cell's own lattice, so there are no cracks. Built for a race in Snow,
//! every vertex also carries the settled snow's depth and a cell is cut for the snow's surface too.
//!
//! Two levels of detail, in chunks of 64 x 64 cells: `fine` is the above; `coarse` has every cell's inside as two
//! triangles, with the edges on a chunk's border cut as `fine` cuts them.
//!
//! The samples are worked out in parallel (each place's surface is a function of the place alone, so the result is
//! the JS's to the last bit), and each chunk is built on its own thread and joined in the JS's order.
//!
//! One departure: a vertex's normal is kept whole, not in the JS's normalized bytes, whose steps band the light on a
//! smooth hill under a low sun (`put`).

use crate::render_data::{Footprint, Mesh};
use crate::terrain_mesh::{cell_tile_uvs, BuiltAtlas};
use omc_rules::snow_cover::SNOW_DEPTH_SCALE_FT;
use omc_rules::terrain_relief::{js_hypot, CourseStraight, Relief, CELL_FT, GRID, ROUND_TAPS, ROUND_WEIGHTS};
use openphotex_sim::mtm2::world::terrain::cell_splits_main_diagonal;
use rayon::prelude::*;

/// A chunk's side in cells (`CHUNK_CELLS`); the renderer draws the terrain in the same chunks.
pub const CHUNK_CELLS: usize = 64;
/// The finest cut of a cell's side, and the samples' spacing in feet.
const FINE: usize = 8;
const SAMPLE_FT: f64 = CELL_FT / FINE as f64;
/// The samples kept per rough cell: the cell's own 9 x 9 and one ring outside it, for the normals.
const SIDE: usize = FINE + 3;
/// The snow's depth is kept for the cell's own 9 x 9.
const SNOW_SIDE: usize = FINE + 1;
/// How far a cut may stand off the drawn surface, feet, for a cell seen from `VIEW_NEAR_FT` (`TOLERANCES_FT`).
pub const TOLERANCES_FT: [f64; 9] = [0.1, 0.15, 0.22, 0.33, 0.5, 0.75, 1.1, 1.7, 2.5];
/// A cell is taken to be seen from as far as it lies from the course, and from no nearer than this, feet.
pub const VIEW_NEAR_FT: f64 = 60.0;
pub const DEFAULT_VERTEX_BUDGET: usize = 900_000;
const MASK: i64 = GRID as i64 - 1;
const LTE_BYTES_PER_POINT: usize = 7;
/// How much of a face's baked brightness does not depend on which way it faces.
const AMBIENT_SHARE: f64 = 0.45;
/// Along the course, a point every so many feet for `view_distances`.
const VIEW_STEP_FT: f64 = 48.0;
/// The lattice of samples across the world, a side.
const ACROSS: usize = GRID * FINE;

/// The snow that will lie on the ground, as the mesh asks it (game/snow-cover.js `createSnowCover`'s `depthAt` and
/// `nearCourse`): `slope` is the drawn ground's there, or None to work it out from the ground.
pub trait ReliefSnow: Sync {
    fn depth_at(&self, x: f64, z: f64, slope: Option<f64>) -> f64;
    fn near_course(&self, row: i64, col: i64) -> bool;
}

/// The settled snow of game/snow-cover.js `createSnowCover`.
impl ReliefSnow for omc_rules::snow_cover::SnowCover<'_> {
    fn depth_at(&self, x: f64, z: f64, slope: Option<f64>) -> f64 {
        omc_rules::snow_cover::SnowCover::depth_at(self, x, z, slope)
    }
    fn near_course(&self, row: i64, col: i64) -> bool {
        omc_rules::snow_cover::SnowCover::near_course(self, row, col)
    }
}

/// A chunk of a level (`chunks`): its run of indices and its lowest and highest vertex (scene feet).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ReliefChunk {
    pub row: u32,
    pub col: u32,
    pub start: u32,
    pub count: u32,
    pub low: f64,
    pub high: f64,
}

/// One level of detail: the mesh (normals as the JS's normalized bytes, shade as its bytes over 255), its chunks, and
/// with snow the settled depth at each vertex in feet, as the byte the JS keeps reads back (empty without snow).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ReliefLevel {
    pub mesh: Mesh,
    pub chunks: Vec<ReliefChunk>,
    pub snow: Vec<f32>,
}

/// What `build_relief_mesh` reads.
pub struct ReliefMeshInput<'a> {
    pub clr: &'a [u16],
    pub lte: Option<&'a [u8]>,
    pub atlas: &'a BuiltAtlas,
    pub footprint: Option<Footprint>,
    /// Cells a ground box holds, not drawn (`terrain_cells_in_boxes`).
    pub hidden: Option<&'a [bool]>,
    pub relief: &'a Relief,
    pub snow: Option<&'a dyn ReliefSnow>,
    /// The LVL's sun vector (the way the light travels, game frame).
    pub sun_vector: Option<[f64; 3]>,
    pub courses: &'a [Vec<CourseStraight>],
    pub vertex_budget: usize,
    pub tile_inset: f64,
}

/// The samples taken, for whoever samples the ground on the same spacing (`heightAtSample`).
#[derive(Debug, Clone, Default)]
pub struct ReliefSamples {
    sample_base: Vec<i32>,
    samples: Vec<f32>,
}

impl ReliefSamples {
    /// The drawn ground at game (x, z) from the samples already taken, where the point is one of them, else `relief`'s
    /// (`heightAtSample`).
    pub fn height_at_sample(&self, relief: &Relief, x: f64, z: f64) -> f64 {
        let (col, row) = ((x / CELL_FT).floor(), (z / CELL_FT).floor());
        let base = if col >= 0.0 && col < GRID as f64 && row >= 0.0 && row < GRID as f64 { self.sample_base[row as usize * GRID + col as usize] } else { -1 };
        let i = (x - col * CELL_FT) / SAMPLE_FT;
        let j = (z - row * CELL_FT) / SAMPLE_FT;
        if base < 0 || i != (i + 0.5).floor() || j != (j + 0.5).floor() {
            return relief.height_at(x, z);
        }
        self.samples[base as usize + (j as usize + 1) * SIDE + i as usize + 1] as f64
    }
}

/// `buildReliefMesh`'s result.
#[derive(Debug, Clone, Default)]
pub struct ReliefMesh {
    pub fine: ReliefLevel,
    pub coarse: ReliefLevel,
    pub has_lte: bool,
    pub tolerance_ft: f64,
    /// How many drawn cells are cut in 1, 2, 4 and 8 parts.
    pub cuts: [usize; 4],
    pub samples: ReliefSamples,
}

/// Vertices and triangles of a cell whose inside is cut in `inner` parts and whose edges in `eb`, `er`, `et`, `el`.
fn cell_counts(inner: usize, eb: usize, er: usize, et: usize, el: usize) -> (usize, usize) {
    if inner == 1 {
        return (4, 2);
    }
    let n = inner - 1;
    (n * n + eb + er + et + el, 2 * (n - 1) * (n - 1) + eb + er + et + el + 4 * (n - 1))
}

/// How far a cut of a cell's side in `parts` stands off its samples at the worst, feet (`cutStandoff`).
fn cut_standoff(sample: &dyn Fn(usize, usize) -> f64, parts: usize, main: bool) -> f64 {
    let step = FINE / parts;
    let mut worst = 0.0f64;
    for j in 0..=FINE {
        let j0 = (parts - 1).min(j / step) * step;
        let v = (j - j0) as f64 / step as f64;
        for i in 0..=FINE {
            let i0 = (parts - 1).min(i / step) * step;
            let u = (i - i0) as f64 / step as f64;
            let (h00, h01, h10, h11) = (sample(i0, j0), sample(i0 + step, j0), sample(i0, j0 + step), sample(i0 + step, j0 + step));
            let flat = if parts == 1 {
                if main {
                    if v < u {
                        h00 + (h01 - h00) * u + (h11 - h01) * v
                    } else {
                        h00 + (h11 - h10) * u + (h10 - h00) * v
                    }
                } else if v < 1.0 - u {
                    h01 + (h00 - h01) * (1.0 - u) + (h10 - h00) * v
                } else {
                    h01 + (h10 - h11) * (1.0 - u) + (h11 - h01) * v
                }
            } else {
                h00 * (1.0 - u) * (1.0 - v) + h01 * u * (1.0 - v) + h10 * (1.0 - u) * v + h11 * u * v
            };
            let off = (flat - sample(i, j)).abs();
            if off > worst {
                worst = off;
            }
        }
    }
    worst
}

/// How far off each cell is seen, over `VIEW_NEAR_FT` (`viewDistances`): its middle's distance from the nearest point
/// of any of `courses`, the shorter way round the wrapped world, and at least 1. With no course every cell is 1.
pub fn view_distances(courses: &[Vec<CourseStraight>]) -> Vec<f32> {
    let cells = GRID * GRID;
    let (mut xs, mut zs) = (Vec::new(), Vec::new());
    for segments in courses {
        for s in segments {
            let ([x0, _, z0], [x1, _, z1]) = (s.start_ft, s.end_ft);
            let steps = ((js_hypot(&[x1 - x0, z1 - z0]) / VIEW_STEP_FT).ceil() as usize).max(1);
            for i in 0..=steps {
                xs.push(x0 + ((x1 - x0) * i as f64) / steps as f64);
                zs.push(z0 + ((z1 - z0) * i as f64) / steps as f64);
            }
        }
    }
    if xs.is_empty() {
        return vec![1.0; cells];
    }
    let world = GRID as f64 * CELL_FT;
    let near2 = VIEW_NEAR_FT * VIEW_NEAR_FT;
    let across = |a: f64, b: f64| {
        let d = (a - b).abs() % world;
        if d > world / 2.0 {
            world - d
        } else {
            d
        }
    };
    let mut out = vec![0f32; cells];
    out.par_chunks_mut(GRID).enumerate().for_each(|(row, line)| {
        let z = (row as f64 + 0.5) * CELL_FT;
        let dz: Vec<f64> = zs.iter().map(|&pz| across(z, pz).powi(2)).collect();
        for (col, o) in line.iter_mut().enumerate() {
            let x = (col as f64 + 0.5) * CELL_FT;
            let mut nearest = f64::INFINITY;
            for p in 0..xs.len() {
                let d2 = dz[p];
                if d2 >= nearest {
                    continue;
                }
                let dx = across(x, xs[p]);
                let both = d2 + dx * dx;
                if both < nearest {
                    nearest = both;
                }
            }
            *o = if nearest <= near2 { 1.0 } else { (nearest.sqrt() / VIEW_NEAR_FT) as f32 };
        }
    });
    out
}

fn wrap_index(v: i64) -> usize {
    (((v % ACROSS as i64) + ACROSS as i64) % ACROSS as i64) as usize
}

/// JavaScript's `Math.round`.
fn js_round(v: f64) -> f64 {
    (v + 0.5).floor()
}

/// A way of cutting the level (`plan`).
struct Plan {
    level: Vec<u8>,
    along_x: Vec<u8>,
    along_z: Vec<u8>,
    vertices: usize,
    tolerance: f64,
}

/// `buildReliefMesh`.
pub fn build_relief_mesh(input: &ReliefMeshInput) -> ReliefMesh {
    let cells = GRID * GRID;
    let relief = input.relief;
    let snow = input.snow;
    let has_lte = input.lte.is_some_and(|l| l.len() >= cells * LTE_BYTES_PER_POINT);
    let footprint = input.footprint;
    let drawn = |row: usize, col: usize| {
        footprint.is_none_or(|f| (col as i32) >= f.col0 && (col as i32) < f.col1 && (row as i32) >= f.row0 && (row as i32) < f.row1)
    };

    // The samples of every cell that is not plain.
    let mut sample_base = vec![-1i32; cells];
    let mut rough_cells: Vec<usize> = Vec::new();
    for row in 0..GRID {
        for col in 0..GRID {
            if drawn(row, col) && (!relief.cell_is_plain(row as i64, col as i64) || snow.is_some_and(|s| s.near_course(row as i64, col as i64))) {
                sample_base[row * GRID + col] = (rough_cells.len() * SIDE * SIDE) as i32;
                rough_cells.push(row * GRID + col);
            }
        }
    }
    let reach = ROUND_TAPS;
    let wide = SIDE as i64 + 2 * reach;
    // Which sample places are asked for: the smooth surface over each rough cell's window, the drawn ground over its samples.
    let mut want_smooth = vec![false; ACROSS * ACROSS];
    let mut want_drawn = vec![false; ACROSS * ACROSS];
    for &cell in &rough_cells {
        let (row, col) = ((cell / GRID) as i64, (cell % GRID) as i64);
        for j in 0..wide {
            for i in 0..wide {
                want_smooth[wrap_index(row * FINE as i64 + j - reach - 1) * ACROSS + wrap_index(col * FINE as i64 + i - reach - 1)] = true;
            }
        }
        for j in 0..SIDE as i64 {
            for i in 0..SIDE as i64 {
                want_drawn[wrap_index(row * FINE as i64 + j - 1) * ACROSS + wrap_index(col * FINE as i64 + i - 1)] = true;
            }
        }
    }
    // The smooth surface at every sample place asked for (`smoothAt`), in full precision.
    let mut known = vec![f64::NAN; ACROSS * ACROSS];
    known.par_chunks_mut(ACROSS).enumerate().for_each(|(j, line)| {
        for (i, k) in line.iter_mut().enumerate() {
            if want_smooth[j * ACROSS + i] {
                *k = relief.base_at(i as f64 * SAMPLE_FT, j as f64 * SAMPLE_FT);
            }
        }
    });
    // The drawn ground there, as the mesh keeps it: rounded along x and then along z, as the JS rounds a cell's window.
    // A place's lattice index is its own wrapped one; the JS asks `finish` at the unwrapped place a cell sees, which the
    // relief wraps the same way, so each place is worked out once.
    let mut drawn_at = vec![f32::NAN; ACROSS * ACROSS];
    drawn_at.par_chunks_mut(ACROSS).enumerate().for_each(|(j, line)| {
        for (i, d) in line.iter_mut().enumerate() {
            if !want_drawn[j * ACROSS + i] {
                continue;
            }
            let mut sum = 0.0;
            for k in 0..=(2 * reach) {
                let row = wrap_index(j as i64 + k - reach);
                let mut l = 0.0;
                for m in 0..=(2 * reach) {
                    l += ROUND_WEIGHTS[m as usize] * known[row * ACROSS + wrap_index(i as i64 + m - reach)];
                }
                sum += ROUND_WEIGHTS[k as usize] * l;
            }
            *d = relief.finish(i as f64 * SAMPLE_FT, j as f64 * SAMPLE_FT, sum) as f32;
        }
    });
    drop(known);
    let rough = rough_cells.len();
    let mut samples = vec![0f32; rough * SIDE * SIDE];
    let mut snow_samples = if snow.is_some() { vec![0f32; rough * SNOW_SIDE * SNOW_SIDE] } else { Vec::new() };
    let mut standoff = vec![0f32; cells * 3];
    let per_cell: Vec<([f32; 3], Vec<f32>, Vec<f32>)> = rough_cells
        .par_iter()
        .map(|&cell| {
            let (row, col) = (cell / GRID, cell % GRID);
            let mut own = vec![0f32; SIDE * SIDE];
            for j in 0..SIDE {
                for i in 0..SIDE {
                    let li = (col * FINE) as i64 + i as i64 - 1;
                    let lj = (row * FINE) as i64 + j as i64 - 1;
                    own[j * SIDE + i] = drawn_at[wrap_index(lj) * ACROSS + wrap_index(li)];
                }
            }
            let main = cell_splits_main_diagonal(row as i32, col as i32);
            let bare = |i: usize, j: usize| own[(j + 1) * SIDE + i + 1] as f64;
            let mut stand = [0f32; 3];
            for (n, s) in stand.iter_mut().enumerate() {
                *s = cut_standoff(&bare, 1 << n, main) as f32;
            }
            let mut lying = Vec::new();
            if let Some(snow) = snow {
                lying = vec![0f32; SNOW_SIDE * SNOW_SIDE];
                for j in 0..=FINE {
                    for i in 0..=FINE {
                        let at = (j + 1) * SIDE + i + 1;
                        let tilt = js_hypot(&[
                            (own[at + 1] as f64 - own[at - 1] as f64) / (2.0 * SAMPLE_FT),
                            (own[at + SIDE] as f64 - own[at - SIDE] as f64) / (2.0 * SAMPLE_FT),
                        ]);
                        lying[j * SNOW_SIDE + i] = snow.depth_at(col as f64 * CELL_FT + i as f64 * SAMPLE_FT, row as f64 * CELL_FT + j as f64 * SAMPLE_FT, Some(tilt)) as f32;
                    }
                }
                let covered = |i: usize, j: usize| own[(j + 1) * SIDE + i + 1] as f64 + lying[j * SNOW_SIDE + i] as f64;
                for (n, s) in stand.iter_mut().enumerate() {
                    *s = (*s as f64).max(cut_standoff(&covered, 1 << n, main)) as f32;
                }
            }
            (stand, own, lying)
        })
        .collect();
    drop(drawn_at);
    for (k, (&cell, (stand, own, lying))) in rough_cells.iter().zip(per_cell).enumerate() {
        standoff[cell * 3..cell * 3 + 3].copy_from_slice(&stand);
        samples[k * SIDE * SIDE..(k + 1) * SIDE * SIDE].copy_from_slice(&own);
        if !lying.is_empty() {
            snow_samples[k * SNOW_SIDE * SNOW_SIDE..(k + 1) * SNOW_SIDE * SNOW_SIDE].copy_from_slice(&lying);
        }
    }

    let seen_from = view_distances(input.courses);
    let plan = |tolerance: f64, finest: u8| -> Plan {
        let mut level = vec![1u8; cells];
        for cell in 0..cells {
            if sample_base[cell] < 0 {
                continue;
            }
            let here = tolerance * seen_from[cell] as f64;
            let s = |n: usize| standoff[cell * 3 + n] as f64;
            let wanted = if s(0) <= here {
                1
            } else if s(1) <= here {
                2
            } else if s(2) <= here {
                4
            } else {
                FINE as u8
            };
            level[cell] = wanted.min(finest);
        }
        let mut along_x = vec![0u8; cells];
        let mut along_z = vec![0u8; cells];
        for row in 0..GRID as i64 {
            for col in 0..GRID as i64 {
                let cell = (row * GRID as i64 + col) as usize;
                along_x[cell] = level[cell].max(level[(((row - 1) & MASK) * GRID as i64 + col) as usize]);
                along_z[cell] = level[cell].max(level[(row * GRID as i64 + ((col - 1) & MASK)) as usize]);
            }
        }
        let mut vertices = 0;
        for row in 0..GRID as i64 {
            for col in 0..GRID as i64 {
                if !drawn(row as usize, col as usize) {
                    continue;
                }
                let cell = (row * GRID as i64 + col) as usize;
                let eb = along_x[cell] as usize;
                let et = along_x[(((row + 1) & MASK) * GRID as i64 + col) as usize] as usize;
                let el = along_z[cell] as usize;
                let er = along_z[(row * GRID as i64 + ((col + 1) & MASK)) as usize] as usize;
                let inner = if level[cell] == 1 && (eb | er | et | el) > 1 { 2 } else { level[cell] as usize };
                vertices += cell_counts(inner, eb, er, et, el).0;
            }
        }
        Plan { level, along_x, along_z, vertices, tolerance }
    };
    // The tightest tolerance whose mesh fits the budget; a level too rough for the loosest is cut no finer than it can afford.
    let loosest = TOLERANCES_FT[TOLERANCES_FT.len() - 1];
    let tries: Vec<(f64, u8)> = TOLERANCES_FT.iter().map(|&t| (t, FINE as u8)).chain([(loosest, 4), (loosest, 2), (loosest, 1)]).collect();
    let mut chosen = None;
    for (tolerance, finest) in tries {
        let p = plan(tolerance, finest);
        let fits = p.vertices <= input.vertex_budget;
        chosen = Some(p);
        if fits {
            break;
        }
    }
    let chosen = chosen.expect("a plan");
    let mut cuts = [0usize; 4];
    for row in 0..GRID {
        for col in 0..GRID {
            if drawn(row, col) {
                cuts[match chosen.level[row * GRID + col] {
                    1 => 0,
                    2 => 1,
                    4 => 2,
                    _ => 3,
                }] += 1;
            }
        }
    }

    // The light, for the baked shade: the way to the sun in the game's frame.
    let sun = input.sun_vector.map(|s| {
        let l = js_hypot(&s);
        let l = if l == 0.0 { 1.0 } else { l };
        [-s[0] / l, -s[1] / l, -s[2] / l]
    });
    let builder = Builder {
        input,
        relief,
        snow,
        has_lte,
        sample_base: &sample_base,
        samples: &samples,
        snow_samples: &snow_samples,
        sun,
        sun_up: sun.is_some_and(|s| s[1] > 0.0),
    };
    let (level, along_x, along_z) = (&chosen.level, &chosen.along_x, &chosen.along_z);
    let fine = builder.build(&|cell| level[cell] as usize, &|row, col| along_x[row * GRID + col] as usize, &|row, col| along_z[row * GRID + col] as usize);
    let coarse = builder.build(
        &|_| 1,
        &|row, col| if row % CHUNK_CELLS == 0 { along_x[row * GRID + col] as usize } else { 1 },
        &|row, col| if col % CHUNK_CELLS == 0 { along_z[row * GRID + col] as usize } else { 1 },
    );
    ReliefMesh { fine, coarse, has_lte, tolerance_ft: chosen.tolerance, cuts, samples: ReliefSamples { sample_base, samples } }
}

struct Builder<'a> {
    input: &'a ReliefMeshInput<'a>,
    relief: &'a Relief,
    snow: Option<&'a dyn ReliefSnow>,
    has_lte: bool,
    sample_base: &'a [i32],
    samples: &'a [f32],
    snow_samples: &'a [f32],
    sun: Option<[f64; 3]>,
    sun_up: bool,
}

/// One chunk's vertices and triangles as they are built.
#[derive(Default)]
struct ChunkOut {
    positions: Vec<f32>,
    normals: Vec<f32>,
    uvs: Vec<f32>,
    shade: Vec<f32>,
    snow: Vec<f32>,
    indices: Vec<u32>,
    low: f64,
    high: f64,
}

/// The cell being cut: its tile's corners, its corners' baked shade and how each corner faces the sun.
struct CellCut {
    row: usize,
    col: usize,
    base: i32,
    tile: [f32; 8],
    corner_shade: [f32; 4],
    corner_lit: [f32; 4],
}

impl Builder<'_> {
    fn lit(&self, dx: f64, dz: f64) -> f64 {
        let s = self.sun.unwrap_or([0.0; 3]);
        AMBIENT_SHARE + if self.sun_up { (1.0 - AMBIENT_SHARE) * ((-dx * s[0] + s[1] - dz * s[2]) / js_hypot(&[dx, 1.0, dz])).max(0.0) } else { 0.0 }
    }

    /// The drawn surface's slope at sample (i, j) of the cell at (row, col) (`slopeAt`).
    fn slope_at(&self, base: i32, row: usize, col: usize, i: usize, j: usize) -> (f64, f64) {
        if base >= 0 {
            let at = base as usize + (j + 1) * SIDE + i + 1;
            let s = self.samples;
            ((s[at + 1] as f64 - s[at - 1] as f64) / (2.0 * SAMPLE_FT), (s[at + SIDE] as f64 - s[at - SIDE] as f64) / (2.0 * SAMPLE_FT))
        } else {
            let (x, z) = (col as f64 * CELL_FT + i as f64 * SAMPLE_FT, row as f64 * CELL_FT + j as f64 * SAMPLE_FT);
            let r = self.relief;
            (
                (r.height_at(x + SAMPLE_FT, z) - r.height_at(x - SAMPLE_FT, z)) / (2.0 * SAMPLE_FT),
                (r.height_at(x, z + SAMPLE_FT) - r.height_at(x, z - SAMPLE_FT)) / (2.0 * SAMPLE_FT),
            )
        }
    }

    /// The vertex at sample (i, j) of the cell, 0 to 8 each way (`put`).
    fn put(&self, out: &mut ChunkOut, c: &CellCut, i: usize, j: usize) -> u32 {
        let vertex = (out.positions.len() / 3) as u32;
        let (x, z) = (c.col as f64 * CELL_FT + i as f64 * SAMPLE_FT, c.row as f64 * CELL_FT + j as f64 * SAMPLE_FT);
        let y = if c.base >= 0 { self.samples[c.base as usize + (j + 1) * SIDE + i + 1] as f64 } else { self.relief.height_at(x, z) };
        out.positions.extend_from_slice(&[x as f32, y as f32, -z as f32]);
        if y < out.low {
            out.low = y;
        }
        if y > out.high {
            out.high = y;
        }
        let (dx, dz) = self.slope_at(c.base, c.row, c.col, i, j);
        let length = js_hypot(&[dx, 1.0, dz]);
        // Game-frame normal (-dx, 1, -dz); the scene mirrors z. Kept whole, where the JS keeps it in normalized bytes:
        // their steps of 1/127 tip the light by as much as 0.45 degrees from one vertex to the next, which under a low
        // sun shades a smooth hill in terraces. The vertex carries floats either way, and the bytes are these rounded.
        for n in [-dx / length, 1.0 / length, dz / length] {
            out.normals.push(n as f32);
        }
        let (u, v) = (i as f64 / FINE as f64, j as f64 / FINE as f64);
        let (un, vn) = (1.0 - u, 1.0 - v);
        let (w0, w1, w2, w3) = (un * vn, u * vn, u * v, un * v);
        let t = c.tile.map(|v| v as f64);
        out.uvs.push((w0 * t[0] + w1 * t[2] + w2 * t[4] + w3 * t[6]) as f32);
        out.uvs.push((w0 * t[1] + w1 * t[3] + w2 * t[5] + w3 * t[7]) as f32);
        let cs = c.corner_shade.map(|v| v as f64);
        let mut shade = w0 * cs[0] + w1 * cs[1] + w2 * cs[2] + w3 * cs[3];
        if self.sun.is_some() {
            // The baked shade is the corners'; between them it follows how the relief faces the sun.
            let cl = c.corner_lit.map(|v| v as f64);
            let flat = w0 * cl[0] + w1 * cl[1] + w2 * cl[2] + w3 * cl[3];
            shade *= (self.lit(dx, dz) / flat).clamp(0.5, 1.6);
        }
        out.shade.push(js_round(shade).clamp(0.0, 255.0) as f32 / 255.0);
        // The settled snow here: from the cell's samples, or asked for (in single precision either way, so cells agree).
        if let Some(snow) = self.snow {
            let depth = if c.base >= 0 {
                self.snow_samples[(c.base as usize / (SIDE * SIDE)) * SNOW_SIDE * SNOW_SIDE + j * SNOW_SIDE + i]
            } else {
                snow.depth_at(x, z, None) as f32
            };
            let byte = js_round((depth as f64 / SNOW_DEPTH_SCALE_FT) * 255.0).min(255.0);
            out.snow.push((byte / 255.0 * SNOW_DEPTH_SCALE_FT) as f32);
        }
        vertex
    }

    /// One level of detail (`build`): `edge_x` and `edge_z` give each edge's cut, `inside` each cell's.
    fn build(&self, inside: &(dyn Fn(usize) -> usize + Sync), edge_x: &(dyn Fn(usize, usize) -> usize + Sync), edge_z: &(dyn Fn(usize, usize) -> usize + Sync)) -> ReliefLevel {
        let m = GRID - 1;
        let shape = |row: usize, col: usize| {
            let cell = row * GRID + col;
            let (eb, et, el, er) = (edge_x(row, col), edge_x((row + 1) & m, col), edge_z(row, col), edge_z(row, (col + 1) & m));
            let mut inner = inside(cell);
            if inner == 1 && (eb | er | et | el) > 1 {
                inner = 2;
            }
            [inner, eb, er, et, el]
        };
        let per = GRID / CHUNK_CELLS;
        let input = self.input;
        let chunks: Vec<ChunkOut> = (0..per * per)
            .into_par_iter()
            .map(|k| {
                let (chunk_row, chunk_col) = (k / per, k % per);
                let mut out = ChunkOut { low: f64::INFINITY, high: f64::NEG_INFINITY, ..Default::default() };
                for row in chunk_row * CHUNK_CELLS..(chunk_row + 1) * CHUNK_CELLS {
                    for col in chunk_col * CHUNK_CELLS..(chunk_col + 1) * CHUNK_CELLS {
                        if input.footprint.is_some_and(|f| (col as i32) < f.col0 || col as i32 >= f.col1 || (row as i32) < f.row0 || row as i32 >= f.row1)
                            || input.hidden.is_some_and(|h| h[row * GRID + col])
                        {
                            continue;
                        }
                        self.cut_cell(&mut out, row, col, shape(row, col));
                    }
                }
                out
            })
            .collect();
        let mut level = ReliefLevel::default();
        for (k, c) in chunks.into_iter().enumerate() {
            let first = (level.mesh.positions.len() / 3) as u32;
            let start = level.mesh.indices.len() as u32;
            level.mesh.indices.extend(c.indices.iter().map(|i| i + first));
            if level.mesh.indices.len() as u32 > start {
                level.chunks.push(ReliefChunk { row: (k / per) as u32, col: (k % per) as u32, start, count: level.mesh.indices.len() as u32 - start, low: c.low, high: c.high });
            }
            level.mesh.positions.extend(c.positions);
            level.mesh.normals.extend(c.normals);
            level.mesh.uvs.extend(c.uvs);
            level.mesh.shade.extend(c.shade);
            level.snow.extend(c.snow);
        }
        level
    }

    fn cut_cell(&self, out: &mut ChunkOut, row: usize, col: usize, [inner, eb, er, et, el]: [usize; 5]) {
        let cell = row * GRID + col;
        let base = self.sample_base[cell];
        let tile64 = cell_tile_uvs(self.input.clr[cell], self.input.atlas, self.input.tile_inset);
        let mut c = CellCut { row, col, base, tile: tile64.map(|v| v as f32), corner_shade: [0.0; 4], corner_lit: [0.0; 4] };
        // Corners in the tile's order: (row, col), (row, col + 1), (row + 1, col + 1), (row + 1, col).
        for k in 0..4 {
            let r = (row + (k >> 1)) & (GRID - 1);
            let cc = (col + if k == 1 || k == 2 { 1 } else { 0 }) & (GRID - 1);
            c.corner_shade[k] = if self.has_lte { self.input.lte.unwrap()[(r * GRID + cc) * LTE_BYTES_PER_POINT] as f32 } else { 255.0 };
            if self.sun.is_some() {
                let (dx, dz) = self.slope_at(base, row, col, if k == 1 || k == 2 { FINE } else { 0 }, if k >> 1 != 0 { FINE } else { 0 });
                c.corner_lit[k] = self.lit(dx, dz) as f32;
            }
        }
        if inner == 1 {
            let v0 = self.put(out, &c, 0, 0);
            let v1 = self.put(out, &c, FINE, 0);
            let v2 = self.put(out, &c, FINE, FINE);
            let v3 = self.put(out, &c, 0, FINE);
            // The game's own two triangles.
            if cell_splits_main_diagonal(row as i32, col as i32) {
                out.indices.extend_from_slice(&[v0, v1, v2, v0, v2, v3]);
            } else {
                out.indices.extend_from_slice(&[v0, v1, v3, v1, v2, v3]);
            }
            return;
        }
        // The lattice inside, `n` points a side.
        let n = inner - 1;
        let step = FINE / inner;
        let first = (out.positions.len() / 3) as u32;
        for j in 1..=n {
            for i in 1..=n {
                self.put(out, &c, i * step, j * step);
            }
        }
        let at = |i: usize, j: usize| first + ((j - 1) * n + (i - 1)) as u32;
        let height = |out: &ChunkOut, v: u32| out.positions[v as usize * 3 + 1];
        for j in 1..n {
            for i in 1..n {
                let (a, b, cc, d) = (at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1));
                // Split along the diagonal whose ends are nearer in height: the flatter fold.
                if (height(out, a) as f64 - height(out, cc) as f64).abs() <= (height(out, b) as f64 - height(out, d) as f64).abs() {
                    out.indices.extend_from_slice(&[a, b, cc, a, cc, d]);
                } else {
                    out.indices.extend_from_slice(&[a, b, d, b, cc, d]);
                }
            }
        }
        // Around it, each side's strip: the edge's points on the outside, the lattice's rim on the inside, walked
        // together anticlockwise so every triangle faces up.
        let c00 = self.put(out, &c, 0, 0);
        let c10 = self.put(out, &c, FINE, 0);
        let c11 = self.put(out, &c, FINE, FINE);
        let c01 = self.put(out, &c, 0, FINE);
        let strip = |out: &mut ChunkOut, e: usize, from: u32, to: u32, edge_point: &dyn Fn(usize) -> (usize, usize), rim: &dyn Fn(usize) -> u32| {
            let (mut a, mut b, mut outer) = (0usize, 0usize, from);
            while a < e || b < n - 1 {
                if a < e && (b == n - 1 || (a + 1) * inner <= (b + 2) * e) {
                    let next = if a + 1 == e {
                        to
                    } else {
                        let (i, j) = edge_point((a + 1) * (FINE / e));
                        self.put(out, &c, i, j)
                    };
                    out.indices.extend_from_slice(&[outer, next, rim(b)]);
                    outer = next;
                    a += 1;
                } else {
                    out.indices.extend_from_slice(&[outer, rim(b + 1), rim(b)]);
                    b += 1;
                }
            }
        };
        strip(out, eb, c00, c10, &|s| (s, 0), &|m| at(m + 1, 1));
        strip(out, er, c10, c11, &|s| (FINE, s), &|m| at(n, m + 1));
        strip(out, et, c11, c01, &|s| (FINE - s, FINE), &|m| at(n - m, n));
        strip(out, el, c01, c00, &|s| (0, FINE - s), &|m| at(1, n - m));
    }
}

/// OpenMTM2's tests/relief-mesh.test.mjs and tests/drawn-ground.test.mjs (the cases without a stock install or snow
/// cover; the snow cases are with the snow cover's port).
#[cfg(test)]
mod tests {
    use super::*;
    use crate::terrain_mesh::{build_terrain_atlas, build_terrain_mesh, TerrainInput};
    use omc_rules::drawn_ground::DrawnGround;
    use omc_rules::terrain_relief::{build_relief_data, create_relief, ReliefHeights};
    use std::collections::HashMap;

    const CELLS: usize = GRID * GRID;

    fn js_round(v: f64) -> f64 {
        (v + 0.5).floor()
    }

    /// Level ground with a hill, a cliff and a pit (`testLevel`).
    fn test_level() -> Vec<u8> {
        let mut h = vec![20u8; CELLS];
        for row in 0..GRID {
            for col in 0..GRID {
                let (r, c) = (row as f64, col as f64);
                let hill = (30.0 - js_hypot(&[c - 40.0, r - 40.0]) * 2.2).max(0.0);
                let cliff = if (120..135).contains(&col) && row > 20 && row < 110 { 70.0 } else { 0.0 };
                let pit = (12.0 - js_hypot(&[c - 90.0, r - 150.0])).max(0.0);
                h[row * GRID + col] = js_round(20.0 + hill + cliff - pit) as u8;
            }
        }
        h
    }

    struct Built {
        relief: Relief,
        mesh: ReliefMesh,
    }

    fn mesh_of(heights: &[u8], courses: &[Vec<CourseStraight>], budget: usize, sun: Option<[f64; 3]>) -> Built {
        let clr = vec![0u16; CELLS];
        let data = build_relief_data(&clr, &[1200.0, 100.0], None, None, None, &[], &[]);
        let relief = create_relief(ReliefHeights::Steps(heights), Some(&data));
        let atlas = build_terrain_atlas(&[None, None], 0, false);
        let mesh = build_relief_mesh(&ReliefMeshInput {
            clr: &clr,
            lte: None,
            atlas: &atlas,
            footprint: None,
            hidden: None,
            relief: &relief,
            snow: None,
            sun_vector: sun,
            courses,
            vertex_budget: budget,
            tile_inset: 2.0,
        });
        Built { relief, mesh }
    }

    fn position(l: &ReliefLevel, v: usize) -> [f32; 3] {
        [l.mesh.positions[v * 3], l.mesh.positions[v * 3 + 1], l.mesh.positions[v * 3 + 2]]
    }
    fn key(p: [f32; 3]) -> (u32, u32) {
        (p[0].to_bits(), p[2].to_bits())
    }

    #[test]
    fn a_level_with_nothing_to_smooth_is_the_games_own_two_triangles_a_cell() {
        let b = mesh_of(&vec![33u8; CELLS], &[], DEFAULT_VERTEX_BUDGET, None);
        assert_eq!(b.mesh.cuts, [CELLS, 0, 0, 0]);
        for l in [&b.mesh.fine, &b.mesh.coarse] {
            assert_eq!(l.mesh.indices.len(), CELLS * 6);
            assert_eq!(l.mesh.positions.len(), CELLS * 4 * 3);
            assert_eq!(l.chunks.len(), (GRID / CHUNK_CELLS).pow(2));
        }
        assert_eq!(b.mesh.tolerance_ft, TOLERANCES_FT[0]);
    }

    #[test]
    fn rough_cells_are_cut_finer_and_every_vertex_is_on_the_drawn_surface() {
        let heights = test_level();
        let b = mesh_of(&heights, &[], DEFAULT_VERTEX_BUDGET, None);
        assert!(b.mesh.cuts[3] > 50, "{:?}", b.mesh.cuts);
        assert!(b.mesh.cuts[0] as f64 > CELLS as f64 * 0.9);
        let fine = &b.mesh.fine;
        for v in (0..fine.mesh.positions.len() / 3).step_by(7) {
            let [x, y, z] = position(fine, v);
            assert!((y as f64 - b.relief.height_at(x as f64, -z as f64)).abs() < 1e-4, "vertex {v} at {x}, {}", -z);
        }
        let terrain = openphotex_sim::mtm2::world::terrain::create_terrain_256(heights, None).unwrap();
        let (x, z) = (200.0 * 32.0 + 7.0, 200.0 * 32.0 + 3.0);
        assert_eq!(b.relief.height_at(x, z), openphotex_sim::mtm2::world::terrain::terrain_height_at(&terrain, x, z));
    }

    /// Every edge by the places of its ends: how many triangles use it each way.
    fn edge_use(l: &ReliefLevel) -> HashMap<((u32, u32), (u32, u32)), (u32, u32, [f32; 3], [f32; 3])> {
        let mut edges: HashMap<((u32, u32), (u32, u32)), (u32, u32, [f32; 3], [f32; 3])> = HashMap::new();
        let idx = &l.mesh.indices;
        for i in (0..idx.len()).step_by(3) {
            for k in 0..3 {
                let (a, b) = (position(l, idx[i + k] as usize), position(l, idx[i + (k + 1) % 3] as usize));
                let (fw, bk) = ((key(a), key(b)), (key(b), key(a)));
                if let Some(e) = edges.get_mut(&bk) {
                    e.1 += 1;
                } else if let Some(e) = edges.get_mut(&fw) {
                    e.0 += 1;
                } else {
                    edges.insert(fw, (1, 0, a, b));
                }
            }
        }
        edges
    }

    fn watertight(l: &ReliefLevel, name: &str) {
        let mut rim = 0;
        for (forward, back, a, b) in edge_use(l).into_values() {
            if forward == 1 && back == 1 {
                continue;
            }
            let on_rim = (a[0] == b[0] && (a[0] == 0.0 || a[0] == 8192.0)) || (a[2] == b[2] && (a[2] == 0.0 || a[2] == -8192.0));
            assert!(on_rim && forward + back == 1, "{name} edge {a:?} {b:?} used {forward}+{back}");
            rim += 1;
        }
        assert!(rim >= 4 * GRID, "{name}: the rim");
    }

    #[test]
    fn no_cracks_every_inner_edge_is_shared_by_two_triangles_facing_up() {
        let b = mesh_of(&test_level(), &[], DEFAULT_VERTEX_BUDGET, None);
        for (name, l) in [("fine", &b.mesh.fine), ("coarse", &b.mesh.coarse)] {
            let idx = &l.mesh.indices;
            for i in (0..idx.len()).step_by(3) {
                let (a, bb, c) = (position(l, idx[i] as usize), position(l, idx[i + 1] as usize), position(l, idx[i + 2] as usize));
                let (e1, e2) = ([bb[0] - a[0], bb[2] - a[2]], [c[0] - a[0], c[2] - a[2]]);
                assert!(e1[1] * e2[0] - e1[0] * e2[1] > 0.0, "{name} triangle {}", i / 3);
            }
            watertight(l, name);
        }
    }

    #[test]
    fn points_that_share_a_place_share_a_height() {
        let b = mesh_of(&test_level(), &[], DEFAULT_VERTEX_BUDGET, None);
        let mut seen = HashMap::new();
        for v in 0..b.mesh.fine.mesh.positions.len() / 3 {
            let p = position(&b.mesh.fine, v);
            let y = *seen.entry(key(p)).or_insert(p[1]);
            assert_eq!(y, p[1]);
        }
    }

    #[test]
    fn the_two_levels_meet_point_for_point_on_every_chunk_border() {
        let b = mesh_of(&test_level(), &[], DEFAULT_VERTEX_BUDGET, None);
        let border = |l: &ReliefLevel| {
            let mut points = HashMap::new();
            for v in 0..l.mesh.positions.len() / 3 {
                let p = position(l, v);
                if p[0] % (CHUNK_CELLS as f32 * 32.0) == 0.0 || p[2] % (CHUNK_CELLS as f32 * 32.0) == 0.0 {
                    points.insert(key(p), (p[1], p[0], p[2]));
                }
            }
            points
        };
        let (fine, coarse) = (border(&b.mesh.fine), border(&b.mesh.coarse));
        assert_eq!(fine.len(), coarse.len());
        for (k, y) in &fine {
            assert_eq!(coarse.get(k).map(|c| c.0), Some(y.0));
        }
        assert!(fine.values().any(|&(_, x, z)| z == -64.0 * 32.0 && x % 32.0 != 0.0));
        let (ci, fi) = (b.mesh.coarse.mesh.indices.len(), b.mesh.fine.mesh.indices.len());
        assert!(ci < fi);
        assert!((ci as f64) < CELLS as f64 * 6.0 * 1.01);
        assert!(ci > CELLS * 6);
    }

    #[test]
    fn a_tight_budget_cuts_the_level_more_coarsely() {
        let heights = test_level();
        let open = mesh_of(&heights, &[], DEFAULT_VERTEX_BUDGET, None).mesh;
        let tight = mesh_of(&heights, &[], 290_000, None).mesh;
        assert!(tight.tolerance_ft > open.tolerance_ft);
        assert!(tight.fine.mesh.positions.len() < open.fine.mesh.positions.len());
        assert!(tight.cuts[3] < open.cuts[3]);
    }

    #[test]
    fn a_cell_is_cut_for_how_far_off_it_is_seen() {
        let course = vec![CourseStraight { start_ft: [500.0, 0.0, 1296.0], end_ft: [2100.0, 0.0, 1296.0], track_width_ft: 0.0 }];
        let courses = std::slice::from_ref(&course);
        let seen = view_distances(courses);
        assert_eq!(seen[40 * GRID + 40], 1.0);
        assert!((seen[40 * GRID + 127] as f64 - (127.5 * 32.0 - 2100.0) / VIEW_NEAR_FT).abs() < 1.0);
        let wrap = vec![CourseStraight { start_ft: [10.0, 0.0, 1296.0], end_ft: [300.0, 0.0, 1296.0], track_width_ft: 0.0 }];
        assert!(view_distances(&[wrap])[40 * GRID + 255] < 1.5);
        assert!(view_distances(&[]).iter().all(|&v| v == 1.0));
        let heights = test_level();
        let open = mesh_of(&heights, &[], DEFAULT_VERTEX_BUDGET, None).mesh;
        let along = mesh_of(&heights, courses, DEFAULT_VERTEX_BUDGET, None).mesh;
        assert_eq!(along.tolerance_ft, open.tolerance_ft);
        assert!(along.cuts[3] < open.cuts[3] && along.fine.mesh.positions.len() < open.fine.mesh.positions.len());
        let beside = |l: &ReliefLevel| (0..l.mesh.positions.len() / 3).filter(|&v| {
            let [x, _, z] = position(l, v);
            x > 900.0 && x < 1700.0 && (-z - 1296.0).abs() < 50.0
        }).count();
        assert_eq!(beside(&along.fine), beside(&open.fine));
        let tight = mesh_of(&heights, &[], 290_000, None).mesh;
        let tight_along = mesh_of(&heights, courses, 290_000, None).mesh;
        assert!(tight.tolerance_ft > TOLERANCES_FT[0]);
        assert_eq!(tight_along.tolerance_ft, TOLERANCES_FT[0]);
    }

    #[test]
    fn textures_and_baked_shade_are_the_plain_meshs() {
        let heights = test_level();
        let mut clr = vec![0u16; CELLS];
        clr[40 * GRID + 40] = 1 | (1 << 14);
        let mut lte = vec![200u8; CELLS * 7];
        lte[(40 * GRID + 40) * 7] = 100;
        let relief = create_relief(ReliefHeights::Steps(&heights), Some(&build_relief_data(&clr, &[1200.0, 1200.0], None, None, None, &[], &[])));
        let atlas = build_terrain_atlas(&[None, None], 0, false);
        let mesh = build_relief_mesh(&ReliefMeshInput {
            clr: &clr,
            lte: Some(&lte),
            atlas: &atlas,
            footprint: None,
            hidden: None,
            relief: &relief,
            snow: None,
            sun_vector: None,
            courses: &[],
            vertex_budget: DEFAULT_VERTEX_BUDGET,
            tile_inset: 2.0,
        });
        let plain = build_terrain_mesh(&TerrainInput { heights: Some(&heights), heights_ft: None, clr: &clr, lte: Some(&lte), atlas: &atlas, footprint: None, hidden: None, tile_inset: 2.0, grid: GRID });
        assert!(mesh.has_lte);
        let cell = 40 * GRID + 40;
        let want: Vec<[f32; 2]> = (0..4).map(|k| [plain.mesh.uvs[(cell * 4 + k) * 2], plain.mesh.uvs[(cell * 4 + k) * 2 + 1]]).collect();
        let fine = &mesh.fine;
        let range = fine.chunks[0];
        let mut found = std::collections::BTreeSet::new();
        for i in range.start..range.start + range.count {
            let v = fine.mesh.indices[i as usize] as usize;
            let [x, _, z] = position(fine, v);
            let Some(k) = [[1280.0, -1280.0], [1312.0, -1280.0], [1312.0, -1312.0], [1280.0, -1312.0]].iter().position(|p| p[0] == x && p[1] == z) else { continue };
            let uv = [fine.mesh.uvs[v * 2], fine.mesh.uvs[v * 2 + 1]];
            if (uv[0] - want[k][0]).abs() < 1e-6 && (uv[1] - want[k][1]).abs() < 1e-6 {
                found.insert(k);
            }
        }
        assert_eq!(found.into_iter().collect::<Vec<_>>(), [0, 1, 2, 3]);
        let mut darkest = 255.0f32;
        for v in 0..fine.mesh.positions.len() / 3 {
            if fine.mesh.positions[v * 3] == 1280.0 && fine.mesh.positions[v * 3 + 2] == -1280.0 {
                darkest = darkest.min(fine.mesh.shade[v] * 255.0);
            }
        }
        assert_eq!(darkest.round(), 100.0);
    }

    #[test]
    fn with_the_levels_sun_a_rough_cells_shade_follows_its_relief() {
        let heights = test_level();
        let lit = mesh_of(&heights, &[], DEFAULT_VERTEX_BUDGET, Some([46333.0, -46333.0, 0.0])).mesh.fine;
        let unlit = mesh_of(&heights, &[], DEFAULT_VERTEX_BUDGET, None).mesh.fine;
        assert_eq!(lit.mesh.shade.len(), unlit.mesh.shade.len());
        let (mut changed, mut same) = (0, 0);
        for v in 0..lit.mesh.shade.len() {
            if lit.mesh.shade[v] != unlit.mesh.shade[v] {
                changed += 1;
            } else {
                same += 1;
            }
            let byte = (lit.mesh.shade[v] * 255.0).round();
            assert!((127.0..=255.0).contains(&byte));
        }
        assert!(changed > 500, "{changed}");
        assert!(same > changed);
    }

    #[test]
    fn a_stadiums_footprint_limits_the_mesh() {
        let heights = test_level();
        let footprint = Footprint { col0: 113, col1: 127, row0: 93, row1: 107 };
        let clr = vec![0u16; CELLS];
        let fp = omc_rules::terrain_relief::Footprint { col0: 113, col1: 127, row0: 93, row1: 107 };
        let relief = create_relief(ReliefHeights::Steps(&heights), Some(&build_relief_data(&clr, &[1200.0], None, None, Some(fp), &[], &[])));
        let atlas = build_terrain_atlas(&[None, None], 0, false);
        let mesh = build_relief_mesh(&ReliefMeshInput {
            clr: &clr,
            lte: None,
            atlas: &atlas,
            footprint: Some(footprint),
            hidden: None,
            relief: &relief,
            snow: None,
            sun_vector: None,
            courses: &[],
            vertex_budget: DEFAULT_VERTEX_BUDGET,
            tile_inset: 2.0,
        });
        assert_eq!(mesh.cuts.iter().sum::<usize>(), 14 * 14);
        for v in 0..mesh.fine.mesh.positions.len() / 3 {
            let [x, _, z] = position(&mesh.fine, v);
            assert!((113.0 * 32.0..=127.0 * 32.0).contains(&x) && (93.0 * 32.0..=107.0 * 32.0).contains(&-z));
        }
    }

    #[test]
    fn the_samples_are_the_meshs_own() {
        let b = mesh_of(&test_level(), &[], DEFAULT_VERTEX_BUDGET, None);
        // On the cliff, at a sample place, the sample is the mesh's vertex there; elsewhere the surface itself.
        let (x, z) = (125.0 * 32.0 + 8.0, 50.0 * 32.0 + 12.0);
        assert!((b.mesh.samples.height_at_sample(&b.relief, x, z) - b.relief.height_at(x, z)).abs() < 1e-4);
        assert_eq!(b.mesh.samples.height_at_sample(&b.relief, x + 1.0, z), b.relief.height_at(x + 1.0, z));
    }

    // tests/drawn-ground.test.mjs

    #[test]
    fn the_drawn_grounds_height_at_a_place_is_that_of_the_triangle_drawn_there() {
        let b = mesh_of(&test_level(), &[], DEFAULT_VERTEX_BUDGET, None);
        let fine = &b.mesh.fine;
        let drawn = DrawnGround::new(&fine.mesh.positions, &fine.mesh.indices, &fine.snow).expect("cell after cell");
        let p = &fine.mesh.positions;
        for v in (0..p.len() / 3).step_by(13) {
            let (x, z) = (p[v * 3] as f64, -p[v * 3 + 2] as f64);
            assert!((drawn.height_at(x, z).unwrap() - p[v * 3 + 1] as f64).abs() < 1e-3, "vertex {v}");
        }
        let idx = &fine.mesh.indices;
        let mut apart = 0.0f64;
        for t in (0..idx.len() / 3).step_by(17) {
            let (a, bb, c) = (idx[t * 3] as usize, idx[t * 3 + 1] as usize, idx[t * 3 + 2] as usize);
            let x = (p[a * 3] as f64 + p[bb * 3] as f64 + p[c * 3] as f64) / 3.0;
            let z = -(p[a * 3 + 2] as f64 + p[bb * 3 + 2] as f64 + p[c * 3 + 2] as f64) / 3.0;
            let flat = (p[a * 3 + 1] as f64 + p[bb * 3 + 1] as f64 + p[c * 3 + 1] as f64) / 3.0;
            assert!((drawn.height_at(x, z).unwrap() - flat).abs() < 1e-3, "triangle {t}");
            apart = apart.max((flat - b.relief.height_at(x, z)).abs());
        }
        assert!(apart > 0.01, "{apart}");
        assert_eq!(drawn.height_at(40.0 * 32.0 + 5.0 + 8192.0, 40.0 * 32.0 + 9.0 - 8192.0), drawn.height_at(40.0 * 32.0 + 5.0, 40.0 * 32.0 + 9.0));
        assert!(!drawn.has_snow());
        assert_eq!(drawn.snow_at(1000.0, 1000.0), 0.0);
    }

    #[test]
    fn on_a_mesh_cut_coarse_a_point_on_the_surface_can_be_under_or_over_the_mesh() {
        let b = mesh_of(&test_level(), &[], 270_000, None);
        let fine = &b.mesh.fine;
        let drawn = DrawnGround::new(&fine.mesh.positions, &fine.mesh.indices, &fine.snow).unwrap();
        let (mut over, mut under) = (0.0f64, 0.0f64);
        for i in 0..4000u64 {
            let x = (20.0 + ((i * 7919) % 12000) as f64 / 100.0) * 32.0;
            let z = (20.0 + ((i * 104729) % 9000) as f64 / 100.0) * 32.0;
            let off = drawn.height_at(x, z).unwrap() - b.relief.height_at(x, z);
            over = over.max(off);
            under = under.min(off);
        }
        assert!(over > 0.05 && under < -0.05, "{over} {under}");
        assert!(b.mesh.tolerance_ft > 0.1);
    }

    #[test]
    fn a_mesh_whose_triangles_do_not_come_cell_after_cell_cannot_be_read() {
        let positions = [0.0, 0.0, 0.0, 32.0, 0.0, 0.0, 32.0, 0.0, -32.0, 0.0, 0.0, -32.0, 64.0, 0.0, 0.0, 96.0, 0.0, 0.0, 96.0, 0.0, -32.0];
        assert!(DrawnGround::new(&positions, &[0, 1, 2, 4, 5, 6, 0, 2, 3], &[]).is_none());
        let drawn = DrawnGround::new(&positions, &[0, 1, 2, 0, 2, 3, 4, 5, 6], &[]).unwrap();
        assert_eq!(drawn.height_at(10.0, 20.0), Some(0.0));
        assert_eq!(drawn.height_at(5000.0, 5000.0), None);
        assert_eq!(drawn.snow_at(5000.0, 5000.0), 0.0);
    }

    #[test]
    fn heights_in_feet_are_read_as_feet() {
        let feet: Vec<f32> = (0..CELLS).map(|i| (i % 256) as f32 * 0.5).collect();
        let relief = create_relief(ReliefHeights::Feet(&feet), None);
        assert!((relief.sim_at(320.0, 0.0) - 5.0).abs() < 1e-6);
    }
}

/// The mesh is OpenMTM2's: sums over the test level's two levels as node gives them (relief-mesh.js).
#[cfg(test)]
mod js_mesh {
    use super::*;
    use crate::terrain_mesh::build_terrain_atlas;
    use omc_rules::terrain_relief::{build_relief_data, create_relief, ReliefHeights};

    #[test]
    fn the_mesh_is_openmtm2s() {
        let cells = GRID * GRID;
        let mut heights = vec![20u8; cells];
        for row in 0..GRID {
            for col in 0..GRID {
                let (r, c) = (row as f64, col as f64);
                let hill = (30.0 - js_hypot(&[c - 40.0, r - 40.0]) * 2.2).max(0.0);
                let cliff = if (120..135).contains(&col) && row > 20 && row < 110 { 70.0 } else { 0.0 };
                let pit = (12.0 - js_hypot(&[c - 90.0, r - 150.0])).max(0.0);
                heights[row * GRID + col] = js_round(20.0 + hill + cliff - pit) as u8;
            }
        }
        let clr = vec![0u16; cells];
        let relief = create_relief(ReliefHeights::Steps(&heights), Some(&build_relief_data(&clr, &[1200.0, 100.0], None, None, None, &[], &[])));
        let atlas = build_terrain_atlas(&[None, None], 0, false);
        let course = vec![CourseStraight { start_ft: [500.0, 0.0, 1296.0], end_ft: [2100.0, 0.0, 1296.0], track_width_ft: 0.0 }];
        let m = build_relief_mesh(&ReliefMeshInput {
            clr: &clr,
            lte: None,
            atlas: &atlas,
            footprint: None,
            hidden: None,
            relief: &relief,
            snow: None,
            sun_vector: Some([46333.0, -46333.0, 0.0]),
            courses: std::slice::from_ref(&course),
            vertex_budget: DEFAULT_VERTEX_BUDGET,
            tile_inset: 2.0,
        });
        assert_eq!(m.tolerance_ft, 0.1);
        assert_eq!(m.cuts, [64846, 276, 197, 217]);
        let want = [(288634usize, 512532usize, 58904560.023872375f64, 216475.50094612315f64, 73342198f64, 34929897f64, 67950888390u64), (262232, 393534, 11461363.651687622, 196674.00073282048, 66867251.0, 33200881.0, 51585228874)];
        for (l, w) in [&m.fine, &m.coarse].into_iter().zip(want) {
            assert_eq!(l.mesh.positions.len() / 3, w.0);
            assert_eq!(l.mesh.indices.len(), w.1);
            assert_eq!(l.mesh.positions.iter().map(|&v| v as f64).sum::<f64>(), w.2);
            assert_eq!(l.mesh.uvs.iter().map(|&v| v as f64).sum::<f64>(), w.3);
            assert_eq!(l.mesh.shade.iter().map(|&v| (v * 255.0).round() as f64).sum::<f64>(), w.4);
            assert_eq!(l.mesh.normals.iter().map(|&v| (v * 127.0).round() as f64).sum::<f64>(), w.5);
            assert_eq!(l.mesh.indices.iter().map(|&v| v as u64).sum::<u64>(), w.6);
            assert_eq!((l.chunks[0].low, (l.chunks[0].high * 1e4).round() / 1e4), (40.0, 99.7056));
        }
    }
}

/// The snow cases of OpenMTM2's tests/relief-mesh.test.mjs and tests/drawn-ground.test.mjs, with the counts and sums node
/// gives for them.
#[cfg(test)]
mod snow_tests {
    use super::*;
    use crate::terrain_mesh::build_terrain_atlas;
    use omc_rules::drawn_ground::DrawnGround;
    use omc_rules::snow_cover::{SnowCover, SNOW_MAX_FT, SNOW_TRACK_SHARE};
    use omc_rules::terrain_relief::{build_relief_data, create_relief, ReliefData, ReliefHeights};
    use std::collections::HashMap;

    const CELLS: usize = GRID * GRID;

    fn byte(feet: f32) -> u32 {
        (feet as f64 / SNOW_DEPTH_SCALE_FT * 255.0).round() as u32
    }

    /// Level ground at `height` with a course across it (the tests' `course`).
    fn level(height: u8, values: &[f64]) -> (Relief, ReliefData) {
        let course = vec![CourseStraight { start_ft: [1000.0, 0.0, 3000.0], end_ft: [5000.0, 0.0, 3000.0], track_width_ft: 40.0 }];
        let data = build_relief_data(&vec![0u16; CELLS], values, None, None, None, &[], std::slice::from_ref(&course));
        (create_relief(ReliefHeights::Steps(&vec![height; CELLS]), Some(&data)), data)
    }

    fn mesh(relief: &Relief, snow: Option<&dyn ReliefSnow>) -> ReliefMesh {
        let atlas = build_terrain_atlas(&[None, None], 0, false);
        build_relief_mesh(&ReliefMeshInput {
            clr: &vec![0u16; CELLS],
            lte: None,
            atlas: &atlas,
            footprint: None,
            hidden: None,
            relief,
            snow,
            sun_vector: None,
            courses: &[],
            vertex_budget: DEFAULT_VERTEX_BUDGET,
            tile_inset: 2.0,
        })
    }

    fn position(l: &ReliefLevel, v: usize) -> [f32; 3] {
        [l.mesh.positions[v * 3], l.mesh.positions[v * 3 + 1], l.mesh.positions[v * 3 + 2]]
    }

    #[test]
    fn built_for_snow_every_vertex_carries_the_snows_settled_depth() {
        let (relief, data) = level(30, &[200.0]);
        let snow = SnowCover::new(|x, z| relief.height_at(x, z), &data.calm, Some(&data.smooth), None);
        let bare = mesh(&relief, None);
        let m = mesh(&relief, Some(&snow));
        assert!(bare.fine.snow.is_empty());
        assert_eq!(bare.cuts, [CELLS, 0, 0, 0]);
        assert_eq!(m.cuts, [65147, 43, 346, 0]);
        assert!(m.cuts[2] + m.cuts[3] > 200);
        assert!(m.cuts[0] as f64 > CELLS as f64 * 0.97);
        // node: vertices, indices, the sums of the positions and of the snow bytes.
        let want = [(271628usize, 432312usize, 16094832.0f64, 20744270u64), (262188, 393384, 15729808.0, 20354517)];
        for (l, w) in [&m.fine, &m.coarse].into_iter().zip(want) {
            assert_eq!((l.mesh.positions.len() / 3, l.mesh.indices.len()), (w.0, w.1));
            assert_eq!(l.mesh.positions.iter().map(|&v| v as f64).sum::<f64>(), w.2);
            assert_eq!(l.snow.iter().map(|&s| byte(s) as u64).sum::<u64>(), w.3);
            assert_eq!(l.snow.len(), l.mesh.positions.len() / 3);
            let mut by_place = HashMap::new();
            let (mut on_course, mut open) = (0u32, 0u32);
            for v in 0..l.snow.len() {
                let [x, _, z] = position(l, v);
                // The byte is the depth at the vertex.
                if v % 11 == 0 {
                    let d = snow.depth_at(x as f64, -z as f64, None) as f32 as f64;
                    assert_eq!(byte(l.snow[v]), ((d / SNOW_DEPTH_SCALE_FT) * 255.0).round().min(255.0) as u32, "vertex {v}");
                }
                // Points that share a place share a depth.
                let s = *by_place.entry((x.to_bits(), z.to_bits())).or_insert(l.snow[v]);
                assert_eq!(s, l.snow[v]);
                if (-z - 3000.0).abs() < 8.0 && x > 1500.0 && x < 4500.0 {
                    on_course = on_course.max(byte(l.snow[v]));
                }
                if (-z - 6000.0).abs() < 40.0 {
                    open = open.max(byte(l.snow[v]));
                }
            }
            assert!(on_course as f64 / 255.0 * SNOW_DEPTH_SCALE_FT <= SNOW_MAX_FT * SNOW_TRACK_SHARE + 0.01, "{on_course}");
            assert!(open as f64 / 255.0 * SNOW_DEPTH_SCALE_FT > SNOW_MAX_FT * 0.8, "{open}");
        }
    }

    #[test]
    fn built_for_snow_the_mesh_says_how_deep_the_snow_settles_between_its_points() {
        let (relief, data) = level(10, &[1200.0, 100.0]);
        let snow = SnowCover::new(|x, z| relief.height_at(x, z), &data.calm, Some(&data.smooth), None);
        let m = mesh(&relief, Some(&snow));
        let fine = &m.fine;
        assert_eq!(fine.mesh.positions.iter().map(|&v| v as f64).sum::<f64>(), 5229712.0);
        assert_eq!(fine.snow.iter().map(|&s| byte(s) as u64).sum::<u64>(), 20744270);
        let drawn = DrawnGround::new(&fine.mesh.positions, &fine.mesh.indices, &fine.snow).unwrap();
        assert!(drawn.has_snow());
        let mut deepest = 0.0f64;
        for v in (0..fine.snow.len()).step_by(5) {
            let (x, z) = (fine.mesh.positions[v * 3] as f64, -fine.mesh.positions[v * 3 + 2] as f64);
            assert!((drawn.snow_at(x, z) - fine.snow[v] as f64).abs() < 1e-3, "vertex {v}");
            deepest = deepest.max(drawn.snow_at(x, z));
        }
        assert!(deepest > 0.8 && deepest < SNOW_DEPTH_SCALE_FT);
        // node: 0.023529411764705882 and 0.6812254901960793 (the JS sums the bytes before scaling them).
        assert!((drawn.snow_at(3000.0, 3000.0) - 0.023529411764705882).abs() < 1e-6);
        assert!((drawn.snow_at(3003.3, 3100.7) - 0.6812254901960793).abs() < 1e-6);
    }
}
