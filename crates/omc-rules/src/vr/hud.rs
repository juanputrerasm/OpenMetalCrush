//! How often the headset's HUD boards are drawn again and the FPS rows on the timing board,
//! ported from OpenMTM2 `src/game/vr/hud.js` (docs/VR.md, "The HUD"). Pure.

/// The timing board is drawn again at most this often, seconds: 20 times a second.
pub const BOARD_REDRAW_S: f64 = 0.05;

/// A pacer for one VR HUD board (`createBoardPacer`).
#[derive(Debug, Clone, Copy)]
pub struct BoardPacer {
    interval: f64,
    last: f64,
}

impl Default for BoardPacer {
    fn default() -> Self {
        BoardPacer::new(BOARD_REDRAW_S)
    }
}

impl BoardPacer {
    pub fn new(interval: f64) -> Self {
        BoardPacer { interval, last: f64::NEG_INFINITY }
    }

    /// Whether the board may be drawn again at `now` seconds; counts it as drawn when true.
    pub fn due(&mut self, now: f64) -> bool {
        if now - self.last < self.interval {
            return false;
        }
        self.last = now;
        true
    }

    pub fn reset(&mut self) {
        self.last = f64::NEG_INFINITY;
    }
}

/// Frame timing figures for the timing board (`fpsRows`).
#[derive(Debug, Clone, Copy, Default)]
pub struct FrameCost {
    pub cpu_ms: Option<f64>,
    pub gpu_ms: Option<f64>,
}

/// Rows added to the VR timing board when the FPS counter is on (`fpsRows`).
/// Labels are English tags for `Strings::tr`.
pub fn fps_rows(average_fps: f64, low1_fps: f64, cost: Option<FrameCost>) -> Vec<(&'static str, String)> {
    let mut rows = vec![
        ("FPS:", format!("{}", average_fps.round() as i64)),
        ("1% low:", format!("{}", low1_fps.round() as i64)),
    ];
    if let Some(c) = cost {
        let fmt_ms = |v: Option<f64>| match v {
            Some(ms) if ms.is_finite() => format!("{ms:.1} ms"),
            _ => "?".into(),
        };
        rows.push(("CPU:", fmt_ms(c.cpu_ms)));
        rows.push(("GPU:", fmt_ms(c.gpu_ms)));
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pacer_throttles_draws() {
        let mut p = BoardPacer::default();
        assert!(p.due(0.0));
        assert!(!p.due(0.02));
        assert!(p.due(0.05));
    }

    #[test]
    fn fps_rows_format() {
        let rows = fps_rows(89.6, 71.2, Some(FrameCost { cpu_ms: Some(3.24), gpu_ms: None }));
        assert_eq!(rows, vec![("FPS:", "90".into()), ("1% low:", "71".into()), ("CPU:", "3.2 ms".into()), ("GPU:", "?".into())]);
    }
}
