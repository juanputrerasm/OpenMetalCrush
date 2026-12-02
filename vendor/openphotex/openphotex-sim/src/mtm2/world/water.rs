//! Port of `src/sim/mtm2/world/water.ts`: the MTM2 water level (MTM2_PHYSICS.md §2.4).
//!
//! - The level's `!waterHeight` is in half feet: the game keeps it as `value << 7` in its height units of 1/256 ft
//!   (terrain heights are the RAW byte << 9). 0 means the level has no water, and the level then stays at 0 ft.
//! - During a race the surface bobs: level = base + sin(phase) × 0.25 ft, the phase turning once every 8 s. In Snow
//!   it stays at the base (the water is frozen).
//! - The game advances the phase by dt / 8 each frame in 16.16 fixed point; here it is a function of race time,
//!   which is the same up to per-frame truncation.
//!
//! The sine is the game's 256-step table: sin(i · 2π / 256) × 65536, truncated, interpolated linearly on the low byte
//! of a 16-bit phase. The TS caches the table; it is computed per entry here (the same values).

use crate::mtm2::math::to_int32;

/// Height units of the game's level geometry: 256 per foot (a 2 ft height step is 512).
const UNITS_PER_FT: f64 = 256.0;
const WAVE_PERIOD_S: f64 = 8.0;

/// Table entry `i`: trunc(sin(i · 2π / 256) × 65536).
fn entry(i: i32) -> f64 {
    (((i as f64) * 0.02454369260546875).sin() * 65536.0).trunc()
}

/// The game's fixed-point sine: phase 0..0xffff is one turn, result ±65536.
pub fn fixed_sin(phase: i32) -> f64 {
    let i = (phase >> 8) & 0xff;
    let a = entry(i);
    a + ((entry(i + 1) - a) * (phase & 0xff) as f64 / 256.0).trunc()
}

/// The water level in feet at `race_time_s` seconds into the race, or None when the level has no water. `lvl_value`
/// is the LVL `!waterHeight` (half feet).
pub fn water_level_ft(lvl_value: Option<f64>, race_time_s: f64, snow: bool) -> Option<f64> {
    let lvl = lvl_value.filter(|&v| v != 0.0 && !v.is_nan())?;
    let base = lvl * 128.0;
    if snow {
        return Some(base / UNITS_PER_FT);
    }
    let phase = to_int32((race_time_s * 65536.0) / WAVE_PERIOD_S) & 0xffff;
    let wave = ((fixed_sin(phase) / 256.0).trunc() / 4.0).trunc();
    Some((base + wave) / UNITS_PER_FT)
}

/// Community Patch 4 2.0.52.4's tide (CP4_ENGINE_UPDATES.md 7.4): the phase advances once a physics tick, at a fixed
/// rate with the remainder carried, so the surface steps at the tick rate (25 Hz) whatever the frame rate. It
/// restarts at a race start, a restart, a saved-game load and an attract start; a resumed race keeps it. The rate is
/// the game's: one turn (0x10000) every 8 s, the step tick * 0x10000 / 8 split into its whole part and a carried
/// fraction.
#[derive(Debug, Clone)]
pub struct Tide {
    /// The LVL !waterHeight, half feet (0 or None: no water).
    pub lvl_value: Option<f64>,
    /// 16-bit phase, and the carried fraction of a phase unit.
    pub phase: i32,
    pub carry: f64,
    /// Phase units a tick.
    pub step: f64,
    pub snow: bool,
}

pub fn create_tide(lvl_value: Option<f64>, tick_s: f64, snow: bool) -> Tide {
    Tide { lvl_value, phase: 0, carry: 0.0, step: (tick_s * 65536.0) / WAVE_PERIOD_S, snow }
}

/// Back to the start (a race start, restart, saved-game load or attract start).
pub fn reset_tide(t: &mut Tide) {
    t.phase = 0;
    t.carry = 0.0;
}

/// One physics tick.
pub fn tide_tick(t: &mut Tide) {
    let due = t.step + t.carry;
    let whole = due.floor();
    t.carry = due - whole;
    t.phase = to_int32(t.phase as f64 + whole) & 0xffff;
}

/// The track's water level now, feet, or None without water; the base in Snow.
pub fn tide_level_ft(t: &Tide) -> Option<f64> {
    let lvl = t.lvl_value.filter(|&v| v != 0.0 && !v.is_nan())?;
    let base = lvl * 128.0;
    if t.snow {
        return Some(base / UNITS_PER_FT);
    }
    Some((base + ((fixed_sin(t.phase) / 256.0).trunc() / 4.0).trunc()) / UNITS_PER_FT)
}
