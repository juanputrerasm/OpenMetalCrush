//! The ground as it is drawn with "Smooth terrain" on (docs/VISUALS.md, "Terrain"). Ports OpenMTM2
//! `src/game/terrain-relief.js`.
//!
//! The game's ground is a 256 x 256 grid of 32 ft cells, two flat triangles each (MTM2_PHYSICS.md 2.1). The simulation
//! keeps standing on exactly that. What is drawn is a second surface built on top of it, a function of position:
//!
//! ```text
//! drawn = sim + w * (round(smooth) - sim) + w * detail
//! ```
//!
//! Nothing here changes the simulation. `conform_pose` moves a drawn truck by the difference between the two surfaces
//! under its wheels, so it sits on the ground the player sees.
//!
//! This file also holds what the port's other scenery shares with the drawn ground: the world's gradient noise
//! (`world_noise`, `world_noise3`), which repeats with the world, and circles over the ground indexed by cell
//! (`index_circles`).

pub const GRID: usize = 256;
pub const CELL_FT: f64 = 32.0;
pub const STEP_FT: f64 = 2.0;
pub const WORLD_FT: f64 = GRID as f64 * CELL_FT;
pub(crate) const MASK: i64 = GRID as i64 - 1;

/// `smoothstep` as terrain-relief.js has it.
pub fn smoothstep(a: f64, b: f64, v: f64) -> f64 {
    let t = if v <= a {
        0.0
    } else if v >= b {
        1.0
    } else {
        (v - a) / (b - a)
    };
    t * t * (3.0 - 2.0 * t)
}

/// JavaScript's `Math.hypot` as V8 works it out (scaled by the largest, summed with compensation), so lengths agree
/// with OpenMTM2's to the last bit.
pub fn js_hypot(values: &[f64]) -> f64 {
    let mut max = 0.0f64;
    for &v in values {
        let a = v.abs();
        if a.is_nan() {
            return f64::NAN;
        }
        if a == f64::INFINITY {
            return f64::INFINITY;
        }
        if a > max {
            max = a;
        }
    }
    if max == 0.0 {
        return 0.0;
    }
    let (mut sum, mut compensation) = (0.0f64, 0.0f64);
    for &v in values {
        let n = v.abs() / max;
        let summand = n * n - compensation;
        let preliminary = sum + summand;
        compensation = (preliminary - sum) - summand;
        sum = preliminary;
    }
    sum.sqrt() * max
}

/// A game coordinate wrapped into the world, 0 to `WORLD_FT` (`wrapFt`).
pub fn wrap_ft(v: f64) -> f64 {
    let w = v % WORLD_FT;
    if w < 0.0 {
        w + WORLD_FT
    } else {
        w
    }
}

/// Circles over the ground, `x, z, inner, outer` each, indexed by the cells they reach so that a query looks only at
/// those near it (`indexCircles`). `factor` is 0 inside a circle's inner radius, 1 beyond its outer one, and the least of
/// all circles in reach; `beyond` is how far a point lies outside the nearest circle's inner radius, feet (negative
/// inside it, infinity out of every circle's reach).
#[derive(Debug, Clone, Default)]
pub struct Circles {
    circles: Vec<f32>,
    starts: Vec<u32>,
    listed: Vec<u32>,
}

pub fn index_circles(circles: &[f32]) -> Circles {
    let cells = GRID * GRID;
    let count = circles.len() / 4;
    let each_cell = |k: usize, visit: &mut dyn FnMut(usize)| {
        let (x, z, reach) = (circles[k * 4] as f64, circles[k * 4 + 1] as f64, circles[k * 4 + 3] as f64);
        let c0 = ((x - reach) / CELL_FT).floor() as i64;
        let c1 = ((x + reach) / CELL_FT).floor() as i64;
        let r0 = ((z - reach) / CELL_FT).floor() as i64;
        let r1 = ((z + reach) / CELL_FT).floor() as i64;
        // A circle wider than the world reaches every cell once.
        let cols = (GRID as i64).min(c1 - c0 + 1);
        let rows = (GRID as i64).min(r1 - r0 + 1);
        for r in 0..rows {
            for c in 0..cols {
                visit((((r0 + r) & MASK) * GRID as i64 + ((c0 + c) & MASK)) as usize);
            }
        }
    };
    let mut starts = vec![0u32; cells + 1];
    for k in 0..count {
        each_cell(k, &mut |cell| starts[cell + 1] += 1);
    }
    for cell in 0..cells {
        starts[cell + 1] += starts[cell];
    }
    let mut listed = vec![0u32; starts[cells] as usize];
    let mut fill: Vec<u32> = starts[..cells].to_vec();
    for k in 0..count {
        each_cell(k, &mut |cell| {
            listed[fill[cell] as usize] = k as u32;
            fill[cell] += 1;
        });
    }
    Circles { circles: circles.to_vec(), starts, listed }
}

impl Circles {
    /// The circles as given, four numbers each.
    pub fn raw(&self) -> &[f32] {
        &self.circles
    }

    /// Whether any circle reaches `cell`.
    pub fn reaches(&self, cell: usize) -> bool {
        self.starts[cell + 1] > self.starts[cell]
    }

    fn apart(&self, k: usize, x: f64, z: f64) -> f64 {
        let mut dx = (x - self.circles[k] as f64).abs();
        let mut dz = (z - self.circles[k + 1] as f64).abs();
        if dx > WORLD_FT / 2.0 {
            dx = WORLD_FT - dx;
        }
        if dz > WORLD_FT / 2.0 {
            dz = WORLD_FT - dz;
        }
        js_hypot(&[dx, dz])
    }

    pub fn beyond(&self, cell: usize, x: f64, z: f64) -> f64 {
        let mut least = f64::INFINITY;
        for n in self.starts[cell]..self.starts[cell + 1] {
            let k = self.listed[n as usize] as usize * 4;
            let past = self.apart(k, x, z) - self.circles[k + 2] as f64;
            if past < least {
                least = past;
            }
        }
        least
    }

    pub fn factor(&self, cell: usize, x: f64, z: f64) -> f64 {
        let mut least = 1.0;
        for n in self.starts[cell]..self.starts[cell + 1] {
            let k = self.listed[n as usize] as usize * 4;
            let free = smoothstep(self.circles[k + 2] as f64, self.circles[k + 3] as f64, self.apart(k, x, z));
            if free < least {
                least = free;
            }
        }
        least
    }
}

/// Gradient noise that repeats with the world, so the drawn ground joins itself across the wrap: 32 directions.
static GRADIENTS: std::sync::LazyLock<[f64; 64]> = std::sync::LazyLock::new(|| {
    let mut out = [0.0; 64];
    for i in 0..32 {
        // Float32Array in the JS.
        out[i * 2] = ((i as f64 / 32.0) * std::f64::consts::PI * 2.0).cos() as f32 as f64;
        out[i * 2 + 1] = ((i as f64 / 32.0) * std::f64::consts::PI * 2.0).sin() as f32 as f64;
    }
    out
});

/// `latticeHash`: Math.imul's 32-bit wrapping products.
pub fn lattice_hash(ix: i32, iz: i32, seed: i32) -> u32 {
    let mut h = ix.wrapping_mul(0x27d4eb2d) ^ iz.wrapping_mul(0x165667b1) ^ seed;
    h = (h ^ ((h as u32) >> 15) as i32).wrapping_mul(0x85ebca6bu32 as i32);
    h = (h ^ ((h as u32) >> 13) as i32).wrapping_mul(0xc2b2ae35u32 as i32);
    (h ^ ((h as u32) >> 16) as i32) as u32
}

/// Gradient noise in about -1 to 1 with `periods` lattice cells across the world (`worldNoise`). The periods used are
/// not powers of two, so no lattice line lies along the terrain's own grid.
pub fn world_noise(x: f64, z: f64, periods: i32, seed: i32) -> f64 {
    let p = periods as f64;
    let (fx, fz) = ((x * p) / WORLD_FT, (z * p) / WORLD_FT);
    let (bx, bz) = (fx.floor(), fz.floor());
    let (tx, tz) = (fx - bx, fz - bz);
    let x0 = (((bx as i64 % periods as i64) + periods as i64) % periods as i64) as i32;
    let z0 = (((bz as i64 % periods as i64) + periods as i64) % periods as i64) as i32;
    let x1 = if x0 + 1 == periods { 0 } else { x0 + 1 };
    let z1 = if z0 + 1 == periods { 0 } else { z0 + 1 };
    let g = &*GRADIENTS;
    let g00 = (lattice_hash(x0, z0, seed) & 31) as usize * 2;
    let g10 = (lattice_hash(x1, z0, seed) & 31) as usize * 2;
    let g01 = (lattice_hash(x0, z1, seed) & 31) as usize * 2;
    let g11 = (lattice_hash(x1, z1, seed) & 31) as usize * 2;
    let n00 = g[g00] * tx + g[g00 + 1] * tz;
    let n10 = g[g10] * (tx - 1.0) + g[g10 + 1] * tz;
    let n01 = g[g01] * tx + g[g01 + 1] * (tz - 1.0);
    let n11 = g[g11] * (tx - 1.0) + g[g11 + 1] * (tz - 1.0);
    let sx = tx * tx * tx * (tx * (tx * 6.0 - 15.0) + 10.0);
    let sz = tz * tz * tz * (tz * (tz * 6.0 - 15.0) + 10.0);
    let a = n00 + (n10 - n00) * sx;
    let b = n01 + (n11 - n01) * sx;
    (a + (b - a) * sz) * 1.5
}

/// Twelve directions to the middles of a cube's edges: the gradients of the noise in space.
const GRADIENTS_3: [f64; 36] = [
    1., 1., 0., -1., 1., 0., 1., -1., 0., -1., -1., 0., 1., 0., 1., -1., 0., 1., 1., 0., -1., -1., 0., -1., 0., 1., 1., 0., -1., 1., 0., 1., -1., 0., -1., -1.,
];

/// Gradient noise in space, about -1 to 1 (`worldNoise3`): `periods` lattice cells across the world along x and z,
/// where it repeats, and cells of the same size up the height `y`, where it does not.
pub fn world_noise3(x: f64, y: f64, z: f64, periods: i32, seed: i32) -> f64 {
    let scale = periods as f64 / WORLD_FT;
    let (fx, fy, fz) = (x * scale, y * scale, z * scale);
    let (bx, by, bz) = (fx.floor(), fy.floor(), fz.floor());
    let (tx, ty, tz) = (fx - bx, fy - by, fz - bz);
    let pm = periods as i64;
    let x0 = (((bx as i64 % pm) + pm) % pm) as i32;
    let z0 = (((bz as i64 % pm) + pm) % pm) as i32;
    let x1 = if x0 + 1 == periods { 0 } else { x0 + 1 };
    let z1 = if z0 + 1 == periods { 0 } else { z0 + 1 };
    let sx = tx * tx * tx * (tx * (tx * 6.0 - 15.0) + 10.0);
    let sy = ty * ty * ty * (ty * (ty * 6.0 - 15.0) + 10.0);
    let sz = tz * tz * tz * (tz * (tz * 6.0 - 15.0) + 10.0);
    let by = by as i64 as i32;
    let mut total = 0.0;
    for corner in 0..8 {
        let (cx, cy, cz) = (corner & 1, (corner >> 1) & 1, corner >> 2);
        // seed + Math.imul(by + cy, 0x9e3779b1), as 32-bit integers.
        let s = seed.wrapping_add((by.wrapping_add(cy)).wrapping_mul(0x9e3779b1u32 as i32));
        let g = (lattice_hash(if cx != 0 { x1 } else { x0 }, if cz != 0 { z1 } else { z0 }, s) % 12) as usize * 3;
        let dot = GRADIENTS_3[g] * (tx - cx as f64) + GRADIENTS_3[g + 1] * (ty - cy as f64) + GRADIENTS_3[g + 2] * (tz - cz as f64);
        total += dot * (if cx != 0 { sx } else { 1.0 - sx }) * (if cy != 0 { sy } else { 1.0 - sy }) * (if cz != 0 { sz } else { 1.0 - sz });
    }
    total * 1.1
}

/// Detail begins at this slope of the game's ground (rise over run) and reaches its first measure at the second
/// (`DETAIL_SLOPE_START`, `DETAIL_SLOPE_FULL`).
pub const DETAIL_SLOPE_START: f64 = 0.9;
pub const DETAIL_SLOPE_FULL: f64 = 1.5;
/// Ground steeper than the first of these is a cliff; by the second its detail has its full measure.
pub const CLIFF_SLOPE_START: f64 = 1.4;
pub const CLIFF_SLOPE_FULL: f64 = 2.4;
/// The detail's reach across the surface on full rock, feet: on a steep slope, more on a cliff, and its cap measured vertically.
pub const DETAIL_PERP_FT: f64 = 2.2;
pub const CLIFF_PERP_FT: f64 = 2.6;
pub const DETAIL_MAX_FT: f64 = 12.0;

/// How craggy each ground type is, 0 to 1 (`CRAG_BY_TYPE`, types MTM2_PHYSICS.md 2.3); any other type 0.8.
pub fn crag_of(ground_type: i64) -> f64 {
    match ground_type {
        0 | 2 | 7 => 0.8,
        1 | 3 | 10 | 11 | 13 => 0.0,
        4 => 0.55,
        5 => 0.35,
        6 => 0.6,
        8 | 9 => 0.3,
        12 => 1.0,
        _ => 0.8,
    }
}

/// How far past an object's footprint the ground is held to the game's, and where it is free again, feet.
const KEEPOUT_MARGIN_FT: f64 = 6.0;
const KEEPOUT_BLEND_FT: f64 = 26.0;
/// Along the course: a point every so many feet, no detail within the track's half width and this much more, and full
/// detail this far past that.
const COURSE_STEP_FT: f64 = 16.0;
const COURSE_MARGIN_FT: f64 = 12.0;
const COURSE_BLEND_FT: f64 = 36.0;
const COURSE_MIN_HALF_FT: f64 = 24.0;

/// A stadium's footprint in cells (`footprint`): only the cells inside it are drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Footprint {
    pub col0: i64,
    pub col1: i64,
    pub row0: i64,
    pub row1: i64,
}

/// Something placed on the ground that holds it to the game's: where it stands, game feet, and how far its model
/// reaches (`buildReliefData` `objects`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Keepout {
    pub x: f64,
    pub z: f64,
    pub radius: f64,
}

/// A straight of a SIT course, game feet (`courses`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CourseStraight {
    pub start_ft: [f64; 3],
    pub end_ft: [f64; 3],
    pub track_width_ft: f64,
}

/// What the drawn surface needs besides the heights (`buildReliefData`): `smooth` and `crag` a grid corner, 0 to 255;
/// `keepouts` and `calm` four numbers a circle (x, z, inner, outer).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ReliefData {
    pub smooth: Vec<u8>,
    pub crag: Vec<u8>,
    pub keepouts: Vec<f32>,
    pub calm: Vec<f32>,
}

/// `buildReliefData`. `clr` is the level's cell words, `texture_values` each texture's `.TTY` value, `ra0`/`ra1` the
/// ground box layers (a cell where they differ holds a box), `courses` each a SIT course's straights in order.
pub fn build_relief_data(
    clr: &[u16], texture_values: &[f64], ra0: Option<&[u8]>, ra1: Option<&[u8]>, footprint: Option<Footprint>, objects: &[Keepout], courses: &[Vec<CourseStraight>],
) -> ReliefData {
    let cells = GRID * GRID;
    let mut cell_crag = vec![0f32; cells];
    let mut boxed = vec![false; cells];
    for cell in 0..cells {
        let value = clr.get(cell).and_then(|w| texture_values.get((w & 0x0fff) as usize)).copied().unwrap_or(0.0);
        cell_crag[cell] = crag_of((value / 100.0).floor() as i64) as f32;
        if let (Some(a), Some(b)) = (ra0, ra1) {
            if a.get(cell) != b.get(cell) {
                boxed[cell] = true;
            }
        }
    }
    let mut smooth = vec![255u8; cells];
    let mut crag = vec![0u8; cells];
    let g = GRID as i64;
    for row in 0..g {
        for col in 0..g {
            let (r0, c0) = ((row - 1) & MASK, (col - 1) & MASK);
            let (a, b, c, d) = ((r0 * g + c0) as usize, (r0 * g + col) as usize, (row * g + c0) as usize, (row * g + col) as usize);
            let corner = (row * g + col) as usize;
            crag[corner] = js_round((cell_crag[a] as f64 + cell_crag[b] as f64 + cell_crag[c] as f64 + cell_crag[d] as f64) * 0.25 * 255.0) as u8;
            if boxed[a] || boxed[b] || boxed[c] || boxed[d] {
                smooth[corner] = 0;
            }
            if let Some(f) = footprint {
                if col <= f.col0 || col >= f.col1 || row <= f.row0 || row >= f.row1 {
                    smooth[corner] = 0;
                }
            }
        }
    }
    let mut keepouts = Vec::with_capacity(objects.len() * 4);
    for o in objects {
        let inner = o.radius.max(0.0) + KEEPOUT_MARGIN_FT;
        keepouts.extend_from_slice(&[wrap_ft(o.x) as f32, wrap_ft(o.z) as f32, inner as f32, (inner + KEEPOUT_BLEND_FT) as f32]);
    }
    let mut calm: Vec<f32> = Vec::new();
    let mut along = |from: [f64; 3], to: [f64; 3], half: f64| {
        let length = js_hypot(&[to[0] - from[0], to[2] - from[2]]);
        let steps = ((length / COURSE_STEP_FT).ceil() as i64).max(1);
        let inner = COURSE_MIN_HALF_FT.max(half) + COURSE_MARGIN_FT;
        for k in 0..=steps {
            let (kf, sf) = (k as f64, steps as f64);
            calm.extend_from_slice(&[
                wrap_ft(from[0] + ((to[0] - from[0]) * kf) / sf) as f32,
                wrap_ft(from[2] + ((to[2] - from[2]) * kf) / sf) as f32,
                inner as f32,
                (inner + COURSE_BLEND_FT) as f32,
            ]);
        }
    };
    for course in courses {
        for (i, straight) in course.iter().enumerate() {
            let half = straight.track_width_ft / 2.0;
            along(straight.start_ft, straight.end_ft, half);
            let next = &course[(i + 1) % course.len()];
            if course.len() > 1 {
                along(straight.end_ft, next.start_ft, half.max(next.track_width_ft / 2.0));
            }
        }
    }
    ReliefData { smooth, crag, keepouts, calm }
}

/// JavaScript's `Math.round`: halves up.
fn js_round(v: f64) -> f64 {
    (v + 0.5).floor()
}

/// A ridge from noise: highest along the noise's zero lines, with the crest rounded so a mesh cut every few feet can
/// follow it.
fn ridge(n: f64) -> f64 {
    let r = 1.0 - (n * n + 0.03).sqrt();
    r * r
}

/// The detail's shape at a point, about -1 to 1 (`detailShape`): `crag` 0 is soft ground, 1 is rock; `height` is the
/// smooth surface there.
fn detail_shape(x: f64, z: f64, height: f64, crag: f64) -> f64 {
    let soft = 0.6 * world_noise(x, z, 60, 11) + 0.3 * world_noise(x, z, 130, 12);
    if crag <= 0.0 {
        return soft * 0.5;
    }
    let ridges = (ridge(world_noise3(x, height, z, 50, 21)) * 0.42
        + ridge(world_noise3(x, height, z, 104, 22)) * 0.31
        + ridge(world_noise3(x, height, z, 210, 23)) * 0.18
        + ridge(world_noise3(x, height, z, 390, 24)) * 0.09
        - 0.49)
        * 2.6;
    let band = height / 13.0 + 0.7 * world_noise(x, z, 52, 31);
    let fold = (band - band.floor() - 0.5).abs() * 2.0;
    let layers = smoothstep(0.2, 0.8, fold) - 0.5;
    let rock = ridges * 0.65 + layers * 1.0;
    soft * 0.5 * (1.0 - crag) + rock * crag
}

/// The rounding (`ROUND`): the smooth surface at a point is its weighted mean over a square of points `ROUND_STEP_FT`
/// apart, `ROUND_TAPS` either way, by `ROUND_WEIGHTS` along each axis.
pub const ROUND_STEP_FT: f64 = CELL_FT / 8.0;
pub const ROUND_TAPS: i64 = 3;
pub const ROUND_WEIGHTS: [f64; 7] = [1.0 / 64.0, 6.0 / 64.0, 15.0 / 64.0, 20.0 / 64.0, 15.0 / 64.0, 6.0 / 64.0, 1.0 / 64.0];

/// How far the detail reaches at a slope, feet measured vertically, before the ground type scales it (`detailReachFt`).
pub fn detail_reach_ft(slope: f64) -> f64 {
    if slope <= DETAIL_SLOPE_START {
        return 0.0;
    }
    let across = DETAIL_PERP_FT * smoothstep(DETAIL_SLOPE_START, DETAIL_SLOPE_FULL, slope) + CLIFF_PERP_FT * smoothstep(CLIFF_SLOPE_START, CLIFF_SLOPE_FULL, slope);
    DETAIL_MAX_FT.min(across * (1.0 + slope * slope).sqrt())
}

/// The game's surface in a cell (`triangleHeight`): corner heights, the place in the cell (0 to 1) and whether it splits
/// along its main diagonal.
pub fn triangle_height(h00: f64, h01: f64, h10: f64, h11: f64, fx: f64, fz: f64, main: bool) -> f64 {
    if main {
        return if fz < fx { h00 + (h01 - h00) * fx + (h11 - h01) * fz } else { h00 + (h11 - h10) * fx + (h10 - h00) * fz };
    }
    if fz < 1.0 - fx {
        h01 + (h00 - h01) * (1.0 - fx) + (h10 - h00) * fz
    } else {
        h01 + (h10 - h11) * (1.0 - fx) + (h11 - h01) * fz
    }
}

/// The level's corner heights for `create_relief`: the `.RAW`'s bytes (2 ft steps) or, on a finer level (CART Precision
/// Racing), its corner heights in feet.
#[derive(Debug, Clone, Copy)]
pub enum ReliefHeights<'a> {
    Steps(&'a [u8]),
    Feet(&'a [f32]),
}

/// Where a query is (`locate`'s slots): the cell's corners, the game's triangle under the point, its weights and the
/// steepness on its edges. Kept on the stack, so the relief is shared between threads.
#[derive(Clone, Copy)]
struct Place {
    wx: f64,
    wz: f64,
    u: f64,
    v: f64,
    i00: usize,
    i01: usize,
    i10: usize,
    i11: usize,
    i1: usize,
    i2: usize,
    i3: usize,
    x1: f64,
    z1: f64,
    x2: f64,
    z2: f64,
    x3: f64,
    z3: f64,
    b1: f64,
    b2: f64,
    b3: f64,
    e12: f64,
    e23: f64,
    e31: f64,
    main: bool,
}

/// The drawn surface over a level's heights (`createRelief`). Pure, with no allocation per query.
#[derive(Debug, Clone)]
pub struct Relief {
    /// Corner heights in feet (`heights[i] * stepFt`, exact).
    heights: Vec<f64>,
    smooth: Vec<u8>,
    crag: Vec<u8>,
    slope_x: Vec<f32>,
    slope_z: Vec<f32>,
    steep: Vec<f32>,
    steep_diagonal: Vec<f32>,
    steep_along_x: Vec<f32>,
    steep_along_z: Vec<f32>,
    steep_corner: Vec<f32>,
    held: Circles,
    calmed: Circles,
    plain: Vec<bool>,
    flat: Vec<bool>,
}

fn limited(before: f64, after: f64) -> f64 {
    if before * after <= 0.0 {
        0.0
    } else {
        (2.0 * before * after) / (before + after)
    }
}

/// A patch edge's inner control height next to the corner at height `from` (`edgeControl`).
fn edge_control(from: f64, to: f64, slope: f64) -> f64 {
    let control = from + slope / 3.0;
    if from < to {
        if control < from {
            from
        } else if control > to {
            to
        } else {
            control
        }
    } else if control > from {
        from
    } else if control < to {
        to
    } else {
        control
    }
}

/// `createRelief`. `data` is `buildReliefData`'s; without it the drawn surface is the game's own. Panics on a heightfield
/// that is not 256 x 256, as the JS throws.
pub fn create_relief(heights: ReliefHeights, data: Option<&ReliefData>) -> Relief {
    let cells = GRID * GRID;
    let heights: Vec<f64> = match heights {
        ReliefHeights::Steps(h) => h.iter().map(|&v| v as f64 * STEP_FT).collect(),
        ReliefHeights::Feet(h) => h.iter().map(|&v| v as f64).collect(),
    };
    assert_eq!(heights.len(), cells, "relief needs {cells} heights, got {}", heights.len());
    let smooth = data.map(|d| d.smooth.clone()).filter(|s| s.len() == cells).unwrap_or_else(|| vec![0; cells]);
    let crag = data.map(|d| d.crag.clone()).filter(|s| s.len() == cells).unwrap_or_else(|| vec![0; cells]);
    let g = GRID as i64;
    let at = |row: i64, col: i64| ((row & MASK) * g + (col & MASK)) as usize;
    let h = |row: i64, col: i64| heights[at(row, col)];

    let mut slope_x = vec![0f32; cells];
    let mut slope_z = vec![0f32; cells];
    for row in 0..g {
        for col in 0..g {
            let here = h(row, col);
            slope_x[(row * g + col) as usize] = limited(here - h(row, col - 1), h(row, col + 1) - here) as f32;
            slope_z[(row * g + col) as usize] = limited(here - h(row - 1, col), h(row + 1, col) - here) as f32;
        }
    }

    let mut steep = vec![0f32; cells * 2];
    for row in 0..g {
        for col in 0..g {
            let (h00, h01, h10, h11) = (h(row, col), h(row, col + 1), h(row + 1, col), h(row + 1, col + 1));
            let cell = (row * g + col) as usize;
            if ((row ^ col) & 1) == 0 {
                steep[cell * 2] = (js_hypot(&[h01 - h00, h11 - h01]) / CELL_FT) as f32;
                steep[cell * 2 + 1] = (js_hypot(&[h11 - h10, h10 - h00]) / CELL_FT) as f32;
            } else {
                steep[cell * 2] = (js_hypot(&[h01 - h00, h10 - h00]) / CELL_FT) as f32;
                steep[cell * 2 + 1] = (js_hypot(&[h11 - h10, h11 - h01]) / CELL_FT) as f32;
            }
        }
    }
    let steep_diagonal: Vec<f32> = (0..cells).map(|c| steep[c * 2].min(steep[c * 2 + 1])).collect();
    let mut steep_along_x = vec![0f32; cells];
    let mut steep_along_z = vec![0f32; cells];
    let mut steep_corner = vec![0f32; cells];
    for row in 0..g {
        for col in 0..g {
            let cell = (row * g + col) as usize;
            let main = ((row ^ col) & 1) == 0;
            let (below, left, below_left) = (at(row - 1, col), at(row, col - 1), at(row - 1, col - 1));
            steep_along_x[cell] = steep[cell * 2].min(steep[below * 2 + 1]);
            let side = if main { 1 } else { 0 };
            steep_along_z[cell] = steep[cell * 2 + side].min(steep[left * 2 + side]);
            steep_corner[cell] = if main {
                steep_diagonal[cell].min(steep_diagonal[left]).min(steep_diagonal[below]).min(steep_diagonal[below_left])
            } else {
                steep[cell * 2].min(steep[left * 2]).min(steep[below * 2 + 1]).min(steep[below_left * 2 + 1])
            };
        }
    }

    let empty: [f32; 0] = [];
    let held = index_circles(data.map(|d| d.keepouts.as_slice()).unwrap_or(&empty));
    let calmed = index_circles(data.map(|d| d.calm.as_slice()).unwrap_or(&empty));

    let mut plain = vec![false; cells];
    let mut held_cell = vec![false; cells];
    for row in 0..g {
        for col in 0..g {
            let (i00, i01, i10, i11) = ((row * g + col) as usize, at(row, col + 1), at(row + 1, col), at(row + 1, col + 1));
            if smooth[i00] == 0 && smooth[i01] == 0 && smooth[i10] == 0 && smooth[i11] == 0 {
                plain[i00] = true;
                held_cell[i00] = true;
                continue;
            }
            let (h00, h01, h10, h11) = (heights[i00], heights[i01], heights[i10], heights[i11]);
            if h00 + h11 != h01 + h10 {
                continue;
            }
            let (sx, sz) = (h01 - h00, h10 - h00);
            let steepest = [
                steep_corner[i00], steep_corner[i01], steep_corner[i10], steep_corner[i11], steep_along_x[i00], steep_along_x[i10], steep_along_z[i00], steep_along_z[i01],
                steep_diagonal[i00],
            ]
            .iter()
            .fold(f64::NEG_INFINITY, |a, &b| a.max(b as f64));
            if steepest * 1.34 > DETAIL_SLOPE_START {
                continue;
            }
            let same = |s: &[f32], v: f64| [i00, i01, i10, i11].iter().all(|&i| s[i] as f64 == v);
            if same(&slope_x, sx) && same(&slope_z, sz) {
                plain[i00] = true;
            }
        }
    }
    let mut flat = vec![false; cells];
    for row in 0..g {
        for col in 0..g {
            let cell = (row * g + col) as usize;
            let mut all = plain[cell];
            if !held_cell[cell] {
                'about: for dr in -1..=1 {
                    for dc in -1..=1 {
                        if !all {
                            break 'about;
                        }
                        let near = at(row + dr, col + dc);
                        all = plain[near] && !held_cell[near];
                    }
                }
            }
            flat[cell] = all;
        }
    }
    Relief { heights, smooth, crag, slope_x, slope_z, steep, steep_diagonal, steep_along_x, steep_along_z, steep_corner, held, calmed, plain, flat }
}

impl Relief {
    fn locate(&self, x: f64, z: f64) -> Place {
        let wx = if (0.0..WORLD_FT).contains(&x) { x } else { wrap_ft(x) };
        let wz = if (0.0..WORLD_FT).contains(&z) { z } else { wrap_ft(z) };
        let g = GRID as i64;
        let col = ((wx / CELL_FT).floor() as i64) & MASK;
        let row = ((wz / CELL_FT).floor() as i64) & MASK;
        let (col1, row1) = ((col + 1) & MASK, (row + 1) & MASK);
        let (i00, i01, i10, i11) = ((row * g + col) as usize, (row * g + col1) as usize, (row1 * g + col) as usize, (row1 * g + col1) as usize);
        let u = wx / CELL_FT - col as f64;
        let v = wz / CELL_FT - row as f64;
        let main = ((row ^ col) & 1) == 0;
        let (sx, sz, sd) = (&self.steep_along_x, &self.steep_along_z, &self.steep_diagonal);
        let f = |a: f32| a as f64;
        #[allow(clippy::type_complexity)]
        let (i1, i2, i3, x1, z1, x2, z2, x3, z3, b1, b2, b3, e12, e23, e31): (usize, usize, usize, f64, f64, f64, f64, f64, f64, f64, f64, f64, f64, f64, f64) = if main {
            if v < u {
                (i00, i01, i11, 0., 0., 1., 0., 1., 1., 1. - u, u - v, v, f(sx[i00]), f(sz[i01]), f(sd[i00]))
            } else {
                (i00, i11, i10, 0., 0., 1., 1., 0., 1., 1. - v, u, v - u, f(sd[i00]), f(sx[i10]), f(sz[i00]))
            }
        } else if v < 1.0 - u {
            (i00, i01, i10, 0., 0., 1., 0., 0., 1., 1. - u - v, u, v, f(sx[i00]), f(sd[i00]), f(sz[i00]))
        } else {
            (i01, i11, i10, 1., 0., 1., 1., 0., 1., 1. - v, u + v - 1., 1. - u, f(sz[i01]), f(sx[i10]), f(sd[i00]))
        };
        Place { wx, wz, u, v, i00, i01, i10, i11, i1, i2, i3, x1, z1, x2, z2, x3, z3, b1, b2, b3, e12, e23, e31, main }
    }

    /// The game's own height at a located place: the same arithmetic as `sim_at`.
    fn sim_here(&self, p: &Place) -> f64 {
        let hs = &self.heights;
        triangle_height(hs[p.i00], hs[p.i01], hs[p.i10], hs[p.i11], p.u, p.v, p.main)
    }

    /// The game's own ground at game (x, z) (MTM2_PHYSICS.md 2.1), without the Snow rule (`simAt`).
    pub fn sim_at(&self, x: f64, z: f64) -> f64 {
        let (wx, wz) = (wrap_ft(x), wrap_ft(z));
        let g = GRID as i64;
        let col = ((wx / CELL_FT).floor() as i64) & MASK;
        let row = ((wz / CELL_FT).floor() as i64) & MASK;
        let (col1, row1) = ((col + 1) & MASK, (row + 1) & MASK);
        let hs = &self.heights;
        triangle_height(
            hs[(row * g + col) as usize],
            hs[(row * g + col1) as usize],
            hs[(row1 * g + col) as usize],
            hs[(row1 * g + col1) as usize],
            wx / CELL_FT - col as f64,
            wz / CELL_FT - row as f64,
            ((row ^ col) & 1) == 0,
        )
    }

    /// The slope of the game's triangle under (x, z), rise over run (`simSlopeAt`).
    pub fn sim_slope_at(&self, x: f64, z: f64) -> f64 {
        let (wx, wz) = (wrap_ft(x), wrap_ft(z));
        let col = ((wx / CELL_FT).floor() as i64) & MASK;
        let row = ((wz / CELL_FT).floor() as i64) & MASK;
        let (u, v) = (wx / CELL_FT - col as f64, wz / CELL_FT - row as f64);
        let first = if ((row ^ col) & 1) == 0 { v < u } else { v < 1.0 - u };
        self.steep[(row as usize * GRID + col as usize) * 2 + if first { 0 } else { 1 }] as f64
    }

    /// The smooth surface at game (x, z), before it is rounded: the cubic patch on the game's triangle there (`baseAt`).
    pub fn base_at(&self, x: f64, z: f64) -> f64 {
        let p = self.locate(x, z);
        if self.plain[p.i00] {
            return self.sim_here(&p);
        }
        let hs = &self.heights;
        let (sx, sz) = (&self.slope_x, &self.slope_z);
        let (h1, h2, h3) = (hs[p.i1], hs[p.i2], hs[p.i3]);
        let (x1, z1, x2, z2, x3, z3) = (p.x1, p.z1, p.x2, p.z2, p.x3, p.z3);
        let (b1, b2, b3) = (p.b1, p.b2, p.b3);
        let s = |i: usize, dx: f64, dz: f64| sx[i] as f64 * dx + sz[i] as f64 * dz;
        let c12 = edge_control(h1, h2, s(p.i1, x2 - x1, z2 - z1));
        let c21 = edge_control(h2, h1, s(p.i2, x1 - x2, z1 - z2));
        let c23 = edge_control(h2, h3, s(p.i2, x3 - x2, z3 - z2));
        let c32 = edge_control(h3, h2, s(p.i3, x2 - x3, z2 - z3));
        let c31 = edge_control(h3, h1, s(p.i3, x1 - x3, z1 - z3));
        let c13 = edge_control(h1, h3, s(p.i1, x3 - x1, z3 - z1));
        let edges = (c12 + c21 + c23 + c32 + c31 + c13) / 6.0;
        let mut middle = edges + (edges - (h1 + h2 + h3) / 3.0) / 2.0;
        let (low, high) = (h1.min(h2).min(h3), h1.max(h2).max(h3));
        if middle < low {
            middle = low;
        } else if middle > high {
            middle = high;
        }
        h1 * b1 * b1 * b1
            + h2 * b2 * b2 * b2
            + h3 * b3 * b3 * b3
            + 3.0 * (c12 * b1 * b1 * b2 + c21 * b1 * b2 * b2 + c23 * b2 * b2 * b3 + c32 * b2 * b3 * b3 + c31 * b3 * b3 * b1 + c13 * b1 * b1 * b3)
            + 6.0 * middle * b1 * b2 * b3
    }

    /// The smooth surface at game (x, z), rounded: its weighted mean over the points about it (`roundedAt`, `ROUND`).
    fn rounded_at(&self, x: f64, z: f64) -> f64 {
        let mut sum = 0.0;
        for j in -ROUND_TAPS..=ROUND_TAPS {
            let mut line = 0.0;
            for i in -ROUND_TAPS..=ROUND_TAPS {
                line += ROUND_WEIGHTS[(i + ROUND_TAPS) as usize] * self.base_at(x + i as f64 * ROUND_STEP_FT, z + j as f64 * ROUND_STEP_FT);
            }
            sum += ROUND_WEIGHTS[(j + ROUND_TAPS) as usize] * line;
        }
        sum
    }

    /// The drawn ground at game (x, z) given the rounded smooth surface there (`finish`): held to the game's where
    /// something stands on it, and with its detail where it is steep.
    pub fn finish(&self, x: f64, z: f64, rounded: f64) -> f64 {
        let p = self.locate(x, z);
        let sim = self.sim_here(&p);
        if self.flat[p.i00] {
            return sim;
        }
        let (u, v) = (p.u, p.v);
        let (un, vn) = (1.0 - u, 1.0 - v);
        let sm = &self.smooth;
        let mut weight = (sm[p.i00] as f64 * un * vn + sm[p.i01] as f64 * u * vn + sm[p.i10] as f64 * un * v + sm[p.i11] as f64 * u * v) / 255.0;
        if weight <= 0.0 {
            return sim;
        }
        if self.held.reaches(p.i00) {
            weight *= self.held.factor(p.i00, p.wx, p.wz);
        }
        if weight <= 0.0 {
            return sim;
        }
        let mut drawn = sim + weight * (rounded - sim);
        let sc = &self.steep_corner;
        let (b1, b2, b3) = (p.b1, p.b2, p.b3);
        let steepness = sc[p.i1] as f64 * b1 * (2.0 * b1 - 1.0) + sc[p.i2] as f64 * b2 * (2.0 * b2 - 1.0) + sc[p.i3] as f64 * b3 * (2.0 * b3 - 1.0)
            + 4.0 * (p.e12 * b1 * b2 + p.e23 * b2 * b3 + p.e31 * b3 * b1);
        let mut reach = detail_reach_ft(steepness);
        if reach > 0.0 && self.calmed.reaches(p.i00) {
            reach *= self.calmed.factor(p.i00, p.wx, p.wz);
        }
        if reach > 0.0 {
            let c = &self.crag;
            let rock = (c[p.i00] as f64 * un * vn + c[p.i01] as f64 * u * vn + c[p.i10] as f64 * un * v + c[p.i11] as f64 * u * v) / 255.0;
            if rock > 0.0 {
                drawn += weight * reach * (rock * 1.25).min(1.0) * detail_shape(p.wx, p.wz, rounded, rock);
            }
        }
        drawn
    }

    /// The drawn ground's height at game (x, z), feet (`heightAt`). Any x and z: the world wraps.
    pub fn height_at(&self, x: f64, z: f64) -> f64 {
        let p = self.locate(x, z);
        let sm = &self.smooth;
        if self.flat[p.i00] || (sm[p.i00] == 0 && sm[p.i01] == 0 && sm[p.i10] == 0 && sm[p.i11] == 0) {
            return self.sim_here(&p);
        }
        self.finish(x, z, self.rounded_at(x, z))
    }

    /// How far the drawn ground stands above the game's there, feet (`offsetAt`).
    pub fn offset_at(&self, x: f64, z: f64) -> f64 {
        self.height_at(x, z) - self.sim_at(x, z)
    }

    /// Whether the drawn surface is the game's over the whole of cell (row, col) (`cellIsPlain`).
    pub fn cell_is_plain(&self, row: i64, col: i64) -> bool {
        self.flat[((row & MASK) * GRID as i64 + (col & MASK)) as usize]
    }
}

/// A wheel this far above the game's ground (feet, under the tread) is fully seated, and beyond the second not at all.
const SEATED_FT: f64 = 1.0;
const AIRBORNE_FT: f64 = 5.0;
/// No wheel is moved further than this, feet (`SEAT_LIMIT_FT`).
pub const SEAT_LIMIT_FT: f64 = 2.5;
/// A wheel on ground steeper than the first of these is seated less, and past the second not at all.
const SEAT_SLOPE_START: f64 = 0.75;
const SEAT_SLOPE_END: f64 = 1.05;

/// What `conform_pose` asks of the ground: the game's own height and slope and how far the drawn ground stands off it.
pub trait SeatGround {
    fn sim_at(&self, x: f64, z: f64) -> f64;
    fn sim_slope_at(&self, x: f64, z: f64) -> f64;
    fn offset_at(&self, x: f64, z: f64) -> f64;
}

impl SeatGround for Relief {
    fn sim_at(&self, x: f64, z: f64) -> f64 {
        Relief::sim_at(self, x, z)
    }
    fn sim_slope_at(&self, x: f64, z: f64) -> f64 {
        Relief::sim_slope_at(self, x, z)
    }
    fn offset_at(&self, x: f64, z: f64) -> f64 {
        Relief::offset_at(self, x, z)
    }
}

/// An axle of a pose: how far it travels and how it turns about the truck's length (radians).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SeatAxle {
    pub articulation: f64,
    pub travel: f64,
}

/// A truck's pose as `conform_pose` reads and moves it: game frame, `matrix` row-major body to world.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SeatPose {
    pub pos: [f64; 3],
    pub matrix: [f64; 9],
    pub axles: [SeatAxle; 2],
    /// How far the body was lifted (`seatLift`), 0 when left alone.
    pub seat_lift: f64,
}

/// A truck's pose as it is drawn on the drawn ground (`conformPose`). `hubs` are the wheel anchors in body feet, FR FL
/// RR RL; `ice_level_ft` in Snow the water's level, ground under which is under the level ice. Returns the pose as given
/// when no wheel is moved.
pub fn conform_pose(pose: &SeatPose, relief: &dyn SeatGround, hubs: &[Option<[f64; 3]>; 4], tire_radius_ft: f64, ice_level_ft: Option<f64>) -> SeatPose {
    let m = &pose.matrix;
    let mut lifts = [0.0; 4];
    let mut sum = 0.0;
    for i in 0..4 {
        let Some(hub) = hubs[i] else { continue };
        let axle = pose.axles[if i < 2 { 0 } else { 1 }];
        let a = axle.articulation;
        let (bx, by, bz) = (hub[0] * a.cos(), hub[0] * a.sin() + axle.travel, hub[2]);
        let x = pose.pos[0] + m[0] * bx + m[1] * by + m[2] * bz;
        let y = pose.pos[1] + m[3] * bx + m[4] * by + m[5] * bz;
        let z = pose.pos[2] + m[6] * bx + m[7] * by + m[8] * bz;
        let ground_ft = relief.sim_at(x, z);
        if ice_level_ft.is_some_and(|ice| ground_ft < ice) {
            continue;
        }
        let clear = y - tire_radius_ft - ground_ft;
        let seated = (1.0 - smoothstep(SEATED_FT, AIRBORNE_FT, clear.abs())) * (1.0 - smoothstep(SEAT_SLOPE_START, SEAT_SLOPE_END, relief.sim_slope_at(x, z)));
        lifts[i] = if seated > 0.0 { seated * relief.offset_at(x, z).clamp(-SEAT_LIMIT_FT, SEAT_LIMIT_FT) } else { 0.0 };
        sum += lifts[i];
    }
    let lift = sum / 4.0;
    if lifts.iter().all(|&v| v == 0.0) {
        return *pose;
    }
    let mut out = *pose;
    for k in 0..2 {
        let (right, left) = (hubs[k * 2], hubs[k * 2 + 1]);
        let span = match (right, left) {
            (Some(r), Some(l)) => r[0] - l[0],
            _ => 0.0,
        };
        let axle = &mut out.axles[k];
        axle.travel += (lifts[k * 2] + lifts[k * 2 + 1]) / 2.0 - lift;
        axle.articulation += if span.abs() > 1e-6 { (lifts[k * 2] - lifts[k * 2 + 1]) / span } else { 0.0 };
    }
    out.pos[1] += lift;
    out.seat_lift = lift;
    out
}

/// A tire's radius from its model's bounds' lowest and highest y, feet (`tireRadiusFt`); the game's 66 inch tire
/// without them.
pub fn tire_radius_ft(bounds_y: Option<(f64, f64)>) -> f64 {
    match bounds_y {
        Some((min, max)) => min.abs().max(max.abs()).max(0.5),
        None => 2.75,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_noise_repeats_with_the_world_and_stays_in_range() {
        for &(x, z) in &[(0.0, 0.0), (123.4, 5678.9), (8000.0, 10.0), (-50.0, -3000.0)] {
            let a = world_noise(x, z, 60, 11);
            assert!((a - world_noise(x + WORLD_FT, z - WORLD_FT, 60, 11)).abs() < 1e-9);
            assert!(a.abs() <= 1.6);
            let b = world_noise3(x, 37.0, z, 50, 21);
            assert!((b - world_noise3(x + WORLD_FT, 37.0, z, 50, 21)).abs() < 1e-9);
        }
        // At a lattice point the gradient noise is 0.
        assert_eq!(world_noise(0.0, 0.0, 60, 11), 0.0);
    }

    #[test]
    fn circles_hold_inside_and_free_beyond() {
        let c = index_circles(&[100.0, 100.0, 10.0, 30.0]);
        let cell = 3 * GRID + 3;
        assert!(c.reaches(cell));
        assert_eq!(c.factor(cell, 100.0, 100.0), 0.0);
        assert_eq!(c.factor(cell, 125.0, 100.0), smoothstep(10.0, 30.0, 25.0));
        assert!((c.beyond(cell, 120.0, 100.0) - 10.0).abs() < 1e-9);
        assert!(!c.reaches(100 * GRID + 100));
    }
}

#[cfg(test)]
mod js_values {
    use super::*;

    /// Values OpenMTM2's `worldNoise` and `worldNoise3` give (node, terrain-relief.js).
    #[test]
    fn the_noise_is_openmtm2s() {
        let cases = [
            ((123.4, 5678.9), [-0.1760324838177066, 0.005134797499795664, 0.494326735764485]),
            ((8000.0, 10.0), [0.12646907364120671, 0.11212210045225736, -0.2790733131324416]),
            ((-50.0, -3000.0), [0.1981764703046238, 0.3061676192451718, 0.025999608769474793]),
        ];
        for ((x, z), want) in cases {
            let got = [world_noise(x, z, 60, 11), world_noise3(x, 37.0, z, 50, 21), world_noise3(x, -412.5, z, 390, 24)];
            for k in 0..3 {
                assert!((got[k] - want[k]).abs() < 1e-12, "{x} {z} {k}: {} against {}", got[k], want[k]);
            }
        }
    }
}

/// OpenMTM2's tests/terrain-relief.test.mjs.
#[cfg(test)]
mod relief_tests {
    use super::*;
    use openphotex_sim::mtm2::world::terrain::{create_terrain_256, terrain_height_at};

    const CELLS: usize = GRID * GRID;
    const CF: f64 = CELL_FT;

    fn plain_data(value: f64) -> ReliefData {
        build_relief_data(&vec![0u16; CELLS], &[value], None, None, None, &[], &[])
    }
    fn relief_of(heights: &[u8], data: &ReliefData) -> Relief {
        create_relief(ReliefHeights::Steps(heights), Some(data))
    }

    /// `randomSource`: the tests' linear congruential source.
    struct Random(u32);
    impl Random {
        fn next(&mut self) -> f64 {
            self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
            self.0 as f64 / 4294967296.0
        }
    }

    fn js_round(v: f64) -> f64 {
        (v + 0.5).floor()
    }

    /// Rolling hills a few steps high, with one cliff.
    fn hills(seed: f64) -> Vec<u8> {
        let mut h = vec![0u8; CELLS];
        for row in 0..GRID {
            for col in 0..GRID {
                let wave = 40.0 + 14.0 * ((col as f64 / GRID as f64) * std::f64::consts::PI * 6.0 + seed).sin() + 10.0 * ((row as f64 / GRID as f64) * std::f64::consts::PI * 4.0).cos();
                h[row * GRID + col] = (js_round(wave) + if col > 180 && col < 200 { 60.0 } else { 0.0 }) as u8;
            }
        }
        h
    }

    #[test]
    fn the_games_surface_in_a_cell_is_the_simulations_own_on_both_diagonals() {
        let heights = hills(3.0);
        let relief = relief_of(&heights, &plain_data(200.0));
        let terrain = create_terrain_256(heights.clone(), None).unwrap();
        let mut random = Random(9);
        for _ in 0..4000 {
            let x = (random.next() * WORLD_FT * 256.0).floor() / 256.0;
            let z = (random.next() * WORLD_FT * 256.0).floor() / 256.0;
            assert!((relief.sim_at(x, z) - terrain_height_at(&terrain, x, z)).abs() < 1e-9, "{x}, {z}");
        }
        assert_eq!(triangle_height(0.0, 2.0, 4.0, 6.0, 0.5, 0.5, true), 3.0);
    }

    #[test]
    fn flat_ground_stays_flat_and_an_even_incline_stays_its_plane() {
        let flat = vec![30u8; CELLS];
        let mut incline = vec![0u8; CELLS];
        for row in 0..GRID {
            for col in 0..GRID {
                incline[row * GRID + col] = col.clamp(20, 100) as u8;
            }
        }
        let mut random = Random(4);
        let (on_flat, on_incline) = (relief_of(&flat, &plain_data(200.0)), relief_of(&incline, &plain_data(200.0)));
        for _ in 0..2000 {
            let (x, z) = (random.next() * WORLD_FT, random.next() * WORLD_FT);
            assert_eq!(on_flat.height_at(x, z), 60.0);
            let xi = 30.0 * CF + random.next() * 60.0 * CF;
            assert!(on_incline.offset_at(xi, z).abs() < 1e-9, "{xi}, {z}");
        }
        assert!(on_flat.cell_is_plain(10, 10));
        assert!(on_incline.cell_is_plain(50, 60));
        assert_eq!(ROUND_STEP_FT * ROUND_TAPS as f64, 12.0);
        assert!(on_incline.cell_is_plain(50, 17));
        assert!(!on_incline.cell_is_plain(50, 20));
        assert!(on_incline.offset_at(20.0 * CF + 12.0, 900.0) < -0.1);
        let before = on_incline.offset_at(20.0 * CF - 2.0, 900.0);
        assert!(before > 0.005 && before < 0.5, "{before}");
        assert_eq!(on_incline.offset_at(19.0 * CF + 12.0, 900.0), 0.0);
        assert_eq!(on_incline.offset_at(18.0 * CF + 5.0, 900.0), 0.0);
    }

    #[test]
    fn rounding_takes_the_edge_off_a_ridge() {
        let mut ridge = vec![0u8; CELLS];
        for row in 0..GRID {
            for col in 0..GRID {
                ridge[row * GRID + col] = (100 - (col as i64 - 100).abs().min(40)) as u8;
            }
        }
        let relief = relief_of(&ridge, &plain_data(200.0));
        let slope = |x: f64| (relief.height_at(x + 0.05, 2000.0) - relief.height_at(x - 0.05, 2000.0)) / 0.1;
        let crest = 100.0 * CF;
        assert!((slope(crest - 80.0) - 2.0 / CF).abs() < 1e-6 && (slope(crest + 80.0) + 2.0 / CF).abs() < 1e-6);
        let mut jump = 0.0f64;
        let mut x = crest - 16.0;
        while x < crest + 16.0 {
            jump = jump.max((slope(x + 1.0) - slope(x)).abs());
            x += 1.0;
        }
        assert!(jump < 0.4 * (4.0 / CF), "{jump}");
        assert!(slope(crest).abs() < 1e-6);
        let lowered = 200.0 - relief.height_at(crest, 2000.0);
        assert!(lowered > 0.05 && lowered < 0.5, "{lowered}");
    }

    #[test]
    fn the_smooth_surface_passes_within_inches_of_every_corner() {
        let heights = hills(3.0);
        let relief = relief_of(&heights, &plain_data(200.0));
        let mut off_corner = 0.0f64;
        for row in (0..GRID).step_by(7) {
            for col in (0..170).step_by(5) {
                let corner = heights[row * GRID + col] as f64 * 2.0;
                assert!((relief.base_at(col as f64 * CF, row as f64 * CF) - corner).abs() < 1e-9);
                off_corner = off_corner.max((relief.height_at(col as f64 * CF, row as f64 * CF) - corner).abs());
            }
        }
        assert!(off_corner > 0.01 && off_corner < 1.0, "{off_corner}");
        let mut random = Random(21);
        let mut worst = 0.0f64;
        for _ in 0..6000 {
            let (x, z) = (random.next() * 170.0 * CF, random.next() * WORLD_FT);
            let (col, row) = ((x / CF).floor() as i64, (z / CF).floor() as i64);
            let mut about = Vec::new();
            for r in -1..=2 {
                for c in -1..=2 {
                    about.push(heights[(((row + r) & 255) * GRID as i64 + ((col + c) & 255)) as usize] as f64 * 2.0);
                }
            }
            let h = relief.height_at(x, z);
            let (lo, hi) = (about.iter().cloned().fold(f64::INFINITY, f64::min), about.iter().cloned().fold(f64::NEG_INFINITY, f64::max));
            assert!(h >= lo - 1e-9 && h <= hi + 1e-9, "{x}, {z}");
            worst = worst.max(relief.offset_at(x, z).abs());
        }
        assert!(worst > 0.05 && worst < 1.9, "{worst}");
    }

    #[test]
    fn the_drawn_ground_is_continuous() {
        let mut random = Random(77);
        let heights: Vec<u8> = (0..CELLS).map(|_| 40 + (random.next() * 50.0).floor() as u8).collect();
        let relief = relief_of(&heights, &plain_data(1200.0));
        let e = 1e-4;
        for _ in 0..3000 {
            let edge = (random.next() * GRID as f64).floor() * CF;
            let along = random.next() * WORLD_FT;
            assert!((relief.height_at(edge - e, along) - relief.height_at(edge + e, along)).abs() < 0.02);
            assert!((relief.height_at(along, edge - e) - relief.height_at(along, edge + e)).abs() < 0.02);
        }
        for _ in 0..500 {
            let (x, z) = (random.next() * WORLD_FT, random.next() * WORLD_FT);
            assert_eq!(relief.height_at(x, z), relief.height_at(x + WORLD_FT, z - WORLD_FT));
            assert_eq!(relief.height_at(x - 3.0 * WORLD_FT, z), relief.height_at(x, z));
        }
    }

    #[test]
    fn detail_grows_with_steepness_and_follows_the_ground_type() {
        assert_eq!(detail_reach_ft(0.0), 0.0);
        assert_eq!(DETAIL_SLOPE_START, 0.9);
        assert_eq!(detail_reach_ft(0.5), 0.0);
        assert_eq!(detail_reach_ft(DETAIL_SLOPE_START), 0.0);
        assert!(detail_reach_ft(1.2) > 0.0 && detail_reach_ft(1.2) < detail_reach_ft(1.8));
        assert!(detail_reach_ft(1.8) < detail_reach_ft(3.0));
        assert_eq!(detail_reach_ft(40.0), DETAIL_MAX_FT);
        let cliff = hills(3.0);
        let reach = |value: f64| {
            let relief = relief_of(&cliff, &plain_data(value));
            (0..400).fold(0.0f64, |w, k| w.max(relief.offset_at(180.0 * CF + (k % 20) as f64 * 1.6, 500.0 + k as f64 * 13.0).abs()))
        };
        let (rock, sand, cement) = (reach(1200.0), reach(500.0), reach(100.0));
        assert!(rock > 3.0, "{rock}");
        assert!(sand < rock);
        assert!(cement < sand);
    }

    #[test]
    fn the_ground_is_the_games_under_boxes_around_objects_and_outside_a_stadium() {
        let heights = hills(3.0);
        let (ra0, mut ra1) = (vec![0u8; CELLS], vec![0u8; CELLS]);
        ra1[100 * GRID + 190] = 90;
        let objects = [Keepout { x: 185.0 * CF + 10.0, z: 40.0 * CF + 5.0, radius: 12.0 }];
        let data = build_relief_data(&vec![0u16; CELLS], &[1200.0], Some(&ra0), Some(&ra1), None, &objects, &[]);
        let relief = relief_of(&heights, &data);
        let mut random = Random(5);
        for _ in 0..300 {
            assert_eq!(relief.offset_at(190.0 * CF + random.next() * CF, 100.0 * CF + random.next() * CF), 0.0);
            let (angle, r) = (random.next() * std::f64::consts::PI * 2.0, random.next() * 18.0);
            assert_eq!(relief.offset_at(185.0 * CF + 10.0 + angle.cos() * r, 40.0 * CF + 5.0 + angle.sin() * r), 0.0);
        }
        assert!(relief.cell_is_plain(100, 190));
        assert!(relief.offset_at(185.0 * CF + 10.0, 200.0 * CF).abs() > 0.0);
        let stadium = build_relief_data(&vec![0u16; CELLS], &[1200.0], None, None, Some(Footprint { col0: 113, col1: 127, row0: 93, row1: 107 }), &[], &[]);
        assert_eq!(stadium.smooth[100 * GRID + 113], 0);
        assert_eq!(stadium.smooth[100 * GRID + 120], 255);
        assert_eq!(stadium.smooth[10 * GRID + 10], 0);
    }

    #[test]
    fn the_course_has_no_detail_whatever_it_crosses() {
        let cliff = hills(3.0);
        let course = vec![CourseStraight { start_ft: [170.0 * CF, 0.0, 2000.0], end_ft: [210.0 * CF, 0.0, 2000.0], track_width_ft: 40.0 }];
        let open = relief_of(&cliff, &plain_data(1200.0));
        let with_course = build_relief_data(&vec![0u16; CELLS], &[1200.0], None, None, None, &[], std::slice::from_ref(&course));
        let kept = relief_of(&cliff, &with_course);
        let (mut on_course, mut on_course_open, mut beside) = (0.0f64, 0.0f64, 0.0f64);
        for k in 0..400 {
            let x = 180.0 * CF + (k % 40) as f64 * 0.8;
            let across = ((k * 7) % 40) as f64 - 20.0;
            on_course = on_course.max(kept.offset_at(x, 2000.0 + across).abs());
            on_course_open = on_course_open.max(open.offset_at(x, 2000.0 + across).abs());
            beside = beside.max((kept.offset_at(x, 2300.0 + across) - open.offset_at(x, 2300.0 + across)).abs());
        }
        assert!(on_course_open > 3.0, "{on_course_open}");
        let rounding = relief_of(&cliff, &plain_data(100.0));
        let smooth_only = (0..400).fold(0.0f64, |w, k| w.max(rounding.offset_at(180.0 * CF + (k % 40) as f64 * 0.8, 2000.0 + ((k * 7) % 40) as f64 - 20.0).abs()));
        assert!((on_course - smooth_only).abs() < 1e-9, "{on_course} {smooth_only}");
        assert_eq!(beside, 0.0);
        assert_eq!(plain_data(1200.0).calm.len(), 0);
        assert!(with_course.calm.len() as f64 / 4.0 >= (40.0 * CF) / 16.0);
    }

    #[test]
    fn the_noise_repeats_with_the_world() {
        assert_eq!(world_noise3(12.5, 40.0, 900.25, 104, 3), world_noise3(12.5 + WORLD_FT, 40.0, 900.25 - WORLD_FT, 104, 3));
        assert_ne!(world_noise3(12.5, 40.0, 900.25, 104, 3), world_noise3(12.5, 97.0, 900.25, 104, 3));
        for periods in [60, 96, 140, 1150] {
            assert!((world_noise(12.5, 900.25, periods, 3) - world_noise(12.5 + WORLD_FT, 900.25 - WORLD_FT, periods, 3)).abs() < 1e-9);
            let samples: Vec<f64> = (0..400).map(|i| world_noise(i as f64 * 17.3, i as f64 * 5.1, periods, 3)).collect();
            let (hi, lo) = (samples.iter().cloned().fold(f64::MIN, f64::max), samples.iter().cloned().fold(f64::MAX, f64::min));
            assert!(hi <= 1.1 && lo >= -1.1);
            assert!(hi > 0.3 && lo < -0.3);
        }
    }

    struct Mock {
        sim: f64,
        offset: fn(f64) -> f64,
        slope: f64,
    }
    impl SeatGround for Mock {
        fn sim_at(&self, _: f64, _: f64) -> f64 {
            self.sim
        }
        fn sim_slope_at(&self, _: f64, _: f64) -> f64 {
            self.slope
        }
        fn offset_at(&self, x: f64, _: f64) -> f64 {
            (self.offset)(x)
        }
    }

    #[test]
    fn a_drawn_truck_is_seated_on_the_drawn_ground_wheel_by_wheel() {
        let relief = Mock { sim: 10.0, offset: |x| if x > 0.0 { 0.6 } else { 0.2 }, slope: 0.0 };
        let identity = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
        let hubs = [Some([4.0, 0.0, 6.0]), Some([-4.0, 0.0, 6.0]), Some([4.0, 0.0, -6.0]), Some([-4.0, 0.0, -6.0])];
        let axles = [SeatAxle { articulation: 0.0, travel: -1.0 }; 2];
        let pose = SeatPose { pos: [0.0, 14.0, 0.0], matrix: identity, axles, seat_lift: 0.0 };
        let seated = conform_pose(&pose, &relief, &hubs, 3.0, None);
        assert!((seated.pos[1] - 14.4).abs() < 1e-9);
        assert!((seated.seat_lift - 0.4).abs() < 1e-9);
        let hub_height = |p: &SeatPose, i: usize| {
            let a = p.axles[if i < 2 { 0 } else { 1 }];
            p.pos[1] + hubs[i].unwrap()[0] * a.articulation.sin() + a.travel
        };
        for (i, lift) in [0.6, 0.2, 0.6, 0.2].into_iter().enumerate() {
            assert!((hub_height(&seated, i) - hub_height(&pose, i) - lift).abs() < 2e-3, "wheel {i}");
        }
        let flying = SeatPose { pos: [0.0, 24.0, 0.0], ..pose };
        assert_eq!(conform_pose(&flying, &relief, &hubs, 3.0, None), flying);
        let hopping = conform_pose(&SeatPose { pos: [0.0, 17.0, 0.0], ..pose }, &relief, &hubs, 3.0, None);
        assert!(hopping.pos[1] - 17.0 > 0.15 && hopping.pos[1] - 17.0 < 0.25);
        let crag = Mock { sim: 10.0, offset: |_| 9.0, slope: 0.0 };
        assert_eq!(conform_pose(&pose, &crag, &hubs, 3.0, None).pos[1], 14.0 + SEAT_LIMIT_FT);
        let cliff = Mock { sim: 10.0, offset: |_| 2.0, slope: 1.4 };
        assert_eq!(conform_pose(&pose, &cliff, &hubs, 3.0, None), pose);
        assert_eq!(conform_pose(&pose, &relief, &hubs, 3.0, Some(11.0)), pose);
        assert!(conform_pose(&pose, &relief, &hubs, 3.0, Some(9.0)).pos[1] > 14.0);
        assert_eq!(tire_radius_ft(Some((-2.9, 2.9))), 2.9);
        assert_eq!(tire_radius_ft(None), 2.75);
    }

    #[test]
    fn relief_data_crag_is_the_mean_of_the_four_cells_at_a_corner() {
        let mut clr = vec![0u16; CELLS];
        clr[5 * GRID + 5] = 1;
        let data = build_relief_data(&clr, &[100.0, 1200.0], None, None, None, &[], &[]);
        for (row, col) in [(5, 5), (5, 6), (6, 5), (6, 6)] {
            assert_eq!(data.crag[row * GRID + col], js_round(255.0 / 4.0) as u8);
        }
        assert_eq!(data.crag[4 * GRID + 4], 0);
        assert!(data.keepouts.is_empty());
    }

    /// Heights OpenMTM2's `createRelief` gives on the hills (node, terrain-relief.js), to the last bit or nearly.
    #[test]
    fn the_drawn_ground_is_openmtm2s() {
        let relief = relief_of(&hills(3.0), &plain_data(1200.0));
        for (x, z, want) in JS_HEIGHTS {
            let got = relief.height_at(x, z);
            assert!((got - want).abs() < 1e-9, "{x} {z}: {got} against {want}");
        }
    }

    const JS_HEIGHTS: [(f64, f64, f64); 8] = [
        (5790.3, 1234.5, 169.90237096625603),
        (5800.0, 500.0, 197.52497959136963),
        (6000.25, 3000.75, 172.5235504982993),
        (1000.5, 2000.5, 36.47464632987976),
        (5760.0, 64.0, 89.54660701751709),
        (6390.1, 7000.9, 86.4883525584401),
        (100.0, 8100.0, 97.75),
        (5795.5, 4321.1, 200.8602927069068),
    ];
}
