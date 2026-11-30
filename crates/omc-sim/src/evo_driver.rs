//! Port of OpenMTM2's `src/game/evo-driver.js`: 4x4 Evolution 2's computer drivers (EVO2_EXE_ANALYSIS.md 12,
//! aitruck.cpp), for "Computer trucks drive as: EVO" (Advanced). Each truck follows the track's recorded AI line at the
//! line's own speeds, with the game's look-ahead, steering, pedals, rubber band and getting unstuck.
//!
//! Where the analysis left a rule untraced the JS says so, and so does this port:
//! - the difficulty level is held at the race's skill (Rookie 1, Intermediate 2, Professional 3) instead of the game's
//!   own two-second adjustment from the trucks near the player;
//! - a level's highest and lowest rubber band factors are spread evenly over the traced ranges (1.25 to 1.4, 0.8 to
//!   0.5);
//! - a "bend" ahead is a line point turning 5 degrees or more (the look-ahead's own cap);
//! - the warp back to the line waits until no human is within `WARP_UNSEEN_FT`, standing in for the game's view test;
//! - the avoidance, passing and ramming states are not traced and not reproduced.
//!
//! Units: feet, seconds, radians; positions in the simulation's world, headings with forward (sin psi, cos psi).
//!
//! One departure: the JS's nearest-point search indexes `(index + k + n) % n`, which on a line of fewer than 20 points
//! goes negative and throws; here the index wraps (`rem_euclid`). Every line the session drives has more than five
//! points after the last five are dropped, and every stock line hundreds, where the two agree.

use openphotex_sim::mtm2::{hypot2, max, min};
use std::f64::consts::PI;

/// The figures of aitruck.cpp (`EVO_AI`).
pub mod ai {
    pub const DROP_LAST: usize = 5;
    pub const LOOK_FACTOR: f64 = 0.7;
    pub const LOOK_MIN_SHARE: f64 = 0.4;
    pub const LOOK_TURN_DEG: f64 = 5.0;
    pub const LOOK_MIN_FT: f64 = 20.0;
    pub const LOOK_EASE: f64 = 6.0;
    pub const LOOK_POINTS_AHEAD: usize = 2;
    pub const STEER_DEG: f64 = 15.0;
    pub const STEER_ANGLE: f64 = 0.45;
    pub const HANDBRAKE_FT_S: f64 = 60.0;
    pub const MIN_TARGET_FT_S: f64 = 25.0;
    pub const RAIN: f64 = 0.9;
    pub const SNOW: f64 = 0.8;
    pub const BEND_S: f64 = 2.5;
    pub const THROTTLE_DROP: f64 = 10.0;
    pub const THROTTLE_RATE: f64 = 10.0;
    pub const BRAKE_RATE: f64 = 20.0;
    pub const BRAKE_HARD: f64 = 0.75;
    pub const BRAKE_SOFT: f64 = 0.5;
    pub const HARD_OVER: f64 = 1.5;
    pub const SOFT_OVER: f64 = 1.25;
    pub const BANDS: [f64; 4] = [0.9, 1.0, 1.1, 1.2];
    pub const HIGHEST: [f64; 2] = [1.25, 1.4];
    pub const LOWEST: [f64; 2] = [0.8, 0.5];
    pub const NEAR_LENGTHS: f64 = 5.0;
    pub const AHEAD_LENGTHS: f64 = 20.0;
    pub const BEHIND_LENGTHS: f64 = 10.0;
    pub const BEHIND_BOOST: f64 = 1.1;
    pub const PAIR_LENGTHS: f64 = 2.0;
    pub const PAIR_AHEAD: f64 = 1.05;
    pub const PAIR_BEHIND: f64 = 0.95;
    pub const BAND_RATE: f64 = 0.1;
    pub const STUCK_THROTTLE: f64 = 0.9;
    pub const STUCK_FT: f64 = 7.0;
    pub const STUCK_CHECK_S: f64 = 1.0;
    pub const REVERSE_S: f64 = 4.0;
    pub const LOST_S: f64 = 10.0;
    pub const LOST_FT: f64 = 256.0;
    pub const WARP_UP_FT: f64 = 10.0;
}

/// No human within this many feet: the warp back to the line goes unseen.
pub const WARP_UNSEEN_FT: f64 = 300.0;

const DEG: f64 = PI / 180.0;

fn clamp(v: f64, lo: f64, hi: f64) -> f64 {
    max(lo, min(hi, v))
}

/// `((a + 3 pi) % 2 pi) - pi`, JavaScript's `%` (the dividend's sign).
fn wrap(a: f64) -> f64 {
    ((a + PI * 3.0) % (PI * 2.0)) - PI
}

/// The line the drivers follow: points without the last five, each with its speed and the turn there, degrees.
#[derive(Debug, Clone, PartialEq)]
pub struct EvoAiLine {
    pub points: Vec<[f64; 3]>,
    pub speeds: Vec<f64>,
    pub turn: Vec<f64>,
}

/// `evoAiLine`: the recorded line (`speeds[i]` None or not finite where it has none).
pub fn evo_ai_line(points: &[[f64; 3]], speeds: &[Option<f64>]) -> EvoAiLine {
    let n = points.len().saturating_sub(ai::DROP_LAST);
    let pts: Vec<[f64; 3]> = points[..n].to_vec();
    let mut spd: Vec<f64> = (0..n).map(|i| speeds.get(i).copied().flatten().filter(|v| v.is_finite()).unwrap_or(f64::NAN)).collect();
    // A point without a speed takes its neighbour's.
    for i in 0..n {
        if !spd[i].is_finite() {
            spd[i] = if i > 0 { spd[i - 1] } else { 60.0 };
        }
    }
    let turn = (0..n)
        .map(|i| {
            let (p, a, b) = (pts[i], pts[(i + n - 1) % n], pts[(i + 1) % n]);
            let h1 = (p[0] - a[0]).atan2(p[2] - a[2]);
            let h2 = (b[0] - p[0]).atan2(b[2] - p[2]);
            wrap(h2 - h1).abs() / DEG
        })
        .collect();
    EvoAiLine { points: pts, speeds: spd, turn }
}

/// The rubber band's level figures for a skill level 1 to 4.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BandLevel {
    pub base: f64,
    pub highest: f64,
    pub lowest: f64,
}

pub fn band_level(level: f64) -> BandLevel {
    let i = (clamp(js_round(level), 1.0, 4.0) - 1.0) as usize;
    let f = i as f64 / 3.0;
    BandLevel {
        base: ai::BANDS[i],
        highest: ai::HIGHEST[0] + (ai::HIGHEST[1] - ai::HIGHEST[0]) * f,
        lowest: ai::LOWEST[0] + (ai::LOWEST[1] - ai::LOWEST[0]) * f,
    }
}

fn js_round(x: f64) -> f64 {
    openphotex_sim::mtm2::js_round(x)
}

/// The rubber band's wanted factor for a truck `ahead_ft` ahead of the nearest human along the line (negative:
/// behind), `length_ft` its length.
pub fn band_factor(level: f64, ahead_ft: f64, length_ft: f64) -> f64 {
    let b = band_level(level);
    let l = max(1.0, length_ft);
    let d = ahead_ft / l;
    if d.abs() <= ai::NEAR_LENGTHS {
        return if d < 0.0 { b.base * ai::BEHIND_BOOST } else { b.base };
    }
    if d > 0.0 {
        return b.base + (b.lowest - b.base) * clamp((d - ai::NEAR_LENGTHS) / (ai::AHEAD_LENGTHS - ai::NEAR_LENGTHS), 0.0, 1.0);
    }
    b.base + (b.highest - b.base) * clamp((-d - ai::NEAR_LENGTHS) / (ai::BEHIND_LENGTHS - ai::NEAR_LENGTHS), 0.0, 1.0)
}

/// A driver (`createEvoDriver`): its line, level 1 to 4, and what it remembers.
#[derive(Debug, Clone, PartialEq)]
pub struct EvoDriver {
    pub line: std::sync::Arc<EvoAiLine>,
    pub level: f64,
    pub index: usize,
    pub look: f64,
    pub factor: f64,
    pub throttle: f64,
    pub brake: f64,
    pub progress_at: f64,
    pub clock: f64,
    pub check_at: f64,
    pub check_pos: Option<[f64; 3]>,
    pub reverse_left: f64,
    pub travelled: f64,
}

pub fn create_evo_driver(line: std::sync::Arc<EvoAiLine>, level: f64) -> EvoDriver {
    let factor = band_level(level).base;
    EvoDriver {
        line,
        level,
        index: 0,
        look: ai::LOOK_MIN_FT,
        factor,
        throttle: 0.0,
        brake: 0.0,
        progress_at: 0.0,
        clock: 0.0,
        check_at: 0.0,
        check_pos: None,
        reverse_left: 0.0,
        travelled: 0.0,
    }
}

/// The nearest line point to `pos`, searched from the driver's index a little back and well ahead.
fn nearest_point(d: &EvoDriver, pos: &[f64; 3]) -> (usize, f64) {
    let points = &d.line.points;
    let n = points.len() as i64;
    let mut best = d.index;
    let mut best_d = f64::INFINITY;
    for k in -20..=200i64 {
        let i = (d.index as i64 + k + n).rem_euclid(n) as usize;
        let p = points[i];
        let dd = (p[0] - pos[0]).powi(2) + (p[2] - pos[2]).powi(2);
        if dd < best_d {
            best_d = dd;
            best = i;
        }
    }
    (best, best_d.sqrt())
}

/// Distance along the line from point `a` forward to point `b`, feet.
pub fn along_line(line: &EvoAiLine, a: usize, b: usize) -> f64 {
    let points = &line.points;
    let n = points.len();
    let mut sum = 0.0;
    let (mut i, mut k) = (a, 0);
    while i != b && k < n {
        let (p, q) = (points[i], points[(i + 1) % n]);
        sum += hypot2(q[0] - p[0], q[2] - p[2]);
        i = (i + 1) % n;
        k += 1;
    }
    sum
}

/// What the driver reads of its truck.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EvoTruckView {
    pub pos: [f64; 3],
    pub heading: f64,
    /// Forward ft/s.
    pub speed: f64,
    /// Every tire on the ground.
    pub all_down: bool,
}

/// A human's place: where it is, and its line point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EvoHuman {
    pub pos: [f64; 3],
    pub index: usize,
}

/// The weather the drivers slow for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvoWeather {
    Rain,
    Snow,
}

/// What the driver reads of the race.
#[derive(Debug, Clone, Copy)]
pub struct EvoWorld<'a> {
    pub weather: Option<EvoWeather>,
    pub humans: &'a [EvoHuman],
    /// The other computer trucks' line points.
    pub others: &'a [usize],
    pub length_ft: f64,
    pub rear_steer_factor: f64,
}

/// A driver's way back to its line.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EvoWarp {
    pub pos: [f64; 3],
    pub heading: f64,
    pub speed: f64,
}

/// The controls one step gives.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EvoControls {
    pub steer: f64,
    pub rear_steer: f64,
    pub throttle: f64,
    pub brake: f64,
    pub reverse: bool,
    pub handbrake: bool,
    pub warp: Option<EvoWarp>,
}

/// One step of a computer driver (`evoDriveStep`).
pub fn evo_drive_step(d: &mut EvoDriver, truck: &EvoTruckView, world: &EvoWorld<'_>, dt: f64) -> EvoControls {
    let line = d.line.clone();
    let n = line.points.len();
    d.clock += dt;
    let (near_index, near_distance) = nearest_point(d, &truck.pos);
    if near_index != d.index {
        d.index = near_index;
        d.progress_at = d.clock;
    }
    let speed = truck.speed;

    // Lost: no progress along the line for 10 s, or 256 ft off it, unseen: back on the line 10 ft up at half its speed.
    if (d.clock - d.progress_at > ai::LOST_S || near_distance > ai::LOST_FT)
        && !world.humans.iter().any(|h| hypot2(h.pos[0] - truck.pos[0], h.pos[2] - truck.pos[2]) < WARP_UNSEEN_FT)
    {
        let (p, q) = (line.points[d.index], line.points[(d.index + 1) % n]);
        d.progress_at = d.clock;
        d.reverse_left = 0.0;
        return EvoControls {
            steer: 0.0,
            rear_steer: 0.0,
            throttle: 0.0,
            brake: 0.0,
            reverse: false,
            handbrake: false,
            warp: Some(EvoWarp {
                pos: [p[0], p[1] + ai::WARP_UP_FT, p[2]],
                heading: (q[0] - p[0]).atan2(q[2] - p[2]),
                speed: line.speeds[d.index] * 0.5,
            }),
        };
    }

    // The look-ahead: speed x 0.7 x the turn's share, at least 20 ft, eased at 6 a second.
    let turn_here = line.turn[d.index];
    let want_look = max(ai::LOOK_MIN_FT, speed * ai::LOOK_FACTOR * max(ai::LOOK_MIN_SHARE, min(turn_here, ai::LOOK_TURN_DEG) / ai::LOOK_TURN_DEG));
    d.look += (want_look - d.look) * min(1.0, ai::LOOK_EASE * dt);
    let mut target = (d.index + ai::LOOK_POINTS_AHEAD) % n;
    for k in ai::LOOK_POINTS_AHEAD..n {
        let i = (d.index + k) % n;
        let p = line.points[i];
        let run = hypot2(p[0] - truck.pos[0], p[2] - truck.pos[2]);
        target = i;
        if run > d.look {
            break;
        }
    }
    let tp = line.points[target];
    let err = wrap((tp[0] - truck.pos[0]).atan2(tp[2] - truck.pos[2]) - truck.heading);
    let raw = err / (ai::STEER_DEG * DEG);
    let steer_share = clamp(raw, -1.0, 1.0);
    let steer = ai::STEER_ANGLE * steer_share;
    let handbrake = raw.abs() >= 1.0 && speed > ai::HANDBRAKE_FT_S;

    // The rubber band against the nearest human, and the computer trucks close by.
    if !world.humans.is_empty() {
        let mut ahead = f64::INFINITY;
        for h in world.humans {
            let fwd = along_line(&line, h.index, d.index);
            let back = along_line(&line, d.index, h.index);
            let gap = if fwd <= back { fwd } else { -back };
            if gap.abs() < ahead.abs() {
                ahead = gap;
            }
        }
        let mut want = band_factor(d.level, ahead, world.length_ft);
        for &o in world.others {
            let fwd = along_line(&line, o, d.index);
            let back = along_line(&line, d.index, o);
            if fwd < ai::PAIR_LENGTHS * world.length_ft {
                want *= ai::PAIR_AHEAD;
            } else if back < ai::PAIR_LENGTHS * world.length_ft {
                want *= ai::PAIR_BEHIND;
            }
        }
        d.factor += clamp(want - d.factor, -ai::BAND_RATE * dt, ai::BAND_RATE * dt);
    }

    let weather = match world.weather {
        Some(EvoWeather::Rain) => ai::RAIN,
        Some(EvoWeather::Snow) => ai::SNOW,
        None => 1.0,
    };
    let next = (d.index + 1) % n;
    let target_speed = max(ai::MIN_TARGET_FT_S, line.speeds[next] * weather * d.factor);
    // Time to the next bend at this speed.
    let mut bend_s = f64::INFINITY;
    let mut run = 0.0;
    for k in 1..n.min(400) {
        let i = (d.index + k) % n;
        let (p, q) = (line.points[(i + n - 1) % n], line.points[i]);
        run += hypot2(q[0] - p[0], q[2] - p[2]);
        if line.turn[i] >= ai::LOOK_TURN_DEG {
            bend_s = if speed > 1.0 { run / speed } else { f64::INFINITY };
            break;
        }
    }
    let (mut want_throttle, mut want_brake) = (1.0, 0.0);
    if !(speed <= target_speed || bend_s > ai::BEND_S) {
        want_throttle = max(0.0, d.throttle - ai::THROTTLE_DROP * dt);
        if truck.all_down {
            want_brake = if speed > ai::HARD_OVER * target_speed {
                ai::BRAKE_HARD
            } else if speed > ai::SOFT_OVER * target_speed {
                ai::BRAKE_SOFT
            } else {
                0.0
            };
        }
    }

    // Stuck: flat out but under 7 ft in a second: four seconds in reverse, the wheel the other way.
    if d.check_pos.is_none() {
        d.check_pos = Some(truck.pos);
        d.check_at = d.clock;
    }
    if d.clock - d.check_at >= ai::STUCK_CHECK_S {
        let c = d.check_pos.expect("set above");
        let moved = hypot2(truck.pos[0] - c[0], truck.pos[2] - c[2]);
        if d.reverse_left <= 0.0 && d.throttle > ai::STUCK_THROTTLE && moved < ai::STUCK_FT {
            d.reverse_left = ai::REVERSE_S;
        }
        d.check_pos = Some(truck.pos);
        d.check_at = d.clock;
    }
    let reverse = d.reverse_left > 0.0;
    if reverse {
        d.reverse_left -= dt;
        want_throttle = 1.0;
        want_brake = 0.0;
    }

    d.throttle += clamp(want_throttle - d.throttle, -ai::THROTTLE_RATE * dt, ai::THROTTLE_RATE * dt);
    d.brake += clamp(want_brake - d.brake, -ai::BRAKE_RATE * dt, ai::BRAKE_RATE * dt);
    let s = if reverse { -steer } else { steer };
    EvoControls {
        steer: s,
        rear_steer: -s * world.rear_steer_factor,
        throttle: d.throttle,
        brake: d.brake,
        reverse,
        handbrake: handbrake && !reverse,
        warp: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ring(n: usize, r: f64) -> Vec<[f64; 3]> {
        (0..n).map(|i| {
            let a = i as f64 / n as f64 * PI * 2.0;
            [r * a.sin(), 0.0, r * a.cos()]
        })
        .collect()
    }

    #[test]
    fn the_line_drops_its_last_five_and_fills_speeds() {
        let pts = ring(40, 500.0);
        let speeds: Vec<Option<f64>> = (0..40).map(|i| if i == 3 { None } else { Some(50.0 + i as f64) }).collect();
        let line = evo_ai_line(&pts, &speeds);
        assert_eq!(line.points.len(), 35);
        assert_eq!(line.speeds[3], 52.0);
        // A ring of 40 turns 9 degrees a point; where the dropped points were, the line closes with a sharper turn.
        assert!(line.turn[1..34].iter().all(|t| (*t - 9.0).abs() < 1e-9), "{:?}", line.turn);
        assert!(line.turn[0] > 9.0 && line.turn[34] > 9.0);
    }

    #[test]
    fn the_band_eases_toward_the_level() {
        assert_eq!(band_level(2.0).base, 1.0);
        assert!((band_factor(2.0, -3.0, 10.0) - 1.1).abs() < 1e-12);
        assert!(band_factor(4.0, 1000.0, 10.0) < 1.0);
    }

    #[test]
    fn a_driver_on_its_line_goes_flat_out() {
        let line = std::sync::Arc::new(evo_ai_line(&ring(200, 2000.0), &vec![Some(80.0); 200]));
        let mut d = create_evo_driver(line.clone(), 2.0);
        let p = line.points[0];
        let q = line.points[1];
        let view = EvoTruckView { pos: p, heading: (q[0] - p[0]).atan2(q[2] - p[2]), speed: 10.0, all_down: true };
        let w = EvoWorld { weather: None, humans: &[], others: &[], length_ft: 16.0, rear_steer_factor: 0.33 };
        let out = evo_drive_step(&mut d, &view, &w, 1.0 / 60.0);
        assert!(out.warp.is_none() && out.throttle > 0.0 && !out.reverse);
        assert!(out.steer.abs() < 0.45);
    }
}
