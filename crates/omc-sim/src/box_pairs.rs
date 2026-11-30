//! Port of OpenMTM2's `src/worker/box-pairs.js`: the box against box pairs of a step (MTM2_PHYSICS.md 14.21), found
//! through a grid instead of tried all against all.
//!
//! The step tries every moving box against each later moving box, then against every still box; `collide_boxes`
//! returns at once for a pair whose bounding spheres do not overlap. `for_each_box_pair` hands over only the pairs
//! whose spheres' squares overlap on x and z, in the order the full loops would: the same calls that do anything, in
//! the same order, so the same result.

use std::collections::HashMap;

const CELL_FT: f64 = 64.0;

/// A box as the grid sees it: its centre's x and z and its radius.
#[derive(Debug, Clone, Copy)]
pub struct PairBox {
    pub x: f64,
    pub z: f64,
    pub radius: f64,
}

/// Scratch kept from step to step.
#[derive(Debug, Default)]
pub struct BoxPairScratch {
    grid: HashMap<i64, Vec<(u8, usize)>>,
    huge: Vec<(u8, usize)>,
    seen: Vec<u32>,
    stamp: u32,
    movers: Vec<usize>,
    stills: Vec<usize>,
}

fn span(b: &PairBox) -> (f64, f64, f64, f64) {
    let r = b.radius;
    (((b.x - r) / CELL_FT).floor(), ((b.x + r) / CELL_FT).floor(), ((b.z - r) / CELL_FT).floor(), ((b.z + r) / CELL_FT).floor())
}

fn too_big(x0: f64, x1: f64, z0: f64, z1: f64) -> bool {
    x1 - x0 > 64.0 || z1 - z0 > 64.0 || !(x0 + x1 + z0 + z1).is_finite()
}

/// Calls `f(i, j, still)`: moving box i with moving box j (j > i, `still` false), then moving box i with each still
/// box j (`still` true), for the pairs that can meet, in the full loops' order.
pub fn for_each_box_pair(moving: &[PairBox], still: &[PairBox], scratch: &mut BoxPairScratch, mut f: impl FnMut(usize, usize, bool)) {
    if moving.is_empty() {
        return;
    }
    let s = scratch;
    if s.grid.len() > 4096 {
        s.grid.clear();
    }
    for v in s.grid.values_mut() {
        v.clear();
    }
    s.huge.clear();
    let entries = moving.len() + still.len();
    if s.seen.len() < entries {
        s.seen.resize(entries, 0);
    }
    let add = |grid: &mut HashMap<i64, Vec<(u8, usize)>>, huge: &mut Vec<(u8, usize)>, b: &PairBox, tag: u8, index: usize| {
        let (x0, x1, z0, z1) = span(b);
        // A box over more than 64 cells a side (4,096 ft) is tried against every mover, as before.
        if too_big(x0, x1, z0, z1) {
            huge.push((tag, index));
            return;
        }
        let (x0, x1, z0, z1) = (x0 as i64, x1 as i64, z0 as i64, z1 as i64);
        for x in x0..=x1 {
            for z in z0..=z1 {
                grid.entry(x * 1048576 + z).or_default().push((tag, index));
            }
        }
    };
    for (i, b) in moving.iter().enumerate() {
        add(&mut s.grid, &mut s.huge, b, 0, i);
    }
    for (i, b) in still.iter().enumerate() {
        add(&mut s.grid, &mut s.huge, b, 1, i);
    }
    let slot = |tag: u8, index: usize| if tag == 0 { index } else { moving.len() + index };
    for i in 0..moving.len() {
        let (x0, x1, z0, z1) = span(&moving[i]);
        s.stamp = s.stamp.wrapping_add(1);
        if s.stamp == 0 {
            s.seen.iter_mut().for_each(|v| *v = 0);
            s.stamp = 1;
        }
        let stamp = s.stamp;
        s.movers.clear();
        s.stills.clear();
        let (seen, movers, stills) = (&mut s.seen, &mut s.movers, &mut s.stills);
        let mut take = |(tag, index): (u8, usize)| {
            let k = slot(tag, index);
            if seen[k] == stamp {
                return;
            }
            seen[k] = stamp;
            if tag == 0 {
                if index > i {
                    movers.push(index);
                }
            } else {
                stills.push(index);
            }
        };
        for &e in &s.huge {
            take(e);
        }
        if too_big(x0, x1, z0, z1) {
            // A huge mover: every box, as the full loops.
            for j in i + 1..moving.len() {
                f(i, j, false);
            }
            for j in 0..still.len() {
                f(i, j, true);
            }
            continue;
        }
        let (x0, x1, z0, z1) = (x0 as i64, x1 as i64, z0 as i64, z1 as i64);
        for x in x0..=x1 {
            for z in z0..=z1 {
                if let Some(list) = s.grid.get(&(x * 1048576 + z)) {
                    for &e in list {
                        take(e);
                    }
                }
            }
        }
        movers.sort_unstable();
        stills.sort_unstable();
        for &j in movers.iter() {
            f(i, j, false);
        }
        for &j in stills.iter() {
            f(i, j, true);
        }
    }
}
