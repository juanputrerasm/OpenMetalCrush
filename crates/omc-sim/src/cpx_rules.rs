//! Port of OpenMTM2's `src/game/cpx-rules.js`, the part the session reads: Community Patch 4 2.0.52.4's race rules
//! as the race carries them (`race.raceRules`, CP4_ENGINE_UPDATES.md 8), their modes, laps and time-out. Checking a
//! read `.CPX` against its track (`checkCpx`, `cpxPresence`) is the track build's and comes with it.

use serde::Deserialize;

/// The rules' modes: 1 a new-style drag, 2 a Parallel race, 3 a race with split checkpoints.
pub mod cpx_mode {
    pub const DRAG: u8 = 1;
    pub const PARALLEL: u8 = 2;
    pub const RACE: u8 = 3;
}
/// A slot's role.
pub mod cpx_role {
    pub const PRESTAGE: u8 = 1;
    pub const STAGE: u8 = 2;
    pub const LAUNCH: u8 = 3;
    pub const FINISH: u8 = 4;
    pub const GATE: u8 = 5;
}
/// A slot's split: one box, any copy, or a copy per lane.
pub mod cpx_split {
    pub const NONE: u8 = 0;
    pub const ANY: u8 = 1;
    pub const LANE: u8 = 2;
}
/// A lap's share of the default time-out, seconds (laps x 90 s).
pub const CPX_LAP_TIMEOUT_S: f64 = 90.0;

/// One checkpoint slot: its role, split, the checkpoint boxes that are its copies and each copy's lane.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CpxSlotRule {
    pub role: u8,
    pub split: u8,
    pub copies: Vec<usize>,
    pub lanes: Vec<u32>,
    #[serde(default)]
    pub ground_line: bool,
}

/// A wall's point, feet.
#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CpxWallPoint {
    pub x: f64,
    pub z: f64,
    pub base_ft: f64,
    #[serde(default)]
    pub bend_ft: f64,
    #[serde(default)]
    pub gap: bool,
}

/// A wall: a path of points, closed or open, its thickness and height.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CpxWall {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub closed: bool,
    #[serde(default)]
    pub side: Option<i32>,
    pub thickness_ft: f64,
    pub height_ft: f64,
    pub points: Vec<CpxWallPoint>,
}

/// A lead-in course: driven once (its first pass) before `then_course`.
#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CpxCourse {
    pub course: usize,
    pub then_course: i64,
}

/// The checked rules (`checkCpx`'s `rules`).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CpxRules {
    pub mode: u8,
    #[serde(default)]
    pub one_run: bool,
    #[serde(default)]
    pub looped: bool,
    #[serde(default)]
    pub timeout_ms: f64,
    #[serde(default)]
    pub penalty_ms: f64,
    #[serde(default)]
    pub rearm_ms: f64,
    #[serde(default)]
    pub slots: Vec<CpxSlotRule>,
    /// Each checkpoint box's slot, split and lane.
    #[serde(default)]
    pub boxes: Vec<openphotex_sim::mtm2::CpxSlot>,
    #[serde(default)]
    pub walls: Vec<CpxWall>,
    #[serde(default)]
    pub courses: Vec<CpxCourse>,
}

/// The laps a `.CPX` race runs: a one-run drag always 1, otherwise the menu's.
pub fn cpx_laps(rules: &CpxRules, menu_laps: f64) -> u32 {
    if rules.one_run { 1 } else { openphotex_sim::mtm2::to_int32(menu_laps).max(1) as u32 }
}

/// The time-out in seconds: RULE `timeoutMs` when not 0, else laps x 90 s.
pub fn cpx_timeout_s(rules: &CpxRules, laps: f64) -> f64 {
    if rules.timeout_ms != 0.0 { rules.timeout_ms / 1000.0 } else { laps * CPX_LAP_TIMEOUT_S }
}
