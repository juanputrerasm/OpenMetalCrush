//! The world's sound rules, the pure part of OpenMTM2 `src/audio/world-audio.js`: the ambient list's room, the
//! checkpoint and lap cues and their gains, the music's level.

/// The ambient sound list's room (CP4_EXE_ANALYSIS.md 17.1): of the entries the weather allows, in the file's order,
/// the first 10 looping and the first 40 one-shot sounds are kept.
pub const AMBIENT_LOOPS_MAX: usize = 10;
pub const AMBIENT_SHOTS_MAX: usize = 40;

/// A tracker module's extra gain over a WAV loop (about 7 dB, to the engine's level).
pub const MOD_MUSIC_GAIN: f64 = 2.2;

pub const THUNDER: [&str; 4] = ["THUNDR3B", "THUNDR5", "THUNDR6B", "THUNDR9B"];
/// The rain loop's level in the port's mix.
pub const RAIN_LOOP_GAIN: f64 = 0.55;
/// The slowest a truck may close on an object for its sound, ft/s (the port's floor; the game has none).
pub const HIT_MIN_SPEED: f64 = 2.0;

/// The stock checkpoint and lap sounds (MONSTER_EXE_ANALYSIS.md, "Track ambience").
pub const STOCK_CHECKPOINT: &str = "airhorn.wav";
pub const STOCK_LAP: &str = "check2.wav";

/// The checkpoint and lap sounds' gain (MONSTER.EXE 0x41bbd0): 1.7, or 8.0 when the name begins "screa".
pub const CUE_GAIN: f64 = 1.7;
pub const SCREAM_CUE_GAIN: f64 = 8.0;

/// A cue's gain by its file name.
pub fn cue_gain(name: &str) -> f64 {
    let file = name.rsplit(['\\', '/']).next().unwrap_or(name);
    if file.len() >= 5 && file[..5].eq_ignore_ascii_case("screa") {
        SCREAM_CUE_GAIN
    } else {
        CUE_GAIN
    }
}

/// The checkpoint and lap sounds a level's script names, the stock ones in place of any it does not name.
pub fn checkpoint_sounds(checkpoint_wav: Option<&str>, finish_lap_wav: Option<&str>) -> (String, String) {
    let pick = |v: Option<&str>, stock: &str| v.filter(|s| !s.is_empty()).unwrap_or(stock).to_string();
    (pick(checkpoint_wav, STOCK_CHECKPOINT), pick(finish_lap_wav, STOCK_LAP))
}

/// Whether a looping object sound is a crossing bell (it rings while a train is near it).
pub fn is_bell(sound: &str) -> bool {
    sound.len() >= 5 && sound[..5].eq_ignore_ascii_case("cross")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stock_cues() {
        assert_eq!(checkpoint_sounds(None, None), ("airhorn.wav".into(), "check2.wav".into()));
        assert_eq!(checkpoint_sounds(Some("scream4.wav"), Some("")), ("scream4.wav".into(), "check2.wav".into()));
    }

    #[test]
    fn cue_gains() {
        assert_eq!(cue_gain("airhorn.wav"), 1.7);
        assert_eq!(cue_gain("mm1waypt.wav"), 1.7);
        assert_eq!(cue_gain("SCREAM4.WAV"), 8.0);
        assert_eq!(cue_gain("Screamer.wav"), 8.0);
        assert_eq!(cue_gain("scre.wav"), 1.7);
    }
}
