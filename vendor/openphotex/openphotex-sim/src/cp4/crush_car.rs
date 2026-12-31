//! Port of `src/sim/cp4/crush-car.ts`: vehicles that crush by their model's own record (Community Patch 4 beta 0.56; the
//! MCRU record, docs/BIN.md; OpenMTM2 docs/CP4_056_FEATURES.md 5.1). Read from the executable; its author published no
//! source code.
//!
//! A vehicle box (SIT type 5) whose model has the record is no solid box: it is a top-crush car made from the one model.
//! Its cab is the model's whole box, its body the same footprint up to a little under the record's height, and the
//! contacts are the top-crush car's own (`mtm2::collide::top_crush`). Two rules are added: tires standing in the roof
//! bring it down to them each tick (`seat_on_crush_car`), and the sides of cars parked against each other are not met,
//! so a truck drives along a row of them without catching on the gaps (`join_crush_cars`).

use crate::mtm2::collide::r#box::ModelBounds;
use crate::mtm2::collide::top_crush::{CrushPart, SimTopCrush, ROOF_GAP};
use crate::mtm2::math::{euler_matrix, max, min, to_body_v, to_world_v};
use crate::mtm2::truck::params::Mtm2TruckParams;
use crate::mtm2::truck::state::Mtm2TruckState;

type V3 = [f64; 3];

/// The SIT box type of a vehicle.
pub const VEHICLE_BOX: i32 = 5;

/// How a car's parts come from its model: the least share of the height the body has, and its least height, ft.
const BODY_SHARE: f64 = 0.1;
const BODY_LEAST: f64 = 0.1;
/// Tires in a roof: how deep one may stay, the share of the rest the roof falls a tick, and how deep is no longer "in
/// it", ft.
const SEAT_LEFT: f64 = 0.2;
const SEAT_SHARE: f64 = 0.8;
const SEAT_DEEPEST: f64 = 4.0;
/// A tire whose centre is this far under the roof, ft, is beside the car and not on it.
const BESIDE: f64 = 1.0;
/// Beside a joined car: how far under the body's stop a tire's bottom still counts, and how far over it the roof goes, ft.
const JOINED_UNDER: f64 = 2.5;
const JOINED_OVER: f64 = 1.0;
/// A truck farther off than twice the car's radius and this, ft along x and z together, is not looked at.
const SEAT_REACH: f64 = 60.0;
/// Two cars side by side: how unlike they may be turned (rad), and the gap between their faces, ft.
const ALIKE: f64 = 0.05;
const GAP_LEAST: f64 = -2.0;
const GAP_MOST: f64 = 4.0;
/// How much of a car's side a box may leave uncovered at each end, ft.
const BOX_SLACK: f64 = 0.5;

fn wrapped(d: f64, world_ft: f64) -> f64 {
    d - (d / world_ft + 0.5).floor() * world_ft
}
fn apart(a: &V3, b: &V3, world_ft: f64) -> V3 {
    [wrapped(a[0] - b[0], world_ft), a[1] - b[1], wrapped(a[2] - b[2], world_ft)]
}

/// A crush car from its box (`position_ft` and its theta, phi, psi), its model's `bounds` and its record's height
/// (`sink_ft`, model feet).
pub fn create_crush_car(position_ft: &V3, angles: [f64; 3], bounds: &ModelBounds, sink_ft: f64, world_ft: f64) -> SimTopCrush {
    let (lo, hi) = (&bounds.min, &bounds.max);
    let (w, h, l) = (hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]);
    let level = min(hi[1], max(lo[1] + BODY_SHARE * h, sink_ft));
    let body_h = max(BODY_LEAST, level - lo[1] - ROOF_GAP);
    let matrix = euler_matrix(angles[0], angles[1], angles[2]);
    let wrap = |v: f64| if v < 0.0 { v + world_ft } else { v };
    let at = |y: f64| -> V3 {
        let d = to_world_v(&matrix, &[(lo[0] + hi[0]) / 2.0, y, (lo[2] + hi[2]) / 2.0]);
        [wrap(position_ft[0] + d[0]), position_ft[1] + d[1], wrap(position_ft[2] + d[2])]
    };
    SimTopCrush {
        pos: at(lo[1] + body_h / 2.0),
        pos2: at(lo[1] + h / 2.0),
        matrix,
        body: CrushPart { a: w / 2.0, b: l / 2.0, bottom: -body_h / 2.0, top: body_h / 2.0, height: body_h },
        cab: CrushPart { a: w / 2.0, b: l / 2.0, bottom: -h / 2.0, top: h / 2.0, height: h },
        mass: 0.0,
        bvel: [0.0; 3],
        rates: [0.0; 3],
        radius: (w * w + h * h + l * l).sqrt(),
        crush: 0.0,
        joined: 0,
    }
}

/// A solid vehicle box a crush car may stand against: its place, its turn and its half extents along its x, y and z.
#[derive(Debug, Clone, Copy)]
pub struct CrushNeighbour {
    pub pos: V3,
    pub matrix: [f64; 9],
    pub half: V3,
}

/// Each side's face number (top_crush.rs), the axis it faces along, that axis' sign and the axis along the side.
const SIDES: [(u8, usize, f64, usize); 4] = [(0, 0, -1.0, 2), (1, 0, 1.0, 2), (4, 2, 1.0, 0), (5, 2, -1.0, 0)];

/// Whether two boxes are turned alike: neither their up axes nor their forward ones more than 0.05 rad apart.
fn alike(a: &[f64; 9], b: &[f64; 9]) -> bool {
    [1, 2].iter().all(|&c| a[c] * b[c] + a[c + 3] * b[c + 3] + a[c + 6] * b[c + 6] >= ALIKE.cos())
}

/// Sets each car's `joined` sides: those with another crush car beside them (over at least half the side, within -2 to
/// 4 ft, standing at about the same height), or a solid vehicle `boxes` covering the whole of them. The cars never move,
/// so once is enough.
pub fn join_crush_cars(cars: &mut [SimTopCrush], boxes: &[CrushNeighbour], world_ft: f64) {
    for i in 0..cars.len() {
        let car = &cars[i];
        let mut joined = 0;
        let half = [car.body.a, car.body.height / 2.0, car.body.b];
        for (j, other) in cars.iter().enumerate() {
            if j == i || !alike(&car.matrix, &other.matrix) {
                continue;
            }
            let bottoms = other.pos[1] - other.body.height / 2.0 - (car.pos[1] - half[1]);
            if bottoms.abs() > min(car.cab.height, other.cab.height) / 2.0 {
                continue;
            }
            let at = to_body_v(&car.matrix, &apart(&other.pos, &car.pos, world_ft));
            let size = [other.body.a, 0.0, other.body.b];
            for &(face, axis, sign, along) in &SIDES {
                let gap = at[axis] * sign - size[axis] - half[axis];
                if at[axis] * sign <= 0.0 || !(GAP_LEAST..=GAP_MOST).contains(&gap) {
                    continue;
                }
                let shared = min(half[along], at[along] + size[along]) - max(-half[along], at[along] - size[along]);
                if shared >= half[along] {
                    joined |= 1 << face;
                }
            }
        }
        for b in boxes.iter().filter(|b| alike(&car.matrix, &b.matrix)) {
            let at = to_body_v(&car.matrix, &apart(&b.pos, &car.pos, world_ft));
            let covers = |k: usize| at[k] - b.half[k] <= -half[k] + BOX_SLACK && at[k] + b.half[k] >= half[k] - BOX_SLACK;
            if !covers(1) {
                continue;
            }
            for &(face, axis, sign, along) in &SIDES {
                let (near, far) = (at[axis] * sign - b.half[axis], at[axis] * sign + b.half[axis]);
                if covers(along) && near <= half[axis] + GAP_MOST && far > half[axis] {
                    joined |= 1 << face;
                }
            }
        }
        cars[i].joined = joined;
    }
}

/// Once a tick, before the contacts: the roof comes down to the tires in it, four fifths of what is over 0.2 ft, and
/// never under its stop. Beside a joined car a tire that comes over from the neighbour holds the roof to a foot over its
/// bottom, so it is not met as a wall. Returns whether the roof moved.
pub fn seat_on_crush_car<'a>(
    car: &mut SimTopCrush, trucks: impl IntoIterator<Item = (&'a Mtm2TruckState, &'a Mtm2TruckParams)>, world_ft: f64,
) -> bool {
    let m = car.matrix;
    let roof = car.cab.top;
    let stop = to_body_v(&m, &apart(&car.pos, &car.pos2, world_ft))[1] + car.body.top + ROOF_GAP;
    let (mut deepest, mut held) = (0.0, roof);
    for (state, params) in trucks {
        let off = apart(&state.pos, &car.pos2, world_ft);
        if !(off[0].abs() + off[2].abs() < 2.0 * car.radius + SEAT_REACH) {
            continue;
        }
        let down = to_world_v(&state.matrix, &[0.0, -params.tire_radius_ft, 0.0]);
        for tire in &state.tires {
            let h = to_world_v(&state.matrix, &tire.hub);
            let d = [off[0] + h[0], off[1] + h[1], off[2] + h[2]];
            let at = to_body_v(&m, &d);
            if at[0].abs() > car.cab.a || at[2].abs() > car.cab.b {
                continue;
            }
            let bottom = to_body_v(&m, &[d[0] + down[0], d[1] + down[1], d[2] + down[2]])[1];
            if at[1] >= roof - BESIDE {
                let depth = roof - bottom;
                if depth > deepest && depth < SEAT_DEEPEST {
                    deepest = depth;
                }
            } else if car.joined != 0 && bottom > stop - JOINED_UNDER {
                held = min(held, bottom + JOINED_OVER);
            }
        }
    }
    let seated = if deepest > SEAT_LEFT { roof - (deepest - SEAT_LEFT) * SEAT_SHARE } else { roof };
    let top = max(stop, min(seated, held));
    if !(top < roof) {
        return false;
    }
    car.cab.top = top;
    car.crush = 1.0 - (top - car.cab.bottom) / car.cab.height;
    true
}
