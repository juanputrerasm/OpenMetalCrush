//! Port of `src/sim/mtm2/time.ts`: the game's time base, 16.16 fixed-point seconds, 0x10000 = 1 s (A§5). Race
//! timers, replay stamps and network times use it.

pub const FIXED_ONE: f64 = 65536.0;

pub fn seconds_to_fixed(seconds: f64) -> f64 {
    (seconds * FIXED_ONE).trunc()
}

pub fn fixed_to_seconds(fixed: f64) -> f64 {
    fixed / FIXED_ONE
}
