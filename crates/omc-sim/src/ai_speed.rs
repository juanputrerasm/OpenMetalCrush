//! Port of OpenMTM2's `src/game/ai-speed.js`: AI Speed, from Community Patch 3 (docs/CP3_EXE_ANALYSIS.md 5).
//!
//! A whole percent, 50 to 130 (Community Patch 4 beta 0.56; 70 before), default 100. It multiplies each computer truck's autopilot target speed and engine
//! torque by percent / 100. The player's truck and trucks another machine drives are never scaled. A running
//! tournament's own value takes its place.

use openphotex_sim::mtm2::{js_round, max, min};

/// The setting's bounds, step and default, percent.
pub const AI_SPEED_MIN: f64 = 50.0;
pub const AI_SPEED_MAX: f64 = 130.0;
pub const AI_SPEED_STEP: f64 = 5.0;
pub const AI_SPEED_DEFAULT: f64 = 100.0;

/// The setting as the game reads it: a whole percent clamped to 50..130; anything unreadable is 100.
pub fn ai_speed_percent(value: Option<f64>) -> f64 {
    let n = js_round(value.unwrap_or(f64::NAN));
    if !n.is_finite() {
        return AI_SPEED_DEFAULT;
    }
    min(AI_SPEED_MAX, max(AI_SPEED_MIN, n))
}

/// The factor the simulation applies, or None at 100 % (the game scales only when the factor is not 1).
pub fn ai_speed_factor(value: Option<f64>) -> Option<f64> {
    let percent = ai_speed_percent(value);
    if percent == 100.0 { None } else { Some(percent / 100.0) }
}

/// The AI Speed in force and whether something other than the Options value set it: a running tournament's own
/// value comes first, then an online room's, then the player's setting.
pub fn effective_ai_speed(setting: Option<f64>, tournament: Option<f64>, room: Option<f64>) -> (f64, bool) {
    if let Some(t) = tournament.filter(|t| t.is_finite()) {
        return (ai_speed_percent(Some(t)), true);
    }
    if let Some(r) = room.filter(|r| r.is_finite()) {
        return (ai_speed_percent(Some(r)), true);
    }
    (ai_speed_percent(setting), false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamps_and_defaults() {
        assert_eq!(ai_speed_factor(Some(100.0)), None);
        assert_eq!(ai_speed_factor(Some(150.0)), Some(1.3));
        assert_eq!(ai_speed_factor(Some(10.0)), Some(0.5));
        assert_eq!(ai_speed_percent(None), 100.0);
        assert_eq!(ai_speed_percent(Some(84.5)), 85.0);
    }
}
