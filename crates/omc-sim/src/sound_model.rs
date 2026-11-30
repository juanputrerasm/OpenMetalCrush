//! Port of OpenMTM2's `src/game/sound-model.js`, the part the session reads: when two trucks' meeting is a new crash
//! (`truckCrashSound`, 0x429cb0). The sound choices themselves are the audio's.

/// A pair that last pushed on each other this long ago meets anew, seconds.
pub const CRASH_APART_S: f64 = 0.25;
/// The least closing speed of a crash, ft/s.
pub const CRASH_MIN_FT_S: f64 = 6.0;
