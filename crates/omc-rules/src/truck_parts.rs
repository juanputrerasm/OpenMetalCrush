//! What a destructible truck's parts are (MTM2.2's `TRUCK\<name>.TR2`; OpenMTM2 docs/DESTRUCTIBLE_TRUCKS.md), for the
//! simulation, the drawing and the replay alike: OpenMTM2 `src/game/truck-parts.js`'s data. When a part hangs and comes
//! off is the simulation's (omc-sim `truck_parts`).

use serde::{Deserialize, Serialize};

/// A loose part's lamps' last seconds.
pub const LAMPS_S: f64 = 3.0;

/// The axis a part hangs about, body axes, and the angle (radians).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Hinge {
    pub axis: [f64; 3],
    pub angle: f64,
}

/// A part as the truck's build gives it (`destructible`), body axes, feet: its box where it sits, the point it turns
/// about, its hinge, the zones (from 1) that damage it. A part without its model has no zones: it is never lost.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PartSpec {
    pub min: [f64; 3],
    pub max: [f64; 3],
    pub pivot: [f64; 3],
    pub hinge: Option<Hinge>,
    pub zones: Vec<usize>,
}

/// Which of a truck's parts are off and which hang, by bit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PartsState {
    pub off: u32,
    pub hanging: u32,
}

/// A part's hinge turn as a row-major matrix on the body axes (`hingeMatrix`; openphotex `mtm_hinge_point`).
pub fn hinge_matrix(h: &Hinge) -> [f64; 9] {
    let [ax, ay, az] = h.axis;
    let length = (ax * ax + ay * ay + az * az).sqrt();
    let length = if length > 0.0 { length } else { 1.0 };
    let (x, y, z) = (ax / length, ay / length, az / length);
    let (s, c) = h.angle.sin_cos();
    let t = 1.0 - c;
    [
        c + x * x * t, x * y * t - z * s, x * z * t + y * s,
        y * x * t + z * s, c + y * y * t, y * z * t - x * s,
        z * x * t - y * s, z * y * t + x * s, c + z * z * t,
    ]
}

/// A dent on a part, against the body's own (`TRUCK_PARTS.crush`): how many times as far it reaches and as deep it
/// goes, how much of that is folded any way, and the most a place on the part is moved from where it was built, feet: a
/// hit at level 3's, a lighter one's less by its level.
pub const CRUSH_REACH: f64 = 2.5;
pub const CRUSH_DEPTH: f64 = 2.0;
pub const CRUSH_FOLD: f64 = 0.5;
pub const CRUSH_MOST_FT: f64 = 2.5;

/// A number in [0, 1) from a place and a dent, the same wherever that place is met: a part stays welded across its
/// meshes (`scatter`).
fn scatter(at: [f64; 3], seed: u32) -> f64 {
    let mut h = seed;
    for v in at {
        h = (h ^ (v * 1e3).round() as i32 as u32).wrapping_mul(0x9e37_79b1) ^ (h >> 15);
    }
    h = (h ^ (h >> 13)).wrapping_mul(0x85eb_ca6b);
    f64::from(h ^ (h >> 16)) / 4_294_967_296.0
}

/// One dent on a part (`crushVertices`): the vertices of `positions` within the crush's reach of `center` are pushed
/// along `push` by up to its depth times `amount_ft`, less the farther they are, and folded any way by a share of it. A
/// dent at `level` takes none farther than its share of `CRUSH_MOST_FT` from its place in `original`, so light scrapes
/// never add up to a wreck. `radius_ft` and `amount_ft` are the body's own dent; `seed` tells one dent from another.
/// Returns how many moved.
#[allow(clippy::too_many_arguments)]
pub fn crush_vertices(positions: &mut [f32], original: &[f32], center: [f64; 3], push: [f64; 3], radius_ft: f64, amount_ft: f64, level: u32, seed: u32) -> usize {
    let length = |v: [f64; 3]| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    let limit = (radius_ft * CRUSH_REACH).powi(2);
    let most = CRUSH_MOST_FT * f64::from(level.clamp(1, 3)) / 3.0;
    let mut moved = 0;
    for (v, built) in positions.as_chunks_mut::<3>().0.iter_mut().zip(original.as_chunks::<3>().0) {
        let (at, built) = (v.map(f64::from), built.map(f64::from));
        let away: f64 = (0..3).map(|a| (at[a] - center[a]).powi(2)).sum();
        if !(away < limit) {
            continue;
        }
        // By the place as built, which the copies of a corner share whatever the dents before.
        let r = |n: u32| scatter(built, seed.wrapping_add(n * 7919));
        let amount = amount_ft * CRUSH_DEPTH * (1.0 - away / limit) * (0.6 + 0.8 * r(0));
        let off: [f64; 3] = std::array::from_fn(|a| at[a] + (push[a] + (r(a as u32 + 1) * 2.0 - 1.0) * CRUSH_FOLD) * amount - built[a]);
        let far = length(off);
        let room = most.max(length(std::array::from_fn(|a| at[a] - built[a])));
        let keep = if far > room { room / far } else { 1.0 };
        *v = std::array::from_fn(|a| (built[a] + off[a] * keep) as f32);
        moved += 1;
    }
    moved
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hinge_turns_as_the_format_says() {
        use openphotex::truck::{common::Vec3, tr2::{mtm_hinge_point, MtmPartHinge}};
        let h = Hinge { axis: [1.0, 2.0, -0.5], angle: 0.7 };
        let p = [0.3, -1.0, 2.0];
        let m = hinge_matrix(&h);
        let v: [f64; 3] = std::array::from_fn(|r| m[r * 3] * p[0] + m[r * 3 + 1] * p[1] + m[r * 3 + 2] * p[2]);
        let q = mtm_hinge_point(Vec3 { x: p[0], y: p[1], z: p[2] }, Vec3::default(), &MtmPartHinge { axis: Vec3 { x: 1.0, y: 2.0, z: -0.5 }, angle: 0.7 }, None);
        assert!((v[0] - q.x).abs() + (v[1] - q.y).abs() + (v[2] - q.z).abs() < 1e-9);
    }

    #[test]
    fn a_dent_crushes_a_part_welded_and_never_past_its_most() {
        // A panel of 0.5 ft squares, each corner twice, as two meshes would have it.
        let built: Vec<f32> = (0..13 * 11 * 2).flat_map(|i| [(i / 2 % 13) as f32 * 0.5 - 3.0, 2.0, (i / 2 / 13) as f32 * 0.5 + 3.0]).collect();
        let deepest = |list: &[f32]| list.as_chunks::<3>().0.iter().map(|v| 2.0 - v[1]).fold(0.0, f32::max);
        let crush = |list: &mut Vec<f32>, amount, level, seed| crush_vertices(list, &built, [0.0, 2.0, 8.0], [0.0, -1.0, 0.0], 2.0, amount, level, seed);
        let mut part = built.clone();
        assert!(crush(&mut part, 0.25, 3, 1) > 60);
        assert!(deepest(&part) > 0.25, "deeper than the frame's");
        for n in 2..60 {
            crush(&mut part, 0.25, 3, n);
        }
        for (pair, was) in part.as_chunks::<6>().0.iter().zip(built.as_chunks::<6>().0) {
            assert_eq!(pair[..3], pair[3..]);
            assert!((0..3).map(|a| (pair[a] - was[a]).powi(2)).sum::<f32>().sqrt() <= CRUSH_MOST_FT as f32 + 1e-4);
        }
        assert!(deepest(&part) > 1.0);
        let mut light = built.clone();
        for n in 0..60 {
            crush(&mut light, 0.14, 1, n);
        }
        assert!(deepest(&light) <= CRUSH_MOST_FT as f32 / 3.0 + 1e-4, "light scrapes never add up to a wreck");
    }
}
