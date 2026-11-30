//! Time Attack, ported from OpenMTM2 `src/game/extensions/time-attack.js` (docs/EXTENSIONS.md, "Shipped extension:
//! Time Attack"; Community Patch 4 2.0.52.4, CP4_ENGINE_UPDATES.md 9.5, whose developer published notes, no source
//! code): hot laps alone against the player's own best-lap ghost, on the track's own race with no opponents. Each lap
//! is recorded at 25 Hz from the player's simulation; a lap better than the ghost's becomes the ghost. At each
//! checkpoint the HUD shows the gap to the ghost's split there.
//!
//! The ghost is OpenPhotex's `MTM2GHOST 1` text (`openphotex::mtm::ghost`), 29 numbers a sample, in OpenMTM2's own
//! frame (game feet, the simulation's Euler angles). It has no adapter in race-loader.js and no runtime in
//! session-loader.js: the race screen drives it.

use openphotex::mtm::ghost::{parse_ghost_text, write_ghost, Ghost, GHOST_COLUMNS, GHOST_MAX_SAMPLES, GHOST_MAX_SPLITS, GHOST_RATE_HZ};
use std::f64::consts::PI;

/// The laps a session is given: it runs until the player ends it from the pause menu (`TIME_ATTACK_LAPS`).
pub const TIME_ATTACK_LAPS: u32 = 99;

const STEP_S: f64 = 1.0 / GHOST_RATE_HZ as f64;

/// A truck's pose as the ghost keeps it: position, Euler angles, each axle's articulation and travel, the steering
/// and each tire's angle.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct GhostPose {
    pub pos: [f64; 3],
    pub euler: [f64; 3],
    /// `(articulation, travel)` front then rear.
    pub axles: [(f64, f64); 2],
    pub steer: f64,
    pub rear_steer: f64,
    pub tires: [f64; 4],
}

/// The ghost's pose with its matrix, for drawing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GhostFrame {
    pub pose: GhostPose,
    pub matrix: [f64; 9],
}

/// A pose's 29 ghost numbers at `t` seconds into the lap (`ghostRow`).
pub fn ghost_row(t: f64, p: &GhostPose) -> [f64; GHOST_COLUMNS] {
    let travel = |i: usize| p.axles[if i < 2 { 0 } else { 1 }].1;
    [
        t, p.pos[0], p.pos[1], p.pos[2], p.euler[0], p.euler[1], p.euler[2],
        0.0, p.axles[0].1, 0.0, 0.0, p.axles[1].1, 0.0,
        p.axles[0].0, p.axles[1].0, p.steer, p.rear_steer,
        travel(0), travel(1), travel(2), travel(3),
        p.tires[0], p.tires[1], p.tires[2], p.tires[3],
        0.0, 0.0, 0.0, 0.0,
    ]
}

/// The pose a ghost shows at `t` seconds into its lap, interpolated between its samples, or `None` past its end
/// (`ghostPoseAt`).
pub fn ghost_pose_at(ghost: &Ghost, t: f64) -> Option<GhostFrame> {
    let s = &ghost.samples;
    let n = s.len() / GHOST_COLUMNS;
    if n < 2 || t < s[0] || t > s[(n - 1) * GHOST_COLUMNS] {
        return None;
    }
    let (mut lo, mut hi) = (0, n - 1);
    while hi - lo > 1 {
        let mid = (lo + hi) >> 1;
        if s[mid * GHOST_COLUMNS] <= t {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let (a, b) = (lo * GHOST_COLUMNS, hi * GHOST_COLUMNS);
    let span = s[b] - s[a];
    let f = if span > 0.0 { (t - s[a]) / span } else { 0.0 };
    let v = |c: usize| s[a + c] + (s[b + c] - s[a + c]) * f;
    // Angles take the short way round between samples.
    let ang = |c: usize| {
        let mut d = s[b + c] - s[a + c];
        d -= (d / (2.0 * PI)).round() * 2.0 * PI;
        s[a + c] + d * f
    };
    let euler = [ang(4), ang(5), ang(6)];
    let mut matrix = [0.0; 9];
    openphotex_sim::mtm2::math::euler_to_matrix(euler[0], euler[1], euler[2], &mut matrix);
    Some(GhostFrame {
        pose: GhostPose {
            pos: [v(1), v(2), v(3)],
            euler,
            axles: [(v(13), v(8)), (v(14), v(11))],
            steer: v(15),
            rear_steer: v(16),
            tires: [ang(21), ang(22), ang(23), ang(24)],
        },
        matrix,
    })
}

/// The player's race row as Time Attack reads it.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LapRow {
    pub laps: u32,
    /// This lap so far, seconds.
    pub lap_time: f64,
    /// The last lap closed, seconds (0 before the first).
    pub last_lap: f64,
    pub checkpoint: usize,
}

/// What a frame told: a checkpoint's gap to the ghost (seconds, negative ahead), or a lap closed and whether it beat
/// the ghost (which it then replaces).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TimeAttackEvent {
    Split { index: usize, gap: f64 },
    Lap { time: f64, best: bool },
}

/// The names written into the ghost.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GhostNames {
    pub track: String,
    pub track_name: String,
    pub truck: String,
    pub truck_name: String,
    pub driver: String,
}

/// A Time Attack session (`createTimeAttack`).
#[derive(Debug, Clone)]
pub struct TimeAttack {
    best: Option<Ghost>,
    names: GhostNames,
    rows: Vec<[f64; GHOST_COLUMNS]>,
    last_sample: f64,
    laps: u32,
    checkpoint: usize,
    splits: Vec<f64>,
    banked: Vec<f64>,
}

impl TimeAttack {
    /// A session against the stored best (`ghost`) or none.
    pub fn new(ghost: Option<Ghost>, names: GhostNames) -> TimeAttack {
        TimeAttack { best: ghost, names, rows: Vec::new(), last_sample: f64::NEG_INFINITY, laps: 0, checkpoint: 0, splits: Vec::new(), banked: Vec::new() }
    }

    /// The ghost raced against (the best so far).
    pub fn ghost(&self) -> Option<&Ghost> {
        self.best.as_ref()
    }

    /// Every lap closed, seconds: what End Race banks.
    pub fn laps(&self) -> &[f64] {
        &self.banked
    }

    fn reset(&mut self) {
        self.rows.clear();
        self.last_sample = f64::NEG_INFINITY;
        self.splits.clear();
    }

    /// One frame with the player's pose and race row (`frame`): what happened, if anything.
    pub fn frame(&mut self, pose: &GhostPose, rt: &LapRow) -> Option<TimeAttackEvent> {
        let lap_time = rt.lap_time;
        if rt.laps > self.laps {
            // A lap closed: its time, and the ghost if it beats the best.
            self.laps = rt.laps;
            let time = rt.last_lap;
            let mut event = None;
            if time > 0.0 {
                self.banked.push(time);
                self.rows.push(ghost_row(time, pose));
                let faster = self.best.as_ref().is_none_or(|b| time < b.lap_time);
                if faster && self.rows.len() >= 2 {
                    self.best = Some(Ghost {
                        track: self.names.track.clone(),
                        track_name: self.names.track_name.clone(),
                        truck: self.names.truck.clone(),
                        truck_name: self.names.truck_name.clone(),
                        driver: self.names.driver.clone(),
                        lap_time: time,
                        splits: self.splits.iter().copied().take(GHOST_MAX_SPLITS).collect(),
                        samples: self.rows.iter().flatten().copied().collect(),
                    });
                }
                event = Some(TimeAttackEvent::Lap { time, best: faster });
            }
            self.reset();
            self.checkpoint = rt.checkpoint;
            return event;
        }
        let mut event = None;
        if rt.checkpoint != self.checkpoint {
            self.checkpoint = rt.checkpoint;
            if self.checkpoint > 0 {
                self.splits.push(lap_time);
                let k = self.splits.len() - 1;
                if let Some(theirs) = self.best.as_ref().and_then(|b| b.splits.get(k)).copied().filter(|v| v.is_finite()) {
                    event = Some(TimeAttackEvent::Split { index: k, gap: lap_time - theirs });
                }
            }
        }
        let last_row = self.rows.last().map_or(f64::NEG_INFINITY, |r| r[0]);
        if lap_time - self.last_sample >= STEP_S - 1e-6 && lap_time >= last_row {
            self.last_sample = lap_time;
            if self.rows.len() < GHOST_MAX_SAMPLES {
                self.rows.push(ghost_row(lap_time, pose));
            }
        }
        event
    }

    /// The ghost's pose for the player's current lap time (`ghostPose`).
    pub fn ghost_pose(&self, lap_time: f64) -> Option<GhostFrame> {
        ghost_pose_at(self.best.as_ref()?, lap_time)
    }
}

/// A ghost as its `.gst` text, or `None` when it cannot be written (`ghostText`).
pub fn ghost_text(ghost: Option<&Ghost>) -> Option<String> {
    write_ghost(ghost?).ok()
}

/// A ghost read back from its text, or `None` for a damaged one (`ghostFromText`).
pub fn ghost_from_text(text: Option<&str>) -> Option<Ghost> {
    parse_ghost_text(text.filter(|t| !t.is_empty())?).ok()
}

/// The key the player's data keeps a track's ghost under (race.js `ghost:<track file>`).
pub fn ghost_key(track_file: &str) -> String {
    format!("ghost:{track_file}")
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/cp4-2052-4.test.mjs "Time Attack: laps recorded at 25 Hz, the best kept as the ghost, split gaps against it"
    #[test]
    fn laps_at_25_hz_the_best_kept_as_the_ghost_and_split_gaps() {
        let names = GhostNames { track: "TPARK.SIT".into(), track_name: "Tpark".into(), truck: "RAM.TRK".into(), truck_name: "Ram".into(), driver: "Me".into() };
        let mut ta = TimeAttack::new(None, names);
        let pose = |x: f64| GhostPose { pos: [x, 0.0, 0.0], ..Default::default() };
        // A first lap of 2 s: checkpoint 1 at 1 s.
        for k in 0..=50 {
            let t = k as f64 * 0.04;
            ta.frame(&pose(t * 10.0), &LapRow { laps: 0, lap_time: t, last_lap: 0.0, checkpoint: if t >= 1.0 { 1 } else { 0 } });
        }
        let first = ta.frame(&pose(20.0), &LapRow { laps: 1, lap_time: 0.0, last_lap: 2.0, checkpoint: 0 });
        assert_eq!(first, Some(TimeAttackEvent::Lap { time: 2.0, best: true }));
        assert_eq!(ta.ghost().unwrap().lap_time, 2.0);
        assert!(ta.ghost().unwrap().samples.len() / 29 >= 50, "25 samples a second");
        // The second lap reaches checkpoint 1 at 0.8 s: 0.2 s ahead of the ghost.
        let mut split = None;
        for k in 0..=25 {
            let t = k as f64 * 0.04;
            if let Some(TimeAttackEvent::Split { gap, .. }) = ta.frame(&pose(t), &LapRow { laps: 1, lap_time: t, last_lap: 2.0, checkpoint: if t >= 0.8 { 1 } else { 0 } }) {
                split = Some(gap);
                break;
            }
        }
        assert!((split.unwrap() + 0.2).abs() < 0.05);
        let back = ghost_from_text(ghost_text(ta.ghost()).as_deref()).unwrap();
        assert_eq!(back.track, "TPARK.SIT");
        assert!((ghost_pose_at(&back, 1.0).unwrap().pose.pos[0] - 10.0).abs() < 0.5, "played back where it was");
        assert_eq!(ghost_pose_at(&back, 5.0), None, "past the lap's end");
        assert_eq!(ta.laps(), [2.0]);
    }
}
