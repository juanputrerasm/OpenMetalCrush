//! The Hall of Fame, ported from OpenMTM2 `src/game/hall-of-fame.js`: the best results per track and mode, kept as the
//! JSON OpenMTM2 stores (`userdata/hall.json`). Circuit and Rally entries rank by race time, lowest first; Summit
//! Rumbles and tournaments by points, highest first.

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const ENTRIES_PER_TRACK: usize = 10;
/// A tournament's board: its mode, and the key it is kept under in place of a track's file.
pub const TOURNAMENT_MODE: &str = "tournament";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HallEntry {
    pub name: String,
    #[serde(default)]
    pub truck: String,
    pub track: String,
    #[serde(default)]
    pub track_name: String,
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub difficulty: i32,
    #[serde(default)]
    pub laps: i32,
    pub points: f64,
    pub time: f64,
    #[serde(default)]
    pub fastest_lap: f64,
    #[serde(default)]
    pub date: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hall {
    pub version: u32,
    pub entries: Vec<HallEntry>,
}

pub fn empty_hall() -> Hall {
    Hall { version: 1, entries: Vec::new() }
}

/// `normalizeHall`: the entries that have a track, a name, a time and points.
pub fn normalize_hall(raw: Option<&Value>) -> Hall {
    let entries = raw
        .and_then(|r| r.get("entries"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|e| e.get("track").is_some_and(Value::is_string) && e.get("name").is_some_and(Value::is_string))
        .filter(|e| e.get("time").and_then(Value::as_f64).is_some_and(f64::is_finite) && e.get("points").and_then(Value::as_f64).is_some_and(f64::is_finite))
        .filter_map(|e| serde_json::from_value(e.clone()).ok())
        .collect();
    Hall { version: 1, entries }
}

pub fn tournament_key(name: &str) -> String {
    format!("TOURNAMENT:{}", name.trim().to_uppercase())
}

/// Whether `a` beats `b`: lower time in a race, more points in a Rumble or a tournament.
pub fn beats(a: &HallEntry, b: &HallEntry) -> bool {
    if a.mode == "summit" || a.mode == TOURNAMENT_MODE {
        a.points > b.points
    } else {
        a.time < b.time
    }
}

/// The tournaments that have a board, `(key, name)`, by name.
pub fn tournament_boards(hall: &Hall) -> Vec<(String, String)> {
    let mut seen: Vec<(String, String)> = Vec::new();
    for e in hall.entries.iter().filter(|e| e.mode == TOURNAMENT_MODE) {
        if !seen.iter().any(|(k, _)| *k == e.track) {
            let name = if e.track_name.is_empty() { e.track.clone() } else { e.track_name.clone() };
            seen.push((e.track.clone(), name));
        }
    }
    seen.sort_by(|a, b| a.1.cmp(&b.1));
    seen
}

/// The entries of one track and mode, best first (a stable sort: ties keep their order).
pub fn top_for<'a>(hall: &'a Hall, track: &str, mode: &str) -> Vec<&'a HallEntry> {
    let mut board: Vec<&HallEntry> = hall.entries.iter().filter(|e| e.track == track && e.mode == mode).collect();
    board.sort_by(|a, b| {
        if beats(a, b) {
            std::cmp::Ordering::Less
        } else if beats(b, a) {
            std::cmp::Ordering::Greater
        } else {
            std::cmp::Ordering::Equal
        }
    });
    board
}

/// `addEntry`: the result's rank (1 is best) among the track's kept entries, or `None` when it did not make the top
/// ten (and is not stored).
pub fn add_entry(hall: &mut Hall, entry: HallEntry) -> Option<usize> {
    let mut board: Vec<HallEntry> = top_for(hall, &entry.track, &entry.mode).into_iter().cloned().collect();
    // A new result goes after any it only ties, so the earlier one keeps its place.
    let rank = board.iter().position(|e| beats(&entry, e)).map(|i| i + 1).unwrap_or(board.len() + 1);
    if rank > ENTRIES_PER_TRACK {
        return None;
    }
    let (track, mode) = (entry.track.clone(), entry.mode.clone());
    board.insert(rank - 1, entry);
    board.truncate(ENTRIES_PER_TRACK);
    hall.entries.retain(|e| !(e.track == track && e.mode == mode));
    hall.entries.extend(board);
    Some(rank)
}

#[cfg(test)]
mod tests {
    // OpenMTM2 tests/profile-hall.test.mjs.
    use super::*;
    use serde_json::json;

    fn entry(name: &str, track: &str, mode: &str, points: f64, time: f64) -> HallEntry {
        HallEntry {
            name: name.into(),
            truck: "BIGFOOT.TRK".into(),
            track: track.into(),
            track_name: "Farm Road 29".into(),
            mode: mode.into(),
            difficulty: 1,
            laps: 3,
            points,
            time,
            fastest_lap: 30.0,
            date: "2026-10-04".into(),
        }
    }

    #[test]
    fn races_rank_by_lowest_time_ten_per_track() {
        let mut hall = empty_hall();
        assert_eq!(add_entry(&mut hall, entry("A", "TPARK.SIT", "circuit", 0.0, 100.0)), Some(1));
        assert_eq!(add_entry(&mut hall, entry("B", "TPARK.SIT", "circuit", 0.0, 90.0)), Some(1));
        assert_eq!(add_entry(&mut hall, entry("C", "TPARK.SIT", "circuit", 0.0, 100.0)), Some(3));
        let names: Vec<_> = top_for(&hall, "TPARK.SIT", "circuit").iter().map(|e| e.name.clone()).collect();
        assert_eq!(names, ["B", "A", "C"]);
        for i in 0..10 {
            add_entry(&mut hall, entry(&format!("X{i}"), "TPARK.SIT", "circuit", 0.0, 50.0 + i as f64));
        }
        assert_eq!(top_for(&hall, "TPARK.SIT", "circuit").len(), 10);
        assert_eq!(add_entry(&mut hall, entry("A", "TPARK.SIT", "circuit", 0.0, 500.0)), None);
        assert_eq!(add_entry(&mut hall, entry("A", "OTHER.SIT", "circuit", 0.0, 500.0)), Some(1));
    }

    #[test]
    fn rumbles_rank_by_points() {
        let mut hall = empty_hall();
        add_entry(&mut hall, entry("A", "TPARK.SIT", "summit", 120.0, 300.0));
        assert_eq!(add_entry(&mut hall, entry("B", "TPARK.SIT", "summit", 200.0, 300.0)), Some(1));
        assert_eq!(add_entry(&mut hall, entry("A", "TPARK.SIT", "circuit", 0.0, 10.0)), Some(1));
        let points: Vec<_> = top_for(&hall, "TPARK.SIT", "summit").iter().map(|e| e.points).collect();
        assert_eq!(points, [200.0, 120.0]);
        let raw = json!({ "entries": [{ "nope": 1 }, serde_json::to_value(entry("A", "T.SIT", "circuit", 0.0, 1.0)).unwrap()] });
        assert_eq!(normalize_hall(Some(&raw)).entries.len(), 1);
    }

    #[test]
    fn tournament_boards_by_name() {
        let mut hall = empty_hall();
        let mut e = entry("A", &tournament_key(" triathlon "), TOURNAMENT_MODE, 500.0, 0.0);
        e.track_name = "Triathlon".into();
        add_entry(&mut hall, e);
        assert_eq!(tournament_boards(&hall), vec![("TOURNAMENT:TRIATHLON".to_string(), "Triathlon".to_string())]);
    }
}
