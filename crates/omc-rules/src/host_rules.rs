//! Host rules (online rooms, server 0.4.0 `rules`), ported from OpenMTM2 `src/game/host-rules.js`: the game rules the
//! room's owner decides for everyone, sent as one flat object with the race's start and applied over each player's own
//! settings for that race only. What each player keeps for themselves (cameras, keys, gamepad, graphics, sound) is not
//! a rule.
//!
//! Rule names are the settings' keys as OpenMTM2 stores them (camelCase); an extension's settings travel as
//! `ext.<extension id>.<key>`. The settings are read and written through their stored JSON, so a rule is the same
//! value in both games.

use crate::extension_settings::{extension_by_id, settings_for_extension, EXTENSIONS};
use crate::settings::Settings;
use serde_json::{Map, Value};

/// The settings the owner decides for the room (`HOST_RULE_KEYS`).
pub const HOST_RULE_KEYS: [&str; 17] = [
    "physics", "aiBehaviour", "aiSpeed", "opponentFps", "sonicTrucks", "shiftInAuto", "checkpointHeli", "difficulty", "cp4Collision",
    // Community Patch 4 beta 0.55's race rules (OpenMTM2 docs/CP4_EXE_ANALYSIS.md 24).
    "cp4DragNoHeli", "cp4DragStayCrashed", "cp4DragSidewaysDq", "cp4HeliSegmentStart", "cp4CpuSelfRight", "cp4LowSpeedNeutral",
    // Beta 0.56's Accurate Hit Spin (OpenMTM2 docs/CP4_056_FEATURES.md 5.2, 8.2).
    "cp4HitSpin",
    // Hotfix 5's flip count-down (OpenMTM2 docs/CP4_056_HOTFIX5.md).
    "cp4FlipHold",
];

/// A value a rule may carry (`ruleValue`): a boolean, a string or a finite number.
fn rule_value(v: &Value) -> Option<Value> {
    match v {
        Value::Bool(_) | Value::String(_) => Some(v.clone()),
        Value::Number(n) if n.as_f64().is_some_and(f64::is_finite) => Some(v.clone()),
        _ => None,
    }
}

fn stored(settings: &Settings) -> Map<String, Value> {
    match serde_json::to_value(settings) {
        Ok(Value::Object(m)) => m,
        _ => Map::new(),
    }
}

/// The owner's rules from their settings, with the chosen extension's settings and the AI Speed they have for the
/// room's `track`, its key and race type (`hostRules(settings, extensionId, track)`).
pub fn host_rules(settings: &Settings, extension_id: Option<&str>, track: Option<(&str, &str)>) -> Map<String, Value> {
    let s = stored(settings);
    let mut out = Map::new();
    for key in HOST_RULE_KEYS {
        if let Some(v) = s.get(key).and_then(rule_value) {
            out.insert(key.into(), v);
        }
    }
    if let Some((key, race_type)) = track {
        out.insert("aiSpeed".into(), Value::from(settings.track_ai_speed(race_type, key)));
    }
    if let Some(e) = extension_id.and_then(extension_by_id) {
        for (key, value) in settings_for_extension(&settings.extensions, e.id) {
            if let Some(v) = rule_value(&value) {
                out.insert(format!("ext.{}.{key}", e.id), v);
            }
        }
    }
    out
}

fn same_type(a: &Value, b: &Value) -> bool {
    matches!((a, b), (Value::Bool(_), Value::Bool(_)) | (Value::String(_), Value::String(_)) | (Value::Number(_), Value::Number(_)))
}

/// A player's settings with the owner's rules over them, for one race (`withHostRules(settings, rules)`): the player's
/// own left as they were. Unknown rule names are ignored, and a value of another type than the setting's is too; so is
/// a value the setting cannot take (OMC's settings are typed where OpenMTM2's are not).
pub fn with_host_rules(settings: &Settings, rules: Option<&Value>) -> Settings {
    let Some(Value::Object(rules)) = rules else { return settings.clone() };
    let mine = stored(settings);
    let mut out = settings.clone();
    // Each rule over what the ones before it made, so one the typed settings refuse leaves only itself out.
    let take = |key: &str, value: Value, out: &mut Settings| {
        let mut m = stored(out);
        m.insert(key.into(), value);
        if let Ok(s) = serde_json::from_value::<Settings>(Value::Object(m)) {
            *out = s;
        }
    };
    for (name, value) in rules {
        if HOST_RULE_KEYS.contains(&name.as_str()) {
            if mine.get(name).is_none_or(|m| same_type(m, value)) {
                take(name, value.clone(), &mut out);
            }
            continue;
        }
        let Some((id, key)) = name.strip_prefix("ext.").and_then(|r| r.split_once('.')) else { continue };
        let valid = |s: &str, extra: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || extra.contains(c));
        if !valid(id, "-") || !valid(key, "") {
            continue;
        }
        let Some(e) = EXTENSIONS.iter().find(|e| e.id == id) else { continue };
        if !e.settings.iter().any(|s| s.key == key) {
            continue;
        }
        let mut now = settings_for_extension(&settings.extensions, e.id);
        if let Some(Value::Object(kept)) = out.extensions.get(e.id) {
            now.extend(kept.clone());
        }
        now.insert(key.to_string(), value.clone());
        out.extensions.insert(e.id.to_string(), Value::Object(now));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_owner_s_rules_and_a_player_s_race_by_them() {
        let owner = Settings { difficulty: 2, sonic_trucks: true, ..Default::default() };
        let rules = host_rules(&owner, Some("hockey"), None);
        assert_eq!(rules["difficulty"], json!(2));
        assert_eq!(rules["sonicTrucks"], json!(true));
        assert_eq!(rules["ext.hockey.goals"].as_f64(), Some(3.0));
        assert!(!rules.contains_key("view"), "a camera is the player's own");

        let me = Settings { view: 4, ..Default::default() };
        let raced = with_host_rules(&me, Some(&Value::Object(rules)));
        assert_eq!((raced.difficulty, raced.sonic_trucks, raced.view), (2, true, 4));
        assert_eq!(raced.extensions["hockey"]["goals"].as_f64(), Some(3.0));
        // Unknown names and values of another type are left out.
        let odd = json!({ "view": 9, "difficulty": "hard", "ext.nope.x": 1, "ext.hockey.nope": 1 });
        let kept = with_host_rules(&me, Some(&odd));
        assert_eq!((kept.view, kept.difficulty), (4, me.difficulty));
        assert!(!kept.extensions.contains_key("nope"));
        assert_eq!(with_host_rules(&me, None), me);
    }
}
