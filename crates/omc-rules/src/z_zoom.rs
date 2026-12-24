//! Z mode's zoom, and the Z-mode cameras option's hold of it, ported from OpenMTM2 `src/game/z-zoom.js` (its Node test
//! is in tests/camera-controls.test.mjs).

/// Z mode's zoom (MONSTER_EXE_ANALYSIS.md 11): the camera's 16.16 zoom value moves by 0x1000 within 0x1000..0x20000.
pub const ZOOM_ONE: f64 = 65536.0;
pub const ZOOM_STEP: f64 = 4096.0;
pub const ZOOM_MIN: f64 = 4096.0;
pub const ZOOM_MAX: f64 = 131072.0;

/// How much nearer a zoom value brings the view: 16 at 0x1000, a half at 0x20000.
pub fn zoom_factor(value: f64) -> f64 {
    ZOOM_ONE / value
}

/// A zoom key held (the port's own): after ZOOM_HOLD_S seconds the zoom goes on at ZOOM_HOLD_DOUBLINGS a second (from
/// 1x to 0.5x in one second), changing by the same proportion all the way.
pub const ZOOM_HOLD_S: f64 = 0.25;
pub const ZOOM_HOLD_DOUBLINGS: f64 = 1.0;

/// The next zoom value for a hold of `way` (-1 out, +1 in) over `dt` seconds, held to the game's range.
pub fn held_zoom(value: f64, way: f64, dt: f64) -> f64 {
    if way == 0.0 || dt.is_nan() || dt <= 0.0 {
        return value;
    }
    (value * 2f64.powf(-way * ZOOM_HOLD_DOUBLINGS * dt)).clamp(ZOOM_MIN, ZOOM_MAX)
}

/// Independent lens input. A tap gives the original Z-mode step; holding
/// continues smoothly after its delay. The direction is sampled from either
/// input device, not from camera tilt, normal distance zoom or a mode flag.
#[derive(Debug, Clone, Copy, Default)]
pub struct FovZoomInput {
    way: f64,
    held_for: f64,
}

impl FovZoomInput {
    pub fn step(&mut self, value: f64, way: f64, dt: f64) -> Option<f64> {
        let way = if way > 0.0 { 1.0 } else if way < 0.0 { -1.0 } else { 0.0 };
        if way == 0.0 {
            *self = Self::default();
            return None;
        }
        if !dt.is_finite() || dt <= 0.0 { return None; }
        let next = if self.way != way {
            self.way = way;
            self.held_for = 0.0;
            (value - way * ZOOM_STEP).clamp(ZOOM_MIN, ZOOM_MAX)
        } else {
            let before = self.held_for;
            self.held_for += dt.min(0.1);
            let active = (self.held_for - ZOOM_HOLD_S).max(0.0) - (before - ZOOM_HOLD_S).max(0.0);
            held_zoom(value, way, active)
        };
        (next != value).then_some(next)
    }
}

/// A wheel notch (100 normalized pixels) is the original FOV key step.
/// Fractional scroll deltas work too; positive deltas zoom out.
pub fn wheel_zoom(value: f64, delta_y: f64) -> Option<f64> {
    if kept_zoom(value).is_none() || !delta_y.is_finite() || delta_y == 0.0 {
        return None;
    }
    let next = (value + (delta_y / 100.0) * ZOOM_STEP).clamp(ZOOM_MIN, ZOOM_MAX);
    (next != value).then_some(next)
}

/// A kept zoom value (`settings.zModeZoom`) if it is one, else None.
pub fn kept_zoom(value: f64) -> Option<f64> {
    (value.is_finite() && (ZOOM_MIN..=ZOOM_MAX).contains(&value)).then_some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_held_zoom_key_goes_from_1x_to_half_in_a_second_within_the_games_range() {
        let mut v = ZOOM_ONE;
        for _ in 0..100 {
            v = held_zoom(v, -1.0, 0.01);
        }
        assert!((v - 2.0 * ZOOM_ONE).abs() < 1.0);
        assert_eq!(held_zoom(ZOOM_MAX, -1.0, 1.0), ZOOM_MAX);
        assert_eq!(held_zoom(ZOOM_MIN, 1.0, 1.0), ZOOM_MIN);
        assert_eq!(kept_zoom(32768.0), Some(32768.0));
        assert_eq!(kept_zoom(5.0), None);
        assert_eq!(kept_zoom(f64::NAN), None);
    }

    #[test]
    fn fov_tap_hold_reverse_and_release_keep_the_original_zoom_range() {
        let mut input = FovZoomInput::default();
        let mut value = input.step(ZOOM_ONE, 1.0, 0.016).unwrap();
        assert_eq!(value, ZOOM_ONE - ZOOM_STEP);
        assert_eq!(input.step(value, 1.0, 0.1), None);
        for _ in 0..100 {
            value = input.step(value, 1.0, 0.016).unwrap_or(value);
        }
        assert!(value < ZOOM_ONE - ZOOM_STEP);
        assert_eq!(input.step(value, 0.0, 0.016), None);
        assert_eq!(input.step(value, -1.0, 0.016), Some((value + ZOOM_STEP).min(ZOOM_MAX)));
        assert_eq!(input.step(ZOOM_MIN, 1.0, 0.016), None);
    }

    #[test]
    fn a_wheel_notch_matches_the_key_step_and_keeps_the_lens_limits() {
        assert_eq!(wheel_zoom(ZOOM_ONE, -100.0), Some(ZOOM_ONE - ZOOM_STEP));
        assert_eq!(wheel_zoom(ZOOM_ONE, 100.0), Some(ZOOM_ONE + ZOOM_STEP));
        assert_eq!(wheel_zoom(ZOOM_ONE, -250.0), Some(ZOOM_ONE - 2.5 * ZOOM_STEP));
        assert_eq!(wheel_zoom(ZOOM_ONE, 10.0), Some(ZOOM_ONE + 0.1 * ZOOM_STEP));
        assert_eq!(wheel_zoom(ZOOM_ONE, -1e8), Some(ZOOM_MIN));
        assert_eq!(wheel_zoom(ZOOM_ONE, 1e8), Some(ZOOM_MAX));
        assert_eq!(wheel_zoom(ZOOM_MAX, 100.0), None);
        assert_eq!(wheel_zoom(ZOOM_MIN, -100.0), None);
        assert_eq!(wheel_zoom(ZOOM_ONE, f64::NAN), None);
        assert_eq!(wheel_zoom(ZOOM_ONE, 0.0), None);
    }

    #[test]
    fn the_zoom_factor() {
        assert_eq!(zoom_factor(ZOOM_MIN), 16.0);
        assert_eq!(zoom_factor(ZOOM_MAX), 0.5);
    }
}
