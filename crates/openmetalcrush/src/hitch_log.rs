//! The hitch log (OMC only, a Windows player's report of a big hitch every 30 to 60 seconds, 2026-12-01): every race
//! frame that comes far later than the frames before it is written to `logs/hitches.txt` in the settings folder, with
//! where the time went, so a player can send the file instead of a description. The file is made anew each run, at
//! the first hitch, and holds at most `MAX_LINES` of them.

use std::collections::VecDeque;
use std::io::Write;
use std::path::PathBuf;

/// A hitch: at least this long between frames, ms ...
const HITCH_MIN_MS: f64 = 50.0;
/// ... and this many times the usual gap (the median of the last `RECENT` frames).
const HITCH_TIMES: f64 = 3.0;
const RECENT: usize = 120;
/// No hitch is told in a race's first seconds (the last pipelines and uploads settle).
const WARM_UP_S: f64 = 3.0;
const MAX_LINES: u32 = 500;

/// One race frame's times.
#[derive(Debug, Clone, Default)]
pub struct FrameTimes {
    /// Seconds since the race's first frame.
    pub at_s: f64,
    /// From the previous frame's start to this one's, ms.
    pub gap_ms: f64,
    /// This frame's own work, start to end, ms.
    pub work_ms: f64,
    /// Waiting for the simulation's tick (`SIM_WAIT_MS`), ms.
    pub sim_wait_ms: f64,
    /// `Renderer::render` from call to return (the swap chain's picture taken, recorded, submitted), ms.
    pub render_ms: f64,
    /// Of that, recording and submitting (`FrameStats::cpu_ms`), ms.
    pub record_ms: f64,
    /// The GPU's last measured frame (a few frames old), ms.
    pub gpu_ms: Option<f64>,
    /// Simulation steps taken since the last frame read, and the last tick's own time, ms.
    pub steps: u32,
    pub tick_ms: f64,
    pub draw_calls: u32,
    /// Paused, frozen or drawn hidden: the gap says nothing.
    pub idle: bool,
}

#[derive(Debug, Default)]
pub struct HitchLog {
    path: Option<PathBuf>,
    header: String,
    file: Option<std::fs::File>,
    lines: u32,
    recent: VecDeque<f64>,
    /// The previous frame's own work: a gap is the previous frame's work, then the wait for this one.
    last_work_ms: f64,
}

impl HitchLog {
    /// A log for this run into `dir`, opening with `header` (the machine and settings) once a hitch happens.
    pub fn new(dir: PathBuf, header: String) -> HitchLog {
        HitchLog { path: Some(dir.join("hitches.txt")), header, ..Default::default() }
    }

    /// A new race: its first seconds are not judged, nor gaps against the last race's frames.
    pub fn race_started(&mut self, what: &str) {
        self.recent.clear();
        self.last_work_ms = 0.0;
        if self.file.is_some() {
            self.write(&format!("-- {what}"));
        } else {
            self.header.push_str(&format!("\n-- {what}"));
        }
    }

    /// The usual gap: the median of the recent frames.
    fn usual(&self) -> Option<f64> {
        if self.recent.len() < 30 {
            return None;
        }
        let mut v: Vec<f64> = self.recent.iter().copied().collect();
        v.sort_by(f64::total_cmp);
        Some(v[v.len() / 2])
    }

    /// Whether a frame with `gap_ms` after the usual `usual` ms is a hitch.
    pub fn is_hitch(gap_ms: f64, usual: f64) -> bool {
        gap_ms >= HITCH_MIN_MS && gap_ms >= HITCH_TIMES * usual
    }

    pub fn frame(&mut self, f: &FrameTimes) {
        let prev_work = std::mem::replace(&mut self.last_work_ms, f.work_ms);
        if f.idle || f.at_s < WARM_UP_S || f.gap_ms <= 0.0 {
            return;
        }
        let usual = self.usual();
        if let Some(u) = usual.filter(|u| Self::is_hitch(f.gap_ms, *u)) {
            if self.lines < MAX_LINES {
                let line = describe(f, u, prev_work);
                self.write(&line);
            }
            // A hitch does not become the usual gap.
            return;
        }
        if self.recent.len() == RECENT {
            self.recent.pop_front();
        }
        self.recent.push_back(f.gap_ms);
    }

    fn write(&mut self, line: &str) {
        if self.file.is_none() {
            let Some(path) = self.path.take() else { return };
            let _ = path.parent().map(std::fs::create_dir_all);
            let Ok(mut file) = std::fs::File::create(&path) else { return };
            let _ = writeln!(file, "{}", self.header);
            let _ = writeln!(file, "time s | gap ms (usual) | previous frame's work | this frame: sim wait, render (record), GPU | sim steps, tick | draws | where");
            eprintln!("{}: a frame hitch, written to {}", crate::product::NAME, path.display());
            self.file = Some(file);
        }
        if let Some(file) = self.file.as_mut() {
            let _ = writeln!(file, "{line}");
            let _ = file.flush();
            self.lines += 1;
        }
    }
}

/// One hitch's line, with a guess at where the time went.
fn describe(f: &FrameTimes, usual: f64, prev_work: f64) -> String {
    let ours = prev_work + f.sim_wait_ms;
    let wait = (f.gap_ms - prev_work).max(0.0);
    let place = if f.render_ms >= 0.5 * f.gap_ms {
        "the renderer: the swap chain's picture or the driver (render took most of it)"
    } else if prev_work >= 0.5 * f.gap_ms {
        "the previous frame's own work"
    } else if f.steps > 6 {
        "the simulation catching up after a stall"
    } else if ours < 0.3 * f.gap_ms {
        "outside the game's frame: the system, the graphics driver's present, or another program"
    } else {
        "spread over the frame"
    };
    format!(
        "{:8.2} | {:6.1} ({:.1}) | {:6.1} (then {:.1} waiting) | {:.1}, {:.1} ({:.1}), {} | {}, {:.2} | {} | {place}",
        f.at_s,
        f.gap_ms,
        usual,
        prev_work,
        wait,
        f.sim_wait_ms,
        f.render_ms,
        f.record_ms,
        f.gpu_ms.map_or("-".to_string(), |g| format!("{g:.1}")),
        f.steps,
        f.tick_ms,
        f.draw_calls
    )
}

/// The run's log, shared by every race of the run (each race is its own `App`).
static LOG: std::sync::Mutex<Option<HitchLog>> = std::sync::Mutex::new(None);

/// A race begins: the run's log made at the first (its header from `header`), the race named in it.
pub fn race_started(header: impl FnOnce() -> String, what: &str) {
    let Ok(mut g) = LOG.lock() else { return };
    let log = g.get_or_insert_with(|| HitchLog::new(crate::storage::config_dir().join("logs"), header()));
    log.race_started(what);
}

/// A race frame's times, judged against the frames before it.
pub fn frame(f: &FrameTimes) {
    if let Ok(mut g) = LOG.lock() {
        if let Some(log) = g.as_mut() {
            log.frame(f);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hitch_is_long_and_well_over_the_usual() {
        assert!(HitchLog::is_hitch(120.0, 16.7));
        assert!(!HitchLog::is_hitch(40.0, 8.0));
        assert!(!HitchLog::is_hitch(60.0, 33.3));
    }

    #[test]
    fn a_hitch_is_written_and_kept_out_of_the_usual() {
        let dir = std::env::temp_dir().join(format!("omc-hitch-{}", std::process::id()));
        let mut log = HitchLog::new(dir.clone(), "header".into());
        let frame = |at: f64, gap: f64| FrameTimes { at_s: at, gap_ms: gap, work_ms: 2.0, ..Default::default() };
        for k in 0..200 {
            log.frame(&frame(4.0 + k as f64 * 0.016, 16.7));
        }
        log.frame(&frame(8.0, 250.0));
        log.frame(&frame(8.3, 16.7));
        let text = std::fs::read_to_string(dir.join("hitches.txt")).unwrap();
        assert!(text.starts_with("header"));
        assert_eq!(text.lines().filter(|l| l.contains("outside the game's frame")).count(), 1);
        assert_eq!(log.usual(), Some(16.7));
        let _ = std::fs::remove_dir_all(dir);
    }
}
