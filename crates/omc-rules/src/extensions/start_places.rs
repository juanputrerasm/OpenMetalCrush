//! Start places past the track's own (OpenMTM2 `src/game/extensions/start-places.js`; `maxTrucks` and `startPlace` of an
//! imported extension): what the author's function is told of the course behind the grid, and the ground under the place
//! it gives. Pure.

use crate::race_setup::GridSlot;
use std::f64::consts::PI;

/// The course behind the grid as the script is given it: a point every `TRAIL_STEP_FT`, at most `TRAIL_POINTS`.
pub const TRAIL_STEP_FT: f64 = 16.0;
pub const TRAIL_POINTS: usize = 64;
/// A course farther than this from the first place, or that runs another way there, is not the road the grid stands on.
pub const TRAIL_REACH_FT: f64 = 200.0;
const TRAIL_TURN: f64 = PI / 3.0;
/// How high over the ground a truck is set down when the first place gives no height to copy, feet (MTM2's grids).
const RIDE_FT: f64 = 6.0;

/// A place on the ground, its heading the way trucks race.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Place {
    pub x: f64,
    pub z: f64,
    pub heading: f64,
}

/// Where on the trail an added place stands: the trail's point, how far back along the course that is, and the grid's
/// first place, the trail's beginning.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrailSpot {
    pub at: Place,
    pub behind_ft: f64,
    pub first: Place,
}

fn turn_of(a: f64) -> f64 {
    a.sin().atan2(a.cos())
}

struct Edge {
    x: f64,
    z: f64,
    dx: f64,
    dz: f64,
    length: f64,
}

/// The course behind the grid place `first`, nearest point first (`courseTrail`). `course` is the race's straights,
/// start and end, joined end to start; `closed` a lap, whose last straight leads to the first. Empty where the grid does
/// not stand on the course.
pub fn course_trail(course: &[([f64; 3], [f64; 3])], closed: bool, first: &GridSlot, world_ft: f64) -> Vec<Place> {
    let nearest = |d: f64| d - world_ft * (d / world_ft + 0.5).floor();
    let mut points: Vec<[f64; 2]> = course.iter().flat_map(|(a, b)| [[a[0], a[2]], [b[0], b[2]]]).collect();
    if closed {
        points.extend(points.first().copied());
    }
    let mut edges = Vec::new();
    for w in points.windows(2) {
        let (dx, dz) = (nearest(w[1][0] - w[0][0]), nearest(w[1][1] - w[0][1]));
        let length = dx.hypot(dz);
        if length > 0.01 {
            edges.push(Edge { x: w[0][0], z: w[0][1], dx: dx / length, dz: dz / length, length });
        }
    }
    let (mut at, mut along, mut best) = (None, 0.0, TRAIL_REACH_FT);
    for (i, e) in edges.iter().enumerate() {
        let (px, pz) = (nearest(first.pos[0] - e.x), nearest(first.pos[2] - e.z));
        let u = (px * e.dx + pz * e.dz).clamp(0.0, e.length);
        let away = (px - e.dx * u).hypot(pz - e.dz * u);
        if away < best && turn_of(e.dx.atan2(e.dz) - first.heading).abs() < TRAIL_TURN {
            (at, along, best) = (Some(i), u, away);
        }
    }
    let mut trail = Vec::new();
    while let Some(mut i) = at {
        if trail.len() >= TRAIL_POINTS {
            break;
        }
        let e = &edges[i];
        trail.push(Place { x: e.x + e.dx * along, z: e.z + e.dz * along, heading: e.dx.atan2(e.dz) });
        along -= TRAIL_STEP_FT;
        let mut turns = 0;
        while along < 0.0 {
            i = match i {
                0 if closed => edges.len() - 1,
                0 => return trail,
                _ => i - 1,
            };
            if turns > edges.len() {
                return trail;
            }
            along += edges[i].length;
            turns += 1;
        }
        at = Some(i);
    }
    trail
}

/// Where on `trail` (`course_trail`'s, from the grid place `first`) a place stands: the nearest of its points that runs its
/// way (`trailSpot`). None without one.
pub fn trail_spot(trail: &[Place], place: &GridSlot, first: &GridSlot, world_ft: f64) -> Option<TrailSpot> {
    let nearest = |d: f64| d - world_ft * (d / world_ft + 0.5).floor();
    let (mut best, mut away) = (None, f64::INFINITY);
    for (i, p) in trail.iter().enumerate() {
        let d = nearest(p.x - place.pos[0]).hypot(nearest(p.z - place.pos[2]));
        if d < away && turn_of(p.heading - place.heading).abs() < TRAIL_TURN {
            away = d;
            best = Some(TrailSpot { at: *p, behind_ft: i as f64 * TRAIL_STEP_FT, first: Place { x: first.pos[0], z: first.pos[2], heading: first.heading } });
        }
    }
    best
}

/// A grid slot at `place`, as high over the ground as `first` is (`slotAt`). `near` is the slot before it, whose height
/// picks the surface it stands on; `height_at(x, z, ref_y)` is the ground.
pub fn slot_at(place: Place, first: &GridSlot, near: &GridSlot, height_at: &dyn Fn(f64, f64, f64) -> f64) -> GridSlot {
    let base = height_at(first.pos[0], first.pos[2], first.pos[1]);
    let g = height_at(place.x, place.z, near.pos[1]);
    let ride = if base.is_finite() { (first.pos[1] - base).clamp(2.0, 20.0) } else { RIDE_FT };
    GridSlot { pos: [place.x, if g.is_finite() { g + ride } else { near.pos[1] }, place.z], heading: turn_of(place.heading), filled: true }
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/imported-extensions.test.mjs "the course behind the grid"
    #[test]
    fn the_course_behind_the_grid() {
        // A square lap 400 ft a side, raced north, east, south, west.
        let at = |x: f64, z: f64| [x, 0.0, z];
        let lap = [(at(0.0, 0.0), at(0.0, 400.0)), (at(0.0, 400.0), at(400.0, 400.0)), (at(400.0, 400.0), at(400.0, 0.0)), (at(400.0, 0.0), at(0.0, 0.0))];
        let first = GridSlot { pos: [10.0, 6.0, 40.0], heading: 0.0, filled: false };
        let trail = course_trail(&lap, true, &first, 8192.0);
        assert_eq!(trail.len(), TRAIL_POINTS);
        assert_eq!(trail[0], Place { x: 0.0, z: 40.0, heading: 0.0 });
        // 48 ft back: past the corner, 8 ft along the last side, which is raced west.
        assert!((trail[3].x - 8.0).abs() < 1e-9 && trail[3].z.abs() < 1e-9 && (trail[3].heading + PI / 2.0).abs() < 1e-9, "{:?}", trail[3]);
        assert_eq!(course_trail(&lap, false, &first, 8192.0).len(), 3, "a road that begins there");
        assert!(course_trail(&lap, true, &GridSlot { heading: PI, ..first }, 8192.0).is_empty(), "facing the other way");
        assert!(course_trail(&lap, true, &GridSlot { pos: [-900.0, 6.0, 40.0], ..first }, 8192.0).is_empty(), "too far off");
        let s = slot_at(Place { x: 5.0, z: 5.0, heading: 7.0 }, &first, &first, &|x, _, _| x / 10.0);
        assert!((s.pos[1] - 5.5).abs() < 1e-9 && (s.heading - (7.0 - 2.0 * PI)).abs() < 1e-9);
    }
}
