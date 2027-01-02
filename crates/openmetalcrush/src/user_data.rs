//! The player's own data, ported from OpenMTM2 `src/worker/user-data.js` and the stores over it
//! (`src/app/profile-store.js`, `src/app/tournament.js`'s `keep`, `restoreTournament`, `saveOwnTournaments`): driver
//! profiles, the Hall of Fame, the player's tournaments and the one under way, each `userdata/<key>.json` in the
//! platform's config folder (`storage::config_dir`), the same JSON OpenMTM2 keeps in the browser's storage, so a copy
//! of one reads as the other. Storage trouble never stops the game: loading falls back to the defaults and a failed save
//! is reported, not fatal.

use omc_rules::catalog::Catalog;
use omc_rules::hall_of_fame::{empty_hall, normalize_hall, replay_keys, Hall};
use omc_rules::profile::{normalize_profiles, Profiles};
use omc_rules::tournament::{tournament_from_trn, trn_of, Tournament, MAX_TOURNAMENTS};
use omc_ui::bitmap::context::{HallReplayInfo, TournamentRun};
use omc_rules::race_conditions::RaceConditions;
use openphotex::mtm::replay::MtmReplay;
use openphotex::mtm::trn::{MtmTrn, MtmTrnEvent};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// `userdata/` in a folder.
#[derive(Debug, Clone)]
pub struct UserData {
    dir: PathBuf,
}

fn valid_key(key: &str) -> bool {
    !key.is_empty() && key.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

impl UserData {
    pub fn new(config: &Path) -> UserData {
        UserData { dir: config.join("userdata") }
    }

    fn path(&self, key: &str) -> Option<PathBuf> {
        valid_key(key).then(|| self.dir.join(format!("{key}.json")))
    }

    /// `readUserData`: the parsed JSON, `None` when missing or unreadable.
    pub fn read(&self, key: &str) -> Option<Value> {
        let text = std::fs::read_to_string(self.path(key)?).ok()?;
        serde_json::from_str(&text).ok()
    }

    /// `writeUserData`, through a file beside it so a crash never leaves half a file.
    pub fn write(&self, key: &str, value: &Value) -> Result<(), String> {
        let path = self.path(key).ok_or_else(|| format!("Bad data key \"{key}\""))?;
        std::fs::create_dir_all(&self.dir).map_err(|e| format!("{}: {e}", self.dir.display()))?;
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, value.to_string()).map_err(|e| format!("{}: {e}", tmp.display()))?;
        std::fs::rename(&tmp, &path).map_err(|e| format!("{}: {e}", path.display()))
    }

    pub fn profiles(&self) -> Profiles {
        normalize_profiles(self.read("profiles").as_ref())
    }

    /// The player's Hall of Fame and whether `hall.json` was readable (an absent file is a healthy empty Hall).
    pub fn hall_state(&self) -> (Hall, bool) {
        let Some(path) = self.path("hall") else { return (empty_hall(), false) };
        match std::fs::read_to_string(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (empty_hall(), true),
            Ok(text) => match serde_json::from_str::<Value>(&text) {
                Ok(value) => {
                    let hall = normalize_hall(Some(&value));
                    let raw = value.get("entries").and_then(Value::as_array);
                    let healthy = raw.is_some_and(|entries| entries.len() == hall.entries.len());
                    (hall, healthy)
                }
                Err(_) => (empty_hall(), false),
            },
            Err(_) => (empty_hall(), false),
        }
    }

    /// The player's own tournaments (`listTournaments`' second half), tied to the catalogue.
    pub fn tournaments(&self, catalog: &Catalog) -> Vec<Tournament> {
        let list = self.read("tournaments").and_then(|v| v.as_array().cloned()).unwrap_or_default();
        list.iter()
            .filter_map(|saved| {
                let trn = MtmTrn {
                    name: saved.get("name")?.as_str()?.to_string(),
                    description_file: saved.get("descriptionFile").and_then(Value::as_str).unwrap_or("").to_string(),
                    has_drag: saved.get("hasDrag").and_then(Value::as_bool).unwrap_or(false),
                    events: saved
                        .get("events")?
                        .as_array()?
                        .iter()
                        .filter_map(|e| Some(MtmTrnEvent { file: e.get("file")?.as_str()?.to_string(), laps: e.get("laps").and_then(Value::as_f64).unwrap_or(0.0) }))
                        .collect(),
                    warnings: Vec::new(),
                };
                let mut t = tournament_from_trn(&trn, &catalog.tracks, None, false);
                t.description = saved.get("description").and_then(Value::as_str).unwrap_or("").to_string();
                t.series = saved.get("series").and_then(|s| serde_json::from_value(s.clone()).ok());
                Some(t)
            })
            .collect()
    }

    /// `saveOwnTournaments`: the player's own, at most the game's sixteen with the stock ones.
    pub fn save_tournaments(&self, own: &[Tournament], stock: usize) -> Result<(), String> {
        let keep = MAX_TOURNAMENTS.saturating_sub(stock);
        let list: Vec<Value> = own
            .iter()
            .take(keep)
            .map(|t| {
                let mut v = serde_json::to_value(trn_of(t)).unwrap_or(Value::Null);
                if let Some(o) = v.as_object_mut() {
                    o.remove("warnings");
                    o.insert("description".into(), json!(t.description));
                    if let Some(s) = &t.series {
                        o.insert("series".into(), serde_json::to_value(s).unwrap_or(Value::Null));
                    }
                }
                v
            })
            .collect();
        self.write("tournaments", &Value::Array(list))
    }

    /// A saved Hall of Fame replay's key is a file name only: letters, digits, `-` and `_`.
    fn replay_path(&self, id: &str) -> Option<PathBuf> {
        let ok = !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        ok.then(|| self.dir.join("hall-replays").join(format!("{id}.rpl")))
    }

    /// Whether a Hall of Fame replay file already exists on disk for this key.
    pub fn hall_replay_file_exists(&self, id: &str) -> bool {
        self.replay_path(id).is_some_and(|p| p.exists())
    }

    /// A replay key that does not overwrite an existing file and is not used by another Hall entry (`referenced`).
    pub fn free_hall_replay_id(&self, want: &str, referenced: &[String]) -> String {
        let taken = |id: &str| self.hall_replay_file_exists(id) || referenced.iter().any(|r| r == id);
        if !taken(want) {
            return want.to_string();
        }
        let base = want.split_once('-').map_or(want, |(base, _)| base);
        (2u32..).map(|n| format!("{base}-{n}")).find(|id| !taken(id)).expect("a free replay file key")
    }

    /// Write a Hall of Fame entry's saved replay of the human-driven truck (`userdata/hall-replays/<key>.rpl`), with
    /// the race's conditions block (`OpenMTM2 conditions`) kept in the file when present.
    pub fn write_hall_replay_with_conditions(&self, id: &str, replay: &MtmReplay, conditions: Option<&RaceConditions>) -> Result<(), String> {
        let path = self.replay_path(id).ok_or_else(|| format!("Bad Hall of Fame replay key \"{id}\""))?;
        if path.exists() {
            return Err(format!("{}: replay already exists", path.display()));
        }
        let dir = path.parent().expect("a replay file has a folder");
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, crate::replay::replay_bytes(replay, conditions)).map_err(|e| format!("{}: {e}", tmp.display()))?;
        std::fs::rename(&tmp, &path).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Read a Hall of Fame entry's saved replay and its conditions block; an error for a missing or damaged file.
    pub fn read_hall_replay_file(&self, id: &str) -> Result<(MtmReplay, Option<RaceConditions>), String> {
        let path = self.replay_path(id).ok_or_else(|| format!("Bad Hall of Fame replay key \"{id}\""))?;
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        crate::replay::read_replay(&bytes).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// The keys of the Hall of Fame replay files currently present in the player's data.
    pub fn hall_replay_keys(&self) -> std::collections::BTreeSet<String> {
        let mut out = std::collections::BTreeSet::new();
        let Ok(entries) = std::fs::read_dir(self.dir.join("hall-replays")) else { return out };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|e| !e.eq_ignore_ascii_case("rpl")) {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else { continue };
            let ok = !stem.is_empty() && stem.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
            if ok {
                out.insert(stem.to_string());
            }
        }
        out
    }

    /// Read a saved Hall of Fame replay's header weather and trailing conditions (physics, difficulty) without
    /// parsing its records: what the Hall of Fame shows before a race against it. `None` when the file is missing or
    /// is not a replay.
    pub fn hall_replay_info(&self, id: &str) -> Option<HallReplayInfo> {
        use std::io::{Read, Seek, SeekFrom};
        let path = self.replay_path(id)?;
        let mut file = std::fs::File::open(&path).ok()?;
        let len = file.metadata().ok()?.len();
        // The header's first lines: demoLevel, the level, weather, its number.
        let head_len = len.min(1024) as usize;
        let mut head = vec![0u8; head_len];
        file.read_exact(&mut head).ok()?;
        let head_text = openphotex::text::decode_latin1(&head);
        let mut lines = head_text.lines().map(|l| l.trim_end_matches('\r').trim());
        if lines.next()? != "demoLevel" {
            return None;
        }
        let _level = lines.next()?;
        if lines.next()? != "weather" {
            return None;
        }
        let weather = lines.next()?.parse::<f64>().ok()?.max(0.0) as u32;
        // The conditions block is trailing: reading the last 64 KiB is plenty for its heading and JSON.
        let tail_len = len.min(64 * 1024);
        let mut tail = vec![0u8; tail_len as usize];
        file.seek(SeekFrom::Start(len - tail_len)).ok()?;
        file.read_exact(&mut tail).ok()?;
        let tail_text = openphotex::text::decode_latin1(&tail);
        let condition = omc_rules::race_conditions::parse_conditions(&tail_text);
        Some(HallReplayInfo {
            weather,
            physics: condition.as_ref().and_then(|c| c.physics()),
            difficulty: condition.as_ref().and_then(|c| c.difficulty()),
        })
    }

    /// Every present Hall of Fame replay's settings, by replay key (unreadable files are left out).
    pub fn hall_replay_infos(&self) -> std::collections::BTreeMap<String, HallReplayInfo> {
        let mut out = std::collections::BTreeMap::new();
        for id in self.hall_replay_keys() {
            if let Some(info) = self.hall_replay_info(&id) {
                out.insert(id, info);
            }
        }
        out
    }

    /// Delete saved Hall of Fame replays no entry references any more (a removed entry, a failed save). Files that
    /// are not `.rpl` replays are left alone.
    pub fn prune_hall_replays(&self, hall: &Hall) {
        let keys = replay_keys(hall);
        let dir = self.dir.join("hall-replays");
        let Ok(entries) = std::fs::read_dir(&dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|e| !e.eq_ignore_ascii_case("rpl")) {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else { continue };
            if !keys.iter().any(|k| k == stem) {
                let _ = std::fs::remove_file(path);
            }
        }
    }

    /// `restoreTournament`: the run a quit left behind.
    pub fn tournament_run(&self) -> Option<TournamentRun> {
        let v = self.read("tournament-run")?;
        let run: TournamentRun = serde_json::from_value(v).ok()?;
        (!run.run.events.is_empty()).then_some(run)
    }

    /// `keep`: the run stored, or forgotten when there is none.
    pub fn save_tournament_run(&self, run: Option<&TournamentRun>) -> Result<(), String> {
        let v = run.map(|r| serde_json::to_value(r).unwrap_or(Value::Null)).unwrap_or(Value::Null);
        self.write("tournament-run", &v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use omc_rules::catalog::CatalogTrack;
    use omc_rules::profile::empty_profiles;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("omc-userdata-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn hall_replays_round_trip_and_stale_ones_are_pruned() {
        let dir = scratch("hall-replays");
        let u = UserData::new(&dir);
        let replay = MtmReplay { level: "tpark.sit".into(), weather: 0.0, detail_level: 2.0, vehicles: vec![], objects: vec![], records: vec![], samples: None, crush: None, penalties: None, parts: None };
        u.write_hall_replay_with_conditions("abc-1", &replay, None).unwrap();
        assert_eq!(u.read_hall_replay_file("abc-1").unwrap().0.level, "tpark.sit");
        assert!(u.write_hall_replay_with_conditions("abc-1", &replay, None).is_err(), "an existing replay file is never overwritten");
        let conditions = RaceConditions::from_settings(
            &omc_rules::settings::Settings {
                heli_response: omc_rules::settings::HeliResponse::Classic,
                loose_wheels_repair_s: 12,
                ..Default::default()
            },
            omc_rules::settings::Physics::Cp4,
            2,
            Some(2),
        );
        u.write_hall_replay_with_conditions("abc-2", &replay, Some(&conditions)).unwrap();
        let (_, back) = u.read_hall_replay_file("abc-2").unwrap();
        assert_eq!(back, Some(conditions));
        let info = u.hall_replay_info("abc-2").unwrap();
        assert_eq!((info.weather, info.physics, info.difficulty), (0, Some(omc_rules::settings::Physics::Cp4), Some(2)));
        assert_eq!(u.hall_replay_info("abc-1").map(|i| i.physics), Some(None), "an older replay has no conditions block");
        assert!(u.hall_replay_info("missing").is_none());
        assert_eq!(u.hall_replay_infos().keys().cloned().collect::<Vec<_>>(), vec!["abc-1".to_string(), "abc-2".to_string()]);
        assert!(u.write_hall_replay_with_conditions("../bad", &replay, None).is_err());
        assert!(u.read_hall_replay_file("missing").is_err());
        assert_eq!(u.free_hall_replay_id("fresh", &[]), "fresh");
        assert_eq!(u.free_hall_replay_id("abc-2", &["abc-3".to_string()]), "abc-4", "skips files on disk and referenced keys");
        let note = dir.join("userdata").join("hall-replays").join("keep.txt");
        std::fs::write(&note, "x").unwrap();
        let mut hall = empty_hall();
        hall.entries.push(omc_rules::hall_of_fame::HallEntry {
            name: "A".into(), truck: "B.TRK".into(), track: "T".into(), track_name: "T".into(), mode: "circuit".into(),
            difficulty: 1, laps: 1, points: 0.0, time: 1.0, fastest_lap: 1.0, date: "2026-01-01".into(), replay: Some("abc-1".into()),
        });
        u.prune_hall_replays(&hall);
        assert!(dir.join("userdata").join("hall-replays").join("abc-1.rpl").exists());
        hall.entries[0].replay = None;
        u.prune_hall_replays(&hall);
        assert!(!dir.join("userdata").join("hall-replays").join("abc-1.rpl").exists());
        assert!(note.exists(), "other files are left alone");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_damaged_hall_file_is_reported_as_unhealthy() {
        let dir = scratch("hall-damaged");
        let u = UserData::new(&dir);
        assert!(u.hall_state().1, "a missing hall file is a healthy empty Hall");
        std::fs::create_dir_all(dir.join("userdata")).unwrap();
        let path = dir.join("userdata").join("hall.json");
        for bad in ["{ not json", "[]", "{}", "{\"entries\": {}}", "{\"entries\": [{\"name\": \"A\"}]}"] {
            std::fs::write(&path, bad).unwrap();
            let (hall, ok) = u.hall_state();
            assert!(!ok, "a damaged Hall is not prunable: {bad}");
            assert!(hall.entries.is_empty(), "invalid entries are dropped: {bad}");
        }
        std::fs::write(&path, "{\"version\":1,\"entries\":[]}").unwrap();
        assert!(u.hall_state().1, "a valid empty Hall is healthy");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn profiles_and_tournaments_round_trip() {
        let dir = scratch("round");
        let u = UserData::new(&dir);
        assert_eq!(u.profiles(), empty_profiles());
        let mut p = empty_profiles();
        p.add_driver("Sam");
        u.write("profiles", &serde_json::to_value(&p).unwrap()).unwrap();
        assert_eq!(u.profiles(), p);
        assert!(u.write("../x", &Value::Null).is_err());
        let catalog = Catalog { tracks: vec![CatalogTrack { file: "CIRC4.SIT".into(), name: "Winding Way".into(), race_type: "circuit".into(), default_laps: 3, ..Default::default() }], ..Default::default() };
        let trn = MtmTrn { name: "Mine".into(), description_file: String::new(), has_drag: false, events: vec![MtmTrnEvent { file: "CIRC4.SIT".into(), laps: 5.0 }], warnings: vec![] };
        let mut t = tournament_from_trn(&trn, &catalog.tracks, None, false);
        t.description = "Five laps".into();
        u.save_tournaments(&[t.clone()], 2).unwrap();
        let back = u.tournaments(&catalog);
        assert_eq!(back, vec![t]);
        assert!(u.tournament_run().is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
