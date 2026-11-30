//! Summit Rumble's scoring sounds, ported from OpenMTM2 `src/game/summit-sounds.js` (MONSTER_EXE_ANALYSIS.md 6.3,
//! 0x42a090): what the player's score change calls for, and the one handle the game keeps for them.

use openphotex_sim::mtm2::race::summit::SUMMIT_KNOCK_OFF;

/// A scoring cue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SummitCue {
    Knock,
    Lose,
    Score,
}

/// A cue's sample (SOUND\<name>.WAV), its gain, and whether it cuts the last cue short or waits for it to end.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CueSpec {
    pub sample: &'static str,
    pub gain: f64,
    pub interrupts: bool,
}

impl SummitCue {
    pub fn spec(self) -> CueSpec {
        match self {
            SummitCue::Knock => CueSpec { sample: "BUZZER3", gain: 1.4, interrupts: true },
            SummitCue::Lose => CueSpec { sample: "BUZZ3", gain: 1.5, interrupts: false },
            SummitCue::Score => CueSpec { sample: "SHUTTER", gain: 1.25, interrupts: false },
        }
    }
}

/// The cue a score change calls for: a knock-off (a fall of 50 or more), a point lost, ten won, or None.
pub fn summit_cue(previous: Option<f64>, score: f64) -> Option<SummitCue> {
    let previous = previous?;
    if score == previous {
        return None;
    }
    if score > previous {
        return Some(SummitCue::Score);
    }
    Some(if previous - score >= SUMMIT_KNOCK_OFF { SummitCue::Knock } else { SummitCue::Lose })
}

/// What `SummitSounds::update` asks of the mixer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SummitPlay {
    pub cue: SummitCue,
    /// Stop the cue still playing first.
    pub stop_last: bool,
}

/// The game's one handle: a knock-off stops the last cue, the others are skipped while it still plays
/// (`createSummitSounds`).
#[derive(Debug, Clone, Default)]
pub struct SummitSounds {
    last: Option<f64>,
}

impl SummitSounds {
    /// The player's score this frame, and whether the last cue still plays: the cue to play, or None.
    pub fn update(&mut self, score: f64, last_playing: bool) -> Option<SummitPlay> {
        let cue = summit_cue(self.last, score);
        self.last = Some(score);
        let cue = cue?;
        if last_playing && !cue.spec().interrupts {
            return None;
        }
        Some(SummitPlay { cue, stop_last: last_playing })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cues_and_samples() {
        assert_eq!(summit_cue(None, 0.0), None);
        assert_eq!(summit_cue(Some(10.0), 10.0), None);
        assert_eq!(summit_cue(Some(0.0), 10.0), Some(SummitCue::Score));
        assert_eq!(summit_cue(Some(10.0), 9.0), Some(SummitCue::Lose));
        assert_eq!(summit_cue(Some(10.0), -40.0), Some(SummitCue::Knock));
        assert_eq!(summit_cue(Some(10.0), -41.0), Some(SummitCue::Knock));
        assert_eq!((SummitCue::Knock.spec().sample, SummitCue::Knock.spec().gain), ("BUZZER3", 1.4));
        assert_eq!((SummitCue::Lose.spec().sample, SummitCue::Lose.spec().gain), ("BUZZ3", 1.5));
        assert_eq!((SummitCue::Score.spec().sample, SummitCue::Score.spec().gain), ("SHUTTER", 1.25));
    }

    #[test]
    fn one_handle() {
        let mut s = SummitSounds::default();
        assert_eq!(s.update(0.0, false), None);
        assert_eq!(s.update(10.0, false).map(|p| p.cue), Some(SummitCue::Score));
        assert_eq!(s.update(20.0, true), None, "skipped while the shutter plays");
        assert_eq!(s.update(-30.0, true), Some(SummitPlay { cue: SummitCue::Knock, stop_last: true }));
        assert_eq!(s.update(-31.0, false).map(|p| p.cue), Some(SummitCue::Lose));
    }
}
