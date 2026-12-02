//! Port of `src/sim/mtm2/race/summit.ts`: Summit Rumble scoring (MONSTER_EXE_ANALYSIS.md 6.3, 0x41b330).
//!
//! The first checkpoint's gate is the scoring zone, the second's the summit. Each tick every truck is in state 2
//! (inside the zone box), 1 (inside the summit box only) or 0, by an axis-aligned test on its position. Leaving the
//! summit for state 0 costs 50 points, with a 2 s cooldown; every whole second in the zone earns 10 and every second
//! in state 0 costs 1.
//!
//! Community Patch 4 2.0.52.4 (CP4_ENGINE_UPDATES.md 9.3) counts the same rules in physics ticks instead of frame time
//! (`ticks`): 25 ticks a scoring second, the knock-off debounced 50 ticks, the round over at minutes x 60 x 25 ticks.
//! Each summit_tick is then one tick, whatever its dt.

use crate::mtm2::collide::r#box::SimBox;
use crate::mtm2::math::{js_round, max};

/// Points per rule, and the knock-off cooldown in seconds.
pub const SUMMIT_ZONE_POINTS: f64 = 10.0;
pub const SUMMIT_KNOCK_OFF: f64 = 50.0;
pub const SUMMIT_OFF_POINTS: f64 = 1.0;
pub const SUMMIT_COOLDOWN_S: f64 = 2.0;
/// Community Patch 4 2.0.52.4's tick clock: ticks a scoring second, and the knock-off's debounce in ticks.
pub const SUMMIT_TICKS_PER_SECOND: f64 = 25.0;
pub const SUMMIT_COOLDOWN_TICKS: f64 = 50.0;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SummitTruck {
    pub score: f64,
    /// 0 outside, 1 on the summit, 2 in the zone; and last tick's.
    pub state: u32,
    pub previous: u32,
    /// Seconds until a knock-off can cost points again.
    pub cooldown: f64,
    /// Time since the last whole second.
    pub second: f64,
}

#[derive(Debug, Clone)]
pub struct Summit {
    pub zone: SimBox,
    pub summit: SimBox,
    pub trucks: Vec<SummitTruck>,
    /// Counting in physics ticks (CP4 2.0.52.4): `cooldown` and `second` are then whole ticks.
    pub ticks: bool,
    /// Ticks scored so far (the tick clock's round length is compared with it).
    pub elapsed_ticks: f64,
    /// Calls a physics tick when a tick is stepped in substeps (CP4 online: 4 of 10 ms); 1 otherwise.
    pub calls_per_tick: f64,
    pub calls: f64,
}

/// A Summit Rumble's scoring for `count` trucks. `ticks`: the tick clock (false in the TS default); `calls_per_tick`:
/// 1 in the TS default.
pub fn create_summit(count: usize, zone: SimBox, summit: SimBox, ticks: bool, calls_per_tick: f64) -> Summit {
    Summit {
        zone,
        summit,
        ticks,
        elapsed_ticks: 0.0,
        calls_per_tick: max(1.0, js_round(calls_per_tick)),
        calls: 0.0,
        trucks: vec![SummitTruck::default(); count],
    }
}

/// Whether a position is inside a box, ignoring the box's angles.
fn inside(b: &SimBox, pos: &[f64; 3]) -> bool {
    (pos[0] - b.pos[0]).abs() < b.half[0] && (pos[2] - b.pos[2]).abs() < b.half[2] && (pos[1] - b.pos[1]).abs() < b.half[1]
}

fn state_at(summit: &Summit, pos: &[f64; 3]) -> u32 {
    if inside(&summit.zone, pos) {
        2
    } else if inside(&summit.summit, pos) {
        1
    } else {
        0
    }
}

/// One tick for every truck, given each truck's position in the same order.
pub fn summit_tick(summit: &mut Summit, positions: &[[f64; 3]], dt: f64) {
    if summit.ticks {
        summit.calls += 1.0;
        if summit.calls >= summit.calls_per_tick {
            summit.calls = 0.0;
            summit_tick_counted(summit, positions);
        }
        return;
    }
    for i in 0..summit.trucks.len() {
        let state = state_at(summit, &positions[i]);
        let t = &mut summit.trucks[i];
        t.previous = t.state;
        t.cooldown = max(0.0, t.cooldown - dt);
        t.state = state;
        if t.state == 0 && t.previous != 0 && t.cooldown == 0.0 {
            t.score -= SUMMIT_KNOCK_OFF;
            t.cooldown = SUMMIT_COOLDOWN_S;
        }
        t.second += dt;
        if t.second > 1.0 {
            t.second -= 1.0;
            if t.state == 2 {
                t.score += SUMMIT_ZONE_POINTS;
            }
            if t.state == 0 {
                t.score -= SUMMIT_OFF_POINTS;
            }
        }
    }
}

/// One physics tick of the tick clock (CP4 2.0.52.4).
fn summit_tick_counted(summit: &mut Summit, positions: &[[f64; 3]]) {
    summit.elapsed_ticks += 1.0;
    for i in 0..summit.trucks.len() {
        let state = state_at(summit, &positions[i]);
        let t = &mut summit.trucks[i];
        t.previous = t.state;
        if t.cooldown > 0.0 {
            t.cooldown -= 1.0;
        }
        t.state = state;
        if t.state == 0 && t.previous != 0 && t.cooldown == 0.0 {
            t.score -= SUMMIT_KNOCK_OFF;
            t.cooldown = SUMMIT_COOLDOWN_TICKS;
        }
        t.second += 1.0;
        if t.second >= SUMMIT_TICKS_PER_SECOND {
            t.second = 0.0;
            if t.state == 2 {
                t.score += SUMMIT_ZONE_POINTS;
            }
            if t.state == 0 {
                t.score -= SUMMIT_OFF_POINTS;
            }
        }
    }
}
