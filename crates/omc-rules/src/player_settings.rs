//! Per-player settings, ported from OpenMTM2 `src/game/player-settings.js`: each driver profile keeps its own
//! Settings copy (skill level, race choices and game options) beside its Garage. Helpers copy, compare and apply
//! those settings without touching the UI.

use crate::profile::{Driver, Garage, Profiles};
use crate::settings::Settings;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// The Settings keys that are the player's skill level.
pub const SKILL_KEYS: &[&str] = &["difficulty"];

/// The Settings keys that are the Races screen's choices and race lengths.
pub const RACE_KEYS: &[&str] = &[
    "lastTrack", "gameMode", "weather", "trackLengths", "opponentTrucks", "opponents", "defaultOpponents",
    "startPlace", "spectator", "trackFilter", "trackType", "trackFilterOpen", "trackTypeOpen", "showHiddenTracks",
    "dragRoster", "dragRosterSize", "teamPicks", "defaultCircuitLapsOn", "defaultCircuitLaps",
    "defaultRallyLapsOn", "defaultRallyLaps", "defaultSummitMinutesOn", "defaultSummitMinutes", "laps", "freeRoam",
];

/// Settings that belong to this machine rather than a player, left out of snapshots and comparisons.
const MACHINE_KEYS: &[&str] = &["omcMounts", "optionsWindowHeight", "sharedSettings"];

/// Which categories of settings all players share. Sane defaults: game options are shared, while
/// skill, race choices and garage setups stay each player's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SharedSettings {
    pub skill: bool,
    pub race: bool,
    pub garage: bool,
    pub options: bool,
}

impl Default for SharedSettings {
    fn default() -> Self {
        SharedSettings { skill: false, race: false, garage: false, options: true }
    }
}

impl SharedSettings {
    pub fn any(self) -> bool {
        self.skill || self.race || self.garage || self.options
    }

    pub fn groups(self) -> CopyGroups {
        CopyGroups { skill: self.skill, race: self.race, garage: self.garage, options: self.options }
    }
}

/// The groups a player's settings are split into.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PlayerSettingsGroup {
    Skill,
    Race,
    Garage,
    Options,
}

impl PlayerSettingsGroup {
    pub const ALL: [PlayerSettingsGroup; 4] = [Self::Skill, Self::Race, Self::Garage, Self::Options];

    pub fn label(self) -> &'static str {
        match self {
            Self::Skill => "Skill level",
            Self::Race => "Race settings",
            Self::Garage => "Garage",
            Self::Options => "Game options",
        }
    }
}

/// Which groups a copy carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CopyGroups {
    pub skill: bool,
    pub race: bool,
    pub garage: bool,
    pub options: bool,
}

impl Default for CopyGroups {
    fn default() -> Self {
        CopyGroups { skill: true, race: true, garage: true, options: true }
    }
}

impl CopyGroups {
    pub fn any(self) -> bool {
        self.skill || self.race || self.garage || self.options
    }
}

/// One setting that differs between two players.
#[derive(Debug, Clone, PartialEq)]
pub struct DiffEntry {
    pub group: PlayerSettingsGroup,
    pub key: String,
    pub label: String,
    pub a: Option<Value>,
    pub b: Option<Value>,
}

/// A settings snapshot as a player profile stores it: this machine's paths and window height are left out.
pub fn snapshot(settings: &Settings) -> Settings {
    let mut copy = settings.clone();
    copy.mounts = Default::default();
    copy.options_window_height = 0;
    copy.shared_settings = SharedSettings::default();
    copy
}

/// Give every driver a settings copy; drivers without one take `seed` (the settings in use).
pub fn ensure_driver_settings(profiles: &mut Profiles, seed: &Settings) -> bool {
    let fallback = snapshot(seed);
    let mut changed = false;
    for driver in &mut profiles.drivers {
        if driver.settings.is_none() {
            driver.settings = Some(fallback.clone());
            changed = true;
        }
    }
    changed
}

/// Put a player's snapshot to use in `live`, keeping this machine's mounts and Options window height.
pub fn apply_snapshot(live: &mut Settings, snapshot: &Settings) {
    let mounts = live.mounts.clone();
    let height = live.options_window_height;
    let shared = live.shared_settings;
    *live = snapshot.clone();
    live.mounts = mounts;
    live.options_window_height = height;
    live.shared_settings = shared;
}

fn settings_object(settings: &Settings) -> Map<String, Value> {
    let value = snapshot(settings).to_value();
    match value {
        Value::Object(mut map) => {
            for key in MACHINE_KEYS {
                map.remove(*key);
            }
            map
        }
        _ => Map::new(),
    }
}

fn group_of_key(key: &str) -> PlayerSettingsGroup {
    if SKILL_KEYS.contains(&key) {
        PlayerSettingsGroup::Skill
    } else if RACE_KEYS.contains(&key) {
        PlayerSettingsGroup::Race
    } else {
        PlayerSettingsGroup::Options
    }
}

fn copy_snapshot_groups(
    source_settings: &Settings,
    source_garage: &Garage,
    target_settings: &mut Option<Settings>,
    target_garage: &mut Garage,
    groups: CopyGroups,
) {
    let source = settings_object(source_settings);
    let default_target = Settings::default();
    let mut target = settings_object(target_settings.as_ref().unwrap_or(&default_target));
    if groups.skill {
        for key in SKILL_KEYS {
            match source.get(*key) {
                Some(v) => {
                    target.insert((*key).into(), v.clone());
                }
                None => {
                    target.remove(*key);
                }
            }
        }
    }
    if groups.race {
        target.retain(|key, _| !RACE_KEYS.contains(&key.as_str()));
        for key in RACE_KEYS {
            if let Some(v) = source.get(*key) {
                target.insert((*key).into(), v.clone());
            }
        }
    }
    if groups.options {
        target.retain(|key, _| SKILL_KEYS.contains(&key.as_str()) || RACE_KEYS.contains(&key.as_str()));
        for (key, value) in &source {
            if !SKILL_KEYS.contains(&key.as_str()) && !RACE_KEYS.contains(&key.as_str()) && !MACHINE_KEYS.contains(&key.as_str()) {
                target.insert(key.clone(), value.clone());
            }
        }
    }
    *target_settings = Some(snapshot(&Settings::migrate(Value::Object(target))));
    if groups.garage {
        *target_garage = source_garage.clone();
    }
}

/// Copy the selected groups from one driver profile to another; the source is left untouched.
pub fn copy_driver_settings(from: &Driver, to: &mut Driver, groups: CopyGroups) {
    let default_source = Settings::default();
    copy_snapshot_groups(
        from.settings.as_ref().unwrap_or(&default_source),
        &from.garage,
        &mut to.settings,
        &mut to.garage,
        groups,
    );
}

fn flatten_setting(prefix: &str, value: &Value, out: &mut BTreeMap<String, Value>) {
    match value {
        Value::Object(map) if !map.is_empty() => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            for key in keys {
                flatten_setting(&format!("{prefix}.{key}"), &map[key], out);
            }
        }
        other => {
            out.insert(prefix.to_string(), other.clone());
        }
    }
}

fn flatten_settings(settings: Option<&Settings>) -> BTreeMap<String, Value> {
    let mut out = BTreeMap::new();
    if let Some(settings) = settings {
        for (key, value) in settings_object(settings) {
            if !MACHINE_KEYS.contains(&key.as_str()) {
                flatten_setting(&key, &value, &mut out);
            }
        }
    }
    out
}

fn humanize(text: &str) -> String {
    let spaced = text.chars().fold(String::new(), |mut out, c| {
        if c.is_ascii_uppercase() && !out.is_empty() && !out.ends_with(' ') {
            out.push(' ');
        }
        if c == '_' || c == '-' {
            out.push(' ');
        } else {
            out.push(c);
        }
        out
    });
    let mut words = spaced.split_whitespace();
    match words.next() {
        Some(first) => {
            let mut out = String::new();
            let mut chars = first.chars();
            if let Some(c) = chars.next() {
                out.extend(c.to_uppercase());
                out.push_str(chars.as_str());
            }
            for word in words {
                out.push(' ');
                out.push_str(word);
            }
            out
        }
        None => String::new(),
    }
}

fn fixed_label(key: &str) -> Option<&'static str> {
    Some(match key {
        "difficulty" => "Skill level",
        "lastTrack" => "Track",
        "gameMode" => "Mode",
        "weather" => "Weather",
        "trackLengths" => "Race length by track",
        "opponentTrucks" => "Computer opponents",
        "opponents" => "Computer opponent count",
        "defaultOpponents" => "Default computer opponents",
        "startPlace" => "Start position",
        "spectator" => "Spectator mode",
        "trackFilter" => "Track filter",
        "trackType" => "Track type",
        "trackFilterOpen" => "Track filter shown",
        "trackTypeOpen" => "Track type shown",
        "showHiddenTracks" => "Show hidden tracks",
        "dragRoster" => "Drag weekend drivers",
        "dragRosterSize" => "Drag weekend field",
        "teamPicks" => "Team picks",
        "defaultCircuitLapsOn" => "Default Circuit laps on",
        "defaultCircuitLaps" => "Default Circuit laps",
        "defaultRallyLapsOn" => "Default Rally laps on",
        "defaultRallyLaps" => "Default Rally laps",
        "defaultSummitMinutesOn" => "Default Summit minutes on",
        "defaultSummitMinutes" => "Default Summit minutes",
        "laps" => "Laps",
        "freeRoam" => "Free Roam",
        "sound" => "Sound",
        "net" => "Network",
        "extensions" => "Extensions",
        "bindings" => "Key bindings",
        "padBindings" => "Gamepad bindings",
        "cameraTilt" => "Camera tilt",
        "cameraTurn" => "Camera turn",
        "cameraZoom" => "Camera zoom",
        "wheel" => "Steering wheel",
        "vr" => "VR headset",
        "hdWeather" => "HD weather",
        "aa" => "Anti-aliasing",
        "fpsLimit" => "FPS limit",
        "vsync" => "VSync",
        "textureSize" => "Texture size",
        "drawCells" => "Draw distance",
        "cprSkill" => "CPR skill level",
        "aiSpeed" => "AI Speed",
        "evoForestModelFt" => "Evo forest model distance",
        "weatherAmount" => "Volumetric weather amount",
        "graphics" => "Graphics",
        "physics" => "Physics",
        "cp4Collision" => "CommPatch4 collisions",
        "garage.suspension" => "Suspension",
        "garage.tireCut" => "Tire Cut",
        "garage.transferSetting" => "Transfer Gear",
        "garage.evo.tread" => "Tire Type",
        "garage.evo.springs" => "Evo springs",
        "garage.evo.axleRatio" => "Evo axle ratio",
        "garage.evo.brakeBalance" => "Evo brake balance",
        "garage.evo.torqueSplit" => "Evo torque split",
        "garage.evo.handling" => "Evo handling balance",
        "garage.cpr" => "CART Precision Racing setup",
        "sound.master" => "Master volume",
        "sound.effects" => "Effects volume",
        "sound.music" => "Music volume",
        "sound.muted" => "Mute",
        "sound.centreCommentary" => "Commentary from Center",
        _ => return None,
    })
}

/// The readable label for a setting path ("sound.master", "garage.tireCut", ...).
pub fn setting_label(key: &str) -> String {
    if let Some(label) = fixed_label(key) {
        return label.to_string();
    }
    let mut parts = key.split('.');
    let first = parts.next().unwrap_or("");
    let top = fixed_label(first).map(String::from).unwrap_or_else(|| humanize(first));
    let rest: Vec<String> = parts.map(humanize).collect();
    if rest.is_empty() {
        top
    } else {
        format!("{top} / {}", rest.join(" / "))
    }
}

/// A setting value as the comparison shows it.
pub fn format_setting_value(key: &str, value: Option<&Value>) -> String {
    let Some(value) = value else { return "Not set".into() };
    if value.is_null() {
        return match key {
            "wording" => "Standard".into(),
            "language" => "Automatic".into(),
            "trackType" => "All".into(),
            "garage.evo.springs" | "garage.evo.torqueSplit" | "garage.cpr" => "Stock".into(),
            _ => "None".into(),
        };
    }
    if key == "difficulty" {
        return match value.as_u64().unwrap_or(1) {
            0 => "Rookie".into(),
            2 => "Professional".into(),
            _ => "Intermediate".into(),
        };
    }
    if key == "weather" {
        if value.as_str() == Some("random") || value == "random" {
            return "Random".into();
        }
        const NAMES: [&str; 9] = ["Clear", "Cloudy", "Foggy", "Dense Fog", "Rain", "Snow", "Dusk", "Night", "Pitch Black"];
        if let Some(n) = value.as_u64() {
            return NAMES.get(n as usize).copied().unwrap_or("Clear").into();
        }
    }
    if key == "gameMode" {
        return match value.as_str().unwrap_or("") {
            "default" | "" => "Race".into(),
            "freeroam" => "Free Roam".into(),
            "flyby" => "Fly-by".into(),
            other => other.into(),
        };
    }
    if key == "graphics" {
        return match value.as_str().unwrap_or("") {
            "auto" => "Auto".into(),
            "off" => "Off".into(),
            "low" => "Low".into(),
            "high" => "High".into(),
            "max" => "Max".into(),
            "custom" => "Custom".into(),
            other => other.into(),
        };
    }
    if key == "garage.suspension" {
        return ["Soft", "Medium", "Hard"].get(value.as_u64().unwrap_or(1) as usize).copied().unwrap_or("Medium").into();
    }
    if key == "garage.tireCut" {
        return ["Shallow", "Medium", "Deep"].get(value.as_u64().unwrap_or(1) as usize).copied().unwrap_or("Medium").into();
    }
    if key == "garage.evo.tread" {
        return ["Shallow", "Medium", "Deep", "Studded"].get(value.as_u64().unwrap_or(1) as usize).copied().unwrap_or("Medium").into();
    }
    if key.starts_with("garage.evo.") {
        if let Some(v) = value.as_f64() {
            return match key {
                "garage.evo.springs" | "garage.evo.handling" => format!("{}", (v * 100.0).round() as i64),
                "garage.evo.axleRatio" => format!("x{:.2}", (1.0 - v) * 1.5 + 0.25),
                "garage.evo.brakeBalance" | "garage.evo.torqueSplit" => format!("F{}/R{}", ((1.0 - v) * 100.0).round() as i64, (v * 100.0).round() as i64),
                _ => format!("{v}"),
            };
        }
    }
    if key == "units" {
        return if value.as_str() == Some("kph") { "km/h".into() } else { "mph".into() };
    }
    if let Some(b) = value.as_bool() {
        return if b { "On".into() } else { "Off".into() };
    }
    if let Some(s) = value.as_str() {
        return s.to_string();
    }
    if let Some(n) = value.as_i64() {
        return n.to_string();
    }
    if let Some(n) = value.as_f64() {
        return format!("{n}");
    }
    value.to_string()
}

/// The settings that differ between two drivers, grouped into skill, race, garage and game options.
pub fn diff_driver_settings(a: &Driver, b: &Driver) -> Vec<DiffEntry> {
    let default_settings = Settings::default();
    let left = flatten_settings(Some(a.settings.as_ref().unwrap_or(&default_settings)));
    let right = flatten_settings(Some(b.settings.as_ref().unwrap_or(&default_settings)));
    let mut keys: Vec<String> = left.keys().chain(right.keys()).cloned().collect();
    keys.sort();
    keys.dedup();
    let mut entries = Vec::new();
    for key in keys {
        let av = left.get(&key).cloned();
        let bv = right.get(&key).cloned();
        if av != bv {
            let group = group_of_key(key.split('.').next().unwrap_or(""));
            entries.push(DiffEntry { group, key: key.clone(), label: setting_label(&key), a: av, b: bv });
        }
    }
    let garage_entries: [(&str, Box<dyn Fn(&crate::profile::Garage) -> Value>); 10] = [
        ("garage.suspension", Box::new(|g| Value::from(g.suspension))),
        ("garage.tireCut", Box::new(|g| Value::from(g.tire_cut))),
        ("garage.transferSetting", Box::new(|g| Value::from(g.transfer_setting))),
        ("garage.evo.tread", Box::new(|g| Value::from(g.evo.tread))),
        ("garage.evo.springs", Box::new(|g| g.evo.springs.map(Value::from).unwrap_or(Value::Null))),
        ("garage.evo.axleRatio", Box::new(|g| Value::from(g.evo.axle_ratio))),
        ("garage.evo.brakeBalance", Box::new(|g| Value::from(g.evo.brake_balance))),
        ("garage.evo.torqueSplit", Box::new(|g| g.evo.torque_split.map(Value::from).unwrap_or(Value::Null))),
        ("garage.evo.handling", Box::new(|g| Value::from(g.evo.handling))),
        ("garage.cpr", Box::new(|g| g.cpr.clone().unwrap_or(Value::Null))),
    ];
    for (key, read) in garage_entries {
        let av = read(&a.garage);
        let bv = read(&b.garage);
        if av != bv {
            entries.push(DiffEntry { group: PlayerSettingsGroup::Garage, key: key.into(), label: setting_label(key), a: Some(av), b: Some(bv) });
        }
    }
    entries.sort_by(|x, y| x.group.cmp(&y.group).then_with(|| x.key.cmp(&y.key)));
    entries
}

/// Make sure the current player's profile holds the live settings snapshot, and that every other player has the
/// categories marked shared. True when any profile changed.
pub fn sync_current_driver(profiles: &mut Profiles, live: &Settings) -> bool {
    let next = snapshot(live);
    let shared = live.shared_settings;
    let current = profiles.current.min(profiles.drivers.len().saturating_sub(1));
    let mut changed = false;
    let current_garage = profiles.drivers.get(current).map(|d| d.garage.clone()).unwrap_or_else(crate::profile::default_garage);
    if let Some(driver) = profiles.drivers.get_mut(current) {
        if driver.settings.as_ref() != Some(&next) {
            driver.settings = Some(next.clone());
            changed = true;
        }
    }
    if shared.any() {
        let groups = shared.groups();
        let missing = profiles.drivers.iter().enumerate().any(|(i, d)| i != current && d.settings.is_none());
        let garage_diff = shared.garage && profiles.drivers.iter().enumerate().any(|(i, d)| i != current && d.garage != current_garage);
        let current_changed = changed;
        if current_changed || missing || garage_diff {
            for (i, driver) in profiles.drivers.iter_mut().enumerate() {
                if i == current {
                    continue;
                }
                let before_settings = driver.settings.clone();
                let before_garage = driver.garage.clone();
                if driver.settings.is_none() {
                    driver.settings = Some(snapshot(&Settings::default()));
                }
                copy_snapshot_groups(&next, &current_garage, &mut driver.settings, &mut driver.garage, groups);
                if driver.settings != before_settings || driver.garage != before_garage {
                    changed = true;
                }
            }
        }
    }
    changed
}

/// Propagate every shared category to all players regardless of what the current snapshot was before (load,
/// import, copy). True when any profile changed.
pub fn sync_all_drivers(profiles: &mut Profiles, live: &Settings) -> bool {
    let next = snapshot(live);
    let shared = live.shared_settings;
    let current = profiles.current.min(profiles.drivers.len().saturating_sub(1));
    let mut changed = false;
    let current_garage = profiles.drivers.get(current).map(|d| d.garage.clone()).unwrap_or_else(crate::profile::default_garage);
    if let Some(driver) = profiles.drivers.get_mut(current) {
        if driver.settings.as_ref() != Some(&next) {
            driver.settings = Some(next.clone());
            changed = true;
        }
    }
    if shared.any() {
        let groups = shared.groups();
        for (i, driver) in profiles.drivers.iter_mut().enumerate() {
            if i == current {
                continue;
            }
            let before_settings = driver.settings.clone();
            let before_garage = driver.garage.clone();
            if driver.settings.is_none() {
                driver.settings = Some(snapshot(&Settings::default()));
            }
            copy_snapshot_groups(&next, &current_garage, &mut driver.settings, &mut driver.garage, groups);
            if driver.settings != before_settings || driver.garage != before_garage {
                changed = true;
            }
        }
    }
    changed
}

/// A new player's settings snapshot: the defaults, with the categories shared by all players taken from `live`.
pub fn new_driver_settings(live: &Settings) -> Settings {
    let mut settings = snapshot(&Settings::default());
    let groups = live.shared_settings.groups();
    if groups.any() {
        let mut target = Some(settings);
        let source_garage = crate::profile::default_garage();
        let mut target_garage = crate::profile::default_garage();
        copy_snapshot_groups(live, &source_garage, &mut target, &mut target_garage, CopyGroups { garage: false, ..groups });
        settings = target.unwrap_or_default();
    }
    settings
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::{default_garage, new_driver};
    use crate::settings::WeatherChoice;

    fn driver(name: &str, settings: Settings) -> Driver {
        let mut d = new_driver(name);
        d.settings = Some(snapshot(&settings));
        d
    }

    #[test]
    fn copy_groups_deeply_and_leaves_the_source_alone() {
        let mut a_settings = Settings::default();
        a_settings.difficulty = 2;
        a_settings.weather = WeatherChoice::Fixed(4);
        a_settings.extra.insert("lastTrack".into(), Value::String("ALASKA.SIT".into()));
        a_settings.sound.master = 0.2;
        let a = Driver { garage: crate::profile::Garage { suspension: 2, transfer_setting: 1900, tire_cut: 2, ..default_garage() }, ..driver("Ana", a_settings) };
        let mut b = driver("Bo", Settings::default());
        copy_driver_settings(&a, &mut b, CopyGroups { skill: true, race: true, garage: false, options: false });
        let bs = b.settings.as_ref().unwrap();
        assert_eq!(bs.difficulty, 2);
        assert_eq!(bs.weather, WeatherChoice::Fixed(4));
        assert_eq!(bs.extra.get("lastTrack"), Some(&Value::String("ALASKA.SIT".into())));
        assert_eq!(bs.sound.master, 1.0, "options were not copied");
        assert_eq!(b.garage.suspension, 1, "garage was not copied");
        copy_driver_settings(&a, &mut b, CopyGroups { skill: false, race: false, garage: true, options: true });
        assert_eq!(b.settings.as_ref().unwrap().sound.master, 0.2);
        assert_eq!(b.garage.suspension, 2);
    }

    #[test]
    fn diff_lists_only_differing_settings_by_group() {
        let mut sa = Settings::default();
        sa.difficulty = 2;
        sa.weather = WeatherChoice::Fixed(4);
        sa.extra.insert("lastTrack".into(), Value::String("ALASKA.SIT".into()));
        sa.sound.master = 0.2;
        let a = Driver { garage: crate::profile::Garage { suspension: 2, ..default_garage() }, ..driver("Ana", sa) };
        let mut sb = Settings::default();
        sb.extra.insert("lastTrack".into(), Value::String("BAJA.SIT".into()));
        let b = driver("Bo", sb);
        assert!(diff_driver_settings(&a, &a).is_empty());
        let diffs = diff_driver_settings(&a, &b);
        let keys: Vec<&str> = diffs.iter().map(|d| d.key.as_str()).collect();
        assert!(keys.contains(&"difficulty"));
        assert!(keys.contains(&"weather"));
        assert!(keys.contains(&"lastTrack"));
        assert!(keys.contains(&"sound.master"));
        assert!(keys.contains(&"garage.suspension"));
        assert!(!keys.contains(&"garage.tireCut"));
        assert_eq!(diffs.iter().find(|d| d.key == "difficulty").unwrap().group, PlayerSettingsGroup::Skill);
        assert_eq!(diffs.iter().find(|d| d.key == "lastTrack").unwrap().group, PlayerSettingsGroup::Race);
        assert_eq!(diffs.iter().find(|d| d.key == "sound.master").unwrap().group, PlayerSettingsGroup::Options);
        assert_eq!(diffs.iter().find(|d| d.key == "garage.suspension").unwrap().group, PlayerSettingsGroup::Garage);
    }

    #[test]
    fn values_read_in_the_games_words() {
        assert_eq!(format_setting_value("difficulty", Some(&Value::from(2))), "Professional");
        assert_eq!(format_setting_value("weather", Some(&Value::from(4))), "Rain");
        assert_eq!(format_setting_value("weather", Some(&Value::from("random"))), "Random");
        assert_eq!(format_setting_value("garage.suspension", Some(&Value::from(0))), "Soft");
        assert_eq!(format_setting_value("garage.tireCut", Some(&Value::from(2))), "Deep");
        assert_eq!(format_setting_value("garage.evo.tread", Some(&Value::from(3))), "Studded");
        assert_eq!(format_setting_value("garage.evo.springs", Some(&Value::Null)), "Stock");
        assert_eq!(format_setting_value("sound.muted", Some(&Value::from(false))), "Off");
        assert_eq!(format_setting_value("crashDamage", Some(&Value::from(true))), "On");
        assert_eq!(format_setting_value("gameMode", Some(&Value::from("default"))), "Race");
        assert_eq!(setting_label("sound.master"), "Master volume");
    }

    #[test]
    fn shared_categories_default_to_game_options_and_propagate() {
        assert_eq!(SharedSettings::default(), SharedSettings { skill: false, race: false, garage: false, options: true });
        let mut profiles = crate::profile::empty_profiles();
        profiles.add_driver("Bo");
        profiles.drivers[0].settings = Some(snapshot(&Settings::default()));
        profiles.drivers[1].settings = Some(snapshot(&Settings { difficulty: 0, ..Default::default() }));
        profiles.current = 0;
        let mut live = Settings::default();
        live.difficulty = 2;
        live.sound.master = 0.2;
        // Shared game options reach every player; skill stays per player by default.
        assert!(sync_current_driver(&mut profiles, &live));
        assert_eq!(profiles.drivers[1].settings.as_ref().unwrap().sound.master, 0.2);
        assert_eq!(profiles.drivers[1].settings.as_ref().unwrap().difficulty, 0);
        // Asking for shared skill now copies it to the other player as well.
        live.shared_settings.skill = true;
        assert!(sync_all_drivers(&mut profiles, &live));
        assert_eq!(profiles.drivers[1].settings.as_ref().unwrap().difficulty, 2);
        // Shared garage follows the current player.
        live.shared_settings.garage = true;
        profiles.drivers[1].garage.suspension = 0;
        profiles.current_driver_mut().garage.suspension = 2;
        assert!(sync_all_drivers(&mut profiles, &live));
        assert_eq!(profiles.drivers[1].garage.suspension, 2);
        // A new player takes the shared categories, but not the unshared ones.
        live.shared_settings.skill = false;
        live.difficulty = 0;
        let fresh = new_driver_settings(&live);
        assert_eq!(fresh.sound.master, 0.2);
        assert_eq!(fresh.difficulty, 1, "default skill when skill is not shared");
    }

    #[test]
    fn snapshots_drop_machine_paths_and_apply_keeps_them() {
        let mut live = Settings::default();
        live.difficulty = 2;
        live.mounts.folder = Some("/games/mtm2".into());
        live.options_window_height = 800;
        let snap = snapshot(&live);
        assert_eq!(snap.mounts.folder, None);
        assert_eq!(snap.options_window_height, 0);
        let mut target = Settings::default();
        target.mounts.folder = Some("/here".into());
        target.options_window_height = 740;
        apply_snapshot(&mut target, &snap);
        assert_eq!(target.difficulty, 2);
        assert_eq!(target.mounts.folder.as_deref(), Some("/here"));
        assert_eq!(target.options_window_height, 740);
        let mut profiles = crate::profile::empty_profiles();
        let seed = Settings::default();
        assert!(ensure_driver_settings(&mut profiles, &seed));
        assert!(profiles.current_driver().settings.is_some());
        assert!(!ensure_driver_settings(&mut profiles, &seed));
    }
}
