//! The player's own data, ported from OpenMTM2 `src/worker/user-data.js` and the stores over it
//! (`src/app/profile-store.js`, `src/app/tournament.js`'s `keep`, `restoreTournament`, `saveOwnTournaments`): driver
//! profiles, the Hall of Fame, the player's tournaments and the one under way, each `userdata/<key>.json` in the
//! platform's config folder (`storage::config_dir`), the same JSON OpenMTM2 keeps in the browser's storage, so a copy
//! of one reads as the other. Storage trouble never stops the game: loading falls back to the defaults and a failed save
//! is reported, not fatal.

use omc_rules::catalog::Catalog;
use omc_rules::hall_of_fame::{empty_hall, normalize_hall, Hall};
use omc_rules::profile::{normalize_profiles, Profiles};
use omc_rules::tournament::{tournament_from_trn, trn_of, Tournament, MAX_TOURNAMENTS};
use omc_ui::bitmap::context::TournamentRun;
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

    pub fn hall(&self) -> Hall {
        self.read("hall").map(|v| normalize_hall(Some(&v))).unwrap_or_else(empty_hall)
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
