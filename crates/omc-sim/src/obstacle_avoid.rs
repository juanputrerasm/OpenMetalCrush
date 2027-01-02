//! Port of OpenMTM2's `src/game/obstacle-avoid.js`: a computer racer looking ahead for what it would hit (an addition,
//! not the game's): the level's solid objects and the ground boxes that stand up out of the ground like walls.
//!
//! Each step the truck looks down its way of travel for `look_s` seconds (at least `min_look_ft`, at most
//! `max_look_ft`) through a corridor as wide as itself plus `margin_ft`. The nearest thing in that corridor turns the
//! wheel away from it, the more the nearer and the more squarely it stands in the way; one squarely in the way and
//! close eases the throttle too. A ground box the course itself runs over is part of the way, not in it.

use openphotex_sim::mtm2::{hypot2, max, min, to_int32, Mtm2TruckState, SimBox};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Avoid {
    /// How far ahead the truck looks: its speed for this long, within these bounds (feet).
    pub look_s: f64,
    pub min_look_ft: f64,
    pub max_look_ft: f64,
    /// Half the truck's width and the room it keeps beside a thing, feet.
    pub half_width_ft: f64,
    pub margin_ft: f64,
    /// The most the wheel is turned away, of the 0.45 lock.
    pub steer: f64,
    /// Squarely in the way within this share of the look: ease the throttle to this share.
    pub close_share: f64,
    pub ease: f64,
    /// A ground box is a wall when its top stands this far over the truck's wheels and its underside is below the cab.
    pub wall_ft: f64,
    pub overhead_ft: f64,
    /// The truck's origin stands about this far over its wheels' contact, feet.
    pub ride_ft: f64,
    /// Ground box cells, feet, and the samples along the look.
    pub cell_ft: f64,
    pub sample_ft: f64,
}

impl Default for Avoid {
    fn default() -> Self {
        AVOID
    }
}

pub const AVOID: Avoid = Avoid {
    look_s: 1.6,
    min_look_ft: 45.0,
    max_look_ft: 220.0,
    half_width_ft: 6.0,
    margin_ft: 5.0,
    steer: 0.3,
    close_share: 0.45,
    ease: 0.6,
    wall_ft: 4.0,
    overhead_ft: 8.0,
    ride_ft: 5.0,
    cell_ft: 32.0,
    sample_ft: 16.0,
};

/// An obstacle: a circle on the ground, world feet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Circle {
    pub pos: [f64; 3],
    pub radius: f64,
}

fn clamp(v: f64, lo: f64, hi: f64) -> f64 {
    max(lo, min(hi, v))
}

/// A level's ground box layers as the look reads them: `step_ft` feet a unit over `base_ft`, `cells` a side.
pub struct GroundBoxLayers<'a> {
    pub ra0: &'a [u16],
    pub ra1: &'a [u16],
    pub step_ft: f64,
    pub base_ft: f64,
    pub cells: usize,
}

/// The ground boxes standing up near `pos` as obstacles, onto `out`: a circle for each 32 ft cell along the look from
/// `pos` toward `heading` whose top is a wall to a truck at `pos[1]`. `on_course(x, z)` says a point lies on the
/// course's own way. `seen` is scratch (cleared here).
pub fn ground_box_walls(
    pos: &[f64; 3], heading: f64, look_ft: f64, layers: &GroundBoxLayers<'_>, on_course: impl Fn(f64, f64) -> bool,
    seen: &mut Vec<usize>, out: &mut Vec<Circle>,
) {
    let t = &AVOID;
    seen.clear();
    let feet = pos[1] - t.ride_ft;
    let (sin, cos) = (heading.sin(), heading.cos());
    let side = t.half_width_ft + t.margin_ft;
    let mask = (layers.cells - 1) as i32;
    let mut d = t.sample_ft;
    while d <= look_ft {
        for off in [-side, 0.0, side] {
            let (x, z) = (pos[0] + sin * d + cos * off, pos[2] + cos * d - sin * off);
            let col = (to_int32(x * 256.0) >> 13) & mask;
            let row = (to_int32(z * 256.0) >> 13) & mask;
            let i = row as usize * layers.cells + col as usize;
            if seen.contains(&i) {
                continue;
            }
            seen.push(i);
            let lo = layers.base_ft + layers.ra0[i] as f64 * layers.step_ft;
            let hi = layers.base_ft + layers.ra1[i] as f64 * layers.step_ft;
            if lo == hi || !(hi > feet + t.wall_ft) || !(lo < pos[1] + t.overhead_ft) {
                continue;
            }
            // The cell's centre in the copy of the world the truck is in.
            let cx = (x / t.cell_ft).floor() * t.cell_ft + t.cell_ft / 2.0;
            let cz = (z / t.cell_ft).floor() * t.cell_ft + t.cell_ft / 2.0;
            if on_course(cx, cz) {
                continue;
            }
            out.push(Circle { pos: [cx, hi, cz], radius: t.cell_ft * 0.6 });
        }
        d += t.sample_ft;
    }
}

/// The way to steer clear for a truck among `obstacles`: (steer, ease), `steer` the wheel to add (positive right),
/// `ease` the share of the throttle to keep. `aim`, a point down the course, picks the side when a thing stands dead
/// ahead. Nothing ahead: (0, 1).
pub fn avoid_obstacles(state: &Mtm2TruckState, obstacles: &[Circle], aim: Option<&[f64; 3]>, t: &Avoid) -> (f64, f64) {
    let none = (0.0, 1.0);
    if obstacles.is_empty() {
        return none;
    }
    let (m, b) = (&state.matrix, &state.bvel);
    // The way of travel, from the world velocity; the nose when barely moving.
    let vx = m[0] * b[0] + m[1] * b[1] + m[2] * b[2];
    let vz = m[6] * b[0] + m[7] * b[1] + m[8] * b[2];
    let speed = hypot2(vx, vz);
    if b[2] < 1.0 {
        return none;
    }
    let heading = if speed > 5.0 { vx.atan2(vz) } else { state.euler[2] };
    let look = clamp(speed * t.look_s, t.min_look_ft, t.max_look_ft);
    let (sin, cos) = (heading.sin(), heading.cos());
    let mut best: Option<(f64, f64, f64)> = None;
    for o in obstacles {
        let (rx, rz) = (o.pos[0] - state.pos[0], o.pos[2] - state.pos[2]);
        let along = rx * sin + rz * cos;
        if along <= 0.0 || along > look + o.radius {
            continue;
        }
        // Positive: the thing is to the right of the way.
        let across = rx * cos - rz * sin;
        let room = o.radius + t.half_width_ft + t.margin_ft;
        if across.abs() >= room {
            continue;
        }
        if best.map_or(true, |b| along < b.0) {
            best = Some((along, across, room));
        }
    }
    let Some((along, across, room)) = best else { return none };
    let mut away = if across > 0.0 { -1.0 } else { 1.0 };
    // Dead ahead: the side the course lies on.
    if across.abs() < 1.0 {
        if let Some(aim) = aim {
            let to_aim = (aim[0] - state.pos[0]) * cos - (aim[2] - state.pos[2]) * sin;
            away = if to_aim >= 0.0 { 1.0 } else { -1.0 };
        }
    }
    let near = 1.0 - clamp(along / look, 0.0, 1.0);
    let square = 1.0 - across.abs() / room;
    let steer = away * t.steer * clamp(0.35 + 0.65 * near, 0.0, 1.0) * clamp(0.4 + 0.6 * square, 0.0, 1.0);
    let ease = if near > 1.0 - t.close_share && square > 0.5 { t.ease } else { 1.0 };
    (steer, ease)
}

/// A level box as obstacles, onto `out`: one circle for a compact box, a row of circles along a long one (a wall, a
/// fence). `offset` moves it to the copy of the world nearest the truck.
pub fn box_obstacles(b: &SimBox, out: &mut Vec<Circle>, offset: [f64; 2]) {
    let (m, h) = (&b.matrix, &b.half);
    // The box's x and z axes in the world (its matrix's columns), flattened.
    let (ax, az) = ([m[0], m[6]], [m[2], m[8]]);
    let (axis, half, short) = if h[0] >= h[2] { (ax, h[0], h[2]) } else { (az, h[2], h[0]) };
    let radius = max(short, 2.0) * 1.15;
    let (x, z) = (b.pos[0] + offset[0], b.pos[2] + offset[1]);
    if half <= radius * 1.5 {
        out.push(Circle { pos: [x, b.pos[1], z], radius: hypot2(h[0], h[2]) });
        return;
    }
    let count = min(24.0, (half / radius).ceil() + 1.0) as usize;
    for k in 0..count {
        let u = if count == 1 { 0.0 } else { -half + (2.0 * half * k as f64) / (count - 1) as f64 };
        out.push(Circle { pos: [x + axis[0] * u, b.pos[1], z + axis[1] * u], radius });
    }
}
