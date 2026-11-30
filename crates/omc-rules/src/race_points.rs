//! The points a race gives, ported from OpenMTM2 `src/game/race-points.js` (MONSTER_EXE_ANALYSIS.md 6.6,
//! `0x4192c0`): a base for the place, and in a race of more than one lap 100 more for the one fastest lap (a tie gives
//! none) and a share of 100 for the laps led. Also Community Patch 4's series tables (CP4_ENGINE_UPDATES.md 9.4).

pub const PLACE_POINTS: [u32; 8] = [900, 700, 500, 400, 300, 200, 150, 100];
pub const CLASSIC_PLACE_POINTS_16: [u32; 16] = [900, 700, 500, 400, 300, 200, 150, 100, 80, 70, 60, 50, 40, 30, 20, 10];
pub const CHAMPIONSHIP_POINTS_8: [u32; 8] = [10, 8, 6, 5, 4, 3, 2, 1];
pub const CHAMPIONSHIP_POINTS_16: [u32; 16] = [25, 20, 15, 13, 12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1];

/// A series round's points for a place (1 first): `scoring` 0 classic, 1 championship; `drags16` the 16-truck table.
pub fn series_place_points(place: u32, scoring: u8, drags16: bool) -> u32 {
    let table: &[u32] = if scoring == 1 {
        if drags16 {
            &CHAMPIONSHIP_POINTS_16
        } else {
            &CHAMPIONSHIP_POINTS_8
        }
    } else {
        &CLASSIC_PLACE_POINTS_16
    };
    place.checked_sub(1).and_then(|i| table.get(i as usize)).copied().unwrap_or(0)
}

/// A row: its place, fastest lap in seconds (0 none) and the laps it finished first (`None`: an old replay's row,
/// read as the winner having led one).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PointsRow {
    pub place: u32,
    pub best: f64,
    pub led: Option<u32>,
}

/// `racePoints`: the points for each row, in row order.
pub fn race_points(rows: &[PointsRow], laps: u32) -> Vec<u32> {
    let times: Vec<f64> = rows.iter().map(|r| if r.best > 0.0 { r.best } else { f64::INFINITY }).collect();
    let fastest = times.iter().copied().fold(f64::INFINITY, f64::min);
    let fastest_count = times.iter().filter(|&&t| t == fastest).count();
    rows.iter()
        .enumerate()
        .map(|(i, row)| {
            let mut points = row.place.checked_sub(1).and_then(|k| PLACE_POINTS.get(k as usize)).copied().unwrap_or(0);
            if laps > 1 {
                if fastest.is_finite() && fastest_count == 1 && times[i] == fastest {
                    points += 100;
                }
                let led = row.led.unwrap_or(if row.place == 1 { 1 } else { 0 });
                points += if led >= laps { 100 } else { (100 / laps) * led };
            }
            points
        })
        .collect()
}

#[cfg(test)]
mod tests {
    // OpenMTM2 tests/race-points.test.mjs.
    use super::*;

    fn r(place: u32, best: f64) -> PointsRow {
        PointsRow { place, best, led: None }
    }
    fn l(place: u32, best: f64, led: u32) -> PointsRow {
        PointsRow { place, best, led: Some(led) }
    }

    #[test]
    fn a_two_lap_race() {
        assert_eq!(race_points(&[r(1, 184.23), r(2, 223.25), r(3, 227.51), r(4, 227.17)], 2), [1050, 700, 500, 400]);
    }

    #[test]
    fn a_single_lap_race() {
        assert_eq!(race_points(&[r(1, 320.0), r(2, 330.0)], 1), [900, 700]);
    }

    #[test]
    fn the_fastest_lap_bonus() {
        assert_eq!(race_points(&[r(1, 200.0), r(2, 190.0)], 3), [933, 800]);
        assert_eq!(race_points(&[r(1, 200.0), r(2, 200.0)], 3), [933, 700]);
        assert_eq!(race_points(&[r(1, 0.0), r(9, 0.0)], 3), [933, 0]);
    }

    #[test]
    fn laps_led() {
        assert_eq!(race_points(&[l(1, 200.0, 2), l(2, 210.0, 1)], 3), [900 + 100 + 66, 700 + 33]);
        assert_eq!(race_points(&[l(1, 200.0, 3), l(2, 210.0, 0)], 3), [1100, 700]);
        assert_eq!(race_points(&[l(1, 210.0, 0), l(2, 200.0, 4)], 5), [900, 700 + 100 + 80]);
    }

    #[test]
    fn series_tables() {
        assert_eq!(series_place_points(9, 0, false), 80);
        assert_eq!(series_place_points(1, 1, false), 10);
        assert_eq!(series_place_points(1, 1, true), 25);
        assert_eq!(series_place_points(17, 0, false), 0);
    }
}
