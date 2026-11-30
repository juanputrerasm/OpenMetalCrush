//! Port of OpenMTM2's `src/game/course-ground.js`: the ground the computer trucks' autopilot reads on a track built
//! of meshes (OpenMTM2's rule, not the game's).
//!
//! The autopilot's height lookup (MTM2_PHYSICS.md 12 and 14.22, `0x550090`) is the ground with box and ramp tops: the
//! surface the course runs on. On a classic track that is the terrain. On a track whose road is made of meshes
//! standing high over the terrain, the terrain alone puts every aim point and every arc centre far under the truck.
//! So on such a track a height asked for at (x, z) is read at the course's own height there: the reference is the
//! nearest of the SIT's straights (in x and z), its height read along it; the answer is the drivable surface under
//! the reference (a mesh face or the terrain, from 6 ft over it down 80 ft), else the reference itself. It is never
//! below the terrain.

use openphotex_sim::mtm2::{max, min, SitStraightInput};

#[derive(Debug, Clone, Copy)]
struct Seg {
    ax: f64,
    ay: f64,
    az: f64,
    dx: f64,
    dy: f64,
    dz: f64,
}

/// The course's straights the heights are referred to (`createCourseGround`); the surface and terrain queries are
/// the caller's, at each call (`height`).
#[derive(Debug, Clone)]
pub struct CourseGround {
    segs: Vec<Seg>,
}

/// None when there is no course to take heights from.
pub fn create_course_ground<'a>(straights_lists: impl IntoIterator<Item = &'a [SitStraightInput]>) -> Option<CourseGround> {
    let mut segs = Vec::new();
    for list in straights_lists {
        for s in list {
            let (a, b) = (s.start_ft, s.end_ft);
            if ![a[0], a[1], a[2], b[0], b[1], b[2]].iter().all(|v| v.is_finite()) {
                continue;
            }
            segs.push(Seg { ax: a[0], ay: a[1], az: a[2], dx: b[0] - a[0], dy: b[1] - a[1], dz: b[2] - a[2] });
        }
    }
    if segs.is_empty() { None } else { Some(CourseGround { segs }) }
}

impl CourseGround {
    /// The course's height nearest (x, z): along the nearest straight, by its share of the way.
    pub fn reference_y(&self, x: f64, z: f64, wrap_delta: impl Fn(f64) -> f64) -> f64 {
        let mut best = f64::INFINITY;
        let mut y = 0.0;
        for s in &self.segs {
            let (px, pz) = (wrap_delta(x - s.ax), wrap_delta(z - s.az));
            let len2 = s.dx * s.dx + s.dz * s.dz;
            let u = if len2 > 0.0 { max(0.0, min(1.0, (px * s.dx + pz * s.dz) / len2)) } else { 0.0 };
            let (ex, ez) = (px - s.dx * u, pz - s.dz * u);
            let d2 = ex * ex + ez * ez;
            if d2 < best {
                best = d2;
                y = s.ay + s.dy * u;
            }
        }
        y
    }

    /// The height at (x, z): `surface_below(x, y, z, depth)` (game/mesh-ground.js) under the reference, `terrain(x, z)`
    /// the ground the classic autopilot reads.
    pub fn height(
        &self, x: f64, z: f64, wrap_delta: impl Fn(f64) -> f64, surface_below: impl Fn(f64, f64, f64, f64) -> Option<f64>,
        terrain: impl Fn(f64, f64) -> f64,
    ) -> f64 {
        let r = self.reference_y(x, z, wrap_delta);
        let h = surface_below(x, r + 6.0, z, 80.0).unwrap_or(r);
        let g = terrain(x, z);
        if h > g { h } else { g }
    }
}
