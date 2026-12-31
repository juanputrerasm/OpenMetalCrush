//! The lists, ranges and readings the Options panel shows, each from the OpenMTM2 module that owns it (named on each
//! item). Pure helpers over `Settings`; the panel itself is `omc-ui`'s.

use crate::settings::{NetSettings, Settings};

/// The Dust and Sparks sliders' steps (`game/tire-effects.js` `DUST_LEVEL_NAMES`, `SPARK_LEVEL_NAMES`).
pub const DUST_LEVEL_NAMES: [&str; 4] = ["None", "Few", "Normal", "Many"];
pub const SPARK_LEVEL_NAMES: [&str; 4] = ["None", "Few", "Normal", "Many"];
const DEFAULT_DUST_LEVEL: u32 = 1;
const DEFAULT_SPARK_LEVEL: u32 = 2;

/// The Dust slider's level (`game/tire-effects.js` `dustLevel`): 0 when the dust is off.
pub fn dust_level(s: &Settings) -> u32 {
    if !s.dust_effects {
        0
    } else if s.dust_amount <= 3 {
        s.dust_amount
    } else {
        DEFAULT_DUST_LEVEL
    }
}

/// The Sparks slider's level (`game/tire-effects.js` `sparkLevel`).
pub fn spark_level(s: &Settings) -> u32 {
    if !s.sparks {
        0
    } else if s.spark_amount <= 3 {
        s.spark_amount
    } else {
        DEFAULT_SPARK_LEVEL
    }
}

/// The Evo grass slider's steps (`render/evo-grass.js` `GRASS_LEVEL_NAMES`).
pub const GRASS_LEVEL_NAMES: [&str; 5] = ["None", "Near", "Medium", "Far", "Very far"];
const DEFAULT_GRASS_LEVEL: u32 = 2;

/// `render/evo-grass.js` `grassLevel`.
pub fn grass_level(s: &Settings) -> u32 {
    if !s.evo_grass {
        0
    } else if (s.evo_grass_range as usize) < GRASS_LEVEL_NAMES.len() {
        s.evo_grass_range
    } else {
        DEFAULT_GRASS_LEVEL
    }
}

/// The Rumble effects slider's steps (`ui/options-panel.js` `RUMBLE_LEVEL_NAMES`, `game/input/rumble.js` levels 1 to 3).
pub const RUMBLE_LEVEL_NAMES: [&str; 3] = ["Hits", "Hits + ground", "All"];

/// The Frame rate limit's rates (`render/frame-limit.js` `FPS_LIMITS`).
pub const FPS_LIMITS: [u32; 9] = [24, 30, 45, 60, 75, 90, 120, 144, 240];

/// The course map's line scale (`render/minimap.js` `MAP_LINE_MIN`, `MAP_LINE_MAX`, `mapLineScale`).
pub const MAP_LINE_MIN: f64 = 0.25;
pub const MAP_LINE_MAX: f64 = 1.75;
pub fn map_line_scale(v: f64) -> f64 {
    if v.is_finite() {
        v.clamp(MAP_LINE_MIN, MAP_LINE_MAX)
    } else {
        1.0
    }
}

/// The race HUD's text size, percent (OMC only, not in OpenMTM2): Options' slider's range and step, 100 the game's.
pub const HUD_TEXT_SIZE_MIN: u32 = 50;
pub const HUD_TEXT_SIZE_MAX: u32 = 150;
pub const HUD_TEXT_SIZE_STEP: u32 = 10;
/// The race HUD's text scale from the setting: 0.5 to 1.5, 1 the game's.
pub fn hud_text_scale(percent: u32) -> f64 {
    f64::from(percent.clamp(HUD_TEXT_SIZE_MIN, HUD_TEXT_SIZE_MAX)) / 100.0
}

/// RCAS sharpening slider range and step (percent, 0 to 100) for temporal upscaling (TAAU).
pub const SHARPNESS_MIN: u32 = 0;
pub const SHARPNESS_MAX: u32 = 100;
pub const SHARPNESS_STEP: u32 = 10;

/// RCAS sharpening strength, 0.0 (off) to 1.0 (strongest).
pub fn sharpness_amount(percent: u32) -> f32 {
    percent.clamp(SHARPNESS_MIN, SHARPNESS_MAX) as f32 / 100.0
}

/// The map's see-through share (`render/minimap.js` `MAP_TRANSPARENCY_MAX`, `mapTransparency`).
pub const MAP_TRANSPARENCY_MAX: f64 = 0.9;
pub fn map_transparency(v: f64) -> f64 {
    if v.is_finite() {
        v.clamp(0.0, MAP_TRANSPARENCY_MAX)
    } else {
        0.0
    }
}

/// The names' see-through share (`render/name-tag-style.js` `NAME_TRANSPARENCY_MAX`, `nameTransparency`).
pub const NAME_TRANSPARENCY_MAX: f64 = 0.9;
pub fn name_transparency(v: f64) -> f64 {
    if v.is_finite() {
        v.clamp(0.0, NAME_TRANSPARENCY_MAX)
    } else {
        0.0
    }
}

/// Community Patch 3's AI Speed, percent, with Community Patch 4 beta 0.56's range (`game/ai-speed.js` `AI_SPEED`).
pub const AI_SPEED_MIN: u32 = 50;
pub const AI_SPEED_MAX: u32 = 130;
pub const AI_SPEED_STEP: u32 = 5;
pub const AI_SPEED_DEFAULT: u32 = 100;

/// `game/ai-speed.js` `aiSpeedPercent`.
pub fn ai_speed_percent(value: f64) -> u32 {
    if !value.is_finite() {
        return AI_SPEED_DEFAULT;
    }
    (value.round() as i64).clamp(AI_SPEED_MIN as i64, AI_SPEED_MAX as i64) as u32
}

/// The AI Speed shown (`game/ai-speed.js` `effectiveAiSpeed`): a tournament's or a room's value is locked.
pub fn effective_ai_speed(setting: f64, tournament: Option<f64>, room: Option<f64>) -> (u32, bool) {
    if let Some(t) = tournament.filter(|v| v.is_finite()) {
        return (ai_speed_percent(t), true);
    }
    if let Some(r) = room.filter(|v| v.is_finite()) {
        return (ai_speed_percent(r), true);
    }
    (ai_speed_percent(setting), false)
}

/// Wheels damage's "back on after" choices, seconds, 0 never (`game/extensions/loose-wheels.js` `REPAIR_CHOICES`).
pub const REPAIR_CHOICES: [u32; 4] = [5, 8, 12, 0];

/// The external views' field of view, degrees across 4:3 (`game/cameras.js` `FOV_ACROSS_MIN`, `_MAX`, the game's).
pub const FOV_ACROSS_MIN: f64 = 60.0;
pub const FOV_ACROSS_MAX: f64 = 120.0;
pub const GAME_FOV_ACROSS_DEG: f64 = 90.0;

/// The Opponent frame rate list (`ui/options-panel.js`).
pub const OPPONENT_FPS: [u32; 6] = [15, 20, 24, 30, 45, 60];

/// The chat's modes (`game/chat.js` `CHAT_MODES`).
pub const CHAT_MODES: [&str; 3] = ["all", "team", "off"];

/// What the chat shows (`game/chat.js` `chatSettings`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatSettings {
    pub mode: &'static str,
    pub lines: u32,
    pub fade_s: u32,
    pub muted: Vec<String>,
}

/// `game/chat.js` `chatSettings`.
pub fn chat_settings(net: &NetSettings) -> ChatSettings {
    let mode = CHAT_MODES.iter().copied().find(|m| *m == net.chat).unwrap_or("all");
    let muted = net.muted.iter().map(|n| n.trim()).filter(|n| !n.is_empty()).map(String::from).collect();
    ChatSettings { mode, lines: net.chat_lines.clamp(3, 10), fade_s: net.chat_fade_s.clamp(4, 30), muted }
}

/// `muted` with `name` added or taken out (`game/chat.js` `setMuted`).
pub fn set_muted(muted: &[String], name: &str, on: bool) -> Vec<String> {
    let same = |a: &str| a.trim().to_lowercase() == name.trim().to_lowercase();
    let mut kept: Vec<String> = muted.iter().filter(|m| !same(m)).cloned().collect();
    if on && !name.trim().is_empty() {
        kept.push(name.trim().to_string());
    }
    kept
}

/// The chat box in a single-player race (`game/chat.js` `soloChatOn`): off while the caption bar is.
pub fn solo_chat_on(s: &Settings) -> bool {
    s.solo_chat && !s.caption_bar
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hud_text_size_is_the_games_by_default_and_kept_in_its_range() {
        let s = Settings::default();
        assert_eq!(s.hud_text_size, 100);
        assert_eq!(hud_text_scale(s.hud_text_size), 1.0);
        assert_eq!(hud_text_scale(50), 0.5);
        assert_eq!(hud_text_scale(150), 1.5);
        assert_eq!(hud_text_scale(10), 0.5);
        assert_eq!(hud_text_scale(400), 1.5);
        // Saved with the other settings, under its camelCase key.
        let back = Settings::from_json(&Settings { hud_text_size: 70, ..Settings::default() }.to_json());
        assert_eq!(back.hud_text_size, 70);
        assert_eq!(Settings::default().to_value()["hudTextSize"], 100);
    }

    #[test]
    fn the_sliders_read_their_switches() {
        let mut s = Settings::default();
        assert_eq!((dust_level(&s), spark_level(&s), grass_level(&s)), (1, 2, 2));
        s.dust_effects = false;
        s.evo_grass = false;
        assert_eq!((dust_level(&s), grass_level(&s)), (0, 0));
    }

    #[test]
    fn names_speeds_and_places() {
        assert_eq!(ai_speed_percent(200.0), 130);
        assert_eq!(effective_ai_speed(90.0, Some(110.0), None), (110, true));
        assert_eq!(set_muted(&["Bob".into()], " bob", false), Vec::<String>::new());
        assert_eq!(set_muted(&[], "Ann", true), vec!["Ann".to_string()]);
    }
}
