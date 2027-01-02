//! The Hall of Fame, ported from OpenMTM2 `src/game/hall-of-fame.js`, extended for OMC: every result is kept (no
//! top-ten cut-off), kept in the JSON OpenMTM2 stores (`userdata/hall.json`). Boards rank races by fastest lap, lowest
//! first; old entries without a saved lap fall back to race time (or points for a Summit Rumble), and tournament
//! boards stay ranked by points.

use serde::{Deserialize, Serialize};
use serde_json::Value;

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
    /// The key of this entry's saved replay of the human-driven truck: a file under the player's data,
    /// absent for results without one (imported boards, races before the option was on).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replay: Option<String>,
}

impl HallEntry {
    /// Whether this is a Time Attack best-lap entry (banked from the extension rather than a race).
    pub fn is_time_attack(&self) -> bool {
        self.mode == "timeattack"
    }

    /// The laps a live ghost race against this entry runs: Time Attack keeps running until End Race, any other
    /// entry runs the recorded race's laps.
    pub fn ghost_race_laps(&self) -> u32 {
        if self.is_time_attack() { crate::extensions::time_attack::TIME_ATTACK_LAPS } else { self.laps.max(1) as u32 }
    }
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

/// A recorded fast lap, when the entry has one (old imported entries and tournaments have none).
fn fast_lap(e: &HallEntry) -> Option<f64> {
    (e.fastest_lap.is_finite() && e.fastest_lap > 0.0).then_some(e.fastest_lap)
}

/// Whether `a` beats `b`: lower fastest lap wins; entries without a saved lap keep the old order (more points in a
/// Summit Rumble or a tournament, lower race time otherwise).
pub fn beats(a: &HallEntry, b: &HallEntry) -> bool {
    match (fast_lap(a), fast_lap(b)) {
        (Some(x), Some(y)) => x < y,
        (Some(_), None) => true,
        (None, Some(_)) => false,
        (None, None) => {
            if a.mode == "summit" || a.mode == TOURNAMENT_MODE {
                a.points > b.points
            } else {
                a.time < b.time
            }
        }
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

/// A key for an entry's saved replay: a stable hash of the result, numbered when an entry already uses it, so two
/// identical results keep their own replays. Pure; the app writes the file under the player's data.
pub fn replay_id(entry: &HallEntry, hall: &Hall) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |bytes: &[u8]| {
        for &b in bytes {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    for s in [&entry.name, &entry.truck, &entry.track, &entry.track_name, &entry.mode, &entry.date] {
        eat(s.as_bytes());
        eat(&[0]);
    }
    for n in [entry.difficulty as f64, entry.laps as f64, entry.points, entry.time, entry.fastest_lap] {
        eat(&n.to_bits().to_le_bytes());
    }
    let base = format!("{h:016x}");
    let taken = |id: &str| hall.entries.iter().any(|e| e.replay.as_deref() == Some(id));
    if !taken(&base) {
        return base;
    }
    (2u32..).map(|n| format!("{base}-{n}")).find(|id| !taken(id)).expect("a free replay key")
}

/// The replay keys the Hall currently references (`replay_id` of saved entries): stale files are pruned to these.
pub fn replay_keys(hall: &Hall) -> Vec<String> {
    hall.entries.iter().filter_map(|e| e.replay.clone()).collect()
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

/// `addEntry`: the result's rank (1 is best) among the track's entries; every result is kept (no top-ten
/// cut-off, so the board grows with every race).
pub fn add_entry(hall: &mut Hall, entry: HallEntry) -> Option<usize> {
    let mut board: Vec<HallEntry> = top_for(hall, &entry.track, &entry.mode).into_iter().cloned().collect();
    // A new result goes after any it only ties, so the earlier one keeps its place.
    let rank = board.iter().position(|e| beats(&entry, e)).map(|i| i + 1).unwrap_or(board.len() + 1);
    let (track, mode) = (entry.track.clone(), entry.mode.clone());
    board.insert(rank - 1, entry);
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
            replay: None,
        }
    }

    #[test]
    fn races_rank_by_fastest_lap_and_every_result_is_kept() {
        let mut hall = empty_hall();
        let mut a = entry("A", "TPARK.SIT", "circuit", 0.0, 100.0);
        a.fastest_lap = 25.0;
        let mut b = entry("B", "TPARK.SIT", "circuit", 0.0, 90.0);
        b.fastest_lap = 20.0;
        let mut c = entry("C", "TPARK.SIT", "circuit", 0.0, 100.0);
        c.fastest_lap = 25.0;
        assert_eq!(add_entry(&mut hall, a), Some(1));
        assert_eq!(add_entry(&mut hall, b), Some(1));
        assert_eq!(add_entry(&mut hall, c), Some(3), "a tie goes after the earlier entry");
        let names: Vec<_> = top_for(&hall, "TPARK.SIT", "circuit").iter().map(|e| e.name.clone()).collect();
        assert_eq!(names, ["B", "A", "C"]);
        // No top-ten cut-off: every race stays, even the slowest lap.
        for i in 0..15 {
            let mut e = entry(&format!("X{i}"), "TPARK.SIT", "circuit", 0.0, 50.0 + i as f64);
            e.fastest_lap = 40.0 + i as f64;
            assert!(add_entry(&mut hall, e).is_some());
        }
        assert_eq!(top_for(&hall, "TPARK.SIT", "circuit").len(), 18);
        let mut slow = entry("Slow", "TPARK.SIT", "circuit", 0.0, 500.0);
        slow.fastest_lap = 999.0;
        assert_eq!(add_entry(&mut hall, slow), Some(19));
        assert_eq!(top_for(&hall, "TPARK.SIT", "circuit").len(), 19);
        assert_eq!(add_entry(&mut hall, entry("A", "OTHER.SIT", "circuit", 0.0, 500.0)), Some(1));
    }

    #[test]
    fn rumbles_and_older_entries_fall_back_when_no_lap_was_saved() {
        let mut hall = empty_hall();
        let mut a = entry("A", "TPARK.SIT", "summit", 120.0, 300.0);
        a.fastest_lap = 0.0;
        let mut b = entry("B", "TPARK.SIT", "summit", 200.0, 300.0);
        b.fastest_lap = 0.0;
        add_entry(&mut hall, a);
        assert_eq!(add_entry(&mut hall, b), Some(1));
        assert_eq!(add_entry(&mut hall, entry("A", "TPARK.SIT", "circuit", 0.0, 10.0)), Some(1));
        let points: Vec<_> = top_for(&hall, "TPARK.SIT", "summit").iter().map(|e| e.points).collect();
        assert_eq!(points, [200.0, 120.0]);
        // A Summit entry with a saved fast lap ranks by that lap.
        let mut c = entry("C", "TPARK.SIT", "summit", 50.0, 300.0);
        c.fastest_lap = 18.0;
        assert_eq!(add_entry(&mut hall, c), Some(1));
        // Circuit entries without a lap keep the old total-time fallback.
        let mut old_a = entry("Old A", "OLD.SIT", "circuit", 0.0, 100.0);
        old_a.fastest_lap = 0.0;
        let mut old_b = entry("Old B", "OLD.SIT", "circuit", 0.0, 90.0);
        old_b.fastest_lap = 0.0;
        add_entry(&mut hall, old_a);
        assert_eq!(add_entry(&mut hall, old_b), Some(1));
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

    #[test]
    fn replay_keys_are_stable_and_unique_and_optional_in_json() {
        let mut hall = empty_hall();
        let mut e = entry("A", "TPARK.SIT", "circuit", 0.0, 100.0);
        assert!(serde_json::to_value(&e).unwrap().get("replay").is_none());
        let key = replay_id(&e, &hall);
        e.replay = Some(key.clone());
        assert_eq!(replay_id(&e, &empty_hall()), key);
        add_entry(&mut hall, e.clone());
        let mut same = e.clone();
        same.replay = None;
        assert_eq!(replay_id(&same, &hall), format!("{key}-2"));
        assert_eq!(replay_keys(&hall), vec![key]);
        let back: HallEntry = serde_json::from_str(r#"{"name":"A","track":"T","points":0,"time":1}"#).unwrap();
        assert_eq!(back.replay, None);
    }
}
