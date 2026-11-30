//! Snow on the ground as a depth (docs/VISUALS.md, "Snow on the ground"), for "Snow cover": how deep it lies at each
//! place once it has all settled. Ports OpenMTM2 `src/game/snow-cover.js`. The game leaves the ground bare in Snow (its
//! ice is on the water, MONSTER_EXE_ANALYSIS.md section 13), so all of this is the port's.
//!
//! Snow lies deep where the ground is level and thins out as it steepens, to none on a face too steep to hold it. It
//! drifts, deeper in some stretches than others. Along the course it is kept thin, so the road shows through it; just
//! beyond the course's edge it rises to a low bank and settles to the depth of the open ground. Where a ground box
//! stands there is none: the box's top is not the ground. The snow on the box's top is kept thin along the course as
//! the road's is (`course_share_at`).

use crate::ground_maps::{shelter_at, GROUND_MAP_SIDE};
use crate::terrain_relief::{index_circles, smoothstep, wrap_ft, world_noise, Circles, CELL_FT, GRID, MASK};

/// The depth on level, open ground where it drifts deepest, feet (`SNOW_MAX_FT`).
pub const SNOW_MAX_FT: f64 = 0.85;
/// Along the course the snow is this share of what lies beside it (`SNOW_TRACK_SHARE`).
pub const SNOW_TRACK_SHARE: f64 = 0.04;
/// From the course's edge the snow rises over this many feet to a bank this much deeper than the open ground, and
/// settles to it over as many again (`SNOW_BANK_FT`, `SNOW_BANK_SHARE`).
pub const SNOW_BANK_FT: f64 = 16.0;
pub const SNOW_BANK_SHARE: f64 = 1.1;
/// Ground holds all of its snow up to the first slope (rise over run) and none from the second.
pub const SNOW_HOLD_SLOPE: f64 = 0.12;
pub const SNOW_BARE_SLOPE: f64 = 0.8;

/// Where the snow ends (`SNOW_LINE`, render/ground-surface.js): snow shows where it lies deeper than a depth that
/// wanders between `shows_from_ft` and `shows_to_ft` over some `wander_ft / 4` feet; the line's edge is frayed by
/// `fray_depth_ft` of depth (one repeat of that noise is `fray_ft`). Ground within `damp_depth_ft` of showing snow is
/// damp from it, `damp` darker. For `soft_depth_ft` of depth short of the line the snow lies thin. The first
/// `creeps_until` of a fall creeps out from where the snow will lie deepest.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SnowLine {
    pub shows_from_ft: f64,
    pub shows_to_ft: f64,
    pub soft_depth_ft: f64,
    pub wander_ft: f64,
    pub fray_ft: f64,
    pub fray_depth_ft: f64,
    pub damp: f64,
    pub damp_depth_ft: f64,
    pub creeps_until: f64,
}
pub const SNOW_LINE: SnowLine = SnowLine {
    shows_from_ft: 0.05,
    shows_to_ft: 0.36,
    soft_depth_ft: 0.2,
    wander_ft: 210.0,
    fray_ft: 6.0,
    fray_depth_ft: 0.14,
    damp: 0.18,
    damp_depth_ft: 0.3,
    creeps_until: 0.1,
};

/// Whether snow that will settle `settled_ft` deep shows where the wandering reads `wander` (0 to 1), with `down` of it
/// fallen (0 to 1): all of it from `shows_to_ft`, none under `shows_from_ft` (`snowShows`).
pub fn snow_shows(settled_ft: f64, wander: f64, down: f64) -> bool {
    let need = SNOW_LINE.shows_from_ft + (SNOW_LINE.shows_to_ft - SNOW_LINE.shows_from_ft) * wander.clamp(0.0, 1.0);
    (settled_ft * down) / down.max(SNOW_LINE.creeps_until) > need
}

/// The mesh keeps a vertex's depth as a byte of this many feet (`SNOW_DEPTH_SCALE_FT`).
pub const SNOW_DEPTH_SCALE_FT: f64 = 2.0;
/// Slopes are taken across this many feet either side: the mesh's own sample spacing (worker/relief-mesh.js).
const SLOPE_STEP_FT: f64 = CELL_FT / 8.0;

/// How much of its snow ground of a slope holds, 1 to 0 (`snowHold`).
pub fn snow_hold(slope: f64) -> f64 {
    1.0 - smoothstep(SNOW_HOLD_SLOPE, SNOW_BARE_SLOPE, slope)
}

/// How deep the drifts lie at a place, against the deepest: 0.44 to 1, over a hundred feet or so (`snowDrift`).
pub fn snow_drift(x: f64, z: f64) -> f64 {
    0.72 + 0.28 * (0.7 * world_noise(x, z, 60, 81) + 0.3 * world_noise(x, z, 150, 82)).clamp(-1.0, 1.0)
}

/// The snow's share of the open ground's, by how far a place lies beyond the course's clear edge, feet (negative on the
/// course) (`snowBesideCourse`).
pub fn snow_beside_course(beyond_ft: f64) -> f64 {
    if beyond_ft <= 0.0 {
        return SNOW_TRACK_SHARE;
    }
    if beyond_ft < SNOW_BANK_FT {
        return SNOW_TRACK_SHARE + (SNOW_BANK_SHARE - SNOW_TRACK_SHARE) * smoothstep(0.0, SNOW_BANK_FT, beyond_ft);
    }
    SNOW_BANK_SHARE + (1.0 - SNOW_BANK_SHARE) * smoothstep(SNOW_BANK_FT, 2.0 * SNOW_BANK_FT, beyond_ft)
}

/// The settled snow over a drawn ground (`createSnowCover`). `height_at` is the drawn ground's height at game (x, z)
/// (game/terrain-relief.js `heightAt`); `calm` its points along the course and `held` its corners where something stands
/// on the ground (`buildReliefData`'s `calm` and `smooth`); `shelter` where the ground lies under cover
/// (game/ground-maps.js `buildShelterMap`).
pub struct SnowCover<'a> {
    height_at: Box<dyn Fn(f64, f64) -> f64 + Send + Sync + 'a>,
    course: Circles,
    held: Option<&'a [u8]>,
    shelter: Option<&'a [u8]>,
}

impl<'a> SnowCover<'a> {
    pub fn new(
        height_at: impl Fn(f64, f64) -> f64 + Send + Sync + 'a,
        calm: &[f32],
        held: Option<&'a [u8]>,
        shelter: Option<&'a [u8]>,
    ) -> SnowCover<'a> {
        SnowCover { height_at: Box::new(height_at), course: index_circles(calm), held, shelter }
    }

    /// The settled depth at game (x, z), feet (`depthAt`). `slope` is the drawn ground's there (rise over run), worked
    /// out from the ground when `None`.
    pub fn depth_at(&self, x: f64, z: f64, slope: Option<f64>) -> f64 {
        let hold = snow_hold(slope.unwrap_or_else(|| self.slope_at(x, z)));
        if hold <= 0.0 {
            return 0.0;
        }
        let (wx, wz) = (wrap_ft(x), wrap_ft(z));
        let col = (wx / CELL_FT).floor() as i64 & MASK;
        let row = (wz / CELL_FT).floor() as i64 & MASK;
        let g = GRID as i64;
        let cell = (row * g + col) as usize;
        let mut share = 1.0;
        if let Some(held) = self.held {
            let (u, v) = (wx / CELL_FT - col as f64, wz / CELL_FT - row as f64);
            let (col1, row1) = ((col + 1) & MASK, ((row + 1) & MASK) * g);
            let h = |i: i64| held[i as usize] as f64;
            share = (h(cell as i64) * (1.0 - u) * (1.0 - v) + h(row * g + col1) * u * (1.0 - v) + h(row1 + col) * (1.0 - u) * v + h(row1 + col1) * u * v) / 255.0;
            if share <= 0.0 {
                return 0.0;
            }
        }
        if self.course.reaches(cell) {
            share *= snow_beside_course(self.course.beyond(cell, wx, wz));
        }
        if self.shelter.is_some() {
            share *= 1.0 - shelter_at(self.shelter, wx, wz, GROUND_MAP_SIDE);
        }
        SNOW_MAX_FT * hold * snow_drift(wx, wz) * share
    }

    /// The drawn ground's slope at (x, z), as the mesh takes it: across its sample spacing, in single precision.
    fn slope_at(&self, x: f64, z: f64) -> f64 {
        let h = |x: f64, z: f64| (self.height_at)(x, z) as f32 as f64;
        let dx = (h(x + SLOPE_STEP_FT, z) - h(x - SLOPE_STEP_FT, z)) / (2.0 * SLOPE_STEP_FT);
        let dz = (h(x, z + SLOPE_STEP_FT) - h(x, z - SLOPE_STEP_FT)) / (2.0 * SLOPE_STEP_FT);
        dx.hypot(dz)
    }

    /// How much of the open ground's snow the course leaves at game (x, z) (`courseShareAt`), whatever the ground does
    /// there: what lies on a ground box's top, a bridge's deck.
    pub fn course_share_at(&self, x: f64, z: f64) -> f64 {
        let (wx, wz) = (wrap_ft(x), wrap_ft(z));
        let cell = (((wz / CELL_FT).floor() as i64 & MASK) * GRID as i64 + ((wx / CELL_FT).floor() as i64 & MASK)) as usize;
        if self.course.reaches(cell) {
            snow_beside_course(self.course.beyond(cell, wx, wz))
        } else {
            1.0
        }
    }

    /// Whether the course passes near cell (row, col): there the snow's surface has its bank, and the mesh is cut to
    /// show it (`nearCourse`).
    pub fn near_course(&self, row: i64, col: i64) -> bool {
        self.course.reaches(((row & MASK) * GRID as i64 + (col & MASK)) as usize)
    }
}

#[cfg(test)]
mod tests {
    //! tests/snow-cover.test.mjs. The cases on real shapes stand on the game's own ground read bilinearly (a ground that
    //! varies along x only, where the two triangles of a cell are that plane) with the course's circles and the held
    //! corners made as terrain-relief.js `buildReliefData` makes them, since the drawn ground is ported beside this.
    use super::*;
    use crate::ground_maps::{build_cover_map, build_shelter_map, CoverShape};

    const CELLS: usize = GRID * GRID;
    fn near(a: f64, b: f64, e: f64) {
        assert!((a - b).abs() < e, "{a} is not {b}");
    }

    /// The game's ground over `heights` (2 ft steps), bilinear in each cell.
    fn ground(heights: Vec<u8>) -> impl Fn(f64, f64) -> f64 + Send + Sync {
        move |x: f64, z: f64| {
            let (fx, fz) = (wrap_ft(x) / CELL_FT, wrap_ft(z) / CELL_FT);
            let (c, r) = (fx.floor() as i64, fz.floor() as i64);
            let (u, v) = (fx - c as f64, fz - r as f64);
            let h = |r: i64, c: i64| heights[((r & MASK) * GRID as i64 + (c & MASK)) as usize] as f64 * 2.0;
            (h(r, c) * (1.0 - u) + h(r, c + 1) * u) * (1.0 - v) + (h(r + 1, c) * (1.0 - u) + h(r + 1, c + 1) * u) * v
        }
    }

    /// `buildReliefData`'s `calm` for one course: a point every 16 ft, clear within max(24, half width) + 12 ft, free
    /// 36 ft beyond.
    fn calm_of(course: &[([f64; 3], [f64; 3], f64)]) -> Vec<f32> {
        let mut calm = Vec::new();
        let mut along = |from: [f64; 3], to: [f64; 3], half: f64| {
            let length = (to[0] - from[0]).hypot(to[2] - from[2]);
            let steps = (length / 16.0).ceil().max(1.0) as usize;
            let inner = half.max(24.0) + 12.0;
            for k in 0..=steps {
                let t = k as f64 / steps as f64;
                calm.extend([wrap_ft(from[0] + (to[0] - from[0]) * t) as f32, wrap_ft(from[2] + (to[2] - from[2]) * t) as f32, inner as f32, (inner + 36.0) as f32]);
            }
        };
        for (i, s) in course.iter().enumerate() {
            along(s.0, s.1, s.2 / 2.0);
            let next = course[(i + 1) % course.len()];
            if course.len() > 1 {
                along(s.1, next.0, (s.2 / 2.0).max(next.2 / 2.0));
            }
        }
        calm
    }

    /// `buildReliefData`'s `smooth`: 0 at the corners of a cell with a ground box.
    fn held_of(ra0: &[u8], ra1: &[u8]) -> Vec<u8> {
        let mut smooth = vec![255u8; CELLS];
        let g = GRID as i64;
        for row in 0..g {
            for col in 0..g {
                let (r0, c0) = ((row - 1) & MASK, (col - 1) & MASK);
                let boxed = |r: i64, c: i64| ra0[(r * g + c) as usize] != ra1[(r * g + c) as usize];
                if boxed(r0, c0) || boxed(r0, col) || boxed(row, c0) || boxed(row, col) {
                    smooth[(row * g + col) as usize] = 0;
                }
            }
        }
        smooth
    }

    #[test]
    fn level_ground_holds_all_of_its_snow_a_slope_less_a_steep_face_none() {
        assert_eq!(snow_hold(0.0), 1.0);
        assert_eq!(snow_hold(SNOW_HOLD_SLOPE), 1.0);
        assert!(snow_hold(0.3) < 1.0 && snow_hold(0.3) > snow_hold(0.6));
        assert_eq!(snow_hold(SNOW_BARE_SLOPE), 0.0);
        assert_eq!(snow_hold(3.0), 0.0);
        const { assert!(SNOW_MAX_FT * SNOW_BANK_SHARE < SNOW_DEPTH_SCALE_FT) };
    }

    #[test]
    fn snow_drifts() {
        let (mut least, mut most) = (9f64, 0f64);
        for i in 0..4000 {
            let d = snow_drift(i as f64 * 41.7, i as f64 * 13.3);
            least = least.min(d);
            most = most.max(d);
        }
        assert!((0.44 - 1e-9..0.6).contains(&least), "least {least}");
        assert!(most <= 1.0 + 1e-9 && most > 0.85, "most {most}");
        assert_eq!(snow_drift(100.0, 200.0), snow_drift(100.0 + 8192.0, 200.0 - 8192.0));
    }

    #[test]
    fn along_the_course_the_snow_is_thin_beyond_its_edge_a_bank() {
        assert_eq!(snow_beside_course(-20.0), SNOW_TRACK_SHARE);
        assert_eq!(snow_beside_course(0.0), SNOW_TRACK_SHARE);
        let half = snow_beside_course(SNOW_BANK_FT / 2.0);
        assert!(half > SNOW_TRACK_SHARE && half < SNOW_BANK_SHARE);
        near(snow_beside_course(SNOW_BANK_FT), SNOW_BANK_SHARE, 1e-9);
        near(snow_beside_course(2.0 * SNOW_BANK_FT), 1.0, 1e-9);
        assert_eq!(snow_beside_course(500.0), 1.0);
        assert_eq!(snow_beside_course(f64::INFINITY), 1.0);
        let mut d = -5.0;
        while d < 40.0 {
            assert!((snow_beside_course(d + 0.25) - snow_beside_course(d)).abs() < 0.05, "at {d}");
            d += 0.25;
        }
    }

    #[test]
    fn the_depth_on_real_shapes() {
        let mut heights = vec![0u8; CELLS];
        for row in 0..GRID {
            for col in 0..GRID {
                heights[row * GRID + col] = if col < 100 {
                    30
                } else if col < 140 {
                    (30 + (col - 100) * 6) as u8
                } else if col < 142 {
                    (30 + 240 - (col - 140) * 100) as u8
                } else {
                    30
                };
            }
        }
        let (ra0, mut ra1) = (vec![0u8; CELLS], vec![0u8; CELLS]);
        ra1[200 * GRID + 20] = 40;
        let calm = calm_of(&[([200.0, 0.0, 2000.0], [2400.0, 0.0, 2000.0], 40.0)]);
        let held = held_of(&ra0, &ra1);
        let snow = SnowCover::new(ground(heights), &calm, Some(&held), None);

        let open = snow.depth_at(1000.0, 6000.0, None);
        near(open, SNOW_MAX_FT * snow_drift(1000.0, 6000.0), 1e-9);
        assert!(open > 0.5 && open <= SNOW_MAX_FT);
        near(snow.depth_at(1000.0, 2000.0, None), SNOW_MAX_FT * snow_drift(1000.0, 2000.0) * SNOW_TRACK_SHARE, 1e-9);
        assert!(snow.depth_at(1000.0, 2000.0, None) < 0.2);
        near(snow.depth_at(1000.0, 2035.0, None) / snow_drift(1000.0, 2035.0), SNOW_MAX_FT * SNOW_TRACK_SHARE, 1e-6);
        near(snow.depth_at(1000.0, 2052.0, None) / snow_drift(1000.0, 2052.0), SNOW_MAX_FT * SNOW_BANK_SHARE, 0.02);
        near(snow.depth_at(1000.0, 2090.0, None) / snow_drift(1000.0, 2090.0), SNOW_MAX_FT, 1e-6);
        assert!(snow.near_course((2000.0f64 / 32.0).floor() as i64, (1000.0f64 / 32.0).floor() as i64));
        assert!(!snow.near_course(180, 30));

        let x = 120.0 * 32.0 + 16.0;
        let hill = snow.depth_at(x, 6000.0, None) / snow_drift(x, 6000.0);
        assert!(hill > 0.1 && hill < SNOW_MAX_FT * 0.8, "hillside {hill}");
        near(hill, SNOW_MAX_FT * snow_hold(12.0 / 32.0), 0.02);
        assert_eq!(snow.depth_at(140.0 * 32.0 + 16.0, 6000.0, None), 0.0);
        near(snow.depth_at(x, 6000.0, Some(12.0 / 32.0)), snow.depth_at(x, 6000.0, None), 0.02);
        assert_eq!(snow.depth_at(1000.0, 6000.0, Some(5.0)), 0.0);

        assert_eq!(snow.depth_at(20.0 * 32.0 + 16.0, 200.0 * 32.0 + 16.0, None), 0.0);
        assert_eq!(snow.depth_at(20.0 * 32.0, 200.0 * 32.0, None), 0.0);
        assert!(snow.depth_at(22.0 * 32.0 + 16.0, 200.0 * 32.0 + 16.0, None) > 0.4);
        assert_eq!(snow.depth_at(1000.0 + 8192.0, 6000.0 - 8192.0, None), open);
    }

    #[test]
    fn a_ground_boxs_top_along_the_course_is_the_course() {
        let (mut ra0, mut ra1) = (vec![0u8; CELLS], vec![0u8; CELLS]);
        for cell in [(2000 / 32) * GRID + 31, 180 * GRID + 30] {
            ra0[cell] = 60;
            ra1[cell] = 65;
        }
        let calm = calm_of(&[([200.0, 0.0, 2000.0], [2400.0, 0.0, 2000.0], 40.0)]);
        let held = held_of(&ra0, &ra1);
        let snow = SnowCover::new(ground(vec![30; CELLS]), &calm, Some(&held), None);
        assert_eq!(snow.depth_at(31.0 * 32.0 + 16.0, 2000.0, None), 0.0);
        assert_eq!(snow.course_share_at(31.0 * 32.0 + 16.0, 2000.0), SNOW_TRACK_SHARE);
        near(snow.course_share_at(1000.0, 2052.0), snow_beside_course(52.0 - 36.0), 1e-4);
        assert_eq!(snow.course_share_at(30.0 * 32.0 + 16.0, 180.0 * 32.0 + 16.0), 1.0);
        assert_eq!(snow.course_share_at(31.0 * 32.0 + 16.0 + 8192.0, 2000.0 - 8192.0), SNOW_TRACK_SHARE);
    }

    #[test]
    fn under_a_bridge_no_snow_lies_and_it_comes_in_a_little_under_the_edge() {
        let deck = [960.0, 60.0, -960.0, 1280.0, 60.0, -960.0, 1280.0, 60.0, -1120.0, 960.0, 60.0, -1120.0];
        let idx = [0, 1, 2, 0, 2, 3];
        let cover = build_cover_map(&[CoverShape { positions: &deck, indices: Some(&idx), matrix: None }], GROUND_MAP_SIDE);
        let shelter = build_shelter_map(&cover, ground(vec![10; CELLS]), GROUND_MAP_SIDE).unwrap();
        let snow = SnowCover::new(ground(vec![10; CELLS]), &[], None, Some(&shelter));
        let bare = SnowCover::new(ground(vec![10; CELLS]), &[], None, None);
        assert_eq!(snow.depth_at(1120.0, 1040.0, None), 0.0);
        assert_eq!(snow.depth_at(2000.0, 2000.0, None), bare.depth_at(2000.0, 2000.0, None));
        let edge = snow.depth_at(960.0, 1040.0, None);
        assert!(edge > 0.0 && edge < bare.depth_at(960.0, 1040.0, None), "edge {edge}");
    }

    #[test]
    fn with_nothing_but_the_ground_snow_lies_by_slope_and_drift_alone() {
        let snow = SnowCover::new(ground(vec![10; CELLS]), &[], None, None);
        near(snow.depth_at(3000.0, 3000.0, None), SNOW_MAX_FT * snow_drift(3000.0, 3000.0), 1e-9);
        assert!(!snow.near_course(10, 10));
    }

    #[test]
    fn the_snow_line_wanders() {
        assert_eq!(SNOW_LINE.shows_from_ft, 0.05);
        assert_eq!(SNOW_LINE.shows_to_ft, 0.36);
        for wander in [0.0, 0.3, 1.0] {
            assert!(snow_shows(0.7, wander, 1.0));
            assert!(!snow_shows(0.04, wander, 1.0));
        }
        assert!(snow_shows(0.25, 0.2, 1.0));
        assert!(!snow_shows(0.25, 0.8, 1.0));
        const { assert!(SNOW_MAX_FT * 0.44 > SNOW_LINE.shows_to_ft) };
        let road = SNOW_MAX_FT * SNOW_TRACK_SHARE;
        for wander in [0.0, 0.5, 1.0] {
            assert!(!snow_shows(road, wander, 1.0));
        }
        assert!(road + SNOW_LINE.soft_depth_ft > SNOW_LINE.shows_from_ft && road + SNOW_LINE.soft_depth_ft < SNOW_LINE.shows_to_ft);
        for down in [0.1, 0.3, 0.6, 1.0] {
            assert!(snow_shows(0.3, 0.2, down), "with {down} down");
            assert!(!snow_shows(0.25, 0.8, down), "with {down} down");
        }
        assert_eq!(SNOW_LINE.creeps_until, 0.1);
        assert!(!snow_shows(0.3, 0.2, 0.02));
        assert!(snow_shows(1.3, 0.2, 0.02));
        assert!(!snow_shows(1.3, 0.2, 0.0));
        const { assert!(SNOW_LINE.wander_ft / 4.0 > 30.0 && SNOW_LINE.fray_ft < SNOW_LINE.wander_ft / 10.0) };
        const { assert!(SNOW_LINE.damp > 0.0 && SNOW_LINE.damp < 0.5 && SNOW_LINE.fray_depth_ft < SNOW_LINE.shows_to_ft) };
    }
}
