//! Where between the simulation's last two steps a frame draws the trucks, ported from OpenMTM2 `src/game/draw-time.js`
//! (docs/ARCHITECTURE.md, "Frame pacing"). Pure.
//!
//! An answer from the simulation that has not reached the frame's time (it came late: the simulation's thread woke
//! late, or the frame came early) used to be drawn where it was, so the trucks stood still for a frame and then jumped
//! two, which a turn shows as the whole picture jerking. It is carried on along its last step instead, by one step at
//! most. With the answers on time nothing changes.

/// The furthest a frame carries an answer on past its time, in the simulation's steps (`DRAW_AHEAD_STEPS`).
pub const DRAW_AHEAD_STEPS: f64 = 1.0;
/// An answer older than this (ms) is not late but held (a pause, a hidden window): it is drawn as it came
/// (`DRAW_STALE_MS`).
pub const DRAW_STALE_MS: f64 = 100.0;

/// The share of a step to draw the trucks at, between an answer's previous (0) and current (1) poses (`drawAlpha`): the
/// answer's own `alpha` carried on to `draw_ms`, the time the frame draws the race at. `t_ms` is the time the answer
/// was asked for, `step_s` the simulation's step (s). Never back before the answer's own time, nor on more than `ahead`
/// steps; an answer without its time or step, or older than `DRAW_STALE_MS`, is drawn as it came.
pub fn draw_alpha(alpha: f64, t_ms: Option<f64>, step_s: Option<f64>, draw_ms: f64, ahead: f64) -> f64 {
    let (Some(t_ms), Some(step_s)) = (t_ms.filter(|t| t.is_finite()), step_s) else { return alpha };
    if step_s.is_nan() || step_s <= 0.0 || !draw_ms.is_finite() || draw_ms - t_ms > DRAW_STALE_MS {
        return alpha;
    }
    alpha + ahead.min(((draw_ms - t_ms) / 1000.0 / step_s).max(0.0))
}

/// The session time a frame draws `trucks` at: the newest simulation time carried back one step to its `previous`
/// pose, then forward by the draw alpha (`0` is previous, `1` is current, over `1` is carried ahead). The drawn pose
/// and recorded ghosts share this clock.
pub fn drawn_time(frame_time: f64, alpha: f64, step_s: f64) -> f64 {
    frame_time + (alpha.clamp(0.0, 2.0) - 1.0) * step_s
}

#[cfg(test)]
mod tests {
    // OpenMTM2 tests/draw-time.test.mjs.
    use super::*;

    const STEP: f64 = 1.0 / 60.0;
    const FRAME: f64 = 1000.0 / 60.0;
    fn da(alpha: f64, t: f64, draw: f64) -> f64 {
        draw_alpha(alpha, Some(t), Some(STEP), draw, DRAW_AHEAD_STEPS)
    }

    #[test]
    fn the_drawn_time_runs_from_the_previous_pose_through_the_current_one() {
        // At the current pose (`alpha = 1`) the drawn time is the simulation time; half a step ahead is carried on.
        assert_eq!(drawn_time(10.0, 1.0, STEP), 10.0);
        assert!((drawn_time(10.0, 0.0, STEP) - (10.0 - STEP)).abs() < 1e-12);
        assert!((drawn_time(10.0, 1.5, STEP) - (10.0 + 0.5 * STEP)).abs() < 1e-12);
        // A carried-on answer is capped at one step past the newest simulation time.
        assert!((drawn_time(10.0, 5.0, STEP) - (10.0 + STEP)).abs() < 1e-12);
    }

    #[test]
    fn an_answer_for_the_frame_before_is_drawn_as_it_came() {
        assert_eq!(da(0.4, 1000.0, 1000.0), 0.4);
        // Never back before the answer's own time.
        assert_eq!(da(0.4, 1000.0, 990.0), 0.4);
    }

    #[test]
    fn a_late_answer_is_carried_on_to_the_frames_time_one_step_at_most() {
        // At 60 Hz the answer asked for two frames back: drawn a whole step on, not again where it was.
        assert!((da(0.4, 1000.0, 1000.0 + FRAME) - 1.4).abs() < 1e-9);
        // At 165 Hz, one frame late is a share of a step.
        assert!((da(0.2, 1000.0, 1000.0 + 1000.0 / 165.0) - (0.2 + 60.0 / 165.0)).abs() < 1e-9);
        // Two frames late at 60 Hz: still one step on.
        assert!((da(0.4, 1000.0, 1000.0 + 2.0 * FRAME) - 1.4).abs() < 1e-9);
    }

    #[test]
    fn a_held_answer_and_an_answer_without_its_time_are_drawn_as_they_came() {
        assert_eq!(da(0.4, 1000.0, 1000.0 + DRAW_STALE_MS + 1.0), 0.4);
        assert_eq!(draw_alpha(0.4, None, Some(STEP), 2000.0, DRAW_AHEAD_STEPS), 0.4);
        assert_eq!(draw_alpha(0.4, Some(1000.0), None, 1010.0, DRAW_AHEAD_STEPS), 0.4);
    }

    #[test]
    fn frames_drawn_at_60_hz_with_one_answer_in_five_late_move_the_trucks_evenly() {
        // A frame k asks for time k, and its answer is drawn at frame k + 1, or at k + 2 when late (no new question
        // while one is out). Each frame draws the time of the frame before.
        struct Ask {
            k: usize,
            t_ms: f64,
            late: bool,
        }
        let (mut latest, mut out, mut drawn_at): (Option<Ask>, Option<Ask>, f64) = (None, None, 0.0);
        let mut drawn = Vec::new();
        for k in 0..40usize {
            let now = k as f64 * FRAME;
            if out.as_ref().is_some_and(|o| if o.late { k >= o.k + 2 } else { k > o.k }) {
                latest = out.take();
            }
            let draw_ms = drawn_at;
            drawn_at = now;
            if let Some(l) = &latest {
                let steps = (l.t_ms / (STEP * 1000.0) + 1e-9).floor();
                let alpha = l.t_ms / (STEP * 1000.0) - steps;
                drawn.push((steps - 1.0 + da(alpha, l.t_ms, draw_ms)) * STEP * 1000.0);
            }
            if out.is_none() {
                out = Some(Ask { k, t_ms: now, late: k % 5 == 3 });
            }
        }
        for i in 3..drawn.len() {
            assert!((drawn[i] - drawn[i - 1] - FRAME).abs() < 1e-6, "uneven at {i}: {drawn:?}");
        }
    }
}
