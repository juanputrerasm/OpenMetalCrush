//! The race conditions a replay was recorded under, stored in a trailing
//! `OpenMTM2 conditions` block of the `.rpl` file after the counted records and the other OpenMTM2 blocks.
//!
//! Classic Monster Truck Madness 2 and Community Patch 3 read exactly `demoRecordCount` records and stop, so the
//! trailing block is ignored by them; the game's own replay reader skips headings it does not know. The block is
//! versioned JSON so fields can be added without breaking older readers. It holds the shared race rules that affect
//! the simulation and its finish times, so reloading a replay can restore the same physics, CP4/race rules, start
//! position, helicopter timing and wheel repair time. The shared keys live in `host_rules` (room host rules except
//! the AI-only ones, plus simulation and driving options), so a new shared rule is picked up automatically. Weather
//! and detail level are already in the replay header. `difficulty` is saved for the record and shared event rules; a
//! live ghost race keeps the driver's own skill level instead. See `host_rules` for the classification every
//! `Settings` key must have (`SharedRaceRule`, `AiHostRule` or `Local`); only shared race rules are saved here.

use crate::host_rules::is_shared_race_rule;
use crate::settings::{HeliResponse, Physics, Settings};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// The heading line of the conditions block in a replay file.
pub const CONDITIONS_HEADING: &str = "OpenMTM2 conditions";
/// The block's version.
pub const CONDITIONS_VERSION: u32 = 1;

/// A race's shared physics-relevant conditions, as a flat map of the settings' camelCase keys and their JSON values.
/// The keys come from `host_rules::is_shared_race_rule` (room rules except the AI-only ones, plus simulation and
/// driving options), so a new shared rule is saved automatically. `physics` is the resolved model (`resolvePhysics`),
/// never Auto or Track; `difficulty` is the actual race difficulty; `startPlace` is the Start position option and
/// `startSlot` the recorded 0-based grid slot that fixes a Random start.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RaceConditions {
    rules: Map<String, Value>,
}

impl RaceConditions {
    /// The conditions of a race built from `s`, with the resolved `physics` and the recorded race `difficulty` and
    /// `start_slot`. AI-only host rules are left out. `difficulty` is recorded for the board and shared event rules;
    /// a live race against a recorded ghost uses the driver's own skill level (`apply_to_ghost_settings`).
    pub fn from_settings(s: &Settings, physics: Physics, difficulty: u32, start_slot: Option<usize>) -> RaceConditions {
        let stored = match serde_json::to_value(s) {
            Ok(Value::Object(m)) => m,
            _ => Map::new(),
        };
        let mut rules = Map::new();
        for (key, value) in stored {
            if is_shared_race_rule(&key) && key != "physics" {
                rules.insert(key, value);
            }
        }
        rules.insert("physics".into(), Value::String(physics.as_str().into()));
        rules.insert("difficulty".into(), Value::from(difficulty));
        rules.insert("startPlace".into(), stored_get_start_place(s));
        if let Some(slot) = start_slot {
            rules.insert("startSlot".into(), Value::from(slot.min(u32::MAX as usize) as u32));
        }
        RaceConditions { rules }
    }

    /// The raw shared rule map (for inspection or comparing two recordings).
    pub fn rules(&self) -> &Map<String, Value> {
        &self.rules
    }

    /// The resolved physics model stored for the race.
    pub fn physics(&self) -> Option<Physics> {
        self.rules.get("physics").and_then(Value::as_str).and_then(Physics::parse)
    }

    /// The recorded rescue response.
    pub fn heli_response(&self) -> Option<HeliResponse> {
        self.rules.get("heliResponse").and_then(Value::as_str).and_then(HeliResponse::parse)
    }

    /// The recorded 0-based grid slot, when the conditions came from a race that saved one.
    pub fn start_slot(&self) -> Option<usize> {
        self.rules.get("startSlot").and_then(Value::as_u64).map(|slot| slot as usize)
    }

    /// The recorded race difficulty, when the conditions have one.
    pub fn difficulty(&self) -> Option<u32> {
        self.rules.get("difficulty").and_then(Value::as_u64).map(|d| d as u32)
    }

    /// The start position to use when racing again: the recorded grid slot (as a 1-based Start position) when there
    /// was one, else the stored Start position option.
    pub fn effective_start_place(&self) -> u32 {
        self.rules
            .get("startSlot")
            .and_then(Value::as_u64)
            .map(|slot| (slot as u32).saturating_add(1))
            .or_else(|| self.rules.get("startPlace").and_then(Value::as_u64).map(|place| place as u32))
            .unwrap_or(0)
    }

    /// Put these conditions into `s` for a live race against a recorded ghost: each shared rule (physics, CP4 rules,
    /// helicopter, wheel repair and driving options) and the start position, but not `difficulty`. A Rookie racing a
    /// Professional recording stays Rookie, and a Professional racing a Rookie recording keeps the Professional
    /// handling and friction circle.
    pub fn apply_to_ghost_settings(&self, s: &mut Settings) {
        let difficulty = s.difficulty;
        self.apply_to_settings(s);
        s.difficulty = difficulty;
    }

    /// Put these conditions into `s`: each shared rule (physics, CP4 rules, difficulty, helicopter, wheel repair and
    /// driving options) and the start position. Purely player/UI preferences and AI-only rules stay as they are.
    pub fn apply_to_settings(&self, s: &mut Settings) {
        for (key, value) in &self.rules {
            if key == "startSlot" || (key != "startPlace" && !is_shared_race_rule(key)) {
                continue;
            }
            let mut map = match serde_json::to_value(&*s) {
                Ok(Value::Object(m)) => m,
                _ => continue,
            };
            map.insert(key.clone(), value.clone());
            if let Ok(out) = serde_json::from_value::<Settings>(Value::Object(map)) {
                *s = out;
            }
        }
        if self.rules.contains_key("startPlace") || self.rules.contains_key("startSlot") {
            let place = self.effective_start_place();
            let mut map = match serde_json::to_value(&*s) {
                Ok(Value::Object(m)) => m,
                _ => return,
            };
            map.insert("startPlace".into(), Value::from(place));
            if let Ok(out) = serde_json::from_value::<Settings>(Value::Object(map)) {
                *s = out;
            }
        }
    }
}

fn stored_get_start_place(s: &Settings) -> Value {
    serde_json::to_value(s).ok().and_then(|v| v.get("startPlace").cloned()).unwrap_or_else(|| Value::from(s.start_place))
}

/// The conditions block's lines, CRLF as the rest of a replay file.
pub fn conditions_block(conditions: &RaceConditions) -> String {
    let json = serde_json::to_string(conditions).unwrap_or_else(|_| "{}".into());
    format!("{CONDITIONS_HEADING}\r\n{CONDITIONS_VERSION}\r\n{json}\r\n")
}

/// Append a conditions block to a replay's text (after the counted records and the other trailing blocks, where
/// classic MTM2 ignores it).
pub fn append_conditions(text: &mut String, conditions: &RaceConditions) {
    if !text.ends_with("\r\n") {
        text.push_str("\r\n");
    }
    text.push_str(&conditions_block(conditions));
}

/// Read the conditions block from a replay's text, searching from the end for a valid trailing block; `None` for a
/// replay without one or a damaged/newer block.
pub fn parse_conditions(text: &str) -> Option<RaceConditions> {
    let lines: Vec<&str> = text.lines().map(|l| l.trim_end_matches('\r')).collect();
    for at in (0..lines.len()).rev() {
        if lines[at] != CONDITIONS_HEADING {
            continue;
        }
        let Some(version) = lines.get(at + 1).and_then(|v| v.parse::<u32>().ok()) else { continue };
        if version != CONDITIONS_VERSION {
            continue;
        }
        let Some(json) = lines.get(at + 2) else { continue };
        if let Ok(conditions) = serde_json::from_str(json) {
            return Some(conditions);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{AiBehaviour, Cp4Collision, CprSkill, HeliResponse, Physics, SteerModel};
    use openphotex::mtm::replay::{parse_mtm_replay_text, write_mtm_replay, MtmReplay};

    fn replay() -> MtmReplay {
        MtmReplay {
            level: "tpark.sit".into(), weather: 0.0, detail_level: 2.0, vehicles: vec![], objects: vec![],
            records: vec![], samples: None, crush: None, penalties: None, parts: None,
        }
    }

    #[test]
    fn the_conditions_block_round_trips_and_keeps_the_replay_readable() {
        let s = Settings {
            physics: Physics::Cp4, ai_behaviour: AiBehaviour::Mtm2, ai_speed: 115, opponent_fps: 60, difficulty: 2,
            start_place: 4, sonic_trucks: true, shift_in_auto: false, checkpoint_heli: true, heli_response: HeliResponse::Classic,
            cp4_collision: Cp4Collision::Classic, cp4_substeps_offline: true, cp4_drag_no_heli: true, cp4_drag_stay_crashed: true,
            cp4_drag_sideways_dq: true, cp4_heli_segment_start: true, cp4_cpu_self_right: true, cp4_low_speed_neutral: true,
            auto_shift: false, steering_response: 12, steer_model: SteerModel::Expo, steer_range: 80, steer_expo: 70,
            steer_speed_sens: 25, crash_damage: false, loose_wheels: false, loose_wheels_repair_s: 12, full_autopilot: true,
            auto_stage: false, cpr_skill: CprSkill::Professional, ..Default::default()
        };
        let c = RaceConditions::from_settings(&s, Physics::Cp4, 2, Some(3));
        let mut text = write_mtm_replay(&replay());
        append_conditions(&mut text, &c);
        assert!(parse_mtm_replay_text(&text).is_some(), "the game's reader ignores the unknown trailing block");
        assert_eq!(parse_conditions(&text), Some(c.clone()));
        assert_eq!(c.effective_start_place(), 4);
        // Version 1's fields are the settings' names, so they can be inspected plainly.
        assert!(text.contains("OpenMTM2 conditions\r\n1\r\n{"));
        assert!(text.contains("\"physics\":\"cp4\""));
        assert!(text.contains("\"heliResponse\":\"classic\""));
        assert!(text.contains("\"looseWheelsRepairS\":12"));
        assert!(text.contains("\"difficulty\":2"));
        // AI-only host rules are not needed for a fair replay race.
        assert!(!text.contains("aiBehaviour"));
        assert!(!text.contains("aiSpeed"));
        assert!(!text.contains("opponentFps"));
        assert!(!text.contains("sonicTrucks"));
        assert!(text.contains("\"shiftInAuto\":false"));

        let mut back = Settings { ai_behaviour: AiBehaviour::Mtm1, ai_speed: 77, opponent_fps: 99, sonic_trucks: true, ..Default::default() };
        c.apply_to_settings(&mut back);
        assert_eq!(back.physics, Physics::Cp4);
        assert_eq!((back.ai_behaviour, back.ai_speed, back.opponent_fps, back.sonic_trucks), (AiBehaviour::Mtm1, 77, 99, true), "AI-only settings stay as they were");
        assert_eq!(back.difficulty, 2);
        assert_eq!(back.start_place, 4);
        assert_eq!(back.heli_response, HeliResponse::Classic);
        assert!(back.checkpoint_heli && back.cp4_heli_segment_start && back.full_autopilot && !back.auto_stage);
        assert_eq!(back.loose_wheels_repair_s, 12);
        assert_eq!(back.cpr_skill, CprSkill::Professional);
        assert!(back.cp4_substeps_offline && back.cp4_low_speed_neutral);
    }

    #[test]
    fn a_ghost_race_keeps_the_live_drivers_own_difficulty() {
        let pro = RaceConditions::from_settings(&Settings { difficulty: 2, ..Default::default() }, Physics::Cp4, 2, Some(1));
        let mut rookie = Settings { difficulty: 0, ..Default::default() };
        pro.apply_to_ghost_settings(&mut rookie);
        assert_eq!(rookie.difficulty, 0, "a Rookie racing a Professional recording stays Rookie");
        assert_eq!(rookie.physics, Physics::Cp4, "the recording's shared rules still apply");
        let rookie_cond = RaceConditions::from_settings(&Settings { difficulty: 0, ..Default::default() }, Physics::Omtm2, 0, None);
        let mut pro_driver = Settings { difficulty: 2, ..Default::default() };
        rookie_cond.apply_to_ghost_settings(&mut pro_driver);
        assert_eq!(pro_driver.difficulty, 2, "a Professional racing a Rookie recording keeps Professional handling");
    }

    #[test]
    fn a_heading_line_in_the_replay_header_does_not_hide_the_trailing_conditions() {
        use openphotex::mtm::replay::MtmReplayVehicle;
        let mut r = replay();
        r.vehicles.push(MtmReplayVehicle { truck: "A.TRK".into(), driver: "OpenMTM2 conditions".into() });
        let c = RaceConditions::from_settings(&Settings::default(), Physics::Omtm2, 1, None);
        let mut text = write_mtm_replay(&r);
        append_conditions(&mut text, &c);
        assert_eq!(parse_conditions(&text), Some(c));
    }

    #[test]
    fn a_random_start_is_fixed_to_the_recorded_grid_slot_and_older_replays_have_none() {
        let s = Settings { start_place: 0, ..Default::default() };
        let c = RaceConditions::from_settings(&s, Physics::Omtm2, 1, Some(2));
        assert_eq!(c.effective_start_place(), 3);
        let mut back = Settings::default();
        c.apply_to_settings(&mut back);
        assert_eq!(back.start_place, 3);
        assert_eq!(parse_conditions(&write_mtm_replay(&replay())), None);
    }
}
