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

/// A frame's time (ms) (`frameTime`): the display's refresh the frame is drawn for when there is one (`refresh_ms`),
/// else `now_ms` (V-sync off), never before `last_ms`. Not the moment the frame's code starts to run: that moves with
/// whatever ran just before it, a few milliseconds a frame, while the frames are still shown a whole refresh apart. The
/// race is drawn at this time, so its trucks then moved by uneven amounts between evenly spaced pictures: a small but
/// steady stutter, plainest at 60 Hz, where a simulation step is a refresh.
pub fn frame_time(refresh_ms: Option<f64>, last_ms: f64, now_ms: f64) -> f64 {
    refresh_ms.filter(|t| t.is_finite() && *t > 0.0).unwrap_or(now_ms).max(last_ms)
}

/// The refresh a frame starting at `now_ms` is drawn for, with V-sync on a display that refreshes every `interval_ms`
/// (OMC's own: a native window is given no refresh time as a browser's animation frame is): the last frame's time on by
/// the whole number of refreshes nearest to the time passed. None when the frame came more than half a refresh early
/// (the schedule is lost: a stall, V-sync just turned on), so it is timed by `now_ms` and the next frames by it.
pub fn refresh_time(now_ms: f64, last_ms: f64, interval_ms: f64) -> Option<f64> {
    if interval_ms.is_nan() || interval_ms <= 0.0 || !last_ms.is_finite() || now_ms < last_ms {
        return None;
    }
    let refreshes = ((now_ms - last_ms) / interval_ms).round();
    (refreshes >= 1.0).then_some(last_ms + refreshes * interval_ms)
}

/// How long before a limited frame is due the loop wakes to wait for it, ms (OMC's own; OpenMTM2's `nextDelay` sleeps to
/// 1 ms before with `setTimeout`). A native run loop's timer wakes late by up to a few milliseconds (measured on macOS,
/// hidden at 60 FPS: with 1 ms a quarter of the frames began 1 to 3.5 ms after their due time, the next one on time, so
/// the frames came 15 and 18 ms apart; with 4 ms none did), and the frame waits for its due time from there.
pub const WAKE_EARLY_MS: f64 = 4.0;

/// How long the loop sleeps before the next limited frame, ms, `wait_ms` before it is due (`nextDelay`).
pub fn sleep_ms(wait_ms: f64) -> f64 {
    (wait_ms.floor() - WAKE_EARLY_MS).max(0.0)
}

/// A frame's time as the FPS counter takes it, ms (OMC's own). Under the frame rate limit (`interval_ms`) a frame timed
/// by the display's refreshes (`refresh_ms`, V-sync on) is shown on a refresh, so at a rate the display's does not
/// divide the frames come a whole number of refreshes apart, the one under the interval or the one over it: 60 FPS on
/// a 165 Hz display is 3, 3, 3 and 2 refreshes, 18.18 and 12.12 ms, 16.67 ms on average, and every frame over 17.67 ms
/// read as a slow one. Such a frame reads as the interval. One a refresh or more further off (a missed refresh, a
/// stall) reads as it came, and so does every frame with no limit or no refresh.
pub fn counted_frame_ms(frame_ms: f64, interval_ms: f64, refresh_ms: Option<f64>) -> f64 {
    let Some(r) = refresh_ms.filter(|r| r.is_finite() && *r > 0.0) else { return frame_ms };
    if interval_ms.is_nan() || interval_ms <= 0.0 {
        return frame_ms;
    }
    let per_frame = interval_ms / r;
    let refreshes = (frame_ms / r).round();
    // A limit the refresh divides (60 FPS at 60 or 120 Hz): its own number of refreshes only.
    let (fewest, most) = if (per_frame - per_frame.round()).abs() < 1e-3 { (per_frame.round(), per_frame.round()) } else { (per_frame.floor(), per_frame.ceil()) };
    if refreshes >= fewest.max(1.0) && refreshes <= most { interval_ms } else { frame_ms }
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

    // OpenMTM2 tests/frame-limit.test.mjs: "a frame keeps the display's refresh time, not the moment its code ran".
    #[test]
    fn a_frame_keeps_the_displays_refresh_time_not_the_moment_its_code_ran() {
        // At 60 Hz, refreshes 16.67 ms apart while the code starts up to 3 ms late: the race is drawn at the refresh.
        let refresh = [1000.0, 1016.667, 1033.333, 1050.0];
        let ran = [1000.4, 1019.6, 1033.5, 1052.9];
        let mut last = 0.0;
        let times: Vec<f64> = (0..4).map(|i| {
            last = frame_time(Some(refresh[i]), last, ran[i]);
            last
        }).collect();
        assert_eq!(times, refresh);
        // V-sync off has no refresh: the moment the frame runs.
        assert_eq!(frame_time(None, 1050.0, 1055.2), 1055.2);
        // Never before the last frame (V-sync switched back on).
        assert_eq!(frame_time(Some(1054.0), 1055.2, 1056.0), 1055.2);
    }

    #[test]
    fn the_loop_wakes_early_enough_for_a_late_timer() {
        assert_eq!(sleep_ms(16.2), 12.0);
        assert_eq!(sleep_ms(4.9), 0.0);
        assert_eq!(sleep_ms(0.0), 0.0);
    }

    #[test]
    fn a_limited_frame_on_the_refreshes_either_side_of_the_interval_counts_as_the_interval() {
        let i = 1000.0 / 60.0;
        // 60 FPS on 165 Hz: 3 and 2 refreshes.
        let r = 1000.0 / 165.0;
        assert_eq!(counted_frame_ms(3.0 * r, i, Some(r)), i);
        assert_eq!(counted_frame_ms(2.0 * r, i, Some(r)), i);
        // A refresh more: a slow frame, as it came.
        assert_eq!(counted_frame_ms(4.0 * r, i, Some(r)), 4.0 * r);
        assert_eq!(counted_frame_ms(1.0 * r, i, Some(r)), r);
        // 60 FPS on 60 Hz: one refresh; a missed one reads 33 ms.
        let r = 1000.0 / 60.0;
        assert_eq!(counted_frame_ms(r, i, Some(r)), i);
        assert_eq!(counted_frame_ms(2.0 * r, i, Some(r)), 2.0 * r);
        // 60 FPS on 120 Hz: two refreshes, not one or three.
        let r = 1000.0 / 120.0;
        assert_eq!(counted_frame_ms(2.0 * r, i, Some(r)), i);
        assert_eq!(counted_frame_ms(3.0 * r, i, Some(r)), 3.0 * r);
        // No limit, or no refresh (V-sync off): as it came.
        assert_eq!(counted_frame_ms(18.18, 0.0, Some(1000.0 / 165.0)), 18.18);
        assert_eq!(counted_frame_ms(18.18, i, None), 18.18);
    }

    #[test]
    fn a_frame_starting_late_or_early_is_timed_by_the_refresh_it_is_drawn_for() {
        let r = 1000.0 / 60.0;
        let mut last = 1000.0;
        for ran in [1019.6, 1033.5, 1052.9, 1066.0] {
            let t = refresh_time(ran, last, r).unwrap();
            assert!((t - ran).abs() <= r / 2.0);
            assert!((((t - 1000.0) / r) - ((t - 1000.0) / r).round()).abs() < 1e-9);
            last = t;
        }
        // A skipped refresh is two on.
        assert!((refresh_time(1000.0 + 2.0 * r + 2.0, 1000.0, r).unwrap() - (1000.0 + 2.0 * r)).abs() < 1e-9);
        // More than half a refresh early: no refresh to keep.
        assert_eq!(refresh_time(1005.0, 1000.0, r), None);
        assert_eq!(refresh_time(1010.0, 1000.0, 0.0), None);
    }
}
