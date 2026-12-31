//! Community Patch 3's racing line as Community Patch 4 beta 0.54 hotfix 4 draws it (docs/CP4_EXE_ANALYSIS.md 21.5 in
//! OpenMTM2; CP3_EXE_ANALYSIS.md 7), as points (render/race-line.js draws them). Ports OpenMTM2 `src/game/race-line.js`.

use crate::line_ground::Footing;

/// `RACE_LINE_PIECE_FT`, `RACE_LINE_MAX_PIECES`, `RACE_LINE_LIFT_FT`, `RACE_LINE_REACH_FT`.
pub const PIECE_FT: f64 = 24.0;
pub const MAX_PIECES: usize = 128;
pub const LIFT_FT: f64 = 0.35;
pub const REACH_FT: f64 = 900.0;
/// The game keeps at most this many points (two a straight; `RACE_LINE_MAX_POINTS`).
pub const MAX_POINTS: usize = 512;

/// A course entry: its ends (game feet, y the course's own height) and its type, None where the course gives none.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LineStraight {
    pub start_ft: [f64; 3],
    pub end_ft: [f64; 3],
    pub ctype: Option<i32>,
}

/// A sample of the line: the height there, and what it stands on where gaps are bridged (CP4 beta 0.56), else None.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LineSample {
    pub height: f64,
    pub footing: Option<Footing>,
}

impl From<f64> for LineSample {
    fn from(height: f64) -> LineSample {
        LineSample { height, footing: None }
    }
}

/// CP4 beta 0.56 (`bridgeGap`): the line went from the deck at sample `from` to the one at the last sample without
/// coming down between. What lies more than 1 ft under both is a gap: the line goes straight across it.
fn bridge_gap(samples: &mut [[f64; 3]], from: usize) {
    let to = samples.len() - 1;
    let (a, b) = (samples[from][1], samples[to][1]);
    let under = a.min(b) - 1.0;
    for i in from + 1..to {
        if samples[i][1] < under {
            samples[i][1] = a + ((b - a) * (i - from) as f64) / (to - from) as f64;
        }
    }
}

/// Line-segment pairs (game feet): a line from each straight's start to its end and on to the next straight's start,
/// the last back to the first, each cut into `1 + trunc(length / 24)` pieces (at most 128), every end 0.35 ft over the
/// height found there (`raceLinePoints`). `height(x, z, c)` gives it, `c` the course's own height at that point; it is
/// asked for every sample in order twice round the course, the first time to settle its state (CP4's cached heights),
/// so it may keep one (crate::surface_models `LineHeights`). Its last argument is the feet from the line's sample
/// before (0 at a line's start).
pub fn race_line_points(straights: &[LineStraight], height: &mut dyn FnMut(f64, f64, f64, f64) -> LineSample) -> Vec<[f64; 3]> {
    let mut pts: Vec<[f64; 3]> = Vec::new();
    for s in straights {
        // The course's straights: entries of type 1 (course-shape.js `courseSegments` reads them the same way).
        if s.ctype.is_some_and(|t| t != 1) {
            continue;
        }
        if pts.len() + 2 > MAX_POINTS {
            break;
        }
        pts.push(s.start_ft);
        pts.push(s.end_ft);
    }
    if pts.len() < 2 {
        return Vec::new();
    }
    let lines: Vec<([f64; 3], [f64; 3], usize)> = (0..pts.len())
        .map(|i| {
            let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
            let length = (b[0] - a[0]).hypot(b[2] - a[2]);
            (a, b, MAX_PIECES.min(1 + (length / PIECE_FT).trunc() as usize))
        })
        .collect();
    let sample_all = |height: &mut dyn FnMut(f64, f64, f64, f64) -> LineSample| -> Vec<[f64; 3]> {
        // Every sample of the course in order, and the last one on a box or a ramp since the line was on the terrain.
        let mut all: Vec<[f64; 3]> = Vec::new();
        let mut deck: Option<usize> = None;
        for &(a, b, pieces) in &lines {
            let dist = (b[0] - a[0]).hypot(b[2] - a[2]) / pieces as f64;
            for k in 0..=pieces {
                let t = k as f64 / pieces as f64;
                let (x, z, c) = (a[0] + (b[0] - a[0]) * t, a[2] + (b[2] - a[2]) * t, a[1] + (b[1] - a[1]) * t);
                let s = height(x, z, c, if k == 0 { 0.0 } else { dist });
                all.push([x, s.height, z]);
                match s.footing {
                    Some(Footing::Terrain) => deck = None,
                    Some(Footing::Box) => {
                        if let Some(from) = deck {
                            bridge_gap(&mut all, from);
                        }
                        deck = Some(all.len() - 1);
                    }
                    Some(Footing::Air) | None => {}
                }
            }
        }
        for p in &mut all {
            p[1] += LIFT_FT;
        }
        all
    };
    sample_all(height);
    let samples = sample_all(height);
    let (mut out, mut at) = (Vec::new(), 0);
    for (_, _, pieces) in &lines {
        for w in samples[at..=at + pieces].windows(2) {
            out.extend_from_slice(w);
        }
        at += pieces + 1;
    }
    out
}

#[cfg(test)]
mod tests {
    // OpenMTM2 tests/race-line.test.mjs, and tests/cp4-054-hotfix4.test.mjs's racing line cases without a mesh (its
    // heights on a mesh of surface models are omc-assets tests/cp4_054_hotfix4.rs).
    use super::*;
    use crate::surface_models::LineHeights;

    fn s(start: [f64; 3], end: [f64; 3]) -> LineStraight {
        LineStraight { start_ft: start, end_ft: end, ctype: None }
    }

    #[test]
    fn the_racing_line_cuts_each_line_into_24_ft_pieces_at_most_128_lifted_over_the_height_found() {
        // One straight: out to its end and back to its start, 5 pieces each way.
        let pts = race_line_points(&[s([0.0; 3], [100.0, 0.0, 0.0])], &mut |_, _, _, _| 10.0.into());
        assert_eq!(pts.len(), 2 * 10);
        assert_eq!(pts[0], [0.0, 10.35, 0.0]);
        assert_eq!(pts[9], [100.0, 10.35, 0.0]);
        assert_eq!(race_line_points(&[s([0.0; 3], [10000.0, 0.0, 0.0])], &mut |_, _, _, _| 0.0.into()).len(), 2 * 2 * 128);
    }

    #[test]
    fn the_height_is_asked_with_the_courses_own_height_there_twice_round_the_course() {
        let mut asked = Vec::new();
        race_line_points(&[s([0.0, 10.0, 0.0], [24.0, 34.0, 0.0])], &mut |_, _, c, _| {
            asked.push(c);
            0.0.into()
        });
        // Two lines of two pieces, three samples each, two passes.
        assert_eq!(asked.len(), 2 * 2 * 3);
        assert_eq!(asked[..6], [10.0, 22.0, 34.0, 34.0, 22.0, 10.0]);
    }

    #[test]
    fn a_closed_line_through_the_straights_ends_at_most_128_pieces_a_line() {
        assert_eq!(MAX_PIECES, 128);
        let ground = |_: f64, _: f64| 10.0;
        let line = |straights: &[LineStraight]| {
            let mut h = LineHeights::new(&ground, None);
            race_line_points(straights, &mut |x, z, c, d| h.sample(x, z, c, d))
        };
        let pts = line(&[s([0.0; 3], [100.0, 0.0, 0.0])]);
        // 100 ft out and 100 ft back: 5 pieces each way, 0.35 ft over the ground.
        assert_eq!(pts.len(), 2 * 10);
        assert_eq!(pts[0], [0.0, 10.35, 0.0]);
        assert_eq!(pts[9], [100.0, 10.35, 0.0]);
        assert_eq!(*pts.last().unwrap(), [0.0, 10.35, 0.0]);
        // Two straights: the chord from the first's end to the second's start is drawn too.
        let two = line(&[s([0.0; 3], [48.0, 0.0, 0.0]), s([48.0, 0.0, 48.0], [0.0, 0.0, 48.0])]);
        assert_eq!(two.len(), 2 * 3 * 4);
        assert_eq!(line(&[s([0.0; 3], [10000.0, 0.0, 0.0])]).len(), 2 * 2 * 128);
        // A course entry of another type is not a straight.
        let other = LineStraight { ctype: Some(2), ..s([0.0; 3], [100.0, 0.0, 0.0]) };
        assert!(race_line_points(&[other], &mut |x, z, _, _| ground(x, z).into()).is_empty());
    }
}
