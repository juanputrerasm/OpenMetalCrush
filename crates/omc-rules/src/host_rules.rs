//! Host rules (online rooms, server 0.4.0 `rules`), ported from OpenMTM2 `src/game/host-rules.js`: the game rules the
//! room's owner decides for everyone, sent as one flat object with the race's start and applied over each player's own
//! settings for that race only. What each player keeps for themselves (cameras, keys, gamepad, graphics, sound) is not
//! a rule.
//!
//! Rule names are the settings' keys as OpenMTM2 stores them (camelCase); an extension's settings travel as
//! `ext.<extension id>.<key>`. The settings are read and written through their stored JSON, so a rule is the same
//! value in both games.
//!
//! Every `Settings` key must be classified here:
//! - `HOST_RULE_KEYS` are the room owner's rules, sent to every player online. `AI_RULE_KEYS` is the subset that only
//!   tunes computer trucks, so it is not saved in replay conditions.
//! - `EXTRA_RACE_RULE_KEYS` are simulation or driving options shared in replay/event conditions that are not room
//!   rules. Along with the non-AI `HOST_RULE_KEYS`, these are the shared race rules restored from a replay.
//! - `LOCAL_SETTING_KEYS` are player-local preferences (camera, input, graphics, audio, UI, network setup, ...). They
//!   are never shared or saved in race conditions.
//!
//! An option that changes how the race runs (physics, rules, laps, grip, driving aids) belongs in the first two
//! groups; only what changes what this player sees or hears locally belongs in `LOCAL_SETTING_KEYS`. When adding a
//! `Settings` field, add its camelCase JSON key to one of these lists. The `every_setting_is_classified` test
//! serializes `Settings::default()` and fails, naming the key, if it is missing or listed twice.

use crate::extension_settings::{extension_by_id, settings_for_extension, EXTENSIONS};
use crate::settings::Settings;
use serde_json::{Map, Value};

/// The settings the owner decides for the room (`HOST_RULE_KEYS`).
pub const HOST_RULE_KEYS: [&str; 16] = [
    "physics", "aiBehaviour", "aiSpeed", "opponentFps", "sonicTrucks", "shiftInAuto", "checkpointHeli", "difficulty", "cp4Collision",
    // Community Patch 4 beta 0.55's race rules (OpenMTM2 docs/CP4_EXE_ANALYSIS.md 24).
    "cp4DragNoHeli", "cp4DragStayCrashed", "cp4DragSidewaysDq", "cp4HeliSegmentStart", "cp4CpuSelfRight", "cp4LowSpeedNeutral",
    // Beta 0.56's Accurate Hit Spin (OpenMTM2 docs/CP4_056_FEATURES.md 5.2, 8.2).
    "cp4HitSpin",
];

/// Host rules that tune only computer trucks or their driver: a fair race against a recorded truck does not need
/// them, though a room still sends them to its host.
pub const AI_RULE_KEYS: [&str; 4] = ["aiBehaviour", "aiSpeed", "opponentFps", "sonicTrucks"];

/// Simulation and driving options shared for a fair replay race that are not room host rules (the room sends
/// Wheels damage separately, and these stay with each player online). `difficulty` stays a shared rule for rooms and
/// events: in MTM2 it changes the player's transfer ratio, Rookie analog steering and the friction circle above
/// Rookie as well as the computer trucks. A live ghost race keeps the driver's own skill level (see
/// `RaceConditions::apply_to_ghost_settings`).
pub const EXTRA_RACE_RULE_KEYS: [&str; 14] = [
    "heliResponse", "crashDamage", "looseWheels", "looseWheelsRepairS", "autoShift", "steeringResponse", "steerModel", "steerRange",
    "steerExpo", "steerSpeedSens", "fullAutopilot", "autoStage", "cprSkill", "cp4SubstepsOffline",
];

/// How a `Settings` key is shared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingClass {
    /// Shared with the room by an online host, and saved in replay/event conditions when it shapes the race.
    SharedRaceRule,
    /// Sent by an online host for the computer trucks only; not saved in replay conditions.
    AiHostRule,
    /// Player-local preference, never shared or saved in race conditions.
    Local,
}

/// The class of a `Settings` key, or `None` when a new field has not been classified yet. Every key in
/// `Settings::default()` must return `Some`; the `every_setting_is_classified` test enforces this.
pub fn setting_class(key: &str) -> Option<SettingClass> {
    if AI_RULE_KEYS.contains(&key) {
        Some(SettingClass::AiHostRule)
    } else if HOST_RULE_KEYS.contains(&key) || EXTRA_RACE_RULE_KEYS.contains(&key) {
        Some(SettingClass::SharedRaceRule)
    } else if LOCAL_SETTING_KEYS.contains(&key) {
        Some(SettingClass::Local)
    } else {
        None
    }
}

/// Whether a setting is a shared race rule for a fair replay race (a room rule other than the AI-only keys, or one of
/// the extra simulation rules). A new shared rule added to either list is saved in replay conditions automatically.
pub fn is_shared_race_rule(key: &str) -> bool {
    setting_class(key) == Some(SettingClass::SharedRaceRule)
}

/// `Settings` keys that are this player's own preferences or machine state, never shared as room rules or saved in
/// replay conditions. See the module docs for how to classify a new option.
pub const LOCAL_SETTING_KEYS: [&str; 214] = [
    "aa", "advancedFollowHill", "aiHorn", "aiNames", "aiSfxReduce", "aiSpeedDrag", "aiSpeedRumble", "aiYeeHaw",
    "ambientOcclusion", "autoFullscreen", "backdrops", "balancedFollowHill", "bindings", "cameraClearance", "cameraFollowSlope", "cameraFovZoom",
    "cameraSystem", "cameraTilt", "cameraTiltSwap", "cameraTurn", "cameraZoom", "captionBar", "chaseFov", "chaseMirror",
    "chaseMirrorSize", "cloudCover", "cloudQuality", "cloudSize", "cockpitLook", "commentary", "commentaryTruckNames", "cp3Commentary",
    "cp4GroundBoxDetail", "cp4NormalMapStrength", "cp4ShadowShells", "cp4TerrainNormalAlways", "cp4TerrainNormalStrength", "cp4VegetationShadows", "cp4WaterNormalAlways", "cp4WaterNormalStrength",
    "cp4WaterfallDroplets", "cp4Waterfalls", "cpxWalls", "dashboard", "defaultCircuitLaps", "defaultCircuitLapsOn", "defaultOpponents", "defaultRallyLaps",
    "defaultRallyLapsOn", "defaultSummitMinutes", "defaultSummitMinutesOn", "detailLevel", "developer", "disabledExtensions", "dragBeams", "dragRoster",
    "dragRosterSize", "dragSplitScreen", "drawCells", "dustAmount", "dustEffects", "enhancedWater", "evoEngineCounters", "evoForest",
    "evoForestModelFt", "evoGrass", "evoGrassRange", "evoLife", "evoParticles", "extensionTrucks", "extensions", "finder",
    "flyControls", "fpsCounter", "fpsLimit", "fpsLimitValue", "freeLook", "freeLookDrag", "freeLookHold", "freeLookInvert",
    "gameMode", "glossyPaint", "graphics", "graphicsApi", "greyDust", "groundBoxGrain", "groundDetail", "hdWeather",
    "hudTextSize", "inertiaLens", "introVideos", "kookyHorn", "language", "laps", "lensEffects", "lighting",
    "look", "mapCheckpoint", "mapLineWidth", "mapStyle", "mapTransparency", "menuMusic", "minimap", "mirrorOn",
    "momentaryCockpitLookBack", "momentaryExternalLookBack", "mouseWheelFovZoom", "mouseWheelZoom", "mouseWheelZoomReverse", "mtm1EarthSky", "mtm1NoOverlap", "mtm1Particles",
    "mtm1Sounds", "mtm1TrucksApart", "mtm2Blimp", "nameTransparency", "names", "naturalLight", "net", "nightGlow",
    "nightSky", "omcMounts", "openMapMode", "openMapZoom", "opponentTrucks", "opponents", "optionsWindowHeight", "originalBackdrops",
    "padAxisBindings", "padBindings", "padDeadZone", "padPedals", "padRumble", "padRumbleLevel", "padRumbleStrength", "padSteering",
    "pbrAutoMaps", "pbrMaterialStrength", "pbrMaterials", "pbrPacks", "pipelineCache", "podWindowHeight", "raceLine", "rainPuddles",
    "randomClouds", "realisticCrush", "realisticSky", "realisticWater", "reflections", "renderScale", "replayEffects", "replayFreeLook",
    "resultVideos", "richParticles", "rtAmbientOcclusion", "rtGi", "rtGiQuality", "rtLampShadows", "rtReflections", "rtShadows",
    "rtVegetationShadows", "saveHallReplays", "screenSpaceReflections", "sharpness", "shortViewCycle", "shortViews", "showHiddenTracks", "skin",
    "skipStartScreen", "snowCover", "soloChat", "sound", "sparkAmount", "sparks", "startPlace", "sunFlare",
    "systemFont", "taau", "teamPicks", "terrainDetail", "terrainOverlap", "terrainSmoothing", "textCommentary", "textureSize",
    "timeOfDay", "timingHud", "tireTracks", "trackAiSpeeds", "trackFilter", "trackFilterOpen", "trackLengths", "trackType",
    "trackTypeOpen", "truckEngineSounds", "truckGrime", "truckLamps", "truckReflections", "txvFog", "txvSky", "txvSkyImage",
    "units", "version", "view", "volumetricWeather", "vr", "vsync", "waterReflections", "waterSplash",
    "weather", "weatherAmount", "wheel", "wording", "zModeCameras", "zModeZoom",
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

    #[test]
    fn shared_race_rules_leave_out_only_the_ai_host_rules() {
        for key in HOST_RULE_KEYS {
            assert_eq!(is_shared_race_rule(key), !AI_RULE_KEYS.contains(&key), "{key}");
        }
        // Difficulty stays a shared room/event rule: MTM2 changes the player's transfer ratio, Rookie analog steering
        // and the friction circle above Rookie with it; ghost races preserve the live driver's own difficulty.
        assert!(is_shared_race_rule("difficulty"));
        for key in ["heliResponse", "looseWheelsRepairS", "crashDamage", "cp4DragNoHeli"] {
            assert!(is_shared_race_rule(key), "{key}");
        }
        assert!(!is_shared_race_rule("view"));
        assert!(!is_shared_race_rule("cameraSystem"));
    }

    #[test]
    fn every_setting_is_classified() {
        use std::collections::BTreeSet;
        let all = Settings::default().to_value();
        let keys: BTreeSet<&str> = all.as_object().expect("Settings serializes as an object").keys().map(String::as_str).collect();
        for key in &keys {
            let class = setting_class(key).unwrap_or_else(|| panic!(
                "Settings option `{key}` is not classified in host_rules.rs. Add its JSON key to HOST_RULE_KEYS \
                 (shared room rule), EXTRA_RACE_RULE_KEYS (shared replay/event simulation rule), or \
                 LOCAL_SETTING_KEYS (player-local preference)."
            ));
            if class == SettingClass::AiHostRule {
                assert!(HOST_RULE_KEYS.contains(key), "AI_RULE_KEYS entry `{key}` must also be in HOST_RULE_KEYS");
            }
        }
        for (name, list) in [("HOST_RULE_KEYS", &HOST_RULE_KEYS[..]), ("EXTRA_RACE_RULE_KEYS", &EXTRA_RACE_RULE_KEYS[..]), ("LOCAL_SETTING_KEYS", &LOCAL_SETTING_KEYS[..])] {
            for key in list {
                assert!(keys.contains(key), "{name} lists `{key}`, which is not a Settings key");
            }
        }
        for (a_name, a) in [("HOST_RULE_KEYS", &HOST_RULE_KEYS[..]), ("EXTRA_RACE_RULE_KEYS", &EXTRA_RACE_RULE_KEYS[..])] {
            for (b_name, b) in [("EXTRA_RACE_RULE_KEYS", &EXTRA_RACE_RULE_KEYS[..]), ("LOCAL_SETTING_KEYS", &LOCAL_SETTING_KEYS[..])] {
                if a_name == b_name {
                    continue;
                }
                for key in a {
                    assert!(!b.contains(key), "`{key}` is listed in both {a_name} and {b_name}");
                }
            }
        }
        for key in AI_RULE_KEYS {
            assert!(HOST_RULE_KEYS.contains(&key), "AI-only rule `{key}` must also be a host rule");
        }
    }
}
