//! Which imported mutators a race runs (OpenMTM2 `src/game/extensions/mutators.js`). Pure.

use super::format::{safe_extension_key_defaults, effective_settings, read_translations, why_not, with_truck, Affects, ImportedManifest, InstalledExtension, GRID_TRUCKS};
use crate::catalog::CatalogTrack;
use crate::settings::Settings;
use serde_json::{Map, Value};

/// Whether an extension, built in or imported, is switched on: every one is until the player switches it off.
pub fn extension_enabled(settings: &Settings, id: &str) -> bool {
    !settings.disabled_extensions.iter().any(|d| d == id)
}

/// Switch an extension on or off.
pub fn set_extension_enabled(settings: &mut Settings, id: &str, on: bool) {
    settings.disabled_extensions.retain(|d| d != id);
    if !on {
        settings.disabled_extensions.push(id.to_string());
    }
}

/// Whether two extensions' manifests say they cannot run side by side: one naming the other is enough.
pub fn in_conflict(a: &ImportedManifest, b: &ImportedManifest) -> bool {
    a.id != b.id && (a.conflicts.contains(&b.id) || b.conflicts.contains(&a.id))
}

/// A mutator as a race runs it, its settings as its code is given them.
#[derive(Debug, Clone, PartialEq)]
pub struct RaceMutator {
    pub api: u32,
    pub id: String,
    pub name: String,
    pub affects: Affects,
    pub max_trucks: usize,
    pub rules: Vec<(&'static str, f64)>,
    pub settings: Map<String, Value>,
    /// The settings of the trucks that have some of their own, by .TRK file in capitals.
    pub truck_settings: Vec<(String, Map<String, Value>)>,
    /// Those of the race's trucks in their order (`settings_by_truck`), None for one on the general ones.
    pub trucks: Vec<Option<Map<String, Value>>>,
    /// The .TRK files of the race's trucks, in the same order.
    pub files: Vec<String>,
    /// Its sounds' names.
    pub sounds: Vec<String>,
    /// Its LANG.JSON's words in the player's language, for what it writes on the screen.
    pub words: Vec<(String, String)>,
    /// Its MAIN.JS; None when it only changes numbers.
    pub source: Option<String>,
}

impl RaceMutator {
    /// Take the settings of the race's trucks, `files` their .TRK files in the race's order (`settingsByTruck`).
    pub fn settings_by_truck<'f>(&mut self, files: impl IntoIterator<Item = &'f str>) {
        let of = |file: &str| self.truck_settings.iter().find(|(f, _)| f.eq_ignore_ascii_case(file)).map(|(_, s)| s.clone());
        self.files = files.into_iter().map(str::to_uppercase).collect();
        self.trucks = self.files.iter().map(|f| of(f)).collect();
    }

    /// What its script is told of its settings and sounds (omc-script `Script::set_settings`).
    pub fn script_settings(&self) -> String {
        serde_json::json!({ "game": self.settings, "trucks": self.trucks, "files": self.files, "sounds": self.sounds }).to_string()
    }
}

/// The mutators a race under `physics` runs, in the order they were mounted (`mutatorsFor`): those that are on and
/// usable by this version. One that cannot run beside an earlier one is left out. Their code is the caller's to read.
pub fn mutators_for(records: &[InstalledExtension], settings: &Settings, version: &str, physics: &str) -> Vec<RaceMutator> {
    let mut taken: Vec<(&ImportedManifest, Option<&str>)> = Vec::new();
    for record in records {
        let Some(m) = record.manifest.as_ref().filter(|m| extension_enabled(settings, &m.id) && why_not(record, version).is_none()) else { continue };
        if m.physics.as_ref().is_some_and(|p| !p.iter().any(|p| p == physics)) || taken.iter().any(|t| in_conflict(t.0, m)) {
            continue;
        }
        taken.push((m, record.words.as_deref()));
    }
    let language = settings.language.as_deref().unwrap_or_default();
    let run = |(m, words): (&ImportedManifest, Option<&str>)| RaceMutator {
        api: m.api,
        id: m.id.clone(),
        name: m.name.clone(),
        affects: m.affects,
        max_trucks: m.max_trucks,
        rules: m.rules.clone(),
        settings: {
            let stored = settings.extensions.get(&m.id);
            let mut values = effective_settings(&m.settings, stored);
            safe_extension_key_defaults(&m.settings, stored, settings, &mut values);
            values
        },
        truck_settings: settings.extension_trucks.get(&m.id).and_then(Value::as_object).into_iter().flatten()
            .map(|(file, own)| (file.clone(), effective_settings(&m.settings, Some(&with_truck(&m.settings, settings.extensions.get(&m.id), Some(own))))))
            .collect(),
        trucks: Vec::new(),
        files: Vec::new(),
        words: words.map(|w| read_translations(w, language)).unwrap_or_default(),
        sounds: m.sounds.iter().map(|(name, _)| name.clone()).collect(),
        source: None,
    };
    taken.into_iter().map(run).collect()
}

/// The mutator that makes room for more trucks than a track's own grid holds (`maxTrucks`), the first (`fieldMutator`).
pub fn field_mutator(mutators: &[RaceMutator]) -> Option<&RaceMutator> {
    mutators.iter().find(|m| m.max_trucks > GRID_TRUCKS)
}

/// The opponents of `picked` a race of `most` trucks has room for, the player's own beside them unless the computer's
/// trucks race alone (`fieldFor`). A field of the grid's own size takes each truck once.
pub fn field_for(picked: &[String], most: usize, spectator: bool) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for f in picked {
        if most > GRID_TRUCKS || !out.contains(f) {
            out.push(f.clone());
        }
    }
    out.truncate(if spectator { most } else { most - 1 });
    out
}

/// Whether a race on `track` can have more trucks than its own grid: not a drag strip or a Parallel race, which are run
/// in lanes (`takesMoreTrucks`).
pub fn takes_more_trucks(track: &CatalogTrack) -> bool {
    track.race_type != "drag" && track.race_rules.as_deref() != Some("parallel")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extensions::format::{Kind, Setting, SettingKind};

    fn record(id: &str, conflicts: &[&str], physics: Option<&[&str]>) -> InstalledExtension {
        let own = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let manifest = ImportedManifest { id: id.into(), name: id.into(), version: "1.0.0".into(), kind: Some(Kind::Mutator), conflicts: own(conflicts), physics: physics.map(own), ..Default::default() };
        InstalledExtension { id: Some(id.into()), manifest: Some(manifest), has_code: true, ..Default::default() }
    }

    #[test]
    fn a_truck_has_only_the_settings_its_manifest_gives_each_truck() {
        let own = |key: &str, per_truck| Setting { key: key.into(), label: key.into(), suffix: None, per_truck, kind: SettingKind::Boolean { default: false, enabled_by: None } };
        let mut r = record("a", &[], None);
        r.manifest.as_mut().unwrap().settings = vec![own("tune", true), own("smoke", false)];
        let mut s = Settings::default();
        s.extensions.insert("a".into(), serde_json::json!({ "smoke": true }));
        s.extension_trucks.insert("a".into(), serde_json::json!({ "BIGFOOT.TRK": { "tune": true, "smoke": false } }));
        let mut m = mutators_for(&[r], &s, "0.9.0", "mtm2").remove(0);
        m.settings_by_truck(["other.trk", "bigfoot.trk"]);
        assert_eq!(m.script_settings(), r#"{"files":["OTHER.TRK","BIGFOOT.TRK"],"game":{"smoke":true,"tune":false},"sounds":[],"trucks":[null,{"smoke":true,"tune":true}]}"#);
    }

    #[test]
    fn a_field_goes_back_to_eight_trucks_each_once() {
        let many: Vec<String> = (0..31).map(|i| format!("T{}.TRK", i % 10)).collect();
        assert_eq!((field_for(&many, 32, false).len(), field_for(&many, 8, false).len(), field_for(&many, 8, true).len()), (31, 7, 8));
        assert_eq!(field_for(&many[8..12], 8, false), ["T8.TRK", "T9.TRK", "T0.TRK", "T1.TRK"]);
        assert_eq!(field_for(&["A".into(), "A".into()], 8, false), ["A"]);
    }

    #[test]
    fn a_race_runs_what_is_on_fits_its_physics_and_has_no_conflict() {
        let records = [record("a", &[], None), record("b", &["a"], None), record("c", &[], Some(&["evo1"])), record("d", &[], None)];
        let ids = |s: &Settings, physics: &str| mutators_for(&records, s, "0.8.2", physics).into_iter().map(|m| m.id).collect::<Vec<_>>();
        let mut s = Settings::default();
        assert_eq!(ids(&s, "mtm2"), ["a", "d"]);
        set_extension_enabled(&mut s, "a", false);
        assert_eq!(ids(&s, "evo1"), ["b", "c", "d"]);
        set_extension_enabled(&mut s, "a", true);
        assert_eq!(ids(&s, "mtm2"), ["a", "d"]);
    }
}
