//! Port of OpenMTM2's `src/game/mesh-ground.js`: the ground a computer racer sees on a track built of meshes (an
//! addition, not the game's).
//!
//! Where placed models collide by their triangles (Community Patch 4's collision, openphotex-sim `cp4`), a model's
//! box is no block to steer round; the truck drives on it. What stands in its way there is the mesh itself: a wall (a
//! steep face at wheel height) or a drop (the drivable surface falling away). Read with the same ray queries the
//! collision uses. The views' helpers (`meshCoverTest`, `meshGroundFromBuild`, `viewGroundOn`, `viewBlocked`,
//! `clearStandingView`) are the renderer's.

use crate::obstacle_avoid::Circle;
use openphotex_sim::cp4::coll_shape::{ray_query, shape_usable, CollShape};
use openphotex_sim::mtm2::{hypot3, max, SimBox};
use std::collections::HashMap;
use std::sync::Arc;

pub struct MeshLook {
    /// A face this steep (its up component under this) is a wall; flatter faces are driven over.
    pub wall_up: f64,
    /// The wall ray runs this far over the wheels' contact, feet.
    pub wall_ray_ft: f64,
    /// A surface found from this far over the last one is climbed onto; feet.
    pub climb_ft: f64,
    /// Down to this far under the last surface is still the way; further is a drop.
    pub drop_ft: f64,
    /// How deep a down ray looks, feet.
    pub probe_ft: f64,
    /// Samples along the look, feet.
    pub sample_ft: f64,
    /// A drop or a wall as an obstacle: a circle this wide, feet.
    pub drop_radius_ft: f64,
    pub wall_radius_ft: f64,
}

pub const MESH_LOOK: MeshLook = MeshLook {
    wall_up: 0.7,
    wall_ray_ft: 2.5,
    climb_ft: 4.0,
    drop_ft: 10.0,
    probe_ft: 40.0,
    sample_ft: 16.0,
    drop_radius_ft: 9.0,
    wall_radius_ft: 3.0,
};

/// The side of a cell of the grid the boxes are found through, feet.
const CELL_FT: f64 = 128.0;

/// A static model the meshes are read from: where it stands and its triangles.
#[derive(Debug, Clone)]
pub struct MeshBox {
    pub pos: [f64; 3],
    pub matrix: [f64; 9],
    pub radius: f64,
    pub shape: Arc<CollShape>,
}

fn to_body(m: &[f64; 9], x: f64, y: f64, z: f64) -> [f64; 3] {
    [m[0] * x + m[3] * y + m[6] * z, m[1] * x + m[4] * y + m[7] * z, m[2] * x + m[5] * y + m[8] * z]
}
fn up_of(m: &[f64; 9], n: &[f64; 3]) -> f64 {
    m[3] * n[0] + m[4] * n[1] + m[5] * n[2]
}

/// The boxes by the ground they stand over: each box is listed, in the list's order, in every cell its bounding
/// circle touches, on a world of `world_ft` that wraps.
#[derive(Debug, Clone)]
struct BoxGrid {
    across: i64,
    cell: f64,
    cells: HashMap<i64, Vec<usize>>,
}

impl BoxGrid {
    fn new(list: &[MeshBox], world_ft: f64) -> BoxGrid {
        let across = if world_ft > 0.0 { max(1.0, openphotex_sim::mtm2::js_round(world_ft / CELL_FT)) as i64 } else { 0 };
        let cell = if across > 0 { world_ft / across as f64 } else { CELL_FT };
        let mut g = BoxGrid { across, cell, cells: HashMap::new() };
        for (index, b) in list.iter().enumerate() {
            let (mut x0, mut x1, mut z0, mut z1) = g.span(b.pos[0], b.pos[2], b.radius);
            // A box as wide as the world is in every cell across it, once.
            if across > 0 && x1 - x0 >= across {
                x0 = 0;
                x1 = across - 1;
            }
            if across > 0 && z1 - z0 >= across {
                z0 = 0;
                z1 = across - 1;
            }
            for cx in x0..=x1 {
                for cz in z0..=z1 {
                    g.cells.entry(g.key(cx, cz)).or_default().push(index);
                }
            }
        }
        g
    }
    fn wrap(&self, c: i64) -> i64 {
        if self.across > 0 { ((c % self.across) + self.across) % self.across } else { c }
    }
    fn key(&self, cx: i64, cz: i64) -> i64 {
        self.wrap(cx) * 65536 + self.wrap(cz)
    }
    fn span(&self, x: f64, z: f64, r: f64) -> (i64, i64, i64, i64) {
        let c = self.cell;
        (((x - r) / c).floor() as i64, ((x + r) / c).floor() as i64, ((z - r) / c).floor() as i64, ((z + r) / c).floor() as i64)
    }
    /// The boxes that can stand over (x, z), in the list's order.
    fn over(&self, x: f64, z: f64) -> &[usize] {
        let k = self.key((x / self.cell).floor() as i64, (z / self.cell).floor() as i64);
        self.cells.get(&k).map_or(&[], |v| v.as_slice())
    }
    /// The boxes listed within `reach` of (x, z) on either axis, each once, in the list's order, into `out`.
    fn around(&self, x: f64, z: f64, reach: f64, out: &mut Vec<usize>) {
        let (mut x0, mut x1, mut z0, mut z1) = self.span(x, z, reach);
        if self.across > 0 && x1 - x0 >= self.across {
            x0 = 0;
            x1 = self.across - 1;
        }
        if self.across > 0 && z1 - z0 >= self.across {
            z0 = 0;
            z1 = self.across - 1;
        }
        out.clear();
        for cx in x0..=x1 {
            for cz in z0..=z1 {
                if let Some(have) = self.cells.get(&self.key(cx, cz)) {
                    out.extend_from_slice(have);
                }
            }
        }
        out.sort_unstable();
        out.dedup();
    }
}

/// The meshes a computer racer drives on (`createMeshGround`).
#[derive(Debug, Clone)]
pub struct MeshGround {
    pub boxes: Vec<MeshBox>,
    /// Which level boxes they are, by index.
    pub level_index: Vec<usize>,
    grid: BoxGrid,
    world_ft: f64,
}

/// The meshes of `boxes` (level boxes with their index) that have a usable shape; None when none has (a classic
/// track).
pub fn create_mesh_ground<'a>(boxes: impl IntoIterator<Item = (usize, &'a SimBox)>, world_ft: f64) -> Option<MeshGround> {
    let mut list = Vec::new();
    let mut level_index = Vec::new();
    for (i, b) in boxes {
        let Some(shape) = &b.shape else { continue };
        if !shape_usable(Some(shape)) {
            continue;
        }
        list.push(MeshBox { pos: b.pos, matrix: b.matrix, radius: b.radius, shape: shape.clone() });
        level_index.push(i);
    }
    if list.is_empty() {
        return None;
    }
    let grid = BoxGrid::new(&list, world_ft);
    Some(MeshGround { boxes: list, level_index, grid, world_ft })
}

/// A hit of a ray on the meshes: how far along, and its face's up component.
#[derive(Debug, Clone, Copy)]
struct Hit {
    t: f64,
}

impl MeshGround {
    /// No wrap on a world of 0 ft (the JS's `NO_WRAP` default; game/surface-models.js meets the models of a test so).
    fn wrap_delta(&self, d: f64) -> f64 {
        if self.world_ft > 0.0 { openphotex_sim::mtm2::wrap_delta(d, self.world_ft) } else { d }
    }

    /// The boxes whose reach comes within `reach` feet of `pos` (x, z), into `out`.
    pub fn near(&self, pos: &[f64; 3], reach: f64, out: &mut Vec<usize>) {
        self.grid.around(pos[0], pos[2], reach, out);
        out.retain(|&i| {
            let b = &self.boxes[i];
            let (dx, dz) = (self.wrap_delta(b.pos[0] - pos[0]), self.wrap_delta(b.pos[2] - pos[2]));
            let r = b.radius + reach;
            dx * dx + dz * dz <= r * r
        });
    }

    /// A ray through `near`: the nearest face kept by `keep(up)`.
    fn cast(&self, o: &[f64; 3], d: &[f64; 3], len: f64, near: &[usize], keep: impl Fn(f64) -> bool) -> Option<Hit> {
        let mut best: Option<Hit> = None;
        for &n in near {
            let b = &self.boxes[n];
            let (rx, ry, rz) = (self.wrap_delta(o[0] - b.pos[0]), o[1] - b.pos[1], self.wrap_delta(o[2] - b.pos[2]));
            // The segment's nearest approach to the box's centre against its radius.
            let along = max(0.0, openphotex_sim::mtm2::min(len, -(rx * d[0] + ry * d[1] + rz * d[2])));
            let (cx, cy, cz) = (rx + d[0] * along, ry + d[1] * along, rz + d[2] * along);
            if cx * cx + cy * cy + cz * cz > b.radius * b.radius {
                continue;
            }
            let m = &b.matrix;
            let mut ob = to_body(m, rx, ry, rz);
            let db = to_body(m, d[0], d[1], d[2]);
            let (mut left, mut gone) = (len, 0.0);
            let mut k = 0;
            while k < 6 && left > 0.0 {
                let Some(hit) = ray_query(&b.shape, &ob, &db, left) else { break };
                let t = gone + hit.t;
                if best.is_some_and(|bst| t >= bst.t) {
                    break;
                }
                let up = up_of(m, &hit.normal);
                if keep(up) {
                    best = Some(Hit { t });
                    break;
                }
                let step = hit.t + 0.05;
                ob = [ob[0] + db[0] * step, ob[1] + db[1] * step, ob[2] + db[2] * step];
                left -= step;
                gone += step;
                k += 1;
            }
        }
        best
    }

    /// The drivable surface under (x, y, z) within `depth` feet down: a mesh face or the terrain, whichever is
    /// higher. Among the boxes that stand over the point unless `near` is given.
    pub fn surface_below(&self, x: f64, y: f64, z: f64, depth: f64, near: Option<&[usize]>, terrain_height: impl Fn(f64, f64) -> f64) -> Option<f64> {
        let near = near.unwrap_or_else(|| self.grid.over(x, z));
        let hit = self.cast(&[x, y, z], &[0.0, -1.0, 0.0], depth, near, |up| up.abs() >= 0.25);
        let mesh = hit.map_or(f64::NEG_INFINITY, |h| y - h.t);
        let terrain = terrain_height(x, z);
        let ground = if terrain <= y { terrain } else { f64::NEG_INFINITY };
        let h = max(mesh, ground);
        if h >= y - depth { Some(h) } else { None }
    }

    /// The distance along `dir` (a unit vector, level) from `origin` to the first wall face within `len`, or None.
    pub fn wall_along(&self, origin: &[f64; 3], dir: &[f64; 3], len: f64, near: &[usize]) -> Option<f64> {
        self.cast(origin, dir, len, near, |up| up.abs() < MESH_LOOK.wall_up).map(|h| h.t)
    }

    /// The share (0 to 1) of the way from `from` to `to` at which the line first meets a face, or None.
    pub fn segment_hit(&self, from: &[f64; 3], to: &[f64; 3]) -> Option<f64> {
        let d = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
        let len = hypot3(d[0], d[1], d[2]);
        if len < 1e-6 {
            return None;
        }
        let dir = [d[0] / len, d[1] / len, d[2] / len];
        let mid = [from[0] + d[0] / 2.0, from[1] + d[1] / 2.0, from[2] + d[2] / 2.0];
        let mut near = Vec::new();
        self.near(&mid, len / 2.0, &mut near);
        self.cast(from, &dir, len, &near, |_| true).map(|h| h.t / len)
    }
}

/// How far the steepest drivable face (its up component `wall_up`) rises over one sample, feet (mesh-ground.js
/// `steepRise`).
fn steep_rise(t: &MeshLook) -> f64 {
    t.sample_ft * (1.0 - t.wall_up * t.wall_up).max(0.0).sqrt() / t.wall_up
}

/// The walls and drops down a truck's way as obstacles, onto `out`: along three lanes (its middle and either side,
/// `side` feet out), a wall ray at wheel height and the drivable surface every `sample_ft`, each sample against the
/// last. `feet` is the height of the truck's wheels' contact. `near` is scratch.
pub fn mesh_obstacles(
    mesh: &MeshGround, pos: &[f64; 3], feet: f64, heading: f64, look_ft: f64, side: f64, near: &mut Vec<usize>,
    terrain_height: impl Fn(f64, f64) -> f64, out: &mut Vec<Circle>,
) {
    let t = &MESH_LOOK;
    let (sin, cos) = (heading.sin(), heading.cos());
    mesh.near(pos, look_ft + side, near);
    if near.is_empty() {
        return;
    }
    for off in [-side, 0.0, side] {
        let (x0, z0) = (pos[0] + cos * off, pos[2] - sin * off);
        let wall = mesh.wall_along(&[x0, feet + t.wall_ray_ft, z0], &[sin, 0.0, cos], look_ft, near);
        if let Some(w) = wall {
            out.push(Circle { pos: [x0 + sin * w, feet, z0 + cos * w], radius: t.wall_radius_ft });
        }
        let until = wall.unwrap_or(look_ft);
        let mut last = feet;
        let mut d = t.sample_ft;
        while d <= until {
            let (x, z) = (x0 + sin * d, z0 + cos * d);
            let mut h = mesh.surface_below(x, last + t.climb_ft, z, t.climb_ft + t.probe_ft, Some(near), &terrain_height);
            // A climb steeper than climb_ft a sample (a mountain road) starts the ray under the road, which then reads
            // as a drop. Not found: looked for again from as high as a drivable slope rises in one sample (a face
            // steeper than wall_up is a wall), so a steep road is followed and a real edge is still a drop
            // (mesh-ground.js meshObstacles).
            if h.is_none_or(|h| h < last - t.drop_ft) {
                let top = last + t.climb_ft + steep_rise(t);
                let again = mesh.surface_below(x, top, z, top - last + t.probe_ft, Some(near), &terrain_height);
                if let Some(a) = again.filter(|&a| a >= last - t.drop_ft) {
                    h = Some(a);
                }
            }
            match h {
                Some(h) if !(h < last - t.drop_ft) => last = h,
                _ => {
                    out.push(Circle { pos: [x, last, z], radius: t.drop_radius_ft });
                    break;
                }
            }
            d += t.sample_ft;
        }
    }
}

#[cfg(test)]
mod tests {
    // From OpenMTM2's tests/mesh-ground.test.mjs.
    use super::*;
    use openphotex_sim::cp4::coll_shape::build_coll_shape;

    /// One static model of triangles `soup` (box frame, f32 as a soup is stored) standing unrotated at `pos`, its box
    /// half sizes `half`, on a world `world_ft` across.
    fn one_box(soup: &[f32], pos: [f64; 3], half: [f64; 3], world_ft: f64) -> MeshGround {
        let identity = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
        let b = MeshBox { pos, matrix: identity, radius: hypot3(half[0], half[1], half[2]), shape: Arc::new(build_coll_shape(soup, None)) };
        let list = vec![b];
        let grid = BoxGrid::new(&list, world_ft);
        MeshGround { boxes: list, level_index: vec![0], grid, world_ft }
    }

    #[test]
    fn a_steep_road_is_followed_not_taken_for_a_drop_and_its_far_end_still_is_one() {
        // A 20 degree ramp 400 ft long down z, 40 ft wide (it rises 5.8 ft every 16 ft sample), over terrain far below.
        let rise = 20f64.to_radians().tan();
        let y = |z: f64| z * rise;
        let (a, b, c, d) = ([-20.0, y(-200.0), -200.0], [-20.0, y(200.0), 200.0], [20.0, y(200.0), 200.0], [20.0, y(-200.0), -200.0]);
        let soup: Vec<f32> = [a, b, c, a, c, d].iter().flatten().map(|&v: &f64| v as f32).collect();
        let ramp = one_box(&soup, [2000.0, 200.0, 2000.0], [20.0, y(200.0), 200.0], 65536.0);
        let terrain = |_: f64, _: f64| 0.0;
        let mut near = Vec::new();
        let feet = 200.0 + y(-180.0);
        let mut ahead = Vec::new();
        mesh_obstacles(&ramp, &[2000.0, feet + 5.0, 1820.0], feet, 0.0, 220.0, 11.0, &mut near, terrain, &mut ahead);
        assert!(!ahead.iter().any(|o| o.pos[2] < 2195.0), "{ahead:?}");
        // Near its top the look runs past the end: a drop there.
        let top = 200.0 + y(150.0);
        let mut past = Vec::new();
        mesh_obstacles(&ramp, &[2000.0, top + 5.0, 2150.0], top, 0.0, 220.0, 11.0, &mut near, terrain, &mut past);
        assert!(past.iter().any(|o| o.pos[2] > 2195.0), "{past:?}");
    }
}
