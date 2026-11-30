//! The Winner's Circle's cells and the crowd, ported from OpenMTM2 `src/ui/screens/results.js` (`winnerCells`,
//! `crowdCheers`): the seven columns RESULTS.BMP paints the headings of (MONSTER_EXE_ANALYSIS.md 6).

use crate::race_setup::{format_race_time, ordinal};

pub const DIFFICULTIES: [&str; 3] = ["Rookie", "Intermediate", "Professional"];

/// A results row, as the race hands it over.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ResultRow {
    pub place: u32,
    pub name: String,
    pub truck_name: String,
    /// The truck's file (the previews).
    pub file: String,
    pub player: bool,
    pub score: f64,
    pub finished: bool,
    pub race_time: f64,
    pub laps: u32,
    pub best: f64,
    pub led: u32,
    pub dq: bool,
    pub rerun: bool,
    pub penalty_ms: f64,
    pub lost_on_penalties: bool,
    /// Left to the autopilot (Leave and watch).
    pub left: bool,
    /// An extension's score as shown (race-loader.js `result`'s `scoreText`: Freestyle's one decimal).
    pub score_text: Option<String>,
    /// An extension's lines under the table (`detail`: Freestyle's categories).
    pub detail: Vec<String>,
}

/// `winnerCells`: place, name, truck, skill, points, time (or laps run), fast lap. An extension race (`extension`)
/// shows its score and its result time, and no fast lap.
pub fn winner_cells(row: &ResultRow, summit: bool, extension: bool, laps: u32, difficulty: i32, points: Option<u32>) -> [String; 7] {
    let skill = usize::try_from(difficulty).ok().and_then(|d| DIFFICULTIES.get(d)).unwrap_or(&DIFFICULTIES[1]);
    let pts = match &row.score_text {
        Some(text) => text.clone(),
        None if summit || extension => (row.score.round() as i64).to_string(),
        None => points.map(|p| p.to_string()).unwrap_or_default(),
    };
    let time = if extension {
        format_race_time(row.race_time)
    } else if summit {
        format_race_time(laps as f64 * 60.0)
    } else if row.rerun {
        "Rerun".into()
    } else if row.dq {
        "DQ".into()
    } else if row.finished {
        format_race_time(row.race_time + row.penalty_ms / 1000.0)
    } else {
        format!("{}/{laps}", row.laps)
    };
    let best = if row.best > 0.0 && !extension { format_race_time(row.best) } else { String::new() };
    [ordinal(row.place), row.name.clone(), row.truck_name.clone(), skill.to_string(), pts, time, best]
}

/// `crowdCheers`: only when the player's own truck placed first and finished.
pub fn crowd_cheers(me: Option<&ResultRow>, summit: bool) -> bool {
    me.is_some_and(|m| m.place == 1 && !m.dq && !m.rerun && (summit || m.finished))
}

#[cfg(test)]
mod tests {
    // OpenMTM2 tests/results.test.mjs.
    use super::*;

    #[test]
    fn rows_follow_the_seven_columns() {
        let r = ResultRow { place: 1, name: "Player".into(), truck_name: "Bear Foot".into(), finished: true, race_time: 65.25, laps: 3, best: 21.5, ..Default::default() };
        assert_eq!(winner_cells(&r, false, false, 3, 2, None), ["1st", "Player", "Bear Foot", "Professional", "", "01:05.25", "00:21.50"].map(String::from));
        let s = ResultRow { place: 2, name: "Mark".into(), truck_name: "Bigfoot".into(), score: 12.0, finished: true, ..Default::default() };
        assert_eq!(winner_cells(&s, true, false, 5, 0, None), ["2nd", "Mark", "Bigfoot", "Rookie", "12", "05:00.00", ""].map(String::from));
        let u = ResultRow { place: 2, laps: 2, ..Default::default() };
        assert_eq!(winner_cells(&u, false, false, 3, 1, Some(700))[5], "2/3");
        // tests/extensions.test.mjs "the Races screen's modes and their length box": the results, the score, and the
        // game's length for the time.
        let x = ResultRow { place: 1, name: "A".into(), truck_name: "B".into(), score: 41.6, race_time: 300.0, best: 12.0, ..Default::default() };
        assert_eq!(winner_cells(&x, false, true, 1, 1, None)[4..].to_vec(), ["42", "05:00.00", ""]);
        assert!(crowd_cheers(Some(&r), false));
        assert!(!crowd_cheers(Some(&u), false));
    }
}
