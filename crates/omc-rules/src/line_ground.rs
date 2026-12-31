//! The ground under the racing line as Community Patch 4 beta 0.56 hotfix 2 finds it (OpenMTM2
//! docs/CP4_056_FEATURES.md 9.1), ported from OpenMTM2 `src/game/line-ground.js`: the terrain, a ground box's top or a
//! ramp, whichever a truck driving the line at 90 ft/s would stand on. It keeps to a bridge's deck, stays under one it
//! drives below, and leaves an edge as a truck would, so a line over a short gap is told from one that comes down.

use crate::ground_boxes::CoverTest;
use openphotex_sim::mtm2::{ramp_height_at, SimRamp};

/// The line's speed, ft/s, its gravity, ft/s2, its fastest climb, ft/s (`LINE_GROUND`).
const SPEED: f64 = 90.0;
const GRAVITY: f64 = 32.0;
const CLIMB: f64 = 36.0;
/// The reach of a step up and of a deck, ft.
const STEP_UP_FT: f64 = 12.0;
const DECK_FT: f64 = 24.0;
const SLACK_FT: f64 = 0.01;
/// A surface model more than this over the ground takes the line, ft.
pub const SURFACE_FT: f64 = 1.0;

/// What the line stands on (`FOOTING`): the terrain, a ground box or a ramp, or nothing (it is in the air).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Footing {
    #[default]
    Terrain,
    Box,
    Air,
}

/// `createLineGround`.
pub struct LineGround {
    boxes: Option<CoverTest>,
    ramps: Vec<SimRamp>,
    y: f64,
    v: f64,
    has: bool,
    air: bool,
    on_box: bool,
    footing: Footing,
}

impl LineGround {
    /// None on a level with neither ground boxes nor ramps, whose line is on the terrain.
    pub fn new(boxes: Option<CoverTest>, ramps: Vec<SimRamp>) -> Option<LineGround> {
        let ramps: Vec<SimRamp> = ramps.into_iter().filter(|r| r.length >= 1.0).collect();
        (boxes.is_some() || !ramps.is_empty()).then(|| LineGround { boxes, ramps, y: 0.0, v: 0.0, has: false, air: false, on_box: false, footing: Footing::Terrain })
    }

    /// The height at the next sample, `dist` feet from the one before; `terrain` is the terrain's there.
    pub fn step(&mut self, x: f64, z: f64, terrain: f64, dist: f64) -> f64 {
        let dt = dist / SPEED;
        if !self.has {
            (self.y, self.v, self.air, self.on_box) = (terrain, 0.0, false, false);
        }
        let flown = self.y + self.v * dt - (GRAVITY / 2.0) * dt * dt;
        let reach = (if self.air { flown } else { self.y }) + STEP_UP_FT;
        let (mut h, mut on_box) = (terrain, false);
        for top in self.boxes.as_ref().and_then(|b| b.top_at(x, z)).into_iter().chain(self.ramps.iter().filter_map(|r| ramp_height_at(r, x, z))) {
            if top > h && top <= reach {
                (h, on_box) = (top, true);
            }
        }
        if !self.has || flown - SLACK_FT <= h {
            let mut climb = if dt > 0.0 { (h - self.y) / dt } else { self.v };
            // Landing, starting, and stepping up on or off a box give the line no climb of their own.
            if self.air || !self.has || (on_box != self.on_box && climb > 0.0) {
                climb = 0.0;
            }
            self.v = climb.min(CLIMB);
            (self.y, self.air, self.on_box) = (h, false, on_box);
            self.footing = Footing::Terrain;
        } else {
            self.v -= GRAVITY * dt;
            (self.y, self.air) = (flown, true);
            self.footing = Footing::Air;
        }
        self.has = true;
        if on_box && self.y - h <= DECK_FT {
            self.footing = Footing::Box;
        }
        h
    }

    pub fn footing(&self) -> Footing {
        self.footing
    }

    /// Put the line on a surface model found over it.
    pub fn lift(&mut self, to: f64) {
        (self.y, self.v, self.air) = (to, 0.0, false);
    }
}

#[cfg(test)]
mod tests {
    // OpenMTM2 tests/race-line.test.mjs, the 0.56 cases.
    use super::*;
    use crate::race_line::{race_line_points, LineStraight};
    use crate::surface_models::LineHeights;
    use openphotex_sim::mtm2::{create_ramp, RampSource};

    /// The line's heights over the ground lift along x at z 8, by x, on its way out; boxes of `(cell, lower, upper)`.
    fn out(cells: &[(usize, u8, u8)], floor: &dyn Fn(f64) -> f64, from: f64, to: f64) -> Vec<(i64, f64)> {
        let (mut ra0, mut ra1) = (vec![0u8; 65536], vec![0u8; 65536]);
        for &(c, lo, hi) in cells {
            (ra0[c], ra1[c]) = (lo, hi);
        }
        let ground = |x: f64, _: f64| floor(x);
        let mut h = LineHeights::new(&ground, None).on_boxes(LineGround::new(CoverTest::new(Some(&ra0), Some(&ra1), None, 256), Vec::new()));
        let line = [LineStraight { start_ft: [from, 0.0, 8.0], end_ft: [to, 0.0, 8.0], ctype: None }];
        let pts = race_line_points(&line, &mut |x, z, c, d| h.sample(x, z, c, d));
        pts[..pts.len() / 2].iter().map(|p| (p[0].round() as i64, ((p[1] - 0.35) * 1000.0).round() / 1000.0)).collect()
    }

    fn at(line: &[(i64, f64)], x: i64) -> f64 {
        line.iter().find(|p| p.0 == x).unwrap().1
    }

    #[test]
    fn the_line_stands_on_a_box_it_can_step_onto_and_stays_under_one_it_drives_below() {
        let low = out(&[(2, 0, 5), (3, 0, 5)], &|_| 0.0, 0.0, 191.0);
        assert_eq!((at(&low, 0), at(&low, 72), at(&low, 167)), (0.0, 10.0, 0.0));
        let roof = out(&[(2, 8, 10), (3, 8, 10)], &|_| 0.0, 0.0, 191.0);
        assert!(roof.iter().all(|p| p.1 == 0.0), "a roof 20 ft up is not driven on");
    }

    #[test]
    fn a_gap_flown_over_is_bridged_and_one_the_line_comes_down_in_is_not() {
        let gully = |x: f64| if (32.0..160.0).contains(&x) { 0.0 } else { 100.0 };
        let gap = out(&[(1, 48, 50), (2, 48, 50), (4, 48, 50)], &gully, 0.0, 191.0);
        assert!(gap.iter().all(|p| p.1 == 100.0), "{gap:?}");
        let down = out(&[(1, 3, 4)], &|_| 0.0, 32.0, 223.0);
        assert_eq!((at(&down, 56), at(&down, 199)), (8.0, 0.0));
    }

    #[test]
    fn no_boxes_no_ramps_no_such_ground_and_a_ramps_top_is_driven_on() {
        assert!(LineGround::new(None, Vec::new()).is_none());
        let src = RampSource { position_ft: Some([100.0, 0.0, 8.0]), size_ft: Some([40.0, 20.0, 10.0]), ..Default::default() };
        let mut g = LineGround::new(None, vec![create_ramp(&src, None).unwrap()]).unwrap();
        assert_eq!(g.step(100.0, 8.0, 0.0, 0.0), 5.0);
        assert_eq!(g.footing(), Footing::Box);
        assert_eq!(g.step(100.0, 60.0, 0.0, 24.0), 0.0);
    }
}
