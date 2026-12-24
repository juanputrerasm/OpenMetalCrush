//! The settings each shipped extension declares, as Options' Extensions page shows them and `settings.extensions`
//! stores them. Ports the `settings` schemas of OpenMTM2 `src/game/extensions/*.js` and `extensionSettingDefaults`,
//! `migrateExtensionSettings` and `settingsForExtension` of `src/game/extensions/loader.js`.
//!
//! The modes themselves are Phase 7; their settings are kept, shown and edited now, as OpenMTM2 shows them.

use serde_json::{Map, Value};

/// A setting's control.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ExtKind {
    /// A number box: whole numbers unless `step` is finer.
    Number { min: f64, max: f64, step: Option<f64>, default: f64 },
    /// A switch; `enabled_by` is the switch it can only be on with.
    Boolean { default: bool, enabled_by: Option<&'static str> },
    /// A list of `(value, label)`.
    Select { options: &'static [(&'static str, &'static str)], default: &'static str },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExtSetting {
    pub key: &'static str,
    /// The top-level key it was stored under before version 11 of the settings.
    pub legacy_key: Option<&'static str>,
    pub label: &'static str,
    /// The unit after the box ("minutes").
    pub suffix: Option<&'static str>,
    pub kind: ExtKind,
}

impl ExtSetting {
    /// The declared default as JSON.
    pub fn default_value(&self) -> Value {
        match self.kind {
            ExtKind::Number { default, .. } => json_number(default),
            ExtKind::Boolean { default, .. } => Value::Bool(default),
            ExtKind::Select { default, .. } => Value::String(default.into()),
        }
    }
}

/// A number as JS writes it: whole numbers without a fraction.
pub fn json_number(v: f64) -> Value {
    if v.fract() == 0.0 && v.abs() < 9.0e15 {
        Value::from(v as i64)
    } else {
        serde_json::Number::from_f64(v).map(Value::Number).unwrap_or(Value::Null)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Extension {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub settings: &'static [ExtSetting],
}

/// The shipped extensions, in the registry's order (`EXTENSIONS`).
pub const EXTENSIONS: &[Extension] = &[
    // src/game/extensions/hockey.js
    Extension {
        id: "hockey",
        name: "Hockey",
        description: "Two teams play for goals on Breakneck Ridge's frozen lake.",
        settings: &[
            ExtSetting { key: "goals", legacy_key: Some("hockeyGoals"), label: "Goals to win", suffix: None, kind: ExtKind::Number { min: 1.0, max: 99.0, step: None, default: 3.0 } },
            ExtSetting { key: "minutes", legacy_key: None, label: "Time limit", suffix: Some("minutes (0: none)"), kind: ExtKind::Number { min: 0.0, max: 99.0, step: None, default: 10.0 } },
            ExtSetting { key: "suddenDeath", legacy_key: None, label: "Sudden death on a tie", suffix: None, kind: ExtKind::Boolean { default: true, enabled_by: None } },
        ],
    },
    // src/game/extensions/soccer.js
    Extension {
        id: "soccer",
        name: "Soccer",
        description: "Two teams play for goals with the ball on Highlands Rally's pitch.",
        settings: &[
            ExtSetting { key: "goals", legacy_key: None, label: "Goals to win", suffix: None, kind: ExtKind::Number { min: 1.0, max: 99.0, step: None, default: 3.0 } },
            ExtSetting { key: "minutes", legacy_key: None, label: "Time limit", suffix: Some("minutes (0: none)"), kind: ExtKind::Number { min: 0.0, max: 99.0, step: None, default: 10.0 } },
            ExtSetting { key: "suddenDeath", legacy_key: None, label: "Sudden death on a tie", suffix: None, kind: ExtKind::Boolean { default: true, enabled_by: None } },
        ],
    },
    // src/game/extensions/tag.js
    Extension {
        id: "tag",
        name: "Tag",
        description: "One truck is It and passes that role by touching another truck.",
        settings: &[
            ExtSetting { key: "rules", legacy_key: None, label: "Rules", suffix: None, kind: ExtKind::Select { options: &[("openmtm2", "OpenMTM2: touch to tag, points for keeping a distance"), ("mtm64", "Monster Truck Madness 64: pass It within 25 ft, points for staying close")], default: "openmtm2" } },
            ExtSetting { key: "minutes", legacy_key: Some("tagMinutes"), label: "Round length (OpenMTM2 rules)", suffix: Some("minutes"), kind: ExtKind::Number { min: 1.0, max: 99.0, step: None, default: 5.0 } },
            ExtSetting { key: "proximity", legacy_key: None, label: "Proximity points", suffix: None, kind: ExtKind::Boolean { default: true, enabled_by: None } },
            ExtSetting { key: "zoneFt", legacy_key: None, label: "Proximity zone", suffix: Some("feet"), kind: ExtKind::Number { min: 50.0, max: 2000.0, step: None, default: 400.0 } },
            ExtSetting { key: "nearPoints", legacy_key: None, label: "Points a second beside It", suffix: None, kind: ExtKind::Number { min: 0.0, max: 20.0, step: None, default: 1.0 } },
            ExtSetting { key: "farPoints", legacy_key: None, label: "Points a second at the zone's edge", suffix: None, kind: ExtKind::Number { min: 0.0, max: 20.0, step: None, default: 5.0 } },
            ExtSetting { key: "itDrain", legacy_key: None, label: "Points It loses a second", suffix: None, kind: ExtKind::Number { min: 0.0, max: 20.0, step: None, default: 1.0 } },
        ],
    },
    // src/game/extensions/cops-robbers.js
    Extension {
        id: "cops-robbers",
        name: "Cops & Robbers",
        description: "One truck is the robber; the cops capture it by touching it once it is off its wheels or stuck.",
        settings: &[
            ExtSetting { key: "minutes", legacy_key: None, label: "Round length", suffix: Some("minutes"), kind: ExtKind::Number { min: 1.0, max: 99.0, step: None, default: 20.0 } },
        ],
    },
    // src/game/extensions/race-rumble.js
    Extension {
        id: "race-rumble",
        name: "Race & Rumble",
        description: "Racers and Blockers. Classic: teams of a racer and a blocker, the first racer home wins it for its team. Timed block: two sides, the Racers must get one of theirs home before the time runs out.",
        settings: &[
            ExtSetting { key: "variant", legacy_key: None, label: "Mode", suffix: None, kind: ExtKind::Select { options: &[("classic", "Classic: teams of a racer and a blocker"), ("timed", "Timed block: Racers against Blockers"), ("chase", "Chase (MTM64): one suspect races, the cops bust it")], default: "classic" } },
            ExtSetting { key: "laps", legacy_key: None, label: "Laps", suffix: None, kind: ExtKind::Number { min: 1.0, max: 99.0, step: None, default: 3.0 } },
            ExtSetting { key: "minutes", legacy_key: None, label: "Time limit (timed block and chase)", suffix: Some("minutes"), kind: ExtKind::Number { min: 1.0, max: 99.0, step: None, default: 5.0 } },
            ExtSetting { key: "blocker", legacy_key: None, label: "Play as blocker or cop", suffix: None, kind: ExtKind::Boolean { default: false, enabled_by: None } },
        ],
    },
    // src/game/extensions/combat.js
    Extension {
        id: "combat",
        name: "Combat",
        description: "Race and wreck the others: hits wear down the engine, the gearbox and the wheels, and a truck is out when it is wrecked. Earn credits and press X to repair. The first truck home, or the last one running, wins.",
        settings: &[
            ExtSetting { key: "laps", legacy_key: None, label: "Laps", suffix: None, kind: ExtKind::Number { min: 1.0, max: 99.0, step: None, default: 3.0 } },
            ExtSetting { key: "toughness", legacy_key: None, label: "Truck toughness", suffix: None, kind: ExtKind::Select { options: &[("soft", "Soft: short fights"), ("normal", "Normal"), ("tough", "Tough: long fights")], default: "normal" } },
            ExtSetting { key: "credits", legacy_key: None, label: "Earn credits and repair with X", suffix: None, kind: ExtKind::Boolean { default: true, enabled_by: None } },
            ExtSetting { key: "startCredits", legacy_key: None, label: "Credits at the start", suffix: None, kind: ExtKind::Number { min: 0.0, max: 99999.0, step: None, default: 500.0 } },
            ExtSetting { key: "cpuRepairs", legacy_key: None, label: "Computer trucks repair themselves", suffix: None, kind: ExtKind::Boolean { default: true, enabled_by: Some("credits") } },
            ExtSetting { key: "names", legacy_key: None, label: "Names over the trucks", suffix: None, kind: ExtKind::Boolean { default: true, enabled_by: None } },
            ExtSetting { key: "aggression", legacy_key: None, label: "Computer trucks' aggression", suffix: None, kind: ExtKind::Select { options: &[("low", "Low: they mostly race"), ("normal", "Normal"), ("high", "High: they hunt")], default: "normal" } },
        ],
    },
    // src/game/extensions/deathmatch.js
    Extension {
        id: "deathmatch",
        name: "Deathmatch",
        description: "Wreck as many trucks as you can before the time runs out: the most wrecks wins. Combat's damage, no race. A truck that wrecks itself loses a wreck. Credits for the damage you deal buy repairs, when they are on.",
        settings: &[
            ExtSetting { key: "minutes", legacy_key: None, label: "Minutes", suffix: None, kind: ExtKind::Number { min: 1.0, max: 99.0, step: None, default: 5.0 } },
            ExtSetting { key: "toughness", legacy_key: None, label: "Truck toughness", suffix: None, kind: ExtKind::Select { options: &[("soft", "Soft: short fights"), ("normal", "Normal"), ("tough", "Tough: long fights")], default: "normal" } },
            ExtSetting { key: "respawn", legacy_key: None, label: "Wrecked trucks come back", suffix: None, kind: ExtKind::Boolean { default: true, enabled_by: None } },
            ExtSetting { key: "repairs", legacy_key: None, label: "Repair with X, with the credits earned by attacking", suffix: None, kind: ExtKind::Boolean { default: false, enabled_by: None } },
            ExtSetting { key: "cpuRepairs", legacy_key: None, label: "Computer trucks repair themselves", suffix: None, kind: ExtKind::Boolean { default: true, enabled_by: Some("repairs") } },
            ExtSetting { key: "helicopter", legacy_key: None, label: "Helicopter (H) when stuck and no one is attacking", suffix: None, kind: ExtKind::Boolean { default: false, enabled_by: None } },
            ExtSetting { key: "names", legacy_key: None, label: "Names over the trucks", suffix: None, kind: ExtKind::Boolean { default: true, enabled_by: None } },
            ExtSetting { key: "aggression", legacy_key: None, label: "Computer trucks' aggression", suffix: None, kind: ExtKind::Select { options: &[("low", "Low: they pick their fights"), ("normal", "Normal"), ("high", "High: they never back off")], default: "normal" } },
        ],
    },
    // src/game/extensions/freestyle.js
    Extension {
        id: "freestyle",
        name: "Freestyle",
        description: "One truck, any track, against the clock: big air, wheelies, donuts, flips, hits and saves are judged out of 10. Use all the time and keep moving; reversing without a reason costs points.",
        settings: &[
            ExtSetting { key: "minutes", legacy_key: None, label: "Run length", suffix: Some("minutes"), kind: ExtKind::Number { min: 1.0, max: 10.0, step: None, default: 2.0 } },
            ExtSetting { key: "trickPhysics", legacy_key: None, label: "Trick physics (throttle and brake tilt the truck in the air)", suffix: None, kind: ExtKind::Boolean { default: true, enabled_by: None } },
            ExtSetting { key: "airPitchControl", legacy_key: None, label: "Air pitch control (0 to 10)", suffix: None, kind: ExtKind::Number { min: 0.0, max: 10.0, step: Some(0.5), default: 5.0 } },
            ExtSetting { key: "airRotationDamping", legacy_key: None, label: "Air spin damping (0 free to 1 the game's)", suffix: None, kind: ExtKind::Number { min: 0.05, max: 1.0, step: Some(0.05), default: 0.25 } },
            ExtSetting { key: "groundYawDamping", legacy_key: None, label: "Ground yaw damping (0.1 loose to 1 the game's)", suffix: None, kind: ExtKind::Number { min: 0.1, max: 1.0, step: Some(0.05), default: 0.5 } },
            ExtSetting { key: "weight_time", legacy_key: None, label: "Judging: time used (x)", suffix: None, kind: ExtKind::Number { min: 0.0, max: 2.0, step: Some(0.1), default: 1.0 } },
            ExtSetting { key: "weight_momentum", legacy_key: None, label: "Judging: speed and momentum (x)", suffix: None, kind: ExtKind::Number { min: 0.0, max: 2.0, step: Some(0.1), default: 1.0 } },
            ExtSetting { key: "weight_aggression", legacy_key: None, label: "Judging: aggression (x)", suffix: None, kind: ExtKind::Number { min: 0.0, max: 2.0, step: Some(0.1), default: 1.0 } },
            ExtSetting { key: "weight_air", legacy_key: None, label: "Judging: air (x)", suffix: None, kind: ExtKind::Number { min: 0.0, max: 2.0, step: Some(0.1), default: 1.0 } },
            ExtSetting { key: "weight_tricks", legacy_key: None, label: "Judging: tricks (x)", suffix: None, kind: ExtKind::Number { min: 0.0, max: 2.0, step: Some(0.1), default: 1.0 } },
            ExtSetting { key: "weight_saves", legacy_key: None, label: "Judging: saves (x)", suffix: None, kind: ExtKind::Number { min: 0.0, max: 2.0, step: Some(0.1), default: 1.0 } },
            ExtSetting { key: "weight_spectacular", legacy_key: None, label: "Judging: spectacular moments (x)", suffix: None, kind: ExtKind::Number { min: 0.0, max: 2.0, step: Some(0.1), default: 1.0 } },
        ],
    },
    // src/game/extensions/time-attack.js
    Extension {
        id: "time-attack",
        name: "Time attack",
        description: "Hot laps alone on a circuit or a rally against the ghost of your best lap. Each checkpoint shows the gap to the ghost; a faster lap becomes the new ghost. End the session from the pause menu: your best lap goes to the Hall of Fame.",
        settings: &[
        ],
    },
    // src/game/extensions/tiny.js
    Extension {
        id: "tiny",
        name: "Tiny trucks",
        description: "The track's own race with every truck a quarter of its size, as heavy and as fast as ever. Every bump is a hill.",
        settings: &[
            ExtSetting { key: "laps", legacy_key: None, label: "Laps", suffix: None, kind: ExtKind::Number { min: 1.0, max: 99.0, step: None, default: 3.0 } },
        ],
    },
];

/// An extension by id.
pub fn extension_by_id(id: &str) -> Option<&'static Extension> {
    EXTENSIONS.iter().find(|e| e.id == id)
}

/// Each extension's declared defaults, by id (`extensionSettingDefaults`).
pub fn extension_setting_defaults() -> Map<String, Value> {
    EXTENSIONS
        .iter()
        .map(|e| (e.id.to_string(), Value::Object(e.settings.iter().map(|s| (s.key.to_string(), s.default_value())).collect())))
        .collect()
}

/// Settings from before version 11 moved under `extensions` (`migrateExtensionSettings`): a legacy top-level key is
/// taken where the extension has no value of its own, and removed from `stored` either way.
pub fn migrate_extension_settings(stored: &mut Map<String, Value>) -> Map<String, Value> {
    let defaults = extension_setting_defaults();
    let old = stored.get("extensions").and_then(Value::as_object).cloned().unwrap_or_default();
    let mut migrated = defaults.clone();
    for (k, v) in &old {
        migrated.insert(k.clone(), v.clone());
    }
    for e in EXTENSIONS {
        let mut values = defaults.get(e.id).and_then(Value::as_object).cloned().unwrap_or_default();
        if let Some(Value::Object(m)) = migrated.get(e.id) {
            for (k, v) in m {
                values.insert(k.clone(), v.clone());
            }
        }
        for s in e.settings {
            let Some(legacy) = s.legacy_key else { continue };
            let own = old.get(e.id).and_then(|v| v.get(s.key)).is_some();
            if let Some(v) = stored.get(legacy) {
                if !own {
                    values.insert(s.key.to_string(), v.clone());
                }
            }
            stored.remove(legacy);
        }
        migrated.insert(e.id.to_string(), Value::Object(values));
    }
    migrated
}

/// One extension's settings, completed with its declared defaults (`settingsForExtension`).
pub fn settings_for_extension(extensions: &Map<String, Value>, id: &str) -> Map<String, Value> {
    let Some(e) = extension_by_id(id) else { return Map::new() };
    let mut out: Map<String, Value> = e.settings.iter().map(|s| (s.key.to_string(), s.default_value())).collect();
    if let Some(Value::Object(m)) = extensions.get(id) {
        for (k, v) in m {
            out.insert(k.clone(), v.clone());
        }
    }
    out
}

/// Store one extension setting (`setExtensionSetting`).
pub fn set_extension_setting(extensions: &mut Map<String, Value>, id: &str, key: &str, value: Value) {
    if extension_by_id(id).is_none() {
        return;
    }
    let mut now = settings_for_extension(extensions, id);
    now.insert(key.to_string(), value);
    extensions.insert(id.to_string(), Value::Object(now));
}

/// A typed number brought into the setting's range and step, or its default (the Options box's `onchange`).
pub fn clamp_number(setting: &ExtSetting, raw: Option<f64>) -> f64 {
    let ExtKind::Number { min, max, step, default } = setting.kind else { return 0.0 };
    let typed = raw.filter(|v| v.is_finite()).map(|v| match step {
        Some(step) => ((v / step).round() * step * 1e4).round() / 1e4,
        None => v.trunc(),
    });
    typed.unwrap_or(default).clamp(min, max)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn defaults_and_the_version_11_move() {
        let d = extension_setting_defaults();
        assert_eq!(d["hockey"], json!({ "goals": 3, "minutes": 10, "suddenDeath": true }));
        assert_eq!(d["time-attack"], json!({}));
        assert_eq!(d["tiny"], json!({ "laps": 3 }));
        let mut stored = json!({ "version": 10, "hockeyGoals": 7, "tagMinutes": 12 }).as_object().unwrap().clone();
        let moved = migrate_extension_settings(&mut stored);
        assert_eq!(moved["hockey"], json!({ "goals": 7, "minutes": 10, "suddenDeath": true }));
        assert_eq!(moved["tag"], json!({ "rules": "openmtm2", "minutes": 12, "proximity": true, "zoneFt": 400, "nearPoints": 1, "farPoints": 5, "itDrain": 1 }));
        assert!(!stored.contains_key("hockeyGoals") && !stored.contains_key("tagMinutes"));
    }

    #[test]
    fn a_typed_number_keeps_its_step_and_range() {
        let fs = extension_by_id("freestyle").unwrap();
        let pitch = fs.settings.iter().find(|s| s.key == "airPitchControl").unwrap();
        assert_eq!(clamp_number(pitch, Some(3.3)), 3.5);
        assert_eq!(clamp_number(pitch, Some(42.0)), 10.0);
        assert_eq!(clamp_number(pitch, None), 5.0);
        let goals = &extension_by_id("hockey").unwrap().settings[0];
        assert_eq!(clamp_number(goals, Some(4.9)), 4.0);
    }
}
