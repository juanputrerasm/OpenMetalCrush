//! How the game plays an animated BIN (MONSTER_EXE_ANALYSIS.md, "Animated models"): the frames run in a loop on the
//! frame clock, each lasting the time the control file gives, and the vertices are a Catmull-Rom spline through four
//! frames: the one before, the current one and the two after. Ports OpenMTM2 `src/shared/keyframe-spline.js`.

/// The spline's four weights at `t` (0 to 1) between the current frame and the next: before, current, next, the one
/// after (`splineWeights`).
pub fn spline_weights(t: f64) -> [f64; 4] {
    let (t2, t3) = (t * t, t * t * t);
    [-0.5 * t3 + t2 - 0.5 * t, 1.5 * t3 - 2.5 * t2 + 1.0, -1.5 * t3 + 2.0 * t2 + 0.5 * t, 0.5 * t3 - 0.5 * t2]
}

/// Each frame's weight at `clock` seconds, for `frame_count` frames of `frame_seconds` each (`keyframeWeights`). The
/// weights add up to 1; some are below 0 or above 1, as a spline's are.
pub fn keyframe_weights(clock: f64, frame_count: usize, frame_seconds: f64) -> Vec<f64> {
    let mut out = vec![0.0; frame_count];
    if frame_count < 1 {
        return out;
    }
    let n = frame_count as i64;
    let span = frame_count as f64 * frame_seconds;
    let at = if span > 0.0 { clock.rem_euclid(span) / frame_seconds } else { 0.0 };
    let current = (frame_count - 1).min(at.floor() as usize);
    let w = spline_weights(at - current as f64);
    let wrap = |k: i64| k.rem_euclid(n) as usize;
    let c = current as i64;
    out[wrap(c - 1)] += w[0];
    out[current] += w[1];
    out[wrap(c + 1)] += w[2];
    out[wrap(c + 2)] += w[3];
    out
}

/// The frame time used when a control file gives none, seconds (`DEFAULT_FRAME_SECONDS`).
pub const DEFAULT_FRAME_SECONDS: f64 = 1.0;

/// A top-crush cab's frames' weights when it is crushed by `share` of the `most` it can be (`car_crush::crush_most`). The
/// game (0x54ec00) does not run the frames from intact to flat: it sets the cab's own frame clock to the part of its height
/// it has lost, a second for the whole, and plays the model there. The stock wreck can lose 0.4375 of it, where its flat
/// frame weighs 0.41: the roof comes level with the body's top, not inside it (`crushWeights`).
pub fn crush_weights(share: f64, most: f64, frames: usize, frame_seconds: Option<f64>) -> Vec<f64> {
    let clock = share.clamp(0.0, 1.0) * most * (65535.0 / 65536.0);
    keyframe_weights(clock, frames, frame_seconds.filter(|s| *s > 0.0).unwrap_or(DEFAULT_FRAME_SECONDS))
}

#[cfg(test)]
mod tests {
    // tests/keyframes.test.mjs
    use super::*;

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-6, "{a} is not {b}");
    }

    #[test]
    fn on_a_frame_it_is_that_frame_between_two_it_overshoots() {
        assert_eq!(spline_weights(0.0), [0.0, 1.0, 0.0, 0.0]);
        for (a, b) in spline_weights(1.0).into_iter().zip([0.0, 0.0, 1.0, 0.0]) {
            close(a, b);
        }
        for (a, b) in spline_weights(0.5).into_iter().zip([-0.0625, 0.5625, 0.5625, -0.0625]) {
            close(a, b);
        }
    }

    #[test]
    fn frames_loop_on_the_clock_each_lasting_the_frame_time() {
        assert_eq!(keyframe_weights(0.0, 4, 0.25), vec![1.0, 0.0, 0.0, 0.0]);
        for (a, b) in keyframe_weights(0.5, 4, 0.25).into_iter().zip([0.0, 0.0, 1.0, 0.0]) {
            close(a, b);
        }
        for (a, b) in keyframe_weights(3.0, 4, 0.25).into_iter().zip([1.0, 0.0, 0.0, 0.0]) {
            close(a, b);
        }
        let w = keyframe_weights(0.875, 4, 0.25);
        for (a, b) in w.iter().zip([0.5625, -0.0625, -0.0625, 0.5625]) {
            close(*a, b);
        }
        close(w.iter().sum(), 1.0);
        let two = keyframe_weights(0.5, 2, 1.0);
        close(two[0] + two[1], 1.0);
    }
}
