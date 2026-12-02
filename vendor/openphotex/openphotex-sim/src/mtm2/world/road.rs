//! Port of `src/sim/mtm2/world/road.ts`: a paved layer over the terrain, triangles a truck drives on where they lie
//! above the ground.
//!
//! Not MTM2's: CART Precision Racing lays its road, curbs and shoulders as a mesh a couple of feet over the
//! heightfield, and a truck must stand on that mesh, not on the ground under it. `create_road_ground` wraps a ground
//! (terrain, ramps, water) so that the height, the normal and the surface value at a point come from the road
//! wherever a road triangle covers the point and is not below the ground there; everywhere else the wrapped ground
//! answers.
//!
//! Triangles are looked up through a grid of square buckets, so a query tests the few triangles near it. A triangle
//! too steep to stand on (a wall) is left out: walls are collision boxes.
//!
//! As in the TS, the road ground and its views forward only the members the TS objects define: no `tire_surface`, no
//! `water_level_at` (the base's level is read), no `world_ft`; the road ground's own `rules` is None unless the host
//! sets it, and a view falls back to the base's.

use crate::mtm2::collide::ramp::SimRamp;
use crate::mtm2::constants::{Mtm2Rules, WORLD_FT};
use crate::mtm2::math::{hypot3, max, min, Vec3};
use crate::mtm2::world::ground::Mtm2Ground;
use crate::mtm2::world::wrap::wrap_coord;
use std::collections::HashMap;

/// Bucket side in feet.
const BUCKET_FT: f64 = 32.0;
/// The steepest a triangle may be and still carry a wheel: its unit normal's y.
const MIN_NORMAL_Y: f64 = 0.5;

/// Road triangles: nine numbers a triangle (three corners x, y, z, game feet) and one TTY surface value a triangle.
#[derive(Debug, Clone, Copy)]
pub struct RoadTriangles<'a> {
    pub positions: &'a [f32],
    pub surface_values: &'a [i32],
}

#[derive(Debug, Clone)]
pub struct RoadGround<G: Mtm2Ground> {
    pub base: G,
    /// The host's rules for the road ground (the TS object has none until a host gives it some).
    pub rules: Option<Mtm2Rules>,
    positions: Vec<f64>,
    surface_values: Vec<i32>,
    /// Per triangle: the plane y = y0 + sx * (x - x0) + sz * (z - z0), and its unit normal.
    plane: Vec<f64>,
    buckets: HashMap<i64, Vec<usize>>,
    world_ft: f64,
}

fn key(bx: f64, bz: f64) -> i64 {
    (bx * 65536.0 + bz) as i64
}

pub fn create_road_ground<G: Mtm2Ground>(base: G, road: RoadTriangles<'_>) -> RoadGround<G> {
    let world_ft = base.world_ft().unwrap_or(WORLD_FT);
    let p: Vec<f64> = road.positions.iter().map(|&v| v as f64).collect();
    let count = p.len() / 9;
    let mut plane = vec![0.0; count * 6];
    let mut buckets: HashMap<i64, Vec<usize>> = HashMap::new();
    for t in 0..count {
        let o = t * 9;
        let (ax, ay, az) = (p[o], p[o + 1], p[o + 2]);
        let (ux, uy, uz) = (p[o + 3] - ax, p[o + 4] - ay, p[o + 5] - az);
        let (vx, vy, vz) = (p[o + 6] - ax, p[o + 7] - ay, p[o + 8] - az);
        let (mut nx, mut ny, mut nz) = (uy * vz - uz * vy, uz * vx - ux * vz, ux * vy - uy * vx);
        let len = hypot3(nx, ny, nz);
        if len == 0.0 {
            continue;
        }
        if ny < 0.0 {
            nx = -nx;
            ny = -ny;
            nz = -nz;
        }
        nx /= len;
        ny /= len;
        nz /= len;
        if ny < MIN_NORMAL_Y {
            continue;
        }
        plane[t * 6..t * 6 + 6].copy_from_slice(&[-nx / ny, -nz / ny, nx, ny, nz, 0.0]);
        let x0 = (min(min(ax, ax + ux), ax + vx) / BUCKET_FT).floor();
        let x1 = (max(max(ax, ax + ux), ax + vx) / BUCKET_FT).floor();
        let z0 = (min(min(az, az + uz), az + vz) / BUCKET_FT).floor();
        let z1 = (max(max(az, az + uz), az + vz) / BUCKET_FT).floor();
        let mut bx = x0;
        while bx <= x1 {
            let mut bz = z0;
            while bz <= z1 {
                buckets.entry(key(bx, bz)).or_default().push(t);
                bz += 1.0;
            }
            bx += 1.0;
        }
    }
    RoadGround {
        base,
        rules: None,
        positions: p,
        surface_values: road.surface_values.to_vec(),
        plane,
        buckets,
        world_ft,
    }
}

impl<G: Mtm2Ground> RoadGround<G> {
    /// The highest road triangle over (x, z) at or under `limit`: its index and height.
    fn triangle_at(&self, x: f64, z: f64, limit: f64) -> Option<(usize, f64)> {
        // The road is in the one world: a point a world away is over the same triangle.
        let x = wrap_coord(x, self.world_ft);
        let z = wrap_coord(z, self.world_ft);
        let list = self.buckets.get(&key((x / BUCKET_FT).floor(), (z / BUCKET_FT).floor()))?;
        let p = &self.positions;
        let mut best: Option<(usize, f64)> = None;
        for &t in list {
            let o = t * 9;
            let (ax, az, bx, bz, cx, cz) = (p[o], p[o + 2], p[o + 3], p[o + 5], p[o + 6], p[o + 8]);
            // Inside when the point is on one side of all three edges (either winding).
            let d1 = (x - ax) * (bz - az) - (z - az) * (bx - ax);
            let d2 = (x - bx) * (cz - bz) - (z - bz) * (cx - bx);
            let d3 = (x - cx) * (az - cz) - (z - cz) * (ax - cx);
            if (d1 < 0.0 || d2 < 0.0 || d3 < 0.0) && (d1 > 0.0 || d2 > 0.0 || d3 > 0.0) {
                continue;
            }
            let y = p[o + 1] + self.plane[t * 6] * (x - ax) + self.plane[t * 6 + 1] * (z - az);
            if y > limit {
                continue;
            }
            match best {
                Some((_, found)) if !(y > found) => {}
                _ => best = Some((t, y)),
            }
        }
        best
    }

    /// The road triangle that is the ground at (x, z), or None where the wrapped ground is.
    fn on_road(&self, x: f64, z: f64, limit: f64) -> Option<usize> {
        let (t, found) = self.triangle_at(x, z, limit)?;
        if found >= self.base.height(x, z) { Some(t) } else { None }
    }

    /// The road's height at (x, z), or None where no road triangle covers the point.
    pub fn road_height(&self, x: f64, z: f64) -> Option<f64> {
        self.triangle_at(x, z, f64::INFINITY).map(|(_, y)| y)
    }

    /// The same ground for one body: only triangles at or below `limit()` count, so a deck over the body (a bridge it
    /// drives under, an arch) is not its ground and one under it is. `limit` is read at every query; a truck gives a
    /// height a little under its own.
    pub fn below<'a>(&'a self, limit: &'a dyn Fn() -> f64) -> RoadGroundView<'a, G> {
        RoadGroundView { road: self, limit }
    }

    fn height_with(&self, x: f64, z: f64, limit: f64) -> f64 {
        let h = self.base.height(x, z);
        match self.triangle_at(x, z, limit) {
            Some((_, found)) if found > h => found,
            _ => h,
        }
    }

    fn normal_with(&self, x: f64, z: f64, out: &mut Vec3, limit: f64) {
        match self.on_road(x, z, limit) {
            None => self.base.normal(x, z, out),
            Some(t) => {
                out[0] = self.plane[t * 6 + 2];
                out[1] = self.plane[t * 6 + 3];
                out[2] = self.plane[t * 6 + 4];
            }
        }
    }

    fn surface_with(&self, x: f64, y: f64, z: f64, limit: f64) -> i32 {
        match self.on_road(x, z, limit) {
            None => self.base.surface(x, y, z),
            Some(t) => self.surface_values.get(t).copied().unwrap_or(100),
        }
    }
}

impl<G: Mtm2Ground> Mtm2Ground for RoadGround<G> {
    fn height(&self, x: f64, z: f64) -> f64 {
        self.height_with(x, z, f64::INFINITY)
    }
    fn normal(&self, x: f64, z: f64, out: &mut Vec3) {
        self.normal_with(x, z, out, f64::INFINITY)
    }
    fn surface(&self, x: f64, y: f64, z: f64) -> i32 {
        self.surface_with(x, y, z, f64::INFINITY)
    }
    fn water_level_ft(&self) -> Option<f64> {
        self.base.water_level_ft()
    }
    fn weather(&self) -> i32 {
        self.base.weather()
    }
    fn ramps(&self) -> &[SimRamp] {
        self.base.ramps()
    }
    fn rules(&self) -> Option<&Mtm2Rules> {
        self.rules.as_ref()
    }
}

/// `RoadGround::below`: the road ground for one body.
pub struct RoadGroundView<'a, G: Mtm2Ground> {
    road: &'a RoadGround<G>,
    limit: &'a dyn Fn() -> f64,
}

impl<G: Mtm2Ground> Mtm2Ground for RoadGroundView<'_, G> {
    fn height(&self, x: f64, z: f64) -> f64 {
        self.road.height_with(x, z, (self.limit)())
    }
    fn normal(&self, x: f64, z: f64, out: &mut Vec3) {
        self.road.normal_with(x, z, out, (self.limit)())
    }
    fn surface(&self, x: f64, y: f64, z: f64) -> i32 {
        self.road.surface_with(x, y, z, (self.limit)())
    }
    fn water_level_ft(&self) -> Option<f64> {
        self.road.base.water_level_ft()
    }
    fn weather(&self) -> i32 {
        self.road.base.weather()
    }
    fn ramps(&self) -> &[SimRamp] {
        self.road.base.ramps()
    }
    fn rules(&self) -> Option<&Mtm2Rules> {
        self.road.rules.as_ref().or(self.road.base.rules())
    }
}
