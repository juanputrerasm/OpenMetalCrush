//! Port of OpenMTM2's `src/game/cpu-pace.js`: a computer truck learning the track (an addition, not the game's).
//!
//! The course autopilot drives every corner at the SIT's speed, which on Professional's course 2 is often more than
//! the tires give. Each truck keeps a pace factor per course segment: a slide, a spin or a missed checkpoint at a
//! segment lowers that segment's factor by `drop` (a spin or a miss also the segment before it), never below `floor`;
//! leaving a segment cleanly gives `gain` of its pace back, up to 1. On an arc the autopilot's target speed is scaled
//! by the arc's factor; on a straight by the smaller of its own and the next arc's. The factor scales the target
//! speed only, never the engine.

use openphotex_sim::mtm2::{hypot2, max, min, CourseSegment, Mtm2TruckState};
use std::f64::consts::PI;

pub const PACE_DROP: f64 = 0.92;
pub const PACE_FLOOR: f64 = 0.7;
pub const PACE_GAIN: f64 = 0.02;

/// The `%`-based wrap to [-pi, pi) the computer-driver modules share.
pub fn wrap_pi(a: f64) -> f64 {
    let a = (a + PI) % (PI * 2.0);
    (if a < 0.0 { a + PI * 2.0 } else { a }) - PI
}

/// Tuning for the computer drivers (ai-lab): none of it is read by the game's own races.
#[derive(Debug, Clone, Default, serde::Deserialize, serde::Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AiTuning {
    /// Global multiplier on the starting pace of every segment.
    pub pace_scale: Option<f64>,
    /// Initial factor per course segment (overrides `pace_scale`).
    pub segment_pace: Option<Vec<f64>>,
    pub pace_floor: Option<f64>,
    pub pace_drop: Option<f64>,
    pub pace_gain: Option<f64>,
    /// Whether a slide, spin or miss lowers and clean driving raises the segment factors.
    pub pace_learn: Option<bool>,
    /// `game/cpu-control.js` figures.
    pub slip_ok: Option<f64>,
    pub slip_full: Option<f64>,
    pub slip_gain: Option<f64>,
    pub slip_ease: Option<f64>,
    pub yaw_damp: Option<f64>,
    pub oversteer: Option<f64>,
    /// Obstacle avoidance figures.
    pub avoid_steer: Option<f64>,
    pub avoid_look_s: Option<f64>,
    pub avoid_margin_ft: Option<f64>,
    pub avoid_close_share: Option<f64>,
    pub avoid_ease: Option<f64>,
    pub avoid_half_width_ft: Option<f64>,
    /// Whether computer racers get the recovery, control and pace layers (false: plain course autopilot).
    pub extra_drivers: Option<bool>,
    /// Fine toggles for the three layers (default true; `extra_drivers: false` turns all off).
    pub use_control: Option<bool>,
    pub use_recovery: Option<bool>,
    pub use_pace: Option<bool>,
}

/// A truck's memory: a factor per segment, the segment it is in, and whether that segment has gone wrong.
#[derive(Debug, Clone, PartialEq)]
pub struct CpuPace {
    pub factors: Vec<f64>,
    pub segment: Option<usize>,
    pub bad: bool,
    pub missed: bool,
    pub drop: f64,
    pub floor: f64,
    pub gain: f64,
    pub learn: bool,
}

pub fn create_cpu_pace(segments: usize) -> CpuPace {
    CpuPace {
        factors: vec![1.0; segments],
        segment: None,
        bad: false,
        missed: false,
        drop: PACE_DROP,
        floor: PACE_FLOOR,
        gain: PACE_GAIN,
        learn: true,
    }
}

/// `create_cpu_pace` with the ai-lab tuning: starting factors, drop, floor, gain, and whether learning runs.
pub fn create_cpu_pace_tuned(segments: usize, t: Option<&AiTuning>) -> CpuPace {
    let mut m = create_cpu_pace(segments);
    let Some(t) = t else { return m };
    let scale = t.pace_scale.unwrap_or(1.0);
    if let Some(profile) = &t.segment_pace {
        m.factors = vec![scale; segments];
        for (i, f) in profile.iter().take(segments).enumerate() {
            m.factors[i] = *f;
        }
    } else if scale != 1.0 {
        m.factors = vec![scale; segments];
    }
    if let Some(v) = t.pace_floor { m.floor = v; }
    if let Some(v) = t.pace_drop { m.drop = v; }
    if let Some(v) = t.pace_gain { m.gain = v; }
    if let Some(v) = t.pace_learn { m.learn = v; }
    m
}

/// What a step saw: the truck's segment, whether a slide or spin began, whether the race holds it as having missed.
#[derive(Debug, Clone, Copy, Default)]
pub struct PaceObservation {
    pub segment: usize,
    pub slide: bool,
    pub spin: bool,
    pub missed: bool,
}

/// One step. Returns whether the step lowered a factor.
pub fn cpu_pace_observe(m: &mut CpuPace, o: PaceObservation) -> bool {
    let n = m.factors.len();
    if n == 0 || o.segment >= n {
        return false;
    }
    let miss = o.missed && !m.missed;
    m.missed = o.missed;
    if !m.learn {
        return false;
    }
    if Some(o.segment) != m.segment {
        // Leaving a segment cleanly: a little of its pace comes back.
        if let Some(s) = m.segment {
            if s < n && !m.bad {
                m.factors[s] = min(1.0, m.factors[s] + m.gain);
            }
        }
        m.segment = Some(o.segment);
        m.bad = false;
    }
    if !o.slide && !o.spin && !miss {
        return false;
    }
    m.bad = true;
    let (drop, floor) = (m.drop, m.floor);
    let lower = |f: &mut f64| *f = min(*f, max(floor, *f * drop));
    lower(&mut m.factors[o.segment]);
    if o.spin || miss {
        lower(&mut m.factors[(o.segment + n - 1) % n]);
    }
    true
}

/// The factor on the autopilot's target speed for `segment` of `course`: the arc's own, or on a straight the smaller
/// of its own and the next segment's. 1 when the segment is unknown.
pub fn cpu_pace_factor(m: &CpuPace, segment: usize, course: &[CourseSegment]) -> f64 {
    let n = m.factors.len();
    if n == 0 || segment >= n {
        return 1.0;
    }
    let own = m.factors[segment];
    if course.get(segment).is_some_and(|s| s.ctype() == 2) {
        return own;
    }
    min(own, m.factors[(segment + 1) % n])
}

/// The direction the course runs at `pos` on `seg`, radians: a straight's direction, an arc's tangent at the truck's
/// angle round the centre.
pub fn segment_heading(seg: Option<&CourseSegment>, pos: &[f64; 3]) -> Option<f64> {
    match seg? {
        CourseSegment::Straight(s) => Some((s.end[0] - s.start[0]).atan2(s.end[2] - s.start[2])),
        CourseSegment::Arc(a) => {
            let theta = (pos[0] - a.centre[0]).atan2(pos[2] - a.centre[2]);
            let span = wrap_pi(a.exit_angle - a.entry_angle);
            Some(theta + if span > 0.0 { PI / 2.0 } else { -PI / 2.0 })
        }
    }
}

/// The signed curvature of `seg` for the slide catch: 1 / radius, positive for a right-hand arc, 0 on a straight or
/// with no segment.
pub fn segment_curvature(seg: Option<&CourseSegment>) -> f64 {
    match seg {
        Some(CourseSegment::Arc(a)) if a.radius > 0.0 => {
            (if wrap_pi(a.exit_angle - a.entry_angle) > 0.0 { 1.0 } else { -1.0 }) / a.radius
        }
        _ => 0.0,
    }
}

/// Whether a truck's travel is a slide: over 0.35 rad off its nose at 25 ft/s or more, 3 wheels down, going forward.
pub fn is_sliding(state: &Mtm2TruckState) -> bool {
    let (vx, vz) = (state.bvel[0], state.bvel[2]);
    if !(vz > 0.0) || hypot2(vx, vz) < 25.0 {
        return false;
    }
    let down = state.tires.iter().filter(|t| t.on_ground).count();
    down >= 3 && vx.atan2(vz).abs() > 0.35
}

/// Whether a truck has spun: its nose more than 1.75 rad off the course's direction `heading`.
pub fn is_spun(state: &Mtm2TruckState, heading: Option<f64>) -> bool {
    match heading {
        Some(h) => wrap_pi(h - state.euler[2]).abs() > 1.75,
        None => false,
    }
}
