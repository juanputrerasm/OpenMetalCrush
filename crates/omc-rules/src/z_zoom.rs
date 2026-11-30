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
    fn the_zoom_factor() {
        assert_eq!(zoom_factor(ZOOM_MIN), 16.0);
        assert_eq!(zoom_factor(ZOOM_MAX), 0.5);
    }
}
