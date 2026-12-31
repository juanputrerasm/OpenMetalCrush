//! When the display refreshes, as Windows tells it (OMC only: a browser's animation frame carries its refresh). winit
//! gives a monitor's rate from its display mode, a whole number of hertz, so with V-sync on frames paced by it slip
//! against the real refreshes (`FrameLimiter::take_on`). The desktop's compositor knows both the exact interval and
//! when the last refresh came. On the other systems there is no clock, and the listed rate is used as it was.

use omc_rules::frame_limit::RefreshClock;
use std::time::Instant;

/// A refresh older than this (ms) is no clock: the compositor has stopped telling.
const STALE_MS: f64 = 2000.0;

#[derive(Debug, Default)]
pub struct DisplayClock {
    /// The refresh told of the last time, ms since launch.
    last: Option<f64>,
}

impl DisplayClock {
    /// The display's refreshes now, for a window on a monitor listed at `hz`. Asked once a second.
    pub fn read(&mut self, launched: Instant, hz: Option<f64>) -> Option<RefreshClock> {
        let told = last_refresh().map(|(age_ms, period_ms)| (launched.elapsed().as_secs_f64() * 1e3 - age_ms, age_ms, period_ms));
        self.take(told, hz)
    }

    /// `told`: the refresh's time (ms since launch), its age and the interval.
    fn take(&mut self, told: Option<(f64, f64, f64)>, hz: Option<f64>) -> Option<RefreshClock> {
        let clock = told.filter(|t| t.1.abs() < STALE_MS).and_then(|(at, _, period)| RefreshClock::from_reading(at, period, hz, self.last));
        self.last = clock.map(|c| c.at_ms);
        clock
    }
}

/// How long ago the last refresh came and the interval between them, ms.
#[cfg(windows)]
fn last_refresh() -> Option<(f64, f64)> {
    /// `DWM_TIMING_INFO` (dwmapi.h, packed to a byte), of which only the first fields are read.
    #[repr(C, packed(1))]
    struct TimingInfo {
        size: u32,
        rate_refresh: [u32; 2],
        qpc_refresh_period: u64,
        rate_compose: [u32; 2],
        qpc_vblank: u64,
        rest: [u8; 256],
    }
    const _: () = assert!(std::mem::size_of::<TimingInfo>() == 292);
    #[link(name = "dwmapi")]
    extern "system" {
        fn DwmGetCompositionTimingInfo(window: *mut std::ffi::c_void, info: *mut TimingInfo) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn QueryPerformanceCounter(count: *mut i64) -> i32;
        fn QueryPerformanceFrequency(per_second: *mut i64) -> i32;
    }
    // SAFETY: all zeroes is a value of every field.
    let mut info: TimingInfo = unsafe { std::mem::zeroed() };
    info.size = std::mem::size_of::<TimingInfo>() as u32;
    let (mut now, mut per_second) = (0i64, 0i64);
    // SAFETY: plain Win32 calls, each writing one value of the size given; the window is null, as Windows asks since 8.1.
    let ok = unsafe { DwmGetCompositionTimingInfo(std::ptr::null_mut(), &mut info) >= 0 && QueryPerformanceFrequency(&mut per_second) != 0 && QueryPerformanceCounter(&mut now) != 0 };
    let (vblank, period) = (info.qpc_vblank, info.qpc_refresh_period);
    if !ok || per_second <= 0 || vblank == 0 || period == 0 {
        return None;
    }
    let ms = 1e3 / per_second as f64;
    // Signed: the refresh told of can be the one about to come.
    Some(((now - vblank as i64) as f64 * ms, period as f64 * ms))
}

#[cfg(not(windows))]
fn last_refresh() -> Option<(f64, f64)> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_is_the_displays_exact_refresh() {
        let r = 1000.0 / 74.97;
        let mut c = DisplayClock::default();
        // The first reading has the system's own interval, the next the one measured between the two.
        let first = c.take(Some((1000.0, 3.0, r + 0.004)), Some(75.0)).unwrap();
        assert_eq!((first.at_ms, first.interval_ms), (1000.0, r + 0.004));
        let next = c.take(Some((1000.0 + 75.0 * r, 5.0, r - 0.004)), Some(75.0)).unwrap();
        assert!((next.interval_ms - r).abs() < 1e-9);
        // The same refresh told of again (the compositor at rest): its own interval.
        assert_eq!(c.take(Some((1000.0 + 75.0 * r, 900.0, r)), Some(75.0)).unwrap().interval_ms, r);
    }

    #[test]
    fn another_displays_clock_and_an_old_one_are_not_taken() {
        let mut c = DisplayClock::default();
        assert_eq!(c.take(Some((1000.0, 3.0, 1000.0 / 60.0)), Some(144.0)), None);
        assert_eq!(c.take(Some((1000.0, 2500.0, 1000.0 / 60.0)), Some(60.0)), None);
        assert_eq!(c.take(None, Some(60.0)), None);
        assert_eq!(c.take(Some((1000.0, 3.0, 0.0)), Some(60.0)), None);
        // 59.94 listed as 59 or as 60.
        assert!(c.take(Some((1000.0, 3.0, 1000.0 / 59.94)), Some(59.0)).is_some());
        assert!(c.take(Some((2000.0, 3.0, 1000.0 / 59.94)), Some(60.0)).is_some());
    }
}
