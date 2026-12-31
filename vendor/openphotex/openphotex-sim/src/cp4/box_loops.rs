//! Port of `src/sim/cp4/box-loops.ts`: loops built of boxes (Community Patch 4 beta 0.56's `[Collision] boxLoops`, on
//! unless asked; OpenMTM2 docs/CP4_056_FEATURES.md 5.3, read from the hotfix 2 executable, 0x140918850 and 0x1406c9350;
//! its author published no source code). Flat still boxes with no model that stand edge to edge, each turned a little from
//! the last, are found when the level loads; a chain of them that has both a floor and a roof is a loop, and the side of
//! each box that faces into it is marked (`SimBox::loop_sides`). A tire on a marked side presses with its whole load along
//! it, as on a surface model's loop, and does not bottom out (mtm2/collide/truck_box.rs); a camera's line of sight is
//! stopped by a marked box (`loop_plates_hit`).

use crate::mtm2::collide::r#box::SimBox;
use crate::mtm2::math::{cross, dot, hypot3};
use crate::mtm2::world::wrap::wrap_delta;

type V3 = [f64; 3];

/// A box's marked sides: `normal` its thin axis in the world, `sides` 1 for the side it points out of, 2 for the other,
/// 3 both.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LoopSides {
    pub normal: V3,
    pub sides: u8,
}

/// A plate is at least this many times wider and longer than thick.
const PLATE_RATIO: f64 = 3.0;
/// The cosines of the least and the most two joined plates turn from each other: 35 and 1 degrees.
const JOIN_COS_MIN: f64 = 0.81915;
const JOIN_COS_MAX: f64 = 0.99985;
/// How far apart two plates still touch, each grown by this, feet.
const TOUCH_FT: f64 = 0.5;
/// A loop has a side facing down this much, and one facing up this much.
const ROOF_Y: f64 = -0.9;
const FLOOR_Y: f64 = 0.5;
/// How near a face is to a marked side to be it.
const SAME_FACE: f64 = 0.9;

struct Plate {
    at: usize,
    pos: V3,
    half: V3,
    axes: [V3; 3],
    normal: V3,
    reach: f64,
}

fn plate_of(at: usize, b: &SimBox) -> Option<Plate> {
    // Gates, billboards, movers and fog are no plates.
    if b.mass != 0.0 || b.shape.is_some() || b.ground || matches!(b.box_type, 6 | 7 | 8 | 10 | 12 | 13 | 14) {
        return None;
    }
    let (h, m) = (b.half, &b.matrix);
    let thin = if h[0] <= h[1] && h[0] <= h[2] { 0 } else if h[1] <= h[2] { 1 } else { 2 };
    if (0..3).any(|k| k != thin && !(h[k] >= PLATE_RATIO * h[thin])) {
        return None;
    }
    let axes = [0, 1, 2].map(|k| [m[k], m[3 + k], m[6 + k]]);
    Some(Plate { at, pos: b.pos, half: h, axes, normal: axes[thin], reach: hypot3(h[0], h[1], h[2]) + 1.0 })
}

/// Whether two plates, each grown by TOUCH_FT, overlap (separating axes). `d`: from the first's centre to the second's.
fn touching(a: &Plate, b: &Plate, d: &V3) -> bool {
    let apart = |n: &V3| {
        let mut r = 0.0;
        for k in 0..3 {
            r += (a.half[k] + TOUCH_FT) * dot(&a.axes[k], n).abs() + (b.half[k] + TOUCH_FT) * dot(&b.axes[k], n).abs();
        }
        dot(d, n).abs() > r
    };
    if a.axes.iter().chain(&b.axes).any(apart) {
        return false;
    }
    for p in &a.axes {
        for q in &b.axes {
            let n = cross(p, q);
            let l = hypot3(n[0], n[1], n[2]);
            if l >= 1e-3 && apart(&[n[0] / l, n[1] / l, n[2] / l]) {
                return false;
            }
        }
    }
    true
}

fn root(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}

/// Marks the loops among the boxes of `boxes` that `eligible` lets in: the level's with no model that nothing moves (those
/// with a mass, a shape or a type of their own are passed over). Returns the places of the marked boxes, in order.
pub fn mark_box_loops(boxes: &mut [SimBox], eligible: impl Fn(usize) -> bool) -> Vec<usize> {
    let mut plates: Vec<Plate> = boxes.iter().enumerate().filter(|(i, _)| eligible(*i)).filter_map(|(i, b)| plate_of(i, b)).collect();
    plates.sort_by(|a, b| a.pos[0].total_cmp(&b.pos[0]));
    // Two sides a plate: 2 i is the one its normal points out of, 2 i + 1 the other.
    let mut parent: Vec<usize> = (0..plates.len() * 2).collect();
    let widest = plates.iter().fold(0.0_f64, |w, p| w.max(p.reach));
    for (i, a) in plates.iter().enumerate() {
        for (j, b) in plates.iter().enumerate().skip(i + 1) {
            let reach = a.reach + b.reach;
            let d = [b.pos[0] - a.pos[0], b.pos[1] - a.pos[1], b.pos[2] - a.pos[2]];
            if d[0] > a.reach + widest {
                break;
            }
            if !(dot(&d, &d) <= reach * reach) {
                continue;
            }
            let c = dot(&a.normal, &b.normal);
            if !(c.abs() >= JOIN_COS_MIN && c.abs() <= JOIN_COS_MAX) {
                continue;
            }
            // The next plate stands on the inner side of this one, and this one on the inner side of the next.
            let (ahead, behind) = (dot(&a.normal, &d), dot(&b.normal, &d) >= 0.0);
            if (c > 0.0) != (behind != (ahead > 0.0)) || !touching(a, b, &d) {
                continue;
            }
            let p = root(&mut parent, 2 * i + usize::from(ahead <= 0.0));
            let q = root(&mut parent, 2 * j + usize::from(behind));
            parent[q] = p;
        }
    }
    let mut span = vec![(f64::INFINITY, f64::NEG_INFINITY); parent.len()];
    for s in 0..parent.len() {
        let g = root(&mut parent, s);
        let y = plates[s >> 1].normal[1] * if s & 1 == 1 { -1.0 } else { 1.0 };
        span[g] = (span[g].0.min(y), span[g].1.max(y));
    }
    let mut marked = Vec::new();
    for s in 0..parent.len() {
        let (low, high) = span[root(&mut parent, s)];
        if !(low <= ROOF_Y && high >= FLOOR_Y) {
            continue;
        }
        let p = &plates[s >> 1];
        let b = &mut boxes[p.at];
        let sides = b.loop_sides.map_or(0, |l| l.sides) | if s & 1 == 1 { 2 } else { 1 };
        b.loop_sides = Some(LoopSides { normal: p.normal, sides });
        marked.push(p.at);
    }
    marked.sort_unstable();
    marked.dedup();
    marked
}

/// Whether the box's face with this outward normal (world) is a marked side of a loop.
pub fn on_loop_side(b: &SimBox, normal: &V3) -> bool {
    b.loop_sides.is_some_and(|l| {
        let c = dot(&l.normal, normal);
        (c > SAME_FACE && l.sides & 1 != 0) || (c < -SAME_FACE && l.sides & 2 != 0)
    })
}

/// The first marked box on the way from `from` to `to` (0x1409191e0): the share of the way where the line enters it, or
/// None. A line that starts inside one is not stopped by it.
pub fn loop_plates_hit(plates: &[SimBox], from: &V3, to: &V3, world_ft: f64) -> Option<f64> {
    let d = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
    let mut best: Option<f64> = None;
    for b in plates {
        let m = &b.matrix;
        let o = [wrap_delta(from[0] - b.pos[0], world_ft), from[1] - b.pos[1], wrap_delta(from[2] - b.pos[2], world_ft)];
        let (mut enter, mut leave) = (0.0_f64, 1.0_f64);
        for k in 0..3 {
            if enter > leave {
                break;
            }
            let p = m[k] * o[0] + m[3 + k] * o[1] + m[6 + k] * o[2];
            let v = m[k] * d[0] + m[3 + k] * d[1] + m[6 + k] * d[2];
            let h = b.half[k];
            if v == 0.0 {
                if p.abs() > h {
                    leave = -1.0;
                }
                continue;
            }
            let (t1, t2) = ((-h - p) / v, (h - p) / v);
            enter = enter.max(t1.min(t2));
            leave = leave.min(t1.max(t2));
        }
        if enter <= leave && enter > 0.0 && best.map_or(true, |x| enter < x) {
            best = Some(enter);
        }
    }
    best
}
