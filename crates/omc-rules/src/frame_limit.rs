//! The frame rate limit (Options, Display, "Frame rate limit"). Ports OpenMTM2 `src/render/frame-limit.js`.
//!
//! Each frame is given a due time one interval after the last one's due time, not after the moment it happened to be
//! drawn. Frames then come evenly spaced at the chosen rate even when the clock that asks for them (the display's
//! refresh, or the loop with V-sync off) ticks at a rate that does not divide it: 60 on a 75 Hz display draws four
//! refreshes of five. A frame that comes later than a whole interval starts the schedule again from itself, so a stall
//! is not followed by a burst of catch-up frames.

use crate::settings::Settings;

/// The rates offered, frames a second (`FPS_LIMITS`).
pub const FPS_LIMITS: [u32; 9] = [24, 30, 45, 60, 75, 90, 120, 144, 240];
/// A tick this close to its due time is taken (ms): the timer and the refresh both jitter.
const SLACK_MS: f64 = 0.75;

/// The interval the settings ask for in ms, or 0 for no limit (`limitIntervalMs`).
pub fn limit_interval_ms(settings: &Settings) -> f64 {
    interval_ms(settings.fps_limit, settings.fps_limit_value)
}

/// `limitIntervalMs` from the two settings: `fpsLimit` and `fpsLimitValue` (0 reads as 60, as `|| 60` does).
pub fn interval_ms(on: bool, value: u32) -> f64 {
    if !on {
        return 0.0;
    }
    let fps = if value == 0 { 60 } else { value }.clamp(10, 1000);
    1000.0 / fps as f64
}

/// `createFrameLimiter`.
#[derive(Debug, Clone)]
pub struct FrameLimiter {
    due: f64,
}

impl Default for FrameLimiter {
    fn default() -> Self {
        FrameLimiter { due: f64::NEG_INFINITY }
    }
}

impl FrameLimiter {
    /// Whether a frame asked for at `now` (ms) is drawn under an interval of `interval_ms` (0: always).
    pub fn take(&mut self, now: f64, interval_ms: f64) -> bool {
        if interval_ms.is_nan() || interval_ms <= 0.0 {
            self.due = f64::NEG_INFINITY;
            return true;
        }
        if now < self.due - SLACK_MS {
            return false;
        }
        self.due = if now - self.due > interval_ms { now + interval_ms } else { self.due + interval_ms };
        true
    }

    /// Milliseconds until the next frame is due (0 when one is due now).
    pub fn wait(&self, now: f64) -> f64 {
        (self.due - SLACK_MS - now).max(0.0)
    }

    pub fn reset(&mut self) {
        self.due = f64::NEG_INFINITY;
    }
}

#[cfg(test)]
mod tests {
    // tests/frame-limit.test.mjs
    use super::*;

    fn drawn_over(tick_ms: f64, interval: f64) -> f64 {
        let seconds = 10.0;
        let mut limiter = FrameLimiter::default();
        let mut drawn = 0;
        let mut now = 0.0;
        while now < seconds * 1000.0 {
            if limiter.take(now, interval) {
                drawn += 1;
            }
            now += tick_ms;
        }
        drawn as f64 / seconds
    }

    #[test]
    fn the_limit_is_off_unless_switched_on() {
        assert_eq!(interval_ms(false, 60), 0.0);
        assert_eq!(interval_ms(true, 60), 1000.0 / 60.0);
        assert_eq!(interval_ms(true, 0), 1000.0 / 60.0);
        let s = Settings::default();
        assert_eq!(limit_interval_ms(&s), 0.0);
    }

    #[test]
    fn a_fast_timer_is_held_to_the_chosen_rate() {
        assert!((drawn_over(4.0, 1000.0 / 60.0) - 60.0).abs() < 1.5);
        assert!((drawn_over(1.0, 1000.0 / 90.0) - 90.0).abs() < 1.5);
    }

    #[test]
    fn sixty_on_a_75_hz_display_draws_60_frames_a_second() {
        assert!((drawn_over(1000.0 / 75.0, 1000.0 / 60.0) - 60.0).abs() < 1.5);
    }

    #[test]
    fn a_stall_is_not_followed_by_a_burst_of_frames() {
        let mut limiter = FrameLimiter::default();
        assert!(limiter.take(0.0, 16.0));
        assert!(limiter.take(200.0, 16.0));
        assert!(!limiter.take(204.0, 16.0));
        assert!(limiter.take(216.0, 16.0));
    }
}
