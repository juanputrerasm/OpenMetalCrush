//! Port of OpenMTM2's `src/game/rumble-ai.js`: Rumble (summit) driving for computer trucks (an addition: the game's
//! CPU trucks only follow the course).
//!
//! Each truck drives to the scoring zone, holds near its centre, pushes rivals that sit in the zone with it, comes
//! back when it is knocked off, and backs out when it is stuck. Raised zones are found through a flow field built
//! once per race (`build_rumble_field`): a grid around the zone whose steps a truck can climb, plus jumps off rising
//! ground, searched back from the zone's cells. `rumble_controls` writes the truck's pedals, steering and gear in
//! place of the autopilot, once per step. `drive_to_point` is shared with the racers' recovery
//! (racer_recovery.rs).

use crate::cpu_pace::wrap_pi;
use openphotex_sim::mtm2::{gear, hypot2, max, min, ControlState, Mtm2TruckState, SimBox};

const STEER_LOCK: f64 = 0.45;
const STEER_GAIN: f64 = 1.4;
const STEER_RATE: f64 = 6.66;
const SPEED_GAIN: f64 = 0.12;
/// Top approach speed in ft/s, and how quickly a truck slows as it nears the zone.
const APPROACH_SPEED: f64 = 75.0;
const APPROACH_SLOPE: f64 = 0.55;
/// A climb: the way a few cells on rising more than this (ft) is driven at no less than this speed (ft/s).
pub const CLIMB_RISE_FT: f64 = 3.0;
pub const CLIMB_SPEED: f64 = 45.0;
/// The last few feet up into the zone, ft/s.
pub const FINISH_SPEED: f64 = 25.0;
/// Holding spots (see the JS).
pub const HOLD_DEPTH_FT: f64 = 4.0;
pub const HOLD_FLAT_FT: f64 = 3.0;
pub const HOLD_REACH_FT: f64 = 10.0;
pub const HOLD_APPROACH: f64 = 15.0;
pub const HOLD_EDGE_FT: f64 = 20.0;
pub const HOLD_MIN: usize = 4;
const HOLD_SPEED: f64 = 8.0;
const CENTRE_SHARE: f64 = 0.35;
const BACK_RANGE_FT: f64 = 45.0;
const BACK_SPEED: f64 = 12.0;
const NO_BACK_S: f64 = 3.0;
const PUSH_RANGE: f64 = 70.0;
const PUSH_SPEED: f64 = 30.0;
const STUCK_SPEED: f64 = 3.0;
const STUCK_S: f64 = 1.5;
const REVERSE_S: f64 = 1.4;
const ORBIT_RANGE_FT: f64 = 40.0;
const ORBIT_ERR: f64 = 1.0;
const ORBIT_SPEED: f64 = 15.0;
const ORBIT_S: f64 = 1.5;
const HEADWAY_FT: f64 = 12.0;
const HEADWAY_S: f64 = 5.0;
const BACK_OFF_S: f64 = 2.5;
pub const AROUND_S: f64 = 2.4;
pub const AROUND_FT: f64 = 60.0;
pub const AROUND_TURN: f64 = 1.1;
pub const AROUND_AGAIN_S: f64 = 8.0;

const CELL_FT: f64 = 16.0;
const FIELD_EXTENT_FT: f64 = 1024.0;
const CLIMB_FT: f64 = 9.0;
/// The tallest step up onto (or along) a ground box's top, ft.
pub const BOX_STEP_FT: f64 = 3.0;
const JUMP_RISE_FT: f64 = 18.0;
const JUMP_CELLS: i64 = 4;
const JUMP_COST: f64 = 80.0;
const LOOK_CELLS: usize = 3;
const LAUNCH_LOOK_CELLS: usize = 10;
const LAUNCH_SPEED: f64 = 75.0;
const RUNUP_FT: [f64; 3] = [140.0, 110.0, 80.0];
const RUNUP_ALIGN: f64 = 0.3;
const RUNUP_SPEED: f64 = 45.0;
const RUNUP_TIMEOUT_S: f64 = 12.0;
const DIRS: [[i64; 2]; 8] = [[1, 0], [-1, 0], [0, 1], [0, -1], [1, 1], [1, -1], [-1, 1], [-1, -1]];

fn clamp(v: f64, lo: f64, hi: f64) -> f64 {
    max(lo, min(hi, v))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriveMode {
    Drive,
    Reverse,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Around {
    pub until: f64,
    pub heading: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Runup {
    pub stage: [f64; 3],
    pub from: [f64; 3],
    pub dir: [f64; 2],
    pub charging: bool,
    pub time: f64,
}

/// A truck's rumble memory; `aggression` 0..1 sets how readily it pushes rivals.
#[derive(Debug, Clone, PartialEq)]
pub struct RumbleDriver {
    pub mode: DriveMode,
    pub timer: f64,
    pub stuck: f64,
    pub aggression: f64,
    pub reverse_steer: f64,
    pub best: f64,
    pub since: f64,
    pub runup: Option<Runup>,
    pub backing: bool,
    pub side: f64,
    pub around: Option<Around>,
    pub last_stuck: f64,
    pub clock: f64,
    pub no_back_until: f64,
    pub orbit: f64,
}

pub fn create_rumble_driver(aggression: f64) -> RumbleDriver {
    RumbleDriver {
        mode: DriveMode::Drive,
        timer: 0.0,
        stuck: 0.0,
        aggression,
        reverse_steer: STEER_LOCK,
        best: f64::INFINITY,
        since: 0.0,
        runup: None,
        backing: false,
        side: 0.0,
        around: None,
        last_stuck: f64::NEG_INFINITY,
        clock: 0.0,
        no_back_until: 0.0,
        orbit: 0.0,
    }
}

/// The drivable heights at a point (`layersAt`): the ground, and the top of a ground box raised clear of it as a
/// second layer; `box_top` flags which are a ground box's top.
#[derive(Debug, Clone, Copy)]
pub struct Layers {
    pub lo: f64,
    pub hi: Option<f64>,
    pub box_top: Option<[bool; 2]>,
}

/// A search's result: each node's path length, next node and whether that step is a jump.
#[derive(Debug, Clone)]
pub struct Way {
    pub dist: Vec<f64>,
    pub next: Vec<i32>,
    pub jump: Vec<u8>,
    pub goal: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct Hold {
    pub k: usize,
    pub pos: [f64; 3],
    pub rough: f64,
}

/// The flow field to a zone.
#[derive(Debug, Clone)]
pub struct RumbleField {
    pub n: usize,
    pub cell: f64,
    pub count: usize,
    pub x0: f64,
    pub z0: f64,
    pub h: Vec<f32>,
    pub node_box: Vec<u8>,
    pub way: Way,
    pub holds: Vec<Hold>,
    pub hold: Option<Way>,
}

/// The flow field to a zone `{ pos, half }`.
pub fn build_rumble_field(zone: &SimBox, layers_at: impl Fn(f64, f64) -> Layers) -> RumbleField {
    let (extent, cell) = (FIELD_EXTENT_FT, CELL_FT);
    let n = ((extent * 2.0) / cell).floor() as usize + 1;
    let (x0, z0) = (zone.pos[0] - extent, zone.pos[2] - extent);
    let count = n * n;
    let m = n * 2 - 1;
    let mut fine = [vec![0f32; m * m], vec![f32::NAN; m * m]];
    let mut fine_box = [vec![0u8; m * m], vec![0u8; m * m]];
    for r in 0..m {
        for c in 0..m {
            let l = layers_at(x0 + (c as f64 * cell) / 2.0, z0 + (r as f64 * cell) / 2.0);
            fine[0][r * m + c] = l.lo as f32;
            if let Some(hi) = l.hi {
                fine[1][r * m + c] = hi as f32;
            }
            if let Some(b) = l.box_top {
                fine_box[0][r * m + c] = b[0] as u8;
                fine_box[1][r * m + c] = b[1] as u8;
            }
        }
    }
    // Walls grow by half a truck's width (one fine step), so a path keeps clear of them.
    for l in 0..2 {
        let raw = fine[l].clone();
        let raw_box = fine_box[l].clone();
        for r in 0..m {
            for c in 0..m {
                let mut top = raw[r * m + c];
                let mut bx = raw_box[r * m + c];
                if top.is_nan() {
                    continue;
                }
                for dr in -1i64..=1 {
                    for dc in -1i64..=1 {
                        let (rr, cc) = (r as i64 + dr, c as i64 + dc);
                        if rr < 0 || cc < 0 || rr >= m as i64 || cc >= m as i64 {
                            continue;
                        }
                        let v = raw[rr as usize * m + cc as usize];
                        if v > top {
                            top = v;
                            bx = raw_box[rr as usize * m + cc as usize];
                        }
                    }
                }
                fine[l][r * m + c] = top;
                fine_box[l][r * m + c] = bx;
            }
        }
    }
    let mut h = vec![0f32; count * 2];
    let mut node_box = vec![0u8; count * 2];
    for r in 0..n {
        for c in 0..n {
            h[r * n + c] = fine[0][r * 2 * m + c * 2];
            h[count + r * n + c] = fine[1][r * 2 * m + c * 2];
            node_box[r * n + c] = fine_box[0][r * 2 * m + c * 2];
            node_box[count + r * n + c] = fine_box[1][r * 2 * m + c * 2];
        }
    }
    let hf = |k: usize| h[k] as f64;
    // The height halfway between two nodes, on the layer nearest the pair's mean, and whether it is a box's top.
    let mid_height = |c: usize, r: usize, dc: i64, dr: i64, ya: f64, yb: f64| -> (f64, u8) {
        let k = ((r as i64 * 2 + dr) as usize) * m + (c as i64 * 2 + dc) as usize;
        let (lo, hi, y) = (fine[0][k] as f64, fine[1][k] as f64, (ya + yb) / 2.0);
        let low = hi.is_nan() || (lo - y).abs() < (hi - y).abs();
        (if low { lo } else { hi }, fine_box[if low { 0 } else { 1 }][k])
    };
    let nodes = |i: usize| -> ([usize; 2], usize) { if h[count + i].is_nan() { ([i, 0], 1) } else { ([i, count + i], 2) } };
    let mut goal = vec![0u8; count * 2];
    let in_xz = |i: usize| {
        (x0 + (i % n) as f64 * cell - zone.pos[0]).abs() < zone.half[0]
            && (z0 + (i / n) as f64 * cell - zone.pos[2]).abs() < zone.half[2]
    };
    let mut goals = 0;
    for i in 0..count {
        if !in_xz(i) {
            continue;
        }
        let (ks, nk) = nodes(i);
        for &k in &ks[..nk] {
            if (hf(k) + 4.0 - zone.pos[1]).abs() < zone.half[1] {
                goal[k] = 1;
                goals += 1;
            }
        }
    }
    if goals == 0 {
        for i in 0..count {
            if in_xz(i) {
                let (ks, nk) = nodes(i);
                for &k in &ks[..nk] {
                    goal[k] = 1;
                }
            }
        }
    }
    // Edges into each node, for the search back from the zone: (from, cost, jump).
    let mut into: Vec<Vec<(usize, f64, u8)>> = vec![Vec::new(); count * 2];
    let at = |c: i64, r: i64| -> Option<usize> {
        if c >= 0 && r >= 0 && c < n as i64 && r < n as i64 { Some(r as usize * n + c as usize) } else { None }
    };
    for r in 0..n {
        for c in 0..n {
            let (as_, na) = nodes(r * n + c);
            for &a in &as_[..na] {
                for [dc, dr] in DIRS {
                    let len = hypot2(dc as f64, dr as f64);
                    let Some(b) = at(c as i64 + dc, r as i64 + dr) else { continue };
                    let (bs, nb) = nodes(b);
                    for &bb in &bs[..nb] {
                        let (mid, mid_box) = mid_height(c, r, dc, dr, hf(a), hf(bb));
                        let half = if node_box[a] != 0 || mid_box != 0 || node_box[bb] != 0 { BOX_STEP_FT } else { (CLIMB_FT * len) / 2.0 };
                        if mid - hf(a) <= half && hf(bb) - mid <= half {
                            into[bb].push((a, len * cell, 0));
                        }
                    }
                    // A jump: off ground rising toward it, onto ground up to JUMP_RISE_FT higher a few cells on.
                    let (Some(p), Some(p2)) = (at(c as i64 - dc, r as i64 - dr), at(c as i64 - dc * 2, r as i64 - dr * 2)) else { continue };
                    let rising = |from: usize, to: usize| {
                        let (fs, nf) = nodes(from);
                        let (ts, nt) = nodes(to);
                        fs[..nf].iter().any(|&x| ts[..nt].iter().any(|&y| hf(y) - hf(x) >= 2.0 && hf(y) - hf(x) <= CLIMB_FT * len * 1.5))
                    };
                    if !rising(p, r * n + c) || !rising(p2, p) {
                        continue;
                    }
                    for k in 2..=JUMP_CELLS {
                        let Some(t) = at(c as i64 + dc * k, r as i64 + dr * k) else { break };
                        let (ts, nt) = nodes(t);
                        for &tt in &ts[..nt] {
                            let rise = hf(tt) - hf(a);
                            if rise <= JUMP_RISE_FT && rise > -JUMP_RISE_FT {
                                into[tt].push((a, len * k as f64 * cell + JUMP_COST, 1));
                            }
                        }
                    }
                }
            }
        }
    }

    let way = search_back(count * 2, &into, &goal);
    // The zone's nodes a truck can reach: entered from outside it, or from another reached by a drivable step.
    let mut reached = vec![0u8; count * 2];
    let mut out: std::collections::HashMap<usize, Vec<usize>> = std::collections::HashMap::new();
    let mut queue = Vec::new();
    for b in 0..count * 2 {
        if goal[b] == 0 {
            continue;
        }
        for &(a, _, _) in &into[b] {
            if goal[a] == 0 && way.dist[a] < f64::INFINITY && reached[b] == 0 {
                reached[b] = 1;
                queue.push(b);
            }
            if goal[a] != 0 {
                out.entry(a).or_default().push(b);
            }
        }
    }
    while let Some(q) = queue.pop() {
        if let Some(list) = out.get(&q) {
            for &b in list {
                if reached[b] == 0 {
                    reached[b] = 1;
                    queue.push(b);
                }
            }
        }
    }
    // The holding spots, with how rough the ground round each is.
    let floor = zone.pos[1] - zone.half[1];
    let mut holds = Vec::new();
    for k in 0..count * 2 {
        if goal[k] == 0 || reached[k] == 0 || hf(k) + 4.0 < floor + HOLD_DEPTH_FT {
            continue;
        }
        let ci = k % count;
        let (c, r) = (ci % n, ci / n);
        let edge = min(
            zone.half[0] - (x0 + c as f64 * cell - zone.pos[0]).abs(),
            zone.half[2] - (z0 + r as f64 * cell - zone.pos[2]).abs(),
        );
        if edge <= min(HOLD_EDGE_FT, max(zone.half[0], zone.half[2]) - cell) {
            continue;
        }
        let mut rough: f64 = 0.0;
        for [dc, dr] in DIRS {
            let Some(b) = at(c as i64 + dc, r as i64 + dr) else {
                rough = f64::INFINITY;
                break;
            };
            let (bs, nb) = nodes(b);
            let least = bs[..nb].iter().map(|&x| (hf(x) - hf(k)).abs()).fold(f64::INFINITY, min);
            rough = max(rough, least);
        }
        holds.push(Hold { k, pos: [x0 + c as f64 * cell, hf(k), z0 + r as f64 * cell], rough });
    }
    // The way to the flattest holding spots (then the rougher ones), as the way to the zone is found.
    let mut hold_set = vec![0u8; count * 2];
    for most in [HOLD_FLAT_FT, HOLD_FLAT_FT * 2.0] {
        for hold in &holds {
            if hold.rough <= most {
                hold_set[hold.k] = 1;
            }
        }
        if hold_set.iter().any(|&x| x != 0) {
            break;
        }
    }
    let hold = if hold_set.iter().filter(|&&x| x != 0).count() >= HOLD_MIN {
        let w = search_back(count * 2, &into, &hold_set);
        Some(Way { goal: hold_set, ..w })
    } else {
        None
    };
    RumbleField { n, cell, count, x0, z0, h, node_box, way: Way { goal, ..way }, holds, hold }
}

/// The shortest way from every node to the nearest of `sources`, along the edges `into`.
fn search_back(size: usize, into: &[Vec<(usize, f64, u8)>], sources: &[u8]) -> Way {
    let mut dist = vec![f64::INFINITY; size];
    let mut next = vec![-1i32; size];
    let mut jump = vec![0u8; size];
    // The JS's binary heap, kept as written: the order of equal keys decides the paths.
    let mut heap: Vec<(f64, usize)> = Vec::new();
    fn push(heap: &mut Vec<(f64, usize)>, d: f64, i: usize) {
        heap.push((d, i));
        let mut k = heap.len() - 1;
        while k > 0 {
            let up = (k - 1) >> 1;
            if heap[up].0 <= heap[k].0 {
                break;
            }
            heap.swap(up, k);
            k = up;
        }
    }
    fn pop(heap: &mut Vec<(f64, usize)>) -> (f64, usize) {
        let top = heap[0];
        let last = heap.pop().expect("a heap entry");
        if !heap.is_empty() {
            heap[0] = last;
            let mut k = 0;
            loop {
                let (l, rr) = (k * 2 + 1, k * 2 + 2);
                let mut m = k;
                if l < heap.len() && heap[l].0 < heap[m].0 {
                    m = l;
                }
                if rr < heap.len() && heap[rr].0 < heap[m].0 {
                    m = rr;
                }
                if m == k {
                    break;
                }
                heap.swap(m, k);
                k = m;
            }
        }
        top
    }
    for i in 0..size {
        if sources[i] != 0 {
            dist[i] = 0.0;
            push(&mut heap, 0.0, i);
        }
    }
    while !heap.is_empty() {
        let (d, b) = pop(&mut heap);
        if d > dist[b] {
            continue;
        }
        for &(a, cost, j) in &into[b] {
            let nd = d + cost;
            if nd < dist[a] {
                dist[a] = nd;
                next[a] = b as i32;
                jump[a] = j;
                push(&mut heap, nd, a);
            }
        }
    }
    Way { dist, next, jump, goal: Vec::new() }
}

/// The node a truck at `y` stands on in cell i: the upper layer when it is up there.
fn node_at(field: &RumbleField, i: usize, y: f64) -> usize {
    let up = field.h[field.count + i];
    if !up.is_nan() && y > up as f64 - 6.0 { field.count + i } else { i }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Launch {
    pub from: [f64; 3],
    pub to: [f64; 3],
    pub cells: usize,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Guide {
    pub point: [f64; 3],
    pub dist: f64,
    pub launch: Option<Launch>,
    pub rise: f64,
}

/// Where the field leads from a position (along `way`, the zone's or the holding spots'): a point a few cells on, the
/// path length left, and whether a jump is coming up. None off the field or where no path reaches the zone.
pub fn field_guide(field: &RumbleField, pos: &[f64; 3], way: &Way) -> Option<Guide> {
    let (n, cell, x0, z0) = (field.n as i64, field.cell, field.x0, field.z0);
    let (dist, next, jump, goal) = (&way.dist, &way.next, &way.jump, &way.goal);
    let c = openphotex_sim::mtm2::js_round((pos[0] - x0) / cell) as i64;
    let r = openphotex_sim::mtm2::js_round((pos[2] - z0) / cell) as i64;
    let mut i: Option<usize> = None;
    let mut best = f64::INFINITY;
    const AROUND: [[i64; 2]; 9] = [[0, 0], [1, 0], [-1, 0], [0, 1], [0, -1], [1, 1], [1, -1], [-1, 1], [-1, -1]];
    for level in [true, false] {
        for &[dc, dr] in &AROUND {
            let (cc, rr) = (c + dc, r + dr);
            if cc < 0 || rr < 0 || cc >= n || rr >= n {
                continue;
            }
            if !level && (dc != 0 || dr != 0) {
                continue;
            }
            let k = node_at(field, (rr * n + cc) as usize, pos[1]);
            // On its level: within 10 ft, or a step under a hub when the neighbour is a box's top.
            let reach = if (dc != 0 || dr != 0) && field.node_box[k] != 0 { BOX_STEP_FT + 1.0 } else { 10.0 };
            if level && (field.h[k] as f64 + 4.0 - pos[1]).abs() > reach {
                continue;
            }
            let d = dist[k] + if dc != 0 || dr != 0 { cell } else { 0.0 };
            if d < best {
                best = d;
                i = Some(k);
            }
        }
        if i.is_some() {
            break;
        }
    }
    let i = i?;
    if best == f64::INFINITY {
        return None;
    }
    let here = field.h[i] as f64;
    let mut at = i;
    let mut launch = None;
    let mut point: Option<usize> = None;
    let mut step = 0;
    while step < LAUNCH_LOOK_CELLS && goal[at] == 0 && next[at] >= 0 {
        if jump[at] != 0 && launch.is_none() {
            launch = Some(Launch { from: node_pos(field, at), to: node_pos(field, next[at] as usize), cells: step });
        }
        at = next[at] as usize;
        if (step + 1 == LOOK_CELLS || jump[at] != 0 || goal[at] != 0) && point.is_none() {
            point = Some(at);
        }
        step += 1;
    }
    let to = node_pos(field, point.unwrap_or(at));
    Some(Guide { point: to, dist: dist[i], launch, rise: to[1] - here })
}

/// A node's position: its cell's corner and its layer's height.
fn node_pos(field: &RumbleField, k: usize) -> [f64; 3] {
    let c = k % field.count;
    [field.x0 + (c % field.n) as f64 * field.cell, field.h[k] as f64, field.z0 + (c / field.n) as f64 * field.cell]
}

/// Whether a position is inside a box, with a margin on x and z as a share of its size.
fn within(b: &SimBox, pos: &[f64; 3], share: f64) -> bool {
    (pos[0] - b.pos[0]).abs() < b.half[0] * share
        && (pos[2] - b.pos[2]).abs() < b.half[2] * share
        && (pos[1] - b.pos[1]).abs() < b.half[1]
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Target {
    pub point: [f64; 3],
    pub speed: f64,
    pub push: bool,
    pub left: f64,
    pub launch: Option<Launch>,
}

/// Where a truck heads and how fast it wants to go there: the zone's centre, or a rival inside the zone when this
/// truck is in it too and is minded to push.
pub fn rumble_target(pos: &[f64; 3], zone: &SimBox, rivals: &[[f64; 3]], aggression: f64, field: Option<&RumbleField>) -> Target {
    let in_zone = within(zone, pos, 1.0);
    let plain = |point: [f64; 3], speed: f64, left: f64| Target { point, speed, push: false, left, launch: None };
    if in_zone && aggression > 0.0 {
        let mut best: Option<[f64; 3]> = None;
        let mut best_d = PUSH_RANGE * aggression + 20.0;
        for r in rivals {
            if !within(zone, r, 1.0) {
                continue;
            }
            let d = hypot2(r[0] - pos[0], r[2] - pos[2]);
            if d < best_d {
                best = Some(*r);
                best_d = d;
            }
        }
        if let Some(b) = best {
            return Target { point: b, speed: PUSH_SPEED, push: true, left: 0.0, launch: None };
        }
    }
    let d = hypot2(zone.pos[0] - pos[0], zone.pos[2] - pos[2]);
    // A level with holding spots: the way to the nearest, stopped on it; up to one it is driven, not crept.
    let to_hold = |left: f64| -> Option<Target> {
        let f = field?;
        let g = field_guide(f, pos, f.hold.as_ref()?)?;
        if g.dist < HOLD_REACH_FT && in_zone {
            return Some(plain(g.point, 0.0, 0.0));
        }
        let up = g.point[1] + 4.0 > pos[1] || g.rise > CLIMB_RISE_FT;
        Some(plain(g.point, if up { FINISH_SPEED } else { min(HOLD_APPROACH, 4.0 + g.dist * 0.3) }, left))
    };
    let hold = field.is_some_and(|f| f.hold.is_some());
    if in_zone && hold {
        if let Some(t) = to_hold(0.0) {
            return t;
        }
    }
    if within(zone, pos, CENTRE_SHARE) {
        return plain(zone.pos, 0.0, 0.0);
    }
    if in_zone {
        return plain(zone.pos, HOLD_SPEED, 0.0);
    }
    let guide = field.and_then(|f| field_guide(f, pos, &f.way));
    if let (Some(g), Some(f)) = (guide, field) {
        if g.dist < f.cell * 1.5 {
            let below = pos[1] < zone.pos[1] - zone.half[1] + 2.0;
            let held = if hold { to_hold(d) } else { None };
            return held.unwrap_or_else(|| {
                plain(zone.pos, if below { FINISH_SPEED } else { min(APPROACH_SPEED, HOLD_SPEED + d * APPROACH_SLOPE) }, d)
            });
        }
        let mut speed = min(APPROACH_SPEED, HOLD_SPEED + g.dist * APPROACH_SLOPE);
        // Up a ramp the truck keeps its momentum: slowing on it for the zone stalls it.
        if g.rise > CLIMB_RISE_FT {
            speed = max(speed, CLIMB_SPEED);
        }
        return Target {
            point: g.point,
            speed: if g.launch.is_some() { max(speed, LAUNCH_SPEED) } else { speed },
            push: false,
            left: g.dist,
            launch: g.launch,
        };
    }
    plain(zone.pos, min(APPROACH_SPEED, HOLD_SPEED + d * APPROACH_SLOPE), d)
}

/// One step of rumble driving: `zone` the scoring box, `rivals` the other trucks' positions.
pub fn rumble_controls(
    s: &mut Mtm2TruckState, driver: &mut RumbleDriver, zone: &SimBox, rivals: &[[f64; 3]], dt: f64, field: Option<&RumbleField>,
) {
    let Target { mut point, mut speed, mut left, launch, .. } = rumble_target(&s.pos, zone, rivals, driver.aggression, field);
    if driver.mode == DriveMode::Drive && driver.runup.is_none() {
        if let (Some(l), Some(f)) = (launch, field) {
            driver.runup = plan_runup(s, &l, f);
        }
    }
    if let (Some(mut run), DriveMode::Drive) = (driver.runup, driver.mode) {
        run.time += dt;
        let to_stage = hypot2(run.stage[0] - s.pos[0], run.stage[2] - s.pos[2]);
        if !run.charging && to_stage < 35.0 {
            run.charging = true;
        }
        // Past the take-off, or taking too long: back to the field.
        let along = (s.pos[0] - run.from[0]) * run.dir[0] + (s.pos[2] - run.from[2]) * run.dir[1];
        if along > 30.0 || run.time > RUNUP_TIMEOUT_S {
            driver.runup = None;
        } else {
            driver.runup = Some(run);
            if run.charging {
                point = [run.from[0] + run.dir[0] * 200.0, 0.0, run.from[2] + run.dir[1] * 200.0];
                speed = LAUNCH_SPEED;
            } else {
                point = run.stage;
                speed = min(RUNUP_SPEED, 8.0 + to_stage * 0.5);
            }
            left = driver.best;
        }
    }
    drive_to_point(s, driver, &point, speed, left, dt, DriveOptions::default());
}

/// `drive_to_point`'s options: `back: false` never backs up to a target, `turn_floor` the least share of the speed
/// kept in a sharp turn, `orbit_break` backs out of circling a target, `detour` goes round what stopped the truck.
#[derive(Debug, Clone, Copy)]
pub struct DriveOptions {
    pub back: bool,
    pub turn_floor: f64,
    pub orbit_break: bool,
    pub detour: bool,
}

impl Default for DriveOptions {
    fn default() -> Self {
        DriveOptions { back: true, turn_floor: 0.35, orbit_break: false, detour: false }
    }
}

fn pedals(c: &mut ControlState, speed: f64, forward: f64, u: f64) {
    if speed == 0.0 && forward.abs() < 4.0 {
        c.throttle = 0.0;
        c.brake_front = 1.0;
        c.brake_rear = 1.0;
    } else if u >= 0.0 {
        c.throttle = min(1.0, u);
        c.brake_front = 0.0;
        c.brake_rear = 0.0;
    } else {
        c.throttle = 0.0;
        let b = min(1.0, -u);
        c.brake_front = b;
        c.brake_rear = b;
    }
}

/// The pedals, steering and gear toward `point` at up to `speed` ft/s (0 stops there), with the driver's backing up
/// to a near target behind and its backing out when pinned. `left` is the path left to the goal for the headway
/// watch; 0 turns that watch off.
pub fn drive_to_point(
    s: &mut Mtm2TruckState, driver: &mut RumbleDriver, point: &[f64; 3], mut speed: f64, left: f64, dt: f64,
    opts: DriveOptions,
) {
    let forward = s.bvel[2];
    driver.clock += dt;
    let aimed = (point[0] - s.pos[0]).atan2(point[2] - s.pos[2]);
    let c = &mut s.controls;

    if driver.mode == DriveMode::Reverse {
        driver.timer -= dt;
        c.gear = gear::REVERSE;
        c.throttle = 0.8;
        c.brake_front = 0.0;
        c.brake_rear = 0.0;
        steer_to(c, driver.reverse_steer, dt);
        if driver.timer <= 0.0 {
            driver.mode = DriveMode::Drive;
            driver.stuck = 0.0;
            c.gear = gear::FIRST;
            c.throttle = 0.0;
            if opts.detour {
                driver.around = Some(Around { until: driver.clock + AROUND_S, heading: aimed + driver.side * AROUND_TURN });
            }
        }
        return;
    }
    // Going round: a point off to the chosen side stands in for the target for a while.
    if driver.around.is_some_and(|a| driver.clock >= a.until) {
        driver.around = None;
    }
    let mut point = *point;
    if let Some(a) = driver.around {
        point = [s.pos[0] + a.heading.sin() * AROUND_FT, point[1], s.pos[2] + a.heading.cos() * AROUND_FT];
        speed = max(speed, 25.0);
    }
    let (dx, dz) = (point[0] - s.pos[0], point[2] - s.pos[2]);
    let err = wrap_pi(dx.atan2(dz) - s.euler[2]);

    // A close target behind: back up to it rather than circle.
    let near = hypot2(dx, dz);
    driver.backing = opts.back
        && near < BACK_RANGE_FT
        && err.abs() > (if driver.backing { 1.3 } else { 1.9 })
        && driver.clock >= driver.no_back_until;
    if driver.backing {
        // Backing into something: give it up for a while and come round forward instead.
        driver.stuck = if speed > 0.0 && forward.abs() < STUCK_SPEED { driver.stuck + dt } else { max(0.0, driver.stuck - dt) };
        if driver.stuck > STUCK_S {
            driver.stuck = 0.0;
            driver.backing = false;
            driver.no_back_until = driver.clock + NO_BACK_S;
            c.gear = gear::FIRST;
            return;
        }
        let back = wrap_pi(err - std::f64::consts::PI);
        c.gear = gear::REVERSE;
        steer_to(c, clamp(-back * STEER_GAIN, -STEER_LOCK, STEER_LOCK), dt);
        let u = (min(speed, BACK_SPEED) * max(0.35, back.cos()) + forward) * SPEED_GAIN;
        pedals(c, speed, forward, u);
        return;
    }
    if c.gear == gear::REVERSE {
        c.gear = gear::FIRST;
    }
    // Slow for a sharp turn so the truck comes round instead of circling.
    let want = speed * max(opts.turn_floor, err.cos());
    steer_to(c, clamp(err * STEER_GAIN, -STEER_LOCK, STEER_LOCK), dt);
    let u = (want - forward) * SPEED_GAIN;
    pedals(c, speed, forward, u);

    if opts.orbit_break {
        let circling = near < ORBIT_RANGE_FT && err.abs() > ORBIT_ERR && forward.abs() < ORBIT_SPEED && speed > 0.0;
        driver.orbit = if circling { driver.orbit + dt } else { 0.0 };
        if driver.orbit > ORBIT_S {
            driver.orbit = 0.0;
            driver.mode = DriveMode::Reverse;
            driver.timer = REVERSE_S;
            driver.reverse_steer = if err >= 0.0 { -STEER_LOCK } else { STEER_LOCK };
            return;
        }
    }

    // Pinned against something: back out, turning the other way.
    if c.throttle > 0.5 && forward.abs() < STUCK_SPEED {
        driver.stuck += dt;
    } else {
        driver.stuck = max(0.0, driver.stuck - dt);
    }
    // No headway toward the zone for a while: back off for a run-up.
    driver.since += dt;
    if left < driver.best - HEADWAY_FT || left == 0.0 {
        driver.best = left;
        driver.since = 0.0;
    }
    let no_headway = driver.since > HEADWAY_S;
    if driver.stuck > STUCK_S || no_headway {
        driver.mode = DriveMode::Reverse;
        driver.timer = if no_headway { BACK_OFF_S } else { REVERSE_S };
        // Going round: the side the target lies on first, the other side when stopped again soon after.
        let again = driver.clock - driver.last_stuck < AROUND_AGAIN_S && driver.side != 0.0;
        driver.side = if again { -driver.side } else if err >= 0.0 { 1.0 } else { -1.0 };
        driver.last_stuck = driver.clock;
        driver.around = None;
        // Backing up with the wheel turned away from the side to go round swings the nose toward it.
        driver.reverse_steer = if opts.detour {
            -driver.side * STEER_LOCK
        } else if err >= 0.0 {
            -STEER_LOCK
        } else {
            STEER_LOCK
        };
        driver.best = f64::INFINITY;
        driver.since = 0.0;
    }
}

/// A run-up for a jump coming up, unless the truck is already lined up and fast.
fn plan_runup(s: &Mtm2TruckState, launch: &Launch, field: &RumbleField) -> Option<Runup> {
    let (jx, jz) = (launch.to[0] - launch.from[0], launch.to[2] - launch.from[2]);
    let jl = {
        let l = hypot2(jx, jz);
        if l == 0.0 || l.is_nan() { 1.0 } else { l }
    };
    let dir = [jx / jl, jz / jl];
    let heading = dir[0].atan2(dir[1]);
    let aligned = wrap_pi(heading - s.euler[2]).abs() < RUNUP_ALIGN;
    if aligned && s.bvel[2] > LAUNCH_SPEED * 0.6 {
        return None;
    }
    let n = field.n as i64;
    for back in RUNUP_FT {
        let mut stage = [launch.from[0] - dir[0] * back, 0.0, launch.from[2] - dir[1] * back];
        let g = field_guide(field, &[stage[0], launch.from[1] + 50.0, stage[2]], &field.way);
        // The stage must lie on open ground no higher than the take-off.
        let c = openphotex_sim::mtm2::js_round((stage[0] - field.x0) / field.cell) as i64;
        let r = openphotex_sim::mtm2::js_round((stage[2] - field.z0) / field.cell) as i64;
        if c < 0 || r < 0 || c >= n || r >= n {
            continue;
        }
        let hs = field.h[(r * n + c) as usize] as f64;
        if g.is_none() || hs > launch.from[1] + 2.0 || launch.from[1] - hs > 30.0 {
            continue;
        }
        // The straight line back to the take-off must be drivable: no wall in between.
        let mut clear = true;
        let mut d = field.cell;
        while d < back && clear {
            let cc = openphotex_sim::mtm2::js_round((launch.from[0] - dir[0] * d - field.x0) / field.cell) as i64;
            let rr = openphotex_sim::mtm2::js_round((launch.from[2] - dir[1] * d - field.z0) / field.cell) as i64;
            let hh = field.h.get((rr * n + cc) as usize).map_or(f64::NAN, |&v| v as f64);
            if hh > launch.from[1] + 2.0 || launch.from[1] - hh > 30.0 {
                clear = false;
            }
            d += field.cell;
        }
        if !clear {
            continue;
        }
        stage[1] = hs;
        return Some(Runup { stage, from: launch.from, dir, charging: false, time: 0.0 });
    }
    None
}

fn steer_to(c: &mut ControlState, cmd: f64, dt: f64) {
    c.steer += (cmd - c.steer) * min(1.0, STEER_RATE * dt);
    c.steer = clamp(c.steer, -STEER_LOCK, STEER_LOCK);
    c.rear_steer = -c.steer * 0.33;
}
