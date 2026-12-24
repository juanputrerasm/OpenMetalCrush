//! A tournament, as Monster Truck Madness 1 runs one, ported from OpenMTM2 `src/game/events/tournament.js`
//! (MTM1_MONSTER_EXE_ANALYSIS.md 6): a list of events on different tracks, the same drivers in each, the points of
//! every event added up, the order by the total. State and points only: the app runs the races. The file is
//! OpenPhotex's `.TRN`. The game's limits: 16 events, 1 to 20 laps for a circuit, 2, 4 or 8 trucks with a drag race.
//!
//! Community Patch 4 series (`MTM2 Series 1.0`) keep their rules in `series`; their scoring is applied by the host.

use crate::catalog::CatalogTrack;
use openphotex::mtm::series::{parse_series, write_series, Series, SeriesRound, SERIES_MAGIC};
use openphotex::mtm::trn::{parse_trn, write_trn, MtmTrn, MtmTrnEvent};
use serde::{Deserialize, Serialize};

/// What a tournament may race. A Summit Rumble since Community Patch 4 beta 0.55 hotfix 3 (CP4_EXE_ANALYSIS.md 25.3): its
/// length in minutes goes where a circuit's laps do, and it scores by place, as a race.
pub const TOURNAMENT_TYPES: [&str; 4] = ["circuit", "rally", "drag", "summit"];

/// Whether an event of this type has a length: a circuit's laps, a Rumble's minutes.
pub fn event_has_length(race_type: &str) -> bool {
    matches!(race_type, "circuit" | "summit")
}

pub const MAX_EVENTS: usize = 16;
pub const MAX_LAPS: u32 = 20;
pub const MAX_TOURNAMENTS: usize = 16;
pub const DRAG_FIELDS: [usize; 3] = [2, 4, 8];
/// A series' field: 8 entrants, 16 when drags only.
pub const SERIES_FIELD_STANDARD: usize = 8;
pub const SERIES_FIELD_DRAGS: usize = 16;

pub const DRAG_QUALIFY_POINTS: [u32; 4] = [100, 90, 80, 70];
pub const DRAG_QUALIFY_REST: u32 = 60;
pub const DRAG_WIN_POINTS: u32 = 250;
pub const DRAG_LOSS_POINTS: u32 = 200;
pub const DRAG_FASTEST_POINTS: u32 = 50;

/// The final's winner: 250 with one round, and 50 more for every round before it.
pub fn drag_final_points(rounds: u32) -> u32 {
    250 + 50 * rounds.saturating_sub(1)
}

/// A series' own rules (`tournamentFromSeries`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeriesRules {
    pub scoring: u8,
    pub format: u8,
    pub ai_speed: Option<f64>,
    pub field: f64,
    pub sonic: bool,
    pub weathers: Vec<f64>,
    pub pods: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TournamentEvent {
    pub file: String,
    pub laps: u32,
    pub name: String,
    pub race_type: Option<String>,
    pub problem: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tournament {
    pub name: String,
    pub description_file: String,
    #[serde(default)]
    pub description: String,
    pub source: Option<String>,
    pub stock: bool,
    pub has_drag: bool,
    pub events: Vec<TournamentEvent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub series: Option<SeriesRules>,
}

fn stem_of(file: &str) -> String {
    let up = file.to_uppercase();
    for ext in [".SIT", ".SI2", ".SI3"] {
        if let Some(s) = up.strip_suffix(ext) {
            return s.to_string();
        }
    }
    up
}

/// `tournamentFromTrn`: each event tied to the catalogue's track by its SIT's name; a missing track, or one with no
/// race, gives the event a `problem`.
pub fn tournament_from_trn(trn: &MtmTrn, tracks: &[CatalogTrack], source: Option<String>, stock: bool) -> Tournament {
    let events: Vec<TournamentEvent> = trn
        .events
        .iter()
        .take(MAX_EVENTS)
        .map(|e| {
            let up = e.file.to_uppercase();
            let track = tracks.iter().find(|t| t.file.to_uppercase() == up).or_else(|| tracks.iter().find(|t| stem_of(&t.file) == stem_of(&e.file)));
            let laps = match track {
                Some(t) if event_has_length(&t.race_type) => {
                    let want = if e.laps > 0.0 { e.laps as u32 } else { t.default_laps.max(1) };
                    want.clamp(1, MAX_LAPS)
                }
                _ => 0,
            };
            let problem = match track {
                None => Some(format!("{} is not installed", e.file)),
                Some(t) if t.free_roam_only || t.race_type == "freeroam" => Some(format!("{} has no race on it", t.name)),
                Some(t) if !TOURNAMENT_TYPES.contains(&t.race_type.as_str()) => Some(format!("{} is not a circuit, a rally, a Rumble or a drag strip", t.name)),
                _ => None,
            };
            TournamentEvent { file: e.file.clone(), laps, name: track.map(|t| t.name.clone()).unwrap_or_else(|| e.file.clone()), race_type: track.map(|t| t.race_type.clone()), problem }
        })
        .collect();
    let has_drag = events.iter().any(|e| e.race_type.as_deref() == Some("drag")) || (trn.has_drag && events.iter().any(|e| e.race_type.is_none()));
    Tournament { name: trn.name.clone(), description_file: trn.description_file.clone(), description: String::new(), source, stock, has_drag, events, series: None }
}

/// `trnOf`: the `.TRN` of a tournament.
pub fn trn_of(t: &Tournament) -> MtmTrn {
    MtmTrn {
        name: t.name.clone(),
        description_file: t.description_file.clone(),
        has_drag: t.events.iter().any(|e| e.race_type.as_deref() == Some("drag")),
        events: t.events.iter().map(|e| MtmTrnEvent { file: e.file.clone(), laps: if e.race_type.as_deref().is_some_and(event_has_length) { e.laps as f64 } else { 0.0 } }).collect(),
        warnings: Vec::new(),
    }
}

/// `tournamentFromSeries`: a Community Patch 4 series preset as a tournament, its rules kept in `series`.
pub fn tournament_from_series(series: &Series, tracks: &[CatalogTrack], source: Option<String>, stock: bool) -> Tournament {
    let trn = MtmTrn {
        name: series.name.clone(),
        description_file: String::new(),
        has_drag: series.format == 1,
        events: series.rounds.iter().map(|r| MtmTrnEvent { file: r.track.clone(), laps: r.laps }).collect(),
        warnings: Vec::new(),
    };
    let mut t = tournament_from_trn(&trn, tracks, source, stock);
    t.series = Some(SeriesRules {
        scoring: series.scoring,
        format: series.format,
        ai_speed: series.ai_speed,
        field: series.field,
        sonic: series.sonic,
        weathers: series.rounds.iter().map(|r| r.weather).collect(),
        pods: series.rounds.iter().map(|r| r.pod.clone()).collect(),
    });
    t.description = series.description.clone();
    t
}

/// `seriesOf`: a tournament as a Community Patch 4 series preset, for OpenPhotex's `write_series`.
pub fn series_of(t: &Tournament) -> Series {
    let s = t.series.clone().unwrap_or_default();
    Series {
        name: t.name.clone(),
        description: t.description.clone(),
        format: if s.format == 1 { 1 } else { 0 },
        scoring: if s.scoring == 1 { 1 } else { 0 },
        sonic: s.sonic,
        ai_speed: s.ai_speed,
        field: if t.series.is_some() { s.field } else { 7.0 },
        rounds: t
            .events
            .iter()
            .enumerate()
            .map(|(i, e)| SeriesRound { track: e.file.clone(), pod: s.pods.get(i).cloned().unwrap_or_default(), laps: if e.laps > 0 { e.laps as f64 } else { 1.0 }, weather: s.weathers.get(i).copied().unwrap_or(0.0) })
            .collect(),
        progress: None,
    }
}

/// `tournamentText` (app/tournament.js): the text of a tournament's file, MTM1's `.TRN`, or a Community Patch 4 series
/// for one made from a series.
pub fn tournament_text(t: &Tournament) -> String {
    match &t.series {
        Some(_) => write_series(&series_of(t)).unwrap_or_default(),
        None => write_trn(&trn_of(t)),
    }
}

/// `tournamentFromText`: a tournament read from a file's bytes (a `.TRN` or a series), or `None` when it is neither.
/// It is one of the player's own.
pub fn tournament_from_text(bytes: &[u8], tracks: &[CatalogTrack]) -> Option<Tournament> {
    let head: String = bytes.iter().take(64).map(|&c| c as char).collect();
    if head.trim_start().starts_with(SERIES_MAGIC) {
        return parse_series(bytes).ok().map(|s| tournament_from_series(&s, tracks, None, false));
    }
    let trn = parse_trn(bytes)?;
    Some(tournament_from_trn(&trn, tracks, None, false))
}

/// The file name a tournament is saved under (`Save as .TRN`): its name without the characters a file name may not
/// hold, or "tournament".
pub fn tournament_file_name(t: &Tournament) -> String {
    let kept: String = t.name.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '_' | '-')).collect();
    let kept = kept.trim();
    format!("{}.trn", if kept.is_empty() { "tournament" } else { kept })
}

/// `startProblem`: why a tournament cannot start with `field_size` drivers, or `None`.
pub fn start_problem(t: &Tournament, field_size: usize) -> Option<String> {
    if t.events.is_empty() {
        return Some("The tournament has no events.".into());
    }
    if let Some(bad) = t.events.iter().find_map(|e| e.problem.as_ref()) {
        return Some(format!("{bad}."));
    }
    if let Some(s) = &t.series {
        if s.format == 1 {
            if t.events.iter().any(|e| e.race_type.as_deref() != Some("drag")) {
                return Some("A drags-only series takes drag strips only.".into());
            }
            return (!(2..=SERIES_FIELD_DRAGS).contains(&field_size)).then(|| "A drags-only series takes 2 to 16 trucks.".into());
        }
    }
    if t.has_drag && t.series.is_none() && !DRAG_FIELDS.contains(&field_size) {
        return Some("Because of pairing requirements, a tournament with a drag race takes 2, 4 or 8 trucks.".into());
    }
    if !(1..=8).contains(&field_size) {
        return Some("A tournament takes 1 to 8 trucks.".into());
    }
    None
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FieldDriver {
    pub name: String,
    pub truck: String,
    pub player: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunEvent {
    pub file: String,
    pub laps: u32,
    pub name: String,
    pub race_type: Option<String>,
    pub weather: Option<f64>,
    pub points: Option<Vec<u32>>,
    pub skipped: bool,
}

/// A tournament under way.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    pub name: String,
    pub description_file: String,
    pub source: Option<String>,
    pub drivers: Vec<FieldDriver>,
    pub events: Vec<RunEvent>,
    pub current: usize,
    pub done: bool,
    pub scoring: Option<u8>,
    pub format: Option<u8>,
    /// The Hall of Fame rank the total took (`enterHall`), once entered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hall: Option<usize>,
}

/// `startTournament`.
pub fn start_tournament(t: &Tournament, field: Vec<FieldDriver>) -> Result<Run, String> {
    if let Some(p) = start_problem(t, field.len()) {
        return Err(p);
    }
    Ok(Run {
        name: t.name.clone(),
        description_file: t.description_file.clone(),
        source: t.source.clone(),
        drivers: field,
        events: t
            .events
            .iter()
            .enumerate()
            .map(|(i, e)| RunEvent {
                file: e.file.clone(),
                laps: e.laps,
                name: e.name.clone(),
                race_type: e.race_type.clone(),
                weather: t.series.as_ref().and_then(|s| s.weathers.get(i).copied()),
                points: None,
                skipped: false,
            })
            .collect(),
        current: 0,
        done: false,
        scoring: t.series.as_ref().map(|s| s.scoring),
        format: t.series.as_ref().map(|s| s.format),
        hall: None,
    })
}

impl Run {
    /// `currentEvent`: the event to run next, or `None` when the tournament is over.
    pub fn current_event(&self) -> Option<&RunEvent> {
        if self.done {
            None
        } else {
            self.events.get(self.current)
        }
    }

    fn settle(&mut self) {
        let next = self.events.iter().enumerate().position(|(i, e)| i >= self.current && e.points.is_none() && !e.skipped);
        self.current = next.unwrap_or(self.events.len());
        self.done = next.is_none();
    }

    /// `recordEvent`: the current event's points by driver; the next event becomes the current one.
    pub fn record_event(&mut self, points: &[i64]) -> Result<(), String> {
        if self.current_event().is_none() {
            return Err("The tournament is over.".into());
        }
        let n = self.drivers.len();
        let i = self.current;
        self.events[i].points = Some((0..n).map(|k| points.get(k).copied().unwrap_or(0).max(0) as u32).collect());
        self.current += 1;
        self.settle();
        Ok(())
    }

    /// `gotoEvent`: forward passes the events between over (they score nothing); back opens them again.
    pub fn goto_event(&mut self, index: usize) {
        let to = index.min(self.events.len());
        for (i, e) in self.events.iter_mut().enumerate() {
            if i >= to {
                e.points = None;
                e.skipped = false;
            } else if e.points.is_none() {
                e.skipped = true;
            }
        }
        self.current = to;
        self.done = to >= self.events.len();
    }

    /// `standings`: `(driver, points)`, the most points first; a tie keeps the field's order.
    pub fn standings(&self) -> Vec<(usize, u32)> {
        let mut rows: Vec<(usize, u32)> = (0..self.drivers.len()).map(|d| (d, self.events.iter().map(|e| e.points.as_ref().and_then(|p| p.get(d)).copied().unwrap_or(0)).sum())).collect();
        rows.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        rows
    }
}

/// A drag event's driver, as `dragEventPoints` reads it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DragDriver {
    pub qualify: Option<f64>,
    pub seed: Option<u32>,
    /// The round the driver went out in, `None` for the winner (or one still in).
    pub out: Option<u32>,
    pub best: Option<f64>,
}

/// `dragEventPoints`: MTM1's points for a finished drag event, per driver.
pub fn drag_event_points(rounds: u32, winner: Option<usize>, drivers: &[DragDriver]) -> Vec<u32> {
    let mut points: Vec<u32> = drivers
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let mut p = match d.qualify {
                None => 0,
                Some(_) => d.seed.and_then(|s| s.checked_sub(1)).and_then(|s| DRAG_QUALIFY_POINTS.get(s as usize)).copied().unwrap_or(DRAG_QUALIFY_REST),
            };
            if Some(i) == winner {
                p += DRAG_WIN_POINTS * rounds.saturating_sub(1) + drag_final_points(rounds);
            } else if let Some(out) = d.out {
                p += DRAG_WIN_POINTS * out + DRAG_LOSS_POINTS;
            }
            p
        })
        .collect();
    let mut fastest: Option<usize> = None;
    for (i, d) in drivers.iter().enumerate() {
        if let Some(b) = d.best {
            if fastest.is_none_or(|f| b < drivers[f].best.unwrap_or(f64::INFINITY)) {
                fastest = Some(i);
            }
        }
    }
    if let Some(f) = fastest {
        points[f] += DRAG_FASTEST_POINTS;
    }
    points
}

#[cfg(test)]
mod tests {
    // OpenMTM2 tests/tournament.test.mjs.
    use super::*;
    use openphotex::mtm::trn::parse_trn_text;

    fn tracks() -> Vec<CatalogTrack> {
        let t = |file: &str, name: &str, race_type: &str, free: bool| CatalogTrack { file: file.into(), name: name.into(), race_type: race_type.into(), free_roam_only: free, default_laps: if race_type == "circuit" { 3 } else { 1 }, ..Default::default() };
        vec![t("DRAG5.SIT", "Trans World Dome (J)", "drag", false), t("CIRC4.SIT", "Winding Way", "circuit", false), t("ISLAND.SIT", "Yucatan Adventure", "rally", false), t("HILLCLIM.SIT", "Hill Climb Practice", "freeroam", true)]
    }
    fn tri() -> MtmTrn {
        let e = |f: &str, l: f64| MtmTrnEvent { file: f.into(), laps: l };
        MtmTrn { name: "Monster Truck Triathlon".into(), description_file: "tri.txt".into(), has_drag: true, events: vec![e("DRAG5.SIT", 0.0), e("CIRC4.SIT", 10.0), e("ISLAND.SIT", 0.0)], warnings: vec![] }
    }
    fn field(n: usize) -> Vec<FieldDriver> {
        (0..n).map(|i| FieldDriver { name: format!("D{i}"), truck: format!("T{i}.TRK"), player: i == 0 }).collect()
    }

    #[test]
    fn from_its_trn() {
        let t = tournament_from_trn(&tri(), &tracks(), None, true);
        let got: Vec<_> = t.events.iter().map(|e| (e.name.as_str(), e.race_type.as_deref(), e.laps, e.problem.clone())).collect();
        assert_eq!(got, [("Trans World Dome (J)", Some("drag"), 0, None), ("Winding Way", Some("circuit"), 10, None), ("Yucatan Adventure", Some("rally"), 0, None)]);
        assert!(t.has_drag);
        let back = parse_trn_text(&write_trn(&trn_of(&t))).unwrap();
        assert_eq!(back, tri());
    }

    #[test]
    fn a_rumble_is_an_event_of_some_minutes() {
        let mut tracks = tracks();
        tracks.push(CatalogTrack { file: "SUMMIT1.SIT".into(), name: "The Heights".into(), race_type: "summit".into(), default_laps: 5, ..Default::default() });
        let mut m = tri();
        m.events = vec![MtmTrnEvent { file: "SUMMIT1.SIT".into(), laps: 0.0 }, MtmTrnEvent { file: "SUMMIT1.SIT".into(), laps: 8.0 }];
        m.has_drag = false;
        let t = tournament_from_trn(&m, &tracks, None, false);
        assert_eq!(t.events.iter().map(|e| (e.laps, e.problem.clone())).collect::<Vec<_>>(), [(5, None), (8, None)]);
        assert_eq!(start_problem(&t, 5), None);
        assert_eq!(trn_of(&t).events[1].laps, 8.0);
    }

    #[test]
    fn a_missing_or_raceless_track() {
        let mut m = tri();
        m.events = vec![MtmTrnEvent { file: "DOME.SIT".into(), laps: 0.0 }];
        assert!(start_problem(&tournament_from_trn(&m, &tracks(), None, false), 4).unwrap().contains("DOME.SIT is not installed"));
        let mut r = tri();
        r.has_drag = false;
        r.events = vec![MtmTrnEvent { file: "HILLCLIM.SIT".into(), laps: 0.0 }];
        assert!(start_problem(&tournament_from_trn(&r, &tracks(), None, false), 4).unwrap().contains("has no race on it"));
    }

    #[test]
    fn field_sizes() {
        let with = tournament_from_trn(&tri(), &tracks(), None, false);
        assert_eq!(start_problem(&with, 4), None);
        assert!(start_problem(&with, 5).unwrap().contains("2, 4 or 8"));
        let mut w = tri();
        w.has_drag = false;
        w.events.remove(0);
        assert_eq!(start_problem(&tournament_from_trn(&w, &tracks(), None, false), 5), None);
        assert!(start_tournament(&with, field(3)).is_err());
    }

    #[test]
    fn events_in_order_points_add_up() {
        let mut run = start_tournament(&tournament_from_trn(&tri(), &tracks(), None, false), field(4)).unwrap();
        assert_eq!(run.current_event().unwrap().file, "DRAG5.SIT");
        run.record_event(&[450, 350, 290, 280]).unwrap();
        run.record_event(&[700, 1000, 500, 400]).unwrap();
        assert_eq!(run.current_event().unwrap().file, "ISLAND.SIT");
        assert!(!run.done);
        run.record_event(&[900, 500, 700, 400]).unwrap();
        assert!(run.done);
        assert!(run.current_event().is_none());
        assert_eq!(run.standings(), [(0, 2050), (1, 1850), (2, 1490), (3, 1080)]);
    }

    #[test]
    fn moving_between_events() {
        let mut run = start_tournament(&tournament_from_trn(&tri(), &tracks(), None, false), field(4)).unwrap();
        run.record_event(&[100, 0, 0, 0]).unwrap();
        run.goto_event(2);
        assert_eq!(run.current_event().unwrap().file, "ISLAND.SIT");
        assert!(run.events[1].skipped);
        run.record_event(&[0, 50, 0, 0]).unwrap();
        assert!(run.done);
        assert_eq!(run.standings()[..2], [(0, 100), (1, 50)]);
        run.goto_event(1);
        assert!(!run.done);
        assert_eq!(run.current_event().unwrap().file, "CIRC4.SIT");
        assert_eq!(run.events[2].points, None);
    }

    #[test]
    fn mtm1_drag_points() {
        let d = |q: Option<f64>, seed: u32, out: Option<u32>, best: Option<f64>| DragDriver { qualify: q, seed: Some(seed), out, best };
        let drivers = [d(Some(4.9), 2, Some(1), Some(4.7)), d(Some(5.2), 4, Some(0), Some(5.2)), d(Some(4.8), 1, None, Some(4.75)), d(None, 3, Some(0), None)];
        assert_eq!(drag_event_points(2, Some(2), &drivers), [590, 270, 650, 200]);
    }

    // OpenMTM2 tests/tournament-host.test.mjs.
    #[test]
    fn a_tournament_file_is_read_and_written_back_unchanged() {
        let trn = "== Tournament Name ==\r\nTwo\r\n== Tournament Description File ==\r\n\r\n== Has Drag Race Flag ==\r\n1\r\n== Number Of Tracks ==\r\n2\r\n== Track Entry #1 ==\r\nCIRC4.SIT,4\r\n== Track Entry #2 ==\r\nDRAG5.SIT,0\r\n";
        let t = tournament_from_text(trn.as_bytes(), &tracks()).unwrap();
        assert!(!t.stock);
        assert_eq!(tournament_text(&t), trn);
        assert!(tournament_from_text(b"not one", &tracks()).is_none());
    }

    #[test]
    fn a_series_keeps_its_rules_through_its_file() {
        let series = Series {
            name: "Cup".into(),
            description: "Two rounds".into(),
            format: 0,
            scoring: 1,
            sonic: false,
            ai_speed: Some(110.0),
            field: 5.0,
            rounds: vec![SeriesRound { track: "CIRC4.SIT".into(), pod: "TPARK.POD".into(), laps: 4.0, weather: 2.0 }, SeriesRound { track: "ISLAND.SIT".into(), pod: String::new(), laps: 1.0, weather: 0.0 }],
            progress: None,
        };
        let text = write_series(&series).unwrap();
        let t = tournament_from_text(text.as_bytes(), &tracks()).unwrap();
        assert_eq!((t.name.as_str(), t.description.as_str(), t.events.len()), ("Cup", "Two rounds", 2));
        assert_eq!(t.series.as_ref().map(|s| (s.scoring, s.weathers.clone())), Some((1, vec![2.0, 0.0])));
        assert_eq!(series_of(&t).rounds, series.rounds);
        assert_eq!(tournament_text(&t), text);
        assert_eq!(tournament_file_name(&t), "Cup.trn");
        assert_eq!(tournament_file_name(&Tournament { name: "?!".into(), ..t }), "tournament.trn");
    }
}
