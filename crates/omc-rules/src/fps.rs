//! The frame rate tracker behind the FPS counter. Ports OpenMTM2 `src/game/fps.js`.
//!
//! Each drawn frame calls `update` with its length in seconds; the rate is one over the smoothed frame time (the time
//! is smoothed, not the rate). The recent frame times are kept for the average, the 1% low, the percentiles and the
//! graph.

use std::collections::VecDeque;

#[derive(Debug, Clone)]
pub struct FpsTracker {
    initial: f64,
    smoothing: f64,
    limit: usize,
    frame_s: f64,
    frames: VecDeque<f64>,
}

impl Default for FpsTracker {
    fn default() -> Self {
        FpsTracker::new(60.0, 0.1, 300)
    }
}

impl FpsTracker {
    /// `createFpsTracker({ initial, smoothing, history })`.
    pub fn new(initial: f64, smoothing: f64, history: usize) -> FpsTracker {
        FpsTracker { initial, smoothing, limit: history.max(10), frame_s: 1.0 / initial, frames: VecDeque::new() }
    }

    pub fn fps(&self) -> f64 {
        1.0 / self.frame_s
    }

    /// How many frame times are kept.
    pub fn count(&self) -> usize {
        self.frames.len()
    }

    fn total(&self) -> f64 {
        self.frames.iter().sum()
    }

    /// The mean rate over the kept window.
    pub fn average(&self) -> f64 {
        let total = self.total();
        if self.frames.is_empty() || total <= 0.0 {
            1.0 / self.frame_s
        } else {
            self.frames.len() as f64 / total
        }
    }

    /// The mean frame time, milliseconds.
    pub fn avg_ms(&self) -> f64 {
        if self.frames.is_empty() {
            self.frame_s * 1000.0
        } else {
            self.total() / self.frames.len() as f64 * 1000.0
        }
    }

    fn sorted_ms(&self) -> Vec<f64> {
        let mut v: Vec<f64> = self.frames.iter().map(|dt| dt * 1000.0).collect();
        v.sort_by(f64::total_cmp);
        v
    }

    fn percentile_ms(&self, p: f64) -> f64 {
        if self.frames.is_empty() {
            return 0.0;
        }
        let sorted = self.sorted_ms();
        let rank = ((p / 100.0 * sorted.len() as f64).ceil() as isize - 1).clamp(0, sorted.len() as isize - 1) as usize;
        sorted[rank]
    }

    pub fn p95_ms(&self) -> f64 {
        self.percentile_ms(95.0)
    }

    pub fn p99_ms(&self) -> f64 {
        self.percentile_ms(99.0)
    }

    pub fn worst_ms(&self) -> f64 {
        self.frames.iter().fold(0.0, |w, dt| w.max(dt * 1000.0))
    }

    /// The mean rate of the slowest 1% of kept frames (at least one); zero with none.
    pub fn low1(&self) -> f64 {
        if self.frames.is_empty() {
            return 0.0;
        }
        let mut sorted = self.sorted_ms();
        sorted.reverse();
        let take = ((sorted.len() as f64 * 0.01).ceil() as usize).max(1);
        let total: f64 = sorted[..take].iter().map(|ms| ms / 1000.0).sum();
        take as f64 / total.max(1e-9)
    }

    /// The kept frame times in seconds, oldest first.
    pub fn samples(&self) -> impl ExactSizeIterator<Item = f64> + '_ {
        self.frames.iter().copied()
    }

    /// One drawn frame of `dt` seconds; the smoothed rate.
    pub fn update(&mut self, dt: f64) -> f64 {
        if dt > 0.0 {
            self.frame_s += (dt - self.frame_s) * self.smoothing;
            self.frames.push_back(dt);
            while self.frames.len() > self.limit {
                self.frames.pop_front();
            }
        }
        1.0 / self.frame_s
    }

    pub fn reset(&mut self) {
        self.frame_s = 1.0 / self.initial;
        self.frames.clear();
    }
}

/// The counter's text for a rate (`formatFps`).
pub fn format_fps(fps: f64) -> String {
    format!("{} FPS", fps.round())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_is_smoothed_not_the_rate() {
        let mut t = FpsTracker::new(60.0, 0.1, 300);
        for i in 0..2000 {
            t.update(if i % 2 == 0 { 0.005 } else { 0.035 });
        }
        assert!((t.fps() - 50.0).abs() < 3.0, "{}", t.fps());
        assert!((t.average() - 50.0).abs() < 1e-6);
        assert_eq!(t.count(), 300);
        assert!((t.worst_ms() - 35.0).abs() < 1e-9);
        assert!((t.p99_ms() - 35.0).abs() < 1e-9);
        assert!((t.low1() - 1.0 / 0.035).abs() < 1e-6);
        t.update(0.0);
        assert_eq!(t.count(), 300);
        t.reset();
        assert_eq!((t.count(), t.low1()), (0, 0.0));
        assert_eq!(format_fps(59.6), "60 FPS");
    }
}
