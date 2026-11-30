//! Community Patch 3's racing line, as points (render/race-line.js draws them). Ports OpenMTM2 `src/game/race-line.js`.

use crate::cameras::Straight;

/// `RACE_LINE_PIECE_FT`, `RACE_LINE_MAX_PIECES`, `RACE_LINE_LIFT_FT`, `RACE_LINE_REACH_FT`.
pub const PIECE_FT: f64 = 24.0;
pub const MAX_PIECES: usize = 64;
pub const LIFT_FT: f64 = 0.35;
pub const REACH_FT: f64 = 900.0;

/// Line-segment pairs (game feet) along every straight, each cut into `1 + length / 24` pieces (at most 64), every end
/// 0.35 ft over `height_at(x, z)` (`raceLinePoints`).
pub fn race_line_points(straights: &[Straight], height_at: &dyn Fn(f64, f64) -> f64) -> Vec<[f64; 3]> {
    let mut out = Vec::new();
    for s in straights {
        let (a, b) = (s.start_ft, s.end_ft);
        let length = (b[0] - a[0]).hypot(b[2] - a[2]);
        let pieces = (1 + (length / PIECE_FT).trunc() as usize).clamp(1, MAX_PIECES);
        let at = |k: usize| {
            let t = k as f64 / pieces as f64;
            let (x, z) = (a[0] + (b[0] - a[0]) * t, a[2] + (b[2] - a[2]) * t);
            [x, height_at(x, z) + LIFT_FT, z]
        };
        for k in 0..pieces {
            out.push(at(k));
            out.push(at(k + 1));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    // tests/race-line.test.mjs
    use super::*;

    #[test]
    fn the_racing_line_cuts_a_straight_into_24_ft_pieces_at_most_64_lifted() {
        let s = |end: f64| Straight { start_ft: [0.0, 0.0, 0.0], end_ft: [end, 0.0, 0.0] };
        let pts = race_line_points(&[s(100.0)], &|_, _| 10.0);
        assert_eq!(pts.len(), 2 * 5);
        assert_eq!(pts[0], [0.0, 10.35, 0.0]);
        assert_eq!(*pts.last().unwrap(), [100.0, 10.35, 0.0]);
        assert_eq!(race_line_points(&[s(10000.0)], &|_, _| 0.0).len(), 2 * 64);
    }
}
