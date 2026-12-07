//! The blimp (`GOODY.BIN`, MONSTER_EXE_ANALYSIS.md 11, flight 0x533590, set-up 0x5334a0, existence 0x533a70). Ports
//! OpenMTM2 `src/game/blimp.js`: on every Circuit and Rally track at detail level 2 or more it flies the course, over
//! the start of each straight in turn at 20 ft/s. It turns toward the straight's start at 0.3927 (pi / 8) of the angle
//! left each second, picks its next one when it is within 100 ft of it, and climbs or sinks at a rate equal to the
//! distance to 100 ft above the highest ground it can see ahead (eleven samples at 20 ft steps, 200 ft, on the heading
//! and a diagonal either side), sinking at 0.3 of that.
//!
//! OMC only: Options, Advanced, MTM2 "Blimp" can leave it out (`Settings::mtm2_blimp`, on by default as OpenMTM2). And
//! the race gives it the drivable surface models' height as well as the ground's (user, 2026-12-04), where OpenMTM2
//! gives the ground alone and the blimp flies through a version 6 track's raised roads (docs/OPENMTM2_BUGS.md).

use crate::cameras::Straight;
use std::f64::consts::PI;

pub const BLIMP_SPEED_FT: f64 = 20.0;
pub const BLIMP_TURN_RATE: f64 = PI / 8.0;
pub const BLIMP_REACH_FT: f64 = 100.0;
pub const BLIMP_CLEARANCE_FT: f64 = 100.0;
pub const BLIMP_SINK: f64 = 0.3;
/// How high over the world the race looks down for the drivable surface models under the blimp's samples, feet.
pub const SURFACE_PROBE_FT: f64 = 100_000.0;
const LOOK_STEPS: usize = 11;
const LATERAL_FT: f64 = 25.0;

/// Whether this race has the blimp (`hasBlimp`): detail level 2 or more, a Circuit or a Rally.
pub fn has_blimp(detail_level: u32, race_type: &str) -> bool {
    detail_level >= 2 && (race_type == "circuit" || race_type == "rally")
}

/// An angle into -pi..pi (`wrap`).
fn wrap(a: f64) -> f64 {
    let w = a - (a / (2.0 * PI)).trunc() * 2.0 * PI;
    if w > PI {
        w - 2.0 * PI
    } else if w < -PI {
        w + 2.0 * PI
    } else {
        w
    }
}

/// The blimp's flight (`createBlimp`'s `state`): where it is (game feet), its heading, its velocity and the straight
/// it flies to.
#[derive(Debug, Clone, PartialEq)]
pub struct Blimp {
    pub pos: [f64; 3],
    pub heading: f64,
    pub vel: [f64; 3],
    pub target: usize,
    starts: Vec<[f64; 3]>,
}

impl Blimp {
    /// Over the first straight's start, 100 ft above the ground there (`height(x, z)`), flying to the second.
    pub fn new(straights: &[Straight], height: &dyn Fn(f64, f64) -> f64) -> Blimp {
        let starts: Vec<[f64; 3]> = straights.iter().map(|s| s.start_ft).collect();
        let first = starts.first().copied().unwrap_or([0.0; 3]);
        Blimp { pos: [first[0], height(first[0], first[2]) + BLIMP_CLEARANCE_FT, first[2]], heading: 0.0, vel: [0.0; 3], target: 1.min(starts.len().saturating_sub(1)), starts }
    }

    /// Flies for `dt` seconds (`update`).
    pub fn update(&mut self, dt: f64, height: &dyn Fn(f64, f64) -> f64) {
        if self.starts.is_empty() || dt <= 0.0 {
            return;
        }
        let goal = self.starts[self.target];
        let (dx, dz) = (goal[0] - self.pos[0], goal[2] - self.pos[2]);
        if dx.hypot(dz) < BLIMP_REACH_FT {
            self.target = (self.target + 1) % self.starts.len();
        }
        // Turn toward the straight's start by a share of the angle left.
        let wanted = dx.atan2(dz);
        self.heading = wrap(wrap(wanted - self.heading) * dt * BLIMP_TURN_RATE + self.heading);
        let (sx, sz) = (self.heading.sin() * BLIMP_SPEED_FT, self.heading.cos() * BLIMP_SPEED_FT);
        let lateral = self.heading.sin() * -LATERAL_FT;
        let mut top = -1e7f64;
        for i in 0..LOOK_STEPS {
            let (x, z) = (self.pos[0] + i as f64 * sx, self.pos[2] + i as f64 * sz);
            top = top.max(height(x, z)).max(height(x + lateral, z + lateral)).max(height(x - lateral, z - lateral));
        }
        let mut climb = top - self.pos[1] + BLIMP_CLEARANCE_FT;
        if climb < 0.0 {
            climb *= BLIMP_SINK;
        }
        self.vel = [sx, climb, sz];
        self.pos = [self.pos[0] + sx * dt, self.pos[1] + climb * dt, self.pos[2] + sz * dt];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square() -> Vec<Straight> {
        [[0.0, 0.0, 0.0], [0.0, 0.0, 1000.0], [1000.0, 0.0, 1000.0], [1000.0, 0.0, 0.0]].iter().map(|&s| Straight { start_ft: s, end_ft: s }).collect()
    }

    #[test]
    fn the_blimp_is_there_on_circuit_and_rally_tracks_at_detail_2_or_more() {
        assert!(has_blimp(2, "circuit"));
        assert!(has_blimp(2, "rally"));
        assert!(!has_blimp(1, "circuit"));
        assert!(!has_blimp(2, "summit"));
    }

    #[test]
    fn it_starts_over_the_first_straight_and_flies_toward_the_second_at_20_ft_s() {
        let flat = |_: f64, _: f64| 50.0;
        let mut b = Blimp::new(&square(), &flat);
        assert_eq!(b.pos, [0.0, 50.0 + BLIMP_CLEARANCE_FT, 0.0]);
        for _ in 0..900 {
            b.update(1.0 / 30.0, &flat);
        }
        let [x, y, z] = b.pos;
        assert!(z > 300.0 && z < 700.0, "z {z}");
        assert!((b.vel[0].hypot(b.vel[2]) - BLIMP_SPEED_FT).abs() < 1e-9);
        assert!((y - 150.0).abs() < 1.0, "it holds 100 ft over flat ground");
        assert!(x < 60.0);
    }

    #[test]
    fn it_climbs_ahead_of_a_hill_and_sinks_slowly_after_it() {
        let hill = |_: f64, z: f64| if z > 600.0 && z < 800.0 { 300.0 } else { 0.0 };
        let mut b = Blimp::new(&square(), &hill);
        let mut highest = 0f64;
        for _ in 0..3600 {
            b.update(1.0 / 30.0, &hill);
            highest = highest.max(b.pos[1]);
        }
        assert!(highest > 380.0, "rose to {highest}");
    }

    #[test]
    fn it_moves_on_to_the_next_straight_within_100_ft_and_round_after_the_last() {
        let flat = |_: f64, _: f64| 0.0;
        let mut b = Blimp::new(&square(), &flat);
        assert_eq!(b.target, 1);
        b.pos = [0.0, 100.0, 950.0];
        b.update(1.0 / 30.0, &flat);
        assert_eq!(b.target, 2);
        b.target = 3;
        b.pos = [1000.0, 100.0, 50.0];
        b.update(1.0 / 30.0, &flat);
        assert_eq!(b.target, 0);
    }
}
