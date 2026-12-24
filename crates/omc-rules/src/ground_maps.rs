//! The maps over the ground the port's scenery reads (docs/VISUALS.md, "Rain on the ground", "Under cover"). Ports
//! OpenMTM2 `src/game/ground-maps.js`.
//!
//! Two maps of the ground for the renderer's shaders, each a square of samples over the whole world, sample (i, j) at
//! the middle of its square so a texture of it reads right.
//!
//! The ground map is the drawn ground's height. The water finds its depth in it and the rain and snow find where to stop.
//!
//! The puddle map is how deep rain stands, worked out the way water would do it. Every sample drains to its lowest
//! neighbour, which sorts the ground into basins, each around one low point. A basin holds more the more ground drains
//! into it, and fills from its low point until the water reaches the lowest saddle to a neighbouring basin. There it
//! either joins that basin's pool, if both have reached the saddle, and the two go on filling as one, or it runs over
//! into it and stops rising.
//!
//! The game's ground is flat to the last bit where it is flat, which has no low points at all, so a relief of a few
//! inches that is never drawn is added first. Some stretches of ground hold their water better than others, so puddles
//! come in patches. The map keeps, per sample, how far the ground lies under its pool's surface or above it.
//!
//! The cover map (docs/VISUALS.md, "Under cover") is coarse: one sample a 32 ft terrain cell, the height of the highest
//! thing standing over that cell, from the level's ground-box cells and the bounding boxes of large static models (no
//! triangle scan). The shelter map says, from it and the ground, where the ground lies under cover.

use crate::terrain_relief::{world_noise, CELL_FT, GRID, WORLD_FT};

/// The ground map's samples a side, over one 8192 ft world (`GROUND_MAP_SIDE`).
pub const GROUND_MAP_SIDE: usize = 1024;
/// The puddle map's byte: `PUDDLE_WATERLINE` where the ground meets the water, 255 where it lies `PUDDLE_RANGE_FT` or
/// more under it and 0 where it stands that far or more above.
pub const PUDDLE_RANGE_FT: f64 = 0.25;
pub const PUDDLE_WATERLINE: u8 = 128;

/// Saddles are sorted in steps of this, feet.
const SADDLE_STEP_FT: f64 = 1.0 / 64.0;

/// `Math.round`: halves go up.
fn js_round(v: f64) -> f64 {
    (v + 0.5).floor()
}

/// ground-maps.js's own `smoothstep` (clamped).
fn smoothstep(a: f64, b: f64, v: f64) -> f64 {
    let t = ((v - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// What a basin holds above its low point, feet (`basinDepthFt`): a little anywhere (`hold`, 0 to 1, is how well the
/// ground there keeps it), and more by the ground that drains into it (square feet).
pub fn basin_depth_ft(area_sq_ft: f64, hold: f64) -> f64 {
    (0.004 + 0.045 * hold * hold + 0.07 * (area_sq_ft.max(1.0) / 60000.0).log2().max(0.0)).min(0.8)
}

/// The height of the ground at each sample, feet (`buildGroundMap`): `height_at(x, z)` in game feet, sampled `side` x
/// `side`, row j along z.
pub fn build_ground_map(height_at: impl Fn(f64, f64) -> f64, side: usize) -> Vec<f32> {
    let step = WORLD_FT / side as f64;
    let mut out = vec![0f32; side * side];
    for j in 0..side {
        for i in 0..side {
            out[j * side + i] = height_at((i as f64 + 0.5) * step, (j as f64 + 0.5) * step) as f32;
        }
    }
    out
}

/// The unevenness added to the ground before the basins are found, feet (`unevennessFt`): dimples some fifty feet apart.
pub fn unevenness_ft(x: f64, z: f64) -> f64 {
    0.2 * world_noise(x, z, 164, 72) + 0.07 * world_noise(x, z, 330, 73)
}

/// How well the ground at a point keeps its water, 0 to 1 (`holdAt`): it varies over a few hundred feet.
pub fn hold_at(x: f64, z: f64) -> f64 {
    ((world_noise(x, z, 23, 71) + 0.2) / 0.55).clamp(0.0, 1.0)
}

/// The course's puddles (`COURSE_PUDDLES`): the driven line reaches `edge_ft` past a course's half width and fades out
/// over `blend_ft` more; a pothole is up to `pothole_ft` deep; a hollow in the driven line fills `fill_ft` higher.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CoursePuddles {
    pub edge_ft: f64,
    pub blend_ft: f64,
    pub pothole_ft: f64,
    pub fill_ft: f64,
}
pub const COURSE_PUDDLES: CoursePuddles = CoursePuddles { edge_ft: 4.0, blend_ft: 12.0, pothole_ft: 0.3, fill_ft: 0.2 };

/// The potholes along a course, feet (`potholeFt`): how far a point lies under the driven ground about it, 0 to
/// `pothole_ft`.
pub fn pothole_ft(x: f64, z: f64) -> f64 {
    let n = world_noise(x, z, 205, 74) + 0.5 * world_noise(x, z, 410, 75);
    COURSE_PUDDLES.pothole_ft * smoothstep(0.0, 0.7, n)
}

/// One straight of a SIT course (MTM2_PHYSICS.md 12), game feet: `{ startFt, endFt, trackWidthFt }`.
pub use crate::terrain_relief::CourseStraight;

/// How much each sample of a `side` x `side` map lies in a course's driven line, 0 to 1 (`drivenMap`). `courses` are
/// each a SIT course's straights in order; the turns between them are taken as the line from one straight's end to the
/// next one's start.
pub fn driven_map(courses: &[Vec<CourseStraight>], side: usize) -> Vec<f32> {
    let mut out = vec![0f32; side * side];
    let step = WORLD_FT / side as f64;
    let mask = side as i64 - 1;
    let CoursePuddles { edge_ft, blend_ft, .. } = COURSE_PUDDLES;
    let mut along = |from: [f64; 3], to: [f64; 3], half: f64| {
        let inner = half + edge_ft;
        let outer = inner + blend_ft;
        let (dx, dz) = (to[0] - from[0], to[2] - from[2]);
        let length2 = dx * dx + dz * dz;
        let i0 = ((from[0].min(to[0]) - outer) / step).floor() as i64;
        let i1 = ((from[0].max(to[0]) + outer) / step).ceil() as i64;
        let j0 = ((from[2].min(to[2]) - outer) / step).floor() as i64;
        let j1 = ((from[2].max(to[2]) + outer) / step).ceil() as i64;
        for j in j0..=j1 {
            for i in i0..=i1 {
                let x = (i as f64 + 0.5) * step - from[0];
                let z = (j as f64 + 0.5) * step - from[2];
                let t = if length2 > 0.0 { ((x * dx + z * dz) / length2).clamp(0.0, 1.0) } else { 0.0 };
                let driven = (1.0 - smoothstep(inner, outer, (x - t * dx).hypot(z - t * dz))) as f32;
                let at = ((j & mask) * side as i64 + (i & mask)) as usize;
                if driven > out[at] {
                    out[at] = driven;
                }
            }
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
    out
}

/// `buildPuddleMap`'s options: ground under the level's water holds no puddle and takes whatever runs into it; `wraps`
/// false is a stadium, whose edge drains away; `courses` (`driven_map`) are where trucks race.
#[derive(Debug, Clone, Copy)]
pub struct PuddleOptions<'a> {
    /// 0: the map's own (the square root of its length).
    pub side: usize,
    pub water_level_ft: Option<f64>,
    pub wraps: bool,
    pub courses: &'a [Vec<CourseStraight>],
}

impl Default for PuddleOptions<'_> {
    fn default() -> Self {
        PuddleOptions { side: 0, water_level_ft: None, wraps: true, courses: &[] }
    }
}

/// Where rain stands (`buildPuddleMap`): per sample, the ground's depth under its pool's surface as a byte around
/// `PUDDLE_WATERLINE`. `ground` is `build_ground_map`'s heights. Panics unless the side is a power of two.
pub fn build_puddle_map(ground: &[f32], options: &PuddleOptions) -> Vec<u8> {
    let side = if options.side > 0 { options.side } else { js_round((ground.len() as f64).sqrt()) as usize };
    let count = side * side;
    let step = WORLD_FT / side as f64;
    let mask = side - 1;
    assert!(side & mask == 0, "the puddle map's side must be a power of two");
    let driven = if options.courses.is_empty() { None } else { Some(driven_map(options.courses, side)) };
    let mut height = vec![0f32; count];
    // Basin 0 is everything that takes water and keeps none: the level's water, and a stadium's edge.
    let mut drain = vec![false; count];
    let (mut lowest, mut highest) = (f64::INFINITY, f64::NEG_INFINITY);
    for j in 0..side {
        for i in 0..side {
            let at = j * side + i;
            let (x, z) = ((i as f64 + 0.5) * step, (j as f64 + 0.5) * step);
            let hole = match &driven {
                Some(d) if d[at] > 0.0 => d[at] as f64 * pothole_ft(x, z),
                _ => 0.0,
            };
            let h = ground[at] as f64 + unevenness_ft(x, z) - hole;
            height[at] = h as f32;
            lowest = lowest.min(h);
            highest = highest.max(h);
            if options.water_level_ft.is_some_and(|w| (ground[at] as f64) < w + 0.05) {
                drain[at] = true;
            }
            if !options.wraps && (i == 0 || j == 0 || i == mask || j == mask) {
                drain[at] = true;
            }
        }
    }

    // Each sample's lowest neighbour of eight, or itself at a low point.
    let mut down = vec![0u32; count];
    for j in 0..side {
        let up = ((j + side - 1) & mask) * side;
        let here = j * side;
        let below = ((j + 1) & mask) * side;
        for i in 0..side {
            let at = here + i;
            if drain[at] {
                down[at] = at as u32;
                continue;
            }
            let (left, right) = ((i + side - 1) & mask, (i + 1) & mask);
            let (mut best, mut least) = (at, height[at]);
            for other in [up + left, up + i, up + right, here + left, here + right, below + left, below + i, below + right] {
                if height[other] < least {
                    least = height[other];
                    best = other;
                }
            }
            down[at] = best as u32;
        }
    }

    // Basins: one per low point, found by walking downhill.
    let mut basin = vec![-1i32; count];
    let mut basins = 1usize;
    for at in 0..count {
        if down[at] as usize == at {
            basin[at] = if drain[at] {
                0
            } else {
                basins += 1;
                basins as i32 - 1
            };
        }
    }
    for at in 0..count {
        if basin[at] >= 0 {
            continue;
        }
        let mut walk = at;
        while basin[walk] < 0 {
            walk = down[walk] as usize;
        }
        let found = basin[walk];
        walk = at;
        while basin[walk] < 0 {
            let next = down[walk] as usize;
            basin[walk] = found;
            walk = next;
        }
    }
    let mut low = vec![f64::INFINITY; basins];
    let mut area = vec![0f64; basins];
    let mut low_at = vec![0usize; basins];
    for at in 0..count {
        let b = basin[at] as usize;
        area[b] += step * step;
        if (height[at] as f64) < low[b] {
            low[b] = height[at] as f64;
            low_at[b] = at;
        }
    }
    low[0] = f64::NEG_INFINITY;
    // How high each basin's water would stand with nowhere to run: its low point and what its ground gathers.
    let mut full = vec![0f64; basins];
    for b in 1..basins {
        let (i, j) = (low_at[b] % side, low_at[b] / side);
        let on_course = driven.as_ref().map_or(0.0, |d| d[low_at[b]] as f64);
        full[b] = low[b]
            + basin_depth_ft(area[b], on_course.max(hold_at((i as f64 + 0.5) * step, (j as f64 + 0.5) * step)))
            + on_course * COURSE_PUDDLES.fill_ft;
    }

    // The saddles between basins, lowest first (a counting sort over their heights). The steps are whole steps of
    // height, not steps from the lowest ground: what lies far off is sorted the same whatever is done elsewhere.
    let base = (lowest / SADDLE_STEP_FT).floor() as i64;
    let buckets = ((highest / SADDLE_STEP_FT).floor() as i64 - base + 2) as usize;
    let bucket_of = |a: usize, b: usize| -> usize {
        // The heights are kept in single precision and the range in double, as in the JS; a saddle a rounding under the
        // lowest step goes in the first bucket.
        (((height[a].max(height[b]) as f64) / SADDLE_STEP_FT).floor() as i64 - base).clamp(0, buckets as i64 - 1) as usize
    };
    let each_pair = |visit: &mut dyn FnMut(usize, usize)| {
        for j in 0..side {
            let here = j * side;
            let below = ((j + 1) & mask) * side;
            for i in 0..side {
                let at = here + i;
                let (right, left) = ((i + 1) & mask, (i + side - 1) & mask);
                let ba = basin[at];
                for other in [here + right, below + i, below + right, below + left] {
                    if basin[other] != ba {
                        visit(at, other);
                    }
                }
            }
        }
    };
    let mut starts = vec![0u32; buckets + 1];
    each_pair(&mut |a, b| starts[bucket_of(a, b) + 1] += 1);
    for b in 0..buckets {
        starts[b + 1] += starts[b];
    }
    let pairs = starts[buckets] as usize;
    let mut pair_a = vec![0u32; pairs];
    let mut pair_b = vec![0u32; pairs];
    let mut next: Vec<u32> = starts[..buckets].to_vec();
    each_pair(&mut |a, b| {
        let k = bucket_of(a, b);
        let slot = next[k] as usize;
        next[k] += 1;
        pair_a[slot] = a as u32;
        pair_b[slot] = b as u32;
    });

    // Pools: basins joined where both reach a saddle, closed where one runs over.
    let mut parent: Vec<u32> = (0..basins as u32).collect();
    fn find(parent: &mut [u32], mut b: u32) -> u32 {
        let mut root = b;
        while parent[root as usize] != root {
            root = parent[root as usize];
        }
        while parent[b as usize] != root {
            let up = parent[b as usize];
            parent[b as usize] = root;
            b = up;
        }
        root
    }
    let mut level = vec![f64::NAN; basins];
    level[0] = f64::NEG_INFINITY;
    for n in 0..pairs {
        let (pa, pb) = (pair_a[n] as usize, pair_b[n] as usize);
        let a = find(&mut parent, basin[pa] as u32) as usize;
        let b = find(&mut parent, basin[pb] as u32) as usize;
        if a == b {
            continue;
        }
        let saddle = height[pa].max(height[pb]) as f64;
        let (open_a, open_b) = (level[a].is_nan(), level[b].is_nan());
        if open_a && open_b && saddle < full[a] && saddle < full[b] {
            // Both pools reach the saddle: one pool from here on, filling as far as the better fed of the two would.
            parent[b] = a as u32;
            if full[b] > full[a] {
                full[a] = full[b];
            }
        } else {
            // A pool that reaches the saddle runs over it and rises no further; one that does not is as full as it gets.
            if open_a {
                level[a] = saddle.min(full[a]);
            }
            if open_b {
                level[b] = saddle.min(full[b]);
            }
        }
    }

    let mut out = vec![0u8; count];
    for at in 0..count {
        if drain[at] {
            continue;
        }
        let root = find(&mut parent, basin[at] as u32) as usize;
        let depth = if level[root].is_nan() { full[root] } else { level[root] } - height[at] as f64;
        out[at] = js_round(PUDDLE_WATERLINE as f64 + (depth / PUDDLE_RANGE_FT) * 127.0).clamp(0.0, 255.0) as u8;
    }
    out
}

/// The cover map's height where nothing stands, feet: lower than any ground (`NO_COVER_FT`).
pub const NO_COVER_FT: f32 = -1000.0;
/// What stands this far or more over the ground shelters it, feet (`COVER_CLEAR_FT`).
pub const COVER_CLEAR_FT: f64 = 5.0;
/// A thing narrower than this across its own footprint, feet, shelters nothing (`COVER_MIN_WIDTH_FT`):
/// only big models, at least a terrain cell wide.
pub const COVER_MIN_WIDTH_FT: f64 = CELL_FT;
/// The coarse cover map's samples a side: one per 32 ft terrain cell.
pub const COVER_SIDE: usize = GRID;

/// A level's ground-box layers for `build_cover_map`: `ra0` and `ra1` a value a terrain cell, `step_ft`
/// feet a step from `base_ft`.
#[derive(Debug, Clone, Copy)]
pub struct GroundBoxCells<'a> {
    pub ra0: &'a [u8],
    pub ra1: &'a [u8],
    pub step_ft: f64,
    pub base_ft: f64,
}

/// A large static model's local bounds and the column-major scene matrix that places it, for
/// `build_cover_map` (the scene's z is the game's mirrored).
#[derive(Debug, Clone, Copy)]
pub struct CoverBox {
    pub min: [f64; 3],
    pub max: [f64; 3],
    pub matrix: [f64; 16],
}

/// The coarse cover map, feet (`NO_COVER_FT` where nothing stands), `side` x `side` samples, row j along game z,
/// one sample at the middle of its 32 ft cell (`buildCoverMap`). A cell with a ground box whose top stands clear of
/// the ground is covered; a large model box whose horizontal footprint holds the cell's middle covers it to the
/// model's highest point. No triangle scan; models narrower than `COVER_MIN_WIDTH_FT` are skipped.
pub fn build_cover_map(ground_boxes: Option<GroundBoxCells>, ground_at: impl Fn(f64, f64) -> f64, boxes: &[CoverBox], side: usize) -> Vec<f32> {
    let mut out = vec![NO_COVER_FT; side * side];
    let step = WORLD_FT / side as f64;
    if let Some(g) = ground_boxes {
        let cells = (side * side).min(g.ra0.len()).min(g.ra1.len());
        for k in 0..cells {
            if g.ra0[k] == g.ra1[k] {
                continue;
            }
            let top = g.base_ft + g.ra1[k] as f64 * g.step_ft;
            let (i, j) = (k % side, k / side);
            if top - ground_at((i as f64 + 0.5) * step, (j as f64 + 0.5) * step) < COVER_CLEAR_FT {
                continue;
            }
            if top as f32 > out[k] {
                out[k] = top as f32;
            }
        }
    }
    for b in boxes {
        if (b.max[0] - b.min[0]).min(b.max[2] - b.min[2]) < COVER_MIN_WIDTH_FT {
            continue;
        }
        let m = &b.matrix;
        let (a, bb, c, d) = (m[0], m[8], m[2], m[10]);
        let det = a * d - bb * c;
        if det.abs() < 1e-6 {
            continue;
        }
        let mut top = f64::NEG_INFINITY;
        let (mut x0, mut x1, mut z0, mut z1) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
        for k in 0..8 {
            let lx = if k & 1 != 0 { b.max[0] } else { b.min[0] };
            let ly = if k & 2 != 0 { b.max[1] } else { b.min[1] };
            let lz = if k & 4 != 0 { b.max[2] } else { b.min[2] };
            let wx = m[0] * lx + m[4] * ly + m[8] * lz + m[12];
            let wy = m[1] * lx + m[5] * ly + m[9] * lz + m[13];
            let wz = -(m[2] * lx + m[6] * ly + m[10] * lz + m[14]);
            top = top.max(wy);
            x0 = x0.min(wx);
            x1 = x1.max(wx);
            z0 = z0.min(wz);
            z1 = z1.max(wz);
        }
        if x1 - x0 > WORLD_FT || z1 - z0 > WORLD_FT {
            continue;
        }
        let i0 = (x0 / step).floor() as i64;
        let i1 = (x1 / step).floor() as i64;
        let j0 = (z0 / step).floor() as i64;
        let j1 = (z1 / step).floor() as i64;
        for j in j0..=j1 {
            let z = (j as f64 + 0.5) * step;
            for i in i0..=i1 {
                let x = (i as f64 + 0.5) * step;
                let dx = x - m[12];
                let dz = -z - m[14];
                let lx = (d * dx - bb * dz) / det;
                let lz = (-c * dx + a * dz) / det;
                if lx < b.min[0] || lx > b.max[0] || lz < b.min[2] || lz > b.max[2] {
                    continue;
                }
                if top - ground_at(x, z) < COVER_CLEAR_FT {
                    continue;
                }
                let at = j.rem_euclid(side as i64) as usize * side + i.rem_euclid(side as i64) as usize;
                if top as f32 > out[at] {
                    out[at] = top as f32;
                }
            }
        }
    }
    out
}

/// Where the ground lies under cover (`buildShelterMap`): a byte a sample, 255 under cover and 0 in the open, with the
/// edge spread over a sample or so either way. `cover` is `build_cover_map`'s, `height_at(x, z)` the ground. None where
/// nothing on the track gives shelter.
pub fn build_shelter_map(cover: &[f32], height_at: impl Fn(f64, f64) -> f64, side: usize) -> Option<Vec<u8>> {
    let mut hard = vec![0u8; side * side];
    let step = WORLD_FT / side as f64;
    let mut any = false;
    for j in 0..side {
        for i in 0..side {
            let top = cover[j * side + i];
            if top <= NO_COVER_FT || (top as f64) - height_at((i as f64 + 0.5) * step, (j as f64 + 0.5) * step) < COVER_CLEAR_FT {
                continue;
            }
            hard[j * side + i] = 1;
            any = true;
        }
    }
    if !any {
        return None;
    }
    let mut out = vec![0u8; side * side];
    let s = side as i64;
    for j in 0..side {
        for i in 0..side {
            let mut sum = 0u32;
            for dj in -1i64..=1 {
                for di in -1i64..=1 {
                    let a = (i as i64 + di).rem_euclid(s) as usize;
                    let b = (j as i64 + dj).rem_euclid(s) as usize;
                    sum += hard[b * side + a] as u32 * if di == 0 { 2 } else { 1 } * if dj == 0 { 2 } else { 1 };
                }
            }
            out[j * side + i] = ((sum as f64 / 16.0) * 255.0).round() as u8;
        }
    }
    Some(out)
}

/// The cover map and its shelter bytes: `side` samples a side (`COVER_SIDE`), `top` the cover height where
/// something stands (`NO_COVER_FT` otherwise), `shelter` where the ground lies under cover.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Cover {
    pub side: usize,
    pub top: Vec<f32>,
    pub shelter: Vec<u8>,
}

/// Whether something stands over the point (x, y, z), game feet (`coveredAt`): the cover map's top at its sample is
/// above `y`.
pub fn covered_at(cover: Option<&Cover>, x: f64, y: f64, z: f64) -> bool {
    let Some(c) = cover.filter(|c| c.side > 0 && !c.top.is_empty()) else { return false };
    let side = c.side as i64;
    let step = WORLD_FT / c.side as f64;
    let at = c.top[((z / step).floor() as i64).rem_euclid(side) as usize * c.side + ((x / step).floor() as i64).rem_euclid(side) as usize];
    at > NO_COVER_FT && at as f64 > y
}

/// Bilinear between a byte map's samples, which lie at the middle of their squares.
fn between(map: &[u8], side: usize, x: f64, z: f64) -> f64 {
    let step = WORLD_FT / side as f64;
    let (u, v) = (x / step - 0.5, z / step - 0.5);
    let (i, j) = (u.floor(), v.floor());
    let (fu, fv) = (u - i, v - j);
    let s = side as i64;
    let at = |a: i64, b: i64| map[(b.rem_euclid(s) * s + a.rem_euclid(s)) as usize] as f64;
    let (i, j) = (i as i64, j as i64);
    (at(i, j) * (1.0 - fu) + at(i + 1, j) * fu) * (1.0 - fv) + (at(i, j + 1) * (1.0 - fu) + at(i + 1, j + 1) * fu) * fv
}

/// How much of the sky a place is under cover from, 0 to 1, read between the shelter map's samples (`shelterAt`).
pub fn shelter_at(shelter: Option<&[u8]>, x: f64, z: f64, side: usize) -> f64 {
    match shelter {
        Some(s) => between(s, side, x, z) / 255.0,
        None => 0.0,
    }
}

/// The puddle map (track-build.js `puddles`): `depth` a byte a sample.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Puddles {
    pub side: usize,
    pub depth: Vec<u8>,
}

/// How deep a full puddle is at game (x, z), feet (`puddleDepthAt`), read between the map's samples as the ground's
/// shader reads them; less than nothing where the ground stands over its pool.
pub fn puddle_depth_at(puddles: Option<&Puddles>, x: f64, z: f64) -> f64 {
    match puddles {
        Some(p) => ((between(&p.depth, p.side, x, z) - PUDDLE_WATERLINE as f64) / 127.0) * PUDDLE_RANGE_FT,
        None => -PUDDLE_RANGE_FT,
    }
}

#[cfg(test)]
mod tests {
    //! tests/ground-maps.test.mjs.
    use super::*;

    const SIDE: usize = 1024;
    const STEP: f64 = 8192.0 / SIDE as f64;
    fn map_of(h: impl Fn(f64, f64) -> f64) -> Vec<f32> {
        build_ground_map(h, SIDE)
    }
    fn at(x: f64, z: f64) -> usize {
        (z / STEP).floor() as usize * SIDE + (x / STEP).floor() as usize
    }
    fn wet(b: u8) -> bool {
        b > PUDDLE_WATERLINE
    }
    fn wet_share(p: &[u8], x0: f64, z0: f64, x1: f64, z1: f64) -> f64 {
        let (mut under, mut all) = (0, 0);
        let mut z = z0;
        while z < z1 {
            let mut x = x0;
            while x < x1 {
                all += 1;
                if wet(p[at(x, z)]) {
                    under += 1;
                }
                x += STEP;
            }
            z += STEP;
        }
        under as f64 / all as f64
    }
    fn puddles(ground: &[f32]) -> Vec<u8> {
        build_puddle_map(ground, &PuddleOptions::default())
    }

    #[test]
    fn the_ground_map_samples_the_middle_of_each_square() {
        let map = build_ground_map(|x, z| x + 10.0 * z, 4);
        assert_eq!(map.len(), 16);
        assert_eq!(map[0], 1024.0 + 10.0 * 1024.0);
        assert_eq!(map[4 + 2], 5120.0 + 10.0 * 3072.0);
    }

    #[test]
    fn a_hollow_gathers_a_pond_at_its_foot_the_slopes_around_it_hold_nothing() {
        let bowl = |x: f64, z: f64| 100.0 - 40.0 * (1.0 - ((x - 4000.0).hypot(z - 4000.0) / 300.0).powi(2)).max(0.0);
        let p = puddles(&map_of(bowl));
        let (mut pond, mut deepest) = (0f64, 0u8);
        let mut z = 3900.0;
        while z < 4100.0 {
            let mut x = 3900.0;
            while x < 4100.0 {
                if wet(p[at(x, z)]) {
                    pond += STEP * STEP;
                }
                deepest = deepest.max(p[at(x, z)]);
                x += STEP;
            }
            z += STEP;
        }
        assert!(pond > 600.0 && pond < 4000.0, "the pond covers {pond} square feet");
        assert!(deepest > 190, "deepest {deepest}");
        let on_slope = (0..64).filter(|&a| wet(p[at(4000.0 + (a as f64).cos() * 200.0, 4000.0 + (a as f64).sin() * 200.0)])).count();
        assert_eq!(on_slope, 0);
    }

    #[test]
    fn a_steady_slope_holds_no_water_at_all() {
        let ridge = |x: f64, _z: f64| 60.0 + 0.1 * (4096.0 - (x - 4096.0).abs());
        let p = puddles(&map_of(ridge));
        assert_eq!(wet_share(&p, 600.0, 0.0, 3400.0, 8192.0), 0.0);
        assert_eq!(wet_share(&p, 4800.0, 0.0, 7600.0, 8192.0), 0.0);
    }

    #[test]
    fn level_ground_has_puddles_here_and_there_never_a_sheet_of_water() {
        let p = puddles(&map_of(|_, _| 50.0));
        let share = wet_share(&p, 0.0, 0.0, 8192.0, 8192.0);
        assert!(share > 0.02 && share < 0.14, "wet share {share}");
        let deepest = *p.iter().max().unwrap();
        let deepest_ft = ((deepest as f64 - PUDDLE_WATERLINE as f64) / 127.0) * PUDDLE_RANGE_FT;
        assert!(deepest_ft > 0.02 && deepest_ft < 0.22, "deepest {deepest_ft} ft");
        let mut shares = Vec::new();
        for zi in 0..32 {
            for xi in 0..32 {
                let (x, z) = (xi as f64 * 256.0, zi as f64 * 256.0);
                shares.push(wet_share(&p, x, z, x + 256.0, z + 256.0));
            }
        }
        shares.sort_by(f64::total_cmp);
        let (tenth, ninth) = (shares[shares.len() / 10], shares[shares.len() * 9 / 10]);
        assert!(ninth > 0.07 && ninth > 3.0 * tenth, "{tenth} to {ninth}");
    }

    #[test]
    fn puddles_are_small_a_few_strides_across_and_none_a_pond_on_level_ground() {
        let p = puddles(&map_of(|_, _| 50.0));
        let mut seen = vec![false; p.len()];
        let mut sizes = Vec::new();
        for start in 0..p.len() {
            if !wet(p[start]) || seen[start] {
                continue;
            }
            let mut count = 0;
            let mut stack = vec![start];
            seen[start] = true;
            while let Some(k) = stack.pop() {
                let (x, y) = ((k % SIDE) as i64, (k / SIDE) as i64);
                count += 1;
                for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let j = ((y + dy).rem_euclid(SIDE as i64) * SIDE as i64 + (x + dx).rem_euclid(SIDE as i64)) as usize;
                    if wet(p[j]) && !seen[j] {
                        seen[j] = true;
                        stack.push(j);
                    }
                }
            }
            sizes.push((count as f64 * STEP * STEP).sqrt());
        }
        sizes.sort_by(f64::total_cmp);
        assert!(sizes.len() > 2000, "{} puddles", sizes.len());
        assert!(sizes[sizes.len() * 9 / 10] < 30.0);
        assert!(*sizes.last().unwrap() < 130.0);
    }

    #[test]
    fn ground_under_the_levels_water_holds_no_puddle_and_the_shore_drains_into_it() {
        let basin = |x: f64, z: f64| 20.0 + (x - 4000.0).hypot(z - 4000.0) * 0.05;
        let p = build_puddle_map(&map_of(basin), &PuddleOptions { water_level_ft: Some(40.0), ..Default::default() });
        let mut z = 3800.0;
        while z < 4200.0 {
            let mut x = 3800.0;
            while x < 4200.0 {
                assert_eq!(p[at(x, z)], 0);
                x += STEP;
            }
            z += STEP;
        }
        let shore = (0..64).filter(|&a| wet(p[at(4000.0 + (a as f64).cos() * 700.0, 4000.0 + (a as f64).sin() * 700.0)])).count();
        assert_eq!(shore, 0);
    }

    #[test]
    fn a_basin_holds_more_the_more_ground_drains_into_it() {
        assert!((basin_depth_ft(100.0, 1.0) - 0.049).abs() < 1e-12);
        assert!(basin_depth_ft(100.0, 0.0) < basin_depth_ft(100.0, 1.0));
        assert_eq!(basin_depth_ft(30000.0, 1.0), basin_depth_ft(100.0, 1.0));
        assert!(basin_depth_ft(60000.0, 1.0) < basin_depth_ft(250000.0, 1.0));
        assert_eq!(basin_depth_ft(1e12, 1.0), 0.8);
    }

    #[test]
    fn the_unevenness_is_inches_repeats_with_the_world_and_is_the_same_every_time() {
        let mut most = 0f64;
        for i in 0..2000 {
            let (x, z) = (i as f64 * 37.7, i as f64 * 91.3);
            most = most.max(unevenness_ft(x, z).abs());
            let hold = hold_at(x, z);
            assert!((0.0..=1.0).contains(&hold));
        }
        assert!(most > 0.1 && most < 0.4, "most {most}");
        assert_eq!(unevenness_ft(100.0, 200.0), unevenness_ft(100.0 + 8192.0, 200.0 - 8192.0));
        let flat = build_ground_map(|_, _| 50.0, 256);
        assert_eq!(puddles(&flat), puddles(&flat));
    }

    fn straight_course(h: impl Fn(f64, f64) -> f64) -> Vec<Vec<CourseStraight>> {
        vec![vec![CourseStraight { start_ft: [1000.0, h(1000.0, 4096.0), 4096.0], end_ft: [7000.0, h(7000.0, 4096.0), 4096.0], track_width_ft: 32.0 }]]
    }
    fn band(p: &[u8], from: f64, to: f64) -> Vec<f64> {
        let mut depths = Vec::new();
        let mut x = 1200.0;
        while x < 6800.0 {
            let mut off = from;
            while off < to {
                for s in [-1.0, 1.0] {
                    depths.push(((p[at(x, 4096.0 + s * off)] as f64 - PUDDLE_WATERLINE as f64) / 127.0) * PUDDLE_RANGE_FT);
                }
                off += STEP;
            }
            x += STEP;
        }
        depths
    }

    #[test]
    fn the_driven_line_holds_the_deepest_puddles() {
        let level = |_: f64, _: f64| 50.0;
        let courses = straight_course(level);
        let plain = puddles(&map_of(level));
        let raced = build_puddle_map(&map_of(level), &PuddleOptions { courses: &courses, ..Default::default() });
        let (on, before) = (band(&raced, 0.0, 16.0), band(&plain, 0.0, 16.0));
        let share = |d: &[f64], least: f64| d.iter().filter(|&&v| v > least).count() as f64 / d.len() as f64;
        assert!(share(&on, 0.03) > 0.2 && share(&on, 0.03) < 0.5, "driven line: {}", share(&on, 0.03));
        assert!(share(&before, 0.03) < 0.05);
        let mut w: Vec<f64> = on.iter().copied().filter(|&d| d > 0.0).collect();
        w.sort_by(f64::total_cmp);
        let middle = w[w.len() >> 1];
        assert!(middle > 0.05 && middle < 0.15, "middle {middle}");
        assert!(*w.last().unwrap() > 0.2);
        let pd = Puddles { depth: raced.clone(), side: SIDE };
        let (mut runs, mut in_run, mut wet_ft) = (0, false, 0.0);
        let mut x = 1200.0;
        while x < 6800.0 {
            if puddle_depth_at(Some(&pd), x, 4096.0) > 0.03 {
                wet_ft += 2.0;
                if !in_run {
                    runs += 1;
                }
                in_run = true;
            } else {
                in_run = false;
            }
            x += 2.0;
        }
        assert!(runs > 40, "{runs} puddles");
        assert!(wet_ft / runs as f64 > 10.0 && wet_ft / (runs as f64) < 40.0);
        assert_eq!(band(&raced, 150.0, 600.0), band(&plain, 150.0, 600.0));
    }

    #[test]
    fn a_course_that_slopes_holds_no_more_water_than_any_slope_does() {
        let ridge = |x: f64, _: f64| 60.0 + 0.05 * (4096.0 - (x - 4096.0).abs());
        let courses = straight_course(ridge);
        let p = build_puddle_map(&map_of(ridge), &PuddleOptions { courses: &courses, ..Default::default() });
        assert!(band(&p, 0.0, 16.0).iter().all(|&d| d <= 0.0));
    }

    #[test]
    fn the_driven_line_is_a_courses_width_and_a_little_more() {
        let CoursePuddles { edge_ft, blend_ft, .. } = COURSE_PUDDLES;
        let course = vec![
            CourseStraight { start_ft: [1000.0, 0.0, 1000.0], end_ft: [3000.0, 0.0, 1000.0], track_width_ft: 32.0 },
            CourseStraight { start_ft: [3100.0, 0.0, 1100.0], end_ft: [3100.0, 0.0, 3000.0], track_width_ft: 32.0 },
        ];
        let driven = driven_map(&[course], SIDE);
        let near = |x: f64, z: f64| driven[at(x, z)];
        assert_eq!(near(2000.0, 1000.0), 1.0);
        assert_eq!(near(2000.0, 1000.0 + 16.0 + edge_ft - STEP), 1.0);
        assert_eq!(near(2000.0, 1000.0 + 16.0 + edge_ft + blend_ft + STEP), 0.0);
        let fading = near(2000.0, 1000.0 + 16.0 + edge_ft + blend_ft / 2.0);
        assert!(fading > 0.2 && fading < 0.8);
        assert_eq!(near(3050.0, 1050.0), 1.0);
        assert_eq!(near(5000.0, 5000.0), 0.0);
        let flat = build_ground_map(|_, _| 50.0, 256);
        assert_eq!(build_puddle_map(&flat, &PuddleOptions { courses: &[], ..Default::default() }), puddles(&flat));
    }

    #[test]
    fn potholes_are_inches_deep_cover_about_half_the_driven_ground_and_repeat() {
        let (mut holed, mut most) = (0, 0f64);
        for i in 0..4000 {
            let d = pothole_ft(i as f64 * 37.7, i as f64 * 91.3);
            assert!((0.0..=COURSE_PUDDLES.pothole_ft).contains(&d));
            if d > 0.0 {
                holed += 1;
            }
            most = most.max(d);
        }
        let share = holed as f64 / 4000.0;
        assert!(share > 0.3 && share < 0.7, "holed {share}");
        assert!(most > 0.8 * COURSE_PUDDLES.pothole_ft);
        assert_eq!(pothole_ft(100.0, 200.0), pothole_ft(100.0 + 8192.0, 200.0 - 8192.0));
    }

    #[test]
    fn a_stadiums_edge_drains_away() {
        let p = build_puddle_map(&build_ground_map(|_, _| 50.0, 256), &PuddleOptions { wraps: false, ..Default::default() });
        assert!(p[..256].iter().all(|&b| b == 0));
    }

    #[test]
    fn the_coarse_cover_map_takes_ground_box_cells_and_large_model_boxes() {
        let side = COVER_SIDE;
        assert_eq!(side, 256);
        assert_eq!(COVER_MIN_WIDTH_FT, 32.0);
        let cells = side * side;
        let ground = |_: f64, _: f64| 20.0;
        let mut ra0 = vec![0u8; cells];
        let mut ra1 = vec![0u8; cells];
        let box_cell = 62 * side + 60;
        ra0[box_cell] = 5;
        ra1[box_cell] = 30;
        let large = CoverBox { min: [-40.0, 0.0, -32.0], max: [40.0, 70.0, 32.0], matrix: [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 2300., 0., -3000., 1.] };
        let narrow = CoverBox { min: [-10.0, 0.0, -50.0], max: [10.0, 80.0, 50.0], matrix: [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 3000., 0., -3000., 1.] };
        let low = CoverBox { min: [-40.0, 0.0, -40.0], max: [40.0, 3.0, 40.0], matrix: [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 3600., 20., -3000., 1.] };
        let cover = build_cover_map(Some(GroundBoxCells { ra0: &ra0, ra1: &ra1, step_ft: 2.0, base_ft: 0.0 }), ground, &[large, narrow, low], side);
        let cell = |col: usize, row: usize| cover[row * side + col];
        assert_eq!(cell(60, 62), 60.0);
        assert_eq!(cell((2300.0 / 32.0) as usize, (3000.0 / 32.0) as usize), 70.0);
        assert_eq!(cell(72, 93), 70.0);
        assert_eq!(cell((3000.0 / 32.0) as usize, (3000.0 / 32.0) as usize), NO_COVER_FT);
        assert_eq!(cell((3600.0 / 32.0) as usize, (3000.0 / 32.0) as usize), NO_COVER_FT);
        let turned = CoverBox { min: [-20.0, 0.0, -100.0], max: [20.0, 60.0, 100.0], matrix: [0., 0., 1., 0., 0., 1., 0., 0., -1., 0., 0., 0., 2800., 0., -3400., 1.] };
        let turned_cover = build_cover_map(None, ground, &[turned], side);
        let turned_cell = |col: usize, row: usize| turned_cover[row * side + col];
        assert_eq!(turned_cell((2800.0 / 32.0) as usize, (3400.0 / 32.0) as usize), 60.0);
        assert_eq!(turned_cell((2800.0 / 32.0) as usize, (3600.0 / 32.0) as usize), NO_COVER_FT);
    }

    #[test]
    fn ground_lies_under_cover_where_something_stands_clear_over_it() {
        let side = COVER_SIDE;
        let ground = |x: f64, _: f64| if x < 2000.0 { 20.0 } else { 100.0 };
        let deck = CoverBox { min: [-400.0, 0.0, -400.0], max: [400.0, 0.0, 400.0], matrix: [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 2000., 60., -2000., 1.] };
        let shelter = build_shelter_map(&build_cover_map(None, ground, &[deck], side), ground, side).unwrap();
        assert_eq!(shelter_at(Some(&shelter), 1800.0, 2000.0, side), 1.0);
        assert_eq!(shelter_at(Some(&shelter), 2200.0, 2000.0, side), 0.0);
        assert_eq!(shelter_at(Some(&shelter), 1000.0, 1000.0, side), 0.0);
        let edge = shelter_at(Some(&shelter), 1600.0, 2000.0, side);
        assert!(edge > 0.05 && edge < 0.95, "edge {edge}");
        let low = CoverBox { matrix: [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 2000., 20.0 + COVER_CLEAR_FT - 1.0, -2000., 1.], ..deck };
        assert!(build_shelter_map(&build_cover_map(None, ground, &[low], side), ground, side).is_none());
        assert_eq!(shelter_at(None, 0.0, 0.0, side), 0.0);
        let top = build_cover_map(None, ground, &[deck], side);
        let c = Cover { side, top, shelter };
        assert!(covered_at(Some(&c), 1800.0, 30.0, 2000.0));
        assert!(!covered_at(Some(&c), 1800.0, 70.0, 2000.0));
        assert!(!covered_at(None, 1800.0, 30.0, 2000.0));
    }

    #[test]
    fn how_deep_a_puddle_is_where_a_wheel_stands() {
        let side = 4;
        let mut depth = vec![PUDDLE_WATERLINE; 16];
        depth[side + 1] = 255;
        depth[2 * side + 2] = 0;
        let p = Puddles { depth, side };
        let step = 8192.0 / side as f64;
        assert!((puddle_depth_at(Some(&p), 1.5 * step, 1.5 * step) - PUDDLE_RANGE_FT).abs() < 1e-9);
        assert!((puddle_depth_at(Some(&p), 2.5 * step, 2.5 * step) + (128.0 / 127.0) * PUDDLE_RANGE_FT).abs() < 1e-9);
        assert_eq!(puddle_depth_at(Some(&p), 0.5 * step, 3.5 * step), 0.0);
        assert!((puddle_depth_at(Some(&p), 2.0 * step, 1.5 * step) - PUDDLE_RANGE_FT / 2.0).abs() < 1e-9);
        assert_eq!(puddle_depth_at(Some(&p), 1.5 * step + 8192.0, 1.5 * step - 8192.0), puddle_depth_at(Some(&p), 1.5 * step, 1.5 * step));
        assert!(puddle_depth_at(None, 0.0, 0.0) < 0.0);
    }
    fn fnv(d: &[u8]) -> u32 {
        d.iter().fold(0x811c9dc5u32, |h, &b| (h ^ b as u32).wrapping_mul(0x01000193))
    }
    fn fnv_f(f: &[f32]) -> u32 {
        fnv(&f.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>())
    }
    fn hill(x: f64, z: f64) -> f64 {
        40.0 + 0.004 * (x - 4000.0).abs() - 0.003 * (z - 3000.0).abs() + ((x * z) % 97.0) / 50.0 + if x > 2000.0 && x < 2600.0 { -12.0 } else { 0.0 }
    }

    /// The maps OpenMTM2 builds on the same ground, course and shapes (node, ground-maps.js): their FNV-1a hashes.
    #[test]
    fn the_maps_are_openmtm2s() {
        let g = build_ground_map(hill, SIDE);
        assert_eq!(fnv_f(&g), 0xaf1e36f8);
        let courses = vec![vec![
            CourseStraight { start_ft: [1000.0, 0.0, 4096.0], end_ft: [7000.0, 0.0, 4096.0], track_width_ft: 32.0 },
            CourseStraight { start_ft: [7000.0, 0.0, 5000.0], end_ft: [1500.0, 0.0, 6000.0], track_width_ft: 40.0 },
        ]];
        assert_eq!(fnv_f(&driven_map(&courses, SIDE)), 0xb8d06348);
        let p = build_puddle_map(&g, &PuddleOptions { water_level_ft: Some(25.0), courses: &courses, ..Default::default() });
        assert_eq!(fnv(&p), 0xeb8ce59e);
        let base = CoverBox { min: [-200.0, 0.0, -200.0], max: [200.0, 0.0, 200.0], matrix: [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 2000.0, 90.0, -2000.0, 1.] };
        let roof = CoverBox { min: [-100.0, 0.0, -100.0], max: [100.0, 0.0, 100.0], matrix: [0.8, 0., 0.6, 0., 0., 1., 0., 0., -0.6, 0., 0.8, 0., 5000.5, 70.0, -5000.25, 1.] };
        let c = build_cover_map(None, hill, &[base, roof], COVER_SIDE);
        assert_eq!(fnv_f(&c), 0x14637e8d);
        assert_eq!(fnv(&build_shelter_map(&c, hill, COVER_SIDE).unwrap()), 0xb87ac662);
    }

    /// How long the maps take on a 1024 map (`cargo test --release -p omc-rules ground_maps -- --ignored --nocapture`).
    #[test]
    #[ignore]
    fn timings() {
        let t = std::time::Instant::now();
        let g = build_ground_map(hill, SIDE);
        let ground = t.elapsed();
        let courses = straight_course(hill);
        let t = std::time::Instant::now();
        let _ = build_puddle_map(&g, &PuddleOptions { water_level_ft: Some(25.0), courses: &courses, ..Default::default() });
        let puddles = t.elapsed();
        let deck = CoverBox { min: [-200.0, 0.0, -200.0], max: [200.0, 0.0, 200.0], matrix: [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 2000.0, 90.0, -2000.0, 1.] };
        let t = std::time::Instant::now();
        let c = build_cover_map(None, hill, &[deck], COVER_SIDE);
        let cover = t.elapsed();
        let t = std::time::Instant::now();
        let _ = build_shelter_map(&c, hill, COVER_SIDE);
        println!("ground {:?}, puddles {:?}, cover {:?}, shelter {:?}", ground, puddles, cover, t.elapsed());
    }
}
