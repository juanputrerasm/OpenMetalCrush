//! Whether a truck's name tag is hidden: the ground or a fixed object stands between the camera and the truck.
//! OpenMetalCrush's own (OpenMTM2's name-tags.js shows every tag through the world, docs/OPENMTM2_BUGS.md). Tested on
//! the CPU against the terrain and the track's collision boxes, so no picture is read back from the GPU.

use std::collections::HashMap;

use omc_assets::sim_data::TrackSim;

/// The grid the boxes are filed in, ft a cell: a sight line looks only at the boxes of the cells it crosses.
const CELL_FT: f64 = 256.0;

/// The fixed boxes and the cells they stand in.
#[derive(Debug, Clone, Default)]
pub struct SightBoxes {
    boxes: Vec<SightBox>,
    cells: HashMap<(i32, i32), Vec<u32>>,
}

impl SightBoxes {
    fn new(boxes: Vec<SightBox>) -> SightBoxes {
        let mut cells: HashMap<(i32, i32), Vec<u32>> = HashMap::new();
        for (i, b) in boxes.iter().enumerate() {
            let cell = |v: f64| (v / CELL_FT).floor() as i32;
            for cx in cell(b.pos[0] - b.reach)..=cell(b.pos[0] + b.reach) {
                for cz in cell(b.pos[2] - b.reach)..=cell(b.pos[2] + b.reach) {
                    cells.entry((cx, cz)).or_default().push(i as u32);
                }
            }
        }
        SightBoxes { boxes, cells }
    }

    /// Whether a box cuts the segment from `a` to `b`, looking at the cells along it.
    fn cut(&self, a: [f64; 3], b: [f64; 3]) -> bool {
        if self.boxes.is_empty() {
            return false;
        }
        let len = ((b[0] - a[0]).powi(2) + (b[2] - a[2]).powi(2)).sqrt();
        // Half a cell a step, each step's cell and its neighbours: no cell the line crosses is missed.
        let n = (len / (CELL_FT / 2.0)).ceil().max(1.0) as usize;
        let mut seen: Vec<u32> = Vec::new();
        let mut cells: Vec<(i32, i32)> = Vec::new();
        for i in 0..=n {
            let s = i as f64 / n as f64;
            let (x, z) = (((a[0] + (b[0] - a[0]) * s) / CELL_FT).floor() as i32, ((a[2] + (b[2] - a[2]) * s) / CELL_FT).floor() as i32);
            for c in [(x, z), (x - 1, z), (x + 1, z), (x, z - 1), (x, z + 1)] {
                if !cells.contains(&c) {
                    cells.push(c);
                }
            }
        }
        for c in cells {
            for &k in self.cells.get(&c).map(Vec::as_slice).unwrap_or(&[]) {
                if seen.contains(&k) {
                    continue;
                }
                seen.push(k);
                if self.boxes[k as usize].cuts(a, b) {
                    return true;
                }
            }
        }
        false
    }
}

/// A fixed object's box: its place, its turn (game axes, row major: world = m * local + pos) and its extent.
#[derive(Debug, Clone, Copy)]
pub struct SightBox {
    pos: [f64; 3],
    m: [f64; 9],
    min: [f64; 3],
    max: [f64; 3],
    /// The radius of a sphere round `pos` holding the box, for a quick miss.
    reach: f64,
}

/// How far into a box the line must pass before it counts, ft: a tag at a wall's edge stays.
const BOX_INSET_FT: f64 = 0.5;
/// How far under the ground the line must pass, ft: the ground a truck stands on does not hide it.
const GROUND_SLACK_FT: f64 = 1.5;

/// The boxes that never move (no mass, no path): buildings, walls, rocks. Crushable cars and loose objects move,
/// so their boxes as the SIT places them say nothing about where they are now.
pub fn sight_boxes(sim: &TrackSim) -> SightBoxes {
    let boxes = sim
        .boxes
        .iter()
        .filter(|b| b.mass == 0.0 && b.bvel.is_none())
        .filter_map(|b| {
            let (min, max) = match (b.bounds, b.size_ft) {
                (Some(r), _) => (r.min, r.max),
                (None, Some(s)) => ([-s[0] / 2.0, -s[1] / 2.0, -s[2] / 2.0], [s[0] / 2.0, s[1] / 2.0, s[2] / 2.0]),
                (None, None) => return None,
            };
            let min = [min[0] + BOX_INSET_FT, min[1] + BOX_INSET_FT, min[2] + BOX_INSET_FT];
            let max = [max[0] - BOX_INSET_FT, max[1] - BOX_INSET_FT, max[2] - BOX_INSET_FT];
            if (0..3).any(|k| max[k] <= min[k]) {
                return None;
            }
            let mut m = [0.0; 9];
            openphotex_sim::mtm2::euler_to_matrix(b.theta, b.phi, b.psi, &mut m);
            let reach = (0..3).map(|k| min[k].abs().max(max[k].abs()).powi(2)).sum::<f64>().sqrt();
            Some(SightBox { pos: b.position_ft, m, min, max, reach })
        })
        .collect();
    SightBoxes::new(boxes)
}

impl SightBox {
    fn local(&self, p: [f64; 3]) -> [f64; 3] {
        let d = [p[0] - self.pos[0], p[1] - self.pos[1], p[2] - self.pos[2]];
        let m = &self.m;
        [m[0] * d[0] + m[3] * d[1] + m[6] * d[2], m[1] * d[0] + m[4] * d[1] + m[7] * d[2], m[2] * d[0] + m[5] * d[1] + m[8] * d[2]]
    }

    fn holds(&self, l: [f64; 3]) -> bool {
        (0..3).all(|k| l[k] >= self.min[k] && l[k] <= self.max[k])
    }

    /// Whether the segment from `a` to `b` passes through the box. A box holding either end does not count (a truck
    /// under a roof, a camera inside a hall).
    fn cuts(&self, a: [f64; 3], b: [f64; 3]) -> bool {
        // The sphere round the box against the segment first.
        let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let ac = [self.pos[0] - a[0], self.pos[1] - a[1], self.pos[2] - a[2]];
        let len2 = ab[0] * ab[0] + ab[1] * ab[1] + ab[2] * ab[2];
        let t = if len2 > 0.0 { ((ac[0] * ab[0] + ac[1] * ab[1] + ac[2] * ab[2]) / len2).clamp(0.0, 1.0) } else { 0.0 };
        let q = [a[0] + ab[0] * t - self.pos[0], a[1] + ab[1] * t - self.pos[1], a[2] + ab[2] * t - self.pos[2]];
        if q[0] * q[0] + q[1] * q[1] + q[2] * q[2] > self.reach * self.reach {
            return false;
        }
        let (la, lb) = (self.local(a), self.local(b));
        if self.holds(la) || self.holds(lb) {
            return false;
        }
        // The slabs.
        let (mut t0, mut t1) = (0.0f64, 1.0f64);
        for k in 0..3 {
            let d = lb[k] - la[k];
            if d.abs() < 1e-12 {
                if la[k] < self.min[k] || la[k] > self.max[k] {
                    return false;
                }
                continue;
            }
            let (mut u, mut v) = ((self.min[k] - la[k]) / d, (self.max[k] - la[k]) / d);
            if u > v {
                std::mem::swap(&mut u, &mut v);
            }
            t0 = t0.max(u);
            t1 = t1.min(v);
            if t0 > t1 {
                return false;
            }
        }
        true
    }
}

/// Whether the line from `from` to `to` (game feet) is cut by the ground (`height` at game x, z, a world `world_ft`
/// a side that repeats) or by a box.
pub fn line_blocked(from: [f64; 3], to: [f64; 3], height: &dyn Fn(f64, f64) -> f64, world_ft: f64, boxes: &SightBoxes) -> bool {
    let d = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    if len < 1.0 {
        return false;
    }
    let wrap = |v: f64| ((v % world_ft) + world_ft) % world_ft;
    // Every 4 ft up close, no more than 256 samples far away; the last few feet (the truck's own ground) skipped.
    let n = (len / 4.0).ceil().clamp(2.0, 256.0) as usize;
    let end = 1.0 - (6.0 / len).min(0.5);
    for i in 1..n {
        let s = i as f64 / n as f64;
        if s > end {
            break;
        }
        let p = [from[0] + d[0] * s, from[1] + d[1] * s, from[2] + d[2] * s];
        if p[1] < height(wrap(p[0]), wrap(p[2])) - GROUND_SLACK_FT {
            return true;
        }
    }
    // The boxes stand at their place in the world; the line is moved to the copy of the world they are in.
    let shift = [from[0] - wrap(from[0]), 0.0, from[2] - wrap(from[2])];
    let (a, b) = ([from[0] - shift[0], from[1], from[2] - shift[2]], [to[0] - shift[0], to[1], to[2] - shift[2]]);
    boxes.cut(a, b)
}

/// Whether a truck at `pos` is out of sight from `eye`: neither its body (`body_up_ft` over its place) nor its tag
/// (`tag_up_ft`) can be seen.
pub fn truck_hidden(eye: [f64; 3], pos: [f64; 3], body_up_ft: f64, tag_up_ft: f64, height: &dyn Fn(f64, f64) -> f64, world_ft: f64, boxes: &SightBoxes) -> bool {
    let at = |up: f64| [pos[0], pos[1] + up, pos[2]];
    line_blocked(eye, at(body_up_ft), height, world_ft, boxes) && line_blocked(eye, at(tag_up_ft), height, world_ft, boxes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cube(pos: [f64; 3], half: f64) -> SightBox {
        SightBox { pos, m: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0], min: [-half; 3], max: [half; 3], reach: half * 3f64.sqrt() }
    }

    #[test]
    fn a_hill_between_hides_the_truck() {
        let hill = |x: f64, _z: f64| if (400.0..600.0).contains(&x) { 100.0 } else { 0.0 };
        assert!(truck_hidden([100.0, 10.0, 100.0], [900.0, 0.0, 100.0], 3.0, 9.0, &hill, 8192.0, &SightBoxes::default()));
        let flat = |_: f64, _: f64| 0.0;
        assert!(!truck_hidden([100.0, 10.0, 100.0], [900.0, 0.0, 100.0], 3.0, 9.0, &flat, 8192.0, &SightBoxes::default()));
    }

    #[test]
    fn a_building_between_hides_the_truck_and_one_beside_does_not() {
        let flat = |_: f64, _: f64| 0.0;
        let wall = [cube([500.0, 20.0, 100.0], 30.0)];
        assert!(truck_hidden([100.0, 10.0, 100.0], [900.0, 0.0, 100.0], 3.0, 9.0, &flat, 8192.0, &SightBoxes::new(wall.to_vec())));
        let aside = [cube([500.0, 20.0, 300.0], 30.0)];
        assert!(!truck_hidden([100.0, 10.0, 100.0], [900.0, 0.0, 100.0], 3.0, 9.0, &flat, 8192.0, &SightBoxes::new(aside.to_vec())));
    }

    #[test]
    fn a_box_round_the_truck_does_not_hide_it() {
        let flat = |_: f64, _: f64| 0.0;
        let shed = [cube([900.0, 0.0, 100.0], 40.0)];
        assert!(!truck_hidden([100.0, 10.0, 100.0], [900.0, 0.0, 100.0], 3.0, 9.0, &flat, 8192.0, &SightBoxes::new(shed.to_vec())));
    }

    #[test]
    fn the_ground_the_truck_stands_on_does_not_hide_it() {
        let slope = |x: f64, _z: f64| x * 0.1;
        assert!(!truck_hidden([100.0, 40.0, 100.0], [900.0, 90.0, 100.0], 3.0, 9.0, &slope, 8192.0, &SightBoxes::default()));
    }
}
