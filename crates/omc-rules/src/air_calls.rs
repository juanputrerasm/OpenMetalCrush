//! A computer truck's horn or YeeHaw high in the air, ported from OpenMTM2 `src/game/air-calls.js` (MONSTER.EXE
//! `0x41e030`; Community Patch 3 `FUN_140214740`, the same rule with its switches; CP3_EXE_ANALYSIS.md 3).
//!
//! With all four wheels off the ground, `h` is the body's height over the ground. Over 10 ft, each frame (the game's
//! ran at about 30 a second) a computer truck sounds off when `rand() % N < 1.5 h`: N is 5000, or with CP3's "Reduce
//! Yee-Haw/Horn Freq." `((slot x 7 + 3) % 5) x 5000 + 30000`. It then honks or whoops, one or the other at random;
//! CP3's "Opponents Horn" and "Opponents Yee-Haw" switch each off.

use crate::sound_model::Random;

pub const AIR_CALL_FT: f64 = 10.0;
pub const AIR_CALL_RATE: f64 = 1.5;
pub const AIR_CALL_RANGE: f64 = 5000.0;
pub const GAME_FRAMES_PER_S: f64 = 30.0;

/// The settings' switches: CP3's `aiHorn`, `aiYeeHaw` (both on by default) and `aiSfxReduce` (off).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AirCallSwitches {
    pub horn: bool,
    pub yeehaw: bool,
    pub reduce: bool,
}

impl Default for AirCallSwitches {
    fn default() -> Self {
        AirCallSwitches { horn: true, yeehaw: true, reduce: false }
    }
}

/// What a computer truck calls out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AirCall {
    Horn,
    YeeHaw,
}

/// The range the chance is drawn from for the truck in `slot`.
pub fn air_call_range(slot: usize, reduce: bool) -> f64 {
    if reduce {
        ((slot * 7 + 3) % 5) as f64 * 5000.0 + 30000.0
    } else {
        AIR_CALL_RANGE
    }
}

/// What a computer truck `slot` that is `h` ft up (all four wheels off) says over `dt` seconds.
pub fn air_call(h: f64, slot: usize, dt: f64, switches: AirCallSwitches, random: Random) -> Option<AirCall> {
    if h.is_nan() || h <= AIR_CALL_FT || dt.is_nan() || dt <= 0.0 || (!switches.horn && !switches.yeehaw) {
        return None;
    }
    let chance = ((AIR_CALL_RATE * h * GAME_FRAMES_PER_S * dt) / air_call_range(slot, switches.reduce)).min(1.0);
    if random() >= chance {
        return None;
    }
    if switches.horn && switches.yeehaw {
        return Some(if random() < 0.5 { AirCall::Horn } else { AirCall::YeeHaw });
    }
    Some(if switches.horn { AirCall::Horn } else { AirCall::YeeHaw })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_over_10_ft_by_the_games_chance() {
        let on = AirCallSwitches::default();
        assert_eq!(air_call(9.9, 0, 1.0, on, &mut || 0.0), None);
        assert_eq!(air_call(20.0, 0, 1.0 / 30.0, on, &mut || 0.0059), Some(AirCall::Horn));
        assert_eq!(air_call(20.0, 0, 1.0 / 30.0, on, &mut || 0.0061), None);
    }

    #[test]
    fn cp3_switches() {
        let mut draws = vec![0.0, 0.7].into_iter();
        let both = AirCallSwitches { horn: true, yeehaw: true, reduce: false };
        assert_eq!(air_call(50.0, 0, 1.0, both, &mut || draws.next().unwrap()), Some(AirCall::YeeHaw));
        assert_eq!(air_call(50.0, 0, 1.0, AirCallSwitches { horn: false, ..both }, &mut || 0.0), Some(AirCall::YeeHaw));
        assert_eq!(air_call(50.0, 0, 1.0, AirCallSwitches { yeehaw: false, ..both }, &mut || 0.0), Some(AirCall::Horn));
        assert_eq!(air_call(50.0, 0, 1.0, AirCallSwitches { horn: false, yeehaw: false, reduce: false }, &mut || 0.0), None);
        assert_eq!(air_call_range(0, false), 5000.0);
        let mut ranges: Vec<f64> = (0..5).map(|s| air_call_range(s, true)).collect();
        ranges.sort_by(|a, b| a.partial_cmp(b).unwrap());
        assert_eq!(ranges, [30000.0, 35000.0, 40000.0, 45000.0, 50000.0]);
    }
}
